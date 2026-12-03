use super::*;
use crate::common::test_utils::wire_enum::{check_wire_code_round_trip, check_wire_enum_rejects_unknown, check_wire_enum_round_trip};

#[test]
fn v2_builders() {
    // Test stock builder
    let stock = Contract::stock("AAPL").build();
    assert_eq!(stock.symbol, Symbol::from("AAPL"), "stock.symbol");
    assert_eq!(stock.security_type, Some(SecurityType::Stock), "stock.security_type");
    assert_eq!(stock.currency, Currency::from("USD"), "stock.currency");
    assert_eq!(stock.exchange, Exchange::from("SMART"), "stock.exchange");

    // Test stock with customization
    let toyota = Contract::stock("7203").on_exchange("TSEJ").in_currency("JPY").build();
    assert_eq!(toyota.symbol, Symbol::from("7203"));
    assert_eq!(toyota.exchange, Exchange::from("TSEJ"));
    assert_eq!(toyota.currency, Currency::from("JPY"));

    // Test call option builder
    let call = Contract::call("AAPL").strike(150.0).expires_on(2023, 12, 15).build().unwrap();
    assert_eq!(call.symbol, Symbol::from("AAPL"));
    assert_eq!(call.security_type, Some(SecurityType::Option));
    assert_eq!(call.strike, Some(150.0));
    assert_eq!(call.right, Some(OptionRight::Call));
    assert_eq!(call.last_trade_date_or_contract_month, Some("20231215".parse().unwrap()));

    // Test put option builder
    let put = Contract::put("SPY").strike(450.0).expires_on(2024, 1, 19).build().unwrap();
    assert_eq!(put.symbol, Symbol::from("SPY"));
    assert_eq!(put.right, Some(OptionRight::Put));
    assert_eq!(put.strike, Some(450.0));

    // Test crypto builder
    let btc = Contract::crypto("BTC").build();
    assert_eq!(btc.symbol, Symbol::from("BTC"));
    assert_eq!(btc.security_type, Some(SecurityType::Crypto));
    assert_eq!(btc.currency, Currency::from("USD"));
    assert_eq!(btc.exchange, Exchange::from("PAXOS"));

    // Test index
    let spx = Contract::index("SPX").on_exchange("CBOE").build();
    assert_eq!(spx.symbol, Symbol::from("SPX"));
    assert_eq!(spx.security_type, Some(SecurityType::Index));
    assert_eq!(spx.exchange, Exchange::from("CBOE"));
    assert_eq!(spx.currency, Currency::from(""));

    // Test news constructor (unchanged)
    let news = Contract::news("BZ");
    assert_eq!(news.symbol, Symbol::from("BZ:BZ_ALL"));
    assert_eq!(news.security_type, Some(SecurityType::News));
    assert_eq!(news.exchange, Exchange::from("BZ"));

    // Test backward compatibility with option constructor
    let option = Contract::option("AAPL", ExpirationDate::new(2023, 12, 15).unwrap(), 150.0, OptionRight::Call);
    assert_eq!(option.symbol, Symbol::from("AAPL"));
    assert_eq!(option.security_type, Some(SecurityType::Option));
    assert_eq!(option.strike, Some(150.0));
    assert_eq!(option.right, Some(OptionRight::Call));

    let option = Contract::option(Symbol::from("AAPL"), ExpirationDate::new(2023, 12, 15).unwrap(), 150.0, OptionRight::Call);
    assert_eq!(option.symbol, Symbol::from("AAPL"));

    assert_eq!(Contract::default().strike, None);
    // A zero strike is unset: the query for every strike of the expiry.
    let zero = Contract::option("AAPL", ExpirationDate::new(2023, 12, 15).unwrap(), 0.0, OptionRight::Call);
    assert_eq!(zero.strike, None);
    assert_eq!(crate::proto::encoders::encode_contract(&zero).strike, None);
}

