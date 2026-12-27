use prost::Message;

use super::*;
use crate::client::ids::{OrderId, RequestId};
use crate::common::test_utils::helpers::{error_envelope, proto_response};
use crate::messages::{is_informational_code, ResponseMessage, DATA_ADVISORY_CODES, WARNING_CODE_RANGE};
use crate::testdata::builders::orders::next_valid_id;
use crate::testdata::builders::ResponseProtoEncoder;

#[test]
fn decoded_error_default() {
    // Manual Default impl: request_id falls back to UNSPECIFIED_REQUEST_ID,
    // not i32::default (0). Guards the silent regression that swapped these.
    let d = DecodedError::default();
    assert_eq!(d.request_id, UNSPECIFIED_REQUEST_ID);
    assert_eq!(d.error_code, 0);
    assert_eq!(d.error_message, "");
    assert_eq!(d.error_time, None);
    assert_eq!(d.advanced_order_reject_json, None);
}

#[test]
fn notice_from_decoded_preserves_rich_payload() {
    use crate::messages::Notice;
    use time::OffsetDateTime;

    let payload = DecodedError {
        request_id: 42,
        error_code: 2104,
        error_message: "Market data farm OK".into(),
        error_time: Some(1_700_000_000_000),
        advanced_order_reject_json: Some("{\"reject\":1}".into()),
    };
    let notice = Notice::from(payload);

    assert_eq!(notice.code, 2104);
    assert_eq!(notice.message, "Market data farm OK");
    assert_eq!(notice.advanced_order_reject_json.as_deref(), Some("{\"reject\":1}"));
    let expected = OffsetDateTime::from_unix_timestamp_nanos(1_700_000_000_000_i128 * 1_000_000).unwrap();
    assert_eq!(notice.error_time, Some(expected));
}

#[test]
fn notice_from_decoded_missing_optionals() {
    use crate::messages::Notice;

    // error_time and reject JSON absent. Conversion preserves both.
    let payload = DecodedError {
        request_id: -1,
        error_code: 200,
        error_message: "no security".into(),
        error_time: None,
        advanced_order_reject_json: None,
    };
    let notice = Notice::from(payload);

    assert_eq!(notice.code, 200);
    assert_eq!(notice.error_time, None);
    assert_eq!(notice.advanced_order_reject_json, None);
}

#[test]
fn error_from_decoded_projects_to_notice() {
    // `From<DecodedError> for Error` projects to Error::Notice(Notice),
    // mirroring the existing `From<ResponseMessage>` projection.
    let payload = DecodedError {
        request_id: 42,
        error_code: 200,
        error_message: "no security".into(),
        error_time: None,
        advanced_order_reject_json: None,
    };
    let err = crate::Error::from(payload);

    match err {
        crate::Error::Notice(notice) => {
            assert_eq!(notice.code, 200);
            assert_eq!(notice.message, "no security");
        }
        other => panic!("expected Error::Notice, got {other:?}"),
    }
}

#[test]
fn determine_routing_error_protobuf_malformed() {
    // Garbage bytes that aren't a valid ErrorMessage proto fall back to Default,
    // which sets request_id = UNSPECIFIED_REQUEST_ID (not 0).
    let raw_bytes = vec![0xFFu8; 16];
    let message = proto_response(IncomingMessages::Error, raw_bytes);

    match determine_routing(&message) {
        RoutingDecision::Error(payload) => {
            assert_eq!(payload.request_id, UNSPECIFIED_REQUEST_ID);
            assert_eq!(payload.error_code, 0);
            assert_eq!(payload.error_message, "");
        }
        routing => panic!("Expected Error routing, got {routing:?}"),
    }
}

#[test]
fn determine_routing_by_request_id() {
    // Create a mock message with request ID (AccountSummary = 63)
    let message_str = "63\01\0123\0DU123456\0AccountType\0ADVISOR\0USD\0";
    let message = ResponseMessage::from(message_str);

    match determine_routing(&message) {
        RoutingDecision::ByRequestId(id) => assert_eq!(id, 123),
        routing => panic!("Expected ByRequestId routing, got {routing:?}"),
    }
}

#[test]
fn determine_routing_error_protobuf() {
    // Protobuf Error with id=42 and error_code=2100 — full decode populates all five fields.
    let mut envelope = error_envelope(Some(42), Some(2100), "Market data farm connection is OK");
    envelope.error_time = Some(1700000000000);
    envelope.advanced_order_reject_json = Some("{\"hint\":\"check filters\"}".to_string());

    let message = proto_response(IncomingMessages::Error, envelope.encode_to_vec());

    match determine_routing(&message) {
        RoutingDecision::Error(payload) => {
            assert_eq!(payload.request_id, 42);
            assert_eq!(payload.error_code, 2100);
            assert_eq!(payload.error_message, "Market data farm connection is OK");
            assert_eq!(payload.error_time, Some(1700000000000));
            assert_eq!(payload.advanced_order_reject_json.as_deref(), Some("{\"hint\":\"check filters\"}"));
        }
        routing => panic!("Expected Error routing, got {routing:?}"),
    }
}

