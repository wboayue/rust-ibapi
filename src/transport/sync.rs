//! This module implements a message bus for handling communications with TWS.
//! It provides functionality for routing requests from the Client to TWS,
//! and responses from TWS back to the Client.

use std::collections::HashSet;
use std::fmt::{Debug, Display};
use std::io::prelude::*;
use std::io::BufReader;
use std::net::TcpStream;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, RwLock, TryLockError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam::channel::{self, Receiver, Sender};
use log::{debug, error, info, trace, warn};

use crate::accounts::AccountId;
use crate::client::ids::{OrderId, RequestId, WireId};
use crate::client::server_assigned::ServerAssigned;
use crate::connection::common::STARTUP_STALL;
use crate::connection::sync::Connection;

use super::account_snapshot::AccountSnapshot;
use super::common::{lock, log_orphan, report_unroutable_frame, validate_frame_length, write_lock, Lease, LeaseRef, LiveExecutions};
use super::link_state::{LinkState, LinkWatch, RestoredOutages};
use super::order_taps::{NewTap, OrderTaps};
use super::rate_limiter::RateLimiter;
use super::raw_capture::RawFrameTap;
use super::route_table::{Registration, RouteTable, WriteState};
use super::routing::{
    classify_error, determine_routing, is_foreign, listed_foreign_order, order_routing_strategy, order_update_notice, DecodedError, ErrorDisposition,
    OrderRoutingStrategy, RoutingDecision,
};
use super::{
    Admit, BoundState, BufferBound, InternalSubscription, MessageBus, ReplySkip, Response, RoutedItem, SharedCounts, SharedTicket, Signal,
    SubscriptionBuilder, UnansweredReplies,
};
use crate::messages::{is_cancel_frame, shared_channel_configuration, IncomingMessages, OutgoingMessages, ResponseMessage};
use crate::notices::NoticeEvent;
use crate::subscriptions::notice_stream::sync_impl::NoticeStream;
use crate::subscriptions::Gap;
use crate::Error;

const TWS_READ_TIMEOUT: Duration = Duration::from_secs(1);

/// How long a frame may stall after its first byte before the read gives up
/// and the dispatcher reconnects. A healthy gateway never pauses this long
/// inside a frame.
const MID_FRAME_STALL: Duration = Duration::from_secs(30);

/// [`MID_FRAME_STALL`] in read timeouts: [`FrameRead`] counts timeouts rather
/// than reading a clock.
const MID_FRAME_TIMEOUT_LIMIT: u32 = (MID_FRAME_STALL.as_millis() / TWS_READ_TIMEOUT.as_millis()) as u32;
const _: () = assert!(MID_FRAME_TIMEOUT_LIMIT > 0, "MID_FRAME_STALL must exceed TWS_READ_TIMEOUT");

/// [`STARTUP_STALL`] in read timeouts, counted like [`MID_FRAME_TIMEOUT_LIMIT`].
pub(crate) const STARTUP_TIMEOUT_LIMIT: u32 = (STARTUP_STALL.as_millis() / TWS_READ_TIMEOUT.as_millis()) as u32;
const _: () = assert!(STARTUP_TIMEOUT_LIMIT > 0, "STARTUP_STALL must exceed TWS_READ_TIMEOUT");

/// Queue depth at which (and at every further multiple of which) a growing
/// sync channel logs a warning. Sync channels are unbounded — they never drop,
/// so the failure mode of a stalled consumer is silent memory growth. The
/// watermark makes it loud without changing the lossless semantics; see
/// #779 and #896.
const BACKLOG_WATERMARK: usize = 10_000;

/// `true` exactly when `depth` sits on a watermark multiple — one warning per
/// 10k messages of backlog, not one per message. The dispatcher is the sole
/// producer and reads the depth after each single-message send, so an upward
/// crossing cannot skip past the multiple.
fn backlog_watermark_crossed(depth: usize) -> bool {
    depth > 0 && depth.is_multiple_of(BACKLOG_WATERMARK)
}

/// Warn when a queue's depth crosses a watermark; `label` names the queue.
pub(super) fn warn_if_backlogged(label: std::fmt::Arguments<'_>, depth: usize) {
    if backlog_watermark_crossed(depth) {
        warn!("{label} at {depth} messages and growing — consumer is stalling");
    }
}

// One live subscription to a shared (id-less) request. Registered under
// every response type of its request mapping; `sender` feeds its own queue.
#[derive(Debug)]
struct SharedSubscriber {
    request: OutgoingMessages,
    responses: &'static [IncomingMessages],
    sender: Sender<RoutedItem>,
    lease: LeaseRef,
    // The earlier replies this subscription passes over; see `UnansweredReplies`.
    skip: ReplySkip,
}

impl SharedSubscriber {
    fn receives(&self, message_type: IncomingMessages) -> bool {
        self.responses.contains(&message_type)
    }

    // Queues `item`; `false` when the queue is gone (its handle was dropped
    // and the cleanup signal has not been processed yet), so the caller
    // removes this registration.
    fn deliver(&self, item: RoutedItem) -> bool {
        match self.sender.send(item) {
            Ok(()) => {
                warn_if_backlogged(format_args!("shared channel for {:?}", self.request), self.sender.len());
                true
            }
            Err(_) => {
                debug!("shared subscription {:?} dropped: removed", self.request);
                false
            }
        }
    }
}

// The live subscriptions and the replies outstanding ahead of a new one,
// under one lock: a new subscription's skip count and the end markers the
// dispatcher delivers to it then agree.
#[derive(Debug, Default)]
struct SharedSubscribers {
    live: Vec<SharedSubscriber>,
    unanswered: UnansweredReplies,
    // The live account-updates stream's latest frames, recorded under the
    // lock that delivers them, so a seeded subscription neither misses nor
    // repeats a frame.
    account: AccountSnapshot,
}

// What a new shared subscription does with the account-updates record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Seed {
    // Not an account-updates subscription.
    None,
    // The first subscription to an account: its stream is recorded.
    StartRecording,
    // A second subscription to the live account: it writes nothing and
    // starts from the stream's latest frames.
    FromStream,
}

// For requests without an identifier, responses are routed by message type
// to every live subscription of a request mapped to that type. Each
// subscription owns its own queue (like the async broadcast `resubscribe`),
// so every subscriber sees every frame, nothing dispatched before it
// subscribed reaches it, and nothing is queued for a subscriber that no
// longer exists.
#[derive(Debug)]
struct SharedChannels {
    // Every response type of `CHANNEL_MAPPINGS`; a frame of one of these
    // types is a shared response whether or not anybody is subscribed.
    response_types: HashSet<IncomingMessages>,
    // Live subscriptions, added in `send_shared_request` and removed by the
    // cleanup thread on cancel or drop or, lazily, when a send finds the
    // queue gone.
    subscribers: Mutex<SharedSubscribers>,
    // Live subscriptions per request type; see `SharedCounts`.
    counts: Mutex<SharedCounts>,
}

impl SharedChannels {
    pub fn new() -> Self {
        Self {
            response_types: shared_channel_configuration::CHANNEL_MAPPINGS
                .iter()
                .flat_map(|mapping| mapping.responses.iter().copied())
                .collect(),
            subscribers: Mutex::new(SharedSubscribers::default()),
            counts: Mutex::new(SharedCounts::default()),
        }
    }

