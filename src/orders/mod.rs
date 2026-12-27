//! # Order Management
//!
//! This module provides comprehensive order management capabilities including
//! order creation, modification, cancellation, and execution tracking.
//! It supports various order types and advanced trading features.
//!
//! ## Features
//!
//! - **Order Placement**: Submit market, limit, stop, and other order types
//! - **Order Modification**: Modify existing orders with new parameters
//! - **Order Cancellation**: Cancel individual orders or all open orders
//! - **Execution Tracking**: Monitor order fills and execution details
//! - **Commission Reports**: Track commission charges for executed trades
//! - **Order Status Updates**: Real-time updates on order state changes
//!
//! ## Order Types
//!
//! The module supports various order types including:
//! - Market orders
//! - Limit orders
//! - Stop orders
//! - Stop-limit orders
//! - Trailing stop orders
//! - VWAP/TWAP algorithmic orders
//! - And many more specialized order types
//!
//! ## Usage
//!
//! Orders are created using the `Order` struct and can be customized with various
//! parameters. [`OrderBuilder`](crate::orders::OrderBuilder), reached through `Client::order`, provides a fluent API
//! for constructing complex orders; the `order_builder` module holds free functions
//! that return preset `Order` values.

// Common implementation modules
pub(crate) mod common;

/// Fluent builder APIs for constructing orders.
pub mod builder;

/// Order condition types for conditional orders.
pub mod conditions;
mod delta_neutral;
mod exercise_options_builder;
mod fills;
mod order_type;

/// Order and execution queries restricted to the API socket passed to `Client::on_socket`.
///
/// Each request checks the socket at the write gate. If the socket has been replaced, the
/// request returns [`Error::SocketReplaced`](crate::Error::SocketReplaced) before writing;
/// while a reconnect is in progress, [`Error::Reconnecting`](crate::Error::Reconnecting).
pub struct OrderRequests<'a, C> {
    client: &'a C,
    expected_socket: Option<u64>,
}

/// Convenience re-export for low-level order builder helpers.
pub use common::order_builder;

// Builder types: `order_builder` and `types` are `pub(crate)` so `orders::*`
// is the only public spelling.
pub use crate::client::ids::OrderId;
pub use builder::order_builder::{AttachedOrdersBuilder, BracketOrderBuilder, ClientBound, Detached, OrderBuilder};
pub use builder::types::{AttachedOrderIds, BracketOrderIds};
pub use delta_neutral::{DeltaNeutralHedge, HedgeShortSale};
pub use exercise_options_builder::ExerciseOptionsBuilder;
pub use fills::{pair_executions, Fill, Unpaired};
pub use order_type::OrderType;

// Re-export condition types and builders
pub use conditions::{
    ExecutionCondition, ExecutionConditionBuilder, MarginCondition, MarginConditionBuilder, PercentChangeCondition, PercentChangeConditionBuilder,
    PriceCondition, PriceConditionBuilder, TimeCondition, TimeConditionBuilder, UnknownCondition, VolumeCondition, VolumeConditionBuilder,
};

use std::convert::From;
use std::fmt::Debug;

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::contracts::Contract;
use crate::WireTime;

// Public types - always available regardless of feature flags

use crate::contracts::SecurityType;
use crate::contracts::TagValue;

pub(crate) const COMPETE_AGAINST_BEST_OFFSET_UP_TO_MID: Option<f64> = Some(f64::INFINITY);

