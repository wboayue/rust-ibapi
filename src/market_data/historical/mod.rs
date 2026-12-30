//! Historical market data API.
//!
//! ## Canonical paths
//!
//! Historical-data methods are inherent methods on `ibapi::Client` — call
//! `client.historical_data(...)`, `client.historical_ticks(...)`,
//! etc. The public types (`Bar`, `BarSize`, `WhatToShow`, and the per-tick
//! payload types) live at
//! `ibapi::market_data::historical::*` and via `ibapi::prelude::*`.
//!
//! The `historical::sync` and `historical::r#async` submodules where the impls
//! live are crate-private.

use std::fmt::{self, Debug, Display};
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use time::macros::format_description;
use time::{Date, OffsetDateTime};

use crate::builder::ValidationError;
use crate::common::error_helpers;
use crate::common::request_helpers::{CancellableOneShot, OneShotKind};
use crate::contracts::SecurityType;
use crate::market_data::common::{trade_series, TradeSeries};
use crate::messages::{
    IncomingMessages, Notice, ResponseMessage, NO_SECURITY_DEFINITION_CODE, REQUEST_VALIDATION_CODE, WHAT_TO_SHOW_SUBSTITUTED_CODE,
};
use crate::protocol::Features;
use crate::subscriptions::{DecoderContext, StreamDecoder};
use crate::{Error, ToField};

pub(crate) mod common;

mod builder;
mod pacer;
pub use builder::{
    date_spec, tick_anchor, HistoricalDataBuilder, HistoricalScheduleBuilder, HistoricalTickRows, HistoricalTicksBetweenBuilder,
    HistoricalTicksBuilder, PagingStop, TicksBetween, TicksBetweenError, TicksInterruptedError,
};
pub use pacer::HistoricalPacer;

mod completion;
pub use completion::{BarCompletion, StreamedBar};

pub use super::{QuoteSide, TickAttributeBidAsk, TickAttributeLast, TickBidAsk, TickLast, TickMidpoint};

#[cfg(feature = "sync")]
pub(crate) mod sync;

#[cfg(feature = "async")]
pub(crate) mod r#async;

/// Timestamp of a historical bar.
///
/// Daily (and longer) bars carry only a calendar date (`YYYYMMDD` on the
/// wire); intraday bars carry a full UTC datetime (unix seconds on the wire).
/// `BarTimestamp` preserves that distinction instead of coercing daily bars to
/// midnight UTC.
///
/// # Examples
///
/// ```no_run
/// use ibapi::market_data::historical::BarTimestamp;
///
/// fn format_bar_time(ts: &BarTimestamp) -> String {
///     match ts {
///         BarTimestamp::Date(d) => format!("{d}"),
///         BarTimestamp::DateTime(dt) => {
///             format!("{:02}:{:02}", dt.hour(), dt.minute())
///         }
///     }
/// }
/// ```
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, PartialEq, Eq, Copy, Serialize, Deserialize)]
pub enum BarTimestamp {
    /// Daily / weekly / monthly bars — only the trading day is meaningful.
    Date(Date),
    /// Intraday bars — full point-in-time timestamp.
    DateTime(OffsetDateTime),
}

impl PartialOrd for BarTimestamp {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for BarTimestamp {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.instant().cmp(&other.instant())
    }
}

impl Display for BarTimestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Date(d) => {
                let fmt = format_description!("[year][month][day]");
                write!(f, "{}", d.format(&fmt).unwrap_or_default())
            }
            Self::DateTime(dt) => write!(f, "{}", dt.unix_timestamp()),
        }
    }
}

impl FromStr for BarTimestamp {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let s = s.trim();
        if s.len() == 8 && s.bytes().all(|b| b.is_ascii_digit()) {
            let fmt = format_description!("[year][month][day]");
            let d = Date::parse(s, fmt).map_err(|e| Error::invalid_value(s, e.to_string()))?;
            return Ok(Self::Date(d));
        }
        let secs: i64 = s.parse().map_err(|e: std::num::ParseIntError| Error::invalid_value(s, e.to_string()))?;
        OffsetDateTime::from_unix_timestamp(secs)
            .map(Self::DateTime)
            .map_err(|e| Error::invalid_value(s, e.to_string()))
    }
}

impl BarTimestamp {
    /// Returns `true` for the [`Date`](Self::Date) variant.
    pub fn is_date(&self) -> bool {
        matches!(self, Self::Date(_))
    }

    /// Returns `true` for the [`DateTime`](Self::DateTime) variant.
    pub fn is_date_time(&self) -> bool {
        matches!(self, Self::DateTime(_))
    }

    /// The instant the crate places this timestamp at: a `DateTime` as is, a `Date` at
    /// midnight UTC. Ordering, range trimming and paging all use it; no zone is resolved.
    pub(crate) fn instant(self) -> OffsetDateTime {
        match self {
            Self::Date(day) => day.midnight().assume_utc(),
            Self::DateTime(at) => at,
        }
    }
}

impl From<Date> for BarTimestamp {
    fn from(d: Date) -> Self {
        Self::Date(d)
    }
}

impl From<OffsetDateTime> for BarTimestamp {
    fn from(dt: OffsetDateTime) -> Self {
        Self::DateTime(dt)
    }
}

/// Bar describes the historical data bar.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, PartialEq, Copy, Serialize, Deserialize)]
pub struct Bar {
    /// The bar's timestamp — either a calendar date (daily+ bars) or a full
    /// datetime (intraday bars). See [`BarTimestamp`] for details.
    pub date: BarTimestamp,
    /// The bar's open price.
    pub open: f64,
    /// The bar's high price.
    pub high: f64,
    /// The bar's low price.
    pub low: f64,
    /// The bar's close price.
    pub close: f64,
    /// The bar's traded volume.
    ///
    /// `None` on a bar type without trade data (MIDPOINT, BID, ASK, BID_ASK, ...), for which
    /// TWS sends `-1`. It never means nothing traded; a quiet TRADES bar reports `Some(0.0)`.
    /// [`WhatToShow::HistoricalVolatility`] and [`WhatToShow::OptionImpliedVolatility`] bars
    /// report `Some(1.0)`, which is not a traded volume.
    pub volume: Option<f64>,
    /// The bar's volume-weighted average price. `None` when [`volume`](Self::volume) is.
    pub wap: Option<f64>,
    /// The number of trades during the bar's timespan. `None` when TWS sends none or `-1`,
    /// which it does on a bar type without trade data; a quiet TRADES bar reports `Some(0)`.
    /// [`WhatToShow::HistoricalVolatility`] and [`WhatToShow::OptionImpliedVolatility`] bars
    /// report `Some(0)`, which is not a trade count.
    pub count: Option<i32>,
}

