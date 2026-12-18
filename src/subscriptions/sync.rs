//! Synchronous subscription implementation

use std::collections::VecDeque;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use log::{debug, error, warn};

use super::common::{
    cancel_frame, collect_step, continuing_error_as_notice, debug_assert_request_id_routable, drain_outcome, filter_notice, is_undeclared,
    notice_outcome, Bound, CollectError, CollectStop, DecoderContext, Drained, RoutedItem, SubscriptionItem,
};
use super::{log_cancel_error, StreamDecoder};
use crate::client::ids::RequestId;
use crate::common::deadline::deadline_after;
use crate::errors::Error;
use crate::messages::Notice;
use crate::transport::common::lock;
use crate::transport::{InternalSubscription, MessageBus, SharedTicket};

/// A [Subscription] is a stream of responses returned from TWS. A [Subscription] is normally returned when invoking an API that can return more than one value.
///
/// Each call to [next](Subscription::next), [try_next](Subscription::try_next), or
/// [next_timeout](Subscription::next_timeout) returns
/// `Option<Result<SubscriptionItem<T>, Error>>`:
///
/// * `None` — the stream has ended; from `try_next` and `next_timeout`, also
///   that nothing arrived in time.
/// * `Some(Ok(SubscriptionItem::Data(t)))` — a decoded value.
/// * `Some(Ok(SubscriptionItem::Notice(n)))` — a non-fatal IB notice (a warning
///   code in [`WARNING_CODE_RANGE`](crate::messages::WARNING_CODE_RANGE) or
///   order-cancel code 202) carried on this subscription's `request_id`; the
///   stream stays open.
/// * `Some(Err(e))` — terminal error; subsequent calls return `None`.
///
/// When you only care about data, use [`iter_data`](Subscription::iter_data) (or
/// [`next_data`](Subscription::next_data)) which filters notices for you.
///
/// Notices that are *not* tied to a specific subscription — connectivity codes
/// 1100/1101/1102, farm-status 2104/2105/2106/2107/2108, etc. — are not delivered
/// here. Subscribe to them via [`Client::notice_stream`](crate::client::blocking::Client::notice_stream)
/// instead.
#[allow(private_bounds)]
#[must_use = "Subscription must be iterated (via .next(), .iter_data(), or .into_iter()) to receive data; dropping it cancels the request"]
pub struct Subscription<T: StreamDecoder<T>> {
    context: DecoderContext,
    message_bus: Arc<dyn MessageBus>,
    /// The bus's session generation when the request was sent. A reconnect
    /// ends the request at TWS along with the old session, so once the bus
    /// has moved on there is nothing to cancel.
    session_generation: u64,
    request_id: Option<i32>,
    order_id: Option<i32>,
    shared: Option<SharedTicket>,
    phantom: PhantomData<T>,
    cancelled: AtomicBool,
    snapshot_ended: AtomicBool,
    stream_ended: AtomicBool,
    /// Set once an `is_batch_end` item is decoded: the initial batch is in,
    /// so `notice_fails_initial_batch` no longer applies.
    batch_ended: AtomicBool,
    /// Set only by the native end marker or an item that ends the request
    /// (`StreamDecoder::ends_request`), not by errors: TWS has finished the
    /// request, so there is nothing left to cancel.
    ended_natively: AtomicBool,
    /// The terminal TWS error of a request-id subscription, for
    /// `cancel_and_drain`. Skips the cancel only where the decoder's
    /// `rejection_ends_request` says TWS ended the request too.
    rejected: OnceLock<Notice>,
    /// The rest of a frame that carried several items
    /// (`StreamDecoder::decode_batch`), yielded before the next frame is read.
    queued: Mutex<VecDeque<T>>,
    subscription: InternalSubscription,
}

enum NextAction<T> {
    Return(Option<T>),
    Skip,
}

#[allow(private_bounds)]
impl<T: StreamDecoder<T>> Subscription<T> {
    pub(crate) fn new(message_bus: Arc<dyn MessageBus>, subscription: InternalSubscription, context: DecoderContext) -> Self {
        // Raw from here on: the public accessor and the decoders' cancel
        // messages speak `i32`.
        let request_id = subscription.request_id.map(RequestId::raw);
        let order_id = subscription.order_id.map(|id| id.value());
        let shared = subscription.shared;

        debug_assert_request_id_routable::<T, T>(request_id);

        Subscription {
            context,
            session_generation: subscription.session,
            message_bus,
            request_id,
            order_id,
            shared,
            subscription,
            phantom: PhantomData,
            cancelled: AtomicBool::new(false),
            snapshot_ended: AtomicBool::new(false),
            stream_ended: AtomicBool::new(false),
            batch_ended: AtomicBool::new(false),
            ended_natively: AtomicBool::new(false),
            rejected: OnceLock::new(),
            queued: Mutex::new(VecDeque::new()),
        }
    }

