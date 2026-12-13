//! Common utilities for subscription processing

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::accounts::AccountId;
use crate::errors::Error;
use crate::messages::{IncomingMessages, Notice, OutgoingMessages, ResponseMessage};

/// An item yielded by a [`Subscription`](crate::subscriptions::Subscription).
///
/// Subscriptions yield `Result<SubscriptionItem<T>, Error>` items. `Data(T)` is
/// the decoded payload; `Notice` is a non-fatal IB notice (warning codes in
/// [`WARNING_CODE_RANGE`](crate::messages::WARNING_CODE_RANGE)) bound to this
/// subscription — the stream stays open; `Gap` says the client lost items
/// from this stream. Use the
/// `filter_data` adapter on the `Subscription` (sync: via `SubscriptionItemIterExt`;
/// async: via `SubscriptionItemStreamExt`) when you only care about data and
/// want notices and gaps logged automatically.
///
/// # Examples
///
/// ```
/// use ibapi::subscriptions::{Gap, SubscriptionItem};
///
/// fn handle(item: SubscriptionItem<f64>) {
///     match item {
///         SubscriptionItem::Data(price) => println!("price: {price}"),
///         SubscriptionItem::Notice(notice) => println!("notice: {notice}"),
///         SubscriptionItem::Gap(Gap::Reconnected) => println!("reconnected: resync"),
///         SubscriptionItem::Gap(Gap::Lagged { skipped }) => println!("{skipped} frames lost: resync"),
///         SubscriptionItem::Gap(Gap::LiveUpdatesLost) => println!("request reopened: replace its bars"),
///         // `Gap` is non-exhaustive: any later cause also calls for a resync.
///         SubscriptionItem::Gap(_) => println!("items missing: resync"),
///     }
/// }
/// # handle(SubscriptionItem::Gap(Gap::Reconnected));
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SubscriptionItem<T> {
    /// A successfully decoded payload from the subscription stream.
    Data(T),
    /// A non-fatal IB notice bound to this subscription: warnings
    /// ([`WARNING_CODE_RANGE`](crate::messages::WARNING_CODE_RANGE)),
    /// warning-form order messages (code 399), data advisories
    /// ([`DATA_ADVISORY_CODES`](crate::messages::DATA_ADVISORY_CODES)), and —
    /// on the order-update stream — order-bound errors. Receiving a notice does
    /// not terminate the stream.
    Notice(Notice),
    /// Items are missing from this stream: the client dropped them, or a
    /// reconnect started a new session. TWS sends nothing for it. The stream
    /// stays open; state built from earlier items may be stale.
    Gap(Gap),
}

impl<T> SubscriptionItem<T> {
    /// Returns the inner data value, dropping notices and gaps. Pure conversion — no side effects.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::subscriptions::SubscriptionItem;
    ///
    /// assert_eq!(SubscriptionItem::Data(42).into_data(), Some(42));
    /// ```
    pub fn into_data(self) -> Option<T> {
        match self {
            SubscriptionItem::Data(t) => Some(t),
            SubscriptionItem::Notice(_) | SubscriptionItem::Gap(_) => None,
        }
    }
}

