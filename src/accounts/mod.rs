//! # Account Management
//!
//! Account summary and updates, positions, PnL, managed accounts and family codes,
//! financial-advisor configuration, user info, soft-dollar tiers, server time, server
//! log level and third-party verification.

// Common implementation modules
pub(crate) mod common;

// Domain types
pub(crate) mod types;
pub use types::{AccountGroup, AccountId, ModelCode};

mod builders;
pub use builders::{AccountUpdatesMultiBuilder, PnLBuilder, PnLSingleBuilder, PositionsMultiBuilder};

use crate::contracts::Contract;
use crate::Error;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

// Public types - always available regardless of feature flags

#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
/// Account information as it appears in the TWS' Account Summary Window
pub struct AccountSummary {
    /// The account identifier.
    pub account: String,
    /// The account's attribute.
    pub tag: String,
    /// The account's attribute's value.
    pub value: String,
    /// The currency in which the value is expressed.
    pub currency: String,
}

/// Namespace (it has no values) for the account summary tags passed to account summary
/// requests; each tag names one account field to retrieve.
pub enum AccountSummaryTags {}

impl AccountSummaryTags {
    /// Identifies the account type (e.g. cash, margin, IRA).
    pub const ACCOUNT_TYPE: &'static str = "AccountType";
    /// Net liquidation value of the account including cash and positions.
    pub const NET_LIQUIDATION: &'static str = "NetLiquidation";
    /// Total cash across currencies converted to the base currency.
    pub const TOTAL_CASH_VALUE: &'static str = "TotalCashValue";
    /// Settled cash available for trading.
    pub const SETTLED_CASH: &'static str = "SettledCash";
    /// Accrued cash such as interest or dividends due.
    pub const ACCRUED_CASH: &'static str = "AccruedCash";
    /// Maximum capital available to open new positions.
    pub const BUYING_POWER: &'static str = "BuyingPower";
    /// Equity with loan value after margin calculations.
    pub const EQUITY_WITH_LOAN_VALUE: &'static str = "EquityWithLoanValue";
    /// Equity with loan value recorded on the previous trading day.
    pub const PREVIOUS_EQUITY_WITH_LOAN_VALUE: &'static str = "PreviousEquityWithLoanValue";
    /// Gross market value of all positions.
    pub const GROSS_POSITION_VALUE: &'static str = "GrossPositionValue";
    /// Regulation-T equity available in the account.
    ///
    /// The C# client and IB's tag reference spell this and [`REG_T_MARGIN`](Self::REG_T_MARGIN)
    /// `ReqT...`; TWS draws no row and no error for that spelling and answers only `RegT...`
    /// (live: 2026-11-15, paper). See `docs/wire-facts/accounts.md`.
    pub const REG_T_EQUITY: &'static str = "RegTEquity";
    /// Regulation-T margin requirement.
    pub const REG_T_MARGIN: &'static str = "RegTMargin";
    /// Special Memorandum Account value as defined by Regulation-T.
    pub const SMA: &'static str = "SMA";
    /// Initial margin requirement for current positions.
    pub const INIT_MARGIN_REQ: &'static str = "InitMarginReq";
    /// Maintenance margin requirement for current positions.
    pub const MAINT_MARGIN_REQ: &'static str = "MaintMarginReq";
    /// Funds currently available for trading.
    pub const AVAILABLE_FUNDS: &'static str = "AvailableFunds";
    /// Excess liquidity above maintenance requirements.
    pub const EXCESS_LIQUIDITY: &'static str = "ExcessLiquidity";
    /// Cushion percentage representing excess liquidity scaled by equity.
    pub const CUSHION: &'static str = "Cushion";
    /// Full initial margin requirement across all related accounts.
    pub const FULL_INIT_MARGIN_REQ: &'static str = "FullInitMarginReq";
    /// Full maintenance margin requirement across all related accounts.
    pub const FULL_MAINT_MARGIN_REQ: &'static str = "FullMaintMarginReq";
    /// Full funds available for trading across all related accounts.
    pub const FULL_AVAILABLE_FUNDS: &'static str = "FullAvailableFunds";
    /// Full excess liquidity across all related accounts.
    pub const FULL_EXCESS_LIQUIDITY: &'static str = "FullExcessLiquidity";
    /// Estimated time of the next margin change event.
    pub const LOOK_AHEAD_NEXT_CHANGE: &'static str = "LookAheadNextChange";
    /// Projected initial margin requirement at the next change.
    pub const LOOK_AHEAD_INIT_MARGIN_REQ: &'static str = "LookAheadInitMarginReq";
    /// Projected maintenance margin requirement at the next change.
    pub const LOOK_AHEAD_MAINT_MARGIN_REQ: &'static str = "LookAheadMaintMarginReq";
    /// Projected funds available for trading at the next change.
    pub const LOOK_AHEAD_AVAILABLE_FUNDS: &'static str = "LookAheadAvailableFunds";
    /// Projected excess liquidity at the next change.
    pub const LOOK_AHEAD_EXCESS_LIQUIDITY: &'static str = "LookAheadExcessLiquidity";
    /// Highest pending warning severity for the account.
    pub const HIGHEST_SEVERITY: &'static str = "HighestSeverity";
    /// Day trades remaining before hitting the PDT limit.
    pub const DAY_TRADES_REMAINING: &'static str = "DayTradesRemaining";
    /// Effective account leverage based on net liquidation.
    pub const LEVERAGE: &'static str = "Leverage";
    /// Returns cash balance data in the account's base currency only.
    /// Available since TWS Build 956 / IB Gateway 956.
    ///
    /// For currency-specific queries, use the literal string format `"$LEDGER:CURRENCY"`
    /// where CURRENCY is replaced with the actual currency code (e.g., `"$LEDGER:USD"`,
    /// `"$LEDGER:EUR"`, `"$LEDGER:HKD"`).
    pub const LEDGER: &'static str = "$LEDGER";
    /// Returns aggregated cash balance data across all accounts and currencies.
    /// Available since TWS Build 956 / IB Gateway 956.
    pub const LEDGER_ALL: &'static str = "$LEDGER:ALL";

