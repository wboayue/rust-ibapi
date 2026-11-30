//! Finding one order among this client's open orders and the completed
//! orders, for `find_order`, `find_order_by_perm_id` and `wait_for_fill`.

use std::time::{Duration, Instant};

use crate::builder::ValidationError;
use crate::client::ids::OrderId;
use crate::orders::{Order, OrderData, OrderLookup, OrderStatusKind, Orders};
use crate::Error;

/// How often a lookup reads completed orders again while neither reply lists
/// the order, for the first [`LOOKUP_RECHECK_WINDOW`] of the lookup. A
/// finished order leaves open orders before it reaches completed orders:
/// live, a rejected order was in neither for 19-204 ms after its `Inactive`
/// status. At this interval the record is read about 100 ms after it appears
/// at most, and a lookup sends at most ten requests a second, well under
/// TWS's limit of 50 messages a second.
pub(crate) const LOOKUP_RECHECK_INTERVAL: Duration = Duration::from_millis(100);

/// How long a lookup re-reads completed orders at [`LOOKUP_RECHECK_INTERVAL`],
/// five times the longest gap seen live. An order still listed nowhere after
/// it is most likely unknown, and each completed-orders reply carries every
/// client's records (230 on the paper account probed), so a long lookup slows
/// to [`LOOKUP_RECHECK_INTERVAL_SLOW`].
pub(crate) const LOOKUP_RECHECK_WINDOW: Duration = Duration::from_secs(1);

/// How often a lookup reads completed orders again after
/// [`LOOKUP_RECHECK_WINDOW`].
pub(crate) const LOOKUP_RECHECK_INTERVAL_SLOW: Duration = Duration::from_secs(1);

/// Identifies an order by a client-scoped API order ID or a permanent ID.
///
/// Build one with [`OrderKey::id`] or [`OrderKey::perm_id`], which refuse IDs
/// that name no one order. A key built from the variants directly with an
/// order ID of `0` or a permanent ID of `0` or below matches nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrderKey {
    /// An API order ID and the client that placed it: IDs are unique only per client.
    Id {
        /// API client that owns the order ID.
        client_id: i32,
        /// Order ID in that client's namespace.
        order_id: OrderId,
    },
    /// TWS's permanent ID, unique across clients.
    PermId(i64),
}

impl OrderKey {
    /// Creates a key for `client_id`'s API order ID.
    ///
    /// # Errors
    ///
    /// [`Error::Validation`] if `order_id` is `0`: TWS lists completed orders
    /// with no API ID under `0`, so it names no one order; use
    /// [`perm_id`](Self::perm_id) for those. [`Error::OrderIdInRequestRange`]
    /// if `order_id` is at or above 1,500,000,000 (reserved for request IDs).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::OrderKey;
    ///
    /// assert_eq!(OrderKey::id(7, 13)?, OrderKey::Id { client_id: 7, order_id: 13.into() });
    /// assert!(OrderKey::id(7, 0).is_err());
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn id(client_id: i32, order_id: impl Into<OrderId>) -> Result<Self, Error> {
        let order_id = order_id.into().checked()?;
        if order_id.value() == 0 {
            return Err(Error::Validation(ValidationError::InvalidField {
                field: "order_id",
                value: "0".into(),
                reason: "order ID 0 names no one order; look it up by perm ID".into(),
            }));
        }
        Ok(OrderKey::Id { client_id, order_id })
    }

    /// Creates a key for a TWS permanent ID.
    ///
    /// # Errors
    ///
    /// [`Error::Validation`] if `perm_id` is `0` or below: TWS assigns positive
    /// permanent IDs, and a record without one carries `0`.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::OrderKey;
    ///
    /// assert_eq!(OrderKey::perm_id(913)?, OrderKey::PermId(913));
    /// assert!(OrderKey::perm_id(0).is_err());
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn perm_id(perm_id: i64) -> Result<Self, Error> {
        if perm_id <= 0 {
            return Err(Error::Validation(ValidationError::InvalidField {
                field: "perm_id",
                value: perm_id.to_string(),
                reason: "permanent order ID must be positive".into(),
            }));
        }
        Ok(OrderKey::PermId(perm_id))
    }

