use super::*;
use crate::builder::ValidationError;
use crate::contracts::{ContractMonth, ExpirationDate, LegAction};

#[test]
fn contract_builder_new() {
    let builder = ContractBuilder::new();

    // All fields should be None initially
    assert_eq!(builder.symbol, None);
    assert_eq!(builder.security_type, None);
    assert_eq!(builder.exchange, None);
    assert_eq!(builder.currency, None);
}

#[test]
fn contract_builder_field_setters() {
    let builder = ContractBuilder::new()
        .contract_id(12345)
        .symbol("AAPL")
        .security_type(SecurityType::Stock)
        .exchange("NASDAQ")
        .currency("USD")
        .strike(150.0)
        .right(OptionRight::Call)
        .last_trade_date_or_contract_month("20231215")
        .multiplier("100")
        .local_symbol("AAPL_123")
        .primary_exchange("NASDAQ")
        .trading_class("AAPL")
        .include_expired(true)
        .security_id_type(SecurityIdType::Isin)
        .security_id("US0378331005")
        .combo_legs_description("Test combo")
        .issuer_id("ISSUER123")
        .description("Apple Inc.");

    assert_eq!(builder.contract_id, Some(12345));
    assert_eq!(builder.symbol, Some("AAPL".to_string()));
    assert_eq!(builder.security_type, Some(SecurityType::Stock));
    assert_eq!(builder.exchange, Some("NASDAQ".to_string()));
    assert_eq!(builder.currency, Some("USD".to_string()));
    assert_eq!(builder.strike, Some(150.0));
    assert_eq!(builder.right, Some(OptionRight::Call));
    assert!(matches!(&builder.last_trade_date_or_contract_month, Some(ExpiryInput::Text(t)) if t == "20231215"));
    assert_eq!(builder.multiplier, Some("100".to_string()));
    assert_eq!(builder.local_symbol, Some("AAPL_123".to_string()));
    assert_eq!(builder.primary_exchange, Some("NASDAQ".to_string()));
    assert_eq!(builder.trading_class, Some("AAPL".to_string()));
    assert_eq!(builder.include_expired, Some(true));
    assert_eq!(builder.security_id_type, Some(SecurityIdType::Isin));
    assert_eq!(builder.security_id, Some("US0378331005".to_string()));
    assert_eq!(builder.combo_legs_description, Some("Test combo".to_string()));
    assert_eq!(builder.issuer_id, Some("ISSUER123".to_string()));
    assert_eq!(builder.description, Some("Apple Inc.".to_string()));
}

// The typed entry points replace the removed `ContractBuilder::{stock, option, futures,
// continuous_futures, crypto}(symbol, exchange, currency)` constructors (#1454). Each pins
// the typed contract against the `ContractBuilder` chain those constructors ran.
fn chain(symbol: &str, security_type: SecurityType, exchange: &str, currency: &str) -> ContractBuilder {
    ContractBuilder::new()
        .symbol(symbol)
        .security_type(security_type)
        .exchange(exchange)
        .currency(currency)
}

#[test]
fn typed_stock_matches_builder_chain() {
    let typed = Contract::stock("AAPL").on_exchange("NASDAQ").build();
    assert_eq!(typed, chain("AAPL", SecurityType::Stock, "NASDAQ", "USD").build().unwrap());
    assert_eq!(
        Contract::stock("AAPL").build(),
        chain("AAPL", SecurityType::Stock, "SMART", "USD").build().unwrap()
    );
}

#[test]
fn typed_call_matches_builder_chain_plus_multiplier() {
    let typed = Contract::call("AAPL").strike(150.0).expires_on(2026, 12, 18).build().unwrap();
    let chained = chain("AAPL", SecurityType::Option, "SMART", "USD")
        .strike(150.0)
        .right(OptionRight::Call)
        .last_trade_date_or_contract_month("20261218")
        .build()
        .unwrap();
    // The typed option builder defaults the multiplier to 100; the chain leaves it empty.
    assert_eq!(chained.multiplier, "");
    assert_eq!(
        typed,
        Contract {
            multiplier: "100".into(),
            ..chained
        }
    );
}

