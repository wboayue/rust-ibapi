//! Builder types for order conditions.
//!
//! This module provides fluent builder APIs for constructing order conditions
//! with type safety and validation.

use crate::builder::Missing;
use crate::contracts::{ContractId, SecurityType};
use crate::ToField;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

/// Price evaluation method for price conditions.
///
/// Determines which price feed to use when evaluating price conditions.
/// The codes are IB's, listed at
/// <https://www.interactivebrokers.com/docs/tws-api/doc/orders/trigger-methods>.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TriggerMethod {
    /// Default method (last for most securities, double bid/ask for OTC and options). Wire code `0`.
    #[default]
    Default,
    /// Two consecutive bid or ask prices. Wire code `1`.
    DoubleBidAsk,
    /// Last traded price. Wire code `2`.
    Last,
    /// Two consecutive last prices. Wire code `3`.
    DoubleLast,
    /// Current bid or ask price. Wire code `4`.
    BidAsk,
    /// Last price or bid/ask if no last price available. Wire code `7`.
    LastOrBidAsk,
    /// Mid-point between bid and ask. Wire code `8`.
    Midpoint,
    /// A catch-all in case TWS adds a new trigger method.
    Unknown(i32),
}

impl_wire_code!(TriggerMethod {
    Default = 0,
    DoubleBidAsk = 1,
    Last = 2,
    DoubleLast = 3,
    BidAsk = 4,
    LastOrBidAsk = 7,
    Midpoint = 8,
});

/// Price-based condition that activates an order when a contract reaches a specified price.
///
/// This condition monitors the price of a specific contract and triggers when the price
/// crosses the specified threshold. The trigger method determines which price feed to use
/// (last, bid/ask, mid-point, etc.).
///
/// # TWS Behavior
///
/// - The contract must be specified by its contract ID, which can be obtained via
///   `contract_details()` API call
/// - Different exchanges may have different price feeds available
/// - The condition continuously monitors the price during market hours
/// - When `conditions_ignore_rth` is true on the order, monitoring extends to
///   after-hours trading
///
/// # Examples
///
/// ```no_run
/// use ibapi::orders::conditions::{PriceCondition, TriggerMethod};
/// use ibapi::orders::OrderCondition;
///
/// // Trigger when AAPL (contract ID 265598) goes above $150 on SMART
/// let condition = PriceCondition::builder(265598, "SMART")
///     .greater_than(150.0)
///     .trigger_method(TriggerMethod::Last)
///     .build();
///
/// let order_condition = OrderCondition::Price(condition);
/// ```
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PriceCondition {
    /// Contract identifier for the instrument to monitor.
    /// Use contract_details() to obtain the contract_id for a symbol.
    pub contract_id: i32,
    /// Exchange where the price is monitored (e.g., "SMART", "NASDAQ", "NYSE").
    pub exchange: String,
    /// Trigger price threshold.
    pub price: f64,
    /// Method for price evaluation.
    pub trigger_method: TriggerMethod,
    /// True to trigger when price goes above threshold, false for below.
    pub is_more: bool,
    /// True for AND condition (all conditions must be met), false for OR condition (any condition triggers).
    pub is_conjunction: bool,
}

impl Default for PriceCondition {
    fn default() -> Self {
        Self {
            contract_id: 0,
            exchange: String::new(),
            price: 0.0,
            trigger_method: TriggerMethod::Default,
            is_more: true,
            is_conjunction: true,
        }
    }
}

/// Time-based condition that activates an order at a specific date and time.
///
/// This condition triggers when the current time passes (or is before) the specified
/// time threshold. Useful for scheduling orders to activate at specific times.
///
/// # TWS Behavior
///
/// - Time is evaluated based on the timezone specified in the time string; the builder
///   always sends UTC
/// - The condition checks continuously and triggers once the time threshold is crossed
/// - Common use case: activate orders at market open, before close, or at specific times
/// - Unlike `good_after_time`/`good_till_date` on the order itself, this can be combined
///   with other conditions using AND/OR logic
///
/// # Time Format
///
/// [`TimeConditionBuilder::greater_than`] and [`less_than`](TimeConditionBuilder::less_than)
/// take an [`OffsetDateTime`] and write it in UTC as `YYYYMMDD HH:MM:SS UTC`. TWS also accepts
/// `YYYYMMDD-HH:MM:SS` (UTC) and `YYYYMMDD HH:MM:SS <zone>` with a TWS zone name such as
/// `US/Eastern`; it rejects `GMT`, `Etc/UTC`, `yyyymmdd-hh:mm:ss UTC` and a date alone
/// (error 10314, no order). Without a zone TWS reads the time as US/Eastern for a US stock,
/// not UTC. *Live 2026-12-02, paper Gateway, server 226.*
///
/// # Examples
///
/// ```no_run
/// use ibapi::orders::conditions::TimeCondition;
/// use ibapi::orders::OrderCondition;
/// use time::macros::datetime;
///
/// // Trigger after 2:30 PM Eastern Time on December 30, 2025 (sent as 19:30 UTC)
/// let condition = TimeCondition::builder()
///     .greater_than(datetime!(2025-12-30 14:30 -5))
///     .build();
/// assert_eq!(condition.time, "20251230 19:30:00 UTC");
///
/// let order_condition = OrderCondition::Time(condition);
/// ```
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TimeCondition {
    /// Time in format "YYYYMMDD HH:MM:SS TZ"; the builder writes `UTC`. TWS echoes it back as
    /// zoned text, e.g. for a US stock `20251230 19:30:00 UTC` returns as
    /// `20251230 14:30:00 US/Eastern`, so it stays a `String`.
    pub time: String,
    /// True to trigger after the time, false for before.
    pub is_more: bool,
    /// True for AND condition (all conditions must be met), false for OR condition (any condition triggers).
    pub is_conjunction: bool,
}

