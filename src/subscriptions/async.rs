//! Asynchronous subscription implementation

use std::collections::VecDeque;
use std::marker::PhantomData;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::task::{Context, Poll};
use std::time::Duration;

use futures::stream::{FusedStream, Stream};
use futures::task::AtomicWaker;
use futures::StreamExt;
use log::{debug, warn};

use super::common::{
    cancel_frame, collect_step, continuing_error_as_notice, drain_outcome, filter_notice, is_undeclared, notice_outcome, Bound, CollectError,
    CollectStop, DecoderContext, Drained, RoutedItem, SubscriptionItem,
};
use super::{log_cancel_error, StreamDecoder};
use crate::common::deadline::deadline_after;
use crate::messages::Notice;
use crate::transport::common::lock;
use crate::transport::{AsyncInternalSubscription, AsyncMessageBus, SharedTicket};
use crate::Error;

/// Asynchronous subscription for streaming data.
///
/// `Subscription<T>` implements [`futures::Stream`] with
/// `Item = Result<SubscriptionItem<T>, Error>`:
///
/// * `None` — the stream has ended.
/// * `Some(Ok(SubscriptionItem::Data(t)))` — a decoded value.
/// * `Some(Ok(SubscriptionItem::Notice(n)))` — a non-fatal IB notice (a warning
///   code in [`WARNING_CODE_RANGE`](crate::messages::WARNING_CODE_RANGE) or
///   order-cancel code 202) carried on this subscription's `request_id`; the
///   stream stays open.
/// * `Some(Err(e))` — terminal error; subsequent calls return `None`.
///
/// Consume via [`StreamExt`](futures::StreamExt):
///
/// ```no_run
/// # use ibapi::Client;
/// # use ibapi::contracts::Contract;
/// # use ibapi::subscriptions::SubscriptionItem;
/// # use futures::StreamExt;
/// # async fn run() -> Result<(), Box<dyn std::error::Error>> {
/// let client = Client::connect("127.0.0.1:4002", 100).await?;
/// let contract = Contract::stock("AAPL").build();
/// let mut subscription = client.market_data(&contract).subscribe().await?;
///
/// while let Some(item) = subscription.next().await {
///     match item {
///         Ok(SubscriptionItem::Data(tick))   => println!("tick: {tick:?}"),
///         Ok(SubscriptionItem::Notice(n))    => eprintln!("notice: {n}"),
///         Ok(SubscriptionItem::Gap(gap))    => eprintln!("gap: {gap}"),
///         Err(e)                             => { eprintln!("error: {e}"); break; }
///     }
/// }
/// # Ok(()) }
/// ```
///
/// Dropping sends the cancel from a task spawned on the client's runtime, so a
/// subscription may be dropped on any thread, including one with no Tokio
/// runtime. If the client's runtime has shut down, nothing is sent: the
/// connection went with it.
///
/// Clones share the request: dropping a clone only ends that handle, and the
/// request is cancelled when the last clone is dropped. For a shared stream the
/// clones count as one subscription. [`cancel`](Self::cancel) on any clone ends
/// the request for every clone; [`cancel_and_drain`](Self::cancel_and_drain)
/// writes the cancel while the other clones keep reading up to TWS's end.
///
/// When you only care about data, use the [`SubscriptionItemStreamExt::filter_data`]
/// adapter to filter notices (logged at `warn!`):
///
/// ```no_run
/// # use ibapi::subscriptions::SubscriptionItemStreamExt;
/// # use futures::StreamExt;
/// # use ibapi::market_data::realtime::TickTypes;
/// # async fn run(subscription: ibapi::subscriptions::Subscription<TickTypes>) {
/// let mut data = subscription.filter_data();
/// while let Some(result) = data.next().await { /* result: Result<TickTypes, _> */ }
/// # }
/// ```
///
/// Notices that are *not* tied to a specific subscription — connectivity codes
/// 1100/1101/1102, farm-status 2104/2105/2106/2107/2108, etc. — are not delivered
/// here. Subscribe to them via [`Client::notice_stream`](crate::Client::notice_stream)
/// instead.
#[allow(private_bounds)]
#[must_use = "Subscription must be polled (via .next().await or .filter_data()) to receive data; dropping its last clone cancels the request"]
pub struct Subscription<T: StreamDecoder<T>> {
    /// Shared across clones; dropped with the last one, which cancels the
    /// request. Declared first so it drops before `subscription`, as the
    /// cancel always has.
    request: Arc<RequestState<T>>,
    subscription: AsyncInternalSubscription,
    /// Per-clone — this clone's pending poll, registered with `request.stop`.
    waker: Arc<AtomicWaker>,
    /// Per-clone — each clone has its own `BroadcastStream` position, so a terminal event
    /// on one clone must not short-circuit other clones' polls.
    stream_ended: AtomicBool,
    /// Per-clone — the rest of a frame that carried several items
    /// (`StreamDecoder::decode_batch`), yielded before the next frame is read.
    queued: VecDeque<T>,
}

/// Nothing in a subscription is ever pinned in place: `poll_next` works through
/// `&mut Self`. Stated rather than derived because `queued` holds `T` by value,
/// which would make `Unpin` depend on `T`.
impl<T: StreamDecoder<T>> Unpin for Subscription<T> {}

