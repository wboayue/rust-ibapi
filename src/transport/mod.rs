//! Transport layer for TWS communication with sync/async support

// Common utilities
pub(crate) mod common;

#[cfg(feature = "sync")]
use std::sync::Mutex;

#[cfg(feature = "sync")]
use crossbeam::channel::{Receiver, RecvTimeoutError, Sender};

#[cfg(feature = "sync")]
use common::{Lease, LeaseRef};

#[cfg(feature = "sync")]
use crate::client::ids::{OrderId, RequestId};
use crate::errors::Error;
use crate::messages::ResponseMessage;

#[cfg(any(feature = "sync", feature = "async"))]
use crate::accounts::AccountId;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::messages::OutgoingMessages;

#[cfg(feature = "sync")]
pub mod sync;

#[cfg(feature = "async")]
pub mod r#async;

#[cfg(any(feature = "sync", feature = "async"))]
pub(crate) mod account_snapshot;
pub(crate) mod link_state;
pub(crate) mod order_taps;
pub(crate) mod rate_limiter;
#[cfg(any(feature = "sync", feature = "async"))]
pub(crate) mod route_table;

// Internal channel envelope shared across sync/async transports.
#[cfg(any(feature = "sync", feature = "async"))]
pub(crate) use crate::subscriptions::common::RoutedItem;

/// A request route's unread-item cap (`buffer_limit`), opened with
/// `send_request_capped`.
#[derive(Clone, Debug)]
pub(crate) struct BufferBound {
    /// The most unread items the route queues.
    pub limit: usize,
    /// The request's end markers. They always get through, like an error, so
    /// a result that fills the cap exactly still ends normally. Empty: only an
    /// error ends the stream.
    pub end: &'static [crate::messages::IncomingMessages],
    /// The decoder's `error_continues_request`, read with `context`. An error
    /// it accepts is not terminal: TWS goes on sending data after it, so the
    /// route stays open and the error counts against the cap like data.
    pub continues: fn(&crate::messages::Notice, &crate::subscriptions::DecoderContext) -> bool,
    /// The subscription's own context, so the route and the subscription
    /// agree on which errors are terminal.
    pub context: crate::subscriptions::DecoderContext,
}

/// The largest `buffer_limit`. The async client allocates its channel's slots
/// up front: `limit + 1`, rounded up to a power of two. At this maximum that
/// is 65,536 slots, a few MiB.
pub const MAX_BUFFER_LIMIT: usize = 65_535;

impl BufferBound {
    /// The bound for a `buffer_limit` on a `T` stream opened with `context`,
    /// or `None` when unset. Errors if `limit` is outside `1..=MAX_BUFFER_LIMIT`.
    #[cfg(any(feature = "sync", feature = "async"))]
    pub(crate) fn for_stream<T: crate::subscriptions::StreamDecoder<T>>(
        limit: Option<usize>,
        context: crate::subscriptions::DecoderContext,
    ) -> Result<Option<Self>, Error> {
        let Some(limit) = limit else {
            return Ok(None);
        };
        if !(1..=MAX_BUFFER_LIMIT).contains(&limit) {
            return Err(Error::InvalidArgument(format!(
                "buffer_limit must be 1..={MAX_BUFFER_LIMIT}, got {limit}"
            )));
        }
        Ok(Some(Self {
            limit,
            end: T::END_MESSAGES,
            continues: T::error_continues_request,
            context,
        }))
    }
}

/// What a bounded route does with the next item.
#[derive(Debug, PartialEq)]
pub(crate) enum Admit {
    /// Queue the item.
    Deliver,
    /// Queue `Error::BufferLimitExceeded` instead; the route is now closed.
    Overflow,
    /// Drop the item: the route already delivered a terminal item.
    Discard,
}

/// The shared bookkeeping for a bounded route. Each transport supplies its
/// own count of unread items.
#[derive(Debug)]
pub(crate) struct BoundState {
    bound: BufferBound,
    /// Set once a terminal item (end marker, an error the decoder does not
    /// continue after, or the overflow error) was queued: the stream has
    /// ended, so later items are discarded and at most one item ever uses the
    /// slot past the cap.
    closed: std::sync::atomic::AtomicBool,
}