/// Every modeled `SecurityType` with its wire string. A new variant stops
/// `all_security_types_covers_every_variant` compiling until it gets an arm there; give it the
/// next index, grow `seen`, and add its row here.
const ALL_SECURITY_TYPES: [(SecurityType, &str); 17] = [
    (SecurityType::Stock, "STK"),
    (SecurityType::Option, "OPT"),
    (SecurityType::Future, "FUT"),
    (SecurityType::ContinuousFuture, "CONTFUT"),
    (SecurityType::Index, "IND"),
    (SecurityType::FuturesOption, "FOP"),
    (SecurityType::ForexPair, "CASH"),
    (SecurityType::Spread, "BAG"),
    (SecurityType::Warrant, "WAR"),
    (SecurityType::Bond, "BOND"),
    (SecurityType::Commodity, "CMDTY"),
    (SecurityType::News, "NEWS"),
    (SecurityType::MutualFund, "FUND"),
    (SecurityType::Crypto, "CRYPTO"),
    (SecurityType::CFD, "CFD"),
    (SecurityType::StructuredProduct, "IOPT"),
    (SecurityType::EventContract, "EC"),
];

#[test]
fn security_type_round_trip() {
    check_wire_enum_round_trip(&ALL_SECURITY_TYPES);
    // Unrecognized values are preserved verbatim; case-sensitive, so
    // lowercase lands here rather than on the typed variant.
    check_wire_enum_round_trip(&[(SecurityType::Unknown("XYZ".into()), "XYZ"), (SecurityType::Unknown("stk".into()), "stk")]);
}

#[test]
fn security_type_from_str_rejects_empty() {
    // Open enum: empty is the only input FromStr rejects.
    check_wire_enum_rejects_unknown::<SecurityType>(&[""]);
}

/// Guard that `ALL_SECURITY_TYPES` lists every modeled variant. A new variant
/// has no arm in `modeled_index` and fails to compile. At runtime it fails if
/// any index below `seen.len()` has no row; a new variant whose row is missing
/// still passes if `seen` was not grown, so growing `seen` and adding the row
/// stay manual steps. Same shape as `all_tifs_covers_every_variant` in
/// `src/orders/tests.rs`.
#[test]
fn all_security_types_covers_every_variant() {
    fn modeled_index(security_type: &SecurityType) -> Option<usize> {
        match security_type {
            SecurityType::Stock => Some(0),
            SecurityType::Option => Some(1),
            SecurityType::Future => Some(2),
            SecurityType::ContinuousFuture => Some(3),
            SecurityType::Index => Some(4),
            SecurityType::FuturesOption => Some(5),
            SecurityType::ForexPair => Some(6),
            SecurityType::Spread => Some(7),
            SecurityType::Warrant => Some(8),
            SecurityType::Bond => Some(9),
            SecurityType::Commodity => Some(10),
            SecurityType::News => Some(11),
            SecurityType::MutualFund => Some(12),
            SecurityType::Crypto => Some(13),
            SecurityType::CFD => Some(14),
            SecurityType::StructuredProduct => Some(15),
            SecurityType::EventContract => Some(16),
            // Unknown carries a raw string, so it has no place in a table of
            // modeled wire values; `security_type_round_trip` covers it.
            SecurityType::Unknown(_) => None,
        }
    }

    let mut seen = [false; 17];
    for (variant, _) in &ALL_SECURITY_TYPES {
        if let Some(index) = modeled_index(variant) {
            seen[index] = true;
        }
    }
    assert!(seen.iter().all(|&s| s), "ALL_SECURITY_TYPES is missing a SecurityType variant");
}