impl Default for Bar {
    /// A zero-price bar with no volume, WAP or count, timestamped at the Unix epoch.
    fn default() -> Self {
        Self {
            date: BarTimestamp::DateTime(OffsetDateTime::UNIX_EPOCH),
            open: 0.0,
            high: 0.0,
            low: 0.0,
            close: 0.0,
            volume: None,
            wap: None,
            count: None,
        }
    }
}

/// Request granularity for historical bars.
///
/// `Display` and serde use the wire text (`"5 mins"`). `FromStr` accepts it, and also the
/// variant name in any case (`"MIN5"`, `"Min5"`), so JSON written by 5.x still loads.
#[derive(Clone, Debug, Copy, PartialEq, Eq)]
pub enum BarSize {
    /// One-second bars.
    Sec,
    /// Five-second bars.
    Sec5,
    /// Ten-second bars.
    Sec10,
    /// Fifteen-second bars.
    Sec15,
    /// Thirty-second bars.
    Sec30,
    /// One-minute bars.
    Min,
    /// Two-minute bars.
    Min2,
    /// Three-minute bars.
    Min3,
    /// Four-minute bars.
    Min4,
    /// Five-minute bars.
    Min5,
    /// Ten-minute bars.
    Min10,
    /// Fifteen-minute bars.
    Min15,
    /// Twenty-minute bars.
    Min20,
    /// Thirty-minute bars.
    Min30,
    /// One-hour bars.
    Hour,
    /// Two-hour bars.
    Hour2,
    /// Three-hour bars.
    Hour3,
    /// Four-hour bars.
    Hour4,
    /// Eight-hour bars.
    Hour8,
    /// One-day bars.
    Day,
    /// One-week bars.
    Week,
    /// One-month bars.
    Month,
}

impl BarSize {
    /// The length of a bar; `None` for daily and longer bars, which follow the session.
    pub(crate) fn length(self) -> Option<time::Duration> {
        let seconds = match self {
            BarSize::Sec => 1,
            BarSize::Sec5 => 5,
            BarSize::Sec10 => 10,
            BarSize::Sec15 => 15,
            BarSize::Sec30 => 30,
            BarSize::Min => 60,
            BarSize::Min2 => 2 * 60,
            BarSize::Min3 => 3 * 60,
            BarSize::Min4 => 4 * 60,
            BarSize::Min5 => 5 * 60,
            BarSize::Min10 => 10 * 60,
            BarSize::Min15 => 15 * 60,
            BarSize::Min20 => 20 * 60,
            BarSize::Min30 => 30 * 60,
            BarSize::Hour => 3600,
            BarSize::Hour2 => 2 * 3600,
            BarSize::Hour3 => 3 * 3600,
            BarSize::Hour4 => 4 * 3600,
            BarSize::Hour8 => 8 * 3600,
            BarSize::Day | BarSize::Week | BarSize::Month => return None,
        };
        Some(time::Duration::seconds(seconds))
    }

    /// Whether IB's pacing rules for small bars, and so a [`HistoricalPacer`], count a request
    /// for these bars: 30 seconds or smaller. Exhaustive so a new size forces a decision.
    pub(crate) fn is_paced(self) -> bool {
        match self {
            BarSize::Sec | BarSize::Sec5 | BarSize::Sec10 | BarSize::Sec15 | BarSize::Sec30 => true,
            BarSize::Min
            | BarSize::Min2
            | BarSize::Min3
            | BarSize::Min4
            | BarSize::Min5
            | BarSize::Min10
            | BarSize::Min15
            | BarSize::Min20
            | BarSize::Min30
            | BarSize::Hour
            | BarSize::Hour2
            | BarSize::Hour3
            | BarSize::Hour4
            | BarSize::Hour8
            | BarSize::Day
            | BarSize::Week
            | BarSize::Month => false,
        }
    }
}

impl Display for BarSize {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Sec => write!(f, "1 secs"),
            Self::Sec5 => write!(f, "5 secs"),
            Self::Sec10 => write!(f, "10 secs"),
            Self::Sec15 => write!(f, "15 secs"),
            Self::Sec30 => write!(f, "30 secs"),
            Self::Min => write!(f, "1 min"),
            Self::Min2 => write!(f, "2 mins"),
            Self::Min3 => write!(f, "3 mins"),
            Self::Min4 => write!(f, "4 mins"),
            Self::Min5 => write!(f, "5 mins"),
            Self::Min10 => write!(f, "10 mins"),
            Self::Min15 => write!(f, "15 mins"),
            Self::Min20 => write!(f, "20 mins"),
            Self::Min30 => write!(f, "30 mins"),
            Self::Hour => write!(f, "1 hour"),
            Self::Hour2 => write!(f, "2 hours"),
            Self::Hour3 => write!(f, "3 hours"),
            Self::Hour4 => write!(f, "4 hours"),
            Self::Hour8 => write!(f, "8 hours"),
            Self::Day => write!(f, "1 day"),
            Self::Week => write!(f, "1 week"),
            Self::Month => write!(f, "1 month"),
        }
    }
}

/// The rejection for a historical request parameter parsed from caller text. These parsers read
/// only caller input (TWS never sends a bar size, duration or data type back), so a bad value is
/// correctable data, not a decode failure.
fn invalid_input(type_name: &'static str, value: &str, reason: impl Into<String>) -> ValidationError {
    ValidationError::InvalidField {
        field: type_name,
        value: value.to_owned(),
        reason: reason.into(),
    }
}

impl FromStr for BarSize {
    type Err = ValidationError;

    /// Case-insensitive: the wire text (`"5 mins"`) or the variant name (`"MIN5"`).
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_uppercase().as_str() {
            "1 SECS" | "SEC" => Ok(Self::Sec),
            "5 SECS" | "SEC5" => Ok(Self::Sec5),
            "10 SECS" | "SEC10" => Ok(Self::Sec10),
            "15 SECS" | "SEC15" => Ok(Self::Sec15),
            "30 SECS" | "SEC30" => Ok(Self::Sec30),
            "1 MIN" | "MIN" => Ok(Self::Min),
            "2 MINS" | "MIN2" => Ok(Self::Min2),
            "3 MINS" | "MIN3" => Ok(Self::Min3),
            "4 MINS" | "MIN4" => Ok(Self::Min4),
            "5 MINS" | "MIN5" => Ok(Self::Min5),
            "10 MINS" | "MIN10" => Ok(Self::Min10),
            "15 MINS" | "MIN15" => Ok(Self::Min15),
            "20 MINS" | "MIN20" => Ok(Self::Min20),
            "30 MINS" | "MIN30" => Ok(Self::Min30),
            "1 HOUR" | "HOUR" => Ok(Self::Hour),
            "2 HOURS" | "HOUR2" => Ok(Self::Hour2),
            "3 HOURS" | "HOUR3" => Ok(Self::Hour3),
            "4 HOURS" | "HOUR4" => Ok(Self::Hour4),
            "8 HOURS" | "HOUR8" => Ok(Self::Hour8),
            "1 DAY" | "DAY" => Ok(Self::Day),
            "1 WEEK" | "WEEK" => Ok(Self::Week),
            "1 MONTH" | "MONTH" => Ok(Self::Month),
            _ => Err(invalid_input(
                "BarSize",
                s,
                "expected wire text such as \"5 mins\" or a variant name such as MIN5",
            )),
        }
    }
}