/// Why items are missing from a stream. Raised by this client, never by TWS.
///
/// Yielded in-band as [`SubscriptionItem::Gap`]. Readers that assemble a
/// complete result (`collect_to_end_within`, `next_batch` and what is built on
/// them) fail with [`Error::Gap`] instead, since the rows would be incomplete;
/// `collect_for` and `collect_until` stop at the gap and return it in a
/// [`CollectError`] with the rows read before it. Either way, treat state
/// built from earlier items as stale and resync it.
///
/// `#[non_exhaustive]`: every gap calls for the same resync, so a `match`
/// handles the causes it reports on and resyncs in a `_` arm.
///
/// # Examples
///
/// ```
/// use ibapi::subscriptions::Gap;
///
/// let gap = Gap::Lagged { skipped: 3 };
/// assert_eq!(gap.to_string(), "fell behind; 3 frames dropped");
///
/// let resync_reason = match gap {
///     Gap::Lagged { skipped } => format!("{skipped} frames dropped"),
///     Gap::Reconnected => "reconnected".to_string(),
///     _ => "gap".to_string(),
/// };
/// assert_eq!(resync_reason, "3 frames dropped");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Gap {
    /// The consumer fell behind its channel, which evicted `skipped` frames.
    /// Async only: the sync transport's queues are unbounded.
    ///
    /// On market data and other non-order streams this is lossy by design
    /// (freshness beats completeness, and the next tick corrects it); raise
    /// `ClientBuilder::channel_capacity` or consume faster. On order streams
    /// (`place_order`, `cancel_order`, `exercise_options`, `executions`,
    /// `order_update_stream`, the open/completed-order streams) order state
    /// was lost and the client logs it as
    /// an error: resync with `open_orders()` / `executions()` before acting
    /// on recorded state.
    Lagged {
        /// How many frames the channel evicted.
        skipped: u64,
    },
    /// The transport reconnected: a new session whose server-side state
    /// started empty. `Client::resubscribing` yields it before the first item
    /// of each subscription it reopens, and `order_update_stream`, which
    /// survives the reconnect, yields it once the new session is live.
    Reconnected,
    /// TWS ended a historical bar request with live updates with error 10182
    /// ([`LIVE_UPDATES_DISCONNECTED_CODE`](crate::notices::LIVE_UPDATES_DISCONNECTED_CODE))
    /// when its HMDS farm broke, while the connection stayed up, and
    /// `Client::resubscribing` opened the request again once TWS reported the
    /// farm back. Yielded before the reopened request's first item. Its `Bars`
    /// cover the outage and overlap the bars already received: replace them,
    /// don't append.
    LiveUpdatesLost,
}

impl std::fmt::Display for Gap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Gap::Lagged { skipped } => write!(f, "fell behind; {skipped} frames dropped"),
            Gap::Reconnected => write!(f, "transport reconnected; new session"),
            Gap::LiveUpdatesLost => write!(f, "TWS ended the request (10182); reopened"),
        }
    }
}

/// A terminal error that ended `Subscription::collect_for` or `collect_until`,
/// with the rows collected before it.
///
/// `?` in a function returning [`Error`] converts it to [`error`](Self::error)
/// and drops the rows.
///
/// # Examples
///
/// ```
/// use ibapi::subscriptions::{CollectError, Gap};
/// use ibapi::Error;
///
/// let failed = CollectError { error: Error::Gap(Gap::Lagged { skipped: 3 }), rows: vec![1.5, 1.6] };
/// assert_eq!(failed.to_string(), "stream gap: fell behind; 3 frames dropped (2 rows collected before it)");
///
/// let error: Error = failed.into();
/// assert!(matches!(error, Error::Gap(Gap::Lagged { skipped: 3 })));
/// ```
#[derive(Debug, Clone, thiserror::Error)]
#[error("{error} ({} rows collected before it)", .rows.len())]
pub struct CollectError<T> {
    /// The terminal error: a TWS rejection ([`Error::Notice`]), a [`Error::Gap`],
    /// a lost connection, a decode error.
    #[source]
    pub error: Error,
    /// The data items collected before the error, in arrival order.
    pub rows: Vec<T>,
}

impl<T> From<CollectError<T>> for Error {
    fn from(error: CollectError<T>) -> Self {
        error.error
    }
}

/// How a request ended, as observed by `Subscription::cancel_and_drain`.
#[derive(Debug, Clone, PartialEq)]
pub enum Drained {
    /// TWS sent the end marker: the request is over at TWS.
    Ended,
    /// TWS answered with an error for the request. For request types whose
    /// errors aren't known to end the request at TWS, the drop still writes
    /// the cancel.
    Rejected(Notice),
    /// No terminal evidence: the deadline passed, or the stream had already
    /// ended with an error on our side (such as a buffer overflow), after
    /// which TWS's state can't be observed. Treat the request id as possibly
    /// still live.
    Unconfirmed,
}

/// What `cancel_and_drain` makes of one item read while draining: `None`
/// keeps draining; anything else is the result.
pub(crate) fn drain_outcome<T>(item: Result<SubscriptionItem<T>, Error>) -> Option<Result<Drained, Error>> {
    match item {
        Ok(_) => None,
        Err(Error::Notice(notice)) => Some(Ok(Drained::Rejected(notice))),
        Err(e) if e.is_session_interrupted() || matches!(e, Error::Shutdown) => Some(Err(e)),
        Err(_) => Some(Ok(Drained::Unconfirmed)),
    }
}

