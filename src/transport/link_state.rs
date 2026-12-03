//! TWS's link to IB and the data farms, as the global notices and the
//! transport report them: an explicit state machine. Its transitions, each
//! with its evidence, are the table in `link_state_tests.rs`, mirrored in
//! `docs/state-machines.md`.
//!
//! [`LinkMachine::step`] is pure apart from a warning on a gap: it takes the
//! time, and holds no timers. A link of unknown state is reported with the
//! moment the session began; how long to distrust it is the caller's policy.

use std::fmt;
use std::sync::Mutex;
use std::time::Instant;

use super::common::lock;
use crate::common::state_machine::warn_spec_gap;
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
        /// When the session began: the client opened its socket to TWS, on the
        /// connect (its last attempt, with `ClientBuilder::connect_retry_for`)
        /// or a reconnect, before the handshake. Between a transport
        /// loss and the next socket, when the transport dropped; `farms` is
        /// then empty and `session` already counts the lost one.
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
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct LinkState {
    /// TWS's link to IB.
    pub tws: TwsLink,
    /// The last status each data farm reported in this transport session, in
    /// the order the farms first reported. The farm list in a 1102 is not read:
    /// it disagreed with the farm OKs TWS sent.
    pub farms: Vec<DataFarm>,
    /// 1101 and 1102 notices seen since the client connected: each begins a
    /// new epoch of TWS's link.
    pub epoch: u64,
    /// 1101 notices seen since the client connected. IBKR documents a 1101 as
    /// the market data requests opened before it no longer being served; no
    /// live run has seen one yet.
    pub data_losses: u64,
    /// Transport sessions ended since the client connected: each ends every
    /// request of its session.
    pub session: u64,
}

/// The machine behind [`LinkState`].
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LinkMachine {
    pub(crate) state: LinkState,
}

/// What [`LinkMachine::step`] consumes.
#[derive(Clone, Copy, Debug)]
pub(crate) enum LinkEvent<'a> {
    /// A global notice. Notices other than 1100, 1101, 1102, 2110 and the farm
    /// codes change nothing.
    Notice(&'a Notice),
    /// The transport opened a socket to TWS, before the handshake: a session begins.
    TransportUp,
    /// The transport dropped: the session's requests are gone.
    TransportLost,
}

impl fmt::Display for LinkEvent<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Notice(notice) => write!(f, "notice {} {:?}", notice.code, notice.message),
            Self::TransportUp => f.write_str("TransportUp"),
            Self::TransportLost => f.write_str("TransportLost"),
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
        }
    }

    /// Apply `event`, observed at `now`.
    ///
    /// A 1101 or 1102 while the link is up is a gap: it logs a spec-gap
    /// warning, and still counts, since whatever the missed 1100, it says the
    /// link was restored, and a 1101 that the data is lost. A 2110 while the
    /// link is up is a gap too, and still reports the link lost.
    pub(crate) fn step(&mut self, event: LinkEvent, now: Instant) {
        match event {
            LinkEvent::Notice(notice) => self.notice(notice, now),
            LinkEvent::TransportUp => self.begin(now),
            LinkEvent::TransportLost => {
                self.begin(now);
                self.state.session += 1;
            }
        }
    }

    /// A new session's view: nothing reported yet.
    fn begin(&mut self, now: Instant) {
        self.state.tws = TwsLink::Unknown { since: now };
        self.state.farms.clear();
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
                    warn_spec_gap("link state", &"Up", &LinkEvent::Notice(notice));
                    self.state.tws = TwsLink::Lost { since: now };
                }
            },
            code @ (CONNECTIVITY_RESTORED_DATA_LOST_CODE | CONNECTIVITY_RESTORED_DATA_MAINTAINED_CODE) => {
                // The farm list in a 1102 is not read: it disagrees with the OKs sent.
                if self.state.tws == TwsLink::Up {
                    warn_spec_gap("link state", &"Up", &LinkEvent::Notice(notice));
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

    pub(crate) fn transport_lost(&self) {
        self.step(LinkEvent::TransportLost);
    }

    pub(crate) fn state(&self) -> LinkState {
        lock(&self.machine).state.clone()
    }

    fn step(&self, event: LinkEvent) {
        lock(&self.machine).step(event, Instant::now());
    }
}

#[cfg(test)]
#[path = "link_state_tests.rs"]
mod tests;