impl ToField for BarSize {
    fn to_field(&self) -> String {
        self.to_string()
    }
}

impl_wire_string_serde!(BarSize {
    Sec,
    Sec5,
    Sec10,
    Sec15,
    Sec30,
    Min,
    Min2,
    Min3,
    Min4,
    Min5,
    Min10,
    Min15,
    Min20,
    Min30,
    Hour,
    Hour2,
    Hour3,
    Hour4,
    Hour8,
    Day,
    Week,
    Month
});

/// Duration specifier used in historical data requests (e.g. `1 D`).
///
/// The count must be positive. TWS rejects a zero count in every unit, and a negative count in
/// the units probed (`D`, `S`), with error 321; a signed count draws 321's duration-format text
/// (live: 2026-12-02, paper;
/// `docs/wire-facts/market-data.md#zero-and-negative-durations-schedule-through-a-bar-request`).
/// So parsing one returns [`ValidationError::InvalidField`], and a request built with one returns
/// it in [`Error::Validation`] without sending.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Duration {
    value: i32,
    unit: char,
}

impl Duration {
    /// Convenience constant for a one-second duration.
    pub const SECOND: Self = Self::seconds(1);
    /// Convenience constant for a one-day duration.
    pub const DAY: Self = Self::days(1);
    /// Convenience constant for a one-week duration.
    pub const WEEK: Self = Self::weeks(1);
    /// Convenience constant for a one-month duration.
    pub const MONTH: Self = Self::months(1);
    /// Convenience constant for a one-year duration.
    pub const YEAR: Self = Self::years(1);

    /// Build a duration described in seconds (`S` unit).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::market_data::historical::Duration;
    ///
    /// assert_eq!(Duration::seconds(3600).to_string(), "3600 S");
    /// ```
    pub const fn seconds(seconds: i32) -> Self {
        Self { value: seconds, unit: 'S' }
    }

    /// Build a duration described in days (`D` unit).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::market_data::historical::Duration;
    ///
    /// assert_eq!(Duration::days(5).to_string(), "5 D");
    /// ```
    pub const fn days(days: i32) -> Self {
        Self { value: days, unit: 'D' }
    }

    /// Build a duration described in weeks (`W` unit).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::market_data::historical::Duration;
    ///
    /// assert_eq!(Duration::weeks(2).to_string(), "2 W");
    /// ```
    pub const fn weeks(weeks: i32) -> Self {
        Self { value: weeks, unit: 'W' }
    }

    /// Build a duration described in months (`M` unit).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::market_data::historical::Duration;
    ///
    /// assert_eq!(Duration::months(6).to_string(), "6 M");
    /// ```
    pub const fn months(months: i32) -> Self {
        Self { value: months, unit: 'M' }
    }

    /// Build a duration described in years (`Y` unit).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::market_data::historical::Duration;
    ///
    /// assert_eq!(Duration::years(1).to_string(), "1 Y");
    /// ```
    pub const fn years(years: i32) -> Self {
        Self { value: years, unit: 'Y' }
    }

    /// The period text `reqHistogramData` takes: the unit spelled out (`"3 days"`, `"1 week"`).
    /// TWS rejects the bar request's one-letter form there (`"3 D"`) with 321 "Invalid time
    /// period" (live: 2026-12-02, paper;
    /// `docs/wire-facts/market-data.md#histogram-periods-spell-the-unit-out`).
    pub(crate) fn histogram_period(&self) -> String {
        let unit = match self.unit {
            'S' => "second",
            'D' => "day",
            'W' => "week",
            'M' => "month",
            'Y' => "year",
            // Only a deserialized `Duration` can hold another unit; send it as is,
            // and TWS answers 321.
            _ => return self.to_string(),
        };
        let plural = if self.value == 1 { "" } else { "s" };
        format!("{} {unit}{plural}", self.value)
    }

    /// `self`, or the error for a count TWS rejects: zero or negative.
    pub(crate) fn check(self) -> Result<Self, ValidationError> {
        if self.value > 0 {
            Ok(self)
        } else {
            Err(invalid_input("Duration", &self.to_string(), "count must be positive"))
        }
    }

    /// `self`, or the error for a duration TWS refuses for `bar_size`: more than 2000 S of
    /// 1-second bars, which TWS answers with error 162 "invalid step: 1" for an `S` count over
    /// 2000 and for any count of `D`, `W`, `M` or `Y`
    /// (`docs/wire-facts/market-data.md#one-second-bars-reach-back-at-most-2000-s`).
    pub(crate) fn check_span(self, bar_size: BarSize) -> Result<Self, ValidationError> {
        let Some(limit) = builder::date_spec::max_request_span(bar_size) else {
            return Ok(self);
        };
        if self.unit == 'S' && i64::from(self.value) <= limit.whole_seconds() {
            return Ok(self);
        }
        Err(invalid_input(
            "Duration",
            &self.to_string(),
            "TWS serves at most 2000 S of 1-second bars per request (error 162)",
        ))
    }
}

impl Display for Duration {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{} {}", self.value, self.unit)
    }
}

impl FromStr for Duration {
    type Err = ValidationError;
    fn from_str(val: &str) -> Result<Self, ValidationError> {
        if val.is_empty() {
            return Err(invalid_input("Duration", val, "empty"));
        }
        match val.to_uppercase().rsplit_once(' ') {
            Some((value_part, unit_part)) => {
                let value = value_part
                    .parse::<i32>()
                    .map_err(|e| invalid_input("Duration", val, format!("count: {e}")))?;
                let duration = match unit_part {
                    "S" => Self::seconds(value),
                    "D" => Self::days(value),
                    "W" => Self::weeks(value),
                    "M" => Self::months(value),
                    "Y" => Self::years(value),
                    _ => return Err(invalid_input("Duration", val, "unit is not S, D, W, M or Y")),
                };
                // Report the text as given, not the normalized form `check` names.
                duration.check().map_err(|err| match err {
                    ValidationError::InvalidField { field, reason, .. } => ValidationError::InvalidField {
                        field,
                        value: val.to_owned(),
                        reason,
                    },
                    other => other,
                })
            }
            None => Err(invalid_input("Duration", val, "needs a space between count and unit")),
        }
    }
}

impl ToField for Duration {
    fn to_field(&self) -> String {
        self.to_string()
    }
}

