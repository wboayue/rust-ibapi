//! Type-safe builders for different contract types.

use std::collections::BTreeSet;
use std::marker::PhantomData;

use super::types::*;
use super::{ComboLeg, Contract, SecurityType};
use crate::builder::{Missing, ValidationError};
use crate::contracts::ContractId;
use crate::Error;

/// Stock contract builder with type-safe API
#[derive(Debug, Clone)]
#[must_use = "StockBuilder does nothing until you call .build()"]
pub struct StockBuilder {
    symbol: Symbol,
    exchange: Exchange,
    currency: Currency,
    primary_exchange: Option<Exchange>,
    trading_class: Option<String>,
}

impl StockBuilder {
    /// Start building a stock contract for the provided symbol.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::StockBuilder;
    ///
    /// let aapl = StockBuilder::new("AAPL").build();
    /// assert_eq!(aapl.symbol, "AAPL");
    /// assert_eq!(aapl.exchange, "SMART");
    /// assert_eq!(aapl.currency, "USD");
    /// ```
    pub fn new(symbol: impl Into<Symbol>) -> Self {
        StockBuilder {
            symbol: symbol.into(),
            exchange: "SMART".into(),
            currency: "USD".into(),
            primary_exchange: None,
            trading_class: None,
        }
    }

    /// Route the order to the specified exchange instead of the default.
    ///
    /// The currency stays USD. For a listing in another currency, also call
    /// [`in_currency`](Self::in_currency): TWS finds no `700` on SEHK in USD (error 200).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::Contract;
    ///
    /// let tencent = Contract::stock("700").on_exchange("SEHK").in_currency("HKD").build();
    /// assert_eq!(tencent.exchange, "SEHK");
    /// ```
    pub fn on_exchange(mut self, exchange: impl Into<Exchange>) -> Self {
        self.exchange = exchange.into();
        self
    }

    /// Quote the contract in a different currency.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::Contract;
    ///
    /// let tencent = Contract::stock("700").on_exchange("SEHK").in_currency("HKD").build();
    /// assert_eq!(tencent.currency, "HKD");
    /// ```
    pub fn in_currency(mut self, currency: impl Into<Currency>) -> Self {
        self.currency = currency.into();
        self
    }

    /// Prefer a specific primary exchange when resolving the contract.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::Contract;
    ///
    /// let msft = Contract::stock("MSFT").primary("NASDAQ").build();
    /// assert_eq!(msft.exchange, "SMART");
    /// assert_eq!(msft.primary_exchange, "NASDAQ");
    /// ```
    pub fn primary(mut self, exchange: impl Into<Exchange>) -> Self {
        self.primary_exchange = Some(exchange.into());
        self
    }

    /// Hint the trading class for venues that require it.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::Contract;
    ///
    /// let aapl = Contract::stock("AAPL").trading_class("NMS").build();
    /// assert_eq!(aapl.trading_class, "NMS");
    /// ```
    pub fn trading_class(mut self, class: impl Into<String>) -> Self {
        self.trading_class = Some(class.into());
        self
    }

    /// Build the contract - cannot fail for stocks
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, SecurityType};
    ///
    /// let aapl = Contract::stock("AAPL").build();
    /// assert_eq!(aapl.security_type, Some(SecurityType::Stock));
    /// ```
    pub fn build(self) -> Contract {
        Contract {
            symbol: self.symbol,
            security_type: Some(SecurityType::Stock),
            exchange: self.exchange,
            currency: self.currency,
            primary_exchange: self.primary_exchange.unwrap_or_else(|| Exchange::from("")),
            trading_class: self.trading_class.unwrap_or_default(),
            ..Default::default()
        }
    }
}

/// Option contract builder with type states for required fields.
///
/// The type parameters track the strike (`K`) and expiry (`E`). Each starts as [`Missing`],
/// and [`build`](OptionBuilder::build) exists only once both are set.
#[derive(Debug, Clone)]
#[must_use = "OptionBuilder does nothing until you call .build()"]
pub struct OptionBuilder<K = Missing, E = Missing> {
    symbol: Symbol,
    right: OptionRight,
    strike: K,
    expiry: E,
    exchange: Exchange,
    currency: Currency,
    multiplier: f64,
    primary_exchange: Option<Exchange>,
    trading_class: Option<String>,
}

impl OptionBuilder {
    /// Begin constructing a call option contract for the provided symbol.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, OptionRight};
    ///
    /// let call = Contract::call("AAPL").strike(150.0).expires_on(2026, 12, 18).build()?;
    /// assert_eq!(call.right, Some(OptionRight::Call));
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn call(symbol: impl Into<Symbol>) -> Self {
        OptionBuilder {
            symbol: symbol.into(),
            right: OptionRight::Call,
            strike: Missing,
            expiry: Missing,
            exchange: "SMART".into(),
            currency: "USD".into(),
            multiplier: 100.0,
            primary_exchange: None,
            trading_class: None,
        }
    }

    /// Begin constructing a put option contract for the provided symbol.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, OptionRight};
    ///
    /// let put = Contract::put("AAPL").strike(150.0).expires_on(2026, 12, 18).build()?;
    /// assert_eq!(put.right, Some(OptionRight::Put));
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn put(symbol: impl Into<Symbol>) -> Self {
        OptionBuilder {
            symbol: symbol.into(),
            right: OptionRight::Put,
            strike: Missing,
            expiry: Missing,
            exchange: "SMART".into(),
            currency: "USD".into(),
            multiplier: 100.0,
            primary_exchange: None,
            trading_class: None,
        }
    }
}

// Can only set strike once
impl<E> OptionBuilder<Missing, E> {
    /// Specify the option strike price. [`build()`](OptionBuilder::build) checks it.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::Contract;
    ///
    /// let call = Contract::call("AAPL").strike(150.0).expires_on(2026, 12, 18).build()?;
    /// assert_eq!(call.strike, Some(150.0));
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn strike(self, price: f64) -> OptionBuilder<f64, E> {
        OptionBuilder {
            symbol: self.symbol,
            right: self.right,
            strike: price,
            expiry: self.expiry,
            exchange: self.exchange,
            currency: self.currency,
            multiplier: self.multiplier,
            primary_exchange: self.primary_exchange,
            trading_class: self.trading_class,
        }
    }
}

// Can only set expiry once
impl<K> OptionBuilder<K, Missing> {
    /// Provide an explicit expiration date.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, ExpirationDate};
    ///
    /// let call = Contract::call("AAPL")
    ///     .strike(150.0)
    ///     .expires(ExpirationDate::new(2026, 12, 18)?)
    ///     .build()?;
    /// assert_eq!(call.last_trade_date_or_contract_month.unwrap().to_string(), "20261218");
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn expires(self, date: ExpirationDate) -> OptionBuilder<K, ExpirationDate> {
        OptionBuilder {
            symbol: self.symbol,
            right: self.right,
            strike: self.strike,
            expiry: date,
            exchange: self.exchange,
            currency: self.currency,
            multiplier: self.multiplier,
            primary_exchange: self.primary_exchange,
            trading_class: self.trading_class,
        }
    }