    /// Every tag constant above except [`LEDGER`](Self::LEDGER) (base currency only): it
    /// holds [`LEDGER_ALL`](Self::LEDGER_ALL) instead.
    pub const ALL: &'static [&'static str] = &[
        Self::ACCOUNT_TYPE,
        Self::NET_LIQUIDATION,
        Self::TOTAL_CASH_VALUE,
        Self::SETTLED_CASH,
        Self::ACCRUED_CASH,
        Self::BUYING_POWER,
        Self::EQUITY_WITH_LOAN_VALUE,
        Self::PREVIOUS_EQUITY_WITH_LOAN_VALUE,
        Self::GROSS_POSITION_VALUE,
        Self::REG_T_EQUITY,
        Self::REG_T_MARGIN,
        Self::SMA,
        Self::INIT_MARGIN_REQ,
        Self::MAINT_MARGIN_REQ,
        Self::AVAILABLE_FUNDS,
        Self::EXCESS_LIQUIDITY,
        Self::CUSHION,
        Self::FULL_INIT_MARGIN_REQ,
        Self::FULL_MAINT_MARGIN_REQ,
        Self::FULL_AVAILABLE_FUNDS,
        Self::FULL_EXCESS_LIQUIDITY,
        Self::LOOK_AHEAD_NEXT_CHANGE,
        Self::LOOK_AHEAD_INIT_MARGIN_REQ,
        Self::LOOK_AHEAD_MAINT_MARGIN_REQ,
        Self::LOOK_AHEAD_AVAILABLE_FUNDS,
        Self::LOOK_AHEAD_EXCESS_LIQUIDITY,
        Self::HIGHEST_SEVERITY,
        Self::DAY_TRADES_REMAINING,
        Self::LEVERAGE,
        Self::LEDGER_ALL,
    ];
}

