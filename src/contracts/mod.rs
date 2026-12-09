//! Contract definitions and related functionality for trading instruments.
//!
//! This module provides data structures for representing various financial instruments
//! including stocks, options, futures, and complex securities. It includes contract
//! creation helpers, validation, and conversion utilities.

use std::convert::From;
use std::fmt::Debug;
use std::string::ToString;

use serde::Deserialize;
use serde::Serialize;
use tick_types::TickType;

use crate::orders::ShortSaleSlot;
use crate::Error;
use crate::ToField;
use crate::WireTime;

// Re-export builder and contract types
pub use builders::*;
pub use common::contract_builder::ContractBuilder;
pub use contract_details_builder::ContractDetailsBuilder;
pub use option_chain_builder::OptionChainBuilder;
pub use types::*;

use crate::builder::Missing;

// Common implementation modules
mod common;
mod contract_details_builder;
mod option_chain_builder;

// Internal grouping; their `pub` items are re-exported above
// via `pub use builders::*;` / `pub use types::*;`. Users reach the types as
// `ibapi::contracts::*`, not via these submodule paths.
pub(crate) mod builders;
pub(crate) mod types;

// Feature-specific implementations
#[cfg(feature = "sync")]
mod sync;

#[cfg(feature = "async")]
mod r#async;

/// Tick type constants used in option computations and market data.
pub mod tick_types;

// Models

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
/// SecurityType enumerates available security types
///
/// `Unknown` preserves a wire value this crate does not model; `Display` writes
/// it back unchanged. Parse a wire string with `s.parse::<SecurityType>()`.
pub enum SecurityType {
    /// Stock (or ETF)
    Stock,
    /// Option
    Option,
    /// Future
    Future,
    /// Continuous Future
    ContinuousFuture,
    /// Index
    Index,
    /// Futures option
    FuturesOption,
    /// Forex pair
    ForexPair,
    /// Combo
    Spread,
    ///  Warrant
    Warrant,
    /// Bond
    Bond,
    /// Commodity
    Commodity,
    /// News
    News,
    /// Mutual fund
    MutualFund,
    /// Crypto currency
    Crypto,
    /// Contract for difference
    CFD,
    /// Dutch warrant or structured product (`IOPT`)
    StructuredProduct,
    /// Event contract (`EC`)
    EventContract,
    /// A security type this crate does not model, holding the raw wire value
    Unknown(String),
}

impl SecurityType {
    /// Return the IBKR wire string; for `Unknown` it borrows the raw value.
    pub fn as_str(&self) -> &str {
        match self {
            SecurityType::Stock => "STK",
            SecurityType::Option => "OPT",
            SecurityType::Future => "FUT",
            SecurityType::ContinuousFuture => "CONTFUT",
            SecurityType::Index => "IND",
            SecurityType::FuturesOption => "FOP",
            SecurityType::ForexPair => "CASH",
            SecurityType::Spread => "BAG",
            SecurityType::Warrant => "WAR",
            SecurityType::Bond => "BOND",
            SecurityType::Commodity => "CMDTY",
            SecurityType::News => "NEWS",
            SecurityType::MutualFund => "FUND",
            SecurityType::Crypto => "CRYPTO",
            SecurityType::CFD => "CFD",
            SecurityType::StructuredProduct => "IOPT",
            SecurityType::EventContract => "EC",
            SecurityType::Unknown(name) => name,
        }
    }

    fn from_wire(s: &str) -> Option<Self> {
        match s {
            "STK" => Some(Self::Stock),
            "OPT" => Some(Self::Option),
            "FUT" => Some(Self::Future),
            "CONTFUT" => Some(Self::ContinuousFuture),
            "IND" => Some(Self::Index),
            "FOP" => Some(Self::FuturesOption),
            "CASH" => Some(Self::ForexPair),
            "BAG" => Some(Self::Spread),
            "WAR" => Some(Self::Warrant),
            "BOND" => Some(Self::Bond),
            "CMDTY" => Some(Self::Commodity),
            "NEWS" => Some(Self::News),
            "FUND" => Some(Self::MutualFund),
            "CRYPTO" => Some(Self::Crypto),
            "CFD" => Some(Self::CFD),
            "IOPT" => Some(Self::StructuredProduct),
            "EC" => Some(Self::EventContract),
            _ => None,
        }
    }
}

impl_wire_enum!(SecurityType, fallback Unknown);

#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
/// Contract describes an instrument's definition.
///
/// Prefer the typed entry points (`Contract::stock`, `Contract::call`, `Contract::put`,
/// `Contract::futures`, `Contract::forex`, `Contract::crypto`, `Contract::index`,
/// `Contract::bond_cusip`, `Contract::bond_isin`, `Contract::spread`) or the
/// field-minimal [`ContractBuilder::new`] — they set the correct field types and
/// sensible defaults for you. A bare struct literal with `..Default::default()` also
/// works when you need full control over individual fields. It defaults to exchange `SMART`,
/// an unset security type, and currency `USD` (see [`Currency`] for a contract listed in
/// another currency). [`ContractBuilder::new`] leaves the exchange empty.
///
/// # Examples
///
/// ```
/// use ibapi::contracts::Contract;
///
/// let contract = Contract::stock("AAPL").build();
/// ```
pub struct Contract {
    /// The unique IB contract identifier.
    pub contract_id: i32,
    /// The underlying's asset symbol.
    pub symbol: Symbol,
    /// Type of security (stock, option, future, etc.). `None` when unset: a contract built
    /// without one, or one TWS sent without a `secType`. Unset sends no `secType`: TWS
    /// resolves a lookup by [`contract_id`](Self::contract_id) without one and rejects a
    /// lookup by symbol (error 321; live: 2026-11-27).
    pub security_type: Option<SecurityType>,
    /// The contract's last trading day ([`Expiry::Date`], `YYYYMMDD`) or contract
    /// month ([`Expiry::Month`], `YYYYMM`), for options and futures. `None` when
    /// unset (stocks, an open futures query).
    #[serde(default, deserialize_with = "types::deserialize_optional_expiry")]
    pub last_trade_date_or_contract_month: Option<Expiry>,
    /// The option's strike price. `None` when unset: a non-option contract, or a query for
    /// every strike. For a contract whose
    /// [`price_magnifier`](ContractDetails::price_magnifier) is above 1, TWS expects it in the
    /// market-data sub-unit (`450` cents for a corn option struck at $4.50) but reports it in
    /// contract details in the currency unit (`4.5`).
    ///
    /// TWS sends `0.0` on a contract with no strike (live: 2026-11-15 and 2026-11-16, paper),
    /// so `0.0` decodes to `None`, as a missing strike does. A request sends no strike for
    /// `None` or `Some(0.0)`: an explicit strike of `0.0` matches no contract (live: 2026-11-15,
    /// paper). A `Some(0.0)` set directly is stored as given and is not equal to a decoded
    /// contract's `None`; the constructors store the normalized form.
    #[serde(default, deserialize_with = "types::deserialize_optional_strike")]
    pub strike: Option<f64>,
    /// Option type (only meaningful when `security_type == Some(SecurityType::Option)`).
    /// `None` on non-option contracts. Wire values are `"C"` (Call) and `"P"` (Put).
    pub right: Option<OptionRight>,
    /// The instrument's multiplier (options, futures). `None` when unset, and on contracts TWS
    /// sends without one: stocks, bonds, crypto and indexes (live: 2026-11-15, paper;
    /// `docs/wire-facts/contracts.md#contractdetails-field-presence-by-security-type`). `None`
    /// sends no multiplier. Fractional values exist: MBT and MET use `0.1` (live: 2026-12-02,
    /// paper; `docs/wire-facts/contracts.md#multiplier-is-fractional-mbt-and-met-use-01`).
    #[serde(default, deserialize_with = "types::deserialize_optional_multiplier")]
    pub multiplier: Option<f64>,
    /// The destination exchange.
    pub exchange: Exchange,
    /// The underlying's currency.
    pub currency: Currency,
    /// The contract's symbol within its primary exchange. For US options, this is the OCC symbol.
    ///
    /// Other exchanges use their own layouts: `HSI25600L6` on HKFE (class, strike, month and right
    /// letter, one-digit year), `K200992L6.KS` on KSE, `TCH DEC26 640 C` for a SEHK stock option,
    /// a 9-digit exchange code on OSE.JPN. Read the strike, right and expiry from their fields
    /// rather than parsing this (live: 2026-11-24, server 223;
    /// `docs/wire-facts/contracts.md#local-symbols-of-hkfe-ose-and-kse-options`).
    pub local_symbol: String,
    /// The contract's primary exchange.
    /// For smart routed contracts, used to define contract in case of ambiguity.
    /// Should be defined as native exchange of contract, e.g. ISLAND for MSFT For exchanges which contain a period in name, will only be part of exchange name prior to period, i.e. ENEXT for ENEXT.BE.
    pub primary_exchange: Exchange,
    /// The trading class name for this contract. Available in TWS contract description window as well. For example, GBL Dec '13 future's trading class is "FGBL".
    pub trading_class: String,
    /// If set to true, contract details requests and historical data queries can be performed pertaining to expired futures contracts. Expired options or other instrument types are not available.
    pub include_expired: bool,
    /// `None` when no external identifier; otherwise paired with [`security_id`](Self::security_id) (e.g. `Some(SecurityIdType::Isin)` with `security_id = "US0378331005"`).
    pub security_id_type: Option<SecurityIdType>,
    /// Identifier of the security type.
    pub security_id: String,
    /// Description of the combo legs.
    pub combo_legs_description: String,
    /// Individual legs composing a combo contract.
    pub combo_legs: Vec<ComboLeg>,
    /// Delta and underlying price for Delta-Neutral combo orders. Underlying (STK or FUT), delta and underlying price goes into this attribute.
    pub delta_neutral_contract: Option<DeltaNeutralContract>,