    fn subscribers(&self) -> MutexGuard<'_, SharedSubscribers> {
        lock(&self.subscribers)
    }

    // Registers `sender` for every response type of `request`, counting the
    // request as unanswered, and returns its entry in `UnansweredReplies`.
    // A second account-updates subscription to the live account first gets
    // the stream's latest frames (`seed`); the first one starts recording
    // them. Panics if `request` has no mapping.
    fn add(&self, request: OutgoingMessages, sender: Sender<RoutedItem>, lease: LeaseRef, seed: Seed) -> Option<u64> {
        let responses = shared_channel_configuration::response_types(request)
            .unwrap_or_else(|| panic!("unsupported request message {request:?}. check mapping in messages::shared_channel_configuration"));
        let mut subscribers = self.subscribers();
        match seed {
            Seed::None => {}
            Seed::StartRecording => subscribers.account.start(),
            Seed::FromStream => {
                for frame in subscribers.account.seed() {
                    // The receiver is held by the caller, so the send succeeds.
                    let _ = sender.send(frame.into());
                }
            }
        }
        let skip = subscribers.unanswered.add(request);
        subscribers.live.push(SharedSubscriber {
            request,
            responses,
            sender,
            lease,
            skip,
        });
        skip.reply
    }

    // Removes the subscription holding `lease`, if still registered.
    fn remove(&self, lease: &LeaseRef) {
        let mut subscribers = self.subscribers();
        let before = subscribers.live.len();
        subscribers.live.retain(|subscriber| !subscriber.lease.is(lease));
        debug!("cleanup shared subscription: removed={}", before != subscribers.live.len());
    }

    fn is_shared_response(&self, message_type: IncomingMessages) -> bool {
        self.response_types.contains(&message_type)
    }

    // Registers `sender` for a new subscription of `message_type`, runs
    // `write` and counts the subscription on success. The lock spans the
    // write so the count and the wire agree, and the registration comes
    // under it, before the write, so no response can arrive ahead of it and
    // unanswered requests are counted in wire order. `account` is the
    // account-updates account, checked before anything is registered. A
    // second subscription to the live account writes nothing: TWS answers a
    // repeated subscribe with nothing, so it starts from the stream's latest
    // frames instead.
    fn subscribe(
        &self,
        message_type: OutgoingMessages,
        account: Option<&AccountId>,
        sender: Sender<RoutedItem>,
        lease: LeaseRef,
        write: impl FnOnce() -> Result<(), Error>,
    ) -> Result<SharedTicket, Error> {
        let mut counts = lock(&self.counts);
        counts.check_account_updates(account)?;
        let seed = match account {
            Some(account) if counts.is_account_updates_live(account) => Seed::FromStream,
            Some(_) => Seed::StartRecording,
            None => Seed::None,
        };
        let reply = self.add(message_type, sender, lease.clone(), seed);
        let written = if seed == Seed::FromStream { Ok(()) } else { write() };
        if let Err(e) = written {
            self.remove(&lease);
            let mut subscribers = self.subscribers();
            subscribers.unanswered.withdraw(message_type);
            if seed == Seed::StartRecording {
                subscribers.account.stop();
            }
            return Err(e);
        }
        let mut subscribers = self.subscribers();
        if let Some(ahead) = subscribers.unanswered.written(message_type, reply) {
            // End markers seen during the write counted the skip down; a
            // refusal meanwhile retired replies without one.
            if let Some(subscriber) = subscribers.live.iter_mut().find(|subscriber| subscriber.lease.is(&lease)) {
                subscriber.skip.remaining = ahead;
            }
        }
        drop(subscribers);
        Ok(counts.subscribe(message_type, account, reply))
    }

    // Uncounts `ticket`'s subscription; runs `write` (the cancel) only when
    // `SharedCounts::unsubscribe` says so. The request's reply stays counted:
    // TWS still sends it after the cancel.
    fn unsubscribe(&self, ticket: SharedTicket, write: impl FnOnce() -> Result<(), Error>) -> Result<(), Error> {
        let mut counts = lock(&self.counts);
        self.subscribers().unanswered.abandon(ticket);
        if !counts.unsubscribe(ticket) {
            return Ok(());
        }
        if ticket.message_type == OutgoingMessages::RequestAccountData {
            self.subscribers().account.stop();
        }
        write()
    }

    // Delivers `item()`, a request-less refusal of `request`, to every live
    // subscription of `request` and retires the replies it refuses (see
    // `UnansweredReplies::refused`), under one lock: a subscription made
    // meanwhile neither gets the refusal nor loses its reply to it.
    fn refuse<I: Fn() -> RoutedItem>(&self, request: OutgoingMessages, item: I) {
        let mut subscribers = self.subscribers();
        let SharedSubscribers { live, unanswered, .. } = &mut *subscribers;
        // A subscription whose request is still being written is not
        // refused: the refusal answers an earlier request.
        live.retain(|subscriber| {
            subscriber.request != request || !unanswered.is_written(request, subscriber.skip.reply) || subscriber.deliver(item())
        });
        unanswered.refused(request);
    }

    // Every live shared subscription has just been failed: start a new
    // generation so their later drops cannot touch the next session's counts.
    fn reset_counts(&self) {
        lock(&self.counts).reset();
        let mut subscribers = self.subscribers();
        subscribers.unanswered.clear();
        subscribers.account.stop();
    }

    // Sends `item()` to every subscriber selected by `filter`; returns how
    // many were selected. A subscriber whose queue is gone is removed here.
    fn send_to<F, I>(&self, filter: F, item: I) -> usize
    where
        F: Fn(&SharedSubscriber) -> bool,
        I: Fn() -> RoutedItem,
    {
        let mut selected = 0;
        self.subscribers().live.retain(|subscriber| {
            if !filter(subscriber) {
                return true;
            }
            selected += 1;
            subscriber.deliver(item())
        });
        selected
    }

    // Deliver `message` to every live subscription registered for its type,
    // except one still passing over an earlier request's reply. Returns
    // whether any subscription is registered for the type, delivered to or
    // not: a frame a subscription passes over is still routed. With none,
    // the frame is dropped: a shared
    // response nobody asked for (e.g. `OpenOrder` from another client, or
    // after the requester's drop).
    fn send_message(&self, message_type: IncomingMessages, message: &ResponseMessage) -> bool {
        let mut subscribers = self.subscribers();
        let mut registered = false;
        subscribers.live.retain_mut(|subscriber| {
            if !subscriber.receives(message_type) {
                return true;
            }
            registered = true;
            subscriber.skip.skips(message_type) || subscriber.deliver(message.clone().into())
        });
        subscribers.unanswered.answered(message_type);
        subscribers.account.record(message_type, message);
        if !registered {
            trace!("no shared subscription for {message_type:?}: frame dropped");
        }
        registered
    }

    // Deliver `message_fn()` once to every live subscription, then remove
    // every registration under the same lock, so one made meanwhile can't be
    // dropped unnotified. A failed handle's queue must not keep filling until
    // it is dropped.
    fn fail_all<F>(&self, message_fn: F)
    where
        F: Fn() -> RoutedItem,
    {
        let mut subscribers = self.subscribers();
        for subscriber in subscribers.live.iter() {
            let _ = subscriber.sender.send(message_fn());
        }
        subscribers.live.clear();
    }

    // Fail in-flight one-shot requests fast by delivering an error to the
    // one-shot subscriptions only. Used for request-less errors, which carry
    // no id to correlate. Streaming subscriptions are excluded so an
    // unrelated error can't terminate a live stream.
    fn fail_one_shot_channels<F>(&self, error_fn: F)
    where
        F: Fn() -> RoutedItem,
    {
        let one_shot = shared_channel_configuration::exclusive_one_shot_response_types();
        self.send_to(|subscriber| subscriber.responses.iter().any(|r| one_shot.contains(r)), error_fn);
    }
}

/// Fan-out for unrouted notices. Each subscriber gets its own unbounded
/// crossbeam channel, watermarked like the subscription queues; `broadcast`
/// lazily prunes subscribers whose receivers have been dropped
/// (`Sender::send` returns `Err` once the receiver is gone).
#[derive(Debug)]
pub(crate) struct NoticeBroadcaster {
    /// `None` once closed.
    senders: Mutex<Option<Vec<Sender<NoticeEvent>>>>,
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
    pub(crate) fn new() -> Self {
        Self {
            senders: Mutex::new(Some(Vec::new())),
            link: LinkWatch::default(),
        }
    }

