//! Common utilities shared between sync and async transport implementations

use std::collections::{hash_map::Entry, HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard, Weak};
use std::time::Duration;

use log::info;

use crate::client::ids::WireId;
use crate::errors::Error;
use crate::messages::{IncomingMessages, ResponseMessage, MESSAGE_ID_LEN};
use crate::notices::{DroppedFrame, NoticeEvent};
use crate::subscriptions::common::RoutedItem;

// Poison recovery. Locks taken through these helpers guard state that each
// critical section leaves whole (single map/vec operations, flag stores), so a
// panic elsewhere cannot break an invariant. Recover the guard rather than
// cascade that panic into every later route, broadcast and teardown.

/// Lock `mutex`, recovering the guard if a panicking holder poisoned it.
pub(crate) fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Read-lock `rwlock`, recovering the guard if a panicking holder poisoned it.
pub(crate) fn read_lock<T: ?Sized>(rwlock: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    rwlock.read().unwrap_or_else(PoisonError::into_inner)
}

/// Write-lock `rwlock`, recovering the guard if a panicking holder poisoned it.
pub(crate) fn write_lock<T: ?Sized>(rwlock: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    rwlock.write().unwrap_or_else(PoisonError::into_inner)
}

/// Poison a lock the way a panic would: hold the guard `acquire` returns
/// while a scoped thread panics.
#[cfg(test)]
pub(crate) fn poison_with<G>(acquire: impl FnOnce() -> G + Send) {
    std::thread::scope(|scope| {
        let _ = scope
            .spawn(|| {
                let _guard = acquire();
                panic!("poison the lock");
            })
            .join();
    });
}

/// Sink for unrouted notice-stream events observed during the handshake.
/// Production impls forward to the per-feature notice broadcaster owned by
/// `Connection`, so handshake-time events reach any pre-bound `NoticeStream`
/// the user obtained from `ClientBuilder::connect_with_notice_stream`.
pub(crate) trait NoticeSink: Send + Sync {
    fn deliver(&self, event: NoticeEvent);
}

/// Log a routed notice/error that arrived bound to an id with no matching
/// request or order channel. The dispatcher only constructs `Notice` and
/// `Error` variants for this path; `Response` is unreachable here.
pub(crate) fn log_orphan(id: WireId, item: &RoutedItem) {
    match item {
        RoutedItem::Notice(n) => info!("no recipient for notice (id={id}): {n}"),
        RoutedItem::Gap(gap) => info!("no recipient for gap (id={id}): {gap}"),
        RoutedItem::Error(e) => info!("no recipient for error (id={id}): {e}"),
        RoutedItem::Response(_) => {}
    }
}

/// Report a frame that reached the end of routing with no recipient.
///
/// Two very different situations end up here, and conflating them is what made
/// a desynchronized stream indistinguishable from an idle one:
///
/// - **Unknown message kind** ([`IncomingMessages::NotValid`]) — nothing can
///   ever route this, and it is the shape a framing slip takes. Published to
///   the notice stream as [`DroppedFrame::UnknownType`] so a consumer can
///   react programmatically rather than by reading logs.
/// - **Known kind, nobody listening** — an ordinary steady-state condition, so
///   it stays at `info` and raises no event.
///
/// The blocking transport logged both at `info` and the async transport logged
/// neither, which is how the incident in
/// #891 produced farm notices and no
/// decode error.
pub(crate) fn report_unroutable_frame(message: &ResponseMessage, notice_sink: &dyn NoticeSink) {
    if message.message_type() == IncomingMessages::NotValid {
        DroppedFrame::unknown_type(message).report(notice_sink);
    } else {
        info!("no recipient found for: {message:?}");
    }
}

/// Session state behind both buses' connection signals.
///
/// `Disconnected` while a reconnect may still bring the session back;
/// `ShutDown` and `Failed` (the reconnect gave up, or the dispatcher died)
/// are terminal and latch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SessionState {
    Connected,
    Disconnected,
    ShutDown,
    Failed,
}

impl SessionState {
    /// Neither a reconnect nor a later shutdown moves the session out of a
    /// terminal state.
    pub(crate) fn is_terminal(self) -> bool {
        matches!(self, SessionState::ShutDown | SessionState::Failed)
    }