#[test]
fn typed_futures_matches_builder_chain() {
    let typed = Contract::futures("ES").expires_in(ContractMonth::new(2026, 12).unwrap()).build();
    let chained = chain("ES", SecurityType::Future, "CME", "USD")
        .last_trade_date_or_contract_month("202612")
        .build()
        .unwrap();
    assert_eq!(typed, chained);
}

#[test]
fn typed_continuous_futures_matches_builder_chain() {
    let typed = Contract::continuous_futures("ES").build();
    assert_eq!(typed, chain("ES", SecurityType::ContinuousFuture, "CME", "USD").build().unwrap());
}

#[test]
fn typed_crypto_matches_builder_chain() {
    let typed = Contract::crypto("BTC").build();
    assert_eq!(typed, chain("BTC", SecurityType::Crypto, "PAXOS", "USD").build().unwrap());
}

#[test]
fn symbol_exchange_currency_setters_take_newtypes() {
    let contract = ContractBuilder::new()
        .symbol(Symbol::from("AAPL"))
        .security_type(SecurityType::Stock)
        .exchange(Exchange::from("NASDAQ"))
        .currency(Currency::from("USD"))
        .build()
        .unwrap();
    assert_eq!(contract.symbol, "AAPL");
    assert_eq!(contract.exchange, "NASDAQ");
    assert_eq!(contract.currency, "USD");

    // String and &String still convert.
    let symbol = String::from("MSFT");
    let builder = ContractBuilder::new().symbol(&symbol).exchange(String::from("SMART")).currency("USD");
    assert_eq!(builder.symbol.as_deref(), Some("MSFT"));
    assert_eq!(builder.exchange.as_deref(), Some("SMART"));
}

#[test]
fn contract_builder_build_stock_success() {
    let contract = ContractBuilder::new()
        .symbol("AAPL")
        .security_type(SecurityType::Stock)
        .exchange("NASDAQ")
        .currency("USD")
        .contract_id(12345)
        .build()
        .unwrap();

    assert_eq!(contract.symbol, "AAPL");
    assert_eq!(contract.security_type, Some(SecurityType::Stock));
    assert_eq!(contract.exchange, "NASDAQ");
    assert_eq!(contract.currency, "USD");
    assert_eq!(contract.contract_id, 12345);
    assert_eq!(contract.strike, None);
    assert_eq!(contract.right, None);
    assert_eq!(contract.last_trade_date_or_contract_month, None);
    assert!(!contract.include_expired);
}

#[test]
fn contract_builder_build_option_success() {
    let contract = ContractBuilder::new()
        .symbol("AAPL")
        .security_type(SecurityType::Option)
        .exchange("SMART")
        .currency("USD")
        .strike(150.0)
        .right(OptionRight::Call)
        .last_trade_date_or_contract_month("20231215")
        .build()
        .unwrap();

    assert_eq!(contract.symbol, "AAPL");
    assert_eq!(contract.security_type, Some(SecurityType::Option));
    assert_eq!(contract.exchange, "SMART");
    assert_eq!(contract.currency, "USD");
    assert_eq!(contract.strike, Some(150.0));
    assert_eq!(contract.right, Some(OptionRight::Call));
    assert_eq!(contract.last_trade_date_or_contract_month, Some("20231215".parse().unwrap()));
}

#[test]
fn contract_builder_build_futures_success() {
    let contract = ContractBuilder::new()
        .symbol("ES")
        .security_type(SecurityType::Future)
        .exchange("CME")
        .currency("USD")
        .last_trade_date_or_contract_month("202312")
        .build()
        .unwrap();

    assert_eq!(contract.symbol, "ES");
    assert_eq!(contract.security_type, Some(SecurityType::Future));
    assert_eq!(contract.exchange, "CME");
    assert_eq!(contract.currency, "USD");
    assert_eq!(contract.last_trade_date_or_contract_month, Some("202312".parse().unwrap()));
}

#[test]
fn contract_builder_build_missing_identifier() {
    let err = ContractBuilder::new().build().unwrap_err();
    assert!(
        matches!(err, Error::InvalidArgument(ref msg) if msg == "Symbol, local_symbol, contract_id, or security_id is required"),
        "got {err:?}"
    );
}

