use super::*;
use crate::builder::ValidationError;
use crate::contracts::{Contract, Currency, Exchange, SecurityType, Symbol};

#[test]
fn stock_builder_basic() {
    let stock = Contract::stock("AAPL").build();
    assert_eq!(stock.symbol, Symbol::from("AAPL"));
    assert_eq!(stock.security_type, Some(SecurityType::Stock));
    assert_eq!(stock.exchange, Exchange::from("SMART"));
    assert_eq!(stock.currency, Currency::from("USD"));
}

#[test]
fn stock_builder_customization() {
    let stock = Contract::stock("7203")
        .on_exchange("TSEJ")
        .in_currency("JPY")
        .primary("TSEJ")
        .trading_class("TOPIX")
        .build();

    assert_eq!(stock.symbol, Symbol::from("7203"));
    assert_eq!(stock.exchange, Exchange::from("TSEJ"));
    assert_eq!(stock.currency, Currency::from("JPY"));
    assert_eq!(stock.primary_exchange, Exchange::from("TSEJ"));
    assert_eq!(stock.trading_class, "TOPIX");
}

#[test]
fn call_option_builder() {
    let call = Contract::call("AAPL").strike(150.0).expires_on(2024, 12, 20).build().unwrap();

    assert_eq!(call.symbol, Symbol::from("AAPL"));
    assert_eq!(call.security_type, Some(SecurityType::Option));
    assert_eq!(call.strike, Some(150.0));
    assert_eq!(call.right, Some(OptionRight::Call));
    assert_eq!(call.last_trade_date_or_contract_month, Some("20241220".parse().unwrap()));
    assert_eq!(call.multiplier, Some(100.0));
}

#[test]
fn put_option_builder() {
    let put = Contract::put("SPY")
        .strike(450.0)
        .expires(ExpirationDate::new(2024, 3, 15).unwrap())
        .on_exchange("CBOE")
        .in_currency("USD")
        .primary("CBOE")
        .trading_class("SPXW")
        .multiplier(100)
        .build()
        .unwrap();

    assert_eq!(put.symbol, Symbol::from("SPY"));
    assert_eq!(put.security_type, Some(SecurityType::Option));
    assert_eq!(put.strike, Some(450.0));
    assert_eq!(put.right, Some(OptionRight::Put));
    assert_eq!(put.last_trade_date_or_contract_month, Some("20240315".parse().unwrap()));
    assert_eq!(put.exchange, Exchange::from("CBOE"));
    assert_eq!(put.multiplier, Some(100.0));
    assert_eq!(put.primary_exchange, Exchange::from("CBOE"));
    assert_eq!(put.trading_class, "SPXW");
}

#[test]
fn invalid_strike_price() {
    let result = Strike::new(-10.0);
    assert!(result.is_err());
    assert_eq!(result.unwrap_err(), ValidationError::InvalidPrice(-10.0));

    let result = Strike::new(0.0);
    assert!(result.is_err());

    let result = Strike::new(100.0);
    assert!(result.is_ok());
    assert_eq!(result.unwrap().value(), 100.0);
}

/// `expires_on()` takes any components; `build()` rejects a date that is not on the calendar.
#[test]
fn option_build_rejects_invalid_expires_on() {
    let result = Contract::call("AAPL").strike(150.0).expires_on(2026, 2, 30).build();
    assert!(
        matches!(result, Err(ValidationError::InvalidDate { ref value, .. }) if value == "2026-02-30"),
        "got {result:?}"
    );

    let contract = Contract::put("AAPL").strike(150.0).expires_on(2024, 2, 29).build().unwrap();
    assert_eq!(
        contract.last_trade_date_or_contract_month,
        Some(Expiry::Date(ExpirationDate::new(2024, 2, 29).unwrap()))
    );
}

/// `strike()` takes any `f64`; `build()` rejects one that is not positive and finite.
#[test]
fn option_build_rejects_invalid_strike() {
    let cases = [
        ("zero", 0.0),
        ("negative", -10.0),
        ("nan", f64::NAN),
        ("infinite", f64::INFINITY),
        ("negative infinite", f64::NEG_INFINITY),
    ];
    for (label, strike) in cases {
        for builder in [Contract::call("AAPL"), Contract::put("AAPL")] {
            let result = builder.strike(strike).expires_on(2024, 12, 20).build();
            match result {
                Err(ValidationError::InvalidPrice(price)) => {
                    assert!(price == strike || (price.is_nan() && strike.is_nan()), "{label}: {price}")
                }
                other => panic!("{label}: expected InvalidPrice, got {other:?}"),
            }
        }
    }
}

