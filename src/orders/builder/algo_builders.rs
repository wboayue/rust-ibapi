//! Builder structs for IB algorithmic order strategies.
//!
//! Type-safe builders for every IBKR-documented algo strategy: VWAP, TWAP,
//! Percentage of Volume (and its Price/Size/Time variants), Arrival Price,
//! Adaptive, Close Price, Dark Ice, Accumulate/Distribute (AD and AccuDistr),
//! Balance Impact Risk, and Minimise Impact.

use crate::builder::ValidationError;
use crate::contracts::TagValue;
use crate::orders::OrderType;
use crate::ToField;

/// Minimum allowed participation rate (10%).
pub const MIN_PCT_VOL: f64 = 0.1;
/// Maximum allowed participation rate (50%).
pub const MAX_PCT_VOL: f64 = 0.5;

/// Validate percentage is within IB's allowed range.
fn validate_pct_vol(field: &'static str, value: f64) -> Result<(), ValidationError> {
    if !(MIN_PCT_VOL..=MAX_PCT_VOL).contains(&value) {
        Err(ValidationError::InvalidPercentage {
            field,
            value,
            min: MIN_PCT_VOL,
            max: MAX_PCT_VOL,
        })
    } else {
        Ok(())
    }
}

/// Append `tag`/`value` to `params` when `value` is set.
fn push_param_if_some(params: &mut Vec<TagValue>, tag: &str, value: Option<String>) {
    if let Some(value) = value {
        params.push(TagValue { tag: tag.to_string(), value });
    }
}

/// Validate `value` against the PctVol range, then append it as `tag` when set.
fn push_pct_vol_if_some(params: &mut Vec<TagValue>, field: &'static str, tag: &str, value: Option<f64>) -> Result<(), ValidationError> {
    if let Some(v) = value {
        validate_pct_vol(field, v)?;
    }
    push_param_if_some(params, tag, value.map(|v| v.to_string()));
    Ok(())
}

/// Build params for a "windowed PctVol" strategy: a base/end participation
/// rate plus optional active-window times. Shared by `PctVolSizeBuilder`
/// (`"PctVolSz"`) and `PctVolTimeBuilder` (`"PctVolTm"`), which differ only
/// in which dimension drives the rate ramp - the on-wire encoding is the
/// same shape.
fn build_windowed_pct_vol(
    strategy: &'static str,
    start_pct_vol: Option<f64>,
    end_pct_vol: Option<f64>,
    start_time: Option<String>,
    end_time: Option<String>,
    no_take_liq: Option<bool>,
) -> Result<AlgoParams, ValidationError> {
    let mut params = Vec::new();

    push_pct_vol_if_some(&mut params, "start_pct_vol", "startPctVol", start_pct_vol)?;
    push_pct_vol_if_some(&mut params, "end_pct_vol", "endPctVol", end_pct_vol)?;
    push_param_if_some(&mut params, "startTime", start_time);
    push_param_if_some(&mut params, "endTime", end_time);
    push_param_if_some(&mut params, "noTakeLiq", no_take_liq.map(|v| v.to_field()));

    Ok(AlgoParams {
        strategy: strategy.to_string(),
        params,
    })
}

/// Parameters for an algorithmic order strategy.
#[derive(Debug, Clone, Default)]
pub struct AlgoParams {
    /// The algorithm strategy name (e.g., "Vwap", "Twap")
    pub strategy: String,
    /// The algorithm parameters as tag-value pairs
    pub params: Vec<TagValue>,
}

impl From<String> for AlgoParams {
    fn from(strategy: String) -> Self {
        Self {
            strategy,
            params: Vec::new(),
        }
    }
}

impl From<&str> for AlgoParams {
    fn from(strategy: &str) -> Self {
        Self {
            strategy: strategy.to_string(),
            params: Vec::new(),
        }
    }
}

// === VWAP Builder ===

/// Builder for VWAP (Volume Weighted Average Price) algorithmic orders.
///
/// VWAP seeks to achieve the volume-weighted average price from order
/// submission to market close.
///
/// # Examples
///
/// ```no_run
/// use ibapi::orders::builder::vwap;
///
/// let algo = vwap()
///     .max_pct_vol(0.2)
///     .start_time("09:00:00 US/Eastern")
///     .end_time("16:00:00 US/Eastern")
///     .build()?;
/// # Ok::<(), ibapi::builder::ValidationError>(())
/// ```
#[derive(Debug, Clone, Default)]
#[must_use = "VwapBuilder does nothing until you call .build()"]
pub struct VwapBuilder {
    max_pct_vol: Option<f64>,
    start_time: Option<String>,
    end_time: Option<String>,
    allow_past_end_time: Option<bool>,
    no_take_liq: Option<bool>,
    speed_up: Option<bool>,
}

impl VwapBuilder {
    /// Create a new VWAP builder.
    /// Same as [`vwap()`](crate::orders::builder::vwap).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::VwapBuilder;
    ///
    /// let algo = VwapBuilder::new().build()?;
    /// assert_eq!(algo.strategy, "Vwap");
    /// assert!(algo.params.is_empty());
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// Set maximum participation rate (must be 10-50% per IB requirements).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::vwap;
    ///
    /// let algo = vwap().max_pct_vol(0.2).build()?;
    /// assert_eq!(algo.params[0].tag, "maxPctVol");
    /// assert_eq!(algo.params[0].value, "0.2");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn max_pct_vol(mut self, pct: f64) -> Self {
        self.max_pct_vol = Some(pct);
        self
    }

    /// Set start time (format: "HH:MM:SS TZ", e.g., "09:00:00 US/Eastern").
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::vwap;
    ///
    /// let algo = vwap().start_time("09:30:00 US/Eastern").build()?;
    /// assert_eq!(algo.params[0].tag, "startTime");
    /// assert_eq!(algo.params[0].value, "09:30:00 US/Eastern");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn start_time(mut self, time: impl Into<String>) -> Self {
        self.start_time = Some(time.into());
        self
    }

    /// Set end time (format: "HH:MM:SS TZ", e.g., "16:00:00 US/Eastern").
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::vwap;
    ///
    /// let algo = vwap().end_time("16:00:00 US/Eastern").build()?;
    /// assert_eq!(algo.params[0].tag, "endTime");
    /// assert_eq!(algo.params[0].value, "16:00:00 US/Eastern");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn end_time(mut self, time: impl Into<String>) -> Self {
        self.end_time = Some(time.into());
        self
    }

    /// Allow trading past the end time.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::vwap;
    ///
    /// let algo = vwap().allow_past_end_time(true).build()?;
    /// assert_eq!(algo.params[0].tag, "allowPastEndTime");
    /// assert_eq!(algo.params[0].value, "1");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn allow_past_end_time(mut self, allow: bool) -> Self {
        self.allow_past_end_time = Some(allow);
        self
    }

    /// Passive only - do not take liquidity.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::vwap;
    ///
    /// let algo = vwap().no_take_liq(true).build()?;
    /// assert_eq!(algo.params[0].tag, "noTakeLiq");
    /// assert_eq!(algo.params[0].value, "1");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn no_take_liq(mut self, no_take: bool) -> Self {
        self.no_take_liq = Some(no_take);
        self
    }

    /// Speed up execution in momentum.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::vwap;
    ///
    /// let algo = vwap().speed_up(true).build()?;
    /// assert_eq!(algo.params[0].tag, "speedUp");
    /// assert_eq!(algo.params[0].value, "1");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn speed_up(mut self, speed_up: bool) -> Self {
        self.speed_up = Some(speed_up);
        self
    }

    /// Build the algo parameters.
    ///
    /// Returns an error if `max_pct_vol` is set but outside the 10-50% range.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::vwap;
    ///
    /// let algo = vwap().max_pct_vol(0.2).build()?;
    /// assert_eq!(algo.strategy, "Vwap");
    ///
    /// // Participation rates outside 10-50% are rejected.
    /// assert!(vwap().max_pct_vol(0.9).build().is_err());
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    ///
    /// Attach it to an order:
    ///
    /// ```no_run
    /// # #[cfg(feature = "async")]
    /// # async fn run(client: &ibapi::Client, contract: &ibapi::contracts::Contract) -> Result<(), ibapi::Error> {
    /// use ibapi::orders::builder::vwap;
    ///
    /// let algo = vwap().max_pct_vol(0.2).build()?;
    /// let order_id = client.order(contract).buy(1000).limit(150.0).algo(algo).submit().await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn build(self) -> Result<AlgoParams, ValidationError> {
        let mut params = Vec::new();

        push_pct_vol_if_some(&mut params, "max_pct_vol", "maxPctVol", self.max_pct_vol)?;
        push_param_if_some(&mut params, "startTime", self.start_time);
        push_param_if_some(&mut params, "endTime", self.end_time);
        push_param_if_some(&mut params, "allowPastEndTime", self.allow_past_end_time.map(|v| v.to_field()));
        push_param_if_some(&mut params, "noTakeLiq", self.no_take_liq.map(|v| v.to_field()));
        push_param_if_some(&mut params, "speedUp", self.speed_up.map(|v| v.to_field()));

        Ok(AlgoParams {
            strategy: "Vwap".to_string(),
            params,
        })
    }
}
// === TWAP Builder ===