#[test]
fn security_type_display_all_variants() {
    let cases = [
        (SecurityType::Stock, "STK"),
        (SecurityType::Option, "OPT"),
        (SecurityType::Future, "FUT"),
        (SecurityType::ContinuousFuture, "CONTFUT"),
        (SecurityType::Index, "IND"),
        (SecurityType::FuturesOption, "FOP"),
        (SecurityType::ForexPair, "CASH"),
        (SecurityType::Spread, "BAG"),
        (SecurityType::Warrant, "WAR"),
        (SecurityType::Bond, "BOND"),
        (SecurityType::Commodity, "CMDTY"),
        (SecurityType::News, "NEWS"),
        (SecurityType::MutualFund, "FUND"),
        (SecurityType::Crypto, "CRYPTO"),
        (SecurityType::CFD, "CFD"),
        (SecurityType::StructuredProduct, "IOPT"),
        (SecurityType::EventContract, "EC"),
        (SecurityType::Unknown("XYZ".to_string()), "XYZ"),
    ];
    for (variant, expected) in &cases {
        assert_eq!(format!("{variant}"), *expected, "Display mismatch for {variant:?}");
        assert_eq!(variant.to_field(), *expected, "ToField mismatch for {variant:?}");
    }
}

fn assert_cusip_bond(bond: Contract, cusip: &str) {
    assert_eq!(bond.symbol, Symbol::from(cusip));
    assert_eq!(bond.security_type, Some(SecurityType::Bond));
    assert_eq!(bond.security_id_type, Some(SecurityIdType::Cusip));
    assert_eq!(bond.security_id, cusip);
    assert_eq!(bond.exchange, Exchange::from("SMART"));
    assert_eq!(bond.currency, Currency::from("USD"));
}

fn assert_isin_currency_mapping(make_bond: impl Fn(&str) -> Contract) {
    let cases = [
        ("US0378331005", "USD"),
        ("CA1234567890", "USD"),
        ("GB0002374006", "GBP"),
        ("JP3902900004", "JPY"),
        ("CH0012032048", "CHF"),
        ("AU000000BHP4", "AUD"),
        ("DE0001102309", "EUR"),
        ("FR0000131104", "EUR"),
        ("IT0001234567", "EUR"),
        ("ES0123456789", "EUR"),
        ("NL0011794037", "EUR"),
        ("BE0974293251", "EUR"),
        ("XX0000000000", "USD"),
        ("X", "USD"),
    ];
    for (isin, expected_currency) in cases {
        let bond = make_bond(isin);
        assert_eq!(bond.symbol, Symbol::from(isin), "symbol for {isin}");
        assert_eq!(bond.security_type, Some(SecurityType::Bond));
        assert_eq!(bond.security_id_type, Some(SecurityIdType::Isin));
        assert_eq!(bond.security_id, isin);
        assert_eq!(bond.exchange, Exchange::from("SMART"));
        assert_eq!(bond.currency, Currency::from(expected_currency), "currency for {isin}");
    }
}

#[test]
fn bond_cusip_constructor() {
    assert_cusip_bond(Contract::bond_cusip("912810RN0"), "912810RN0");
}

#[test]
fn bond_constructor_cusip_variant() {
    assert_cusip_bond(Contract::bond(BondIdentifier::Cusip(Cusip::new("912810RN0"))), "912810RN0");
}

#[test]
fn bond_isin_constructor_currency_mapping() {
    assert_isin_currency_mapping(|isin| Contract::bond_isin(isin));
}

#[test]
fn bond_constructor_isin_currency_mapping() {
    assert_isin_currency_mapping(|isin| Contract::bond(BondIdentifier::Isin(Isin::new(isin))));
}

#[test]
fn combo_leg_open_close_round_trips_every_wire_code() {
    check_wire_code_round_trip(
        &[
            (ComboLegOpenClose::Same, 0),
            (ComboLegOpenClose::Open, 1),
            (ComboLegOpenClose::Close, 2),
            // IB's UNKNOWN_POS: carried as a code, not a variant.
            (ComboLegOpenClose::Unknown(3), 3),
            (ComboLegOpenClose::Unknown(7), 7),
        ],
        ComboLegOpenClose::Unknown,
    );
}

#[test]
fn combo_leg_open_close_default_is_same() {
    assert_eq!(ComboLegOpenClose::default(), ComboLegOpenClose::Same);
}