#[test]
fn futures_builder_with_manual_expiry() {
    let futures = Contract::futures("ES")
        .expires_in(ContractMonth::new(2024, 3).unwrap())
        .on_exchange("CME")
        .in_currency("USD")
        .multiplier(50)
        .build();

    assert_eq!(futures.symbol, Symbol::from("ES"));
    assert_eq!(futures.security_type, Some(SecurityType::Future));
    assert_eq!(futures.last_trade_date_or_contract_month, Some("202403".parse().unwrap()));
    assert_eq!(futures.exchange, Exchange::from("CME"));
    assert_eq!(futures.currency, Currency::from("USD"));
    assert_eq!(futures.multiplier, Some(50.0));
}

#[test]
fn futures_builder_any_month() {
    // Open query: month-less futures for an enumerate-all contract_details lookup.
    // Setters applied *before* .any_month() (on the Missing state).
    let query = Contract::futures("ES").on_exchange("NYMEX").in_currency("EUR").any_month().build();

    assert_eq!(query.symbol, Symbol::from("ES"));
    assert_eq!(query.security_type, Some(SecurityType::Future));
    assert_eq!(query.last_trade_date_or_contract_month, None);
    assert_eq!(query.exchange, Exchange::from("NYMEX"));
    assert_eq!(query.currency, Currency::from("EUR"));
    assert_eq!(query.multiplier, None);

    // Defaults are copied through .any_month() when no setters are applied.
    let defaults = Contract::futures("ES").any_month().build();
    assert_eq!(defaults.last_trade_date_or_contract_month, None);
    assert_eq!(defaults.exchange, Exchange::from("CME"));
    assert_eq!(defaults.currency, Currency::from("USD"));

    // Setters also compose *after* .any_month() (on the AnyMonth state).
    let with_multiplier = Contract::futures("ES").any_month().multiplier(50).build();
    assert_eq!(with_multiplier.last_trade_date_or_contract_month, None);
    assert_eq!(with_multiplier.multiplier, Some(50.0));
}

#[test]
fn futures_multiplier() {
    // Default: no multiplier set
    let es = Contract::futures("ES").expires_in(ContractMonth::new(2024, 3).unwrap()).build();
    assert_eq!(es.multiplier, None);

    let nq = Contract::futures("NQ").expires_in(ContractMonth::new(2024, 3).unwrap()).build();
    assert_eq!(nq.multiplier, None);

    // Explicit multiplier is used when specified
    let custom = Contract::futures("ES")
        .expires_in(ContractMonth::new(2024, 3).unwrap())
        .multiplier(50)
        .build();
    assert_eq!(custom.multiplier, Some(50.0));

    let cl = Contract::futures("CL")
        .expires_in(ContractMonth::new(2024, 3).unwrap())
        .multiplier(1000)
        .build();
    assert_eq!(cl.multiplier, Some(1000.0));
}

#[test]
fn continuous_futures_builder() {
    let es = Contract::continuous_futures("ES")
        .on_exchange("CME")
        .multiplier(50)
        .in_currency("USD")
        .build();

    assert_eq!(es.symbol, Symbol::from("ES"));
    assert_eq!(es.security_type, Some(SecurityType::ContinuousFuture));
    assert_eq!(es.exchange, Exchange::from("CME"));
    assert_eq!(es.currency, Currency::from("USD"));
    assert_eq!(es.multiplier, Some(50.0));
}

#[test]
fn continuous_futures_multiplier() {
    // Default: no multiplier set
    let es = Contract::continuous_futures("ES").on_exchange("CME").build();
    assert_eq!(es.multiplier, None);

    let nq = Contract::continuous_futures("NQ").on_exchange("CME").build();
    assert_eq!(nq.multiplier, None);

    // Explicit multiplier is used when specified
    let custom = Contract::continuous_futures("ES").on_exchange("CME").multiplier(50).build();
    assert_eq!(custom.multiplier, Some(50.0));

    let cl = Contract::continuous_futures("CL").on_exchange("CME").multiplier(1000).build();
    assert_eq!(cl.multiplier, Some(1000.0));
}

#[test]
fn forex_builder() {
    let forex = Contract::forex("EUR", "USD").on_exchange("IDEALPRO").build();

    assert_eq!(forex.symbol, Symbol::from("EUR"));
    assert_eq!(forex.security_type, Some(SecurityType::ForexPair));
    assert_eq!(forex.exchange, Exchange::from("IDEALPRO"));
    assert_eq!(forex.currency, Currency::from("USD"));
}

