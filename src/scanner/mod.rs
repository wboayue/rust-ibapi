//! Market scanner functionality for discovering trading opportunities.
//!
//! This module provides access to Interactive Brokers' market scanner,
//! allowing users to scan for stocks and other instruments based on
//! various criteria and filters.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::contracts::TagValue;

// Maturity dates serialize as the `YYYYMMDD` text sent on the wire, which is also how 5.x stored
// them, rather than as `time`'s default `[year, ordinal]` array.
time::serde::format_description!(yyyymmdd, Date, "[year][month][day]");

// Common implementation modules
mod common;
// Test fixtures encode the request body with the production encoder.
#[cfg(test)]
pub(crate) use common::encoders::encode_subscription_params;

// Feature-specific implementations
#[cfg(feature = "sync")]
mod sync;

#[cfg(feature = "async")]
mod r#async;

// Public types - always available regardless of feature flags

/// Scanner subscription parameters.
///
/// [`new`](Self::new) takes the two fields TWS requires, the instrument and the scan code; every
/// other field is a public filter to assign. The codes (instruments, locations, scan codes, filter
/// tags) are listed in the XML that `Client::scanner_parameters` returns.
///
/// # Examples
///
/// ```
/// use ibapi::scanner::ScannerSubscription;
/// use time::macros::date;
///
/// let mut scan = ScannerSubscription::new("BOND", "NEAR_MATURITY_DATE");
/// scan.location_code = Some("BOND.US".to_string());
/// scan.number_of_rows = Some(10);
/// scan.maturity_date_above = Some(date!(2030 - 01 - 01));
/// assert_eq!(scan.instrument, "BOND");
/// ```
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ScannerSubscription {
    /// The number of rows to return, at least 1. `None` asks for TWS's maximum, which is also
    /// what it returns for a larger count: 50 rows (live: 2026-11-29, paper).
    /// `scanner_subscription` rejects `Some(0)` with
    /// [`ValidationError::InvalidField`](crate::builder::ValidationError::InvalidField): TWS answers
    /// 0 with error 162 (`docs/wire-facts/scanner.md#scanner-row-count`). Deserializing reads `-1`,
    /// the default in JSON written by 5.x, and a count above `u16::MAX` as `None`, and fails on
    /// another negative count.
    #[serde(default, serialize_with = "serialize_row_count", deserialize_with = "deserialize_row_count")]
    pub number_of_rows: Option<u16>,
    /// The instrument's type for the scan. I.e. STK, FUT.HK, etc. Required: TWS rejects a scan
    /// without one with error 162, so `scanner_subscription` rejects a blank one with
    /// [`ValidationError::InvalidField`](crate::builder::ValidationError::InvalidField) (`docs/wire-facts/scanner.md#scanner-required-fields-and-maturity-filters`).
    pub instrument: String,
    /// The request's location (STK.US, STK.US.MAJOR, etc). TWS accepts a scan without one.
    pub location_code: Option<String>,
    /// Same as TWS Market Scanner's "parameters" field, for example: TOP_PERC_GAIN. Required:
    /// TWS rejects a scan without one with error 162, so `scanner_subscription` rejects a blank
    /// one with [`ValidationError::InvalidField`](crate::builder::ValidationError::InvalidField).
    pub scan_code: String,
    /// Filters out Contracts which price is below this value
    pub above_price: Option<f64>,
    /// Filters out contracts which price is above this value.
    pub below_price: Option<f64>,
    /// Filters out Contracts which volume is above this value.
    pub above_volume: Option<i64>,
    /// Filters out Contracts which option volume is above this value.
    pub average_option_volume_above: Option<i64>,
    /// Filters out Contracts which market cap is above this value.
    pub market_cap_above: Option<f64>,
    /// Filters out Contracts which market cap is below this value.
    pub market_cap_below: Option<f64>,
    /// Filters out Contracts which Moody's rating is below this value.
    pub moody_rating_above: Option<String>,
    /// Filters out Contracts which Moody's rating is above this value.
    pub moody_rating_below: Option<String>,
    /// Filters out Contracts with a S&P rating below this value.
    pub sp_rating_above: Option<String>,
    /// Filters out Contracts with a S&P rating above this value.
    pub sp_rating_below: Option<String>,
    /// Filter out Contracts with a maturity date earlier than this value. Sent as `YYYYMMDD`,
    /// the form TWS applies (live: 2026-11-15, paper), and serialized the same way
    /// (`"20300101"`).
    #[serde(default, with = "yyyymmdd::option")]
    #[cfg_attr(feature = "utoipa", schema(value_type = Option<String>, example = "20300101"))]
    pub maturity_date_above: Option<time::Date>,
    /// Filter out Contracts with a maturity date older than this value. Sent and serialized as
    /// `YYYYMMDD`.
    #[serde(default, with = "yyyymmdd::option")]
    #[cfg_attr(feature = "utoipa", schema(value_type = Option<String>, example = "20351231"))]
    pub maturity_date_below: Option<time::Date>,
    /// Filter out Contracts with a coupon rate lower than this value.
    pub coupon_rate_above: Option<f64>,
    /// Filter out Contracts with a coupon rate higher than this value.
    pub coupon_rate_below: Option<f64>,
    /// Filters out Convertible bonds
    pub exclude_convertible: bool,
    /// For example, a pairing "Annual, true" used on the "top Option Implied Vol % Gainers" scan would return annualized volatilities.
    pub scanner_setting_pairs: Option<String>,
    /// CORP = Corporation, ADR = American Depositary Receipt, ETF = Exchange Traded Fund, REIT = Real Estate Investment Trust, CEF = Closed End Fund
    pub stock_type_filter: Option<String>,
    /// Further filters as tag-value pairs, for example `marketCapAbove` = `1000000000`. The tags
    /// are the filter codes in the `Client::scanner_parameters` XML. Optional when deserializing.
    #[serde(default)]
    pub filter_options: Vec<TagValue>,
}

