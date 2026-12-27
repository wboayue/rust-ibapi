//! Asynchronous transport implementation

mod connection_signal;
mod io;
mod registry;
mod shutdown;
use super::route_table::Registration;
pub(crate) use connection_signal::ConnectionSignal;
/// The frame reader itself, for tests that drive it over an in-memory cursor
/// rather than a socket. Production callers reach it through `AsyncIo`.
#[cfg(test)]
pub(crate) use io::read_framed_message;
/// The stream traits, for test fixtures that stand in for a socket.
#[cfg(test)]
pub(crate) use io::{AsyncIo, AsyncReconnect};
pub(crate) use io::{AsyncSocket, AsyncStream, Connector};
use registry::{Route, SenderHash, SharedChannels, SharedReplySkip};
pub(crate) use shutdown::ShutdownSignal;

use std::fmt::{Debug, Display};
use std::hash::Hash;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

use async_trait::async_trait;
use futures::Stream;
use log::{debug, error, info, warn};
use tokio::runtime::Handle;
use tokio::sync::{broadcast, mpsc};
use tokio::task;
use tokio_stream::wrappers::errors::BroadcastStreamRecvError;
use tokio_stream::wrappers::BroadcastStream;

use crate::accounts::AccountId;
use crate::client::ids::{OrderId, RequestId, WireId};
use crate::client::server_assigned::ServerAssigned;
use crate::connection::r#async::AsyncConnection;
use crate::messages::{is_cancel_frame, IncomingMessages, OutgoingMessages, ResponseMessage};
use crate::notices::NoticeEvent;
use crate::subscriptions::Gap;
use crate::Error;

use super::common::{lock, log_orphan, report_unroutable_frame, Lease, LeaseRef, LiveExecutions};
use super::link_state::{LinkState, LinkWatch, RestoredOutages};
use super::order_taps::{NewTap, OrderTaps};
use super::rate_limiter::RateLimiter;
use super::routing::{
    classify_error, determine_routing, is_foreign, listed_foreign_order, order_routing_strategy, order_update_notice, DecodedError, ErrorDisposition,
    OrderRoutingStrategy, RoutingDecision,
};
use super::{BufferBound, RoutedItem, SharedTicket};

/// Default capacity for broadcast channels. Market-data channels take the
/// per-client override from `ClientBuilder::channel_capacity`; the notice
/// fan-out channels always use this default. When a consumer falls behind by
/// more than the capacity, the channel evicts the oldest frames and a data
/// subscription receives a `Gap::Lagged` naming the count.
pub(crate) const BROADCAST_CHANNEL_CAPACITY: usize = 1024;

/// Capacity floor for order-class request routes: one per order
/// (`place_order`, `cancel_order`, `exercise_options`) and `executions`.
/// Their traffic is per order or per request and ends, so this floor only
/// keeps a small `ClientBuilder::channel_capacity` from shrinking them; see #896.
pub(crate) const ORDER_CAPACITY: usize = 1024;

/// Capacity floor for the order-class streams that aggregate every order's
/// traffic for the session: the order update stream and the shared
/// open/completed-order channels. Completeness is their contract, so a lag
/// there should mean a stalled consumer, never a busy day. Tokio
/// preallocates every slot (~120 bytes each), which is why request routes
/// get the smaller [`ORDER_CAPACITY`] instead; see #896.
pub(crate) const ORDER_STREAM_CAPACITY: usize = 8192;

/// What a channel carries, which decides its capacity and how loudly a lag
/// on it is reported (#896). Market data is bounded and lossy by design;
/// order channels are sized so a lag means a stalled consumer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum ChannelClass {
    /// Market data and every other non-order stream; sized by
    /// `ClientBuilder::channel_capacity`.
    #[default]
    MarketData,
    /// A request route for one order or one `executions` request.
    Order,
    /// An aggregate of every order's traffic.
    OrderStream,
}

impl ChannelClass {
    /// The class of a shared channel's request type.
    fn of_shared(request: OutgoingMessages) -> Self {
        match request {
            OutgoingMessages::RequestOpenOrders
            | OutgoingMessages::RequestAllOpenOrders
            | OutgoingMessages::RequestAutoOpenOrders
            | OutgoingMessages::RequestCompletedOrders => Self::OrderStream,
            _ => Self::MarketData,
        }
    }

    /// Capacity given the client's `channel_capacity`, which can raise an
    /// order-class floor but never lower it.
    fn capacity(self, channel_capacity: usize) -> usize {
        match self {
            Self::MarketData => channel_capacity,
            Self::Order => channel_capacity.max(ORDER_CAPACITY),
            Self::OrderStream => channel_capacity.max(ORDER_STREAM_CAPACITY),
        }
    }
}

/// Fan-out for unrouted notices, the async counterpart of the sync
/// `NoticeBroadcaster`. It holds the only `broadcast::Sender`, so `close`
/// ends every `NoticeStream`, including one pre-bound by the builder.
#[derive(Debug)]
pub(crate) struct NoticeBroadcaster {
    /// `None` once closed.
    sender: std::sync::Mutex<Option<broadcast::Sender<NoticeEvent>>>,
    /// Fed every TWS notice before the fan-out, here; the connection reports
    /// each socket it opens (`transport_up`), the bus each drop (`transport_lost`).
    pub(crate) link: LinkWatch,
}

impl super::common::NoticeSink for NoticeBroadcaster {
    fn deliver(&self, event: NoticeEvent) {
        self.broadcast(event);
    }
}

impl NoticeBroadcaster {
    pub(crate) fn new(sender: broadcast::Sender<NoticeEvent>) -> Self {
        Self {
            sender: std::sync::Mutex::new(Some(sender)),
            link: LinkWatch::default(),
        }
    }

    /// After `close`, the returned receiver is already at end-of-stream,
    /// like the ones `close` ended.
    pub(crate) fn subscribe(&self) -> broadcast::Receiver<NoticeEvent> {
        match lock(&self.sender).as_ref() {
            Some(sender) => sender.subscribe(),
            None => broadcast::channel(1).1,
        }
    }

    pub(crate) fn broadcast(&self, event: impl Into<NoticeEvent>) {
        let event = event.into();
        if let NoticeEvent::Notice(notice) = &event {
            self.link.observe(notice);
        }
        if let Some(sender) = lock(&self.sender).as_ref() {
            let _ = sender.send(event);
        }
    }

    /// Drop the sender so existing receivers see channel-closed, and end
    /// every later subscription on arrival.
    pub(crate) fn close(&self) {
        *lock(&self.sender) = None;
    }
}

/// Cleanup signal for removing channels when subscriptions are dropped. Every
/// variant but `Shared` (whose channels persist) carries the subscription's
/// lease, so cleanup removes only its own registration, and only once no
/// clone holds the lease.
#[derive(Debug, Clone)]
pub enum CleanupSignal {
    Request(RequestId, LeaseRef),
    Order(OrderId, LeaseRef),
    Shared(SharedTicket),
    OrderUpdateStream(LeaseRef),
    OrderStatus(OrderId, LeaseRef),
}

/// The registration a leased subscription releases: with the lease, it builds
/// the subscription's [`CleanupSignal`] when the signal is sent.
#[derive(Debug, Clone, Copy)]
pub(crate) enum RouteKey {
    Request(RequestId),
    Order(OrderId),
    OrderUpdateStream,
    OrderStatus(OrderId),
}