impl BoundState {
    pub(crate) fn new(bound: BufferBound) -> Self {
        Self {
            bound,
            closed: std::sync::atomic::AtomicBool::new(false),
        }
    }

    pub(crate) fn closed(&self) -> bool {
        self.closed.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Decide `item`'s fate with `unread` items queued. End markers and
    /// terminal errors always get through; anything else past the cap,
    /// including an error the request continues after, overflows.
    pub(crate) fn admit(&self, item: &RoutedItem, unread: usize) -> Admit {
        use std::sync::atomic::Ordering;
        if self.closed() {
            return Admit::Discard;
        }
        let terminal = match item {
            RoutedItem::Error(Error::Notice(notice)) => !(self.bound.continues)(notice, &self.bound.context),
            RoutedItem::Error(_) => true,
            RoutedItem::Response(message) => self.bound.end.contains(&message.message_type()),
            RoutedItem::Notice(_) | RoutedItem::Gap(_) => false,
        };
        if terminal {
            self.closed.store(true, Ordering::Relaxed);
            Admit::Deliver
        } else if unread >= self.bound.limit {
            self.closed.store(true, Ordering::Relaxed);
            Admit::Overflow
        } else {
            Admit::Deliver
        }
    }

    pub(crate) fn overflow_error(&self) -> RoutedItem {
        Error::BufferLimitExceeded { limit: self.bound.limit }.into()
    }
}

// Result type for the connection read path (parse / I/O outcome).
#[allow(dead_code)]
pub(crate) type Response = Result<ResponseMessage, Error>;

/// One live shared-channel subscription: its request type, the session
/// generation it was made in, and its counted reply. Handed back to
/// `cancel_shared_subscription` so a handle that outlived its session cannot
/// touch the next one's count.
#[cfg(any(feature = "sync", feature = "async"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SharedTicket {
    pub(crate) message_type: OutgoingMessages,
    pub(crate) generation: u64,
    /// The request's entry in [`UnansweredReplies`]; `None` for a request
    /// whose reply is not counted.
    pub(crate) reply: Option<u64>,
}

/// Live streaming subscriptions per shared request type, scoped to a session.
///
/// TWS keeps one subscription per type (`CancelPositions` carries no id), so
/// the cancel goes out only when the last one ends. The bus holds the lock
/// on this across the request/cancel write so the count and the wire agree.
/// One-shot requests are not counted: they never cancel, and a count that is
/// never decremented would withhold every later cancel for that type.
///
/// A reconnect ends every subscription at once (each reads
/// `Error::ConnectionReset`), but the handles are dropped later, one by one,
/// possibly after the same type was resubscribed on the new session. Each
/// reset therefore starts a new generation with empty counts, and a ticket
/// from an earlier generation neither decrements nor cancels.
///
/// `RequestAccountData` also has one account: a request for another account
/// would switch every live subscription to it, so it is refused until the
/// last subscription of the first account ends.
#[cfg(any(feature = "sync", feature = "async"))]
#[derive(Debug, Default)]
pub(crate) struct SharedCounts {
    generation: u64,
    live: std::collections::HashMap<OutgoingMessages, usize>,
    // The account of the live `RequestAccountData` subscriptions; `Some`
    // exactly while any is live.
    account_updates: Option<AccountId>,
}

#[cfg(any(feature = "sync", feature = "async"))]
impl SharedCounts {
    /// Counts a new subscription of `message_type` and returns its ticket.
    /// `account` is an account-updates subscription's account, which
    /// `check_account_updates` admitted; `reply` is the request's entry in
    /// [`UnansweredReplies`].
    pub(crate) fn subscribe(&mut self, message_type: OutgoingMessages, account: Option<&AccountId>, reply: Option<u64>) -> SharedTicket {
        if let Some(account) = account {
            self.account_updates = Some(account.clone());
        }
        if !crate::messages::shared_channel_configuration::is_one_shot_request(message_type) {
            *self.live.entry(message_type).or_insert(0) += 1;
        }
        SharedTicket {
            message_type,
            generation: self.generation,
            reply,
        }
    }

    /// `Err` when `account` is given and account updates for another account
    /// are live; call under the lock, before writing the request.
    pub(crate) fn check_account_updates(&self, account: Option<&AccountId>) -> Result<(), Error> {
        match (&self.account_updates, account) {
            (Some(active), Some(account)) if active != account => Err(Error::AccountUpdatesInUse {
                active: active.to_string(),
                requested: account.to_string(),
            }),
            _ => Ok(()),
        }
    }

