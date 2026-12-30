use super::*;
use crate::messages::ResponseMessage;

#[test]
fn is_undeclared_works() {
    // The skip decision, which used to live in an error variant.
    let ids = &[IncomingMessages::TickPrice, IncomingMessages::TickSize];

    assert!(!is_undeclared(ids, &ResponseMessage::from("1\0payload\0")));
    assert!(!is_undeclared(ids, &ResponseMessage::from("2\0payload\0")));
    assert!(is_undeclared(ids, &ResponseMessage::from("3\0payload\0")));
    // An empty declaration skips everything — which is why the trait const has
    // no default: both drivers read it straight off the decoder type.
    assert!(is_undeclared(&[], &ResponseMessage::from("1\0payload\0")));
}

#[test]
fn decoder_context_default() {
    let context = DecoderContext::default();
    assert_eq!(context.server_version, 0);
    assert!(context.request_type.is_none());
    assert!(!context.is_smart_depth);
    assert!(!context.keep_up_to_date);
    assert!(context.account.is_none());
}

#[test]
fn decoder_context_new() {
    let context = DecoderContext::new(176);
    assert_eq!(context.server_version, 176);
    assert!(context.request_type.is_none());
    assert!(!context.is_smart_depth);
    assert!(!context.keep_up_to_date);
    assert!(context.account.is_none());
}

#[test]
fn decoder_context_builder() {
    let context = DecoderContext::new(176)
        .with_request_type(crate::messages::OutgoingMessages::RequestMarketData)
        .with_smart_depth(true)
        .with_keep_up_to_date(true)
        .with_account(crate::accounts::AccountId("DU123".to_string()));

    assert_eq!(context.server_version, 176);
    assert_eq!(context.request_type, Some(crate::messages::OutgoingMessages::RequestMarketData));
    assert!(context.is_smart_depth);
    assert!(context.keep_up_to_date);
    assert_eq!(context.account, Some(crate::accounts::AccountId("DU123".to_string())));
}

#[test]
fn decoder_context_clone() {
    let context = DecoderContext {
        server_version: 176,
        is_smart_depth: true,
        keep_up_to_date: false,
        is_snapshot: false,
        account: None,
        request_type: Some(crate::messages::OutgoingMessages::RequestMarketData),
    };

    let cloned = context.clone();
    assert_eq!(context, cloned);
    assert_eq!(cloned.server_version, 176);
    assert!(cloned.is_smart_depth);
    assert_eq!(cloned.request_type, Some(crate::messages::OutgoingMessages::RequestMarketData));
}

#[test]
fn decoder_context_equality() {
    struct TestCase {
        name: &'static str,
        context1: DecoderContext,
        context2: DecoderContext,
        expected: bool,
    }

    let test_cases = vec![
        TestCase {
            name: "default_contexts_equal",
            context1: DecoderContext::default(),
            context2: DecoderContext::default(),
            expected: true,
        },
        TestCase {
            name: "same_values_equal",
            context1: DecoderContext {
                server_version: 176,
                is_smart_depth: true,
                keep_up_to_date: false,
                is_snapshot: false,
                account: None,
                request_type: Some(crate::messages::OutgoingMessages::RequestMarketData),
            },
            context2: DecoderContext {
                server_version: 176,
                is_smart_depth: true,
                keep_up_to_date: false,
                is_snapshot: false,
                account: None,
                request_type: Some(crate::messages::OutgoingMessages::RequestMarketData),
            },
            expected: true,
        },
        TestCase {
            name: "different_smart_depth",
            context1: DecoderContext {
                is_smart_depth: true,
                keep_up_to_date: false,
                ..Default::default()
            },
            context2: DecoderContext {
                is_smart_depth: false,
                keep_up_to_date: false,
                ..Default::default()
            },
            expected: false,
        },
        TestCase {
            name: "different_request_type",
            context1: DecoderContext {
                request_type: Some(crate::messages::OutgoingMessages::RequestMarketData),
                ..Default::default()
            },
            context2: DecoderContext {
                request_type: Some(crate::messages::OutgoingMessages::CancelMarketData),
                ..Default::default()
            },
            expected: false,
        },
        TestCase {
            name: "different_server_version",
            context1: DecoderContext {
                server_version: 175,
                ..Default::default()
            },
            context2: DecoderContext {
                server_version: 176,
                ..Default::default()
            },
            expected: false,
        },
    ];

    for tc in test_cases {
        assert_eq!(tc.context1 == tc.context2, tc.expected, "test case '{}' failed", tc.name);
    }
}