/// Maps `Ok(Notice)` and `Ok(Gap)` to `None` (logged at `warn!`); passes
/// `Data` and `Err` through unchanged.
pub(crate) fn filter_notice<T>(item: Result<SubscriptionItem<T>, Error>) -> Option<Result<T, Error>> {
    match item {
        Ok(SubscriptionItem::Data(t)) => Some(Ok(t)),
        Ok(SubscriptionItem::Notice(n)) => {
            log::warn!("ib notice on subscription: {n}");
            None
        }
        Ok(SubscriptionItem::Gap(gap)) => {
            log::warn!("gap on subscription: {gap}");
            None
        }
        Err(e) => Some(Err(e)),
    }
}

/// Turns a [`SubscriptionItem::Gap`] into `Err(Error::Gap)`; passes everything
/// else through unchanged.
///
/// For readers that assemble a complete result from several frames: the
/// missing frames can't be recovered, so a result read past the gap would be
/// missing rows. Streams keep the gap non-terminal.
pub(crate) fn gap_as_error<T>(item: Result<SubscriptionItem<T>, Error>) -> Result<SubscriptionItem<T>, Error> {
    match item {
        Ok(SubscriptionItem::Gap(gap)) => Err(Error::Gap(gap)),
        item => item,
    }
}

/// Why a collect loop stopped.
#[derive(Debug)]
pub(crate) enum CollectStop {
    /// TWS sent the end marker.
    EndMarker,
    /// The stream ended without the end marker (a closed channel).
    Closed,
    /// The deadline passed first.
    Deadline,
    /// A snapshot-end sentinel arrived, or the caller's stop predicate fired.
    Stopped,
    /// A terminal error.
    Error(Error),
}

impl CollectStop {
    /// The `collect_to_end` result: complete rows, or why they aren't.
    pub(crate) fn into_result<T>(self, rows: Vec<T>) -> Result<Vec<T>, Error> {
        match self {
            CollectStop::EndMarker | CollectStop::Stopped => Ok(rows),
            CollectStop::Closed => Err(Error::UnexpectedEndOfStream),
            CollectStop::Deadline => Err(Error::Timeout),
            CollectStop::Error(e) => Err(e),
        }
    }

    /// The `collect_for` / `collect_until` result: the rows read, or the
    /// terminal error with them. A deadline or a closed stream is a normal end.
    pub(crate) fn into_collected<T>(self, rows: Vec<T>) -> Result<Vec<T>, CollectError<T>> {
        match self {
            CollectStop::Error(error) => Err(CollectError { error, rows }),
            CollectStop::EndMarker | CollectStop::Closed | CollectStop::Deadline | CollectStop::Stopped => Ok(rows),
        }
    }

    /// The `next_batch` result: the rows read, `None` once the stream has ended
    /// with none, or the terminal error (rows of the partial batch dropped).
    pub(crate) fn into_batch<T>(self, rows: Vec<T>) -> Option<Result<Vec<T>, Error>> {
        match self {
            CollectStop::Error(e) => Some(Err(e)),
            _ => (!rows.is_empty()).then_some(Ok(rows)),
        }
    }
}

/// How long a collect loop reads, generic over the side's `Instant`.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Bound<I> {
    /// Until the stream ends or the loop is told to stop.
    None,
    /// Until a fixed instant.
    At(I),
    /// Until this long passes without a row, counted from the latest row; no
    /// limit before the first.
    Idle(Duration),
}

impl<I: crate::common::deadline::Clock> Bound<I> {
    /// [`Bound::At`] `timeout` from now, or [`Bound::None`] for a timeout past
    /// the clock's range (such as `Duration::MAX`).
    pub(crate) fn within(timeout: Duration) -> Self {
        crate::common::deadline::deadline_after(timeout).map_or(Bound::None, Bound::At)
    }
}

