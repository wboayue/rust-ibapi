//! Waits on the [`LinkMachine`]: for the historical-data farms in
//! `Client::resubscribing` after a 10182 ended a keep-up-to-date bar request.
//!
//! Each bus's notice broadcaster owns one and feeds it every notice before
//! fanning it out, so the state is current before any caller sees the notice
//! and an OK that arrives before a caller starts waiting is not missed. The
//! bus resets it when the transport drops, before the reconnect's handshake
//! notices arrive. Every change to the state wakes the waiters.

use super::link_state::LinkMachine;
use crate::messages::{ConnectivityStatus, DataFarmKind};

/// What the farms looked like when a wait began; see `LinkMachine::mark`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FarmMark {
    restorations: u64,
    sessions: u64,
    /// Breaks seen, and whether a historical-data farm was down (broken or
    /// inactive) at the mark.
    breaks: u64,
    down: bool,
}

impl FarmMark {
    /// Whether a historical-data farm was broken or inactive when the mark was taken.
    pub(crate) fn farm_down(&self) -> bool {
        self.down
    }
}

#[cfg(test)]
impl FarmMark {
    /// A mark that differs from any other `sessions` value's, with a
    /// historical-data farm down at it when `down` is set.
    pub(crate) fn at_session(sessions: u64, down: bool) -> Self {
        Self {
            restorations: 0,
            sessions,
            breaks: 0,
            down,
        }
    }
}

/// Why a wait for the historical-data farms ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FarmRecovery {
    /// TWS confirmed the farms back: every historical-data farm reported
    /// broken has reported OK since, or a 1101 or 1102 arrived after the mark.
    Recovered,
    /// No historical-data farm reports broken, but one that did went inactive
    /// (2107) instead of reporting OK, so nothing says it serves again.
    Unconfirmed,
    /// The transport dropped or the bus shut down after the mark: the
    /// caller's request is gone with the old session.
    SessionEnded,
    /// The wait's deadline passed first.
    TimedOut,
}

impl LinkMachine {
    fn mark(&self) -> FarmMark {
        FarmMark {
            restorations: self.state.epoch,
            sessions: self.state.session,
            breaks: self.hmds_breaks,
            down: self.hmds_broken() || !self.unconfirmed.is_empty(),
        }
    }

    /// Whether a historical-data farm's last notice reported it broken.
    fn hmds_broken(&self) -> bool {
        self.state
            .farms
            .iter()
            .any(|farm| farm.kind == DataFarmKind::HistoricalData && farm.status == ConnectivityStatus::Broken)
    }

    /// Whether a historical-data farm was down at `mark` or broke after it.
    fn farm_broke(&self, mark: FarmMark) -> bool {
        mark.down || self.hmds_breaks != mark.breaks
    }

    /// Whether TWS has confirmed the historical-data farms back in `mark`'s
    /// session: a farm was down at `mark` or broke since, and every one
    /// reported broken has reported OK since; or a 1101 or 1102 arrived after
    /// `mark`. Never once the session ended: a transport loss forgets the
    /// farms without any reporting OK, and the request is gone with it.
    fn confirmed(&self, mark: FarmMark) -> bool {
        if self.session_ended(mark) {
            return false;
        }
        (self.farm_broke(mark) && !self.hmds_broken() && self.unconfirmed.is_empty()) || self.state.epoch != mark.restorations
    }

    /// Whether the transport dropped or the client closed after `mark`.
    fn session_ended(&self, mark: FarmMark) -> bool {
        self.closed || self.state.session != mark.sessions
    }

    /// How a wait begun at `mark` ends now, or `None` to keep waiting. With
    /// no historical-data farm down at `mark` and none broken since, there is
    /// nothing to wait for, and only the caller's deadline ends the wait.
    fn recovery(&self, mark: FarmMark) -> Option<FarmRecovery> {
        if self.session_ended(mark) {
            Some(FarmRecovery::SessionEnded)
        } else if self.confirmed(mark) {
            Some(FarmRecovery::Recovered)
        } else if self.farm_broke(mark) && !self.hmds_broken() {
            Some(FarmRecovery::Unconfirmed)
        } else {
            None
        }
    }
}

#[cfg(feature = "sync")]
pub(crate) mod sync_impl {
    use std::sync::{Arc, Condvar, Mutex, PoisonError, Weak};
    use std::time::Instant;

    use crossbeam::channel::{self, Receiver, Sender};

    use super::{FarmMark, FarmRecovery, LinkMachine};
    use crate::messages::Notice;
    use crate::transport::common::lock;
    use crate::transport::link_state::LinkEvent;
    use crate::transport::link_state::LinkState;

    /// Blocking farm watch: waiters park on a `Condvar` woken by every change.
    /// A reader blocked on a subscription can't park there too, so it selects
    /// on a [`FarmSignal`] instead, which every change wakes as well.
    #[derive(Debug)]
    pub(crate) struct FarmWatch {
        state: Mutex<LinkMachine>,
        changed: Condvar,
        /// One per live [`FarmSignal`]; a dropped signal's entry no longer upgrades.
        signals: Mutex<Vec<Weak<Sender<()>>>>,
    }

    /// Receives `()` after each change, coalesced while unread. A wake-up
    /// only: [`FarmWatch::confirmed`] says what changed.
    #[derive(Debug)]
    pub(crate) struct FarmSignal {
        receiver: Receiver<()>,
        _sender: Arc<Sender<()>>,
    }

    impl FarmSignal {
        pub(crate) fn receiver(&self) -> &Receiver<()> {
            &self.receiver
        }
    }