/// Strategy type for TWAP orders.
#[derive(Debug, Clone, Copy, Default)]
pub enum TwapStrategyType {
    /// Default TWAP strategy
    #[default]
    Marketable,
    /// Match midpoint
    MatchingMidpoint,
    /// Match same side
    MatchingSameSide,
    /// Match last
    MatchingLast,
}

impl TwapStrategyType {
    fn as_str(&self) -> &'static str {
        match self {
            TwapStrategyType::Marketable => "Marketable",
            TwapStrategyType::MatchingMidpoint => "Matching Midpoint",
            TwapStrategyType::MatchingSameSide => "Matching Same Side",
            TwapStrategyType::MatchingLast => "Matching Last",
        }
    }
}

/// Builder for TWAP (Time Weighted Average Price) algorithmic orders.
///
/// TWAP seeks to achieve the time-weighted average price.
///
/// # Examples
///
/// ```no_run
/// use ibapi::orders::builder::twap;
///
/// let algo = twap()
///     .start_time("09:00:00 US/Eastern")
///     .end_time("16:00:00 US/Eastern")
///     .build()?;
/// # Ok::<(), ibapi::builder::ValidationError>(())
/// ```
#[derive(Debug, Clone, Default)]
#[must_use = "TwapBuilder does nothing until you call .build()"]
pub struct TwapBuilder {
    strategy_type: Option<TwapStrategyType>,
    start_time: Option<String>,
    end_time: Option<String>,
    allow_past_end_time: Option<bool>,
}

impl TwapBuilder {
    /// Create a new TWAP builder.
    /// Same as [`twap()`](crate::orders::builder::twap).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::TwapBuilder;
    ///
    /// let algo = TwapBuilder::new().build()?;
    /// assert_eq!(algo.strategy, "Twap");
    /// assert!(algo.params.is_empty());
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the TWAP strategy type.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::{twap, TwapStrategyType};
    ///
    /// let algo = twap().strategy_type(TwapStrategyType::MatchingMidpoint).build()?;
    /// assert_eq!(algo.params[0].tag, "strategyType");
    /// assert_eq!(algo.params[0].value, "Matching Midpoint");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn strategy_type(mut self, strategy: TwapStrategyType) -> Self {
        self.strategy_type = Some(strategy);
        self
    }

    /// Set start time (format: "HH:MM:SS TZ", e.g., "09:00:00 US/Eastern").
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::twap;
    ///
    /// let algo = twap().start_time("09:30:00 US/Eastern").build()?;
    /// assert_eq!(algo.params[0].tag, "startTime");
    /// assert_eq!(algo.params[0].value, "09:30:00 US/Eastern");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn start_time(mut self, time: impl Into<String>) -> Self {
        self.start_time = Some(time.into());
        self
    }

    /// Set end time (format: "HH:MM:SS TZ", e.g., "16:00:00 US/Eastern").
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::twap;
    ///
    /// let algo = twap().end_time("16:00:00 US/Eastern").build()?;
    /// assert_eq!(algo.params[0].tag, "endTime");
    /// assert_eq!(algo.params[0].value, "16:00:00 US/Eastern");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn end_time(mut self, time: impl Into<String>) -> Self {
        self.end_time = Some(time.into());
        self
    }

    /// Allow trading past the end time.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::twap;
    ///
    /// let algo = twap().allow_past_end_time(true).build()?;
    /// assert_eq!(algo.params[0].tag, "allowPastEndTime");
    /// assert_eq!(algo.params[0].value, "1");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn allow_past_end_time(mut self, allow: bool) -> Self {
        self.allow_past_end_time = Some(allow);
        self
    }

    /// Build the algo parameters.
    ///
    /// Never fails; returns `Result` for uniformity with the validating builders.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::{twap, TwapStrategyType};
    ///
    /// let algo = twap()
    ///     .strategy_type(TwapStrategyType::MatchingMidpoint)
    ///     .start_time("09:30:00 US/Eastern")
    ///     .end_time("16:00:00 US/Eastern")
    ///     .allow_past_end_time(true)
    ///     .build()?;
    /// assert_eq!(algo.strategy, "Twap");
    /// assert_eq!(algo.params.len(), 4);
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    ///
    /// Attach it to an order:
    ///
    /// ```no_run
    /// # #[cfg(feature = "async")]
    /// # async fn run(client: &ibapi::Client, contract: &ibapi::contracts::Contract) -> Result<(), ibapi::Error> {
    /// use ibapi::orders::builder::{twap, TwapStrategyType};
    ///
    /// let algo = twap().strategy_type(TwapStrategyType::MatchingMidpoint).build()?;
    /// let order_id = client.order(contract).buy(1000).limit(150.0).algo(algo).submit().await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn build(self) -> Result<AlgoParams, ValidationError> {
        let mut params = Vec::new();

        push_param_if_some(&mut params, "strategyType", self.strategy_type.map(|v| v.as_str().to_string()));
        push_param_if_some(&mut params, "startTime", self.start_time);
        push_param_if_some(&mut params, "endTime", self.end_time);
        push_param_if_some(&mut params, "allowPastEndTime", self.allow_past_end_time.map(|v| v.to_field()));

        Ok(AlgoParams {
            strategy: "Twap".to_string(),
            params,
        })
    }
}
// === Percentage of Volume Builder ===

/// Builder for Percentage of Volume (PctVol) algorithmic orders.
///
/// Controls participation rate to minimize market impact.
///
/// # Examples
///
/// ```no_run
/// use ibapi::orders::builder::pct_vol;
///
/// let algo = pct_vol()
///     .pct_vol(0.1)
///     .start_time("09:00:00 US/Eastern")
///     .end_time("16:00:00 US/Eastern")
///     .build()?;
/// # Ok::<(), ibapi::builder::ValidationError>(())
/// ```
#[derive(Debug, Clone, Default)]
#[must_use = "PctVolBuilder does nothing until you call .build()"]
pub struct PctVolBuilder {
    pct_vol: Option<f64>,
    start_time: Option<String>,
    end_time: Option<String>,
    no_take_liq: Option<bool>,
}

impl PctVolBuilder {
    /// Create a new PctVol builder.
    /// Same as [`pct_vol()`](crate::orders::builder::pct_vol).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::PctVolBuilder;
    ///
    /// let algo = PctVolBuilder::new().build()?;
    /// assert_eq!(algo.strategy, "PctVol");
    /// assert!(algo.params.is_empty());
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// Set target participation rate (must be 10-50% per IB requirements).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::pct_vol;
    ///
    /// let algo = pct_vol().pct_vol(0.2).build()?;
    /// assert_eq!(algo.params[0].tag, "pctVol");
    /// assert_eq!(algo.params[0].value, "0.2");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn pct_vol(mut self, pct: f64) -> Self {
        self.pct_vol = Some(pct);
        self
    }

    /// Set start time (format: "HH:MM:SS TZ", e.g., "09:00:00 US/Eastern").
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::pct_vol;
    ///
    /// let algo = pct_vol().start_time("09:30:00 US/Eastern").build()?;
    /// assert_eq!(algo.params[0].tag, "startTime");
    /// assert_eq!(algo.params[0].value, "09:30:00 US/Eastern");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn start_time(mut self, time: impl Into<String>) -> Self {
        self.start_time = Some(time.into());
        self
    }

    /// Set end time (format: "HH:MM:SS TZ", e.g., "16:00:00 US/Eastern").
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::pct_vol;
    ///
    /// let algo = pct_vol().end_time("16:00:00 US/Eastern").build()?;
    /// assert_eq!(algo.params[0].tag, "endTime");
    /// assert_eq!(algo.params[0].value, "16:00:00 US/Eastern");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn end_time(mut self, time: impl Into<String>) -> Self {
        self.end_time = Some(time.into());
        self
    }

    /// Passive only - do not take liquidity.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::pct_vol;
    ///
    /// let algo = pct_vol().no_take_liq(true).build()?;
    /// assert_eq!(algo.params[0].tag, "noTakeLiq");
    /// assert_eq!(algo.params[0].value, "1");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn no_take_liq(mut self, no_take: bool) -> Self {
        self.no_take_liq = Some(no_take);
        self
    }

    /// Build the algo parameters.
    ///
    /// Returns an error if `pct_vol` is set but outside the 10-50% range.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::pct_vol;
    ///
    /// let algo = pct_vol().pct_vol(0.2).build()?;
    /// assert_eq!(algo.strategy, "PctVol");
    ///
    /// // Participation rates outside 10-50% are rejected.
    /// assert!(pct_vol().pct_vol(0.9).build().is_err());
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    ///
    /// Attach it to an order:
    ///
    /// ```no_run
    /// # #[cfg(feature = "async")]
    /// # async fn run(client: &ibapi::Client, contract: &ibapi::contracts::Contract) -> Result<(), ibapi::Error> {
    /// use ibapi::orders::builder::pct_vol;
    ///
    /// let algo = pct_vol().pct_vol(0.2).build()?;
    /// let order_id = client.order(contract).buy(1000).limit(150.0).algo(algo).submit().await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn build(self) -> Result<AlgoParams, ValidationError> {
        let mut params = Vec::new();

        push_pct_vol_if_some(&mut params, "pct_vol", "pctVol", self.pct_vol)?;
        push_param_if_some(&mut params, "startTime", self.start_time);
        push_param_if_some(&mut params, "endTime", self.end_time);
        push_param_if_some(&mut params, "noTakeLiq", self.no_take_liq.map(|v| v.to_field()));

        Ok(AlgoParams {
            strategy: "PctVol".to_string(),
            params,
        })
    }
}
// === Arrival Price Builder ===

