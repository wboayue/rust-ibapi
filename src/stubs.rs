use std::{
    collections::{HashSet, VecDeque},
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        LazyLock, Mutex, RwLock,
    },
    time::Duration,
};

#[cfg(feature = "sync")]
use crossbeam::channel;

use crate::accounts::types::AccountId;
use crate::client::ids::{OrderId, RequestId};
use crate::messages::{OutgoingMessages, ResponseMessage};
use crate::transport::common::Lease;
use crate::transport::routing::{classify_error, determine_routing, ErrorDisposition, RoutingDecision};
use crate::transport::{RoutedItem, SharedTicket};
use crate::Error;

#[cfg(feature = "sync")]
use crate::transport::{InternalSubscription, MessageBus, Signal, SubscriptionBuilder};

#[cfg(feature = "async")]
use {
    crate::transport::{
        r#async::{AsyncInternalSubscription, CleanupSignal, RouteKey},
        AsyncMessageBus,
    },
    async_trait::async_trait,
    tokio::sync::{broadcast, oneshot},
};

#[cfg(feature = "async")]
pub(crate) const TEST_BROADCAST_CAPACITY: usize = 1024;

#[cfg(feature = "async")]
struct RequestSendStall {
    accepted: oneshot::Sender<()>,
    flushed: oneshot::Receiver<()>,
}

pub(crate) struct MessageBusStub {
    pub request_messages: RwLock<Vec<Vec<u8>>>,
    /// Pre-built responses, served in order.
    pub ordered_responses: Vec<ResponseMessage>,
    /// Responses for each request in turn, served before `ordered_responses`. See
    /// [`MessageBusStub::with_responses_per_request`].
    request_responses: Mutex<VecDeque<Vec<ResponseMessage>>>,
    /// The `limit` of each bounded `send_request_capped` call, in order. The stub
    /// doesn't enforce it; overflow is tested on the real buses.
    pub buffer_limits: RwLock<Vec<usize>>,
    /// The request id of each `send_executions_request` call, in order.
    #[cfg(feature = "async")]
    pub executions_requests: RwLock<Vec<RequestId>>,
    /// Requests still to be answered with [`Error::ConnectionReset`] before the
    /// configured responses are served. See [`MessageBusStub::with_connection_resets`].
    connection_resets: AtomicUsize,
    /// Request sends still to fail with [`Error::ConnectionReset`]; see
    /// [`MessageBusStub::fail_next_request_sends`].
    failing_request_sends: AtomicUsize,
    #[cfg(feature = "async")]
    request_send_stall: Mutex<Option<RequestSendStall>>,
    /// What `session_generation` reports; see [`MessageBusStub::start_new_session`].
    session_generation: AtomicU64,
    /// The runtime the stub was built on, if any; sync-only tests build it
    /// with none. See [`AsyncMessageBus::runtime_handle`].
    #[cfg(feature = "async")]
    runtime: Option<tokio::runtime::Handle>,
    /// The cleanup channel stubbed subscriptions signal on drop or cancel.
    /// Nothing reads it; the receiver is kept so sends succeed rather than
    /// logging a warning per subscription.
    #[cfg(feature = "sync")]
    signals: (channel::Sender<Signal>, channel::Receiver<Signal>),
    /// Senders of stubbed status streams, held so a stream stays open after
    /// its scripted items, as a real one does until its order ends.
    #[cfg(feature = "async")]
    status_senders: Mutex<Vec<broadcast::Sender<RoutedItem>>>,
    /// Keep every stubbed subscription open after its scripted items, as a
    /// real one is until TWS answers. See [`MessageBusStub::keeping_channels_open`].
    keep_open: AtomicBool,
    /// How long `wait_connected` takes, unless its deadline comes first. See [`MessageBusStub::with_reconnect_delay`].
    reconnect_delay: Duration,
    /// Every `sleep` asked of the bus, in order; none of them waits. See [`MessageBusStub::sleeps`].
    sleeps: Mutex<Vec<Duration>>,
    /// Set by the bus's shutdown request; `sleep` then returns [`Error::Shutdown`].
    shutdown_requested: AtomicBool,
    /// `wait_connected` reports the reconnect gave up. See [`MessageBusStub::with_failed_reconnect`].
    reconnect_fails: bool,
    /// What `send_message` does after recording the message. See [`MessageBusStub::with_failing_sends`].
    send_mode: SendMode,
    #[cfg(feature = "sync")]
    open_sync_senders: Mutex<Vec<channel::Sender<RoutedItem>>>,
    #[cfg(feature = "async")]
    open_async_senders: Mutex<Vec<broadcast::Sender<RoutedItem>>>,
    /// Never fed: the stub delivers no global notices, so no farm is broken.
    #[cfg(feature = "sync")]
    sync_farms: crate::transport::farm_watch::sync_impl::FarmWatch,
    #[cfg(feature = "async")]
    async_farms: crate::transport::farm_watch::async_impl::FarmWatch,
}

