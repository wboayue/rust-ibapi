use crate::common::test_utils::helpers::{assert_decimal_parse_error, assert_missing_field};

#[test]
fn decode_server_time_proto_via_builder() {
    use crate::testdata::builders::accounts::current_time;
    use crate::testdata::builders::ResponseProtoEncoder;
    use time::macros::datetime;

    let p = current_time().timestamp(1678890000).to_proto();
    let result = super::decode_server_time_proto(p).unwrap();
    assert_eq!(result, datetime!(2023-03-15 14:20:00 UTC));
}

#[test]
fn decode_server_time_millis_proto_via_builder() {
    use crate::testdata::builders::accounts::current_time_in_millis;
    use crate::testdata::builders::ResponseProtoEncoder;
    use time::macros::datetime;

    let p = current_time_in_millis().millis(1_678_890_000_123).to_proto();
    let result = super::decode_server_time_millis_proto(p).unwrap();
    assert_eq!(result, datetime!(2023-03-15 14:20:00.123 UTC));
}

#[test]
fn decode_account_update_time_proto_works() {
    let proto_msg = crate::proto::AccountUpdateTime {
        time_stamp: Some("12:34:56".into()),
    };

    let result = super::decode_account_update_time_proto(proto_msg).unwrap();
    assert_eq!(result.timestamp, "12:34:56");
}

#[test]
fn decode_position_proto_works() {
    let proto_msg = crate::proto::Position {
        account: Some("DU1234".into()),
        contract: Some(crate::proto::Contract {
            con_id: Some(265598),
            symbol: Some("AAPL".into()),
            sec_type: Some("STK".into()),
            exchange: Some("SMART".into()),
            currency: Some("USD".into()),
            ..Default::default()
        }),
        position: Some("100".into()),
        avg_cost: Some(150.25),
    };

    let result = super::decode_position_proto(proto_msg).unwrap();
    assert_eq!(result.account, "DU1234");
    assert_eq!(result.contract.contract_id, 265598);
    assert_eq!(result.contract.symbol.to_string(), "AAPL");
    assert_eq!(result.position, 100.0);
    assert_eq!(result.average_cost, 150.25);
}

#[test]
fn decode_position_proto_via_builder() {
    use crate::testdata::builders::positions::position;
    use crate::testdata::builders::ResponseProtoEncoder;

    let p = position()
        .account("DU1234")
        .contract_id(265598)
        .symbol("AAPL")
        .exchange("SMART")
        .position(100.0)
        .average_cost(150.25)
        .to_proto();

    let result = super::decode_position_proto(p).unwrap();

    assert_eq!(result.account, "DU1234");
    assert_eq!(result.contract.contract_id, 265598);
    assert_eq!(result.contract.symbol.to_string(), "AAPL");
    assert_eq!(result.contract.exchange.to_string(), "SMART");
    assert_eq!(result.position, 100.0);
    assert_eq!(result.average_cost, 150.25);
}

#[test]
fn decode_pnl_proto_works() {
    let proto_msg = crate::proto::PnL {
        req_id: Some(1),
        daily_pn_l: Some(1234.56),
        unrealized_pn_l: Some(500.0),
        realized_pn_l: Some(f64::MAX),
    };

    let result = super::decode_pnl_proto(proto_msg).unwrap();
    assert_eq!(result.daily_pnl, Some(1234.56));
    assert_eq!(result.unrealized_pnl, Some(500.0));
    assert_eq!(result.realized_pnl, None); // f64::MAX (C#'s unset sentinel) reads as unset
}

#[test]
fn decode_account_value_proto_works() {
    let proto_msg = crate::proto::AccountValue {
        key: Some("NetLiquidation".into()),
        value: Some("100000".into()),
        currency: Some("USD".into()),
        account_name: Some("DU1234".into()),
    };

    let result = super::decode_account_value_proto(proto_msg).unwrap();
    assert_eq!(result.key, "NetLiquidation");
    assert_eq!(result.value, "100000");
    assert_eq!(result.currency, "USD");
    assert_eq!(result.account, Some("DU1234".into()));
}