    /// Convenience helper to set a specific calendar date.
    /// [`build()`](OptionBuilder::build) checks it.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::Contract;
    ///
    /// let call = Contract::call("AAPL").strike(150.0).expires_on(2026, 12, 18).build()?;
    /// assert_eq!(call.last_trade_date_or_contract_month.unwrap().to_string(), "20261218");
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn expires_on(self, year: u16, month: u8, day: u8) -> OptionBuilder<K, ExpirationDate> {
        self.expires(ExpirationDate::unchecked(year, month, day))
    }

    /// Set the expiry to the next Friday weekly contract.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::Contract;
    ///
    /// // The date depends on today's date.
    /// let weekly = Contract::call("SPY").strike(600.0).expires_weekly().build()?;
    /// println!("expires {}", weekly.last_trade_date_or_contract_month.unwrap());
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn expires_weekly(self) -> OptionBuilder<K, ExpirationDate> {
        self.expires(ExpirationDate::next_friday())
    }

    /// Set the expiry to the standard monthly contract.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::Contract;
    ///
    /// // The date depends on today's date.
    /// let monthly = Contract::call("SPY").strike(600.0).expires_monthly().build()?;
    /// println!("expires {}", monthly.last_trade_date_or_contract_month.unwrap());
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn expires_monthly(self) -> OptionBuilder<K, ExpirationDate> {
        self.expires(ExpirationDate::third_friday_of_month())
    }
}

// Optional setters available at any stage
impl<K, E> OptionBuilder<K, E> {
    /// Route the option to a specific exchange.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::Contract;
    ///
    /// let call = Contract::call("AAPL").strike(150.0).expires_on(2026, 12, 18).on_exchange("CBOE").build()?;
    /// assert_eq!(call.exchange, "CBOE");
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn on_exchange(mut self, exchange: impl Into<Exchange>) -> Self {
        self.exchange = exchange.into();
        self
    }

    /// Quote the option in a different currency.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::Contract;
    ///
    /// let call = Contract::call("SAP").strike(200.0).expires_on(2026, 12, 18).on_exchange("EUREX").in_currency("EUR").build()?;
    /// assert_eq!(call.currency, "EUR");
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn in_currency(mut self, currency: impl Into<Currency>) -> Self {
        self.currency = currency.into();
        self
    }

    /// Override the contract multiplier (defaults to 100). Takes an integer or a decimal.
    /// [`build`](OptionBuilder::build) rejects one that isn't positive and finite.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, ExpirationDate};
    ///
    /// let option = Contract::call("MBT")
    ///     .strike(100_000.0)
    ///     .expires(ExpirationDate::new(2026, 12, 24)?)
    ///     .multiplier(0.1)
    ///     .build()?;
    /// assert_eq!(option.multiplier, Some(0.1));
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn multiplier(mut self, multiplier: impl Into<f64>) -> Self {
        self.multiplier = multiplier.into();
        self
    }

    /// Prefer a specific primary exchange when resolving the option.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::Contract;
    ///
    /// let call = Contract::call("AAPL").strike(150.0).expires_on(2026, 12, 18).primary("CBOE").build()?;
    /// assert_eq!(call.primary_exchange, "CBOE");
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn primary(mut self, exchange: impl Into<Exchange>) -> Self {
        self.primary_exchange = Some(exchange.into());
        self
    }

    /// Hint the trading class used by this contract.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::Contract;
    ///
    /// let weekly = Contract::call("SPX").strike(6000.0).expires_on(2026, 12, 18).trading_class("SPXW").build()?;
    /// assert_eq!(weekly.trading_class, "SPXW");
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn trading_class(mut self, class: impl Into<String>) -> Self {
        self.trading_class = Some(class.into());
        self
    }
}

// Build only available when all required fields are set
impl OptionBuilder<f64, ExpirationDate> {
    /// Finalize the option contract once strike and expiry are set.
    ///
    /// # Errors
    ///
    /// [`ValidationError::InvalidPrice`] unless the strike is positive and finite,
    /// [`ValidationError::InvalidDate`] unless the [`expires_on`](OptionBuilder::expires_on)
    /// date is a real calendar date, or [`ValidationError::InvalidField`] unless the
    /// [`multiplier`](OptionBuilder::multiplier) is positive and finite.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::builder::ValidationError;
    /// use ibapi::contracts::{Contract, SecurityType};
    ///
    /// let call = Contract::call("AAPL").strike(150.0).expires_on(2026, 12, 18).build()?;
    /// assert_eq!(call.security_type, Some(SecurityType::Option));
    /// assert_eq!(call.multiplier, Some(100.0));
    ///
    /// let err = Contract::call("AAPL").strike(-1.0).expires_on(2026, 12, 18).build().unwrap_err();
    /// assert!(matches!(err, ValidationError::InvalidPrice(_)));
    /// # Ok::<(), ValidationError>(())
    /// ```
    pub fn build(self) -> Result<Contract, ValidationError> {
        let strike = Strike::new(self.strike)?;
        let expiry = self.expiry.validated()?;
        if !self.multiplier.is_finite() || self.multiplier <= 0.0 {
            return Err(ValidationError::InvalidField {
                field: "Contract::multiplier",
                value: self.multiplier.to_string(),
                reason: "must be positive and finite".to_owned(),
            });
        }
        Ok(Contract {
            symbol: self.symbol,
            security_type: Some(SecurityType::Option),
            strike: Some(strike.value()),
            right: Some(self.right),
            last_trade_date_or_contract_month: Some(expiry.into()),
            exchange: self.exchange,
            currency: self.currency,
            multiplier: Some(self.multiplier),
            primary_exchange: self.primary_exchange.unwrap_or_else(|| Exchange::from("")),
            trading_class: self.trading_class.unwrap_or_default(),
            ..Default::default()
        })
    }
}

/// Builder for a query that lists the option contracts of one underlying.
///
/// Made by [`Contract::options_on`]. Pass it to
/// [`Client::option_contracts`](crate::Client::option_contracts), which returns the
/// contracts on the underlying alone, or [`build`](Self::build) the query contract for
/// `contract_details`. The query names no strike, so TWS answers with every listed contract that
/// matches the fields set here, in one reply.
///
/// The filters take one value each; setting one again replaces it. Unlike
/// [`OptionBuilder::expires`], which sets a contract's expiry, `expiring` and `expiring_in` narrow
/// a query.
#[derive(Debug, Clone)]
#[must_use = "OptionsQueryBuilder does nothing until passed to Client::option_contracts or built"]
pub struct OptionsQueryBuilder {
    underlying_contract_id: i32,
    symbol: Symbol,
    security_type: SecurityType,
    exchange: Exchange,
    currency: Currency,
    expiry: Option<Expiry>,
    right: Option<OptionRight>,
    trading_class: String,
}