#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
/// Order describes the order.
pub struct Order {
    /// The API client's order id.
    pub order_id: i32,
    /// The Solicited field should be used for orders initiated or recommended by the broker or adviser that were approved by the client (by phone, email, chat, verbally, etc.) prior to entry. Please note that orders that the adviser or broker placed without specifically discussing with the client are discretionary orders, not solicited.
    pub solicited: bool,
    /// The API client id which placed the order.
    pub client_id: i32,
    /// The Host order identifier.
    pub perm_id: i64,
    /// Identifies the side.
    /// Generally available values are BUY and SELL.
    /// Additionally, SSHORT and SLONG are available in some institutional-accounts only.
    /// For general account types, a SELL order will be able to enter a short position automatically if the order quantity is larger than your current long position.
    /// SSHORT is only supported for institutional account configured with Long/Short account segments or clearing with a separate account.
    /// SLONG is available in specially-configured institutional accounts to indicate that long position not yet delivered is being sold.
    pub action: Action,
    /// The number of positions being bought/sold.
    ///
    /// In completed-order reports, TWS sends the quantity left unfilled instead (`0` once
    /// filled); the size ordered is `total_quantity + filled_quantity`.
    pub total_quantity: f64,
    /// The order's type. `None` when unset (`Order::default()`, and an order TWS reports
    /// without one), sent as no order type. A type this version does not list is
    /// `Some(OrderType::Unknown(code))`.
    #[serde(default, deserialize_with = "order_type::deserialize_optional_order_type")]
    pub order_type: Option<OrderType>,
    /// The LIMIT price.
    /// Used for limit, stop-limit and relative orders. In all other cases specify zero. For relative orders with no limit price, also specify zero.
    pub limit_price: Option<f64>,
    /// Generic field to contain the stop price for STP LMT orders, trailing amount, etc.
    pub aux_price: Option<f64>,
    /// The time in force - specifies how long the order remains active.
    ///
    /// See [`TimeInForce`] for available options and their behavior.
    pub tif: TimeInForce,
    /// One-Cancels-All group identifier.
    ///
    /// On an echoed bracket child (`submit_all`), TWS sets this to the parent's permId, putting the
    /// take-profit and stop-loss in a group of their own (live: 2026-11-27, paper Gateway, server
    /// 226; `docs/wire-facts/orders.md#bracket-children-get-an-oca-group-echoed-ocatype-defaults-to-3`).
    pub oca_group: String,
    /// Tells how to handle remaining orders in an OCA group when one order or part of an order executes.
    ///
    /// See [`OcaType`] for available options. "With block" provides overfill protection by ensuring
    /// only one order in the group is routed at a time.
    ///
    /// [`OcaType::None`] is not sent, and TWS echoes such an order with
    /// [`OcaType::ReduceWithoutBlock`]: read an empty [`oca_group`](Self::oca_group) as "not in a
    /// group", whatever the type says. With a group set, `None` is
    /// [`Error::Validation`](crate::Error::Validation) when the order is sent, or from
    /// [`OrderBuilder::build`].
    pub oca_type: OcaType,
    /// The order reference.
    /// Intended for institutional customers only, although all customers may use it to identify the API client that sent the order when multiple API clients are running.
    pub order_ref: String,
    /// Specifies whether the order will be transmitted by TWS. If set to false, the order will be created at TWS but will not be sent.
    ///
    /// A held order sends no frames and is not listed by `all_open_orders`. A later unrelated
    /// order does not release it; a transmitted child that names it as
    /// [`parent_id`](Self::parent_id) does, and so does re-sending it under the same id with
    /// `transmit` true (live: 2026-11-25 and 2026-11-30, server 223;
    /// `docs/wire-facts/orders.md#held-orders-listings-cancel-sequence-other-clients-release`).
    pub transmit: bool,
    /// If set to true, the order is de-activated (inactive). Since TWS 10.48, `reqOpenOrders`
    /// returns de-activated orders; this flag distinguishes them from active orders.
    ///
    /// Requires TWS/Gateway server version 216 (`ADDITIONAL_ORDER_PARAMS_1`) or later.
    pub deactivate: bool,
    /// If set to true, when there is non-displayed liquidity at the same price point, the order price is adjusted
    /// lower (for a buy) or higher (for a sell) by one penny to avoid taking that liquidity. If the order comes in
    /// at a price higher (for a buy) or lower (for a sell) than an order already on the book, it becomes an IOC
    /// order at the better price.
    ///
    /// Requires TWS/Gateway server version 216 (`ADDITIONAL_ORDER_PARAMS_1`) or later.
    pub post_only: bool,
    /// Set to true to allow the order to participate in the pre-open session (4:00 - 9:30 am ET).
    ///
    /// Requires TWS/Gateway server version 216 (`ADDITIONAL_ORDER_PARAMS_1`) or later.
    pub allow_pre_open: bool,
    /// Set to true to ignore the opening auction.
    ///
    /// TWS may not report it back: for a SMART day limit order placed with `true`, the
    /// open-order report read `false`.
    ///
    /// Requires TWS/Gateway server version 216 (`ADDITIONAL_ORDER_PARAMS_1`) or later.
    pub ignore_open_auction: bool,
    /// The order ID of the parent order, used for bracket and auto trailing stop orders.
    /// `None` for an order with no parent: TWS sends `0` for one, which decodes as `None`, and
    /// `None` or `Some(0)` is sent as no parent.
    ///
    /// A child larger than its parent is cut to the parent's
    /// [`total_quantity`](Self::total_quantity) without an error: a SELL LMT child of 5,000,000
    /// on a parent of 1 was echoed as 1 (live: 2026-11-25, TWS 223; other child sizes and types
    /// and IB Gateway not probed;
    /// `docs/wire-facts/orders.md#bracket-child-quantity-follows-the-parent`).
    #[serde(default, deserialize_with = "deserialize_optional_id")]
    pub parent_id: Option<i32>,
    /// Order ID for a stop-loss that TWS attaches to this order from its order presets.
    ///
    /// `Some(id)` asks TWS to create the child under `id`, pricing it from the stop-loss preset
    /// configured in TWS (Global Configuration → Presets) for the instrument; the API sends no
    /// price. Allocate the id with [`next_order_id`](crate::Client::next_order_id). Requires
    /// server version 218.
    ///
    /// If no preset is defined, TWS discards this order as well (error 10355, then status
    /// `Cancelled`). Request-only: always `None` on orders read back from TWS.
    ///
    /// The builder path is [`OrderBuilder::preset_stop_loss`], which allocates the id.
    /// Set the field directly to get a subscription from `place_order`:
    ///
    /// ```no_run
    /// # #[cfg(feature = "async")]
    /// # async fn run(client: &ibapi::Client) -> Result<(), ibapi::Error> {
    /// use ibapi::contracts::Contract;
    ///
    /// let contract = Contract::stock("AAPL").build();
    /// let mut order = client.order(&contract).buy(100).limit(150.0).build()?;
    /// let order_id = client.next_order_id();
    /// order.preset_stop_loss_order_id = Some(client.next_order_id());
    /// order.preset_profit_taker_order_id = Some(client.next_order_id());
    /// let _updates = client.place_order(order_id, &contract, &order).await?;
    /// # Ok(())
    /// # }
    /// ```
    pub preset_stop_loss_order_id: Option<i32>,
    /// Order ID for a profit-taker that TWS attaches to this order from its order presets.
    ///
    /// Same contract as [`preset_stop_loss_order_id`](Self::preset_stop_loss_order_id), using
    /// the profit-taker preset.
    pub preset_profit_taker_order_id: Option<i32>,
    /// If set to true, specifies that the order is an ISE Block order.
    pub block_order: bool,
    /// If set to true, specifies that the order is a Sweep-to-Fill order.
    pub sweep_to_fill: bool,
    /// The publicly disclosed order size, used when placing Iceberg orders.
    pub display_size: Option<i32>,
    /// Specifies how Simulated Stop, Stop-Limit and Trailing Stop orders are triggered.
    ///
    /// See [`conditions::TriggerMethod`] for available options.
    pub trigger_method: conditions::TriggerMethod,
    /// If set to true, allows orders to also trigger or fill outside of regular trading hours.
    pub outside_rth: bool,
    /// If set to true, the order will not be visible when viewing the market depth. This option only applies to orders routed to the NASDAQ exchange.
    pub hidden: bool,
    /// Specifies the date and time after which the order will be active.
    /// [`OrderBuilder::good_after_time`] writes it in UTC as `yyyymmdd hh:mm:ss UTC`. TWS also
    /// accepts `yyyymmdd-hh:mm:ss` (UTC) and `yyyymmdd hh:mm:ss <zone>` with a TWS zone name such
    /// as `US/Eastern`; it rejects `GMT`, `Etc/UTC`, `yyyymmdd-hh:mm:ss UTC` and a date alone
    /// (337). A time without a zone is read as US/Eastern for a US stock, not UTC. TWS echoes it
    /// as zoned text (`... US/Eastern` for a US stock), so it stays a `String`.
    /// *Live 2026-12-02, paper Gateway, server 226.*
    pub good_after_time: String,
    /// The date and time until the order will be active.
    /// You must enter GTD as the time in force to use this string.
    /// [`OrderBuilder::good_till_date`] writes it in UTC as `yyyymmdd hh:mm:ss UTC` and
    /// [`OrderBuilder::good_till_day`] as a bare `yyyymmdd`. TWS also accepts
    /// `yyyymmdd-hh:mm:ss` (UTC) and `yyyymmdd hh:mm:ss <zone>` with a TWS zone name such as
    /// `US/Eastern`; it rejects `GMT`, `Etc/UTC` and `yyyymmdd-hh:mm:ss UTC` (343). A time
    /// without a zone is read as US/Eastern for a US stock, not UTC, and draws warning 2174. TWS
    /// echoes a time as zoned text (`... US/Eastern` for a US stock), so it stays a `String`.
    /// *Live 2026-12-02, paper Gateway, server 226.*
    pub good_till_date: String,
    /// Overrides TWS constraints.
    /// Precautionary constraints are defined on the TWS Presets page, and help ensure that your price and size order values are reasonable. Orders sent from the API are also validated against these safety constraints, and may be rejected if any constraint is violated. To override validation, set this parameter's value to True.
    pub override_percentage_constraints: bool,
    /// NYSE Rule 80A designation values:
    /// - Individual = `I`
    /// - Agency = `A`
    /// - AgentOtherMember = `W`
    /// - IndividualPTIA = `J`
    /// - AgencyPTIA = `U`
    /// - AgentOtherMemberPTIA = `M`
    /// - IndividualPT = `K`
    /// - AgencyPT = `Y`
    /// - AgentOtherMemberPT = `N`
    pub rule_80_a: Option<Rule80A>,
    /// Indicates whether or not all the order has to be filled on a single execution.
    pub all_or_none: bool,
    /// Identifies a minimum quantity order type.
    pub min_qty: Option<i32>,
    /// The percent offset amount for relative orders.
    pub percent_offset: Option<f64>,
    /// Trail stop price for TRAIL LIMIT orders.
    pub trail_stop_price: Option<f64>,
    /// Specifies the trailing amount of a trailing stop order as a percentage.
    ///
    /// Observe the following guidelines when using the trailingPercent field:
    /// - This field is mutually exclusive with the existing trailing amount. That is, the API client can send one
    ///   or the other but not both.
    /// - This field is read AFTER the stop price (barrier price) as follows: deltaNeutralAuxPrice stopPrice,
    ///   trailingPercent, scale order attributes.
    /// - The field will also be sent to the API in the openOrder message if the API client version is >= 56.
    ///   It is sent after the stopPrice field as follows: stopPrice, trailingPct, basisPoint.    
    pub trailing_percent: Option<f64>,
    /// The Financial Advisor group the trade will be allocated to. Use an empty string if not applicable.
    pub fa_group: String,
    /// The Financial Advisor allocation method the trade will be allocated to. Use an empty string if not applicable.
    pub fa_method: String,
    /// The Financial Advisor percentage concerning the trade's allocation. Use an empty string if not applicable.
    pub fa_percentage: String,
    /// For institutional customers only. Valid values are O (open) and C (close).
    ///
    /// Available for institutional clients to determine if this order is to open or close a position.
    /// - When Action = "BUY" and OpenClose = "O" this will open a new position.
    /// - When Action = "BUY" and OpenClose = "C" this will close an existing short position.
    pub open_close: Option<OrderOpenClose>,
    /// The order's origin. Same as TWS "Origin" column. Identifies the type of customer from which the order originated.
    ///
    /// See [`OrderOrigin`] for available options.
    pub origin: OrderOrigin,
    /// For institutions only. Where the shares of a short sale come from, with the designated
    /// location for a third party. See [`ShortSaleSlot`].
    pub short_sale_slot: ShortSaleSlot,
    /// Only available with IB Execution-Only accounts with applicable securities.
    /// Mark order as exempt from short sale uptick rule.
    pub exempt_code: i32,
    /// The amount off the limit price allowed for discretionary orders. `0.0`, the default,
    /// means no discretionary amount: a request leaves it out, and an order TWS reports without
    /// one reads `0.0`. IB's C# client also defaults it to `0`.
    pub discretionary_amt: f64,
    /// Use to opt out of default SmartRouting for orders routed directly to ASX.
    /// This attribute defaults to false unless explicitly set to true.
    /// When set to false, orders routed directly to ASX will NOT use SmartRouting.
    /// When set to true, orders routed directly to ASX orders WILL use SmartRouting.
    pub opt_out_smart_routing: bool,
    /// The auction's starting price. For BOX orders only.
    pub starting_price: Option<f64>,
    /// The stock's reference price.
    /// The reference price is used for VOL orders to compute the limit price sent to an exchange (whether or not Continuous Update is selected), and for price range monitoring.    
    pub stock_ref_price: Option<f64>,
    /// The stock's Delta. For orders on BOX only.
    pub delta: Option<f64>,
    /// The lower value for the acceptable underlying stock price range.
    /// For price improvement option orders on BOX and VOL orders with dynamic management.    
    pub stock_range_lower: Option<f64>,
    /// The upper value for the acceptable underlying stock price range.
    /// For price improvement option orders on BOX and VOL orders with dynamic management.
    pub stock_range_upper: Option<f64>,
    /// The option price in volatility, as calculated by TWS' Option Analytics.
    /// This value is expressed as a percent and is used to calculate the limit price sent to the exchange.
    pub volatility: Option<f64>,
    /// VOL orders only. See [`VolatilityType`] for available options.
    pub volatility_type: Option<VolatilityType>,
    /// Specifies whether TWS will automatically update the limit price of the order as the underlying price moves. VOL orders only.
    pub continuous_update: bool,
    /// Specifies how you want TWS to calculate the limit price for options, and for stock range price monitoring.
    /// VOL orders only.
    ///
    /// See [`ReferencePriceType`] for available options.
    pub reference_price_type: Option<ReferencePriceType>,
    /// The delta-neutral hedge TWS submits on full or partial execution of the VOL order; `None`
    /// for no hedge. VOL orders only. TWS echoes an unset hedge order type as the string
    /// `"None"`, which decodes to `None` (`docs/wire-facts/orders.md`).
    pub delta_neutral: Option<DeltaNeutralHedge>,
    /// Defines the size of the first, or initial, order component. For Scale orders only.
    pub scale_init_level_size: Option<i32>,
    /// Defines the order size of the subsequent scale order components. For Scale orders only. Used in conjunction with scaleInitLevelSize().
    pub scale_subs_level_size: Option<i32>,
    /// Defines the price increment between scale components. For Scale orders only. This value is compulsory.
    pub scale_price_increment: Option<f64>,
    /// Modifies the value of the Scale order. For extended Scale orders.
    pub scale_price_adjust_value: Option<f64>,
    /// Specifies the interval when the price is adjusted. For extended Scale orders.
    pub scale_price_adjust_interval: Option<i32>,
    /// Specifies the offset when to adjust profit. For extended scale orders.
    pub scale_profit_offset: Option<f64>,
    /// Restarts the Scale series if the order is cancelled. For extended scale orders.
    pub scale_auto_reset: bool,
    /// The initial position of the Scale order. For extended scale orders.
    pub scale_init_position: Option<i32>,
    /// Specifies the initial quantity to be filled. For extended scale orders.
    pub scale_init_fill_qty: Option<i32>,
    /// Defines the random percent by which to adjust the position. For extended scale orders.
    pub scale_random_percent: bool,
    /// For hedge orders.
    ///
    /// Possible values include:
    /// - `D` - Delta
    /// - `B` - Beta
    /// - `F` - FX
    /// - `P` - Pair
    pub hedge_type: String,
    /// For hedge orders.
    /// Beta = x for Beta hedge orders, ratio = y for Pair hedge order
    pub hedge_param: String,
    /// For hedge orders. The maximum size of the hedge order.
    ///
    /// Requires TWS/Gateway server version 223 (`HEDGE_MAX_SIZE`) or later.
    pub hedge_max_size: Option<i32>,
    /// The account the trade will be allocated to.
    pub account: String,
    /// Indicates the firm which will settle the trade. Institutions only.
    pub settling_firm: String,
    /// Specifies the true beneficiary of the order.
    /// For IBExecution customers. This value is required for FUT/FOP orders for reporting to the exchange.
    pub clearing_account: String,
    /// For execution-only clients to know where do they want their shares to be cleared at.
    ///
    /// Valid values are:
    /// - `IB`
    /// - `Away`
    /// - `PTA` (post trade allocation)
    pub clearing_intent: String,
    /// The algorithm strategy.
    ///
    /// As of API version 9.6, the following algorithms are supported:
    /// - `ArrivalPx` - Arrival Price
    /// - `DarkIce` - Dark Ice
    /// - `PctVol` - Percentage of Volume
    /// - `Twap` - TWAP (Time Weighted Average Price)
    /// - `Vwap` - VWAP (Volume Weighted Average Price)
    ///
    /// For more information about IB's API algorithms, refer to [https://www.interactivebrokers.com/en/software/api/apiguide/tables/ibalgo_parameters.htm](https://www.interactivebrokers.com/en/software/api/apiguide/tables/ibalgo_parameters.htm)
    pub algo_strategy: String,
    /// The list of parameters for the IB algorithm.
    /// For more information about IB's API algorithms, refer to [https://www.interactivebrokers.com/en/software/api/apiguide/tables/ibalgo_parameters.htm](https://www.interactivebrokers.com/en/software/api/apiguide/tables/ibalgo_parameters.htm)
    pub algo_params: Vec<TagValue>,
    /// Allows to retrieve the commissions and margin information.
    /// When placing an order with this attribute set to true, the order will not be placed as such. Instead it will used to request the commissions and margin information that would result from this order.
    pub what_if: bool,
    /// What a [`what_if`](Self::what_if) order checks. See [`WhatIfType`] for available options.
    ///
    /// Requires [`what_if`](Self::what_if) to be `true`: TWS rejects an order that sets it
    /// alone with error 321, and nothing is placed. For a stock what-if, the open-order report
    /// carried `MarginRequirements` whichever type was sent.
    ///
    /// Requires TWS/Gateway server version 217 (`ADDITIONAL_ORDER_PARAMS_2`) or later.
    pub what_if_type: Option<WhatIfType>,
    /// Identifies orders generated by algorithmic trading.
    pub algo_id: String,
    /// Orders routed to IBDARK are tagged as "post only" and are held in IB's order book, where incoming SmartRouted orders from other IB customers are eligible to trade against them.
    /// For IBDARK orders only.
    pub not_held: bool,
    /// Advanced parameters for Smart combo routing.
    /// These features are for both guaranteed and non-guaranteed combination orders routed to Smart, and are available based on combo type and order type. SmartComboRoutingParams is similar to AlgoParams in that it makes use of tag/value pairs to add parameters to combo orders.
    /// Make sure that you fully understand how Advanced Combo Routing works in TWS itself first: <https://guides.interactivebrokers.com/tws/twsguide.htm#usersguidebook/specializedorderentry/advanced_combo_routing.htm>
    /// The parameters cover the following capabilities:
    ///
    /// * Non-Guaranteed - Determine if the combo order is Guaranteed or Non-Guaranteed.
    ///   <br/>Tag = NonGuaranteed
    ///   <br/>Value = 0: The order is guaranteed
    ///   <br/>Value = 1: The order is non-guaranteed
    ///
    /// * Select Leg to Fill First - User can specify which leg to be executed first.
    ///   <br/>Tag = LeginPrio
    ///   <br/>Value = -1: No priority is assigned to either combo leg
    ///   <br/>Value = 0: Priority is assigned to the first leg being added to the comboLeg
    ///   <br/>Value = 1: Priority is assigned to the second leg being added to the comboLeg
    ///   <br/>Note: The LeginPrio parameter can only be applied to two-legged combo.
    ///
    /// * Maximum Leg-In Combo Size - Specify the maximum allowed leg-in size per segment
    ///   <br/>Tag = MaxSegSize
    ///   <br/>Value = Unit of combo size
    ///
    /// * Do Not Start Next Leg-In if Previous Leg-In Did Not Finish - Specify whether or not the system should attempt to fill the next segment before the current segment fills.
    ///   <br/>Tag = DontLeginNext
    ///   <br/>Value = 0: Start next leg-in even if previous leg-in did not finish
    ///   <br/>Value = 1: Do not start next leg-in if previous leg-in did not finish
    ///
    /// * Price Condition - Combo order will be rejected or cancelled if the leg market price is outside of the specified price range [CondPriceMin, CondPriceMax]
    ///   <br/>Tag = PriceCondConid: The ContractID of the combo leg to specify price condition on
    ///   <br/>Value = The ContractID
    ///   <br/>Tag = CondPriceMin: The lower price range of the price condition
    ///   <br/>Value = The lower price
    ///   <br/>Tag = CondPriceMax: The upper price range of the price condition
    ///   <br/>Value = The upper price    
    pub smart_combo_routing_params: Vec<TagValue>,
    /// List of Per-leg price following the same sequence combo legs are added. The combo price must be left unspecified when using per-leg prices.
    /// Price every leg: TWS rejects a first leg priced alone with 321, and drops the prices
    /// without an error when the first leg has none (live: 2026-12-01, server 226).
    ///
    /// On an order TWS sends back (any open-order or completed-order message, including those
    /// on a `place_order` stream), one entry per combo leg of the order's contract, `price:
    /// None` for a leg TWS sent without one; empty for a non-combo contract. The entries follow
    /// the echoed contract's legs, which TWS may list in another order than the one sent.
    pub order_combo_legs: Vec<OrderComboLeg>,
    /// For internal use only. Use the default value XYZ.
    pub order_misc_options: Vec<TagValue>,
    /// Defines the start time of GTC orders.
    pub active_start_time: String,
    /// Defines the stop time of GTC orders.
    pub active_stop_time: String,
    /// The list of scale orders. Used for scale orders.
    pub scale_table: String,
    /// Is used to place an order to a model. For example, "Technology" model can be used for tech stocks first created in TWS.
    pub model_code: String,
    /// This is a regulatory attribute that applies to all US Commodity (Futures) Exchanges, provided to allow client to comply with CFTC Tag 50 Rules.
    ///
    /// Empty, or 1–16 ASCII letters or digits; `place_order` and `submit_order` return
    /// [`ValidationError::InvalidField`](crate::builder::ValidationError::InvalidField), in `Error::Validation`, for anything else, without
    /// sending. TWS rejects those with 201 "Invalid value in field # 8089" (live: 2026-11-14,
    /// paper). See
    /// `docs/wire-facts/orders.md#ext_operator-and-manual_order_indicator-on-orders-and-cancels`.
    pub ext_operator: String,
    /// The order's size in the quote currency (USD for EUR.USD) instead of
    /// [`total_quantity`](Self::total_quantity), which may then be `0`. TWS echoes its estimate of
    /// the quantity, and a filled order reports `Filled` with the unfilled rest of that estimate in
    /// `remaining`. EUR.USD accepted it; AAPL stock, an AAPL option and ES drew error 10244, and
    /// for BTC only a market buy passed that check (live: 2026-11-23 and 2026-11-24, paper). See `docs/wire-facts/orders.md#cash-quantity`.
    pub cash_qty: Option<f64>,
    /// Identifies a person as the responsible party for investment decisions within the firm. Orders covered by MiFID 2 (Markets in Financial Instruments Directive 2) must include either Mifid2DecisionMaker or Mifid2DecisionAlgo field (but not both). Requires TWS 969+.
    pub mifid2_decision_maker: String,
    /// Identifies the algorithm responsible for investment decisions within the firm. Orders covered under MiFID 2 must include either Mifid2DecisionMaker or Mifid2DecisionAlgo, but cannot have both. Requires TWS 969+.
    pub mifid2_decision_algo: String,
    /// For MiFID 2 reporting; identifies a person as the responsible party for the execution of a transaction within the firm. Requires TWS 969+.
    pub mifid2_execution_trader: String,
    /// For MiFID 2 reporting; identifies the algorithm responsible for the execution of a transaction within the firm. Requires TWS 969+.
    pub mifid2_execution_algo: String,
    /// Don't use auto price for hedge.
    pub dont_use_auto_price_for_hedge: bool,
    /// Specifies the date to auto cancel the order.
    pub auto_cancel_date: String,
    /// Specifies the initial order quantity to be filled.
    pub filled_quantity: f64,
    /// Contract id of the reference future. `None` when TWS sends none, as it does for a
    /// stock order.
    pub ref_futures_contract_id: Option<i32>,
    /// Cancels the parent order if child order was cancelled.
    pub auto_cancel_parent: bool,
    /// Identifies the Shareholder.
    pub shareholder: String,
    /// Used to specify "imbalance only open orders" or "imbalance only closing orders".
    pub imbalance_only: bool,
    /// Routes market order to Best Bid Offer. `None` leaves the TWS default in place;
    /// `Some(false)` turns it off explicitly.
    ///
    /// Requires TWS/Gateway server version 217 (`ADDITIONAL_ORDER_PARAMS_2`) or later when `Some`.
    ///
    /// `Some(true)` is rejected with error 10353 while the Gateway's Precautionary Settings
    /// restrict it, and open-order reports carry `Some(false)` when it was sent as `None`
    /// (live: 2026-11-05, server 226; `docs/wire-facts/orders.md`).
    pub route_marketable_to_bbo: Option<bool>,
    /// Whether to seek a better price than the one submitted with the order. `None` sends
    /// nothing, leaving TWS's default. Open-order reports carry TWS's value, so an order
    /// placed with `None` reads back as `Some(false)`.
    ///
    /// Requires TWS/Gateway server version 217 (`ADDITIONAL_ORDER_PARAMS_2`) or later.
    pub seek_price_improvement: Option<bool>,
    /// Parent order Id.
    pub parent_perm_id: Option<i64>,
    /// Accepts a list with parameters obtained from advancedOrderRejectJson.
    pub advanced_error_override: String,
    /// Used by brokers and advisors when manually entering an order request: the time it was
    /// received. [`OrderBuilder::manual_order_time`] and
    /// [`order_builder::limit_order_with_manual_order_time`] write it in UTC as
    /// `yyyymmdd hh:mm:ss UTC`, which TWS accepted on a placed order, as it did IB's documented
    /// `yyyymmdd-hh:mm:ss`; it rejects other text with 10300 and creates no order (live:
    /// 2026-12-02, paper; `docs/wire-facts/orders.md#manual-order-time-and-manual-cancel-time`).
    /// Empty sends none. TWS echoes it empty on open orders.
    pub manual_order_time: String,
    /// Defines the minimum trade quantity to fill. For IBKRATS orders.
    pub min_trade_qty: Option<i32>,
    /// Defines the minimum size to compete. For IBKRATS orders.
    pub min_compete_size: Option<i32>,
    /// Specifies the offset off the midpoint that will be applied to the order. For IBKRATS orders.
    /// `f64::INFINITY` means compete up to the midpoint, using `mid_offset_at_whole` / `mid_offset_at_half`.
    pub compete_against_best_offset: Option<f64>,
    /// This offset is applied when the spread is an even number of cents wide. This offset must be in whole-penny increments or zero. For IBKRATS orders.
    pub mid_offset_at_whole: Option<f64>,
    /// This offset is applied when the spread is an odd number of cents wide. This offset must be in half-penny increments. For IBKRATS orders.
    pub mid_offset_at_half: Option<f64>,
    /// Randomizes the order's size. Only for Volatility and Pegged to Volatility orders.
    pub randomize_size: bool,
    /// Randomizes the order's price. Only for Volatility and Pegged to Volatility orders.
    pub randomize_price: bool,
    /// Pegged-to-benchmark orders: the contract id of the benchmark the order is pegged to.
    /// `None` when unset; `0` from TWS decodes as `None`, and `Some(0)` is not sent.
    #[serde(default, deserialize_with = "deserialize_optional_id")]
    pub reference_contract_id: Option<i32>,
    /// Pegged-to-benchmark orders: indicates whether the order's pegged price should increase or decreases.
    pub is_pegged_change_amount_decrease: bool,
    /// Pegged-to-benchmark orders: amount by which the order's pegged price should move.
    pub pegged_change_amount: Option<f64>,
    /// Pegged-to-benchmark orders: the amount the reference contract needs to move to adjust the pegged order.
    pub reference_change_amount: Option<f64>,
    /// Pegged-to-benchmark orders: the exchange against which we want to observe the reference contract.
    pub reference_exchange: String,
    /// Adjusted Stop orders: the type the order becomes when `trigger_price` is penetrated;
    /// `None` for an order without an adjustment. TWS echoes an unset value as the string
    /// `"None"`, which decodes to `None` (`docs/wire-facts/orders.md`).
    #[serde(default, deserialize_with = "order_type::deserialize_optional_order_type")]
    pub adjusted_order_type: Option<OrderType>,
    /// Adjusted Stop orders: specifies the trigger price to execute.
    pub trigger_price: Option<f64>,
    /// Adjusted Stop orders: specifies the price offset for the stop to move in increments.
    pub limit_price_offset: Option<f64>,
    /// Adjusted Stop orders: specifies the stop price of the adjusted (STP) parent.
    pub adjusted_stop_price: Option<f64>,
    /// Adjusted Stop orders: specifies the stop limit price of the adjusted (STPL LMT) parent.
    pub adjusted_stop_limit_price: Option<f64>,
    /// Adjusted Stop orders: specifies the trailing amount of the adjusted (TRAIL) parent.
    pub adjusted_trailing_amount: Option<f64>,
    /// Adjusted Stop orders: whether [`adjusted_trailing_amount`](Self::adjusted_trailing_amount)
    /// is an amount or a percentage. See [`AdjustableTrailingUnit`]. An echo without the field decodes
    /// to `Amount`.
    pub adjustable_trailing_unit: AdjustableTrailingUnit,
    /// Conditions determining when the order will be activated or canceled.
    pub conditions: Vec<OrderCondition>,
    /// Indicates whether or not conditions will also be valid outside Regular Trading Hours.
    pub conditions_ignore_rth: bool,
    /// Conditions can determine if an order should become active or canceled.
    pub conditions_cancel_order: bool,
    /// Indicates whether or not conditions will also be valid during the OVERNIGHT trading session.
    /// Takes effect with [`include_overnight`](Self::include_overnight). Requires server version 226.
    /// A paper account drew 10371 for it on a US stock, with or without `include_overnight`
    /// (live: 2026-12-01, server 226; `docs/wire-facts/orders.md`).
    /// IBKR deprecates it upstream in favor of
    /// [`conditions_include_early`](Self::conditions_include_early).
    pub conditions_include_overnight: bool,
    /// Evaluates order conditions during the EARLY pre-session. Requires server version 228; on
    /// an older server, `submit_order` returns [`Error::ServerVersion`](crate::Error::ServerVersion)
    /// without sending.
    pub conditions_include_early: bool,
    /// Define the Soft Dollar Tier used for the order. Only provided for registered professional advisors and hedge and mutual funds.
    ///
    /// The default, a tier with all three strings empty ([`SoftDollarTier::is_unset`]), means no
    /// tier: a request leaves it out, and an order TWS reports without one reads as the default.
    /// IB's C# client also defaults it to empty strings.
    pub soft_dollar_tier: SoftDollarTier,
    /// Set to true to create tickets from API orders when TWS is used as an OMS.
    pub is_oms_container: bool,
    /// Set to true to convert order of type 'Primary Peg' to 'D-Peg'.
    pub discretionary_up_to_limit_price: bool,
    /// Specifies whether to use Price Management Algo. CTCI users only. `None` leaves the TWS
    /// default in place; `Some(false)` turns it off explicitly. Open-order reports carry
    /// `Some(false)` when it was sent as `None` (live: 2026-11-05, server 226;
    /// `docs/wire-facts/orders.md`).
    pub use_price_mgmt_algo: Option<bool>,
    /// Indicates the duration of the order in seconds.
    pub duration: Option<i32>,
    /// Value must be positive, and it is number of seconds that SMART order would be parked for at IBKRATS before being routed to exchange.
    pub post_to_ats: Option<i32>,
    /// Customer account information for completed orders.
    pub customer_account: String,
    /// Indicates if this is a professional customer order.
    pub professional_customer: bool,
    /// Accrued interest for bond orders.
    pub bond_accrued_interest: String,
    /// Include overnight trading. IBKR deprecates it upstream in favor of
    /// [`include_early`](Self::include_early).
    pub include_overnight: bool,
    /// Lets the order fill during extended trading hours and the EARLY pre-session. IBKR documents
    /// it for orders sent to `SMART`; behavior on other routes is unverified. Requires server
    /// version 228; on an older server, `submit_order` returns
    /// [`Error::ServerVersion`](crate::Error::ServerVersion) without sending.
    pub include_early: bool,
    /// Manual order indicator.
    pub manual_order_indicator: Option<i32>,
    /// Identifies the submitter of the order.
    pub submitter: String,
}