impl RouteKey {
    fn signal(self, lease: LeaseRef) -> CleanupSignal {
        match self {
            RouteKey::Request(request_id) => CleanupSignal::Request(request_id, lease),
            RouteKey::Order(order_id) => CleanupSignal::Order(order_id, lease),
            RouteKey::OrderUpdateStream => CleanupSignal::OrderUpdateStream(lease),
            RouteKey::OrderStatus(order_id) => CleanupSignal::OrderStatus(order_id, lease),
        }
    }
}

/// Asynchronous message bus trait
#[async_trait]
pub trait AsyncMessageBus: Send + Sync {
    /// Open a request-id route and write `message`. With `bound`, unread
    /// items are capped: see [`BoundState::admit`](super::BoundState::admit).
    /// Past the cap the route queues `Error::BufferLimitExceeded` and discards
    /// later frames.
    async fn send_request_capped(
        &self,
        request_id: RequestId,
        message: Vec<u8>,
        bound: Option<BufferBound>,
    ) -> Result<AsyncInternalSubscription, Error>;

    /// [`send_request_capped`](Self::send_request_capped) without a cap.
    async fn send_request(&self, request_id: RequestId, message: Vec<u8>) -> Result<AsyncInternalSubscription, Error> {
        self.send_request_capped(request_id, message, None).await
    }

    /// [`send_request`](Self::send_request) for `executions`: an order-class
    /// route, which `ClientBuilder::channel_capacity` can raise but not shrink.
    async fn send_executions_request(
        &self,
        request_id: RequestId,
        message: Vec<u8>,
        expected_socket: Option<u64>,
    ) -> Result<AsyncInternalSubscription, Error>;

    async fn send_order_request(&self, order_id: OrderId, message: Vec<u8>) -> Result<AsyncInternalSubscription, Error>;

    async fn send_shared_request(&self, message_type: OutgoingMessages, message: Vec<u8>) -> Result<AsyncInternalSubscription, Error> {
        self.send_shared_request_on_socket(message_type, message, None).await
    }

    async fn send_shared_request_on_socket(
        &self,
        message_type: OutgoingMessages,
        message: Vec<u8>,
        expected_socket: Option<u64>,
    ) -> Result<AsyncInternalSubscription, Error>;

    /// `send_shared_request` for `RequestAccountData`, refused with
    /// `Error::AccountUpdatesInUse` while another account is live.
    async fn send_account_updates_request(&self, account: &AccountId, message: Vec<u8>) -> Result<AsyncInternalSubscription, Error>;

    async fn send_message(&self, message: Vec<u8>) -> Result<(), Error>;

    /// Keeps `message`, a `RequestMarketDataType`, so the connection re-sends
    /// it after every reconnect, then writes it.
    async fn send_market_data_type(&self, message: Vec<u8>) -> Result<(), Error>;

    /// Ends the subscription `ticket` names. `message` is the cancel to
    /// write for the last one; `None` for a stream TWS never cancels, which
    /// still releases the count.
    async fn cancel_shared_subscription(&self, ticket: SharedTicket, message: Option<Vec<u8>>) -> Result<(), Error>;

    async fn create_order_update_subscription(&self) -> Result<AsyncInternalSubscription, Error>;

    /// A stream of `order_id`'s `OrderStatus` frames, copied alongside their
    /// normal routing and starting with the latest one seen. Nothing is written.
    async fn create_order_status_subscription(&self, order_id: OrderId) -> Result<AsyncInternalSubscription, Error>;

    fn notice_subscribe(&self) -> crate::subscriptions::notice_stream::async_impl::NoticeStream;

    async fn ensure_shutdown(&self);

    /// Shut the bus down: end every subscription with `Error::Shutdown` and
    /// stop the dispatcher. Needs no runtime, so `Drop` can call it.
    fn request_shutdown_sync(&self);

    /// Resolve once the session is connected again, returning
    /// [`Error::ConnectionFailed`] if the reconnect gave up,
    /// [`Error::Shutdown`] after a shutdown, or [`Error::Timeout`] if
    /// `deadline` passes first.
    async fn wait_connected(&self, deadline: Option<tokio::time::Instant>) -> Result<(), Error>;

    fn is_connected(&self) -> bool;

    /// Counts sessions: 0 at connect, bumped each time a reconnect resets
    /// the bus. A subscription compares it with the generation its request
    /// was sent in: once they differ, the request died with an earlier
    /// session and a cancel would name an id the current session never saw.
    fn session_generation(&self) -> u64;

    /// What the global notices and the transport have reported about TWS's
    /// link to IB and the data farms; see `Client::link_state`.
    fn link_state(&self) -> LinkState;
    /// Completed link outages on the current socket; see `Client::restored_outages`.
    fn restored_outages(&self) -> RestoredOutages;

    /// The runtime the bus was built on. `Drop` impls spawn their async
    /// cleanup here, so it runs even when the drop is on a thread with no
    /// runtime of its own.
    fn runtime_handle(&self) -> &Handle;
}

/// Internal subscription for async implementation.
///
/// Holds a `BroadcastStream<RoutedItem>` for poll-based consumption plus a
/// `template_receiver` kept solely so `Clone` can `resubscribe()` to produce an
/// independent stream. We cannot store the `Sender` instead — that would keep
/// the channel alive past the external sender's drop, breaking the
/// "channel closes when senders drop" termination contract.
pub struct AsyncInternalSubscription {
    /// Held only for `Clone` via `resubscribe()`. Never polled directly.
    template_receiver: broadcast::Receiver<RoutedItem>,
    stream: BroadcastStream<RoutedItem>,
    cleanup_sender: Option<mpsc::UnboundedSender<CleanupSignal>>,
    /// The registration's liveness, shared by clones, and its key; released
    /// before the cleanup signal is sent. `None` for shared-channel
    /// subscriptions, whose channels persist.
    lease: Option<(Lease, RouteKey)>,
    /// The shared-channel ticket, for a shared-channel subscription.
    shared: Option<SharedTicket>,
    /// The earlier replies a shared-channel subscription passes over; see
    /// `UnansweredReplies`.
    skip: SharedReplySkip,
    /// Frames read before the receiver: a second account-updates
    /// subscription's copy of the live stream. A clone starts without them,
    /// as it starts after the frames the original has queued.
    seed: std::collections::VecDeque<RoutedItem>,
    /// The bus session generation the request was sent in; see
    /// [`AsyncMessageBus::session_generation`].
    session: u64,
    /// Items this receiver has read, shared with a bounded route
    /// (`registry::RouteBound`) so it can tell how many are unread. `Sender::len()`
    /// can't: it counts values not yet seen by every receiver, and
    /// `template_receiver` never reads. Only the original handle counts;
    /// clones start at the tail with `None`.
    reads: Option<Arc<AtomicUsize>>,
    /// The class of the channel read, which picks how a lag is logged: on an
    /// order channel a lag means lost order state and is logged as an error.
    class: ChannelClass,
}

impl Clone for AsyncInternalSubscription {
    fn clone(&self) -> Self {
        // For clones, both template and stream start at the current tail of
        // the broadcast channel — clones see future messages, not the
        // original's history.
        let new_template = self.template_receiver.resubscribe();
        let (new_polling, skip) = self.skip.resubscribe(&self.template_receiver);
        Self {
            template_receiver: new_template,
            stream: BroadcastStream::new(new_polling),
            cleanup_sender: self.cleanup_sender.clone(),
            // Each clone sends its own cleanup signal on drop; stale ones
            // no-op while another clone still holds the lease.
            lease: self.lease.clone(),
            shared: self.shared,
            skip,
            seed: std::collections::VecDeque::new(),
            session: self.session,
            reads: None,
            class: self.class,
        }
    }
}