#[test]
fn crypto_builder() {
    let btc = Contract::crypto("BTC").on_exchange("PAXOS").in_currency("USD").build();

    assert_eq!(btc.symbol, Symbol::from("BTC"));
    assert_eq!(btc.security_type, Some(SecurityType::Crypto));
    assert_eq!(btc.exchange, Exchange::from("PAXOS"));
    assert_eq!(btc.currency, Currency::from("USD"));
}

/// (case, built contract, expected exchange, expected currency)
type IndexCase = (&'static str, Contract, &'static str, &'static str);

#[test]
fn index_builder() {
    let cases: Vec<IndexCase> = vec![
        ("exchange only", Contract::index("SPX").on_exchange("CBOE").build(), "CBOE", ""),
        (
            "exchange and currency",
            Contract::index("SPX").on_exchange("EUREX").in_currency("EUR").build(),
            "EUREX",
            "EUR",
        ),
        (
            "currency before exchange",
            Contract::index("SPX").in_currency("EUR").on_exchange("EUREX").build(),
            "EUREX",
            "EUR",
        ),
        (
            "second on_exchange replaces the first",
            Contract::index("SPX").on_exchange("CBOE").on_exchange("NASDAQ").build(),
            "NASDAQ",
            "",
        ),
        (
            "IndexBuilder::new",
            IndexBuilder::new(String::from("SPX")).on_exchange("CBOE").build(),
            "CBOE",
            "",
        ),
    ];

    for (case, contract, exchange, currency) in cases {
        assert_eq!(contract.symbol, Symbol::from("SPX"), "{case}: symbol");
        assert_eq!(contract.security_type, Some(SecurityType::Index), "{case}: security_type");
        assert_eq!(contract.exchange, Exchange::from(exchange), "{case}: exchange");
        assert_eq!(contract.currency, Currency::from(currency), "{case}: currency");
    }
}

#[test]
fn spread_builder_long_calendar() {
    let spread = Contract::spread("AAPL")
        .long_calendar(12345, 67890)
        .in_currency("USD")
        .on_exchange("SMART")
        .build()
        .unwrap();

    assert_eq!(spread.security_type, Some(SecurityType::Spread));
    assert_eq!(spread.combo_legs.len(), 2);
    assert_eq!(spread.combo_legs[0].contract_id, 12345);
    assert_eq!(spread.combo_legs[0].action, LegAction::Sell);
    assert_eq!(spread.combo_legs[0].ratio, 1);
    assert_eq!(spread.combo_legs[1].contract_id, 67890);
    assert_eq!(spread.combo_legs[1].action, LegAction::Buy);
    assert_eq!(spread.combo_legs[1].ratio, 1);
    assert_eq!(spread.currency, Currency::from("USD"));
    assert_eq!(spread.exchange, Exchange::from("SMART"));
}

#[test]
fn spread_builder_short_calendar() {
    let spread = Contract::spread("AAPL").short_calendar(12345, 67890).build().unwrap();

    assert_eq!(spread.combo_legs.len(), 2);
    assert_eq!(spread.combo_legs[0].contract_id, 12345);
    assert_eq!(spread.combo_legs[0].action, LegAction::Buy);
    assert_eq!(spread.combo_legs[0].ratio, 1);
    assert_eq!(spread.combo_legs[1].contract_id, 67890);
    assert_eq!(spread.combo_legs[1].action, LegAction::Sell);
    assert_eq!(spread.combo_legs[1].ratio, 1);
}

#[test]
fn spread_builder_vertical() {
    let spread = Contract::spread("AAPL").vertical(11111, 22222).build().unwrap();

    assert_eq!(spread.security_type, Some(SecurityType::Spread));
    assert_eq!(spread.combo_legs.len(), 2);
    assert_eq!(spread.combo_legs[0].contract_id, 11111);
    assert_eq!(spread.combo_legs[0].action, LegAction::Buy);
    assert_eq!(spread.combo_legs[1].contract_id, 22222);
    assert_eq!(spread.combo_legs[1].action, LegAction::Sell);
}

#[test]
fn spread_builder_custom_legs() {
    let spread = Contract::spread("AAPL")
        .add_leg(10001, LegAction::Buy)
        .ratio(2)
        .on_exchange("CBOE")
        .done()
        .add_leg(10002, LegAction::Sell)
        .ratio(3)
        .done()
        .add_leg(10003, LegAction::Buy)
        .ratio(1)
        .done()
        .build()
        .unwrap();

    assert_eq!(spread.security_type, Some(SecurityType::Spread));
    assert_eq!(spread.combo_legs.len(), 3);

    assert_eq!(spread.combo_legs[0].contract_id, 10001);
    assert_eq!(spread.combo_legs[0].action, LegAction::Buy);
    assert_eq!(spread.combo_legs[0].ratio, 2);
    assert_eq!(spread.combo_legs[0].exchange, "CBOE");

    assert_eq!(spread.combo_legs[1].contract_id, 10002);
    assert_eq!(spread.combo_legs[1].action, LegAction::Sell);
    assert_eq!(spread.combo_legs[1].ratio, 3);

    assert_eq!(spread.combo_legs[2].contract_id, 10003);
    assert_eq!(spread.combo_legs[2].action, LegAction::Buy);
    assert_eq!(spread.combo_legs[2].ratio, 1);
}

#[test]
fn spread_builder_carries_symbol() {
    let spread = Contract::spread("AAPL").vertical(100, 105).build().unwrap();

    assert_eq!(spread.symbol, Symbol::from("AAPL"));
}

/// TWS rejects a combo without a symbol (321), so `build` does too (#1131).
#[test]
fn spread_builder_rejects_empty_symbol() {
    let err = Contract::spread("").vertical(100, 105).build().unwrap_err();
    assert!(
        matches!(err, ValidationError::InvalidField { field: "Contract::symbol", ref value, .. } if value.is_empty()),
        "got {err:?}"
    );
}

#[test]
fn exchange_display() {
    assert_eq!(Exchange("SMART".to_string()).to_string(), "SMART");
    assert_eq!(Exchange("NASDAQ".to_string()).to_string(), "NASDAQ");
    assert_eq!(Exchange("CBOE".to_string()).to_string(), "CBOE");
    assert_eq!(Exchange("TEST".to_string()).to_string(), "TEST");
}

#[test]
fn currency_display() {
    assert_eq!(Currency("USD".to_string()).to_string(), "USD");
    assert_eq!(Currency("EUR".to_string()).to_string(), "EUR");
    assert_eq!(Currency("JPY".to_string()).to_string(), "JPY");
    assert_eq!(Currency("XXX".to_string()).to_string(), "XXX");
}

#[test]
fn action_display() {
    assert_eq!(LegAction::Buy.to_string(), "BUY");
    assert_eq!(LegAction::Sell.to_string(), "SELL");
}

#[test]
fn symbol_conversion() {
    let symbol = Symbol::new("AAPL");
    assert_eq!(symbol.as_str(), "AAPL");
    assert_eq!(symbol.to_string(), "AAPL");

    let symbol: Symbol = "MSFT".into();
    assert_eq!(symbol.as_str(), "MSFT");

    let symbol: Symbol = Symbol("TSLA".to_string());
    assert_eq!(symbol.as_str(), "TSLA");
}

#[test]
fn expiration_date_formatting() {
    let date = ExpirationDate::new(2024, 12, 20).unwrap();
    assert_eq!(date.to_string(), "20241220");

    let date = ExpirationDate::new(2025, 1, 5).unwrap();
    assert_eq!(date.to_string(), "20250105");
}

#[test]
fn contract_month_formatting() {
    let month = ContractMonth::new(2024, 3).unwrap();
    assert_eq!(month.to_string(), "202403");

    let month = ContractMonth::new(2025, 12).unwrap();
    assert_eq!(month.to_string(), "202512");
}

#[test]
fn default_implementations() {
    assert_eq!(Exchange::default().as_str(), "SMART");
    assert_eq!(Currency::default().as_str(), "USD");
}

#[test]
fn spread_builder_new_defaults_to_usd_on_smart() {
    let spread = SpreadBuilder::new("AAPL");
    assert!(spread.legs.is_empty());
    assert_eq!(spread.symbol, Some(Symbol::from("AAPL")));
    assert_eq!(spread.currency, None, "USD is applied in build unless a leg has a currency");
    assert_eq!(spread.exchange.as_str(), "SMART");
}

/// `(contract_id, action, ratio)` per combo leg, in order.
type Legs = Vec<(i32, LegAction, i32)>;

fn leg_tuples(spread: &Contract) -> Legs {
    spread.combo_legs.iter().map(|l| (l.contract_id, l.action, l.ratio)).collect()
}

#[test]
fn spread_presets_set_legs() {
    type Preset = fn(SpreadBuilder) -> SpreadBuilder<HasLegs>;
    let cases: [(&str, Preset, Legs); 6] = [
        (
            "straddle",
            |s| s.straddle(100, 101),
            vec![(100, LegAction::Buy, 1), (101, LegAction::Buy, 1)],
        ),
        (
            "strangle",
            |s| s.strangle(110, 90),
            vec![(110, LegAction::Buy, 1), (90, LegAction::Buy, 1)],
        ),
        (
            "butterfly",
            |s| {
                s.butterfly(ButterflyLegs {
                    lower: 100,
                    middle: 105,
                    upper: 110,
                })
            },
            vec![(100, LegAction::Buy, 1), (105, LegAction::Sell, 2), (110, LegAction::Buy, 1)],
        ),
        (
            "iron_condor",
            |s| {
                s.iron_condor(IronCondorLegs {
                    long_put: 100,
                    short_put: 105,
                    short_call: 110,
                    long_call: 115,
                })
            },
            // Long call before short call: the leg order of two chained `vertical`s,
            // not the struct's field order.
            vec![
                (100, LegAction::Buy, 1),
                (105, LegAction::Sell, 1),
                (115, LegAction::Buy, 1),
                (110, LegAction::Sell, 1),
            ],
        ),
        (
            "collar",
            |s| {
                s.collar(CollarLegs {
                    stock: 265598,
                    put: 100,
                    call: 101,
                    shares_per_contract: 100,
                })
            },
            vec![(265598, LegAction::Buy, 100), (100, LegAction::Buy, 1), (101, LegAction::Sell, 1)],
        ),
        // A non-100 deliverable flows through to the stock leg's ratio.
        (
            "collar_mini",
            |s| {
                s.collar(CollarLegs {
                    stock: 76792991,
                    put: 200,
                    call: 201,
                    shares_per_contract: 10,
                })
            },
            vec![(76792991, LegAction::Buy, 10), (200, LegAction::Buy, 1), (201, LegAction::Sell, 1)],
        ),
    ];

    for (name, preset, expected) in cases {
        let spread = preset(Contract::spread("AAPL")).build().unwrap();
        assert_eq!(spread.security_type, Some(SecurityType::Spread), "{name}");
        assert_eq!(leg_tuples(&spread), expected, "{name}");
    }
}

#[test]
fn spread_builder_accepts_contract_id() {
    use crate::contracts::ContractId;

    let spread = Contract::spread("AAPL")
        .vertical(ContractId(11111), ContractId(22222))
        .long_calendar(ContractId(33333), 44444)
        .add_leg(ContractId(55555), LegAction::Buy)
        .done()
        .straddle(ContractId(66666), 77777)
        .strangle(ContractId(88888), 99999)
        .build()
        .unwrap();

    let ids: Vec<i32> = spread.combo_legs.iter().map(|l| l.contract_id).collect();
    assert_eq!(ids, vec![11111, 22222, 33333, 44444, 55555, 66666, 77777, 88888, 99999]);
}

#[test]
fn option_convenience_date_methods() {
    // Test expires_weekly - should set next Friday
    let weekly_option = Contract::call("SPY").strike(450.0).expires_weekly().build().unwrap();

    // Weekly expiration should be set
    // Should be a Friday date in format YYYYMMDD
    assert!(matches!(weekly_option.last_trade_date_or_contract_month, Some(Expiry::Date(_))));

    // Test expires_monthly - should set third Friday of month
    let monthly_option = Contract::put("AAPL").strike(150.0).expires_monthly().build().unwrap();

    // Monthly expiration should be set
    assert!(matches!(monthly_option.last_trade_date_or_contract_month, Some(Expiry::Date(_))));

    // Test next_quarter for futures
    let next_quarter_future = Contract::futures("ES").next_quarter().build();

    // Next quarter should be set
    assert!(matches!(next_quarter_future.last_trade_date_or_contract_month, Some(Expiry::Month(_))));
}

#[test]
fn multiplier_keeps_the_value() {
    let month = ContractMonth::new(2026, 12).unwrap();
    let expiry = ExpirationDate::new(2026, 12, 24).unwrap();
    // MBT / MET list 0.1 (docs/wire-facts/contracts.md); the value reaches the
    // proto double unchanged.
    for value in [0.1, 0.01, 2.5, 50.0, 1000.0] {
        let futures = Contract::futures("MBT").multiplier(value).expires_in(month).build();
        assert_eq!(futures.multiplier, Some(value));
        assert_eq!(crate::proto::encoders::encode_contract(&futures).multiplier, Some(value));
        assert_eq!(Contract::futures("MBT").multiplier(value).any_month().build().multiplier, Some(value));
        assert_eq!(Contract::continuous_futures("MBT").multiplier(value).build().multiplier, Some(value));
        let option = Contract::call("MBT").strike(100_000.0).expires(expiry).multiplier(value).build().unwrap();
        assert_eq!(option.multiplier, Some(value));
    }
    // An integer still works, as with the old u32 parameter.
    assert_eq!(Contract::continuous_futures("ES").multiplier(50u32).build().multiplier, Some(50.0));
}

#[test]
fn option_build_rejects_non_positive_or_non_finite_multiplier() {
    let expiry = ExpirationDate::new(2026, 12, 24).unwrap();
    for multiplier in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        let err = Contract::call("MBT")
            .strike(100_000.0)
            .expires(expiry)
            .multiplier(multiplier)
            .build()
            .unwrap_err();
        assert!(
            matches!(
                &err,
                ValidationError::InvalidField {
                    field: "Contract::multiplier",
                    ..
                }
            ),
            "multiplier {multiplier}: {err:?}"
        );
    }
}