    /// The send gate's verdict: live, reconnecting, or gone for good.
    pub(crate) fn check(self) -> Result<(), Error> {
        match self {
            SessionState::Connected => Ok(()),
            SessionState::Disconnected => Err(Error::Reconnecting),
            SessionState::ShutDown => Err(Error::Shutdown),
            SessionState::Failed => Err(Error::ConnectionFailed),
        }
    }

    /// Like [`check`](Self::check), but `Ok` while reconnecting: for streams
    /// that write nothing and may be opened mid-reconnect.
    pub(crate) fn check_ended(self) -> Result<(), Error> {
        if self.is_terminal() {
            self.check()
        } else {
            Ok(())
        }
    }
}

/// Default maximum number of reconnection attempts.
///
/// Overridable per client via `ClientBuilder::max_reconnect_attempts` /
/// `ClientBuilder::reconnect_forever`.
pub(crate) const MAX_RECONNECT_ATTEMPTS: u32 = 20;

/// The longest wait between connect attempts, in seconds: the cap of the
/// reconnect's [`FibonacciBackoff`], and of the first connect's retry. A
/// policy: a TWS that comes back is reached within 30 s, and one that stays
/// down sees at most two attempts a minute.
pub(crate) const RECONNECT_BACKOFF_MAX_SECS: u64 = 30;

/// Largest frame body rust-ibapi will accept from a length prefix, matching the
/// official client's `Constants.MaxMsgSize` (`0x00FFFFFF`, ~16 MiB), which
/// `EReader.readSingleMessage` enforces with `BAD_LENGTH`. Nothing in the wire
/// format bounds the 4-byte prefix on its own.
pub(crate) const MAX_FRAME_LENGTH: usize = 0x00FF_FFFF;

/// Smallest valid frame body: every TWS frame is `[4-byte BE msg_id][payload]`,
/// so a body that cannot hold the message id is malformed by definition. An
/// empty payload after the id is legal.
pub(crate) const MIN_FRAME_LENGTH: usize = MESSAGE_ID_LEN;

/// Reject a length prefix that cannot describe a TWS frame, before it is used
/// to size an allocation or drive a `read_exact`.
///
/// Returns a hard [`Error::InvalidFrame`] rather than skipping the frame,
/// because either direction desynchronizes the stream permanently instead of
/// corrupting one message — see that variant's docs for why.
pub(crate) fn validate_frame_length(length: usize) -> Result<usize, Error> {
    if length > MAX_FRAME_LENGTH {
        return Err(Error::InvalidFrame(format!(
            "frame length {length} exceeds maximum {MAX_FRAME_LENGTH}; the stream is desynchronized"
        )));
    }
    if length < MIN_FRAME_LENGTH {
        return Err(Error::InvalidFrame(format!(
            "frame length {length} is shorter than the {MIN_FRAME_LENGTH}-byte message id; the stream is desynchronized"
        )));
    }
    Ok(length)
}

/// A subscription's claim on its registration: the registration is live while
/// any holder is. Async clones share one lease, so it covers them all.
///
/// A dropping subscription releases its lease *before* sending its cleanup
/// signal, so the cleanup that signal triggers sees the registration dead.
#[derive(Clone, Debug, Default)]
pub(crate) struct Lease(Arc<()>);

impl Lease {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// The registration's side of this lease.
    pub(crate) fn downgrade(&self) -> LeaseRef {
        LeaseRef(Arc::downgrade(&self.0))
    }
}

/// Held beside a registration: tells whether its subscription is still live,
/// and identifies which subscription it belongs to, so a late cleanup signal
/// never removes a newer registration under the same key.
#[derive(Clone, Debug)]
pub(crate) struct LeaseRef(Weak<()>);

impl LeaseRef {
    /// Whether any holder of the lease remains.
    pub(crate) fn is_live(&self) -> bool {
        self.0.strong_count() > 0
    }

    /// Whether `other` refers to the same lease.
    pub(crate) fn is(&self, other: &LeaseRef) -> bool {
        Weak::ptr_eq(&self.0, &other.0)
    }
}

