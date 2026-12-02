//! TWS/Gateway configuration read and write.
//!
//! [`Client::config`](crate::Client::config) reads the API, precautions,
//! orders, and lock-and-exit settings the running gateway is configured with.
//! [`Client::update_config`](crate::Client::update_config) pushes partial edits
//! back through a fluent [`UpdateConfigBuilder`](crate::config::UpdateConfigBuilder),
//! returning an [`UpdateConfigResponse`](crate::config::UpdateConfigResponse) that
//! reports the changed fields, errors, and any warnings the gateway raised.
//!
//! Read fields mirror the wire message and are optional — a `None` means the
//! gateway did not report that setting, not that it is disabled. The same
//! domain types are reused as the write-side input: construct a partial edit
//! with `..Default::default()` and set only the fields you want to change.

use serde::{Deserialize, Serialize};

mod builder;
mod common;

// Re-export common functionality
use common::encoders;

pub use builder::UpdateConfigBuilder;

// Feature-specific implementations
#[cfg(feature = "sync")]
mod sync;

#[cfg(feature = "async")]
mod r#async;

/// A snapshot of the TWS/Gateway configuration.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    /// Lock-and-exit (auto-logoff) settings.
    pub lock_and_exit: Option<LockAndExit>,
    /// Configurable API message prompts and their default actions.
    pub messages: Vec<MessageSetting>,
    /// API-level configuration (precautions and settings).
    pub api: Option<ApiConfig>,
    /// Order-handling configuration.
    pub orders: Option<OrdersConfig>,
}

/// Auto-logoff / lock-and-exit configuration.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockAndExit {
    /// Time of day at which the gateway auto-logs off, 12-hour `HH:MM`.
    pub auto_logoff_time: Option<String>,
    /// Whether [`auto_logoff_time`](Self::auto_logoff_time) is before or after noon.
    #[serde(default, deserialize_with = "deserialize_optional_wire")]
    pub auto_logoff_period: Option<AutoLogoffPeriod>,
    /// Whether the gateway logs off or restarts at the auto-logoff time.
    #[serde(default, deserialize_with = "deserialize_optional_wire")]
    pub auto_logoff_type: Option<AutoLogoffType>,
}

/// A single configurable API message prompt.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageSetting {
    /// Message identifier.
    pub id: Option<i32>,
    /// Message title.
    pub title: Option<String>,
    /// Message body.
    pub message: Option<String>,
    /// The default action taken for this prompt.
    #[serde(default, deserialize_with = "deserialize_optional_wire")]
    pub default_action: Option<MessageAction>,
    /// Whether this prompt is enabled.
    pub enabled: Option<bool>,
}

/// API-level configuration.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiConfig {
    /// Order-precaution bypass flags.
    pub precautions: Option<ApiPrecautions>,
    /// General API settings.
    pub settings: Option<ApiSettings>,
}

/// Order-precaution bypass flags. Each `Some(true)` means the corresponding
/// safety confirmation is bypassed.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiPrecautions {
    /// Bypass order precautions.
    pub bypass_order_precautions: Option<bool>,
    /// Bypass bond warning.
    pub bypass_bond_warning: Option<bool>,
    /// Bypass negative-yield confirmation.
    pub bypass_negative_yield_confirmation: Option<bool>,
    /// Bypass called-bond warning.
    pub bypass_called_bond_warning: Option<bool>,
    /// Bypass same-action pair-trade warning.
    pub bypass_same_action_pair_trade_warning: Option<bool>,
    /// Bypass flagged-accounts warning.
    pub bypass_flagged_accounts_warning: Option<bool>,
    /// Bypass price-based volatility warning.
    pub bypass_price_based_volatility_warning: Option<bool>,
    /// Bypass redirect-order warning.
    pub bypass_redirect_order_warning: Option<bool>,
    /// Bypass no-overfill-protection warning.
    pub bypass_no_overfill_protection: Option<bool>,
    /// Bypass route-marketable-to-BBO warning.
    pub bypass_route_marketable_to_bbo: Option<bool>,
}