impl AsyncInternalSubscription {
    /// Construct an internal subscription wrapping a broadcast receiver.
    ///
    /// **Receiver positioning matters.** The receiver you pass is what feeds
    /// the stream — its position in the broadcast channel determines what
    /// the subscription sees. Pass the receiver paired with the messages
    /// you want consumed (typically the `rx` returned alongside the `tx`).
    /// **Do not** pass `rx.resubscribe()` unless you specifically want to
    /// skip messages already queued in `rx`; `resubscribe()` positions a
    /// fresh receiver at the channel's *current tail*, which silently
    /// hides already-queued items and causes "test ran to completion but
    /// the assertion never fired" failures.
    #[cfg(test)]
    pub(crate) fn new(receiver: broadcast::Receiver<RoutedItem>) -> Self {
        let template = receiver.resubscribe();
        Self {
            template_receiver: template,
            stream: BroadcastStream::new(receiver),
            cleanup_sender: None,
            lease: None,
            shared: None,
            skip: SharedReplySkip::default(),
            seed: std::collections::VecDeque::new(),
            session: 0,
            reads: None,
            class: ChannelClass::default(),
        }
    }

    pub(crate) fn with_cleanup(receiver: broadcast::Receiver<RoutedItem>, cleanup_sender: mpsc::UnboundedSender<CleanupSignal>) -> Self {
        let template = receiver.resubscribe();
        Self {
            template_receiver: template,
            stream: BroadcastStream::new(receiver),
            cleanup_sender: Some(cleanup_sender),
            lease: None,
            shared: None,
            skip: SharedReplySkip::default(),
            seed: std::collections::VecDeque::new(),
            session: 0,
            reads: None,
            class: ChannelClass::default(),
        }
    }

    /// Hold `lease` for the registration under `key` this subscription reads from.
    pub(crate) fn leased(mut self, lease: Lease, key: RouteKey) -> Self {
        self.lease = Some((lease, key));
        self
    }

    /// Mark this a subscription to the shared channel `ticket` names, which
    /// passes over the earlier replies `skip` counts.
    fn shared(mut self, ticket: SharedTicket, skip: SharedReplySkip) -> Self {
        self.shared = Some(ticket);
        self.skip = skip;
        self
    }

    /// Mark this a subscription that reads `seed` before its receiver.
    fn seeded(mut self, seed: Vec<ResponseMessage>) -> Self {
        self.seed = seed.into_iter().map(RoutedItem::from).collect();
        self
    }

    /// Record the bus session generation the request was sent in.
    pub(crate) fn in_session(mut self, session: u64) -> Self {
        self.session = session;
        self
    }

    /// Mark the class of the channel this subscription reads.
    fn class(mut self, class: ChannelClass) -> Self {
        self.class = class;
        self
    }

    /// Count this handle's reads into `reads`, for a bounded route.
    fn counting_reads(mut self, reads: Arc<AtomicUsize>) -> Self {
        self.reads = Some(reads);
        self
    }

    /// Poll the underlying broadcast stream, converting a `Lagged` error into
    /// an in-band [`Gap::Lagged`](crate::subscriptions::Gap::Lagged), or into a
    /// terminal [`Error::Gap`] while waiting for an earlier shared reply's end
    /// marker (and logging it: `error!` on an order-class channel, else
    /// `warn!`). The single place lag is handled — every consumer polls
    /// through here, so none can reintroduce a silent swallow.
    pub(crate) fn poll_next_routed(&mut self, cx: &mut std::task::Context<'_>) -> std::task::Poll<Option<RoutedItem>> {
        use std::task::Poll;
        if self.skip.finished {
            return Poll::Ready(None);
        }
        if let Some(item) = self.seed.pop_front() {
            return Poll::Ready(Some(item));
        }
        loop {
            let item = match std::pin::Pin::new(&mut self.stream).poll_next(cx) {
                Poll::Ready(Some(Ok(item))) => item,
                Poll::Ready(Some(Err(BroadcastStreamRecvError::Lagged(skipped)))) => {
                    match self.class {
                        ChannelClass::MarketData => crate::messages::log_subscription_lag(skipped),
                        ChannelClass::Order | ChannelClass::OrderStream => crate::messages::log_order_lag(skipped),
                    }
                    let gap = crate::subscriptions::Gap::Lagged { skipped };
                    if self.skip.waiting_for_end() {
                        // A dropped frame could be the End that separates our
                        // reply from the earlier one.
                        self.skip.finished = true;
                        let error = if self.skip.session_reset() {
                            Error::ConnectionReset
                        } else {
                            Error::Gap(gap)
                        };
                        return Poll::Ready(Some(RoutedItem::Error(error)));
                    }
                    return Poll::Ready(Some(RoutedItem::Gap(gap)));
                }
                Poll::Ready(None) if self.skip.session_reset() => {
                    self.skip.finished = true;
                    return Poll::Ready(Some(RoutedItem::Error(Error::ConnectionReset)));
                }
                Poll::Ready(None) => return Poll::Ready(None),
                Poll::Pending => return Poll::Pending,
            };
            if let Some(reads) = &self.reads {
                reads.fetch_add(1, Ordering::Relaxed);
            }
            match &item {
                RoutedItem::Response(message) if self.skip.skips(message.message_type()) => continue,
                RoutedItem::Notice(_) if self.skip.skips_refusal() => continue,
                _ => {}
            }
            return Poll::Ready(Some(item));
        }
    }

    /// [`next`](Self::next) bounded by `deadline`: `Err(Error::Timeout)` once
    /// it passes, `Ok(None)` when the stream has ended.
    pub(crate) async fn next_before(&mut self, deadline: tokio::time::Instant) -> Result<Option<Result<ResponseMessage, Error>>, Error> {
        tokio::time::timeout_at(deadline, self.next()).await.map_err(|_| Error::Timeout)
    }

    pub async fn next(&mut self) -> Option<Result<ResponseMessage, Error>> {
        loop {
            let item = std::future::poll_fn(|cx| self.poll_next_routed(cx)).await?;
            // A lag gap maps to `None` here (`into_legacy` drops gaps and notices);
            // its `warn!` already fired inside `poll_next_routed`. Only
            // single-frame one-shots read through here: a request-id channel
            // holding one frame can't lag, and a shared one-shot whose frame
            // was evicted times out. Multi-frame collectors read through
            // `Subscription`, where a lag fails the collect (#1090).
            if let Some(legacy) = item.into_legacy() {
                return Some(legacy);
            }
        }
    }

    /// Receive the next typed envelope (Response / Notice / Gap / Error) without
    /// the legacy projection. Kept because `src/transport/async_tests.rs`
    /// stub fixtures drive the channel directly via this helper.
    #[cfg(test)]
    pub(crate) async fn next_routed(&mut self) -> Option<RoutedItem> {
        std::future::poll_fn(|cx| self.poll_next_routed(cx)).await
    }

    /// Non-blocking poll for "is anything immediately available?". Returns
    /// `None` if the stream is pending or closed. Used by test fixtures that
    /// assert no cross-talk between subscriptions.
    #[cfg(test)]
    pub(crate) fn try_next_routed(&mut self) -> Option<RoutedItem> {
        use futures::FutureExt;
        std::future::poll_fn(|cx| self.poll_next_routed(cx)).now_or_never()?
    }

    /// The shared-channel ticket when this is a shared-channel subscription;
    /// `None` otherwise.
    pub(crate) fn shared_ticket(&self) -> Option<SharedTicket> {
        self.shared
    }

    pub(crate) fn session(&self) -> u64 {
        self.session
    }