#[test]
fn tag_value_to_field() {
    // Test with multiple TagValue items
    let tag_values = vec![
        TagValue {
            tag: "TAG1".to_string(),
            value: "VALUE1".to_string(),
        },
        TagValue {
            tag: "TAG2".to_string(),
            value: "VALUE2".to_string(),
        },
        TagValue {
            tag: "TAG3".to_string(),
            value: "VALUE3".to_string(),
        },
    ];

    assert_eq!(
        tag_values.to_field(),
        "TAG1=VALUE1;TAG2=VALUE2;TAG3=VALUE3;",
        "Tag values should be formatted as TAG=VALUE; pairs"
    );

    // Test with a single TagValue
    let single_tag_value = vec![TagValue {
        tag: "SINGLE_TAG".to_string(),
        value: "SINGLE_VALUE".to_string(),
    }];

    assert_eq!(
        single_tag_value.to_field(),
        "SINGLE_TAG=SINGLE_VALUE;",
        "Single tag value should be formatted as TAG=VALUE;"
    );

    // Test with empty vec
    let empty: Vec<TagValue> = vec![];
    assert_eq!(empty.to_field(), "", "Empty vec should result in empty string");

    // Test with empty tag/value
    let empty_fields = vec![TagValue {
        tag: "".to_string(),
        value: "".to_string(),
    }];

    assert_eq!(empty_fields.to_field(), "=;", "Empty tag/value should be formatted as =;");
}

#[test]
fn is_bag() {
    // Test with a regular stock contract (not a bag/spread)
    let stock_contract = Contract::stock("AAPL").build();
    assert!(!stock_contract.is_bag(), "Stock contract should not be a bag");

    // Test with a regular option contract (not a bag/spread)
    let option_contract = Contract::option("AAPL", ExpirationDate::new(2023, 12, 15).unwrap(), 150.0, OptionRight::Call);
    assert!(!option_contract.is_bag(), "Option contract should not be a bag");

    // Test with a futures contract (not a bag/spread)
    // Using the simple factory method for futures that requires adding expiry
    let futures_contract = Contract {
        symbol: Symbol::from("ES"),
        security_type: Some(SecurityType::Future),
        ..Default::default()
    };
    assert!(!futures_contract.is_bag(), "Futures contract should not be a bag");

    // Test with a contract that is a bag/spread
    let spread_contract = Contract {
        security_type: Some(SecurityType::Spread),
        ..Default::default()
    };
    assert!(spread_contract.is_bag(), "Spread contract should be a bag");

    // Test with an explicitly set BAG security type
    let bag_contract = Contract {
        security_type: Some("BAG".parse().unwrap()),
        ..Default::default()
    };
    assert!(bag_contract.is_bag(), "BAG contract should be a bag");

    // Test with combo legs
    let combo_contract = Contract {
        security_type: Some(SecurityType::Spread),
        combo_legs: vec![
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
        ],
        ..Default::default()
    };
    assert!(combo_contract.is_bag(), "Contract with combo legs should be a bag");
}

#[cfg(feature = "utoipa")]
#[test]
fn schema_derives_work() {
    fn assert_schema<T: utoipa::ToSchema>() {}

    assert_schema::<Contract>();
    assert_schema::<ContractDetails>();
    assert_schema::<SecurityType>();
    assert_schema::<TagValue>();
}

// === Fund enums: open, unknown values keep their code (#1071) ===

const ALL_FUND_DISTRIBUTION_POLICIES: [(FundDistributionPolicyIndicator, &str); 2] = [
    (FundDistributionPolicyIndicator::AccumulationFund, "N"),
    (FundDistributionPolicyIndicator::IncomeFund, "Y"),
];

#[test]
fn fund_distribution_policy_indicator_round_trip() {
    check_wire_enum_round_trip(&ALL_FUND_DISTRIBUTION_POLICIES);
    check_wire_enum_round_trip(&[
        (FundDistributionPolicyIndicator::Unknown("X".into()), "X"),
        (FundDistributionPolicyIndicator::Unknown("n".into()), "n"),
    ]);
    check_wire_enum_rejects_unknown::<FundDistributionPolicyIndicator>(&[""]);
}

