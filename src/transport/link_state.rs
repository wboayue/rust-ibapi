//! TWS's link to IB and the data farms, as the global notices and the
//! transport report them: an explicit state machine. Its transitions, each
//! with its evidence, are the table in `link_state_tests.rs`, mirrored in
//! `docs/state-machines.md`.
//!
//! [`LinkMachine::step`] is pure apart from a warning on a gap: it takes the
//! time, and holds no timers. A link of unknown state is reported with the
//! moment the session began; how long to distrust it is the caller's policy.
//!
//! The client keeps this state because a consumer of the notice stream cannot
//! rebuild it: the connect's handshake notices (farm statuses, a 2110) arrive
//! before `connect` returns, so a stream opened afterwards never sees them;
//! `Gap::Reconnected` reaches the stream after the new session's handshake, so
//! a consumer would clear that session's notices; and the async stream can lag
//! and drop notices, while the machine is fed before the fan-out.

use std::fmt;
use std::sync::Mutex;
use std::time::Instant;

use super::common::lock;
use crate::messages::{
    DataFarm, Notice, CONNECTIVITY_LOST_CODE, CONNECTIVITY_RESTORED_DATA_LOST_CODE, CONNECTIVITY_RESTORED_DATA_MAINTAINED_CODE,
    SERVER_CONNECTIVITY_BROKEN_CODE,
};

/// TWS's link to IB's servers, as its notices report it; a field of [`LinkState`].
///
/// TWS reports a lost link with 1100 and its return with 1101 (data lost) or 1102
/// (data maintained), and sends nothing while the link is up
/// (`docs/wire-facts/protocol.md#internet-cut-restore-notices-and-which-streams-resume`).
/// A session that connects during an outage gets 2110 in its handshake instead of 1100
/// (`docs/wire-facts/protocol.md#a-session-that-connects-during-an-internet-outage`).
///
/// `#[non_exhaustive]`: TWS may report a state no recording has shown yet (a
/// Gateway-only state, say), which becomes a variant without a breaking change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TwsLink {
    /// A 1101 or 1102 reported the link restored, and no 1100 came since.
    Up,
    /// A 1100, or a 2110, reported the link lost, and no 1101 or 1102 came since.
    Lost {
        /// When the first 1100 or 2110 of this loss arrived. TWS can send a
        /// second 1100 as the network returns; it keeps this time.
        since: Instant,
    },
    /// No notice has reported the link since the transport session began,
    /// or the transport is down. A healthy session stays here, since TWS sends
    /// nothing while its link is up. How long to distrust it is the caller's
    /// choice. A session that connects during an outage leaves it on the 2110
    /// in its handshake.
    Unknown {
        /// When the client last opened a socket to TWS, before the handshake:
        /// on the connect (each attempt, with `ClientBuilder::connect_retry_for`)
        /// or the latest reconnect attempt, so a connect or reconnect that
        /// takes several attempts moves it each time. Between a transport loss
        /// and the next socket, when the transport dropped; `farms` is then
        /// empty and `session` already counts the lost one.
        since: Instant,
    },
}