    /// Send the cleanup signal, releasing this handle's lease first.
    ///
    /// The order matters: the cleanup task removes a registration only once
    /// its lease is dead, and a lease released after the send (by the field
    /// drops that follow `drop(&mut self)`) could still count as live when a
    /// concurrently processed signal checks it — leaking the registration.
    fn send_cleanup_signal(&mut self) {
        let signal = match self.lease.take() {
            Some((lease, key)) => {
                let lease_ref = lease.downgrade();
                drop(lease);
                Some(key.signal(lease_ref))
            }
            None => self.shared.map(CleanupSignal::Shared),
        };
        let (Some(sender), Some(signal)) = (self.cleanup_sender.take(), signal) else {
            return;
        };
        let _ = sender.send(signal);
    }
}

/// Send cleanup signal when subscription is dropped
impl Drop for AsyncInternalSubscription {
    fn drop(&mut self) {
        self.send_cleanup_signal();
    }
}

/// Asynchronous TCP message bus implementation
pub struct AsyncTcpMessageBus<S: AsyncStream = AsyncSocket> {
    connection: Arc<AsyncConnection<S>>,
    requests: Arc<SenderHash<RequestId>>,
    orders: Arc<SenderHash<OrderId>>,
    /// Order routes aliased under their live executions' ids, for the
    /// commission reports that follow. Pruned when the owning order
    /// subscription is cleaned up.
    executions: Arc<SenderHash<String>>,
    /// `executions` request routes aliased under the ids their replies list.
    /// Pruned when the owning request subscription is cleaned up.
    requested_executions: Arc<SenderHash<String>>,
    live_executions: LiveExecutions,
    shared_channels: SharedChannels,
    /// The order-update stream and the per-order status streams. A std lock
    /// inside, like the registries', so shutdown can close it from `Drop`.
    order_taps: Arc<OrderTaps<broadcast::Sender<RoutedItem>>>,
    /// Capacity of the market-data channels this bus creates, and the
    /// order-class floors' override when larger (see [`ChannelClass`]).
    /// Default `BROADCAST_CHANNEL_CAPACITY`; see `ClientBuilder::channel_capacity`.
    channel_capacity: usize,
    /// Channel for cleanup signals
    cleanup_sender: mpsc::UnboundedSender<CleanupSignal>,
    /// Held by a test to stall the cleanup task before its next signal.
    #[cfg(test)]
    cleanup_gate: Arc<tokio::sync::Mutex<()>>,
    /// Runtime the bus was built on; see [`AsyncMessageBus::runtime_handle`].
    runtime: Handle,
    /// Handle to the message processing task, set before `process_messages` returns.
    process_task: std::sync::Mutex<Option<task::JoinHandle<()>>>,
    /// Latching shutdown flag, shared with the connection so a reconnect in
    /// progress sees the request.
    shutdown: Arc<ShutdownSignal>,
    /// The client state TWS assigns (order-id floor, server version), refreshed
    /// by a reconnect's handshake and a listed foreign order. Installed once
    /// via [`Self::set_server_assigned`] before the processing task starts; absent in
    /// bus-only test fixtures, which never reconnect a client.
    server_assigned: OnceLock<ServerAssigned>,
    /// See [`AsyncMessageBus::session_generation`]; bumped in `reset_channels`.
    session_generation: AtomicU64,
    /// Outbound rate limiter, if the client was built with one. Installed
    /// once via [`Self::set_rate_limiter`] before any request is sent.
    rate_limiter: OnceLock<RateLimiter>,
    /// Session state, and what `wait_connected` awaits.
    connection_state: Arc<ConnectionSignal>,
    /// The session gate. The dispatcher holds it for write from failing the
    /// channels of a lost connection until the replayed handshake has the
    /// session live again; `write_now` holds it for read across its state
    /// check and its write. So a write either finishes before the reconnect
    /// starts, or is refused: none reaches the socket the reconnect installs
    /// until the handshake on it is done.
    session: tokio::sync::RwLock<()>,
}

impl<S: AsyncStream> Drop for AsyncTcpMessageBus<S> {
    fn drop(&mut self) {
        debug!("dropping async tcp message bus");
        // Latch both flags; the message loop and any reconnect in progress
        // observe them on their next check, and no `wait_connected` is left
        // waiting on a session that is going away.
        self.connection_state.shutdown();
        self.shutdown.request();
    }
}

impl<S: AsyncStream> AsyncTcpMessageBus<S> {
    /// Create a bus with the default channel capacity. Production goes
    /// through `with_channel_capacity` (the builder owns the default), so
    /// this exists for test fixtures that don't care about capacity.
    #[cfg(test)]
    pub fn new(connection: AsyncConnection<S>) -> Self {
        Self::with_channel_capacity(connection, BROADCAST_CHANNEL_CAPACITY)
    }

    /// Create a new async TCP message bus whose market-data channels hold up
    /// to `channel_capacity` frames per subscription before evicting the
    /// oldest. Order-class channels hold at least their [`ChannelClass`] floor.
    pub fn with_channel_capacity(connection: AsyncConnection<S>, channel_capacity: usize) -> Self {
        let (cleanup_sender, cleanup_receiver) = mpsc::unbounded_channel();

        let shutdown = connection.shutdown_signal();
        let order_taps = Arc::new(OrderTaps::new());

        let message_bus = Self {
            connection: Arc::new(connection),
            requests: Arc::new(SenderHash::new()),
            orders: Arc::new(SenderHash::new()),
            executions: Arc::new(SenderHash::new()),
            requested_executions: Arc::new(SenderHash::new()),
            live_executions: LiveExecutions::default(),
            shared_channels: SharedChannels::new(|request| ChannelClass::of_shared(request).capacity(channel_capacity)),
            order_taps,
            channel_capacity,
            cleanup_sender,
            #[cfg(test)]
            cleanup_gate: Arc::default(),
            runtime: Handle::current(),
            process_task: std::sync::Mutex::new(None),
            shutdown,
            server_assigned: OnceLock::new(),
            session_generation: AtomicU64::new(0),
            rate_limiter: OnceLock::new(),
            connection_state: Arc::new(ConnectionSignal::default()),
            session: tokio::sync::RwLock::new(()),
        };

        // Start cleanup task
        let requests = message_bus.requests.clone();
        let orders = message_bus.orders.clone();
        let executions = message_bus.executions.clone();
        let requested_executions = message_bus.requested_executions.clone();
        let order_taps = message_bus.order_taps.clone();
        #[cfg(test)]
        let cleanup_gate = message_bus.cleanup_gate.clone();

        // A signal can be processed arbitrarily long after the drop that sent
        // it — including after a newer subscription registered under the same
        // key — so removal is gated on the registration holding the signal's
        // lease, and that lease being dead. See `RouteTable::release` and
        // `AsyncInternalSubscription::send_cleanup_signal`.
        task::spawn(async move {
            let mut receiver = cleanup_receiver;
            while let Some(signal) = receiver.recv().await {
                #[cfg(test)]
                drop(cleanup_gate.lock().await);
                match signal {
                    CleanupSignal::Request(request_id, lease) => {
                        let removed = requests.release(request_id, &lease);
                        debug!("cleanup request channel {request_id}: removed={removed}");
                        requested_executions.prune_dead();
                    }
                    CleanupSignal::Order(order_id, lease) => {
                        let removed = orders.release(order_id, &lease);
                        debug!("cleanup order channel {order_id}: removed={removed}");
                        executions.prune_dead();
                    }
                    CleanupSignal::Shared(ticket) => {
                        // Shared channels are persistent and should not be removed
                        // They are created at initialization and reused across multiple requests
                        debug!("Subscription for shared channel {:?} ended (channel remains active)", ticket.message_type);
                    }
                    CleanupSignal::OrderUpdateStream(lease) => {
                        let removed = order_taps.release_updates(&lease);
                        debug!("cleanup order update stream: removed={removed}");
                    }
                    CleanupSignal::OrderStatus(order_id, lease) => order_taps.release_status(order_id, &lease),
                }
            }
        });

        message_bus
    }