#[test]
fn all_fund_distribution_policies_covers_every_variant() {
    // No wildcard: a new variant fails to compile here until it joins the table.
    fn modeled_index(v: &FundDistributionPolicyIndicator) -> Option<usize> {
        match v {
            FundDistributionPolicyIndicator::AccumulationFund => Some(0),
            FundDistributionPolicyIndicator::IncomeFund => Some(1),
            FundDistributionPolicyIndicator::Unknown(_) => None,
        }
    }
    let mut seen = [false; 2];
    for (variant, _) in &ALL_FUND_DISTRIBUTION_POLICIES {
        seen[modeled_index(variant).expect("table holds only modeled variants")] = true;
    }
    assert!(seen.iter().all(|&s| s), "ALL_FUND_DISTRIBUTION_POLICIES is missing a variant");
}

const ALL_FUND_ASSET_TYPES: [(FundAssetType, &str); 8] = [
    (FundAssetType::Others, "000"),
    (FundAssetType::MoneyMarket, "001"),
    (FundAssetType::FixedIncome, "002"),
    (FundAssetType::MultiAsset, "003"),
    (FundAssetType::Equity, "004"),
    (FundAssetType::Sector, "005"),
    (FundAssetType::Guaranteed, "006"),
    (FundAssetType::Alternative, "007"),
];

#[test]
fn fund_asset_type_round_trip() {
    check_wire_enum_round_trip(&ALL_FUND_ASSET_TYPES);
    check_wire_enum_round_trip(&[(FundAssetType::Unknown("008".into()), "008"), (FundAssetType::Unknown("1".into()), "1")]);
    check_wire_enum_rejects_unknown::<FundAssetType>(&[""]);
}

#[test]
fn all_fund_asset_types_covers_every_variant() {
    // No wildcard: a new variant fails to compile here until it joins the table.
    fn modeled_index(v: &FundAssetType) -> Option<usize> {
        match v {
            FundAssetType::Others => Some(0),
            FundAssetType::MoneyMarket => Some(1),
            FundAssetType::FixedIncome => Some(2),
            FundAssetType::MultiAsset => Some(3),
            FundAssetType::Equity => Some(4),
            FundAssetType::Sector => Some(5),
            FundAssetType::Guaranteed => Some(6),
            FundAssetType::Alternative => Some(7),
            FundAssetType::Unknown(_) => None,
        }
    }
    let mut seen = [false; 8];
    for (variant, _) in &ALL_FUND_ASSET_TYPES {
        seen[modeled_index(variant).expect("table holds only modeled variants")] = true;
    }
    assert!(seen.iter().all(|&s| s), "ALL_FUND_ASSET_TYPES is missing a variant");
}

#[test]
fn market_rule_id_by_exchange() {
    // Ids can differ by exchange, as on a live SAP@IBIS reply.
    let sap = ContractDetails {
        valid_exchanges: vec!["SMART".into(), "IBIS".into(), "TGATE".into()],
        market_rule_ids: vec![1874, 1943, 3055],
        ..Default::default()
    };
    let misaligned = ContractDetails {
        valid_exchanges: vec!["SMART".into(), "IBIS".into()],
        market_rule_ids: vec![1874],
        ..Default::default()
    };
    let cases = [
        ("first exchange", &sap, "SMART", Some(1874)),
        ("later exchange gets its own id", &sap, "IBIS", Some(1943)),
        ("last exchange", &sap, "TGATE", Some(3055)),
        ("not a valid exchange", &sap, "NYSE", None),
        ("match is exact, not case-insensitive", &sap, "ibis", None),
        ("lists differ in length", &misaligned, "SMART", None),
        ("no details", &ContractDetails::default(), "SMART", None),
    ];
    for (label, details, exchange, expected) in cases {
        assert_eq!(details.market_rule_id(exchange), expected, "{label}");
    }
}

fn hours(raw: &str) -> Vec<String> {
    raw.split(';').map(str::to_string).collect()
}