    /// `true` while subscriptions to `account`'s updates are live.
    pub(crate) fn is_account_updates_live(&self, account: &AccountId) -> bool {
        self.account_updates.as_ref() == Some(account)
    }

    /// Uncounts `ticket`'s subscription. `true` when the cancel should be
    /// written: the ticket is from this session and no other subscription of
    /// the type is live. A ticket with no counted subscription (one
    /// fabricated in tests) still writes.
    pub(crate) fn unsubscribe(&mut self, ticket: SharedTicket) -> bool {
        if ticket.generation != self.generation {
            log::debug!("shared subscription {:?} outlived its session: cancel skipped", ticket.message_type);
            return false;
        }
        let count = self.live.entry(ticket.message_type).or_insert(0);
        *count = count.saturating_sub(1);
        if *count > 0 {
            log::debug!("shared subscription {:?} ended, {count} still live: cancel withheld", ticket.message_type);
            return false;
        }
        if ticket.message_type == OutgoingMessages::RequestAccountData {
            self.account_updates = None;
        }
        true
    }

    /// Starts a new session. Every subscription counted so far is dead, so
    /// zero is the truth; see the type docs for why their drops must not
    /// decrement.
    pub(crate) fn reset(&mut self) {
        self.generation += 1;
        self.live.clear();
        self.account_updates = None;
    }

    #[cfg(test)]
    pub(crate) fn live(&self, message_type: OutgoingMessages) -> usize {
        self.live.get(&message_type).copied().unwrap_or(0)
    }

    #[cfg(test)]
    pub(crate) fn account_updates(&self) -> Option<&AccountId> {
        self.account_updates.as_ref()
    }
}

/// Refuses a request whose reply TWS will not send while `tws` is lost: one
/// ending in `OpenOrderEnd`. Runs after the throttle, before the request is
/// counted in [`UnansweredReplies`] or written.
///
/// Live (`docs/wire-facts/orders.md`), TWS answered several listings held
/// during a cut with one `OpenOrderEnd`, and each listing left counted made
/// every later one wait behind it until a reconnect. Positions take the other
/// path, [`refused`](UnansweredReplies::refused): TWS answers them with a
/// 2151, and open orders have no such notice to retire a reply by.
///
/// Probed only for a loss reported by 1100; a 2110 (a session connected during
/// an outage) is assumed to behave the same. The check races a 1100 still on
/// the wire, and a listing in flight when the link drops is still counted.
#[cfg(any(feature = "sync", feature = "async"))]
pub(crate) fn refuse_while_tws_lost(request: OutgoingMessages, tws: link_state::TwsLink) -> Result<(), Error> {
    use crate::messages::{shared_channel_configuration::reply_end, IncomingMessages};

    let held = reply_end(request) == Some(IncomingMessages::OpenOrderEnd);
    if held && matches!(tws, link_state::TwsLink::Lost { .. }) {
        return Err(Error::TwsLinkLost);
    }
    Ok(())
}

/// A `Client::on_socket` request's write-gate check: the socket must still be
/// `expected_socket` ([`Error::SocketReplaced`] otherwise), then
/// [`refuse_while_tws_lost`] applies. Both run under the gate, so the link state
/// read is the expected socket's, not a replacement's.
#[cfg(any(feature = "sync", feature = "async"))]
#[derive(Clone, Copy)]
pub(crate) struct SocketRequest {
    expected_socket: u64,
    message_type: OutgoingMessages,
}

#[cfg(any(feature = "sync", feature = "async"))]
impl SocketRequest {
    pub(crate) fn new(expected_socket: u64, message_type: OutgoingMessages) -> Self {
        Self {
            expected_socket,
            message_type,
        }
    }

    fn check(self, link: &link_state::LinkWatch) -> Result<(), Error> {
        let current = link.restored_outages().socket;
        if self.expected_socket != current {
            return Err(Error::SocketReplaced {
                expected: self.expected_socket,
                current,
            });
        }
        refuse_while_tws_lost(self.message_type, link.tws())
    }
}

