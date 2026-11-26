//! Types shared by the crate's builders and input constructors: the typestate
//! [`Missing`] marker and [`ValidationError`].
//!
//! A typestate builder carries a required field as a type parameter that starts
//! as [`Missing`] and becomes the field's value once it is set. The terminal
//! (`build()`) exists only on the complete state, so a builder missing a required
//! field fails to compile instead of failing at runtime. `OrderBuilder` (side
//! and order type), its bracket builder and `ExerciseOptionsBuilder` work this
//! way, as do the contract and order-condition builders.
//!
//! A value that can only be checked at runtime fails with a [`ValidationError`]
//! when it is data a caller may correct: a quantity, a price or strike, a date
//! parsed from user or file input, a field on a caller-built `Order`.

use std::fmt;

use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

/// Marker for a required field a typestate builder has not been given yet.
#[derive(Debug, Clone, Copy)]
pub struct Missing;

/// A runtime input the client rejected before sending anything.
///
/// Returned on its own by input constructors (`ExpirationDate::new`,
/// `"20261218".parse::<ExpirationDate>()`) and inside
/// [`Error::Validation`](crate::Error::Validation) by builders' `build()` and client
/// methods. `?` converts
/// one into the other.
///
/// # Examples
///
/// ```
/// use ibapi::builder::ValidationError;
/// use ibapi::contracts::ExpirationDate;
///
/// match "20261340".parse::<ExpirationDate>() {
///     Err(ValidationError::InvalidDate { value, .. }) => assert_eq!(value, "20261340"),
///     other => panic!("unexpected {other:?}"),
/// }
/// ```
///
/// The enum is `#[non_exhaustive]`: the crate adds a variant for each new kind of check, so a
/// `match` needs a wildcard arm.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum ValidationError {
    /// Quantity must be positive and finite.
    InvalidQuantity(f64),
    /// Price must be finite (not NaN or infinity); a strike must also be positive.
    InvalidPrice(f64),
    /// Combination of inputs violates broker rules.
    InvalidCombination(String),
    /// Stop price conflicts with current market context.
    InvalidStopPrice {
        /// Stop trigger price supplied by caller.
        stop: f64,
        /// Reference market price used for validation.
        current: f64,
    },
    /// Limit price conflicts with current market context.
    InvalidLimitPrice {
        /// Limit price supplied by caller.
        limit: f64,
        /// Reference market price used for validation.
        current: f64,
    },
    /// Bracket order configuration is invalid.
    InvalidBracketOrder(String),
    /// Percentage value outside allowed range (10-50%).
    InvalidPercentage {
        /// The field name (e.g., "max_pct_vol", "pct_vol").
        field: &'static str,
        /// The invalid value provided.
        value: f64,
        /// Minimum allowed value.
        min: f64,
        /// Maximum allowed value.
        max: f64,
    },
    /// A caller-supplied value, or a field of one, that TWS would reject or the client refuses:
    /// `Order::ext_operator`, an `Order::order_id` that differs from the id the order is placed
    /// under, or text parsed into a request parameter such as a `Duration`.
    InvalidField {
        /// The field, as `Type::field`, or the type name when a whole value was parsed from text
        /// (`"Duration"`).
        field: &'static str,
        /// The rejected value.
        value: String,
        /// Why it was rejected, or what is accepted.
        reason: String,
    },
    /// Not a real date or contract month in the expected form.
    InvalidDate {
        /// The rejected input: the text parsed, or the components as `YYYY-MM-DD` / `YYYY-MM`.
        value: String,
        /// The form or constraint expected, such as `"YYYYMMDD"`.
        expected: &'static str,
    },
    /// A `[start, end)` range the client rejects before sending: `end` not after `start`, or a
    /// `start` not before now where TWS only serves a range ending now (a continuous future).
    /// When `end > start`, the range was rejected for the second reason.
    InvalidRange {
        /// The range's start, as passed.
        start: OffsetDateTime,
        /// The range's end, as passed.
        end: OffsetDateTime,
        /// What the range must satisfy, such as `"end must be after start"`.
        reason: &'static str,
    },
}

impl fmt::Display for ValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidQuantity(q) => write!(f, "Invalid quantity: {}", q),
            Self::InvalidPrice(p) => write!(f, "Invalid price: {}", p),
            Self::InvalidCombination(msg) => write!(f, "Invalid combination: {}", msg),
            Self::InvalidStopPrice { stop, current } => {
                write!(f, "Invalid stop price {} for current price {}", stop, current)
            }
            Self::InvalidLimitPrice { limit, current } => {
                write!(f, "Invalid limit price {} for current price {}", limit, current)
            }
            Self::InvalidBracketOrder(msg) => write!(f, "Invalid bracket order: {}", msg),
            Self::InvalidPercentage { field, value, min, max } => {
                write!(f, "Invalid {}: {} (must be between {} and {})", field, value, min, max)
            }
            Self::InvalidField { field, value, reason } => write!(f, "Invalid {field} {value:?}: {reason}"),
            Self::InvalidDate { value, expected } => write!(f, "Invalid date {value:?}: expected {expected}"),
            Self::InvalidRange { start, end, reason } => write!(f, "Invalid range [{}, {}): {reason}", rfc3339(start), rfc3339(end)),
        }
    }
}

impl ValidationError {
    /// A `[start, end)` range with `end` not after `start`.
    pub(crate) fn reversed_range(start: OffsetDateTime, end: OffsetDateTime) -> Self {
        Self::InvalidRange {
            start,
            end,
            reason: "end must be after start",
        }
    }
}

/// RFC 3339 text, or the default form for a year RFC 3339 can't hold.
fn rfc3339(time: &OffsetDateTime) -> String {
    time.format(&Rfc3339).unwrap_or_else(|_| time.to_string())
}

impl std::error::Error for ValidationError {}

#[cfg(test)]
#[path = "builder_tests.rs"]
mod tests;