/// What a subscription's clones share: the request's identity and lifecycle
/// flags. Its `Drop` runs once, with the last clone, and cancels the request
/// (#1049).
#[allow(private_bounds)]
struct RequestState<T: StreamDecoder<T>> {
    request_id: Option<i32>,
    order_id: Option<i32>,
    /// Set for shared-channel subscriptions (no request or order id), so the
    /// cancel is routed through the bus's per-type count. Derived from the
    /// internal subscription's cleanup signal, never set by a caller.
    shared: Option<SharedTicket>,
    context: DecoderContext,
    message_bus: Arc<dyn AsyncMessageBus>,
    /// The bus's session generation when the request was sent. A reconnect
    /// ends the request at TWS along with the old session, so once the bus
    /// has moved on there is nothing to cancel.
    session_generation: u64,
    /// Set by `cancel()` and `cancel_and_drain`: the cancel has been handled,
    /// so no other path writes it again.
    cancelled: AtomicBool,
    /// Set by `cancel()` only: each clone yields `Err(Cancelled)` at its next
    /// poll, then ends. Not `cancelled`, which `cancel_and_drain` also sets
    /// while it keeps reading.
    stop: StopSignal,
    /// Set once a snapshot-end sentinel is observed, so drop/cancel skips the
    /// redundant cancel for an already-completed snapshot (mirrors the sync side).
    snapshot_ended: AtomicBool,
    /// Set once any clone decodes an `is_batch_end` item: the initial batch is
    /// in, so `notice_fails_initial_batch` no longer applies.
    batch_ended: AtomicBool,
    /// Set only by the native end marker or an item that ends the request
    /// (`StreamDecoder::ends_request`), not by errors: once any clone has
    /// seen it, TWS has finished the request and there is nothing left to cancel.
    ended_natively: AtomicBool,
    /// The terminal TWS error of a request-id subscription, for
    /// `cancel_and_drain`. Skips the cancel only where the decoder's
    /// `rejection_ends_request` says TWS ended the request too.
    rejected: OnceLock<Notice>,
    /// `fn() -> T` rather than `T`: keeps the struct `Send` and `Sync`
    /// regardless of `T`.
    phantom: PhantomData<fn() -> T>,
}

impl<T: StreamDecoder<T>> Clone for Subscription<T> {
    fn clone(&self) -> Self {
        Self {
            request: self.request.clone(),
            subscription: self.subscription.clone(),
            waker: self.request.stop.waker_slot(),
            // Clone gets a fresh stream_ended — independent BroadcastStream position.
            stream_ended: AtomicBool::new(false),
            // And no batch remainder: the frame it came from was read before the clone.
            queued: VecDeque::new(),
        }
    }
}

#[allow(private_bounds)]
impl<T: StreamDecoder<T>> Subscription<T> {
    /// Create a subscription from an internal subscription. `T` is the decoder:
    /// `poll_next` calls `T::decode_batch`, then `T::decode`, as the sync side does.
    ///
    /// `pub(crate)` because the parameter types (`AsyncInternalSubscription`,
    /// `DecoderContext`) are not part of the public API. External callers
    /// reach subscriptions via the typed builders on `Client`.
    pub(crate) fn new_from_internal(
        internal: AsyncInternalSubscription,
        message_bus: Arc<dyn AsyncMessageBus>,
        request_id: Option<i32>,
        order_id: Option<i32>,
        context: DecoderContext,
    ) -> Self {
        super::common::debug_assert_request_id_routable::<T, T>(request_id);

        let request = Arc::new(RequestState {
            request_id,
            order_id,
            shared: internal.shared_ticket(),
            context,
            session_generation: internal.session(),
            message_bus,
            cancelled: AtomicBool::new(false),
            stop: StopSignal::default(),
            snapshot_ended: AtomicBool::new(false),
            batch_ended: AtomicBool::new(false),
            ended_natively: AtomicBool::new(false),
            rejected: OnceLock::new(),
            phantom: PhantomData,
        });
        Self {
            waker: request.stop.waker_slot(),
            request,
            subscription: internal,
            stream_ended: AtomicBool::new(false),
            queued: VecDeque::new(),
        }
    }

    /// Create a subscription from internal subscription without explicit metadata.
    /// AsyncInternalSubscription's Drop carries the cancel signal, so no id metadata.
    pub(crate) fn new_from_internal_simple(
        internal: AsyncInternalSubscription,
        message_bus: Arc<dyn AsyncMessageBus>,
        context: DecoderContext,
    ) -> Self {
        Self::new_from_internal(internal, message_bus, None, None, context)
    }

    /// Get the request ID associated with this subscription
    pub fn request_id(&self) -> Option<i32> {
        self.request.request_id
    }

    /// Whether the stream has terminated. Set once the stream has yielded its
    /// last item: TWS's end marker (as `None`), an item or notice that ends the
    /// request, a terminal error, or `Err(Error::Cancelled)` after
    /// [`cancel`](Self::cancel); also once the channel closes under it. From
    /// then on it yields `None` without reading. A snapshot's end tick does not
    /// set it, since reads go on after it; the end tick is itself the signal
    /// that a snapshot is complete.
    ///
    /// The flag is per clone: each clone reads the stream at its own position
    /// and starts unterminated.
    ///
    /// Tells a stream that has ended from one with more to come, without
    /// polling it. Also backs the [`FusedStream`] impl, so the subscription works
    /// in `futures::select!` without `.fuse()`.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::prelude::*;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///     let contract = Contract::stock("AAPL").build();
    ///     let mut subscription = client.contract_details(&contract).subscribe().await.expect("request failed");
    ///
    ///     // Read the first few rows, then decide whether to keep the subscription.
    ///     for _ in 0..5 {
    ///         match subscription.next().await {
    ///             Some(item) => println!("{item:?}"),
    ///             None => break,
    ///         }
    ///     }
    ///     if subscription.is_terminated() {
    ///         println!("request complete");
    ///     } else {
    ///         println!("more rows to come");
    ///     }
    /// }
    /// ```
    pub fn is_terminated(&self) -> bool {
        self.stream_ended.load(Ordering::Relaxed)
    }
}