/// Margin cushion condition that activates an order based on account margin levels.
///
/// The margin cushion is a measure of account health, calculated as:
/// (Equity with Loan Value - Maintenance Margin) / Net Liquidation Value
///
/// This condition monitors your account's margin cushion and triggers when it crosses
/// the specified percentage threshold. Useful for risk management and protecting against
/// margin calls.
///
/// # TWS Behavior
///
/// - Margin cushion is updated in real-time as positions and prices change
/// - The percentage is specified as an integer (e.g., 30 for 30%)
/// - Only applies to margin accounts; cash accounts will not trigger this condition
/// - Common use: Submit protective orders when margin cushion falls below safe levels
///
/// # Examples
///
/// ```no_run
/// use ibapi::orders::conditions::MarginCondition;
/// use ibapi::orders::OrderCondition;
///
/// // Trigger when margin cushion falls below 30%
/// let condition = MarginCondition::builder()
///     .less_than(30)
///     .build();
///
/// let order_condition = OrderCondition::Margin(condition);
/// ```
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MarginCondition {
    /// Margin cushion percentage threshold (0-100).
    /// Example: 30 represents 30% margin cushion.
    pub percent: i32,
    /// True to trigger when margin cushion goes above threshold, false for below.
    pub is_more: bool,
    /// True for AND condition (all conditions must be met), false for OR condition (any condition triggers).
    pub is_conjunction: bool,
}

/// Execution-based condition that activates an order when a trade of a specific security executes.
///
/// This condition monitors executions in your account and triggers when any trade of the
/// specified contract executes. The condition checks for executions matching the symbol,
/// security type, and exchange.
///
/// # TWS Behavior
///
/// - The condition triggers on ANY execution of the specified contract, regardless of side or quantity
/// - Only monitors executions in the current account
/// - The execution can be from any order type (market, limit, stop, etc.)
/// - Common use case: Place a hedge order immediately after an initial position is filled
/// - The symbol must match exactly (case-sensitive in most cases)
///
/// # Examples
///
/// ```no_run
/// use ibapi::contracts::SecurityType;
/// use ibapi::orders::conditions::ExecutionCondition;
/// use ibapi::orders::OrderCondition;
///
/// // Trigger when MSFT stock executes on SMART exchange
/// let condition = ExecutionCondition::builder("MSFT", SecurityType::Stock, "SMART")
///     .build();
///
/// let order_condition = OrderCondition::Execution(condition);
/// ```
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ExecutionCondition {
    /// Symbol of the contract to monitor for executions.
    pub symbol: String,
    /// Security type of the contract to monitor. `None` only on a condition TWS sent without
    /// one; the builders always set it.
    pub security_type: Option<SecurityType>,
    /// Exchange where execution is monitored (e.g., "SMART", "NASDAQ", "NYSE").
    pub exchange: String,
    /// True for AND condition (all conditions must be met), false for OR condition (any condition triggers).
    pub is_conjunction: bool,
}

/// Volume-based condition that activates an order when cumulative volume reaches a threshold.
///
/// This condition monitors the cumulative trading volume for a specific contract throughout
/// the trading day and triggers when the volume crosses the specified threshold.
///
/// # TWS Behavior
///
/// - Volume is cumulative from market open (resets daily)
/// - The contract must be specified by its contract ID
/// - Volume tracking is exchange-specific (different exchanges may show different volumes)
/// - When `conditions_ignore_rth` is true on the order, includes after-hours volume
/// - Common use case: Enter positions after sufficient liquidity is established
///
/// # Examples
///
/// ```no_run
/// use ibapi::orders::conditions::VolumeCondition;
/// use ibapi::orders::OrderCondition;
///
/// // Trigger when TSLA volume exceeds 50 million shares
/// let condition = VolumeCondition::builder(76792991, "SMART")
///     .greater_than(50_000_000)
///     .build();
///
/// let order_condition = OrderCondition::Volume(condition);
/// ```
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct VolumeCondition {
    /// Contract identifier for the instrument to monitor.
    /// Use contract_details() to obtain the contract_id for a symbol.
    pub contract_id: i32,
    /// Exchange where volume is monitored (e.g., "SMART", "NASDAQ", "NYSE").
    pub exchange: String,
    /// Volume threshold (number of shares/contracts traded).
    pub volume: i32,
    /// True to trigger when volume goes above threshold, false for below.
    pub is_more: bool,
    /// True for AND condition (all conditions must be met), false for OR condition (any condition triggers).
    pub is_conjunction: bool,
}

/// Percent change condition that activates an order based on price movement percentage.
///
/// This condition monitors the percentage change in a contract's price from its value at
/// the start of the trading day and triggers when the change crosses the specified threshold.
/// The percentage can be positive (gain) or negative (loss).
///
/// # TWS Behavior
///
/// - Percent change is calculated from the session's opening price
/// - The contract must be specified by its contract ID
/// - The percentage is specified as a decimal (e.g., 2.0 for 2%, not 0.02)
/// - When `is_more` is true, triggers on upward moves; when false, on downward moves
/// - Resets at the start of each trading session
/// - Common use case: Momentum trading or volatility-based order activation
///
/// # Examples
///
/// ```no_run
/// use ibapi::orders::conditions::PercentChangeCondition;
/// use ibapi::orders::OrderCondition;
///
/// // Trigger when SPY moves more than 2% upward from open
/// let condition = PercentChangeCondition::builder(756733, "SMART")
///     .greater_than(2.0)
///     .build();
///
/// let order_condition = OrderCondition::PercentChange(condition);
/// ```
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PercentChangeCondition {
    /// Contract identifier for the instrument to monitor.
    /// Use contract_details() to obtain the contract_id for a symbol.
    pub contract_id: i32,
    /// Exchange where price change is monitored (e.g., "SMART", "NASDAQ", "NYSE").
    pub exchange: String,
    /// Percentage change threshold (e.g., 2.0 for 2%, 5.5 for 5.5%).
    pub percent: f64,
    /// True to trigger when percent change goes above threshold (gains), false for below (losses).
    pub is_more: bool,
    /// True for AND condition (all conditions must be met), false for OR condition (any condition triggers).
    pub is_conjunction: bool,
}