impl Default for Order {
    fn default() -> Self {
        Self {
            order_id: 0,
            solicited: false,
            client_id: 0,
            perm_id: 0,
            action: Action::Buy,
            total_quantity: 0.0,
            order_type: None,
            limit_price: None,
            aux_price: None,
            tif: TimeInForce::Day,
            oca_group: "".to_owned(),
            oca_type: OcaType::None,
            order_ref: "".to_owned(),
            transmit: true,
            deactivate: false,
            post_only: false,
            allow_pre_open: false,
            ignore_open_auction: false,
            parent_id: None,
            preset_stop_loss_order_id: None,
            preset_profit_taker_order_id: None,
            block_order: false,
            sweep_to_fill: false,
            display_size: Some(0),
            trigger_method: conditions::TriggerMethod::Default,
            outside_rth: false,
            hidden: false,
            good_after_time: "".to_owned(),
            good_till_date: "".to_owned(),
            override_percentage_constraints: false,
            rule_80_a: None,
            all_or_none: false,
            min_qty: None,
            percent_offset: None,
            trail_stop_price: None,
            trailing_percent: None,
            fa_group: "".to_owned(),
            fa_method: "".to_owned(),
            fa_percentage: "".to_owned(),
            open_close: None,
            origin: OrderOrigin::Customer,
            short_sale_slot: ShortSaleSlot::None,
            exempt_code: -1,
            discretionary_amt: 0.0,
            opt_out_smart_routing: false,
            starting_price: None,
            stock_ref_price: None,
            delta: None,
            stock_range_lower: None,
            stock_range_upper: None,
            volatility: None,
            volatility_type: None,
            continuous_update: false,
            reference_price_type: None,
            delta_neutral: None,
            scale_init_level_size: None,
            scale_subs_level_size: None,
            scale_price_increment: None,
            scale_price_adjust_value: None,
            scale_price_adjust_interval: None,
            scale_profit_offset: None,
            scale_auto_reset: false,
            scale_init_position: None,
            scale_init_fill_qty: None,
            scale_random_percent: false,
            hedge_type: "".to_owned(),
            hedge_param: "".to_owned(),
            hedge_max_size: None,
            account: "".to_owned(),
            settling_firm: "".to_owned(),
            clearing_account: "".to_owned(),
            clearing_intent: "".to_owned(),
            algo_strategy: "".to_owned(),
            algo_params: vec![],
            what_if: false,
            what_if_type: None,
            algo_id: "".to_owned(),
            not_held: false,
            smart_combo_routing_params: vec![],
            order_combo_legs: vec![],
            order_misc_options: vec![],
            active_start_time: "".to_owned(),
            active_stop_time: "".to_owned(),
            scale_table: "".to_owned(),
            model_code: "".to_owned(),
            ext_operator: "".to_owned(),
            cash_qty: None,
            mifid2_decision_maker: "".to_owned(),
            mifid2_decision_algo: "".to_owned(),
            mifid2_execution_trader: "".to_owned(),
            mifid2_execution_algo: "".to_owned(),
            dont_use_auto_price_for_hedge: false,
            auto_cancel_date: "".to_owned(),
            filled_quantity: 0.0,
            ref_futures_contract_id: None,
            auto_cancel_parent: false,
            shareholder: "".to_owned(),
            imbalance_only: false,
            route_marketable_to_bbo: None,
            seek_price_improvement: None,
            parent_perm_id: None,
            advanced_error_override: "".to_owned(),
            manual_order_time: "".to_owned(),
            min_trade_qty: None,
            min_compete_size: None,
            compete_against_best_offset: None,
            mid_offset_at_whole: None,
            mid_offset_at_half: None,
            randomize_size: false,
            randomize_price: false,
            reference_contract_id: None,
            is_pegged_change_amount_decrease: false,
            pegged_change_amount: Some(0.0),
            reference_change_amount: Some(0.0),
            reference_exchange: "".to_owned(),
            adjusted_order_type: None,
            trigger_price: None,
            limit_price_offset: None,
            adjusted_stop_price: None,
            adjusted_stop_limit_price: None,
            adjusted_trailing_amount: None,
            adjustable_trailing_unit: AdjustableTrailingUnit::Amount,
            conditions: vec![],
            conditions_ignore_rth: false,
            conditions_cancel_order: false,
            conditions_include_overnight: false,
            conditions_include_early: false,
            soft_dollar_tier: SoftDollarTier::default(),
            is_oms_container: false,
            discretionary_up_to_limit_price: false,
            use_price_mgmt_algo: None,
            duration: None,
            post_to_ats: None,
            customer_account: String::new(),
            professional_customer: false,
            bond_accrued_interest: String::new(),
            include_overnight: false,
            include_early: false,
            manual_order_indicator: None,
            submitter: String::new(),
        }
    }
}