/// Applies one item to `rows`. Returns `Some` when collection ends: on a
/// terminal error, a snapshot end (appended only when it carries data,
/// [`StreamDecoder::SNAPSHOT_END_CARRIES_DATA`]), or once `stop` fires on the
/// rows (the triggering row is appended). Notices are logged; a
/// gap is terminal ([`gap_as_error`]): the rows would be incomplete.
pub(crate) fn collect_step<T: StreamDecoder<T>>(
    rows: &mut Vec<T>,
    item: Result<SubscriptionItem<T>, Error>,
    stop: &mut impl FnMut(&[T]) -> bool,
    context: &DecoderContext,
) -> Option<CollectStop> {
    match filter_notice(gap_as_error(item))? {
        Ok(value) if value.is_snapshot_end(context) => {
            if T::SNAPSHOT_END_CARRIES_DATA {
                rows.push(value);
            }
            Some(CollectStop::Stopped)
        }
        Ok(value) => {
            rows.push(value);
            stop(rows).then_some(CollectStop::Stopped)
        }
        Err(e) => Some(CollectStop::Error(e)),
    }
}

/// Pre-classified channel item delivered from the dispatcher to subscriptions.
/// `Response` carries raw bytes the decoder must still interpret; `Notice` and
/// `Error` are pre-classified by the dispatcher so decoders never re-classify
/// warnings vs. hard errors.
#[derive(Debug, Clone)]
pub(crate) enum RoutedItem {
    Response(ResponseMessage),
    Notice(Notice),
    /// The async transport's lag, and the order-update stream's reconnect
    /// on both transports.
    Gap(Gap),
    Error(Error),
}

impl From<ResponseMessage> for RoutedItem {
    fn from(message: ResponseMessage) -> Self {
        RoutedItem::Response(message)
    }
}

impl From<Error> for RoutedItem {
    fn from(error: Error) -> Self {
        RoutedItem::Error(error)
    }
}

impl RoutedItem {
    /// Translate to `Result<ResponseMessage, Error>`. Returns `None` for
    /// `Notice` so callers can skip and recv the next item.
    pub(crate) fn into_legacy(self) -> Option<Result<ResponseMessage, Error>> {
        match self {
            RoutedItem::Response(message) => Some(Ok(message)),
            RoutedItem::Error(error) => Some(Err(error)),
            RoutedItem::Notice(_) | RoutedItem::Gap(_) => None,
        }
    }

    /// The item as a subscription receives it once a newer one has been registered under the
    /// same order id. A TWS error frame on the id can answer that later request, such as a
    /// refused modify or cancel, while the order goes on working, so it ends only the newest
    /// subscription; the earlier ones receive it as a notice, also after the newer one is
    /// dropped.
    pub(crate) fn for_earlier_subscription(&self) -> RoutedItem {
        match self {
            RoutedItem::Error(Error::Notice(notice)) => RoutedItem::Notice(notice.clone()),
            item => item.clone(),
        }
    }
}

/// The cancel frame for a `T` stream, or `None` when the type has none. An
/// encode failure is logged and also yields `None`: drop and `cancel` have no
/// caller to return it to.
pub(crate) fn cancel_frame<T: StreamDecoder<T>>(context: &DecoderContext, request_id: Option<i32>) -> Option<Vec<u8>> {
    T::cancel_message(context.server_version, request_id, Some(context)).unwrap_or_else(|e| {
        let id = request_id.map_or_else(|| "none".to_string(), |id| id.to_string());
        log::warn!("cancel message for {} (request id {id}) not sent: {e}", std::any::type_name::<T>());
        None
    })
}

/// `true` when `message` is not this subscription's to decode.
///
/// Shared and order-id channels fan several message types out to subscriptions
/// that each declare a subset, so a frame belonging to a sibling is routine and
/// simply skipped.
///
/// Lives here because both drivers must answer it identically — the sync/async
/// pair is exactly where a duplicated predicate drifts.
pub(crate) fn is_undeclared(ids: &[IncomingMessages], message: &ResponseMessage) -> bool {
    !ids.contains(&message.message_type())
}