/// Helper trait to convert integer counts into [`Duration`]s.
pub trait ToDuration {
    /// Convert the value into seconds.
    fn seconds(&self) -> Duration;
    /// Convert the value into days.
    fn days(&self) -> Duration;
    /// Convert the value into weeks.
    fn weeks(&self) -> Duration;
    /// Convert the value into months.
    fn months(&self) -> Duration;
    /// Convert the value into years.
    fn years(&self) -> Duration;
}

impl ToDuration for i32 {
    fn seconds(&self) -> Duration {
        Duration::seconds(*self)
    }

    fn days(&self) -> Duration {
        Duration::days(*self)
    }

    fn weeks(&self) -> Duration {
        Duration::weeks(*self)
    }

    fn months(&self) -> Duration {
        Duration::months(*self)
    }

    fn years(&self) -> Duration {
        Duration::years(*self)
    }
}

/// Histogram bucket entry returned from `reqHistogramData`.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, PartialEq, Clone, Copy, Serialize, Deserialize)]
pub struct HistogramEntry {
    /// Price level represented by the bucket.
    pub price: f64,
    /// Total size accumulated at this price level.
    ///
    /// `None` means TWS sent no value (field absent, empty, or an "unset"
    /// sentinel); `Some(0.0)` is a real zero.
    pub size: Option<f64>,
}

/// Container for historical bar responses.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HistoricalData {
    /// Start of the window. From [`between`](HistoricalDataBuilder::between)
    /// and [`trim_to`](Self::trim_to), the range's start, or a later time when
    /// [`max_requests`](HistoricalDataBuilder::max_requests) stopped a split `fetch`: the bars
    /// are complete from there to `end`. From any other request, what TWS
    /// sends in `HistoricalDataEnd`, which depends on its build: the requested window's start
    /// on the TWS captured at server 223 (2026-11-30), the first bar's start time on TWS 10.54
    /// (live; not probed on other builds or the Gateway;
    /// `docs/wire-facts/market-data.md#epoch-second-and-date-end-markers-on-tws-1054`). For
    /// daily, weekly and monthly bars 10.54 sends a bare date, read as midnight UTC.
    pub start: OffsetDateTime,
    /// End of the window. From `between` and `trim_to`, the range's end. From any other
    /// request, what TWS sends: the requested window's end at server 223, the last bar's
    /// *start* on TWS 10.54. There the last bar starts at `end`, so
    /// `trim_to(data.start, data.end)` drops it.
    pub end: OffsetDateTime,
    /// Bar data returned by the request.
    pub bars: Vec<Bar>,
}

/// A failed request after the first in a split
/// [`between`](HistoricalDataBuilder::between)`(..).fetch()` of 1-second bars, with the bars
/// fetched before it. Carried by [`Error::BarsBetween`].
///
/// The fetched bars are complete from `fetched.start` to the range's end, so the rest of the
/// range is `[start, fetched.start)`.
///
/// # Examples
///
/// ```
/// use ibapi::market_data::historical::HistoricalData;
/// use ibapi::Error;
/// use time::OffsetDateTime;
///
/// /// The bars fetched, and the end of the part still to fetch when the fetch stopped early.
/// fn bars_and_rest(result: Result<HistoricalData, Error>) -> Result<(HistoricalData, Option<OffsetDateTime>), Error> {
///     match result {
///         Ok(data) => Ok((data, None)),
///         Err(Error::BarsBetween(partial)) => {
///             eprintln!("stopped at {}: {}", partial.fetched.start, partial.error);
///             // Fetch `between(start, rest_end)` later (after a pacing violation, once IB's
///             // ten-minute window allows) and prepend its bars.
///             let rest_end = partial.fetched.start;
///             Ok((partial.fetched, Some(rest_end)))
///         }
///         Err(e) => Err(e),
///     }
/// }
/// # let _ = bars_and_rest;
/// ```
#[derive(Clone, Debug, thiserror::Error)]
#[error("{error} ({} bars fetched before the failed request)", .fetched.bars.len())]
pub struct BarsBetweenError {
    /// Why the request failed.
    #[source]
    pub error: Error,
    /// The bars of the requests before it, oldest first: every bar in
    /// `[fetched.start, fetched.end)`, where `fetched.end` is the range's end.
    pub fetched: HistoricalData,
}

impl HistoricalData {
    /// Keeps the bars in `[start, end)` and reports that range as the window.
    ///
    /// IBKR counts a request's duration in trading time, so a range request
    /// returns bars from before `start` too. [`fetch`](HistoricalDataBuilder::fetch)
    /// after [`between`](HistoricalDataBuilder::between) trims for you; use
    /// this on bars read from a subscription.
    ///
    /// Bars are kept by timestamp, so which bar at an edge survives depends on where TWS
    /// stamps it:
    ///
    /// - **Intraday bars** are stamped with their start time, so a bar that begins before
    ///   `start` is dropped even if it overlaps the range.
    /// - **Date-only bars** ([`Date`](BarTimestamp::Date): daily, weekly, monthly) compare as
    ///   midnight UTC of their date, so a `start` after midnight UTC drops the bar dated that
    ///   day. A daily bar is dated its day. A weekly or monthly bar is dated at the end of its
    ///   period: a complete week on its Friday, a complete month on its last weekday, and the
    ///   period in progress on the last trading day so far. A week cut short by a past `end` is
    ///   dated the day of that `end` (probed with a Tuesday end). So the weekly or monthly
    ///   bar holding `start` is kept unless `start` falls after midnight UTC on its date, and it can include trading
    ///   before `start`: it covers its period from the request's window start, which the duration
    ///   places before `start` (live: 2026-11-23 and 2026-12-29, paper TWS; a month cut short by
    ///   a past `end` and a holiday on a period's last weekday were not probed;
    ///   `docs/wire-facts/market-data.md#weekly-and-monthly-bars-are-dated-at-the-end-of-the-period`).
    ///   An `end` after midnight UTC keeps the bar dated that day, and a daily bar, or a week cut
    ///   short by `end`, holds that day's whole session, prices after `end` included
    ///   (live: 2026-12-28, paper TWS;
    ///   `docs/wire-facts/market-data.md#a-daily-or-weekly-bar-holds-its-whole-session-past-the-requests-end`).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::market_data::historical::{Bar, BarTimestamp, HistoricalData};
    /// use time::macros::datetime;
    ///
    /// let bar = |at| {
    ///     let mut bar = Bar::default();
    ///     bar.date = BarTimestamp::DateTime(at);
    ///     bar
    /// };
    /// let data = HistoricalData {
    ///     start: datetime!(2026-04-14 0:00 UTC),
    ///     end: datetime!(2026-04-16 0:00 UTC),
    ///     bars: vec![bar(datetime!(2026-04-14 19:00 UTC)), bar(datetime!(2026-04-15 13:30 UTC))],
    /// };
    ///
    /// let trimmed = data.trim_to(datetime!(2026-04-15 0:00 UTC), datetime!(2026-04-16 0:00 UTC));
    /// assert_eq!(trimmed.bars.len(), 1);
    /// assert_eq!(trimmed.start, datetime!(2026-04-15 0:00 UTC));
    /// ```
    pub fn trim_to(mut self, start: OffsetDateTime, end: OffsetDateTime) -> Self {
        let (first, last) = (BarTimestamp::from(start), BarTimestamp::from(end));
        self.bars.retain(|bar| bar.date >= first && bar.date < last);
        self.start = start;
        self.end = end;
        self
    }
}