impl Order {
    /// Returns `true` if the order has a [`delta_neutral`](Self::delta_neutral) hedge.
    pub fn is_delta_neutral(&self) -> bool {
        self.delta_neutral.is_some()
    }

    /// Returns `true` if scale order parameters are configured.
    pub fn is_scale_order(&self) -> bool {
        match self.scale_price_increment {
            Some(price_increment) => price_increment > 0.0,
            _ => false,
        }
    }

    /// The trail of a `TRAIL` or `TRAIL LIMIT` order, read from the fields that
    /// [`OrderBuilder::trailing_stop`] and [`OrderBuilder::trailing_stop_limit`] set: the inverse
    /// of their [`TrailBy`](builder::TrailBy) and limit offset. [`TrailLimit::Price`] has no
    /// builder counterpart; it reads an order placed with a raw `limit_price`.
    ///
    /// `None` for any other order type, including codes this crate parses as
    /// [`OrderType::Unknown`] such as `TRAIL LIT` and `TRAIL MIT`, and for a trailing
    /// order with neither a [`trailing_percent`](Self::trailing_percent) nor an
    /// [`aux_price`](Self::aux_price). The order type decides: TWS echoes a `trail_stop_price` on
    /// some plain limit orders too. When both trail fields are set, the percent wins.
    ///
    /// On an order TWS sends back, `stop_price` is TWS's current stop, not the one placed: it
    /// moves with the market, for trails by amount and by percent. A `TRAIL LIMIT` placed with
    /// an absolute limit price reads as [`TrailLimit::Price`] on the first echo; once the stop
    /// trails, TWS echoes it as an offset, so it reads as [`TrailLimit::Offset`] (live:
    /// 2026-11-23 and 2026-12-03, paper EUR.USD; see
    /// `docs/wire-facts/orders.md#trailing-order-echo`).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::TrailBy;
    /// use ibapi::orders::{Order, TrailLimit, Trailing};
    ///
    /// let order = Order::builder().sell(100).trailing_stop_limit(TrailBy::Percent(1.5), 148.0, 0.5).build()?;
    /// assert_eq!(
    ///     order.trailing(),
    ///     Some(Trailing { trail: TrailBy::Percent(1.5), stop_price: Some(148.0), limit: Some(TrailLimit::Offset(0.5)) })
    /// );
    ///
    /// let limit = Order::builder().buy(100).limit(150.0).build()?;
    /// assert_eq!(limit.trailing(), None);
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn trailing(&self) -> Option<Trailing> {
        let limit = match self.order_type {
            Some(OrderType::TrailingStop) => None,
            Some(OrderType::TrailingStopLimit) => self.trail_limit(),
            _ => return None,
        };
        let trail = match (self.trailing_percent, self.aux_price) {
            (Some(percent), _) => builder::TrailBy::Percent(percent),
            (None, Some(amount)) => builder::TrailBy::Amount(amount),
            (None, None) => return None,
        };
        Some(Trailing {
            trail,
            stop_price: self.trail_stop_price,
            limit,
        })
    }

    /// A `TRAIL LIMIT`'s limit. The offset wins: once the stop trails, TWS echoes the offset
    /// and the current limit (stop less offset) in `limit_price`. A `limit_price` of 0 is TWS's
    /// echo for no limit price, not a limit at 0.
    fn trail_limit(&self) -> Option<TrailLimit> {
        match (self.limit_price_offset, self.limit_price) {
            (Some(offset), _) => Some(TrailLimit::Offset(offset)),
            (None, Some(price)) if price != 0.0 => Some(TrailLimit::Price(price)),
            _ => None,
        }
    }
}

/// The trail of a `TRAIL` or `TRAIL LIMIT` order, from [`Order::trailing`].
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Trailing {
    /// How far the stop trails the market: [`Order::aux_price`] as an amount, or
    /// [`Order::trailing_percent`] as a percentage.
    pub trail: builder::TrailBy,
    /// The stop price, [`Order::trail_stop_price`].
    pub stop_price: Option<f64>,
    /// A `TRAIL LIMIT`'s limit. `None` for a `TRAIL`, or for a `TRAIL LIMIT` echoed with neither
    /// an offset nor a nonzero limit price.
    pub limit: Option<TrailLimit>,
}

/// The limit of a `TRAIL LIMIT` order. TWS takes one or the other: an order with both draws
/// error 321 "You must specify one value: limit price or limit price offset value" (live:
/// 2026-12-03, paper EUR.USD).
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum TrailLimit {
    /// The limit's offset from the stop, [`Order::limit_price_offset`]: the limit trails with
    /// the stop.
    Offset(f64),
    /// An absolute limit price, [`Order::limit_price`].
    Price(f64),
}

/// Identifies the side.
/// Generally available values are BUY and SELL.
/// Additionally, SSHORT and SLONG are available in some institutional-accounts only.
/// For general account types, a SELL order will be able to enter a short position automatically if the order quantity is larger than your current long position.
/// SSHORT is only supported for institutional account configured with Long/Short account segments or clearing with a separate account.
/// SLONG is available in specially-configured institutional accounts to indicate that long position not yet delivered is being sold.
#[derive(Clone, Debug, Default, PartialEq, Eq, Copy)]
pub enum Action {
    #[default]
    /// Buy-side order.
    Buy,
    /// Sell-side order.
    Sell,
    /// SSHORT is only supported for institutional account configured with Long/Short account segments or clearing with a separate account.
    SellShort,
    /// SLONG is available in specially-configured institutional accounts to indicate that long position not yet delivered is being sold.
    SellLong,
}

impl Action {
    /// The side that closes a position this action opened: [`Sell`](Action::Sell) for
    /// [`Buy`](Action::Buy), and `Buy` for any of the three sells.
    ///
    /// The order actions are `BUY`, `SELL`, `SSHORT` and `SLONG`: there is one buy.
    /// [`SellShort`](Action::SellShort) and [`SellLong`](Action::SellLong) are sells that also
    /// state the kind of sale, so a short or long sale is closed by `Buy`. Bracket and attached
    /// stop children take their side from this.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::Action;
    ///
    /// assert_eq!(Action::Buy.closing_action(), Action::Sell);
    /// // A short sale is covered by a buy.
    /// assert_eq!(Action::SellShort.closing_action(), Action::Buy);
    /// ```
    pub fn closing_action(self) -> Action {
        match self {
            Action::Buy => Action::Sell,
            Action::Sell | Action::SellShort | Action::SellLong => Action::Buy,
        }
    }

    /// Swap buy and sell, and [`SellShort`](Action::SellShort) and
    /// [`SellLong`](Action::SellLong) with each other.
    ///
    /// `SellShort` maps to `SellLong`, a sale, so this is not the side that closes a short sale;
    /// use [`closing_action`](Action::closing_action).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::Action;
    ///
    /// # #[allow(deprecated)]
    /// # {
    /// assert_eq!(Action::Buy.reverse(), Action::Sell);
    /// assert_eq!(Action::SellShort.reverse(), Action::SellLong);
    /// # }
    /// ```
    #[deprecated(since = "6.3.0", note = "maps SellShort to SellLong, not the closing side; use `closing_action`")]
    pub fn reverse(self) -> Action {
        match self {
            Action::Buy => Action::Sell,
            Action::Sell => Action::Buy,
            Action::SellShort => Action::SellLong,
            Action::SellLong => Action::SellShort,
        }
    }

    /// Return the TWS wire string (`"BUY"`, `"SELL"`, `"SSHORT"`, `"SLONG"`).
    pub fn as_str(&self) -> &'static str {
        match self {
            Action::Buy => "BUY",
            Action::Sell => "SELL",
            Action::SellShort => "SSHORT",
            Action::SellLong => "SLONG",
        }
    }

    fn from_wire(s: &str) -> Option<Self> {
        match s {
            "BUY" => Some(Self::Buy),
            "SELL" => Some(Self::Sell),
            "SSHORT" => Some(Self::SellShort),
            "SLONG" => Some(Self::SellLong),
            _ => None,
        }
    }
}

// Closed on purpose: the four sides are fixed by account type, not a
// growing vocabulary, and `Unknown(String)` would cost `Copy` on a type the
// builder and validation paths pass by value. An unrecognized side on an
// inbound order fails that decode with `Error::Parse`.
impl_wire_enum!(Action {
    Buy,
    Sell,
    SellShort,
    SellLong
});

/// The lifecycle state of an order, as reported by TWS.
///
/// See the [IB OrderStatus reference](https://www.interactivebrokers.com/docs/tws-api/doc/order-management/order-status/understanding-order-status-message).
///
/// Default is [`OrderStatusKind::Submitted`] to match the [`Action`] enum's
/// pragmatic default; [`OrderStatus::default`] callers should overwrite it
/// before reading.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum OrderStatusKind {
    /// Order has not yet been sent to the IB server, e.g. while waiting for a
    /// security definition lookup. Uncommon in practice.
    ApiPending,
    /// Order has been transmitted to the destination but no acknowledgment has
    /// been received yet.
    PendingSubmit,
    /// A cancellation request has been sent but the destination has not yet
    /// confirmed it. Cancellation is not guaranteed at this point.
    PendingCancel,
    /// A simulated order type has been accepted by the IB system and is held
    /// pending its election criteria; once met, it is transmitted to the
    /// destination.
    PreSubmitted,
    /// Order has been accepted by the system and is working at the
    /// destination.
    #[default]
    Submitted,
    /// API client requested cancellation after submission but before
    /// acknowledgment, producing this transitional state.
    ApiCancelled,
    /// Destination has confirmed the order is fully cancelled. Terminal.
    /// May also occur if IB or the destination unexpectedly rejects the
    /// order.
    Cancelled,
    /// Order has been completely filled. Terminal.
    /// (Market orders may not always trigger this state.)
    Filled,
    /// Order was received but is no longer active because it was rejected or
    /// cancelled. Terminal.
    Inactive,
    /// Status string not modeled by this version of the API. Carries the raw
    /// wire value so callers can log, store, or act on it. Neither
    /// [`is_active`](Self::is_active) nor [`is_terminal`](Self::is_terminal).
    /// Matching is exact and case-sensitive, so a case-variant of a known
    /// status also lands here rather than being silently coerced. See
    /// `docs/migration-4.0.md` §9.
    Unknown(String),
}

impl OrderStatusKind {
    /// Return the canonical wire string for this status — for
    /// [`Unknown`](Self::Unknown), the raw value as received.
    pub fn as_str(&self) -> &str {
        match self {
            OrderStatusKind::ApiPending => "ApiPending",
            OrderStatusKind::PendingSubmit => "PendingSubmit",
            OrderStatusKind::PendingCancel => "PendingCancel",
            OrderStatusKind::PreSubmitted => "PreSubmitted",
            OrderStatusKind::Submitted => "Submitted",
            OrderStatusKind::ApiCancelled => "ApiCancelled",
            OrderStatusKind::Cancelled => "Cancelled",
            OrderStatusKind::Filled => "Filled",
            OrderStatusKind::Inactive => "Inactive",
            OrderStatusKind::Unknown(raw) => raw,
        }
    }

    fn from_wire(s: &str) -> Option<Self> {
        match s {
            "ApiPending" => Some(Self::ApiPending),
            "PendingSubmit" => Some(Self::PendingSubmit),
            "PendingCancel" => Some(Self::PendingCancel),
            "PreSubmitted" => Some(Self::PreSubmitted),
            "Submitted" => Some(Self::Submitted),
            "ApiCancelled" => Some(Self::ApiCancelled),
            "Cancelled" => Some(Self::Cancelled),
            "Filled" => Some(Self::Filled),
            "Inactive" => Some(Self::Inactive),
            _ => None,
        }
    }

    /// Order is still working in the market: `PreSubmitted`, `PendingSubmit`,
    /// `PendingCancel`, `Submitted`.
    ///
    /// Note that [`is_active`](Self::is_active) and
    /// [`is_terminal`](Self::is_terminal) do not partition the variants —
    /// `ApiPending` and `Unknown` are neither, so do not assume
    /// `!is_active() ⇒ is_terminal()`.
    pub fn is_active(&self) -> bool {
        matches!(self, Self::PreSubmitted | Self::PendingSubmit | Self::PendingCancel | Self::Submitted)
    }

    /// Order has reached a final state: `Filled`, `Cancelled`, `ApiCancelled`,
    /// `Inactive`.
    pub fn is_terminal(&self) -> bool {
        matches!(self, Self::Filled | Self::Cancelled | Self::ApiCancelled | Self::Inactive)
    }
}

// Serde and utoipa use the wire string; see `impl_wire_enum!`.
impl_wire_enum!(OrderStatusKind, fallback Unknown);

/// Time in force specifies how long an order remains active.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum TimeInForce {
    /// Valid for the day only.
    #[default]
    Day,
    /// Good until canceled. The order will continue to work within the system and in the marketplace
    /// until it executes or is canceled. GTC orders will be automatically cancelled under certain conditions.
    GoodTillCanceled,
    /// Immediate or Cancel. Any portion that is not filled as soon as it becomes available in the
    /// market is canceled.
    ImmediateOrCancel,
    /// Good until Date. It will remain working within the system and in the marketplace until it
    /// executes or until the close of the market on the date specified.
    GoodTillDate,
    /// Market-on-open (MOO) or limit-on-open (LOO) order.
    OnOpen,
    /// Fill-or-Kill. If the entire order does not execute as soon as it becomes available, the entire
    /// order is canceled.
    FillOrKill,
    /// Day until Canceled.
    DayTillCanceled,
    /// Auction - for auction orders.
    Auction,
    /// Good until Crossing (GTX).
    GoodTillCrossing,
    /// Minutes: the order is cancelled after a few minutes if it has not filled. IB uses it for
    /// cryptocurrency limit orders on PAXOS, which it cancels after 5 minutes; a crypto BUY order
    /// must be `Minutes` or [`ImmediateOrCancel`](Self::ImmediateOrCancel). The wire text is
    /// `Minutes`.
    Minutes,
    /// Time-in-force string not modeled by this version of the API. Carries the
    /// raw wire value so callers can log, store, or act on it, rather than
    /// having an unrecognized value silently decode as [`Day`](Self::Day).
    /// Matching is exact and case-sensitive. Sending one back through
    /// [`OrderBuilder::time_in_force`](crate::orders::OrderBuilder::time_in_force)
    /// or `Order.tif` puts the raw string on the wire unchanged, so an order
    /// read from TWS round-trips. See `docs/migration-4.0.md` §13.
    Unknown(String),
}