/// What `send_message` does after recording the message.
#[derive(Clone, Copy)]
enum SendMode {
    Succeed,
    /// Succeed until this many messages are recorded, then fail with `ConnectionReset`.
    FailAfter(usize),
    /// Fail with `Reconnecting` without recording the message.
    Refuse,
    #[cfg(feature = "async")]
    Stall,
}

// Separate tracking for order update subscriptions to maintain backward compatibility
static ORDER_UPDATE_SUBSCRIPTION_TRACKER: LazyLock<Mutex<HashSet<usize>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

impl MessageBusStub {
    #[cfg(feature = "async")]
    pub(crate) fn stall_next_request_send(&self) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
        let (accepted, acceptance) = oneshot::channel();
        let (flush, flushed) = oneshot::channel();
        *self.request_send_stall.lock().unwrap() = Some(RequestSendStall { accepted, flushed });
        (acceptance, flush)
    }

    pub(crate) fn fail_next_request_send(&self) {
        self.fail_next_request_sends(1);
    }

    /// Fail the next `count` request sends with [`Error::ConnectionReset`], each after
    /// recording its message.
    pub(crate) fn fail_next_request_sends(&self, count: usize) {
        self.failing_request_sends.store(count, Ordering::Relaxed);
    }

    fn check_request_send(&self, message: &[u8]) -> Result<(), Error> {
        if self
            .failing_request_sends
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
            .is_ok()
        {
            self.request_messages.write().unwrap().push(message.to_vec());
            return Err(Error::ConnectionReset);
        }
        Ok(())
    }

    /// Simulate a reconnect's reset: subscriptions made before it now belong
    /// to an earlier session.
    pub(crate) fn start_new_session(&self) {
        self.session_generation.fetch_add(1, Ordering::Relaxed);
    }

    /// The durations `sleep` was asked for, in order.
    pub(crate) fn sleeps(&self) -> Vec<Duration> {
        self.sleeps.lock().unwrap().clone()
    }

    fn record_sleep(&self, duration: Duration) -> Result<(), Error> {
        self.sleeps.lock().unwrap().push(duration);
        if self.shutdown_requested.load(Ordering::Relaxed) {
            return Err(Error::Shutdown);
        }
        Ok(())
    }
}

impl Default for MessageBusStub {
    fn default() -> Self {
        Self {
            request_messages: RwLock::new(vec![]),
            ordered_responses: vec![],
            request_responses: Mutex::default(),
            buffer_limits: RwLock::new(vec![]),
            #[cfg(feature = "async")]
            executions_requests: RwLock::new(vec![]),
            connection_resets: AtomicUsize::new(0),
            failing_request_sends: AtomicUsize::new(0),
            #[cfg(feature = "async")]
            request_send_stall: Mutex::default(),
            session_generation: AtomicU64::new(0),
            #[cfg(feature = "async")]
            runtime: tokio::runtime::Handle::try_current().ok(),
            #[cfg(feature = "sync")]
            signals: channel::unbounded(),
            #[cfg(feature = "async")]
            status_senders: Mutex::default(),
            keep_open: AtomicBool::new(false),
            reconnect_delay: Duration::ZERO,
            sleeps: Mutex::default(),
            shutdown_requested: AtomicBool::new(false),
            reconnect_fails: false,
            send_mode: SendMode::Succeed,
            #[cfg(feature = "sync")]
            open_sync_senders: Mutex::default(),
            #[cfg(feature = "async")]
            open_async_senders: Mutex::default(),
            #[cfg(feature = "sync")]
            sync_farms: Default::default(),
            #[cfg(feature = "async")]
            async_farms: Default::default(),
        }
    }
}

