//! Helper functions for creating order conditions with a fluent API.
//!
//! This module provides ergonomic helper functions that return partially-built
//! condition builders, enabling a fluent API for adding conditions to orders.
//!
//! # Examples
//!
//! ```no_run
//! use ibapi::orders::builder::{price, time, margin};
//!
//! // Create conditions using helper functions
//! let price_cond = price(265598, "SMART").greater_than(150.0);
//! let time_cond = time().greater_than(time::macros::datetime!(2025-12-30 14:30 -5));
//! let margin_cond = margin().less_than(30);
//! ```

use crate::contracts::{ContractId, SecurityType};
use crate::orders::conditions::*;
use crate::orders::OrderCondition;

/// Create a price condition builder.
///
/// # Parameters
///
/// - `contract_id`: Contract identifier for the instrument to monitor
/// - `exchange`: Exchange where the price is monitored
///
/// # Examples
///
/// ```no_run
/// use ibapi::orders::builder::price;
///
/// let condition = price(265598, "SMART")
///     .greater_than(150.0)
///     .build();
/// ```
///
/// `contract_id` is anything that converts into [`ContractId`]: an integer literal,
/// an `i32` or a `ContractId`. An order id is not a contract id:
///
/// ```compile_fail,E0277
/// use ibapi::orders::builder::price;
/// use ibapi::orders::OrderId;
///
/// let condition = price(OrderId::new(1), "SMART");
/// ```
pub fn price(contract_id: impl Into<ContractId>, exchange: impl Into<String>) -> PriceConditionBuilder {
    PriceCondition::builder(contract_id, exchange)
}

/// Create a time condition builder.
///
/// # Examples
///
/// ```no_run
/// use ibapi::orders::builder::time;
/// use time::macros::datetime;
///
/// // Sent in UTC: "20251230 19:30:00 UTC".
/// let condition = time()
///     .greater_than(datetime!(2025-12-30 14:30 -5))
///     .build();
/// ```
pub fn time() -> TimeConditionBuilder {
    TimeCondition::builder()
}

/// Create a margin condition builder.
///
/// # Examples
///
/// ```no_run
/// use ibapi::orders::builder::margin;
///
/// let condition = margin()
///     .less_than(30)
///     .build();
/// ```
pub fn margin() -> MarginConditionBuilder {
    MarginCondition::builder()
}

/// Create a volume condition builder.
///
/// # Parameters
///
/// - `contract_id`: Contract identifier for the instrument to monitor
/// - `exchange`: Exchange where volume is monitored
///
/// # Examples
///
/// ```no_run
/// use ibapi::orders::builder::volume;
///
/// let condition = volume(76792991, "SMART")
///     .greater_than(50_000_000)
///     .build();
/// ```
pub fn volume(contract_id: impl Into<ContractId>, exchange: impl Into<String>) -> VolumeConditionBuilder {
    VolumeCondition::builder(contract_id, exchange)
}

/// Create an execution condition directly.
///
/// Unlike other condition types, execution conditions don't have a threshold,
/// so this function returns an `OrderCondition` directly rather than a builder.
///
/// # Parameters
///
/// - `symbol`: Symbol of the contract
/// - `security_type`: Security type (e.g., [`SecurityType::Stock`])
/// - `exchange`: Exchange where execution is monitored
///
/// # Examples
///
/// ```no_run
/// use ibapi::contracts::SecurityType;
/// use ibapi::orders::builder::execution;
///
/// let condition = execution("MSFT", SecurityType::Stock, "SMART");
/// ```
pub fn execution(symbol: impl Into<String>, security_type: SecurityType, exchange: impl Into<String>) -> OrderCondition {
    OrderCondition::Execution(ExecutionCondition {
        symbol: symbol.into(),
        security_type: Some(security_type),
        exchange: exchange.into(),
        is_conjunction: true,
    })
}

/// Create a percent change condition builder.
///
/// # Parameters
///
/// - `contract_id`: Contract identifier for the instrument to monitor
/// - `exchange`: Exchange where price change is monitored
///
/// # Examples
///
/// ```no_run
/// use ibapi::orders::builder::percent_change;
///
/// let condition = percent_change(756733, "SMART")
///     .greater_than(2.0)
///     .build();
/// ```
pub fn percent_change(contract_id: impl Into<ContractId>, exchange: impl Into<String>) -> PercentChangeConditionBuilder {
    PercentChangeCondition::builder(contract_id, exchange)
}

#[cfg(test)]
#[path = "condition_helpers_tests.rs"]
mod tests;