#[allow(private_bounds)]
impl<T: StreamDecoder<T> + Send + 'static> Subscription<T> {
    /// Collects data items into a `Vec`, bounded by a total wall-clock `timeout`.
    ///
    /// Drives the subscription until the first of: the `timeout` elapses, the
    /// stream ends, a snapshot-end sentinel arrives (e.g.
    /// [`TickTypes::SnapshotEnd`](crate::market_data::realtime::TickTypes::SnapshotEnd)),
    /// or a terminal error occurs. Notices are filtered (logged at `warn!`); the
    /// snapshot-end sentinel is not included in the returned `Vec`, but an end
    /// that carries data is, such as
    /// [`HistoricalDataFrame::End`](crate::market_data::historical::HistoricalDataFrame::End).
    /// A [`SubscriptionItem::Gap`] counts as a terminal error: collection stops
    /// at the gap, so the rows have no hole.
    ///
    /// | Outcome | Result |
    /// |---|---|
    /// | `timeout` passed, stream ended, or snapshot end | `Ok(rows)` |
    /// | Terminal error, such as a TWS rejection ([`Error::Notice`]) | `Err(`[`CollectError`](crate::subscriptions::CollectError)`)` with that error and the rows read before it |
    /// | Consumer fell behind and frames were dropped | `Err(CollectError)` with [`Error::Gap`] ([`Gap::Lagged`](crate::subscriptions::Gap::Lagged)) |
    /// | Transport reconnected (`order_update_stream` only) | `Err(CollectError)` with [`Error::Gap`] ([`Gap::Reconnected`](crate::subscriptions::Gap::Reconnected)) |
    ///
    /// This is the one-shot snapshot terminal: combined with
    /// [`MarketDataBuilder::snapshot`](crate::market_data::realtime::MarketDataBuilder::snapshot),
    /// the request returns one round of data ending in a snapshot sentinel, so
    /// `timeout` acts only as a safety bound. Equivalent to
    /// [`collect_until`](Self::collect_until) with a predicate that never fires.
    ///
    /// # Errors
    ///
    /// Returns [`CollectError`](crate::subscriptions::CollectError) when the
    /// stream ends with a terminal error or a gap: its `error` is that error,
    /// its `rows` the items collected before it. `?` in a function returning
    /// [`Error`] converts it to the error and drops the rows.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::prelude::*;
    /// use std::time::Duration;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///     let contract = Contract::stock("AAPL").build();
    ///     let mut subscription = client.market_data(&contract).snapshot().subscribe().await.expect("request failed");
    ///
    ///     match subscription.collect_for(Duration::from_secs(5)).await {
    ///         Ok(ticks) => println!("collected {} ticks", ticks.len()),
    ///         Err(failed) => eprintln!("{}; kept {} ticks", failed.error, failed.rows.len()),
    ///     }
    /// }
    /// ```
    pub async fn collect_for(&mut self, timeout: Duration) -> Result<Vec<T>, CollectError<T>> {
        self.collect_until(timeout, |_| false).await
    }

    /// Collects data items into a `Vec`, stopping early once `stop` is satisfied.
    ///
    /// Like [`collect_for`](Self::collect_for), but after each item is appended
    /// the `stop` predicate is called with the full accumulated slice; returning
    /// `true` ends collection (the triggering item is included). Use it to stop
    /// as soon as the fields of interest are populated, rather than waiting out
    /// the whole `timeout`. The same timeout / stream-end / snapshot-end /
    /// terminal-error bounds as `collect_for` still apply, and `stop` returning
    /// `true` is `Ok(rows)`.
    ///
    /// # Errors
    ///
    /// As [`collect_for`](Self::collect_for):
    /// [`CollectError`](crate::subscriptions::CollectError) with the terminal
    /// error and the rows collected before it.
    ///
    /// A `timeout` past the clock's range (such as `Duration::MAX`) waits without a deadline.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::market_data::realtime::TickTypes;
    /// use ibapi::prelude::*;
    /// use std::time::Duration;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///     let contract = Contract::stock("AAPL").build();
    ///     let mut subscription = client.market_data(&contract).snapshot().subscribe().await.expect("request failed");
    ///
    ///     // Stop as soon as a price tick has arrived.
    ///     let collected = subscription
    ///         .collect_until(Duration::from_secs(5), |ticks| {
    ///             ticks.iter().any(|t| matches!(t, TickTypes::Price(_) | TickTypes::PriceSize(_)))
    ///         })
    ///         .await;
    ///     match collected {
    ///         Ok(ticks) => println!("collected {} ticks", ticks.len()),
    ///         Err(failed) => eprintln!("{}; kept {} ticks", failed.error, failed.rows.len()),
    ///     }
    /// }
    /// ```
    pub async fn collect_until(&mut self, timeout: Duration, stop: impl FnMut(&[T]) -> bool) -> Result<Vec<T>, CollectError<T>> {
        let (rows, stopped) = self.collect_core(Bound::within(timeout), stop).await;
        stopped.into_collected(rows)
    }

    /// Collects every data item until TWS's end marker, or fails once `timeout`
    /// passes.
    ///
    /// For requests that end, such as contract details, where a partial result
    /// is not a result. Unlike [`collect_for`](Self::collect_for), running out
    /// of time is an error, not a shorter `Vec`:
    ///
    /// | Outcome | Result |
    /// |---|---|
    /// | End marker (or snapshot end) | `Ok(rows)` |
    /// | Terminal error, such as a TWS rejection ([`Error::Notice`]) | that error |
    /// | Consumer fell behind and frames were dropped | [`Error::Gap`] with [`Gap::Lagged`](crate::subscriptions::Gap::Lagged) |
    /// | Transport reconnected (`order_update_stream` only) | [`Error::Gap`] with [`Gap::Reconnected`](crate::subscriptions::Gap::Reconnected) |
    /// | Stream closed without the end marker | [`Error::UnexpectedEndOfStream`] |
    /// | `timeout` passed | [`Error::Timeout`]; rows read so far are dropped |
    ///
    /// Notices are logged at `warn!`. A stream with no end marker (market data)
    /// always ends in `Timeout`; use `collect_for` for those.
    ///
    /// After a timeout the request may still be running at TWS. Dropping the
    /// subscription sends TWS's cancel, where the request type has one; to
    /// learn whether the request is over before reusing its id, call
    /// [`cancel_and_drain`](Self::cancel_and_drain).
    ///
    /// A `timeout` past the clock's range (such as `Duration::MAX`) waits without a deadline.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::prelude::*;
    /// use ibapi::Error;
    /// use std::time::Duration;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///     let contract = Contract::stock("AAPL").build();
    ///     let mut subscription = client.contract_details(&contract).subscribe().await.expect("request failed");
    ///
    ///     match subscription.collect_to_end_within(Duration::from_secs(30)).await {
    ///         Ok(details) => println!("{} contracts", details.len()),
    ///         Err(Error::Timeout) => eprintln!("no answer in 30s"), // drop sends the cancel
    ///         Err(e) => eprintln!("request failed: {e}"),
    ///     }
    /// }
    /// ```
    pub async fn collect_to_end_within(&mut self, timeout: Duration) -> Result<Vec<T>, Error> {
        let (rows, stopped) = self.collect_core(Bound::within(timeout), |_| false).await;
        stopped.into_result(rows)
    }

    pub(crate) async fn collect_to_end_before(&mut self, deadline: tokio::time::Instant) -> Result<Vec<T>, Error> {
        let (rows, stopped) = self.collect_core(Bound::At(deadline), |_| false).await;
        stopped.into_result(rows)
    }

    /// Returns the next batch of data items: those that arrive together, closed
    /// by `quiet` without an item or by a batch-end marker.
    ///
    /// For streams that send an initial dump ending in an end marker, then push
    /// updates without one: account summary, account updates, positions and
    /// their multi variants. Each push closes once `quiet` passes without a
    /// row; choose `quiet` longer than the gap between the rows of one push. A
    /// gap longer than `quiet` inside the initial dump splits it: the batch
    /// ending in the marker completes it, so check `batch.last()`.
    ///
    /// On a stream that never pauses for `quiet`, such as market data, a batch
    /// never closes.
    ///
    /// Waits without a time limit until the first item arrives.
    ///
    /// | Outcome | Result |
    /// |---|---|
    /// | Batch-end marker, or a snapshot end that carries data | `Some(Ok(rows))`, the marker last |
    /// | `quiet` passed after a row | `Some(Ok(rows))` |
    /// | Stream ended | `Some(Ok(rows))` if any were read, else `None` |
    /// | Terminal error | `Some(Err(_))`; rows of the partial batch are dropped |
    /// | Consumer fell behind and frames were dropped | `Some(Err(`[`Error::Gap`]`))` with [`Gap::Lagged`](crate::subscriptions::Gap::Lagged); the stream stays open for the next batch, unless it was still skipping an earlier shared reply, which ends it |
    /// | Transport reconnected (`order_update_stream` only) | `Some(Err(`[`Error::Gap`]`))` with [`Gap::Reconnected`](crate::subscriptions::Gap::Reconnected); the stream stays open for the next batch |
    ///
    /// Notices are logged at `warn!`.
    ///
    /// Not cancel-safe: dropping the future, as `tokio::select!` does with
    /// the branches that lose, drops the rows of the partial batch.
    ///
    /// A `quiet` past the clock's range (such as `Duration::MAX`) closes a batch only at its end
    /// marker or the end of the stream.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::prelude::*;
    /// use ibapi::accounts::PositionUpdate;
    /// use std::time::Duration;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///     let mut subscription = client.positions().await.expect("request failed");
    ///
    ///     while let Some(batch) = subscription.next_batch(Duration::from_secs(1)).await {
    ///         let batch = batch.expect("positions error");
    ///         let initial = matches!(batch.last(), Some(PositionUpdate::End));
    ///         println!("{} updates (initial dump: {initial})", batch.len());
    ///     }
    /// }
    /// ```
    pub async fn next_batch(&mut self, quiet: Duration) -> Option<Result<Vec<T>, Error>> {
        let (rows, stopped) = self
            .collect_core(Bound::Idle(quiet), |rows| rows.last().is_some_and(T::is_batch_end))
            .await;
        stopped.into_batch(rows)
    }

    /// Collects every data item until TWS's end marker, with no time bound.
    /// [`collect_to_end_within`](Self::collect_to_end_within) without the
    /// timeout. Not for open-ended subscriptions like market data.
    pub(crate) async fn collect_to_end(&mut self) -> Result<Vec<T>, Error> {
        let (rows, stopped) = self.collect_core(Bound::None, |_| false).await;
        stopped.into_result(rows)
    }

    /// The loop behind every `collect_*` and [`next_batch`](Self::next_batch):
    /// reads until `bound` runs out, the end of the stream, or [`collect_step`]
    /// says to stop.
    async fn collect_core(&mut self, bound: Bound<tokio::time::Instant>, mut stop: impl FnMut(&[T]) -> bool) -> (Vec<T>, CollectStop) {
        let mut rows = Vec::new();
        let mut deadline = match bound {
            Bound::At(deadline) => Some(deadline),
            Bound::None | Bound::Idle(_) => None,
        };
        loop {
            let item = match deadline {
                None => self.next().await,
                // `timeout_at` polls `next()` first, so while items are ready it
                // never looks at the clock; check it here, as sync does.
                Some(deadline) if tokio::time::Instant::now() >= deadline => return (rows, CollectStop::Deadline),
                Some(deadline) => match tokio::time::timeout_at(deadline, self.next()).await {
                    Ok(item) => item,
                    Err(_elapsed) => return (rows, CollectStop::Deadline),
                },
            };
            let Some(item) = item else {
                let stopped = if self.ended_natively() {
                    CollectStop::EndMarker
                } else {
                    CollectStop::Closed
                };
                return (rows, stopped);
            };
            let read = rows.len();
            if let Some(stopped) = collect_step(&mut rows, item, &mut stop, &self.request.context) {
                return (rows, stopped);
            }
            if let Bound::Idle(quiet) = bound {
                if rows.len() > read {
                    deadline = deadline_after(quiet);
                }
            }
        }
    }

    /// Cancel the request and wait, up to `timeout`, for TWS to confirm it
    /// is over, discarding anything that arrives meanwhile.
    ///
    /// Use it when the request id must be known finished before it's reused,
    /// or before the next request under strict pacing. Dropping the
    /// subscription also cancels, but doesn't wait for TWS.
    ///
    /// | Outcome | Meaning |
    /// | --- | --- |
    /// | [`Drained::Ended`] | TWS sent the end marker or a snapshot's end, before or after the cancel. Nothing is written if it had already been read. |
    /// | [`Drained::Rejected`] | TWS answered with an error for the request, before or during the drain. |
    /// | [`Drained::Unconfirmed`] | The timeout elapsed, even while the cancel was still being written, or the stream had already ended with an error on our side (such as [`Error::BufferLimitExceeded`]). Treat the id as possibly live. |
    /// | `Err` | The cancel write failed, or the connection reset or the client shut down meanwhile. TWS's state is unknown. |
    ///
    /// The cancel is written whenever TWS may still be running the request,
    /// after an error on our side too. A successful write means only that the
    /// bytes went out: not that TWS acknowledged the cancel, nor that a pacing
    /// slot is free. The timeout bounds the write as well; if it elapses
    /// first, the write finishes in its own task.
    ///
    /// The cancel is TWS's native one, where the request type has one (contract
    /// details: server 215+); otherwise nothing is written and the drain waits
    /// for a natural end. Observed live (server 225), TWS kept sending contract
    /// details after the cancel: the rest of a prepared 714-row result, then
    /// the end marker; and 8,000+ rows over 150 s of an unfiltered option
    /// query with no end marker yet. So the drain usually waits out the whole
    /// result: size `timeout` for it, and prefer narrow queries. A stream with
    /// no end marker (market data) always ends `Unconfirmed`. Subscriptions
    /// without a request id (shared, order and order-update streams) are cancelled as by
    /// [`cancel`](Self::cancel) and return `Unconfirmed` immediately.
    ///
    /// Dropping the returned future mid-drain is safe: the cancel write runs in
    /// its own task and completes, the subscription drops, and nothing is
    /// written twice. A write that fails once no one is waiting for it, there
    /// or after the timeout, is only logged.
    ///
    /// A `timeout` past the clock's range (such as `Duration::MAX`) drains without a deadline.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::prelude::*;
    /// use std::time::Duration;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///
    ///     let contract = Contract::stock("AAPL").build();
    ///     let mut subscription = client.contract_details(&contract).subscribe().await.expect("request failed");
    ///     let first = subscription.next().await;
    ///     println!("first row: {first:?}");
    ///
    ///     match subscription.cancel_and_drain(Duration::from_secs(10)).await {
    ///         Ok(Drained::Ended) | Ok(Drained::Rejected(_)) => println!("request finished at TWS"),
    ///         Ok(Drained::Unconfirmed) => println!("not confirmed; don't reuse the request slot yet"),
    ///         Err(e) => eprintln!("session error: {e}"),
    ///     }
    /// }
    /// ```
    pub async fn cancel_and_drain(mut self, timeout: Duration) -> Result<Drained, Error> {
        // `None`: a timeout past the clock's range drains without a bound.
        let deadline: Option<tokio::time::Instant> = deadline_after(timeout);
        // A finished snapshot is complete at TWS too; `cancel()` writes nothing for it.
        if self.ended_natively() || self.request.snapshot_ended.load(Ordering::Relaxed) {
            return Ok(Drained::Ended);
        }
        // Settled before this call: TWS answered with an error, or the stream
        // ended with an error on our side, after which nothing more can
        // arrive to confirm TWS's state. The cancel is still written below
        // where one is due, so a failed write reaches the caller.
        let settled = match self.request.rejected.get() {
            Some(notice) => Some(Drained::Rejected(notice.clone())),
            None => self.stream_ended.load(Ordering::Relaxed).then_some(Drained::Unconfirmed),
        };
        if self.request.request_id.is_none() {
            // A stream that already ended leaves its cancel to the drop.
            if settled.is_none() {
                self.cancel().await;
            }
            return Ok(Drained::Unconfirmed);
        }

        // Write the cancel and keep reading: the route stays until the
        // subscription drops, so TWS's end marker can still reach us.
        if !self.write_cancel(deadline).await? {
            return Ok(Drained::Unconfirmed);
        }
        if let Some(outcome) = settled {
            return Ok(outcome);
        }

        loop {
            let item = match deadline {
                Some(deadline) => match tokio::time::timeout_at(deadline, self.next()).await {
                    Ok(item) => item,
                    Err(_elapsed) => return Ok(Drained::Unconfirmed),
                },
                None => self.next().await,
            };
            match item {
                Some(item) => {
                    if let Some(outcome) = drain_outcome(item) {
                        return outcome;
                    }
                    // A snapshot's end finishes the request at TWS; nothing follows it.
                    if self.request.snapshot_ended.load(Ordering::Relaxed) {
                        return Ok(Drained::Ended);
                    }
                }
                None if self.ended_natively() => return Ok(Drained::Ended),
                // The channel closed without an end marker.
                None => return Ok(Drained::Unconfirmed),
            }
        }
    }

    /// Writes the cancel, once, if one is due. `Ok(false)` when `deadline`
    /// passes first. The write runs in its own task, as `Drop`'s does, so
    /// ending the wait early (the deadline, or a dropped future) can't lose
    /// it: `cancelled` is already set. The task logs an error no one is left
    /// to receive.
    async fn write_cancel(&self, deadline: Option<tokio::time::Instant>) -> Result<bool, Error> {
        if self.request.cancelled.swap(true, Ordering::Relaxed) {
            return Ok(true);
        }
        let Some(message) = self.request.pending_cancel(self.request.request_id) else {
            return Ok(true);
        };
        let (result_tx, result_rx) = tokio::sync::oneshot::channel();
        let message_bus = self.request.message_bus.clone();
        self.request.message_bus.runtime_handle().spawn(async move {
            if let Err(Err(e)) = result_tx.send(message_bus.send_message(message).await) {
                log_cancel_error("subscription", &e);
            }
        });
        let sent = match deadline {
            Some(deadline) => tokio::time::timeout_at(deadline, result_rx).await,
            None => Ok(result_rx.await),
        };
        match sent {
            Ok(Ok(result)) => result.map(|()| true),
            // The task was dropped unfinished: the runtime is shutting down.
            Ok(Err(_)) => Err(Error::Shutdown),
            Err(_elapsed) => Ok(false),
        }
    }
}

