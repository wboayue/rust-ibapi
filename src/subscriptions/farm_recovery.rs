//! When `Client::resubscribing` may reopen a request TWS ended with
//! [`LIVE_UPDATES_DISCONNECTED_CODE`](crate::notices::LIVE_UPDATES_DISCONNECTED_CODE) (10182).
//!
//! TWS sends 10182 when the request's HMDS farm breaks, and never serves the
//! request again. A new request is answered once TWS confirms recovery: the
//! 1102, or the farm's own OK when the 1102 lists it as not connected. One sent
//! earlier is held, not refused, until then
//! (`docs/wire-facts/market-data.md#keep-up-to-date-bars-after-an-internet-cut`).
//! So the wrapper waits for a recovery TWS reports, with no timer: reopening
//! early gains nothing, and a request TWS never confirms recovery for would not
//! be answered either.
//!
//! The decision reads the client's [`LinkState`], not the notices: the client
//! applies each notice to it before the notice stream delivers it, so the
//! wrapper uses the stream only to know when to look again. The probed
//! recoveries are the 1102 and the farm's OK. A 1101 and a broken farm going
//! inactive (2107) are treated the same, unprobed. The request's own farm can't
//! be known, so the wrapper waits for every HMDS farm reported broken, a
//! deliberate over-wait the 1102 ends.
//!
//! The 10182 itself says a farm broke: it arrives just after the farm's 2105
//! (same wire fact), so when the wrapper reads it the state shows the farm
//! broken, unless the farm is back already.
//!
//! Two simplifications err toward reopening early, which costs only a request
//! TWS holds: an HMDS farm already broken when the request was opened is not
//! waited for (a farm that never sends its own OK stays `Broken` in the state
//! for the rest of the session), and a 1101 or 1102 counts from the open, not
//! from the 10182.

use crate::messages::{ConnectivityStatus, DataFarm, DataFarmKind};
use crate::notices::LinkState;
use crate::subscriptions::Gap;

/// The link state a request was opened in: what tells a recovery after it
/// from one before it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FarmRecovery {
    session: u64,
    epoch: u64,
    /// HMDS farms already broken at the open: not waited for.
    broken_at_open: Vec<Option<String>>,
}

/// What a waiting wrapper does next.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Recovery {
    /// Nothing TWS reported yet says a new request would be answered.
    Waiting,
    /// Open the request again, yielding `gap` before its first item:
    /// [`Gap::Reconnected`] when a reconnect killed it, else [`Gap::LiveUpdatesLost`].
    Reopen { gap: Gap },
}

impl FarmRecovery {
    /// Record `link`, read before the request is sent.
    pub(crate) fn opened(link: &LinkState) -> Self {
        Self {
            session: link.session,
            epoch: link.epoch,
            broken_at_open: broken_hmds(link).map(|farm| farm.name.clone()).collect(),
        }
    }

    /// Whether `link`, read after TWS ended the request with 10182, says a new
    /// request would be answered.
    pub(crate) fn recovery(&self, link: &LinkState) -> Recovery {
        if link.session != self.session {
            // The request died with the old session.
            Recovery::Reopen { gap: Gap::Reconnected }
        } else if link.epoch != self.epoch || !self.waits_for_a_farm(link) {
            // With no farm to wait for, the 10182's farm is back: it is
            // `Broken` in `link` from its 2105, which TWS sends just before.
            Recovery::Reopen { gap: Gap::LiveUpdatesLost }
        } else {
            Recovery::Waiting
        }
    }

    /// Some HMDS farm that broke after the open is still `Broken`.
    fn waits_for_a_farm(&self, link: &LinkState) -> bool {
        broken_hmds(link).any(|farm| !self.broken_at_open.contains(&farm.name))
    }
}

/// The HMDS farms whose last status this session is `Broken`. Inactive is
/// available on demand, so as good as OK here (unprobed).
fn broken_hmds(link: &LinkState) -> impl Iterator<Item = &DataFarm> {
    link.farms
        .iter()
        .filter(|farm| farm.kind == DataFarmKind::HistoricalData && farm.status == ConnectivityStatus::Broken)
}

#[cfg(test)]
#[path = "farm_recovery_tests.rs"]
mod tests;