/// Requests written but not yet answered, per reply end marker, for the
/// shared requests TWS answers one at a time with a full reply each
/// (`ChannelMapping::reply_end`).
/// Every reply reaches every live subscription of its message types, so a
/// subscription made while `n` replies of its end marker are outstanding
/// skips those `n` and then reads its own: without it, `open_orders` called
/// during another `open_orders` ends at the earlier reply's end marker with
/// the tail of that reply, and `all_open_orders` overlapping `open_orders`
/// reads the other request's result set.
///
/// Counted under the same lock as the request write, so the count follows
/// wire order; decremented under the lock that delivers the end marker, so a
/// new subscription sees each end marker exactly when the count does.
///
/// A request stays counted after its subscription is dropped or cancelled:
/// replies carry no request id, so uncounting a late reply would hand it to
/// the next request as its own. TWS still sent the whole reply of a
/// `reqPositions` whose `cancelPositions` went out 95 microseconds after it,
/// and `OpenOrder` frames also arrive unsolicited. If TWS never sends the
/// reply, later requests of the kind wait until a session reset. A positions
/// reply is retired by its `PositionEnd`, by a request-less 2151, which TWS
/// sends in place of a reply it will not send ([`refused`](Self::refused)),
/// or by a session reset; never by a cancel or a drop. A cancel or a drop
/// only records that no subscription waits for the reply any more.
#[cfg(any(feature = "sync", feature = "async"))]
#[derive(Debug, Default)]
pub(crate) struct UnansweredReplies {
    /// Per end marker, the outstanding requests in wire order.
    pending: std::collections::HashMap<crate::messages::IncomingMessages, std::collections::VecDeque<Unanswered>>,
    /// Never reset, so a ticket from an earlier session matches no entry.
    next_id: u64,
}

#[cfg(any(feature = "sync", feature = "async"))]
#[derive(Debug)]
struct Unanswered {
    id: u64,
    /// The request's write has returned. Until then a refusal neither ends
    /// its subscription nor retires its reply: the refusal answers an
    /// earlier request, and this one's reply is still to come.
    written: bool,
    /// A subscription still waits for this reply: not cancelled, dropped, or
    /// ended by a refusal.
    waiting: bool,
}

#[cfg(any(feature = "sync", feature = "async"))]
impl UnansweredReplies {
    /// The outstanding requests of `request`'s end marker.
    fn queue_mut(&mut self, request: OutgoingMessages) -> Option<&mut std::collections::VecDeque<Unanswered>> {
        crate::messages::shared_channel_configuration::reply_end(request).and_then(|end| self.pending.get_mut(&end))
    }

    /// Counts a request of `request` about to be written and returns what its
    /// subscription skips: the replies still outstanding ahead of it. Call
    /// [`written`](Self::written) once the write returns.
    pub(crate) fn add(&mut self, request: OutgoingMessages) -> ReplySkip {
        let Some(end) = crate::messages::shared_channel_configuration::reply_end(request) else {
            return ReplySkip::default();
        };
        let id = self.next_id;
        self.next_id += 1;
        let pending = self.pending.entry(end).or_default();
        let skip = ReplySkip {
            end: Some(end),
            remaining: pending.len(),
            reply: Some(id),
        };
        if skip.remaining > 0 {
            // A held reply makes this request wait; the log shows why.
            log::debug!("{request:?} waits for {} earlier {end:?} replies", skip.remaining);
        }
        pending.push_back(Unanswered {
            id,
            written: false,
            waiting: true,
        });
        skip
    }

    /// Records that the write of `reply`, a request of `request`, returned,
    /// and returns how many replies are still outstanding ahead of it: fewer
    /// than [`add`](Self::add) counted when a refusal retired some meanwhile.
    /// `None` for a request whose reply is not counted.
    pub(crate) fn written(&mut self, request: OutgoingMessages, reply: Option<u64>) -> Option<usize> {
        let pending = self.queue_mut(request)?;
        let ahead = pending.iter().position(|entry| Some(entry.id) == reply)?;
        pending[ahead].written = true;
        Some(ahead)
    }

    /// `false` while the write of `reply`, a request of `request`, has not
    /// returned; `true` for a request whose reply is not counted.
    #[cfg(feature = "sync")]
    pub(crate) fn is_written(&self, request: OutgoingMessages, reply: Option<u64>) -> bool {
        let Some(end) = crate::messages::shared_channel_configuration::reply_end(request) else {
            return true;
        };
        self.pending
            .get(&end)
            .and_then(|pending| pending.iter().find(|entry| Some(entry.id) == reply))
            .is_none_or(|entry| entry.written)
    }

