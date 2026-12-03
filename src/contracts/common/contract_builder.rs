use super::super::{ComboLeg, Contract, Currency, DeltaNeutralContract, Exchange, Expiry, OptionRight, SecurityIdType, SecurityType, Strike, Symbol};
use crate::contracts::ContractId;
use crate::Error;

/// Builder for creating and validating [Contract] instances
///
/// The field-minimal escape hatch for contracts the typed entry points don't cover
/// (warrants, `contract_id`-only lookups, ...). For stocks, options, futures and crypto,
/// prefer [`Contract::stock`], [`Contract::call`], [`Contract::futures`],
/// [`Contract::crypto`] and friends: they check required fields at compile time.
/// [`ContractBuilder`] checks them at runtime, in [`build`](ContractBuilder::build).
///
/// # Examples
///
/// ## Creating a Stock Contract
///
/// ```
/// use ibapi::contracts::{Contract, ContractBuilder, SecurityType};
///
/// let contract = ContractBuilder::new()
///     .symbol("AAPL")
///     .security_type(SecurityType::Stock)
///     .exchange("SMART")
///     .currency("USD")
///     .build()?;
///
/// // The typed entry point builds the same contract.
/// assert_eq!(contract, Contract::stock("AAPL").build());
/// # Ok::<(), ibapi::Error>(())
/// ```
///
/// ## Creating an Option Contract
///
/// ```no_run
/// use ibapi::contracts::{ContractBuilder, OptionRight, SecurityType};
///
/// # fn example() -> Result<(), Box<dyn std::error::Error>> {
/// let contract = ContractBuilder::new()
///     .symbol("AAPL")
///     .security_type(SecurityType::Option)
///     .exchange("SMART")
///     .currency("USD")
///     .strike(150.0)
///     .right(OptionRight::Call)
///     .last_trade_date_or_contract_month("20241220")
///     .build()?;
/// # Ok(())
/// # }
/// ```
///
/// ## Creating a Warrant Contract
///
/// ```no_run
/// use ibapi::contracts::{ContractBuilder, SecurityType};
///
/// # fn example() -> Result<(), Box<dyn std::error::Error>> {
/// let contract = ContractBuilder::new()
///     .symbol("AAPL")
///     .security_type(SecurityType::Warrant)
///     .exchange("SMART")
///     .currency("USD")
///     .build()?;
/// # Ok(())
/// # }
/// ```
///
/// # Validation
///
/// The builder performs validation when [build](ContractBuilder::build) is called:
/// - A symbol, local symbol, contract id or security id identifies the contract
/// - A security type is required unless a contract id or security id identifies the contract
/// - Option contracts require strike, right, and expiration date, and futures contracts a
///   contract month, unless a contract id or local symbol identifies the contract
/// - The strike price of an option must be positive and finite, or `0.0` (unset) when a
///   contract id or local symbol identifies the contract
#[derive(Clone, Debug, Default)]
#[must_use = "ContractBuilder does nothing until you call .build()"]
pub struct ContractBuilder {
    pub(crate) contract_id: Option<i32>,
    pub(crate) symbol: Option<String>,
    pub(crate) security_type: Option<SecurityType>,
    pub(crate) last_trade_date_or_contract_month: Option<ExpiryInput>,
    pub(crate) strike: Option<f64>,
    pub(crate) right: Option<OptionRight>,
    pub(crate) multiplier: Option<f64>,
    pub(crate) exchange: Option<String>,
    pub(crate) currency: Option<String>,
    pub(crate) local_symbol: Option<String>,
    pub(crate) primary_exchange: Option<String>,
    pub(crate) trading_class: Option<String>,
    pub(crate) include_expired: Option<bool>,
    pub(crate) security_id_type: Option<SecurityIdType>,
    pub(crate) security_id: Option<String>,
    pub(crate) combo_legs_description: Option<String>,
    pub(crate) combo_legs: Option<Vec<ComboLeg>>,
    pub(crate) delta_neutral_contract: Option<DeltaNeutralContract>,
    pub(crate) last_trade_date: Option<time::Date>,
    pub(crate) issuer_id: Option<String>,
    pub(crate) description: Option<String>,
}

