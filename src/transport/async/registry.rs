//! The async bus's channel registries: its [`Route`] for the shared
//! [`RouteTable`], and [`SharedChannels`], the counterpart of the sync
//! `SharedChannels`. Each owns its map and lock, so routing and teardown are
//! one call per registry instead of open-coded per map.
//!
//! The maps sit behind std locks, which no caller holds across an `.await`,
//! so teardown needs no runtime: `Client::drop` runs the whole shutdown.

use std::collections::HashMap;
use std::fmt::{Debug, Display};
use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock, RwLock, RwLockReadGuard, RwLockWriteGuard};

use log::trace;
use tokio::sync::{broadcast, Mutex};

use crate::accounts::AccountId;
use crate::messages::{shared_channel_configuration, IncomingMessages, OutgoingMessages, ResponseMessage};
use crate::transport::account_snapshot::AccountSnapshot;
use crate::transport::common::{lock, read_lock, write_lock, LeaseRef};
use crate::transport::link_state::LinkWatch;
use crate::transport::route_table::{Registration, RouteTable, WriteState};
use crate::transport::{Admit, BoundState, BufferBound, ReplySkip, RoutedItem, SharedCounts, SharedTicket, UnansweredReplies};
use crate::Error;

pub(super) type BroadcastSender = broadcast::Sender<RoutedItem>;

/// A registration: the channel, its subscription's lease, plus an unread-item
/// cap when the request was opened with a `send_request_capped` bound.
#[derive(Debug)]
pub(super) struct Route {
    pub(super) sender: BroadcastSender,
    pub(super) lease: LeaseRef,
    bound: Option<RouteBound>,
    state: WriteState,
}

#[derive(Debug)]
struct RouteBound {
    state: BoundState,
    /// Items sent to the channel, and items the subscription has read (its
    /// `AsyncInternalSubscription::reads`): the difference is unread.
    /// `Sender::len()` can't stand in, since it counts values the
    /// never-reading `template_receiver` hasn't seen.
    sent: AtomicUsize,
    reads: Arc<AtomicUsize>,
}

impl RouteBound {
    fn unread(&self) -> usize {
        self.sent.load(Ordering::Relaxed).saturating_sub(self.reads.load(Ordering::Relaxed))
    }
}

impl Route {
    pub(super) fn unbounded(sender: BroadcastSender, lease: LeaseRef) -> Self {
        Self {
            sender,
            lease,
            bound: None,
            state: WriteState::default(),
        }
    }

    /// A bounded route's channel has one slot more than `bound.limit`, for the
    /// one terminal item (end marker, error, or overflow error) that may
    /// arrive with the cap full, so sending it never evicts a queued item.
    /// `reads` is the subscription's read counter.
    pub(super) fn bounded(sender: BroadcastSender, lease: LeaseRef, bound: BufferBound, reads: Arc<AtomicUsize>) -> Self {
        let bound = RouteBound {
            state: BoundState::new(bound),
            sent: AtomicUsize::new(0),
            reads,
        };
        Self {
            sender,
            lease,
            bound: Some(bound),
            state: WriteState::default(),
        }
    }
}

impl Registration for Route {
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
        self.bound.as_ref().is_some_and(|bound| bound.state.closed())
    }

    /// Send `item`, subject to a bounded route's cap ([`BoundState::admit`]).
    /// The dispatcher is the only producer, so the unread check cannot race
    /// another send. Never blocks.
    fn deliver(&self, id: &(impl Debug + Display), item: RoutedItem) {
        let item = match &self.bound {
            Some(bound) => match bound.state.admit(&item, bound.unread()) {
                Admit::Deliver => {
                    bound.sent.fetch_add(1, Ordering::Relaxed);
                    item
                }
                Admit::Overflow => bound.state.overflow_error(),
                Admit::Discard => {
                    trace!("discarding item for closed route {id}");
                    return;
                }
            },
            None => item,
        };
        let _ = self.sender.send(item);
    }

    fn fail(&self, item: RoutedItem) {
        let _ = self.sender.send(item);
    }

    fn alias(&self) -> Self {
        Self::unbounded(self.sender.clone(), self.lease.clone())
    }
}