#[test]
fn empty_reject_json_is_none_in_routing_and_notice_from_response() {
    // TWS may send the field present but empty; it decodes the same as absent.
    let mut envelope = error_envelope(Some(42), Some(201), "Order rejected");
    envelope.advanced_order_reject_json = Some(String::new());
    let message = proto_response(IncomingMessages::Error, envelope.encode_to_vec());

    match determine_routing(&message) {
        RoutingDecision::Error(payload) => assert_eq!(payload.advanced_order_reject_json, None),
        routing => panic!("Expected Error routing, got {routing:?}"),
    }
    assert_eq!(crate::messages::Notice::from(&message).advanced_order_reject_json, None);
}

#[test]
fn notice_from_response_message_carries_reject_json() {
    let mut envelope = error_envelope(Some(42), Some(201), "Order rejected");
    envelope.advanced_order_reject_json = Some("{\"reason\":\"x\"}".to_string());
    let message = proto_response(IncomingMessages::Error, envelope.encode_to_vec());

    let notice = crate::messages::Notice::from(&message);
    assert_eq!(notice.advanced_order_reject_json.as_deref(), Some("{\"reason\":\"x\"}"));
}

#[test]
fn determine_routing_error_protobuf_unspecified_id() {
    // Protobuf Error with no id (global notice) decodes to UNSPECIFIED_REQUEST_ID.
    let envelope = error_envelope(None, Some(2104), "Market data farm connection is OK");
    let message = proto_response(IncomingMessages::Error, envelope.encode_to_vec());

    match determine_routing(&message) {
        RoutingDecision::Error(payload) => {
            assert_eq!(payload.request_id, UNSPECIFIED_REQUEST_ID);
            assert_eq!(payload.error_code, 2104);
            assert_eq!(payload.error_message, "Market data farm connection is OK");
            assert_eq!(payload.error_time, None);
            assert_eq!(payload.advanced_order_reject_json, None);
        }
        routing => panic!("Expected Error routing, got {routing:?}"),
    }
}

/// The request-id-less one-shot replies reach their shared channel by falling
/// through `determine_routing`: none is in the request-id allow-list. Nothing
/// else pins that since #1055 dropped their early return, and `NextValidId`
/// carries `orderId` at proto tag 1, where a request id would be read if it
/// were ever added to the allow-list.
#[test]
fn determine_routing_shared_message() {
    let cases = [
        (
            IncomingMessages::ManagedAccounts,
            crate::proto::ManagedAccounts {
                accounts_list: Some("DU123456,DU234567".into()),
            }
            .encode_to_vec(),
        ),
        (IncomingMessages::NextValidId, next_valid_id().order_id(90).encode_proto()),
        (
            IncomingMessages::CurrentTime,
            crate::proto::CurrentTime {
                current_time: Some(1_700_000_000),
            }
            .encode_to_vec(),
        ),
    ];
    for (kind, body) in cases {
        match determine_routing(&proto_response(kind, body)) {
            RoutingDecision::ByMessageType(routed) => assert_eq!(routed, kind),
            routing => panic!("{kind:?}: expected ByMessageType routing, got {routing:?}"),
        }
    }
}

#[test]
fn is_informational_code_works() {
    // Test range boundaries
    assert!(is_informational_code(*WARNING_CODE_RANGE.start(), ""));
    assert!(is_informational_code(*WARNING_CODE_RANGE.end(), ""));

    // Test some values in the middle
    assert!(is_informational_code(2119, ""));
    assert!(is_informational_code(2150, ""));

    // Test values outside the range
    assert!(!is_informational_code(*WARNING_CODE_RANGE.start() - 1, ""));
    assert!(!is_informational_code(*WARNING_CODE_RANGE.end() + 1, ""));
    assert!(!is_informational_code(200, ""));
    assert!(!is_informational_code(2300, ""));

    // Code 0 — code-less frame (absent error_code, or undecodable-frame
    // fallback) — is informational regardless of message text.
    assert!(is_informational_code(0, "Warning: Approaching max rate of 50 messages per second (42)"));
    assert!(is_informational_code(0, ""));
}