/// A TWS error the decoder knows the request continues after
/// ([`StreamDecoder::error_continues_request`]) becomes a notice; anything
/// else passes through.
///
/// Shared by both drivers for the same reason as [`is_undeclared`].
pub(crate) fn continuing_error_as_notice<T: StreamDecoder<T>>(item: RoutedItem, context: &DecoderContext) -> RoutedItem {
    match item {
        RoutedItem::Error(Error::Notice(notice)) if T::error_continues_request(&notice, context) => {
            log::debug!("error {} does not end this request; delivered as a notice", notice.code);
            RoutedItem::Notice(notice)
        }
        item => item,
    }
}

/// The item a notice bound to this subscription becomes: data when the
/// decoder models it ([`StreamDecoder::data_from_notice`]), else a `Notice`.
///
/// Shared by both drivers for the same reason as [`is_undeclared`].
pub(crate) fn notice_item<T: StreamDecoder<T>>(notice: Notice) -> SubscriptionItem<T> {
    match T::data_from_notice(&notice) {
        Some(data) => SubscriptionItem::Data(data),
        None => SubscriptionItem::Notice(notice),
    }
}

/// What a notice bound to this subscription yields: `Err(Error::Notice)`, which
/// ends the stream, when the decoder says it fails a pending initial batch
/// ([`StreamDecoder::notice_fails_initial_batch`]) and none has ended yet;
/// otherwise [`notice_item`].
///
/// Shared by both drivers for the same reason as [`is_undeclared`].
pub(crate) fn notice_outcome<T: StreamDecoder<T>>(notice: Notice, batch_ended: bool) -> Result<SubscriptionItem<T>, Error> {
    if !batch_ended && T::notice_fails_initial_batch(&notice) {
        log::warn!("subscription terminated by TWS notice {notice}");
        Err(Error::Notice(notice))
    } else {
        Ok(notice_item(notice))
    }
}

/// Context for decoding responses, providing all necessary state for decoders.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DecoderContext {
    /// Server version for protocol compatibility
    pub server_version: i32,
    /// Type of the original request that initiated this subscription
    pub request_type: Option<OutgoingMessages>,
    /// Whether this is a smart depth subscription
    pub is_smart_depth: bool,
    /// Whether this is a historical bar request with `keepUpToDate`: its
    /// `End` frame is mid-stream rather than the end of the request.
    pub keep_up_to_date: bool,
    /// Whether this is a market data snapshot (`snapshot` or regulatory
    /// snapshot) rather than a stream.
    pub is_snapshot: bool,
    /// The account of an account updates subscription, which its cancel
    /// names: TWS's `reqAccountUpdates(false, account)`.
    pub account: Option<AccountId>,
}

impl DecoderContext {
    /// Create a new context with server version
    pub fn new(server_version: i32) -> Self {
        Self {
            server_version,
            request_type: None,
            is_smart_depth: false,
            keep_up_to_date: false,
            is_snapshot: false,
            account: None,
        }
    }

    /// Set the request type
    #[allow(dead_code)]
    pub fn with_request_type(mut self, request_type: OutgoingMessages) -> Self {
        self.request_type = Some(request_type);
        self
    }

    /// Set the smart depth flag
    pub fn with_smart_depth(mut self, is_smart_depth: bool) -> Self {
        self.is_smart_depth = is_smart_depth;
        self
    }

    /// Set the historical bar `keepUpToDate` flag
    pub fn with_keep_up_to_date(mut self, keep_up_to_date: bool) -> Self {
        self.keep_up_to_date = keep_up_to_date;
        self
    }

    /// Set the market data snapshot flag
    pub fn with_snapshot(mut self, is_snapshot: bool) -> Self {
        self.is_snapshot = is_snapshot;
        self
    }

    /// Set the account of an account updates subscription
    pub fn with_account(mut self, account: &AccountId) -> Self {
        self.account = Some(account.clone());
        self
    }
}

/// Common trait for decoding streaming data responses
///
/// This trait is shared between sync and async implementations to avoid code duplication.
/// Decoders receive a `DecoderContext` containing server version, timezone, and other
/// context needed to properly decode messages.
pub(crate) trait StreamDecoder<T> {
    /// Message types this stream can handle. **The complete set** — a type
    /// absent from this list never reaches [`Self::decode`], so adding a
    /// `decode` arm means adding the type here too or the arm is dead code.
    ///
    /// No default, deliberately: an omitted declaration would skip everything,
    /// so it must be a compile error. `response_message_ids_tests.rs` enforces
    /// that this list and the `decode` arms agree in both directions; see
    /// `docs/rules/wire/proto-only-decoding.md`.
    const RESPONSE_MESSAGE_IDS: &'static [IncomingMessages];