impl OptionsQueryBuilder {
    /// `OPT` on `SMART` for a stock (ETFs included) or an index; `FOP` on the future's exchange for
    /// a future or continuous future. Anything else has no mapping TWS was seen to answer.
    pub(crate) fn new(underlying: &Contract) -> Result<Self, Error> {
        let (security_type, exchange) = match &underlying.security_type {
            Some(SecurityType::Stock | SecurityType::Index) => (SecurityType::Option, Exchange::from("SMART")),
            Some(SecurityType::Future | SecurityType::ContinuousFuture) if underlying.exchange.is_empty() => {
                return Err(Error::InvalidArgument(
                    "options_on: a futures underlying needs its exchange, where its options are listed".into(),
                ));
            }
            Some(SecurityType::Future | SecurityType::ContinuousFuture) => (SecurityType::FuturesOption, underlying.exchange.clone()),
            other => {
                return Err(Error::InvalidArgument(format!(
                    "options_on takes a stock, ETF, index, future or continuous future, got security type {other:?}"
                )));
            }
        };
        Ok(OptionsQueryBuilder {
            underlying_contract_id: underlying.contract_id,
            symbol: underlying.symbol.clone(),
            security_type,
            exchange,
            currency: underlying.currency.clone(),
            expiry: None,
            right: None,
            trading_class: String::new(),
        })
    }

    /// Only the options expiring on `date`.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, ContractMonth, ExpirationDate};
    ///
    /// let spx = Contract::index("SPX").on_exchange("CBOE").build();
    /// let query = Contract::options_on(&spx)?.expiring(ExpirationDate::new(2026, 12, 18)?).build();
    /// assert_eq!(query.last_trade_date_or_contract_month.map(|e| e.to_string()).as_deref(), Some("20261218"));
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn expiring(mut self, date: ExpirationDate) -> Self {
        self.expiry = Some(date.into());
        self
    }

    /// Only the options of one contract month. For stock and index options that is the month
    /// they expire in. For futures options it is the option's own contract month, which can
    /// differ: CBOT's January 2027 corn options (trading class `OZC`) expire on 2026-12-24 and
    /// match `202701`, not `202612`.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, ContractMonth, ExpirationDate};
    ///
    /// let spx = Contract::index("SPX").on_exchange("CBOE").build();
    /// let query = Contract::options_on(&spx)?.expiring_in(ContractMonth::new(2026, 12)?).build();
    /// assert_eq!(query.last_trade_date_or_contract_month.map(|e| e.to_string()).as_deref(), Some("202612"));
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn expiring_in(mut self, month: ContractMonth) -> Self {
        self.expiry = Some(month.into());
        self
    }

    /// Only calls.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, ContractMonth, ExpirationDate};
    ///
    /// let spx = Contract::index("SPX").on_exchange("CBOE").build();
    /// let query = Contract::options_on(&spx)?.calls().build();
    /// assert_eq!(query.right, Some(ibapi::contracts::OptionRight::Call));
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn calls(mut self) -> Self {
        self.right = Some(OptionRight::Call);
        self
    }

    /// Only puts.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, ContractMonth, ExpirationDate};
    ///
    /// let spx = Contract::index("SPX").on_exchange("CBOE").build();
    /// let query = Contract::options_on(&spx)?.puts().build();
    /// assert_eq!(query.right, Some(ibapi::contracts::OptionRight::Put));
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn puts(mut self) -> Self {
        self.right = Some(OptionRight::Put);
        self
    }

    /// Only one trading class, such as `SPXW` for SPX's PM-settled options.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, ContractMonth, ExpirationDate};
    ///
    /// let spx = Contract::index("SPX").on_exchange("CBOE").build();
    /// let query = Contract::options_on(&spx)?.trading_class("SPXW").build();
    /// assert_eq!(query.trading_class, "SPXW");
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn trading_class(mut self, class: impl Into<String>) -> Self {
        self.trading_class = class.into();
        self
    }

    /// Ask one exchange instead of the default: `SMART` for stock and index options, the
    /// future's exchange for futures options. `SMART` was probed for US options only; for an
    /// underlying listed outside the US, name its option exchange (VOD's options were listed on
    /// `ICEEU`). An empty exchange returns each contract once per exchange that lists it.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, ContractMonth, ExpirationDate};
    ///
    /// let spx = Contract::index("SPX").on_exchange("CBOE").build();
    /// let query = Contract::options_on(&spx)?.on_exchange("CBOE").build();
    /// assert_eq!(query.exchange.as_str(), "CBOE");
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn on_exchange(mut self, exchange: impl Into<Exchange>) -> Self {
        self.exchange = exchange.into();
        self
    }

    /// The query contract and, for futures options, the underlying's contract id, which
    /// `Client::option_contracts` keeps rows by: an `FOP` reply spans several futures. An `OPT`
    /// reply carries only the underlying's options (every row its id, live: 2026-12-03), so it
    /// is not filtered and needs no id.
    pub(crate) fn into_request(self) -> Result<(Contract, Option<i32>), Error> {
        if self.security_type != SecurityType::FuturesOption {
            return Ok((self.build(), None));
        }
        if self.underlying_contract_id <= 0 {
            return Err(Error::InvalidArgument(format!(
                "option_contracts needs the future's contract id, as contract_details returns it; got {}",
                self.underlying_contract_id
            )));
        }
        let underlying_contract_id = self.underlying_contract_id;
        Ok((self.build(), Some(underlying_contract_id)))
    }

    /// The query contract, for `contract_details`. It names the underlying by symbol, not by its
    /// contract id, so its reply is not narrowed to the underlying:
    /// for futures options keep the rows whose
    /// [`underlying_contract_id`](crate::contracts::ContractDetails::underlying_contract_id) is
    /// the future's, or use [`Client::option_contracts`](crate::Client::option_contracts), which
    /// does.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, ContractMonth, SecurityType};
    ///
    /// let es = Contract::futures("ES").on_exchange("CME").expires_in(ContractMonth::new(2026, 12)?).build();
    /// let query = Contract::options_on(&es)?.expiring_in(ContractMonth::new(2026, 12)?).puts().build();
    /// assert_eq!(query.security_type, Some(SecurityType::FuturesOption));
    /// assert_eq!(query.exchange.as_str(), "CME");
    /// assert_eq!(query.strike, None);
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn build(self) -> Contract {
        Contract {
            symbol: self.symbol,
            security_type: Some(self.security_type),
            last_trade_date_or_contract_month: self.expiry,
            right: self.right,
            exchange: self.exchange,
            currency: self.currency,
            trading_class: self.trading_class,
            ..Default::default()
        }
    }
}

/// Futures contract builder with type states.
///
/// The type parameter tracks the contract month (`M`). It starts as [`Missing`];
/// [`expires_in`](FuturesBuilder::expires_in) or [`any_month`](FuturesBuilder::any_month) sets
/// it, and only then can you `build`.
#[derive(Debug, Clone)]
#[must_use = "FuturesBuilder does nothing until you call .build()"]
pub struct FuturesBuilder<M = Missing> {
    symbol: Symbol,
    contract_month: M,
    exchange: Exchange,
    currency: Currency,
    multiplier: Option<f64>,
}

impl FuturesBuilder {
    /// Start building a futures contract for the given symbol.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{ContractMonth, FuturesBuilder};
    ///
    /// let es = FuturesBuilder::new("ES").expires_in(ContractMonth::new(2026, 12)?).build();
    /// assert_eq!(es.exchange, "CME");
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn new(symbol: impl Into<Symbol>) -> Self {
        FuturesBuilder {
            symbol: symbol.into(),
            contract_month: Missing,
            exchange: "CME".into(),
            currency: "USD".into(),
            multiplier: None,
        }
    }
}