    /// Uncounts a request whose write failed after [`add`](Self::add): the
    /// newest one, as the write lock spans both.
    pub(crate) fn withdraw(&mut self, request: OutgoingMessages) {
        if let Some(pending) = self.queue_mut(request) {
            pending.pop_back();
        }
    }

    /// Records that no subscription waits for `ticket`'s reply any more. The
    /// reply stays counted.
    pub(crate) fn abandon(&mut self, ticket: SharedTicket) {
        if let Some(entry) = self
            .queue_mut(ticket.message_type)
            .and_then(|pending| pending.iter_mut().find(|entry| Some(entry.id) == ticket.reply))
        {
            entry.waiting = false;
        }
    }

    /// Records a frame of `message_type`: an end marker answers the oldest
    /// outstanding request. One with nothing outstanding (TWS sends this
    /// client's open orders and an `OpenOrderEnd` at connect) changes nothing.
    pub(crate) fn answered(&mut self, message_type: crate::messages::IncomingMessages) {
        if let Some(pending) = self.pending.get_mut(&message_type) {
            pending.pop_front();
        }
    }

    /// Records a request-less refusal of `request` (a 2151 for positions),
    /// which TWS sends in place of a reply it then never sends. The refusal
    /// ends every subscription still waiting for its reply (#1359), so it
    /// retires the oldest written replies, one for each subscription it ends
    /// and at least one, and no remaining written reply has a waiting
    /// subscription after it. A request still being written is left alone.
    pub(crate) fn refused(&mut self, request: OutgoingMessages) {
        let Some(pending) = self.queue_mut(request) else {
            return;
        };
        let written = pending.iter().take_while(|entry| entry.written).count();
        let waiting = pending.iter().take(written).filter(|entry| entry.waiting).count();
        pending.drain(..waiting.max(1).min(written));
        for entry in pending.iter_mut().filter(|entry| entry.written) {
            entry.waiting = false;
        }
    }

    /// Starts a new session: nothing written before it will be answered.
    pub(crate) fn clear(&mut self) {
        self.pending.clear();
    }

    #[cfg(test)]
    pub(crate) fn pending(&self, end: crate::messages::IncomingMessages) -> usize {
        self.pending.get(&end).map_or(0, std::collections::VecDeque::len)
    }
}

/// The earlier replies a shared subscription has yet to pass over before its
/// own; see [`UnansweredReplies`].
#[cfg(any(feature = "sync", feature = "async"))]
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ReplySkip {
    end: Option<crate::messages::IncomingMessages>,
    remaining: usize,
    /// The subscription's own entry in [`UnansweredReplies`].
    pub(crate) reply: Option<u64>,
}

#[cfg(any(feature = "sync", feature = "async"))]
impl ReplySkip {
    /// `true` when a frame of `message_type` belongs to an earlier reply, and
    /// so is not this subscription's. Counts down on each end marker.
    pub(crate) fn skips(&mut self, message_type: crate::messages::IncomingMessages) -> bool {
        if self.remaining == 0 {
            return false;
        }
        if self.end == Some(message_type) {
            self.remaining -= 1;
        }
        true
    }
}

// MessageBus trait - defines the interface for message handling
#[cfg(feature = "sync")]
pub(crate) trait MessageBus: Send + Sync {
    /// Open a request-id route and write `packet`. With `bound`, unread items
    /// are capped: see [`BoundState::admit`]. Past the cap the route queues
    /// `Error::BufferLimitExceeded` and discards later frames.
    fn send_request_capped(&self, request_id: RequestId, packet: &[u8], bound: Option<BufferBound>) -> Result<InternalSubscription, Error>;

    /// [`send_request_capped`](Self::send_request_capped) without a cap.
    fn send_request(&self, request_id: RequestId, packet: &[u8]) -> Result<InternalSubscription, Error> {
        self.send_request_capped(request_id, packet, None)
    }

    fn send_executions_request(&self, request_id: RequestId, packet: &[u8], expected_socket: Option<u64>) -> Result<InternalSubscription, Error>;