/// TWS's link to IB and the data farms, from the global notices and the
/// transport; returned by `Client::link_state`.
///
/// The client applies each global notice before the notice stream delivers it,
/// so on a notice from the stream the state already includes it, and may
/// include notices that follow it.
///
/// To keep a conclusion only while it holds (an order TWS did not list, a
/// contract it refused while unreachable), record `(session, epoch)` with it
/// and drop it when either changes. `epoch` alone is not enough: when the
/// socket drops during an outage and the outage ends before the new session
/// sees a 1101 or 1102, `epoch` never moves, but `session` does.
///
/// Each transition is a row of a table whose evidence is a live observation in
/// `docs/wire-facts`, or a probe listed in `docs/block-issues.md`; see
/// `docs/state-machines.md`. A notice the table does not expect is logged at
/// `warn` with the prefix `spec gap`.
///
/// A snapshot: `Client::link_state` copies it under a lock the dispatcher also
/// takes for each notice. Reading it on each notice is fine; in a per-tick
/// loop, read it once and keep the copy.
///
/// Not `#[non_exhaustive]`, so a caller can build one to test its own logic;
/// a new field waits for a major release. Use `Client::restored_outages` to
/// read the current socket's completed outages.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkState {
    /// TWS's link to IB.
    pub tws: TwsLink,
    /// The last status each data farm reported in this transport session, in
    /// the order the farms first reported. The farm list in a 1102 is not read:
    /// it disagreed with the farm OKs TWS sent. In each recorded restore,
    /// every farm that came back sent its own OK; a farm that did not keeps
    /// its last status here, `Broken` included.
    pub farms: Vec<DataFarm>,
    /// 1101 and 1102 notices seen since the client connected: each begins a
    /// new epoch of TWS's link.
    pub epoch: u64,
    /// 1101 notices seen since the client connected. IBKR documents a 1101 as
    /// the market data requests opened before it no longer being served; no
    /// live run has seen one yet.
    pub data_losses: u64,
    /// Transport sessions ended since the client connected: each ends every
    /// request of its session. The same count the transport keeps to tell a
    /// request's session from the current one.
    pub session: u64,
}

/// A snapshot of completed TWS-to-IB link outages on the current API socket.
///
/// Compare snapshots taken from the same client.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RestoredOutages {
    /// The socket generation. It changes when the transport opens a socket or
    /// reports a socket drop, including when a failed handshake is retried.
    /// [`LinkState::session`] instead counts transport resets that end requests.
    pub session: u64,
    /// Outages that ended with a restore notice on this socket. It resets to
    /// zero on a reported socket drop and on each socket open.
    pub count: u64,
}

/// The machine behind [`LinkState`].
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LinkMachine {
    pub(crate) state: LinkState,
    restored_outages: RestoredOutages,
}

/// What [`LinkMachine::step`] consumes.
#[derive(Clone, Copy, Debug)]
pub(crate) enum LinkEvent<'a> {
    /// A global notice. Notices other than 1100, 1101, 1102, 2110 and the farm
    /// codes change nothing.
    Notice(&'a Notice),
    /// The transport opened a socket to TWS, before the handshake: a session begins.
    TransportUp,
    /// The transport dropped: the session's requests are gone. `session` is
    /// the transport's count of sessions ended, this one included.
    TransportLost { session: u64 },
}

impl fmt::Display for LinkEvent<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Notice(notice) => write!(f, "notice {} {:?}", notice.code, notice.message),
            Self::TransportUp => f.write_str("TransportUp"),
            Self::TransportLost { session } => write!(f, "TransportLost (session {session})"),
        }
    }
}

impl LinkMachine {
    pub(crate) fn new(now: Instant) -> Self {
        Self {
            state: LinkState {
                tws: TwsLink::Unknown { since: now },
                farms: Vec::new(),
                epoch: 0,
                data_losses: 0,
                session: 0,
            },
            restored_outages: RestoredOutages { session: 0, count: 0 },
        }
    }

    /// Apply `event`, observed at `now`.
    ///
    /// A 1101 or 1102 while the link is up logs a spec gap and still advances
    /// `epoch` because it reports a restore. A 1101 also advances
    /// `data_losses`. A 2110 while the link is up logs a spec gap and
    /// reports the link lost.
    pub(crate) fn step(&mut self, event: LinkEvent, now: Instant) {
        match event {
            LinkEvent::Notice(notice) => self.notice(notice, now),
            LinkEvent::TransportUp => self.begin(now),
            LinkEvent::TransportLost { session } => {
                self.begin(now);
                self.state.session = session;
            }
        }
    }

    /// A new session's view: nothing reported yet.
    fn begin(&mut self, now: Instant) {
        self.state.tws = TwsLink::Unknown { since: now };
        self.state.farms.clear();
        self.restored_outages.session += 1;
        self.restored_outages.count = 0;
    }