impl Drop for MessageBusStub {
    fn drop(&mut self) {
        // Clean up the subscription tracker to prevent test isolation issues
        let stub_id = self as *const _ as usize;
        ORDER_UPDATE_SUBSCRIPTION_TRACKER.lock().unwrap().remove(&stub_id);
    }
}

impl MessageBusStub {
    fn record_buffer_limit(&self, bound: Option<crate::transport::BufferBound>) {
        if let Some(bound) = bound {
            self.buffer_limits.write().unwrap().push(bound.limit);
        }
    }

    /// Construct a stub that plays back an ordered sequence of pre-built
    /// `ResponseMessage` values, typically from the proto builders in
    /// `testdata::builders`.
    pub fn with_ordered_responses(ordered_responses: Vec<ResponseMessage>) -> Self {
        let mut stub = Self::default();
        stub.ordered_responses = ordered_responses;
        stub
    }

    /// Answer the first requests with their own responses, one entry per request in order; later
    /// requests get none. For a request API that pages over several requests.
    pub fn with_responses_per_request(responses: Vec<Vec<ResponseMessage>>) -> Self {
        let stub = Self::default();
        *stub.request_responses.lock().unwrap() = responses.into();
        stub
    }

    /// Answer the first `count` requests with [`Error::ConnectionReset`] before
    /// serving the configured responses.
    ///
    /// The real transport synthesizes `ConnectionReset` in its reconnect path
    /// (`fail_all`), which the stub bypasses — so before this existed, no test
    /// could reach the retry wiring every one-shot request goes through (#741),
    /// only the combinator in `src/common/retry.rs`. The assertion is a resend
    /// count: `request_messages().len()` is the number of attempts, because each
    /// retry re-encodes and re-sends.
    ///
    /// Same move as #735 made for error frames — a fixture that lies about what
    /// the wire produces makes the tests that depend on it worthless.
    pub fn with_connection_resets(self, count: usize) -> Self {
        self.connection_resets.store(count, Ordering::SeqCst);
        self
    }

    /// Keep each subscription's channel open after the configured responses
    /// instead of closing it, so a reader waits as it would for a frame TWS
    /// has not sent; for timeout tests.
    pub fn keeping_channels_open(self) -> Self {
        self.keep_open.store(true, Ordering::SeqCst);
        self
    }

    /// Deliver `item` to every subscription kept open by
    /// [`Self::keeping_channels_open`], as a frame arriving after the scripted ones.
    pub(crate) fn send_to_open_subscriptions(&self, item: RoutedItem) {
        #[cfg(feature = "sync")]
        for sender in self.open_sync_senders.lock().unwrap().iter() {
            let _ = sender.send(item.clone());
        }
        #[cfg(feature = "async")]
        for sender in self.open_async_senders.lock().unwrap().iter() {
            let _ = sender.send(item.clone());
        }
    }

    /// Make each `wait_connected` take `delay`, as a reconnect does; with
    /// [`Self::with_connection_resets`], a retry resumes only after it.
    pub fn with_reconnect_delay(mut self, delay: Duration) -> Self {
        self.reconnect_delay = delay;
        self
    }

    /// Make each `wait_connected` fail with [`Error::ConnectionFailed`], as it
    /// does once the reconnect gave up.
    pub fn with_failed_reconnect(mut self) -> Self {
        self.reconnect_fails = true;
        self
    }

    /// Make each `send_message` fail with [`Error::ConnectionReset`] after
    /// recording it, as a write to a lost connection does.
    pub fn with_failing_sends(mut self) -> Self {
        self.send_mode = SendMode::FailAfter(0);
        self
    }

    /// Make each `send_message` fail with [`Error::Reconnecting`] without recording the
    /// message, as a request refused while the client reconnects is: nothing reaches the wire.
    /// The real bus's refusal is pinned by the transport tests
    /// `sends_are_refused_while_disconnected` and `sends_are_refused_during_the_reconnect_handshake`.
    pub fn with_refused_sends(mut self) -> Self {
        self.send_mode = SendMode::Refuse;
        self
    }

    /// Let the first `n` messages send, then make each later `send_message` fail with
    /// [`Error::ConnectionReset`] after recording it, as a connection lost partway through a
    /// multi-order submit does.
    pub fn with_sends_failing_after(mut self, n: usize) -> Self {
        self.send_mode = SendMode::FailAfter(n);
        self
    }

