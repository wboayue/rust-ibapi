use super::*;

use crate::common::test_utils::helpers::{assert_decimal_parse_error, assert_missing_field, assert_rejects_text_framing};
use crate::contracts::{ContractMonth, ExpirationDate, FundAssetType, FundDistributionPolicyIndicator, SecurityType};
use crate::messages::IncomingMessages;
use crate::WireTime;
use prost::Message;

#[test]
fn decode_contract_data_proto_works() {
    let proto_msg = crate::proto::ContractData {
        req_id: Some(1),
        contract: Some(crate::proto::Contract {
            con_id: Some(265598),
            symbol: Some("AAPL".into()),
            sec_type: Some("STK".into()),
            exchange: Some("SMART".into()),
            currency: Some("USD".into()),
            local_symbol: Some("AAPL".into()),
            trading_class: Some("NMS".into()),
            ..Default::default()
        }),
        contract_details: Some(crate::proto::ContractDetails {
            market_name: Some("NMS".into()),
            min_tick: Some("0.01".into()),
            long_name: Some("APPLE INC".into()),
            industry: Some("Technology".into()),
            category: Some("Computers".into()),
            subcategory: Some("Consumer Electronics".into()),
            ..Default::default()
        }),
    };

    let result = decode_contract_data_proto(proto_msg).unwrap();
    assert_eq!(result.contract.contract_id, 265598);
    assert_eq!(result.contract.symbol.to_string(), "AAPL");
    assert_eq!(result.contract.currency.to_string(), "USD");
    assert_eq!(result.contract.local_symbol, "AAPL");
    assert_eq!(result.market_name, "NMS");
    assert_eq!(result.min_tick, 0.01);
    assert_eq!(result.long_name, "APPLE INC");
    assert_eq!(result.industry, "Technology");
    assert_eq!(result.category, "Computers");
    assert_eq!(result.subcategory, "Consumer Electronics");
}

#[test]
fn decode_contract_data_proto_rejects_missing_submessages() {
    // EDecoder.cs drops a ContractData frame when either submessage is null
    // rather than synthesizing a default; this crate has no skip channel, so
    // it errors, as #829's OpenOrder / CompletedOrder / ExecutionDetails do.
    let full = crate::proto::ContractData {
        req_id: Some(1),
        contract: Some(crate::proto::Contract {
            sec_type: Some("STK".into()),
            ..Default::default()
        }),
        contract_details: Some(crate::proto::ContractDetails::default()),
    };
    decode_contract_data_proto(full.clone()).expect("control frame must decode");

    for (name, frame) in [
        (
            "contract",
            crate::proto::ContractData {
                contract: None,
                ..full.clone()
            },
        ),
        (
            "contract_details",
            crate::proto::ContractData {
                contract_details: None,
                ..full.clone()
            },
        ),
    ] {
        assert_missing_field(decode_contract_data_proto(frame), name, "ContractData");
    }
}

#[test]
fn decode_symbol_samples_proto_works() {
    let proto_msg = crate::proto::SymbolSamples {
        req_id: Some(1),
        contract_descriptions: vec![
            crate::proto::ContractDescription {
                contract: Some(crate::proto::Contract {
                    con_id: Some(265598),
                    symbol: Some("AAPL".into()),
                    sec_type: Some("STK".into()),
                    primary_exch: Some("NASDAQ".into()),
                    currency: Some("USD".into()),
                    ..Default::default()
                }),
                derivative_sec_types: vec!["OPT".into(), "WAR".into()],
            },
            crate::proto::ContractDescription {
                contract: Some(crate::proto::Contract {
                    con_id: Some(76792991),
                    symbol: Some("TSLA".into()),
                    sec_type: Some("STK".into()),
                    primary_exch: Some("NASDAQ".into()),
                    currency: Some("USD".into()),
                    ..Default::default()
                }),
                derivative_sec_types: vec![],
            },
        ],
    };
    let result = decode_symbol_samples_proto(proto_msg).unwrap();
    assert_eq!(result.len(), 2);
    assert_eq!(result[0].contract.contract_id, 265598);
    assert_eq!(result[0].contract.symbol.to_string(), "AAPL");
    assert_eq!(result[0].derivative_security_types, vec![SecurityType::Option, SecurityType::Warrant]);
    assert_eq!(result[1].contract.contract_id, 76792991);
    assert!(result[1].derivative_security_types.is_empty());
}