/// Routes keyed by request id, order id, or execution id.
pub(super) type SenderHash<K> = RouteTable<K, Route>;

#[cfg(test)]
impl<K: std::hash::Hash + Eq + Debug + Display> RouteTable<K, Route> {
    pub(super) fn sender(&self, id: &K) -> Option<BroadcastSender> {
        self.newest(id, |route| route.sender.clone())
    }
}

/// One broadcast channel per shared request type and session. Senders are
/// allocated on the first subscription and retired on reset so that old
/// receivers, including their clones, cannot get the next session's frames.
#[derive(Debug)]
pub(super) struct SharedChannels {
    /// One entry per request type; emptied at shutdown, which closes them.
    /// A std lock, never held across an `.await`, so shutdown can run from
    /// `Drop`.
    channels: RwLock<HashMap<OutgoingMessages, SharedChannel>>,
    /// Live subscriptions per request type; see [`SharedCounts`].
    /// A tokio lock: it spans the request write.
    counts: Mutex<SharedCounts>,
    /// Held across end dispatch and receiver creation so the reply cursor
    /// and the receiver agree on which end markers the receiver can see.
    replies: Arc<std::sync::Mutex<SharedReplies>>,
}

#[derive(Debug, Default)]
struct SharedReplies {
    unanswered: UnansweredReplies,
    dispatched: HashMap<IncomingMessages, usize>,
    generation: u64,
    resetting: bool,
    /// Request-less refusals delivered per request type; see
    /// [`SharedReplySkip::refusals`].
    refusals: HashMap<OutgoingMessages, usize>,
    /// The live account-updates stream's latest frames, recorded under the
    /// lock that broadcasts them, so a seeded receiver neither misses nor
    /// repeats a frame.
    account: AccountSnapshot,
}

/// A new shared subscription, from [`SharedChannels::subscribe`].
pub(super) struct SharedSubscription {
    pub(super) receiver: broadcast::Receiver<RoutedItem>,
    pub(super) ticket: SharedTicket,
    pub(super) skip: SharedReplySkip,
    /// Frames the subscription reads before its receiver: a second
    /// account-updates subscription's copy of the live stream.
    pub(super) seed: Vec<ResponseMessage>,
}

#[derive(Default)]
pub(super) struct SharedReplySkip {
    skip: ReplySkip,
    cursor: Option<ReplyCursor>,
    pub(super) finished: bool,
    /// Refusals delivered to the channel while this subscription's request
    /// was still being written. They answer earlier requests, so the
    /// subscription passes over them.
    refusals: usize,
}

#[derive(Clone)]
struct ReplyCursor {
    replies: Arc<std::sync::Mutex<SharedReplies>>,
    skip_through: usize,
    generation: u64,
}

impl SharedReplySkip {
    pub(super) fn resubscribe(&self, receiver: &broadcast::Receiver<RoutedItem>) -> (broadcast::Receiver<RoutedItem>, Self) {
        let Some(cursor) = &self.cursor else {
            return (receiver.resubscribe(), Self::default());
        };
        // The new receiver starts after every end already dispatched, even
        // when the source receiver has not consumed those frames.
        let replies = lock(&cursor.replies);
        let receiver = receiver.resubscribe();
        let mut skip = ReplySkip::default();
        if replies.generation == cursor.generation {
            if let Some(end) = self.skip.end {
                let dispatched = replies.dispatched.get(&end).copied().unwrap_or(0);
                skip = ReplySkip {
                    end: Some(end),
                    remaining: cursor.skip_through.saturating_sub(dispatched),
                    reply: self.skip.reply,
                };
            }
        }
        (
            receiver,
            Self {
                skip,
                cursor: self.cursor.clone(),
                finished: false,
                // The clone's receiver starts after them.
                refusals: 0,
            },
        )
    }

    pub(super) fn session_reset(&self) -> bool {
        self.cursor
            .as_ref()
            .is_some_and(|cursor| lock(&cursor.replies).generation != cursor.generation)
    }