    /// [`OrderLookup::Working`] when an open-orders reply lists the order with
    /// a status that is not terminal, `ApiPending` and unrecognized statuses
    /// included: TWS still holds the order, so it is not `NotFound`. A
    /// finished order can still be listed for a few milliseconds with its
    /// final status (live: `Inactive`), which is not working.
    pub(crate) fn working(&self, rows: Vec<Orders>) -> Option<OrderLookup> {
        let (mut order, mut status, mut last) = (None, None, None);
        for row in rows {
            match row {
                Orders::OrderData(data) if self.matches(data.order.client_id, data.order.order_id, data.order.perm_id) => {
                    last = Some(data.order_state.status.clone());
                    order = Some(data);
                }
                Orders::OrderStatus(row) if self.matches(row.client_id, row.order_id, row.perm_id) => {
                    last = Some(row.status.clone());
                    status = Some(row);
                }
                _ => {}
            }
        }
        last.filter(is_working).map(|_| OrderLookup::Working { order, status })
    }

    /// [`OrderLookup::Finished`] when a completed-orders reply lists the
    /// order; the last match wins.
    pub(crate) fn finished(&self, rows: Vec<Orders>) -> Option<OrderLookup> {
        rows.into_iter().rev().find_map(|row| match row {
            Orders::OrderData(order) if self.matches(order.order.client_id, order.order.order_id, order.order.perm_id) => {
                let status = order.completed_order_status();
                Some(OrderLookup::Finished { order, status })
            }
            _ => None,
        })
    }

    /// Whether `order` is the order this key names, by client and API order
    /// ID or by permanent ID. Its account and order reference are not used.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::{Order, OrderKey};
    ///
    /// let order = Order { client_id: 7, order_id: 13, ..Order::default() };
    /// assert!(OrderKey::id(7, 13)?.matches_order(&order));
    /// assert!(!OrderKey::id(8, 13)?.matches_order(&order));
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn matches_order(self, order: &Order) -> bool {
        self.matches(order.client_id, order.order_id, order.perm_id)
    }

    /// Whether a row is this order, the one rule for open and completed rows.
    /// An id matches only a row of its client: ids repeat across clients, and
    /// an overlapping `all_open_orders` reply reaches the lookup too. Id `0`
    /// never matches, as TWS uses it for orders with no API id; nor does a
    /// perm id of `0` or below, which records without one carry.
    fn matches(&self, row_client_id: i32, row_order_id: i32, row_perm_id: i64) -> bool {
        match *self {
            OrderKey::Id { client_id, order_id } => order_id.value() != 0 && row_client_id == client_id && row_order_id == order_id.value(),
            OrderKey::PermId(id) => id > 0 && row_perm_id == id,
        }
    }
}

/// The one rule for "still working": listed by open orders with a status that
/// is not terminal, `ApiPending` and unrecognized statuses included, since TWS
/// still holds the order.
fn is_working(kind: &OrderStatusKind) -> bool {
    !kind.is_terminal()
}

/// Completeness of a collected open- or completed-order reply.
#[derive(Clone, Copy, Debug)]
pub enum OrderRows<'a> {
    /// Order details received through the reply's end marker, in receipt order.
    Complete(&'a [OrderData]),
    /// No complete reply, including after a timeout, disconnect, lag, or failed request.
    Unavailable,
}

/// Borrowed open- and completed-order replies for finding one or more orders.
#[derive(Clone, Copy, Debug)]
pub struct OrderEvidence<'a> {
    /// Rows from an open-orders reply.
    pub open: OrderRows<'a>,
    /// Rows from a completed-orders reply.
    pub completed: OrderRows<'a>,
}