/// Result of an account summary request emitted by the [Client](crate::client::Client).
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum AccountSummaryResult {
    /// Summary of account details such as net liquidation, cash balance, etc.
    ///
    /// After [`End`](Self::End), TWS keeps sending rows on the same subscription.
    Summary(AccountSummary),
    /// End marker for the initial snapshot of account summaries.
    ///
    /// An `End` does not follow the rows TWS pushes later, so a consumer that wants complete
    /// updates must decide for itself when a pushed batch is finished. See
    /// [`Client::account_summary_snapshots`](crate::Client::account_summary_snapshots).
    End,
}

/// The latest account summary values, keyed by account, tag and currency.
///
/// Built from the rows of an account summary subscription with [`apply`](Self::apply). A push after
/// the initial snapshot need not resend every row, so each snapshot holds the most recent value of
/// every row seen so far, not just the latest batch.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct AccountSummarySnapshot {
    rows: BTreeMap<(String, String, String), AccountSummary>,
}

impl AccountSummarySnapshot {
    /// Stores a row as the latest value for its account, tag and currency.
    ///
    /// Returns `true` when the row was new or changed a value, `false` when it repeated the stored
    /// row. Use it to fold an [`account_summary`](crate::Client::account_summary) subscription
    /// yourself, e.g. with your own batching.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::accounts::{AccountSummary, AccountSummarySnapshot};
    ///
    /// let mut snapshot = AccountSummarySnapshot::default();
    /// let row = AccountSummary {
    ///     account: "DU1234567".to_string(),
    ///     tag: "NetLiquidation".to_string(),
    ///     value: "100.0".to_string(),
    ///     currency: "USD".to_string(),
    /// };
    ///
    /// assert!(snapshot.apply(row.clone()));
    /// assert!(!snapshot.apply(row));
    /// ```
    pub fn apply(&mut self, summary: AccountSummary) -> bool {
        let key = (summary.account.clone(), summary.tag.clone(), summary.currency.clone());
        if self.rows.get(&key) == Some(&summary) {
            return false;
        }
        self.rows.insert(key, summary);
        true
    }

    /// Returns the latest row for an account, tag and currency.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::accounts::AccountSummarySnapshot;
    ///
    /// let snapshot = AccountSummarySnapshot::default();
    /// assert!(snapshot.get("DU1234567", "NetLiquidation", "USD").is_none());
    /// ```
    pub fn get(&self, account: &str, tag: &str, currency: &str) -> Option<&AccountSummary> {
        self.rows.get(&(account.to_string(), tag.to_string(), currency.to_string()))
    }

    /// Iterates over the latest rows, ordered by account, tag and currency.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::accounts::AccountSummarySnapshot;
    ///
    /// let snapshot = AccountSummarySnapshot::default();
    /// assert_eq!(snapshot.iter().count(), 0);
    /// ```
    pub fn iter(&self) -> impl Iterator<Item = &AccountSummary> {
        self.rows.values()
    }

    /// Returns the number of rows.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Returns `true` when no row has been received.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

/// Aggregated profit and loss metrics for the entire account.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct PnL {
    /// DailyPnL for the position.
    /// `None` when TWS leaves the figure out.
    pub daily_pnl: Option<f64>,
    /// UnrealizedPnL total unrealized PnL for the position (since inception) updating in real time.
    /// `None` when TWS leaves the figure out.
    pub unrealized_pnl: Option<f64>,
    /// RealizedPnL is the realized PnL for the position.
    /// `None` when TWS leaves the figure out.
    pub realized_pnl: Option<f64>,
}