#[test]
fn decoder_context_debug_format() {
    let context = DecoderContext {
        server_version: 176,
        is_smart_depth: true,
        keep_up_to_date: false,
        is_snapshot: false,
        account: None,
        request_type: Some(crate::messages::OutgoingMessages::RequestMarketData),
    };

    let debug_str = format!("{:?}", context);
    assert!(debug_str.contains("DecoderContext"));
    assert!(debug_str.contains("server_version"));
    assert!(debug_str.contains("is_smart_depth"));
    assert!(debug_str.contains("true"));
    assert!(debug_str.contains("request_type"));
    assert!(debug_str.contains("Some"));
}

/// The routing guard is the enforcement behind
/// `docs/rules/wire/proto-aware-accessors.md`. `FamilyCodes` is a shared-channel
/// type with no `text_request_id_field` entry, so a request_id-keyed
/// subscription could never receive it.
struct UnroutableDecoder;

impl StreamDecoder<UnroutableDecoder> for UnroutableDecoder {
    const RESPONSE_MESSAGE_IDS: &'static [IncomingMessages] = &[IncomingMessages::FamilyCodes];

    fn decode(_context: &DecoderContext, message: &ResponseMessage) -> Result<Self, Error> {
        Err(Error::unexpected_response(message))
    }
}

#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "has no `text_request_id_field` entry")]
fn debug_assert_request_id_routable_rejects_unroutable_declaration() {
    debug_assert_request_id_routable::<UnroutableDecoder, UnroutableDecoder>(Some(42));
}

#[test]
fn debug_assert_request_id_routable_skips_unkeyed_subscriptions() {
    // Order-id and shared-channel subscriptions pass `None`; their decoders
    // legitimately declare types with no request id (positions, news bulletins).
    debug_assert_request_id_routable::<UnroutableDecoder, UnroutableDecoder>(None);
}

#[test]
fn collect_stop_into_result() {
    let rows = || vec![1, 2];

    assert_eq!(CollectStop::EndMarker.into_result(rows()).unwrap(), vec![1, 2]);
    assert_eq!(CollectStop::Stopped.into_result(rows()).unwrap(), vec![1, 2]);
    assert!(matches!(CollectStop::Closed.into_result(rows()), Err(Error::UnexpectedEndOfStream)));
    assert!(matches!(CollectStop::Deadline.into_result(rows()), Err(Error::Timeout)));
    assert!(matches!(
        CollectStop::Error(Error::ConnectionReset).into_result(rows()),
        Err(Error::ConnectionReset)
    ));
}

#[test]
fn collect_stop_into_collected() {
    let rows = || vec![1, 2];

    for stop in [CollectStop::EndMarker, CollectStop::Closed, CollectStop::Deadline, CollectStop::Stopped] {
        assert_eq!(stop.into_collected(rows()).unwrap(), vec![1, 2]);
    }
    match CollectStop::Error(Error::Gap(Gap::Lagged { skipped: 2 })).into_collected(rows()) {
        Err(CollectError {
            error: Error::Gap(gap),
            rows,
        }) => {
            assert_eq!(gap, Gap::Lagged { skipped: 2 });
            assert_eq!(rows, vec![1, 2]);
        }
        other => panic!("expected a gap with the rows, got {other:?}"),
    }
}

#[test]
fn collect_error_display_counts_rows() {
    let failed = CollectError {
        error: Error::Notice(Notice::synthesized(354, "Requested market data is not subscribed.".to_string())),
        rows: vec![1, 2, 3],
    };
    let error = failed.error.to_string();

    assert_eq!(failed.to_string(), format!("{error} (3 rows collected before it)"));
    assert_eq!(
        std::error::Error::source(&failed).map(ToString::to_string),
        Some(error),
        "the inner error is the source"
    );
}