/// Risk aversion level for Arrival Price orders.
#[derive(Debug, Clone, Copy, Default)]
pub enum RiskAversion {
    /// Get Done - complete order quickly
    GetDone,
    /// Aggressive - favor speed over price
    Aggressive,
    /// Neutral - balance speed and price
    #[default]
    Neutral,
    /// Passive - favor price over speed
    Passive,
}

impl RiskAversion {
    fn as_str(&self) -> &'static str {
        match self {
            RiskAversion::GetDone => "Get Done",
            RiskAversion::Aggressive => "Aggressive",
            RiskAversion::Neutral => "Neutral",
            RiskAversion::Passive => "Passive",
        }
    }
}

/// Builder for Arrival Price algorithmic orders.
///
/// Achieves the bid/ask midpoint at order arrival time.
///
/// # Examples
///
/// ```no_run
/// use ibapi::orders::builder::{arrival_price, RiskAversion};
///
/// let algo = arrival_price()
///     .max_pct_vol(0.1)
///     .risk_aversion(RiskAversion::Neutral)
///     .start_time("09:00:00 US/Eastern")
///     .end_time("16:00:00 US/Eastern")
///     .build()?;
/// # Ok::<(), ibapi::builder::ValidationError>(())
/// ```
#[derive(Debug, Clone, Default)]
#[must_use = "ArrivalPriceBuilder does nothing until you call .build()"]
pub struct ArrivalPriceBuilder {
    max_pct_vol: Option<f64>,
    risk_aversion: Option<RiskAversion>,
    start_time: Option<String>,
    end_time: Option<String>,
    force_completion: Option<bool>,
    allow_past_end_time: Option<bool>,
}

impl ArrivalPriceBuilder {
    /// Create a new Arrival Price builder.
    /// Same as [`arrival_price()`](crate::orders::builder::arrival_price).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::ArrivalPriceBuilder;
    ///
    /// let algo = ArrivalPriceBuilder::new().build()?;
    /// assert_eq!(algo.strategy, "ArrivalPx");
    /// assert!(algo.params.is_empty());
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// Set maximum participation rate (must be 10-50% per IB requirements).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::arrival_price;
    ///
    /// let algo = arrival_price().max_pct_vol(0.2).build()?;
    /// assert_eq!(algo.params[0].tag, "maxPctVol");
    /// assert_eq!(algo.params[0].value, "0.2");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn max_pct_vol(mut self, pct: f64) -> Self {
        self.max_pct_vol = Some(pct);
        self
    }

    /// Set risk aversion level.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::{arrival_price, RiskAversion};
    ///
    /// let algo = arrival_price().risk_aversion(RiskAversion::Passive).build()?;
    /// assert_eq!(algo.params[0].tag, "riskAversion");
    /// assert_eq!(algo.params[0].value, "Passive");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn risk_aversion(mut self, risk: RiskAversion) -> Self {
        self.risk_aversion = Some(risk);
        self
    }

    /// Set start time (format: "HH:MM:SS TZ", e.g., "09:00:00 US/Eastern").
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::arrival_price;
    ///
    /// let algo = arrival_price().start_time("09:30:00 US/Eastern").build()?;
    /// assert_eq!(algo.params[0].tag, "startTime");
    /// assert_eq!(algo.params[0].value, "09:30:00 US/Eastern");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn start_time(mut self, time: impl Into<String>) -> Self {
        self.start_time = Some(time.into());
        self
    }

    /// Set end time (format: "HH:MM:SS TZ", e.g., "16:00:00 US/Eastern").
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::arrival_price;
    ///
    /// let algo = arrival_price().end_time("16:00:00 US/Eastern").build()?;
    /// assert_eq!(algo.params[0].tag, "endTime");
    /// assert_eq!(algo.params[0].value, "16:00:00 US/Eastern");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn end_time(mut self, time: impl Into<String>) -> Self {
        self.end_time = Some(time.into());
        self
    }

    /// Force completion by end time.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::arrival_price;
    ///
    /// let algo = arrival_price().force_completion(true).build()?;
    /// assert_eq!(algo.params[0].tag, "forceCompletion");
    /// assert_eq!(algo.params[0].value, "1");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn force_completion(mut self, force: bool) -> Self {
        self.force_completion = Some(force);
        self
    }

    /// Allow trading past the end time.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::arrival_price;
    ///
    /// let algo = arrival_price().allow_past_end_time(true).build()?;
    /// assert_eq!(algo.params[0].tag, "allowPastEndTime");
    /// assert_eq!(algo.params[0].value, "1");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn allow_past_end_time(mut self, allow: bool) -> Self {
        self.allow_past_end_time = Some(allow);
        self
    }

    /// Build the algo parameters.
    ///
    /// Returns an error if `max_pct_vol` is set but outside the 10-50% range.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::arrival_price;
    ///
    /// let algo = arrival_price().max_pct_vol(0.2).build()?;
    /// assert_eq!(algo.strategy, "ArrivalPx");
    ///
    /// // Participation rates outside 10-50% are rejected.
    /// assert!(arrival_price().max_pct_vol(0.9).build().is_err());
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    ///
    /// Attach it to an order:
    ///
    /// ```no_run
    /// # #[cfg(feature = "async")]
    /// # async fn run(client: &ibapi::Client, contract: &ibapi::contracts::Contract) -> Result<(), ibapi::Error> {
    /// use ibapi::orders::builder::arrival_price;
    ///
    /// let algo = arrival_price().max_pct_vol(0.2).build()?;
    /// let order_id = client.order(contract).buy(1000).limit(150.0).algo(algo).submit().await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn build(self) -> Result<AlgoParams, ValidationError> {
        let mut params = Vec::new();

        push_pct_vol_if_some(&mut params, "max_pct_vol", "maxPctVol", self.max_pct_vol)?;
        push_param_if_some(&mut params, "riskAversion", self.risk_aversion.map(|v| v.as_str().to_string()));
        push_param_if_some(&mut params, "startTime", self.start_time);
        push_param_if_some(&mut params, "endTime", self.end_time);
        push_param_if_some(&mut params, "forceCompletion", self.force_completion.map(|v| v.to_field()));
        push_param_if_some(&mut params, "allowPastEndTime", self.allow_past_end_time.map(|v| v.to_field()));

        Ok(AlgoParams {
            strategy: "ArrivalPx".to_string(),
            params,
        })
    }
}
// === Adaptive Builder ===

/// Urgency priority for Adaptive algorithmic orders.
#[derive(Debug, Clone, Copy, Default)]
pub enum AdaptivePriority {
    /// Urgent - complete quickly, less concerned with price improvement
    Urgent,
    /// Normal - balanced execution speed and price improvement
    #[default]
    Normal,
    /// Patient - prefer price improvement, accept slower execution
    Patient,
}

impl AdaptivePriority {
    fn as_str(&self) -> &'static str {
        match self {
            AdaptivePriority::Urgent => "Urgent",
            AdaptivePriority::Normal => "Normal",
            AdaptivePriority::Patient => "Patient",
        }
    }
}

/// Builder for Adaptive algorithmic orders.
///
/// Combines IB's Smart Routing with user-defined urgency to balance
/// execution speed against price improvement.
///
/// # Examples
///
/// ```no_run
/// use ibapi::orders::builder::{adaptive, AdaptivePriority};
///
/// let algo = adaptive()
///     .priority(AdaptivePriority::Normal)
///     .build()?;
/// # Ok::<(), ibapi::builder::ValidationError>(())
/// ```
#[derive(Debug, Clone, Default)]
#[must_use = "AdaptiveBuilder does nothing until you call .build()"]
pub struct AdaptiveBuilder {
    priority: Option<AdaptivePriority>,
}

impl AdaptiveBuilder {
    /// Create a new Adaptive builder.
    /// Same as [`adaptive()`](crate::orders::builder::adaptive).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::AdaptiveBuilder;
    ///
    /// let algo = AdaptiveBuilder::new().build()?;
    /// assert_eq!(algo.strategy, "Adaptive");
    /// assert!(algo.params.is_empty());
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the urgency priority.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::{adaptive, AdaptivePriority};
    ///
    /// let algo = adaptive().priority(AdaptivePriority::Patient).build()?;
    /// assert_eq!(algo.params[0].tag, "adaptivePriority");
    /// assert_eq!(algo.params[0].value, "Patient");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn priority(mut self, priority: AdaptivePriority) -> Self {
        self.priority = Some(priority);
        self
    }

    /// Build the algo parameters.
    ///
    /// Never fails; returns `Result` for uniformity with the validating builders.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::{adaptive, AdaptivePriority};
    ///
    /// let algo = adaptive().priority(AdaptivePriority::Patient).build()?;
    /// assert_eq!(algo.strategy, "Adaptive");
    /// assert_eq!(algo.params.len(), 1);
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    ///
    /// Attach it to an order:
    ///
    /// ```no_run
    /// # #[cfg(feature = "async")]
    /// # async fn run(client: &ibapi::Client, contract: &ibapi::contracts::Contract) -> Result<(), ibapi::Error> {
    /// use ibapi::orders::builder::{adaptive, AdaptivePriority};
    ///
    /// let algo = adaptive().priority(AdaptivePriority::Patient).build()?;
    /// let order_id = client.order(contract).buy(1000).limit(150.0).algo(algo).submit().await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn build(self) -> Result<AlgoParams, ValidationError> {
        let mut params = Vec::new();

        push_param_if_some(&mut params, "adaptivePriority", self.priority.map(|v| v.as_str().to_string()));

        Ok(AlgoParams {
            strategy: "Adaptive".to_string(),
            params,
        })
    }
}
// === Close Price Builder ===

