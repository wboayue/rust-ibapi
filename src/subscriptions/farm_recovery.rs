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

use crate::messages::{ConnectivityStatus, DataFarmKind};
use crate::notices::LinkState;
use crate::subscriptions::Gap;

/// The link state a request was opened in: what tells a recovery after it
/// from one before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FarmRecovery {
    session: u64,
    epoch: u64,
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
        }
    }

    /// Whether `link`, read after TWS ended the request with 10182, says a new
    /// request would be answered.
    pub(crate) fn recovery(&self, link: &LinkState) -> Recovery {
        if link.session != self.session {
            // The request died with the old session.
            Recovery::Reopen { gap: Gap::Reconnected }
        } else if link.epoch != self.epoch || !hmds_broken(link) {
            Recovery::Reopen { gap: Gap::LiveUpdatesLost }
        } else {
            Recovery::Waiting
        }
    }
}

/// Some HMDS farm's last status this session is `Broken`. Inactive is
/// available on demand, so as good as OK here (unprobed).
fn hmds_broken(link: &LinkState) -> bool {
    link.farms
        .iter()
        .any(|farm| farm.kind == DataFarmKind::HistoricalData && farm.status == ConnectivityStatus::Broken)
}

#[cfg(test)]
#[path = "farm_recovery_tests.rs"]
mod tests;