    /// The last trade date of the contract, returned by the server for derivatives
    /// (OPT/FUT/FOP). `None` for STK/BOND, or when the server value isn't `YYYYMMDD`.
    pub last_trade_date: Option<time::Date>,

    /// Identifier of the issuer for bonds and structured products.
    pub issuer_id: String,
    /// Human-readable description provided by TWS.
    pub description: String,
}

impl Default for Contract {
    fn default() -> Self {
        Self {
            contract_id: 0,
            symbol: Symbol::default(),
            security_type: None,
            last_trade_date_or_contract_month: None,
            strike: None,
            right: None,
            multiplier: None,
            exchange: Exchange::default(), // "SMART"
            currency: Currency::default(), // "USD"
            local_symbol: String::new(),
            primary_exchange: Exchange::from(""), // Empty, not "SMART"
            trading_class: String::new(),
            include_expired: false,
            security_id_type: None,
            security_id: String::new(),
            combo_legs_description: String::new(),
            combo_legs: Vec::new(),
            delta_neutral_contract: None,
            last_trade_date: None,
            issuer_id: String::new(),
            description: String::new(),
        }
    }
}

impl Contract {
    /// Creates a stock contract builder.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, Exchange, Currency};
    ///
    /// // Simple stock
    /// let aapl = Contract::stock("AAPL").build();
    ///
    /// // Stock with customization
    /// let toyota = Contract::stock("7203")
    ///     .on_exchange("TSEJ")
    ///     .in_currency("JPY")
    ///     .build();
    /// ```
    pub fn stock(symbol: impl Into<Symbol>) -> StockBuilder {
        StockBuilder::new(symbol)
    }

    /// Creates a call option contract builder.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::Contract;
    ///
    /// let call = Contract::call("AAPL")
    ///     .strike(150.0)
    ///     .expires_on(2024, 12, 20)
    ///     .build()?;
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn call(symbol: impl Into<Symbol>) -> OptionBuilder<Missing, Missing> {
        OptionBuilder::call(symbol)
    }

    /// Creates a put option contract builder.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::Contract;
    ///
    /// let put = Contract::put("SPY")
    ///     .strike(450.0)
    ///     .expires_on(2024, 12, 20)
    ///     .build()?;
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn put(symbol: impl Into<Symbol>) -> OptionBuilder<Missing, Missing> {
        OptionBuilder::put(symbol)
    }

    /// Creates a futures contract builder.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, ContractMonth};
    ///
    /// let es = Contract::futures("ES")
    ///     .expires_in(ContractMonth::new(2024, 3).expect("valid month"))
    ///     .build();
    /// ```
    ///
    /// For an open `contract_details` query, end with [`any_month`](FuturesBuilder::any_month)
    /// instead of a specific month. A month *terminal* is still required — calling `build()`
    /// straight after `futures(..)` does not compile:
    ///
    /// ```compile_fail,E0599
    /// use ibapi::contracts::Contract;
    ///
    /// let es = Contract::futures("ES").build(); // no `build` without a month terminal
    /// ```
    pub fn futures(symbol: impl Into<Symbol>) -> FuturesBuilder<Missing> {
        FuturesBuilder::new(symbol)
    }

    /// Creates a continuous futures contract builder.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, ContractMonth};
    ///
    /// let es = Contract::continuous_futures("ES")
    ///     .on_exchange("CME")
    ///     .build();
    /// ```
    ///
    /// # Front month
    ///
    /// [`Client::front_month`](crate::Client::front_month) turns a continuous future into the
    /// contract IB currently treats as its front month, typed
    /// [`Future`](SecurityType::Future).
    pub fn continuous_futures(symbol: impl Into<Symbol>) -> ContinuousFuturesBuilder {
        ContinuousFuturesBuilder::new(symbol)
    }