#[test]
fn contract_builder_build_with_local_symbol_only() {
    let result = ContractBuilder::new()
        .local_symbol("FGBL MAR 23")
        .security_type(SecurityType::Future)
        .exchange("EUREX")
        .currency("EUR")
        .last_trade_date_or_contract_month("202303")
        .build();

    assert!(result.is_ok());
    let contract = result.unwrap();
    assert_eq!(contract.symbol, ""); // Empty symbol is OK when local_symbol is provided
    assert_eq!(contract.local_symbol, "FGBL MAR 23");
    assert_eq!(contract.security_type, Some(SecurityType::Future));
    assert_eq!(contract.exchange, "EUREX");
    assert_eq!(contract.currency, "EUR");
}

#[test]
fn contract_builder_build_with_contract_id_only() {
    let result = ContractBuilder::new().contract_id(265598).exchange("SMART").build();

    assert!(result.is_ok());
    let contract = result.unwrap();
    assert_eq!(contract.symbol, ""); // Empty symbol is OK when contract_id is provided
    assert_eq!(contract.local_symbol, "");
    assert_eq!(contract.contract_id, 265598);
    assert_eq!(contract.exchange, "SMART");
}

#[test]
fn contract_builder_build_option_missing_strike() {
    let err = ContractBuilder::new()
        .symbol("AAPL")
        .security_type(SecurityType::Option)
        .exchange("SMART")
        .currency("USD")
        .right(OptionRight::Call)
        .last_trade_date_or_contract_month("20231215")
        .build()
        .unwrap_err();
    assert!(
        matches!(err, Error::InvalidArgument(ref msg) if msg == "Strike price is required for options"),
        "got {err:?}"
    );
}

#[test]
fn contract_builder_build_option_missing_right() {
    let err = ContractBuilder::new()
        .symbol("AAPL")
        .security_type(SecurityType::Option)
        .exchange("SMART")
        .currency("USD")
        .strike(150.0)
        .last_trade_date_or_contract_month("20231215")
        .build()
        .unwrap_err();
    assert!(
        matches!(err, Error::InvalidArgument(ref msg) if msg == "Right (OptionRight::Call or OptionRight::Put) is required for options"),
        "got {err:?}"
    );
}

#[test]
fn contract_builder_build_option_missing_expiration() {
    let err = ContractBuilder::new()
        .symbol("AAPL")
        .security_type(SecurityType::Option)
        .exchange("SMART")
        .currency("USD")
        .strike(150.0)
        .right(OptionRight::Call)
        .build()
        .unwrap_err();
    assert!(
        matches!(err, Error::InvalidArgument(ref msg) if msg == "Expiration date is required for options"),
        "got {err:?}"
    );
}

#[test]
fn contract_builder_build_futures_missing_contract_month() {
    let err = ContractBuilder::new()
        .symbol("ES")
        .security_type(SecurityType::Future)
        .exchange("CME")
        .currency("USD")
        .build()
        .unwrap_err();
    assert!(
        matches!(err, Error::InvalidArgument(ref msg) if msg == "Contract month is required for futures"),
        "got {err:?}"
    );
}

#[test]
fn contract_builder_build_futures_option_missing_contract_month() {
    // FuturesOption is checked as an option first, so it fails on missing strike price
    let err = ContractBuilder::new()
        .symbol("ES")
        .security_type(SecurityType::FuturesOption)
        .exchange("CME")
        .currency("USD")
        .build()
        .unwrap_err();
    assert!(
        matches!(err, Error::InvalidArgument(ref msg) if msg == "Strike price is required for options"),
        "got {err:?}"
    );
}

/// Same check as `OptionBuilder::build`: zero, negative, NaN and infinite strikes are rejected
/// when only the symbol identifies the contract.
#[test]
fn contract_builder_build_rejects_invalid_strike() {
    for strike in [-10.0, -0.01, -0.0, 0.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let err = ContractBuilder::new()
            .symbol("AAPL")
            .security_type(SecurityType::Option)
            .exchange("SMART")
            .currency("USD")
            .strike(strike)
            .right(OptionRight::Call)
            .last_trade_date_or_contract_month("20231215")
            .build()
            .unwrap_err();
        assert!(
            matches!(err, Error::Validation(ValidationError::InvalidPrice(price)) if price == strike || (price.is_nan() && strike.is_nan())),
            "{strike}: got {err:?}"
        );
    }
}