    /// After `close`, the returned receiver is already at end-of-stream,
    /// like the ones `close` ended.
    pub(crate) fn subscribe(&self) -> Receiver<NoticeEvent> {
        let (sender, receiver) = channel::unbounded();
        if let Some(senders) = lock(&self.senders).as_mut() {
            senders.push(sender);
        }
        receiver
    }

    pub(crate) fn broadcast(&self, event: impl Into<NoticeEvent>) {
        let event = event.into();
        if let NoticeEvent::Notice(notice) = &event {
            self.link.observe(notice);
        }
        if let Some(senders) = lock(&self.senders).as_mut() {
            senders.retain(|s| {
                let sent = s.send(event.clone()).is_ok();
                if sent {
                    warn_if_backlogged(format_args!("notice stream"), s.len());
                }
                sent
            });
        }
    }

    /// Drop all senders so existing receivers see channel-closed, and end
    /// every later subscription on arrival.
    pub(crate) fn close(&self) {
        *lock(&self.senders) = None;
    }
}

#[derive(Debug)]
pub struct TcpMessageBus<S: Stream> {
    connection: Connection<S>,
    handles: Mutex<Vec<JoinHandle<()>>>,
    requests: SenderHash<RequestId>,
    orders: SenderHash<OrderId>,
    /// Order routes aliased under their live executions' ids.
    executions: SenderHash<String>,
    /// `executions` request routes aliased under the ids their replies list.
    requested_executions: SenderHash<String>,
    live_executions: LiveExecutions,
    shared_channels: SharedChannels,
    signals_send: Sender<Signal>,
    signals_recv: Receiver<Signal>,
    shutdown_send: Sender<()>,
    shutdown_recv: Receiver<()>,
    /// Shared with the connection so a reconnect in progress sees the request.
    shutdown: Arc<ShutdownSignal>,
    /// The client state TWS assigns (order-id floor, server version), refreshed
    /// by a reconnect's handshake and a listed foreign order. Installed once
    /// via [`Self::set_server_assigned`] before the dispatcher thread starts; absent in
    /// bus-only test fixtures, which never reconnect a client.
    server_assigned: OnceLock<ServerAssigned>,
    /// See [`MessageBus::session_generation`]; bumped in `reset`.
    session_generation: AtomicU64,
    /// Outbound rate limiter, if the client was built with one. Installed
    /// once via [`Self::set_rate_limiter`] before any request is sent.
    rate_limiter: OnceLock<RateLimiter>,
    /// The order-update stream and the per-order status streams.
    order_taps: OrderTaps<Sender<RoutedItem>>,
    /// Session state, and what `wait_connected` blocks on.
    connection_state: ConnectionSignal,
    /// The session gate. The dispatcher holds it for write from failing the
    /// channels of a lost connection until the replayed handshake has the
    /// session live again; `write_now` holds it for read across its state
    /// check and its write. So a write either finishes before the reconnect
    /// starts, or is refused: none reaches the socket the reconnect installs
    /// until the handshake on it is done.
    session: RwLock<()>,
}

impl<S: Stream> TcpMessageBus<S> {
    pub fn new(connection: Connection<S>) -> TcpMessageBus<S> {
        let order_taps = OrderTaps::new();
        let (signals_send, signals_recv) = channel::unbounded();
        let (shutdown_send, shutdown_recv) = channel::bounded(1);
        let shutdown = connection.shutdown_signal();

        TcpMessageBus {
            connection,
            handles: Mutex::new(Vec::default()),
            requests: SenderHash::new(),
            orders: SenderHash::new(),
            executions: SenderHash::new(),
            requested_executions: SenderHash::new(),
            live_executions: LiveExecutions::default(),
            shared_channels: SharedChannels::new(),
            signals_send,
            signals_recv,
            shutdown_send,
            shutdown_recv,
            shutdown,
            server_assigned: OnceLock::new(),
            session_generation: AtomicU64::new(0),
            rate_limiter: OnceLock::new(),
            order_taps,
            connection_state: ConnectionSignal::default(),
            session: RwLock::new(()),
        }
    }

    /// Installs the client state TWS assigns (order-id floor, server version),
    /// which a reconnect's handshake and a listed foreign order refresh. Called
    /// exactly once, before the dispatcher thread starts.
    pub(crate) fn set_server_assigned(&self, state: ServerAssigned) {
        self.server_assigned.set(state).expect("server-assigned state installed twice");
    }

    /// Installs the outbound rate limiter. Called at most once, before the
    /// client sends anything.
    pub(crate) fn set_rate_limiter(&self, limiter: RateLimiter) {
        self.rate_limiter.set(limiter).expect("rate limiter installed twice");
    }

    fn is_shutting_down(&self) -> bool {
        self.shutdown.is_requested()
    }