/// Fibonacci backoff for reconnection attempts
pub(crate) struct FibonacciBackoff {
    previous: u64,
    current: u64,
    max: u64,
}

impl FibonacciBackoff {
    pub(crate) fn new(max: u64) -> Self {
        FibonacciBackoff {
            previous: 0,
            // Clamped so `current <= max` holds from construction on; keeps
            // `max: 0` meaning "no delay" rather than a fixed 1s.
            current: 1.min(max),
            max,
        }
    }

    pub(crate) fn next_delay(&mut self) -> Duration {
        // Note: `max` must clamp `previous` and `current` (not just the return value)
        // because u64 overflows at fib(94). The saturating_add covers `max` values
        // large enough that the sum overflows before the clamp can engage.
        if self.current < self.max {
            let next = self.previous.saturating_add(self.current).min(self.max);
            self.previous = self.current;
            self.current = next;
        }
        Duration::from_secs(self.current)
    }
}

/// How many live executions can await their commission report. Past it the
/// oldest is dropped, and its report reaches no live stream. Bounds the ids
/// whose report never comes, which otherwise stay until a reset.
pub(crate) const LIVE_EXECUTIONS_CAPACITY: usize = 10_000;

/// This client's live executions still awaiting their commission report.
///
/// A commission report carries an execution id and no request or client id,
/// and TWS sends one for the live fill plus one inside each `executions`
/// reply that lists the fill (`docs/wire-facts/orders.md`). Live streams get
/// the first report, and one report with a different fee if the first was
/// `-1.0`. Further copies reach only the requests that are awaiting them.
#[derive(Debug, Default)]
pub(crate) struct LiveExecutions {
    state: Mutex<LiveExecutionsState>,
}

#[derive(Debug, Default)]
struct LiveExecutionsState {
    /// Whether the live streams have received a `-1.0` report for each id.
    ids: HashMap<String, bool>,
    /// `ids` in arrival order, oldest first, for eviction. May hold ids
    /// already removed; eviction skips them.
    order: VecDeque<String>,
}

impl LiveExecutions {
    /// Record a live execution of this client's.
    pub(crate) fn insert(&self, execution_id: &str) {
        let mut state = lock(&self.state);
        let Entry::Vacant(entry) = state.ids.entry(execution_id.to_owned()) else {
            return;
        };
        entry.insert(false);
        state.order.push_back(execution_id.to_owned());
        while state.ids.len() > LIVE_EXECUTIONS_CAPACITY {
            let Some(oldest) = state.order.pop_front() else { break };
            state.ids.remove(&oldest);
        }
        // Taken ids linger in `order`; drop them once they dominate.
        if state.order.len() > 2 * LIVE_EXECUTIONS_CAPACITY {
            let LiveExecutionsState { ids, order } = &mut *state;
            order.retain(|id| ids.contains_key(id));
        }
    }

    /// Decodes the execution id and decides whether the live streams get this copy.
    pub(crate) fn commission_route(&self, message: &ResponseMessage) -> Option<(String, bool)> {
        let report: crate::proto::CommissionAndFeesReport = message.proto().ok()?;
        let execution_id = report.exec_id?;
        let pending = report.commission_and_fees.is_some_and(|fee| fee.to_bits() == (-1.0_f64).to_bits());
        let live = self.routes_report(&execution_id, pending);
        Some((execution_id, live))
    }

    fn routes_report(&self, execution_id: &str, pending: bool) -> bool {
        let mut state = lock(&self.state);
        if pending {
            // A genuine rebate can also equal -1.0. Deliver the first copy,
            // and leave a route for a confirmed fee if one follows.
            state.ids.get_mut(execution_id).is_some_and(|sent| !std::mem::replace(sent, true))
        } else {
            state.ids.remove(execution_id).is_some()
        }
    }

    /// Forget every execution: a reset ends the session.
    pub(crate) fn clear(&self) {
        *lock(&self.state) = LiveExecutionsState::default();
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        lock(&self.state).ids.len()
    }
}

#[cfg(test)]
#[path = "common_tests.rs"]
mod tests;