    /// Make each async `send_message` record its message, then never
    /// complete, as a write stuck on a peer that stopped reading does.
    #[cfg(feature = "async")]
    pub fn with_stalled_sends(mut self) -> Self {
        self.send_mode = SendMode::Stall;
        self
    }

    /// What `wait_connected` returns once its delay has passed.
    fn reconnect_outcome(&self) -> Result<(), Error> {
        if self.reconnect_fails {
            Err(Error::ConnectionFailed)
        } else {
            Ok(())
        }
    }

    pub fn request_messages(&self) -> Vec<Vec<u8>> {
        self.request_messages.read().unwrap().clone()
    }

    /// Configured responses as the dispatcher would deliver them.
    ///
    /// The stub has no dispatcher, so it used to hand every fixture over as
    /// `RoutedItem::Response` — including `Error` frames, which the real
    /// transport never does. That gap is why decoders grew unreachable
    /// `IncomingMessages::Error` arms and why tests asserting them passed:
    /// only a stub could produce the input. Classifying here keeps the
    /// fixture-side contract the same as the wire-side one.
    ///
    /// This is the same blind spot `debug_assert_request_id_routable` covers
    /// from the routing side — stub tests inject below `determine_routing`.
    pub(crate) fn routed_items(&self) -> Vec<RoutedItem> {
        self.ordered_responses.iter().cloned().map(classify_like_dispatcher).collect()
    }

    /// What one request's subscription receives.
    ///
    /// Identical to [`Self::routed_items`] unless the stub was built with
    /// [`Self::with_connection_resets`], in which case the leading requests get
    /// a reset instead — the transport delivers one to every in-flight
    /// subscription when the socket drops, and delivers no responses at all.
    /// After the resets, a stub built with [`Self::with_responses_per_request`]
    /// gives the leading requests their own responses.
    fn routed_items_for_request(&self) -> Vec<RoutedItem> {
        let remaining = self.connection_resets.load(Ordering::SeqCst);
        if remaining > 0 {
            self.connection_resets.store(remaining - 1, Ordering::SeqCst);
            return vec![RoutedItem::Error(Error::ConnectionReset)];
        }
        if let Some(responses) = self.request_responses.lock().unwrap().pop_front() {
            return responses.into_iter().map(classify_like_dispatcher).collect();
        }
        self.routed_items()
    }

    /// Record the outbound request and hand back a subscription pre-loaded with
    /// the configured responses. Every async `send_*` differs only in the id or
    /// message-type argument it ignores. The subscription carries no cleanup
    /// signal, so a shared request built through the stub is not tagged with
    /// its request type and its drop does not take the shared-cancel path.
    #[cfg(feature = "async")]
    fn seeded_subscription(&self, message: Vec<u8>) -> AsyncInternalSubscription {
        self.request_messages.write().unwrap().push(message);

        let (sender, receiver) = broadcast::channel(TEST_BROADCAST_CAPACITY);
        for item in self.routed_items_for_request() {
            sender.send(item).unwrap();
        }
        if self.keep_open.load(Ordering::SeqCst) {
            self.open_async_senders.lock().unwrap().push(sender.clone());
        }

        AsyncInternalSubscription::new(receiver).in_session(self.session_generation.load(Ordering::Relaxed))
    }
}

/// Apply the dispatcher's classification to a fixture. The stub has no channel
/// map, so the routing *target* is irrelevant here — only the classification is,
/// and it covers both types the dispatcher intercepts before routing
/// (`DISPATCHER_INTERCEPTED` in `src/subscriptions/response_message_ids_tests.rs`).
fn classify_like_dispatcher(message: ResponseMessage) -> RoutedItem {
    match determine_routing(&message) {
        RoutingDecision::Error(payload) => match classify_error(payload) {
            // A request-scoped error or warning goes to its subscription.
            ErrorDisposition::Route(_, item) => item,
            // Request-less: a warning is informational, a hard error fails the
            // in-flight one-shot. The stub has exactly one channel, so both
            // land here rather than on a notice broadcaster.
            ErrorDisposition::NoticeOnly(notice) | ErrorDisposition::NoticeAndOrders(notice, _) | ErrorDisposition::NoticeAndPositions(notice) => {
                RoutedItem::Notice(notice)
            }
            ErrorDisposition::NoticeAndFailOneShots(_, error) => RoutedItem::Error(error),
        },
        // Ends the dispatcher loop on a real transport, so it never reaches a
        // decoder there either.
        RoutingDecision::Shutdown => RoutedItem::Error(Error::Shutdown),
        _ => message.into(),
    }
}