/// Builder for Close Price (ClosePx) algorithmic orders.
///
/// Minimizes slippage relative to the closing auction price.
///
/// # Examples
///
/// ```no_run
/// use ibapi::orders::builder::{close_price, RiskAversion};
///
/// let algo = close_price()
///     .max_pct_vol(0.2)
///     .risk_aversion(RiskAversion::Neutral)
///     .start_time("15:30:00 US/Eastern")
///     .force_completion(true)
///     .build()?;
/// # Ok::<(), ibapi::builder::ValidationError>(())
/// ```
#[derive(Debug, Clone, Default)]
#[must_use = "ClosePriceBuilder does nothing until you call .build()"]
pub struct ClosePriceBuilder {
    max_pct_vol: Option<f64>,
    risk_aversion: Option<RiskAversion>,
    start_time: Option<String>,
    force_completion: Option<bool>,
}

impl ClosePriceBuilder {
    /// Create a new Close Price builder.
    /// Same as [`close_price()`](crate::orders::builder::close_price).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::ClosePriceBuilder;
    ///
    /// let algo = ClosePriceBuilder::new().build()?;
    /// assert_eq!(algo.strategy, "ClosePx");
    /// assert!(algo.params.is_empty());
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// Set maximum participation rate (must be 10-50% per IB requirements).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::close_price;
    ///
    /// let algo = close_price().max_pct_vol(0.2).build()?;
    /// assert_eq!(algo.params[0].tag, "maxPctVol");
    /// assert_eq!(algo.params[0].value, "0.2");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn max_pct_vol(mut self, pct: f64) -> Self {
        self.max_pct_vol = Some(pct);
        self
    }

    /// Set risk aversion level.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::{close_price, RiskAversion};
    ///
    /// let algo = close_price().risk_aversion(RiskAversion::Passive).build()?;
    /// assert_eq!(algo.params[0].tag, "riskAversion");
    /// assert_eq!(algo.params[0].value, "Passive");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn risk_aversion(mut self, risk: RiskAversion) -> Self {
        self.risk_aversion = Some(risk);
        self
    }

    /// Set start time (format: "HH:MM:SS TZ", e.g., "15:30:00 US/Eastern").
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::close_price;
    ///
    /// let algo = close_price().start_time("09:30:00 US/Eastern").build()?;
    /// assert_eq!(algo.params[0].tag, "startTime");
    /// assert_eq!(algo.params[0].value, "09:30:00 US/Eastern");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn start_time(mut self, time: impl Into<String>) -> Self {
        self.start_time = Some(time.into());
        self
    }

    /// Force completion by the close.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::close_price;
    ///
    /// let algo = close_price().force_completion(true).build()?;
    /// assert_eq!(algo.params[0].tag, "forceCompletion");
    /// assert_eq!(algo.params[0].value, "1");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn force_completion(mut self, force: bool) -> Self {
        self.force_completion = Some(force);
        self
    }

    /// Build the algo parameters.
    ///
    /// Returns an error if `max_pct_vol` is set but outside the 10-50% range.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::close_price;
    ///
    /// let algo = close_price().max_pct_vol(0.2).build()?;
    /// assert_eq!(algo.strategy, "ClosePx");
    ///
    /// // Participation rates outside 10-50% are rejected.
    /// assert!(close_price().max_pct_vol(0.9).build().is_err());
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    ///
    /// Attach it to an order:
    ///
    /// ```no_run
    /// # #[cfg(feature = "async")]
    /// # async fn run(client: &ibapi::Client, contract: &ibapi::contracts::Contract) -> Result<(), ibapi::Error> {
    /// use ibapi::orders::builder::close_price;
    ///
    /// let algo = close_price().max_pct_vol(0.2).build()?;
    /// let order_id = client.order(contract).buy(1000).limit(150.0).algo(algo).submit().await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn build(self) -> Result<AlgoParams, ValidationError> {
        let mut params = Vec::new();

        push_pct_vol_if_some(&mut params, "max_pct_vol", "maxPctVol", self.max_pct_vol)?;
        push_param_if_some(&mut params, "riskAversion", self.risk_aversion.map(|v| v.as_str().to_string()));
        push_param_if_some(&mut params, "startTime", self.start_time);
        push_param_if_some(&mut params, "forceCompletion", self.force_completion.map(|v| v.to_field()));

        Ok(AlgoParams {
            strategy: "ClosePx".to_string(),
            params,
        })
    }
}
// === Dark Ice Builder ===

/// Builder for Dark Ice algorithmic orders.
///
/// Hidden order with randomized display sizes - the user-supplied display
/// size is randomized in increments to camouflage the actual order size.
///
/// # Examples
///
/// ```no_run
/// use ibapi::orders::builder::dark_ice;
///
/// let algo = dark_ice()
///     .display_size(100)
///     .start_time("09:30:00 US/Eastern")
///     .end_time("16:00:00 US/Eastern")
///     .build()?;
/// # Ok::<(), ibapi::builder::ValidationError>(())
/// ```
#[derive(Debug, Clone, Default)]
#[must_use = "DarkIceBuilder does nothing until you call .build()"]
pub struct DarkIceBuilder {
    display_size: Option<i32>,
    start_time: Option<String>,
    end_time: Option<String>,
    allow_past_end_time: Option<bool>,
}

impl DarkIceBuilder {
    /// Create a new Dark Ice builder.
    /// Same as [`dark_ice()`](crate::orders::builder::dark_ice).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::DarkIceBuilder;
    ///
    /// let algo = DarkIceBuilder::new().build()?;
    /// assert_eq!(algo.strategy, "DarkIce");
    /// assert!(algo.params.is_empty());
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the display size (the visible portion of the order).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::dark_ice;
    ///
    /// let algo = dark_ice().display_size(100).build()?;
    /// assert_eq!(algo.params[0].tag, "displaySize");
    /// assert_eq!(algo.params[0].value, "100");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn display_size(mut self, size: i32) -> Self {
        self.display_size = Some(size);
        self
    }

    /// Set start time (format: "HH:MM:SS TZ", e.g., "09:30:00 US/Eastern").
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::dark_ice;
    ///
    /// let algo = dark_ice().start_time("09:30:00 US/Eastern").build()?;
    /// assert_eq!(algo.params[0].tag, "startTime");
    /// assert_eq!(algo.params[0].value, "09:30:00 US/Eastern");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn start_time(mut self, time: impl Into<String>) -> Self {
        self.start_time = Some(time.into());
        self
    }

    /// Set end time (format: "HH:MM:SS TZ", e.g., "16:00:00 US/Eastern").
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::dark_ice;
    ///
    /// let algo = dark_ice().end_time("16:00:00 US/Eastern").build()?;
    /// assert_eq!(algo.params[0].tag, "endTime");
    /// assert_eq!(algo.params[0].value, "16:00:00 US/Eastern");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn end_time(mut self, time: impl Into<String>) -> Self {
        self.end_time = Some(time.into());
        self
    }

    /// Allow trading past the end time.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::dark_ice;
    ///
    /// let algo = dark_ice().allow_past_end_time(true).build()?;
    /// assert_eq!(algo.params[0].tag, "allowPastEndTime");
    /// assert_eq!(algo.params[0].value, "1");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn allow_past_end_time(mut self, allow: bool) -> Self {
        self.allow_past_end_time = Some(allow);
        self
    }

    /// Build the algo parameters.
    ///
    /// Never fails; returns `Result` for uniformity with the validating builders.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::dark_ice;
    ///
    /// let algo = dark_ice()
    ///     .display_size(100)
    ///     .start_time("09:30:00 US/Eastern")
    ///     .end_time("16:00:00 US/Eastern")
    ///     .build()?;
    /// assert_eq!(algo.strategy, "DarkIce");
    /// assert_eq!(algo.params.len(), 3);
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    ///
    /// Attach it to an order:
    ///
    /// ```no_run
    /// # #[cfg(feature = "async")]
    /// # async fn run(client: &ibapi::Client, contract: &ibapi::contracts::Contract) -> Result<(), ibapi::Error> {
    /// use ibapi::orders::builder::dark_ice;
    ///
    /// let algo = dark_ice().display_size(100).build()?;
    /// let order_id = client.order(contract).buy(1000).limit(150.0).algo(algo).submit().await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn build(self) -> Result<AlgoParams, ValidationError> {
        let mut params = Vec::new();

        push_param_if_some(&mut params, "displaySize", self.display_size.map(|v| v.to_string()));
        push_param_if_some(&mut params, "startTime", self.start_time);
        push_param_if_some(&mut params, "endTime", self.end_time);
        push_param_if_some(&mut params, "allowPastEndTime", self.allow_past_end_time.map(|v| v.to_field()));

        Ok(AlgoParams {
            strategy: "DarkIce".to_string(),
            params,
        })
    }
}
// === Accumulate/Distribute Builder ===

