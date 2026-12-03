use super::*;
use crate::builder::ValidationError;
use crate::common::test_utils::helpers::{assert_request, proto_response, request_message_count, TEST_REQ_ID_FIRST};
use crate::contracts::{Exchange, SecurityType, Symbol, TagValue};
use crate::messages::IncomingMessages;
use crate::scanner::common::test_tables::*;
use crate::server_versions;
use crate::stubs::MessageBusStub;
use crate::subscriptions::SubscriptionItem;
use crate::testdata::builders::scanner::{
    cancel_scanner_subscription_request, scanner_data, scanner_data_row, scanner_parameters, scanner_parameters_request, scanner_subscription_request,
};
use crate::testdata::builders::ResponseProtoEncoder;
use futures::StreamExt;
use std::sync::Arc;
use time::macros::date;

#[tokio::test]
async fn scanner165_keeps_queued_batches() {
    for message in HMDS_QUERY_MESSAGES {
        let message_bus = Arc::new(MessageBusStub::with_ordered_responses(hmds_query_then_batches(message)));
        let client = Client::stubbed(message_bus.clone(), server_versions::PROTOBUF_REST_MESSAGES_3);
        let parameters = hmds_query_parameters();
        let mut subscription = client.scanner_subscription(&parameters).await.unwrap();

        match subscription.next().await {
            Some(Ok(SubscriptionItem::Notice(notice))) => assert_hmds_query_notice(&notice, message),
            other => panic!("{message}: expected a nonterminal 165 notice, got {other:?}"),
        }
        match subscription.next().await {
            Some(Ok(SubscriptionItem::Data(rows))) => assert_filled_batch(&rows),
            other => panic!("expected queued scanner data, got {other:?}"),
        }
        assert!(matches!(subscription.next().await, Some(Ok(SubscriptionItem::Data(rows))) if rows.is_empty()));
        assert!(matches!(subscription.next().await, Some(Err(crate::Error::Notice(notice))) if notice.code == REJECTION_CODE));
        assert!(subscription.next().await.is_none(), "a genuine rejection still ends the stream");

        assert_eq!(request_message_count(&message_bus), 1, "no scanner re-registration");
        assert_request(
            &message_bus,
            0,
            &scanner_subscription_request().request_id(TEST_REQ_ID_FIRST).subscription(&parameters),
        );
        subscription.cancel().await;
        assert_eq!(request_message_count(&message_bus), 2);
        assert_request(&message_bus, 1, &cancel_scanner_subscription_request().request_id(TEST_REQ_ID_FIRST));
    }
}

#[tokio::test]
async fn scanner_errors_remain_terminal() {
    for &(code, message) in TERMINAL_SCANNER_ERRORS {
        let message_bus = Arc::new(MessageBusStub::with_ordered_responses(error_then_empty_batch(code, message)));
        let client = Client::stubbed(message_bus, server_versions::PROTOBUF_REST_MESSAGES_3);
        let mut subscription = client
            .scanner_subscription(&ScannerSubscription::new("STK", "TOP_PERC_GAIN"))
            .await
            .unwrap();
        assert!(
            matches!(subscription.next().await, Some(Err(crate::Error::Notice(notice))) if notice.code == code && notice.message == message),
            "code {code} must end the stream"
        );
        assert!(subscription.next().await.is_none());
    }
}

#[tokio::test]
async fn scanner_parameters_works() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![proto_response(
        IncomingMessages::ScannerParameters,
        scanner_parameters().encode_proto(),
    )]));

    let client = Client::stubbed(message_bus.clone(), server_versions::PROTOBUF_REST_MESSAGES_3);

    let scanner_params = client.scanner_parameters().await.expect("request scanner parameters failed");

    assert_request(&message_bus, 0, &scanner_parameters_request());

    assert!(scanner_params.contains("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"));
    assert!(scanner_params.contains("<ScanParameterResponse>"));
    assert!(scanner_params.contains("<InstrumentList>"));
}