#[test]
fn is_informational_code_data_advisory_codes() {
    // Routing disposition only; the advisory list, its precedence, and the
    // neighbour precision live in messages::tests::notice_data_advisory.
    for &code in DATA_ADVISORY_CODES {
        assert!(is_informational_code(code, ""), "advisory code {code} should route as a notice");
    }
    assert!(!is_informational_code(316, ""), "depth HALTED must stay terminal");
}

#[test]
fn is_informational_code_classifies_order_message_from_text() {
    assert!(is_informational_code(
        399,
        "Order Message:\nSELL 1 ES DEC'26\nWarning: Your order will not be placed at the exchange until 2026-08-17 08:30:00 US/Central.",
    ));
    assert!(!is_informational_code(399, "Order Message:\nOrder cannot be transmitted"));
}

#[test]
fn is_informational_code_order_cancelled_code() {
    // 202 confirms a requested cancellation; it must route as a Notice, not
    // terminate the cancel_order / place_order subscription as an Error.
    assert!(is_informational_code(crate::messages::ORDER_CANCELLED_CODE, ""));

    // Neighbors stay hard order rejections.
    assert!(!is_informational_code(201, ""));
    assert!(!is_informational_code(203, ""));
}

#[test]
fn classify_error_order_cancelled_routed_is_notice() {
    let payload = DecodedError {
        request_id: 42,
        error_code: crate::messages::ORDER_CANCELLED_CODE,
        error_message: "Order Canceled - reason:".into(),
        ..Default::default()
    };

    match classify_error(payload) {
        ErrorDisposition::Route(id, RoutedItem::Notice(notice)) if id == WireId::Order(OrderId::from(42)) => {
            assert_eq!(notice.code, crate::messages::ORDER_CANCELLED_CODE);
            assert!(notice.is_cancellation());
            assert!(notice.is_informational());
            assert_eq!(notice.category(), crate::messages::NoticeCategory::Cancellation);
        }
        other => panic!("expected routed Notice, got {other:?}"),
    }
}

#[test]
fn is_informational_code_system_message_codes() {
    // System messages report a connection-wide state change, never a failed
    // request, so they route as notices.
    for &code in crate::messages::SYSTEM_MESSAGE_CODES {
        assert!(is_informational_code(code, ""), "system code {code} should route as a notice");
    }

    // Neighbors of the connectivity codes stay hard errors.
    for code in [1099, 1103, 1105, 1299, 1301] {
        assert!(!is_informational_code(code, ""), "code {code} should not route as a notice");
    }
}

#[test]
fn classify_error_unrouted_system_message_is_notice_only() {
    // 1102 arrives request-less. It must not fail in-flight one-shot shared
    // requests (`managed_accounts`, `server_time`, `next_valid_order_id`).
    let payload = DecodedError {
        error_code: crate::messages::CONNECTIVITY_RESTORED_DATA_MAINTAINED_CODE,
        error_message: "Connectivity between IB and TWS has been restored - data maintained.".into(),
        ..Default::default()
    };

    match classify_error(payload) {
        ErrorDisposition::NoticeOnly(notice) => {
            assert!(notice.is_system_message());
            assert_eq!(notice.category(), crate::messages::NoticeCategory::SystemMessage);
        }
        other => panic!("expected NoticeOnly, got {other:?}"),
    }
}

#[test]
fn classify_error_routed_system_message_is_notice() {
    // TWS binds a request id to a system message only rarely, but when it does
    // the frame must not terminate the subscription that owns the id.
    let payload = DecodedError {
        request_id: 42,
        error_code: crate::messages::CONNECTIVITY_LOST_CODE,
        error_message: "Connectivity between IB and TWS has been lost.".into(),
        ..Default::default()
    };

    match classify_error(payload) {
        ErrorDisposition::Route(id, RoutedItem::Notice(notice)) if id == WireId::Order(OrderId::from(42)) => {
            assert_eq!(notice.code, crate::messages::CONNECTIVITY_LOST_CODE);
            assert!(notice.is_system_message());
        }
        other => panic!("expected routed Notice, got {other:?}"),
    }
}

/// The order-update copy is decided by the id's range alone (#789): an
/// order-range id is order-bound, a request-range or unspecified id is not,
/// whatever happens to be registered under the number.
#[test]
fn order_update_notice_gating() {
    let payload = DecodedError {
        request_id: 42,
        error_code: 201,
        error_message: "Order rejected".into(),
        error_time: None,
        advanced_order_reject_json: None,
    };

    let notice = order_update_notice(&payload).expect("order-bound error should produce a notice");
    assert_eq!(notice.request_id, Some(42));
    assert_eq!(notice.code, 201);

    let request_bound = DecodedError {
        request_id: RequestId::nth(0).raw(),
        ..payload.clone()
    };
    assert!(order_update_notice(&request_bound).is_none());

    let request_less = DecodedError {
        request_id: UNSPECIFIED_REQUEST_ID,
        ..payload
    };
    assert!(order_update_notice(&request_less).is_none());
}

