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
//! The probed recoveries are the 1102 and the farm's OK. A 1101 and a broken
//! farm going inactive (2107) are treated the same, unprobed. The request's own
//! farm can't be known, so the wrapper waits for every HMDS farm reported
//! broken, a deliberate over-wait the 1102 ends.

use std::collections::BTreeSet;

use crate::messages::{
    ConnectivityStatus, DataFarmKind, CONNECTIVITY_LOST_CODE, CONNECTIVITY_RESTORED_DATA_LOST_CODE, CONNECTIVITY_RESTORED_DATA_MAINTAINED_CODE,
};
use crate::notices::NoticeEvent;
use crate::subscriptions::Gap;

/// The notices seen since a request was opened, reduced to whether TWS has
/// reported a recovery since its last HMDS break.
#[derive(Debug, Default)]
pub(crate) struct FarmRecovery {
    /// HMDS farms reported broken and not back since. Keyed by name; `None`
    /// for a notice that names none.
    broken: BTreeSet<Option<String>>,
    /// TWS reported a recovery after the last HMDS break or 1100.
    recovered: bool,
    /// The connection was re-established: the request died with the session.
    reconnected: bool,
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
    pub(crate) fn observe(&mut self, event: &NoticeEvent) {
        match event {
            NoticeEvent::Notice(notice) => match notice.code {
                CONNECTIVITY_RESTORED_DATA_LOST_CODE | CONNECTIVITY_RESTORED_DATA_MAINTAINED_CODE => {
                    self.broken.clear();
                    self.recovered = true;
                }
                CONNECTIVITY_LOST_CODE => self.recovered = false,
                _ => match notice.data_farm() {
                    Some(farm) if farm.kind == DataFarmKind::HistoricalData => match farm.status {
                        ConnectivityStatus::Broken => {
                            self.broken.insert(farm.name);
                            self.recovered = false;
                        }
                        // Inactive is available on demand, so as good as OK here (unprobed).
                        ConnectivityStatus::Ok | ConnectivityStatus::Inactive => {
                            self.broken.remove(&farm.name);
                            if self.broken.is_empty() {
                                self.recovered = true;
                            }
                        }
                        ConnectivityStatus::Connecting => {}
                    },
                    _ => {}
                },
            },
            NoticeEvent::Gap(Gap::Reconnected) => self.reconnected = true,
            // Notices were dropped; one may have been the recovery. Reopening
            // early only gets the request held until TWS recovers.
            NoticeEvent::Gap(Gap::Lagged { .. }) => self.recovered = true,
            // A notice stream never yields `LiveUpdatesLost`.
            NoticeEvent::Gap(Gap::LiveUpdatesLost) | NoticeEvent::DroppedFrame(_) => {}
        }
    }

    pub(crate) fn recovery(&self) -> Recovery {
        if self.reconnected {
            Recovery::Reopen { gap: Gap::Reconnected }
        } else if self.recovered {
            Recovery::Reopen { gap: Gap::LiveUpdatesLost }
        } else {
            Recovery::Waiting
        }
    }
}

#[cfg(test)]
#[path = "farm_recovery_tests.rs"]
mod tests;