    /// Installs the client state TWS assigns (order-id floor, server version),
    /// which a reconnect's handshake and a listed foreign order refresh. Called
    /// exactly once, before [`Self::process_messages`] starts the processing
    /// task.
    pub(crate) fn set_server_assigned(&self, state: ServerAssigned) {
        self.server_assigned.set(state).expect("server-assigned state installed twice");
    }

    /// Installs the outbound rate limiter. Called at most once, before the
    /// client sends anything.
    pub(crate) fn set_rate_limiter(&self, limiter: RateLimiter) {
        self.rate_limiter.set(limiter).expect("rate limiter installed twice");
    }

    /// Start processing messages from TWS
    pub fn process_messages(self: Arc<Self>) -> Result<(), Error> {
        let message_bus = self.clone();
        let shutdown = self.shutdown.clone();

        let handle = task::spawn(async move {
            loop {
                // The flag latches, so a request made while the loop was off
                // in `reconnect()` is still seen here.
                if shutdown.is_requested() {
                    debug!("Shutdown requested, stopping message processing");
                    break;
                }

                // Use select with shutdown notification instead of a polling sleep.
                // This prevents cancelling read_and_route_message mid-read, which
                // would corrupt the TCP stream (read_exact is not cancellation-safe).
                tokio::select! {
                    _ = shutdown.wait() => {
                        debug!("Shutdown notification received, stopping message processing");
                        break;
                    }
                    result = message_bus.read_and_route_message() => {
                        match result {
                            Ok(_) => continue,
                            Err(ref err) if err.is_read_timeout() => {
                                if message_bus.shutdown.is_requested() {
                                    debug!("dispatcher task exiting");
                                    break;
                                }
                                continue;
                            }
                            Err(ref err) if err.is_connection_lost() => {
                                error!("Connection error detected, attempting to reconnect: {err:?}");
                                message_bus.connection_state.set_disconnected();

                                // Fail every registered channel before
                                // reconnecting, not after: nothing they wait
                                // for can arrive on the dead session, and the
                                // reconnect can run for minutes.
                                message_bus.reset_channels().await;

                                // Waits out writes whose state check passed
                                // before the flip (a write stuck on the dead
                                // socket must not delay the failures above);
                                // every later one is refused until the session
                                // is live again.
                                let session = message_bus.session.write().await;

                                match message_bus.connection.reconnect().await {
                                    Ok(_) => {
                                        // Shutdown may have been requested while the
                                        // connect was in flight; the reconnect
                                        // succeeded anyway, so check before reporting
                                        // the session as live.
                                        if message_bus.shutdown.is_requested() {
                                            debug!("shutdown requested during reconnect; dispatcher task exiting");
                                            break;
                                        }

                                        // Before reporting the session as live; see
                                        // `ServerAssigned::refresh`.
                                        if let Some(state) = message_bus.server_assigned.get() {
                                            state.refresh(&message_bus.connection.connection_metadata().await);
                                        }

                                        info!("Successfully reconnected to TWS/Gateway");
                                        // Released before the state flips: `set_connected`
                                        // wakes `wait_connected`, and a woken caller's send
                                        // must not be refused. Until the flip,
                                        // `ensure_connected` still refuses.
                                        drop(session);
                                        message_bus.connection_state.set_connected();

                                        // The notice stream is the central carrier of
                                        // connection-status information (1100/1101/1102
                                        // land there), but TWS never sends socket reconnect
                                        // notices itself and does not replay restoration
                                        // notices on the new connection — so publish the
                                        // reconnect there as `Gap::Reconnected`.
                                        // Published after the session is live so a consumer
                                        // that resubscribes on it lands on the new session,
                                        // into maps the reset above can no longer wipe.
                                        message_bus.connection.notice_broadcaster.broadcast(Gap::Reconnected);
                                        message_bus.order_taps.reconnected();
                                    }
                                    // Shutdown was requested while reconnecting:
                                    // not a failure, and the flag is already
                                    // set, so just exit the task.
                                    Err(Error::Shutdown) => {
                                        debug!("shutdown requested during reconnect; dispatcher task exiting");
                                        break;
                                    }
                                    Err(e) => {
                                        error!("Failed to reconnect to TWS/Gateway: {e:?}");
                                        // Latched before `retire`'s shutdown, which
                                        // keeps it: later sends and waiters see
                                        // `ConnectionFailed`, not `Shutdown`.
                                        message_bus.connection_state.fail();
                                        break;
                                    }
                                }
                                continue;
                            }
                            Err(Error::Shutdown) => {
                                // `close` wakes a pending read this way; a clean disconnect, not a failure.
                                debug!("socket closed, stopping message processing");
                                break;
                            }
                            Err(err) => {
                                error!("Error processing message (shutting down): {err:?}");
                                // Nobody asked for this shutdown: report the
                                // session as failed.
                                message_bus.connection_state.fail();
                                break;
                            }
                        }
                    }
                }
            }

            // Every exit ends the session, so every exit clears the channels:
            // a reconnect that gave up or a fatal read error reaches here
            // without a shutdown request, and a live subscription holds the
            // bus, so without this its sender would never drop. Idempotent
            // when a shutdown already ran it.
            message_bus.retire().await;
        });

        *lock(&self.process_task) = Some(handle);

        Ok(())
    }

    /// Read a message and route it to the appropriate channel
    pub(crate) async fn read_and_route_message(&self) -> Result<(), Error> {
        let message = self.connection.read_message().await?;

        // Use common routing logic
        match determine_routing(&message) {
            RoutingDecision::ByRequestId(id) => self.route_to_request_channel(id, message).await,
            RoutingDecision::ByOrderId(order_id) => self.route_to_order_channel(order_id, message).await,
            RoutingDecision::ByMessageType(message_type) => self.route_to_shared_channel(message_type, message).await,
            RoutingDecision::Error(payload) => self.route_error_message(payload).await,
            RoutingDecision::Shutdown => {
                debug!("Received shutdown message, calling request_shutdown");
                self.request_shutdown();
                Err(Error::Shutdown)
            }
        }
    }

    /// The send gate: every bus-originated write checks here first, and is
    /// refused unless the session is live and not shutting down - with
    /// `Error::Reconnecting` while a reconnect may still bring it back,
    /// `Error::ConnectionFailed` once the reconnect gave up, and
    /// `Error::Shutdown` after a shutdown, so a caller can tell "wait" from
    /// "stop".
    ///
    /// Without it, a request sent while the connection is down would be lost
    /// on the dead socket - or, worse, interleave with the handshake the
    /// reconnect is writing on the new one - and the channel it registered
    /// would never be reset again, so its caller would await forever. Callers
    /// wait the reconnect out through `wait_connected` instead.
    ///
    /// On its own this check is a snapshot that races the dispatcher: a caller
    /// that passes here just before the state flips could still write, and that
    /// write could land in the handshake the reconnect is running on the new
    /// socket (#1171). `write_now` runs it under the `session` gate, which the
    /// dispatcher holds across the reconnect, so there the check and the write
    /// are one step and the race is closed.
    fn ensure_connected(&self) -> Result<(), Error> {
        self.connection_state.check()?;
        if self.shutdown.is_requested() {
            return Err(Error::Shutdown);
        }
        Ok(())
    }