impl FuturesBuilder<Missing> {
    /// Specify the contract month to target for the future.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, ContractMonth};
    ///
    /// let es = Contract::futures("ES").expires_in(ContractMonth::new(2026, 12)?).build();
    /// assert_eq!(es.last_trade_date_or_contract_month.unwrap().to_string(), "202612");
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn expires_in(self, month: ContractMonth) -> FuturesBuilder<ContractMonth> {
        FuturesBuilder {
            symbol: self.symbol,
            contract_month: month,
            exchange: self.exchange,
            currency: self.currency,
            multiplier: self.multiplier,
        }
    }

    /// Shortcut for [`ContractMonth::next_quarter`]: the next March, June, September or December,
    /// picked from today's date alone.
    ///
    /// Suits quarterly products that expire on the third Friday, such as ES and NQ. It doesn't
    /// ask TWS whether that month is listed. To get the contract IB itself treats as the front
    /// month, see [`Client::front_month`](crate::Client::front_month).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::Contract;
    ///
    /// // The month depends on today's date.
    /// let es = Contract::futures("ES").next_quarter().build();
    /// println!("contract month {}", es.last_trade_date_or_contract_month.unwrap());
    /// ```
    pub fn next_quarter(self) -> FuturesBuilder<ContractMonth> {
        self.expires_in(ContractMonth::next_quarter())
    }

    /// Leave the contract month unspecified for an open `contract_details` query.
    ///
    /// Use this when the month is what you are discovering: pass the resulting contract to
    /// `contract_details(..)` to enumerate every listing, then pick the month by your own roll
    /// rule. The earliest listing isn't always the one IB rolls to: on 2026-12-02 the earliest GC
    /// and ZN listings were December, while IB's continuous future had moved on to February (GC)
    /// and March (ZN). For IB's choice, see
    /// [`Client::front_month`](crate::Client::front_month).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::Contract;
    ///
    /// let query = Contract::futures("ES")
    ///     .on_exchange("CME")
    ///     .in_currency("USD")
    ///     .any_month()
    ///     .build();
    /// ```
    pub fn any_month(self) -> FuturesBuilder<AnyMonth> {
        FuturesBuilder {
            symbol: self.symbol,
            contract_month: AnyMonth,
            exchange: self.exchange,
            currency: self.currency,
            multiplier: self.multiplier,
        }
    }
}

impl<M> FuturesBuilder<M> {
    /// Route the futures contract to a specific exchange.
    ///
    /// The currency stays USD. For a future quoted in another currency, also call
    /// [`in_currency`](Self::in_currency): TWS finds no HSI future on HKFE in USD (error 200).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, ContractMonth};
    ///
    /// let hsi = Contract::futures("HSI")
    ///     .on_exchange("HKFE")
    ///     .in_currency("HKD")
    ///     .expires_in(ContractMonth::new(2026, 12)?)
    ///     .build();
    /// assert_eq!(hsi.exchange, "HKFE");
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn on_exchange(mut self, exchange: impl Into<Exchange>) -> Self {
        self.exchange = exchange.into();
        self
    }

    /// Quote the future in a different currency.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, ContractMonth};
    ///
    /// let hsi = Contract::futures("HSI")
    ///     .on_exchange("HKFE")
    ///     .in_currency("HKD")
    ///     .expires_in(ContractMonth::new(2026, 12)?)
    ///     .build();
    /// assert_eq!(hsi.currency, "HKD");
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn in_currency(mut self, currency: impl Into<Currency>) -> Self {
        self.currency = currency.into();
        self
    }

    /// Set a custom multiplier value for the contract. Takes an integer or a decimal: CME's
    /// micro crypto futures (MBT, MET) list `0.1`. It must be positive and finite: this
    /// builder doesn't check, and sends `NaN`, `inf` or a negative as written.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, ContractMonth};
    ///
    /// let future = Contract::futures("MBT").multiplier(0.1).expires_in(ContractMonth::new(2026, 12)?).build();
    /// assert_eq!(future.multiplier, Some(0.1));
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn multiplier(mut self, value: impl Into<f64>) -> Self {
        self.multiplier = Some(value.into());
        self
    }
}

impl FuturesBuilder<ContractMonth> {
    /// Finalize the futures contract once the contract month is chosen.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, ContractMonth, SecurityType};
    ///
    /// let es = Contract::futures("ES").expires_in(ContractMonth::new(2026, 12)?).build();
    /// assert_eq!(es.security_type, Some(SecurityType::Future));
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn build(self) -> Contract {
        Contract {
            symbol: self.symbol,
            security_type: Some(SecurityType::Future),
            last_trade_date_or_contract_month: Some(self.contract_month.into()),
            exchange: self.exchange,
            currency: self.currency,
            multiplier: self.multiplier,
            ..Default::default()
        }
    }
}

impl FuturesBuilder<AnyMonth> {
    /// Finalize a month-less futures contract for an open `contract_details` query.
    ///
    /// The contract month is left empty so the contract enumerates every listing rather than
    /// targeting one expiration.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::Contract;
    ///
    /// let query = Contract::futures("ES").in_currency("USD").any_month().build();
    /// ```
    pub fn build(self) -> Contract {
        Contract {
            symbol: self.symbol,
            security_type: Some(SecurityType::Future),
            // last_trade_date_or_contract_month left empty (open query)
            exchange: self.exchange,
            currency: self.currency,
            multiplier: self.multiplier,
            ..Default::default()
        }
    }
}

/// Continuous futures contract builder.
#[derive(Debug, Clone)]
#[must_use = "ContinuousFuturesBuilder does nothing until you call .build()"]
pub struct ContinuousFuturesBuilder {
    symbol: Symbol,
    exchange: Exchange,
    currency: Currency,
    multiplier: Option<f64>,
}

impl ContinuousFuturesBuilder {
    /// Create a continuous future contract for the given symbol.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{ContinuousFuturesBuilder, SecurityType};
    ///
    /// let es = ContinuousFuturesBuilder::new("ES").build();
    /// assert_eq!(es.security_type, Some(SecurityType::ContinuousFuture));
    /// assert_eq!(es.exchange, "CME");
    /// ```
    pub fn new(symbol: impl Into<Symbol>) -> Self {
        ContinuousFuturesBuilder {
            symbol: symbol.into(),
            exchange: "CME".into(),
            currency: "USD".into(),
            multiplier: None,
        }
    }

    /// Route the continuous future to a specific exchange.
    ///
    /// The currency stays USD. For a future quoted in another currency, also call
    /// [`in_currency`](Self::in_currency).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::Contract;
    ///
    /// let fesx = Contract::continuous_futures("ESTX50").on_exchange("EUREX").in_currency("EUR").build();
    /// assert_eq!(fesx.exchange, "EUREX");
    /// ```
    pub fn on_exchange(mut self, exchange: impl Into<Exchange>) -> Self {
        self.exchange = exchange.into();
        self
    }

    /// Quote the continuous future in a different currency.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::Contract;
    ///
    /// let fesx = Contract::continuous_futures("ESTX50").on_exchange("EUREX").in_currency("EUR").build();
    /// assert_eq!(fesx.currency, "EUR");
    /// ```
    pub fn in_currency(mut self, currency: impl Into<Currency>) -> Self {
        self.currency = currency.into();
        self
    }