/// What [`ContractBuilder::last_trade_date_or_contract_month`] or
/// [`ContractBuilder::expiry`] stored; text is parsed in `build()`, which can
/// return the error.
#[derive(Clone, Debug)]
pub(crate) enum ExpiryInput {
    Text(String),
    Typed(Expiry),
}

impl ContractBuilder {
    /// Creates a new [ContractBuilder]
    ///
    /// The exchange and currency start empty. Set [`exchange`](Self::exchange) for smart
    /// routing. A `Contract` struct literal with `..Default::default()` defaults to `SMART`.
    /// Set [`security_type`](Self::security_type) unless an ID identifies the contract.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::contracts::{ContractBuilder, SecurityType};
    ///
    /// # fn example() -> Result<(), Box<dyn std::error::Error>> {
    /// let contract = ContractBuilder::new()
    ///     .symbol("MSFT")
    ///     .security_type(SecurityType::Stock)
    ///     .exchange("SMART")
    ///     .currency("USD")
    ///     .build()?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the contract ID
    ///
    /// The unique IB contract identifier. When specified, other contract details may be optional.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::ContractBuilder;
    ///
    /// // A contract id alone identifies the contract; no symbol or security type needed.
    /// let aapl = ContractBuilder::new().contract_id(265598).exchange("SMART").build()?;
    /// assert_eq!(aapl.contract_id, 265598);
    /// assert!(aapl.security_type.is_none());
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn contract_id(mut self, contract_id: impl Into<ContractId>) -> Self {
        self.contract_id = Some(contract_id.into().value());
        self
    }

    /// Sets the underlying asset symbol
    ///
    /// Required field for all contracts.
    ///
    /// # Examples
    /// - Stocks: "AAPL", "MSFT", "TSLA"
    /// - Futures: "ES", "NQ", "CL"
    /// - Crypto: "BTC", "ETH"
    pub fn symbol(mut self, symbol: impl Into<Symbol>) -> Self {
        self.symbol = Some(symbol.into().0);
        self
    }

    /// Sets the security type
    ///
    /// Defines what type of instrument this contract represents.
    /// See [SecurityType] for available options. Optional when a
    /// [`contract_id`](Self::contract_id) or [`security_id`](Self::security_id) identifies the
    /// contract: the contract's `security_type` is then `None` and no `secType` is sent.
    /// Required otherwise; [`build`](Self::build) rejects a symbol or local-symbol lookup
    /// without one.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{ContractBuilder, SecurityType};
    ///
    /// let aapl = ContractBuilder::new().symbol("AAPL").security_type(SecurityType::Stock).exchange("SMART").build()?;
    /// assert_eq!(aapl.security_type, Some(SecurityType::Stock));
    ///
    /// // A symbol lookup without a security type is rejected.
    /// assert!(ContractBuilder::new().symbol("AAPL").build().is_err());
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn security_type(mut self, security_type: SecurityType) -> Self {
        self.security_type = Some(security_type);
        self
    }

    /// Sets the last trade date or contract month
    ///
    /// For futures and options, this field is required:
    /// - Format YYYYMM for contract month (e.g., "202412")
    /// - Format YYYYMMDD for specific expiration date (e.g., "20241220")
    ///
    /// [`build`](Self::build) parses the string and returns [`Error::Validation`]
    /// with [`ValidationError::InvalidDate`](crate::builder::ValidationError::InvalidDate) if it is neither. An empty string clears the
    /// field, as in 5.x, so an option or future then fails the required check.
    /// For a typed value use [`expiry`](Self::expiry).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{ContractBuilder, SecurityType};
    ///
    /// let es = ContractBuilder::new()
    ///     .symbol("ES")
    ///     .security_type(SecurityType::Future)
    ///     .exchange("CME")
    ///     .last_trade_date_or_contract_month("202612")
    ///     .build()?;
    /// assert_eq!(es.last_trade_date_or_contract_month.unwrap().to_string(), "202612");
    ///
    /// // Text that is neither YYYYMMDD nor YYYYMM fails at build().
    /// let bad = ContractBuilder::new()
    ///     .symbol("ES")
    ///     .security_type(SecurityType::Future)
    ///     .exchange("CME")
    ///     .currency("USD")
    ///     .last_trade_date_or_contract_month("Dec 2026")
    ///     .build();
    /// assert!(bad.is_err());
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn last_trade_date_or_contract_month<S: Into<String>>(mut self, date: S) -> Self {
        let date = date.into();
        self.last_trade_date_or_contract_month = (!date.is_empty()).then_some(ExpiryInput::Text(date));
        self
    }