    /// A refusal from the order taps, which close on shutdown, reported as
    /// why the session ended - `ConnectionFailed` when the client gave up on
    /// it, as the send gate does. Asked after the refusal: `fail` latches
    /// before the taps close, so the reason is always already set.
    fn ended_reason(&self, refusal: Error) -> Error {
        self.connection_state.check_ended().err().unwrap_or(refusal)
    }

    /// The one funnel for every bus-originated write, so no send can reach a
    /// socket the session no longer owns. The dispatcher's own reconnect
    /// handshake writes through `AsyncConnection`, not here.
    async fn write_message(&self, message: &[u8]) -> Result<(), Error> {
        self.throttle(message).await;
        self.write_now(message).await
    }

    /// Waits for the rate limiter, if any. Shared-channel paths call this
    /// before taking the `counts` lock, so a throttled request never holds up
    /// a cancel queued on that lock.
    async fn throttle(&self, message: &[u8]) {
        if let Some(limiter) = self.rate_limiter.get() {
            limiter.acquire(is_cancel_frame(message)).await;
        }
    }

    /// Writes without throttling; the connected check runs after any wait,
    /// under the `session` gate. The gate held for write is a reconnect in
    /// progress, whatever the state signal says yet, so the write is refused
    /// as `ensure_connected` would refuse it once the signal catches up.
    async fn write_now(&self, message: &[u8]) -> Result<(), Error> {
        self.write_gated(None, None, message, &AtomicBool::new(false)).await
    }

    /// Fail all registered channels with `Error::ConnectionReset`, before a
    /// reconnect is attempted.
    async fn reset_channels(&self) {
        debug!("resetting message bus channels");
        // Before failing the routes, so a subscription that reads the reset
        // already sees the new generation.
        let session = self.session_generation.fetch_add(1, Ordering::AcqRel) + 1;
        self.connection.notice_broadcaster.link.transport_lost(session);

        self.requests.fail_all(|| Error::ConnectionReset.into());
        self.orders.fail_all(|| Error::ConnectionReset.into());
        // Aliases of the routes just failed.
        self.executions.clear();
        self.requested_executions.clear();
        self.live_executions.clear();
        self.shared_channels.retire_session();
        // Shared writes can hold the count lock until their flush returns.
        self.connection.socket.sever();
        self.shared_channels.reset_counts().await;
        self.order_taps.reset();
    }

    /// Shut down, then release the socket, which retained clients and
    /// subscriptions would otherwise keep open. Idempotent.
    async fn retire(&self) {
        self.request_shutdown();
        self.connection.socket.close().await;
    }

    /// End every subscription with `Error::Shutdown`, then close the channels.
    /// Needs no runtime, so `Client::drop` runs it (`request_shutdown_sync`).
    fn request_shutdown(&self) {
        debug!("shutdown requested");

        // Both latch: the connection signal releases every `wait_connected`
        // with `Error::Shutdown`, and the shutdown flag stops the dispatcher.
        self.connection_state.shutdown();
        self.shutdown.request();

        // Fail every subscription, then drop its sender so it ends; the
        // sync bus does the same. Notice streams just end.
        self.requests.fail_all(|| Error::Shutdown.into());
        self.orders.fail_all(|| Error::Shutdown.into());
        // Execution aliases hold sender clones; clear them or the channels stay open.
        self.executions.clear();
        self.requested_executions.clear();
        self.live_executions.clear();
        self.shared_channels.close(|| Error::Shutdown.into());
        self.order_taps.close();

        self.connection.notice_broadcaster.close();
    }

    /// Route error message using routing decision
    async fn route_error_message(&self, payload: DecodedError) -> Result<(), Error> {
        let sent_to_update_stream = match order_update_notice(&payload) {
            Some(notice) => self.send_order_update_item(RoutedItem::Notice(notice)),
            None => false,
        };
        match classify_error(payload) {
            ErrorDisposition::NoticeOnly(notice) => {
                notice.log();
                self.connection.notice_broadcaster.broadcast(notice);
            }
            ErrorDisposition::NoticeAndFailOneShots(notice, error) => {
                notice.log();
                self.connection.notice_broadcaster.broadcast(notice);
                self.shared_channels.fail_one_shot_channels(|| RoutedItem::Error(error.clone()));
            }
            ErrorDisposition::NoticeAndOrders(notice, orders) => {
                notice.log();
                self.send_order_update_item(RoutedItem::Notice(notice.clone()));
                // An id with no live subscription (dropped, or placed by an
                // earlier session) has nothing to tell; the broadcast covers it.
                for order_id in &orders {
                    self.order_taps.publish_pending(*order_id, &notice);
                    let _ = self.orders.deliver(order_id, RoutedItem::Notice(notice.clone()));
                }
                self.connection.notice_broadcaster.broadcast(notice);
            }
            ErrorDisposition::NoticeAndPositions(notice) => {
                notice.log();
                self.shared_channels
                    .refuse(OutgoingMessages::RequestPositions, || RoutedItem::Notice(notice.clone()));
                self.connection.notice_broadcaster.broadcast(notice);
            }
            ErrorDisposition::Route(id, item) => {
                let floor = OrderId::from(self.connection.order_id_floor());
                self.order_taps.publish_rejection(id, &item, floor);
                self.deliver(id, item, sent_to_update_stream).await;
            }
        }
        Ok(())
    }

    /// Deliver a pre-classified Notice or Error to the request or order
    /// subscription its id names.
    async fn deliver(&self, id: WireId, item: RoutedItem, sent_to_update_stream: bool) {
        let unrouted = match id {
            WireId::Request(request_id) => self.requests.deliver(&request_id, item),
            WireId::Order(order_id) => self.orders.deliver(&order_id, item),
        };
        if let Err(item) = unrouted {
            if !sent_to_update_stream {
                log_orphan(id, &item);
            }
        }
    }

    /// Route a frame to the request its id names. Only a request-range id
    /// can name one ([`RequestId::from_raw`]); the types routed here are data
    /// messages, which no order subscription reads.
    async fn route_to_request_channel(&self, id: i32, message: ResponseMessage) -> Result<(), Error> {
        if let Some(request_id) = RequestId::from_raw(id) {
            let _ = self.requests.deliver(&request_id, message.into());
        }
        Ok(())
    }