#[test]
fn contract_builder_combo_legs() {
    let combo_legs = vec![
        ComboLeg {
            contract_id: 12345,
            ratio: 1,
            action: LegAction::Buy,
            exchange: "SMART".to_string(),
            ..Default::default()
        },
        ComboLeg {
            contract_id: 67890,
            ratio: 1,
            action: LegAction::Sell,
            exchange: "SMART".to_string(),
            ..Default::default()
        },
    ];

    let contract = ContractBuilder::new()
        .symbol("SPREAD")
        .security_type(SecurityType::Spread)
        .combo_legs(combo_legs.clone())
        .build()
        .unwrap();

    assert_eq!(contract.combo_legs.len(), 2);
    assert_eq!(contract.combo_legs[0].contract_id, 12345);
    assert_eq!(contract.combo_legs[0].action, LegAction::Buy);
    assert_eq!(contract.combo_legs[1].contract_id, 67890);
    assert_eq!(contract.combo_legs[1].action, LegAction::Sell);
}

#[test]
fn contract_builder_delta_neutral_contract() {
    let delta_neutral = DeltaNeutralContract {
        contract_id: 12345,
        delta: 0.5,
        price: 100.0,
    };

    let contract = ContractBuilder::new()
        .symbol("AAPL")
        .security_type(SecurityType::Stock)
        .exchange("NASDAQ")
        .currency("USD")
        .delta_neutral_contract(delta_neutral.clone())
        .build()
        .unwrap();

    assert!(contract.delta_neutral_contract.is_some());
    let delta_neutral_result = contract.delta_neutral_contract.unwrap();
    assert_eq!(delta_neutral_result.contract_id, 12345);
    assert_eq!(delta_neutral_result.delta, 0.5);
    assert_eq!(delta_neutral_result.price, 100.0);
}

#[test]
fn contract_builder_chaining() {
    // Test that builder methods can be chained fluently
    let contract = ContractBuilder::new()
        .symbol("TSLA")
        .security_type(SecurityType::Stock)
        .exchange("NASDAQ")
        .currency("USD")
        .contract_id(76792991)
        .primary_exchange("NASDAQ")
        .local_symbol("TSLA")
        .trading_class("TSLA")
        .description("Tesla Inc.")
        .build()
        .unwrap();

    assert_eq!(contract.symbol, "TSLA");
    assert_eq!(contract.security_type, Some(SecurityType::Stock));
    assert_eq!(contract.exchange, "NASDAQ");
    assert_eq!(contract.currency, "USD");
    assert_eq!(contract.contract_id, 76792991);
    assert_eq!(contract.primary_exchange, "NASDAQ");
    assert_eq!(contract.local_symbol, "TSLA");
    assert_eq!(contract.trading_class, "TSLA");
    assert_eq!(contract.description, "Tesla Inc.");
}

const MISSING_TYPE: &str = "security_type is required unless contract_id or security_id identifies the contract";

/// TWS rejects a symbol or local-symbol lookup without a type (error 321), so `build` does.
#[test]
fn build_rejects_missing_security_type_without_contract_or_security_id() {
    for builder in [
        ContractBuilder::new().symbol("AAPL").exchange("SMART").currency("USD"),
        ContractBuilder::new().local_symbol("ESZ6").exchange("CME"),
        // 0 is the unset id, and a security id needs its scheme.
        ContractBuilder::new().symbol("AAPL").contract_id(0),
        ContractBuilder::new().symbol("AAPL").security_id("US0378331005"),
        ContractBuilder::new()
            .symbol("AAPL")
            .security_id_type(SecurityIdType::Isin)
            .security_id(""),
    ] {
        let err = builder.build().unwrap_err();
        assert!(matches!(err, Error::InvalidArgument(ref msg) if msg == MISSING_TYPE), "got {err:?}");
    }
}