/// A condition whose type this crate does not model, preserved as TWS sent it.
///
/// Decoding keeps every field of the wire condition, so an order read from TWS and
/// placed again sends the condition back unchanged. The payload fields are `Option`s
/// mirroring their presence on the wire; which of them a given type uses is unknown.
/// `is_conjunction` is the exception: an absent flag reads as `true` (AND), as it does
/// for the modeled conditions, and is sent back explicitly.
///
/// Decoders construct this; the condition builders do not.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UnknownCondition {
    /// The unrecognized condition type discriminator.
    pub condition_type: i32,
    /// True for AND condition (all conditions must be met), false for OR condition (any condition triggers).
    pub is_conjunction: bool,
    /// Raw `isMore` flag.
    pub is_more: Option<bool>,
    /// Raw contract identifier.
    pub contract_id: Option<i32>,
    /// Raw exchange.
    pub exchange: Option<String>,
    /// Raw symbol.
    pub symbol: Option<String>,
    /// Raw security type.
    pub security_type: Option<String>,
    /// Raw integer percent (as carried by margin conditions).
    pub percent: Option<i32>,
    /// Raw percent change (as carried by percent-change conditions).
    pub change_percent: Option<f64>,
    /// Raw price.
    pub price: Option<f64>,
    /// Raw trigger method code.
    pub trigger_method: Option<i32>,
    /// Raw time string.
    pub time: Option<String>,
    /// Raw volume.
    pub volume: Option<i32>,
}

// ============================================================================
// Builder Types
// ============================================================================

/// Builder for [`PriceCondition`].
///
/// # Examples
///
/// ```no_run
/// use ibapi::orders::conditions::{PriceCondition, TriggerMethod};
///
/// let condition = PriceCondition::builder(12345, "NASDAQ")
///     .greater_than(150.0)
///     .trigger_method(TriggerMethod::Last)
///     .conjunction(false)
///     .build();
/// ```
#[derive(Debug, Clone)]
#[must_use = "PriceConditionBuilder does nothing until you call .build()"]
pub struct PriceConditionBuilder<Threshold = Missing> {
    contract_id: i32,
    exchange: String,
    price: Threshold,
    trigger_method: TriggerMethod,
    is_more: bool,
    is_conjunction: bool,
}

impl PriceCondition {
    /// Create a builder for a price condition.
    ///
    /// # Parameters
    ///
    /// - `contract_id`: Contract identifier for the instrument to monitor
    /// - `exchange`: Exchange where the price is monitored
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::conditions::PriceCondition;
    ///
    /// let condition = PriceCondition::builder(265598, "SMART").greater_than(150.0).build();
    /// assert_eq!(condition.price, 150.0);
    /// assert!(condition.is_more);
    /// ```
    pub fn builder(contract_id: impl Into<ContractId>, exchange: impl Into<String>) -> PriceConditionBuilder {
        PriceConditionBuilder::new(contract_id, exchange)
    }
}

impl PriceConditionBuilder<Missing> {
    /// Create a new price condition builder.
    ///
    /// # Parameters
    ///
    /// - `contract_id`: Contract identifier for the instrument to monitor
    /// - `exchange`: Exchange where the price is monitored
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::conditions::PriceConditionBuilder;
    ///
    /// // Same as `PriceCondition::builder(..)`.
    /// let condition = PriceConditionBuilder::new(265598, "SMART").greater_than(150.0).build();
    /// assert_eq!(condition.price, 150.0);
    /// ```
    pub fn new(contract_id: impl Into<ContractId>, exchange: impl Into<String>) -> Self {
        Self {
            contract_id: contract_id.into().value(),
            exchange: exchange.into(),
            price: Missing,
            trigger_method: TriggerMethod::Default, // Default trigger method
            is_more: true,                          // Set by greater_than/less_than
            is_conjunction: true,                   // Default: AND condition
        }
    }

    /// Set trigger when price is greater than the specified value.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::conditions::PriceCondition;
    ///
    /// let condition = PriceCondition::builder(265598, "SMART").greater_than(150.0).build();
    /// assert_eq!(condition.price, 150.0);
    /// assert!(condition.is_more);
    /// ```
    pub fn greater_than(self, price: f64) -> PriceConditionBuilder<f64> {
        self.threshold(price, true)
    }

    /// Set trigger when price is less than the specified value.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::conditions::PriceCondition;
    ///
    /// let condition = PriceCondition::builder(265598, "SMART").less_than(140.0).build();
    /// assert_eq!(condition.price, 140.0);
    /// assert!(!condition.is_more);
    /// ```
    pub fn less_than(self, price: f64) -> PriceConditionBuilder<f64> {
        self.threshold(price, false)
    }

    /// Move to the complete state with the comparison set.
    fn threshold(self, price: f64, is_more: bool) -> PriceConditionBuilder<f64> {
        PriceConditionBuilder {
            contract_id: self.contract_id,
            exchange: self.exchange,
            trigger_method: self.trigger_method,
            price,
            is_more,
            is_conjunction: self.is_conjunction,
        }
    }
}

impl<Threshold> PriceConditionBuilder<Threshold> {
    /// Set the trigger method for price evaluation.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::orders::conditions::{PriceCondition, TriggerMethod};
    ///
    /// let condition = PriceCondition::builder(12345, "NASDAQ")
    ///     .greater_than(150.0)
    ///     .trigger_method(TriggerMethod::Last)
    ///     .build();
    /// ```
    pub fn trigger_method(mut self, method: TriggerMethod) -> Self {
        self.trigger_method = method;
        self
    }