    fn notice(&mut self, notice: &Notice, now: Instant) {
        match notice.code {
            CONNECTIVITY_LOST_CODE => match self.state.tws {
                TwsLink::Lost { .. } => {}
                TwsLink::Up | TwsLink::Unknown { .. } => self.state.tws = TwsLink::Lost { since: now },
            },
            SERVER_CONNECTIVITY_BROKEN_CODE => match self.state.tws {
                TwsLink::Lost { .. } => {}
                TwsLink::Unknown { .. } => self.state.tws = TwsLink::Lost { since: now },
                TwsLink::Up => {
                    warn_spec_gap(&self.state.tws, &LinkEvent::Notice(notice));
                    self.state.tws = TwsLink::Lost { since: now };
                }
            },
            code @ (CONNECTIVITY_RESTORED_DATA_LOST_CODE | CONNECTIVITY_RESTORED_DATA_MAINTAINED_CODE) => {
                // The farm list in a 1102 is not read: it disagrees with the OKs sent.
                match self.state.tws {
                    TwsLink::Lost { .. } => self.restored_outages.count += 1,
                    TwsLink::Up => warn_spec_gap(&self.state.tws, &LinkEvent::Notice(notice)),
                    TwsLink::Unknown { .. } => {}
                }
                self.state.epoch += 1;
                if code == CONNECTIVITY_RESTORED_DATA_LOST_CODE {
                    self.state.data_losses += 1;
                }
                self.state.tws = TwsLink::Up;
            }
            _ => {
                if let Some(farm) = notice.data_farm() {
                    self.farm(farm);
                }
            }
        }
    }

    fn farm(&mut self, farm: DataFarm) {
        let farms = &mut self.state.farms;
        match farms.iter_mut().find(|known| known.kind == farm.kind && known.name == farm.name) {
            Some(known) => known.status = farm.status,
            None => farms.push(farm),
        }
    }
}

/// The client's [`LinkMachine`]. Each bus's notice broadcaster owns one and
/// feeds it every notice before fanning it out, so the state is current before
/// any caller sees the notice; the connection and the bus feed it the
/// transport's events.
#[derive(Debug)]
pub(crate) struct LinkWatch {
    machine: Mutex<LinkMachine>,
}

impl Default for LinkWatch {
    fn default() -> Self {
        Self {
            machine: Mutex::new(LinkMachine::new(Instant::now())),
        }
    }
}

impl LinkWatch {
    pub(crate) fn observe(&self, notice: &Notice) {
        self.step(LinkEvent::Notice(notice));
    }

    /// A socket to TWS is open, before the handshake: a session begins.
    pub(crate) fn transport_up(&self) {
        self.step(LinkEvent::TransportUp);
    }

    /// The transport dropped; `session` is its count of sessions ended, this
    /// one included.
    pub(crate) fn transport_lost(&self, session: u64) {
        self.step(LinkEvent::TransportLost { session });
    }

    pub(crate) fn state(&self) -> LinkState {
        lock(&self.machine).state.clone()
    }

    pub(crate) fn restored_outages(&self) -> RestoredOutages {
        lock(&self.machine).restored_outages
    }

    /// TWS's link to IB alone, without cloning the farms.
    pub(crate) fn tws(&self) -> TwsLink {
        lock(&self.machine).state.tws
    }

    fn step(&self, event: LinkEvent) {
        lock(&self.machine).step(event, Instant::now());
    }
}

/// Log an event the transition table does not expect in `state`, as a
/// proposed table row:
/// `spec gap: link state: state <state>, event <event>`.
fn warn_spec_gap(state: &TwsLink, event: &LinkEvent) {
    let message = format!("spec gap: link state: state {state:?}, event {event}");
    #[cfg(test)]
    GAPS.with(|gaps| gaps.borrow_mut().push(message.clone()));
    log::warn!("{message}");
}

#[cfg(test)]
thread_local! {
    /// The gaps this thread logged, for the table's test.
    static GAPS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The gaps this thread logged since the last call.
#[cfg(test)]
fn take_gaps() -> Vec<String> {
    GAPS.with(|gaps| std::mem::take(&mut *gaps.borrow_mut()))
}

#[cfg(test)]
#[path = "link_state_tests.rs"]
mod tests;