    /// Starts a query for the option contracts listed on `underlying`.
    ///
    /// Pass `underlying` as `contract_details` returns it. The query is `OPT` on `SMART` for a
    /// stock, ETF or index, and `FOP` on the future's exchange for a future or continuous
    /// future. It names no strike, so TWS returns every matching listed contract in one reply.
    /// Narrow it by expiry, right or trading class, then pass it to
    /// [`Client::option_contracts`](crate::Client::option_contracts).
    ///
    /// `option_chain` returns expiries and strikes, not contracts, and most of their combinations
    /// are not listed; it stays the cheap way to see which expiries and strikes exist. What TWS
    /// returns for this query (live 2026-11-24, server 223, and 2026-12-03, server 226):
    ///
    /// - A futures-option reply spans several futures: ES December 2026 options belong to ESZ6
    ///   and ESH7. `option_contracts` keeps the ones on `underlying`.
    /// - TWS narrows expiries by one date or one month only; filter a range of expiries or
    ///   strikes from the rows. Strikes are in currency units, while `option_chain` strikes of a
    ///   magnified product are in its sub-unit (see
    ///   [`price_magnifier`](ContractDetails::price_magnifier)).
    /// - Without an expiry a reply can take over a minute, with every row at the end; one month
    ///   took 0.8 to 20 seconds. Asking per month bounds each reply.
    ///
    /// The `SMART` default was probed for US underlyings only; elsewhere set the option exchange
    /// with [`on_exchange`](OptionsQueryBuilder::on_exchange). Measurements:
    /// `docs/wire-facts/contracts.md`, "Listing option contracts".
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] if `underlying` is not a stock,
    /// index, future or continuous future, or is a future with no exchange.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, ContractMonth, SecurityType};
    ///
    /// let es = Contract::futures("ES").on_exchange("CME").expires_in(ContractMonth::new(2026, 12)?).build();
    /// let query = Contract::options_on(&es)?.expiring_in(ContractMonth::new(2026, 12)?).puts();
    /// assert_eq!(query.build().security_type, Some(SecurityType::FuturesOption));
    ///
    /// let bond = Contract { security_type: Some(SecurityType::Bond), ..Default::default() };
    /// assert!(Contract::options_on(&bond).is_err());
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn options_on(underlying: &Contract) -> Result<OptionsQueryBuilder, crate::Error> {
        OptionsQueryBuilder::new(underlying)
    }

    /// Creates a forex contract builder.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, Currency};
    ///
    /// let eur_usd = Contract::forex("EUR", "USD").build();
    /// ```
    pub fn forex(base: impl Into<Currency>, quote: impl Into<Currency>) -> ForexBuilder {
        ForexBuilder::new(base, quote)
    }

    /// Creates a crypto contract builder.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::Contract;
    ///
    /// let btc = Contract::crypto("BTC").build();
    /// ```
    pub fn crypto(symbol: impl Into<Symbol>) -> CryptoBuilder {
        CryptoBuilder::new(symbol)
    }

    /// Creates an index contract builder.
    ///
    /// [`on_exchange`](IndexBuilder::on_exchange) is required before
    /// [`build`](IndexBuilder::build): TWS resolves an index only on its host exchange, which
    /// differs by index. The currency is optional and unset by default; a wrong one draws error
    /// 200. Set [`in_currency`](IndexBuilder::in_currency) to the index's own currency to send
    /// what 5.x sent (live: 2026-11-29; `docs/wire-facts/contracts.md#index-exchanges-that-resolve`).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::Contract;
    ///
    /// let spx = Contract::index("SPX").on_exchange("CBOE").build();
    /// let dax = Contract::index("DAX").on_exchange("EUREX").in_currency("EUR").build();
    /// ```
    pub fn index(symbol: impl Into<Symbol>) -> IndexBuilder {
        IndexBuilder::new(symbol)
    }

    /// Create a bond contract with CUSIP identifier
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::Contract;
    ///
    /// // US Treasury bond by CUSIP
    /// let bond = Contract::bond_cusip("912810RN0");
    /// ```
    pub fn bond_cusip(cusip: impl Into<String>) -> Contract {
        Contract::bond(BondIdentifier::Cusip(Cusip::new(cusip)))
    }

    /// Create a bond contract with ISIN identifier
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::Contract;
    ///
    /// // European bond by ISIN
    /// let bond = Contract::bond_isin("DE0001102309");
    /// ```
    pub fn bond_isin(isin: impl Into<String>) -> Contract {
        Contract::bond(BondIdentifier::Isin(Isin::new(isin)))
    }

    /// Create a bond contract with CUSIP or ISIN identifier
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, BondIdentifier, Cusip, Isin};
    ///
    /// // US Treasury bond by CUSIP
    /// let bond = Contract::bond(BondIdentifier::Cusip(Cusip::new("912810RN0")));
    ///
    /// // European bond by ISIN
    /// let bond = Contract::bond(BondIdentifier::Isin(Isin::new("DE0001102309")));
    /// ```
    pub fn bond(identifier: BondIdentifier) -> Contract {
        let (security_id_type, currency, security_id) = match identifier {
            BondIdentifier::Cusip(cusip) => (SecurityIdType::Cusip, "USD", cusip.0),
            BondIdentifier::Isin(isin) => (SecurityIdType::Isin, isin.implied_currency(), isin.0),
        };

        Contract {
            symbol: Symbol::new(security_id.clone()),
            security_type: Some(SecurityType::Bond),
            security_id_type: Some(security_id_type),
            security_id,
            exchange: "SMART".into(),
            currency: currency.into(),
            ..Default::default()
        }
    }

    /// Creates a spread/combo contract builder for the combo `symbol`.
    ///
    /// The symbol is usually the underlying. For a combo across underlyings, join them with a
    /// comma in the order TWS lists them, which was alphabetical in the two pairs probed (`AAPL,IBM` on TWS 223 too): legs
    /// SPY then QQQ need `"QQQ,SPY"`, and `"SPY,QQQ"` is rejected with 478 (live: 2026-11-26,
    /// `docs/wire-facts/orders.md#combo-bag-orders`). TWS rejects a combo without a symbol
    /// with 321, so [`build`](SpreadBuilder::build) rejects an empty one.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::Contract;
    ///
    /// let spread = Contract::spread("AAPL").long_calendar(12345, 67890).build()?;
    /// assert_eq!(spread.symbol.to_string(), "AAPL");
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn spread(symbol: impl Into<Symbol>) -> SpreadBuilder {
        SpreadBuilder::new(symbol)
    }

    /// Creates a spread/combo contract builder whose symbol and currency come from its legs.
    ///
    /// Add the legs with [`leg`](SpreadBuilder::leg), from the leg contracts
    /// [`contract_details`](crate::client::Client::contract_details) returns.
    /// [`build`](SpreadBuilder::build) then sets:
    ///
    /// - **Symbol**: the leg symbols, sorted bytewise and joined with a comma (`"AAPL,IBM"`).
    ///   TWS rejects a symbol that doesn't match the legs with 478, and echoes this form for
    ///   the pairs probed (`docs/wire-facts/orders.md#combo-bag-orders`).
    /// - **Currency**: the first leg's that has one, else `USD`. TWS rejects a SMART combo
    ///   without one with 321.
    ///
    /// [`in_currency`](SpreadBuilder::in_currency) overrides the currency. To name the symbol
    /// yourself, start from [`spread`](Self::spread). Legs added by contract id with
    /// [`add_leg`](SpreadBuilder::add_leg) carry no symbol, so a combo built only from them
    /// fails `build` with an empty symbol.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, LegAction};
    ///
    /// // Leg contracts as `contract_details` returns them.
    /// let long_call = Contract { contract_id: 101, symbol: "AAPL".into(), currency: "USD".into(), ..Default::default() };
    /// let short_call = Contract { contract_id: 102, symbol: "AAPL".into(), currency: "USD".into(), ..Default::default() };
    ///
    /// let vertical = Contract::spread_from_legs()
    ///     .leg(&long_call, LegAction::Buy)
    ///     .done()
    ///     .leg(&short_call, LegAction::Sell)
    ///     .done()
    ///     .build()?;
    /// assert_eq!(vertical.symbol.as_str(), "AAPL");
    /// assert_eq!(vertical.combo_legs[1].contract_id, 102);
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn spread_from_legs() -> SpreadBuilder {
        SpreadBuilder::from_legs()
    }

    /// Creates a news contract from the specified provider code.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, Symbol, Exchange};
    ///
    /// let news = Contract::news("BRFG");
    /// assert_eq!(news.symbol, Symbol::from("BRFG:BRFG_ALL"));
    /// assert_eq!(news.exchange, Exchange::from("BRFG"));
    /// ```
    pub fn news(provider_code: &str) -> Contract {
        Contract {
            symbol: Symbol::new(format!("{provider_code}:{provider_code}_ALL")),
            security_type: Some(SecurityType::News),
            exchange: Exchange::from(provider_code),
            ..Default::default()
        }
    }

    /// Creates a simple option contract from the specified parameters.
    /// Currency defaults to USD and exchange defaults to SMART.
    ///
    /// For new code, prefer the `Contract::call()` / `Contract::put()` builders.
    ///
    /// # Arguments
    /// * `symbol` - Symbol of the underlying asset
    /// * `expiration_date` - Expiration date of option contract (YYYYMMDD)
    /// * `strike` - Strike price of the option contract. `0.0` is stored as `None`, so
    ///   `contract_details` lists every strike of the expiry
    /// * `right` - `OptionRight::Call` or `OptionRight::Put`
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, ExpirationDate, OptionRight, Symbol};
    ///
    /// let call = Contract::option("AAPL", ExpirationDate::new(2024, 1, 19).expect("valid date"), 150.0, OptionRight::Call);
    /// assert_eq!(call.symbol, Symbol::from("AAPL"));
    /// assert_eq!(call.strike, Some(150.0));
    /// assert_eq!(call.right, Some(OptionRight::Call));
    /// ```
    // Legacy all-required convenience kept flat; `call()` / `put()` are the builder path
    // (docs/rules/style/param-budget.md).
    pub fn option(symbol: impl Into<Symbol>, expiration_date: ExpirationDate, strike: f64, right: OptionRight) -> Contract {
        Contract {
            symbol: symbol.into(),
            security_type: Some(SecurityType::Option),
            exchange: "SMART".into(),
            currency: "USD".into(),
            last_trade_date_or_contract_month: Some(expiration_date.into()),
            strike: crate::contracts::nonzero_strike(Some(strike)),
            right: Some(right),
            ..Default::default()
        }
    }

    /// Returns true if this contract represents a bag/combo order.
    pub fn is_bag(&self) -> bool {
        self.security_type == Some(SecurityType::Spread)
    }
}