impl TimeInForce {
    /// Return the TWS wire string for this time-in-force — for
    /// [`Unknown`](Self::Unknown), the raw value as received.
    pub fn as_str(&self) -> &str {
        match self {
            TimeInForce::Day => "DAY",
            TimeInForce::GoodTillCanceled => "GTC",
            TimeInForce::ImmediateOrCancel => "IOC",
            TimeInForce::GoodTillDate => "GTD",
            TimeInForce::OnOpen => "OPG",
            TimeInForce::FillOrKill => "FOK",
            TimeInForce::DayTillCanceled => "DTC",
            TimeInForce::Auction => "AUC",
            TimeInForce::GoodTillCrossing => "GTX",
            TimeInForce::Minutes => "Minutes",
            TimeInForce::Unknown(raw) => raw,
        }
    }

    fn from_wire(s: &str) -> Option<Self> {
        match s {
            "DAY" => Some(TimeInForce::Day),
            "GTC" => Some(TimeInForce::GoodTillCanceled),
            "IOC" => Some(TimeInForce::ImmediateOrCancel),
            "GTD" => Some(TimeInForce::GoodTillDate),
            "OPG" => Some(TimeInForce::OnOpen),
            "FOK" => Some(TimeInForce::FillOrKill),
            "DTC" => Some(TimeInForce::DayTillCanceled),
            "AUC" => Some(TimeInForce::Auction),
            "GTX" => Some(TimeInForce::GoodTillCrossing),
            "Minutes" => Some(TimeInForce::Minutes),
            _ => None,
        }
    }
}

// Serde and utoipa use the wire string; see `impl_wire_enum!`.
impl_wire_enum!(TimeInForce, fallback Unknown);

impl From<String> for TimeInForce {
    fn from(value: String) -> Self {
        Self::from(value.as_str())
    }
}

// Infallible, unlike the `FromStr` the macro generates: the empty string has
// nowhere to go but `Unknown("")`, which `some_str` in the proto encoder then
// omits from the wire exactly as `EClientUtils` does upstream. Callers that
// need the empty case rejected should use `FromStr`.
impl From<&str> for TimeInForce {
    fn from(value: &str) -> Self {
        Self::from_wire(value).unwrap_or_else(|| TimeInForce::Unknown(value.to_string()))
    }
}

/// Tells how to handle remaining orders in an OCA group when one order or part of an order executes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OcaType {
    /// Not part of OCA group. Wire code `0`, left off the wire. Only valid with an empty
    /// [`Order::oca_group`]: an order sent with a group and this type is
    /// [`Error::Validation`](crate::Error::Validation), since TWS echoes the pair as
    /// [`ReduceWithoutBlock`](OcaType::ReduceWithoutBlock).
    #[default]
    None,
    /// Cancel all remaining orders with block (overfill protection - only one order routed at a time). Wire code `1`.
    CancelWithBlock,
    /// Proportionally reduce remaining orders with block. Wire code `2`.
    ReduceWithBlock,
    /// Proportionally reduce remaining orders without block. Wire code `3`.
    ReduceWithoutBlock,
    /// OCA type code not modeled by this version of the API.
    Unknown(i32),
}

impl_wire_code!(OcaType {
    None = 0,
    CancelWithBlock = 1,
    ReduceWithBlock = 2,
    ReduceWithoutBlock = 3,
});

/// The unit of an adjusted trailing stop's [`Order::adjusted_trailing_amount`].
/// [`attach_adjustable_stop`](crate::orders::order_builder::attach_adjustable_stop) sets it from the builder's
/// [`TrailBy`](crate::orders::builder::TrailBy) (`AdjustTo::Trail`); plain trailing stops use
/// [`Order::aux_price`] / [`Order::trailing_percent`] instead.
///
/// IB's `Order` reference gives `1` for a percentage; TWS rejects `1` with error 201 and takes
/// `100` (live 2026-10-04, paper; `docs/wire-facts/orders.md#adjustable_trailing_unit`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AdjustableTrailingUnit {
    /// A price amount. Wire code `0`. The encoder sends no code for it; TWS accepted such an
    /// order and echoed `0`.
    #[default]
    Amount,
    /// A percentage. Wire code `100`.
    Percent,
    /// Trailing unit code not modeled by this version of the API.
    Unknown(i32),
}

impl_wire_code!(AdjustableTrailingUnit {
    Amount = 0,
    Percent = 100,
});

/// The order's origin. Identifies the type of customer from which the order originated.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OrderOrigin {
    /// Customer order. Wire code `0`.
    #[default]
    Customer,
    /// Firm order (institutional customers only). Wire code `1`.
    Firm,
    /// Origin code not modeled by this version of the API.
    Unknown(i32),
}

impl_wire_code!(OrderOrigin {
    Customer = 0,
    Firm = 1,
});

/// Where the shares of an institutional short sale come from, and for a third party, which one.
///
/// On the wire this is two fields: a slot code and a designated location. The location only
/// means something with [`ThirdParty`](Self::ThirdParty), so only that variant (and
/// [`Unknown`](Self::Unknown)) carries it. On decode, a location TWS sends with any other slot
/// is dropped. [`HedgeShortSale`] is the same shape plus a "not a short sale" case, for the
/// delta-neutral hedge.
///
/// Institutional accounts only. On a non-institutional paper account TWS accepted a `Sell`
/// order with any slot and echoed it cleared (slot `0`, no location), and rejected a `Sell`
/// combo leg with any slot but [`None`](Self::None) with 321 ("Not an institutional account, or an away clearing
/// order"); live 2026-12-01, `docs/wire-facts/orders.md#short-sale-slot-and-designated-location`.
///
/// # Examples
///
/// ```
/// use ibapi::orders::{order_builder, Action, ShortSaleSlot};
///
/// let mut order = order_builder::limit_order(Action::Sell, 100.0, 150.0);
/// order.short_sale_slot = ShortSaleSlot::ThirdParty {
///     designated_location: "ABC SECURITIES".into(),
/// };
/// ```
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShortSaleSlot {
    /// No slot given. Wire code `0`, sent as no value.
    #[default]
    None,
    /// The clearing broker holds the shares. Wire code `1`.
    Broker,
    /// The shares are delivered from a third party. Wire code `2`.
    ThirdParty {
        /// Identifies the third party the shares come from.
        designated_location: String,
    },
    /// A slot code this version of the API does not model: a code outside 0–2. A modeled code
    /// decodes to its named variant, so construct this only for a code outside 0–2.
    Unknown {
        /// The slot's wire code.
        slot: i32,
        /// The designated location, as sent.
        designated_location: String,
    },
}

impl ShortSaleSlot {
    /// Wire code of [`None`](Self::None).
    pub(crate) const NONE_CODE: i32 = 0;
    /// Wire code of [`Broker`](Self::Broker).
    pub(crate) const BROKER_CODE: i32 = 1;
    /// Wire code of [`ThirdParty`](Self::ThirdParty).
    pub(crate) const THIRD_PARTY_CODE: i32 = 2;

    /// The two wire fields: slot code, designated location.
    pub(crate) fn to_wire(&self) -> (i32, &str) {
        match self {
            ShortSaleSlot::None => (Self::NONE_CODE, ""),
            ShortSaleSlot::Broker => (Self::BROKER_CODE, ""),
            ShortSaleSlot::ThirdParty { designated_location } => (Self::THIRD_PARTY_CODE, designated_location),
            ShortSaleSlot::Unknown { slot, designated_location } => (*slot, designated_location),
        }
    }

    /// Reads the two wire fields. A location sent with slot `None` or `Broker` is dropped.
    pub(crate) fn from_wire(slot: i32, designated_location: String) -> Self {
        match slot {
            Self::NONE_CODE => ShortSaleSlot::None,
            Self::BROKER_CODE => ShortSaleSlot::Broker,
            Self::THIRD_PARTY_CODE => ShortSaleSlot::ThirdParty { designated_location },
            slot => ShortSaleSlot::Unknown { slot, designated_location },
        }
    }
}

/// Volatility type for VOL orders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VolatilityType {
    /// Daily volatility. Wire code `1`.
    Daily,
    /// Annual volatility. Wire code `2`.
    Annual,
    /// Volatility type code not modeled by this version of the API.
    Unknown(i32),
}

impl_wire_code!(VolatilityType {
    Daily = 1,
    Annual = 2,
});

/// Reference price type for VOL orders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReferencePriceType {
    /// Average of National Best Bid/Offer. Wire code `1`.
    AverageOfNBBO,
    /// NBB or NBO depending on action and right. Wire code `2`.
    NBBO,
    /// Reference price type code not modeled by this version of the API.
    Unknown(i32),
}

impl_wire_code!(ReferencePriceType {
    AverageOfNBBO = 1,
    NBBO = 2,
});

/// What a what-if order checks ([`Order::what_if_type`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WhatIfType {
    /// Full order check. Wire code `0`.
    FullOrderCheck,
    /// Check the margin requirements of the order. Wire code `1`.
    MarginRequirements,
    /// What-if type code not modeled by this version of the API (IB documents the
    /// rest as internal use only).
    Unknown(i32),
}

impl_wire_code!(WhatIfType {
    FullOrderCheck = 0,
    MarginRequirements = 1,
});

/// NYSE Rule 80A designations for institutional trading.
#[derive(Clone, Debug, PartialEq)]
pub enum Rule80A {
    /// Individual customer.
    Individual,
    /// Agency transaction.
    Agency,
    /// Agent for other member.
    AgentOtherMember,
    /// Individual principal transaction in agency cross.
    IndividualPTIA,
    /// Agency principal transaction in agency cross.
    AgencyPTIA,
    /// Agent for other member principal transaction in agency cross.
    AgentOtherMemberPTIA,
    /// Individual principal transaction.
    IndividualPT,
    /// Agency principal transaction.
    AgencyPT,
    /// Agent for other member principal transaction.
    AgentOtherMemberPT,
    /// Rule 80A code not modeled by this version of the API. Carries the raw
    /// wire value as received on an inbound order; sent back unchanged.
    Unknown(String),
}

impl Rule80A {
    /// Return the TWS wire code (`"I"`, `"A"`, ...) — for
    /// [`Unknown`](Self::Unknown), the raw value as received.
    pub fn as_str(&self) -> &str {
        match self {
            Rule80A::Individual => "I",
            Rule80A::Agency => "A",
            Rule80A::AgentOtherMember => "W",
            Rule80A::IndividualPTIA => "J",
            Rule80A::AgencyPTIA => "U",
            Rule80A::AgentOtherMemberPTIA => "M",
            Rule80A::IndividualPT => "K",
            Rule80A::AgencyPT => "Y",
            Rule80A::AgentOtherMemberPT => "N",
            Rule80A::Unknown(raw) => raw,
        }
    }

    fn from_wire(s: &str) -> Option<Self> {
        match s {
            "I" => Some(Rule80A::Individual),
            "A" => Some(Rule80A::Agency),
            "W" => Some(Rule80A::AgentOtherMember),
            "J" => Some(Rule80A::IndividualPTIA),
            "U" => Some(Rule80A::AgencyPTIA),
            "M" => Some(Rule80A::AgentOtherMemberPTIA),
            "K" => Some(Rule80A::IndividualPT),
            "Y" => Some(Rule80A::AgencyPT),
            "N" => Some(Rule80A::AgentOtherMemberPT),
            _ => None,
        }
    }
}

// Open: an optional field on inbound OpenOrder frames whose code letters are
// assigned by the exchange, not by this crate.
impl_wire_enum!(Rule80A, fallback Unknown);

/// Represents the price component of a combo leg order.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OrderComboLeg {
    /// The price for this combo leg.
    pub price: Option<f64>,
}

/// Order condition types for conditional orders.
///
/// Each variant wraps a specific condition type that defines when the order
/// should be activated or canceled based on market conditions.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum OrderCondition {
    /// Price-based condition that triggers when a contract reaches a specified price.
    Price(PriceCondition),
    /// Time-based condition that triggers at a specified time.
    Time(TimeCondition),
    /// Margin-based condition that triggers when margin cushion percentage changes.
    Margin(MarginCondition),
    /// Execution-based condition that triggers when a specific contract is executed.
    Execution(ExecutionCondition),
    /// Volume-based condition that triggers when a contract reaches a specified volume.
    Volume(VolumeCondition),
    /// Percent change condition that triggers when a contract's price changes by a specified percentage.
    PercentChange(PercentChangeCondition),
    /// A condition type this crate does not model, preserved so it round-trips unchanged.
    Unknown(UnknownCondition),
}

impl OrderCondition {
    /// Returns the condition type discriminator as used by the TWS API.
    pub fn condition_type(&self) -> i32 {
        match self {
            Self::Price(_) => 1,
            Self::Time(_) => 3,
            Self::Margin(_) => 4,
            Self::Execution(_) => 5,
            Self::Volume(_) => 6,
            Self::PercentChange(_) => 7,
            Self::Unknown(c) => c.condition_type,
        }
    }

    /// Returns whether this is a conjunction (AND) condition.
    pub fn is_conjunction(&self) -> bool {
        match self {
            Self::Price(c) => c.is_conjunction,
            Self::Time(c) => c.is_conjunction,
            Self::Margin(c) => c.is_conjunction,
            Self::Execution(c) => c.is_conjunction,
            Self::Volume(c) => c.is_conjunction,
            Self::PercentChange(c) => c.is_conjunction,
            Self::Unknown(c) => c.is_conjunction,
        }
    }
}

/// Stores Soft Dollar Tier information.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SoftDollarTier {
    /// Soft dollar tier name.
    pub name: String,
    /// Tier identifier value.
    pub value: String,
    /// User-friendly display name.
    pub display_name: String,
}