/// TWS resolves a security id without a type or symbol (docs/wire-facts/contracts.md).
#[test]
fn security_id_only_build_sends_no_sec_type() {
    let contract = ContractBuilder::new()
        .security_id_type(SecurityIdType::Isin)
        .security_id("US0378331005")
        .build()
        .unwrap();

    let proto = crate::proto::encoders::encode_contract(&contract);
    assert_eq!(proto.sec_type, None);
    assert_eq!(proto.sec_id_type.as_deref(), Some("ISIN"));
    assert_eq!(proto.sec_id.as_deref(), Some("US0378331005"));
}

/// A lookup by contract id alone carries no security type to TWS; TWS resolves the
/// contract from the id (docs/wire-facts/contracts.md).
#[test]
fn contract_id_only_build_sends_no_sec_type() {
    let contract = ContractBuilder::new().contract_id(515416632).build().unwrap();

    let proto = crate::proto::encoders::encode_contract(&contract);
    assert_eq!(proto.con_id, Some(515416632));
    assert_eq!(proto.sec_type, None);
}

#[test]
fn contract_builder_defaults() {
    // Test that unset fields get proper defaults; the contract id lets the type go unset.
    let contract = ContractBuilder::new().contract_id(1).symbol("TEST").build().unwrap();

    assert_eq!(contract.contract_id, 1);
    assert_eq!(contract.symbol, "TEST");
    assert_eq!(contract.security_type, None);
    assert_eq!(contract.last_trade_date_or_contract_month, None);
    assert_eq!(contract.strike, None);
    assert_eq!(contract.right, None);
    assert_eq!(contract.multiplier, "");
    assert_eq!(contract.exchange, "");
    assert_eq!(contract.currency, "");
    assert_eq!(contract.local_symbol, "");
    assert_eq!(contract.primary_exchange, "");
    assert_eq!(contract.trading_class, "");
    assert!(!contract.include_expired);
    assert!(contract.security_id_type.is_none());
    assert_eq!(contract.security_id, "");
    assert_eq!(contract.combo_legs_description, "");
    assert!(contract.combo_legs.is_empty());
    assert!(contract.delta_neutral_contract.is_none());
    assert!(contract.last_trade_date.is_none());
    assert_eq!(contract.issuer_id, "");
    assert_eq!(contract.description, "");
}

/// Escape-hatch invariant: every `pub` field on `Contract` is settable on
/// `ContractBuilder`. The exhaustive destructure at the end of this test is
/// the compile-time guard — when `Contract` gains a new field, this test
/// fails to compile, forcing the developer to add a setter and wire it in
/// here before the workspace goes green again.
///
/// See #608 (v3 API ergonomics, §1) for the rationale.
#[test]
fn setter_parity_with_contract_fields() {
    let date = time::macros::date!(2024 - 12 - 20);

    let built = ContractBuilder::new()
        .contract_id(99)
        .symbol("X")
        .security_type(SecurityType::Stock)
        .last_trade_date_or_contract_month("20241220")
        .strike(150.0)
        .right(OptionRight::Call)
        .multiplier("100")
        .exchange("SMART")
        .currency("USD")
        .local_symbol("X-LOCAL")
        .primary_exchange("NASDAQ")
        .trading_class("NMS")
        .include_expired(true)
        .security_id_type(SecurityIdType::Cusip)
        .security_id("037833100")
        .combo_legs_description("desc")
        .combo_legs(vec![ComboLeg {
            contract_id: 1,
            ratio: 1,
            action: LegAction::Buy,
            exchange: "SMART".to_string(),
            ..Default::default()
        }])
        .delta_neutral_contract(DeltaNeutralContract {
            contract_id: 7,
            delta: 0.5,
            price: 100.0,
        })
        .last_trade_date(date)
        .issuer_id("issuer")
        .description("description")
        .build()
        .unwrap();

    // Exhaustive destructure — fails to compile if Contract gains a new
    // field. To resolve the compile error: add a setter on ContractBuilder,
    // wire it through build(), and call it above.
    let Contract {
        contract_id,
        symbol,
        security_type,
        last_trade_date_or_contract_month,
        strike,
        right,
        multiplier,
        exchange,
        currency,
        local_symbol,
        primary_exchange,
        trading_class,
        include_expired,
        security_id_type,
        security_id,
        combo_legs_description,
        combo_legs,
        delta_neutral_contract,
        last_trade_date,
        issuer_id,
        description,
    } = built;

    assert_eq!(contract_id, 99);
    assert_eq!(symbol, "X");
    assert_eq!(security_type, Some(SecurityType::Stock));
    assert_eq!(last_trade_date_or_contract_month, Some("20241220".parse().unwrap()));
    assert_eq!(strike, Some(150.0));
    assert_eq!(right, Some(OptionRight::Call));
    assert_eq!(multiplier, "100");
    assert_eq!(exchange, "SMART");
    assert_eq!(currency, "USD");
    assert_eq!(local_symbol, "X-LOCAL");
    assert_eq!(primary_exchange, "NASDAQ");
    assert_eq!(trading_class, "NMS");
    assert!(include_expired);
    assert_eq!(security_id_type, Some(SecurityIdType::Cusip));
    assert_eq!(security_id, "037833100");
    assert_eq!(combo_legs_description, "desc");
    assert_eq!(combo_legs.len(), 1);
    assert_eq!(combo_legs[0].contract_id, 1);
    assert_eq!(delta_neutral_contract.unwrap().contract_id, 7);
    assert_eq!(last_trade_date, Some(date));
    assert_eq!(issuer_id, "issuer");
    assert_eq!(description, "description");
}