#[allow(private_bounds)]
impl<T: StreamDecoder<T> + Send + 'static> FusedStream for Subscription<T> {
    fn is_terminated(&self) -> bool {
        Subscription::is_terminated(self)
    }
}

#[allow(private_bounds)]
impl<T: StreamDecoder<T> + Send + 'static> Stream for Subscription<T> {
    type Item = Result<SubscriptionItem<T>, Error>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        // Subscription<T> is `Unpin` (see its impl): BroadcastStream uses
        // ReusableBoxFuture (boxed → Unpin externally), and no field is
        // structurally pinned. Safe to project to &mut Self.
        let this = self.get_mut();

        if this.stream_ended.load(Ordering::Relaxed) {
            return Poll::Ready(None);
        }

        // `cancel()` ends the stream locally, reporting it once per clone.
        // Register before checking, so a `cancel()` between the two still wakes this poll.
        this.waker.register(cx.waker());
        if this.request.stop.is_stopped() {
            this.stream_ended.store(true, Ordering::Relaxed);
            return Poll::Ready(Some(Err(Error::Cancelled)));
        }

        let Subscription {
            request,
            subscription,
            stream_ended,
            queued,
            ..
        } = this;
        let RequestState {
            context,
            batch_ended,
            ended_natively,
            ..
        } = &**request;

        if let Some(val) = queued.pop_front() {
            return Poll::Ready(Some(Ok(request.deliver(val, stream_ended))));
        }
        // Drain the BroadcastStream synchronously while items are ready, so
        // skipped frames don't re-yield to the executor between
        // immediately-available items.
        // Lag is converted to an in-band `RoutedItem::Gap` inside
        // `poll_next_routed` (#779); the Gap arm below delivers it.
        loop {
            let routed = match subscription.poll_next_routed(cx) {
                Poll::Ready(Some(item)) => item,
                Poll::Ready(None) => {
                    // Closed under us: nothing more can arrive, and `FusedStream`
                    // must report it.
                    stream_ended.store(true, Ordering::Relaxed);
                    return Poll::Ready(None);
                }
                Poll::Pending => return Poll::Pending,
            };

            match continuing_error_as_notice::<T>(routed, context) {
                RoutedItem::Response(message) => {
                    if is_undeclared(T::RESPONSE_MESSAGE_IDS, &message) {
                        log::trace!("skipping {:?} — not declared by this subscription's decoder", message.message_type());
                        continue;
                    }
                    if T::END_MESSAGES.contains(&message.message_type()) {
                        stream_ended.store(true, Ordering::Relaxed);
                        ended_natively.store(true, Ordering::Relaxed);
                        return Poll::Ready(None);
                    }
                    let decoded = match T::decode_batch(context, &message) {
                        Some(Ok(items)) => {
                            queued.extend(items);
                            match queued.pop_front() {
                                Some(val) => Ok(val),
                                None => continue,
                            }
                        }
                        Some(Err(err)) => Err(err),
                        None => T::decode(context, &message),
                    };
                    return match decoded {
                        Ok(val) => Poll::Ready(Some(Ok(request.deliver(val, stream_ended)))),
                        Err(err) => {
                            stream_ended.store(true, Ordering::Relaxed);
                            request.note_rejection(&err);
                            Poll::Ready(Some(Err(err)))
                        }
                    };
                }
                RoutedItem::Notice(notice) => {
                    let ends = T::notice_ends_request(&notice);
                    let item = notice_outcome(notice, batch_ended.load(Ordering::Relaxed));
                    // No `note_rejection`: that TWS ended the request is unverified,
                    // so drop still writes the cancel.
                    if item.is_err() {
                        stream_ended.store(true, Ordering::Relaxed);
                    } else if ends {
                        stream_ended.store(true, Ordering::Relaxed);
                        ended_natively.store(true, Ordering::Relaxed);
                    }
                    return Poll::Ready(Some(item));
                }
                RoutedItem::Gap(gap) => return Poll::Ready(Some(Ok(SubscriptionItem::Gap(gap)))),
                RoutedItem::Error(e) => {
                    stream_ended.store(true, Ordering::Relaxed);
                    request.note_rejection(&e);
                    return Poll::Ready(Some(Err(e)));
                }
            }
        }
    }
}