/// Code 100 carries the wire type of the over-rate message as its id (live:
/// 209 and 259), so it decodes as request-less; any other code keeps its id.
#[test]
fn decode_error_envelope_clears_message_rate_id() {
    use crate::messages::MESSAGE_RATE_EXCEEDED_CODE;

    let decode = |code| decode_error_envelope(&error_envelope(Some(209), Some(code), "").encode_to_vec()).unwrap();
    assert_eq!(decode(MESSAGE_RATE_EXCEEDED_CODE).request_id, UNSPECIFIED_REQUEST_ID);
    assert_eq!(decode(201).request_id, 209);
}

/// Whatever id a code-100 frame carries, it is a notice for the notice stream,
/// with no id, and no order-update copy.
#[test]
fn classify_error_message_rate_is_notice_only() {
    use crate::messages::MESSAGE_RATE_EXCEEDED_CODE;

    for request_id in [209, 259, RequestId::nth(3).raw(), UNSPECIFIED_REQUEST_ID] {
        let envelope = error_envelope(
            Some(request_id),
            Some(MESSAGE_RATE_EXCEEDED_CODE),
            "Max rate of messages per second has been exceeded:max=50 rec=109 (1)",
        );
        let payload = decode_error_envelope(&envelope.encode_to_vec()).unwrap();
        assert!(order_update_notice(&payload).is_none(), "id {request_id}");
        match classify_error(payload) {
            ErrorDisposition::NoticeOnly(notice) => {
                assert_eq!(notice.code, MESSAGE_RATE_EXCEEDED_CODE, "id {request_id}");
                assert_eq!(notice.request_id, None, "id {request_id}");
            }
            other => panic!("id {request_id}: expected NoticeOnly, got {other:?}"),
        }
    }
}

/// An error frame's id picks the request or order side by range.
#[test]
fn classify_error_routes_by_id_range() {
    let error = |request_id| DecodedError {
        request_id,
        error_code: 200,
        error_message: "No security definition".into(),
        ..Default::default()
    };

    let request_id = RequestId::nth(3);
    assert!(matches!(
        classify_error(error(request_id.raw())),
        ErrorDisposition::Route(WireId::Request(id), RoutedItem::Error(_)) if id == request_id
    ));
    assert!(matches!(
        classify_error(error(42)),
        ErrorDisposition::Route(WireId::Order(id), RoutedItem::Error(_)) if id == OrderId::from(42)
    ));
}

#[test]
fn classify_error_unrouted_warning_is_notice_only() {
    let payload = DecodedError {
        error_code: 2104,
        error_message: "Market data farm OK".into(),
        ..Default::default()
    };

    match classify_error(payload) {
        ErrorDisposition::NoticeOnly(notice) => {
            assert_eq!(notice.code, 2104);
            assert_eq!(notice.message, "Market data farm OK");
        }
        other => panic!("expected NoticeOnly, got {other:?}"),
    }
}

#[test]
fn classify_error_unrouted_hard_error_fails_one_shots() {
    let payload = DecodedError {
        error_code: 321,
        error_message: "Server error".into(),
        ..Default::default()
    };

    match classify_error(payload) {
        ErrorDisposition::NoticeAndFailOneShots(notice, error) => {
            assert_eq!(notice.code, 321);
            assert_eq!(notice.message, "Server error");
            match error {
                crate::Error::Notice(error_notice) => assert_eq!(error_notice, notice),
                other => panic!("expected Error::Notice, got {other:?}"),
            }
        }
        other => panic!("expected NoticeAndFailOneShots, got {other:?}"),
    }
}

#[test]
fn classify_error_codeless_notice_is_notice_only() {
    // A pacing notice whose protobuf error_code field is absent. It decodes to
    // code 0, which is outside WARNING_CODE_RANGE. It must still classify as a
    // warning, not fail every in-flight one-shot.
    let envelope = error_envelope(None, None, "Warning: Approaching max rate of 50 messages per second (42)");
    let message = proto_response(IncomingMessages::Error, envelope.encode_to_vec());

    let payload = match determine_routing(&message) {
        RoutingDecision::Error(payload) => payload,
        routing => panic!("Expected Error routing, got {routing:?}"),
    };
    assert_eq!(payload.request_id, UNSPECIFIED_REQUEST_ID);
    assert_eq!(payload.error_code, 0);

    match classify_error(payload) {
        ErrorDisposition::NoticeOnly(notice) => {
            assert_eq!(notice.code, 0);
            assert_eq!(notice.message, "Warning: Approaching max rate of 50 messages per second (42)");
            // The public classification agrees with the routing decision.
            assert!(notice.is_warning());
            assert_eq!(notice.category(), crate::messages::NoticeCategory::Warning);
        }
        other => panic!("expected NoticeOnly, got {other:?}"),
    }
}