/// The cancel for a historical bar request, one-shot or streaming.
fn cancel_historical_data(request_id: Option<i32>) -> Result<Vec<u8>, Error> {
    let request_id = error_helpers::require_request_id_for(request_id, "encode cancel historical data")?;
    common::encoders::encode_cancel_historical_data(request_id)
}

/// The frames of a historical bar request: the bars, then the window, then
/// (with updates) the forming bar.
///
/// Yielded by both streaming terminals of [`HistoricalDataBuilder`]:
///
/// - [`subscribe`](HistoricalDataBuilder::subscribe): `Bars`, then `End`, which
///   ends the request at TWS. A subscription that has read `End` sends no
///   cancel when dropped, and one dropped before it does. Never yields `Update`.
/// - [`subscribe_with_updates`](HistoricalDataBuilder::subscribe_with_updates)
///   (IBKR's `keepUpToDate`): `Bars`, then `End`, then `Update` items until
///   cancelled. `End` is mid-stream here; dropping the subscription cancels.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum HistoricalDataFrame {
    /// Every bar of the initial request, in one frame. Always first. The
    /// window comes in `End`.
    Bars(Vec<Bar>),
    /// The current (incomplete) bar, from `subscribe_with_updates` only. TWS
    /// sends it just after each 5-second boundary of the wall clock, changed or
    /// not, with the same timestamp until a new bar begins, and never marks a
    /// bar as final; [`BarCompletion`] turns the updates into completed bars.
    Update(Bar),
    /// The window TWS served. Follows `Bars`. What the bounds mean depends on the TWS
    /// build; see [`HistoricalData::start`] and [`HistoricalData::end`].
    End {
        /// Start of the window: the requested start at server 223, the first bar's start on
        /// TWS 10.54.
        start: OffsetDateTime,
        /// End of the window: the requested end at server 223, the last bar's start on
        /// TWS 10.54.
        end: OffsetDateTime,
    },
}

/// A historical bar request's parameters, as its builder resolved them.
#[derive(Clone, Copy)]
pub(crate) struct BarRequest<'a, D = Duration> {
    pub(crate) contract: &'a crate::contracts::Contract,
    pub(crate) end_date: Option<OffsetDateTime>,
    pub(crate) duration: D,
    pub(crate) bar_size: BarSize,
    pub(crate) what_to_show: WhatToShow,
    pub(crate) trading_hours: crate::market_data::TradingHours,
}

impl BarRequest<'_> {
    /// The duration checks [`encode`](Self::encode) makes, for a caller that must make them
    /// before it takes a pacer slot.
    pub(crate) fn check_duration(&self) -> Result<(), ValidationError> {
        self.duration.check()?.check_span(self.bar_size)?;
        Ok(())
    }

    /// The request message. With `keep_up_to_date`, TWS streams updates after
    /// the initial bars.
    pub(crate) fn encode(&self, request_id: i32, keep_up_to_date: bool) -> Result<Vec<u8>, Error> {
        common::encoders::encode_request_historical_data(
            request_id,
            self.contract,
            self.end_date,
            self.duration,
            self.bar_size,
            self.what_to_show,
            self.trading_hours.use_rth(),
            keep_up_to_date,
        )
    }
}

impl<'a, D> BarRequest<'a, D> {
    /// The slots this request takes from a [`HistoricalPacer`]: none for bars over 30 seconds,
    /// two for [`WhatToShow::BidAsk`], which IB counts twice
    /// (`docs/wire-facts/market-data.md#a-bid_ask-bar-request-counts-twice-toward-the-60`),
    /// otherwise one.
    pub(crate) fn pacer_slots(&self) -> u32 {
        match (self.bar_size.is_paced(), self.what_to_show) {
            (false, _) => 0,
            (true, WhatToShow::BidAsk) => 2,
            (true, _) => 1,
        }
    }

    /// The same request with its duration mapped through `f`.
    pub(crate) fn map_duration<E>(self, f: impl FnOnce(D) -> E) -> BarRequest<'a, E> {
        BarRequest {
            contract: self.contract,
            end_date: self.end_date,
            duration: f(self.duration),
            bar_size: self.bar_size,
            what_to_show: self.what_to_show,
            trading_hours: self.trading_hours,
        }
    }
}

impl<'a, D: FnOnce() -> Duration> BarRequest<'a, D> {
    /// Calls the duration closure: after pacing, just before encoding.
    pub(crate) fn resolve_duration(self) -> BarRequest<'a> {
        self.map_duration(|duration| duration())
    }
}

/// Called with the request id after each completed write of a historical bar request; set by
/// [`HistoricalDataBuilder::on_sent`]. `Send` so an async request's future stays `Send`.
pub(crate) type OnSent<'a> = dyn FnMut(i32) + Send + 'a;

/// `fetch` sends without `keep_up_to_date`, so TWS has no updates to send it.
const UPDATE_WITHOUT_UPDATES: &str = "historical data: update on a request without updates";

impl HistoricalDataFrame {
    /// The bars, which TWS sends first.
    pub(crate) fn into_bars(self) -> Result<Vec<Bar>, Error> {
        match self {
            Self::Bars(bars) => Ok(bars),
            Self::End { .. } => Err(Error::UnexpectedResponse("historical data: window before bars".into())),
            Self::Update(_) => Err(Error::UnexpectedResponse(UPDATE_WITHOUT_UPDATES.into())),
        }
    }

    /// The window, which follows the bars and ends the request.
    pub(crate) fn into_window(self) -> Result<(OffsetDateTime, OffsetDateTime), Error> {
        match self {
            Self::End { start, end } => Ok((start, end)),
            Self::Bars(_) => Err(Error::UnexpectedResponse("historical data: second batch of bars before window".into())),
            Self::Update(_) => Err(Error::UnexpectedResponse(UPDATE_WITHOUT_UPDATES.into())),
        }
    }
}

impl StreamDecoder<HistoricalDataFrame> for HistoricalDataFrame {
    const RESPONSE_MESSAGE_IDS: &[IncomingMessages] = &[
        IncomingMessages::HistoricalData,
        IncomingMessages::HistoricalDataUpdate,
        IncomingMessages::HistoricalDataEnd,
    ];

