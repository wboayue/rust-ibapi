//! Type-safe builders for different contract types.

use std::marker::PhantomData;

use super::types::*;
use super::{ComboLeg, Contract, SecurityType};
use crate::builder::{Missing, ValidationError};
use crate::contracts::ContractId;

/// Stock contract builder with type-safe API
#[derive(Debug, Clone)]
#[must_use = "StockBuilder does nothing until you call .build()"]
pub struct StockBuilder<S = Missing> {
    symbol: S,
    exchange: Exchange,
    currency: Currency,
    primary_exchange: Option<Exchange>,
    trading_class: Option<String>,
}

impl StockBuilder<Missing> {
    /// Start building a stock contract for the provided symbol.
    pub fn new(symbol: impl Into<Symbol>) -> StockBuilder<Symbol> {
        StockBuilder {
            symbol: symbol.into(),
            exchange: "SMART".into(),
            currency: "USD".into(),
            primary_exchange: None,
            trading_class: None,
        }
    }
}

impl StockBuilder<Symbol> {
    /// Route the order to the specified exchange instead of the default.
    ///
    /// The currency stays USD. For a listing in another currency, also call
    /// [`in_currency`](Self::in_currency): TWS finds no `700` on SEHK in USD (error 200).
    pub fn on_exchange(mut self, exchange: impl Into<Exchange>) -> Self {
        self.exchange = exchange.into();
        self
    }

    /// Quote the contract in a different currency.
    pub fn in_currency(mut self, currency: impl Into<Currency>) -> Self {
        self.currency = currency.into();
        self
    }

    /// Prefer a specific primary exchange when resolving the contract.
    pub fn primary(mut self, exchange: impl Into<Exchange>) -> Self {
        self.primary_exchange = Some(exchange.into());
        self
    }

    /// Hint the trading class for venues that require it.
    pub fn trading_class(mut self, class: impl Into<String>) -> Self {
        self.trading_class = Some(class.into());
        self
    }