#[test]
fn classify_error_codeless_routed_is_notice() {
    // A code-less frame carrying a request id is delivered to that
    // subscription as a Notice, not an Error that would terminate it.
    let payload = DecodedError {
        request_id: 42,
        error_code: 0,
        error_message: "Warning: Approaching max rate of 50 messages per second (42)".into(),
        ..Default::default()
    };

    match classify_error(payload) {
        ErrorDisposition::Route(id, RoutedItem::Notice(notice)) if id == WireId::Order(OrderId::from(42)) => {
            assert_eq!(notice.code, 0);
        }
        other => panic!("expected routed Notice, got {other:?}"),
    }
}

#[test]
fn classify_error_routed_warning_is_notice() {
    let payload = DecodedError {
        request_id: 42,
        error_code: 2104,
        error_message: "Farm OK".into(),
        ..Default::default()
    };

    match classify_error(payload) {
        ErrorDisposition::Route(id, RoutedItem::Notice(notice)) if id == WireId::Order(OrderId::from(42)) => {
            assert_eq!(notice.code, 2104);
            assert_eq!(notice.message, "Farm OK");
        }
        other => panic!("expected routed Notice, got {other:?}"),
    }
}

#[test]
fn classify_error_routed_hard_error_is_error() {
    let payload = DecodedError {
        request_id: 7,
        error_code: 200,
        error_message: "No security".into(),
        ..Default::default()
    };

    match classify_error(payload) {
        ErrorDisposition::Route(id, RoutedItem::Error(crate::Error::Notice(notice))) if id == WireId::Order(OrderId::from(7)) => {
            assert_eq!(notice.code, 200);
            assert_eq!(notice.message, "No security");
        }
        other => panic!("expected routed Error, got {other:?}"),
    }
}

/// Order-message routing for message types that lack an order_id at the proto
/// level. `CompletedOrdersEnd` and `CommissionsAndFeesReport` are order-routed but
/// have no `order_id` field, so the dispatcher falls back to the sentinel `-1`.
/// (Cases with a real `order_id` are covered by the per-type proto tests below.)
#[test]
fn order_message_routing_without_order_id_returns_sentinel() {
    let completed_orders_end = proto_response(IncomingMessages::CompletedOrdersEnd, Vec::new());
    match determine_routing(&completed_orders_end) {
        RoutingDecision::ByOrderId(id) => assert_eq!(id, -1),
        routing => panic!("Expected ByOrderId(-1) routing, got {routing:?}"),
    }

    let commission_and_fees_report = proto_response(
        IncomingMessages::CommissionsAndFeesReport,
        crate::proto::CommissionAndFeesReport {
            exec_id: Some("exec123".into()),
            ..Default::default()
        }
        .encode_to_vec(),
    );
    match determine_routing(&commission_and_fees_report) {
        RoutingDecision::ByOrderId(id) => assert_eq!(id, -1),
        routing => panic!("Expected ByOrderId(-1) routing, got {routing:?}"),
    }
}

// Proto-form routing: exercises the `message.{order_id,request_id}` proto
// path through `determine_routing`.

#[test]
fn determine_routing_protobuf_open_order() {
    let bytes = crate::proto::OpenOrder {
        order_id: Some(58),
        ..Default::default()
    }
    .encode_to_vec();
    let message = proto_response(IncomingMessages::OpenOrder, bytes);
    match determine_routing(&message) {
        RoutingDecision::ByOrderId(id) => assert_eq!(id, 58),
        routing => panic!("Expected ByOrderId(58), got {routing:?}"),
    }
}

#[test]
fn determine_routing_protobuf_order_status() {
    let bytes = crate::proto::OrderStatus {
        order_id: Some(58),
        status: Some("Filled".into()),
        ..Default::default()
    }
    .encode_to_vec();
    let message = proto_response(IncomingMessages::OrderStatus, bytes);
    match determine_routing(&message) {
        RoutingDecision::ByOrderId(id) => assert_eq!(id, 58),
        routing => panic!("Expected ByOrderId(58), got {routing:?}"),
    }
}

