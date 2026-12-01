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
fn scanner_subscription_deserializes_the_5x_unset_row_count_as_none() {
    let mut json = serde_json::to_value(ScannerSubscription::new("STK", "TOP_PERC_GAIN")).unwrap();
    let cases = [
        (serde_json::json!(-1), None),
        (serde_json::Value::Null, None),
        (serde_json::json!(10), Some(10)),
        (serde_json::json!(0), Some(0)),
    ];
    for (wire, expected) in cases {
        json["number_of_rows"] = wire.clone();
        let decoded: ScannerSubscription = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(decoded.number_of_rows, expected, "number_of_rows {wire}");
    }

    assert!(json.as_object_mut().unwrap().remove("number_of_rows").is_some());
    let decoded: ScannerSubscription = serde_json::from_value(json).unwrap();
    assert_eq!(decoded.number_of_rows, None, "number_of_rows missing");
}