#[test]
fn collect_error_converts_to_its_error() {
    let notice = Notice::synthesized(354, "Requested market data is not subscribed.".to_string());
    let failed = CollectError {
        error: Error::Notice(notice.clone()),
        rows: vec![1],
    };

    // What `?` does in a function returning `Error`: the rows are dropped.
    match Error::from(failed) {
        Error::Notice(inner) => assert_eq!(inner, notice),
        other => panic!("expected the notice, got {other:?}"),
    }
}

#[test]
fn gap_as_error_fails_only_gaps() {
    for gap in [Gap::Lagged { skipped: 2 }, Gap::Reconnected] {
        assert!(matches!(
            gap_as_error::<i32>(Ok(SubscriptionItem::Gap(gap))),
            Err(Error::Gap(g)) if g == gap
        ));
    }

    let warning = Notice::synthesized(2104, "Market data farm OK".into());
    assert!(matches!(
        gap_as_error::<i32>(Ok(SubscriptionItem::Notice(warning.clone()))),
        Ok(SubscriptionItem::Notice(n)) if n == warning
    ));
    assert!(matches!(gap_as_error(Ok(SubscriptionItem::Data(7))), Ok(SubscriptionItem::Data(7))));
    assert!(matches!(gap_as_error::<i32>(Err(Error::ConnectionReset)), Err(Error::ConnectionReset)));
}

#[test]
fn filter_notice_drops_gaps() {
    for gap in [Gap::Lagged { skipped: 2 }, Gap::Reconnected] {
        assert!(filter_notice::<i32>(Ok(SubscriptionItem::Gap(gap))).is_none());
        assert_eq!(SubscriptionItem::<i32>::Gap(gap).into_data(), None);
    }
}

#[test]
fn drain_keeps_reading_past_a_gap() {
    assert!(drain_outcome::<i32>(Ok(SubscriptionItem::Gap(Gap::Reconnected))).is_none());
}

#[test]
fn gap_serde_round_trip() {
    for item in [
        SubscriptionItem::<i32>::Gap(Gap::Lagged { skipped: 5 }),
        SubscriptionItem::Gap(Gap::Reconnected),
    ] {
        let json = serde_json::to_string(&item).unwrap();
        assert_eq!(serde_json::from_str::<SubscriptionItem<i32>>(&json).unwrap(), item, "{json}");
    }
}

/// Whether `T` skips its cancel after a terminal error with `code`, on a
/// request sent with `context`.
fn rejection_ends_with<T: StreamDecoder<T>>(code: i32, context: &DecoderContext) -> bool {
    T::rejection_ends_request(&Notice::synthesized(code, String::new()), context)
}

/// [`rejection_ends_with`] on a request with the default context.
fn rejection_ends<T: StreamDecoder<T>>(code: i32) -> bool {
    rejection_ends_with::<T>(code, &DecoderContext::default())
}