    /// Route message to order-specific channel
    async fn route_to_order_channel(&self, order_id: i32, message: ResponseMessage) -> Result<(), Error> {
        let foreign = is_foreign(&message, self.connection.client_id);
        let message_order_id = message.order_id().map(OrderId::from);
        let message_request_id = message.request_id().and_then(RequestId::from_raw);
        let strategy = order_routing_strategy(message.message_type(), foreign, message_request_id.is_some());
        let routed = !foreign && strategy.copies_to_update_stream() && self.send_order_update(&message);

        if !foreign {
            self.order_taps.publish_status(&message);
        } else if let (Some(state), Some(order_id)) = (self.server_assigned.get(), listed_foreign_order(&message, foreign)) {
            state.raise_past_listed_order(order_id);
        }

        match strategy {
            OrderRoutingStrategy::OrderUpdateOnly => {}
            OrderRoutingStrategy::ExecutionData => {
                let execution_id = message.execution_id();
                if let Some(execution_id) = &execution_id {
                    self.live_executions.insert(execution_id);
                }
                let unrouted = match message_order_id {
                    Some(order_id) => self
                        .orders
                        .deliver_aliased(&order_id, message.into(), execution_id.as_ref(), &self.executions),
                    None => Err(message.into()),
                };
                if let Err(item) = unrouted {
                    if !routed {
                        warn!("could not route ExecutionData message {item:?}");
                    }
                }
            }
            OrderRoutingStrategy::ExecutionDataEnd => {
                let unrouted = match message_request_id {
                    Some(request_id) => self.requests.deliver(&request_id, message.into()),
                    None => Err(message.into()),
                };
                if let Err(item) = unrouted {
                    warn!("could not route ExecutionDataEnd message {item:?}");
                }
            }
            OrderRoutingStrategy::OrderAndShared => {
                let shared = self.shared_channels.send_message(message.message_type(), &message);
                let unrouted = match message_order_id {
                    Some(order_id) => self.orders.deliver(&order_id, message.into()).err(),
                    None => Some(message.into()),
                };
                if let Some(item) = unrouted {
                    if !shared && !routed {
                        warn!("could not route message {item:?}");
                    }
                }
            }
            OrderRoutingStrategy::ByExecutionId => {
                let Some(execution_id) = message.execution_id() else {
                    warn!("commission report without an execution id {message:?}");
                    return Ok(());
                };
                // Only the first report for a live fill reaches the live streams;
                // the copies in `executions` replies reach only the requests.
                let live_routed = if self.live_executions.take(&execution_id) {
                    let sent_to_update_stream = self.send_order_update(&message);
                    let delivered = self.executions.deliver(&execution_id, message.clone().into()).is_ok();
                    delivered || sent_to_update_stream
                } else {
                    false
                };
                let requested = self.requested_executions.deliver(&execution_id, message.into()).is_ok();
                if !live_routed && !requested {
                    debug!("commission report for an execution nothing awaits: {execution_id}");
                }
            }
            OrderRoutingStrategy::SharedOnly => {
                if !self.shared_channels.send_message(message.message_type(), &message) && !routed {
                    warn!("could not route message {:?}", message);
                }
            }
            OrderRoutingStrategy::ByRequestId => {
                let execution_id = message.execution_id();
                let unrouted = match message_request_id {
                    Some(request_id) => self
                        .requests
                        .deliver_aliased(&request_id, message.into(), execution_id.as_ref(), &self.requested_executions),
                    None => Err(message.into()),
                };
                if let Err(item) = unrouted {
                    debug!("execution answers no request: {item:?}");
                }
            }
            OrderRoutingStrategy::Ignore => {}
            OrderRoutingStrategy::ByOrderId => {
                let unrouted = if order_id >= 0 {
                    self.orders.deliver(&OrderId::from(order_id), message.into())
                } else {
                    Err(message.into())
                };
                if let Err(item) = unrouted {
                    if !routed {
                        warn!("could not route message {item:?}");
                    }
                }
            }
        }

        Ok(())
    }

    /// Register a channel of `class` under `id` in `routes`, optionally with
    /// an unread-item cap (which sets the capacity), then write the request.
    /// `key` names the registration for the cleanup signal that releases it.
    async fn open_route<K: Hash + Eq + Copy + Display + Debug + Send + Sync>(
        &self,
        routes: &SenderHash<K>,
        id: K,
        key: fn(K) -> RouteKey,
        message: Vec<u8>,
        route: RouteOptions,
    ) -> Result<AsyncInternalSubscription, Error> {
        let (class, bound, socket) = match route {
            RouteOptions::MarketData(bound) => (ChannelClass::MarketData, bound, None),
            RouteOptions::Order(socket) => (ChannelClass::Order, None, socket),
        };
        // Throttle before registering, so a modify or cancel waiting on the
        // rate limiter holds no route on the order id meanwhile. Order ids
        // are the only keys with several routes; for the others the order
        // makes no difference.
        self.ensure_connected()?;
        self.throttle(&message).await;
        // Read before the gate: a reset after this read ends the subscription
        // with the old session, and `write_in_session` refuses the write.
        let session = self.session_generation();
        self.ensure_connected()?;

        let capacity = bound.as_ref().map_or(class.capacity(self.channel_capacity), |bound| bound.limit + 1);
        let (sender, receiver) = broadcast::channel(capacity);
        let lease = Lease::new();
        let lease_ref = lease.downgrade();
        let reads = bound.as_ref().map(|_| Arc::new(AtomicUsize::new(0)));
        let route = match (bound, &reads) {
            (Some(bound), Some(reads)) => Route::bounded(sender, lease_ref.clone(), bound, reads.clone()),
            _ => Route::unbounded(sender, lease_ref.clone()),
        };
        routes.insert(id, route.unwritten());

        // Owned before the write: a caller that drops this future while the
        // write is pending (a timeout, a `select!`) drops the subscription with
        // it, and its cleanup signal releases the registration. Code after the
        // `await` never runs in that case. On a failed write below, the drop
        // sends a second, harmless signal: `release` spares a replacement.
        let subscription = AsyncInternalSubscription::with_cleanup(receiver, self.cleanup_sender.clone())
            .leased(lease, key(id))
            .in_session(session)
            .class(class);
        let subscription = match reads {
            Some(reads) => subscription.counting_reads(reads),
            None => subscription,
        };

        // The gate can close, or the session move on, between
        // `ensure_connected` and the write, so take the registration back out
        // on failure rather than leave a channel no reset will clear.
        // `remove_if_same` so a newer registration under the same id survives.
        if let Err(e) = self.write_in_session(session, socket, &message).await {
            routes.remove_if_same(id, &lease_ref);
            return Err(e);
        }
        // Only a written request can be the one an error on the id answers.
        routes.mark_written(&id, &lease_ref);

        Ok(subscription)
    }

    /// Route message to shared channel
    async fn route_to_shared_channel(&self, message_type: IncomingMessages, message: ResponseMessage) -> Result<(), Error> {
        if !self.shared_channels.send_message(message_type, &message) {
            // Nothing claimed the frame. Silent until now, which is why a
            // desynchronized stream looked identical to an idle one.
            report_unroutable_frame(&message, &self.connection.notice_broadcaster);
        }

        Ok(())
    }

    /// Send message to order update stream if it exists
    fn send_order_update(&self, message: &ResponseMessage) -> bool {
        self.send_order_update_item(message.clone().into())
    }

    fn send_order_update_item(&self, item: RoutedItem) -> bool {
        self.order_taps.send_update(item)
    }

    // Registers a subscription of `message_type` and writes its request;
    // `account` for account updates (see `SharedCounts`).
    async fn send_shared(
        &self,
        message_type: OutgoingMessages,
        account: Option<&AccountId>,
        message: Vec<u8>,
        expected_socket: Option<u64>,
    ) -> Result<AsyncInternalSubscription, Error> {
        // Read before the throttle, unlike `open_route`: the shared counts
        // are per session, so a reset during the wait refuses the request
        // with `Reconnecting` rather than send it into the new session.
        let session = self.session_generation();
        self.ensure_connected()?;
        self.throttle(&message).await;
        let socket = expected_socket.map(|socket| super::SocketRequest::new(socket, message_type));
        if socket.is_none() {
            super::refuse_while_tws_lost(message_type, self.connection.notice_broadcaster.link.tws())?;
        }
        let started = AtomicBool::new(false);
        let write = || self.write_gated(Some(session), socket, &message, &started);
        let shared = self.shared_channels.subscribe(message_type, account, &started, write).await?;

        Ok(AsyncInternalSubscription::with_cleanup(shared.receiver, self.cleanup_sender.clone())
            .shared(shared.ticket, shared.skip)
            .seeded(shared.seed)
            .in_session(session)
            .class(ChannelClass::of_shared(message_type)))
    }

