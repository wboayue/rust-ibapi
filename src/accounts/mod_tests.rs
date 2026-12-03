use super::*;

#[test]
fn account_summary_tags_all_holds_ledger_all_not_ledger() {
    let all = AccountSummaryTags::ALL;
    assert!(all.contains(&AccountSummaryTags::LEDGER_ALL));
    assert!(!all.contains(&AccountSummaryTags::LEDGER));
    assert!(all.contains(&AccountSummaryTags::REG_T_EQUITY));
    assert!(all.contains(&AccountSummaryTags::REG_T_MARGIN));
    assert_eq!(all.len(), 30, "every tag constant except LEDGER");
}

#[test]
fn ledger_prefix_split() {
    // (key, has_ledger_prefix, base_key)
    let cases = [
        ("$LEDGER-AccruedCash", true, "AccruedCash"),
        ("AccruedCash", false, "AccruedCash"),
        ("$LEDGER:USD", false, "$LEDGER:USD"),
        ("$ledger-AccruedCash", false, "$ledger-AccruedCash"),
        ("$LEDGER-", true, ""),
        ("", false, ""),
    ];
    for (key, prefixed, base) in cases {
        let value = AccountMultiValue {
            key: key.to_string(),
            ..Default::default()
        };
        assert_eq!(value.has_ledger_prefix(), prefixed, "{key}");
        assert_eq!(value.base_key(), base, "{key}");
    }
}

#[test]
fn fa_data_type_round_trip() {
    use crate::common::test_utils::wire_enum::check_integer_wire_enum;

    check_integer_wire_enum(&[(FaDataType::Groups, 1), (FaDataType::AccountAliases, 3)], 2);
}

#[test]
fn server_log_level_round_trip() {
    use crate::common::test_utils::wire_enum::check_integer_wire_enum;

    check_integer_wire_enum(
        &[
            (ServerLogLevel::System, 1),
            (ServerLogLevel::Error, 2),
            (ServerLogLevel::Warning, 3),
            (ServerLogLevel::Info, 4),
            (ServerLogLevel::Detail, 5),
        ],
        0,
    );
}

#[test]
fn model_code_serde() {
    use serde_json::{json, Value};

    // (case, field value, serialized value); loading the serialized value gives the row back
    let rows: [(&str, Option<&str>, Value); 2] = [("none is null", None, Value::Null), ("some is a string", Some("Tech"), json!("Tech"))];
    for (case, value, serialized) in rows {
        let position = PositionMulti {
            model_code: value.map(String::from),
            ..Default::default()
        };
        let json = serde_json::to_value(&position).unwrap();
        assert_eq!(json["model_code"], serialized, "PositionMulti {case}");
        assert_eq!(serde_json::from_value::<PositionMulti>(json).unwrap(), position, "PositionMulti {case}");

        let row = AccountMultiValue {
            model_code: value.map(String::from),
            ..Default::default()
        };
        let json = serde_json::to_value(&row).unwrap();
        assert_eq!(json["model_code"], serialized, "AccountMultiValue {case}");
        assert_eq!(
            serde_json::from_value::<AccountMultiValue>(json).unwrap(),
            row,
            "AccountMultiValue {case}"
        );
    }

    // 5.x wrote `""` for no model code; it loads as `None`, as do `null` and a missing key.
    let loads: [(&str, Option<Value>); 3] = [("missing key", None), ("null", Some(Value::Null)), ("empty string", Some(json!("")))];
    for (case, stored) in loads {
        let mut position = serde_json::to_value(PositionMulti::default()).unwrap();
        let mut row = serde_json::to_value(AccountMultiValue::default()).unwrap();
        for json in [&mut position, &mut row] {
            let fields = json.as_object_mut().unwrap();
            match &stored {
                Some(value) => fields.insert("model_code".into(), value.clone()),
                None => fields.remove("model_code"),
            };
        }
        assert_eq!(
            serde_json::from_value::<PositionMulti>(position).unwrap().model_code,
            None,
            "PositionMulti {case}"
        );
        assert_eq!(
            serde_json::from_value::<AccountMultiValue>(row).unwrap().model_code,
            None,
            "AccountMultiValue {case}"
        );
    }
}

#[test]
fn unrealized_pnl_serde() {
    use serde_json::{json, Value};

    let unset = AccountPortfolioValue::default();
    let json = serde_json::to_value(&unset).unwrap();
    assert_eq!(json["unrealized_pnl"], Value::Null);
    assert_eq!(serde_json::from_value::<AccountPortfolioValue>(json).unwrap(), unset);

    // 5.x wrote `0.0` for a figure TWS left out; it loads as a value, not `None`.
    let mut stored = serde_json::to_value(&unset).unwrap();
    stored["unrealized_pnl"] = json!(0.0);
    assert_eq!(serde_json::from_value::<AccountPortfolioValue>(stored).unwrap().unrealized_pnl, Some(0.0));
}