#[test]
fn decode_market_rule_proto_works() {
    let proto_msg = crate::proto::MarketRule {
        market_rule_id: Some(26),
        price_increments: vec![
            crate::proto::PriceIncrement {
                low_edge: Some(0.0),
                increment: Some(0.01),
            },
            crate::proto::PriceIncrement {
                low_edge: Some(1000.0),
                increment: Some(0.05),
            },
        ],
    };
    let result = decode_market_rule_proto(proto_msg).unwrap();
    assert_eq!(result.market_rule_id, 26);
    assert_eq!(result.price_increments.len(), 2);
    assert_eq!(result.price_increments[0].low_edge, 0.0);
    assert_eq!(result.price_increments[0].increment, 0.01);
    assert_eq!(result.price_increments[1].low_edge, 1000.0);
    assert_eq!(result.price_increments[1].increment, 0.05);
}

#[test]
fn decode_option_chain_proto_works() {
    let proto_msg = crate::proto::SecDefOptParameter {
        req_id: Some(1),
        exchange: Some("SMART".into()),
        underlying_con_id: Some(265598),
        trading_class: Some("AAPL".into()),
        multiplier: Some("100".into()),
        expirations: vec![
            "20260619".into(),
            "20260918".into(),
            "202612".into(),
            "2026Q4".into(),
            // Empty entries are dropped.
            "".into(),
        ],
        strikes: vec![150.0, 175.0, 200.0],
    };

    let result = decode_option_chain_proto(proto_msg).unwrap();
    assert_eq!(result.exchange, "SMART");
    assert_eq!(result.underlying_contract_id, 265598);
    assert_eq!(result.trading_class, "AAPL");
    assert_eq!(result.multiplier, "100");
    assert_eq!(
        result.expirations,
        vec![
            Expiry::Date(ExpirationDate::new(2026, 6, 19).unwrap()),
            Expiry::Date(ExpirationDate::new(2026, 9, 18).unwrap()),
            Expiry::Month(ContractMonth::new(2026, 12).unwrap()),
            Expiry::Unknown("2026Q4".into()),
        ]
    );
    assert_eq!(result.strikes, vec![150.0, 175.0, 200.0]);
}

// Servers ≥ the connection floor always emit ContractData / SymbolSamples /
// MarketRule / SecurityDefinitionOptionParameter in proto. Text-framed arrival
// raises `UnexpectedWireFormat` — the message was addressed to this decoder, so
// it is not skippable. See docs/rules/wire/proto-only-decoding.md.

#[test]
fn decode_contract_details_rejects_text_framing() {
    assert_rejects_text_framing(
        IncomingMessages::ContractData,
        "10\09001\0AAPL\0STK\0\00\0\0SMART\0USD\0AAPL\0NMS\0NMS\0265598\00.01\0\0",
        decode_contract_details,
    );
}

#[test]
fn decode_option_chain_rejects_text_framing() {
    assert_rejects_text_framing(
        IncomingMessages::SecurityDefinitionOptionParameter,
        "75\09000\0SMART\0265598\0AAPL\0100\01\020260619\01\0150.0\0",
        decode_option_chain,
    );
}

fn bond_frame(last_trade_date_or_contract_month: &str) -> ResponseMessage {
    use crate::common::test_utils::helpers::proto_response;
    use crate::testdata::builders::contracts::contract_data;
    use crate::testdata::builders::ResponseProtoEncoder;

    proto_response(
        IncomingMessages::BondContractData,
        contract_data()
            .request_id(9000)
            .contract_id(15960430)
            .security_type("BOND")
            .last_trade_date_or_contract_month(last_trade_date_or_contract_month)
            .time_zone_id("US/Eastern")
            .encode_proto(),
    )
}