    fn request_shutdown(&self) {
        debug!("shutdown requested");

        self.requests.fail_all(|| Error::Shutdown.into());
        self.orders.fail_all(|| Error::Shutdown.into());
        self.shared_channels.fail_all(|| Error::Shutdown.into());
        // Aliases of the routes just failed.
        self.executions.clear();
        self.requested_executions.clear();
        self.live_executions.clear();
        self.connection.notice_broadcaster.close();

        // Both latch: the connection signal releases every `wait_connected`
        // with `Error::Shutdown`, and the shutdown signal ends any backoff
        // wait `Connection::reconnect` is in.
        self.connection_state.shutdown();
        self.shutdown.request();

        self.order_taps.close();

        // bounded(1) + try_send: if a shutdown is already pending,
        // Err(Full) is the desired no-op (idempotent across duplicate calls).
        let _ = self.shutdown_send.try_send(());

        // Release the socket, which retained clients and subscriptions would
        // otherwise keep open. Also breaks the dispatcher's blocked read, so it
        // exits without waiting out the 1s socket-read timeout.
        self.connection.socket.close();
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
    /// would never be reset again, so its caller would block forever. Callers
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
        if self.is_shutting_down() {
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
    /// handshake writes through `Connection`, not here.
    fn write_message(&self, message: &[u8]) -> Result<(), Error> {
        self.throttle(message);
        self.write_now(message)
    }

    /// Waits for the rate limiter, if any. Shared-channel paths call this
    /// before taking the `counts` lock, so a throttled request never holds up
    /// a cancel queued on that lock.
    fn throttle(&self, message: &[u8]) {
        if let Some(limiter) = self.rate_limiter.get() {
            limiter.acquire_blocking(is_cancel_frame(message));
        }
    }

    /// Writes without throttling; the connected check runs after any wait,
    /// under the `session` gate. The gate held for write is a reconnect in
    /// progress, whatever the state signal says yet, so the write is refused
    /// as `ensure_connected` would refuse it once the signal catches up.
    fn write_now(&self, message: &[u8]) -> Result<(), Error> {
        self.write_gated(None, None, message)
    }

    /// [`write_now`](Self::write_now) for a request whose subscription belongs to `session`:
    /// once a reset has started a later session, the write is refused with
    /// `Error::Reconnecting`, as a write during the reconnect is. Nothing is written, and the
    /// reset already ended the subscription, so a request written into the new session would
    /// stay live at TWS with no subscription to read or cancel it.
    fn write_in_session(&self, session: u64, socket: Option<super::SocketRequest>, message: &[u8]) -> Result<(), Error> {
        self.write_gated(Some(session), socket, message)
    }

    /// The write under the `session` gate. A reset can still move the session on after the
    /// check, but the new socket is not dialed until the dispatcher holds the gate for write, so
    /// a write that passed the check reaches only the old session's socket, already severed.
    fn write_gated(&self, session: Option<u64>, socket: Option<super::SocketRequest>, message: &[u8]) -> Result<(), Error> {
        let _gate = match self.session.try_read() {
            Ok(guard) => guard,
            // Poison recovery, as `common::lock`: the guard holds nothing.
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => return Err(self.ended_reason(Error::Reconnecting)),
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
        self.connection.write_message(message)
    }

    fn reset(&self) {
        debug!("reset message bus");
        // Before failing the routes, so a subscription that reads the reset
        // already sees the new generation.
        let session = self.session_generation.fetch_add(1, Ordering::AcqRel) + 1;
        self.connection.notice_broadcaster.link.transport_lost(session);

        self.requests.fail_all(|| Error::ConnectionReset.into());
        self.orders.fail_all(|| Error::ConnectionReset.into());
        self.shared_channels.fail_all(|| Error::ConnectionReset.into());
        self.shared_channels.reset_counts();
        // Aliases of the routes just failed.
        self.executions.clear();
        self.requested_executions.clear();
        self.live_executions.clear();
        self.order_taps.reset();
    }

    // The three cleanup handlers below remove a registration only when it
    // holds the cancelled or dropped subscription's lease: a signal can be
    // processed arbitrarily late, and unconditional removal would take out a
    // newer registration under the same key (place then cancel on one order
    // id, or an order update stream recreated after a reconnect reset).
    // Identity alone, not liveness: a sync subscription has one holder, and
    // its lease is released before its signal is sent, at cancel or drop.
    //
    // `clean_request` and `clean_order` also drop the subscription's
    // execution-id aliases, matched by lease rather than key, so a stale
    // signal still releases its own aliases and never a newer registration's.
    // Not gated on `removed`: a stale signal still owns aliases to release.

    fn clean_request(&self, request_id: RequestId, lease: &LeaseRef) {
        let removed = self.requests.remove_if_same(request_id, lease);
        let aliases = self.requested_executions.remove_all_same(lease);
        debug!(
            "cleanup request_id {request_id}: removed={removed}, aliases={aliases}, requests.len()={}",
            self.requests.len()
        );
    }

    fn clean_order(&self, order_id: OrderId, lease: &LeaseRef) {
        let removed = self.orders.remove_if_same(order_id, lease);
        let aliases = self.executions.remove_all_same(lease);
        debug!(
            "cleanup order_id {order_id}: removed={removed}, aliases={aliases}, orders.len()={}",
            self.orders.len()
        );
    }

    fn clear_order_update_stream(&self, lease: &LeaseRef) {
        let removed = self.order_taps.release_updates(lease);
        debug!("cleanup order_update_stream: removed={removed}");
    }

    fn read_message(&self) -> Response {
        self.connection.read_message()
    }
    pub(crate) fn dispatch(&self) -> Result<(), Error> {
        match self.read_message() {
            Ok(message) => {
                if message.is_shutdown() {
                    self.request_shutdown();
                    Err(Error::Shutdown)
                } else {
                    self.dispatch_message(message);
                    Ok(())
                }
            }
            Err(ref err) if err.is_read_timeout() => {
                if self.is_shutting_down() {
                    debug!("dispatcher thread exiting");
                    return Err(Error::Shutdown);
                }
                Ok(())
            }
            Err(ref err) if err.is_connection_lost() => {
                if self.is_shutting_down() {
                    debug!("dispatcher thread exiting");
                    return Err(Error::Shutdown);
                }
                error!("error reading next message (will attempt reconnect): {err:?}");
                self.connection_state.set_disconnected();

                // Fail every registered channel before reconnecting, not
                // after: nothing they wait for can arrive on the dead
                // session, and the reconnect can run for minutes. Sever
                // first: a shared subscribe holds the count lock across its
                // write, and `reset` waits for that lock.
                self.connection.socket.sever();
                self.reset();

                // Waits out writes whose state check passed before the flip
                // (a write stuck on the dead socket must not delay the
                // failures above); every later one is refused until the
                // session is live again.
                let session = write_lock(&self.session);

                match self.connection.reconnect() {
                    Ok(()) => {}
                    // Shutdown was requested while reconnecting: not a failure,
                    // and the flag is already set, so just exit the dispatcher.
                    Err(Error::Shutdown) => {
                        debug!("shutdown requested during reconnect; dispatcher thread exiting");
                        return Err(Error::Shutdown);
                    }
                    Err(reconnect_err) => {
                        error!("failed to reconnect to TWS/Gateway: {reconnect_err:?}");
                        // Latched before the shutdown, which keeps it: later
                        // sends and waiters see `ConnectionFailed`, not `Shutdown`.
                        self.connection_state.fail();
                        self.request_shutdown();
                        return Err(Error::ConnectionFailed);
                    }
                }

                // Shutdown may have been requested while the connect was in
                // flight; the reconnect succeeded anyway, so check before
                // reporting the session as live.
                if self.is_shutting_down() {
                    debug!("shutdown requested during reconnect; dispatcher thread exiting");
                    return Err(Error::Shutdown);
                }

                // Before reporting the session as live; see
                // `ServerAssigned::refresh`.
                if let Some(state) = self.server_assigned.get() {
                    state.refresh(&self.connection.connection_metadata());
                }

                info!("successfully reconnected to TWS/Gateway");
                // Released before the state flips: `set_connected` wakes
                // `wait_connected`, and a woken caller's send must not be
                // refused. Until the flip, `ensure_connected` still refuses.
                drop(session);
                self.connection_state.set_connected();

                // TWS never frames the socket reconnect itself and does not replay
                // restoration notices on the new connection, so the notice fan-out —
                // the carrier 1100/1101/1102 arrive on — learns the socket generation
                // changed from this `Gap::Reconnected` alone. Published after the session is live
                // so a consumer that resubscribes on it lands on the new session,
                // into maps the reset above can no longer wipe.
                self.connection.notice_broadcaster.broadcast(Gap::Reconnected);
                self.order_taps.reconnected();
                Ok(())
            }
            Err(Error::Shutdown) => {
                debug!("socket closed; dispatcher thread exiting");
                self.request_shutdown();
                Err(Error::Shutdown)
            }
            Err(err) => {
                error!("error reading next message (shutting down): {err:?}");
                // Nobody asked for this shutdown: report the session as failed.
                self.connection_state.fail();
                self.request_shutdown();
                Err(err)
            }
        }
    }

    // Dispatcher thread reads messages from TWS and dispatches them to
    // appropriate channel.
    fn start_dispatcher_thread(self: &Arc<Self>) -> JoinHandle<()> {
        let message_bus = Arc::clone(self);
        thread::spawn(move || {
            loop {
                match message_bus.dispatch() {
                    Ok(_) => {}
                    Err(Error::Shutdown | Error::ConnectionFailed) => break,
                    Err(e) => {
                        error!("Dispatcher encountered an error: {e:?}");
                        break;
                    }
                }
            }
            debug!("Dispatcher thread finished.");
        })
    }

    fn dispatch_message(&self, message: ResponseMessage) {
        match determine_routing(&message) {
            RoutingDecision::Error(payload) => self.route_error_message(payload),
            RoutingDecision::ByOrderId(_) => {
                // Order-related messages
                self.process_orders(message);
            }
            RoutingDecision::ByRequestId(id) => {
                self.process_response_with_id(WireId::classify(id), message, false);
            }
            _ => {
                // All other messages
                self.process_response(message, false);
            }
        }
    }

    /// Route an error frame by severity and request id. Mirrors the async
    /// transport's `route_error_message`.
    fn route_error_message(&self, payload: DecodedError) {
        let sent_to_update_stream = order_update_notice(&payload).is_some_and(|notice| self.send_order_update_item(RoutedItem::Notice(notice)));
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
                self.deliver(id, item, sent_to_update_stream);
            }
        }
    }

    fn process_response(&self, message: ResponseMessage, routed: bool) {
        let id = message.request_id().and_then(WireId::classify);
        self.process_response_with_id(id, message, routed);
    }

    /// The id's range picks the table: a request and an order can never be
    /// confused, whatever is registered under the number.
    fn process_response_with_id(&self, id: Option<WireId>, message: ResponseMessage, routed: bool) {
        match id {
            Some(WireId::Request(request_id)) if self.requests.contains(&request_id) => {
                let _ = self.requests.deliver(&request_id, message.into());
                return;
            }
            Some(WireId::Order(order_id)) if self.orders.contains(&order_id) => {
                let _ = self.orders.deliver(&order_id, message.into());
                return;
            }
            _ => {}
        }
        if self.shared_channels.is_shared_response(message.message_type()) {
            self.shared_channels.send_message(message.message_type(), &message);
        } else if !routed {
            report_unroutable_frame(&message, &*self.connection.notice_broadcaster);
        }
    }

    /// Deliver a pre-classified Notice or Error to the request or order
    /// subscription its id names.
    fn deliver(&self, id: WireId, item: RoutedItem, sent_to_update_stream: bool) {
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

    fn process_orders(&self, message: ResponseMessage) {
        let foreign = is_foreign(&message, self.connection.client_id);
        let message_order_id = message.order_id().map(OrderId::from);
        let message_request_id = message.request_id().and_then(RequestId::from_raw);
        let strategy = order_routing_strategy(message.message_type(), foreign, message_request_id.is_some());

        if !foreign {
            self.order_taps.publish_status(&message);
        } else if let (Some(state), Some(order_id)) = (self.server_assigned.get(), listed_foreign_order(&message, foreign)) {
            state.raise_past_listed_order(order_id);
        }

        match strategy {
            OrderRoutingStrategy::OrderUpdateOnly => {
                self.send_order_update(&message);
            }
            OrderRoutingStrategy::ExecutionData => {
                let sent_to_update_stream = self.send_order_update(&message);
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
                    if !sent_to_update_stream {
                        warn!("could not route message {item:?}");
                    }
                }
            }
            OrderRoutingStrategy::ExecutionDataEnd => {
                let unrouted = match message_request_id {
                    Some(request_id) => self.requests.deliver(&request_id, message.into()),
                    None => Err(message.into()),
                };
                if let Err(item) = unrouted {
                    warn!("could not route message {item:?}");
                }
            }
            OrderRoutingStrategy::OrderAndShared => {
                let sent_to_update_stream = self.send_order_update(&message);
                let shared = self.shared_channels.send_message(message.message_type(), &message);
                let unrouted = match message_order_id {
                    Some(order_id) => self.orders.deliver(&order_id, message.into()).err(),
                    None => Some(message.into()),
                };
                if let Some(item) = unrouted {
                    if !shared && !sent_to_update_stream {
                        warn!("could not route message {item:?}");
                    }
                }
            }
            OrderRoutingStrategy::ByExecutionId => {
                let Some(execution_id) = message.execution_id() else {
                    warn!("commission report without an execution id {message:?}");
                    return;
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
                self.shared_channels.send_message(message.message_type(), &message);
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
                warn!("unhandled order message type: {message:?}");
            }
        }
    }

    /// Register `request_id`'s channel, optionally with an unread-item cap,
    /// then write the request.
    fn open_request(
        &self,
        request_id: RequestId,
        message: &[u8],
        bound: Option<BufferBound>,
        socket: Option<super::SocketRequest>,
    ) -> Result<InternalSubscription, Error> {
        // Throttle before registering, as `send_order_request` does: a reset
        // during the wait then leaves nothing behind, and the request goes
        // out on the new session.
        self.ensure_connected()?;
        self.throttle(message);
        // Read before the gate: a reset after this read ends the subscription
        // with the old session, and `write_in_session` refuses the write.
        let session = self.session_generation();
        self.ensure_connected()?;

        let (sender, receiver) = channel::unbounded();
        let lease = Lease::new();
        let lease_ref = lease.downgrade();

        match bound {
            Some(bound) => self.requests.insert(request_id, Entry::bounded(sender.clone(), lease_ref.clone(), bound)),
            None => self.requests.insert(request_id, Entry::new(sender.clone(), lease_ref.clone())),
        };

        // The gate can close, or the session move on, between
        // `ensure_connected` and the write, so take the registration back out
        // on failure rather than leave a channel no reset will clear.
        // `remove_if_same` so a newer registration under the same id survives.
        if let Err(e) = self.write_in_session(session, socket, message) {
            self.requests.remove_if_same(request_id, &lease_ref);
            return Err(e);
        }

        let subscription = SubscriptionBuilder::new()
            .receiver(receiver)
            .sender(sender)
            .signaler(self.signals_send.clone())
            .lease(lease)
            .request_id(request_id)
            .session(session)
            .build();

        Ok(subscription)
    }

    // Sends an order update message to the order update stream if it exists.
    // Returns true if the message was sent to the order update stream.
    fn send_order_update(&self, message: &ResponseMessage) -> bool {
        self.send_order_update_item(message.clone().into())
    }

    fn send_order_update_item(&self, item: RoutedItem) -> bool {
        self.order_taps.send_update(item)
    }

    // The cleanup thread receives signals as subscribers are cancelled or
    // dropped and releases the sender channels. Exits promptly on shutdown via
    // select! over the signal channel and the shutdown-notify channel — no
    // polling.
    fn start_cleanup_thread(self: &Arc<Self>) -> JoinHandle<()> {
        let message_bus = Arc::clone(self);

        thread::spawn(move || {
            let signal_recv = message_bus.signals_recv.clone();
            let shutdown_recv = message_bus.shutdown_recv.clone();

            loop {
                crossbeam::select! {
                    recv(signal_recv) -> signal => match signal {
                        Ok(Signal::Request(request_id, lease)) => message_bus.clean_request(request_id, &lease),
                        Ok(Signal::Order(order_id, lease)) => message_bus.clean_order(order_id, &lease),
                        Ok(Signal::OrderUpdateStream(lease)) => message_bus.clear_order_update_stream(&lease),
                        Ok(Signal::OrderStatus(order_id, lease)) => message_bus.order_taps.release_status(order_id, &lease),
                        Ok(Signal::Shared(lease)) => message_bus.shared_channels.remove(&lease),
                        Err(_) => {
                            debug!("cleanup signal channel closed");
                            return;
                        }
                    },
                    recv(shutdown_recv) -> _ => {
                        debug!("cleanup thread exiting");
                        return;
                    }
                }
            }
        })
    }

    pub(crate) fn process_messages(self: &Arc<Self>) -> Result<(), Error> {
        let handle = self.start_dispatcher_thread();
        self.add_join_handle(handle);

        let handle = self.start_cleanup_thread();
        self.add_join_handle(handle);

        Ok(())
    }

    fn add_join_handle(&self, handle: JoinHandle<()>) {
        let mut handles = lock(&self.handles);
        handles.push(handle);
    }

    pub fn join(&self) {
        let mut handles = lock(&self.handles);

        for handle in handles.drain(..) {
            if let Err(e) = handle.join() {
                warn!("could not join thread: {e:?}");
            }
        }
    }

    // Registers a subscription of `message_type` and writes its request;
    // `account` for account updates (see `SharedCounts`).
    fn send_shared(
        &self,
        message_type: OutgoingMessages,
        account: Option<&AccountId>,
        message: &[u8],
        expected_socket: Option<u64>,
    ) -> Result<InternalSubscription, Error> {
        // Read before the throttle, unlike `open_request`: the shared counts
        // are per session, so a reset during the wait refuses the request
        // with `Reconnecting` rather than send it into the new session.
        let session = self.session_generation();
        self.ensure_connected()?;

        // A queue of its own; `subscribe` registers it before the write, and
        // a failed write takes the registration with it.
        let (sender, receiver) = channel::unbounded();
        let lease = Lease::new();
        self.throttle(message);
        let socket = expected_socket.map(|socket| super::SocketRequest::new(socket, message_type));
        if socket.is_none() {
            super::refuse_while_tws_lost(message_type, self.connection.notice_broadcaster.link.tws())?;
        }
        let ticket = self
            .shared_channels
            .subscribe(message_type, account, sender.clone(), lease.downgrade(), || {
                self.write_in_session(session, socket, message)
            })?;

        // The lease is the drop signal's identity: `Signal::Shared` removes
        // exactly this registration.
        let subscription = SubscriptionBuilder::new()
            .receiver(receiver)
            .sender(sender)
            .signaler(self.signals_send.clone())
            .lease(lease)
            .shared(ticket)
            .session(session)
            .build();

        Ok(subscription)
    }
}

impl<S: Stream> MessageBus for TcpMessageBus<S> {
    fn send_request_capped(&self, request_id: RequestId, message: &[u8], bound: Option<BufferBound>) -> Result<InternalSubscription, Error> {
        self.open_request(request_id, message, bound, None)
    }

    fn send_executions_request(&self, request_id: RequestId, message: &[u8], expected_socket: Option<u64>) -> Result<InternalSubscription, Error> {
        let socket = expected_socket.map(|socket| super::SocketRequest::new(socket, OutgoingMessages::RequestExecutions));
        self.open_request(request_id, message, None, socket)
    }

    fn send_order_request(&self, order_id: OrderId, message: &[u8]) -> Result<InternalSubscription, Error> {
        // Throttle before registering, so a modify or cancel waiting on the
        // rate limiter holds no entry on the order id meanwhile.
        self.ensure_connected()?;
        self.throttle(message);
        // See `open_request`.
        let session = self.session_generation();
        self.ensure_connected()?;

        let (sender, receiver) = channel::unbounded();
        let lease = Lease::new();
        let lease_ref = lease.downgrade();

        self.orders.insert(order_id, Entry::new(sender.clone(), lease_ref.clone()).unwritten());
        debug!("Registered order subscription for order_id={}", order_id);

        // See `send_request`: a failed write takes its registration with it.
        if let Err(e) = self.write_in_session(session, None, message) {
            self.orders.remove_if_same(order_id, &lease_ref);
            return Err(e);
        }
        // Only a written request can be the one an error on the id answers.
        self.orders.mark_written(&order_id, &lease_ref);

        let subscription = SubscriptionBuilder::new()
            .receiver(receiver)
            .sender(sender)
            .signaler(self.signals_send.clone())
            .lease(lease)
            .order_id(order_id)
            .session(session)
            .build();

        Ok(subscription)
    }

    fn send_message(&self, message: &[u8]) -> Result<(), Error> {
        self.write_message(message)?;
        Ok(())
    }

    fn send_market_data_type(&self, message: &[u8]) -> Result<(), Error> {
        // Remembered before the write: a reconnect between the two would
        // otherwise replay the previous type after this call returned Ok.
        self.connection.remember_market_data_type(message.to_vec());
        self.write_message(message)
    }

    fn create_order_status_subscription(&self, order_id: OrderId) -> Result<InternalSubscription, Error> {
        // Allowed mid-reconnect, like the order-update stream below.
        let NewTap { sender, receiver, lease } = self.order_taps.subscribe_status(order_id, 0).map_err(|e| self.ended_reason(e))?;
        Ok(SubscriptionBuilder::new()
            .receiver(receiver)
            .sender(sender)
            .signaler(self.signals_send.clone())
            .lease(lease)
            .order_status(order_id)
            .session(self.session_generation())
            .build())
    }

    fn create_order_update_subscription(&self) -> Result<InternalSubscription, Error> {
        // Not `ensure_connected`: nothing is written, and the stream may be
        // created while a reconnect is in progress. The lease gives the
        // subscription's drop signal its identity — see
        // `clear_order_update_stream`.
        let NewTap { sender, receiver, lease } = self.order_taps.subscribe_updates(0).map_err(|e| self.ended_reason(e))?;
        Ok(SubscriptionBuilder::new()
            .receiver(receiver)
            .sender(sender)
            .signaler(self.signals_send.clone())
            .lease(lease)
            .session(self.session_generation())
            .build())
    }

    fn send_shared_request_on_socket(
        &self,
        message_type: OutgoingMessages,
        message: &[u8],
        expected_socket: Option<u64>,
    ) -> Result<InternalSubscription, Error> {
        self.send_shared(message_type, None, message, expected_socket)
    }

    fn send_account_updates_request(&self, account: &AccountId, message: &[u8]) -> Result<InternalSubscription, Error> {
        self.send_shared(OutgoingMessages::RequestAccountData, Some(account), message, None)
    }

    fn cancel_shared_subscription(&self, ticket: SharedTicket, message: Option<&[u8]>) -> Result<(), Error> {
        // Throttled before the lock: some cancels (account updates) are
        // requests with an off flag and do wait.
        if let Some(message) = message {
            self.throttle(message);
        }
        self.shared_channels
            .unsubscribe(ticket, || message.map_or(Ok(()), |message| self.write_now(message)))
    }

    fn notice_subscribe(&self) -> NoticeStream {
        NoticeStream::new(self.connection.notice_broadcaster.subscribe())
    }

    fn ensure_shutdown(&self) {
        self.request_shutdown();
        self.join();
    }

    fn wait_connected(&self, deadline: Option<Instant>) -> Result<(), Error> {
        self.connection_state.wait_connected(deadline)
    }

    fn is_connected(&self) -> bool {
        self.connection_state.is_connected() && !self.is_shutting_down()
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
}

/// A registration: the channel, its subscription's lease, plus an unread-item
/// cap when the request was opened with a `send_request_capped` bound.
#[derive(Debug)]
struct Entry {
    sender: Sender<RoutedItem>,
    lease: LeaseRef,
    bound: Option<BoundState>,
    state: WriteState,
}

impl Entry {
    fn new(sender: Sender<RoutedItem>, lease: LeaseRef) -> Self {
        Self {
            sender,
            lease,
            bound: None,
            state: WriteState::default(),
        }
    }

    /// Like [`new`](Self::new), with an unread-item cap: see [`BoundState::admit`].
    fn bounded(sender: Sender<RoutedItem>, lease: LeaseRef, bound: BufferBound) -> Self {
        Self {
            bound: Some(BoundState::new(bound)),
            ..Self::new(sender, lease)
        }
    }
}

impl Registration for Entry {
    fn lease(&self) -> &LeaseRef {
        &self.lease
    }

    fn write_state(&self) -> WriteState {
        self.state
    }

    fn write_state_mut(&mut self) -> &mut WriteState {
        &mut self.state
    }

    fn closed(&self) -> bool {
        self.bound.as_ref().is_some_and(BoundState::closed)
    }

    /// Send `item`, subject to a bounded route's cap ([`BoundState::admit`]).
    /// Never blocks.
    fn deliver(&self, id: &(impl Debug + Display), item: RoutedItem) {
        let item = match &self.bound {
            Some(bound) => match bound.admit(&item, self.sender.len()) {
                Admit::Deliver => item,
                Admit::Overflow => bound.overflow_error(),
                Admit::Discard => {
                    trace!("discarding item for closed route {id:?}");
                    return;
                }
            },
            None => item,
        };
        // An unbounded send fails only once the receiver is gone: the
        // subscription was dropped and its cleanup signal hasn't run yet.
        if self.sender.send(item).is_err() {
            trace!("discarding item for dropped subscription {id:?}");
        } else {
            warn_if_backlogged(format_args!("subscription queue for {id:?}"), self.sender.len());
        }
    }

    /// A send fails only for a dropped subscription not yet cleaned up, which
    /// has nobody to tell.
    fn fail(&self, item: RoutedItem) {
        let _ = self.sender.send(item);
    }

    fn alias(&self) -> Self {
        Self::new(self.sender.clone(), self.lease.clone())
    }
}

/// Routes keyed by request id, order id, or execution id.
type SenderHash<K> = RouteTable<K, Entry>;

#[cfg(test)]
impl<K: std::hash::Hash + Eq + Debug + Display> RouteTable<K, Entry> {
    fn copy_sender(&self, id: K) -> Option<Sender<RoutedItem>> {
        self.newest(&id, |entry| entry.sender.clone())
    }

    fn lease(&self, id: K) -> Option<LeaseRef> {
        self.newest(&id, |entry| entry.lease.clone())
    }
}

/// A byte stream the blocking client speaks the TWS protocol over, opened by
/// [`ClientBuilder::connector`](crate::client::blocking::ClientBuilder::connector).
///
/// The client reads and writes from two threads at once, so it clones the
/// stream; it polls for shutdown between reads, so it sets a read timeout;
/// and it unsticks a write blocked on a peer that stopped reading, so it
/// shuts the stream down. The methods mirror [`TcpStream`]'s, which
/// implements this trait.
///
/// # Examples
///
/// A stream that wraps a [`TcpStream`], as a SOCKS crate's might:
///
/// ```no_run
/// use std::io::{self, Read, Write};
/// use std::net::TcpStream;
/// use std::time::Duration;
/// use ibapi::client::blocking::BlockingStream;
///
/// struct Tunnel(TcpStream);
///
/// impl Read for Tunnel {
///     fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> { self.0.read(buf) }
/// }
/// impl Write for Tunnel {
///     fn write(&mut self, buf: &[u8]) -> io::Result<usize> { self.0.write(buf) }
///     fn flush(&mut self) -> io::Result<()> { self.0.flush() }
/// }
/// impl BlockingStream for Tunnel {
///     fn try_clone(&self) -> io::Result<Self> { Ok(Tunnel(self.0.try_clone()?)) }
///     fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> { self.0.set_read_timeout(timeout) }
///     fn shutdown(&self) -> io::Result<()> { self.0.shutdown(std::net::Shutdown::Both) }
/// }
/// ```
pub trait BlockingStream: Read + Write + Send + Sized + 'static {
    /// A second handle to the same stream. Reads and writes on the clones
    /// can run concurrently from different threads. A clone that shares a
    /// lock with its siblings delays every write behind a pending read, by
    /// up to the read timeout.
    fn try_clone(&self) -> std::io::Result<Self>;

    /// Make a read with no data fail with [`ErrorKind::WouldBlock`] or
    /// [`ErrorKind::TimedOut`] after `timeout`, on this handle and its
    /// clones. The client sets 1 s, and treats such a failure as idle.
    ///
    /// [`ErrorKind::WouldBlock`]: std::io::ErrorKind::WouldBlock
    /// [`ErrorKind::TimedOut`]: std::io::ErrorKind::TimedOut
    fn set_read_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()>;

    /// Shut both directions down, on every clone: pending and later reads
    /// and writes on any handle return, with an error or end of stream.
    /// [`TcpStream::shutdown`] with [`Both`](std::net::Shutdown::Both).
    fn shutdown(&self) -> std::io::Result<()>;
}

impl BlockingStream for TcpStream {
    fn try_clone(&self) -> std::io::Result<Self> {
        TcpStream::try_clone(self)
    }

    fn set_read_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()> {
        TcpStream::set_read_timeout(self, timeout)
    }

    fn shutdown(&self) -> std::io::Result<()> {
        TcpStream::shutdown(self, std::net::Shutdown::Both)
    }
}

/// [`BlockingStream`] without the `Sized` bound, so [`Socket`] can hold any.
trait ErasedStream: Read + Write + Send {
    fn try_clone_boxed(&self) -> std::io::Result<BoxedStream>;
    fn set_read_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()>;
    fn shutdown(&self) -> std::io::Result<()>;
}

impl<T: BlockingStream> ErasedStream for T {
    fn try_clone_boxed(&self) -> std::io::Result<BoxedStream> {
        Ok(Box::new(BlockingStream::try_clone(self)?))
    }

    fn set_read_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()> {
        BlockingStream::set_read_timeout(self, timeout)
    }

    fn shutdown(&self) -> std::io::Result<()> {
        BlockingStream::shutdown(self)
    }
}

type BoxedStream = Box<dyn ErasedStream>;

/// Opens one byte stream to TWS. [`Socket`] calls it to connect and again on
/// every reconnect. Twin of the async `Connector`.
#[derive(Clone)]
pub(crate) struct Connector(Arc<dyn Fn() -> std::io::Result<BoxedStream> + Send + Sync>);

impl Connector {
    /// Wrap a caller's connect function.
    pub(crate) fn from_stream<F, T>(open: F) -> Self
    where
        F: Fn() -> std::io::Result<T> + Send + Sync + 'static,
        T: BlockingStream,
    {
        Self(Arc::new(move || Ok(Box::new(open()?) as BoxedStream)))
    }

    /// The built-in TCP connector.
    pub(crate) fn tcp(address: String, tcp_no_delay: bool) -> Self {
        Self::from_stream(move || {
            let stream = TcpStream::connect(&address)?;
            stream.set_nodelay(tcp_no_delay)?;
            Ok(stream)
        })
    }

    /// Open a stream with the read timeout the dispatcher polls on.
    fn open(&self) -> std::io::Result<BoxedStream> {
        let stream = (self.0)()?;
        stream.set_read_timeout(Some(TWS_READ_TIMEOUT))?;
        Ok(stream)
    }
}

impl Debug for Connector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Connector")
    }
}