    fn decode(_context: &DecoderContext, message: &ResponseMessage) -> Result<Self, Error> {
        match message.message_type() {
            IncomingMessages::HistoricalData => Ok(Self::Bars(common::decoders::decode_historical_data(message)?)),
            IncomingMessages::HistoricalDataUpdate => Ok(Self::Update(common::decoders::decode_historical_data_update(message)?)),
            IncomingMessages::HistoricalDataEnd => {
                let (start, end) = common::decoders::decode_historical_data_end(message)?;
                Ok(Self::End { start, end })
            }
            _ => Err(Error::unexpected_response(message)),
        }
    }

    fn cancel_message(_server_version: i32, request_id: Option<i32>, _context: Option<&DecoderContext>) -> Result<Option<Vec<u8>>, Error> {
        cancel_historical_data(request_id).map(Some)
    }

    /// Live: keep-up-to-date requests draw 10182 when their HMDS farm breaks.
    const ENDED_BY_FARM_LOSS: bool = true;

    /// `End` carries the window TWS served, which [`HistoricalData::trim_to`] needs.
    const SNAPSHOT_END_CARRIES_DATA: bool = true;

    /// `End` ends the request only without `keep_up_to_date`; with it, updates
    /// follow and drop must still cancel.
    fn is_snapshot_end(&self, context: &DecoderContext) -> bool {
        matches!(self, Self::End { .. }) && !context.keep_up_to_date
    }

    /// Without `keep_up_to_date`, any error: a one-shot query has nothing to
    /// continue after one. Verified live for 162, 200 and 10314, where TWS
    /// answers a cancel with 366 (no query found). With it, only 200 and 321
    /// ("Source price not supported with live updates"): no frame followed
    /// either for 65 s, and TWS answered the cancel with 366. 162 still
    /// cancels: four of its texts behaved the same, but a pacing violation,
    /// also a 162, was not checked. Keep-up-to-date requests have since drawn
    /// it (`docs/wire-facts/market-data.md#one-second-bar-requests-are-refused-under-three-pacing-rules`);
    /// what TWS answers to a cancel after it was not recorded.
    fn rejection_ends_request(notice: &Notice, context: &DecoderContext) -> bool {
        !context.keep_up_to_date || matches!(notice.code, NO_SECURITY_DEFINITION_CODE | REQUEST_VALIDATION_CODE)
    }

    /// Live: after 10299 TWS sends the bars of the series the error names
    /// (AGGTRADES for crypto `TRADES`, TRADES for AGGTRADES on stocks and
    /// futures), then the window. With `keep_up_to_date` it streams the
    /// updates too, and a later cancel draws 162.
    fn error_continues_request(notice: &Notice, _context: &DecoderContext) -> bool {
        notice.code == WHAT_TO_SHOW_SUBSTITUTED_CODE
    }
}

/// The earliest data point request behind `head_timestamp`.
pub(crate) enum HeadTimestampRequest {}

impl CancellableOneShot for HeadTimestampRequest {
    type Proto = crate::proto::HeadTimestamp;
    type Output = OffsetDateTime;
    const KIND: OneShotKind = OneShotKind::Download;

    fn decode(payload: Self::Proto) -> Result<OffsetDateTime, Error> {
        common::decoders::decode_head_timestamp_proto(payload)
    }

    fn cancel(request_id: i32) -> Result<Vec<u8>, Error> {
        common::encoders::encode_cancel_head_timestamp(request_id)
    }
}

/// The request behind `histogram_data`.
pub(crate) enum HistogramRequest {}

impl CancellableOneShot for HistogramRequest {
    type Proto = crate::proto::HistogramData;
    type Output = Vec<HistogramEntry>;
    const KIND: OneShotKind = OneShotKind::Download;

    fn decode(payload: Self::Proto) -> Result<Vec<HistogramEntry>, Error> {
        common::decoders::decode_histogram_data_proto(payload)
    }

    fn cancel(request_id: i32) -> Result<Vec<u8>, Error> {
        common::encoders::encode_cancel_histogram_data(request_id)
    }
}

/// The historical data request for `WhatToShow::Schedule`, behind
/// `historical_schedule`. Cancelled like any historical data request.
pub(crate) enum ScheduleRequest {}

impl CancellableOneShot for ScheduleRequest {
    type Proto = crate::proto::HistoricalSchedule;
    type Output = Schedule;
    const KIND: OneShotKind = OneShotKind::Download;

    fn decode(payload: Self::Proto) -> Result<Schedule, Error> {
        common::decoders::decode_historical_schedule_proto(payload)
    }

    fn cancel(request_id: i32) -> Result<Vec<u8>, Error> {
        common::encoders::encode_cancel_historical_data(request_id)
    }
}

/// Trading schedule describing sessions for a contract.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, PartialEq, Clone, Serialize, Deserialize)]
pub struct Schedule {
    /// Overall start timestamp for the schedule.
    pub start: OffsetDateTime,
    /// Overall end timestamp for the schedule.
    pub end: OffsetDateTime,
    /// Time zone identifier.
    pub time_zone: String,
    /// Individual trade sessions.
    pub sessions: Vec<Session>,
}

/// Individual regular or special session entry.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, PartialEq, Clone, Copy, Serialize, Deserialize)]
pub struct Session {
    /// Trade date the session belongs to. May differ from `start`'s date: an
    /// extended futures session dated Monday opens Sunday evening.
    pub reference: Date,
    /// Session start time.
    pub start: OffsetDateTime,
    /// Session end time.
    pub end: OffsetDateTime,
}

/// Enumerates the data payload returned when requesting historical data.
///
/// Serde and utoipa use the wire string (`"BID_ASK"`).
#[derive(Clone, Debug, Copy, PartialEq, Eq)]
pub enum WhatToShow {
    /// Trade data including OHLC and volume.
    Trades,
    /// Mid-point prices (average of bid and ask).
    MidPoint,
    /// Bid quotes only.
    Bid,
    /// Ask quotes only.
    Ask,
    /// Bid/ask quote pairs.
    BidAsk,
    /// Aggregated trade data (wire value `AGGTRADES`).
    ///
    /// The trade-price series for crypto. A crypto `TRADES` bar request draws
    /// notice 10299 ("Expected what to show is AGGTRADES") and is then served
    /// this series; crypto has no historical trade ticks. With `keepUpToDate`
    /// ([`subscribe_with_updates`](HistoricalDataBuilder::subscribe_with_updates)) TWS refused
    /// `AGGTRADES` with error 321 on every type tried, so `subscribe_with_updates` rejects it
    /// before sending and a crypto stream needs [`Trades`](Self::Trades). On stocks and futures
    /// `AGGTRADES` draws 10299 and the `TRADES` bars; on forex, 10299 then 162.
    /// [`trades_for`](Self::trades_for) and [`trades_for_updates`](Self::trades_for_updates) pick
    /// between the two (`docs/wire-facts/market-data.md#10299-whattoshow-substitution`).
    AggTrades,
    /// Historical volatility computed by IB.
    HistoricalVolatility,
    /// Option implied volatility.
    OptionImpliedVolatility,
    /// Exchange fee rates.
    FeeRate,
    /// Exchange trading schedule metadata.
    Schedule,
    /// Split-adjusted last price series.
    AdjustedLast,
}