#[test]
fn decode_account_portfolio_value_proto_works() {
    let proto_msg = crate::proto::PortfolioValue {
        contract: Some(crate::proto::Contract {
            sec_type: Some("STK".into()),
            con_id: Some(265598),
            symbol: Some("AAPL".into()),
            ..Default::default()
        }),
        position: Some("100".into()),
        market_price: Some(150.0),
        market_value: Some(15000.0),
        average_cost: Some(145.0),
        unrealized_pnl: Some(500.0),
        realized_pnl: Some(0.0),
        account_name: Some("DU1234".into()),
    };

    let result = super::decode_account_portfolio_value_proto(proto_msg).unwrap();
    assert_eq!(result.contract.contract_id, 265598);
    assert_eq!(result.position, 100.0);
    assert_eq!(result.market_price, 150.0);
    assert_eq!(result.unrealized_pnl, Some(500.0));
    assert_eq!(result.account, Some("DU1234".into()));
}

/// TWS left `unrealized_pnl` out of a flat crypto position's row (live 2026-11-15,
/// `docs/wire-facts/accounts.md`). Absent decodes as `None`; an explicit `0.0` stays a value.
#[test]
fn decode_account_portfolio_value_unrealized_pnl() {
    use crate::testdata::builders::accounts::portfolio_value;
    use crate::testdata::builders::ResponseProtoEncoder;

    for (wire, expected) in [(None, None), (Some(f64::MAX), None), (Some(0.0), Some(0.0)), (Some(-44.54), Some(-44.54))] {
        let p = portfolio_value().unrealized_pnl(wire).to_proto();
        let result = super::decode_account_portfolio_value_proto(p).unwrap();
        assert_eq!(result.unrealized_pnl, expected, "{wire:?}");
    }
}

/// TWS left `model_code` out of every row of requests that named none, on an account
/// without models (live 2026-11-15, `docs/wire-facts/accounts.md`). Absent and empty both
/// decode as `None`.
#[test]
fn decode_multi_rows_model_code() {
    use crate::testdata::builders::accounts::account_update_multi;
    use crate::testdata::builders::positions::position_multi;
    use crate::testdata::builders::ResponseProtoEncoder;

    for (wire, expected) in [(None, None), (Some(""), None), (Some("Tech"), Some("Tech"))] {
        let p = crate::proto::PositionMulti {
            model_code: wire.map(String::from),
            ..position_multi().to_proto()
        };
        let result = super::decode_position_multi_proto(p).unwrap();
        assert_eq!(result.model_code.as_deref(), expected, "PositionMulti {wire:?}");

        let p = crate::proto::AccountUpdateMulti {
            model_code: wire.map(String::from),
            ..account_update_multi().to_proto()
        };
        let result = super::decode_account_multi_value_proto(p).unwrap();
        assert_eq!(result.model_code.as_deref(), expected, "AccountUpdateMulti {wire:?}");
    }
}

#[test]
fn decode_pnl_single_proto_works() {
    let proto_msg = crate::proto::PnLSingle {
        req_id: Some(1),
        position: Some("500".into()),
        daily_pn_l: Some(1000.0),
        unrealized_pn_l: Some(2000.0),
        realized_pn_l: Some(500.0),
        value: Some(75000.0),
    };

    let result = super::decode_pnl_single_proto(proto_msg).unwrap();
    assert_eq!(result.position, 500.0);
    assert_eq!(result.daily_pnl, Some(1000.0));
    assert_eq!(result.unrealized_pnl, Some(2000.0));
    assert_eq!(result.realized_pnl, Some(500.0));
    assert_eq!(result.value, Some(75000.0));
}