#[allow(private_bounds)]
impl<T: StreamDecoder<T>> Subscription<T> {
    /// Cancel the subscription.
    ///
    /// Writes TWS's cancel unless the request has already finished (end
    /// marker, snapshot end, or a TWS error its type knows ends the request)
    /// or its type has none. Either way the stream stops, for every clone: the
    /// next poll yields `Err(Error::Cancelled)`, frames not yet read are
    /// skipped, and so is the rest of a multi-item frame already read (a
    /// tick-by-tick history replay), and the stream ends. A clone already
    /// waiting in `next()` is woken to yield it. Idempotent.
    ///
    /// The blocking `Subscription::cancel` differs: it yields what was already
    /// queued, the rest of such a frame included, before `Err(Error::Cancelled)`.
    ///
    /// A shared-channel cancel (`positions`, account updates) keeps running if
    /// the caller stops waiting.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::prelude::*;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///     let contract = Contract::stock("AAPL").build();
    ///     let mut subscription = client.realtime_bars(&contract).subscribe().await.expect("request failed");
    ///
    ///     let mut received = 0;
    ///     while let Some(item) = subscription.next().await {
    ///         match item {
    ///             Ok(SubscriptionItem::Data(bar)) => {
    ///                 println!("{bar:?}");
    ///                 received += 1;
    ///                 if received == 10 {
    ///                     subscription.cancel().await;
    ///                 }
    ///             }
    ///             Ok(SubscriptionItem::Notice(n)) => eprintln!("notice: {n}"),
    ///             Ok(SubscriptionItem::Gap(gap)) => eprintln!("gap: {gap}"),
    ///             // After `cancel`: `Error::Cancelled`, then the end.
    ///             Err(e) => eprintln!("ended: {e}"),
    ///         }
    ///     }
    /// }
    /// ```
    pub async fn cancel(&self) {
        // The route itself is released at drop, by liveness.
        let request = &self.request;
        request.stop.stop();

        // One atomic swap, not a load then a store: clones share this flag,
        // and two tasks cancelling at once would otherwise both reach the
        // bus, releasing a shared stream's count twice.
        if request.cancelled.swap(true, Ordering::Relaxed) {
            return;
        }

        let id = request.id();
        let message = request.pending_cancel(id);
        // A shared cancel also releases the stream's count, which later
        // requests of the type depend on, so it runs to completion even when
        // this future is dropped. Other cancels only write the cancel frame.
        if request.shared.is_some() {
            if let Err(e) = request.spawn_cancel(id, message).await {
                warn!("shared subscription cancel task failed: {e}");
            }
            return;
        }
        if let Err(e) = send_cancel(&request.message_bus, id, request.shared, message).await {
            log_cancel_error("subscription", &e);
        }
    }
}