#[cfg(feature = "sync")]
impl MessageBus for MessageBusStub {
    fn send_request_capped(
        &self,
        request_id: RequestId,
        message: &[u8],
        bound: Option<crate::transport::BufferBound>,
        deadline: Option<std::time::Instant>,
    ) -> Result<InternalSubscription, Error> {
        if deadline.is_some_and(|deadline| deadline <= std::time::Instant::now()) {
            return Err(Error::Timeout);
        }
        self.check_request_send(message)?;
        self.record_buffer_limit(bound);
        Ok(mock_request(self, MockRoute::Request(request_id), message))
    }

    fn send_order_request(&self, order_id: OrderId, message: &[u8]) -> Result<InternalSubscription, Error> {
        Ok(mock_request(self, MockRoute::Order(order_id), message))
    }

    fn send_message(&self, message: &[u8]) -> Result<(), Error> {
        if let SendMode::Refuse = self.send_mode {
            return Err(Error::Reconnecting);
        }
        self.request_messages.write().unwrap().push(message.to_vec());
        match self.send_mode {
            SendMode::FailAfter(n) if self.request_messages.read().unwrap().len() > n => Err(Error::ConnectionReset),
            _ => Ok(()),
        }
    }

    fn send_market_data_type(&self, message: &[u8]) -> Result<(), Error> {
        self.request_messages.write().unwrap().push(message.to_vec());
        Ok(())
    }

    fn create_order_status_subscription(&self, order_id: OrderId) -> Result<InternalSubscription, Error> {
        // Nothing is written, so nothing is recorded.
        let (sender, receiver) = channel::unbounded();
        for item in self.routed_items_for_request() {
            sender.send(item).unwrap();
        }
        Ok(SubscriptionBuilder::new()
            .receiver(receiver)
            .sender(sender)
            .signaler(self.signals.0.clone())
            .lease(Lease::new())
            .order_status(order_id)
            .build())
    }

    fn create_order_update_subscription(&self) -> Result<InternalSubscription, Error> {
        // Use pointer address as unique identifier for this stub instance
        let stub_id = self as *const _ as usize;

        let mut tracker = ORDER_UPDATE_SUBSCRIPTION_TRACKER.lock().unwrap();
        if !tracker.insert(stub_id) {
            return Err(Error::AlreadySubscribed);
        }
        drop(tracker); // Release lock early

        let (sender, receiver) = channel::unbounded();

        // Send any pre-configured response messages
        for item in self.routed_items() {
            sender.send(item).unwrap();
        }

        let subscription = SubscriptionBuilder::new()
            .receiver(receiver)
            .signaler(self.signals.0.clone())
            .lease(Lease::new())
            .build();

        Ok(subscription)
    }

    fn send_shared_request(&self, message_type: OutgoingMessages, message: &[u8]) -> Result<InternalSubscription, Error> {
        Ok(mock_request(self, MockRoute::Shared(message_type), message))
    }

    fn send_account_updates_request(&self, _account: &AccountId, message: &[u8]) -> Result<InternalSubscription, Error> {
        MessageBus::send_shared_request(self, OutgoingMessages::RequestAccountData, message)
    }

    fn cancel_shared_subscription(&self, _ticket: SharedTicket, packet: Option<&[u8]>) -> Result<(), Error> {
        if let Some(packet) = packet {
            self.request_messages.write().unwrap().push(packet.to_vec());
        }
        Ok(())
    }

    fn notice_subscribe(&self) -> crate::subscriptions::notice_stream::sync_impl::NoticeStream {
        // No global notices delivered through the stub; hand back an empty,
        // already-closed channel so callers see end-of-stream cleanly.
        let (_sender, receiver) = channel::unbounded();
        crate::subscriptions::notice_stream::sync_impl::NoticeStream::new(receiver)
    }