    /// Decode a response message into the stream's data type.
    ///
    /// Takes the message by shared reference: decoding reads `raw_bytes` and
    /// hands it to `prost`, which consumes nothing. The `&mut` this carried
    /// until #740 was left over from the text era, when decoders advanced a
    /// field cursor with `next_int` / `next_string`. Those still exist, but the
    /// handshake is their only caller now.
    fn decode(context: &DecoderContext, message: &ResponseMessage) -> Result<T, Error>;

    /// Decode a frame that carries several items, or `None` when the frame
    /// holds one and goes to [`Self::decode`]. The stream yields the items in
    /// order, each as if decoded alone, before it reads the next frame; an
    /// empty batch yields nothing. The frame's type must be in
    /// `RESPONSE_MESSAGE_IDS`, as for `decode`. Default: `None` for every frame.
    ///
    /// The tick-by-tick streams use it: TWS replays a request's history as one
    /// historical-ticks frame ahead of the live ticks.
    fn decode_batch(_context: &DecoderContext, _message: &ResponseMessage) -> Option<Result<Vec<T>, Error>> {
        None
    }

    /// The messages TWS sends after the last item. The stream ends on one
    /// without calling `decode`, so each must also be in
    /// `RESPONSE_MESSAGE_IDS` and `decode` has no arm for it;
    /// `response_message_ids_tests.rs` checks both. A `buffer_limit` cap always
    /// lets them through, so a result that fills the cap exactly still ends
    /// normally. Empty (the default): the stream has no end marker, and only
    /// an error ends a capped stream.
    const END_MESSAGES: &'static [IncomingMessages] = &[];

    /// Whether TWS can end this stream's request with
    /// [`LIVE_UPDATES_DISCONNECTED_CODE`](crate::notices::LIVE_UPDATES_DISCONNECTED_CODE)
    /// (10182) when its HMDS farm breaks, so `Client::resubscribing` watches the
    /// farm notices from the time it opens the request and reopens it once TWS
    /// reports a recovery. Default: `false`. Per type, so it over-approximates:
    /// only `keep_up_to_date` requests draw 10182, but the watch must open
    /// before the request, when the wrapper has no context to tell.
    const ENDED_BY_FARM_LOSS: bool = false;

    /// Whether a terminal error notice also ends the request at TWS, so drop
    /// writes no cancel (TWS would answer it with an error: 300, 310 or 366). Opt in only where
    /// that is wire-verified: ending the stream on our side doesn't prove TWS
    /// ended the request, and a skipped cancel then leaks it at TWS (a market
    /// data line, a scanner slot). Default: `false`, the cancel is written.
    ///
    /// Match the codes verified live, not every error: an unverified terminal
    /// code (10197 on a market data snapshot) must keep its cancel. A
    /// one-shot query with nothing to continue (`HistoricalDataFrame` without
    /// `keep_up_to_date`) may accept any error.
    ///
    /// `context` is the subscription's request context, so a type serving more
    /// than one request mode can answer per request.
    fn rejection_ends_request(_notice: &Notice, _context: &DecoderContext) -> bool {
        false
    }

    /// Whether TWS goes on serving the request after this error, so the
    /// subscription yields it as a `SubscriptionItem::Notice` and keeps reading
    /// instead of ending. Opt in only where wire-verified that data follows the
    /// error (10299 on historical bars, 10197 on a market data stream).
    /// Default: `false`, the error ends the stream.
    ///
    /// `context` is the subscription's request context, as for
    /// [`rejection_ends_request`](Self::rejection_ends_request).
    fn error_continues_request(_notice: &Notice, _context: &DecoderContext) -> bool {
        false
    }

    /// Deliver a notice bound to this subscription as a data item instead,
    /// when the stream's type models it (317 → `MarketDepths::Reset`). Unlike
    /// a `Notice`, the item survives `filter_data` / `iter_data`. Default:
    /// `None`, the notice is yielded as `SubscriptionItem::Notice`.
    fn data_from_notice(_notice: &Notice) -> Option<T> {
        None
    }