impl WhatToShow {
    /// The `whatToShow` that requests trade prices for `security_type`, or `None` where TWS has
    /// no trade data for it or the security type is not recognized.
    ///
    /// - Crypto: [`AggTrades`](Self::AggTrades). TWS serves `TRADES` bars too, the same data, after
    ///   notice 10299. Crypto has no historical trade ticks: TWS answers a `TRADES` historical
    ///   ticks request with 10299 and nothing after it, so `historical_ticks(..).last()` fails at
    ///   once with that error as [`Error::Notice`], or, from `between(..)` and `latest(..)`, a
    ///   `TicksBetweenError` carrying it. A keep-up-to-date
    ///   [`subscribe_with_updates`](HistoricalDataBuilder::subscribe_with_updates) on
    ///   crypto must use [`Trades`](Self::Trades) instead, which
    ///   [`trades_for_updates`](Self::trades_for_updates) returns.
    /// - Forex pairs, commodities (`XAUUSD`) and CFDs: `None`. TWS answers `TRADES` with error 162
    ///   ("No historical market data"); request [`MidPoint`](Self::MidPoint), [`Bid`](Self::Bid)
    ///   or [`Ask`](Self::Ask) instead.
    /// - Stocks, futures, options, futures options and indices: [`Trades`](Self::Trades). An
    ///   index's TRADES bars carry no volume.
    /// - News and [`SecurityType::Unknown`]: `None`.
    /// - Continuous futures, spreads, warrants, bonds, mutual funds, structured products and event
    ///   contracts: [`Trades`](Self::Trades) as a default; these were not live-checked.
    ///
    /// Live-checked for stocks, futures, options, futures options, indices, forex, `XAUUSD`, an
    /// index CFD and crypto (`docs/wire-facts/market-data.md#trade-price-whattoshow-by-security-type`).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::SecurityType;
    /// use ibapi::market_data::historical::WhatToShow;
    ///
    /// assert_eq!(WhatToShow::trades_for(&SecurityType::Crypto), Some(WhatToShow::AggTrades));
    /// assert_eq!(WhatToShow::trades_for(&SecurityType::Stock), Some(WhatToShow::Trades));
    /// assert_eq!(WhatToShow::trades_for(&SecurityType::ForexPair), None);
    /// ```
    pub fn trades_for(security_type: &SecurityType) -> Option<Self> {
        trade_series(security_type).map(|series| match series {
            TradeSeries::Aggregated => Self::AggTrades,
            TradeSeries::Trades => Self::Trades,
        })
    }

    /// The `whatToShow` that streams trade-price bars for `security_type` with keep-up-to-date
    /// ([`subscribe_with_updates`](HistoricalDataBuilder::subscribe_with_updates)), or `None`
    /// where TWS has no trade data for it or the security type is not recognized.
    ///
    /// Always [`Trades`](Self::Trades) where [`trades_for`](Self::trades_for) is `Some`: TWS
    /// refuses `AGGTRADES` with keep-up-to-date (error 321, "Source price not supported with live
    /// updates"), so `subscribe_with_updates` rejects it before sending, and streams a crypto
    /// `TRADES` request after notice 10299.
    ///
    /// Live-checked for crypto, stocks, futures and forex
    /// (`docs/wire-facts/market-data.md#trade-price-whattoshow-by-security-type`).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::SecurityType;
    /// use ibapi::market_data::historical::WhatToShow;
    ///
    /// assert_eq!(WhatToShow::trades_for_updates(&SecurityType::Crypto), Some(WhatToShow::Trades));
    /// assert_eq!(WhatToShow::trades_for_updates(&SecurityType::Future), Some(WhatToShow::Trades));
    /// assert_eq!(WhatToShow::trades_for_updates(&SecurityType::ForexPair), None);
    /// ```
    pub fn trades_for_updates(security_type: &SecurityType) -> Option<Self> {
        trade_series(security_type).map(|_| Self::Trades)
    }
}

impl std::fmt::Display for WhatToShow {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Trades => write!(f, "TRADES"),
            Self::MidPoint => write!(f, "MIDPOINT"),
            Self::Bid => write!(f, "BID"),
            Self::Ask => write!(f, "ASK"),
            Self::BidAsk => write!(f, "BID_ASK"),
            Self::AggTrades => write!(f, "AGGTRADES"),
            Self::HistoricalVolatility => write!(f, "HISTORICAL_VOLATILITY"),
            Self::OptionImpliedVolatility => write!(f, "OPTION_IMPLIED_VOLATILITY"),
            Self::FeeRate => write!(f, "FEE_RATE"),
            Self::Schedule => write!(f, "SCHEDULE"),
            Self::AdjustedLast => write!(f, "ADJUSTED_LAST"),
        }
    }
}

impl FromStr for WhatToShow {
    type Err = ValidationError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_uppercase().as_str() {
            "TRADES" => Ok(Self::Trades),
            "MIDPOINT" => Ok(Self::MidPoint),
            "BID" => Ok(Self::Bid),
            "ASK" => Ok(Self::Ask),
            "BID_ASK" => Ok(Self::BidAsk),
            "AGGTRADES" => Ok(Self::AggTrades),
            "HISTORICAL_VOLATILITY" => Ok(Self::HistoricalVolatility),
            "OPTION_IMPLIED_VOLATILITY" => Ok(Self::OptionImpliedVolatility),
            "FEE_RATE" => Ok(Self::FeeRate),
            "SCHEDULE" => Ok(Self::Schedule),
            "ADJUSTED_LAST" => Ok(Self::AdjustedLast),
            _ => Err(invalid_input("WhatToShow", s, "expected a wire code such as TRADES or BID_ASK")),
        }
    }
}

impl ToField for WhatToShow {
    fn to_field(&self) -> String {
        self.to_string()
    }
}

impl_wire_string_serde!(WhatToShow as "HistoricalWhatToShow" {
    Trades,
    MidPoint,
    Bid,
    Ask,
    BidAsk,
    AggTrades,
    HistoricalVolatility,
    OptionImpliedVolatility,
    FeeRate,
    Schedule,
    AdjustedLast
});