impl SoftDollarTier {
    /// Returns `true` when all three strings are empty: the [`Default`] tier, which
    /// [`Order::soft_dollar_tier`] uses to mean "no tier".
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::{Order, SoftDollarTier};
    ///
    /// let order = Order::default();
    /// assert!(order.soft_dollar_tier.is_unset());
    ///
    /// let tier = SoftDollarTier { name: "IB".into(), value: "1".into(), display_name: "Tier 1".into() };
    /// assert!(!tier.is_unset());
    /// ```
    pub fn is_unset(&self) -> bool {
        *self == Self::default()
    }
}

/// Contains order information including the order, contract, and order state.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OrderData {
    /// The order's Contract.
    pub contract: Contract,
    /// The order. Its `order_id` is per API client: pair it with `order.client_id` to
    /// identify an order across clients.
    pub order: Order,
    /// The order's OrderState
    pub order_state: OrderState,
}

/// A completed (terminal-state) order, as [`completed_orders`](crate::Client::completed_orders)
/// returns it.
///
/// It has the fields of an [`OrderData`], but TWS fills them differently, so it is its own
/// type. `order.total_quantity` is the quantity left unfilled, not the size ordered: `0` once
/// filled. The size ordered is `total_quantity + filled_quantity`. `order.order_id` can be
/// `0`; `order.perm_id` identifies the order.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CompletedOrder {
    /// The order's Contract.
    pub contract: Contract,
    /// The order. Its `total_quantity` is the quantity left unfilled.
    pub order: Order,
    /// The order's final OrderState.
    pub order_state: OrderState,
}

impl CompletedOrder {
    /// The order's [`OrderStatus`], with `filled` and `remaining` set from the record.
    ///
    /// `remaining` is `order.total_quantity` as is: `0` once filled, `400` for a 1000-share
    /// order cancelled after 600 filled. The record has no fill prices, so
    /// `average_fill_price` and `last_fill_price` are `None`.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::{CompletedOrder, Order, OrderState, OrderStatusKind};
    ///
    /// // 1000 shares ordered, cancelled after 600 filled.
    /// let completed = CompletedOrder {
    ///     order: Order { total_quantity: 400.0, filled_quantity: 600.0, ..Default::default() },
    ///     order_state: OrderState { status: OrderStatusKind::Cancelled, ..Default::default() },
    ///     ..Default::default()
    /// };
    ///
    /// let status = completed.status();
    /// assert_eq!(status.status, OrderStatusKind::Cancelled);
    /// assert_eq!((status.filled, status.remaining), (600.0, 400.0));
    /// assert_eq!(status.filled + status.remaining, 1000.0);
    /// ```
    pub fn status(&self) -> OrderStatus {
        let order = &self.order;
        OrderStatus {
            order_id: order.order_id,
            status: self.order_state.status.clone(),
            filled: order.filled_quantity,
            remaining: order.total_quantity,
            average_fill_price: None,
            perm_id: order.perm_id,
            parent_id: order.parent_id,
            last_fill_price: None,
            client_id: order.client_id,
            why_held: String::new(),
            market_cap_price: None,
        }
    }
}

/// Provides an active order's current state.
///
/// The fields from [`average_price`](Self::average_price) to
/// [`scale_progress`](Self::scale_progress) came with TWS API 1053.01, with no server-version
/// gate. Paper IB Gateway 226 sent none of them on open, filled, modified, trailing or
/// what-if orders (live: 2026-12-02), so on that server they read `None` or empty.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OrderState {
    /// The order's current status. See [`OrderStatusKind`].
    pub status: OrderStatusKind,
    /// The account's current initial margin.
    pub initial_margin_before: Option<f64>,
    /// The account's current maintenance margin
    pub maintenance_margin_before: Option<f64>,
    /// The account's current equity with loan
    pub equity_with_loan_before: Option<f64>,
    /// The change of the account's initial margin.
    pub initial_margin_change: Option<f64>,
    /// The change of the account's maintenance margin
    pub maintenance_margin_change: Option<f64>,
    /// The change of the account's equity with loan
    pub equity_with_loan_change: Option<f64>,
    /// The order's impact on the account's initial margin.
    pub initial_margin_after: Option<f64>,
    /// The order's impact on the account's maintenance margin
    pub maintenance_margin_after: Option<f64>,
    /// Shows the impact the order would have on the account's equity with loan
    pub equity_with_loan_after: Option<f64>,
    /// The order's commissions and fees.
    pub commission_and_fees: Option<f64>,
    /// The lowest possible commissions and fees for the order.
    pub min_commission_and_fees: Option<f64>,
    /// The highest possible commissions and fees for the order.
    pub max_commission_and_fees: Option<f64>,
    /// The currency of the commissions and fees.
    pub commission_and_fees_currency: String,
    /// Margin currency
    pub margin_currency: String,
    /// The account's current initial margin outside RTH
    pub initial_margin_before_outside_rth: Option<f64>,
    /// The account's current maintenance margin outside RTH
    pub maintenance_margin_before_outside_rth: Option<f64>,
    /// The account's current equity with loan outside RTH
    pub equity_with_loan_before_outside_rth: Option<f64>,
    /// The change of the account's initial margin outside RTH
    pub initial_margin_change_outside_rth: Option<f64>,
    /// The change of the account's maintenance margin outside RTH
    pub maintenance_margin_change_outside_rth: Option<f64>,
    /// The change of the account's equity with loan outside RTH
    pub equity_with_loan_change_outside_rth: Option<f64>,
    /// The order's impact on the account's initial margin outside RTH
    pub initial_margin_after_outside_rth: Option<f64>,
    /// The order's impact on the account's maintenance margin outside RTH
    pub maintenance_margin_after_outside_rth: Option<f64>,
    /// Shows the impact the order would have on the account's equity with loan outside RTH
    pub equity_with_loan_after_outside_rth: Option<f64>,
    /// Suggested order size
    pub suggested_size: Option<f64>,
    /// Reject reason
    pub reject_reason: String,
    /// Order allocations
    pub order_allocations: Vec<OrderAllocation>,
    /// If the order is warranted, a descriptive message will be provided.
    pub warning_text: String,
    /// Timestamp when the order completed, passed through unparsed. Rendered like
    /// [`Execution::time`], except the UTC format has no trailing `Z` (`yyyymmdd-HH:MM:SS`).
    /// [`completed_time_utc`](Self::completed_time_utc) returns that form as an instant, and
    /// [`completed_time_parsed`](Self::completed_time_parsed) every rendering.
    pub completed_time: String,
    /// Free-form descriptive status sent at completion (e.g. `"Cancelled by Trader"`,
    /// `"Filled Size: 1"`). For the canonical lifecycle state, use [`status`](Self::status).
    pub completed_status: String,
    // TWS API 1053.01 fields (proto 31-43) start here; see the struct docs.
    /// The order's average fill price. `None` when TWS sends none. See also
    /// [`OrderStatus::average_fill_price`].
    pub average_price: Option<f64>,
    /// The quantity of the order that has been submitted. `None` when TWS sends none.
    pub submitted_quantity: Option<f64>,
    /// The order's current price. `None` when TWS sends none.
    pub current_price: Option<f64>,
    /// The number the broker assigned to the client. Empty when TWS sends none.
    pub broker_to_client_assigned_number: String,
    /// The exchange the order is funded to. Empty when TWS sends none.
    pub exchange_to_fund: String,
    /// When the order was last submitted or modified, passed through unparsed. Empty when TWS
    /// sends none.
    pub recent_submit_modify_time: String,
    /// When the order was submitted, passed through unparsed. Empty when TWS sends none.
    pub submit_time: String,
    /// The order's routing strategy. Empty when TWS sends none.
    pub routing_strategy: String,
    /// The user or desk the order is assigned to. Empty when TWS sends none.
    pub assigned_to: String,
    /// The key identifying a trailing order. Empty when TWS sends none.
    pub trailing_key: String,
    /// The order's cross type. Empty when TWS sends none.
    pub cross_type: String,
    /// The session that owns the order ticket. Empty when TWS sends none.
    pub ticket_owner_session: String,
    /// A scale order's progress. `None` when TWS sends none.
    pub scale_progress: Option<i32>,
}

impl OrderState {
    /// [`completed_time`](Self::completed_time) as an instant, when TWS sent the UTC rendering
    /// `yyyymmdd-HH:MM:SS` (gateway setting "UTC format"; a trailing `Z` is accepted too).
    ///
    /// `None` for an empty field and for any other text, including the zone-named renderings
    /// of the other settings, which this crate does not resolve. `None` on a non-empty field
    /// usually means the gateway is not set to "UTC format". Shorthand for
    /// [`completed_time_parsed`](Self::completed_time_parsed)`()?.utc()`; use
    /// `completed_time_parsed` to read the other renderings.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::OrderState;
    /// use time::macros::datetime;
    ///
    /// let state = OrderState {
    ///     completed_time: "20261111-02:17:28".to_string(),
    ///     ..OrderState::default()
    /// };
    /// assert_eq!(state.completed_time_utc(), Some(datetime!(2026-11-11 02:17:28 UTC)));
    /// ```
    pub fn completed_time_utc(&self) -> Option<OffsetDateTime> {
        self.completed_time_parsed()?.utc()
    }

    /// [`completed_time`](Self::completed_time) parsed as a [`WireTime`]: an
    /// instant under the gateway's "UTC format", otherwise a wall clock and the zone name TWS
    /// sent, unresolved. `None` when the field is empty, as on an order that has not completed.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::OrderState;
    /// use ibapi::WireTime;
    /// use time::macros::datetime;
    ///
    /// let state = OrderState {
    ///     completed_time: "20261203 09:21:43 US/Central".to_string(),
    ///     ..OrderState::default()
    /// };
    /// assert_eq!(
    ///     state.completed_time_parsed(),
    ///     Some(WireTime::Zoned {
    ///         local: datetime!(2026-12-03 09:21:43),
    ///         zone: "US/Central".to_string(),
    ///     })
    /// );
    /// assert_eq!(OrderState::default().completed_time_parsed(), None);
    /// ```
    pub fn completed_time_parsed(&self) -> Option<WireTime> {
        WireTime::parse(&self.completed_time)
    }
}

/// Allocation of an order across accounts.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OrderAllocation {
    /// Allocation account
    pub account: String,
    /// Position
    pub position: Option<f64>,
    /// Desired position
    pub position_desired: Option<f64>,
    /// Position after
    pub position_after: Option<f64>,
    /// Desired allocation quantity
    pub desired_alloc_qty: Option<f64>,
    /// Allowed allocation quantity
    pub allowed_alloc_qty: Option<f64>,
    /// Is monetary
    pub is_monetary: bool,
}

/// For institutional customers only. Valid values are O (open) and C (close).
/// Available for institutional clients to determine if this order is to open or close a position.
/// When Action = "BUY" and OpenClose = "O" this will open a new position.
/// When Action = "BUY" and OpenClose = "C" this will close and existing short position.
#[derive(Clone, Debug, PartialEq)]
pub enum OrderOpenClose {
    /// Open a new position.
    Open,
    /// Close an existing position.
    Close,
    /// Open/close value not modeled by this version of the API. Carries the
    /// raw wire value as received on an inbound order; sent back unchanged.
    Unknown(String),
}

impl OrderOpenClose {
    /// Return the TWS wire string (`"O"` / `"C"`) — for
    /// [`Unknown`](Self::Unknown), the raw value as received.
    pub fn as_str(&self) -> &str {
        match self {
            OrderOpenClose::Open => "O",
            OrderOpenClose::Close => "C",
            OrderOpenClose::Unknown(raw) => raw,
        }
    }

    fn from_wire(s: &str) -> Option<Self> {
        match s {
            "O" => Some(OrderOpenClose::Open),
            "C" => Some(OrderOpenClose::Close),
            _ => None,
        }
    }
}

// Open: an optional field on inbound OpenOrder frames. The value is binary
// today, but unlike `ExecutionSide` the type is already not `Copy`, so
// preserving a surprise costs nothing and keeps the order streams up.
impl_wire_enum!(OrderOpenClose, fallback Unknown);

/// The commissions and fees an execution generated.
///
/// # Correlating commissions with executions
///
/// A `CommissionAndFeesReport` joins to its [`Execution`] by
/// [`execution_id`](CommissionAndFeesReport::execution_id) — the same value carried on
/// [`Execution::execution_id`]. TWS sends the [`ExecutionData`] first and the
/// matching `CommissionAndFeesReport` shortly after, with unrelated frames (order
/// status, open-order updates) possibly in between, so the two are not
/// adjacent. Both arrive on the same streams
/// ([`executions`](crate::Client::executions),
/// [`place_order`](crate::Client::place_order), and
/// [`order_update_stream`](crate::Client::order_update_stream)); index
/// commissions by `execution_id` rather than by position in the stream.
/// [`pair_executions`] does the join for a whole `executions` reply. TWS sends no report
/// for some executions; [`ExecutionData::expects_commission_report`] tells which.
///
/// A combo fill is one combo-level execution and then one per leg, and only the leg
/// executions get a report, live or in the [`executions`](crate::Client::executions) replay.
/// Code that joins every execution to a report never finds one for the combo-level
/// execution. Recognize it by [`ExecutionData::contract`]'s `security_type` being
/// [`SecurityType::Spread`] (wire `BAG`), and don't
/// wait on a report for it. Evidence: `docs/wire-facts/orders.md`, sections "Combo (BAG)
/// executions and commissions" and "Combo (BAG) executions on an MES calendar spread".
///
/// # Examples
///
/// ```
/// use ibapi::orders::{CommissionAndFeesReport, Execution};
/// use std::collections::HashMap;
///
/// // The execution arrives first: index it by execution_id.
/// let mut executions: HashMap<String, Execution> = HashMap::new();
/// let execution = Execution {
///     execution_id: "0000e1a7.0001.01".to_string(),
///     shares: 100.0,
///     ..Default::default()
/// };
/// executions.insert(execution.execution_id.clone(), execution);
///
/// // The commission follows: join it to its execution by execution_id.
/// let report = CommissionAndFeesReport {
///     execution_id: "0000e1a7.0001.01".to_string(),
///     commission_and_fees: 1.25,
///     ..Default::default()
/// };
/// if let Some(execution) = executions.remove(&report.execution_id) {
///     println!("{} shares, commissions and fees {}", execution.shares, report.commission_and_fees);
/// }
/// ```
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CommissionAndFeesReport {
    /// The [`Execution::execution_id`] this commission belongs to. Use it to
    /// join the commission to its execution deterministically (see the
    /// type-level docs).
    pub execution_id: String,
    /// The commissions and fees charged for the execution.
    pub commission_and_fees: f64,
    /// the reporting currency.
    pub currency: String,
    /// the realized profit and loss
    pub realized_pnl: Option<f64>,
    /// The income return.
    pub yields: Option<f64>,
    /// date expressed in yyyymmdd format.
    pub yield_redemption_date: String,
}