    /// Set a custom multiplier value for the continuous future. Takes an integer or a
    /// decimal (`0.1`). It must be positive and finite: this builder doesn't check, and sends
    /// `NaN`, `inf` or a negative as written.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::Contract;
    ///
    /// let future = Contract::continuous_futures("MBT").multiplier(0.1).build();
    /// assert_eq!(future.multiplier, Some(0.1));
    /// ```
    pub fn multiplier(mut self, value: impl Into<f64>) -> Self {
        self.multiplier = Some(value.into());
        self
    }

    /// Finalize the continuous future contract definition.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, SecurityType};
    ///
    /// let es = Contract::continuous_futures("ES").build();
    /// assert_eq!(es.security_type, Some(SecurityType::ContinuousFuture));
    /// assert!(es.last_trade_date_or_contract_month.is_none());
    /// ```
    pub fn build(self) -> Contract {
        Contract {
            symbol: self.symbol,
            security_type: Some(SecurityType::ContinuousFuture),
            exchange: self.exchange,
            currency: self.currency,
            multiplier: self.multiplier,
            ..Default::default()
        }
    }
}

/// Forex pair builder
#[derive(Debug, Clone)]
#[must_use = "ForexBuilder does nothing until you call .build()"]
pub struct ForexBuilder {
    base: Currency,
    quote: Currency,
    exchange: Exchange,
}

impl ForexBuilder {
    /// Create a forex contract using the given base and quote currencies.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::ForexBuilder;
    ///
    /// let eur_usd = ForexBuilder::new("EUR", "USD").build();
    /// assert_eq!(eur_usd.symbol, "EUR");
    /// assert_eq!(eur_usd.currency, "USD");
    /// assert_eq!(eur_usd.exchange, "IDEALPRO");
    /// ```
    pub fn new(base: impl Into<Currency>, quote: impl Into<Currency>) -> Self {
        ForexBuilder {
            base: base.into(),
            quote: quote.into(),
            exchange: "IDEALPRO".into(),
        }
    }

    /// Route the trade to a different forex venue.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::Contract;
    ///
    /// let eur_usd = Contract::forex("EUR", "USD").on_exchange("FXCONV").build();
    /// assert_eq!(eur_usd.exchange, "FXCONV");
    /// ```
    pub fn on_exchange(mut self, exchange: impl Into<Exchange>) -> Self {
        self.exchange = exchange.into();
        self
    }

    /// Complete the forex contract definition.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, SecurityType};
    ///
    /// let eur_usd = Contract::forex("EUR", "USD").build();
    /// assert_eq!(eur_usd.security_type, Some(SecurityType::ForexPair));
    /// ```
    pub fn build(self) -> Contract {
        Contract {
            symbol: Symbol::new(self.base.0),
            security_type: Some(SecurityType::ForexPair),
            exchange: self.exchange,
            currency: self.quote,
            ..Default::default()
        }
    }
}

/// Crypto currency builder
#[derive(Debug, Clone)]
#[must_use = "CryptoBuilder does nothing until you call .build()"]
pub struct CryptoBuilder {
    symbol: Symbol,
    exchange: Exchange,
    currency: Currency,
}

impl CryptoBuilder {
    /// Create a crypto contract for the specified symbol (e.g. `BTC`).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::CryptoBuilder;
    ///
    /// let btc = CryptoBuilder::new("BTC").build();
    /// assert_eq!(btc.exchange, "PAXOS");
    /// assert_eq!(btc.currency, "USD");
    /// ```
    pub fn new(symbol: impl Into<Symbol>) -> Self {
        CryptoBuilder {
            symbol: symbol.into(),
            exchange: "PAXOS".into(),
            currency: "USD".into(),
        }
    }

    /// Route the trade to a specific crypto venue.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::Contract;
    ///
    /// let btc = Contract::crypto("BTC").on_exchange("ZEROHASH").build();
    /// assert_eq!(btc.exchange, "ZEROHASH");
    /// ```
    pub fn on_exchange(mut self, exchange: impl Into<Exchange>) -> Self {
        self.exchange = exchange.into();
        self
    }

    /// Quote the pair in an alternate fiat or stablecoin.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::Contract;
    ///
    /// let btc = Contract::crypto("BTC").in_currency("USDC").build();
    /// assert_eq!(btc.currency, "USDC");
    /// ```
    pub fn in_currency(mut self, currency: impl Into<Currency>) -> Self {
        self.currency = currency.into();
        self
    }

    /// Finish building the crypto contract.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, SecurityType};
    ///
    /// let btc = Contract::crypto("BTC").build();
    /// assert_eq!(btc.security_type, Some(SecurityType::Crypto));
    /// ```
    pub fn build(self) -> Contract {
        Contract {
            symbol: self.symbol,
            security_type: Some(SecurityType::Crypto),
            exchange: self.exchange,
            currency: self.currency,
            ..Default::default()
        }
    }
}

/// Index contract builder.
///
/// The type parameter holds the exchange: it starts as [`Missing`], and
/// [`on_exchange`](Self::on_exchange) makes it [`Exchange`].
/// [`build`](IndexBuilder::build) exists only then, so an index without an exchange
/// does not compile:
///
/// ```compile_fail,E0599
/// use ibapi::contracts::Contract;
///
/// let spx = Contract::index("SPX").build(); // no `build` before `on_exchange`
/// ```
#[derive(Debug, Clone)]
#[must_use = "IndexBuilder does nothing until you call .build()"]
pub struct IndexBuilder<E = Missing> {
    symbol: Symbol,
    exchange: E,
    currency: Option<Currency>,
}

impl IndexBuilder {
    /// Start building an index contract for the given symbol. See [`Contract::index`].
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::IndexBuilder;
    ///
    /// let ndx = IndexBuilder::new("NDX").on_exchange("NASDAQ").build();
    /// ```
    pub fn new(symbol: impl Into<Symbol>) -> Self {
        IndexBuilder {
            symbol: symbol.into(),
            exchange: Missing,
            currency: None,
        }
    }
}

impl<E> IndexBuilder<E> {
    /// Set the index's host exchange, which TWS needs to resolve it.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::Contract;
    ///
    /// let spx = Contract::index("SPX").on_exchange("CBOE").build();
    /// assert_eq!(spx.exchange, "CBOE");
    /// ```
    pub fn on_exchange(self, exchange: impl Into<Exchange>) -> IndexBuilder<Exchange> {
        IndexBuilder {
            symbol: self.symbol,
            exchange: exchange.into(),
            currency: self.currency,
        }
    }

    /// Set the currency. Unset by default, which sends none. See [`Contract::index`].
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::Contract;
    ///
    /// let dax = Contract::index("DAX").on_exchange("EUREX").in_currency("EUR").build();
    /// assert_eq!(dax.currency, "EUR");
    ///
    /// let spx = Contract::index("SPX").on_exchange("CBOE").build();
    /// assert_eq!(spx.currency, "");
    /// ```
    pub fn in_currency(mut self, currency: impl Into<Currency>) -> Self {
        self.currency = Some(currency.into());
        self
    }
}