/// With a contract id or local symbol the strike may stay unset, or be `0.0`, TWS's "unset":
/// both build `None` and send no strike. A negative or NaN strike is still rejected.
#[test]
fn contract_builder_build_unset_strike_with_identifier() {
    let by_id = ContractBuilder::new()
        .contract_id(896736796)
        .security_type(SecurityType::FuturesOption)
        .right(OptionRight::Call)
        .last_trade_date_or_contract_month("202612");
    assert_eq!(by_id.clone().build().unwrap().strike, None);

    let by_local_symbol = ContractBuilder::new()
        .symbol("AAPL")
        .security_type(SecurityType::Option)
        .exchange("SMART")
        .currency("USD")
        .local_symbol("AAPL  261218C00250000")
        .right(OptionRight::Call)
        .last_trade_date_or_contract_month("20261218");
    assert_eq!(by_local_symbol.clone().build().unwrap().strike, None);

    for builder in [by_id.clone(), by_local_symbol.clone()] {
        let contract = builder.strike(0.0).build().expect("zero strike beside an identifier");
        assert_eq!(contract.strike, None);
        assert_eq!(crate::proto::encoders::encode_contract(&contract).strike, None);
    }

    for strike in [-1.0, f64::NAN] {
        for builder in [by_id.clone(), by_local_symbol.clone()] {
            match builder.strike(strike).build().unwrap_err() {
                Error::Validation(ValidationError::InvalidPrice(price)) => {
                    assert!(price == strike || (price.is_nan() && strike.is_nan()), "{strike}: got {price}")
                }
                other => panic!("strike {strike}: got {other:?}"),
            }
        }
    }
    assert_eq!(by_id.strike(450.0).build().unwrap().strike, Some(450.0));
}

/// A contract id or local symbol names one contract: TWS resolves a future without a month,
/// and an option or futures option without a strike, right or expiry
/// (docs/wire-facts/contracts.md).
#[test]
fn identified_contract_builds_without_expiry_strike_or_right() {
    let builders = [
        ContractBuilder::new()
            .local_symbol("ESZ6")
            .security_type(SecurityType::Future)
            .exchange("CME"),
        ContractBuilder::new().contract_id(515416632).security_type(SecurityType::Future),
        ContractBuilder::new()
            .local_symbol("SPY   270115C00580000")
            .security_type(SecurityType::Option)
            .exchange("SMART"),
        ContractBuilder::new()
            .local_symbol("ESZ6 C7000")
            .security_type(SecurityType::FuturesOption)
            .exchange("CME"),
        ContractBuilder::new().contract_id(896736796).security_type(SecurityType::FuturesOption),
    ];
    for builder in builders {
        let contract = builder.clone().build().unwrap_or_else(|err| panic!("{builder:?}: {err:?}"));
        assert_eq!(contract.last_trade_date_or_contract_month, None);
        assert_eq!(contract.strike, None);
        assert_eq!(contract.right, None);

        let proto = crate::proto::encoders::encode_contract(&contract);
        assert_eq!(proto.last_trade_date_or_contract_month, None);
        assert_eq!(proto.strike, None);
        assert_eq!(proto.right, None);
    }
}