    /// Cancel the subscription.
    ///
    /// Writes TWS's cancel unless the request has already finished (end
    /// marker, snapshot end, or a TWS error its type knows ends the request)
    /// or its type has none. Either way the subscription stops receiving: it
    /// yields what was already queued, the rest of a multi-item frame already
    /// read (a tick-by-tick history replay) included, then
    /// `Err(Error::Cancelled)`, then ends. Idempotent; also called on drop.
    ///
    /// The async `Subscription::cancel` differs: its next poll yields
    /// `Err(Error::Cancelled)` at once and skips the rest of such a frame.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let contract = Contract::stock("AAPL").build();
    /// let subscription = client.realtime_bars(&contract).subscribe().expect("request failed");
    ///
    /// for (i, bar) in subscription.iter_data().enumerate() {
    ///     match bar {
    ///         Ok(bar) => println!("{bar:?}"),
    ///         // After `cancel`, any queued bars, then `Error::Cancelled`, then the end.
    ///         Err(e) => eprintln!("ended: {e}"),
    ///     }
    ///     if i == 9 {
    ///         subscription.cancel();
    ///     }
    /// }
    /// ```
    pub fn cancel(&self) {
        // One atomic swap, not a load then a store: two threads cancelling the
        // same handle would otherwise both reach the bus, and on a shared
        // stream that releases the count twice.
        if self.cancelled.swap(true, Ordering::Relaxed) {
            return;
        }

        if let Some(ticket) = self.shared {
            // The count is released whether or not the type has a cancel message.
            let message = cancel_frame::<T>(&self.context, self.request_id);
            if let Err(e) = self.message_bus.cancel_shared_subscription(ticket, message.as_deref()) {
                log_cancel_error("shared subscription", &e);
            }
        } else if let Some(message) = self.pending_cancel() {
            // Id-routed, while TWS may still be running the request. The write
            // goes whether or not it reaches TWS.
            if let Err(e) = self.message_bus.send_message(&message) {
                log_cancel_error("subscription", &e);
            }
        }
        // Released either way (`order_update_stream`, which has no id, included),
        // so a handle kept after `cancel()` stops collecting frames.
        self.subscription.cancel();
    }

    /// Returns the request ID associated with this subscription.
    pub fn request_id(&self) -> Option<i32> {
        self.request_id
    }

    /// Whether the stream has terminated. Set once a `next`, `try_next` or
    /// `next_timeout` call has yielded the stream's last item: TWS's end marker
    /// (as `None`), an item or notice that ends the request, a terminal error,
    /// or `Err(Error::Cancelled)` after [`cancel`](Self::cancel); from then on
    /// those calls return `None` without reading. A snapshot's end
    /// tick does not set it, since the reads go on after it; the end tick is
    /// itself the signal that a snapshot is complete. Distinguishes between the
    /// `None` that [`try_next`](Self::try_next) and
    /// [`next_timeout`](Self::next_timeout) return at the end and the one they
    /// return while nothing has arrived yet.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    /// use std::time::Duration;
    ///
    /// # fn main() -> Result<(), ibapi::Error> {
    /// let client = Client::connect("127.0.0.1:4002", 100)?;
    /// let contract = Contract::stock("AAPL").build();
    /// let subscription = client.contract_details(&contract).subscribe()?;
    ///
    /// loop {
    ///     match subscription.try_next() {
    ///         Some(Ok(item)) => println!("{item:?}"),
    ///         Some(Err(e)) => { eprintln!("error: {e}"); break; }
    ///         None if subscription.is_terminated() => break,
    ///         None => std::thread::sleep(Duration::from_millis(100)), // nothing yet
    ///     }
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub fn is_terminated(&self) -> bool {
        self.stream_ended.load(Ordering::Relaxed)
    }

    pub(crate) fn session(&self) -> u64 {
        self.session_generation
    }

    pub(crate) fn interruption(&self) -> Option<crate::messages::Notice> {
        self.subscription.interruption()
    }

    /// Whether the stream ended with TWS's end marker, as opposed to an
    /// error or a closed channel (both of which also end iteration).
    pub(crate) fn ended_natively(&self) -> bool {
        self.ended_natively.load(Ordering::Relaxed)
    }

    /// Whether an item ended the request as a snapshot (`is_snapshot_end`).
    /// Nothing follows it, though the channel stays open and `next` waits.
    pub(crate) fn snapshot_ended(&self) -> bool {
        self.snapshot_ended.load(Ordering::Relaxed)
    }

    /// The id a cancel names: the request id, else the order id.
    fn id(&self) -> Option<i32> {
        self.request_id.or(self.order_id)
    }

    /// Records a terminal TWS error for the request. Request-id streams only:
    /// on a shared stream the error may be a request-less one fanned out.
    /// Errors on our side (decode, buffer limit, reset) aren't recorded.
    fn note_rejection(&self, error: &Error) {
        if let (Some(_), Error::Notice(notice)) = (self.request_id, error) {
            let _ = self.rejected.set(notice.clone());
        }
    }