/// Each opt-in covers only the code verified live to end the request at TWS;
/// another terminal code still cancels, so a request TWS keeps can't leak.
#[test]
fn rejection_ends_request_only_for_verified_codes() {
    use crate::accounts::{PnL, PnLSingle};
    use crate::contracts::ContractDetails;
    use crate::market_data::historical::HistoricalDataFrame;
    use crate::market_data::realtime::{Bar, MarketDepths, TickBidAsk, TickLast, TickMidpoint, TickTypes};
    use crate::scanner::ScannerData;

    struct Case {
        decoder: &'static str,
        ends: fn(i32) -> bool,
        /// Verified live to end the request at TWS; empty = no opt-in.
        verified: &'static [i32],
        /// Another terminal code, which must still cancel.
        other: i32,
    }
    let case = |decoder, ends, verified, other| Case {
        decoder,
        ends,
        verified,
        other,
    };
    // Wire literals, not the `notice.rs` constants: the table pins IB's codes
    // independently of the names. `other` is the code a leak would come from
    // where one is known (10197 on a market data snapshot).
    let cases = [
        case("TickTypes", rejection_ends::<TickTypes>, &[200, 354, 10089, 10168], 10197),
        case("Bar", rejection_ends::<Bar>, &[200, 354, 10089], 10197),
        case("TickLast", rejection_ends::<TickLast>, &[200, 354, 10089, 10189, 10190], 10197),
        case("TickBidAsk", rejection_ends::<TickBidAsk>, &[200, 354, 10089, 10189, 10190], 10197),
        case("TickMidpoint", rejection_ends::<TickMidpoint>, &[200, 354, 10089, 10189, 10190], 10197),
        case("MarketDepths", rejection_ends::<MarketDepths>, &[200, 354, 10089], 10197),
        case(
            "HistoricalDataFrame, keep_up_to_date",
            |code| rejection_ends_with::<HistoricalDataFrame>(code, &DecoderContext::default().with_keep_up_to_date(true)),
            &[200, 321],
            162,
        ),
        case("PnL", rejection_ends::<PnL>, &[321], 200),
        case("PnLSingle", rejection_ends::<PnLSingle>, &[321], 200),
        case("Vec<ScannerData>", rejection_ends::<Vec<ScannerData>>, &[162], 309),
        // Silent cancel live (no 366-style reply): nothing to gain, keep the safety net.
        case("ContractDetails", rejection_ends::<ContractDetails>, &[], 200),
    ];
    for Case {
        decoder,
        ends,
        verified,
        other,
    } in cases
    {
        for &code in verified {
            assert!(ends(code), "{decoder}: {code} is verified to end the request");
        }
        assert!(!ends(other), "{decoder}: {other} must still cancel");
    }
    // A one-shot query (no keep_up_to_date) has nothing to continue after any error.
    for code in [162, 200, 10197, 10314] {
        assert!(rejection_ends::<HistoricalDataFrame>(code), "one-shot HistoricalDataFrame: {code}");
    }
}

#[test]
fn cancel_frame_covers_each_cancel_outcome() {
    use crate::accounts::PnL;
    use crate::contracts::OptionChain;

    let context = DecoderContext::default();
    // The type has a cancel and the id it needs.
    assert_eq!(
        cancel_frame::<PnL>(&context, Some(9000)),
        PnL::cancel_message(0, Some(9000), None).expect("encodes"),
    );
    // The encode fails (no request id): logged, nothing to send.
    assert!(cancel_frame::<PnL>(&context, None).is_none());
    // The type has no cancel (the `StreamDecoder` default).
    assert!(cancel_frame::<OptionChain>(&context, Some(9000)).is_none());
}

/// Draining stops on a session that is down: a reset ended the request with the session, and a
/// cancel refused while reconnecting, or after a shutdown, never reached TWS.
#[test]
fn drain_outcome_stops_on_a_session_that_is_down() {
    for error in [Error::ConnectionReset, Error::Reconnecting, Error::Shutdown] {
        let expected = error.to_string();
        match drain_outcome::<()>(Err(error)) {
            Some(Err(e)) => assert_eq!(e.to_string(), expected),
            other => panic!("{expected}: expected the error back, got {other:?}"),
        }
    }
}

#[test]
fn for_earlier_subscription_turns_only_a_tws_error_into_a_notice() {
    let notice = Notice {
        request_id: Some(7),
        code: 105,
        message: "Order being modified does not match original order.".to_string(),
        error_time: None,
        advanced_order_reject_json: None,
    };

    let from_error = RoutedItem::Error(Error::Notice(notice.clone())).for_earlier_subscription();
    let from_notice = RoutedItem::Notice(notice.clone()).for_earlier_subscription();
    let from_other_error = RoutedItem::Error(Error::Cancelled).for_earlier_subscription();
    let from_response = RoutedItem::Response(ResponseMessage::from("3\0payload\0")).for_earlier_subscription();

    assert!(matches!(from_error, RoutedItem::Notice(n) if n == notice));
    assert!(matches!(from_notice, RoutedItem::Notice(n) if n == notice));
    assert!(matches!(from_other_error, RoutedItem::Error(Error::Cancelled)));
    assert!(matches!(from_response, RoutedItem::Response(_)));
}