/// Builder for Accumulate/Distribute (AD) algorithmic orders.
///
/// Slices an order into random increments at random intervals to disguise
/// trading intent.
///
/// # Examples
///
/// ```no_run
/// use ibapi::orders::builder::accumulate_distribute;
///
/// let algo = accumulate_distribute()
///     .component_size(100)
///     .time_between_orders(60)
///     .randomize_time_20(true)
///     .randomize_size_55(true)
///     .build()?;
/// # Ok::<(), ibapi::builder::ValidationError>(())
/// ```
#[derive(Debug, Clone, Default)]
#[must_use = "AccumulateDistributeBuilder does nothing until you call .build()"]
pub struct AccumulateDistributeBuilder {
    component_size: Option<i32>,
    time_between_orders: Option<i32>,
    randomize_time_20: Option<bool>,
    randomize_size_55: Option<bool>,
    give_up: Option<i32>,
    catch_up: Option<bool>,
    wait_for_fill: Option<bool>,
    active_time_start: Option<String>,
    active_time_end: Option<String>,
}

impl AccumulateDistributeBuilder {
    /// Create a new Accumulate/Distribute builder.
    /// Same as [`accumulate_distribute()`](crate::orders::builder::accumulate_distribute).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::AccumulateDistributeBuilder;
    ///
    /// let algo = AccumulateDistributeBuilder::new().build()?;
    /// assert_eq!(algo.strategy, "AD");
    /// assert!(algo.params.is_empty());
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the size of each component slice.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::accumulate_distribute;
    ///
    /// let algo = accumulate_distribute().component_size(100).build()?;
    /// assert_eq!(algo.params[0].tag, "componentSize");
    /// assert_eq!(algo.params[0].value, "100");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn component_size(mut self, size: i32) -> Self {
        self.component_size = Some(size);
        self
    }

    /// Set the seconds between component orders.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::accumulate_distribute;
    ///
    /// let algo = accumulate_distribute().time_between_orders(60).build()?;
    /// assert_eq!(algo.params[0].tag, "timeBetweenOrders");
    /// assert_eq!(algo.params[0].value, "60");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn time_between_orders(mut self, seconds: i32) -> Self {
        self.time_between_orders = Some(seconds);
        self
    }

    /// Randomize the time interval by ±20%.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::accumulate_distribute;
    ///
    /// let algo = accumulate_distribute().randomize_time_20(true).build()?;
    /// assert_eq!(algo.params[0].tag, "randomizeTime20");
    /// assert_eq!(algo.params[0].value, "1");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn randomize_time_20(mut self, randomize: bool) -> Self {
        self.randomize_time_20 = Some(randomize);
        self
    }

    /// Randomize the component size by ±55%.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::accumulate_distribute;
    ///
    /// let algo = accumulate_distribute().randomize_size_55(true).build()?;
    /// assert_eq!(algo.params[0].tag, "randomizeSize55");
    /// assert_eq!(algo.params[0].value, "1");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn randomize_size_55(mut self, randomize: bool) -> Self {
        self.randomize_size_55 = Some(randomize);
        self
    }

    /// Set the give-up account.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::accumulate_distribute;
    ///
    /// let algo = accumulate_distribute().give_up(1).build()?;
    /// assert_eq!(algo.params[0].tag, "giveUp");
    /// assert_eq!(algo.params[0].value, "1");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn give_up(mut self, give_up: i32) -> Self {
        self.give_up = Some(give_up);
        self
    }

    /// Catch up in time if the algo falls behind.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::accumulate_distribute;
    ///
    /// let algo = accumulate_distribute().catch_up(true).build()?;
    /// assert_eq!(algo.params[0].tag, "catchUp");
    /// assert_eq!(algo.params[0].value, "1");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn catch_up(mut self, catch_up: bool) -> Self {
        self.catch_up = Some(catch_up);
        self
    }

    /// Wait for the previous component to fill before submitting the next.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::accumulate_distribute;
    ///
    /// let algo = accumulate_distribute().wait_for_fill(true).build()?;
    /// assert_eq!(algo.params[0].tag, "waitForFill");
    /// assert_eq!(algo.params[0].value, "1");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn wait_for_fill(mut self, wait: bool) -> Self {
        self.wait_for_fill = Some(wait);
        self
    }

    /// Set the active period start time, e.g. "12:00:00" as in IB's sample.
    ///
    /// IB's sample notes the zone in these times is ignored and taken as GMT (not live-verified).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::accumulate_distribute;
    ///
    /// let algo = accumulate_distribute().active_time_start("12:00:00").build()?;
    /// assert_eq!(algo.params[0].tag, "activeTimeStart");
    /// assert_eq!(algo.params[0].value, "12:00:00");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn active_time_start(mut self, time: impl Into<String>) -> Self {
        self.active_time_start = Some(time.into());
        self
    }

    /// Set the active period end time, e.g. "16:00:00" as in IB's sample.
    ///
    /// IB's sample notes the zone in these times is ignored and taken as GMT (not live-verified).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::accumulate_distribute;
    ///
    /// let algo = accumulate_distribute().active_time_end("16:00:00").build()?;
    /// assert_eq!(algo.params[0].tag, "activeTimeEnd");
    /// assert_eq!(algo.params[0].value, "16:00:00");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn active_time_end(mut self, time: impl Into<String>) -> Self {
        self.active_time_end = Some(time.into());
        self
    }

    /// Build the algo parameters.
    ///
    /// Never fails; returns `Result` for uniformity with the validating builders.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::accumulate_distribute;
    ///
    /// let algo = accumulate_distribute()
    ///     .component_size(100)
    ///     .time_between_orders(60)
    ///     .randomize_time_20(true)
    ///     .active_time_start("12:00:00")
    ///     .active_time_end("16:00:00")
    ///     .build()?;
    /// assert_eq!(algo.strategy, "AD");
    /// assert_eq!(algo.params.len(), 5);
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    ///
    /// Attach it to an order:
    ///
    /// ```no_run
    /// # #[cfg(feature = "async")]
    /// # async fn run(client: &ibapi::Client, contract: &ibapi::contracts::Contract) -> Result<(), ibapi::Error> {
    /// use ibapi::orders::builder::accumulate_distribute;
    ///
    /// let algo = accumulate_distribute().component_size(100).build()?;
    /// let order_id = client.order(contract).buy(1000).limit(150.0).algo(algo).submit().await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn build(self) -> Result<AlgoParams, ValidationError> {
        let mut params = Vec::new();

        push_param_if_some(&mut params, "componentSize", self.component_size.map(|v| v.to_string()));
        push_param_if_some(&mut params, "timeBetweenOrders", self.time_between_orders.map(|v| v.to_string()));
        push_param_if_some(&mut params, "randomizeTime20", self.randomize_time_20.map(|v| v.to_field()));
        push_param_if_some(&mut params, "randomizeSize55", self.randomize_size_55.map(|v| v.to_field()));
        push_param_if_some(&mut params, "giveUp", self.give_up.map(|v| v.to_string()));
        push_param_if_some(&mut params, "catchUp", self.catch_up.map(|v| v.to_field()));
        push_param_if_some(&mut params, "waitForFill", self.wait_for_fill.map(|v| v.to_field()));
        push_param_if_some(&mut params, "activeTimeStart", self.active_time_start);
        push_param_if_some(&mut params, "activeTimeEnd", self.active_time_end);

        Ok(AlgoParams {
            strategy: "AD".to_string(),
            params,
        })
    }
}
// === Balance Impact Risk Builder ===

/// Builder for Balance Impact Risk algorithmic orders.
///
/// Balances market impact against the risk of adverse price movement.
///
/// # Examples
///
/// ```no_run
/// use ibapi::orders::builder::{balance_impact_risk, RiskAversion};
///
/// let algo = balance_impact_risk()
///     .max_pct_vol(0.2)
///     .risk_aversion(RiskAversion::Neutral)
///     .force_completion(true)
///     .build()?;
/// # Ok::<(), ibapi::builder::ValidationError>(())
/// ```
#[derive(Debug, Clone, Default)]
#[must_use = "BalanceImpactRiskBuilder does nothing until you call .build()"]
pub struct BalanceImpactRiskBuilder {
    max_pct_vol: Option<f64>,
    risk_aversion: Option<RiskAversion>,
    force_completion: Option<bool>,
}

