use super::*;
use crate::contracts::TagValue;

#[test]
fn encode_subscription_params_sends_a_row_count_as_given() {
    // i32::MAX was once the "omit" sentinel; it is now an ordinary count.
    for rows in [1, 10, i32::MAX] {
        let subscription = ScannerSubscription {
            number_of_rows: Some(rows),
            ..ScannerSubscription::new("STK", "TOP_PERC_GAIN")
        };
        assert_eq!(encode_subscription_params(&subscription).number_of_rows, Some(rows));
    }
}

#[test]
fn encode_scanner_subscription_rejects_a_row_count_below_one() {
    use crate::builder::ValidationError;

    for rows in [0, -1, -2, i32::MIN] {
        let subscription = ScannerSubscription {
            number_of_rows: Some(rows),
            ..ScannerSubscription::new("STK", "TOP_PERC_GAIN")
        };
        match encode_scanner_subscription(9000, &subscription) {
            Err(Error::Validation(ValidationError::InvalidField { field, value, .. })) => {
                assert_eq!(field, "ScannerSubscription::number_of_rows");
                assert_eq!(value, rows.to_string());
            }
            other => panic!("{rows}: expected InvalidField, got {other:?}"),
        }
    }
    let one = ScannerSubscription {
        number_of_rows: Some(1),
        ..ScannerSubscription::new("STK", "TOP_PERC_GAIN")
    };
    assert!(encode_scanner_subscription(9000, &one).is_ok());
}

#[test]
fn encode_subscription_params_maps_filter_tags_to_options() {
    let subscription = ScannerSubscription {
        filter_options: vec![TagValue {
            tag: "changePercAbove".to_string(),
            value: "5".to_string(),
        }],
        ..ScannerSubscription::new("STK", "TOP_PERC_GAIN")
    };
    let proto = encode_subscription_params(&subscription);
    assert_eq!(
        proto.scanner_subscription_filter_options.get("changePercAbove").map(String::as_str),
        Some("5")
    );
    assert!(proto.scanner_subscription_options.is_empty());
}

#[test]
fn encode_subscription_params_sends_volume_fields_as_i64() {
    let subscription = ScannerSubscription {
        above_volume: Some(i64::from(i32::MAX) + 1),
        average_option_volume_above: Some(500),
        ..ScannerSubscription::new("STK", "TOP_PERC_GAIN")
    };
    let proto = encode_subscription_params(&subscription);
    assert_eq!(proto.above_volume, Some(2_147_483_648));
    assert_eq!(proto.average_option_volume_above, Some(500_i64));
}

#[test]
fn encode_subscription_params_sends_the_required_fields_and_no_location() {
    let proto = encode_subscription_params(&ScannerSubscription::new("STK", "TOP_PERC_GAIN"));
    assert_eq!(proto.instrument.as_deref(), Some("STK"));
    assert_eq!(proto.scan_code.as_deref(), Some("TOP_PERC_GAIN"));
    assert_eq!(proto.location_code, None);
    assert_eq!(proto.number_of_rows, None);
    assert!(proto.scanner_subscription_filter_options.is_empty());
}

#[test]
fn encode_subscription_params_formats_maturity_dates_as_yyyymmdd() {
    let unset = encode_subscription_params(&ScannerSubscription::new("BOND", "NEAR_MATURITY_DATE"));
    assert_eq!((unset.maturity_date_above, unset.maturity_date_below), (None, None));

    let subscription = ScannerSubscription {
        maturity_date_above: Some(time::macros::date!(2030 - 01 - 01)),
        maturity_date_below: Some(time::macros::date!(2035 - 12 - 31)),
        ..ScannerSubscription::new("BOND", "NEAR_MATURITY_DATE")
    };
    let proto = encode_subscription_params(&subscription);
    assert_eq!(proto.maturity_date_above.as_deref(), Some("20300101"));
    assert_eq!(proto.maturity_date_below.as_deref(), Some("20351231"));
}

#[test]
fn encode_scanner_subscription_rejects_a_blank_instrument_or_scan_code() {
    use crate::builder::ValidationError;

    let cases = [
        (ScannerSubscription::new("", "TOP_PERC_GAIN"), "ScannerSubscription::instrument"),
        (ScannerSubscription::new("STK", " "), "ScannerSubscription::scan_code"),
    ];
    for (subscription, expected) in cases {
        match encode_scanner_subscription(9000, &subscription) {
            Err(Error::Validation(ValidationError::InvalidField { field, .. })) => assert_eq!(field, expected),
            other => panic!("{expected}: expected InvalidField, got {other:?}"),
        }
    }
    assert!(encode_scanner_subscription(9000, &ScannerSubscription::new("STK", "TOP_PERC_GAIN")).is_ok());
}