/// Writes `number_of_rows` as the `i64` [`deserialize_row_count`] reads, so a format that isn't
/// self-describing (bincode, postcard) round-trips it; JSON is the same number either way.
fn serialize_row_count<S: Serializer>(rows: &Option<u16>, serializer: S) -> Result<S::Ok, S::Error> {
    rows.map(i64::from).serialize(serializer)
}

/// Reads `number_of_rows` written by 5.x as an `i32`: `-1`, its "unset" value, is `None`, and so
/// is a count above `u16::MAX`, for which TWS returns its maximum anyway. Another negative count,
/// which TWS rejects with 162, fails.
fn deserialize_row_count<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<u16>, D::Error> {
    match Option::<i64>::deserialize(deserializer)? {
        None | Some(-1) => Ok(None),
        Some(rows) if rows < 0 => Err(serde::de::Error::custom(format!(
            "number_of_rows {rows}: a row count can't be negative; use null for TWS's maximum"
        ))),
        Some(rows) => Ok(u16::try_from(rows).ok()),
    }
}

impl ScannerSubscription {
    /// A scan of `instrument` (`"STK"`) by `scan_code` (`"TOP_PERC_GAIN"`), the two fields TWS
    /// requires, with no location, no filters and no row count (TWS's maximum: 50 rows on paper).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::scanner::ScannerSubscription;
    ///
    /// let mut scan = ScannerSubscription::new("STK", "TOP_PERC_GAIN");
    /// scan.location_code = Some("STK.US.MAJOR".to_owned());
    /// scan.number_of_rows = Some(10);
    /// assert_eq!(scan.instrument, "STK");
    /// assert_eq!(scan.above_price, None);
    /// ```
    pub fn new(instrument: impl Into<String>, scan_code: impl Into<String>) -> Self {
        ScannerSubscription {
            number_of_rows: None,
            instrument: instrument.into(),
            location_code: None,
            scan_code: scan_code.into(),
            above_price: None,
            below_price: None,
            above_volume: None,
            average_option_volume_above: None,
            market_cap_above: None,
            market_cap_below: None,
            moody_rating_above: None,
            moody_rating_below: None,
            sp_rating_above: None,
            sp_rating_below: None,
            maturity_date_above: None,
            maturity_date_below: None,
            coupon_rate_above: None,
            coupon_rate_below: None,
            exclude_convertible: false,
            scanner_setting_pairs: None,
            stock_type_filter: None,
            filter_options: Vec::new(),
        }
    }
}

/// Provides the data resulting from the market scanner request.
///
/// The proto's `distance`, `benchmark` and `projection` are not decoded: IBKR documents
/// `distance` and `projection` as internal use only and `benchmark` as always empty, and a live
/// gateway sends none of them (`docs/wire-facts/scanner.md`).
///
/// A row carries no other contract details; request them with
/// [`Client::contract_details`](crate::Client::contract_details).
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct ScannerData {
    /// The ranking position of the contract in the scanner sort.
    pub rank: i32,
    /// The contract matching the scanner subscription. A row TWS sends without one is skipped,
    /// as the C# client does.
    pub contract: crate::contracts::Contract,
    /// The instrument's market name. `None` when TWS leaves it out, as it did in every probed
    /// bond and index scan row (live: 2026-12-03, paper), or sends it empty. See
    /// `docs/wire-facts/scanner.md#row-fields-bond-and-index-rows-carry-no-market_name`.
    pub market_name: Option<String>,
    /// IBKR documents it as describing the combo legs of an EFP scan row; not observed live.
    /// `None` when TWS leaves it out or sends it empty; it was absent from every probed row,
    /// none of them EFP.
    pub combo_key: Option<String>,
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