/// TWS omits a figure it has no value for (live 2026-11-05, `docs/wire-facts/accounts.md`).
/// `f64::MAX`, the C# client's own sentinel for an omitted figure, is never sent by TWS but is
/// read as unset too, defensively. Both decode as `None`.
#[test]
fn decode_pnl_unset_values() {
    use crate::testdata::builders::accounts::{pnl, pnl_single};
    use crate::testdata::builders::ResponseProtoEncoder;

    for unset in [None, Some(f64::MAX)] {
        let p = pnl().daily_pnl(unset).unrealized_pnl(unset).realized_pnl(unset).to_proto();
        let pnl = super::decode_pnl_proto(p).unwrap();
        assert_eq!(pnl.daily_pnl, None, "{unset:?}");
        assert_eq!(pnl.unrealized_pnl, None, "{unset:?}");
        assert_eq!(pnl.realized_pnl, None, "{unset:?}");

        let p = pnl_single()
            .position(500.0)
            .daily_pnl(unset)
            .unrealized_pnl(unset)
            .realized_pnl(unset)
            .value(unset)
            .to_proto();
        let single = super::decode_pnl_single_proto(p).unwrap();
        assert_eq!(single.position, 500.0);
        assert_eq!(single.daily_pnl, None, "{unset:?}");
        assert_eq!(single.unrealized_pnl, None, "{unset:?}");
        assert_eq!(single.realized_pnl, None, "{unset:?}");
        assert_eq!(single.value, None, "{unset:?}");
    }
}

#[test]
fn decode_account_summary_proto_works() {
    let proto_msg = crate::proto::AccountSummary {
        req_id: Some(1),
        account: Some("DU1234".into()),
        tag: Some("NetLiquidation".into()),
        value: Some("100000".into()),
        currency: Some("USD".into()),
    };

    let result = super::decode_account_summary_proto(proto_msg).unwrap();
    assert_eq!(result.account, "DU1234");
    assert_eq!(result.tag, "NetLiquidation");
    assert_eq!(result.value, "100000");
    assert_eq!(result.currency, "USD");
}

#[test]
fn decode_position_multi_proto_works() {
    let proto_msg = crate::proto::PositionMulti {
        req_id: Some(1),
        account: Some("DU1234".into()),
        contract: Some(crate::proto::Contract {
            sec_type: Some("STK".into()),
            con_id: Some(265598),
            symbol: Some("AAPL".into()),
            ..Default::default()
        }),
        position: Some("50".into()),
        avg_cost: Some(148.5),
        model_code: Some("Tech".into()),
    };

    let result = super::decode_position_multi_proto(proto_msg).unwrap();
    assert_eq!(result.account, "DU1234");
    assert_eq!(result.contract.contract_id, 265598);
    assert_eq!(result.position, 50.0);
    assert_eq!(result.average_cost, 148.5);
    assert_eq!(result.model_code.as_deref(), Some("Tech"));
}

#[test]
fn decode_account_multi_value_proto_works() {
    let proto_msg = crate::proto::AccountUpdateMulti {
        req_id: Some(1),
        account: Some("DU1234".into()),
        model_code: Some("Tech".into()),
        key: Some("NetLiquidation".into()),
        value: Some("100000".into()),
        currency: Some("USD".into()),
    };

    let result = super::decode_account_multi_value_proto(proto_msg).unwrap();
    assert_eq!(result.account, "DU1234");
    assert_eq!(result.model_code.as_deref(), Some("Tech"));
    assert_eq!(result.key, "NetLiquidation");
    assert_eq!(result.value, "100000");
    assert_eq!(result.currency, "USD");
}

// === Builder → production proto decoder integration tests ===
//
// Each test confirms that bytes produced by a typed builder decode through the
// real production proto decoder into a domain object whose fields match the
// builder setters. This is the "useful in the context of bytes captured and
// verified" pattern — anything the builder gets wrong about wire layout fails
// here, not in a self-loop.

#[test]
fn decode_position_multi_proto_via_builder() {
    use crate::testdata::builders::positions::position_multi;
    use crate::testdata::builders::ResponseProtoEncoder;

    let p = position_multi()
        .request_id(42)
        .account("DU8")
        .contract_id(265598)
        .symbol("AAPL")
        .position(50.0)
        .average_cost(148.5)
        .model_code("Tech")
        .to_proto();

    let result = super::decode_position_multi_proto(p).unwrap();

    assert_eq!(result.account, "DU8");
    assert_eq!(result.contract.contract_id, 265598);
    assert_eq!(result.contract.symbol.to_string(), "AAPL");
    assert_eq!(result.position, 50.0);
    assert_eq!(result.average_cost, 148.5);
    assert_eq!(result.model_code.as_deref(), Some("Tech"));
}