#[test]
fn determine_routing_protobuf_execution_data_uses_nested_order_id() {
    // ExecutionData's tag 1 is req_id (-1 for unsolicited). The order_id is
    // nested under `execution.order_id`. Routing must pick the nested value.
    let bytes = crate::proto::ExecutionDetails {
        req_id: Some(-1),
        contract: None,
        execution: Some(crate::proto::Execution {
            order_id: Some(58),
            ..Default::default()
        }),
    }
    .encode_to_vec();
    let message = proto_response(IncomingMessages::ExecutionData, bytes);
    match determine_routing(&message) {
        RoutingDecision::ByOrderId(id) => assert_eq!(id, 58),
        routing => panic!("Expected ByOrderId(58), got {routing:?}"),
    }
}

#[test]
fn determine_routing_protobuf_execution_data_end() {
    let bytes = crate::proto::ExecutionDetailsEnd { req_id: Some(7) }.encode_to_vec();
    let message = proto_response(IncomingMessages::ExecutionDataEnd, bytes);
    match determine_routing(&message) {
        RoutingDecision::ByOrderId(id) => assert_eq!(id, 7),
        routing => panic!("Expected ByOrderId(7), got {routing:?}"),
    }
}

#[test]
fn determine_routing_protobuf_commissions_and_fees_report_no_order_id() {
    // CommissionsAndFeesReport has no order_id (in either proto or text); routing
    // falls back to ByOrderId(-1) and the dispatcher then reroutes via
    // execution_id.
    let bytes = crate::proto::CommissionAndFeesReport {
        exec_id: Some("0000e0d5.69fb6496.01.01".into()),
        ..Default::default()
    }
    .encode_to_vec();
    let message = proto_response(IncomingMessages::CommissionsAndFeesReport, bytes);
    match determine_routing(&message) {
        RoutingDecision::ByOrderId(id) => assert_eq!(id, -1),
        routing => panic!("Expected ByOrderId(-1), got {routing:?}"),
    }
}

#[test]
fn determine_routing_protobuf_request_id_message() {
    // AccountSummary uses ByRequestId and proto `req_id` lives at tag 1.
    let bytes = crate::proto::AccountSummary {
        req_id: Some(314),
        ..Default::default()
    }
    .encode_to_vec();
    let message = proto_response(IncomingMessages::AccountSummary, bytes);
    match determine_routing(&message) {
        RoutingDecision::ByRequestId(id) => assert_eq!(id, 314),
        routing => panic!("Expected ByRequestId(314), got {routing:?}"),
    }
}

#[test]
fn determine_routing_protobuf_market_data_type() {
    // Regression for the silent drop: MarketDataType is declared by the
    // `TickTypes` decoder, so it has to reach a request_id-keyed subscription.
    // Before it was added to `text_request_id_field` it fell through to
    // ByMessageType and landed on a shared channel nobody subscribes to.
    let bytes = crate::proto::MarketDataType {
        req_id: Some(9001),
        market_data_type: Some(3),
    }
    .encode_to_vec();
    let message = proto_response(IncomingMessages::MarketDataType, bytes);
    match determine_routing(&message) {
        RoutingDecision::ByRequestId(id) => assert_eq!(id, 9001),
        routing => panic!("Expected ByRequestId(9001), got {routing:?}"),
    }
}

#[test]
fn determine_routing_protobuf_reroute() {
    // Declared by the `TickTypes` / `MarketDepths` decoders; without a
    // `text_request_id_field` entry both fell through to ByMessageType and
    // were dropped as unroutable.
    let cases = [
        (
            IncomingMessages::RerouteMktDataReq,
            crate::proto::RerouteMarketDataRequest {
                req_id: Some(9002),
                ..Default::default()
            }
            .encode_to_vec(),
        ),
        (
            IncomingMessages::RerouteMktDepthReq,
            crate::proto::RerouteMarketDepthRequest {
                req_id: Some(9002),
                ..Default::default()
            }
            .encode_to_vec(),
        ),
    ];
    for (message_type, bytes) in cases {
        let message = proto_response(message_type, bytes);
        match determine_routing(&message) {
            RoutingDecision::ByRequestId(id) => assert_eq!(id, 9002, "{message_type:?}"),
            routing => panic!("Expected ByRequestId(9002) for {message_type:?}, got {routing:?}"),
        }
    }
}

#[test]
fn first_unroutable_by_request_id_accepts_registered_types() {
    // The two ways in, one per arm of `routable_to_request_id_subscription`.
    let declared = &[
        IncomingMessages::TickPrice,                // text_request_id_field entry
        IncomingMessages::CommissionsAndFeesReport, // order-scoped, arrives via the order-id channel
    ];
    assert_eq!(first_unroutable_by_request_id(declared), None);
    assert_eq!(first_unroutable_by_request_id(&[]), None);
}