    /// Set whether this is an AND (conjunction) or OR (disjunction) condition.
    ///
    /// Default is `true` (AND).
    ///
    /// Takes effect when the condition is added to `Order::conditions` directly;
    /// `OrderBuilder::condition` / `and_condition` / `or_condition` set this flag themselves.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::conditions::PriceCondition;
    ///
    /// // OR with the next condition in a hand-built `Order::conditions`.
    /// let condition = PriceCondition::builder(265598, "SMART")
    ///     .greater_than(150.0)
    ///     .conjunction(false)
    ///     .build();
    /// assert!(!condition.is_conjunction);
    /// ```
    pub fn conjunction(mut self, is_conjunction: bool) -> Self {
        self.is_conjunction = is_conjunction;
        self
    }
}

impl PriceConditionBuilder<f64> {
    /// Build the price condition.
    ///
    /// # Examples
    ///
    /// [`OrderBuilder::condition`](crate::orders::OrderBuilder::condition) takes the builder directly;
    /// `build()` is only needed for the [`PriceCondition`] struct itself.
    ///
    /// ```
    /// use ibapi::orders::conditions::PriceCondition;
    /// use ibapi::orders::{Order, OrderCondition};
    ///
    /// let condition = PriceCondition::builder(265598, "SMART").greater_than(150.0).build();
    /// let order = Order::builder()
    ///     .buy(100)
    ///     .market()
    ///     .condition(OrderCondition::Price(condition))
    ///     .build()?;
    /// assert_eq!(order.conditions.len(), 1);
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    ///
    /// Only reachable once `greater_than()` or `less_than()` set the comparison:
    ///
    /// ```compile_fail,E0599
    /// use ibapi::orders::conditions::PriceCondition;
    ///
    /// let condition = PriceCondition::builder(12345, "NASDAQ").build();
    /// ```
    pub fn build(self) -> PriceCondition {
        PriceCondition {
            contract_id: self.contract_id,
            exchange: self.exchange,
            price: self.price,
            trigger_method: self.trigger_method,
            is_more: self.is_more,
            is_conjunction: self.is_conjunction,
        }
    }
}

/// Builder for [`TimeCondition`].
///
/// # Examples
///
/// ```no_run
/// use ibapi::orders::conditions::TimeCondition;
/// use time::macros::datetime;
///
/// let condition = TimeCondition::builder()
///     .greater_than(datetime!(2025-12-30 23:59:59 UTC))
///     .build();
/// assert_eq!(condition.time, "20251230 23:59:59 UTC");
/// ```
#[derive(Debug, Clone)]
#[must_use = "TimeConditionBuilder does nothing until you call .build()"]
pub struct TimeConditionBuilder<Threshold = Missing> {
    time: Threshold,
    is_more: bool,
    is_conjunction: bool,
}

impl TimeCondition {
    /// Create a builder for a time condition.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::conditions::TimeCondition;
    /// use time::macros::datetime;
    ///
    /// let condition = TimeCondition::builder()
    ///     .greater_than(datetime!(2026-12-03 14:30 UTC))
    ///     .build();
    /// assert_eq!(condition.time, "20261203 14:30:00 UTC");
    /// assert!(condition.is_more);
    /// ```
    pub fn builder() -> TimeConditionBuilder {
        TimeConditionBuilder::new()
    }
}

impl TimeConditionBuilder<Missing> {
    /// Create a new time condition builder.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::conditions::TimeConditionBuilder;
    /// use time::macros::datetime;
    ///
    /// // Same as `TimeCondition::builder()`.
    /// let condition = TimeConditionBuilder::new()
    ///     .greater_than(datetime!(2026-12-03 14:30 UTC))
    ///     .build();
    /// assert_eq!(condition.time, "20261203 14:30:00 UTC");
    /// ```
    pub fn new() -> Self {
        Self {
            time: Missing,
            is_more: true,        // Set by greater_than/less_than
            is_conjunction: true, // Default: AND condition
        }
    }

    /// Set trigger when time is greater than (after) the specified time. Sent in UTC as
    /// `YYYYMMDD HH:MM:SS UTC`, whatever the offset, with sub-seconds dropped; see
    /// [`TimeCondition`] for what TWS accepts and echoes.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::conditions::TimeCondition;
    /// use time::macros::datetime;
    ///
    /// let condition = TimeCondition::builder().greater_than(datetime!(2025-12-30 09:30 -5)).build();
    /// assert_eq!(condition.time, "20251230 14:30:00 UTC");
    /// assert!(condition.is_more);
    /// ```
    pub fn greater_than(self, time: OffsetDateTime) -> TimeConditionBuilder<String> {
        self.threshold(time.to_field(), true)
    }

    /// Set trigger when time is less than (before) the specified time. Sent in UTC as
    /// `YYYYMMDD HH:MM:SS UTC`, whatever the offset, with sub-seconds dropped; see
    /// [`TimeCondition`] for what TWS accepts and echoes.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::conditions::TimeCondition;
    /// use time::macros::datetime;
    ///
    /// let condition = TimeCondition::builder().less_than(datetime!(2025-12-30 16:00 -5)).build();
    /// assert_eq!(condition.time, "20251230 21:00:00 UTC");
    /// assert!(!condition.is_more);
    /// ```
    pub fn less_than(self, time: OffsetDateTime) -> TimeConditionBuilder<String> {
        self.threshold(time.to_field(), false)
    }

    /// Move to the complete state with the comparison set.
    fn threshold(self, time: String, is_more: bool) -> TimeConditionBuilder<String> {
        TimeConditionBuilder {
            time,
            is_more,
            is_conjunction: self.is_conjunction,
        }
    }
}