#[test]
fn decode_account_value_proto_via_builder() {
    use crate::testdata::builders::accounts::account_value;
    use crate::testdata::builders::ResponseProtoEncoder;

    let p = account_value()
        .key("NetLiquidation")
        .value("100000")
        .currency("USD")
        .account("DU1")
        .to_proto();

    let result = super::decode_account_value_proto(p).unwrap();

    assert_eq!(result.key, "NetLiquidation");
    assert_eq!(result.value, "100000");
    assert_eq!(result.currency, "USD");
    assert_eq!(result.account, Some("DU1".into()));
}

#[test]
fn decode_account_summary_proto_via_builder() {
    use crate::testdata::builders::accounts::account_summary;
    use crate::testdata::builders::ResponseProtoEncoder;

    let p = account_summary()
        .request_id(7)
        .account("DU1234")
        .tag("NetLiquidation")
        .value("99500")
        .currency("USD")
        .to_proto();

    let result = super::decode_account_summary_proto(p).unwrap();

    assert_eq!(result.account, "DU1234");
    assert_eq!(result.tag, "NetLiquidation");
    assert_eq!(result.value, "99500");
    assert_eq!(result.currency, "USD");
}

#[test]
fn decode_account_multi_value_proto_via_builder() {
    use crate::testdata::builders::accounts::account_update_multi;
    use crate::testdata::builders::ResponseProtoEncoder;

    let p = account_update_multi()
        .account("DU1")
        .model_code("Tech")
        .key("NetLiquidation")
        .value("100000")
        .currency("USD")
        .to_proto();

    let result = super::decode_account_multi_value_proto(p).unwrap();

    assert_eq!(result.account, "DU1");
    assert_eq!(result.model_code.as_deref(), Some("Tech"));
    assert_eq!(result.key, "NetLiquidation");
    assert_eq!(result.value, "100000");
    assert_eq!(result.currency, "USD");
}

#[test]
fn decode_account_multi_value_proto_keeps_ledger_prefix() {
    use crate::testdata::builders::accounts::account_update_multi;
    use crate::testdata::builders::ResponseProtoEncoder;

    let p = account_update_multi().key("$LEDGER-CashBalance").currency("BASE").to_proto();

    let result = super::decode_account_multi_value_proto(p).unwrap();

    assert_eq!(result.key, "$LEDGER-CashBalance");
    assert!(result.has_ledger_prefix());
    assert_eq!(result.base_key(), "CashBalance");
}

#[test]
fn decode_pnl_proto_via_builder() {
    use crate::testdata::builders::accounts::pnl;
    use crate::testdata::builders::ResponseProtoEncoder;

    let p = pnl()
        .daily_pnl(Some(1234.56))
        .unrealized_pnl(Some(500.0))
        .realized_pnl(Some(250.0))
        .to_proto();

    let result = super::decode_pnl_proto(p).unwrap();

    assert_eq!(result.daily_pnl, Some(1234.56));
    assert_eq!(result.unrealized_pnl, Some(500.0));
    assert_eq!(result.realized_pnl, Some(250.0));
}

#[test]
fn decode_pnl_single_proto_via_builder() {
    use crate::testdata::builders::accounts::pnl_single;
    use crate::testdata::builders::ResponseProtoEncoder;

    let p = pnl_single()
        .position(500.0)
        .daily_pnl(Some(1000.0))
        .unrealized_pnl(Some(2000.0))
        .realized_pnl(Some(500.0))
        .value(Some(75000.0))
        .to_proto();

    let result = super::decode_pnl_single_proto(p).unwrap();

    assert_eq!(result.position, 500.0);
    assert_eq!(result.daily_pnl, Some(1000.0));
    assert_eq!(result.unrealized_pnl, Some(2000.0));
    assert_eq!(result.realized_pnl, Some(500.0));
    assert_eq!(result.value, Some(75000.0));
}

#[test]
fn decode_managed_accounts_proto_works() {
    let proto_msg = crate::proto::ManagedAccounts {
        accounts_list: Some("DU1111,DU2222,DU3333".into()),
    };

    let result = super::decode_managed_accounts_proto(proto_msg).unwrap();
    assert_eq!(result, vec!["DU1111", "DU2222", "DU3333"]);
}