    pub(super) fn waiting_for_end(&self) -> bool {
        self.skip.remaining > 0
    }

    pub(super) fn skips(&mut self, message_type: IncomingMessages) -> bool {
        self.skip.skips(message_type)
    }

    /// `true` for a refusal that answers an earlier request (see `refusals`).
    pub(super) fn skips_refusal(&mut self) -> bool {
        if self.refusals == 0 {
            return false;
        }
        self.refusals -= 1;
        true
    }
}

/// Withdraws a counted request from [`UnansweredReplies`] when dropped.
struct Withdraw<'a> {
    replies: &'a std::sync::Mutex<SharedReplies>,
    message_type: OutgoingMessages,
    started: &'a AtomicBool,
}

impl Drop for Withdraw<'_> {
    fn drop(&mut self) {
        if !self.started.load(Ordering::Relaxed) {
            lock(self.replies).unanswered.withdraw(self.message_type);
        }
    }
}

#[derive(Debug)]
struct SharedChannel {
    responses: &'static [IncomingMessages],
    capacity: usize,
    /// Unset until the first subscription; a frame for a channel nobody has
    /// subscribed to has no receiver anyway.
    sender: OnceLock<BroadcastSender>,
}

impl SharedChannel {
    fn subscribe(&self) -> broadcast::Receiver<RoutedItem> {
        self.sender.get_or_init(|| broadcast::channel(self.capacity).0).subscribe()
    }
}

impl SharedChannels {
    /// `capacity` maps each request type to its channel's capacity.
    pub(super) fn new(capacity: impl Fn(OutgoingMessages) -> usize) -> Self {
        let channels = shared_channel_configuration::CHANNEL_MAPPINGS
            .iter()
            .map(|mapping| {
                let channel = SharedChannel {
                    responses: mapping.responses,
                    capacity: capacity(mapping.request),
                    sender: OnceLock::new(),
                };
                (mapping.request, channel)
            })
            .collect();
        Self {
            channels: RwLock::new(channels),
            counts: Mutex::new(SharedCounts::default()),
            replies: Arc::new(std::sync::Mutex::new(SharedReplies::default())),
        }
    }