/// The result of looking up an order in the available replies.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OrderEvidenceMatch<'a> {
    /// The last matching open-order row has a status that is not
    /// [terminal](OrderStatusKind::is_terminal), as for
    /// [`OrderLookup::Working`].
    Working(&'a OrderData),
    /// The last matching completed-order row has a terminal status.
    Finished(&'a OrderData),
    /// Both complete replies omit the requested order's details.
    Absent,
    /// A required reply is unavailable, or a matching row establishes neither
    /// a working nor a completed order.
    Incomplete,
    /// The API ID is associated with different positive permanent IDs in the replies.
    Ambiguous,
}

impl<'a> OrderEvidence<'a> {
    /// Looks up one order without consuming the rows or sending a request.
    ///
    /// Rows match as in `find_order`: an API ID only within its client, never
    /// ID `0`; a permanent ID across clients. Pass an `account` to also require
    /// that exact account code.
    ///
    /// A matching open row with a status that is not terminal is `Working`
    /// (`ApiPending` and unrecognized statuses included), without needing a
    /// completed reply. Otherwise a matching completed row with a terminal
    /// status is `Finished`. If the rows a key matches, across both replies,
    /// carry different positive permanent IDs, the result is `Ambiguous`: TWS
    /// reused the API ID.
    ///
    /// Pass [`OrderRows::Unavailable`] for a reply not read to its end marker.
    /// Status rows and executions are not part of this view. An order can
    /// leave open orders before it appears in completed orders, so `Absent`
    /// right after an order's last status is not proof TWS never had it.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::{OrderData, OrderEvidence, OrderEvidenceMatch, OrderKey, OrderRows};
    ///
    /// let mut data = OrderData::default();
    /// data.order.client_id = 7;
    /// data.order.order_id = 13;
    /// let open = [data];
    /// let evidence = OrderEvidence { open: OrderRows::Complete(&open), completed: OrderRows::Unavailable };
    /// assert_eq!(evidence.lookup(OrderKey::id(7, 13)?, None), OrderEvidenceMatch::Working(&open[0]));
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn lookup(self, key: OrderKey, account: Option<&str>) -> OrderEvidenceMatch<'a> {
        use OrderEvidenceMatch::{Absent, Ambiguous, Finished, Incomplete, Working};

        let OrderRows::Complete(open) = self.open else { return Incomplete };
        let mut perm = None;
        let Ok(open) = last_match(open, key, account, &mut perm) else {
            return Ambiguous;
        };
        let completed = match self.completed {
            OrderRows::Complete(rows) => {
                let Ok(completed) = last_match(rows, key, account, &mut perm) else {
                    return Ambiguous;
                };
                completed
            }
            OrderRows::Unavailable => None,
        };
        match (open, completed) {
            (Some(row), _) if is_working(&row.order_state.status) => Working(row),
            (_, Some(row)) if row.order_state.status.is_terminal() => Finished(row),
            (None, None) if matches!(self.completed, OrderRows::Complete(_)) => Absent,
            _ => Incomplete,
        }
    }
}

/// The last of `rows` matching `key` (and `account`), or `Err` once they name
/// a positive perm id other than one already in `perm`.
fn last_match<'a>(rows: &'a [OrderData], key: OrderKey, account: Option<&str>, perm: &mut Option<i64>) -> Result<Option<&'a OrderData>, ()> {
    let mut latest = None;
    for data in rows
        .iter()
        .filter(|row| key.matches_order(&row.order) && account.is_none_or(|account| row.order.account == account))
    {
        let id = data.order.perm_id;
        if id > 0 {
            if perm.is_some_and(|known| known != id) {
                return Err(());
            }
            *perm = Some(id);
        }
        latest = Some(data);
    }
    Ok(latest)
}

/// How long to wait at `now` before reading completed orders again for a
/// lookup that began at `start`, or `None` once `deadline` has passed. The
/// interval is [`LOOKUP_RECHECK_INTERVAL`] during [`LOOKUP_RECHECK_WINDOW`],
/// then [`LOOKUP_RECHECK_INTERVAL_SLOW`]. The last wait ends at the deadline,
/// so a bound shorter than the interval still gets a second read. No deadline
/// (a bound too large to represent) re-checks for good.
pub(crate) fn recheck_delay(deadline: Option<Instant>, start: Instant, now: Instant) -> Option<Duration> {
    let interval = if now.saturating_duration_since(start) < LOOKUP_RECHECK_WINDOW {
        LOOKUP_RECHECK_INTERVAL
    } else {
        LOOKUP_RECHECK_INTERVAL_SLOW
    };
    match deadline {
        Some(deadline) if now >= deadline => None,
        Some(deadline) => Some(interval.min(deadline - now)),
        None => Some(interval),
    }
}

#[cfg(test)]
#[path = "lookup_tests.rs"]
mod tests;