    /// The cancel a subscription that isn't shared writes, if any. `None` when the
    /// type has none, or once the stream has seen its end marker, a TWS error
    /// its type knows ends the request, or snapshot end, or the request's
    /// session has ended (a reconnect since it was sent): the cancel would
    /// name a request TWS already finished.
    fn pending_cancel(&self) -> Option<Vec<u8>> {
        if self.message_bus.session_generation() != self.session_generation {
            debug!("request {:?} outlived its session: cancel skipped", self.request_id);
            return None;
        }
        if self.ended_natively()
            || self.rejected.get().is_some_and(|notice| T::rejection_ends_request(notice, &self.context))
            || self.snapshot_ended.load(Ordering::Relaxed)
        {
            return None;
        }
        cancel_frame::<T>(&self.context, self.id())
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
    /// | [`Drained::Unconfirmed`] | The timeout elapsed, or the stream had already ended with an error on our side (such as [`Error::BufferLimitExceeded`]). Treat the id as possibly live. |
    /// | `Err` | The cancel write failed, or the connection reset or the client shut down meanwhile. TWS's state is unknown. |
    ///
    /// The cancel is written whenever TWS may still be running the request,
    /// after an error on our side too. A successful write means only that the
    /// bytes went out: not that TWS acknowledged the cancel, nor that a pacing
    /// slot is free. The write blocks until the transport takes it and isn't cut
    /// short; `timeout` runs from the call, so the write's time counts against it.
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
    /// A `timeout` past the clock's range (such as `Duration::MAX`) drains without a deadline.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    /// use ibapi::subscriptions::Drained;
    /// use std::time::Duration;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    ///
    /// let contract = Contract::stock("AAPL").build();
    /// let subscription = client.contract_details(&contract).subscribe().expect("request failed");
    /// let first = subscription.next_data();
    /// println!("first row: {first:?}");
    ///
    /// match subscription.cancel_and_drain(Duration::from_secs(10)) {
    ///     Ok(Drained::Ended) | Ok(Drained::Rejected(_)) => println!("request finished at TWS"),
    ///     Ok(Drained::Unconfirmed) => println!("not confirmed; don't reuse the request slot yet"),
    ///     Err(e) => eprintln!("session error: {e}"),
    /// }
    /// ```
    pub fn cancel_and_drain(self, timeout: Duration) -> Result<Drained, Error> {
        // `None`: a timeout past the clock's range drains without a bound.
        let deadline: Option<Instant> = deadline_after(timeout);
        // A finished snapshot is complete at TWS too; `cancel()` writes nothing for it.
        if self.ended_natively() || self.snapshot_ended.load(Ordering::Relaxed) {
            return Ok(Drained::Ended);
        }
        // Settled before this call: TWS answered with an error, or the stream
        // ended with an error on our side, after which nothing more can
        // arrive to confirm TWS's state. The cancel is still written below
        // where one is due, so a failed write reaches the caller.
        let settled = match self.rejected.get() {
            Some(notice) => Some(Drained::Rejected(notice.clone())),
            None => self.stream_ended.load(Ordering::Relaxed).then_some(Drained::Unconfirmed),
        };
        if self.request_id.is_none() {
            // A stream that already ended leaves its cancel to the drop.
            if settled.is_none() {
                self.cancel();
            }
            return Ok(Drained::Unconfirmed);
        }

        // Write the cancel but keep the route: `cancel()` would unregister it
        // (`InternalSubscription::cancel`), and then TWS's end marker could
        // not reach us. The route goes when the subscription drops.
        if !self.cancelled.swap(true, Ordering::Relaxed) {
            if let Some(message) = self.pending_cancel() {
                self.message_bus.send_message(&message)?;
            }
        }
        if let Some(outcome) = settled {
            return Ok(outcome);
        }

        loop {
            let item = match deadline {
                Some(deadline) => {
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    if remaining.is_zero() {
                        return Ok(Drained::Unconfirmed);
                    }
                    self.next_timeout(remaining)
                }
                None => self.next(),
            };
            match item {
                Some(item) => {
                    if let Some(outcome) = drain_outcome(item) {
                        return outcome;
                    }
                    // A snapshot's end finishes the request at TWS; nothing follows it.
                    if self.snapshot_ended.load(Ordering::Relaxed) {
                        return Ok(Drained::Ended);
                    }
                }
                None if self.ended_natively() => return Ok(Drained::Ended),
                // The stream ended without an end marker: nothing more will
                // come. Without a deadline, that is the only `None` `next` gives.
                None if deadline.is_none() || self.stream_ended.load(Ordering::Relaxed) => return Ok(Drained::Unconfirmed),
                // With a deadline, `None` is the timeout; the loop returns
                // `Unconfirmed`. The channel can't close under us: the
                // subscription holds a sender.
                None => {}
            }
        }
    }

    /// Returns the next item, blocking until one is available.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::realtime::GenericTick;
    /// use ibapi::subscriptions::SubscriptionItem;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let contract = Contract::stock("AAPL").build();
    /// let subscription = client.market_data(&contract)
    ///     .generic_ticks([GenericTick::RT_VOLUME])
    ///     .subscribe()
    ///     .expect("market data request failed");
    ///
    /// while let Some(result) = subscription.next() {
    ///     match result {
    ///         Ok(SubscriptionItem::Data(tick))   => println!("tick: {tick:?}"),
    ///         Ok(SubscriptionItem::Notice(n))    => eprintln!("notice: {n}"),
    ///         Ok(SubscriptionItem::Gap(gap))    => eprintln!("gap: {gap}"),
    ///         Err(e)                             => { eprintln!("error: {e}"); break; }
    ///     }
    /// }
    /// ```
    pub fn next(&self) -> Option<Result<SubscriptionItem<T>, Error>> {
        if self.stream_ended.load(Ordering::Relaxed) {
            return None;
        }

        loop {
            if let Some(item) = self.next_queued() {
                return Some(item);
            }
            match self.handle_response(self.subscription.next_routed()) {
                NextAction::Return(val) => return val,
                NextAction::Skip => continue,
            }
        }
    }

    fn handle_response(&self, response: Option<RoutedItem>) -> NextAction<Result<SubscriptionItem<T>, Error>> {
        let response = response.map(|item| continuing_error_as_notice::<T>(item, &self.context));
        match response {
            Some(RoutedItem::Response(message)) if is_undeclared(T::RESPONSE_MESSAGE_IDS, &message) => {
                log::trace!("skipping {:?} — not declared by this subscription's decoder", message.message_type());
                NextAction::Skip
            }
            Some(RoutedItem::Response(message)) if T::END_MESSAGES.contains(&message.message_type()) => {
                self.stream_ended.store(true, Ordering::Relaxed);
                self.ended_natively.store(true, Ordering::Relaxed);
                NextAction::Return(None)
            }
            Some(RoutedItem::Response(message)) => match T::decode_batch(&self.context, &message) {
                Some(Ok(items)) => {
                    lock(&self.queued).extend(items);
                    NextAction::Skip
                }
                Some(Err(err)) => self.decode_failed(err),
                None => match T::decode(&self.context, &message) {
                    Ok(val) => NextAction::Return(Some(Ok(self.deliver(val)))),
                    Err(err) => self.decode_failed(err),
                },
            },
            Some(RoutedItem::Notice(notice)) => {
                let ends = T::notice_ends_request(&notice);
                let item = notice_outcome(notice, self.batch_ended.load(Ordering::Relaxed));
                // No `note_rejection`: that TWS ended the request is unverified,
                // so drop still writes the cancel.
                if item.is_err() {
                    self.stream_ended.store(true, Ordering::Relaxed);
                } else if ends {
                    self.stream_ended.store(true, Ordering::Relaxed);
                    self.ended_natively.store(true, Ordering::Relaxed);
                }
                NextAction::Return(Some(item))
            }
            Some(RoutedItem::Gap(gap)) => NextAction::Return(Some(Ok(SubscriptionItem::Gap(gap)))),
            Some(RoutedItem::Error(e)) => {
                self.stream_ended.store(true, Ordering::Relaxed);
                self.note_rejection(&e);
                NextAction::Return(Some(Err(e)))
            }
            None => NextAction::Return(None),
        }
    }

    /// Records what a decoded item says about the request, and wraps it.
    fn deliver(&self, val: T) -> SubscriptionItem<T> {
        if val.is_snapshot_end(&self.context) {
            self.snapshot_ended.store(true, Ordering::Relaxed);
        }
        if val.is_batch_end() {
            self.batch_ended.store(true, Ordering::Relaxed);
        }
        if val.ends_request() {
            self.stream_ended.store(true, Ordering::Relaxed);
            self.ended_natively.store(true, Ordering::Relaxed);
        }
        SubscriptionItem::Data(val)
    }

    fn decode_failed(&self, err: Error) -> NextAction<Result<SubscriptionItem<T>, Error>> {
        match &err {
            Error::Notice(n) => warn!("subscription terminated by TWS error {n}"),
            _ => error!("error decoding message: {err}"),
        }
        self.stream_ended.store(true, Ordering::Relaxed);
        self.note_rejection(&err);
        NextAction::Return(Some(Err(err)))
    }

    /// The next item left from a batch frame, ahead of any frame not yet read.
    fn next_queued(&self) -> Option<Result<SubscriptionItem<T>, Error>> {
        let val = lock(&self.queued).pop_front()?;
        Some(Ok(self.deliver(val)))
    }

    /// Returns the next item without blocking.
    ///
    /// Same `SubscriptionItem<T>` shape as [`next`](Self::next): `Data`, `Notice`,
    /// or terminal error. Use [`try_iter_data`](Self::try_iter_data) when notices
    /// should be filtered.
    ///
    /// `None` means either that no item is queued *right now* or that the
    /// stream ended; [`is_terminated`](Self::is_terminated) distinguishes
    /// between the two.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    /// use ibapi::subscriptions::SubscriptionItem;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let contract = Contract::stock("AAPL").build();
    /// let subscription = client.realtime_bars(&contract).subscribe().expect("request failed");
    ///
    /// loop {
    ///     match subscription.try_next() {
    ///         Some(Ok(SubscriptionItem::Data(bar))) => println!("{bar:?}"),
    ///         Some(Ok(SubscriptionItem::Notice(n))) => eprintln!("notice: {n}"),
    ///         Some(Ok(SubscriptionItem::Gap(gap))) => eprintln!("gap: {gap}"),
    ///         Some(Err(e)) => { eprintln!("error: {e}"); break; }
    ///         None if subscription.is_terminated() => break,
    ///         None => std::thread::sleep(std::time::Duration::from_millis(100)), // other work
    ///     }
    /// }
    /// ```
    pub fn try_next(&self) -> Option<Result<SubscriptionItem<T>, Error>> {
        if self.stream_ended.load(Ordering::Relaxed) {
            return None;
        }
        loop {
            if let Some(item) = self.next_queued() {
                return Some(item);
            }
            match self.handle_response(self.subscription.try_next_routed()) {
                NextAction::Return(val) => return val,
                NextAction::Skip => continue,
            }
        }
    }

    /// Returns the next item, blocking up to `timeout`.
    ///
    /// Same `SubscriptionItem<T>` shape as [`next`](Self::next): `Data`, `Notice`,
    /// or terminal error. Use [`timeout_iter_data`](Self::timeout_iter_data) when
    /// you want notices filtered.
    ///
    /// `None` means either that `timeout` passed or that the stream ended;
    /// [`is_terminated`](Self::is_terminated) distinguishes between the two.
    /// Terminal errors, a TWS rejection included, come as `Some(Err(_))`. To
    /// collect a whole result within a time bound, use
    /// [`collect_to_end_within`](Self::collect_to_end_within).
    ///
    /// A `timeout` past the clock's range (such as `Duration::MAX`) waits like `next`.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    /// use ibapi::subscriptions::SubscriptionItem;
    /// use std::time::Duration;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let contract = Contract::stock("AAPL").build();
    /// let subscription = client.realtime_bars(&contract).subscribe().expect("request failed");
    ///
    /// loop {
    ///     match subscription.next_timeout(Duration::from_secs(10)) {
    ///         Some(Ok(SubscriptionItem::Data(bar))) => println!("{bar:?}"),
    ///         Some(Ok(SubscriptionItem::Notice(n))) => eprintln!("notice: {n}"),
    ///         Some(Ok(SubscriptionItem::Gap(gap))) => eprintln!("gap: {gap}"),
    ///         Some(Err(e)) => { eprintln!("error: {e}"); break; }
    ///         None if subscription.is_terminated() => break,
    ///         None => eprintln!("no bar in 10s"),
    ///     }
    /// }
    /// ```
    pub fn next_timeout(&self, timeout: Duration) -> Option<Result<SubscriptionItem<T>, Error>> {
        if self.stream_ended.load(Ordering::Relaxed) {
            return None;
        }
        match deadline_after(timeout) {
            Some(deadline) => self.next_before(deadline),
            // A timeout past the clock's range waits without a bound.
            None => self.next(),
        }
    }

    pub(crate) fn next_before(&self, deadline: Instant) -> Option<Result<SubscriptionItem<T>, Error>> {
        loop {
            if let Some(item) = self.next_queued() {
                return Some(item);
            }
            if self.stream_ended.load(Ordering::Relaxed) || Instant::now() >= deadline {
                return None;
            }
            match self.handle_response(self.subscription.next_before_routed(deadline)) {
                NextAction::Return(val) => return val,
                NextAction::Skip => continue,
            }
        }
    }

    /// Convenience: blocking `next` that filters out notices and yields just data.
    /// Equivalent to `iter_data().next()`. Filtered notices are logged at `warn!`.
    /// Use [`next`](Self::next) instead if you want to observe `Notice` items.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let contract = Contract::stock("AAPL").build();
    /// let subscription = client.realtime_bars(&contract).subscribe().expect("request failed");
    ///
    /// match subscription.next_data() {
    ///     Some(Ok(bar)) => println!("first bar: {bar:?}"),
    ///     Some(Err(e)) => eprintln!("error: {e}"),
    ///     None => eprintln!("stream ended before a bar"),
    /// }
    /// ```
    pub fn next_data(&self) -> Option<Result<T, Error>> {
        self.iter_data().next()
    }

    /// Blocking iterator yielding `Result<SubscriptionItem<T>, Error>` — both
    /// `Data` and `Notice` arms surface to the caller. Use
    /// [`iter_data`](Subscription::iter_data) when you only want data.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    /// use ibapi::subscriptions::SubscriptionItem;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let contract = Contract::stock("AAPL").build();
    /// let subscription = client.realtime_bars(&contract).subscribe().expect("request failed");
    ///
    /// for item in subscription.iter() {
    ///     match item {
    ///         Ok(SubscriptionItem::Data(bar)) => println!("{bar:?}"),
    ///         Ok(SubscriptionItem::Notice(n)) => eprintln!("notice: {n}"),
    ///         Ok(SubscriptionItem::Gap(gap)) => eprintln!("gap: {gap}"),
    ///         Err(e) => { eprintln!("error: {e}"); break; }
    ///     }
    /// }
    /// ```
    pub fn iter(&self) -> SubscriptionIter<'_, T> {
        SubscriptionIter { subscription: self }
    }