    fn send_shared_request(&self, message_id: OutgoingMessages, packet: &[u8]) -> Result<InternalSubscription, Error> {
        self.send_shared_request_on_socket(message_id, packet, None)
    }

    fn send_shared_request_on_socket(
        &self,
        message_id: OutgoingMessages,
        packet: &[u8],
        expected_socket: Option<u64>,
    ) -> Result<InternalSubscription, Error>;

    /// `send_shared_request` for `RequestAccountData`, refused with
    /// `Error::AccountUpdatesInUse` while another account is live.
    fn send_account_updates_request(&self, account: &AccountId, packet: &[u8]) -> Result<InternalSubscription, Error>;

    /// Ends one subscription of `message_id`. `packet` is the cancel to write
    /// for the last one; `None` for a stream TWS never cancels, which still
    /// releases the count.
    fn cancel_shared_subscription(&self, ticket: SharedTicket, packet: Option<&[u8]>) -> Result<(), Error>;

    fn send_order_request(&self, order_id: OrderId, packet: &[u8]) -> Result<InternalSubscription, Error>;

    fn send_message(&self, packet: &[u8]) -> Result<(), Error>;

    /// Keeps `packet`, a `RequestMarketDataType`, so the connection re-sends
    /// it after every reconnect, then writes it.
    fn send_market_data_type(&self, packet: &[u8]) -> Result<(), Error>;

    fn create_order_update_subscription(&self) -> Result<InternalSubscription, Error>;

    /// A stream of `order_id`'s `OrderStatus` frames, copied alongside their
    /// normal routing and starting with the latest one seen. Nothing is written.
    fn create_order_status_subscription(&self, order_id: OrderId) -> Result<InternalSubscription, Error>;

    fn notice_subscribe(&self) -> crate::subscriptions::notice_stream::sync_impl::NoticeStream;

    fn ensure_shutdown(&self);

    /// Block until the session is connected again, returning
    /// [`Error::ConnectionFailed`] if the reconnect gave up,
    /// [`Error::Shutdown`] after a shutdown, or [`Error::Timeout`] if
    /// `deadline` passes first.
    fn wait_connected(&self, deadline: Option<std::time::Instant>) -> Result<(), Error>;

    fn is_connected(&self) -> bool;

    /// Counts sessions: 0 at connect, bumped each time a reconnect resets
    /// the bus. A subscription compares it with the generation its request
    /// was sent in: once they differ, the request died with an earlier
    /// session and a cancel would name an id the current session never saw.
    fn session_generation(&self) -> u64;

    /// What the global notices and the transport have reported about TWS's
    /// link to IB and the data farms; see `Client::link_state`.
    fn link_state(&self) -> link_state::LinkState;
    /// Completed link outages on the current socket; see `Client::restored_outages`.
    fn restored_outages(&self) -> link_state::RestoredOutages;
}

// InternalSubscription - handles receiving messages for sync subscriptions
#[cfg(feature = "sync")]
#[derive(Debug)]
pub(crate) struct InternalSubscription {
    receiver: Option<Receiver<RoutedItem>>,   // this subscription's own queue
    sender: Option<Sender<RoutedItem>>,       // feeds `receiver`, for the cancel notification
    signaler: Sender<Signal>,                 // for client to signal termination
    lease: Mutex<Option<Lease>>,              // the registration's liveness; released at cancel or drop
    pub(crate) request_id: Option<RequestId>, // initiating request id
    pub(crate) order_id: Option<OrderId>,     // initiating order id
    pub(crate) shared: Option<SharedTicket>,  // shared-channel identity, when routed by message type
    pub(crate) session: u64,                  // bus session generation the request was sent in
    order_status: Option<OrderId>,            // the order a status stream follows
}

#[cfg(feature = "sync")]
impl InternalSubscription {
    fn pick_receiver(&self) -> Option<&Receiver<RoutedItem>> {
        self.receiver.as_ref()
    }

    /// Blocks until next message become available.
    pub(crate) fn next(&self) -> Option<Response> {
        Self::receive(self.pick_receiver()?)
    }

