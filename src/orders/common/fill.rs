//! Shared state of one `wait_for_fill` (#951), for the sync and async clients.

use crate::messages::ORDER_CREATION_PENDING_CODE;
use crate::orders::{OrderOutcome, OrderStatus, OrderStatusKind};
use crate::{Error, Notice};

/// The last status seen, and whether a status ends the wait.
#[derive(Debug, Default)]
pub(crate) struct FillTracker {
    last: Option<OrderStatus>,
}

impl FillTracker {
    /// Take one status; `Some` ends the wait ([`OrderStatus::outcome`]).
    pub(crate) fn observe(&mut self, status: OrderStatus) -> Option<OrderOutcome> {
        let outcome = status.outcome();
        if outcome.is_none() {
            self.last = Some(status);
        }
        outcome
    }

    /// Take the status built from a completed-order record
    /// ([`CompletedOrder::status`](crate::orders::CompletedOrder::status)).
    /// Its status is final, so the status alone decides: unlike a live status,
    /// nothing remaining after a fill doesn't mean filled here, since a
    /// `totalQuantity` TWS left out decodes as `0`.
    pub(crate) fn observe_completed(&mut self, status: OrderStatus) -> Option<OrderOutcome> {
        if status.status == OrderStatusKind::Filled {
            Some(OrderOutcome::Filled(status))
        } else if status.status.is_terminal() {
            Some(OrderOutcome::Ended(status))
        } else {
            self.last = Some(status);
            None
        }
    }

    /// The outcome for an error on the status stream: an order rejection
    /// ([`Error::Notice`]) ends the wait; anything else fails it.
    pub(crate) fn error(error: Error) -> Result<OrderOutcome, Error> {
        match error {
            Error::Notice(notice) => Ok(OrderOutcome::Rejected(notice)),
            error => Err(error),
        }
    }

    /// The outcome for a notice on the status stream: a 1104 naming the
    /// order ends the wait with [`OrderOutcome::PendingCreation`]; any other
    /// notice leaves it running.
    pub(crate) fn notice(notice: Notice) -> Option<OrderOutcome> {
        (notice.code == ORDER_CREATION_PENDING_CODE).then_some(OrderOutcome::PendingCreation(notice))
    }

    /// The outcome when the time runs out.
    pub(crate) fn timed_out(&mut self) -> OrderOutcome {
        OrderOutcome::TimedOut(self.last.take())
    }
}

#[cfg(test)]
#[path = "fill_tests.rs"]
mod tests;