    /// Non-blocking iterator. Same `SubscriptionItem<T>` shape as [`iter`](Self::iter)
    /// (see [`try_iter_data`](Self::try_iter_data) for the data-only variant).
    /// Returns `None` immediately when nothing is queued, and once the stream
    /// has ended; [`is_terminated`](Self::is_terminated) distinguishes between
    /// the two.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    /// use ibapi::subscriptions::SubscriptionItem;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let contract = Contract::stock("AAPL").build();
    /// let subscription = client.realtime_bars(&contract).subscribe().expect("request failed");
    ///
    /// while !subscription.is_terminated() {
    ///     // Drain what has arrived, then do other work.
    ///     for item in subscription.try_iter() {
    ///         match item {
    ///             Ok(SubscriptionItem::Data(bar)) => println!("{bar:?}"),
    ///             Ok(SubscriptionItem::Notice(n)) => eprintln!("notice: {n}"),
    ///             Ok(SubscriptionItem::Gap(gap)) => eprintln!("gap: {gap}"),
    ///             Err(e) => eprintln!("error: {e}"),
    ///         }
    ///     }
    ///     std::thread::sleep(std::time::Duration::from_secs(1));
    /// }
    /// ```
    pub fn try_iter(&self) -> SubscriptionTryIter<'_, T> {
        SubscriptionTryIter { subscription: self }
    }

    /// Iterator that waits up to `timeout` for each item. Same
    /// `SubscriptionItem<T>` shape as [`iter`](Self::iter); see
    /// [`timeout_iter_data`](Self::timeout_iter_data) for the data-only variant.
    /// Returns `None` when `timeout` passes, and once the stream has ended;
    /// [`is_terminated`](Self::is_terminated) distinguishes between the two.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    /// use ibapi::subscriptions::SubscriptionItem;
    /// use std::time::Duration;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let contract = Contract::stock("AAPL").build();
    /// let subscription = client.realtime_bars(&contract).subscribe().expect("request failed");
    ///
    /// // Stops at the first 10-second silence.
    /// for item in subscription.timeout_iter(Duration::from_secs(10)) {
    ///     match item {
    ///         Ok(SubscriptionItem::Data(bar)) => println!("{bar:?}"),
    ///         Ok(SubscriptionItem::Notice(n)) => eprintln!("notice: {n}"),
    ///         Ok(SubscriptionItem::Gap(gap)) => eprintln!("gap: {gap}"),
    ///         Err(e) => { eprintln!("error: {e}"); break; }
    ///     }
    /// }
    /// ```
    pub fn timeout_iter(&self, timeout: Duration) -> SubscriptionTimeoutIter<'_, T> {
        SubscriptionTimeoutIter { subscription: self, timeout }
    }

    /// Blocking iterator that filters notices and yields `Result<T, Error>`.
    /// Notices are logged at `warn!` level.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let contract = Contract::stock("AAPL").build();
    /// let subscription = client.realtime_bars(&contract).subscribe().expect("request failed");
    ///
    /// for bar in subscription.iter_data() {
    ///     match bar {
    ///         Ok(bar) => println!("{bar:?}"),
    ///         Err(e) => { eprintln!("error: {e}"); break; }
    ///     }
    /// }
    /// ```
    pub fn iter_data(&self) -> FilterData<SubscriptionIter<'_, T>> {
        self.iter().filter_data()
    }

    /// Non-blocking data iterator (notices filtered). Returns `None` immediately
    /// when nothing is queued, and once the stream has ended;
    /// [`is_terminated`](Self::is_terminated) distinguishes between the two.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let contract = Contract::stock("AAPL").build();
    /// let subscription = client.realtime_bars(&contract).subscribe().expect("request failed");
    ///
    /// while !subscription.is_terminated() {
    ///     for bar in subscription.try_iter_data() {
    ///         match bar {
    ///             Ok(bar) => println!("{bar:?}"),
    ///             Err(e) => eprintln!("error: {e}"),
    ///         }
    ///     }
    ///     std::thread::sleep(std::time::Duration::from_secs(1));
    /// }
    /// ```
    pub fn try_iter_data(&self) -> FilterData<SubscriptionTryIter<'_, T>> {
        self.try_iter().filter_data()
    }

    /// Timeout-bounded data iterator (notices filtered). Returns `None` when
    /// `timeout` passes, and once the stream has ended;
    /// [`is_terminated`](Self::is_terminated) distinguishes between the two.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    /// use std::time::Duration;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let contract = Contract::stock("AAPL").build();
    /// let subscription = client.realtime_bars(&contract).subscribe().expect("request failed");
    ///
    /// for bar in subscription.timeout_iter_data(Duration::from_secs(10)) {
    ///     match bar {
    ///         Ok(bar) => println!("{bar:?}"),
    ///         Err(e) => { eprintln!("error: {e}"); break; }
    ///     }
    /// }
    /// ```
    pub fn timeout_iter_data(&self, timeout: Duration) -> FilterData<SubscriptionTimeoutIter<'_, T>> {
        self.timeout_iter(timeout).filter_data()
    }

    /// Collects data items into a `Vec`, bounded by a total wall-clock `timeout`.
    ///
    /// Drives the subscription until the first of: the `timeout` elapses, the
    /// stream ends, a snapshot-end sentinel arrives (e.g.
    /// [`TickTypes::SnapshotEnd`](crate::market_data::realtime::TickTypes::SnapshotEnd)),
    /// or a terminal error occurs (a [`Gap`](crate::subscriptions::Gap) counts
    /// as one). Notices are filtered (logged at `warn!`); the
    /// snapshot-end sentinel is not included in the returned `Vec`, but an end
    /// that carries data is, such as
    /// [`HistoricalDataFrame::End`](crate::market_data::historical::HistoricalDataFrame::End).
    ///
    /// | Outcome | Result |
    /// |---|---|
    /// | `timeout` passed, stream ended, or snapshot end | `Ok(rows)` |
    /// | Terminal error, such as a TWS rejection ([`Error::Notice`]) | `Err(`[`CollectError`](crate::subscriptions::CollectError)`)` with that error and the rows read before it |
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
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    /// use std::time::Duration;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let contract = Contract::stock("AAPL").build();
    /// let subscription = client.market_data(&contract).snapshot().subscribe().expect("request failed");
    ///
    /// match subscription.collect_for(Duration::from_secs(5)) {
    ///     Ok(ticks) => println!("collected {} ticks", ticks.len()),
    ///     Err(failed) => eprintln!("{}; kept {} ticks", failed.error, failed.rows.len()),
    /// }
    /// ```
    pub fn collect_for(&self, timeout: Duration) -> Result<Vec<T>, CollectError<T>> {
        self.collect_until(timeout, |_| false)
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
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::realtime::TickTypes;
    /// use std::time::Duration;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let contract = Contract::stock("AAPL").build();
    /// let subscription = client.market_data(&contract).snapshot().subscribe().expect("request failed");
    ///
    /// // Stop as soon as a price tick has arrived.
    /// let collected = subscription.collect_until(Duration::from_secs(5), |ticks| {
    ///     ticks.iter().any(|t| matches!(t, TickTypes::Price(_) | TickTypes::PriceSize(_)))
    /// });
    /// match collected {
    ///     Ok(ticks) => println!("collected {} ticks", ticks.len()),
    ///     Err(failed) => eprintln!("{}; kept {} ticks", failed.error, failed.rows.len()),
    /// }
    /// ```
    pub fn collect_until(&self, timeout: Duration, stop: impl FnMut(&[T]) -> bool) -> Result<Vec<T>, CollectError<T>> {
        let (rows, stopped) = self.collect_core(Bound::within(timeout), stop);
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
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    /// use ibapi::Error;
    /// use std::time::Duration;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let contract = Contract::stock("AAPL").build();
    /// let subscription = client.contract_details(&contract).subscribe().expect("request failed");
    ///
    /// match subscription.collect_to_end_within(Duration::from_secs(30)) {
    ///     Ok(details) => println!("{} contracts", details.len()),
    ///     Err(Error::Timeout) => eprintln!("no answer in 30s"), // drop sends the cancel
    ///     Err(e) => eprintln!("request failed: {e}"),
    /// }
    /// ```
    pub fn collect_to_end_within(&self, timeout: Duration) -> Result<Vec<T>, Error> {
        let (rows, stopped) = self.collect_core(Bound::within(timeout), |_| false);
        stopped.into_result(rows)
    }

    pub(crate) fn collect_to_end_before(&self, deadline: Instant) -> Result<Vec<T>, Error> {
        let (rows, stopped) = self.collect_core(Bound::At(deadline), |_| false);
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
    /// Blocks without a time limit until the first item arrives.
    ///
    /// | Outcome | Result |
    /// |---|---|
    /// | Batch-end marker, or a snapshot end that carries data | `Some(Ok(rows))`, the marker last |
    /// | `quiet` passed after a row | `Some(Ok(rows))` |
    /// | Stream ended | `Some(Ok(rows))` if any were read, else `None` |
    /// | Terminal error | `Some(Err(_))`; rows of the partial batch are dropped |
    /// | Transport reconnected (`order_update_stream` only) | `Some(Err(`[`Error::Gap`]`))` with [`Gap::Reconnected`](crate::subscriptions::Gap::Reconnected); the stream stays open for the next batch |
    ///
    /// Notices are logged at `warn!`.
    ///
    /// A `quiet` past the clock's range (such as `Duration::MAX`) closes a batch only at its end
    /// marker or the end of the stream.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::accounts::PositionUpdate;
    /// use std::time::Duration;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let subscription = client.positions().expect("request failed");
    ///
    /// while let Some(batch) = subscription.next_batch(Duration::from_secs(1)) {
    ///     let batch = batch.expect("positions error");
    ///     let initial = matches!(batch.last(), Some(PositionUpdate::End));
    ///     println!("{} updates (initial dump: {initial})", batch.len());
    /// }
    /// ```
    pub fn next_batch(&self, quiet: Duration) -> Option<Result<Vec<T>, Error>> {
        let (rows, stopped) = self.collect_core(Bound::Idle(quiet), |rows| rows.last().is_some_and(T::is_batch_end));
        stopped.into_batch(rows)
    }

    /// Collects every data item until TWS's end marker, with no time bound.
    /// [`collect_to_end_within`](Self::collect_to_end_within) without the
    /// timeout. Not for open-ended subscriptions like market data.
    pub(crate) fn collect_to_end(&self) -> Result<Vec<T>, Error> {
        let (rows, stopped) = self.collect_core(Bound::None, |_| false);
        stopped.into_result(rows)
    }

    /// The loop behind every `collect_*` and [`next_batch`](Self::next_batch):
    /// reads until `bound` runs out, the end of the stream, or [`collect_step`]
    /// says to stop.
    fn collect_core(&self, bound: Bound<Instant>, mut stop: impl FnMut(&[T]) -> bool) -> (Vec<T>, CollectStop) {
        let mut rows = Vec::new();
        let mut deadline = match bound {
            Bound::At(deadline) => Some(deadline),
            Bound::None | Bound::Idle(_) => None,
        };
        loop {
            let item = match deadline {
                None => self.next(),
                Some(deadline) => {
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    if remaining.is_zero() {
                        return (rows, CollectStop::Deadline);
                    }
                    self.next_timeout(remaining)
                }
            };
            let Some(item) = item else {
                // `next_timeout` returns `None` for a timeout and for a closed
                // channel; only a timeout waits until the deadline.
                let stopped = if self.ended_natively() {
                    CollectStop::EndMarker
                } else if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                    CollectStop::Deadline
                } else {
                    CollectStop::Closed
                };
                return (rows, stopped);
            };
            let read = rows.len();
            if let Some(stopped) = collect_step(&mut rows, item, &mut stop, &self.context) {
                return (rows, stopped);
            }
            if let Bound::Idle(quiet) = bound {
                if rows.len() > read {
                    deadline = deadline_after(quiet);
                }
            }
        }
    }
}

impl<T: StreamDecoder<T>> Drop for Subscription<T> {
    /// Cancel subscription on drop
    fn drop(&mut self) {
        debug!("dropping subscription");
        self.cancel();
    }
}

/// Adapter that filters `SubscriptionItem::Notice` items (logging them at `warn!`)
/// from any `Iterator<Item = Result<SubscriptionItem<T>, Error>>` and yields the
/// underlying `Result<T, Error>` to the caller.
///
/// Returned by [`SubscriptionItemIterExt::filter_data`].
#[must_use = "iterator adapters are lazy and do nothing unless consumed"]
pub struct FilterData<I> {
    inner: I,
}

impl<I, T> Iterator for FilterData<I>
where
    I: Iterator<Item = Result<SubscriptionItem<T>, Error>>,
{
    type Item = Result<T, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(out) = filter_notice(self.inner.next()?) {
                return Some(out);
            }
        }
    }
}