/// Each decoder reads on only after the codes verified live to be followed by data: 10299 on
/// historical bars, 10197 on a market data stream (not a snapshot). Other codes still end them.
#[test]
fn error_continues_request_only_for_verified_codes() {
    use crate::market_data::historical::HistoricalDataFrame;
    use crate::market_data::realtime::{Bar, TickTypes};

    let stream = DecoderContext::default();
    let snapshot = DecoderContext::default().with_snapshot(true);
    let continues =
        |hook: fn(&Notice, &DecoderContext) -> bool, code, context: &DecoderContext| hook(&Notice::synthesized(code, String::new()), context);
    let cases: [(&str, bool, bool); 7] = [
        (
            "historical bars, 10299",
            continues(HistoricalDataFrame::error_continues_request, 10299, &stream),
            true,
        ),
        (
            "historical bars, 162",
            continues(HistoricalDataFrame::error_continues_request, 162, &stream),
            false,
        ),
        (
            "market data stream, 10197",
            continues(TickTypes::error_continues_request, 10197, &stream),
            true,
        ),
        (
            "market data snapshot, 10197",
            continues(TickTypes::error_continues_request, 10197, &snapshot),
            false,
        ),
        (
            "market data stream, 10299",
            continues(TickTypes::error_continues_request, 10299, &stream),
            false,
        ),
        (
            "market data stream, 354",
            continues(TickTypes::error_continues_request, 354, &stream),
            false,
        ),
        ("realtime bars, 10197", continues(Bar::error_continues_request, 10197, &stream), false),
    ];
    for (name, actual, expected) in cases {
        assert_eq!(actual, expected, "{name}");
    }
}

/// `notice_outcome`: only an opted-in notice before the batch end becomes a
/// terminal error; everything else stays a `Notice`.
#[test]
fn notice_outcome_fails_only_an_opted_in_notice_before_batch_end() {
    use crate::accounts::{PositionUpdate, PositionUpdateMulti};
    use crate::common::test_utils::helpers::test_notice;
    use crate::messages::POSITIONS_UNAVAILABLE_CODE;

    let notice = |code| test_notice(code, "Positions info is not available yet.");

    // (label, opted-in decoder, batch_ended, code, expect error)
    let cases = [
        ("positions, pending, 2151", true, false, POSITIONS_UNAVAILABLE_CODE, true),
        ("positions, live, 2151", true, true, POSITIONS_UNAVAILABLE_CODE, false),
        ("positions, pending, other warning", true, false, 2150, false),
        ("positions_multi, pending, 2151", false, false, POSITIONS_UNAVAILABLE_CODE, false),
    ];
    for (label, opted_in, batch_ended, code, expect_error) in cases {
        let is_error = if opted_in {
            notice_outcome::<PositionUpdate>(notice(code), batch_ended).is_err()
        } else {
            notice_outcome::<PositionUpdateMulti>(notice(code), batch_ended).is_err()
        };
        assert_eq!(is_error, expect_error, "{label}");
    }
}

/// 420 skips the realtime bars cancel only with a probed text; another 420
/// (a pacing violation, say) keeps it.
#[test]
fn realtime_bars_420_ends_request_only_with_probed_text() {
    use crate::market_data::realtime::Bar;

    let cases = [
        ("Invalid Real-time Query:No market data permissions for NYSE STK", true),
        ("Invalid Real-time Query:No historical market data for EUR/CASH@FXSUBPIP Last 0", true),
        ("Invalid Real-time Query:Historical data request pacing violation", false),
        ("", false),
    ];
    for (message, expected) in cases {
        let notice = Notice::synthesized(420, message.to_string());
        assert_eq!(Bar::rejection_ends_request(&notice, &DecoderContext::default()), expected, "{message:?}");
    }
}