#[test]
fn decode_bond_contract_details_splits_last_trade_date() {
    // Mirrors C# EDecoderUtils.SetLastTradeDate(.., isBond: true). A bond keeps the
    // contract field as sent; only maturity, last_trade_time and the zone change.
    use time::macros::time;

    // These forms come from C#; this paper account sends bonds with tag 4 empty
    // (docs/wire-facts/contracts.md#bond-contract-details-on-a-paper-account). An `HH:MM` time
    // is not a WireTime rendering, so `last_trade` is None for each.
    let cases = [
        ("20430504 16:00 Europe/London", "20430504", Some(time!(16:00)), "Europe/London"),
        ("20430504-16:00", "20430504", Some(time!(16:00)), "US/Eastern"),
        ("20430504 16:00 GB-Eire", "20430504", Some(time!(16:00)), "GB-Eire"),
        ("20430504", "20430504", None, "US/Eastern"),
        ("", "", None, "US/Eastern"),
    ];
    for (raw, maturity, time, zone) in cases {
        let row = decode_bond_contract_details(&bond_frame(raw)).expect("bond frame decodes");
        assert_eq!(row.last_trade, None, "last_trade for {raw:?}");
        let details = row.details;
        assert_eq!(details.maturity, maturity, "maturity for {raw:?}");
        assert_eq!(details.last_trade_time, time, "time for {raw:?}");
        assert_eq!(details.time_zone_id, zone, "zone for {raw:?}");
        assert_eq!(
            details.contract.last_trade_date_or_contract_month,
            Expiry::from_wire(raw),
            "field for {raw:?}"
        );
    }
}

#[test]
fn decode_contract_details_reads_last_trade_date() {
    use crate::common::test_utils::helpers::proto_response;
    use crate::testdata::builders::contracts::contract_data;
    use crate::testdata::builders::ResponseProtoEncoder;

    let frame = proto_response(
        IncomingMessages::ContractData,
        contract_data()
            .request_id(9000)
            .security_type("FUT")
            .last_trade_date_or_contract_month("20261218 08:30:00 US/Central")
            .last_trade_date("20261218")
            .encode_proto(),
    );
    let details = decode_contract_details(&frame).unwrap().details;
    assert_eq!(details.contract.last_trade_date, Some(time::macros::date!(2026 - 12 - 18)));
}

#[test]
fn decode_contract_details_splits_last_trade_date() {
    // Mirrors C# EDecoderUtils.SetLastTradeDate(.., isBond: false): the date stays
    // in the contract, the time moves to last_trade_time, the zone is dropped, and
    // maturity and time_zone_id are untouched. `last_trade` keeps the whole timestamp.
    use crate::common::test_utils::helpers::proto_response;
    use crate::testdata::builders::contracts::contract_data;
    use crate::testdata::builders::ResponseProtoEncoder;
    use time::macros::{datetime, time};

    let zoned = |local, zone: &str| {
        Some(WireTime::Zoned {
            local,
            zone: zone.to_string(),
        })
    };
    let cases = [
        (
            "20261218 08:30:00 US/Central",
            "20261218",
            Some(time!(08:30)),
            zoned(datetime!(2026-12-18 08:30), "US/Central"),
        ),
        // Gateway "UTC format" (ESZ6, paper Gateway, server 226, 2026-12-09).
        (
            "20261218-14:30:00",
            "20261218",
            Some(time!(14:30)),
            Some(WireTime::Utc(datetime!(2026-12-18 14:30 UTC))),
        ),
        // ICE Europe zone name holds a `-` (Z 202612, paper TWS, server 223, 2026-11-23).
        (
            "20261218 10:15:00 GB-Eire",
            "20261218",
            Some(time!(10:15)),
            zoned(datetime!(2026-12-18 10:15), "GB-Eire"),
        ),
        // A Windows zone name keeps its spaces.
        (
            "20261218 10:15:00 Greenwich Mean Time",
            "20261218",
            Some(time!(10:15)),
            zoned(datetime!(2026-12-18 10:15), "Greenwich Mean Time"),
        ),
        ("20261218 10:15:00", "20261218", Some(time!(10:15)), None),
        // Never seen live: an unparseable time is dropped, not a decode error.
        ("20261218 8.30 US/Central", "20261218", None, None),
        ("20261218 25:00:00 US/Central", "20261218", None, None),
        ("20261218", "20261218", None, None),
        ("202612", "202612", None, None),
        ("", "", None, None),
    ];
    for (raw, date, time, last_trade) in cases {
        let frame = proto_response(
            IncomingMessages::ContractData,
            contract_data()
                .request_id(9000)
                .security_type("FUT")
                .last_trade_date_or_contract_month(raw)
                .time_zone_id("US/Eastern")
                .encode_proto(),
        );
        let row = decode_contract_details(&frame).unwrap();
        assert_eq!(row.last_trade, last_trade, "last_trade for {raw:?}");
        let details = row.details;
        assert_eq!(
            details.contract.last_trade_date_or_contract_month,
            Expiry::from_wire(date),
            "date for {raw:?}"
        );
        assert_eq!(details.last_trade_time, time, "time for {raw:?}");
        assert_eq!(details.time_zone_id, "US/Eastern", "zone for {raw:?}");
        assert_eq!(details.maturity, "", "maturity for {raw:?}");
        let outbound = crate::proto::encoders::encode_contract(&details.contract);
        assert_eq!(
            outbound.last_trade_date_or_contract_month.as_deref(),
            Some(date).filter(|date| !date.is_empty()),
            "request expiry for {raw:?}"
        );
    }
}