impl BalanceImpactRiskBuilder {
    /// Create a new Balance Impact Risk builder.
    /// Same as [`balance_impact_risk()`](crate::orders::builder::balance_impact_risk).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::BalanceImpactRiskBuilder;
    ///
    /// let algo = BalanceImpactRiskBuilder::new().build()?;
    /// assert_eq!(algo.strategy, "BalanceImpactRisk");
    /// assert!(algo.params.is_empty());
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// Set maximum participation rate (must be 10-50% per IB requirements).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::balance_impact_risk;
    ///
    /// let algo = balance_impact_risk().max_pct_vol(0.2).build()?;
    /// assert_eq!(algo.params[0].tag, "maxPctVol");
    /// assert_eq!(algo.params[0].value, "0.2");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn max_pct_vol(mut self, pct: f64) -> Self {
        self.max_pct_vol = Some(pct);
        self
    }

    /// Set risk aversion level.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::{balance_impact_risk, RiskAversion};
    ///
    /// let algo = balance_impact_risk().risk_aversion(RiskAversion::Passive).build()?;
    /// assert_eq!(algo.params[0].tag, "riskAversion");
    /// assert_eq!(algo.params[0].value, "Passive");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn risk_aversion(mut self, risk: RiskAversion) -> Self {
        self.risk_aversion = Some(risk);
        self
    }

    /// Force completion of the order.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::balance_impact_risk;
    ///
    /// let algo = balance_impact_risk().force_completion(true).build()?;
    /// assert_eq!(algo.params[0].tag, "forceCompletion");
    /// assert_eq!(algo.params[0].value, "1");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn force_completion(mut self, force: bool) -> Self {
        self.force_completion = Some(force);
        self
    }

    /// Build the algo parameters.
    ///
    /// Returns an error if `max_pct_vol` is set but outside the 10-50% range.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::balance_impact_risk;
    ///
    /// let algo = balance_impact_risk().max_pct_vol(0.2).build()?;
    /// assert_eq!(algo.strategy, "BalanceImpactRisk");
    ///
    /// // Participation rates outside 10-50% are rejected.
    /// assert!(balance_impact_risk().max_pct_vol(0.9).build().is_err());
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    ///
    /// Attach it to an order:
    ///
    /// ```no_run
    /// # #[cfg(feature = "async")]
    /// # async fn run(client: &ibapi::Client, contract: &ibapi::contracts::Contract) -> Result<(), ibapi::Error> {
    /// use ibapi::orders::builder::balance_impact_risk;
    ///
    /// let algo = balance_impact_risk().max_pct_vol(0.2).build()?;
    /// let order_id = client.order(contract).buy(1000).limit(150.0).algo(algo).submit().await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn build(self) -> Result<AlgoParams, ValidationError> {
        let mut params = Vec::new();

        push_pct_vol_if_some(&mut params, "max_pct_vol", "maxPctVol", self.max_pct_vol)?;
        push_param_if_some(&mut params, "riskAversion", self.risk_aversion.map(|v| v.as_str().to_string()));
        push_param_if_some(&mut params, "forceCompletion", self.force_completion.map(|v| v.to_field()));

        Ok(AlgoParams {
            strategy: "BalanceImpactRisk".to_string(),
            params,
        })
    }
}
// === Minimise Impact Builder ===

/// Builder for Minimise Impact (MinImpact) algorithmic orders.
///
/// Slices the order to achieve the market average with minimal impact.
///
/// # Examples
///
/// ```no_run
/// use ibapi::orders::builder::minimise_impact;
///
/// let algo = minimise_impact()
///     .max_pct_vol(0.2)
///     .build()?;
/// # Ok::<(), ibapi::builder::ValidationError>(())
/// ```
#[derive(Debug, Clone, Default)]
#[must_use = "MinimiseImpactBuilder does nothing until you call .build()"]
pub struct MinimiseImpactBuilder {
    max_pct_vol: Option<f64>,
}

impl MinimiseImpactBuilder {
    /// Create a new Minimise Impact builder.
    /// Same as [`minimise_impact()`](crate::orders::builder::minimise_impact).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::MinimiseImpactBuilder;
    ///
    /// let algo = MinimiseImpactBuilder::new().build()?;
    /// assert_eq!(algo.strategy, "MinImpact");
    /// assert!(algo.params.is_empty());
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// Set maximum participation rate (must be 10-50% per IB requirements).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::minimise_impact;
    ///
    /// let algo = minimise_impact().max_pct_vol(0.2).build()?;
    /// assert_eq!(algo.params[0].tag, "maxPctVol");
    /// assert_eq!(algo.params[0].value, "0.2");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn max_pct_vol(mut self, pct: f64) -> Self {
        self.max_pct_vol = Some(pct);
        self
    }

    /// Build the algo parameters.
    ///
    /// Returns an error if `max_pct_vol` is set but outside the 10-50% range.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::minimise_impact;
    ///
    /// let algo = minimise_impact().max_pct_vol(0.2).build()?;
    /// assert_eq!(algo.strategy, "MinImpact");
    ///
    /// // Participation rates outside 10-50% are rejected.
    /// assert!(minimise_impact().max_pct_vol(0.9).build().is_err());
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    ///
    /// Attach it to an order:
    ///
    /// ```no_run
    /// # #[cfg(feature = "async")]
    /// # async fn run(client: &ibapi::Client, contract: &ibapi::contracts::Contract) -> Result<(), ibapi::Error> {
    /// use ibapi::orders::builder::minimise_impact;
    ///
    /// let algo = minimise_impact().max_pct_vol(0.2).build()?;
    /// let order_id = client.order(contract).buy(1000).limit(150.0).algo(algo).submit().await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn build(self) -> Result<AlgoParams, ValidationError> {
        let mut params = Vec::new();

        push_pct_vol_if_some(&mut params, "max_pct_vol", "maxPctVol", self.max_pct_vol)?;

        Ok(AlgoParams {
            strategy: "MinImpact".to_string(),
            params,
        })
    }
}
// === Price Variant Percentage of Volume Builder ===

/// Builder for Price Variant Percentage of Volume (PctVolPx) algorithmic orders.
///
/// Participation rate varies with the market price: tracks at `pct_vol`,
/// adjusts by `delta_pct_vol` as price moves, and stays bounded by
/// `min_pct_vol_4_px` / `max_pct_vol_4_px`. All four percentage fields are
/// validated to IB's 10-50% range.
///
/// # Examples
///
/// ```no_run
/// use ibapi::orders::builder::pct_vol_price;
///
/// let algo = pct_vol_price()
///     .pct_vol(0.2)
///     .delta_pct_vol(0.1)
///     .min_pct_vol_4_px(0.1)
///     .max_pct_vol_4_px(0.4)
///     .start_time("09:30:00 US/Eastern")
///     .end_time("16:00:00 US/Eastern")
///     .build()?;
/// # Ok::<(), ibapi::builder::ValidationError>(())
/// ```
#[derive(Debug, Clone, Default)]
#[must_use = "PctVolPriceBuilder does nothing until you call .build()"]
pub struct PctVolPriceBuilder {
    pct_vol: Option<f64>,
    delta_pct_vol: Option<f64>,
    min_pct_vol_4_px: Option<f64>,
    max_pct_vol_4_px: Option<f64>,
    start_time: Option<String>,
    end_time: Option<String>,
    no_take_liq: Option<bool>,
}

impl PctVolPriceBuilder {
    /// Create a new PctVolPx builder.
    /// Same as [`pct_vol_price()`](crate::orders::builder::pct_vol_price).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::PctVolPriceBuilder;
    ///
    /// let algo = PctVolPriceBuilder::new().build()?;
    /// assert_eq!(algo.strategy, "PctVolPx");
    /// assert!(algo.params.is_empty());
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the base participation rate (must be 10-50% per IB requirements).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::pct_vol_price;
    ///
    /// let algo = pct_vol_price().pct_vol(0.2).build()?;
    /// assert_eq!(algo.params[0].tag, "pctVol");
    /// assert_eq!(algo.params[0].value, "0.2");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn pct_vol(mut self, pct: f64) -> Self {
        self.pct_vol = Some(pct);
        self
    }

    /// Set the rate delta applied as price moves (must be 10-50%).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::pct_vol_price;
    ///
    /// let algo = pct_vol_price().delta_pct_vol(0.2).build()?;
    /// assert_eq!(algo.params[0].tag, "deltaPctVol");
    /// assert_eq!(algo.params[0].value, "0.2");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn delta_pct_vol(mut self, delta: f64) -> Self {
        self.delta_pct_vol = Some(delta);
        self
    }

    /// Set the minimum participation rate bound (must be 10-50%).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::pct_vol_price;
    ///
    /// let algo = pct_vol_price().min_pct_vol_4_px(0.2).build()?;
    /// assert_eq!(algo.params[0].tag, "minPctVol4Px");
    /// assert_eq!(algo.params[0].value, "0.2");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn min_pct_vol_4_px(mut self, pct: f64) -> Self {
        self.min_pct_vol_4_px = Some(pct);
        self
    }

    /// Set the maximum participation rate bound (must be 10-50%).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::pct_vol_price;
    ///
    /// let algo = pct_vol_price().max_pct_vol_4_px(0.2).build()?;
    /// assert_eq!(algo.params[0].tag, "maxPctVol4Px");
    /// assert_eq!(algo.params[0].value, "0.2");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn max_pct_vol_4_px(mut self, pct: f64) -> Self {
        self.max_pct_vol_4_px = Some(pct);
        self
    }

    /// Set start time (format: "HH:MM:SS TZ", e.g., "09:30:00 US/Eastern").
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::pct_vol_price;
    ///
    /// let algo = pct_vol_price().start_time("09:30:00 US/Eastern").build()?;
    /// assert_eq!(algo.params[0].tag, "startTime");
    /// assert_eq!(algo.params[0].value, "09:30:00 US/Eastern");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn start_time(mut self, time: impl Into<String>) -> Self {
        self.start_time = Some(time.into());
        self
    }

    /// Set end time (format: "HH:MM:SS TZ", e.g., "16:00:00 US/Eastern").
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::pct_vol_price;
    ///
    /// let algo = pct_vol_price().end_time("16:00:00 US/Eastern").build()?;
    /// assert_eq!(algo.params[0].tag, "endTime");
    /// assert_eq!(algo.params[0].value, "16:00:00 US/Eastern");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn end_time(mut self, time: impl Into<String>) -> Self {
        self.end_time = Some(time.into());
        self
    }

    /// Passive only - do not take liquidity.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::pct_vol_price;
    ///
    /// let algo = pct_vol_price().no_take_liq(true).build()?;
    /// assert_eq!(algo.params[0].tag, "noTakeLiq");
    /// assert_eq!(algo.params[0].value, "1");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn no_take_liq(mut self, no_take: bool) -> Self {
        self.no_take_liq = Some(no_take);
        self
    }

    /// Build the algo parameters.
    ///
    /// Returns an error if any of `pct_vol`, `delta_pct_vol`,
    /// `min_pct_vol_4_px`, or `max_pct_vol_4_px` is set but outside IB's
    /// 10-50% range.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::pct_vol_price;
    ///
    /// let algo = pct_vol_price().pct_vol(0.2).build()?;
    /// assert_eq!(algo.strategy, "PctVolPx");
    ///
    /// // Participation rates outside 10-50% are rejected.
    /// assert!(pct_vol_price().pct_vol(0.9).build().is_err());
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    ///
    /// Attach it to an order:
    ///
    /// ```no_run
    /// # #[cfg(feature = "async")]
    /// # async fn run(client: &ibapi::Client, contract: &ibapi::contracts::Contract) -> Result<(), ibapi::Error> {
    /// use ibapi::orders::builder::pct_vol_price;
    ///
    /// let algo = pct_vol_price().pct_vol(0.2).build()?;
    /// let order_id = client.order(contract).buy(1000).limit(150.0).algo(algo).submit().await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn build(self) -> Result<AlgoParams, ValidationError> {
        let mut params = Vec::new();

        push_pct_vol_if_some(&mut params, "pct_vol", "pctVol", self.pct_vol)?;
        push_pct_vol_if_some(&mut params, "delta_pct_vol", "deltaPctVol", self.delta_pct_vol)?;
        push_pct_vol_if_some(&mut params, "min_pct_vol_4_px", "minPctVol4Px", self.min_pct_vol_4_px)?;
        push_pct_vol_if_some(&mut params, "max_pct_vol_4_px", "maxPctVol4Px", self.max_pct_vol_4_px)?;
        push_param_if_some(&mut params, "startTime", self.start_time);
        push_param_if_some(&mut params, "endTime", self.end_time);
        push_param_if_some(&mut params, "noTakeLiq", self.no_take_liq.map(|v| v.to_field()));

        Ok(AlgoParams {
            strategy: "PctVolPx".to_string(),
            params,
        })
    }
}
// === Size Variant Percentage of Volume Builder ===