/// Real-time profit and loss metrics for a single position.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct PnLSingle {
    /// Current size of the position
    pub position: f64,
    /// DailyPnL for the position.
    /// `None` when TWS leaves the figure out.
    pub daily_pnl: Option<f64>,
    /// UnrealizedPnL is the total unrealized PnL for the position (since inception) updating in real time.
    /// `None` when TWS leaves the figure out, as it does for a flat position
    /// (live 2026-11-05, see `docs/wire-facts/accounts.md`).
    pub unrealized_pnl: Option<f64>,
    /// RealizedPnL is the realized PnL for the position.
    /// `None` when TWS leaves the figure out.
    pub realized_pnl: Option<f64>,
    /// Current market value of the position.
    /// `None` when TWS leaves the figure out.
    pub value: Option<f64>,
}

/// Open position held within the account.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Position {
    /// Account holding position
    pub account: String,
    /// The position's contract. `exchange` is a listing exchange, not where the position traded
    /// (AAPL options: `AMEX`; stocks: their primary listing, with `primary_exchange` empty); match
    /// positions to orders and executions by `contract_id` (live: 2026-11-24, server 223;
    /// `docs/wire-facts/accounts.md#exchange-on-positions-executions-and-order-echoes`).
    pub contract: Contract,
    /// Number of shares held
    pub position: f64,
    /// Average cost of shares
    pub average_cost: f64,
}

/// Messages emitted while streaming position updates.
#[allow(clippy::large_enum_variant)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PositionUpdate {
    /// Update for a position in the account
    Position(Position),
    /// Indicates all positions have been transmitted
    End,
}

/// Messages emitted while streaming model-code scoped position updates.
#[allow(clippy::large_enum_variant)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PositionUpdateMulti {
    /// Position update scoped to a specific account/model code pair.
    Position(PositionMulti),
    /// Indicates all positions have been transmitted.
    End,
}

/// Position scoped to a specific account and model code.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct PositionMulti {
    /// Account holding position
    pub account: String,
    /// Contract
    pub contract: Contract,
    /// Number of shares held
    pub position: f64,
    /// Average cost of shares
    pub average_cost: f64,
    /// Model code for the position. `None` when the frame has none: TWS left it out of every row of a
    /// request that named no model code (live: 2026-11-15, paper; see
    /// `docs/wire-facts/accounts.md#modelcode-omitted-when-no-model-is-requested`). An empty
    /// one also reads as `None`, and serde loads a stored `""` as `None`.
    #[serde(default, deserialize_with = "crate::messages::deserialize_non_empty")]
    pub model_code: Option<String>,
}

/// Family code assigned to a group of accounts.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct FamilyCode {
    /// Account ID for the account family
    pub account: String,
    /// Account family code
    pub family_code: String,
}

/// Account update events delivered while streaming high-level account data.
#[allow(clippy::large_enum_variant)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum AccountUpdate {
    /// Key/value update describing an account metric.
    AccountValue(AccountValue),
    /// Update describing a position's valuation data.
    PortfolioValue(AccountPortfolioValue),
    /// Timestamp indicating when the account snapshot was generated.
    UpdateTime(AccountUpdateTime),
    /// Indicates the end of the account update stream.
    End,
}

/// Prefix on the key of a per-currency ledger [`AccountMultiValue`] when the TWS/Gateway API
/// setting "Prepend '$LEDGER-' prefix to per-currency account values" is on. See
/// [`LedgerOnly`] for which rows carry it.
///
/// [`account_updates`](crate::Client::account_updates) never sends it (live: 2026-11-14).
/// Unrelated to the `$LEDGER` account summary group of [`AccountSummaryTags`].
pub const LEDGER_PREFIX: &str = "$LEDGER-";

/// Single account value update emitted by the API.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccountValue {
    /// Key describing the value
    pub key: String,
    /// Value corresponding to the key
    pub value: String,
    /// Currency of the value
    pub currency: String,
    /// Account ID (optional)
    pub account: Option<String>,
}