/// A single component within a combo contract.
///
/// `ComboLeg::default()` has `contract_id` and `ratio` `0`, and neither is sent. TWS rejects a
/// leg without a ratio with error 321; it does not read a missing ratio as `1`
/// (live 2026-11-15, paper; `docs/wire-facts/orders.md#combo-bag-orders`).
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ComboLeg {
    /// The Contract's IB's unique id.
    pub contract_id: i32,
    /// Select the relative number of contracts for the leg you are constructing. To help determine the ratio for a specific combination order, refer to the Interactive Analytics section of the User's Guide.
    pub ratio: i32,
    /// The side of the leg (`Buy` / `Sell` / `SellShort`). Combo legs do not
    /// accept `SLONG` — for long-undelivered semantics use the outer
    /// `Order.action: Action::SellLong`.
    pub action: LegAction,
    /// The destination exchange to which the order will be routed.
    pub exchange: String,
    /// Specifies whether an order is an open or closing order.
    /// For institutional customers to determine if this order is to open or close a position.
    pub open_close: ComboLegOpenClose,
    /// For stock legs when doing institutional short selling: where the shares come from, with
    /// the designated location for [`ShortSaleSlot::ThirdParty`] (same type as
    /// [`Order::short_sale_slot`](crate::orders::Order::short_sale_slot)).
    /// [`ShortSaleSlot::None`] is sent as no value, and an absent value decodes to it.
    pub short_sale_slot: ShortSaleSlot,
    /// Short sale uptick rule code for the leg: `0` does not apply the rule, `-1` applies it
    /// (`ComboLeg.proto`). `0` is sent as no value.
    pub exempt_code: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
/// OpenClose specifies whether an order is an open or closing order.
pub enum ComboLegOpenClose {
    /// Same as the parent security. This is the only option for retail customers. Wire code `0`.
    #[default]
    Same,
    /// Open. This value is only valid for institutional customers. Wire code `1`.
    Open,
    /// Close. This value is only valid for institutional customers. Wire code `2`.
    Close,
    /// Any other code, including IB's own "unknown" position (`3`), carried as received and
    /// sent back unchanged.
    Unknown(i32),
}

impl_wire_code!(ComboLegOpenClose {
    Same = 0,
    Open = 1,
    Close = 2,
});

#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
/// Delta and underlying price for Delta-Neutral combo orders.
/// Underlying (STK or FUT), delta and underlying price goes into this attribute.
pub struct DeltaNeutralContract {
    /// The unique contract identifier specifying the security. Used for Delta-Neutral Combo contracts.
    pub contract_id: i32,
    /// The underlying stock or future delta. Used for Delta-Neutral Combo contracts.
    pub delta: f64,
    /// The price of the underlying. Used for Delta-Neutral Combo contracts.
    pub price: f64,
}

/// ContractDetails provides extended contract details.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContractDetails {
    /// A fully-defined Contract object.
    pub contract: Contract,
    /// The market name for this product.
    pub market_name: String,
    /// The minimum allowed price variation. Note that many securities vary their minimum tick size according to their price. This value will only show the smallest of the different minimum tick sizes regardless of the product's price. Full information about the minimum increment price structure can be obtained with the reqMarketRule function or the IB Contract and Security Search site.
    ///
    /// It is the increment of the first band of the rule that
    /// `market_rule_id(&details.contract.exchange)` returns, whatever the price. A contract can
    /// carry different rules per exchange: an SNDL option queried on SMART reports 0.01, and
    /// queried on CBOE 0.05 (live: 2026-12-01, server 226). Within a rule, 7203 on TSEJ (rule
    /// 1460: 0.1 below 1,000 JPY, 0.5 from 1,000) reports 0.1 while trading near 2,000, and ES
    /// options (rule 235: 0.05 below 5, up to 0.5 from 100) report 0.05. To check a price, use
    /// the band for that price in the rule from [`market_rule_id`](Self::market_rule_id), scaled
    /// by [`price_magnifier`](Self::price_magnifier) (live: 2026-11-25, server 223;
    /// `docs/wire-facts/contracts.md#market-rule-ids-align-with-valid-exchanges`; scaling: live
    /// 2026-12-01, server 226, `docs/wire-facts/contracts.md#price-magnifier-units`).
    pub min_tick: f64,
    /// How many market-data price units make one currency unit: `100` for a contract quoted in
    /// a sub-unit, such as CBOT corn in cents or an LSE stock in pence, otherwise `1`. TWS sent
    /// `1` or `100` for every contract checked, never `0` (live: 2026-11-23, server 223).
    ///
    /// For a contract with a magnifier above 1, TWS uses both units:
    ///
    /// | Value | Unit | ZC corn |
    /// | --- | --- | --- |
    /// | Market data and historical bar prices | sub-unit | `449` |
    /// | [`OptionChain::strikes`] | sub-unit | `450` |
    /// | [`Contract::strike`] in a request | sub-unit | `450` |
    /// | [`Contract::strike`] in contract details | currency unit | `4.5` |
    /// | [`OptionComputation::option_price`] and [`OptionComputation::underlying_price`] | currency unit | `0.07875`, `4.4875` |
    /// | The underlying price passed to `calculate_option_price` | currency unit | `4.49` |
    /// | [`min_tick`](Self::min_tick) | currency unit | `0.0025` |
    /// | `market_rule` band edges and increments | currency unit | `0.0025` |
    ///
    /// So price × multiplier / magnifier is the notional value (ZC `449` × `5000` / `100` is
    /// $22,450), even where the sub-unit is not a currency: the FTSE 100 future (`Z` on ICEEU)
    /// trades in index points with a magnifier of `100` and a multiplier of `1000`.
    ///
    /// IB's documentation says that from TWS 972 the magnifier no longer applies to
    /// futures-option strikes. Of the strike values, only contract details report the currency
    /// unit: a ZC option requested with strike `4.5` draws error 200 and needs `450`, and
    /// `historical_data` rejects the contract details' own contract (strike `4.5` with its
    /// contract id) the same way. Send the strike multiplied by the magnifier, or no strike (`None`)
    /// with the contract id (`docs/wire-facts/contracts.md#price-magnifier-units`).
    pub price_magnifier: i32,
    /// Supported order types for this product.
    pub order_types: Vec<String>,
    /// Valid exchange fields when placing an order for this contract, in the
    /// same order as [`market_rule_ids`](Self::market_rule_ids).
    pub valid_exchanges: Vec<String>,
    /// For derivatives, the contract ID (conID) of the underlying instrument.
    pub underlying_contract_id: i32,
    /// Descriptive name of the product.
    pub long_name: String,
    /// The contract month, [`Expiry::Month`] (`YYYYMM`), when TWS sends it (derivatives and
    /// bonds); `None` for a stock.
    /// Not always the month of [`real_expiration_date`](Self::real_expiration_date): CL `CLF7`
    /// sends `202701` and expires `20261221`. Text in another form is kept as
    /// [`Expiry::Unknown`] rather than failing the response. *Live 2026-12-02, paper Gateway,
    /// server 226; `docs/wire-facts/contracts.md`.*
    #[serde(default, deserialize_with = "types::deserialize_optional_expiry")]
    pub contract_month: Option<Expiry>,
    /// The industry classification of the underlying/product. For example, Financial.
    pub industry: String,
    /// The industry category of the underlying. For example, InvestmentSvc.
    pub category: String,
    /// The industry subcategory of the underlying. For example, Brokerage.
    pub subcategory: String,
    /// The zone of [`trading_hours`](Self::trading_hours) and
    /// [`liquid_hours`](Self::liquid_hours) for the requested exchange, as a legacy zone name
    /// (`US/Eastern`, `US/Central`, `MET`, `GB-Eire`, `Japan`, `Hongkong` seen live); on SMART it
    /// can be the listing's zone (`US/Central` for SPXW). Not always the zone of
    /// [`last_trade_time`](Self::last_trade_time): see
    /// [`last_trade_date_time`](Self::last_trade_date_time).
    pub time_zone_id: String,
    /// The trading hours of the product on the requested exchange, one entry per session, in
    /// wall clock time in [`time_zone_id`](Self::time_zone_id). TWS 970 and later send
    /// `YYYYMMDD:HHMM-YYYYMMDD:HHMM` or `YYYYMMDD:CLOSED`, covering about a week from the
    /// request date (a TWS setting extends it to a month), e.g.
    /// `["20261112:1700-20261113:1600", "20261114:CLOSED"]`. The same instrument can have
    /// different hours on different exchanges. [`trading_sessions`](Self::trading_sessions)
    /// parses them.
    pub trading_hours: Vec<String>,
    /// The liquid hours (regular trading hours) of the product on the requested exchange, in the
    /// same form as [`trading_hours`](Self::trading_hours). A date can hold two sessions, and a
    /// date the full session trades can be `CLOSED` here.
    /// [`liquid_sessions`](Self::liquid_sessions) parses them.
    pub liquid_hours: Vec<String>,
    /// Contains the Economic Value Rule name and the respective optional argument. The two values should be separated by a colon. For example, aussieBond:YearsToExpiration=3. When the optional argument is not present, the first value will be followed by a colon.
    pub ev_rule: String,
    /// Tells you approximately how much the market value of a contract would change if the price were to change by 1. It cannot be used to get market value by multiplying the price by the approximate multiplier.
    pub ev_multiplier: f64,
    /// Aggregated group Indicates the smart-routing group to which a contract belongs. contracts which cannot be smart-routed have aggGroup = -1.
    pub agg_group: i32,
    /// A list of contract identifiers that the customer is allowed to view. CUSIP/ISIN/etc. For US stocks, receiving the ISIN requires the CUSIP market data subscription. For Bonds, the CUSIP or ISIN is input directly into the symbol field of the Contract class.
    pub sec_id_list: Vec<TagValue>,
    /// For derivatives, the symbol of the underlying contract.
    pub underlying_symbol: String,
    /// For a derivative, the security type of its underlying: [`Stock`](SecurityType::Stock)
    /// for a stock option, [`Future`](SecurityType::Future) for a futures option,
    /// [`Index`](SecurityType::Index) for a future on an index. `None` when the contract has no
    /// underlying, as for a stock or an index.
    pub underlying_security_type: Option<SecurityType>,
    /// Market rule ids, one per entry of [`valid_exchanges`](Self::valid_exchanges)
    /// and in the same order: the rule for that exchange. Ids can differ by
    /// exchange, so look one up with [`market_rule_id`](Self::market_rule_id)
    /// rather than taking the first.
    /// Pass it to `market_rule` for the price increments at a given price.
    pub market_rule_ids: Vec<i32>,
    /// The real expiration date, [`Expiry::Date`] (`YYYYMMDD`), for a derivative; `None` for a
    /// stock. Text in another form is kept as [`Expiry::Unknown`] rather than failing the
    /// response. *Live 2026-12-02, paper Gateway, server 226; `docs/wire-facts/contracts.md`.*
    #[serde(default, deserialize_with = "types::deserialize_optional_expiry")]
    pub real_expiration_date: Option<Expiry>,
    /// The time of day the contract stops trading on its last trading day, wall clock with no
    /// zone: `HH:MM:SS`, or empty when TWS sends the date alone.
    /// [`last_trade_date_time`](Self::last_trade_date_time) joins it with the date. For an
    /// option on a US stock or ETF it was New York time in every probe, whatever
    /// [`time_zone_id`](Self::time_zone_id) says. Under the gateway's "UTC format" or "operator
    /// timezone" setting the clock is UTC or the operator's zone instead;
    /// [`ContractDetailsWithLastTrade::last_trade`] says which.
    pub last_trade_time: String,
    /// Stock type.
    pub stock_type: String,
    /// How the product settles on expiry: `"Cash"` or `"Physical Delivery"`. Empty for a stock
    /// and when TWS omits it (live: 2026-12-01, server 226; `docs/wire-facts/contracts.md`).
    pub settlement_method: String,
    /// The nine-character bond CUSIP. For Bonds only. Receiving CUSIPs requires a CUSIP market data subscription.
    pub cusip: String,
    /// Identifies the credit rating of the issuer. This field is not currently available from the TWS API. For Bonds only. A higher credit rating generally indicates a less risky investment. Bond ratings are from Moody's and S&P respectively. Not currently implemented due to bond market data restrictions.
    pub ratings: String,
    /// A description string containing further descriptive information about the bond. For Bonds only.
    pub desc_append: String,
    /// The type of bond, such as "CORP.".
    pub bond_type: String,
    /// The type of bond coupon. This field is currently not available from the TWS API. For Bonds only.
    pub coupon_type: String,
    /// If true, the bond can be called by the issuer under certain conditions. This field is currently not available from the TWS API. For Bonds only.
    pub callable: bool,
    /// Values are True or False. If true, the bond can be sold back to the issuer under certain conditions. This field is currently not available from the TWS API. For Bonds only.
    pub puttable: bool,
    /// The interest rate used to calculate the amount you will receive in interest payments over the course of the year. This field is currently not available from the TWS API. For Bonds only.
    pub coupon: f64,
    /// Values are True or False. If true, the bond can be converted to stock under certain conditions. This field is currently not available from the TWS API. For Bonds only.
    pub convertible: bool,
    /// The date on which the issuer must repay the face value of the bond. This field is currently not available from the TWS API. For Bonds only. Not currently implemented due to bond market data restrictions.
    pub maturity: String,
    /// The date the bond was issued. This field is currently not available from the TWS API. For Bonds only. Not currently implemented due to bond market data restrictions.
    pub issue_date: String,
    /// Only if bond has embedded options. This field is currently not available from the TWS API. Refers to callable bonds and puttable bonds. Available in TWS description window for bonds.
    pub next_option_date: String,
    /// Type of embedded option. This field is currently not available from the TWS API. Only if bond has embedded options.
    pub next_option_type: String,
    /// Only if bond has embedded options. This field is currently not available from the TWS API. For Bonds only.
    pub next_option_partial: bool,
    /// If populated for the bond in IB's database. For Bonds only.
    pub notes: String,
    /// Order's minimal size.
    ///
    /// For TSE and SEHK stocks this is the board lot (7203 on TSEJ: 100; 5 on SEHK: 400), and
    /// [`size_increment`](Self::size_increment) equals it. TWS rejects a smaller order with 388,
    /// and one that is not a multiple of the lot with 461; with the two fields equal, the probe
    /// could not tell which governs the 461 (live: 2026-11-24, server 223;
    /// `docs/wire-facts/contracts.md#board-lots-min_size-and-size_increment`).
    ///
    /// `None` when TWS reports no size rules for the contract (field absent,
    /// empty, or an "unset" sentinel); `Some(0.0)` is a real zero.
    pub min_size: Option<f64>,
    /// Order's size increment.
    ///
    /// `None` when TWS reports no size rules for the contract; see [`Self::min_size`].
    pub size_increment: Option<f64>,
    /// Order's suggested size increment.
    ///
    /// `None` when TWS reports no size rules for the contract; see [`Self::min_size`].
    pub suggested_size_increment: Option<f64>,
    /// IBKR's `minAlgoSize`; by its name, a minimum algo-order size.
    ///
    /// A live check found `Some(0.0)` on every contract probed (stock, future, forex, crypto,
    /// event contract), including AAPL, which takes algo orders, so `0` does not mean algos are
    /// refused (`docs/wire-facts/contracts.md#event-contract-minalgosize-and-precision-fields`).
    /// `None` when TWS leaves it out.
    #[serde(default)]
    pub min_algo_size: Option<f64>,
    /// Last price precision, IBKR's `lastPricePrecision`: a step such as `0.000001`, not a digit
    /// count.
    ///
    /// A live check found it only on a stock (AAPL, `0.000001`, smaller than its `min_tick`),
    /// and `None` on futures, forex, crypto and event contracts. What the step governs is
    /// undocumented
    /// (`docs/wire-facts/contracts.md#event-contract-minalgosize-and-precision-fields`).
    #[serde(default)]
    pub last_price_precision: Option<f64>,
    /// Last size precision, IBKR's `lastSizePrecision`: a step such as `0.000001`, not a digit
    /// count. Seen with [`last_price_precision`](Self::last_price_precision); see there.
    #[serde(default)]
    pub last_size_precision: Option<f64>,

    // Fund fields (populated only for FUND security type)
    /// Fund name.
    pub fund_name: String,
    /// Fund family.
    pub fund_family: String,
    /// Fund type.
    pub fund_type: String,
    /// Fund front load.
    pub fund_front_load: String,
    /// Fund back load.
    pub fund_back_load: String,
    /// Fund back load time interval.
    pub fund_back_load_time_interval: String,
    /// Fund management fee.
    pub fund_management_fee: String,
    /// Whether the fund is closed.
    pub fund_closed: bool,
    /// Whether the fund is closed for new investors.
    pub fund_closed_for_new_investors: bool,
    /// Whether the fund is closed for new money.
    pub fund_closed_for_new_money: bool,
    /// Fund notify amount.
    pub fund_notify_amount: String,
    /// Fund minimum initial purchase.
    pub fund_minimum_initial_purchase: String,
    /// Fund subsequent minimum purchase.
    pub fund_subsequent_minimum_purchase: String,
    /// Fund blue sky states.
    pub fund_blue_sky_states: String,
    /// Fund blue sky territories.
    pub fund_blue_sky_territories: String,
    /// Fund distribution policy indicator; `None` when absent or empty.
    pub fund_distribution_policy_indicator: Option<FundDistributionPolicyIndicator>,
    /// Fund asset type; `None` when absent or empty.
    pub fund_asset_type: Option<FundAssetType>,

    /// Ineligibility reasons for the contract.
    pub ineligibility_reasons: Vec<IneligibilityReason>,

    // event contracts (ForecastEx)
    /// An event contract's topic, such as `"US Fed Funds Target Rate"`. Empty for other
    /// contracts. IBKR's `eventContract1`.
    #[serde(default)]
    pub event_contract_topic: String,
    /// An event contract's description: its strike, expiry and right, such as
    /// `"FF Jan28'27 3.125"`. Empty for other contracts. IBKR's `eventContractDescription1`.
    #[serde(default)]
    pub event_contract_description: String,
    /// An event contract's full question, such as `"Will the US Fed Funds Target Rate be set
    /// above 3.125% at the FOMC meeting ending January 27, 2027?"`. Empty for other
    /// contracts. IBKR's `eventContractDescription2`.
    #[serde(default)]
    pub event_contract_question: String,
}