impl<Threshold> TimeConditionBuilder<Threshold> {
    /// Set whether this is an AND (conjunction) or OR (disjunction) condition.
    ///
    /// Default is `true` (AND).
    ///
    /// Takes effect when the condition is added to `Order::conditions` directly;
    /// `OrderBuilder::condition` / `and_condition` / `or_condition` set this flag themselves.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::conditions::TimeCondition;
    /// use time::macros::datetime;
    ///
    /// // OR with the next condition in a hand-built `Order::conditions`.
    /// let condition = TimeCondition::builder()
    ///     .greater_than(datetime!(2026-12-03 14:30 UTC))
    ///     .conjunction(false)
    ///     .build();
    /// assert!(!condition.is_conjunction);
    /// ```
    pub fn conjunction(mut self, is_conjunction: bool) -> Self {
        self.is_conjunction = is_conjunction;
        self
    }
}

impl TimeConditionBuilder<String> {
    /// Build the time condition.
    ///
    /// # Examples
    ///
    /// [`OrderBuilder::condition`](crate::orders::OrderBuilder::condition) takes the builder directly;
    /// `build()` is only needed for the [`TimeCondition`] struct itself.
    ///
    /// ```
    /// use ibapi::orders::conditions::TimeCondition;
    /// use ibapi::orders::{Order, OrderCondition};
    /// use time::macros::datetime;
    ///
    /// let condition = TimeCondition::builder()
    ///     .greater_than(datetime!(2026-12-03 14:30 UTC))
    ///     .build();
    /// let order = Order::builder()
    ///     .buy(100)
    ///     .market()
    ///     .condition(OrderCondition::Time(condition))
    ///     .build()?;
    /// assert_eq!(order.conditions.len(), 1);
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    ///
    /// Only reachable once `greater_than()` or `less_than()` set the comparison:
    ///
    /// ```compile_fail,E0599
    /// use ibapi::orders::conditions::TimeCondition;
    ///
    /// let condition = TimeCondition::builder().build();
    /// ```
    pub fn build(self) -> TimeCondition {
        TimeCondition {
            time: self.time,
            is_more: self.is_more,
            is_conjunction: self.is_conjunction,
        }
    }
}

impl Default for TimeConditionBuilder {
    fn default() -> Self {
        Self::new()
    }
}

/// Builder for [`MarginCondition`].
///
/// # Examples
///
/// ```no_run
/// use ibapi::orders::conditions::MarginCondition;
///
/// let condition = MarginCondition::builder()
///     .less_than(30)
///     .build();
/// ```
#[derive(Debug, Clone)]
#[must_use = "MarginConditionBuilder does nothing until you call .build()"]
pub struct MarginConditionBuilder<Threshold = Missing> {
    percent: Threshold,
    is_more: bool,
    is_conjunction: bool,
}

impl MarginCondition {
    /// Create a builder for a margin cushion condition.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::conditions::MarginCondition;
    ///
    /// let condition = MarginCondition::builder().greater_than(40).build();
    /// assert_eq!(condition.percent, 40);
    /// assert!(condition.is_more);
    /// ```
    pub fn builder() -> MarginConditionBuilder {
        MarginConditionBuilder::new()
    }
}

impl MarginConditionBuilder<Missing> {
    /// Create a new margin condition builder.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::conditions::MarginConditionBuilder;
    ///
    /// // Same as `MarginCondition::builder()`.
    /// let condition = MarginConditionBuilder::new().greater_than(40).build();
    /// assert_eq!(condition.percent, 40);
    /// ```
    pub fn new() -> Self {
        Self {
            percent: Missing,
            is_more: true,        // Set by greater_than/less_than
            is_conjunction: true, // Default: AND condition
        }
    }

    /// Set trigger when margin cushion is greater than the specified percentage.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::conditions::MarginCondition;
    ///
    /// let condition = MarginCondition::builder().greater_than(40).build();
    /// assert_eq!(condition.percent, 40);
    /// assert!(condition.is_more);
    /// ```
    pub fn greater_than(self, percent: i32) -> MarginConditionBuilder<i32> {
        self.threshold(percent, true)
    }

    /// Set trigger when margin cushion is less than the specified percentage.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::conditions::MarginCondition;
    ///
    /// let condition = MarginCondition::builder().less_than(30).build();
    /// assert_eq!(condition.percent, 30);
    /// assert!(!condition.is_more);
    /// ```
    pub fn less_than(self, percent: i32) -> MarginConditionBuilder<i32> {
        self.threshold(percent, false)
    }

    /// Move to the complete state with the comparison set.
    fn threshold(self, percent: i32, is_more: bool) -> MarginConditionBuilder<i32> {
        MarginConditionBuilder {
            percent,
            is_more,
            is_conjunction: self.is_conjunction,
        }
    }
}

impl<Threshold> MarginConditionBuilder<Threshold> {
    /// Set whether this is an AND (conjunction) or OR (disjunction) condition.
    ///
    /// Default is `true` (AND).
    ///
    /// Takes effect when the condition is added to `Order::conditions` directly;
    /// `OrderBuilder::condition` / `and_condition` / `or_condition` set this flag themselves.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::conditions::MarginCondition;
    ///
    /// // OR with the next condition in a hand-built `Order::conditions`.
    /// let condition = MarginCondition::builder().greater_than(40).conjunction(false).build();
    /// assert!(!condition.is_conjunction);
    /// ```
    pub fn conjunction(mut self, is_conjunction: bool) -> Self {
        self.is_conjunction = is_conjunction;
        self
    }
}

impl MarginConditionBuilder<i32> {
    /// Build the margin condition.
    ///
    /// # Examples
    ///
    /// [`OrderBuilder::condition`](crate::orders::OrderBuilder::condition) takes the builder directly;
    /// `build()` is only needed for the [`MarginCondition`] struct itself.
    ///
    /// ```
    /// use ibapi::orders::conditions::MarginCondition;
    /// use ibapi::orders::{Order, OrderCondition};
    ///
    /// let condition = MarginCondition::builder().greater_than(40).build();
    /// let order = Order::builder()
    ///     .buy(100)
    ///     .market()
    ///     .condition(OrderCondition::Margin(condition))
    ///     .build()?;
    /// assert_eq!(order.conditions.len(), 1);
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    ///
    /// Only reachable once `greater_than()` or `less_than()` set the comparison:
    ///
    /// ```compile_fail,E0599
    /// use ibapi::orders::conditions::MarginCondition;
    ///
    /// let condition = MarginCondition::builder().build();
    /// ```
    pub fn build(self) -> MarginCondition {
        MarginCondition {
            percent: self.percent,
            is_more: self.is_more,
            is_conjunction: self.is_conjunction,
        }
    }
}