#[allow(private_bounds)]
impl<T: StreamDecoder<T>> Subscription<T> {
    pub(crate) fn session(&self) -> u64 {
        self.request.session_generation
    }

    pub(crate) fn interruption(&self) -> Option<crate::messages::Notice> {
        self.subscription.interruption()
    }

    /// Whether the stream ended with TWS's end marker, as opposed to an
    /// error or a closed channel (both of which also end the stream).
    pub(crate) fn ended_natively(&self) -> bool {
        self.request.ended_natively.load(Ordering::Relaxed)
    }

    /// Whether an item ended the request as a snapshot (`is_snapshot_end`).
    /// Nothing follows it, though the channel stays open and `next` waits.
    pub(crate) fn snapshot_ended(&self) -> bool {
        self.request.snapshot_ended.load(Ordering::Relaxed)
    }
}

#[allow(private_bounds)]
impl<T: StreamDecoder<T>> RequestState<T> {
    fn spawn_cancel(&self, id: Option<i32>, message: Option<Vec<u8>>) -> tokio::task::JoinHandle<()> {
        let message_bus = self.message_bus.clone();
        let shared = self.shared;
        self.message_bus.runtime_handle().spawn(async move {
            if let Err(e) = send_cancel(&message_bus, id, shared, message).await {
                log_cancel_error("subscription", &e);
            }
        })
    }