#[test]
fn first_unroutable_by_request_id_rejects_error() {
    // `Error` used to be exempted here so that decoders declaring it would not
    // trip the guard — const declares, guard exempts, circular. It is
    // classified by `determine_routing` before the allow-list and reaches a
    // subscription as `RoutedItem::Error`/`Notice`, never as a `Response`, so
    // declaring it is the mistake the guard should report.
    assert_eq!(
        first_unroutable_by_request_id(&[IncomingMessages::TickPrice, IncomingMessages::Error]),
        Some(IncomingMessages::Error)
    );
}

#[test]
fn first_unroutable_by_request_id_reports_first_offender() {
    // FamilyCodes and MarketRule are shared-channel types with no request id.
    let declared = &[IncomingMessages::TickPrice, IncomingMessages::FamilyCodes, IncomingMessages::MarketRule];
    assert_eq!(first_unroutable_by_request_id(declared), Some(IncomingMessages::FamilyCodes));
}

/// The unknown-message-id alarm in `report_unroutable_frame` only fires for
/// frames that reach the end of routing unclaimed, so it depends on
/// `NotValid` landing in `ByMessageType` rather than any id-keyed arm. Nothing
/// else guards that: `is_order_message` excludes `NotValid` and
/// `routes_by_request_id(NotValid)` is false, but if either of those shifted
/// the alarm would go quiet with no test failing.
#[test]
fn unknown_message_type_routes_by_message_type() {
    let message = ResponseMessage::from("9999\01\0");
    assert_eq!(message.message_type(), IncomingMessages::NotValid);
    assert_eq!(determine_routing(&message), RoutingDecision::ByMessageType(IncomingMessages::NotValid));
}

/// Every order-scoped type must route by order id, ahead of the request-id
/// arm. The async bus has no fallback that would forward one of these to the
/// order-update stream from shared routing. Each frame carries an int32 at
/// proto tag 1, which `request_id()` reads for `OpenOrder`, `ExecutionData`
/// and `ExecutionDataEnd`, so the request-id arm would claim them if it ran
/// first.
#[test]
fn order_message_types_route_by_order_id() {
    let id_at_tag_1 = crate::proto::ExecutionDetailsEnd { req_id: Some(7) }.encode_to_vec();
    let order_types = [
        IncomingMessages::OrderStatus,
        IncomingMessages::OrderBound,
        IncomingMessages::OpenOrder,
        IncomingMessages::OpenOrderEnd,
        IncomingMessages::CompletedOrder,
        IncomingMessages::CompletedOrdersEnd,
        IncomingMessages::ExecutionData,
        IncomingMessages::ExecutionDataEnd,
        IncomingMessages::CommissionsAndFeesReport,
    ];
    for message_type in order_types {
        let message = proto_response(message_type, id_at_tag_1.clone());
        let routing = determine_routing(&message);
        assert!(
            matches!(routing, RoutingDecision::ByOrderId(_)),
            "{message_type:?}: expected ByOrderId, got {routing:?}"
        );
    }
}

#[test]
fn order_routing_strategy_for_own_and_foreign_frames() {
    use IncomingMessages as M;
    use OrderRoutingStrategy as S;
    let cases = [
        (M::OpenOrder, S::OrderAndShared, S::SharedOnly),
        (M::OrderStatus, S::OrderAndShared, S::SharedOnly),
        (M::ExecutionData, S::ExecutionData, S::ByRequestId),
        (M::OrderBound, S::OrderUpdateOnly, S::Ignore),
        // No client id on the wire: never foreign, listed for completeness.
        (M::CommissionsAndFeesReport, S::ByExecutionId, S::ByExecutionId),
        (M::ExecutionDataEnd, S::ExecutionDataEnd, S::ExecutionDataEnd),
        (M::CompletedOrder, S::SharedOnly, S::SharedOnly),
        (M::OpenOrderEnd, S::SharedOnly, S::SharedOnly),
    ];
    for (message_type, own, foreign) in cases {
        assert_eq!(order_routing_strategy(message_type, false, false), own, "{message_type:?} own");
        assert_eq!(order_routing_strategy(message_type, true, false), foreign, "{message_type:?} foreign");
    }
}