    /// Build the contract - cannot fail for stocks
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

/// Option contract builder with type states for required fields
#[derive(Debug, Clone)]
#[must_use = "OptionBuilder does nothing until you call .build()"]
pub struct OptionBuilder<Symbol = Missing, Strike = Missing, Expiry = Missing> {
    symbol: Symbol,
    right: OptionRight,
    strike: Strike,
    expiry: Expiry,
    exchange: Exchange,
    currency: Currency,
    multiplier: f64,
    primary_exchange: Option<Exchange>,
    trading_class: Option<String>,
}

impl OptionBuilder<Missing, Missing, Missing> {
    /// Begin constructing a call option contract for the provided symbol.
    pub fn call(symbol: impl Into<Symbol>) -> OptionBuilder<Symbol, Missing, Missing> {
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
    pub fn put(symbol: impl Into<Symbol>) -> OptionBuilder<Symbol, Missing, Missing> {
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

// Can only set strike when symbol is present
impl<E> OptionBuilder<Symbol, Missing, E> {
    /// Specify the option strike price. [`build()`](OptionBuilder::build) checks it.
    pub fn strike(self, price: f64) -> OptionBuilder<Symbol, f64, E> {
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

// Can only set expiry when symbol is present
impl<S> OptionBuilder<Symbol, S, Missing> {
    /// Provide an explicit expiration date.
    pub fn expires(self, date: ExpirationDate) -> OptionBuilder<Symbol, S, ExpirationDate> {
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
    pub fn expires_on(self, year: u16, month: u8, day: u8) -> OptionBuilder<Symbol, S, ExpirationDate> {
        self.expires(ExpirationDate::unchecked(year, month, day))
    }

    /// Set the expiry to the next Friday weekly contract.
    pub fn expires_weekly(self) -> OptionBuilder<Symbol, S, ExpirationDate> {
        self.expires(ExpirationDate::next_friday())
    }

    /// Set the expiry to the standard monthly contract.
    pub fn expires_monthly(self) -> OptionBuilder<Symbol, S, ExpirationDate> {
        self.expires(ExpirationDate::third_friday_of_month())
    }
}

// Optional setters available at any stage when symbol is present
impl<S, E> OptionBuilder<Symbol, S, E> {
    /// Route the option to a specific exchange.
    pub fn on_exchange(mut self, exchange: impl Into<Exchange>) -> Self {
        self.exchange = exchange.into();
        self
    }

    /// Quote the option in a different currency.
    pub fn in_currency(mut self, currency: impl Into<Currency>) -> Self {
        self.currency = currency.into();
        self
    }

    /// Override the contract multiplier (defaults to 100). Takes an integer or a decimal;
    /// it is sent in its shortest decimal form (`0.1` as `"0.1"`, `100` as `"100"`).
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
    /// assert_eq!(option.multiplier, "0.1");
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn multiplier(mut self, multiplier: impl Into<f64>) -> Self {
        self.multiplier = multiplier.into();
        self
    }

    /// Prefer a specific primary exchange when resolving the option.
    pub fn primary(mut self, exchange: impl Into<Exchange>) -> Self {
        self.primary_exchange = Some(exchange.into());
        self
    }

    /// Hint the trading class used by this contract.
    pub fn trading_class(mut self, class: impl Into<String>) -> Self {
        self.trading_class = Some(class.into());
        self
    }
}

// Build only available when all required fields are set
impl OptionBuilder<Symbol, f64, ExpirationDate> {
    /// Finalize the option contract once symbol, strike, and expiry are set.
    ///
    /// # Errors
    ///
    /// [`ValidationError::InvalidPrice`] unless the strike is positive and finite,
    /// [`ValidationError::InvalidDate`] unless the [`expires_on`](OptionBuilder::expires_on)
    /// date is a real calendar date, or [`ValidationError::InvalidField`] unless the
    /// [`multiplier`](OptionBuilder::multiplier) is positive and finite.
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
            strike: strike.value(),
            right: Some(self.right),
            last_trade_date_or_contract_month: Some(expiry.into()),
            exchange: self.exchange,
            currency: self.currency,
            multiplier: self.multiplier.to_string(),
            primary_exchange: self.primary_exchange.unwrap_or_else(|| Exchange::from("")),
            trading_class: self.trading_class.unwrap_or_default(),
            ..Default::default()
        })
    }
}

/// Futures contract builder with type states
#[derive(Debug, Clone)]
#[must_use = "FuturesBuilder does nothing until you call .build()"]
pub struct FuturesBuilder<Symbol = Missing, Month = Missing> {
    symbol: Symbol,
    contract_month: Month,
    exchange: Exchange,
    currency: Currency,
    multiplier: Option<f64>,
}

impl FuturesBuilder<Missing, Missing> {
    /// Start building a futures contract for the given symbol.
    pub fn new(symbol: impl Into<Symbol>) -> FuturesBuilder<Symbol, Missing> {
        FuturesBuilder {
            symbol: symbol.into(),
            contract_month: Missing,
            exchange: "CME".into(),
            currency: "USD".into(),
            multiplier: None,
        }
    }
}

impl FuturesBuilder<Symbol, Missing> {
    /// Specify the contract month to target for the future.
    pub fn expires_in(self, month: ContractMonth) -> FuturesBuilder<Symbol, ContractMonth> {
        FuturesBuilder {
            symbol: self.symbol,
            contract_month: month,
            exchange: self.exchange,
            currency: self.currency,
            multiplier: self.multiplier,
        }
    }

    /// Shortcut for selecting the current front-month contract.
    pub fn front_month(self) -> FuturesBuilder<Symbol, ContractMonth> {
        self.expires_in(ContractMonth::front())
    }

    /// Shortcut for selecting the next quarterly contract.
    pub fn next_quarter(self) -> FuturesBuilder<Symbol, ContractMonth> {
        self.expires_in(ContractMonth::next_quarter())
    }

    /// Leave the contract month unspecified for an open `contract_details` query.
    ///
    /// Use this when the month is what you are discovering: pass the resulting contract to
    /// `contract_details(..)` to enumerate every listing, then pick or roll the front month
    /// yourself from each `real_expiration_date`.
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
    pub fn any_month(self) -> FuturesBuilder<Symbol, AnyMonth> {
        FuturesBuilder {
            symbol: self.symbol,
            contract_month: AnyMonth,
            exchange: self.exchange,
            currency: self.currency,
            multiplier: self.multiplier,
        }
    }
}

impl<M> FuturesBuilder<Symbol, M> {
    /// Route the futures contract to a specific exchange.
    ///
    /// The currency stays USD. For a future quoted in another currency, also call
    /// [`in_currency`](Self::in_currency): TWS finds no HSI future on HKFE in USD (error 200).
    pub fn on_exchange(mut self, exchange: impl Into<Exchange>) -> Self {
        self.exchange = exchange.into();
        self
    }

    /// Quote the future in a different currency.
    pub fn in_currency(mut self, currency: impl Into<Currency>) -> Self {
        self.currency = currency.into();
        self
    }

    /// Set a custom multiplier value for the contract. Takes an integer or a decimal: CME's
    /// micro crypto futures (MBT, MET) list `0.1`, sent as `"0.1"`. It must be positive and
    /// finite: this builder doesn't check, and sends `NaN`, `inf` or a negative as written.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, ContractMonth};
    ///
    /// let future = Contract::futures("MBT").multiplier(0.1).expires_in(ContractMonth::new(2026, 12)?).build();
    /// assert_eq!(future.multiplier, "0.1");
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn multiplier(mut self, value: impl Into<f64>) -> Self {
        self.multiplier = Some(value.into());
        self
    }
}

impl FuturesBuilder<Symbol, ContractMonth> {
    /// Finalize the futures contract once the contract month is chosen.
    pub fn build(self) -> Contract {
        Contract {
            symbol: self.symbol,
            security_type: Some(SecurityType::Future),
            last_trade_date_or_contract_month: Some(self.contract_month.into()),
            exchange: self.exchange,
            currency: self.currency,
            multiplier: self.multiplier.map(|m| m.to_string()).unwrap_or_default(),
            ..Default::default()
        }
    }
}

impl FuturesBuilder<Symbol, AnyMonth> {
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
            multiplier: self.multiplier.map(|m| m.to_string()).unwrap_or_default(),
            ..Default::default()
        }
    }
}

/// Continuous futures contract builder with type states
#[derive(Debug, Clone)]
#[must_use = "ContinuousFuturesBuilder does nothing until you call .build()"]
pub struct ContinuousFuturesBuilder<Symbol = Missing> {
    symbol: Symbol,
    exchange: Exchange,
    currency: Currency,
    multiplier: Option<f64>,
}

impl ContinuousFuturesBuilder<Missing> {
    /// Create a continuous future contract for the given symbol.
    pub fn new(symbol: impl Into<Symbol>) -> ContinuousFuturesBuilder<Symbol> {
        ContinuousFuturesBuilder {
            symbol: symbol.into(),
            exchange: "CME".into(),
            currency: "USD".into(),
            multiplier: None,
        }
    }
}

impl ContinuousFuturesBuilder<Symbol> {
    /// Route the continuous future to a specific exchange.
    ///
    /// The currency stays USD. For a future quoted in another currency, also call
    /// [`in_currency`](Self::in_currency).
    pub fn on_exchange(mut self, exchange: impl Into<Exchange>) -> Self {
        self.exchange = exchange.into();
        self
    }