impl ContractDetails {
    /// The market rule id for `exchange`, one of [`valid_exchanges`](Self::valid_exchanges);
    /// pass it to `market_rule` for that exchange's price increments.
    ///
    /// Pass the exchange the order is sent to. TWS checks an order's price against that
    /// exchange's rule, and SMART can have its own: 7203 LMT 2000.1 was accepted on SMART (rule
    /// 3407, 0.1 below 10,000 JPY) and refused with 110 on TSEJ (rule 1460, 0.5 above 1,000) (live:
    /// 2026-11-25, server 223; `docs/wire-facts/contracts.md#market-rule-ids-align-with-valid-exchanges`).
    ///
    /// `None` when `exchange` is not a valid exchange, or when the two lists
    /// differ in length, so the ids can't be matched to exchanges (TWS sends
    /// them aligned).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::ContractDetails;
    ///
    /// let mut details = ContractDetails::default();
    /// details.valid_exchanges = vec!["SMART".into(), "IBIS".into()];
    /// details.market_rule_ids = vec![1874, 1943];
    /// assert_eq!(details.market_rule_id("IBIS"), Some(1943));
    /// assert_eq!(details.market_rule_id("NYSE"), None);
    /// ```
    pub fn market_rule_id(&self, exchange: &str) -> Option<i32> {
        if self.valid_exchanges.len() != self.market_rule_ids.len() {
            return None;
        }
        self.valid_exchanges
            .iter()
            .zip(&self.market_rule_ids)
            .find_map(|(valid, &id)| (valid == exchange).then_some(id))
    }