    /// [`next`](Self::next) bounded by `deadline`: `Err(Error::Timeout)` once
    /// it passes, `Ok(None)` when the stream has ended.
    pub(crate) fn next_before(&self, deadline: std::time::Instant) -> Result<Option<Response>, Error> {
        let Some(receiver) = self.pick_receiver() else {
            return Ok(None);
        };
        loop {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            match receiver.recv_timeout(remaining) {
                Ok(item) => {
                    if let Some(legacy) = item.into_legacy() {
                        return Ok(Some(legacy));
                    }
                }
                Err(RecvTimeoutError::Timeout) => return Err(Error::Timeout),
                Err(RecvTimeoutError::Disconnected) => return Ok(None),
            }
        }
    }

    /// Returns message if available or immediately returns None.
    ///
    /// Test-only since the `SubscriptionItem` migration retired the last
    /// production caller; transport tests still drive the bus through the
    /// legacy projection. Mirrors the `#[cfg(test)]` gating on
    /// [`try_next_routed`](Self::try_next_routed).
    #[cfg(test)]
    pub(crate) fn try_next(&self) -> Option<Response> {
        Self::try_receive(self.pick_receiver()?)
    }

    /// Waits for next message until specified timeout. Test-only — see
    /// [`try_next`](Self::try_next).
    #[cfg(test)]
    pub(crate) fn next_timeout(&self, timeout: std::time::Duration) -> Option<Response> {
        self.next_before(std::time::Instant::now() + timeout).ok().flatten()
    }

    /// Blocks until the next RoutedItem is available, exposing the typed
    /// dispatcher envelope (Response / Notice / Error) without the legacy
    /// ResponseMessage/Error projection.
    pub(crate) fn next_routed(&self) -> Option<RoutedItem> {
        self.pick_receiver()?.recv().ok()
    }

    /// Non-blocking variant of [`next_routed`](Self::next_routed). Returns
    /// `None` if no `RoutedItem` is queued right now.
    pub(crate) fn try_next_routed(&self) -> Option<RoutedItem> {
        self.pick_receiver()?.try_recv().ok()
    }

    /// Bounded-wait variant of [`next_routed`](Self::next_routed). Returns
    /// `None` if no `RoutedItem` arrives before `deadline`.
    pub(crate) fn next_before_routed(&self, deadline: std::time::Instant) -> Option<RoutedItem> {
        self.pick_receiver()?.recv_deadline(deadline).ok()
    }

    pub(crate) fn cancel(&self) {
        if let Some(sender) = &self.sender {
            if let Err(e) = sender.send(Error::Cancelled.into()) {
                log::warn!("error sending cancel notification: {e}")
            }
        }
        // A cancelled subscription is unregistered by the cleanup thread once
        // it processes this signal, rather than at the handle's drop: a handle
        // kept after `cancel()` must not go on collecting frames. Frames
        // dispatched before the signal is processed still land on the queue,
        // behind `Cancelled`. The signal carries this lease, so cleanup
        // removes only this subscription's registration, never a newer one
        // under the same id. The lease is released here, so the later drop
        // sends nothing.
        self.release("cancel");
    }

    /// Release the lease and send the cleanup signal, once per subscription:
    /// whichever of cancel and drop comes first. Released before the signal is
    /// sent, so the registration reads as dead from here on:
    /// `create_order_update_subscription` can replace it before the cleanup
    /// thread runs. Cleanup itself matches identity only (see `Signal`).
    fn release(&self, cause: &str) {
        let lease = common::lock(&self.lease).take();
        let Some(lease) = lease else {
            return;
        };
        let lease_ref = lease.downgrade();
        drop(lease);
        if let Err(e) = self.signaler.send(self.signal(lease_ref)) {
            log::warn!("error sending {cause} signal: {e}");
        }
    }

    /// The cleanup signal for this subscription, identified by `lease`.
    fn signal(&self, lease: LeaseRef) -> Signal {
        match (self.request_id, self.order_id, self.shared, self.order_status) {
            (Some(request_id), _, _, _) => Signal::Request(request_id, lease),
            (_, Some(order_id), _, _) => Signal::Order(order_id, lease),
            (_, _, Some(_), _) => Signal::Shared(lease),
            (_, _, _, Some(order_id)) => Signal::OrderStatus(order_id, lease),
            // No request, order id or shared ticket: the order update stream.
            _ => Signal::OrderUpdateStream(lease),
        }
    }