#[test]
fn trading_sessions_parses_live_trading_hours() {
    use time::macros::{date, datetime};

    // ES 202612 contract details, paper TWS, server 223, 2026-11-13.
    let details = ContractDetails {
        trading_hours: hours("20261112:1700-20261113:1600;20261114:CLOSED;20261115:1700-20261116:1600"),
        ..Default::default()
    };

    assert_eq!(
        details.trading_sessions().unwrap(),
        vec![
            TradingSession::Open {
                start: datetime!(2026-11-12 17:00),
                end: datetime!(2026-11-13 16:00),
            },
            TradingSession::Closed(date!(2026 - 11 - 14)),
            TradingSession::Open {
                start: datetime!(2026-11-15 17:00),
                end: datetime!(2026-11-16 16:00),
            },
        ]
    );
}

#[test]
fn liquid_sessions_parses_live_liquid_hours() {
    use time::macros::{date, datetime};

    // Same capture: 2026-11-15 is CLOSED here though trading_hours trades it, and
    // 2026-11-18 holds two sessions.
    let details = ContractDetails {
        liquid_hours: hours("20261115:CLOSED;20261118:0830-20261118:1600;20261118:1700-20261119:1600"),
        ..Default::default()
    };

    assert_eq!(
        details.liquid_sessions().unwrap(),
        vec![
            TradingSession::Closed(date!(2026 - 11 - 15)),
            TradingSession::Open {
                start: datetime!(2026-11-18 08:30),
                end: datetime!(2026-11-18 16:00),
            },
            TradingSession::Open {
                start: datetime!(2026-11-18 17:00),
                end: datetime!(2026-11-19 16:00),
            },
        ]
    );
}

#[test]
fn sessions_skip_empty_entries_and_fail_on_one_bad_entry() {
    let details = ContractDetails {
        // EUR.USD IDEALPRO trading_hours opens with an empty entry (server 226, 2026-11-15).
        trading_hours: hours(";20261115:1715-20261116:1700;"),
        liquid_hours: hours("20261113:0830-20261113:1600;20090507:0700-1830"),
        ..Default::default()
    };

    assert_eq!(details.trading_sessions().unwrap().len(), 1);
    assert_eq!(ContractDetails::default().trading_sessions().unwrap(), vec![]);
    assert!(matches!(details.liquid_sessions(), Err(Error::Parse { value, .. }) if value == "20090507:0700-1830"));
}

/// JSON written before the event-contract, `min_algo_size` and precision fields existed still
/// deserializes, with them empty.
#[test]
fn contract_details_json_without_6_0_fields_deserializes() {
    let mut json = serde_json::to_value(ContractDetails::default()).unwrap();
    let object = json.as_object_mut().unwrap();
    for key in [
        "event_contract_topic",
        "event_contract_description",
        "event_contract_question",
        "min_algo_size",
        "last_price_precision",
        "last_size_precision",
    ] {
        assert!(object.remove(key).is_some(), "{key} is serialized");
    }

    let details: ContractDetails = serde_json::from_value(json).unwrap();
    assert_eq!(details, ContractDetails::default());
}

/// An unset security type is `null` in JSON; a set one is its wire code, as in 5.x.
#[test]
fn contract_json_security_type() {
    let unset = Contract::default();
    assert_eq!(unset.security_type, None);
    let json = serde_json::to_value(&unset).unwrap();
    assert!(json["security_type"].is_null(), "serialized: {json}");
    assert_eq!(serde_json::from_value::<Contract>(json).unwrap(), unset);

    let stock = Contract::stock("AAPL").build();
    let json = serde_json::to_value(&stock).unwrap();
    assert_eq!(json["security_type"], "STK", "serialized: {json}");
    assert_eq!(serde_json::from_value::<Contract>(json).unwrap(), stock);
}