/// What `close` shuts down, and whether it has.
///
/// Lock order: take this after `reader` / `writer`, never wait on them while
/// holding it. `reconnect`, `read_message` (before each frame and on error)
/// and the error path of `write_all` follow it, and `close` takes only this, so a reconnect waiting behind a
/// stuck write can never hold up the close that unsticks that write.
struct CloseHandle {
    /// A clone of the active stream; `reconnect` refreshes it.
    stream: BoxedStream,
    /// Latched by `close`; `reconnect` re-checks it under the same lock, so a
    /// stream it installs is either refused or closed after it.
    closed: bool,
    /// Set by `sever`, cleared by the `reconnect` that replaces the stream.
    severed: bool,
}

/// The three locks are taken through `transport::common::lock`, which recovers
/// a poisoned guard. Unlike the state the poison-recovery note in
/// `transport/common.rs` describes, a stream read or write cut short can leave
/// it mid-frame. That is accepted because nothing under these locks can
/// panic: the code there is stream I/O, plus the raw-capture tap, which logs its
/// own I/O errors and disables itself. A caller's [`BlockingStream`] that
/// panics in its own I/O breaks that: `lock` recovers the guard, and the
/// stream may be left mid-frame, as a cut-short read leaves it.
pub(crate) struct Socket {
    /// Buffered: a frame is a 4-byte prefix and a body, which an unbuffered
    /// stream reads with one syscall each. Replaced, never reused, on reconnect.
    /// Its buffer outlives a `shutdown` of the stream, so `read_message`
    /// checks the close handle before serving from it.
    reader: Mutex<BufReader<BoxedStream>>,
    writer: Mutex<BoxedStream>,
    close_handle: Mutex<CloseHandle>,
    connector: Connector,
    /// Byte-level capture of the inbound stream. Disabled unless
    /// `IBAPI_RAW_CAPTURE_DIR` is set; see [`RawFrameTap`].
    tap: RawFrameTap,
}