    /// Quote the continuous future in a different currency.
    pub fn in_currency(mut self, currency: impl Into<Currency>) -> Self {
        self.currency = currency.into();
        self
    }

    /// Set a custom multiplier value for the continuous future. Takes an integer or a
    /// decimal, sent in its shortest decimal form (`0.1` as `"0.1"`). It must be positive and
    /// finite: this builder doesn't check, and sends `NaN`, `inf` or a negative as written.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::Contract;
    ///
    /// let future = Contract::continuous_futures("MBT").multiplier(0.1).build();
    /// assert_eq!(future.multiplier, "0.1");
    /// ```
    pub fn multiplier(mut self, value: impl Into<f64>) -> Self {
        self.multiplier = Some(value.into());
        self
    }

    /// Finalize the continuous future contract definition.
    pub fn build(self) -> Contract {
        Contract {
            symbol: self.symbol,
            security_type: Some(SecurityType::ContinuousFuture),
            exchange: self.exchange,
            currency: self.currency,
            multiplier: self.multiplier.map(|m| m.to_string()).unwrap_or_default(),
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
    pub fn new(base: impl Into<Currency>, quote: impl Into<Currency>) -> Self {
        ForexBuilder {
            base: base.into(),
            quote: quote.into(),
            exchange: "IDEALPRO".into(),
        }
    }

    /// Route the trade to a different forex venue.
    pub fn on_exchange(mut self, exchange: impl Into<Exchange>) -> Self {
        self.exchange = exchange.into();
        self
    }

    /// Complete the forex contract definition.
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
    pub fn new(symbol: impl Into<Symbol>) -> Self {
        CryptoBuilder {
            symbol: symbol.into(),
            exchange: "PAXOS".into(),
            currency: "USD".into(),
        }
    }

    /// Route the trade to a specific crypto venue.
    pub fn on_exchange(mut self, exchange: impl Into<Exchange>) -> Self {
        self.exchange = exchange.into();
        self
    }

    /// Quote the pair in an alternate fiat or stablecoin.
    pub fn in_currency(mut self, currency: impl Into<Currency>) -> Self {
        self.currency = currency.into();
        self
    }

    /// Finish building the crypto contract.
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
    pub fn on_exchange(self, exchange: impl Into<Exchange>) -> IndexBuilder<Exchange> {
        IndexBuilder {
            symbol: self.symbol,
            exchange: exchange.into(),
            currency: self.currency,
        }
    }

    /// Set the currency. Unset by default, which sends none. See [`Contract::index`].
    pub fn in_currency(mut self, currency: impl Into<Currency>) -> Self {
        self.currency = Some(currency.into());
        self
    }
}

impl IndexBuilder<Exchange> {
    /// Finish building the index contract.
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
    symbol: Symbol,
    currency: Currency,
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
}

impl SpreadBuilder {
    /// Create a spread builder for the combo `symbol`, ready to accept legs. See
    /// [`Contract::spread`].
    pub fn new(symbol: impl Into<Symbol>) -> Self {
        SpreadBuilder {
            legs: Vec::new(),
            symbol: symbol.into(),
            currency: "USD".into(),
            exchange: "SMART".into(),
            has_legs: PhantomData,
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
    pub fn add_leg(self, contract_id: impl Into<ContractId>, action: LegAction) -> LegBuilder {
        LegBuilder {
            parent: self.into_state(),
            leg: Leg {
                contract_id: contract_id.into().value(),
                action,
                ratio: 1,
                exchange: None,
            },
        }
    }

    /// Long calendar spread: sell the near-dated leg, buy the far-dated leg.
    ///
    /// Buy the combo to open. Both legs normally share strike and right.
    pub fn long_calendar(self, near_id: impl Into<ContractId>, far_id: impl Into<ContractId>) -> SpreadBuilder<HasLegs> {
        self.add_leg(near_id, LegAction::Sell).done().add_leg(far_id, LegAction::Buy).done()
    }

    /// Short calendar spread: buy the near-dated leg, sell the far-dated leg.
    ///
    /// Buy the combo to open. Both legs normally share strike and right.
    pub fn short_calendar(self, near_id: impl Into<ContractId>, far_id: impl Into<ContractId>) -> SpreadBuilder<HasLegs> {
        self.add_leg(near_id, LegAction::Buy).done().add_leg(far_id, LegAction::Sell).done()
    }

    /// Vertical spread: buy the long leg, sell the short leg.
    ///
    /// For an iron condor, use [`iron_condor`](Self::iron_condor).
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
    pub fn in_currency(mut self, currency: impl Into<Currency>) -> Self {
        self.currency = currency.into();
        self
    }

    /// Route the spread order to a specific exchange.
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
    /// [`ValidationError::InvalidField`] for an empty symbol: TWS rejects a combo
    /// without one with 321.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::builder::ValidationError;
    /// use ibapi::contracts::Contract;
    ///
    /// let spread = Contract::spread("AAPL").vertical(100, 105).build()?;
    /// assert_eq!(spread.combo_legs.len(), 2);
    ///
    /// let err = Contract::spread("").vertical(100, 105).build().unwrap_err();
    /// assert!(matches!(err, ValidationError::InvalidField { field: "Contract::symbol", .. }));
    /// # Ok::<(), ValidationError>(())
    /// ```
    pub fn build(self) -> Result<Contract, ValidationError> {
        if self.symbol.as_str().is_empty() {
            return Err(ValidationError::InvalidField {
                field: "Contract::symbol",
                value: String::new(),
                reason: "a combo needs a symbol, usually the underlying; TWS rejects one without (321)".to_owned(),
            });
        }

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
            symbol: self.symbol,
            security_type: Some(SecurityType::Spread),
            currency: self.currency,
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
    pub fn ratio(mut self, ratio: i32) -> Self {
        self.leg.ratio = ratio;
        self
    }

    /// Target a specific exchange for the leg.
    pub fn on_exchange(mut self, exchange: impl Into<Exchange>) -> Self {
        self.leg.exchange = Some(exchange.into());
        self
    }

    /// Finish the leg and return control to the parent spread builder.
    pub fn done(mut self) -> SpreadBuilder<HasLegs> {
        self.parent.legs.push(self.leg);
        self.parent
    }
}

#[cfg(test)]
#[path = "builders_tests.rs"]
mod tests;