/// `short_sale_slot` carries the designated location inside `ThirdParty`.
#[test]
fn combo_leg_json_short_sale_slot_carries_location() {
    let leg = ComboLeg {
        short_sale_slot: ShortSaleSlot::ThirdParty {
            designated_location: "XYZ".into(),
        },
        ..Default::default()
    };
    let json = serde_json::to_value(&leg).unwrap();
    assert_eq!(json["short_sale_slot"]["ThirdParty"]["designated_location"], "XYZ", "serialized: {json}");
    assert!(json.get("designated_location").is_none(), "serialized: {json}");

    assert_eq!(serde_json::from_value::<ComboLeg>(json).unwrap(), leg);
}

#[test]
fn last_trade_date_time_joins_expiry_date_and_time() {
    use time::macros::datetime;

    // Values from contract details, paper TWS, server 223, 2026-11-23.
    let details = |expiry: Option<&str>, time: &str| ContractDetails {
        contract: Contract {
            last_trade_date_or_contract_month: expiry.map(|raw| Expiry::from_wire(raw).unwrap()),
            ..Default::default()
        },
        last_trade_time: time.into(),
        ..Default::default()
    };
    let cases = [
        ("AAPL weekly", details(Some("20261127"), "13:15:00"), Some(datetime!(2026-11-27 13:15))),
        ("N225 future", details(Some("20261210"), "15:45:00"), Some(datetime!(2026-12-10 15:45))),
        ("AAPL monthly sends the date alone", details(Some("20261218"), ""), None),
        (
            "contract month (hand-built; the decoder sends a date with a time)",
            details(Some("202612"), "08:30:00"),
            None,
        ),
        (
            "zoned bond text stays unknown",
            details(Some("20430504 16:00 Europe/London"), "16:00"),
            None,
        ),
        ("no expiry", details(None, "08:30:00"), None),
    ];
    for (label, details, expected) in cases {
        assert_eq!(details.last_trade_date_time().unwrap(), expected, "{label}");
    }
}

#[test]
fn last_trade_date_time_rejects_a_malformed_time() {
    for time in ["8:30", "08:30", "25:00:00"] {
        let details = ContractDetails {
            contract: Contract {
                last_trade_date_or_contract_month: Some(Expiry::from_wire("20261218").unwrap()),
                ..Default::default()
            },
            last_trade_time: time.into(),
            ..Default::default()
        };
        assert!(
            matches!(details.last_trade_date_time(), Err(Error::Parse { ref value, .. }) if value == time),
            "{time}"
        );
    }
}

fn leg_contract(contract_id: i32, symbol: &str, exchange: &str, currency: &str) -> Contract {
    Contract {
        contract_id,
        symbol: symbol.into(),
        exchange: exchange.into(),
        currency: currency.into(),
        ..Default::default()
    }
}

