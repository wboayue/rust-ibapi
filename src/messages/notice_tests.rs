use super::*;
use crate::common::test_utils::helpers;
use crate::market_data::historical::common::test_tables::HMDS_CONNECTED_MESSAGE;

#[test]
fn notice() {
    let message = helpers::proto_error_response(-1, 2107, "HMDS data farm connection is inactive.");

    let notice = Notice::from(&message);

    assert_eq!(notice.code, 2107);
    assert_eq!(notice.message, "HMDS data farm connection is inactive.");
    assert_eq!(format!("{notice}"), "[2107] HMDS data farm connection is inactive.");
}

#[test]
fn notice_edge_cases() {
    struct TestCase {
        name: &'static str,
        code: i32,
        msg: &'static str,
    }

    let test_cases = vec![
        TestCase {
            name: "normal_error",
            code: 2107,
            msg: "HMDS data farm connection is inactive.",
        },
        TestCase {
            name: "empty_message",
            code: 1000,
            msg: "",
        },
        TestCase {
            name: "negative_code",
            code: -500,
            msg: "Negative error code",
        },
    ];

    for test_case in test_cases {
        let message = helpers::proto_error_response(-1, test_case.code, test_case.msg);
        let notice = Notice::from(&message);

        assert_eq!(notice.code, test_case.code, "Test '{}' failed: wrong error code", test_case.name);
        assert_eq!(notice.message, test_case.msg, "Test '{}' failed: wrong error message", test_case.name);
    }
}

#[test]
fn notice_is_cancellation() {
    // Code 202 = order cancelled
    let cancellation = Notice {
        request_id: None,
        code: 202,
        message: "Order Cancelled - reason:".to_string(),
        error_time: None,
        advanced_order_reject_json: None,
    };
    assert!(cancellation.is_cancellation());
    assert!(cancellation.is_informational());
    assert!(!cancellation.is_error());

    // Other codes are not cancellations
    let error = Notice {
        request_id: None,
        code: 200,
        message: "No security definition found".to_string(),
        error_time: None,
        advanced_order_reject_json: None,
    };
    assert!(!error.is_cancellation());
}

#[test]
fn notice_is_warning() {
    // Boundaries from the constant; 2176 and 2187 are the post-2169 codes IB
    // shipped that motivated widening the band (#805).
    let warning_codes = [*WARNING_CODE_RANGE.start(), 2107, 2119, 2150, 2176, 2187, *WARNING_CODE_RANGE.end()];
    for code in warning_codes {
        let notice = helpers::test_notice(code, "");
        assert!(notice.is_warning(), "Code {} should be a warning", code);
        assert!(notice.is_informational());
        assert!(!notice.is_error());
    }

    // Code 0 — a frame whose error_code field was absent on the wire — is a
    // warning even without a "Warning:" line (the undecodable-frame fallback
    // has an empty message).
    for msg in ["Warning: Approaching max rate of 50 messages per second (42)", ""] {
        let notice = Notice {
            request_id: None,
            code: 0,
            message: msg.to_string(),
            error_time: None,
            advanced_order_reject_json: None,
        };
        assert!(notice.is_warning(), "code 0 with message {msg:?} should be a warning");
        assert!(notice.is_informational());
        assert!(!notice.is_error());
    }

    // Codes outside WARNING_CODE_RANGE are not warnings, nor is the advisory
    // 2188 inside it.
    let non_warning_codes = [*WARNING_CODE_RANGE.start() - 1, *WARNING_CODE_RANGE.end() + 1, 200, 202, 1000, 2188];
    for code in non_warning_codes {
        let notice = helpers::test_notice(code, "");
        assert!(!notice.is_warning(), "Code {} should not be a warning", code);
    }
}

#[test]
fn notice_classifies_order_message_warning_from_text() {
    let warning = Notice {
        request_id: Some(402000003),
        code: 399,
        message: "Order Message:\nSELL 1 ES DEC'26\nWarning: Your order will not be placed at the exchange until 2026-08-17 08:30:00 US/Central."
            .to_string(),
        error_time: None,
        advanced_order_reject_json: None,
    };
    let rejection = Notice {
        message: "Order Message:\nOrder cannot be transmitted".to_string(),
        ..warning.clone()
    };

    assert!(warning.is_warning());
    assert_eq!(warning.category(), NoticeCategory::Warning);
    assert!(!warning.is_error());
    assert!(!rejection.is_warning());
    assert_eq!(rejection.category(), NoticeCategory::OrderRejection);
    assert!(rejection.is_error());
}