#[tokio::test]
async fn scanner_subscription() {
    let rows = vec![
        scanner_data_row(0, 670777621, "SVMH"),
        scanner_data_row(1, 536918651, "GTI"),
        scanner_data_row(2, 526726639, "LITM").market_name("SCM"),
        scanner_data_row(3, 504716446, "LCID"),
        scanner_data_row(4, 547605251, "RGTI").market_name("SCM"),
        scanner_data_row(5, 653568762, "AVGR").market_name("SCM"),
        scanner_data_row(6, 4815747, "NVDA"),
        scanner_data_row(7, 534453483, "HOUR").market_name("SCM"),
        scanner_data_row(8, 631370187, "LAES").market_name("SCM"),
        scanner_data_row(9, 689954925, "XTIA").market_name("SCM"),
    ];

    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![proto_response(
        IncomingMessages::ScannerData,
        scanner_data().request_id(TEST_REQ_ID_FIRST).rows(rows).encode_proto(),
    )]));

    let client = Client::stubbed(message_bus.clone(), server_versions::PROTOBUF_REST_MESSAGES_3);

    let subscription_params = ScannerSubscription {
        number_of_rows: Some(10),
        instrument: "FUT".to_string(),
        location_code: Some("FUT.US".to_string()),
        scan_code: "TOP_PERC_GAIN".to_string(),
        above_price: Some(50.0),
        below_price: Some(100.0),
        above_volume: Some(1000),
        average_option_volume_above: Some(100),
        market_cap_above: Some(1000000.0),
        market_cap_below: Some(10000000.0),
        moody_rating_above: Some("A".to_string()),
        moody_rating_below: Some("AAA".to_string()),
        sp_rating_above: Some("A".to_string()),
        sp_rating_below: Some("AAA".to_string()),
        maturity_date_above: Some(date!(2023 - 01 - 01)),
        maturity_date_below: Some(date!(2023 - 12 - 31)),
        coupon_rate_above: Some(2.0),
        coupon_rate_below: Some(5.0),
        exclude_convertible: true,
        scanner_setting_pairs: Some("Annual,true".to_string()),
        stock_type_filter: Some("CORP".to_string()),
        filter_options: vec![
            TagValue {
                tag: "scannerType".to_string(),
                value: "TOP_PERC_GAIN".to_string(),
            },
            TagValue {
                tag: "numberOfRows".to_string(),
                value: "10".to_string(),
            },
        ],
    };

    let mut subscription = client
        .scanner_subscription(&subscription_params)
        .await
        .expect("request scanner subscription failed");

    let scanner_data = match subscription.next().await {
        Some(Ok(SubscriptionItem::Data(data))) => data,
        Some(Ok(SubscriptionItem::Notice(n))) => panic!("Unexpected notice: {n}"),
        Some(Ok(SubscriptionItem::Gap(gap))) => panic!("Unexpected gap: {gap}"),
        Some(Err(e)) => panic!("Error getting scanner results: {e}"),
        None => panic!("Unexpected end of stream"),
    };

    assert_eq!(scanner_data.len(), 10);

    let first = &scanner_data[0];
    assert_eq!(first.rank, 0);
    assert_eq!(first.contract.symbol, Symbol::from("SVMH"));
    assert_eq!(first.contract.security_type, Some(SecurityType::Stock));
    assert_eq!(first.contract.exchange, Exchange::from("SMART"));
    assert_eq!(first.market_name.as_deref(), Some("NMS"));
    assert_eq!(first.combo_key, None);

    let second = &scanner_data[1];
    assert_eq!(second.rank, 1);
    assert_eq!(second.contract.symbol, Symbol::from("GTI"));
    assert_eq!(second.contract.security_type, Some(SecurityType::Stock));
    assert_eq!(second.contract.exchange, Exchange::from("SMART"));

    let third = &scanner_data[2];
    assert_eq!(third.rank, 2);
    assert_eq!(third.contract.symbol, Symbol::from("LITM"));
    assert_eq!(third.contract.security_type, Some(SecurityType::Stock));
    assert_eq!(third.contract.exchange, Exchange::from("SMART"));
    assert_eq!(third.market_name.as_deref(), Some("SCM"));
    assert_eq!(third.combo_key, None);

    assert_eq!(request_message_count(&message_bus), 1);
    assert_request(
        &message_bus,
        0,
        &scanner_subscription_request()
            .request_id(TEST_REQ_ID_FIRST)
            .subscription(&subscription_params),
    );

    subscription.cancel().await;

    assert_eq!(request_message_count(&message_bus), 2);
    assert_request(&message_bus, 1, &cancel_scanner_subscription_request().request_id(TEST_REQ_ID_FIRST));
}

#[tokio::test]
async fn scanner_subscription_drop_sends_cancel() {
    let rows = vec![scanner_data_row(0, 670777621, "SVMH")];
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![proto_response(
        IncomingMessages::ScannerData,
        scanner_data().request_id(TEST_REQ_ID_FIRST).rows(rows).encode_proto(),
    )]));

    let client = Client::stubbed(message_bus.clone(), server_versions::PROTOBUF_REST_MESSAGES_3);

    let subscription_params = ScannerSubscription {
        number_of_rows: Some(1),
        ..ScannerSubscription::new("STK", "TOP_PERC_GAIN")
    };

    let mut subscription = client
        .scanner_subscription(&subscription_params)
        .await
        .expect("request scanner subscription failed");

    let _ = subscription.next().await;

    assert_eq!(request_message_count(&message_bus), 1);

    drop(subscription);

    tokio::time::sleep(tokio::time::Duration::from_millis(50)).await;

    assert_eq!(request_message_count(&message_bus), 2);
    assert_request(&message_bus, 1, &cancel_scanner_subscription_request().request_id(TEST_REQ_ID_FIRST));
}

#[tokio::test]
async fn scanner_subscription_no_double_cancel() {
    let rows = vec![scanner_data_row(0, 670777621, "SVMH")];
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![proto_response(
        IncomingMessages::ScannerData,
        scanner_data().request_id(TEST_REQ_ID_FIRST).rows(rows).encode_proto(),
    )]));

    let client = Client::stubbed(message_bus.clone(), server_versions::PROTOBUF_REST_MESSAGES_3);

    let subscription_params = ScannerSubscription {
        number_of_rows: Some(1),
        ..ScannerSubscription::new("STK", "TOP_PERC_GAIN")
    };

    let subscription = client
        .scanner_subscription(&subscription_params)
        .await
        .expect("request scanner subscription failed");

    subscription.cancel().await;

    assert_eq!(request_message_count(&message_bus), 2);

    drop(subscription);
    tokio::time::sleep(tokio::time::Duration::from_millis(50)).await;

    assert_eq!(request_message_count(&message_bus), 2, "no double cancel");
}

#[tokio::test]
async fn scanner_subscription_rejects_an_invalid_subscription_without_sending() {
    for (subscription, expected) in invalid_subscriptions() {
        let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![]));
        let client = Client::stubbed(message_bus.clone(), server_versions::PROTOBUF_REST_MESSAGES_3);
        match client.scanner_subscription(&subscription).await.err() {
            Some(crate::Error::Validation(ValidationError::InvalidField { field, .. })) => assert_eq!(field, expected),
            other => panic!("{expected}: expected InvalidField, got {other:?}"),
        }
        assert_eq!(request_message_count(&message_bus), 0, "{expected}: nothing is sent");
    }
}