/// The same expiry under each value of the gateway setting "Send instrument-specific attributes
/// for dual-mode API client in" resolves to one instant, though `last_trade_time` and
/// `time_zone_id` disagree for two of the three. Tag 4 as sent by paper Gateway, server 226,
/// 2026-12-09 (docs/wire-facts/contracts.md#last-trade-time-and-the-gateway-date-setting).
///
/// The crate never resolves a zone; this test does, with `time_tz`, to check that the recorded
/// probe values agree. A failure after a tz-database update is a test-data issue, not a decoder
/// bug.
#[test]
fn last_trade_resolves_to_one_instant_under_every_gateway_setting() {
    use crate::common::test_utils::helpers::proto_response;
    use crate::testdata::builders::contracts::contract_data;
    use crate::testdata::builders::ResponseProtoEncoder;
    use time::macros::datetime;
    use time_tz::{timezones, PrimitiveDateTimeExt};

    // (local symbol, tag 4, time_zone_id, instant)
    let cases = [
        ("M6EZ6", "20261214 09:16:00 US/Central", "US/Central", datetime!(2026-12-14 15:16 UTC)),
        ("M6EZ6", "20261214-15:16:00", "US/Central", datetime!(2026-12-14 15:16 UTC)),
        (
            "M6EZ6",
            "20261214 10:16:00 America/New_York",
            "US/Central",
            datetime!(2026-12-14 15:16 UTC),
        ),
        ("ZZ6", "20261218 10:15:00 GB-Eire", "GB-Eire", datetime!(2026-12-18 10:15 UTC)),
        ("ZZ6", "20261218-10:15:00", "GB-Eire", datetime!(2026-12-18 10:15 UTC)),
        ("ZZ6", "20261218 05:15:00 America/New_York", "GB-Eire", datetime!(2026-12-18 10:15 UTC)),
    ];
    for (symbol, raw, time_zone_id, expected) in cases {
        let frame = proto_response(
            IncomingMessages::ContractData,
            contract_data()
                .request_id(9000)
                .security_type("FUT")
                .last_trade_date_or_contract_month(raw)
                .time_zone_id(time_zone_id)
                .encode_proto(),
        );
        let row = decode_contract_details(&frame).unwrap();
        let instant = match row.last_trade {
            Some(WireTime::Utc(instant)) => instant,
            Some(WireTime::Zoned { local, zone }) => local.assume_timezone(timezones::get_by_name(&zone).unwrap()).unwrap(),
            other => panic!("{symbol} {raw}: expected a timestamp, got {other:?}"),
        };
        assert_eq!(instant, expected, "{symbol} {raw}");
    }
}

#[test]
fn decode_bond_contract_details_rejects_text_framing() {
    assert_rejects_text_framing(IncomingMessages::BondContractData, "18\09001\0\0BOND\0", decode_bond_contract_details);
}

#[test]
fn decode_bond_contract_details_live_shape() {
    // Shape of a live `BondContractData` frame (US-T, 2026-10-01, server 225):
    // no symbol, no last trade date, no coupon; identity in local symbol and cusip.
    let proto_msg = crate::proto::ContractData {
        req_id: Some(9000),
        contract: Some(crate::proto::Contract {
            con_id: Some(15960430),
            sec_type: Some("BOND".into()),
            exchange: Some("SMART".into()),
            local_symbol: Some("IBCID15960430".into()),
            trading_class: Some("US-T".into()),
            ..Default::default()
        }),
        contract_details: Some(crate::proto::ContractDetails {
            min_tick: Some("0.00001".into()),
            contract_month: Some("202611".into()),
            time_zone_id: Some("US/Eastern".into()),
            sec_id_list: [("ISIN".to_string(), "US912810EY02".to_string())].into(),
            cusip: Some("IBCID15960430".into()),
            desc_append: Some("T 6 1/2 11/15/26".into()),
            ..Default::default()
        }),
    };
    let frame = ResponseMessage::from_protobuf(IncomingMessages::BondContractData as i32, proto_msg.encode_to_vec());

    let details = decode_bond_contract_details(&frame).unwrap().details;
    assert_eq!(details.contract.contract_id, 15960430);
    assert_eq!(details.contract.security_type, Some(crate::contracts::SecurityType::Bond));
    assert_eq!(details.contract.trading_class, "US-T");
    assert_eq!(details.contract.symbol, crate::contracts::Symbol::from(""));
    assert_eq!(details.cusip, "IBCID15960430");
    assert_eq!(details.desc_append, "T 6 1/2 11/15/26");
    assert_eq!(details.contract_month, Some(Expiry::Month(ContractMonth::new(2026, 11).unwrap())));
    assert_eq!(details.time_zone_id, "US/Eastern");
    assert_eq!(details.maturity, "", "no last trade date on the wire, so no maturity");
}