impl IndexBuilder<Exchange> {
    /// Finish building the index contract.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, SecurityType};
    ///
    /// let spx = Contract::index("SPX").on_exchange("CBOE").build();
    /// assert_eq!(spx.security_type, Some(SecurityType::Index));
    /// ```
    pub fn build(self) -> Contract {
        Contract {
            symbol: self.symbol,
            security_type: Some(SecurityType::Index),
            exchange: self.exchange,
            // Not `unwrap_or_default()`: `Currency::default()` is USD, and an index sends none.
            currency: self.currency.unwrap_or_else(|| Currency::from("")),
            ..Default::default()
        }
    }
}

/// Spread/Combo builder.
///
/// The type parameter records whether a leg has been added: it starts as
/// [`Missing`], and [`add_leg`](Self::add_leg) (after [`done`](LegBuilder::done))
/// or a preset such as [`vertical`](Self::vertical) makes it [`HasLegs`].
/// [`build`](SpreadBuilder::build) exists only then, so a spread without legs
/// does not compile:
///
/// ```compile_fail,E0599
/// use ibapi::contracts::Contract;
///
/// let spread = Contract::spread("AAPL").build(); // no `build` before a leg
/// ```
#[derive(Debug, Clone)]
#[must_use = "SpreadBuilder does nothing until you call .build()"]
pub struct SpreadBuilder<L = Missing> {
    legs: Vec<Leg>,
    // `None`: derived from the legs' symbols in `build`.
    symbol: Option<Symbol>,
    // `None`: the first leg's currency in `build`, else USD.
    currency: Option<Currency>,
    exchange: Exchange,
    has_legs: PhantomData<L>,
}

/// Typestate marker: a [`SpreadBuilder`] with at least one leg, ready to
/// [`build`](SpreadBuilder::build).
#[derive(Debug, Clone, Copy)]
pub enum HasLegs {}

/// Internal representation of a spread leg used by [SpreadBuilder].
#[derive(Debug, Clone)]
pub(crate) struct Leg {
    contract_id: i32,
    action: LegAction,
    ratio: i32,
    exchange: Option<Exchange>,
    // From the leg contract when added with `leg`; `None` from `add_leg`.
    symbol: Option<Symbol>,
    currency: Option<Currency>,
}

impl SpreadBuilder {
    /// Create a spread builder for the combo `symbol`, ready to accept legs. See
    /// [`Contract::spread`].
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::SpreadBuilder;
    ///
    /// let spread = SpreadBuilder::new("AAPL").vertical(100, 105).build()?;
    /// assert_eq!(spread.exchange, "SMART");
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn new(symbol: impl Into<Symbol>) -> Self {
        SpreadBuilder {
            legs: Vec::new(),
            symbol: Some(symbol.into()),
            currency: None,
            exchange: "SMART".into(),
            has_legs: PhantomData,
        }
    }

    /// A spread builder whose symbol `build` derives from the legs added with
    /// [`leg`](SpreadBuilder::leg). See [`Contract::spread_from_legs`].
    pub(crate) fn from_legs() -> Self {
        SpreadBuilder {
            symbol: None,
            ..Self::new("")
        }
    }
}

impl<L> SpreadBuilder<L> {
    /// The same builder in another leg state.
    fn into_state<M>(self) -> SpreadBuilder<M> {
        SpreadBuilder {
            legs: self.legs,
            symbol: self.symbol,
            currency: self.currency,
            exchange: self.exchange,
            has_legs: PhantomData,
        }
    }

    /// Begin configuring a new leg for the spread.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, LegAction};
    ///
    /// let (long_call, short_call) = (100, 105);
    /// let spread = Contract::spread("AAPL")
    ///     .add_leg(long_call, LegAction::Buy)
    ///     .done()
    ///     .add_leg(short_call, LegAction::Sell)
    ///     .done()
    ///     .build()?;
    /// assert_eq!(spread.combo_legs[1].contract_id, short_call);
    /// assert_eq!(spread.combo_legs[1].action, LegAction::Sell);
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn add_leg(self, contract_id: impl Into<ContractId>, action: LegAction) -> LegBuilder {
        LegBuilder {
            parent: self.into_state(),
            leg: Leg {
                contract_id: contract_id.into().value(),
                action,
                ratio: 1,
                exchange: None,
                symbol: None,
                currency: None,
            },
        }
    }

    /// Begin configuring a leg from its contract, as
    /// [`contract_details`](crate::client::Client::contract_details) returns it.
    ///
    /// Takes the leg's contract id and currency (unless [`in_currency`](Self::in_currency) set
    /// one), and, for a builder started with [`Contract::spread_from_legs`], its symbol. For a
    /// futures leg it also takes the contract's exchange: a futures combo on `SMART` needs each
    /// leg to name its exchange (200 without), while an option leg's exchange is ignored (live:
    /// 2026-11-23, `docs/wire-facts/orders.md#combo-bag-orders`). Other legs get no exchange,
    /// including futures options, which were not probed, and stock legs, whose listing exchange
    /// (`NASDAQ` from `positions()`) was not probed as a leg exchange. Set one with
    /// [`on_exchange`](LegBuilder::on_exchange).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, LegAction, SecurityType};
    ///
    /// let near = Contract { contract_id: 515416632, symbol: "ES".into(), security_type: Some(SecurityType::Future), exchange: "CME".into(), ..Default::default() };
    /// let far = Contract { contract_id: 649180684, symbol: "ES".into(), security_type: Some(SecurityType::Future), exchange: "CME".into(), ..Default::default() };
    ///
    /// let calendar = Contract::spread_from_legs()
    ///     .leg(&near, LegAction::Sell)
    ///     .done()
    ///     .leg(&far, LegAction::Buy)
    ///     .done()
    ///     .build()?;
    /// assert_eq!(calendar.symbol.as_str(), "ES");
    /// assert_eq!(calendar.combo_legs[0].exchange, "CME");
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn leg(self, contract: &Contract, action: LegAction) -> LegBuilder {
        let mut builder = self.add_leg(contract.contract_id, action);
        let leg = &mut builder.leg;
        leg.symbol = Some(contract.symbol.clone()).filter(|s| !s.as_str().is_empty());
        leg.currency = Some(contract.currency.clone()).filter(|c| !c.as_str().is_empty());
        if contract.security_type == Some(SecurityType::Future) && !contract.exchange.as_str().is_empty() {
            leg.exchange = Some(contract.exchange.clone());
        }
        builder
    }

    /// Long calendar spread: sell the near-dated leg, buy the far-dated leg.
    ///
    /// Buy the combo to open. Both legs normally share strike and right.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, LegAction};
    ///
    /// let (near, far) = (100, 200);
    /// let calendar = Contract::spread("AAPL").long_calendar(near, far).build()?;
    /// assert_eq!(calendar.combo_legs[0].action, LegAction::Sell);
    /// assert_eq!(calendar.combo_legs[1].action, LegAction::Buy);
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn long_calendar(self, near_id: impl Into<ContractId>, far_id: impl Into<ContractId>) -> SpreadBuilder<HasLegs> {
        self.add_leg(near_id, LegAction::Sell).done().add_leg(far_id, LegAction::Buy).done()
    }