impl Default for MarginConditionBuilder {
    fn default() -> Self {
        Self::new()
    }
}

/// Builder for [`ExecutionCondition`].
///
/// # Examples
///
/// ```no_run
/// use ibapi::contracts::SecurityType;
/// use ibapi::orders::conditions::ExecutionCondition;
///
/// let condition = ExecutionCondition::builder("AAPL", SecurityType::Stock, "SMART")
///     .conjunction(false)
///     .build();
/// ```
#[derive(Debug, Clone)]
#[must_use = "ExecutionConditionBuilder does nothing until you call .build()"]
pub struct ExecutionConditionBuilder {
    symbol: String,
    security_type: SecurityType,
    exchange: String,
    is_conjunction: bool,
}

impl ExecutionCondition {
    /// Create a builder for an execution condition.
    ///
    /// # Parameters
    ///
    /// - `symbol`: Symbol of the contract
    /// - `security_type`: Security type (e.g., [`SecurityType::Stock`])
    /// - `exchange`: Exchange where execution is monitored
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::SecurityType;
    /// use ibapi::orders::conditions::ExecutionCondition;
    ///
    /// let condition = ExecutionCondition::builder("AAPL", SecurityType::Stock, "SMART").build();
    /// assert_eq!(condition.symbol, "AAPL");
    /// ```
    pub fn builder(symbol: impl Into<String>, security_type: SecurityType, exchange: impl Into<String>) -> ExecutionConditionBuilder {
        ExecutionConditionBuilder::new(symbol, security_type, exchange)
    }
}

impl ExecutionConditionBuilder {
    /// Create a new execution condition builder.
    ///
    /// # Parameters
    ///
    /// - `symbol`: Symbol of the contract
    /// - `security_type`: Security type (e.g., [`SecurityType::Stock`])
    /// - `exchange`: Exchange where execution is monitored
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::SecurityType;
    /// use ibapi::orders::conditions::ExecutionConditionBuilder;
    ///
    /// // Same as `ExecutionCondition::builder(..)`.
    /// let condition = ExecutionConditionBuilder::new("AAPL", SecurityType::Stock, "SMART")
    ///     .build();
    /// assert_eq!(condition.exchange, "SMART");
    /// ```
    pub fn new(symbol: impl Into<String>, security_type: SecurityType, exchange: impl Into<String>) -> Self {
        Self {
            symbol: symbol.into(),
            security_type,
            exchange: exchange.into(),
            is_conjunction: true, // Default: AND condition
        }
    }

    /// Set whether this is an AND (conjunction) or OR (disjunction) condition.
    ///
    /// Default is `true` (AND).
    ///
    /// Takes effect when the condition is added to `Order::conditions` directly;
    /// `OrderBuilder::condition` / `and_condition` / `or_condition` set this flag themselves.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::SecurityType;
    /// use ibapi::orders::conditions::ExecutionCondition;
    ///
    /// // OR with the next condition in a hand-built `Order::conditions`.
    /// let condition = ExecutionCondition::builder("AAPL", SecurityType::Stock, "SMART")
    ///     .conjunction(false)
    ///     .build();
    /// assert!(!condition.is_conjunction);
    /// ```
    pub fn conjunction(mut self, is_conjunction: bool) -> Self {
        self.is_conjunction = is_conjunction;
        self
    }

    /// Build the execution condition.
    ///
    /// # Examples
    ///
    /// [`OrderBuilder::condition`](crate::orders::OrderBuilder::condition) takes the builder directly;
    /// `build()` is only needed for the [`ExecutionCondition`] struct itself.
    ///
    /// ```
    /// use ibapi::contracts::SecurityType;
    /// use ibapi::orders::conditions::ExecutionCondition;
    /// use ibapi::orders::{Order, OrderCondition};
    ///
    /// let condition = ExecutionCondition::builder("AAPL", SecurityType::Stock, "SMART").build();
    /// let order = Order::builder()
    ///     .buy(100)
    ///     .market()
    ///     .condition(OrderCondition::Execution(condition))
    ///     .build()?;
    /// assert_eq!(order.conditions.len(), 1);
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn build(self) -> ExecutionCondition {
        ExecutionCondition {
            symbol: self.symbol,
            security_type: Some(self.security_type),
            exchange: self.exchange,
            is_conjunction: self.is_conjunction,
        }
    }
}

/// Builder for [`VolumeCondition`].
///
/// # Examples
///
/// ```no_run
/// use ibapi::orders::conditions::VolumeCondition;
///
/// let condition = VolumeCondition::builder(12345, "NASDAQ")
///     .greater_than(1000000)
///     .build();
/// ```
#[derive(Debug, Clone)]
#[must_use = "VolumeConditionBuilder does nothing until you call .build()"]
pub struct VolumeConditionBuilder<Threshold = Missing> {
    contract_id: i32,
    exchange: String,
    volume: Threshold,
    is_more: bool,
    is_conjunction: bool,
}

impl VolumeCondition {
    /// Create a builder for a volume condition.
    ///
    /// # Parameters
    ///
    /// - `contract_id`: Contract identifier for the instrument to monitor
    /// - `exchange`: Exchange where volume is monitored
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::conditions::VolumeCondition;
    ///
    /// let condition = VolumeCondition::builder(265598, "SMART").greater_than(50_000_000).build();
    /// assert_eq!(condition.volume, 50_000_000);
    /// assert!(condition.is_more);
    /// ```
    pub fn builder(contract_id: impl Into<ContractId>, exchange: impl Into<String>) -> VolumeConditionBuilder {
        VolumeConditionBuilder::new(contract_id, exchange)
    }
}