impl Debug for Socket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Socket").finish_non_exhaustive()
    }
}

impl Socket {
    /// Open the first stream through `connector`.
    pub(crate) fn connect(connector: Connector) -> Result<Self, Error> {
        let stream = connector.open()?;
        let close_handle = CloseHandle {
            stream: stream.try_clone_boxed()?,
            closed: false,
            severed: false,
        };

        Ok(Self {
            writer: Mutex::new(stream.try_clone_boxed()?),
            reader: Mutex::new(BufReader::new(stream)),
            close_handle: Mutex::new(close_handle),
            connector,
            tap: RawFrameTap::from_env(),
        })
    }

    /// The error I/O fails with after `close` or `sever`; `Ok` while open.
    fn check_open(&self) -> Result<(), Error> {
        let handle = lock(&self.close_handle);
        if handle.closed {
            Err(Error::Shutdown)
        } else if handle.severed {
            Err(Error::ConnectionReset)
        } else {
            Ok(())
        }
    }

    /// An I/O failure after `close` is the close, and after `sever` the
    /// abandoned connection, not the peer.
    fn closed_or(&self, err: Error) -> Error {
        self.check_open().err().unwrap_or(err)
    }
}

impl Reconnect for Socket {
    fn reconnect(&self) -> Result<(), Error> {
        let stream = self.connector.open()?;

        // The close handle last; see `CloseHandle` for the order.
        let mut reader = lock(&self.reader);
        let mut writer = lock(&self.writer);
        let mut handle = lock(&self.close_handle);
        if handle.closed {
            // Dropping `stream` closes the new connection.
            return Err(Error::Shutdown);
        }
        *reader = BufReader::new(stream.try_clone_boxed()?);
        *writer = stream.try_clone_boxed()?;
        handle.stream = stream;
        handle.severed = false;

        // One capture file per stream: splicing two of them would
        // read back as a desync at the seam that never happened.
        self.tap.start_new_segment();

        Ok(())
    }
    fn sleep(&self, duration: std::time::Duration, shutdown: &ShutdownSignal) {
        shutdown.wait_timeout(duration)
    }