    /// Short calendar spread: buy the near-dated leg, sell the far-dated leg.
    ///
    /// Buy the combo to open. Both legs normally share strike and right.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, LegAction};
    ///
    /// let (near, far) = (100, 200);
    /// let calendar = Contract::spread("AAPL").short_calendar(near, far).build()?;
    /// assert_eq!(calendar.combo_legs[0].action, LegAction::Buy);
    /// assert_eq!(calendar.combo_legs[1].action, LegAction::Sell);
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn short_calendar(self, near_id: impl Into<ContractId>, far_id: impl Into<ContractId>) -> SpreadBuilder<HasLegs> {
        self.add_leg(near_id, LegAction::Buy).done().add_leg(far_id, LegAction::Sell).done()
    }

    /// Vertical spread: buy the long leg, sell the short leg.
    ///
    /// For an iron condor, use [`iron_condor`](Self::iron_condor).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::Contract;
    ///
    /// let (long_call, short_call) = (100, 105);
    /// let bull_call = Contract::spread("AAPL").vertical(long_call, short_call).build()?;
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn vertical(self, long_id: impl Into<ContractId>, short_id: impl Into<ContractId>) -> SpreadBuilder<HasLegs> {
        self.add_leg(long_id, LegAction::Buy).done().add_leg(short_id, LegAction::Sell).done()
    }

    /// Long straddle: buy a call and a put with the same strike and expiry.
    ///
    /// Buy the combo to open.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::Contract;
    ///
    /// let (call, put) = (100, 101);
    /// let straddle = Contract::spread("AAPL").straddle(call, put).build()?;
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn straddle(self, call_id: impl Into<ContractId>, put_id: impl Into<ContractId>) -> SpreadBuilder<HasLegs> {
        self.add_leg(call_id, LegAction::Buy).done().add_leg(put_id, LegAction::Buy).done()
    }

    /// Long strangle: buy an out-of-the-money call and put with the same expiry and different
    /// strikes.
    ///
    /// Buy the combo to open. The legs are those of [`straddle`](Self::straddle); only the
    /// strikes differ.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::Contract;
    ///
    /// let (call, put) = (110, 90);
    /// let strangle = Contract::spread("AAPL").strangle(call, put).build()?;
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn strangle(self, call_id: impl Into<ContractId>, put_id: impl Into<ContractId>) -> SpreadBuilder<HasLegs> {
        self.straddle(call_id, put_id)
    }

    /// Long butterfly: buy 1 lower, sell 2 middle, buy 1 upper.
    ///
    /// All legs share right and expiry. Buy the combo to open. The legs are named fields, so a
    /// wing cannot be swapped with the body by argument order.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{ButterflyLegs, Contract};
    ///
    /// let butterfly = Contract::spread("AAPL")
    ///     .butterfly(ButterflyLegs {
    ///         lower: 100,
    ///         middle: 105,
    ///         upper: 110,
    ///     })
    ///     .build()?;
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn butterfly(self, legs: ButterflyLegs) -> SpreadBuilder<HasLegs> {
        self.add_leg(legs.lower, LegAction::Buy)
            .done()
            .add_leg(legs.middle, LegAction::Sell)
            .ratio(2)
            .done()
            .add_leg(legs.upper, LegAction::Buy)
            .done()
    }

    /// Iron condor: a put vertical plus a call vertical, each long the wing and short the body.
    ///
    /// Legs are added as buy long put, sell short put, buy long call, sell short call. Buy the
    /// combo to open: it opens for a credit, so the limit price is negative. TWS rejects a
    /// positive price with 201 ("Guaranteed-to-Lose"). The legs are named fields because four
    /// ids in a fixed order compile when swapped and build a different strategy.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, IronCondorLegs};
    ///
    /// let iron_condor = Contract::spread("AAPL")
    ///     .iron_condor(IronCondorLegs {
    ///         long_put: 100,
    ///         short_put: 105,
    ///         short_call: 110,
    ///         long_call: 115,
    ///     })
    ///     .build()?;
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn iron_condor(self, legs: IronCondorLegs) -> SpreadBuilder<HasLegs> {
        self.vertical(legs.long_put, legs.short_put).vertical(legs.long_call, legs.short_call)
    }

    /// Collar: buy the stock, buy a put below it as a floor, sell a call above it as a cap.
    ///
    /// Legs are added as buy stock (ratio `shares_per_contract`), buy put, sell call. Buy the
    /// combo to open. The limit price is per combo, a debit of about
    /// `shares_per_contract × spot + put − call`.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{CollarLegs, Contract};
    ///
    /// let collar = Contract::spread("AAPL")
    ///     .collar(CollarLegs {
    ///         stock: 265598,
    ///         put: 100,
    ///         call: 101,
    ///         shares_per_contract: 100,
    ///     })
    ///     .build()?;
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn collar(self, legs: CollarLegs) -> SpreadBuilder<HasLegs> {
        self.add_leg(legs.stock, LegAction::Buy)
            .ratio(legs.shares_per_contract)
            .done()
            .add_leg(legs.put, LegAction::Buy)
            .done()
            .add_leg(legs.call, LegAction::Sell)
            .done()
    }

    /// Override the spread currency, useful for non-USD underlyings.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::Contract;
    ///
    /// let spread = Contract::spread("SAP").in_currency("EUR").on_exchange("EUREX").vertical(100, 105).build()?;
    /// assert_eq!(spread.currency, "EUR");
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn in_currency(mut self, currency: impl Into<Currency>) -> Self {
        self.currency = Some(currency.into());
        self
    }

    /// Route the spread order to a specific exchange.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::Contract;
    ///
    /// let spread = Contract::spread("AAPL").on_exchange("CBOE").vertical(100, 105).build()?;
    /// assert_eq!(spread.exchange, "CBOE");
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn on_exchange(mut self, exchange: impl Into<Exchange>) -> Self {
        self.exchange = exchange.into();
        self
    }
}