/// Builder for Size Variant Percentage of Volume (PctVolSz) algorithmic orders.
///
/// Participation rate varies linearly from `start_pct_vol` to `end_pct_vol`
/// as the order is filled.
///
/// # Examples
///
/// ```no_run
/// use ibapi::orders::builder::pct_vol_size;
///
/// let algo = pct_vol_size()
///     .start_pct_vol(0.1)
///     .end_pct_vol(0.4)
///     .start_time("09:30:00 US/Eastern")
///     .end_time("16:00:00 US/Eastern")
///     .build()?;
/// # Ok::<(), ibapi::builder::ValidationError>(())
/// ```
#[derive(Debug, Clone, Default)]
#[must_use = "PctVolSizeBuilder does nothing until you call .build()"]
pub struct PctVolSizeBuilder {
    start_pct_vol: Option<f64>,
    end_pct_vol: Option<f64>,
    start_time: Option<String>,
    end_time: Option<String>,
    no_take_liq: Option<bool>,
}

impl PctVolSizeBuilder {
    /// Create a new PctVolSz builder.
    /// Same as [`pct_vol_size()`](crate::orders::builder::pct_vol_size).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::PctVolSizeBuilder;
    ///
    /// let algo = PctVolSizeBuilder::new().build()?;
    /// assert_eq!(algo.strategy, "PctVolSz");
    /// assert!(algo.params.is_empty());
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the participation rate at the start (must be 10-50%).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::pct_vol_size;
    ///
    /// let algo = pct_vol_size().start_pct_vol(0.2).build()?;
    /// assert_eq!(algo.params[0].tag, "startPctVol");
    /// assert_eq!(algo.params[0].value, "0.2");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn start_pct_vol(mut self, pct: f64) -> Self {
        self.start_pct_vol = Some(pct);
        self
    }

    /// Set the participation rate at the end (must be 10-50%).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::pct_vol_size;
    ///
    /// let algo = pct_vol_size().end_pct_vol(0.2).build()?;
    /// assert_eq!(algo.params[0].tag, "endPctVol");
    /// assert_eq!(algo.params[0].value, "0.2");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn end_pct_vol(mut self, pct: f64) -> Self {
        self.end_pct_vol = Some(pct);
        self
    }

    /// Set start time (format: "HH:MM:SS TZ", e.g., "09:30:00 US/Eastern").
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::pct_vol_size;
    ///
    /// let algo = pct_vol_size().start_time("09:30:00 US/Eastern").build()?;
    /// assert_eq!(algo.params[0].tag, "startTime");
    /// assert_eq!(algo.params[0].value, "09:30:00 US/Eastern");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn start_time(mut self, time: impl Into<String>) -> Self {
        self.start_time = Some(time.into());
        self
    }

    /// Set end time (format: "HH:MM:SS TZ", e.g., "16:00:00 US/Eastern").
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::pct_vol_size;
    ///
    /// let algo = pct_vol_size().end_time("16:00:00 US/Eastern").build()?;
    /// assert_eq!(algo.params[0].tag, "endTime");
    /// assert_eq!(algo.params[0].value, "16:00:00 US/Eastern");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn end_time(mut self, time: impl Into<String>) -> Self {
        self.end_time = Some(time.into());
        self
    }

    /// Passive only - do not take liquidity.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::pct_vol_size;
    ///
    /// let algo = pct_vol_size().no_take_liq(true).build()?;
    /// assert_eq!(algo.params[0].tag, "noTakeLiq");
    /// assert_eq!(algo.params[0].value, "1");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn no_take_liq(mut self, no_take: bool) -> Self {
        self.no_take_liq = Some(no_take);
        self
    }

    /// Build the algo parameters.
    ///
    /// Returns an error if `start_pct_vol` or `end_pct_vol` is set but
    /// outside the 10-50% range.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::pct_vol_size;
    ///
    /// let algo = pct_vol_size().start_pct_vol(0.2).build()?;
    /// assert_eq!(algo.strategy, "PctVolSz");
    ///
    /// // Participation rates outside 10-50% are rejected.
    /// assert!(pct_vol_size().start_pct_vol(0.9).build().is_err());
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    ///
    /// Attach it to an order:
    ///
    /// ```no_run
    /// # #[cfg(feature = "async")]
    /// # async fn run(client: &ibapi::Client, contract: &ibapi::contracts::Contract) -> Result<(), ibapi::Error> {
    /// use ibapi::orders::builder::pct_vol_size;
    ///
    /// let algo = pct_vol_size().start_pct_vol(0.2).build()?;
    /// let order_id = client.order(contract).buy(1000).limit(150.0).algo(algo).submit().await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn build(self) -> Result<AlgoParams, ValidationError> {
        build_windowed_pct_vol(
            "PctVolSz",
            self.start_pct_vol,
            self.end_pct_vol,
            self.start_time,
            self.end_time,
            self.no_take_liq,
        )
    }
}

// === Time Variant Percentage of Volume Builder ===

/// Builder for Time Variant Percentage of Volume (PctVolTm) algorithmic orders.
///
/// Participation rate varies linearly from `start_pct_vol` to `end_pct_vol`
/// over the active time window.
///
/// # Examples
///
/// ```no_run
/// use ibapi::orders::builder::pct_vol_time;
///
/// let algo = pct_vol_time()
///     .start_pct_vol(0.1)
///     .end_pct_vol(0.4)
///     .start_time("09:30:00 US/Eastern")
///     .end_time("16:00:00 US/Eastern")
///     .build()?;
/// # Ok::<(), ibapi::builder::ValidationError>(())
/// ```
#[derive(Debug, Clone, Default)]
#[must_use = "PctVolTimeBuilder does nothing until you call .build()"]
pub struct PctVolTimeBuilder {
    start_pct_vol: Option<f64>,
    end_pct_vol: Option<f64>,
    start_time: Option<String>,
    end_time: Option<String>,
    no_take_liq: Option<bool>,
}