    fn receive(receiver: &Receiver<RoutedItem>) -> Option<Response> {
        loop {
            if let Some(legacy) = receiver.recv().ok()?.into_legacy() {
                return Some(legacy);
            }
        }
    }

    #[cfg(test)]
    fn try_receive(receiver: &Receiver<RoutedItem>) -> Option<Response> {
        loop {
            if let Some(legacy) = receiver.try_recv().ok()?.into_legacy() {
                return Some(legacy);
            }
        }
    }
}

#[cfg(feature = "sync")]
impl Drop for InternalSubscription {
    fn drop(&mut self) {
        self.release("drop");
    }
}

// Signals are used to notify the backend when a subscriber is cancelled or
// dropped. This facilitates the cleanup of the SenderHashes. Each signal
// carries the subscription's lease; cleanup removes a registration only when
// it holds that lease, so a stale signal cannot remove a newer registration
// under the same key.
#[cfg(feature = "sync")]
pub(crate) enum Signal {
    Request(RequestId, LeaseRef),
    Order(OrderId, LeaseRef),
    OrderUpdateStream(LeaseRef),
    OrderStatus(OrderId, LeaseRef),
    Shared(LeaseRef),
}

// SubscriptionBuilder for creating InternalSubscription instances
#[cfg(feature = "sync")]
pub(crate) struct SubscriptionBuilder {
    receiver: Option<Receiver<RoutedItem>>,
    sender: Option<Sender<RoutedItem>>,
    signaler: Option<Sender<Signal>>,
    lease: Option<Lease>,
    order_id: Option<OrderId>,
    request_id: Option<RequestId>,
    shared: Option<SharedTicket>,
    session: u64,
    order_status: Option<OrderId>,
}

#[cfg(feature = "sync")]
impl SubscriptionBuilder {
    pub(crate) fn new() -> Self {
        Self {
            receiver: None,
            sender: None,
            signaler: None,
            lease: None,
            order_id: None,
            request_id: None,
            shared: None,
            session: 0,
            order_status: None,
        }
    }

    pub(crate) fn receiver(mut self, receiver: Receiver<RoutedItem>) -> Self {
        self.receiver = Some(receiver);
        self
    }

    pub(crate) fn sender(mut self, sender: Sender<RoutedItem>) -> Self {
        self.sender = Some(sender);
        self
    }

    pub(crate) fn signaler(mut self, signaler: Sender<Signal>) -> Self {
        self.signaler = Some(signaler);
        self
    }

    pub(crate) fn lease(mut self, lease: Lease) -> Self {
        self.lease = Some(lease);
        self
    }

    pub(crate) fn order_id(mut self, order_id: OrderId) -> Self {
        self.order_id = Some(order_id);
        self
    }

    pub(crate) fn request_id(mut self, request_id: RequestId) -> Self {
        self.request_id = Some(request_id);
        self
    }

    pub(crate) fn shared(mut self, ticket: SharedTicket) -> Self {
        self.shared = Some(ticket);
        self
    }

    /// The bus session generation the request was sent in; see
    /// [`MessageBus::session_generation`].
    pub(crate) fn session(mut self, session: u64) -> Self {
        self.session = session;
        self
    }

    /// A status stream on `order_id` (`create_order_status_subscription`).
    pub(crate) fn order_status(mut self, order_id: OrderId) -> Self {
        self.order_status = Some(order_id);
        self
    }

    pub(crate) fn build(self) -> InternalSubscription {
        let (Some(receiver), Some(signaler), Some(lease)) = (self.receiver, self.signaler, self.lease) else {
            panic!("bad configuration");
        };
        InternalSubscription {
            receiver: Some(receiver),
            sender: self.sender,
            signaler,
            lease: Mutex::new(Some(lease)),
            request_id: self.request_id,
            order_id: self.order_id,
            shared: self.shared,
            session: self.session,
            order_status: self.order_status,
        }
    }
}

// Sync exports
#[cfg(feature = "sync")]
pub use sync::TcpMessageBus;

// Async exports (placeholder for now)
#[cfg(feature = "async")]
pub use r#async::{AsyncInternalSubscription, AsyncMessageBus};

pub mod connection;
pub(crate) mod raw_capture;
pub mod recorder;
pub mod routing;

#[cfg(all(test, any(feature = "sync", feature = "async")))]
mod tests;