// === decode_contract_and_details ===

/// A `proto::Contract` carrying a `sec_type`, for tests that are not about an
/// absent `sec_type` in `decode_contract`.
fn stk_contract() -> crate::proto::Contract {
    crate::proto::Contract {
        sec_type: Some("STK".into()),
        ..Default::default()
    }
}

#[test]
fn decode_contract_details_rejects_malformed_min_size() {
    let details = proto::ContractDetails {
        min_size: Some("abc".into()),
        ..Default::default()
    };
    assert_decimal_parse_error(decode_contract_and_details(&stk_contract(), &details), "abc");
}

#[test]
fn decode_contract_details_rejects_malformed_min_tick() {
    let details = proto::ContractDetails {
        min_tick: Some("abc".into()),
        ..Default::default()
    };
    assert_decimal_parse_error(decode_contract_and_details(&stk_contract(), &details), "abc");
}

// === parse_market_rule_ids ===

/// Input, then the ids it decodes to or the token the error names.
type MarketRuleIdsCase = (Option<&'static str>, Result<Vec<i32>, &'static str>);

#[test]
fn parse_market_rule_ids_table() {
    // Ok rows decode; Err rows name the offending token.
    let cases: [MarketRuleIdsCase; 9] = [
        (None, Ok(vec![])),
        (Some(""), Ok(vec![])),
        (Some("26"), Ok(vec![26])),
        (Some("26,26,239"), Ok(vec![26, 26, 239])),
        (Some("26, 239"), Ok(vec![26, 239])),
        (Some("abc"), Err("abc")),
        (Some("26,,239"), Err("")),
        (Some("26,2147483648"), Err("2147483648")),
        (Some("26.0"), Err("26.0")),
    ];
    for (input, expected) in cases {
        match (parse_market_rule_ids(input), expected) {
            (Ok(ids), Ok(want)) => assert_eq!(ids, want, "input {input:?}"),
            (Err(Error::Parse { value, reason: msg, .. }), Err(token)) => {
                assert_eq!(value, token, "input {input:?}");
                assert!(msg.contains("invalid market rule id"), "input {input:?}: {msg}");
                assert!(msg.contains(&format!("{:?}", input.unwrap())), "reason names the list: {msg}");
            }
            (got, want) => panic!("input {input:?}: expected {want:?}, got {got:?}"),
        }
    }
}

#[test]
fn decode_contract_details_types_underlying_security_type() {
    let cases = [
        (Some("STK"), Some(SecurityType::Stock)),
        (Some("FUT"), Some(SecurityType::Future)),
        (Some("IND"), Some(SecurityType::Index)),
        (Some("NEWTYPE"), Some(SecurityType::Unknown("NEWTYPE".into()))),
        (Some(""), None),
        (None, None),
    ];
    for (input, expected) in cases {
        let details = proto::ContractDetails {
            under_sec_type: input.map(Into::into),
            ..Default::default()
        };
        let decoded = decode_contract_and_details(&stk_contract(), &details).unwrap();

        assert_eq!(decoded.underlying_security_type, expected, "input {input:?}");
    }
}