    /// The sessions of [`trading_hours`](Self::trading_hours), in the order TWS lists them.
    ///
    /// Times are wall clock in [`time_zone_id`](Self::time_zone_id); see [`TradingSession`]. The
    /// list covers about a week from the request date, so a date outside it (a distant expiry)
    /// has no session here.
    ///
    /// # Errors
    ///
    /// [`Error::Parse`] for an entry that is neither `YYYYMMDD:HHMM-YYYYMMDD:HHMM` nor
    /// `YYYYMMDD:CLOSED`, the forms TWS 970 and later send.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{ContractDetails, TradingSession};
    /// use time::macros::{date, datetime};
    ///
    /// let mut details = ContractDetails::default();
    /// details.trading_hours = vec!["20261112:1700-20261113:1600".into(), "20261114:CLOSED".into()];
    /// assert_eq!(
    ///     details.trading_sessions()?,
    ///     vec![
    ///         TradingSession::Open { start: datetime!(2026-11-12 17:00), end: datetime!(2026-11-13 16:00) },
    ///         TradingSession::Closed(date!(2026 - 11 - 14)),
    ///     ]
    /// );
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn trading_sessions(&self) -> Result<Vec<TradingSession>, Error> {
        parse_sessions(&self.trading_hours)
    }

    /// The sessions of [`liquid_hours`](Self::liquid_hours) (regular trading hours), in the
    /// order TWS lists them. Same forms and errors as [`trading_sessions`](Self::trading_sessions).
    ///
    /// # Examples
    ///
    /// A date can hold two liquid sessions:
    ///
    /// ```
    /// use ibapi::contracts::{ContractDetails, TradingSession};
    /// use time::macros::datetime;
    ///
    /// let mut details = ContractDetails::default();
    /// details.liquid_hours = vec!["20261118:0830-20261118:1600".into(), "20261118:1700-20261119:1600".into()];
    /// assert_eq!(
    ///     details.liquid_sessions()?,
    ///     vec![
    ///         TradingSession::Open { start: datetime!(2026-11-18 08:30), end: datetime!(2026-11-18 16:00) },
    ///         TradingSession::Open { start: datetime!(2026-11-18 17:00), end: datetime!(2026-11-19 16:00) },
    ///     ]
    /// );
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn liquid_sessions(&self) -> Result<Vec<TradingSession>, Error> {
        parse_sessions(&self.liquid_hours)
    }