/// Code 165 reports on a query TWS goes on with, in every text seen live: the
/// farm connecting before a historical request's bars (#1136), an empty scan
/// (#886), and a bond scan's partial result before its rows.
#[test]
fn notice_classifies_every_hmds_query_message_as_warning() {
    for message in [
        HMDS_CONNECTED_MESSAGE,
        "Historical Market Data Service query message:no items retrieved",
        "Historical Market Data Service query message:10 out of 18957 items retrieved",
    ] {
        let notice = helpers::test_notice(HMDS_QUERY_MESSAGE_CODE, message);
        assert!(notice.is_warning(), "{message:?}");
        assert_eq!(notice.category(), NoticeCategory::Warning, "{message:?}");
        assert!(notice.is_informational(), "{message:?}");
    }
}

#[test]
fn notice_is_system_message() {
    // System message codes: 1100, 1101, 1102, 1104, 1300
    let system_codes = [
        (1100, "Connectivity between IB and TWS has been lost."),
        (1101, "Connectivity restored, data lost."),
        (1102, "Connectivity restored, data maintained."),
        (1104, "Pending to create 1 orders: 55"),
        (1300, "Socket port has been reset."),
    ];
    for (code, msg) in system_codes {
        let notice = Notice {
            request_id: None,
            code,
            message: msg.to_string(),
            error_time: None,
            advanced_order_reject_json: None,
        };
        assert!(notice.is_system_message(), "Code {} should be a system message", code);
        assert!(notice.is_informational());
        assert!(!notice.is_error());
    }

    // Non-system codes
    let non_system_codes = [200, 202, 1099, 1103, 1105, 1299, 1301, 2100];
    for code in non_system_codes {
        let notice = Notice {
            request_id: None,
            code,
            message: format!("Non-system message with code {}", code),
            error_time: None,
            advanced_order_reject_json: None,
        };
        assert!(!notice.is_system_message(), "Code {} should not be a system message", code);
    }
}

#[test]
fn notice_is_informational() {
    // Informational includes cancellations, warnings, and system messages
    let informational_codes = [202, 1100, 1101, 1102, 1300, *WARNING_CODE_RANGE.start(), 2107, *WARNING_CODE_RANGE.end()];
    for code in informational_codes {
        let notice = helpers::test_notice(code, "");
        assert!(notice.is_informational(), "Code {} should be informational", code);
        assert!(!notice.is_error(), "Code {} should not be an error", code);
    }

    // Non-informational (actual errors)
    let error_codes = [100, 200, 201, 316, 321, 354, 502, 10000];
    for code in error_codes {
        let notice = helpers::test_notice(code, "");
        assert!(!notice.is_informational(), "Code {} should not be informational", code);
        assert!(notice.is_error(), "Code {} should be an error", code);
    }
}

#[test]
fn notice_is_error() {
    // Code 200 = actual error
    let error = Notice {
        request_id: None,
        code: 200,
        message: "No security definition found".to_string(),
        error_time: None,
        advanced_order_reject_json: None,
    };
    assert!(error.is_error());
    assert!(!error.is_informational());

    // Code 202 = cancellation, not error
    let cancellation = Notice {
        request_id: None,
        code: 202,
        message: "Order Cancelled".to_string(),
        error_time: None,
        advanced_order_reject_json: None,
    };
    assert!(!cancellation.is_error());
    assert!(cancellation.is_informational());

    // Code 1100 = system message, not error
    let system_msg = Notice {
        request_id: None,
        code: 1100,
        message: "Connectivity lost".to_string(),
        error_time: None,
        advanced_order_reject_json: None,
    };
    assert!(!system_msg.is_error());
    assert!(system_msg.is_informational());

    // Code 2107 = warning, not error
    let warning = Notice {
        request_id: None,
        code: 2107,
        message: "HMDS data farm connection is inactive.".to_string(),
        error_time: None,
        advanced_order_reject_json: None,
    };
    assert!(!warning.is_error());
    assert!(warning.is_informational());
}

#[test]
fn notice_is_order_rejection() {
    let start = *ORDER_REJECTION_CODE_RANGE.start();
    let end = *ORDER_REJECTION_CODE_RANGE.end();

    for code in [201, 203, 355, end - 1, end, 103, 110, 461, 10244, 10311, 10317] {
        assert!(
            helpers::test_notice(code, "").is_order_rejection(),
            "code {code} should be order rejection"
        );
    }

    // Codes inside the band that an earlier category claims are covered by
    // notice_category_predicates_are_disjoint.
    for code in [start - 1, end + 1, 100, *WARNING_CODE_RANGE.start(), SYSTEM_MESSAGE_CODES[0], 10000] {
        assert!(
            !helpers::test_notice(code, "").is_order_rejection(),
            "code {code} should not be order rejection"
        );
    }
}