    /// The id a cancel names: the request id, else the order id.
    fn id(&self) -> Option<i32> {
        self.request_id.or(self.order_id)
    }

    /// Records what a decoded item says about the request, and wraps it.
    /// `stream_ended` is the polling clone's.
    fn deliver(&self, val: T, stream_ended: &AtomicBool) -> SubscriptionItem<T> {
        if val.is_snapshot_end(&self.context) {
            self.snapshot_ended.store(true, Ordering::Relaxed);
        }
        if val.is_batch_end() {
            self.batch_ended.store(true, Ordering::Relaxed);
        }
        if val.ends_request() {
            stream_ended.store(true, Ordering::Relaxed);
            self.ended_natively.store(true, Ordering::Relaxed);
        }
        SubscriptionItem::Data(val)
    }

    /// Records a terminal TWS error for the request. Request-id streams only:
    /// on a shared stream the error may be a request-less one fanned out.
    /// Errors on our side (decode, buffer limit, reset) aren't recorded.
    fn note_rejection(&self, error: &Error) {
        if let (Some(_), Error::Notice(notice)) = (self.request_id, error) {
            let _ = self.rejected.set(notice.clone());
        }
    }

    /// The cancel to write, if any. `None` when the type has none, or once a
    /// request-id stream has seen its end marker or a TWS error its type knows
    /// ends the request, or a snapshot its end, or the request's session has
    /// ended (a reconnect since it was sent): the cancel would name a request
    /// TWS already finished.
    fn pending_cancel(&self, id: Option<i32>) -> Option<Vec<u8>> {
        if self.message_bus.session_generation() != self.session_generation {
            debug!("request {:?} outlived its session: cancel skipped", self.request_id);
            return None;
        }
        if self.request_id.is_some() && self.ended_natively.load(Ordering::Relaxed)
            || self.rejected.get().is_some_and(|notice| T::rejection_ends_request(notice, &self.context))
            || self.snapshot_ended.load(Ordering::Relaxed)
        {
            return None;
        }
        cancel_frame::<T>(&self.context, id)
    }
}