impl PctVolTimeBuilder {
    /// Create a new PctVolTm builder.
    /// Same as [`pct_vol_time()`](crate::orders::builder::pct_vol_time).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::PctVolTimeBuilder;
    ///
    /// let algo = PctVolTimeBuilder::new().build()?;
    /// assert_eq!(algo.strategy, "PctVolTm");
    /// assert!(algo.params.is_empty());
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the participation rate at the start (must be 10-50%).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::pct_vol_time;
    ///
    /// let algo = pct_vol_time().start_pct_vol(0.2).build()?;
    /// assert_eq!(algo.params[0].tag, "startPctVol");
    /// assert_eq!(algo.params[0].value, "0.2");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn start_pct_vol(mut self, pct: f64) -> Self {
        self.start_pct_vol = Some(pct);
        self
    }

    /// Set the participation rate at the end (must be 10-50%).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::pct_vol_time;
    ///
    /// let algo = pct_vol_time().end_pct_vol(0.2).build()?;
    /// assert_eq!(algo.params[0].tag, "endPctVol");
    /// assert_eq!(algo.params[0].value, "0.2");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn end_pct_vol(mut self, pct: f64) -> Self {
        self.end_pct_vol = Some(pct);
        self
    }

    /// Set start time (format: "HH:MM:SS TZ", e.g., "09:30:00 US/Eastern").
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::pct_vol_time;
    ///
    /// let algo = pct_vol_time().start_time("09:30:00 US/Eastern").build()?;
    /// assert_eq!(algo.params[0].tag, "startTime");
    /// assert_eq!(algo.params[0].value, "09:30:00 US/Eastern");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn start_time(mut self, time: impl Into<String>) -> Self {
        self.start_time = Some(time.into());
        self
    }

    /// Set end time (format: "HH:MM:SS TZ", e.g., "16:00:00 US/Eastern").
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::pct_vol_time;
    ///
    /// let algo = pct_vol_time().end_time("16:00:00 US/Eastern").build()?;
    /// assert_eq!(algo.params[0].tag, "endTime");
    /// assert_eq!(algo.params[0].value, "16:00:00 US/Eastern");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn end_time(mut self, time: impl Into<String>) -> Self {
        self.end_time = Some(time.into());
        self
    }

    /// Passive only - do not take liquidity.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::pct_vol_time;
    ///
    /// let algo = pct_vol_time().no_take_liq(true).build()?;
    /// assert_eq!(algo.params[0].tag, "noTakeLiq");
    /// assert_eq!(algo.params[0].value, "1");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn no_take_liq(mut self, no_take: bool) -> Self {
        self.no_take_liq = Some(no_take);
        self
    }

    /// Build the algo parameters.
    ///
    /// Returns an error if `start_pct_vol` or `end_pct_vol` is set but
    /// outside the 10-50% range.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::pct_vol_time;
    ///
    /// let algo = pct_vol_time().start_pct_vol(0.2).build()?;
    /// assert_eq!(algo.strategy, "PctVolTm");
    ///
    /// // Participation rates outside 10-50% are rejected.
    /// assert!(pct_vol_time().start_pct_vol(0.9).build().is_err());
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    ///
    /// Attach it to an order:
    ///
    /// ```no_run
    /// # #[cfg(feature = "async")]
    /// # async fn run(client: &ibapi::Client, contract: &ibapi::contracts::Contract) -> Result<(), ibapi::Error> {
    /// use ibapi::orders::builder::pct_vol_time;
    ///
    /// let algo = pct_vol_time().start_pct_vol(0.2).build()?;
    /// let order_id = client.order(contract).buy(1000).limit(150.0).algo(algo).submit().await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn build(self) -> Result<AlgoParams, ValidationError> {
        build_windowed_pct_vol(
            "PctVolTm",
            self.start_pct_vol,
            self.end_pct_vol,
            self.start_time,
            self.end_time,
            self.no_take_liq,
        )
    }
}

// === AccuDistr Builder ===

/// Builder for AccuDistr algorithmic orders.
///
/// AccuDistr is a separate IBKR algorithm from `AD` (Accumulate/Distribute).
/// It exposes a smaller set of parameters and adds an explicit time zone
/// (`active_time_tz`) and a `route_order_type` knob. Strategy string on the
/// wire is `"AccuDistr"`.
///
/// `route_order_type` is the [`OrderType`] of the child orders (IBKR's sample
/// code uses `LMT`, `MKT` and `REL`). The IBKR algo docs page does not
/// enumerate the parameters of this algo; the parameter shape is taken from
/// the canonical Testbed sample (`samples/CSharp/Testbed/AvailableAlgoParams.cs`).
///
/// # Examples
///
/// ```no_run
/// use ibapi::orders::builder::accu_distr;
/// use ibapi::orders::OrderType;
///
/// let algo = accu_distr()
///     .time_between_orders(60)
///     .route_order_type(OrderType::Limit)
///     .component_size(100)
///     .active_time_start("10:00:00")
///     .active_time_end("11:00:00")
///     .active_time_tz("US/Eastern")
///     .build()?;
/// # Ok::<(), ibapi::builder::ValidationError>(())
/// ```
#[derive(Debug, Clone, Default)]
#[must_use = "AccuDistrBuilder does nothing until you call .build()"]
pub struct AccuDistrBuilder {
    time_between_orders: Option<i32>,
    route_order_type: Option<OrderType>,
    component_size: Option<i32>,
    active_time_start: Option<String>,
    active_time_end: Option<String>,
    active_time_tz: Option<String>,
}

impl AccuDistrBuilder {
    /// Create a new AccuDistr builder.
    /// Same as [`accu_distr()`](crate::orders::builder::accu_distr).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::AccuDistrBuilder;
    ///
    /// let algo = AccuDistrBuilder::new().build()?;
    /// assert_eq!(algo.strategy, "AccuDistr");
    /// assert!(algo.params.is_empty());
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the seconds between component orders.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::accu_distr;
    ///
    /// let algo = accu_distr().time_between_orders(60).build()?;
    /// assert_eq!(algo.params[0].tag, "timeBetweenOrders");
    /// assert_eq!(algo.params[0].value, "60");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn time_between_orders(mut self, seconds: i32) -> Self {
        self.time_between_orders = Some(seconds);
        self
    }

    /// Set the order type of the child orders (e.g. `Limit`, `Market`, `Relative`).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::accu_distr;
    /// use ibapi::orders::OrderType;
    ///
    /// let algo = accu_distr().route_order_type(OrderType::Limit).build()?;
    /// assert_eq!(algo.params[0].tag, "routeOrderType");
    /// assert_eq!(algo.params[0].value, "LMT");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn route_order_type(mut self, order_type: OrderType) -> Self {
        self.route_order_type = Some(order_type);
        self
    }

    /// Set the size of each component slice.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::accu_distr;
    ///
    /// let algo = accu_distr().component_size(100).build()?;
    /// assert_eq!(algo.params[0].tag, "componentSize");
    /// assert_eq!(algo.params[0].value, "100");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn component_size(mut self, size: i32) -> Self {
        self.component_size = Some(size);
        self
    }

    /// Set the active period start time as "HH:MM:SS", with the zone set by
    /// [`active_time_tz`](Self::active_time_tz), as the IB sample does.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::accu_distr;
    ///
    /// let algo = accu_distr().active_time_start("10:00:00").build()?;
    /// assert_eq!(algo.params[0].tag, "activeTimeStart");
    /// assert_eq!(algo.params[0].value, "10:00:00");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn active_time_start(mut self, time: impl Into<String>) -> Self {
        self.active_time_start = Some(time.into());
        self
    }

    /// Set the active period end time as "HH:MM:SS", with the zone set by
    /// [`active_time_tz`](Self::active_time_tz), as the IB sample does.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::accu_distr;
    ///
    /// let algo = accu_distr().active_time_end("11:00:00").build()?;
    /// assert_eq!(algo.params[0].tag, "activeTimeEnd");
    /// assert_eq!(algo.params[0].value, "11:00:00");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn active_time_end(mut self, time: impl Into<String>) -> Self {
        self.active_time_end = Some(time.into());
        self
    }

    /// Set the time zone for `active_time_start` / `active_time_end`
    /// (e.g., "US/Eastern", "GMT").
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::accu_distr;
    ///
    /// let algo = accu_distr().active_time_tz("US/Eastern").build()?;
    /// assert_eq!(algo.params[0].tag, "activeTimeTz");
    /// assert_eq!(algo.params[0].value, "US/Eastern");
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    pub fn active_time_tz(mut self, tz: impl Into<String>) -> Self {
        self.active_time_tz = Some(tz.into());
        self
    }

    /// Build the algo parameters.
    ///
    /// Never fails; returns `Result` for uniformity with the validating builders.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::builder::accu_distr;
    /// use ibapi::orders::OrderType;
    ///
    /// let algo = accu_distr()
    ///     .time_between_orders(5)
    ///     .route_order_type(OrderType::Market)
    ///     .component_size(100)
    ///     .active_time_start("10:00:00")
    ///     .active_time_end("11:00:00")
    ///     .active_time_tz("US/Eastern")
    ///     .build()?;
    /// assert_eq!(algo.strategy, "AccuDistr");
    /// assert_eq!(algo.params.len(), 6);
    /// # Ok::<(), ibapi::builder::ValidationError>(())
    /// ```
    ///
    /// Attach it to an order:
    ///
    /// ```no_run
    /// # #[cfg(feature = "async")]
    /// # async fn run(client: &ibapi::Client, contract: &ibapi::contracts::Contract) -> Result<(), ibapi::Error> {
    /// use ibapi::orders::builder::accu_distr;
    ///
    /// let algo = accu_distr().time_between_orders(5).build()?;
    /// let order_id = client.order(contract).buy(1000).limit(150.0).algo(algo).submit().await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn build(self) -> Result<AlgoParams, ValidationError> {
        let mut params = Vec::new();

        push_param_if_some(&mut params, "timeBetweenOrders", self.time_between_orders.map(|v| v.to_string()));
        push_param_if_some(&mut params, "routeOrderType", self.route_order_type.map(|t| t.as_str().to_owned()));
        push_param_if_some(&mut params, "componentSize", self.component_size.map(|v| v.to_string()));
        push_param_if_some(&mut params, "activeTimeStart", self.active_time_start);
        push_param_if_some(&mut params, "activeTimeEnd", self.active_time_end);
        push_param_if_some(&mut params, "activeTimeTz", self.active_time_tz);

        Ok(AlgoParams {
            strategy: "AccuDistr".to_string(),
            params,
        })
    }
}
#[cfg(test)]
#[path = "algo_builders_tests.rs"]
mod tests;