#[test]
fn decode_managed_accounts_proto_skips_empty() {
    // Trailing comma is the wire shape TWS sometimes emits; empty fields filtered out.
    let proto_msg = crate::proto::ManagedAccounts {
        accounts_list: Some("DU1111,,DU2222,".into()),
    };

    let result = super::decode_managed_accounts_proto(proto_msg).unwrap();
    assert_eq!(result, vec!["DU1111", "DU2222"]);
}

#[test]
fn decode_managed_accounts_proto_empty_list() {
    let proto_msg = crate::proto::ManagedAccounts { accounts_list: None };

    let result = super::decode_managed_accounts_proto(proto_msg).unwrap();
    assert!(result.is_empty());
}

#[test]
fn decode_family_codes_proto_works() {
    let proto_msg = crate::proto::FamilyCodes {
        family_codes: vec![
            crate::proto::FamilyCode {
                account_id: Some("DU1111".into()),
                family_code: Some("FAM_A".into()),
            },
            crate::proto::FamilyCode {
                account_id: Some("DU2222".into()),
                family_code: Some("FAM_B".into()),
            },
        ],
    };

    let result = super::decode_family_codes_proto(proto_msg).unwrap();
    assert_eq!(result.len(), 2);
    assert_eq!(result[0].account, "DU1111");
    assert_eq!(result[0].family_code, "FAM_A");
    assert_eq!(result[1].account, "DU2222");
    assert_eq!(result[1].family_code, "FAM_B");
}

#[test]
fn decode_family_codes_proto_empty() {
    let proto_msg = crate::proto::FamilyCodes { family_codes: vec![] };

    let result = super::decode_family_codes_proto(proto_msg).unwrap();
    assert!(result.is_empty());
}

#[test]
fn decode_soft_dollar_tiers_proto_round_trip() {
    let p = crate::proto::SoftDollarTiers {
        req_id: Some(1),
        soft_dollar_tiers: vec![
            crate::proto::SoftDollarTier {
                name: Some("Tier1".into()),
                value: Some("v1".into()),
                display_name: Some("Tier 1".into()),
            },
            crate::proto::SoftDollarTier {
                name: Some("Tier2".into()),
                value: Some("v2".into()),
                display_name: Some("Tier 2".into()),
            },
        ],
    };
    let tiers = super::decode_soft_dollar_tiers_proto(p).unwrap();
    assert_eq!(tiers.len(), 2);
    assert_eq!(tiers[0].name, "Tier1");
    assert_eq!(tiers[1].display_name, "Tier 2");
}

#[test]
fn decode_user_info_proto_round_trip() {
    let p = crate::proto::UserInfo {
        req_id: Some(1),
        white_branding_id: Some("brand-xyz".into()),
    };
    let info = super::decode_user_info_proto(p).unwrap();
    assert_eq!(info.white_branding_id, "brand-xyz");
}

#[test]
fn decode_receive_fa_proto_round_trip() {
    use crate::accounts::FaDataType;

    let p = crate::proto::ReceiveFa {
        fa_data_type: Some(FaDataType::Groups as i32),
        xml: Some("<groups/>".into()),
    };
    let cfg = super::decode_receive_fa_proto(p).unwrap();
    assert_eq!(cfg.fa_data_type, FaDataType::Groups);
    assert_eq!(cfg.xml, "<groups/>");
}

#[test]
fn decode_receive_fa_rejects_invalid_fa_data_type() {
    let p = crate::proto::ReceiveFa {
        fa_data_type: Some(2),
        xml: Some("<bad/>".into()),
    };
    let err = super::decode_receive_fa_proto(p).unwrap_err();
    assert!(matches!(err, super::Error::Parse { .. }), "got {err:?}");
}

#[test]
fn decode_receive_fa_rejects_missing_fa_data_type() {
    let p = crate::proto::ReceiveFa {
        fa_data_type: None,
        xml: Some("<groups/>".into()),
    };
    let err = super::decode_receive_fa_proto(p).unwrap_err();
    assert!(matches!(err, super::Error::Parse { .. }), "got {err:?}");
}