/// The stop `cancel()` sets, shared by a subscription's clones. Setting it
/// wakes every clone's pending poll: an id-routed channel stays open after
/// the cancel, so a clone waiting on it would otherwise wait for a frame
/// that never comes (#1047).
#[derive(Default)]
struct StopSignal {
    stopped: AtomicBool,
    wakers: Mutex<Vec<Weak<AtomicWaker>>>,
}

impl StopSignal {
    /// A waker slot for one clone; dropped with the clone.
    fn waker_slot(&self) -> Arc<AtomicWaker> {
        let waker = Arc::new(AtomicWaker::new());
        let mut wakers = lock(&self.wakers);
        wakers.retain(|w| w.strong_count() > 0);
        wakers.push(Arc::downgrade(&waker));
        waker
    }

    fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }

    fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
        // Wake outside the lock: a waker may run code that registers a clone.
        let wakers: Vec<_> = lock(&self.wakers).iter().filter_map(Weak::upgrade).collect();
        for waker in wakers {
            waker.wake();
        }
    }
}

/// A shared-channel subscription (no id) ends through the bus's per-type
/// count, with or without a cancel message; everything else writes its
/// cancel directly, and has nothing to do without one.
///
/// Four arguments, over the budget: they are exactly what `Drop` moves into
/// its task, and a private helper gains nothing from a struct for them.
async fn send_cancel(
    message_bus: &Arc<dyn AsyncMessageBus>,
    id: Option<i32>,
    shared: Option<SharedTicket>,
    message: Option<Vec<u8>>,
) -> Result<(), Error> {
    match (id, shared, message) {
        (None, Some(ticket), message) => message_bus.cancel_shared_subscription(ticket, message).await,
        (_, _, Some(message)) => message_bus.send_message(message).await,
        (_, _, None) => Ok(()),
    }
}

impl<T: StreamDecoder<T>> Drop for RequestState<T> {
    /// Runs with the last clone: until then, the request is still in use.
    fn drop(&mut self) {
        debug!("dropping async subscription");

        // `cancel()` or `cancel_and_drain` already handled the cancel.
        if *self.cancelled.get_mut() {
            return;
        }

        // Decoders without a cancel message (the `StreamDecoder` default) return
        // `Ok(None)`; a shared subscription still has its count to
        // release, an id-routed one has nothing to do.
        let id = self.id();
        let shared = self.shared;
        let message = self.pending_cancel(id);
        // Nothing to send and no count to release: nothing to spawn.
        if message.is_none() && shared.is_none() {
            return;
        }
        // Drop can't be async; the cancel is spawned on the bus's runtime,
        // which works from any thread, runtime or not.
        self.spawn_cancel(id, message);
    }
}

/// Stream adapter that filters `SubscriptionItem::Notice` items (logging them
/// at `warn!`) from any `Stream<Item = Result<SubscriptionItem<T>, Error>>` and
/// yields the underlying `Result<T, Error>` to the caller.
///
/// Returned by [`SubscriptionItemStreamExt::filter_data`]. Async mirror of the
/// sync `FilterData` iterator adapter.
#[must_use = "streams are lazy and do nothing unless polled"]
pub struct FilterDataStream<S> {
    inner: S,
}

impl<S, T> Stream for FilterDataStream<S>
where
    S: Stream<Item = Result<SubscriptionItem<T>, Error>> + Unpin,
{
    type Item = Result<T, Error>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        loop {
            match Pin::new(&mut self.inner).poll_next(cx) {
                Poll::Ready(Some(item)) => {
                    if let Some(out) = filter_notice(item) {
                        return Poll::Ready(Some(out));
                    }
                    // Filtered Notice; loop and poll again.
                }
                Poll::Ready(None) => return Poll::Ready(None),
                Poll::Pending => return Poll::Pending,
            }
        }
    }
}

/// Extension trait that adds [`filter_data`](SubscriptionItemStreamExt::filter_data)
/// to any stream yielding `Result<SubscriptionItem<T>, Error>`. Async mirror of
/// the sync `SubscriptionItemIterExt`.
///
/// Use it for the data-only flow when consuming a [`Subscription`]:
///
/// ```no_run
/// # use ibapi::subscriptions::{Subscription, SubscriptionItemStreamExt};
/// # use futures::StreamExt;
/// # use ibapi::market_data::realtime::TickTypes;
/// # async fn run(subscription: Subscription<TickTypes>) {
/// let mut data = subscription.filter_data();
/// while let Some(result) = data.next().await { /* result: Result<TickTypes, _> */ }
/// # }
/// ```
pub trait SubscriptionItemStreamExt: Stream + Sized {
    /// Wrap `self` in a [`FilterDataStream`] adapter that drops
    /// `SubscriptionItem::Notice` items (logging them) and yields the
    /// underlying `Result<T, Error>`.
    fn filter_data<T>(self) -> FilterDataStream<Self>
    where
        Self: Stream<Item = Result<SubscriptionItem<T>, Error>>,
    {
        FilterDataStream { inner: self }
    }
}

impl<S: Stream + Sized> SubscriptionItemStreamExt for S {}

#[cfg(all(test, feature = "async"))]
#[path = "async_tests.rs"]
mod tests;