/// An identified option still rejects a strike that is set and invalid.
#[test]
fn identified_option_rejects_invalid_strike() {
    let err = ContractBuilder::new()
        .local_symbol("SPY   270115C00580000")
        .security_type(SecurityType::Option)
        .strike(-1.0)
        .build()
        .unwrap_err();
    assert!(
        matches!(err, Error::Validation(ValidationError::InvalidPrice(price)) if price == -1.0),
        "got {err:?}"
    );
}

/// A symbol, or the unset contract id 0, doesn't name one contract: the requirements stay.
#[test]
fn unidentified_contract_keeps_expiry_strike_and_right_requirements() {
    let future = ContractBuilder::new().symbol("ES").security_type(SecurityType::Future).contract_id(0);
    assert!(matches!(future.build(), Err(Error::InvalidArgument(msg)) if msg == "Contract month is required for futures"));

    let option = ContractBuilder::new().symbol("SPY").security_type(SecurityType::Option).local_symbol("");
    assert!(matches!(option.build(), Err(Error::InvalidArgument(msg)) if msg == "Strike price is required for options"));
}

#[test]
fn build_parses_last_trade_date_or_contract_month() {
    let future = |text: &str| {
        ContractBuilder::new()
            .symbol("ES")
            .security_type(SecurityType::Future)
            .exchange("CME")
            .currency("USD")
            .last_trade_date_or_contract_month(text)
            .build()
    };
    assert_eq!(
        future("202612").unwrap().last_trade_date_or_contract_month,
        Some(Expiry::Month(ContractMonth::new(2026, 12).unwrap()))
    );
    assert_eq!(
        future("20261218").unwrap().last_trade_date_or_contract_month,
        Some(Expiry::Date(ExpirationDate::new(2026, 12, 18).unwrap()))
    );
    for bad in ["2026-12", "202613", "20261218 08:30:00 US/Central"] {
        assert!(
            matches!(future(bad), Err(Error::Validation(ValidationError::InvalidDate { ref value, .. })) if value == bad),
            "{bad:?}"
        );
    }
    // Empty is unset, as in 5.x: a future reports the missing month, a stock builds.
    assert!(matches!(future(""), Err(Error::InvalidArgument(msg)) if msg.contains("Contract month is required")));
    let stock = ContractBuilder::new()
        .symbol("AAPL")
        .security_type(SecurityType::Stock)
        .exchange("SMART")
        .currency("USD")
        .last_trade_date_or_contract_month("")
        .build()
        .unwrap();
    assert_eq!(stock.last_trade_date_or_contract_month, None);
}

#[test]
fn expiry_sets_typed_value() {
    let contract = ContractBuilder::new()
        .symbol("ES")
        .security_type(SecurityType::Future)
        .exchange("CME")
        .currency("USD")
        .expiry(ContractMonth::new(2026, 12).unwrap())
        .build()
        .unwrap();
    assert_eq!(
        contract.last_trade_date_or_contract_month,
        Some(Expiry::Month(ContractMonth::new(2026, 12).unwrap()))
    );
}

#[test]
fn contract_id_takes_a_typed_or_raw_id() {
    use crate::contracts::ContractId;

    let typed = ContractBuilder::new().contract_id(ContractId(265598)).exchange("SMART").build().unwrap();
    let raw = ContractBuilder::new().contract_id(265598).exchange("SMART").build().unwrap();
    assert_eq!(typed.contract_id, 265598);
    assert_eq!(typed, raw);
}