/// Extension trait that adds [`filter_data`](SubscriptionItemIterExt::filter_data)
/// to any iterator yielding `Result<SubscriptionItem<T>, Error>`. Use it to compose
/// the data-only flow with iterator combinators that the built-in
/// [`iter_data`](Subscription::iter_data) family doesn't already cover, e.g.
/// `subscription.iter().take(10).filter_data()`.
pub trait SubscriptionItemIterExt: Iterator + Sized {
    /// Wrap `self` in a [`FilterData`] adapter that drops `SubscriptionItem::Notice`
    /// items (logging them) and yields the underlying `Result<T, Error>`.
    fn filter_data<T>(self) -> FilterData<Self>
    where
        Self: Iterator<Item = Result<SubscriptionItem<T>, Error>>,
    {
        FilterData { inner: self }
    }
}

impl<I: Iterator> SubscriptionItemIterExt for I {}

/// Blocking iterator over `Result<SubscriptionItem<T>, Error>`.
#[allow(private_bounds)]
#[must_use = "iterators are lazy and do nothing unless consumed"]
pub struct SubscriptionIter<'a, T: StreamDecoder<T>> {
    subscription: &'a Subscription<T>,
}

impl<T: StreamDecoder<T>> Iterator for SubscriptionIter<'_, T> {
    type Item = Result<SubscriptionItem<T>, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        self.subscription.next()
    }
}