    fn ensure_shutdown(&self) {
        self.shutdown_requested.store(true, Ordering::Relaxed);
    }

    fn wait_connected(&self, deadline: Option<std::time::Instant>) -> Result<(), Error> {
        if !self.reconnect_delay.is_zero() {
            let reconnected = std::time::Instant::now() + self.reconnect_delay;
            if let Some(deadline) = deadline.filter(|deadline| *deadline < reconnected) {
                std::thread::sleep(deadline.saturating_duration_since(std::time::Instant::now()));
                return Err(Error::Timeout);
            }
            std::thread::sleep(self.reconnect_delay);
        }
        self.reconnect_outcome()
    }

    fn sleep(&self, duration: Duration) -> Result<(), Error> {
        self.record_sleep(duration)
    }

    fn is_connected(&self) -> bool {
        true // Stub always returns connected
    }

    fn session_generation(&self) -> u64 {
        self.session_generation.load(Ordering::Relaxed)
    }

    fn farm_watch(&self) -> &crate::transport::farm_watch::sync_impl::FarmWatch {
        &self.sync_farms
    }

    // fn process_messages(&mut self, _server_version: i32) -> Result<(), Error> {
    //     Ok(())
    // }
}

#[cfg(feature = "sync")]
enum MockRoute {
    Request(RequestId),
    Order(OrderId),
    Shared(OutgoingMessages),
}

#[cfg(feature = "sync")]
fn mock_request(stub: &MessageBusStub, route: MockRoute, message: &[u8]) -> InternalSubscription {
    stub.request_messages.write().unwrap().push(message.to_vec());

    let (sender, receiver) = channel::unbounded();

    for item in stub.routed_items_for_request() {
        sender.send(item).unwrap();
    }
    if stub.keep_open.load(Ordering::SeqCst) {
        stub.open_sync_senders.lock().unwrap().push(sender.clone());
    }

    let subscription = SubscriptionBuilder::new()
        .signaler(stub.signals.0.clone())
        .lease(Lease::new())
        .receiver(receiver)
        .session(stub.session_generation.load(Ordering::Relaxed));
    match route {
        MockRoute::Request(request_id) => subscription.request_id(request_id),
        MockRoute::Order(order_id) => subscription.order_id(order_id),
        MockRoute::Shared(message_type) => subscription.shared(SharedTicket { message_type, generation: 0 }),
    }
    .build()
}

#[cfg(feature = "async")]
#[async_trait]
impl AsyncMessageBus for MessageBusStub {
    async fn send_request_capped(
        &self,
        _request_id: RequestId,
        message: Vec<u8>,
        bound: Option<crate::transport::BufferBound>,
        admission: Option<crate::transport::r#async::WriteAdmission>,
    ) -> Result<AsyncInternalSubscription, Error> {
        if let Some(admission) = admission {
            admission.ensure_open()?;
        }
        self.check_request_send(&message)?;
        self.record_buffer_limit(bound);
        let subscription = self.seeded_subscription(message);
        let stall = self.request_send_stall.lock().unwrap().take();
        if let Some(stall) = stall {
            let _ = stall.accepted.send(());
            let _ = stall.flushed.await;
        }
        Ok(subscription)
    }

    async fn send_executions_request(&self, request_id: RequestId, message: Vec<u8>) -> Result<AsyncInternalSubscription, Error> {
        self.executions_requests.write().unwrap().push(request_id);
        Ok(self.seeded_subscription(message))
    }

    async fn send_order_request(&self, _order_id: OrderId, message: Vec<u8>) -> Result<AsyncInternalSubscription, Error> {
        Ok(self.seeded_subscription(message))
    }

    async fn send_shared_request(&self, _message_type: OutgoingMessages, message: Vec<u8>) -> Result<AsyncInternalSubscription, Error> {
        Ok(self.seeded_subscription(message))
    }

    async fn send_account_updates_request(&self, _account: &AccountId, message: Vec<u8>) -> Result<AsyncInternalSubscription, Error> {
        AsyncMessageBus::send_shared_request(self, OutgoingMessages::RequestAccountData, message).await
    }