impl VolumeConditionBuilder<Missing> {
    /// Create a new volume condition builder.
    ///
    /// # Parameters
    ///
    /// - `contract_id`: Contract identifier for the instrument to monitor
    /// - `exchange`: Exchange where volume is monitored
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::conditions::VolumeConditionBuilder;
    ///
    /// // Same as `VolumeCondition::builder(..)`.
    /// let condition = VolumeConditionBuilder::new(265598, "SMART")
    ///     .greater_than(50_000_000)
    ///     .build();
    /// assert_eq!(condition.volume, 50_000_000);
    /// ```
    pub fn new(contract_id: impl Into<ContractId>, exchange: impl Into<String>) -> Self {
        Self {
            contract_id: contract_id.into().value(),
            exchange: exchange.into(),
            volume: Missing,
            is_more: true,        // Set by greater_than/less_than
            is_conjunction: true, // Default: AND condition
        }
    }

    /// Set trigger when volume is greater than the specified value.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::conditions::VolumeCondition;
    ///
    /// let condition = VolumeCondition::builder(265598, "SMART").greater_than(50_000_000).build();
    /// assert_eq!(condition.volume, 50_000_000);
    /// assert!(condition.is_more);
    /// ```
    pub fn greater_than(self, volume: i32) -> VolumeConditionBuilder<i32> {
        self.threshold(volume, true)
    }

    /// Set trigger when volume is less than the specified value.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::conditions::VolumeCondition;
    ///
    /// let condition = VolumeCondition::builder(265598, "SMART").less_than(1_000_000).build();
    /// assert_eq!(condition.volume, 1_000_000);
    /// assert!(!condition.is_more);
    /// ```
    pub fn less_than(self, volume: i32) -> VolumeConditionBuilder<i32> {
        self.threshold(volume, false)
    }

    /// Move to the complete state with the comparison set.
    fn threshold(self, volume: i32, is_more: bool) -> VolumeConditionBuilder<i32> {
        VolumeConditionBuilder {
            contract_id: self.contract_id,
            exchange: self.exchange,
            volume,
            is_more,
            is_conjunction: self.is_conjunction,
        }
    }
}

impl<Threshold> VolumeConditionBuilder<Threshold> {
    /// Set whether this is an AND (conjunction) or OR (disjunction) condition.
    ///
    /// Default is `true` (AND).
    ///
    /// Takes effect when the condition is added to `Order::conditions` directly;
    /// `OrderBuilder::condition` / `and_condition` / `or_condition` set this flag themselves.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::conditions::VolumeCondition;
    ///
    /// // OR with the next condition in a hand-built `Order::conditions`.
    /// let condition = VolumeCondition::builder(265598, "SMART")
    ///     .greater_than(50_000_000)
    ///     .conjunction(false)
    ///     .build();
    /// assert!(!condition.is_conjunction);
    /// ```
    pub fn conjunction(mut self, is_conjunction: bool) -> Self {
        self.is_conjunction = is_conjunction;
        self
    }
}

impl VolumeConditionBuilder<i32> {
    /// Build the volume condition.
    ///
    /// # Examples
    ///
    /// [`OrderBuilder::condition`](crate::orders::OrderBuilder::condition) takes the builder directly;
    /// `build()` is only needed for the [`VolumeCondition`] struct itself.
    ///
    /// ```
    /// use ibapi::orders::conditions::VolumeCondition;
    /// use ibapi::orders::{Order, OrderCondition};
    ///
    /// let condition = VolumeCondition::builder(265598, "SMART").greater_than(50_000_000).build();
    /// let order = Order::builder()
    ///     .buy(100)
    ///     .market()
    ///     .condition(OrderCondition::Volume(condition))
    ///     .build()?;
    /// assert_eq!(order.conditions.len(), 1);
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    ///
    /// Only reachable once `greater_than()` or `less_than()` set the comparison:
    ///
    /// ```compile_fail,E0599
    /// use ibapi::orders::conditions::VolumeCondition;
    ///
    /// let condition = VolumeCondition::builder(12345, "NASDAQ").build();
    /// ```
    pub fn build(self) -> VolumeCondition {
        VolumeCondition {
            contract_id: self.contract_id,
            exchange: self.exchange,
            volume: self.volume,
            is_more: self.is_more,
            is_conjunction: self.is_conjunction,
        }
    }
}

/// Builder for [`PercentChangeCondition`].
///
/// # Examples
///
/// ```no_run
/// use ibapi::orders::conditions::PercentChangeCondition;
///
/// let condition = PercentChangeCondition::builder(12345, "NASDAQ")
///     .greater_than(5.0)
///     .build();
/// ```
#[derive(Debug, Clone)]
#[must_use = "PercentChangeConditionBuilder does nothing until you call .build()"]
pub struct PercentChangeConditionBuilder<Threshold = Missing> {
    contract_id: i32,
    exchange: String,
    percent: Threshold,
    is_more: bool,
    is_conjunction: bool,
}

impl PercentChangeCondition {
    /// Create a builder for a percent change condition.
    ///
    /// # Parameters
    ///
    /// - `contract_id`: Contract identifier for the instrument to monitor
    /// - `exchange`: Exchange where price change is monitored
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::conditions::PercentChangeCondition;
    ///
    /// let condition = PercentChangeCondition::builder(265598, "SMART").greater_than(5.0).build();
    /// assert_eq!(condition.percent, 5.0);
    /// assert!(condition.is_more);
    /// ```
    pub fn builder(contract_id: impl Into<ContractId>, exchange: impl Into<String>) -> PercentChangeConditionBuilder {
        PercentChangeConditionBuilder::new(contract_id, exchange)
    }
}