#[test]
fn decode_replace_fa_end_proto_round_trip() {
    let p = crate::proto::ReplaceFaEnd {
        req_id: Some(7),
        text: Some("done".into()),
    };
    let result = super::decode_replace_fa_end_proto(p).unwrap();
    assert_eq!(result.text, "done");
}

#[test]
fn decode_verify_message_api_proto_round_trip() {
    let p = crate::proto::VerifyMessageApi {
        api_data: Some("payload".into()),
    };
    let challenge = super::decode_verify_message_api_proto(p).unwrap();
    assert_eq!(challenge.api_data, "payload");
}

#[test]
fn decode_verify_completed_proto_round_trip() {
    let p = crate::proto::VerifyCompleted {
        is_successful: Some(true),
        error_text: Some(String::new()),
    };
    let result = super::decode_verify_completed_proto(p).unwrap();
    assert!(result.is_successful);
    assert_eq!(result.error_text, "");
}

#[test]
fn decode_verify_completed_proto_failure_path() {
    let p = crate::proto::VerifyCompleted {
        is_successful: Some(false),
        error_text: Some("signature mismatch".into()),
    };
    let result = super::decode_verify_completed_proto(p).unwrap();
    assert!(!result.is_successful);
    assert_eq!(result.error_text, "signature mismatch");
}

// === decimal wire fields are routed through parse_optional_decimal (issue #716) ===

#[test]
fn decode_position_proto_preserves_fractional_position() {
    // Crypto and fractional-share accounts really do report these; the old
    // `parse_f64` path happened to handle them, but nothing pinned it.
    use crate::testdata::builders::positions::position;
    use crate::testdata::builders::ResponseProtoEncoder;

    let p = position().account("DU1234").contract_id(265598).position(0.5).to_proto();
    assert_eq!(super::decode_position_proto(p).unwrap().position, 0.5);
}

#[test]
fn decode_position_proto_rejects_malformed_position() {
    // The builder stringifies an f64, so a malformed wire value needs raw proto.
    let p = crate::proto::Position {
        account: Some("DU1234".into()),
        contract: Some(crate::proto::Contract {
            sec_type: Some("STK".into()),
            con_id: Some(265598),
            ..Default::default()
        }),
        position: Some("abc".into()),
        avg_cost: Some(150.25),
    };

    assert_decimal_parse_error(super::decode_position_proto(p), "abc");
}

#[test]
fn decode_position_multi_proto_rejects_malformed_position() {
    let p = crate::proto::PositionMulti {
        req_id: Some(9000),
        account: Some("DU1234".into()),
        model_code: Some("".into()),
        contract: Some(crate::proto::Contract {
            sec_type: Some("STK".into()),
            con_id: Some(265598),
            ..Default::default()
        }),
        position: Some("abc".into()),
        avg_cost: Some(150.25),
    };

    assert_decimal_parse_error(super::decode_position_multi_proto(p), "abc");
}

#[test]
fn decode_account_portfolio_value_proto_rejects_malformed_position() {
    let p = crate::proto::PortfolioValue {
        contract: Some(crate::proto::Contract {
            sec_type: Some("STK".into()),
            con_id: Some(265598),
            ..Default::default()
        }),
        position: Some("abc".into()),
        ..Default::default()
    };

    assert_decimal_parse_error(super::decode_account_portfolio_value_proto(p), "abc");
}

#[test]
fn decode_pnl_single_proto_rejects_malformed_position() {
    let p = crate::proto::PnLSingle {
        req_id: Some(9000),
        position: Some("abc".into()),
        ..Default::default()
    };

    assert_decimal_parse_error(super::decode_pnl_single_proto(p), "abc");
}