#[test]
fn notice_is_order_change_rejection() {
    for code in [104, 105, 10067, 10147, 10148, 10241, 10242] {
        let notice = helpers::test_notice(code, "");
        assert!(notice.is_order_change_rejection(), "code {code} should be an order change rejection");
        assert!(notice.is_error(), "code {code} should still end the request");
        assert_eq!(notice.log_level(), log::Level::Error, "code {code}");
    }
    for code in [103, 110, 161, 201, 202, 10149] {
        assert!(
            !helpers::test_notice(code, "").is_order_change_rejection(),
            "code {code} should not be an order change rejection"
        );
    }
}

#[test]
fn notice_is_request_error() {
    for &code in REQUEST_ERROR_CODES {
        let notice = helpers::test_notice(code, "");
        assert!(notice.is_request_error(), "code {code} should be a request error");
        assert!(
            ORDER_REJECTION_CODE_RANGE.contains(&code),
            "code {code} outside the band it is carved from"
        );
        assert!(notice.is_error(), "code {code} should be terminal");
    }
    for code in [201, 202, 317, 355, 399, 502, 2104, 10000] {
        assert!(
            !helpers::test_notice(code, "").is_request_error(),
            "code {code} should not be a request error"
        );
    }
}

/// Every category predicate is `category() == X`: at most one is true, and it
/// names the category. `Error` has no predicate of its own.
#[test]
fn notice_category_predicates_are_disjoint() {
    let messages = ["", "Order Message:\nWarning: outside RTH"];
    for code in -10..=11000 {
        for message in messages {
            let notice = Notice::synthesized(code, message.to_string());
            let hits: Vec<NoticeCategory> = [
                (notice.is_cancellation(), NoticeCategory::Cancellation),
                (notice.is_data_advisory(), NoticeCategory::DataAdvisory),
                (notice.is_warning(), NoticeCategory::Warning),
                (notice.is_system_message(), NoticeCategory::SystemMessage),
                (notice.is_request_error(), NoticeCategory::RequestError),
                (notice.is_order_rejection(), NoticeCategory::OrderRejection),
                (notice.is_order_change_rejection(), NoticeCategory::OrderChangeRejection),
            ]
            .into_iter()
            .filter_map(|(hit, category)| hit.then_some(category))
            .collect();
            let expected: Vec<NoticeCategory> = match notice.category() {
                NoticeCategory::Error => vec![],
                category => vec![category],
            };
            assert_eq!(hits, expected, "code {code} message {message:?}");
        }
    }
}

#[test]
fn notice_category_partition() {
    let cases: &[(i32, NoticeCategory)] = &[
        (ORDER_CANCELLED_CODE, NoticeCategory::Cancellation), // 202 — precedence over OrderRejection
        (0, NoticeCategory::Warning),                         // code-less frame: error_code absent on the wire
        (*WARNING_CODE_RANGE.start(), NoticeCategory::Warning),
        (*WARNING_CODE_RANGE.end(), NoticeCategory::Warning),
        (SYSTEM_MESSAGE_CODES[0], NoticeCategory::SystemMessage),
        (SYSTEM_MESSAGE_CODES[3], NoticeCategory::SystemMessage),
        (*WARNING_CODE_RANGE.end() + 1, NoticeCategory::Error),
        (*ORDER_REJECTION_CODE_RANGE.start(), NoticeCategory::OrderRejection), // 200 — also answers orders
        (201, NoticeCategory::OrderRejection),                                 // hard rejection
        (316, NoticeCategory::RequestError),                                   // depth HALTED
        (320, NoticeCategory::OrderRejection),                                 // answers invalid attached orders (#842)
        (321, NoticeCategory::OrderRejection),                                 // server error validating a request
        (354, NoticeCategory::RequestError),                                   // market data not subscribed
        (366, NoticeCategory::RequestError),                                   // no historical query
        (355, NoticeCategory::OrderRejection),                                 // order size vs market rule
        (*ORDER_REJECTION_CODE_RANGE.end(), NoticeCategory::OrderRejection),   // 399
        (317, NoticeCategory::DataAdvisory),                                   // precedence over the 200..=399 band (#806)
        (2188, NoticeCategory::DataAdvisory),                                  // precedence over the 21xx band
        (10089, NoticeCategory::Error),                                        // ends the request: nothing follows it
        (10090, NoticeCategory::DataAdvisory),
        (10091, NoticeCategory::DataAdvisory),
        (10167, NoticeCategory::DataAdvisory),
        (103, NoticeCategory::OrderRejection),            // duplicate order id: no order created
        (110, NoticeCategory::OrderRejection),            // price off the minimum tick
        (10244, NoticeCategory::OrderRejection),          // cash quantity not allowed
        (10317, NoticeCategory::OrderRejection),          // cash quantity off its minimum variation
        (461, NoticeCategory::OrderRejection),            // size not a multiple of the board lot
        (10311, NoticeCategory::OrderRejection),          // direct routing refused by a precautionary setting
        (104, NoticeCategory::OrderChangeRejection),      // modify of a finished order
        (105, NoticeCategory::OrderChangeRejection),      // modify changes side or contract
        (10067, NoticeCategory::OrderChangeRejection),    // trailing stop price changed alone
        (10241, NoticeCategory::OrderChangeRejection),    // modify of a cash-quantity order
        (10242, NoticeCategory::OrderChangeRejection),    // modify of a fractional order
        (10147, NoticeCategory::OrderChangeRejection),    // cancel of an order not found
        (10148, NoticeCategory::OrderChangeRejection),    // cancel of a finished order
        (161, NoticeCategory::Error),                     // also follows a cancel that ended the order
        (10318, NoticeCategory::Error),                   // 10317's neighbor: drawn by a fractional EUR cash quantity, but not settled as a rejection
        (ORDER_PRESET_TIF_CODE, NoticeCategory::Warning), // 10349: TWS goes on with the order
        (ORDER_PRESET_TIF_CODE + 1, NoticeCategory::Error),
        (ORDER_HELD_FOR_LOCATE_CODE, NoticeCategory::Warning), // 404: TWS holds the order for a locate and goes on
        (100, NoticeCategory::Error),
        (502, NoticeCategory::Error),
        (10000, NoticeCategory::Error),
    ];

    for &(code, expected) in cases {
        assert_eq!(helpers::test_notice(code, "").category(), expected, "code {code} miscategorised");
    }
}