/// Liquidity types for executions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Liquidity {
    /// No liquidity information. Wire code `0`.
    #[default]
    None,
    /// Added liquidity to the market. Wire code `1`.
    AddedLiquidity,
    /// Removed liquidity from the market. Wire code `2`.
    RemovedLiquidity,
    /// Liquidity was routed out. Wire code `3`.
    LiquidityRoutedOut,
    /// Liquidity code not modeled by this version of the API.
    Unknown(i32),
}

impl_wire_code!(Liquidity {
    None = 0,
    AddedLiquidity = 1,
    RemovedLiquidity = 2,
    LiquidityRoutedOut = 3,
});

/// Option exercise or lapse type of an execution (TWS `optExerciseOrLapseType`).
///
/// Variant names and codes follow the IBKR reference client, which does not define them
/// further.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OptionExerciseType {
    /// No exercise or lapse type. Wire code `-1`; also used when TWS omits the field.
    #[default]
    None,
    /// Exercise. Wire code `1`.
    Exercise,
    /// Lapse. Wire code `2`.
    Lapse,
    /// Do nothing. Wire code `3`.
    DoNothing,
    /// Assigned. Wire code `100`.
    Assigned,
    /// Auto-exercise (clearing). Wire code `101`.
    AutoexerciseClearing,
    /// Expired. Wire code `102`.
    Expired,
    /// Auto-exercise (trading). Wire code `200`.
    AutoexerciseTrading,
    /// Netting. Wire code `203`.
    Netting,
    /// Code not modeled by this version of the API.
    Unknown(i32),
}

impl_wire_code!(OptionExerciseType {
    None = -1,
    Exercise = 1,
    Lapse = 2,
    DoNothing = 3,
    Assigned = 100,
    AutoexerciseClearing = 101,
    Expired = 102,
    AutoexerciseTrading = 200,
    Netting = 203,
});

/// Describes an order's execution.
///
/// A combo fill arrives as one execution for the combo (net price, combo quantity, no
/// [`CommissionAndFeesReport`]) and then one per leg. All of them share
/// [`perm_id`](Execution::perm_id) and the first two dot-separated fields of
/// [`execution_id`](Execution::execution_id). `Execution` alone can't tell them apart: the
/// combo-level one has [`ExecutionData::contract`] of security type
/// [`SecurityType::Spread`] (wire `BAG`); see
/// `docs/wire-facts/orders.md#combo-bag-executions-and-commissions`.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Execution {
    /// The API client's order Id. May not be unique to an account.
    pub order_id: i32,
    /// The API client identifier which placed the order which originated this execution.
    pub client_id: i32,
    /// The execution's identifier. Each partial fill has a separate ExecId.
    /// A correction is indicated by an ExecId which differs from a previous ExecId in only the digits after the final period,
    /// e.g. an ExecId ending in ".02" would be a correction of a previous execution with an ExecId ending in ".01"
    pub execution_id: String,
    /// The execution's server time, passed through unparsed. The gateway setting "Send
    /// instrument-specific attributes for dual-mode API client in" picks the rendering:
    /// `yyyymmdd HH:MM:SS <zone>` in the instrument's or operator's zone
    /// (`20261110 20:17:28 US/Central`), or `yyyymmdd-HH:MM:SSZ` under UTC format, which
    /// [`time_utc`](Self::time_utc) returns as an instant. [`time_parsed`](Self::time_parsed)
    /// reads every rendering.
    pub time: String,
    /// The account to which the order was allocated.
    pub account: String,
    /// The exchange where the execution took place.
    pub exchange: String,
    /// Specifies if the transaction was buy or sale: [`ExecutionSide::Bought`]
    /// for `"BOT"`, [`ExecutionSide::Sold`] for `"SLD"`.
    pub side: ExecutionSide,
    /// The number of shares filled.
    pub shares: f64,
    /// The order's execution price excluding commissions.
    pub price: f64,
    /// The TWS order identifier. The PermId can be 0 for trades originating outside IB.
    pub perm_id: i64,
    /// Identifies whether an execution occurred because of an IB-initiated liquidation.
    pub is_liquidation: bool,
    /// Cumulative quantity.
    // Used in regular trades, combo trades and legs of the combo.
    pub cumulative_quantity: f64,
    /// Average price.
    /// Used in regular trades, combo trades and legs of the combo. Does not include commissions.
    pub average_price: f64,
    /// The OrderRef is a user-customizable string that can be set from the API or TWS and will be associated with an order for its lifetime.
    pub order_ref: String,
    /// The Economic Value Rule name and the respective optional argument.
    /// The two values should be separated by a colon. For example, aussieBond:YearsToExpiration=3. When the optional argument is not present, the first value will be followed by a colon.
    pub ev_rule: String,
    /// Tells you approximately how much the market value of a contract would change if the price were to change by 1.
    /// It cannot be used to get market value by multiplying the price by the approximate multiplier.
    pub ev_multiplier: Option<f64>,
    /// model code
    pub model_code: String,
    /// Liquidity type of the execution (requires TWS 968+ / API v973.05+).
    pub last_liquidity: Liquidity,
    /// Indicates whether a price revision is pending.
    pub is_price_revision_pending: bool,
    /// Identifies the submitter of the execution.
    pub submitter: String,
    /// Option exercise or lapse type (TWS `optExerciseOrLapseType`); [`OptionExerciseType::None`]
    /// when TWS sends `-1` or omits the field.
    pub option_exercise_type: OptionExerciseType,
}

impl Execution {
    /// [`time`](Self::time) as an instant, when TWS sent the UTC rendering `yyyymmdd-HH:MM:SSZ`
    /// (gateway setting "UTC format"; the form without the `Z` is accepted too).
    ///
    /// `None` for an empty field and for any other text, including the zone-named renderings
    /// of the other settings, which this crate does not resolve. `None` on a non-empty field
    /// usually means the gateway is not set to "UTC format". Shorthand for
    /// [`time_parsed`](Self::time_parsed)`()?.utc()`; use `time_parsed` to read the other
    /// renderings.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::Execution;
    /// use time::macros::datetime;
    ///
    /// let utc = Execution {
    ///     time: "20261111-02:17:28Z".to_string(),
    ///     ..Execution::default()
    /// };
    /// let zoned = Execution {
    ///     time: "20261110 20:17:28 US/Central".to_string(),
    ///     ..Execution::default()
    /// };
    /// assert_eq!(utc.time_utc(), Some(datetime!(2026-11-11 02:17:28 UTC)));
    /// assert_eq!(zoned.time_utc(), None);
    /// ```
    pub fn time_utc(&self) -> Option<OffsetDateTime> {
        self.time_parsed()?.utc()
    }

    /// [`time`](Self::time) parsed as a [`WireTime`]: an instant under the
    /// gateway's "UTC format", otherwise a wall clock and the zone name TWS sent, unresolved.
    /// `None` when the field is empty.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::Execution;
    /// use ibapi::WireTime;
    /// use time::macros::datetime;
    ///
    /// let execution = Execution {
    ///     time: "20261110 20:17:28 US/Central".to_string(),
    ///     ..Execution::default()
    /// };
    /// match execution.time_parsed() {
    ///     Some(WireTime::Utc(instant)) => println!("at {instant}"),
    ///     Some(WireTime::Zoned { local, zone }) => {
    ///         assert_eq!(local, datetime!(2026-11-10 20:17:28));
    ///         assert_eq!(zone, "US/Central");
    ///     }
    ///     Some(WireTime::Other(text)) => println!("unrecognized: {text}"),
    ///     None => println!("no time"),
    /// }
    /// ```
    pub fn time_parsed(&self) -> Option<WireTime> {
        WireTime::parse(&self.time)
    }
}

/// An order or contract id with `0` read as unset. TWS sends `parent_id` `0` for an order with
/// no parent; `0` is unset on `reference_contract_id` and `delta_neutral_con_id` too, and a
/// request leaves all three out for `0`.
pub(crate) fn nonzero_id(id: Option<i32>) -> Option<i32> {
    id.filter(|&id| id != 0)
}

/// Deserializer for the optional id fields: `null` and `0` are `None`. 6.x serialized an
/// unset id as `0`, so its JSON still loads.
pub(crate) fn deserialize_optional_id<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<i32>, D::Error> {
    Ok(nonzero_id(Option::<i32>::deserialize(deserializer)?))
}

/// Contains execution information including the request ID, contract, and execution details.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ExecutionData {
    /// The id of the `executions` request this row answers. `None` for an execution that
    /// answers no request, such as a live fill on `place_order` or `order_update_stream`, which
    /// TWS sends with `-1` (live: 2026-11-15, paper;
    /// `docs/wire-facts/orders.md#executions-request-id-on-replies-and-live-fills`). Also `None`
    /// when TWS omits the id or sends one below `1_500_000_000`, where this crate's request ids
    /// start.
    pub request_id: Option<i32>,
    /// The contract that was executed.
    pub contract: Contract,
    /// The execution details.
    pub execution: Execution,
}

/// Responses from placing an order.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[allow(clippy::large_enum_variant)]
pub enum PlaceOrder {
    /// Order status update.
    OrderStatus(OrderStatus),
    /// Open order information.
    OpenOrder(OrderData),
    /// Execution data.
    ExecutionData(ExecutionData),
    /// Commission report.
    CommissionAndFeesReport(CommissionAndFeesReport),
}

/// Updates received when monitoring order activity.
/// This enum is used by `order_update_stream` to deliver real-time order updates.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[allow(clippy::large_enum_variant)]
pub enum OrderUpdate {
    /// Order status update.
    OrderStatus(OrderStatus),
    /// Open order information.
    OpenOrder(OrderData),
    /// Mapping from a permanent order ID to an API client's order ID.
    OrderBound(OrderBound),
    /// Execution data.
    ExecutionData(ExecutionData),
    /// Commission report.
    CommissionAndFeesReport(CommissionAndFeesReport),
}

/// An account-wide permanent order identity bound to an API client's order ID.
///
/// API order IDs are scoped to `client_id`. This notification does not grant
/// another API client permission to modify or cancel the order.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct OrderBound {
    /// Permanent order ID assigned by TWS.
    pub perm_id: i64,
    /// API client to which the order is bound.
    pub client_id: i32,
    /// Order ID in that API client's namespace.
    pub order_id: i32,
}

/// Contains all relevant information on the current status of the order execution-wise (i.e. amount filled and pending, filling price, etc.).
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct OrderStatus {
    /// The order's client id.
    pub order_id: i32,
    /// The current status of the order. See [`OrderStatusKind`] for variant
    /// definitions and helpers like [`is_terminal`](OrderStatusKind::is_terminal).
    pub status: OrderStatusKind,
    /// Number of filled positions.
    pub filled: f64,
    /// The remnant positions. `0` once `Filled`, except for a cash-quantity order: TWS sizes it
    /// by an estimate, cancels the unfilled rest, and `Filled` keeps that rest here (live:
    /// 2026-11-24, paper EUR.USD; see `docs/wire-facts/orders.md#cash-quantity`).
    pub remaining: f64,
    /// Average filling price. `None` when IBKR did not send a value (UNSET_DOUBLE on text protocol; missing optional field on protobuf).
    pub average_fill_price: Option<f64>,
    /// The order's permId used by the TWS to identify orders.
    pub perm_id: i64,
    /// Parent's id, for bracket and auto trailing stop orders. `None` for an order with no
    /// parent: TWS sends `0` for one, which decodes as `None`.
    #[serde(default, deserialize_with = "deserialize_optional_id")]
    pub parent_id: Option<i32>,
    /// Price at which the last positions were filled. `None` when IBKR did not send a value.
    pub last_fill_price: Option<f64>,
    /// API client which submitted the order.
    pub client_id: i32,
    /// Why TWS holds the order, or empty; a comma-joined list such as `child,trigger`. Seen:
    /// `trigger` on a simulated trailing stop (`PreSubmitted`) and `child` on a child waiting on
    /// its parent. IB documents `locate` for a short sale waiting for shares, but an order TWS held
    /// for a locate drew notice 404 and kept `why_held` empty; watch for the 404 (live:
    /// 2026-11-23 and 2026-11-30, paper; see `docs/wire-facts/orders.md#why_held-values`).
    pub why_held: String,
    /// If an order has been capped, this indicates the current capped price. Requires TWS 967+ and API v973.04+. Python API specifically requires API v973.06+. `None` when IBKR did not send a value.
    pub market_cap_price: Option<f64>,
}

impl OrderStatus {
    /// How the order ended, or `None` while it is still working (partial
    /// fills included). The rule `wait_for_fill` applies to each status, for
    /// waits built on `order_status_stream`.
    ///
    /// [`Filled`](OrderOutcome::Filled) for status
    /// [`Filled`](OrderStatusKind::Filled), or nothing remaining after a fill
    /// (market orders do not always report `Filled`);
    /// [`Ended`](OrderOutcome::Ended) for any other
    /// [terminal](OrderStatusKind::is_terminal) status.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::{OrderOutcome, OrderStatus, OrderStatusKind};
    ///
    /// let partial = OrderStatus { status: OrderStatusKind::Submitted, filled: 40.0, remaining: 60.0, ..Default::default() };
    /// assert_eq!(partial.outcome(), None);
    ///
    /// let done = OrderStatus { filled: 100.0, remaining: 0.0, ..partial };
    /// assert!(matches!(done.outcome(), Some(OrderOutcome::Filled(_))));
    /// ```
    pub fn outcome(&self) -> Option<OrderOutcome> {
        // `filled > 0` keeps an early all-zero status from counting.
        if self.status == OrderStatusKind::Filled || (self.remaining == 0.0 && self.filled > 0.0) {
            Some(OrderOutcome::Filled(self.clone()))
        } else if self.status.is_terminal() {
            Some(OrderOutcome::Ended(self.clone()))
        } else {
            None
        }
    }
}