    /// Runs `write` for a new subscription of `message_type` and counts it on
    /// success; returns the receiver, the ticket, the earlier replies the
    /// receiver passes over, and the frames it starts from. The count lock spans the write so the count and
    /// the wire agree; the receiver is created under it, before the write, so
    /// unanswered requests are counted in wire order. `account` is the
    /// account-updates account, checked before the write. `write` sets
    /// `started` once a byte reaches the writer: a request dropped before
    /// then is uncounted, one dropped after stays counted. A second
    /// subscription to the live account writes nothing: TWS answers a
    /// repeated subscribe with nothing, so it starts from the stream's
    /// latest frames instead.
    pub(super) async fn subscribe<F: Future<Output = Result<(), Error>>>(
        &self,
        message_type: OutgoingMessages,
        account: Option<&AccountId>,
        started: &AtomicBool,
        link: &LinkWatch,
        write: impl FnOnce() -> F,
    ) -> Result<SharedSubscription, Error> {
        let mut counts = self.counts.lock().await;
        counts.check_account_updates(account)?;
        let live = account.is_some_and(|account| counts.is_account_updates_live(account));
        let mut seed = Vec::new();
        let refusals_before;
        let dispatched_before;
        let (receiver, mut skip) = {
            let mut replies = lock(&self.replies);
            if replies.resetting {
                return Err(Error::Reconnecting);
            }
            link.check_shared_request(message_type)?;
            let receiver = self
                .channels()
                .get(&message_type)
                .map(SharedChannel::subscribe)
                .ok_or_else(|| Error::InvalidArgument(format!("No shared channel configured for message type: {message_type:?}")))?;
            if message_type == OutgoingMessages::RequestAccountData {
                if live {
                    seed = replies.account.seed();
                } else {
                    replies.account.start();
                }
            }
            let skip = replies.unanswered.add(message_type);
            refusals_before = replies.refusals.get(&message_type).copied().unwrap_or(0);
            dispatched_before = skip.end.and_then(|end| replies.dispatched.get(&end).copied()).unwrap_or(0);
            let skip_through = skip
                .end
                .filter(|_| skip.remaining > 0)
                .map_or(0, |end| *replies.dispatched.entry(end).or_default() + skip.remaining);
            let cursor = ReplyCursor {
                replies: Arc::clone(&self.replies),
                skip_through,
                generation: replies.generation,
            };
            (
                receiver,
                SharedReplySkip {
                    skip,
                    cursor: Some(cursor),
                    finished: false,
                    refusals: 0,
                },
            )
        };
        // Keep an ambiguous request counted until its End or session reset:
        // a custom writer can expose bytes to TWS before its flush completes.
        let pending = Withdraw {
            replies: &self.replies,
            message_type,
            started,
        };
        if !live {
            if let Err(e) = write().await {
                if account.is_some() {
                    lock(&self.replies).account.stop();
                }
                return Err(e);
            }
        }
        let mut replies = lock(&self.replies);
        if replies.resetting {
            return Err(Error::ConnectionReset);
        }
        std::mem::forget(pending);
        if let (Some(ahead), Some(end)) = (replies.unanswered.written(message_type, skip.skip.reply), skip.skip.end) {
            if skip.skip.remaining > 0 {
                // The receiver still holds the end markers dispatched during
                // the write; a refusal meanwhile retired replies without one.
                let dispatched = replies.dispatched.get(&end).copied().unwrap_or(0);
                skip.skip.remaining = ahead + (dispatched - dispatched_before);
                if let Some(cursor) = &mut skip.cursor {
                    cursor.skip_through = dispatched + ahead;
                }
            }
        }
        // Refusals delivered while the write ran answer earlier requests;
        // the receiver passes over them.
        skip.refusals = replies.refusals.get(&message_type).copied().unwrap_or(0) - refusals_before;
        Ok(SharedSubscription {
            receiver,
            ticket: counts.subscribe(message_type, account, skip.skip.reply),
            skip,
            seed,
        })
    }

    /// Uncounts `ticket`'s subscription; runs `write` (the cancel) only when
    /// `SharedCounts::unsubscribe` says so. The request's reply stays counted:
    /// TWS still sends it after the cancel.
    pub(super) async fn unsubscribe<F: Future<Output = Result<(), Error>>>(
        &self,
        ticket: SharedTicket,
        write: impl FnOnce() -> F,
    ) -> Result<(), Error> {
        let mut counts = self.counts.lock().await;
        let resetting = {
            let mut replies = lock(&self.replies);
            replies.unanswered.abandon(ticket);
            replies.resetting
        };
        if resetting || !counts.unsubscribe(ticket) {
            return Ok(());
        }
        if ticket.message_type == OutgoingMessages::RequestAccountData {
            lock(&self.replies).account.stop();
        }
        write().await
    }

    /// Delivers `item()`, a request-less refusal of `request`, to its channel
    /// and retires the replies it refuses (see [`UnansweredReplies::refused`]),
    /// under one lock: a subscription made meanwhile neither gets the refusal
    /// nor loses its reply to it.
    pub(super) fn refuse(&self, request: OutgoingMessages, item: impl Fn() -> RoutedItem) {
        let mut replies = lock(&self.replies);
        self.send_to_request(request, item);
        *replies.refusals.entry(request).or_default() += 1;
        replies.unanswered.refused(request);
    }

