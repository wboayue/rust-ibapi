use super::*;
use time::macros::date;

#[test]
fn scanner_subscription_deserializes_without_filter_options() {
    let subscription = ScannerSubscription::new("STK", "TOP_PERC_GAIN");
    let mut json = serde_json::to_value(&subscription).unwrap();
    assert!(json.as_object_mut().unwrap().remove("filter_options").is_some());

    let decoded: ScannerSubscription = serde_json::from_value(json).unwrap();
    assert_eq!(decoded, subscription);
}

#[test]
fn scanner_subscription_serializes_a_maturity_date_as_yyyymmdd() {
    let subscription = ScannerSubscription {
        maturity_date_above: Some(date!(2030 - 01 - 01)),
        ..ScannerSubscription::new("BOND", "NEAR_MATURITY_DATE")
    };
    let json = serde_json::to_value(&subscription).unwrap();
    assert_eq!(json["maturity_date_above"], "20300101");
    assert_eq!(json["maturity_date_below"], serde_json::Value::Null);
    assert_eq!(json["instrument"], "BOND");

    let decoded: ScannerSubscription = serde_json::from_value(json).unwrap();
    assert_eq!(decoded, subscription);
}

#[test]
fn scanner_subscription_deserializes_without_maturity_dates() {
    let subscription = ScannerSubscription::new("STK", "TOP_PERC_GAIN");
    let mut json = serde_json::to_value(&subscription).unwrap();
    let object = json.as_object_mut().unwrap();
    assert!(object.remove("maturity_date_above").is_some());
    assert!(object.remove("maturity_date_below").is_some());

    let decoded: ScannerSubscription = serde_json::from_value(json).unwrap();
    assert_eq!(decoded, subscription);
}

#[test]
fn scanner_subscription_rejects_a_maturity_date_in_another_form() {
    let mut json = serde_json::to_value(ScannerSubscription::new("BOND", "NEAR_MATURITY_DATE")).unwrap();
    json["maturity_date_above"] = "2030-01-01".into();
    assert!(serde_json::from_value::<ScannerSubscription>(json).is_err());
}

#[cfg(feature = "utoipa")]
#[test]
fn scanner_subscription_schema_describes_maturity_dates_as_strings() {
    let schema = serde_json::to_value(<ScannerSubscription as utoipa::PartialSchema>::schema()).unwrap();
    for field in ["maturity_date_above", "maturity_date_below"] {
        let property = &schema["properties"][field];
        assert!(property["type"].to_string().contains("string"), "{field}: {property}");
        // utoipa's default for `time::Date` is `format: date` (ISO `2030-01-01`), which the
        // serialized `YYYYMMDD` text is not.
        assert!(property.get("format").is_none(), "{field}: {property}");
    }
}

#[test]
fn scanner_subscription_deserializes_5x_row_counts() {
    let mut json = serde_json::to_value(ScannerSubscription::new("STK", "TOP_PERC_GAIN")).unwrap();
    // Ok: the row count read; Err: text the deserialize error contains.
    type Expected = Result<Option<u16>, &'static str>;
    let cases: [(&str, serde_json::Value, Expected); 8] = [
        ("5.x unset", serde_json::json!(-1), Ok(None)),
        ("null", serde_json::Value::Null, Ok(None)),
        ("a count", serde_json::json!(10), Ok(Some(10))),
        ("zero, rejected when sent", serde_json::json!(0), Ok(Some(0))),
        ("largest u16", serde_json::json!(65535), Ok(Some(u16::MAX))),
        ("above u16: TWS's maximum anyway", serde_json::json!(65536), Ok(None)),
        ("5.x i32::MAX", serde_json::json!(i32::MAX), Ok(None)),
        ("negative, TWS's 162", serde_json::json!(-2), Err("can't be negative")),
    ];
    for (label, wire, expected) in cases {
        json["number_of_rows"] = wire;
        let decoded = serde_json::from_value::<ScannerSubscription>(json.clone()).map(|s| s.number_of_rows);
        match (decoded, expected) {
            (Ok(rows), Ok(want)) => assert_eq!(rows, want, "{label}"),
            (Err(err), Err(text)) => assert!(err.to_string().contains(text), "{label}: {err}"),
            (got, want) => panic!("{label}: got {got:?}, want {want:?}"),
        }
    }

    assert!(json.as_object_mut().unwrap().remove("number_of_rows").is_some());
    let decoded: ScannerSubscription = serde_json::from_value(json).unwrap();
    assert_eq!(decoded.number_of_rows, None, "number_of_rows missing");
}

/// The field is written as the `i64` it is read as, so it round-trips.
#[test]
fn scanner_subscription_row_count_round_trips() {
    for rows in [None, Some(0), Some(1), Some(u16::MAX)] {
        let subscription = ScannerSubscription {
            number_of_rows: rows,
            ..ScannerSubscription::new("STK", "TOP_PERC_GAIN")
        };
        let json = serde_json::to_string(&subscription).unwrap();
        let decoded: ScannerSubscription = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded.number_of_rows, rows, "{rows:?}");
    }
}