    /// Whether a notice bound to this subscription means TWS will never send
    /// the initial batch, so it ends the stream as `Err(Error::Notice)` until
    /// the first [`is_batch_end`](Self::is_batch_end) item. After that the
    /// stream is live and the notice is yielded as usual. Opt in only where
    /// wire-verified (2151 on positions). Default: `false`.
    fn notice_fails_initial_batch(_notice: &Notice) -> bool {
        false
    }

    /// The cancel message for this stream, or `Ok(None)` when TWS has none
    /// for the request. Default: `Ok(None)`.
    fn cancel_message(_server_version: i32, _request_id: Option<i32>, _context: Option<&DecoderContext>) -> Result<Option<Vec<u8>>, Error> {
        Ok(None)
    }

    /// Returns true if this decoded value represents the end of a snapshot subscription
    /// (no cancel on drop; `collect` stops). `context` is the subscription's
    /// request context, so a type serving more than one request mode can answer
    /// per request.
    fn is_snapshot_end(&self, _context: &DecoderContext) -> bool {
        false
    }

    /// Whether a snapshot-end item carries data, so the collect helpers and
    /// `next_batch` append it before stopping. A bare sentinel such as
    /// `TickTypes::SnapshotEnd` is left out. Default: `false`.
    const SNAPSHOT_END_CARRIES_DATA: bool = false;

    /// Whether this item is the last TWS sends for the request, which TWS has
    /// ended with it. The stream yields the item, then ends as on an end
    /// marker, so drop writes no cancel and `cancel_and_drain` reports
    /// `Drained::Ended`. Opt in only where wire-verified, as for
    /// [`rejection_ends_request`](Self::rejection_ends_request).
    fn ends_request(&self) -> bool {
        false
    }

    /// Whether a notice bound to this subscription is the last thing TWS sends
    /// for the request: the stream yields it as a
    /// [`SubscriptionItem::Notice`] and then ends, as for
    /// [`ends_request`](Self::ends_request). A notice that
    /// [`notice_fails_initial_batch`](Self::notice_fails_initial_batch) turns
    /// into an error ends the stream anyway. Opt in only where wire-verified.
    /// Default: `false`.
    fn notice_ends_request(_notice: &Notice) -> bool {
        false
    }

    /// Returns true if this decoded value is an end marker that closes a batch
    /// on a stream that stays open, such as the `End` after an initial dump.
    /// [`next_batch`](crate::subscriptions::Subscription::next_batch) closes a
    /// batch on it.
    fn is_batch_end(&self) -> bool {
        false
    }
}

/// Debug-build guard: panics when a `request_id`-keyed subscription is built for
/// a decoder declaring a response type the dispatcher cannot route to it.
///
/// This is the enforcement the registration rule otherwise lacks. A decoder
/// claiming a message type missing from `text_request_id_field` gets a
/// subscription that silently never yields it, and no `MessageBusStub` test
/// notices, because those inject responses below the dispatcher — before PR #730
/// only a live gateway showed the gap (PR #647). They do run this constructor,
/// which is why the check sits here rather than in a test of its own.
///
/// Compiled out of release builds; the invariant is over static tables, so it
/// cannot depend on anything a caller passes in.
pub(crate) fn debug_assert_request_id_routable<T, D: StreamDecoder<T>>(request_id: Option<i32>) {
    if !cfg!(debug_assertions) || request_id.is_none() {
        return;
    }

    if let Some(kind) = crate::transport::routing::first_unroutable_by_request_id(D::RESPONSE_MESSAGE_IDS) {
        panic!(
            "{} declares {kind:?} in RESPONSE_MESSAGE_IDS, but {kind:?} has no `text_request_id_field` entry \
             in src/messages.rs — a request_id-keyed subscription can never receive it. \
             See docs/rules/wire/proto-aware-accessors.md",
            std::any::type_name::<D>()
        );
    }
}

#[cfg(test)]
#[path = "common_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "response_message_ids_tests.rs"]
mod response_message_ids_tests;