/// Leg contract as `contract_details` returns it.
fn leg_contract(contract_id: i32, symbol: &str, security_type: SecurityType, exchange: &str, currency: &str) -> Contract {
    Contract {
        contract_id,
        symbol: symbol.into(),
        security_type: Some(security_type),
        exchange: exchange.into(),
        currency: currency.into(),
        ..Default::default()
    }
}

#[test]
fn spread_from_legs_takes_symbol_currency_and_futures_exchange_from_legs() {
    let es_near = leg_contract(515416632, "ES", SecurityType::Future, "CME", "USD");
    let es_far = leg_contract(649180684, "ES", SecurityType::Future, "CME", "USD");
    let ibm_call = leg_contract(30, "IBM", SecurityType::Option, "SMART", "USD");
    let aapl_call = leg_contract(40, "AAPL", SecurityType::Option, "CBOE", "USD");
    let sap_call = leg_contract(50, "SAP", SecurityType::Option, "EUREX", "EUR");
    let stock = leg_contract(60, "AAPL", SecurityType::Stock, "NASDAQ", "");
    let blank = leg_contract(70, "", SecurityType::Option, "", "");

    struct Case {
        name: &'static str,
        builder: SpreadBuilder<HasLegs>,
        symbol: &'static str,
        currency: &'static str,
        leg_exchanges: [&'static str; 2],
    }
    let cases = [
        Case {
            name: "futures calendar keeps the legs' exchange",
            builder: Contract::spread_from_legs()
                .leg(&es_near, LegAction::Sell)
                .done()
                .leg(&es_far, LegAction::Buy)
                .done(),
            symbol: "ES",
            currency: "USD",
            leg_exchanges: ["CME", "CME"],
        },
        Case {
            name: "two underlyings sort bytewise, option exchanges dropped",
            builder: Contract::spread_from_legs()
                .leg(&ibm_call, LegAction::Buy)
                .done()
                .leg(&aapl_call, LegAction::Sell)
                .done(),
            symbol: "AAPL,IBM",
            currency: "USD",
            leg_exchanges: ["", ""],
        },
        Case {
            name: "currency from the leg",
            builder: Contract::spread_from_legs()
                .leg(&sap_call, LegAction::Buy)
                .done()
                .add_leg(51, LegAction::Sell)
                .done(),
            symbol: "SAP",
            currency: "EUR",
            leg_exchanges: ["", ""],
        },
        Case {
            name: "first leg without currency falls through to the next",
            builder: Contract::spread_from_legs()
                .leg(&stock, LegAction::Buy)
                .done()
                .leg(&aapl_call, LegAction::Sell)
                .done(),
            symbol: "AAPL",
            currency: "USD",
            leg_exchanges: ["", ""],
        },
        Case {
            name: "in_currency overrides the legs",
            builder: Contract::spread_from_legs()
                .in_currency("CAD")
                .leg(&sap_call, LegAction::Buy)
                .done()
                .leg(&ibm_call, LegAction::Sell)
                .done(),
            symbol: "IBM,SAP",
            currency: "CAD",
            leg_exchanges: ["", ""],
        },
        Case {
            // TWS accepts any one leg's symbol for legs on several underlyings.
            name: "explicit symbol wins over the legs",
            builder: Contract::spread("AAPL")
                .leg(&ibm_call, LegAction::Buy)
                .done()
                .leg(&aapl_call, LegAction::Sell)
                .on_exchange("CBOE")
                .done(),
            symbol: "AAPL",
            currency: "USD",
            leg_exchanges: ["", "CBOE"],
        },
        Case {
            name: "blank leg fields add nothing",
            builder: Contract::spread_from_legs()
                .leg(&blank, LegAction::Buy)
                .done()
                .leg(&ibm_call, LegAction::Sell)
                .done(),
            symbol: "IBM",
            currency: "USD",
            leg_exchanges: ["", ""],
        },
    ];

    for case in cases {
        let spread = case.builder.build().unwrap_or_else(|e| panic!("{}: {e}", case.name));
        assert_eq!(spread.symbol.as_str(), case.symbol, "{}", case.name);
        assert_eq!(spread.currency.as_str(), case.currency, "{}", case.name);
        assert_eq!(spread.exchange.as_str(), "SMART", "{}", case.name);
        let exchanges: Vec<&str> = spread.combo_legs.iter().map(|l| l.exchange.as_str()).collect();
        assert_eq!(exchanges, case.leg_exchanges, "{}", case.name);
    }
}

#[test]
fn spread_from_legs_keeps_leg_ids_actions_and_ratios() {
    let near = leg_contract(515416632, "ES", SecurityType::Future, "CME", "USD");
    let far = leg_contract(649180684, "ES", SecurityType::Future, "CME", "USD");

    let spread = Contract::spread_from_legs()
        .leg(&far, LegAction::Buy)
        .ratio(2)
        .done()
        .leg(&near, LegAction::SellShort)
        .ratio(3)
        .done()
        .build()
        .unwrap();

    assert_eq!(spread.security_type, Some(SecurityType::Spread));
    assert_eq!(
        leg_tuples(&spread),
        vec![(649180684, LegAction::Buy, 2), (515416632, LegAction::SellShort, 3)]
    );
}

#[test]
fn spread_with_empty_symbol_does_not_derive_from_legs() {
    let leg = leg_contract(30, "IBM", SecurityType::Option, "SMART", "USD");
    let err = Contract::spread("")
        .leg(&leg, LegAction::Buy)
        .done()
        .add_leg(31, LegAction::Sell)
        .done()
        .build()
        .unwrap_err();
    assert!(
        matches!(
            err,
            ValidationError::InvalidField {
                field: "Contract::symbol",
                ..
            }
        ),
        "got {err:?}"
    );
}

#[test]
fn spread_from_legs_without_leg_symbols_rejects_empty_symbol() {
    let err = Contract::spread_from_legs().vertical(100, 105).build().unwrap_err();
    assert!(
        matches!(
            err,
            ValidationError::InvalidField {
                field: "Contract::symbol",
                ..
            }
        ),
        "got {err:?}"
    );
}

/// TWS rejects these with 321 or leaves them unanswered (`docs/wire-facts/orders.md#combo-bag-orders`),
/// so `build` rejects them.
#[test]
fn spread_build_rejects_legs_tws_rejects() {
    fn legs(legs: &[(i32, i32)]) -> Result<Contract, ValidationError> {
        let (&(first_id, first_ratio), rest) = legs.split_first().expect("at least one leg");
        let mut spread = Contract::spread("AAPL").add_leg(first_id, LegAction::Buy).ratio(first_ratio).done();
        for &(id, ratio) in rest {
            spread = spread.add_leg(id, LegAction::Sell).ratio(ratio).done();
        }
        spread.build()
    }
    /// `(contract_id, ratio)` per leg.
    type Ratios = &'static [(i32, i32)];
    // `Some(field)`: InvalidField on that field; `None`: InvalidCombination.
    let cases: [(&str, Ratios, Option<&str>); 10] = [
        ("zero ratio", &[(100, 1), (105, 0)], Some("ComboLeg::ratio")),
        ("negative ratio", &[(100, 1), (105, -1)], Some("ComboLeg::ratio")),
        ("zero contract id", &[(100, 1), (0, 1)], Some("ComboLeg::contract_id")),
        ("negative contract id", &[(-5, 1), (105, 1)], Some("ComboLeg::contract_id")),
        ("2:2", &[(100, 2), (105, 2)], None),
        ("2:4", &[(100, 2), (105, 4)], None),
        ("single leg at 3", &[(100, 3)], None),
        ("single leg at 1", &[(100, 1)], None),
        ("same leg twice", &[(100, 1), (100, 1)], None),
        ("repeated leg among others", &[(100, 1), (105, 1), (100, 1)], None),
    ];
    for (name, case, expected) in cases {
        let err = legs(case).expect_err(name);
        let matched = match expected {
            Some(name) => matches!(err, ValidationError::InvalidField { field, .. } if field == name),
            None => matches!(err, ValidationError::InvalidCombination(_)),
        };
        assert!(matched, "{name}: {err:?}");
    }

    let accepted: [(&str, Ratios); 4] = [
        ("1:3", &[(100, 1), (105, 3)]),
        ("2:3", &[(100, 2), (105, 3)]),
        ("butterfly 1:2:1", &[(100, 1), (105, 2), (110, 1)]),
        ("collar 100:1:1", &[(100, 100), (105, 1), (110, 1)]),
    ];
    for (name, case) in accepted {
        legs(case).unwrap_or_else(|e| panic!("{name}: {e}"));
    }
}

fn underlying(security_type: Option<SecurityType>, symbol: &str, exchange: &str) -> Contract {
    Contract {
        contract_id: 1,
        symbol: Symbol::from(symbol),
        security_type,
        exchange: Exchange::from(exchange),
        currency: Currency::from("USD"),
        ..Default::default()
    }
}

#[test]
fn options_on_maps_the_underlying_to_its_option_query() {
    // (case, underlying, expected security type, expected exchange)
    let cases = [
        (
            "stock on NASDAQ asks SMART",
            underlying(Some(SecurityType::Stock), "AAPL", "NASDAQ"),
            SecurityType::Option,
            "SMART",
        ),
        (
            "index on CBOE asks SMART",
            underlying(Some(SecurityType::Index), "SPX", "CBOE"),
            SecurityType::Option,
            "SMART",
        ),
        (
            "future asks FOP on its exchange",
            underlying(Some(SecurityType::Future), "ES", "CME"),
            SecurityType::FuturesOption,
            "CME",
        ),
        (
            "continuous future asks FOP on its exchange",
            underlying(Some(SecurityType::ContinuousFuture), "ES", "CME"),
            SecurityType::FuturesOption,
            "CME",
        ),
    ];
    for (name, underlying, security_type, exchange) in cases {
        let query = Contract::options_on(&underlying).expect(name).build();

        assert_eq!(
            query,
            Contract {
                symbol: underlying.symbol.clone(),
                security_type: Some(security_type),
                exchange: Exchange::from(exchange),
                currency: Currency::from("USD"),
                ..Default::default()
            },
            "{name}"
        );
    }
}

#[test]
fn options_on_rejects_underlyings_with_no_option_query() {
    let cases = [
        ("no security type", underlying(None, "AAPL", "SMART")),
        ("bond", underlying(Some(SecurityType::Bond), "T", "SMART")),
        ("option", underlying(Some(SecurityType::Option), "AAPL", "SMART")),
        ("futures option", underlying(Some(SecurityType::FuturesOption), "ES", "CME")),
        ("forex pair", underlying(Some(SecurityType::ForexPair), "EUR", "IDEALPRO")),
        ("future with no exchange", underlying(Some(SecurityType::Future), "ES", "")),
        (
            "continuous future with no exchange",
            underlying(Some(SecurityType::ContinuousFuture), "ES", ""),
        ),
    ];
    for (name, underlying) in cases {
        let result = Contract::options_on(&underlying);

        assert!(matches!(result, Err(crate::Error::InvalidArgument(_))), "{name}: {result:?}");
    }
}

#[test]
fn options_on_filters_set_the_query_fields() {
    let es = underlying(Some(SecurityType::Future), "ES", "CME");
    let month = ContractMonth::new(2026, 12).unwrap();
    let date = ExpirationDate::new(2026, 12, 18).unwrap();

    let by_month = Contract::options_on(&es).unwrap().expiring_in(month).puts().trading_class("ES").build();
    assert_eq!(by_month.last_trade_date_or_contract_month, Some(month.into()));
    assert_eq!(by_month.right, Some(OptionRight::Put));
    assert_eq!(by_month.trading_class, "ES");

    // A later filter of the same kind replaces the earlier one.
    let by_date = Contract::options_on(&es)
        .unwrap()
        .expiring_in(month)
        .expiring(date)
        .puts()
        .calls()
        .build();
    assert_eq!(by_date.last_trade_date_or_contract_month, Some(date.into()));
    assert_eq!(by_date.right, Some(OptionRight::Call));

    let elsewhere = Contract::options_on(&es).unwrap().on_exchange("QBALGO").build();
    assert_eq!(elsewhere.exchange, Exchange::from("QBALGO"));
    assert_eq!(elsewhere.strike, None);
}

#[test]
fn options_on_request_filters_futures_options_by_the_underlying_id() {
    let mut es = underlying(Some(SecurityType::Future), "ES", "CME");
    es.contract_id = 515416632;
    let (query, id) = Contract::options_on(&es).unwrap().into_request().unwrap();
    assert_eq!(id, Some(515416632));
    assert_eq!(query.contract_id, 0, "the query asks by symbol, not by the underlying's id");

    es.contract_id = 0;
    let result = Contract::options_on(&es).unwrap().into_request();
    assert!(matches!(result, Err(crate::Error::InvalidArgument(_))), "{result:?}");

    // A stock option reply carries only the stock's options: no filter, no id needed.
    let mut aapl = underlying(Some(SecurityType::Stock), "AAPL", "NASDAQ");
    aapl.contract_id = 0;
    let (_, id) = Contract::options_on(&aapl).unwrap().into_request().unwrap();
    assert_eq!(id, None);
}