/// Aggregated valuation details for a single contract within the account.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccountPortfolioValue {
    /// Contract for the position
    pub contract: Contract,
    /// Number of shares held. `0` after a close: TWS keeps resending a closed position at
    /// zero, so filter on `position != 0` for open positions (live: 2026-12-01).
    pub position: f64,
    /// Current market price of the contract
    pub market_price: f64,
    /// Current market value of the position (shares * market price)
    pub market_value: f64,
    /// Average cost per share
    pub average_cost: f64,
    /// Unrealized profit and loss. `None` when TWS leaves the figure out, as seen on a flat
    /// crypto position (live: 2026-11-15, paper; see
    /// `docs/wire-facts/accounts.md#flat-position-sends-0`).
    pub unrealized_pnl: Option<f64>,
    /// Realized profit and loss
    pub realized_pnl: f64,
    /// Account holding the position
    pub account: Option<String>,
}

/// Timestamp wrapper for account update streams.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccountUpdateTime {
    /// Timestamp of the last account update
    pub timestamp: String,
}

/// Account update events scoped to an account/model code pair.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum AccountUpdateMulti {
    /// Key/value update for a specific account/model code pair.
    AccountMultiValue(AccountMultiValue),
    /// Indicates the end of the scoped account update stream.
    End,
}

/// Key/value pair returned for a specific account/model code pair.
///
/// With the TWS/Gateway API setting "Prepend '$LEDGER-' prefix to per-currency account values"
/// on, each per-currency ledger row, `BASE` included, arrives as `$LEDGER-<key>`
/// (`$LEDGER-AccruedCash`) and the account-level rows keep the bare key.
/// [`has_ledger_prefix`](Self::has_ledger_prefix) and [`base_key`](Self::base_key) split the
/// prefix off. With the setting off, no row carries it, and a key that is both a ledger and an
/// account-level key can arrive twice with the same key and currency; see [`LedgerOnly`]
/// (live: 2026-11-14). IB's TWS 10.47 release notes say the setting is on by default for new
/// installs and off for upgraded ones; not verified here.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccountMultiValue {
    /// Account ID
    pub account: String,
    /// Model code. `None` when the frame has none: TWS left it out of every row of a
    /// request that named no model code (live: 2026-11-15, paper; see
    /// `docs/wire-facts/accounts.md#modelcode-omitted-when-no-model-is-requested`). An empty
    /// one also reads as `None`, and serde loads a stored `""` as `None`.
    #[serde(default, deserialize_with = "crate::messages::deserialize_non_empty")]
    pub model_code: Option<String>,
    /// Key describing the value, with the [`LEDGER_PREFIX`] on per-currency ledger rows when
    /// the TWS setting is on
    pub key: String,
    /// Value corresponding to the key
    pub value: String,
    /// Currency of the value
    pub currency: String,
}

impl AccountMultiValue {
    /// `true` when `key` carries the [`LEDGER_PREFIX`].
    ///
    /// `false` does not mean account-level: with the TWS setting off, per-currency ledger
    /// rows carry no prefix either.
    pub fn has_ledger_prefix(&self) -> bool {
        self.key.starts_with(LEDGER_PREFIX)
    }

    /// `key` without the [`LEDGER_PREFIX`]; `key` itself when it has none.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::accounts::AccountMultiValue;
    ///
    /// let value = AccountMultiValue {
    ///     key: "$LEDGER-AccruedCash".to_string(),
    ///     value: "1000".to_string(),
    ///     currency: "USD".to_string(),
    ///     ..Default::default()
    /// };
    /// assert!(value.has_ledger_prefix());
    /// assert_eq!(value.base_key(), "AccruedCash");
    /// ```
    pub fn base_key(&self) -> &str {
        self.key.strip_prefix(LEDGER_PREFIX).unwrap_or(&self.key)
    }
}

/// User identity information returned by `Client::user_info`.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserInfo {
    /// White branding identifier, if applicable.
    pub white_branding_id: String,
}