// Absent `contract` submessage: Error::Parse, not Contract::default(). The
// reference clients (EDecoder.cs PositionEventProtoBuf and siblings) return
// before the typed callback here.
#[test]
fn decode_position_frames_require_contract() {
    use crate::common::test_utils::helpers::constants::TEST_CONTRACT_ID;
    use crate::testdata::builders::accounts::portfolio_value;
    use crate::testdata::builders::positions::{position, position_multi};
    use crate::testdata::builders::ResponseProtoEncoder;

    let position = position().to_proto();
    let position_multi = position_multi().to_proto();
    let portfolio = portfolio_value().to_proto();
    let cases = [
        (
            "Position",
            super::decode_position_proto(position.clone()).map(|p| p.contract.contract_id),
            super::decode_position_proto(crate::proto::Position { contract: None, ..position }).map(|p| p.contract.contract_id),
        ),
        (
            "PositionMulti",
            super::decode_position_multi_proto(position_multi.clone()).map(|p| p.contract.contract_id),
            super::decode_position_multi_proto(crate::proto::PositionMulti {
                contract: None,
                ..position_multi
            })
            .map(|p| p.contract.contract_id),
        ),
        (
            "PortfolioValue",
            super::decode_account_portfolio_value_proto(portfolio.clone()).map(|p| p.contract.contract_id),
            super::decode_account_portfolio_value_proto(crate::proto::PortfolioValue { contract: None, ..portfolio }).map(|p| p.contract.contract_id),
        ),
    ];

    for (message, full, missing) in cases {
        let contract_id = full.unwrap_or_else(|e| panic!("{message} control frame must decode: {e}"));
        assert_eq!(contract_id, TEST_CONTRACT_ID, "{message}");
        assert_missing_field(missing, "contract", message);
    }
}

// Absent position quantity: Error::Parse, not a fabricated flat 0 (#1088).
// An explicit "0" is how TWS reports a closed position (live) and still decodes.
#[test]
fn decode_position_frames_require_position() {
    use crate::testdata::builders::accounts::{pnl_single, portfolio_value};
    use crate::testdata::builders::positions::{position, position_multi};
    use crate::testdata::builders::ResponseProtoEncoder;

    let position = position().to_proto();
    let position_multi = position_multi().to_proto();
    let portfolio = portfolio_value().to_proto();
    let pnl_single = pnl_single().to_proto();
    let zero = || Some("0".to_string());
    let cases = [
        (
            "Position",
            super::decode_position_proto(crate::proto::Position {
                position: zero(),
                ..position.clone()
            })
            .map(|p| p.position),
            super::decode_position_proto(crate::proto::Position { position: None, ..position }).map(|p| p.position),
        ),
        (
            "PositionMulti",
            super::decode_position_multi_proto(crate::proto::PositionMulti {
                position: zero(),
                ..position_multi.clone()
            })
            .map(|p| p.position),
            super::decode_position_multi_proto(crate::proto::PositionMulti {
                position: None,
                ..position_multi
            })
            .map(|p| p.position),
        ),
        (
            "PortfolioValue",
            super::decode_account_portfolio_value_proto(crate::proto::PortfolioValue {
                position: zero(),
                ..portfolio.clone()
            })
            .map(|p| p.position),
            super::decode_account_portfolio_value_proto(crate::proto::PortfolioValue { position: None, ..portfolio }).map(|p| p.position),
        ),
        (
            "PnLSingle",
            super::decode_pnl_single_proto(crate::proto::PnLSingle {
                position: zero(),
                ..pnl_single.clone()
            })
            .map(|p| p.position),
            super::decode_pnl_single_proto(crate::proto::PnLSingle {
                position: None,
                ..pnl_single
            })
            .map(|p| p.position),
        ),
    ];

    for (message, flat_result, missing) in cases {
        assert_eq!(
            flat_result.unwrap_or_else(|e| panic!("{message} flat frame must decode: {e}")),
            0.0,
            "{message}"
        );
        assert_missing_field(missing, "position", message);
    }
}

// An "unset" sentinel on position is treated as absent (C# maps both to MaxValue).
#[test]
fn decode_position_proto_rejects_unset_sentinel_position() {
    use crate::testdata::builders::positions::position;
    use crate::testdata::builders::ResponseProtoEncoder;

    let p = crate::proto::Position {
        position: Some("9223372036854775807".into()),
        ..position().to_proto()
    };
    assert_missing_field(super::decode_position_proto(p), "position", "Position");
}