/// Implemented by the three historical tick types: how one reply frame decodes
/// into ticks.
pub(crate) trait TickDecoder<T>: TickRows {
    /// The kind of tick this decoder reads, as the request names it. The
    /// request sends it, and [`TickFrame`] compares each frame's kind with it.
    const WHAT_TO_SHOW: WhatToShow;
    /// Decode a batch of ticks, returning the payload and an end-of-stream flag.
    ///
    /// Every impl narrows with `message.expect_type(..)?` first: it is the
    /// single-type form of the `_ =>` backstop and is *not* redundant with
    /// [`TickFrame`]'s const. See `docs/rules/wire/proto-only-decoding.md`.
    fn decode(message: &ResponseMessage) -> Result<(Vec<T>, bool), Error>;
}

/// Which [`HistoricalTickRows`] variant a tick type's rows go in.
pub(crate) trait TickRows: Sized {
    fn into_rows(ticks: Vec<Self>) -> HistoricalTickRows;
}

impl TickRows for TickBidAsk {
    fn into_rows(ticks: Vec<Self>) -> HistoricalTickRows {
        HistoricalTickRows::BidAsk(ticks)
    }
}

impl TickRows for TickLast {
    fn into_rows(ticks: Vec<Self>) -> HistoricalTickRows {
        HistoricalTickRows::Trades(ticks)
    }
}

impl TickRows for TickMidpoint {
    fn into_rows(ticks: Vec<Self>) -> HistoricalTickRows {
        HistoricalTickRows::Midpoint(ticks)
    }
}

/// The error a tick request ends with: `error` alone if no rows arrived, else
/// [`Error::TicksInterrupted`] carrying them.
pub(crate) fn interrupted<T: TickRows>(error: Error, ticks: Vec<T>) -> Error {
    if ticks.is_empty() {
        error
    } else {
        let ticks = T::into_rows(ticks);
        Error::TicksInterrupted(Box::new(TicksInterruptedError { error, ticks }))
    }
}

impl TickDecoder<TickBidAsk> for TickBidAsk {
    const WHAT_TO_SHOW: WhatToShow = WhatToShow::BidAsk;

    fn decode(message: &ResponseMessage) -> Result<(Vec<TickBidAsk>, bool), Error> {
        common::decoders::decode_historical_ticks_bid_ask(message.expect_type(IncomingMessages::HistoricalTickBidAsk)?)
    }
}

impl TickDecoder<TickLast> for TickLast {
    const WHAT_TO_SHOW: WhatToShow = WhatToShow::Trades;

    fn decode(message: &ResponseMessage) -> Result<(Vec<TickLast>, bool), Error> {
        common::decoders::decode_historical_ticks_last(message.expect_type(IncomingMessages::HistoricalTickLast)?)
    }
}

impl TickDecoder<TickMidpoint> for TickMidpoint {
    const WHAT_TO_SHOW: WhatToShow = WhatToShow::MidPoint;

    fn decode(message: &ResponseMessage) -> Result<(Vec<TickMidpoint>, bool), Error> {
        common::decoders::decode_historical_ticks_mid_point(message.expect_type(IncomingMessages::HistoricalTick)?)
    }
}

/// One frame of a historical ticks reply: its ticks, and whether TWS has
/// finished the request with it.
pub(crate) struct TickFrame<T> {
    ticks: Vec<T>,
    done: bool,
    /// The kind TWS sent instead of `T`'s, as it does for a contract without
    /// ticks of the requested kind; `ticks` is then empty. `done` is still
    /// the frame's own, so a substitute that finishes the request writes no
    /// cancel at drop.
    other_kind: Option<WhatToShow>,
}

impl<T: TickDecoder<T>> TickFrame<T> {
    /// The frame's ticks and whether it is the last, or
    /// [`Error::UnexpectedTickKind`] for a frame of another kind.
    pub(crate) fn into_ticks(self) -> Result<(Vec<T>, bool), Error> {
        match self.other_kind {
            Some(received) => Err(Error::UnexpectedTickKind {
                requested: T::WHAT_TO_SHOW,
                received,
            }),
            None => Ok((self.ticks, self.done)),
        }
    }
}

/// The kind of historical tick a frame carries, or `None` for any other message.
pub(crate) fn tick_kind(message_type: IncomingMessages) -> Option<WhatToShow> {
    match message_type {
        IncomingMessages::HistoricalTickLast => Some(WhatToShow::Trades),
        IncomingMessages::HistoricalTickBidAsk => Some(WhatToShow::BidAsk),
        IncomingMessages::HistoricalTick => Some(WhatToShow::MidPoint),
        _ => None,
    }
}

impl<T: TickDecoder<T>> StreamDecoder<TickFrame<T>> for TickFrame<T> {
    /// Every historical tick kind, not just `T`'s: TWS answers a request for a
    /// contract without ticks of the requested kind with one frame of another
    /// kind and nothing after it, so skipping that frame would wait forever.
    /// See `docs/wire-facts/market-data.md#historical-ticks-of-another-kind`.
    const RESPONSE_MESSAGE_IDS: &'static [IncomingMessages] = &[
        IncomingMessages::HistoricalTickLast,
        IncomingMessages::HistoricalTickBidAsk,
        IncomingMessages::HistoricalTick,
    ];

    fn decode(_context: &DecoderContext, message: &ResponseMessage) -> Result<Self, Error> {
        let kind = tick_kind(message.message_type()).ok_or_else(|| Error::unexpected_response(message))?;
        if kind == T::WHAT_TO_SHOW {
            let (ticks, done) = T::decode(message)?;
            return Ok(Self {
                ticks,
                done,
                other_kind: None,
            });
        }

        // Only `done` is kept: whether TWS finished the request with this
        // frame. Live, the substitute is a single `done` frame; were it ever
        // split, the terminal fails on the first part and drop cancels the rest.
        let done = match kind {
            WhatToShow::Trades => <TickLast as TickDecoder<TickLast>>::decode(message)?.1,
            WhatToShow::BidAsk => <TickBidAsk as TickDecoder<TickBidAsk>>::decode(message)?.1,
            WhatToShow::MidPoint => <TickMidpoint as TickDecoder<TickMidpoint>>::decode(message)?.1,
            _ => return Err(Error::unexpected_response(message)),
        };
        Ok(Self {
            ticks: Vec::new(),
            done,
            other_kind: Some(kind),
        })
    }

    /// Below server 215 TWS has no historical-ticks cancel, so dropping the
    /// subscription writes nothing.
    fn cancel_message(server_version: i32, request_id: Option<i32>, _context: Option<&DecoderContext>) -> Result<Option<Vec<u8>>, Error> {
        if !Features::CANCEL_CONTRACT_DATA.is_supported_by(server_version) {
            return Ok(None);
        }
        let request_id = error_helpers::require_request_id_for(request_id, "encode cancel historical ticks")?;
        common::encoders::encode_cancel_historical_ticks(request_id).map(Some)
    }

    /// The `done` frame is the last: TWS has finished the request, so drop
    /// writes no cancel.
    fn ends_request(&self) -> bool {
        self.done
    }
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