impl SpreadBuilder<HasLegs> {
    /// Finalize the spread contract.
    ///
    /// # Errors
    ///
    /// TWS's combo rules, checked before sending (live: 2026-11-23,
    /// `docs/wire-facts/orders.md#combo-bag-orders`):
    ///
    /// - [`ValidationError::InvalidField`] for an empty symbol (TWS: 321), a leg without a
    ///   contract id, or a leg ratio below 1 (TWS: 321 "The combo details for leg ... are
    ///   invalid").
    /// - [`ValidationError::InvalidCombination`] when the leg ratios share a common factor:
    ///   TWS rejects 2:2 and 2:4 with 321 "Invalid leg ratio". Divide the ratios by the factor
    ///   and multiply the order quantity by it.
    /// - [`ValidationError::InvalidCombination`] for fewer than two legs or a repeated contract
    ///   id. TWS left a one-leg combo and the same leg bought twice unanswered (no reply and no
    ///   error; off-hours on TWS 223 and Gateway 226, live 2026-12-03). A repeat with the other
    ///   action was not probed; it nets out, so every repeat is rejected.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::builder::ValidationError;
    /// use ibapi::contracts::{Contract, LegAction};
    ///
    /// let spread = Contract::spread("AAPL").vertical(100, 105).build()?;
    /// assert_eq!(spread.combo_legs.len(), 2);
    ///
    /// let err = Contract::spread("").vertical(100, 105).build().unwrap_err();
    /// assert!(matches!(err, ValidationError::InvalidField { field: "Contract::symbol", .. }));
    ///
    /// // 2:2 is 1:1 at twice the quantity.
    /// let err = Contract::spread("AAPL")
    ///     .add_leg(100, LegAction::Buy)
    ///     .ratio(2)
    ///     .done()
    ///     .add_leg(105, LegAction::Sell)
    ///     .ratio(2)
    ///     .done()
    ///     .build()
    ///     .unwrap_err();
    /// assert!(matches!(err, ValidationError::InvalidCombination(_)));
    /// # Ok::<(), ValidationError>(())
    /// ```
    pub fn build(self) -> Result<Contract, ValidationError> {
        let symbol = self.symbol.unwrap_or_else(|| {
            let symbols: BTreeSet<&str> = self.legs.iter().filter_map(|leg| leg.symbol.as_ref()).map(Symbol::as_str).collect();
            Symbol::from(symbols.into_iter().collect::<Vec<_>>().join(","))
        });
        if symbol.as_str().is_empty() {
            return Err(ValidationError::InvalidField {
                field: "Contract::symbol",
                value: String::new(),
                reason: "a combo needs a symbol, usually the underlying; TWS rejects one without (321)".to_owned(),
            });
        }

        check_legs(&self.legs)?;

        let currency = self
            .currency
            .or_else(|| self.legs.iter().find_map(|leg| leg.currency.clone()))
            .unwrap_or_default();

        let combo_legs: Vec<ComboLeg> = self
            .legs
            .into_iter()
            .map(|leg| ComboLeg {
                contract_id: leg.contract_id,
                ratio: leg.ratio,
                action: leg.action,
                exchange: leg.exchange.map(|e| e.to_string()).unwrap_or_default(),
                ..Default::default()
            })
            .collect();

        Ok(Contract {
            symbol,
            security_type: Some(SecurityType::Spread),
            currency,
            exchange: self.exchange,
            combo_legs,
            ..Default::default()
        })
    }
}

/// Legs of a [`SpreadBuilder::butterfly`], by option contract id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ButterflyLegs {
    /// Lower-strike wing, bought.
    pub lower: i32,
    /// Middle strike, sold twice.
    pub middle: i32,
    /// Upper-strike wing, bought.
    pub upper: i32,
}

/// Legs of a [`SpreadBuilder::iron_condor`], by option contract id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IronCondorLegs {
    /// Lowest-strike put, bought.
    pub long_put: i32,
    /// Higher-strike put, sold.
    pub short_put: i32,
    /// Lower-strike call, sold.
    pub short_call: i32,
    /// Highest-strike call, bought.
    pub long_call: i32,
}

/// Legs of a [`SpreadBuilder::collar`], by contract id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CollarLegs {
    /// The underlying stock, bought.
    pub stock: i32,
    /// Put below the stock price, bought.
    pub put: i32,
    /// Call above the stock price, sold.
    pub call: i32,
    /// Shares one option contract delivers: the stock leg's ratio. Usually 100, and for
    /// split-adjusted options usually the option's `multiplier` (see
    /// [`ContractDetails`](crate::contracts::ContractDetails)). After a merger or spin-off the
    /// deliverable can differ from both, so check it before collaring an adjusted option. A
    /// wrong value still places, as a mis-hedged position rather than a collar.
    pub shares_per_contract: i32,
}

/// Builder for individual spread legs
#[derive(Debug, Clone)]
#[must_use = "LegBuilder must be terminated with .done() to add the leg to the SpreadBuilder"]
pub struct LegBuilder {
    // `HasLegs` before the leg is pushed: `done()` is the only way out, and it pushes the leg.
    parent: SpreadBuilder<HasLegs>,
    leg: Leg,
}

impl LegBuilder {
    /// Set the contract ratio for the current leg.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, LegAction};
    ///
    /// let butterfly = Contract::spread("AAPL")
    ///     .add_leg(100, LegAction::Buy)
    ///     .done()
    ///     .add_leg(105, LegAction::Sell)
    ///     .ratio(2)
    ///     .done()
    ///     .add_leg(110, LegAction::Buy)
    ///     .done()
    ///     .build()?;
    /// assert_eq!(butterfly.combo_legs[1].ratio, 2);
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn ratio(mut self, ratio: i32) -> Self {
        self.leg.ratio = ratio;
        self
    }

    /// Target a specific exchange for the leg.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, LegAction};
    ///
    /// let spread = Contract::spread("AAPL")
    ///     .add_leg(100, LegAction::Buy)
    ///     .on_exchange("CBOE")
    ///     .done()
    ///     .add_leg(105, LegAction::Sell)
    ///     .done()
    ///     .build()?;
    /// assert_eq!(spread.combo_legs[0].exchange, "CBOE");
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn on_exchange(mut self, exchange: impl Into<Exchange>) -> Self {
        self.leg.exchange = Some(exchange.into());
        self
    }

    /// Finish the leg and return control to the parent spread builder.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, LegAction};
    ///
    /// let spread = Contract::spread("AAPL")
    ///     .add_leg(100, LegAction::Buy)
    ///     .done()
    ///     .add_leg(105, LegAction::Sell)
    ///     .done()
    ///     .build()?;
    /// assert_eq!(spread.combo_legs.len(), 2);
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn done(mut self) -> SpreadBuilder<HasLegs> {
        self.parent.legs.push(self.leg);
        self.parent
    }
}

/// TWS's rules for combo legs; see [`SpreadBuilder::build`].
fn check_legs(legs: &[Leg]) -> Result<(), ValidationError> {
    let mut common_factor = 0;
    let mut seen = BTreeSet::new();
    for leg in legs {
        if leg.contract_id <= 0 {
            return Err(ValidationError::InvalidField {
                field: "ComboLeg::contract_id",
                value: leg.contract_id.to_string(),
                reason: "a combo leg needs its contract id, as contract_details returns it".to_owned(),
            });
        }
        if leg.ratio < 1 {
            return Err(ValidationError::InvalidField {
                field: "ComboLeg::ratio",
                value: leg.ratio.to_string(),
                reason: format!("leg {} needs a ratio of at least 1; TWS rejects it (321)", leg.contract_id),
            });
        }
        if !seen.insert(leg.contract_id) {
            return Err(ValidationError::InvalidCombination(format!(
                "leg {} appears twice; TWS did not answer a combo repeating a leg",
                leg.contract_id
            )));
        }
        common_factor = gcd(common_factor, leg.ratio);
    }
    if legs.len() < 2 {
        return Err(ValidationError::InvalidCombination("a combo needs at least two legs".to_owned()));
    }
    if common_factor > 1 {
        return Err(ValidationError::InvalidCombination(format!(
            "leg ratios share the factor {common_factor}, which TWS rejects (321 \"Invalid leg ratio\"); \
             divide them by it and multiply the order quantity"
        )));
    }
    Ok(())
}

fn gcd(a: i32, b: i32) -> i32 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

#[cfg(test)]
#[path = "builders_tests.rs"]
mod tests;