/// Live shapes (docs/wire-facts/contracts.md): `YYYYMM` and `YYYYMMDD` on a derivative, empty on
/// a stock. Other text is kept, not a decode error.
#[test]
fn decode_contract_details_types_contract_month_and_real_expiration_date() {
    let month = |y, m| Some(Expiry::Month(ContractMonth::new(y, m).unwrap()));
    let date = |y, m, d| Some(Expiry::Date(ExpirationDate::new(y, m, d).unwrap()));
    let cases = [
        // CL CLF7: contract month 202701, expiring 20261221.
        (Some("202701"), Some("20261221"), month(2027, 1), date(2026, 12, 21)),
        (Some(""), Some(""), None, None),
        (None, None, None, None),
        (
            Some("2027-01"),
            Some("bogus"),
            Some(Expiry::Unknown("2027-01".into())),
            Some(Expiry::Unknown("bogus".into())),
        ),
    ];
    for (contract_month, real_expiration_date, expected_month, expected_date) in cases {
        let details = proto::ContractDetails {
            contract_month: contract_month.map(Into::into),
            real_expiration_date: real_expiration_date.map(Into::into),
            ..Default::default()
        };
        let decoded = decode_contract_and_details(&stk_contract(), &details).unwrap();

        assert_eq!(decoded.contract_month, expected_month, "contract_month {contract_month:?}");
        assert_eq!(
            decoded.real_expiration_date, expected_date,
            "real_expiration_date {real_expiration_date:?}"
        );
    }
}

/// Codes from a live `reqMatchingSymbols` sweep (server 226), plus one the crate doesn't model.
#[test]
fn decode_symbol_samples_types_derivative_security_types() {
    let cases: [(&[&str], Vec<SecurityType>); 4] = [
        (
            &["CFD", "OPT", "WAR", "BAG", "FUT", "FOP"],
            vec![
                SecurityType::CFD,
                SecurityType::Option,
                SecurityType::Warrant,
                SecurityType::Spread,
                SecurityType::Future,
                SecurityType::FuturesOption,
            ],
        ),
        (
            &["IOPT", "EC", "NEWTYPE"],
            vec![
                SecurityType::StructuredProduct,
                SecurityType::EventContract,
                SecurityType::Unknown("NEWTYPE".into()),
            ],
        ),
        (&["OPT", ""], vec![SecurityType::Option]),
        (&[], vec![]),
    ];
    for (input, expected) in cases {
        let proto_msg = crate::proto::SymbolSamples {
            contract_descriptions: vec![crate::proto::ContractDescription {
                contract: None,
                derivative_sec_types: input.iter().map(|s| s.to_string()).collect(),
            }],
            ..Default::default()
        };
        let result = decode_symbol_samples_proto(proto_msg).unwrap();

        assert_eq!(result[0].derivative_security_types, expected, "input {input:?}");
    }
}

#[test]
fn decode_contract_details_parses_market_rule_ids() {
    let details = proto::ContractDetails {
        valid_exchanges: Some("SMART,NYSE".into()),
        market_rule_ids: Some("26,239".into()),
        ..Default::default()
    };
    let decoded = decode_contract_and_details(&stk_contract(), &details).unwrap();

    assert_eq!(decoded.valid_exchanges, vec!["SMART", "NYSE"]);
    assert_eq!(decoded.market_rule_ids, vec![26, 239]);
}

#[test]
fn decode_contract_details_rejects_malformed_market_rule_id() {
    let details = proto::ContractDetails {
        market_rule_ids: Some("26,abc".into()),
        ..Default::default()
    };
    assert!(matches!(
        decode_contract_and_details(&stk_contract(), &details),
        Err(Error::Parse { value, .. }) if value == "abc"
    ));
}

/// Values from a live ForecastEx `FF` contract (server 226); other contracts omit all three.
#[test]
fn decode_contract_details_reads_event_contract_fields() {
    let question = "Will the US Fed Funds Target Rate be set above 3.125% at the FOMC meeting ending January 27, 2027?";
    let event = proto::ContractDetails {
        event_contract1: Some("US Fed Funds Target Rate".into()),
        event_contract_description1: Some("FF Jan28'27 3.125".into()),
        event_contract_description2: Some(question.into()),
        ..Default::default()
    };
    let cases = [
        ("event contract", event, ["US Fed Funds Target Rate", "FF Jan28'27 3.125", question]),
        ("stock", proto::ContractDetails::default(), ["", "", ""]),
    ];
    for (label, proto_details, [topic, description, question]) in cases {
        // The decoder reads these fields regardless of security type.
        let details = decode_contract_and_details(&stk_contract(), &proto_details).unwrap();
        assert_eq!(details.event_contract_topic, topic, "{label}");
        assert_eq!(details.event_contract_description, description, "{label}");
        assert_eq!(details.event_contract_question, question, "{label}");
    }
}