fn farm_codes(status: ConnectivityStatus) -> impl Iterator<Item = i32> {
    FARM_CODES.iter().filter(move |entry| entry.2 == status).map(|entry| entry.0)
}

#[test]
fn farm_code_table() {
    // Written out independently of FARM_CODES, from IB's Message Codes table.
    let cases = [
        (2103, DataFarmKind::MarketData, ConnectivityStatus::Broken),
        (2104, DataFarmKind::MarketData, ConnectivityStatus::Ok),
        (2108, DataFarmKind::MarketData, ConnectivityStatus::Inactive),
        (2119, DataFarmKind::MarketData, ConnectivityStatus::Connecting),
        (2105, DataFarmKind::HistoricalData, ConnectivityStatus::Broken),
        (2106, DataFarmKind::HistoricalData, ConnectivityStatus::Ok),
        (2107, DataFarmKind::HistoricalData, ConnectivityStatus::Inactive),
        (2157, DataFarmKind::SecurityDefinition, ConnectivityStatus::Broken),
        (2158, DataFarmKind::SecurityDefinition, ConnectivityStatus::Ok),
    ];
    for (code, kind, status) in cases {
        assert_eq!(DataFarmKind::from_code(code), Some(kind), "code {code}");
        assert_eq!(ConnectivityStatus::from_code(code), Some(status), "code {code}");
    }
    assert_eq!(FARM_CODES.len(), cases.len(), "FARM_CODES has a code the table above lacks");

    // Non-farm codes, including warning-band neighbors and the range boundaries,
    // carry neither a kind nor a status.
    for code in [
        *WARNING_CODE_RANGE.start(),
        2102,
        2109,
        2120,
        2156,
        2159,
        *WARNING_CODE_RANGE.end(),
        500,
        202,
        1100,
    ] {
        assert_eq!(DataFarmKind::from_code(code), None, "code {code} should have no kind");
        assert_eq!(ConnectivityStatus::from_code(code), None, "code {code} should have no status");
    }
}

#[test]
fn data_farm_reads_kind_status_and_name() {
    use ConnectivityStatus::{Broken, Connecting, Inactive, Ok as FarmOk};
    use DataFarmKind::*;
    // The first nine messages are as paper TWS/Gateway sent them
    // (docs/wire-facts/protocol.md#data-farm-notices). The rest are edge cases:
    // padded, dotted, 2107 (not captured) and missing names.
    let cases = [
        (2104, "Market data farm connection is OK:usopt", MarketData, FarmOk, Some("usopt")),
        (2104, "Market data farm connection is OK:usfarm", MarketData, FarmOk, Some("usfarm")),
        (2106, "HMDS data farm connection is OK:ushmds", HistoricalData, FarmOk, Some("ushmds")),
        (
            2158,
            "Sec-def data farm connection is OK:secdefnj",
            SecurityDefinition,
            FarmOk,
            Some("secdefnj"),
        ),
        (2119, "Market data farm is connecting:cashfarm", MarketData, Connecting, Some("cashfarm")),
        (2103, "Market data farm connection is broken:usfarm", MarketData, Broken, Some("usfarm")),
        (2105, "HMDS data farm connection is broken:ushmds", HistoricalData, Broken, Some("ushmds")),
        (
            2157,
            "Sec-def data farm connection is broken:secdefnj",
            SecurityDefinition,
            Broken,
            Some("secdefnj"),
        ),
        (
            2108,
            "Market data farm connection is inactive but should be available upon demand.cashfarm",
            MarketData,
            Inactive,
            Some("cashfarm"),
        ),
        (2103, "Market data farm connection is broken: usfarm ", MarketData, Broken, Some("usfarm")),
        (
            2108,
            "Market data farm connection is inactive but should be available upon demand.usfarm.nj",
            MarketData,
            Inactive,
            Some("usfarm.nj"),
        ),
        (
            2107,
            "HMDS data farm connection is inactive but should be available upon demand.ushmds",
            HistoricalData,
            Inactive,
            Some("ushmds"),
        ),
        (2104, "Market data farm connection is OK", MarketData, FarmOk, None),
        (2105, "HMDS data farm connection is broken:", HistoricalData, Broken, None),
        (2107, "HMDS data farm connection is inactive.", HistoricalData, Inactive, None),
    ];
    for (code, message, kind, status, name) in cases {
        let notice = helpers::test_notice(code, message);
        assert_eq!(
            notice.data_farm(),
            Some(DataFarm {
                kind,
                status,
                name: name.map(str::to_owned)
            }),
            "{message:?}"
        );
        assert_eq!(notice.connectivity_status(), Some(status), "{message:?}");
    }
    assert_eq!(helpers::test_notice(500, "Not connected:usfarm").data_farm(), None);
}