/// General API settings reported by the gateway.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiSettings {
    /// Read-only API mode.
    pub read_only_api: Option<bool>,
    /// Report total quantity for mutual funds.
    pub total_quantity_for_mutual_funds: Option<bool>,
    /// Download open orders on connection.
    pub download_open_orders_on_connection: Option<bool>,
    /// Include virtual FX positions.
    pub include_virtual_fx_positions: Option<bool>,
    /// Prepare daily PnL.
    pub prepare_daily_pnl: Option<bool>,
    /// Send status updates for volatility orders.
    pub send_status_updates_for_volatility_orders: Option<bool>,
    /// API message encoding.
    #[serde(default, deserialize_with = "deserialize_optional_wire")]
    pub encode_api_messages: Option<ApiMessageEncoding>,
    /// Socket port the gateway listens on.
    pub socket_port: Option<i32>,
    /// Use negative auto-range.
    pub use_negative_auto_range: Option<bool>,
    /// Create an API message log file.
    pub create_api_message_log_file: Option<bool>,
    /// Include market data in the log file.
    pub include_market_data_in_log_file: Option<bool>,
    /// Expose the trading schedule to the API.
    pub expose_trading_schedule_to_api: Option<bool>,
    /// Split insured deposit from cash balance.
    pub split_insured_deposit_from_cash_balance: Option<bool>,
    /// Send zero positions for today only.
    pub send_zero_positions_for_today_only: Option<bool>,
    /// Let API account requests switch subscription.
    pub let_api_account_requests_switch_subscription: Option<bool>,
    /// Use account groups with allocation methods.
    pub use_account_groups_with_allocation_methods: Option<bool>,
    /// Logging level.
    #[serde(default, deserialize_with = "deserialize_optional_wire")]
    pub logging_level: Option<LoggingLevel>,
    /// Master client id.
    pub master_client_id: Option<i32>,
    /// Bulk data timeout.
    pub bulk_data_timeout: Option<i32>,
    /// Component-exchange separator.
    pub component_exch_separator: Option<String>,
    /// Show forex data in 1/10 pips.
    pub show_forex_data_in_1_10_pips: Option<bool>,
    /// Allow forex trading in 1/10 pips.
    pub allow_forex_trading_in_1_10_pips: Option<bool>,
    /// Round account values to the nearest whole number.
    pub round_account_values_to_nearest_whole_number: Option<bool>,
    /// Send market data in lots for US stocks.
    pub send_market_data_in_lots_for_us_stocks: Option<bool>,
    /// Show advanced order reject in UI.
    pub show_advanced_order_reject_in_ui: Option<bool>,
    /// Reject messages above max rate.
    pub reject_messages_above_max_rate: Option<bool>,
    /// Maintain connection on incorrect fields.
    pub maintain_connection_on_incorrect_fields: Option<bool>,
    /// Compatibility mode for NASDAQ stocks.
    pub compatibility_mode_nasdaq_stocks: Option<bool>,
    /// The time zone historical data is returned in.
    #[serde(default, deserialize_with = "deserialize_optional_wire")]
    pub send_instrument_timezone: Option<TimeZoneSource>,
    /// Send forex data in compatibility mode.
    pub send_forex_data_in_compatibility_mode: Option<bool>,
    /// Maintain and resubmit orders on reconnect.
    pub maintain_and_resubmit_orders_on_reconnect: Option<bool>,
    /// Historical data max size.
    pub historical_data_max_size: Option<i32>,
    /// Auto-report netting-event contract trades.
    pub auto_report_netting_event_contract_trades: Option<bool>,
    /// Option-exercise request type.
    pub option_exercise_request_type: Option<String>,
    /// Allow localhost connections only.
    pub allow_localhost_only: Option<bool>,
    /// Trusted IP addresses.
    pub trusted_ips: Vec<String>,
}

/// Order-handling configuration.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrdersConfig {
    /// Smart-routing configuration.
    pub smart_routing: Option<OrdersSmartRouting>,
}

/// Smart-routing configuration.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrdersSmartRouting {
    /// Seek price improvement.
    pub seek_price_improvement: Option<bool>,
    /// Pre-open reroute.
    pub pre_open_reroute: Option<bool>,
    /// Do not route to dark pools.
    pub do_not_route_to_dark_pools: Option<bool>,
    /// Default algorithm.
    pub default_algorithm: Option<String>,
}