    impl Default for FarmWatch {
        fn default() -> Self {
            Self {
                state: Mutex::new(LinkMachine::new(Instant::now())),
                changed: Condvar::default(),
                signals: Mutex::default(),
            }
        }
    }

    impl FarmWatch {
        pub(crate) fn observe(&self, notice: &Notice) {
            self.step(LinkEvent::Notice(notice));
        }

        fn step(&self, event: LinkEvent) {
            if lock(&self.state).step(event, Instant::now()).is_none() {
                return;
            }
            self.changed.notify_all();
            lock(&self.signals).retain(|signal| {
                signal
                    .upgrade()
                    .map(|sender| {
                        // Full means a wake-up is already pending.
                        let _ = sender.try_send(());
                    })
                    .is_some()
            });
        }

        pub(crate) fn signal(&self) -> FarmSignal {
            let (sender, receiver) = channel::bounded(1);
            let sender = Arc::new(sender);
            let mut signals = lock(&self.signals);
            signals.retain(|signal| signal.strong_count() > 0);
            signals.push(Arc::downgrade(&sender));
            FarmSignal { receiver, _sender: sender }
        }

        /// Whether TWS has confirmed the historical-data farms back since `mark`.
        pub(crate) fn confirmed(&self, mark: FarmMark) -> bool {
            lock(&self.state).confirmed(mark)
        }

        /// A socket to TWS is open, before the handshake: a session begins.
        pub(crate) fn transport_up(&self) {
            self.step(LinkEvent::TransportUp);
        }

        pub(crate) fn reset(&self) {
            self.step(LinkEvent::TransportLost);
        }

        pub(crate) fn close(&self) {
            self.step(LinkEvent::Closed);
        }

        pub(crate) fn mark(&self) -> FarmMark {
            lock(&self.state).mark()
        }

        pub(crate) fn link_state(&self) -> LinkState {
            lock(&self.state).state.clone()
        }

        /// Block until the historical-data farms recover after `mark`, the
        /// session ends, or `deadline` passes.
        pub(crate) fn wait(&self, mark: FarmMark, deadline: Instant) -> FarmRecovery {
            let mut state = lock(&self.state);
            loop {
                if let Some(recovery) = state.recovery(mark) {
                    return recovery;
                }
                let Some(remaining) = deadline.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()) else {
                    return FarmRecovery::TimedOut;
                };
                state = self.changed.wait_timeout(state, remaining).unwrap_or_else(PoisonError::into_inner).0;
            }
        }
    }
}

#[cfg(feature = "async")]
pub(crate) mod async_impl {
    use tokio::sync::watch;
    use tokio::time::Instant;

    use super::{FarmMark, FarmRecovery, LinkMachine};
    use crate::messages::Notice;
    use crate::transport::link_state::LinkEvent;
    use crate::transport::link_state::LinkState;

    /// Async farm watch: a `watch` channel, so a waiter dropped mid-wait
    /// leaves nothing behind and the dispatcher needs no runtime to update it.
    #[derive(Debug)]
    pub(crate) struct FarmWatch {
        sender: watch::Sender<LinkMachine>,
    }

    impl Default for FarmWatch {
        fn default() -> Self {
            Self {
                sender: watch::channel(LinkMachine::new(std::time::Instant::now())).0,
            }
        }
    }

    impl FarmWatch {
        pub(crate) fn observe(&self, notice: &Notice) {
            self.step(LinkEvent::Notice(notice));
        }

        fn step(&self, event: LinkEvent) {
            self.sender
                .send_if_modified(|state| state.step(event, std::time::Instant::now()).is_some());
        }

        /// A socket to TWS is open, before the handshake: a session begins.
        pub(crate) fn transport_up(&self) {
            self.step(LinkEvent::TransportUp);
        }

        pub(crate) fn reset(&self) {
            self.step(LinkEvent::TransportLost);
        }

        pub(crate) fn close(&self) {
            self.step(LinkEvent::Closed);
        }

        pub(crate) fn mark(&self) -> FarmMark {
            self.sender.borrow().mark()
        }

        pub(crate) fn link_state(&self) -> LinkState {
            self.sender.borrow().state.clone()
        }

        /// Resolve once TWS has confirmed the historical-data farms back
        /// since `mark`; pending forever if it never does.
        pub(crate) async fn confirmed(&self, mark: FarmMark) {
            let mut receiver = self.sender.subscribe();
            // The sender lives as long as `self`, so `wait_for` cannot fail.
            if receiver.wait_for(|state| state.confirmed(mark)).await.is_err() {
                std::future::pending().await
            }
        }

        /// Resolve once the historical-data farms recover after `mark`, the
        /// session ends, or `deadline` passes.
        pub(crate) async fn wait(&self, mark: FarmMark, deadline: Instant) -> FarmRecovery {
            let mut receiver = self.sender.subscribe();
            loop {
                if let Some(recovery) = receiver.borrow_and_update().recovery(mark) {
                    return recovery;
                }
                // The sender lives as long as `self`, so `changed` cannot fail.
                if tokio::time::timeout_at(deadline, receiver.changed()).await.is_err() {
                    return FarmRecovery::TimedOut;
                }
            }
        }

        /// Waiters currently parked in [`wait`](Self::wait).
        #[cfg(test)]
        pub(crate) fn waiters(&self) -> usize {
            self.sender.receiver_count()
        }
    }
}

#[cfg(test)]
#[path = "farm_watch_tests.rs"]
mod tests;