#[test]
fn pending_order_ids_reads_1104() {
    // The first two messages are as paper TWS sent them
    // (docs/wire-facts/orders.md#orders-tws-names-in-1104); the rest are spacing edge cases.
    let cases = [
        ("Pending to create 1 orders: 55", Some(vec![55])),
        ("Pending to create 2 orders: 55, 57", Some(vec![55, 57])),
        ("Pending to create 2 orders:55,57", Some(vec![55, 57])),
        ("Pending to create 3 orders:  60 ,62,  64 ", Some(vec![60, 62, 64])),
        ("Pending to create 2 orders: 55, 57,", Some(vec![55, 57])),
        ("Pending to create 2 orders: 55, 57,  ", Some(vec![55, 57])),
        ("Pending to create 1 orders: 55x", None),
        ("Pending to create orders", None),
        ("Pending to create orders:", None),
        ("Pending to create orders:  ", None),
        ("Pending to create orders: ,", None),
        ("Pending to create 2 orders: ,55, 57", None),
        ("Pending to create 2 orders: 55, ,57", None),
        ("Pending to create 2 orders: 55, 57,,", None),
    ];
    for (message, expected) in cases {
        assert_eq!(helpers::test_notice(1104, message).pending_order_ids(), expected, "{message:?}");
    }
    assert_eq!(helpers::test_notice(1100, "Pending to create 1 orders: 55").pending_order_ids(), None);
}

const CANCEL_REFUSALS: &str = "orders.md#cancel-refusals";
const EXT_OPERATOR: &str = "orders.md#ext_operator-and-manual_order_indicator-on-orders-and-cancels";
const HELD: &str = "orders.md#held-orders-listings-cancel-sequence-other-clients-release";
const CANCEL_IN_FLIGHT: &str = "orders.md#161-after-a-discard-and-a-cancel-while-one-is-in-flight";
const NEW_CONNECTION: &str = "orders.md#cancel-from-a-new-connection-of-an-order-finished-on-an-earlier-one";
const NOT_FOUND_FOR_FINISHED: &str =
    "ASSUMED: cancel from a new connection an order filled on an earlier one (TWS and Gateway), and on Gateway one cancelled on an earlier one";