    /// Takes only the close handle, so it gets through while a write holds
    /// the writer; see `CloseHandle` for the order.
    fn sever(&self) {
        let mut handle = lock(&self.close_handle);
        if handle.closed {
            return;
        }
        handle.severed = true;
        if let Err(e) = handle.stream.shutdown() {
            debug!("stream shutdown returned: {e:?}");
        }
    }
}

pub(crate) trait Reconnect {
    /// Replace the connection. Refused with [`Error::Shutdown`] after
    /// [`Io::close`].
    fn reconnect(&self) -> Result<(), Error>;
    /// Wait out the reconnect backoff, returning early once `shutdown` is
    /// requested. In-memory test streams return immediately.
    fn sleep(&self, duration: std::time::Duration, shutdown: &ShutdownSignal);
    /// Abandon the current connection: pending and later reads and writes on
    /// it fail with [`Error::ConnectionReset`] until `reconnect` replaces it.
    /// Unlike [`Io::close`], not terminal. The dispatcher calls it on a lost
    /// connection, so a write stuck on a peer that stopped reading cannot
    /// hold up the reconnect (a TCP write has no timeout). The default does
    /// nothing, for in-memory streams, whose writes never block.
    fn sever(&self) {}
}

pub(crate) trait Stream: Io + Reconnect + Sync + Send + 'static + std::fmt::Debug {}
impl Stream for Socket {}

