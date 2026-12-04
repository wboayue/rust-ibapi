//! [`DeltaNeutralHedge`]: the hedge TWS submits on full or partial execution of a VOL order,
//! held by [`Order::delta_neutral`](crate::orders::Order::delta_neutral).

use serde::{Deserialize, Serialize};

use crate::orders::{OrderOpenClose, OrderType, ShortSaleSlot};

/// The delta-neutral hedge of a VOL order. VOL orders only.
///
/// The hedge order type is what makes an order hedged, so the other hedge fields live here,
/// under [`order_type`](Self::order_type). Without a hedge order type, TWS drops the hedge
/// fields it is sent (`docs/wire-facts/orders.md`), and the C# client sends and reads every hedge field but the aux price only under a hedge order type.
///
/// # Examples
///
/// ```
/// use ibapi::orders::{DeltaNeutralHedge, Order, OrderType, VolatilityType};
///
/// let hedge = DeltaNeutralHedge {
///     contract_id: Some(265598), // the underlying the hedge trades
///     ..DeltaNeutralHedge::new(OrderType::Market)
/// };
/// let order = Order::builder()
///     .buy(1)
///     .volatility_order(20.0, VolatilityType::Annual)
///     .delta_neutral(hedge)
///     .build()?;
/// assert!(order.is_delta_neutral());
/// # Ok::<(), ibapi::Error>(())
/// ```
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeltaNeutralHedge {
    /// Order type of the hedge.
    pub order_type: OrderType,
    /// Aux price of the hedge, for a hedge order type that takes one, such as REL. TWS rejects
    /// it with 321 on a hedge type that doesn't.
    pub aux_price: Option<f64>,
    /// Contract id of the security the hedge trades. `None` when unset; `0` from TWS decodes as
    /// `None`, and `Some(0)` is not sent.
    #[serde(default, deserialize_with = "crate::orders::deserialize_optional_id")]
    pub contract_id: Option<i32>,
    /// Firm that settles the hedge. Institutions only.
    pub settling_firm: String,
    /// Beneficiary of the hedge.
    pub clearing_account: String,
    /// Where the hedge's shares are cleared. Must be specified by execution-only clients.
    ///
    /// Valid values are:
    /// - `IB`
    /// - `Away`
    /// - `PTA` (post trade allocation)
    pub clearing_intent: String,
    /// Whether the hedge is an open or a close order ([`OrderOpenClose`] `"O"` / `"C"`). Used
    /// when the hedge involves a CFD and the order is clearing away. `None` is sent as no value.
    pub open_close: Option<OrderOpenClose>,
    /// Whether the hedge is a short sale, and where its shares come from. Used when the hedge
    /// involves a stock.
    pub short_sale: HedgeShortSale,
}

impl DeltaNeutralHedge {
    /// A hedge of `order_type` with every other field unset.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::{DeltaNeutralHedge, HedgeShortSale, OrderType};
    ///
    /// let hedge = DeltaNeutralHedge::new(OrderType::Limit);
    /// assert_eq!(hedge.order_type, OrderType::Limit);
    /// assert_eq!(hedge.short_sale, HedgeShortSale::No);
    /// ```
    pub fn new(order_type: OrderType) -> Self {
        DeltaNeutralHedge {
            order_type,
            aux_price: None,
            contract_id: None,
            settling_firm: String::new(),
            clearing_account: String::new(),
            clearing_intent: String::new(),
            open_close: None,
            short_sale: HedgeShortSale::No,
        }
    }
}

/// Whether a [`DeltaNeutralHedge`] is a short sale, and where its shares come from.
///
/// On the wire this is three fields: a short-sale flag, a slot code and a designated location.
/// A slot only means something on a short sale, and the location only with
/// [`ThirdParty`](Self::ThirdParty), so the variants carry exactly those combinations: the
/// [`ShortSaleSlot`] variants, plus [`No`](Self::No). TWS
/// agrees: it clears a slot sent without the short-sale flag (`docs/wire-facts/orders.md`).
/// On decode, a location TWS sends with any other slot is dropped.
///
/// On a non-institutional account TWS rejected every short-sale hedge with 321 ("Not an
/// institutional account, or an away clearing order"), with `clearing_intent` `Away` too; an
/// accepted one was not observed (`docs/wire-facts/orders.md`).
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum HedgeShortSale {
    /// Not a short sale.
    #[default]
    No,
    /// A short sale with no slot given.
    SlotUnset,
    /// A short sale whose shares the clearing broker holds ([`ShortSaleSlot::Broker`]).
    Broker,
    /// A short sale whose shares are delivered from a third party ([`ShortSaleSlot::ThirdParty`]).
    ThirdParty {
        /// Identifies the third party the shares come from.
        designated_location: String,
    },
    /// A short sale with a slot code this version of the API does not model: a code outside
    /// 0–2. A modeled code decodes to its named variant.
    Unknown {
        /// The slot's wire code.
        slot: i32,
        /// The designated location, as sent.
        designated_location: String,
    },
}

impl HedgeShortSale {
    /// The three wire fields: short-sale flag, slot, designated location.
    pub(crate) fn to_wire(&self) -> (bool, i32, &str) {
        match self {
            HedgeShortSale::No => (false, ShortSaleSlot::NONE_CODE, ""),
            HedgeShortSale::SlotUnset => (true, ShortSaleSlot::NONE_CODE, ""),
            HedgeShortSale::Broker => (true, ShortSaleSlot::BROKER_CODE, ""),
            HedgeShortSale::ThirdParty { designated_location } => (true, ShortSaleSlot::THIRD_PARTY_CODE, designated_location),
            HedgeShortSale::Unknown { slot, designated_location } => (true, *slot, designated_location),
        }
    }

    /// Reads the three wire fields. Without the short-sale flag, the slot and location are
    /// ignored, as TWS ignores them.
    pub(crate) fn from_wire(short_sale: bool, slot: i32, designated_location: String) -> Self {
        if !short_sale {
            return HedgeShortSale::No;
        }
        match ShortSaleSlot::from_wire(slot, designated_location) {
            ShortSaleSlot::None => HedgeShortSale::SlotUnset,
            ShortSaleSlot::Broker => HedgeShortSale::Broker,
            ShortSaleSlot::ThirdParty { designated_location } => HedgeShortSale::ThirdParty { designated_location },
            ShortSaleSlot::Unknown { slot, designated_location } => HedgeShortSale::Unknown { slot, designated_location },
        }
    }
}

#[cfg(test)]
#[path = "delta_neutral_tests.rs"]
mod tests;