/// How an order ended, as reported by `Client::wait_for_fill`.
///
/// [`Filled`](Self::Filled), [`Ended`](Self::Ended) and
/// [`TimedOut`](Self::TimedOut) carry the order's last [`OrderStatus`]:
/// `filled`, `remaining` and `average_fill_price` give the fill, which may be
/// partial for `Ended` and `TimedOut`. [`Rejected`](Self::Rejected) carries
/// TWS's error instead, since the order never got a status, and
/// [`PendingCreation`](Self::PendingCreation) the 1104 notice that named it.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum OrderOutcome {
    /// The order filled completely: status [`Filled`](OrderStatusKind::Filled),
    /// or nothing remaining after a fill (market orders do not always report
    /// `Filled`).
    Filled(OrderStatus),
    /// The order ended without filling completely:
    /// [`Cancelled`](OrderStatusKind::Cancelled),
    /// [`ApiCancelled`](OrderStatusKind::ApiCancelled) or
    /// [`Inactive`](OrderStatusKind::Inactive).
    Ended(OrderStatus),
    /// The wait timed out with the order still working. Carries the last
    /// status seen, if any. The order is left alone; cancel it yourself if
    /// you no longer want it.
    TimedOut(Option<OrderStatus>),
    /// TWS refused the order with an order rejection
    /// ([`NoticeCategory::OrderRejection`](crate::notices::NoticeCategory::OrderRejection))
    /// and no status, so it never worked (e.g. 110, a price off the minimum
    /// tick). An error in another category ends no wait. A rejection TWS
    /// reports with an [`Inactive`](OrderStatusKind::Inactive) status, such as
    /// 201 for insufficient margin, is [`Ended`](Self::Ended).
    Rejected(crate::notices::Notice),
    /// TWS lost its connection to IB (notice 1100) and named the order in a
    /// 1104, "Pending to create N orders: …": it has neither created nor
    /// refused it. In paper probes, an order placed before the 1100 was never
    /// created, even after connectivity returned (live: 2026-11-26). Once
    /// connectivity returns (1101 or 1102), look the order up in open orders,
    /// completed orders and executions before re-sending it. The order is left
    /// alone; cancel it by id if you no longer want it.
    PendingCreation(crate::notices::Notice),
}

/// What TWS reports about one order, as `Client::find_order` and
/// `Client::find_order_by_perm_id` return it.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[allow(clippy::large_enum_variant)]
pub enum OrderLookup {
    /// This client's open orders list the order, with a status that is not
    /// [terminal](OrderStatusKind::is_terminal): an
    /// [active](OrderStatusKind::is_active) status,
    /// [`ApiPending`](OrderStatusKind::ApiPending), or one this crate does not
    /// recognize. TWS has not accepted an `ApiPending` order yet: check
    /// [`is_active`](OrderStatusKind::is_active) on the status kind before
    /// treating the order as working at IB. Carries the last open-order
    /// record and the last status they listed for it; at least one is set.
    Working {
        /// The open-order record.
        order: Option<OrderData>,
        /// The order's status.
        status: Option<OrderStatus>,
    },
    /// Completed orders list the order. `status` is
    /// [`order.status()`](CompletedOrder::status):
    /// its `status` is [`Filled`](OrderStatusKind::Filled) for a filled order
    /// and [`Cancelled`](OrderStatusKind::Cancelled) for one cancelled or
    /// rejected (a rejection with error 201 is listed as `Cancelled`, filled
    /// `0`); `filled` and `remaining` give the fill. TWS's reason is in
    /// `order.order_state.completed_status`, such as `"Cancelled by Trader"`.
    Finished {
        /// The completed-order record.
        order: CompletedOrder,
        /// The order's final status, built from `order`.
        status: OrderStatus,
    },
    /// This client's open orders did not list the order working, and no
    /// completed-orders reply read before `within` ran out listed it. That
    /// includes an order open orders listed with a terminal status (live:
    /// `Inactive` right after a 201 rejection) that completed orders did not
    /// list yet: it leaves open orders up to about 200 ms before it reaches
    /// completed orders. Right after an order's last status, pass a `within`
    /// of a few hundred milliseconds.
    NotFound,
}

/// Enumerates possible results from cancelling an order.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum CancelOrder {
    /// Order status information.
    OrderStatus(OrderStatus),
}

/// A row of an open-orders reply, from `open_orders`, `all_open_orders` or
/// `auto_open_orders`. Completed orders are [`CompletedOrder`]s.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[allow(clippy::large_enum_variant)]
pub enum Orders {
    /// An open order.
    OpenOrder(OrderData),
    /// Order status update.
    OrderStatus(OrderStatus),
}

/// Which completed orders [`completed_orders`](crate::Client::completed_orders) returns.
///
/// Sent as TWS's `apiOnly` flag: `Yes` is `true`.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ApiOnly {
    /// Only orders placed through the API.
    Yes,
    /// Orders submitted from TWS as well as through the API.
    No,
}

/// Whether [`auto_open_orders`](crate::Client::auto_open_orders) binds orders placed from TWS to this client.
///
/// Sent as TWS's `autoBind` flag: `Yes` is `true`.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AutoBind {
    /// Newly created orders are assigned an API order ID and implicitly associated with this client.
    Yes,
    /// Newly created orders are not bound to this client.
    No,
}

/// Side filter on outbound execution requests. IBKR's wire vocabulary for
/// `ExecutionFilter.side` is `"BUY"` / `"SELL"` only.
///
/// Distinct from [`Action`] — the outbound order-side vocabulary includes
/// `SSHORT` / `SLONG`, neither accepted on the filter. A subset enum here
/// makes invalid filter values unrepresentable.
///
/// No `Default` — [`ExecutionFilter::side`] carries the no-filter state via
/// `None`. Exhaustive: TWS filters executions by `BUY` or `SELL` only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExecutionFilterSide {
    /// Filter to buy fills only.
    Buy,
    /// Filter to sell fills only.
    Sell,
}

impl ExecutionFilterSide {
    /// Return the canonical IBKR wire string (`"BUY"` / `"SELL"`).
    pub fn as_str(&self) -> &'static str {
        match self {
            ExecutionFilterSide::Buy => "BUY",
            ExecutionFilterSide::Sell => "SELL",
        }
    }

    fn from_wire(s: &str) -> Option<Self> {
        match s {
            "BUY" => Some(Self::Buy),
            "SELL" => Some(Self::Sell),
            _ => None,
        }
    }
}

impl_wire_enum!(ExecutionFilterSide { Buy, Sell });

/// Side of an [`Execution`] report — direction of a filled order.
///
/// IBKR's documented wire vocabulary for `Execution.side` is two values
/// ([C# `Execution.cs:83`](https://github.com/InteractiveBrokers/tws-api/blob/master/source/csharpclient/client/Execution.cs)):
/// `"BOT"` for bought, `"SLD"` for sold. Short-sale fills (orders with
/// [`Action::SellShort`]) emit `"SLD"` on the execution — the short-sale
/// designation lives on the originating order, not the execution.
///
/// Exhaustive on purpose: the field is binary in the IBKR spec, so callers
/// get a compile-time signal if a hypothetical third variant is ever added.
/// The strict `FromStr` rejects unknown wire strings as [`Error::Parse`](crate::Error::Parse)
/// in the decoder, so a surprise addition fails loudly before any `match` fires.
///
/// `Default` is [`ExecutionSide::Bought`] — arbitrary, only observed on
/// placeholder [`Execution::default()`] instances built when an upstream
/// `ExecutionDetails` proto omits its inner `execution` field. Real
/// fills always set the variant from the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ExecutionSide {
    /// Buy fill — IBKR wire value `"BOT"`.
    #[default]
    Bought,
    /// Sell fill — IBKR wire value `"SLD"`.
    Sold,
}

impl ExecutionSide {
    /// Return the canonical IBKR wire string (`"BOT"` / `"SLD"`).
    pub fn as_str(&self) -> &'static str {
        match self {
            ExecutionSide::Bought => "BOT",
            ExecutionSide::Sold => "SLD",
        }
    }

    fn from_wire(s: &str) -> Option<Self> {
        match s {
            "BOT" => Some(Self::Bought),
            "SLD" => Some(Self::Sold),
            _ => None,
        }
    }
}

impl_wire_enum!(ExecutionSide { Bought, Sold });

/// Optional attributes sent with an order cancel.
///
/// Passed to `cancel_order_with` and `global_cancel_with`. The [`Default`] value is what
/// `cancel_order(id)` and `global_cancel()` send: an immediate cancel with no
/// operator attributes. Mirrors the C# client's `OrderCancel`.
///
/// # Examples
///
/// ```
/// use ibapi::orders::OrderCancel;
///
/// let cancel = OrderCancel {
///     ext_operator: "TRADER7".to_owned(),
///     manual_order_indicator: Some(1),
///     ..OrderCancel::default()
/// };
/// assert!(cancel.manual_order_cancel_time.is_none());
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderCancel {
    /// Manual cancel time, e.g. `Some(datetime!(2026-11-10 14:30 UTC))`. Sent in UTC as
    /// `yyyymmdd hh:mm:ss UTC`, whatever the offset, with sub-seconds dropped; TWS accepted that
    /// form on a cancel (live: 2026-12-02, paper;
    /// `docs/wire-facts/orders.md#manual-order-time-and-manual-cancel-time`). `None` cancels
    /// immediately.
    pub manual_order_cancel_time: Option<time::OffsetDateTime>,
    /// Operator ID for CFTC Tag 50 rules on US commodity (futures) exchanges, as on
    /// [`Order::ext_operator`]. Empty sends none.
    ///
    /// Empty, or 1–16 ASCII letters or digits; `cancel_order_with` and `global_cancel_with`
    /// return [`ValidationError::InvalidField`](crate::builder::ValidationError::InvalidField), in `Error::Validation`, for anything else,
    /// without sending. TWS never answers a cancel carrying such an ID (live: 2026-11-14,
    /// paper): the order sticks in `PendingCancel`, later cancels are refused (10148 / 161),
    /// and by the next daily reset TWS drops the cancel and the order is working again. See
    /// `docs/wire-facts/orders.md#ext_operator-and-manual_order_indicator-on-orders-and-cancels`.
    pub ext_operator: String,
    /// Manual order indicator, as on [`Order::manual_order_indicator`]. `None` sends none.
    pub manual_order_indicator: Option<i32>,
}

#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, PartialEq)]
/// Filter criteria used to determine which execution reports are returned.
pub struct ExecutionFilter {
    /// The API client which placed the order.
    pub client_id: Option<i32>,
    /// The account to which the order was allocated to
    pub account: String,
    /// Return only executions reported after this instant, e.g.
    /// `Some(datetime!(2026-11-15 15:52 UTC))`. `None` sends no time filter.
    ///
    /// Sent as `yyyymmdd hh:mm:ss UTC` whatever the offset, with sub-seconds dropped. TWS
    /// rejected other zone suffixes, the instrument's included, with error 10314; see
    /// `docs/wire-facts/orders.md#executiontime-rendering`.
    ///
    /// `time` filters within the days the filter covers and never extends them: with
    /// [`last_n_days`](Self::last_n_days) at 0 that is today only, so a `time` on an earlier
    /// day returns nothing unless `last_n_days` reaches back to it.
    ///
    /// TWS 223 accepts a `time` from 1978-01-01 00:00 UTC on; an earlier one, such as
    /// `OffsetDateTime::UNIX_EPOCH`, draws error 10314 (IB Gateway not probed). To ask for every execution in the window,
    /// leave `time` at `None` (live: 2026-11-25, server 223;
    /// `docs/wire-facts/orders.md#executions-last_n_days-and-specific_dates`).
    pub time: Option<time::OffsetDateTime>,
    /// The instrument's symbol
    pub symbol: String,
    /// Return only executions of this security type. `None` sends no security-type filter.
    pub security_type: Option<SecurityType>,
    /// The exchange at which the execution was produced
    pub exchange: String,
    /// Side filter — `None` for no filter, `Some(ExecutionFilterSide::Buy)`
    /// or `Some(ExecutionFilterSide::Sell)` to restrict the response.
    pub side: Option<ExecutionFilterSide>,
    /// Filter executions from the last N days (0 = today only). At most 7, per IB's
    /// `ExecutionFilter.proto`: above 7, TWS returned no executions at all, not even those
    /// inside the window (live: 2026-11-16, paper, 8, 14 and 30).
    pub last_n_days: i32,
    /// Filter executions to these dates, e.g. `vec![date!(2026 - 01 - 30)]`. A date is the
    /// execution's day in UTC or in the operator's time zone (live tests did not distinguish
    /// between the two), not in the instrument's. IB's `ExecutionFilter.proto` asks for dates
    /// within the past week; whether TWS returns executions for an older date is not known.
    pub specific_dates: Vec<time::Date>,
}

/// Enumerates possible results from querying an [Execution].
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[allow(clippy::large_enum_variant)]
pub enum Executions {
    /// Execution data payload.
    ExecutionData(ExecutionData),
    /// Commission report payload.
    CommissionAndFeesReport(CommissionAndFeesReport),
}

/// Exercise action for options.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExerciseAction {
    /// Exercise the option.
    Exercise = 1,
    /// Let the option lapse.
    Lapse = 2,
}

// Feature-specific implementations
#[cfg(feature = "sync")]
mod sync;

#[cfg(feature = "async")]
mod r#async;

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