#[test]
fn order_routing_strategy_for_requested_executions() {
    use IncomingMessages as M;
    use OrderRoutingStrategy as S;
    // (message type, foreign, request id in the request range, strategy)
    let cases = [
        ("live fill (-1)", M::ExecutionData, false, false, S::ExecutionData),
        ("executions reply row", M::ExecutionData, false, true, S::ByRequestId),
        ("foreign reply row", M::ExecutionData, true, true, S::ByRequestId),
        ("reply end marker", M::ExecutionDataEnd, false, true, S::ExecutionDataEnd),
        // Only `ExecutionData` reads the flag.
        ("status", M::OrderStatus, false, true, S::OrderAndShared),
    ];
    for (name, message_type, foreign, requested, expected) in cases {
        assert_eq!(order_routing_strategy(message_type, foreign, requested), expected, "{name}");
    }
}

#[test]
fn is_foreign_compares_client_ids() {
    let status = |client_id: Option<i32>| {
        let body = crate::proto::OrderStatus {
            order_id: Some(7),
            client_id,
            ..Default::default()
        };
        proto_response(IncomingMessages::OrderStatus, body.encode_to_vec())
    };
    let cases = [
        ("same client", Some(28), false),
        ("other client", Some(29), true),
        ("no client id", None, false),
    ];
    for (name, client_id, expected) in cases {
        assert_eq!(is_foreign(&status(client_id), 28), expected, "{name}");
    }
}

/// A request-less 1104 names the orders TWS has not created (#1322): it goes
/// to the notice stream and to each named order, never failing one-shots.
/// Only order-range ids are kept.
#[test]
fn classify_error_pending_orders_names_order_ids() {
    let payload = DecodedError {
        error_code: crate::messages::ORDER_CREATION_PENDING_CODE,
        error_message: format!("Pending to create 3 orders: 55, 57, {}", crate::client::ids::REQUEST_ID_FLOOR),
        ..Default::default()
    };

    match classify_error(payload.clone()) {
        ErrorDisposition::NoticeAndOrders(notice, orders) => {
            assert!(notice.is_system_message());
            assert_eq!(orders, vec![OrderId::from(55), OrderId::from(57)]);
        }
        other => panic!("expected NoticeAndOrders, got {other:?}"),
    }
    // The disposition carries the order-update copy, not `order_update_notice`.
    assert!(order_update_notice(&payload).is_none());
}

/// A 1104 without readable ids, or any other request-less notice, names no
/// order and is not copied to the order-update stream.
#[test]
fn classify_error_unreadable_pending_orders_is_notice_only() {
    for message in ["Pending to create 0 orders: ", "Ordres en attente de création"] {
        let payload = DecodedError {
            error_code: crate::messages::ORDER_CREATION_PENDING_CODE,
            error_message: message.into(),
            ..Default::default()
        };
        assert!(matches!(classify_error(payload.clone()), ErrorDisposition::NoticeOnly(_)), "{message:?}");
        assert!(order_update_notice(&payload).is_none(), "{message:?}");
    }
}

/// A request-less 2151 goes to the positions subscriptions (#1323). With a
/// request id it routes like any warning; another request-less 21xx is
/// notice-only.
#[test]
fn classify_error_positions_unavailable() {
    use crate::messages::POSITIONS_UNAVAILABLE_CODE;

    let request_less = DecodedError {
        error_code: POSITIONS_UNAVAILABLE_CODE,
        error_message: "Positions info is not available yet.".into(),
        ..Default::default()
    };
    match classify_error(request_less.clone()) {
        ErrorDisposition::NoticeAndPositions(notice) => assert_eq!(notice.code, POSITIONS_UNAVAILABLE_CODE),
        other => panic!("expected NoticeAndPositions, got {other:?}"),
    }

    let routed = DecodedError {
        request_id: crate::client::ids::REQUEST_ID_FLOOR,
        ..request_less.clone()
    };
    assert!(matches!(classify_error(routed), ErrorDisposition::Route(_, RoutedItem::Notice(_))));

    let other_warning = DecodedError {
        error_code: 2150,
        ..request_less
    };
    assert!(matches!(classify_error(other_warning), ErrorDisposition::NoticeOnly(_)));
}

#[test]
fn listed_foreign_order_only_for_another_clients_open_order() {
    use crate::testdata::builders::orders::{completed_order, open_order};
    let open = proto_response(IncomingMessages::OpenOrder, open_order().order_id(500001).encode_proto());
    let completed = proto_response(IncomingMessages::CompletedOrder, completed_order().order_id(500001).encode_proto());
    let cases = [
        ("another client's open order", &open, true, Some(500001)),
        ("this client's open order", &open, false, None),
        ("another client's completed order", &completed, true, None),
    ];
    for (name, message, foreign, expected) in cases {
        assert_eq!(listed_foreign_order(message, foreign), expected, "{name}");
    }
}