impl<'a, T: StreamDecoder<T>> IntoIterator for &'a Subscription<T> {
    type Item = Result<SubscriptionItem<T>, Error>;
    type IntoIter = SubscriptionIter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// Owned blocking iterator over `Result<SubscriptionItem<T>, Error>`.
#[allow(private_bounds)]
#[must_use = "iterators are lazy and do nothing unless consumed"]
pub struct SubscriptionOwnedIter<T: StreamDecoder<T>> {
    subscription: Subscription<T>,
}

impl<T: StreamDecoder<T>> Iterator for SubscriptionOwnedIter<T> {
    type Item = Result<SubscriptionItem<T>, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        self.subscription.next()
    }
}

impl<T: StreamDecoder<T>> IntoIterator for Subscription<T> {
    type Item = Result<SubscriptionItem<T>, Error>;
    type IntoIter = SubscriptionOwnedIter<T>;

    fn into_iter(self) -> Self::IntoIter {
        SubscriptionOwnedIter { subscription: self }
    }
}

/// Non-blocking iterator.
#[allow(private_bounds)]
#[must_use = "iterators are lazy and do nothing unless consumed"]
pub struct SubscriptionTryIter<'a, T: StreamDecoder<T>> {
    subscription: &'a Subscription<T>,
}

impl<T: StreamDecoder<T>> Iterator for SubscriptionTryIter<'_, T> {
    type Item = Result<SubscriptionItem<T>, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        self.subscription.try_next()
    }
}

/// Timeout-bounded iterator.
#[allow(private_bounds)]
#[must_use = "iterators are lazy and do nothing unless consumed"]
pub struct SubscriptionTimeoutIter<'a, T: StreamDecoder<T>> {
    subscription: &'a Subscription<T>,
    timeout: Duration,
}

impl<T: StreamDecoder<T>> Iterator for SubscriptionTimeoutIter<'_, T> {
    type Item = Result<SubscriptionItem<T>, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        self.subscription.next_timeout(self.timeout)
    }
}

#[cfg(all(test, feature = "sync"))]
#[path = "sync_tests.rs"]
mod tests;
