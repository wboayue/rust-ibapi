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

/// Unset serializes as `null`; 6.x JSON, which wrote `0.0` for a figure TWS left out, loads as a
/// value, not `None`.
#[test]
fn unrealized_pnl_serde() {
    use serde_json::{json, Value};

    let unset = AccountPortfolioValue::default();
    let json = serde_json::to_value(&unset).unwrap();
    assert_eq!(json["unrealized_pnl"], Value::Null);
    assert_eq!(serde_json::from_value::<AccountPortfolioValue>(json).unwrap(), unset);

    let mut stored = serde_json::to_value(&unset).unwrap();
    stored["unrealized_pnl"] = json!(0.0);
    assert_eq!(serde_json::from_value::<AccountPortfolioValue>(stored).unwrap().unrealized_pnl, Some(0.0));
}