/// The gateway's response to an [`update_config`](crate::Client::update_config)
/// request.
///
/// If `warnings` is non-empty, the edit was not applied — re-submit the same
/// edit with each warning echoed via
/// [`UpdateConfigBuilder::accept_warning`] to proceed.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateConfigResponse {
    /// Outcome status reported by the gateway.
    pub status: Option<String>,
    /// Human-readable status message.
    pub message: Option<String>,
    /// Names of the settings that were changed.
    pub changed_fields: Vec<String>,
    /// Errors that prevented the edit from applying.
    pub errors: Vec<String>,
    /// Warnings the caller must acknowledge (echo back via
    /// [`UpdateConfigBuilder::accept_warning`]) before the edit is applied.
    pub warnings: Vec<ConfigWarning>,
}

/// A warning raised by the gateway while validating an
/// [`update_config`](crate::Client::update_config) edit.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigWarning {
    /// Identifier of the message prompt this warning corresponds to.
    pub message_id: Option<i32>,
    /// Warning title.
    pub title: Option<String>,
    /// Warning body.
    pub message: Option<String>,
}

/// A config enum field's deserializer: `null`, absent and `""` are `None`, so 5.x JSON that
/// stored an empty value still loads, as `ContractDetails` does for its dates.
fn deserialize_optional_wire<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: std::str::FromStr,
    T::Err: std::fmt::Display,
{
    Option::<String>::deserialize(deserializer)?
        .filter(|raw| !raw.is_empty())
        .map(|raw| raw.parse().map_err(serde::de::Error::custom))
        .transpose()
}

// Open: the config is read back and written with `update_config`, so a value the
// crate doesn't model must survive the round trip unchanged. Vocabularies are the
// proto comments; live values (docs/wire-facts/protocol.md) were all within them.

/// Level of detail for the API log ([`ApiSettings::logging_level`]).
///
/// A value this version doesn't model is kept as [`Unknown`](Self::Unknown) and sent back unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum LoggingLevel {
    /// System messages only. Wire value `system`.
    System,
    /// Errors. Wire value `error`.
    Error,
    /// Warnings. Wire value `warning`.
    Warning,
    /// Informational messages. Wire value `info`.
    Info,
    /// Full detail. Wire value `detail`.
    Detail,
    /// Value not modeled by this version of the API, carried as received.
    Unknown(String),
}

impl LoggingLevel {
    /// Return the TWS wire string; for [`Unknown`](Self::Unknown), the raw value as received.
    pub fn as_str(&self) -> &str {
        match self {
            Self::System => "system",
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Info => "info",
            Self::Detail => "detail",
            Self::Unknown(raw) => raw,
        }
    }

    fn from_wire(s: &str) -> Option<Self> {
        match s {
            "system" => Some(Self::System),
            "error" => Some(Self::Error),
            "warning" => Some(Self::Warning),
            "info" => Some(Self::Info),
            "detail" => Some(Self::Detail),
            _ => None,
        }
    }
}

impl_wire_enum!(LoggingLevel, fallback Unknown);

/// Encoding of API messages ([`ApiSettings::encode_api_messages`]).
///
/// A value this version doesn't model is kept as [`Unknown`](Self::Unknown) and sent back unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ApiMessageEncoding {
    /// The operating system's code page (for C++ clients). Wire value `osCodePage`.
    OsCodePage,
    /// 7-bit ASCII. Wire value `ascii7`.
    Ascii7,
    /// Value not modeled by this version of the API, carried as received.
    Unknown(String),
}

impl ApiMessageEncoding {
    /// Return the TWS wire string; for [`Unknown`](Self::Unknown), the raw value as received.
    pub fn as_str(&self) -> &str {
        match self {
            Self::OsCodePage => "osCodePage",
            Self::Ascii7 => "ascii7",
            Self::Unknown(raw) => raw,
        }
    }

    fn from_wire(s: &str) -> Option<Self> {
        match s {
            "osCodePage" => Some(Self::OsCodePage),
            "ascii7" => Some(Self::Ascii7),
            _ => None,
        }
    }
}