    /// Sets the last trade date or contract month from a typed value.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{ContractBuilder, ContractMonth, Expiry, SecurityType};
    ///
    /// let contract = ContractBuilder::new()
    ///     .symbol("ES")
    ///     .security_type(SecurityType::Future)
    ///     .exchange("CME")
    ///     .expiry(ContractMonth::new(2026, 12).unwrap())
    ///     .build()
    ///     .unwrap();
    /// assert_eq!(contract.last_trade_date_or_contract_month, Some(Expiry::Month(ContractMonth::new(2026, 12).unwrap())));
    /// ```
    pub fn expiry(mut self, expiry: impl Into<Expiry>) -> Self {
        self.last_trade_date_or_contract_month = Some(ExpiryInput::Typed(expiry.into()));
        self
    }

    /// Sets the option's strike price
    ///
    /// Required for option contracts unless a [`contract_id`](Self::contract_id) or
    /// [`local_symbol`](Self::local_symbol) identifies the contract. Must be a positive value,
    /// or `0.0` beside a contract id or local symbol, which builds `strike: None`. For every
    /// strike of an expiry, use [`Contract::option`](crate::contracts::Contract::option) with a
    /// strike of `0.0`, which stores `None` and sends no strike.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::contracts::{ContractBuilder, OptionRight, SecurityType};
    ///
    /// # fn example() -> Result<(), Box<dyn std::error::Error>> {
    /// let contract = ContractBuilder::new()
    ///     .symbol("AAPL")
    ///     .security_type(SecurityType::Option)
    ///     .exchange("SMART")
    ///     .currency("USD")
    ///     .strike(150.0)
    ///     .right(OptionRight::Call)
    ///     .last_trade_date_or_contract_month("20241220")
    ///     .build()?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn strike(mut self, strike: f64) -> Self {
        self.strike = Some(strike);
        self
    }

    /// Sets the option right (Call or Put).
    ///
    /// Required for option contracts.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{ContractBuilder, OptionRight, SecurityType};
    ///
    /// let put = ContractBuilder::new()
    ///     .symbol("AAPL")
    ///     .security_type(SecurityType::Option)
    ///     .exchange("SMART")
    ///     .currency("USD")
    ///     .strike(150.0)
    ///     .right(OptionRight::Put)
    ///     .last_trade_date_or_contract_month("20261218")
    ///     .build()?;
    /// assert_eq!(put.right, Some(OptionRight::Put));
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn right(mut self, right: OptionRight) -> Self {
        self.right = Some(right);
        self
    }

    /// Sets the contract multiplier
    ///
    /// For example, options on futures often have a multiplier that differs from
    /// the underlying future's multiplier. Takes an integer or a decimal (`0.1`).
    /// [`build`](ContractBuilder::build) rejects one that is not positive and finite.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{ContractBuilder, SecurityType};
    ///
    /// let es = ContractBuilder::new()
    ///     .symbol("ES")
    ///     .security_type(SecurityType::Future)
    ///     .exchange("CME")
    ///     .currency("USD")
    ///     .last_trade_date_or_contract_month("202612")
    ///     .multiplier(50)
    ///     .build()?;
    /// assert_eq!(es.multiplier, Some(50.0));
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn multiplier(mut self, multiplier: impl Into<f64>) -> Self {
        self.multiplier = Some(multiplier.into());
        self
    }

    /// Sets the exchange for routing orders
    ///
    /// Common values include:
    /// - "SMART" for IB's smart routing
    /// - "NASDAQ", "NYSE", "AMEX" for US equities
    /// - "CME", "NYMEX" for futures
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{ContractBuilder, SecurityType};
    ///
    /// let aapl = ContractBuilder::new().symbol("AAPL").security_type(SecurityType::Stock).exchange("SMART").build()?;
    /// assert_eq!(aapl.exchange, "SMART");
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn exchange(mut self, exchange: impl Into<Exchange>) -> Self {
        self.exchange = Some(exchange.into().0);
        self
    }

    /// Sets the contract's currency
    ///
    /// Typically "USD" for US markets, "EUR" for European markets, etc.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{ContractBuilder, SecurityType};
    ///
    /// let sap = ContractBuilder::new()
    ///     .symbol("SAP")
    ///     .security_type(SecurityType::Stock)
    ///     .exchange("SMART")
    ///     .currency("EUR")
    ///     .build()?;
    /// assert_eq!(sap.currency, "EUR");
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn currency(mut self, currency: impl Into<Currency>) -> Self {
        self.currency = Some(currency.into().0);
        self
    }

    /// Sets the local symbol
    ///
    /// The symbol within the exchange. Often the same as symbol but can differ
    /// for futures and options contracts.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{ContractBuilder, SecurityType};
    ///
    /// // A local symbol can stand in for symbol and contract month.
    /// let es = ContractBuilder::new()
    ///     .local_symbol("ESZ6")
    ///     .security_type(SecurityType::Future)
    ///     .exchange("CME")
    ///     .build()?;
    /// assert_eq!(es.local_symbol, "ESZ6");
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn local_symbol<S: Into<String>>(mut self, local_symbol: S) -> Self {
        self.local_symbol = Some(local_symbol.into());
        self
    }

    /// Sets the primary exchange
    ///
    /// The primary listing exchange. Used with SMART routing to define
    /// the contract unambiguously.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{ContractBuilder, SecurityType};
    ///
    /// let msft = ContractBuilder::new()
    ///     .symbol("MSFT")
    ///     .security_type(SecurityType::Stock)
    ///     .exchange("SMART")
    ///     .currency("USD")
    ///     .primary_exchange("NASDAQ")
    ///     .build()?;
    /// assert_eq!(msft.primary_exchange, "NASDAQ");
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn primary_exchange(mut self, primary_exchange: impl Into<Exchange>) -> Self {
        self.primary_exchange = Some(primary_exchange.into().0);
        self
    }

    /// Sets the trading class
    ///
    /// For example, options traded on different exchanges may have different
    /// trading class names despite being otherwise identical.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{ContractBuilder, OptionRight, SecurityType};
    ///
    /// let spxw = ContractBuilder::new()
    ///     .symbol("SPX")
    ///     .security_type(SecurityType::Option)
    ///     .exchange("SMART")
    ///     .currency("USD")
    ///     .strike(6000.0)
    ///     .right(OptionRight::Call)
    ///     .last_trade_date_or_contract_month("20261218")
    ///     .trading_class("SPXW")
    ///     .build()?;
    /// assert_eq!(spxw.trading_class, "SPXW");
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn trading_class<S: Into<String>>(mut self, trading_class: S) -> Self {
        self.trading_class = Some(trading_class.into());
        self
    }

    /// Sets whether to include expired contracts
    ///
    /// If true, contract details requests can return expired contracts.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{ContractBuilder, SecurityType};
    ///
    /// let expired = ContractBuilder::new()
    ///     .symbol("ES")
    ///     .security_type(SecurityType::Future)
    ///     .exchange("CME")
    ///     .currency("USD")
    ///     .last_trade_date_or_contract_month("202403")
    ///     .include_expired(true)
    ///     .build()?;
    /// assert!(expired.include_expired);
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn include_expired(mut self, include_expired: bool) -> Self {
        self.include_expired = Some(include_expired);
        self
    }

    /// Sets the security ID scheme paired with [`security_id`](Self::security_id).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{ContractBuilder, SecurityIdType};
    ///
    /// let apple = ContractBuilder::new()
    ///     .security_id_type(SecurityIdType::Isin)
    ///     .security_id("US0378331005")
    ///     .exchange("SMART")
    ///     .build()?;
    /// assert_eq!(apple.security_id_type, Some(SecurityIdType::Isin));
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn security_id_type(mut self, security_id_type: SecurityIdType) -> Self {
        self.security_id_type = Some(security_id_type);
        self
    }

    /// Sets the security ID
    ///
    /// The actual security identifier value corresponding to the security_id_type.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{ContractBuilder, SecurityIdType};
    ///
    /// let apple = ContractBuilder::new()
    ///     .security_id_type(SecurityIdType::Isin)
    ///     .security_id("US0378331005")
    ///     .exchange("SMART")
    ///     .build()?;
    /// assert_eq!(apple.security_id, "US0378331005");
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn security_id<S: Into<String>>(mut self, security_id: S) -> Self {
        self.security_id = Some(security_id.into());
        self
    }

    /// Sets the combo legs description
    ///
    /// For combo orders, provides a human-readable description of the legs.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{ComboLeg, ContractBuilder, LegAction, SecurityType};
    ///
    /// let spread = ContractBuilder::new()
    ///     .symbol("AAPL")
    ///     .security_type(SecurityType::Spread)
    ///     .exchange("SMART")
    ///     .combo_legs(vec![ComboLeg { contract_id: 100, ratio: 1, action: LegAction::Buy, ..Default::default() }])
    ///     .combo_legs_description("AAPL call")
    ///     .build()?;
    /// assert_eq!(spread.combo_legs_description, "AAPL call");
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn combo_legs_description<S: Into<String>>(mut self, combo_legs_description: S) -> Self {
        self.combo_legs_description = Some(combo_legs_description.into());
        self
    }

    /// Sets the combo legs
    ///
    /// Defines the individual legs for combo/spread contracts.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{ComboLeg, ContractBuilder, LegAction, SecurityType};
    ///
    /// let legs = vec![
    ///     ComboLeg { contract_id: 100, ratio: 1, action: LegAction::Buy, exchange: "SMART".into(), ..Default::default() },
    ///     ComboLeg { contract_id: 105, ratio: 1, action: LegAction::Sell, exchange: "SMART".into(), ..Default::default() },
    /// ];
    /// let spread = ContractBuilder::new()
    ///     .symbol("AAPL")
    ///     .security_type(SecurityType::Spread)
    ///     .exchange("SMART")
    ///     .currency("USD")
    ///     .combo_legs(legs)
    ///     .build()?;
    /// assert_eq!(spread.combo_legs.len(), 2);
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn combo_legs(mut self, combo_legs: Vec<ComboLeg>) -> Self {
        self.combo_legs = Some(combo_legs);
        self
    }

    /// Sets the delta neutral contract
    ///
    /// Used for delta-neutral combo orders.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{ContractBuilder, DeltaNeutralContract, SecurityType};
    ///
    /// let hedge = DeltaNeutralContract { contract_id: 265598, delta: 0.5, price: 150.0 };
    /// let spread = ContractBuilder::new()
    ///     .symbol("AAPL")
    ///     .security_type(SecurityType::Spread)
    ///     .exchange("SMART")
    ///     .delta_neutral_contract(hedge.clone())
    ///     .build()?;
    /// assert_eq!(spread.delta_neutral_contract, Some(hedge));
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn delta_neutral_contract(mut self, delta_neutral_contract: DeltaNeutralContract) -> Self {
        self.delta_neutral_contract = Some(delta_neutral_contract);
        self
    }

    /// Sets the last trade date.
    ///
    /// Not sent to TWS; populated only on decoded contracts, so most
    /// callers can leave it unset.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{ContractBuilder, SecurityType};
    /// use time::macros::date;
    ///
    /// let es = ContractBuilder::new()
    ///     .symbol("ES")
    ///     .security_type(SecurityType::Future)
    ///     .exchange("CME")
    ///     .currency("USD")
    ///     .last_trade_date_or_contract_month("202612")
    ///     .last_trade_date(date!(2026 - 12 - 18))
    ///     .build()?;
    /// assert_eq!(es.last_trade_date, Some(date!(2026 - 12 - 18)));
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn last_trade_date(mut self, date: time::Date) -> Self {
        self.last_trade_date = Some(date);
        self
    }

    /// Sets the issuer ID
    ///
    /// Primarily used for bond contracts.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{ContractBuilder, SecurityType};
    ///
    /// let bond = ContractBuilder::new()
    ///     .symbol("IBCID123456")
    ///     .security_type(SecurityType::Bond)
    ///     .exchange("SMART")
    ///     .issuer_id("e1234567")
    ///     .build()?;
    /// assert_eq!(bond.issuer_id, "e1234567");
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn issuer_id<S: Into<String>>(mut self, issuer_id: S) -> Self {
        self.issuer_id = Some(issuer_id.into());
        self
    }

    /// Sets the contract description
    ///
    /// Human-readable description of the contract.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{ContractBuilder, SecurityType};
    ///
    /// let aapl = ContractBuilder::new()
    ///     .symbol("AAPL")
    ///     .security_type(SecurityType::Stock)
    ///     .exchange("SMART")
    ///     .currency("USD")
    ///     .description("Apple Inc.")
    ///     .build()?;
    /// assert_eq!(aapl.description, "Apple Inc.");
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn description<S: Into<String>>(mut self, description: S) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Builds the final [Contract] instance with validation
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] if:
    /// - None of symbol, local symbol, contract id or security id (with its
    ///   [`security_id_type`](Self::security_id_type)) is provided
    /// - [`security_type`](Self::security_type) is not set and neither a contract id nor a
    ///   security id identifies the contract. TWS rejects such a lookup with error 321
    /// - Option contracts are missing required fields (strike, right, expiration), or
    ///   futures contracts the contract month, unless a contract id or local symbol
    ///   identifies the contract
    ///
    /// [`Error::Validation`] if:
    /// - An option's strike is not positive and finite ([`ValidationError::InvalidPrice`](crate::builder::ValidationError::InvalidPrice)),
    ///   as [`OptionBuilder::build`](crate::contracts::OptionBuilder::build) checks. A
    ///   strike of `0.0` passes when a non-zero `contract_id` or a `local_symbol` identifies
    ///   the contract, and builds `strike: None`
    /// - The [`last_trade_date_or_contract_month`](Self::last_trade_date_or_contract_month)
    ///   text is neither `YYYYMMDD` nor `YYYYMM` ([`ValidationError::InvalidDate`](crate::builder::ValidationError::InvalidDate))
    /// - The [`multiplier`](Self::multiplier) is not positive and finite
    ///   ([`ValidationError::InvalidField`](crate::builder::ValidationError::InvalidField)), as
    ///   [`OptionBuilder::build`](crate::contracts::OptionBuilder::build) checks
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{ContractBuilder, SecurityType};
    ///
    /// let aapl = ContractBuilder::new()
    ///     .symbol("AAPL")
    ///     .security_type(SecurityType::Stock)
    ///     .exchange("SMART")
    ///     .currency("USD")
    ///     .build()?;
    /// assert_eq!(aapl.security_type, Some(SecurityType::Stock));
    ///
    /// // An option without strike, right and expiry is rejected.
    /// assert!(ContractBuilder::new()
    ///     .symbol("AAPL")
    ///     .security_type(SecurityType::Option)
    ///     .exchange("SMART")
    ///     .currency("USD")
    ///     .build()
    ///     .is_err());
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    pub fn build(self) -> Result<Contract, Error> {
        // 0 is the unset id: the encoder omits it.
        let has_contract_id = self.contract_id.is_some_and(|id| id != 0);
        let has_security_id = self.security_id_type.is_some() && self.security_id.as_deref().is_some_and(|id| !id.is_empty());

        if self.symbol.is_none() && self.local_symbol.is_none() && !has_contract_id && !has_security_id {
            return Err(Error::InvalidArgument(
                "Symbol, local_symbol, contract_id, or security_id is required".into(),
            ));
        }

        // TWS resolves a contract id or security id without a type, and rejects a symbol or
        // local symbol lookup without one (error 321; docs/wire-facts/contracts.md).
        if self.security_type.is_none() && !has_contract_id && !has_security_id {
            return Err(Error::InvalidArgument(
                "security_type is required unless contract_id or security_id identifies the contract".into(),
            ));
        }

        let security_type = self.security_type;

        // A contract id or local symbol names one contract, and TWS resolves it with no
        // expiry, strike or right (docs/wire-facts/contracts.md).
        let identified = has_contract_id || self.local_symbol.as_deref().is_some_and(|symbol| !symbol.is_empty());

        // Validate option-specific requirements
        if matches!(security_type, Some(SecurityType::Option | SecurityType::FuturesOption)) {
            match self.strike {
                None if identified => {}
                None => return Err(Error::InvalidArgument("Strike price is required for options".into())),
                // Strike 0 is unset and not sent (docs/wire-facts/contracts.md#price-magnifier-units).
                Some(strike) if crate::contracts::nonzero_strike(Some(strike)).is_none() && identified => {}
                Some(strike) => {
                    Strike::new(strike)?;
                }
            }

            if !identified && self.right.is_none() {
                return Err(Error::InvalidArgument(
                    "Right (OptionRight::Call or OptionRight::Put) is required for options".into(),
                ));
            }

            if !identified && self.last_trade_date_or_contract_month.is_none() {
                return Err(Error::InvalidArgument("Expiration date is required for options".into()));
            }
        }

        // Validate futures-specific requirements
        if !identified
            && matches!(security_type, Some(SecurityType::Future | SecurityType::FuturesOption))
            && self.last_trade_date_or_contract_month.is_none()
        {
            return Err(Error::InvalidArgument("Contract month is required for futures".into()));
        }

        let expiry = match self.last_trade_date_or_contract_month {
            None => None,
            Some(ExpiryInput::Typed(expiry)) => Some(expiry),
            Some(ExpiryInput::Text(text)) => Some(text.parse::<Expiry>()?),
        };

        if let Some(multiplier) = self.multiplier.filter(|m| !m.is_finite() || *m <= 0.0) {
            return Err(crate::builder::ValidationError::InvalidField {
                field: "Contract::multiplier",
                value: multiplier.to_string(),
                reason: "must be positive and finite".to_owned(),
            }
            .into());
        }

        Ok(Contract {
            contract_id: self.contract_id.unwrap_or(0),
            symbol: Symbol::from(self.symbol.unwrap_or_default()),
            security_type,
            last_trade_date_or_contract_month: expiry,
            strike: crate::contracts::nonzero_strike(self.strike),
            right: self.right,
            multiplier: self.multiplier,
            exchange: Exchange::from(self.exchange.unwrap_or_default()),
            currency: Currency::from(self.currency.unwrap_or_default()),
            local_symbol: self.local_symbol.unwrap_or_default(),
            primary_exchange: Exchange::from(self.primary_exchange.unwrap_or_default()),
            trading_class: self.trading_class.unwrap_or_default(),
            include_expired: self.include_expired.unwrap_or(false),
            security_id_type: self.security_id_type,
            security_id: self.security_id.unwrap_or_default(),
            combo_legs_description: self.combo_legs_description.unwrap_or_default(),
            combo_legs: self.combo_legs.unwrap_or_default(),
            delta_neutral_contract: self.delta_neutral_contract,
            last_trade_date: self.last_trade_date,
            issuer_id: self.issuer_id.unwrap_or_default(),
            description: self.description.unwrap_or_default(),
        })
    }
}

#[cfg(test)]
#[path = "contract_builder_tests.rs"]
mod tests;