/// Rows modeled on the live capture in `docs/wire-facts/contracts.md` (server 226): AAPL sent all
/// three, futures, forex and crypto rows only `min_algo_size`.
#[test]
fn decode_contract_details_reads_min_algo_size_and_precisions() {
    let stock = proto::ContractDetails {
        min_algo_size: Some("0".into()),
        last_price_precision: Some("0.000001".into()),
        last_size_precision: Some("0.000001".into()),
        ..Default::default()
    };
    let future = proto::ContractDetails {
        min_algo_size: Some("0".into()),
        ..Default::default()
    };
    let cases = [
        ("stock", stock, [Some(0.0), Some(0.000001), Some(0.000001)]),
        ("future", future, [Some(0.0), None, None]),
        ("absent", proto::ContractDetails::default(), [None, None, None]),
    ];
    for (label, proto_details, [min_algo_size, last_price_precision, last_size_precision]) in cases {
        let details = decode_contract_and_details(&stk_contract(), &proto_details).unwrap();
        assert_eq!(details.min_algo_size, min_algo_size, "{label}");
        assert_eq!(details.last_price_precision, last_price_precision, "{label}");
        assert_eq!(details.last_size_precision, last_size_precision, "{label}");
    }
}

#[test]
fn decode_contract_details_rejects_malformed_min_algo_size_and_precisions() {
    let malformed = || Some("abc".to_string());
    let cases = [
        proto::ContractDetails {
            min_algo_size: malformed(),
            ..Default::default()
        },
        proto::ContractDetails {
            last_price_precision: malformed(),
            ..Default::default()
        },
        proto::ContractDetails {
            last_size_precision: malformed(),
            ..Default::default()
        },
    ];
    for details in cases {
        assert_decimal_parse_error(decode_contract_and_details(&stk_contract(), &details), "abc");
    }
}

// === ContractDetails size rules are optional (issue #716) ===

#[test]
fn decode_contract_details_absent_size_rules_are_none() {
    // Contracts without size rules omit these entirely; `0.0` would have been a
    // nonsense size increment.
    let details = decode_contract_and_details(&stk_contract(), &proto::ContractDetails::default()).unwrap();

    assert_eq!(details.min_size, None);
    assert_eq!(details.size_increment, None);
    assert_eq!(details.suggested_size_increment, None);
}

#[test]
fn decode_contract_details_preserves_fractional_size_increment() {
    let details = proto::ContractDetails {
        size_increment: Some("0.0001".into()),
        ..Default::default()
    };
    let decoded = decode_contract_and_details(&stk_contract(), &details).unwrap();

    assert_eq!(decoded.size_increment, Some(0.0001));
}

// === Fund enums: absent is unset, unknown keeps its code (#1071) ===

#[test]
fn decode_contract_details_fund_enums() {
    struct Case {
        name: &'static str,
        policy: Option<&'static str>,
        asset: Option<&'static str>,
        want_policy: Option<FundDistributionPolicyIndicator>,
        want_asset: Option<FundAssetType>,
    }
    let cases = [
        Case {
            name: "absent",
            policy: None,
            asset: None,
            want_policy: None,
            want_asset: None,
        },
        Case {
            name: "empty",
            policy: Some(""),
            asset: Some(""),
            want_policy: None,
            want_asset: None,
        },
        Case {
            name: "known",
            policy: Some("Y"),
            asset: Some("004"),
            want_policy: Some(FundDistributionPolicyIndicator::IncomeFund),
            want_asset: Some(FundAssetType::Equity),
        },
        Case {
            name: "unknown",
            policy: Some("Z"),
            asset: Some("008"),
            want_policy: Some(FundDistributionPolicyIndicator::Unknown("Z".into())),
            want_asset: Some(FundAssetType::Unknown("008".into())),
        },
    ];
    for case in cases {
        let details = proto::ContractDetails {
            fund_distribution_policy_indicator: case.policy.map(Into::into),
            fund_asset_type: case.asset.map(Into::into),
            ..Default::default()
        };
        let decoded = decode_contract_and_details(&stk_contract(), &details).unwrap();
        assert_eq!(decoded.fund_distribution_policy_indicator, case.want_policy, "{}: policy", case.name);
        assert_eq!(decoded.fund_asset_type, case.want_asset, "{}: asset", case.name);
    }
}