    /// [`write_now`](Self::write_now) for a request whose subscription belongs to `session`:
    /// once a reset has started a later session, the write is refused with
    /// `Error::Reconnecting`, as a write during the reconnect is. Nothing is written, and the
    /// reset already ended the subscription, so a request written into the new session would
    /// stay live at TWS with no subscription to read or cancel it.
    async fn write_in_session(&self, session: u64, socket: Option<super::SocketRequest>, message: &[u8]) -> Result<(), Error> {
        self.write_gated(Some(session), socket, message, &AtomicBool::new(false)).await
    }

    /// The write under the `session` gate. A reset can still move the session on after the
    /// check, but the new socket is not dialed until the dispatcher holds the gate for write, so
    /// a write that passed the check reaches only the old session's socket.
    async fn write_gated(
        &self,
        session: Option<u64>,
        socket: Option<super::SocketRequest>,
        message: &[u8],
        started: &AtomicBool,
    ) -> Result<(), Error> {
        let Ok(_gate) = self.session.try_read() else {
            return Err(self.ended_reason(Error::Reconnecting));
        };
        // Before the session compare, so `ConnectionFailed` and `Shutdown` win over
        // `Reconnecting`.
        self.ensure_connected()?;
        // Before the session compare too: a reset moves both, and a replaced socket is
        // `SocketReplaced`, which resending on the same `on_socket` handle cannot clear.
        if let Some(socket) = socket {
            socket.check(&self.connection.notice_broadcaster.link)?;
        }
        if session.is_some_and(|session| session != self.session_generation()) {
            return Err(Error::Reconnecting);
        }
        self.connection.write_message_tracked(message, started).await
    }
}

enum RouteOptions {
    MarketData(Option<BufferBound>),
    Order(Option<super::SocketRequest>),
}

#[async_trait]
impl<S: AsyncStream> AsyncMessageBus for AsyncTcpMessageBus<S> {
    async fn send_request_capped(
        &self,
        request_id: RequestId,
        message: Vec<u8>,
        bound: Option<BufferBound>,
    ) -> Result<AsyncInternalSubscription, Error> {
        self.open_route(&self.requests, request_id, RouteKey::Request, message, RouteOptions::MarketData(bound))
            .await
    }

    async fn send_executions_request(
        &self,
        request_id: RequestId,
        message: Vec<u8>,
        expected_socket: Option<u64>,
    ) -> Result<AsyncInternalSubscription, Error> {
        let socket = expected_socket.map(|socket| super::SocketRequest::new(socket, OutgoingMessages::RequestExecutions));
        self.open_route(&self.requests, request_id, RouteKey::Request, message, RouteOptions::Order(socket))
            .await
    }

    async fn send_order_request(&self, order_id: OrderId, message: Vec<u8>) -> Result<AsyncInternalSubscription, Error> {
        self.open_route(&self.orders, order_id, RouteKey::Order, message, RouteOptions::Order(None))
            .await
    }

    async fn send_shared_request_on_socket(
        &self,
        message_type: OutgoingMessages,
        message: Vec<u8>,
        expected_socket: Option<u64>,
    ) -> Result<AsyncInternalSubscription, Error> {
        self.send_shared(message_type, None, message, expected_socket).await
    }

    async fn send_account_updates_request(&self, account: &AccountId, message: Vec<u8>) -> Result<AsyncInternalSubscription, Error> {
        self.send_shared(OutgoingMessages::RequestAccountData, Some(account), message, None).await
    }

    async fn cancel_shared_subscription(&self, ticket: SharedTicket, message: Option<Vec<u8>>) -> Result<(), Error> {
        // Throttled before the lock: some cancels (account updates) are
        // requests with an off flag and do wait.
        if let Some(message) = &message {
            self.throttle(message).await;
        }
        self.shared_channels
            .unsubscribe(ticket, || async move {
                match message {
                    Some(message) => self.write_now(&message).await,
                    None => Ok(()),
                }
            })
            .await
    }

    async fn send_message(&self, message: Vec<u8>) -> Result<(), Error> {
        self.write_message(&message).await
    }

    async fn send_market_data_type(&self, message: Vec<u8>) -> Result<(), Error> {
        // Remembered before the write: a reconnect between the two would
        // otherwise replay the previous type after this call returned Ok.
        self.connection.remember_market_data_type(message.clone());
        self.write_message(&message).await
    }

    async fn create_order_status_subscription(&self, order_id: OrderId) -> Result<AsyncInternalSubscription, Error> {
        // Not the send gate: nothing is written, and the stream may be
        // opened mid-reconnect.
        let capacity = ChannelClass::Order.capacity(self.channel_capacity);
        let NewTap { receiver, lease, .. } = self.order_taps.subscribe_status(order_id, capacity).map_err(|e| self.ended_reason(e))?;
        Ok(AsyncInternalSubscription::with_cleanup(receiver, self.cleanup_sender.clone())
            .leased(lease, RouteKey::OrderStatus(order_id))
            .in_session(self.session_generation())
            .class(ChannelClass::Order))
    }

    async fn create_order_update_subscription(&self) -> Result<AsyncInternalSubscription, Error> {
        let capacity = ChannelClass::OrderStream.capacity(self.channel_capacity);
        let NewTap { receiver, lease, .. } = self.order_taps.subscribe_updates(capacity).map_err(|e| self.ended_reason(e))?;
        Ok(AsyncInternalSubscription::with_cleanup(receiver, self.cleanup_sender.clone())
            .leased(lease, RouteKey::OrderUpdateStream)
            .in_session(self.session_generation())
            .class(ChannelClass::OrderStream))
    }

    fn notice_subscribe(&self) -> crate::subscriptions::notice_stream::async_impl::NoticeStream {
        crate::subscriptions::notice_stream::async_impl::NoticeStream::new(self.connection.notice_broadcaster.subscribe())
    }

    async fn ensure_shutdown(&self) {
        debug!("ensure_shutdown called");

        // Wakes the dispatcher's pending read, so the join below can't hang on it.
        self.retire().await;

        // Wait for the processing task to finish; the guard is dropped before the await.
        let task_handle = lock(&self.process_task).take();
        if let Some(handle) = task_handle {
            debug!("Waiting for processing task to finish");
            if let Err(e) = handle.await {
                warn!("Error joining processing task: {e}");
            }
            debug!("Processing task finished");
        }
    }

    fn request_shutdown_sync(&self) {
        self.request_shutdown();
    }

    async fn wait_connected(&self, deadline: Option<tokio::time::Instant>) -> Result<(), Error> {
        self.connection_state.wait_connected(deadline).await
    }

    fn is_connected(&self) -> bool {
        self.connection_state.is_connected() && !self.shutdown.is_requested()
    }

    fn session_generation(&self) -> u64 {
        self.session_generation.load(Ordering::Acquire)
    }

    fn link_state(&self) -> LinkState {
        self.connection.notice_broadcaster.link.state()
    }

    fn restored_outages(&self) -> RestoredOutages {
        self.connection.notice_broadcaster.link.restored_outages()
    }

    fn runtime_handle(&self) -> &Handle {
        &self.runtime
    }
}

#[cfg(test)]
mod memory;
#[cfg(test)]
pub(crate) use memory::MemoryStream;

#[cfg(test)]
pub(crate) mod test_listener;

#[cfg(test)]
#[path = "async_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "async_submission_tests.rs"]
mod submission_tests;