#[test]
fn spread_from_legs_takes_symbol_currency_and_leg_exchange_from_legs() {
    let near = leg_contract(515416632, "ES", "CME", "USD");
    let far = leg_contract(649180684, "ES", "CME", "USD");

    let calendar = Contract::spread_from_legs([(&near, 1), (&far, -1)]).unwrap();

    let expected = Contract {
        symbol: "ES".into(),
        security_type: Some(SecurityType::Spread),
        exchange: "SMART".into(),
        currency: "USD".into(),
        combo_legs: vec![
            ComboLeg {
                contract_id: 515416632,
                ratio: 1,
                action: LegAction::Buy,
                exchange: "CME".into(),
                ..Default::default()
            },
            ComboLeg {
                contract_id: 649180684,
                ratio: 1,
                action: LegAction::Sell,
                exchange: "CME".into(),
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    assert_eq!(calendar, expected);
}

#[test]
fn spread_from_legs_keeps_leg_order_and_ratio_magnitude() {
    let lower = leg_contract(11, "AAPL", "SMART", "USD");
    let middle = leg_contract(12, "AAPL", "SMART", "USD");
    let upper = leg_contract(13, "AAPL", "SMART", "USD");

    let butterfly = Contract::spread_from_legs([(&lower, 1), (&middle, -2), (&upper, 1)]).unwrap();

    let legs: Vec<(i32, i32, LegAction)> = butterfly.combo_legs.iter().map(|l| (l.contract_id, l.ratio, l.action)).collect();
    assert_eq!(legs, vec![(11, 1, LegAction::Buy), (12, 2, LegAction::Sell), (13, 1, LegAction::Buy)]);
}

#[test]
fn spread_from_legs_joins_sorted_symbols_across_underlyings() {
    let ibm = leg_contract(8314, "IBM", "SMART", "USD");
    let aapl = leg_contract(265598, "AAPL", "SMART", "USD");
    let aapl_option = leg_contract(838697388, "AAPL", "SMART", "USD");

    let pair = Contract::spread_from_legs([(&ibm, -1), (&aapl, 1), (&aapl_option, 1)]).unwrap();

    assert_eq!(pair.symbol, Symbol::from("AAPL,IBM"));
}

#[test]
fn spread_from_legs_uses_first_leg_currency() {
    let first = leg_contract(1, "SAP", "SMART", "EUR");
    let second = leg_contract(2, "SAP", "SMART", "USD");

    let spread = Contract::spread_from_legs([(&first, 1), (&second, -1)]).unwrap();

    assert_eq!(spread.currency, Currency::from("EUR"));
}

#[test]
fn spread_from_legs_leaves_defaults_for_blank_leg_fields() {
    let leg = leg_contract(7, "AAPL", "", "");
    let other = leg_contract(8, "AAPL", "", "");

    let spread = Contract::spread_from_legs([(&leg, 1), (&other, -1)]).unwrap();

    assert_eq!(spread.currency, Currency::from("USD"));
    assert_eq!(spread.combo_legs[0].exchange, "");
}

#[test]
fn spread_from_legs_uses_the_nonempty_symbol() {
    let blank = leg_contract(7, "", "SMART", "USD");
    let named = leg_contract(8, "AAPL", "SMART", "USD");

    for legs in [[(&blank, 1), (&named, -1)], [(&named, 1), (&blank, -1)]] {
        let spread = Contract::spread_from_legs(legs).unwrap();

        assert_eq!(spread.symbol, Symbol::from("AAPL"));
    }
}

#[test]
fn spread_from_legs_rejects_all_empty_symbols() {
    let first = leg_contract(7, "", "SMART", "USD");
    let second = leg_contract(8, "", "SMART", "USD");

    let error = Contract::spread_from_legs([(&first, 1), (&second, -1)]).unwrap_err();

    assert!(
        matches!(
            error,
            Error::Validation(ValidationError::InvalidField {
                field: "Contract::symbol",
                ref value,
                ..
            }) if value.is_empty()
        ),
        "{error:?}"
    );
}

#[test]
fn spread_from_legs_rejects_invalid_legs() {
    let a = leg_contract(1, "AAPL", "SMART", "USD");
    let b = leg_contract(2, "AAPL", "SMART", "USD");
    let unresolved = leg_contract(0, "AAPL", "SMART", "USD");

    type Legs<'a> = Vec<(&'a Contract, i32)>;
    let cases: Vec<(&str, Legs, &str)> = vec![
        ("no legs", vec![], "at least two distinct legs"),
        ("single leg", vec![(&a, 1)], "at least two distinct legs"),
        ("same leg twice", vec![(&a, 1), (&a, -1)], "at least two distinct legs"),
        ("missing contract id", vec![(&a, 1), (&unresolved, -1)], "needs its contract id"),
        ("zero ratio", vec![(&a, 1), (&b, 0)], "Invalid ComboLeg::ratio \"0\""),
        ("overflowing ratio", vec![(&a, i32::MIN)], "needs a nonzero ratio"),
        ("common factor", vec![(&a, 2), (&b, -2)], "share the factor 2"),
    ];
    for (name, legs, message) in cases {
        match Contract::spread_from_legs(legs) {
            Err(Error::Validation(error)) => assert!(error.to_string().contains(message), "{name}: {error}"),
            other => panic!("{name}: expected Validation, got {other:?}"),
        }
    }
}