/// One row of [`cancel_reply_rows`]: code, text, whether the text is as TWS
/// sent it (then a cited wire fact records it), the reply, and the evidence.
type CancelReplyRow = (i32, &'static str, bool, Option<CancelReply>, &'static [&'static str]);

fn cancel_reply_rows() -> Vec<CancelReplyRow> {
    use crate::orders::OrderStatusKind;

    let in_state = |state| Some(CancelReply::InState { state });
    vec![
        (
            202,
            "Order Canceled - reason:Order was discarded.",
            true,
            Some(CancelReply::Cancelled { discarded: true }),
            &[
                HELD,
                "orders.md#transmit-absent-means-held",
                "orders.md#orders-tws-discards-461-and-10311",
            ],
        ),
        (
            202,
            "Order Canceled - reason:",
            true,
            Some(CancelReply::Cancelled { discarded: false }),
            &[CANCEL_IN_FLIGHT],
        ),
        (
            10147,
            "OrderId 52 that needs to be cancelled is not found.",
            true,
            Some(CancelReply::NotFound),
            &[
                CANCEL_REFUSALS,
                "orders.md#orders-tws-names-in-1104",
                NEW_CONNECTION,
                NOT_FOUND_FOR_FINISHED,
            ],
        ),
        (
            10147,
            "OrderId 3 that needs to be cancelled is not found.",
            true,
            Some(CancelReply::NotFound),
            &[HELD],
        ),
        (
            10148,
            "OrderId 1 that needs to be cancelled cannot be cancelled, state: Filled.",
            true,
            in_state(Some(OrderStatusKind::Filled)),
            &[CANCEL_REFUSALS],
        ),
        (
            10148,
            "OrderId 1 that needs to be cancelled cannot be cancelled, state: Cancelled.",
            true,
            in_state(Some(OrderStatusKind::Cancelled)),
            &[HELD, NEW_CONNECTION],
        ),
        (
            10148,
            "OrderId 5 that needs to be cancelled cannot be cancelled, state: PendingCancel.",
            true,
            in_state(Some(OrderStatusKind::PendingCancel)),
            &[CANCEL_IN_FLIGHT, EXT_OPERATOR],
        ),
        (
            161,
            "Cancel attempted when order is not in a cancellable state.  Order permId =1567012359",
            true,
            Some(CancelReply::Inconclusive),
            &[HELD, CANCEL_IN_FLIGHT, EXT_OPERATOR],
        ),
        (
            10363,
            "Non-ASCII symbol in field CancelOrderRequest.orderCancel.extOperator",
            false,
            None,
            &[EXT_OPERATOR],
        ),
        (
            10363,
            "Non-ASCII symbol in field PlaceOrderRequest.order.extOperator",
            true,
            None,
            &[EXT_OPERATOR],
        ),
        (
            10242,
            "Fractional-sized order cannot be modified via API.",
            false,
            None,
            &["orders.md#refused-modifies-leave-the-order-working"],
        ),
        (
            10148,
            "OrderId 1 that needs to be cancelled cannot be cancelled, state: Filled. Order permId =1",
            false,
            in_state(Some(OrderStatusKind::Filled)),
            &["LIBRARY: the state is the word after \"state:\""],
        ),
        (
            10148,
            "OrderId 1 that needs to be cancelled cannot be cancelled, state: Frozen.",
            false,
            in_state(Some(OrderStatusKind::Unknown("Frozen".to_string()))),
            &["LIBRARY: a state the crate does not know is kept as Unknown"],
        ),
        (
            10148,
            "Order 1 cannot be cancelled.",
            false,
            in_state(None),
            &["LIBRARY: a text with no state"],
        ),
    ]
}

#[test]
fn cancel_reply_reads_what_a_notice_says_about_a_cancel() {
    for (code, message, _, expected, _) in cancel_reply_rows() {
        assert_eq!(helpers::test_notice(code, message).cancel_reply(), expected, "{code} {message:?}");
    }
}

/// Each row cites evidence, and a text marked as TWS sent it is recorded
/// under one of its cited headings.
#[test]
fn cancel_reply_rows_cite_evidence() {
    use crate::common::test_utils::spec_evidence;

    for (code, message, recorded, _, evidence) in cancel_reply_rows() {
        let row = format!("{code} {message}");
        spec_evidence::check(&row, evidence);
        if recorded {
            spec_evidence::check_recorded(&row, message, evidence);
        }
    }
}

#[test]
fn docs_mirror_the_cancel_reply_table() {
    use crate::common::test_utils::spec_evidence;

    let mut table = String::from("| Code | Text | As TWS sent it | Reply | Evidence |\n| --- | --- | --- | --- | --- |\n");
    for (code, message, recorded, reply, evidence) in cancel_reply_rows() {
        let reply = reply.map_or("none: not a cancel reply".to_string(), |reply| format!("`{reply:?}`"));
        table += &format!(
            "| {code} | {message} | {} | {reply} | {} |\n",
            if recorded { "yes" } else { "no" },
            spec_evidence::cell(evidence)
        );
    }
    spec_evidence::assert_mirrored("cancel reply", &table);
}

#[test]
fn connectivity_status_delegates() {
    // The accessor is a thin wrapper over from_code; assert delegation without
    // re-asserting the whole table.
    let code = FARM_CODES[0].0;
    assert_eq!(helpers::test_notice(code, "").connectivity_status(), ConnectivityStatus::from_code(code));
    assert_eq!(helpers::test_notice(500, "").connectivity_status(), None);
}

#[test]
fn connectivity_status_subset_of_warning() {
    // Additive contract: every farm code is still a Warning under the existing
    // partition — connectivity_status refines, it doesn't repartition.
    for &(code, ..) in &FARM_CODES {
        let notice = helpers::test_notice(code, "");
        assert!(notice.is_warning(), "farm code {code} should be a warning");
        assert_eq!(
            notice.category(),
            NoticeCategory::Warning,
            "farm code {code} should categorise as Warning"
        );
        assert!(WARNING_CODE_RANGE.contains(&code), "farm code {code} should be inside WARNING_CODE_RANGE");
    }
}

#[test]
fn notice_data_advisory() {
    // Data advisories are informational: TWS proceeds with the request and
    // data follows, so they must not be classified as errors. Exact lists win
    // over ranges: every advisory categorises as DataAdvisory whatever band it
    // is numerically inside (317 in 200..=399, 2188 in the 21xx band).
    for &code in DATA_ADVISORY_CODES {
        let notice = helpers::test_notice(code, "");
        assert!(notice.is_data_advisory(), "code {code} should be a data advisory");
        assert!(notice.is_informational(), "code {code} should be informational");
        assert!(!notice.is_error(), "code {code} should not be an error");
        assert_eq!(notice.category(), NoticeCategory::DataAdvisory, "code {code} miscategorised");

        // Adding an advisory must not classify a whole band.
        for neighbor in [code - 1, code + 1] {
            if DATA_ADVISORY_CODES.contains(&neighbor) {
                continue;
            }
            assert!(
                !helpers::test_notice(neighbor, "").is_data_advisory(),
                "code {neighbor} should not be a data advisory"
            );
        }
    }
}

#[test]
fn log_level_follows_category() {
    // Farm OK/inactive/connecting, 1102 (restored, data maintained) and the
    // cancellation confirmation: info.
    for code in farm_codes(ConnectivityStatus::Ok)
        .chain(farm_codes(ConnectivityStatus::Inactive))
        .chain(farm_codes(ConnectivityStatus::Connecting))
        .chain([CONNECTIVITY_RESTORED_DATA_MAINTAINED_CODE, ORDER_CANCELLED_CODE])
    {
        assert_eq!(Notice::synthesized(code, String::new()).log_level(), log::Level::Info, "code {code}");
    }
    // Broken farms, the rest of the warning band, code-less frames (0), every
    // data advisory, and 1101: warn. The advisories are the point - 317 and the
    // 10xxx codes used to log at error while 2188 logged at warn, the same
    // category twice.
    for code in [
        0,
        *WARNING_CODE_RANGE.start(),
        *WARNING_CODE_RANGE.end(),
        CONNECTIVITY_RESTORED_DATA_LOST_CODE,
    ]
    .into_iter()
    .chain(farm_codes(ConnectivityStatus::Broken))
    .chain(DATA_ADVISORY_CODES.iter().copied())
    {
        assert_eq!(Notice::synthesized(code, String::new()).log_level(), log::Level::Warn, "code {code}");
    }
    // 399 grades by its text: a `Warning:` line warns, anything else is a rejection.
    let order_warning = Notice::synthesized(ORDER_MESSAGE_CODE, "Order Message:\nWarning: outside RTH".into());
    assert_eq!(order_warning.log_level(), log::Level::Warn);
    assert_eq!(Notice::synthesized(ORDER_MESSAGE_CODE, "rejected".into()).log_level(), log::Level::Error);
    // 165, whatever its text, is a routine query report: info.
    for message in [HMDS_CONNECTED_MESSAGE, "no items retrieved", "10 out of 18957 items retrieved"] {
        assert_eq!(
            Notice::synthesized(HMDS_QUERY_MESSAGE_CODE, message.into()).log_level(),
            log::Level::Info,
            "{message:?}"
        );
    }
    // Connectivity lost, socket reset, request errors (316, 354), order
    // rejections (200, 201) and errors: error.
    for code in [
        CONNECTIVITY_LOST_CODE,
        SOCKET_PORT_RESET_CODE,
        200,
        201,
        316,
        354,
        *WARNING_CODE_RANGE.end() + 1,
        10000,
    ] {
        assert_eq!(Notice::synthesized(code, String::new()).log_level(), log::Level::Error, "code {code}");
    }
}

/// The public code sets and `classify` agree: every listed code lands in its
/// set's category, and no code is in both sets.
#[test]
fn order_code_sets_match_their_category() {
    for &code in ORDER_REJECTION_CODES {
        assert_eq!(classify(code, ""), NoticeCategory::OrderRejection, "{code}");
        assert!(!ORDER_CHANGE_REJECTION_CODES.contains(&code), "{code} in both sets");
    }
    for &code in ORDER_CHANGE_REJECTION_CODES {
        assert_eq!(classify(code, ""), NoticeCategory::OrderChangeRejection, "{code}");
    }
}

#[test]
fn advanced_order_reject_json_serde() {
    let base = Notice::synthesized(201, "Order rejected".into());
    // (case, field value, serialized JSON); loading the JSON gives the notice back
    let rows: [(&str, Option<&str>, &str); 2] = [
        ("none omits the key", None, r#"{"code":201,"message":"Order rejected","error_time":null}"#),
        (
            "some is a string",
            Some(r#"{"reason":"x"}"#),
            r#"{"code":201,"message":"Order rejected","error_time":null,"advanced_order_reject_json":"{\"reason\":\"x\"}"}"#,
        ),
    ];
    for (case, value, json) in rows {
        let notice = Notice {
            advanced_order_reject_json: value.map(String::from),
            ..base.clone()
        };
        assert_eq!(serde_json::to_string(&notice).unwrap(), json, "{case}");
        assert_eq!(serde_json::from_str::<Notice>(json).unwrap(), notice, "{case}");
    }

    let loads: [(&str, &str); 3] = [
        ("missing key", r#"{"code":201,"message":"m","error_time":null}"#),
        (
            "null",
            r#"{"code":201,"message":"m","error_time":null,"advanced_order_reject_json":null}"#,
        ),
        (
            "empty string",
            r#"{"code":201,"message":"m","error_time":null,"advanced_order_reject_json":""}"#,
        ),
    ];
    for (case, json) in loads {
        let notice: Notice = serde_json::from_str(json).unwrap();
        assert_eq!(notice.advanced_order_reject_json, None, "{case}");
    }
}

#[test]
fn message_rate_breach_count_reads_100() {
    // The first three messages are as the paper Gateway sent them
    // (docs/wire-facts/protocol.md#code-100-counts-message-rate-breaches-and-the-third-closes-the-connection).
    let cases = [
        ("Max rate of messages per second has been exceeded:max=50 rec=109 (1)", Some(1)),
        ("Max rate of messages per second has been exceeded:max=50 rec=4183 (2)", Some(2)),
        ("Max rate of messages per second has been exceeded:max=50 rec=60 (3)", Some(3)),
        ("Max rate of messages per second has been exceeded:max=50 rec=60 (3)  ", Some(3)),
        ("Max rate of messages per second has been exceeded:max=50 rec=60", None),
        ("Max rate of messages per second has been exceeded:max=50 rec=60 ()", None),
        ("Max rate of messages per second has been exceeded:max=50 rec=60 (x)", None),
        ("Max rate of messages per second has been exceeded:max=50 rec=60 (-1)", None),
        ("Max rate of messages per second has been exceeded:max=50 rec=60 (2", None),
        ("Max rate of messages per second has been exceeded:max=50 rec=60 (2) more", None),
        ("Max rate of messages per second has been exceeded:max=50 rec=60 (99999999999)", None),
        ("Max rate of messages per second has been exceeded (x):max=50 rec=60 (2)", Some(2)),
        ("", None),
    ];
    for (message, expected) in cases {
        assert_eq!(
            helpers::test_notice(MESSAGE_RATE_EXCEEDED_CODE, message).message_rate_breach_count(),
            expected,
            "{message:?}"
        );
    }
    assert_eq!(
        helpers::test_notice(101, "Max number of tickers has been reached (1)").message_rate_breach_count(),
        None
    );

    // Through the decoder: the frame as TWS sends it, with a message type as its id.
    let frame = helpers::proto_error_response(
        209,
        MESSAGE_RATE_EXCEEDED_CODE,
        "Max rate of messages per second has been exceeded:max=50 rec=109 (1)",
    );
    let notice = Notice::from(&frame);
    assert_eq!((notice.request_id, notice.message_rate_breach_count()), (None, Some(1)));
}

#[test]
fn is_hmds_no_data_reads_code_and_message() {
    const NO_DATA: &str = "Historical Market Data Service error message:HMDS query returned no data: AAPL@SMART Trades";
    let cases = [
        ("162 no data", 162, NO_DATA, true),
        (
            "162 pacing",
            162,
            "Historical Market Data Service error message:Historical data request pacing violation",
            false,
        ),
        (
            "162 invalid step",
            162,
            "Historical Market Data Service error message:invalid step: 1",
            false,
        ),
        (
            "162 no trade series",
            162,
            "Historical Market Data Service error message:No historical market data for EUR/CASH@FXSUBPIP Last 3600",
            false,
        ),
        ("other code, no-data text", 200, NO_DATA, false),
    ];
    for (case, code, message, expected) in cases {
        assert_eq!(Notice::synthesized(code, message.to_owned()).is_hmds_no_data(), expected, "{case}");
    }
}

#[test]
fn is_pacing_violation_reads_code_and_message() {
    const PACING: &str = "Historical Market Data Service error message:Historical data request pacing violation";
    let cases = [
        ("162 pacing", 162, PACING, true),
        (
            "162 no data",
            162,
            "Historical Market Data Service error message:HMDS query returned no data: AAPL@SMART Trades",
            false,
        ),
        (
            "162 invalid step",
            162,
            "Historical Market Data Service error message:invalid step: 1",
            false,
        ),
        ("162 no text", 162, "", false),
        ("other code, pacing text", 200, PACING, false),
    ];
    for (case, code, message, expected) in cases {
        assert_eq!(Notice::synthesized(code, message.to_owned()).is_pacing_violation(), expected, "{case}");
    }
}