impl_wire_enum!(ApiMessageEncoding, fallback Unknown);

/// Time zone historical data is returned in ([`ApiSettings::send_instrument_timezone`]).
///
/// A value this version doesn't model is kept as [`Unknown`](Self::Unknown) and sent back unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TimeZoneSource {
    /// The time zone of the instrument's primary listing exchange. Wire value `instrument`.
    Instrument,
    /// The local time zone set in TWS or IB Gateway. Wire value `operator`.
    Operator,
    /// UTC. Wire value `utc`.
    Utc,
    /// Value not modeled by this version of the API, carried as received.
    Unknown(String),
}

impl TimeZoneSource {
    /// Return the TWS wire string; for [`Unknown`](Self::Unknown), the raw value as received.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Instrument => "instrument",
            Self::Operator => "operator",
            Self::Utc => "utc",
            Self::Unknown(raw) => raw,
        }
    }

    fn from_wire(s: &str) -> Option<Self> {
        match s {
            "instrument" => Some(Self::Instrument),
            "operator" => Some(Self::Operator),
            "utc" => Some(Self::Utc),
            _ => None,
        }
    }
}

impl_wire_enum!(TimeZoneSource, fallback Unknown);

/// What happens at the auto-logoff time ([`LockAndExit::auto_logoff_type`]).
///
/// A value this version doesn't model is kept as [`Unknown`](Self::Unknown) and sent back unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AutoLogoffType {
    /// Log off. Wire value `logoff`.
    Logoff,
    /// Restart. Wire value `restart`.
    Restart,
    /// Value not modeled by this version of the API, carried as received.
    Unknown(String),
}

impl AutoLogoffType {
    /// Return the TWS wire string; for [`Unknown`](Self::Unknown), the raw value as received.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Logoff => "logoff",
            Self::Restart => "restart",
            Self::Unknown(raw) => raw,
        }
    }

    fn from_wire(s: &str) -> Option<Self> {
        match s {
            "logoff" => Some(Self::Logoff),
            "restart" => Some(Self::Restart),
            _ => None,
        }
    }
}

impl_wire_enum!(AutoLogoffType, fallback Unknown);

/// Half of the day of the 12-hour [`LockAndExit::auto_logoff_time`] ([`LockAndExit::auto_logoff_period`]).
///
/// A value this version doesn't model is kept as [`Unknown`](Self::Unknown) and sent back unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AutoLogoffPeriod {
    /// Before noon. Wire value `AM`.
    Am,
    /// After noon. Wire value `PM`.
    Pm,
    /// Value not modeled by this version of the API, carried as received.
    Unknown(String),
}

impl AutoLogoffPeriod {
    /// Return the TWS wire string; for [`Unknown`](Self::Unknown), the raw value as received.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Am => "AM",
            Self::Pm => "PM",
            Self::Unknown(raw) => raw,
        }
    }

    fn from_wire(s: &str) -> Option<Self> {
        match s {
            "AM" => Some(Self::Am),
            "PM" => Some(Self::Pm),
            _ => None,
        }
    }
}

impl_wire_enum!(AutoLogoffPeriod, fallback Unknown);

/// Default action for an API message prompt ([`MessageSetting::default_action`]).
///
/// A value this version doesn't model is kept as [`Unknown`](Self::Unknown) and sent back unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MessageAction {
    /// Answer yes. Wire value `Yes`.
    Yes,
    /// Answer no. Wire value `No`.
    No,
    /// Don't show the prompt. Wire value `Hidden`.
    Hidden,
    /// Value not modeled by this version of the API, carried as received.
    Unknown(String),
}

impl MessageAction {
    /// Return the TWS wire string; for [`Unknown`](Self::Unknown), the raw value as received.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Yes => "Yes",
            Self::No => "No",
            Self::Hidden => "Hidden",
            Self::Unknown(raw) => raw,
        }
    }

    fn from_wire(s: &str) -> Option<Self> {
        match s {
            "Yes" => Some(Self::Yes),
            "No" => Some(Self::No),
            "Hidden" => Some(Self::Hidden),
            _ => None,
        }
    }
}

impl_wire_enum!(MessageAction, fallback Unknown);

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