    /// The last trading day at [`last_trade_time`](Self::last_trade_time): the date of the
    /// contract's [`last_trade_date_or_contract_month`](Contract::last_trade_date_or_contract_month)
    /// with the time TWS sent beside it, as wall clock with no zone applied. Tag 4 is the field
    /// the time was split from, so the date comes from there, not from
    /// [`Contract::last_trade_date`].
    ///
    /// `None` when TWS sent the date alone, or when the expiry is not a date: a contract month,
    /// or a bond's zoned text (see [`maturity`](Self::maturity)). Whether a US equity option
    /// comes with a time is not fixed; it may appear as the expiry nears. The trading sessions
    /// don't fill the gap: a session's close is not the last trade time.
    ///
    /// **Don't localize it with [`time_zone_id`](Self::time_zone_id) for an option on a US stock
    /// or ETF.** Its time was New York time on every exchange probed, but requested on CBOE or
    /// CBOE2 it is labeled `US/Central` and on PSE `US/Pacific`, one or three hours off. Weekly
    /// index options (SPXW, XSP, RUTW, OEX, VIXW, NDXP), futures options and EUREX options were
    /// seen in `time_zone_id`; the AM-settled SPX time is unexplained
    /// (`docs/wire-facts/contracts.md#last-trade-time-and-the-expiry-session`).
    ///
    /// **`time_zone_id` describes the default gateway setting only.** Under "UTC format" the
    /// wall clock is UTC (ESZ6: `14:30:00`, not `08:30:00`), and under "operator timezone" it is
    /// the operator's zone, while `time_zone_id` stays `US/Central`. Fetch with
    /// [`fetch_with_last_trade`](ContractDetailsBuilder::fetch_with_last_trade) to get the
    /// rendering TWS sent in [`ContractDetailsWithLastTrade::last_trade`].
    ///
    /// # Errors
    ///
    /// [`Error::Parse`] when `last_trade_time` is not `HH:MM:SS`.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::ContractDetails;
    /// use time::macros::datetime;
    ///
    /// // ESZ6 as TWS sends it: tag 4 `20261218 08:30:00 US/Central`.
    /// let mut details = ContractDetails::default();
    /// details.contract.last_trade_date_or_contract_month = Some("20261218".parse()?);
    /// details.last_trade_time = "08:30:00".into();
    /// assert_eq!(details.last_trade_date_time()?, Some(datetime!(2026-12-18 08:30)));
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn last_trade_date_time(&self) -> Result<Option<time::PrimitiveDateTime>, Error> {
        let Some(date) = self.contract.last_trade_date_or_contract_month.as_ref().and_then(Expiry::date) else {
            return Ok(None);
        };
        if self.last_trade_time.is_empty() {
            return Ok(None);
        }
        let time = time::Time::parse(&self.last_trade_time, time::macros::format_description!("[hour]:[minute]:[second]"))
            .map_err(|_| Error::invalid_value(self.last_trade_time.clone(), "expected last trade time HH:MM:SS"))?;
        Ok(Some(time::Date::from(date).with_time(time)))
    }
}

/// A contract-details row with the last-trade timestamp in the rendering TWS sent it in,
/// from [`ContractDetailsBuilder::fetch_with_last_trade`].
///
/// [`ContractDetails`] keeps only the wall clock of that timestamp
/// ([`last_trade_time`](ContractDetails::last_trade_time)), and which zone the clock is in
/// depends on a gateway setting that [`time_zone_id`](ContractDetails::time_zone_id) does not
/// follow. [`last_trade`](Self::last_trade) keeps the rest.
#[derive(Clone, Debug, PartialEq)]
pub struct ContractDetailsWithLastTrade {
    /// The contract details returned by the request.
    pub details: ContractDetails,
    /// The last trade date and time as TWS rendered it, picked by the gateway setting "Send
    /// instrument-specific attributes for dual-mode API client in". For ESZ6, whose
    /// [`time_zone_id`](ContractDetails::time_zone_id) is `US/Central` under every setting:
    ///
    /// | Setting | Tag 4 | `last_trade` |
    /// |---|---|---|
    /// | Instrument timezone (default) | `20261218 08:30:00 US/Central` | [`WireTime::Zoned`] |
    /// | Operator timezone | `20261218 09:30:00 America/New_York` | [`WireTime::Zoned`] |
    /// | UTC format | `20261218-14:30:00` | [`WireTime::Utc`] |
    ///
    /// `None` when TWS sent the date alone, a contract month, or text in neither shape (a bond's
    /// `HH:MM` time).
    ///
    /// TWS converts between the settings from its own label, so the CBOE mislabel described on
    /// [`last_trade_date_time`](ContractDetails::last_trade_date_time) carries through: an AAPL
    /// option on CBOE came back as `16:15:00 US/Central`, `22:15:00` UTC and
    /// `17:15:00 America/New_York`, so none of the three is the instant trading stops. CBOE2 and
    /// PSE, mislabeled the same way under the default setting, were not probed under the
    /// other two.
    /// *Live 2026-12-09, paper Gateway, server 226;
    /// `docs/wire-facts/contracts.md#last-trade-time-and-the-gateway-date-setting`.*
    pub last_trade: Option<WireTime>,
}

/// Parses `trading_hours` / `liquid_hours` entries, skipping empty ones.
fn parse_sessions(entries: &[String]) -> Result<Vec<TradingSession>, Error> {
    entries
        .iter()
        .map(|entry| entry.trim())
        .filter(|entry| !entry.is_empty())
        .map(str::parse)
        .collect()
}