    fn channels(&self) -> RwLockReadGuard<'_, HashMap<OutgoingMessages, SharedChannel>> {
        read_lock(&self.channels)
    }

    fn channels_mut(&self) -> RwLockWriteGuard<'_, HashMap<OutgoingMessages, SharedChannel>> {
        write_lock(&self.channels)
    }

    /// Ends the session's shared channels: their senders are dropped, so
    /// every receiver, clones included, ends instead of reading the next
    /// session's frames, and subscribing is refused until `reset_counts`.
    pub(super) fn retire_session(&self) {
        let mut replies = lock(&self.replies);
        replies.resetting = true;
        replies.generation += 1;
        for channel in self.channels_mut().values_mut() {
            drop(channel.sender.take());
        }
    }

    /// Every live shared subscription has just been failed: start a new
    /// generation so their later drops cannot touch the next session's
    /// counts, and forget the replies the old session never sent.
    pub(super) async fn reset_counts(&self) {
        let mut counts = self.counts.lock().await;
        let mut replies = lock(&self.replies);
        counts.reset();
        replies.unanswered.clear();
        replies.dispatched.clear();
        replies.account.stop();
        replies.resetting = false;
    }

    /// Sends `item()` once to every channel selected by `filter`; returns how
    /// many were selected.
    fn send_to(&self, filter: impl Fn(OutgoingMessages, &SharedChannel) -> bool, item: impl Fn() -> RoutedItem) -> usize {
        let channels = self.channels();
        let mut selected = 0;
        for (request, channel) in channels.iter().filter(|(request, channel)| filter(**request, channel)) {
            selected += 1;
            // Fails only with no receivers: nobody is subscribed.
            if channel.sender.get().is_none_or(|sender| sender.send(item()).is_err()) {
                trace!("no shared subscription for {request:?}");
            }
        }
        selected
    }

    /// Deliver `message` to every channel whose request maps `message_type`.
    /// Returns `false` when no channel maps it (or after shutdown).
    pub(super) fn send_message(&self, message_type: IncomingMessages, message: &ResponseMessage) -> bool {
        let mut replies = lock(&self.replies);
        let selected = self.send_to(|_, channel| channel.responses.contains(&message_type), || message.clone().into());
        replies.unanswered.answered(message_type);
        replies.account.record(message_type, message);
        if let Some(dispatched) = replies.dispatched.get_mut(&message_type) {
            *dispatched += 1;
        }
        selected > 0
    }

    /// Deliver `item()` to `request`'s channel.
    pub(super) fn send_to_request(&self, request: OutgoingMessages, item: impl Fn() -> RoutedItem) {
        self.send_to(|channel_request, _| channel_request == request, item);
    }

    /// Deliver `item()` once to every channel.
    #[cfg(test)]
    pub(super) fn notify_all(&self, item: impl Fn() -> RoutedItem) {
        self.send_to(|_, _| true, item);
    }

    /// Fail in-flight one-shot requests fast by delivering an error to the
    /// one-shot channels only. Used for request-less errors, which carry no
    /// id to correlate. Streaming channels are excluded so an unrelated error
    /// can't terminate a live stream.
    pub(super) fn fail_one_shot_channels(&self, item: impl Fn() -> RoutedItem) {
        let one_shot = shared_channel_configuration::exclusive_one_shot_response_types();
        self.send_to(|_, channel| channel.responses.iter().any(|r| one_shot.contains(r)), item);
    }

    /// Deliver `item()` once to every channel, then drop the senders so every
    /// subscription ends after it. Later sends are no-ops.
    ///
    /// The counterpart of sync `SharedChannels::fail_all` (notify and clear
    /// under one lock); named `close` because async channels persist across
    /// subscriptions, and a closed registry refuses later subscribes.
    pub(super) fn close(&self, item: impl Fn() -> RoutedItem) {
        let mut channels = self.channels_mut();
        for sender in channels.values().filter_map(|channel| channel.sender.get()) {
            let _ = sender.send(item());
        }
        channels.clear();
    }

    #[cfg(test)]
    pub(super) async fn live(&self, message_type: OutgoingMessages) -> usize {
        self.counts.lock().await.live(message_type)
    }

    #[cfg(test)]
    pub(super) fn unanswered(&self, end: IncomingMessages) -> usize {
        lock(&self.replies).unanswered.pending(end)
    }

    #[cfg(test)]
    pub(super) async fn account_updates(&self) -> Option<AccountId> {
        self.counts.lock().await.account_updates().cloned()
    }
}

#[cfg(test)]
#[path = "registry_tests.rs"]
mod tests;