/// Which keys an [`account_updates_multi`](crate::Client::account_updates_multi) subscription delivers.
///
/// `Yes` delivers only the per-currency ledger keys (`CashBalance`,
/// `NetLiquidationByCurrency`, ..., one set per currency and for `BASE`), TWS's light-weight
/// request. `No` delivers those same keys plus the account-level keys (`NetLiquidation`,
/// `BuyingPower`, `AvailableFunds`, ...).
///
/// Whether the ledger keys carry the [`LEDGER_PREFIX`] (`$LEDGER-CashBalance`) is a TWS/Gateway
/// setting, "Prepend '$LEDGER-' prefix to per-currency account values" (Global Configuration →
/// API → Settings). With it off, a key that is both a ledger and an account-level key (such as
/// `AccruedCash`) can arrive twice under `No` with the same key and currency, and nothing in
/// the row tells the two apart; turn the setting on, or request `Yes`, to separate them
/// (live: 2026-11-14).
///
/// Sent as TWS's `ledgerAndNLV` flag: `Yes` is `true`.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LedgerOnly {
    /// Only the per-currency ledger keys.
    Yes,
    /// The per-currency ledger keys plus the account-level keys.
    No,
}

/// Financial Advisor configuration data type.
///
/// Serde and utoipa use the wire code, a bare integer (`1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaDataType {
    /// Account groups configuration.
    Groups = 1,
    /// Account aliases configuration.
    AccountAliases = 3,
}

impl FaDataType {
    fn as_str(&self) -> &'static str {
        match self {
            Self::Groups => "1",
            Self::AccountAliases => "3",
        }
    }

    fn from_wire(s: &str) -> Option<Self> {
        match s {
            "1" => Some(Self::Groups),
            "3" => Some(Self::AccountAliases),
            _ => None,
        }
    }

    pub(crate) fn from_i32(v: i32) -> Result<Self, Error> {
        match v {
            1 => Ok(Self::Groups),
            3 => Ok(Self::AccountAliases),
            _ => Err(Error::invalid_value(v.to_string(), "unknown FaDataType")),
        }
    }
}

impl_wire_enum!(FaDataType, integer { Groups, AccountAliases });

/// Financial Advisor configuration data returned by `Client::fa_config`.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaConfig {
    /// Which FA dataset this configuration represents (echoed from the request).
    pub fa_data_type: FaDataType,
    /// The XML configuration data.
    pub xml: String,
}

/// Confirmation returned by `Client::replace_fa`.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplaceFaResult {
    /// Confirmation text from the server.
    pub text: String,
}

/// Server-side log verbosity level for TWS API diagnostics.
///
/// Serde and utoipa use the wire code, a bare integer (`4`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerLogLevel {
    /// System-level messages.
    System = 1,
    /// Error messages.
    Error = 2,
    /// Warning messages.
    Warning = 3,
    /// Informational messages.
    Info = 4,
    /// Detailed debugging output.
    Detail = 5,
}

impl ServerLogLevel {
    fn as_str(&self) -> &'static str {
        match self {
            Self::System => "1",
            Self::Error => "2",
            Self::Warning => "3",
            Self::Info => "4",
            Self::Detail => "5",
        }
    }

    fn from_wire(s: &str) -> Option<Self> {
        match s {
            "1" => Some(Self::System),
            "2" => Some(Self::Error),
            "3" => Some(Self::Warning),
            "4" => Some(Self::Info),
            "5" => Some(Self::Detail),
            _ => None,
        }
    }
}

impl_wire_enum!(
    ServerLogLevel,
    integer {
        System,
        Error,
        Warning,
        Info,
        Detail
    }
);

/// API verification data returned by `Client::verify_request`.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerificationChallenge {
    /// The API data string from the verification response.
    pub api_data: String,
}

/// Result of a `Client::verify_message` call.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerificationResult {
    /// Whether the verification was successful.
    pub is_successful: bool,
    /// Error text if verification failed.
    pub error_text: String,
}

// Feature-specific implementations
#[cfg(feature = "sync")]
pub(crate) mod sync;

#[cfg(all(feature = "sync", not(feature = "async")))]
pub use sync::AccountSummarySnapshots;

#[cfg(feature = "async")]
pub use r#async::AccountSummarySnapshots;

#[cfg(feature = "async")]
mod r#async;

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