/// Fund distribution policy indicator (`fundDistributionPolicyIndicator`).
///
/// No `Default`: [`ContractDetails::fund_distribution_policy_indicator`] is
/// `None` when TWS sends no value.
#[derive(Clone, Debug, PartialEq)]
pub enum FundDistributionPolicyIndicator {
    /// Accumulation fund. Wire value `N`.
    AccumulationFund,
    /// Income fund. Wire value `Y`.
    IncomeFund,
    /// Value not modeled by this version of the API, carried as received.
    Unknown(String),
}

impl FundDistributionPolicyIndicator {
    /// Return the IBKR wire string; for [`Unknown`](Self::Unknown), the raw value as received.
    pub fn as_str(&self) -> &str {
        match self {
            Self::AccumulationFund => "N",
            Self::IncomeFund => "Y",
            Self::Unknown(raw) => raw,
        }
    }

    fn from_wire(s: &str) -> Option<Self> {
        match s {
            "N" => Some(Self::AccumulationFund),
            "Y" => Some(Self::IncomeFund),
            _ => None,
        }
    }
}

// Open: decoded on every inbound `ContractDetails`. An unrecognized value must
// keep its code rather than fail the response or read as unset.
impl_wire_enum!(FundDistributionPolicyIndicator, fallback Unknown);

/// Fund asset type (`fundAssetType`).
///
/// No `Default`: [`ContractDetails::fund_asset_type`] is `None` when TWS sends
/// no value.
#[derive(Clone, Debug, PartialEq)]
pub enum FundAssetType {
    /// Other asset types. Wire value `000`.
    Others,
    /// Money market fund. Wire value `001`.
    MoneyMarket,
    /// Fixed income fund. Wire value `002`.
    FixedIncome,
    /// Multi-asset fund. Wire value `003`.
    MultiAsset,
    /// Equity fund. Wire value `004`.
    Equity,
    /// Sector fund. Wire value `005`.
    Sector,
    /// Guaranteed fund. Wire value `006`.
    Guaranteed,
    /// Alternative fund. Wire value `007`.
    Alternative,
    /// Value not modeled by this version of the API, carried as received.
    Unknown(String),
}

impl FundAssetType {
    /// Return the IBKR wire string; for [`Unknown`](Self::Unknown), the raw value as received.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Others => "000",
            Self::MoneyMarket => "001",
            Self::FixedIncome => "002",
            Self::MultiAsset => "003",
            Self::Equity => "004",
            Self::Sector => "005",
            Self::Guaranteed => "006",
            Self::Alternative => "007",
            Self::Unknown(raw) => raw,
        }
    }

    fn from_wire(s: &str) -> Option<Self> {
        match s {
            "000" => Some(Self::Others),
            "001" => Some(Self::MoneyMarket),
            "002" => Some(Self::FixedIncome),
            "003" => Some(Self::MultiAsset),
            "004" => Some(Self::Equity),
            "005" => Some(Self::Sector),
            "006" => Some(Self::Guaranteed),
            "007" => Some(Self::Alternative),
            _ => None,
        }
    }
}

// Open: see `FundDistributionPolicyIndicator`.
impl_wire_enum!(FundAssetType, fallback Unknown);

/// Reason why a contract is ineligible for trading.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct IneligibilityReason {
    /// Reason identifier.
    pub id: String,
    /// Human-readable description.
    pub description: String,
}

/// TagValue is a convenience struct to define key-value pairs.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct TagValue {
    /// Name of the tag.
    pub tag: String,
    /// String representation of the value.
    pub value: String,
}

impl ToField for Vec<TagValue> {
    fn to_field(&self) -> String {
        let mut values = Vec::new();
        for tag_value in self {
            values.push(format!("{}={};", tag_value.tag, tag_value.value))
        }
        values.concat()
    }
}

/// Receives option specific market data.
/// TWS’s options model volatility, prices, and deltas, along with the present value of dividends expected on that options underlier.
///
/// A value is `None` when TWS has not computed it yet.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct OptionComputation {
    /// Specifies the type of option computation.
    pub tick_type: TickType,
    /// 0 – return based, 1- price based.
    pub tick_attribute: Option<i32>,
    /// The implied volatility calculated by the TWS option modeler, using the specified tick type value.
    pub implied_volatility: Option<f64>,
    /// The option delta value.
    pub delta: Option<f64>,
    /// The option price, in the currency unit even for a contract whose market data uses a
    /// sub-unit (see [`ContractDetails::price_magnifier`]).
    pub option_price: Option<f64>,
    /// The present value of dividends expected on the option’s underlying.
    pub present_value_dividend: Option<f64>,
    /// The option gamma value.
    pub gamma: Option<f64>,
    /// The option vega value.
    pub vega: Option<f64>,
    /// The option theta value.
    pub theta: Option<f64>,
    /// The price of the underlying, in the currency unit like
    /// [`option_price`](Self::option_price).
    pub underlying_price: Option<f64>,
}

/// Option chain metadata for a specific underlying security.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct OptionChain {
    /// The contract ID of the underlying security.
    pub underlying_contract_id: i32,
    /// The option trading class.
    pub trading_class: String,
    /// The option multiplier.
    pub multiplier: String,
    /// Exchange for which the derivative is hosted.
    pub exchange: String,
    /// The expiries of the options of this underlying on this exchange, as TWS lists them. TWS
    /// sends dates (`YYYYMMDD`, [`Expiry::Date`]) for stock, index and futures option chains; a
    /// `YYYYMM` entry is an [`Expiry::Month`], other text is kept as [`Expiry::Unknown`], and an
    /// empty entry is dropped. `Expiry` has no order: take the dates with [`Expiry::date`] to sort
    /// them or find the nearest.
    pub expirations: Vec<Expiry>,
    /// A list of the possible strikes for options of this underlying on this exchange, in the
    /// unit TWS expects in a request: the market-data sub-unit for a contract whose
    /// [`price_magnifier`](ContractDetails::price_magnifier) is above 1 (`450` for a corn option
    /// struck at $4.50, which contract details report as `4.5`).
    pub strikes: Vec<f64>,
}

// === API ===

/// Contract data and list of derivative security types
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContractDescription {
    /// Fully qualified contract metadata.
    pub contract: Contract,
    /// Security types of the derivatives listed on this contract, such as
    /// [`Option`](SecurityType::Option), [`Warrant`](SecurityType::Warrant) or
    /// [`Future`](SecurityType::Future). A code the crate doesn't model is
    /// [`SecurityType::Unknown`]; an empty entry is dropped.
    pub derivative_security_types: Vec<SecurityType>,
}

#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
/// Minimum price increment structure for a particular market rule ID.
pub struct MarketRule {
    /// Market Rule ID requested.
    pub market_rule_id: i32,
    /// Returns the available price increments based on the market rule.
    pub price_increments: Vec<PriceIncrement>,
}

/// Price ladder entry describing the minimum tick between price bands.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct PriceIncrement {
    /// Lower inclusive edge where the increment applies.
    pub low_edge: f64,
    /// Minimum tick size within this price band.
    pub increment: f64,
}

/// One contributing exchange behind a consolidated BBO feed.
///
/// Returned by `Client::smart_components` for a given BBO exchange token
/// (e.g. `"a6"`). Each entry maps a bit position in the consolidated
/// quote to the underlying exchange and its single-letter abbreviation.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmartComponent {
    /// Bit position in the consolidated quote.
    pub bit_number: i32,
    /// Full exchange name (e.g. `"NASDAQ"`).
    pub exchange: String,
    /// Single-letter exchange abbreviation (e.g. `"P"` for Pacific).
    pub exchange_letter: String,
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