impl PercentChangeConditionBuilder<Missing> {
    /// Create a new percent change condition builder.
    ///
    /// # Parameters
    ///
    /// - `contract_id`: Contract identifier for the instrument to monitor
    /// - `exchange`: Exchange where price change is monitored
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::conditions::PercentChangeConditionBuilder;
    ///
    /// // Same as `PercentChangeCondition::builder(..)`.
    /// let condition = PercentChangeConditionBuilder::new(265598, "SMART")
    ///     .greater_than(5.0)
    ///     .build();
    /// assert_eq!(condition.percent, 5.0);
    /// ```
    pub fn new(contract_id: impl Into<ContractId>, exchange: impl Into<String>) -> Self {
        Self {
            contract_id: contract_id.into().value(),
            exchange: exchange.into(),
            percent: Missing,
            is_more: true,        // Set by greater_than/less_than
            is_conjunction: true, // Default: AND condition
        }
    }

    /// Set trigger when percent change is greater than the specified value.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::conditions::PercentChangeCondition;
    ///
    /// let condition = PercentChangeCondition::builder(265598, "SMART").greater_than(5.0).build();
    /// assert_eq!(condition.percent, 5.0);
    /// assert!(condition.is_more);
    /// ```
    pub fn greater_than(self, percent: f64) -> PercentChangeConditionBuilder<f64> {
        self.threshold(percent, true)
    }

    /// Set trigger when percent change is less than the specified value.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::conditions::PercentChangeCondition;
    ///
    /// let condition = PercentChangeCondition::builder(265598, "SMART").less_than(-5.0).build();
    /// assert_eq!(condition.percent, -5.0);
    /// assert!(!condition.is_more);
    /// ```
    pub fn less_than(self, percent: f64) -> PercentChangeConditionBuilder<f64> {
        self.threshold(percent, false)
    }

    /// Move to the complete state with the comparison set.
    fn threshold(self, percent: f64, is_more: bool) -> PercentChangeConditionBuilder<f64> {
        PercentChangeConditionBuilder {
            contract_id: self.contract_id,
            exchange: self.exchange,
            percent,
            is_more,
            is_conjunction: self.is_conjunction,
        }
    }
}

impl<Threshold> PercentChangeConditionBuilder<Threshold> {
    /// Set whether this is an AND (conjunction) or OR (disjunction) condition.
    ///
    /// Default is `true` (AND).
    ///
    /// Takes effect when the condition is added to `Order::conditions` directly;
    /// `OrderBuilder::condition` / `and_condition` / `or_condition` set this flag themselves.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::conditions::PercentChangeCondition;
    ///
    /// // OR with the next condition in a hand-built `Order::conditions`.
    /// let condition = PercentChangeCondition::builder(265598, "SMART")
    ///     .greater_than(5.0)
    ///     .conjunction(false)
    ///     .build();
    /// assert!(!condition.is_conjunction);
    /// ```
    pub fn conjunction(mut self, is_conjunction: bool) -> Self {
        self.is_conjunction = is_conjunction;
        self
    }
}

impl PercentChangeConditionBuilder<f64> {
    /// Build the percent change condition.
    ///
    /// # Examples
    ///
    /// [`OrderBuilder::condition`](crate::orders::OrderBuilder::condition) takes the builder directly;
    /// `build()` is only needed for the [`PercentChangeCondition`] struct itself.
    ///
    /// ```
    /// use ibapi::orders::conditions::PercentChangeCondition;
    /// use ibapi::orders::{Order, OrderCondition};
    ///
    /// let condition = PercentChangeCondition::builder(265598, "SMART").greater_than(5.0).build();
    /// let order = Order::builder()
    ///     .buy(100)
    ///     .market()
    ///     .condition(OrderCondition::PercentChange(condition))
    ///     .build()?;
    /// assert_eq!(order.conditions.len(), 1);
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    ///
    /// Only reachable once `greater_than()` or `less_than()` set the comparison:
    ///
    /// ```compile_fail,E0599
    /// use ibapi::orders::conditions::PercentChangeCondition;
    ///
    /// let condition = PercentChangeCondition::builder(12345, "NASDAQ").build();
    /// ```
    pub fn build(self) -> PercentChangeCondition {
        PercentChangeCondition {
            contract_id: self.contract_id,
            exchange: self.exchange,
            percent: self.percent,
            is_more: self.is_more,
            is_conjunction: self.is_conjunction,
        }
    }
}

// From implementations to convert builders to OrderCondition
impl From<PriceConditionBuilder<f64>> for crate::orders::OrderCondition {
    fn from(builder: PriceConditionBuilder<f64>) -> Self {
        crate::orders::OrderCondition::Price(builder.build())
    }
}

impl From<TimeConditionBuilder<String>> for crate::orders::OrderCondition {
    fn from(builder: TimeConditionBuilder<String>) -> Self {
        crate::orders::OrderCondition::Time(builder.build())
    }
}

impl From<MarginConditionBuilder<i32>> for crate::orders::OrderCondition {
    fn from(builder: MarginConditionBuilder<i32>) -> Self {
        crate::orders::OrderCondition::Margin(builder.build())
    }
}

impl From<VolumeConditionBuilder<i32>> for crate::orders::OrderCondition {
    fn from(builder: VolumeConditionBuilder<i32>) -> Self {
        crate::orders::OrderCondition::Volume(builder.build())
    }
}

impl From<PercentChangeConditionBuilder<f64>> for crate::orders::OrderCondition {
    fn from(builder: PercentChangeConditionBuilder<f64>) -> Self {
        crate::orders::OrderCondition::PercentChange(builder.build())
    }
}

impl From<ExecutionConditionBuilder> for crate::orders::OrderCondition {
    fn from(builder: ExecutionConditionBuilder) -> Self {
        crate::orders::OrderCondition::Execution(builder.build())
    }
}

#[cfg(test)]
#[path = "conditions_tests.rs"]
mod tests;