    async fn send_message(&self, message: Vec<u8>) -> Result<(), Error> {
        if let SendMode::Refuse = self.send_mode {
            return Err(Error::Reconnecting);
        }
        self.request_messages.write().unwrap().push(message);
        match self.send_mode {
            SendMode::Succeed | SendMode::Refuse => Ok(()),
            SendMode::FailAfter(n) if self.request_messages.read().unwrap().len() > n => Err(Error::ConnectionReset),
            SendMode::FailAfter(_) => Ok(()),
            SendMode::Stall => std::future::pending().await,
        }
    }

    async fn send_market_data_type(&self, message: Vec<u8>) -> Result<(), Error> {
        self.request_messages.write().unwrap().push(message);
        Ok(())
    }

    async fn cancel_shared_subscription(&self, _ticket: SharedTicket, message: Option<Vec<u8>>) -> Result<(), Error> {
        if let Some(message) = message {
            self.request_messages.write().unwrap().push(message);
        }
        Ok(())
    }

    async fn create_order_status_subscription(&self, _order_id: OrderId) -> Result<AsyncInternalSubscription, Error> {
        // Nothing is written, so nothing is recorded.
        let (sender, receiver) = broadcast::channel(TEST_BROADCAST_CAPACITY);
        for item in self.routed_items_for_request() {
            sender.send(item).unwrap();
        }
        self.status_senders.lock().unwrap().push(sender);
        Ok(AsyncInternalSubscription::new(receiver))
    }

    async fn create_order_update_subscription(&self) -> Result<AsyncInternalSubscription, Error> {
        let stub_id = self as *const _ as usize;
        let mut tracker = ORDER_UPDATE_SUBSCRIPTION_TRACKER.lock().unwrap();
        if !tracker.insert(stub_id) {
            return Err(Error::AlreadySubscribed);
        }
        drop(tracker);

        let (sender, receiver) = broadcast::channel(TEST_BROADCAST_CAPACITY);

        // Send pre-configured response messages
        for item in self.routed_items() {
            sender.send(item).unwrap();
        }

        let (cleanup_sender, mut cleanup_receiver) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Some(signal) = cleanup_receiver.recv().await {
                if matches!(signal, CleanupSignal::OrderUpdateStream(_)) {
                    ORDER_UPDATE_SUBSCRIPTION_TRACKER.lock().unwrap().remove(&stub_id);
                    break;
                }
            }
        });

        Ok(AsyncInternalSubscription::with_cleanup(receiver, cleanup_sender).leased(Lease::new(), RouteKey::OrderUpdateStream))
    }

    fn notice_subscribe(&self) -> crate::subscriptions::notice_stream::async_impl::NoticeStream {
        // No global notices delivered through the stub; the broadcast channel
        // closes immediately so callers see end-of-stream cleanly.
        let (_sender, receiver) = broadcast::channel(1);
        crate::subscriptions::notice_stream::async_impl::NoticeStream::new(receiver)
    }

    async fn ensure_shutdown(&self) {
        // No-op for test stub
    }

    fn request_shutdown_sync(&self) {
        self.shutdown_requested.store(true, Ordering::Relaxed);
    }

    async fn wait_connected(&self, deadline: Option<tokio::time::Instant>) -> Result<(), Error> {
        // Even a zero sleep yields, letting a dropped subscription's spawned
        // cancel run before the retry; tests counting requests rely on it not.
        if !self.reconnect_delay.is_zero() {
            let reconnected = tokio::time::Instant::now() + self.reconnect_delay;
            if let Some(deadline) = deadline.filter(|deadline| *deadline < reconnected) {
                tokio::time::sleep_until(deadline).await;
                return Err(Error::Timeout);
            }
            tokio::time::sleep_until(reconnected).await;
        }
        self.reconnect_outcome()
    }

    async fn sleep(&self, duration: Duration) -> Result<(), Error> {
        self.record_sleep(duration)
    }

    fn is_connected(&self) -> bool {
        true // Stub always returns connected
    }

    fn session_generation(&self) -> u64 {
        self.session_generation.load(Ordering::Relaxed)
    }

    fn runtime_handle(&self) -> &tokio::runtime::Handle {
        self.runtime.as_ref().expect("MessageBusStub built outside a Tokio runtime")
    }

    fn farm_watch(&self) -> &crate::transport::farm_watch::async_impl::FarmWatch {
        &self.async_farms
    }
}

#[cfg(test)]
#[path = "stubs_tests.rs"]
mod tests;