/// Reads one frame's bytes, keeping partial progress across read timeouts.
///
/// `read_exact` drops the bytes it consumed when a read times out, and the
/// dispatcher treats a timeout as idle, so a frame straddling the socket's
/// read timeout used to desync the stream for good (#892). Here a timeout
/// before the frame's first byte is returned as-is (idle: the dispatcher
/// polls its shutdown flag, the handshake fails fast); after it, timeouts are
/// waited out, up to [`MID_FRAME_TIMEOUT_LIMIT`] in a row for the frame.
struct FrameRead<'a, R> {
    reader: &'a mut R,
    /// Any byte of this frame consumed.
    started: bool,
    /// Consecutive timeouts since the last progress, across prefix and body.
    timeouts: u32,
}

impl<'a, R: Read> FrameRead<'a, R> {
    fn new(reader: &'a mut R) -> Self {
        Self {
            reader,
            started: false,
            timeouts: 0,
        }
    }

    fn fill(&mut self, buf: &mut [u8]) -> Result<(), Error> {
        let mut filled = 0;
        while filled < buf.len() {
            match self.reader.read(&mut buf[filled..]) {
                // `read_exact`'s message, which the handshake surfaces in `ConnectionRejected`.
                Ok(0) => return Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "failed to fill whole buffer").into()),
                Ok(n) => {
                    filled += n;
                    self.started = true;
                    self.timeouts = 0;
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                    if !self.started {
                        return Err(e.into());
                    }
                    self.timeouts += 1;
                    if self.timeouts > MID_FRAME_TIMEOUT_LIMIT {
                        return Err(Error::InvalidFrame(format!("frame stalled mid-read for {} read timeouts", self.timeouts)));
                    }
                }
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }
}

/// Read the 4-byte big-endian length prefix, taps it, then validates it.
///
/// The tap runs *before* [`validate_frame_length`] on purpose — a prefix that
/// fails validation is exactly the byte sequence a framing desync leaves
/// behind, so it has to reach the capture even though it never reaches a
/// caller. See [`RawFrameTap`].
fn read_header(frame: &mut FrameRead<'_, impl Read>, tap: &RawFrameTap) -> Result<usize, Error> {
    let mut buffer = [0_u8; 4];
    frame.fill(&mut buffer)?;
    tap.record_length_prefix(&buffer);
    validate_frame_length(u32::from_be_bytes(buffer) as usize)
}

pub(crate) fn read_message(reader: &mut impl Read, tap: &RawFrameTap) -> Result<Vec<u8>, Error> {
    let mut frame = FrameRead::new(reader);
    let message_size = read_header(&mut frame, tap)?;
    let mut data = vec![0_u8; message_size];
    frame.fill(&mut data)?;
    tap.record_body(&data);
    Ok(data)
}

impl Io for Socket {
    fn read_message(&self) -> Result<Vec<u8>, Error> {
        let mut reader = lock(&self.reader);
        // `shutdown` fails reads on the stream, not on bytes already buffered
        // from it, so check before serving those.
        self.check_open()?;
        read_message(&mut *reader, &self.tap).map_err(|err| self.closed_or(err))
    }

    fn write_all(&self, buf: &[u8]) -> Result<(), Error> {
        let mut writer = lock(&self.writer);
        writer.write_all(buf).map_err(|err| self.closed_or(err.into()))
    }

    fn close(&self) {
        let mut handle = lock(&self.close_handle);
        if std::mem::replace(&mut handle.closed, true) {
            return;
        }
        // Stream-level, not per clone: sends FIN on TCP, and fails pending
        // and later reads and writes on every clone, so retained owners can't
        // hold the session open.
        if let Err(e) = handle.stream.shutdown() {
            debug!("stream shutdown returned: {e:?}");
        }
    }
}

pub(crate) trait Io {
    fn read_message(&self) -> Result<Vec<u8>, Error>;
    fn write_all(&self, buf: &[u8]) -> Result<(), Error>;
    /// Release the physical stream, even while owners still hold it: pending
    /// and later reads and writes fail with [`Error::Shutdown`], and
    /// `reconnect` refuses. Idempotent. Twin of `AsyncIo::close`.
    fn close(&self);
}

mod connection_signal;
mod shutdown;
pub(crate) use connection_signal::ConnectionSignal;
pub(crate) use shutdown::ShutdownSignal;

#[cfg(test)]
mod memory;
#[cfg(test)]
pub(crate) use memory::MemoryStream;

#[cfg(test)]
pub(crate) mod test_listener;

#[cfg(test)]
#[path = "sync_tests.rs"]
mod tests;
