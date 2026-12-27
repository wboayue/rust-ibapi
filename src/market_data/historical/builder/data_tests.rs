use crate::common::test_utils::helpers::{assert_request, proto_error_response, proto_response, request_message_count, TEST_REQ_ID_FIRST};
use crate::contracts::Contract;
use crate::market_data::historical::{BarSize, BarTimestamp, Duration, HistoricalData, WhatToShow};
use crate::messages::IncomingMessages;
use crate::messages::ResponseMessage;
use crate::stubs::MessageBusStub;
use crate::testdata::builders::market_data::{
    historical_data_bar, historical_data_end_response, historical_data_request, historical_data_response, historical_data_update_response,
    HistoricalDataBarFields,
};
use crate::testdata::builders::ResponseProtoEncoder;
use crate::Error;
use time::macros::datetime;
use time::OffsetDateTime;

fn historical_data_response_pair() -> Vec<ResponseMessage> {
    response_pair(vec![historical_data_bar(1_678_886_400)
        .ohlc(185.50, 186.00, 185.25, 185.75)
        .volume(1000.0)
        .wap(185.70)
        .count(100)])
}

fn response_pair(bars: Vec<HistoricalDataBarFields>) -> Vec<ResponseMessage> {
    vec![
        proto_response(IncomingMessages::HistoricalData, historical_data_response().bars(bars).encode_proto()),
        proto_response(
            IncomingMessages::HistoricalDataEnd,
            historical_data_end_response()
                .start_date_str("20230315 09:30:00 UTC")
                .end_date_str("20230315 10:30:00 UTC")
                .encode_proto(),
        ),
    ]
}

/// 10299 ahead of the bars: TWS substitutes the `whatToShow` the error names and sends that
/// series, as for crypto `TRADES` (live 2026-11-24).
use crate::common::test_utils::helpers::WHAT_TO_SHOW_SUBSTITUTED_MESSAGE as SUBSTITUTED_MESSAGE;

fn substituted_response_pair() -> Vec<ResponseMessage> {
    let mut responses = vec![proto_error_response(TEST_REQ_ID_FIRST, 10299, SUBSTITUTED_MESSAGE)];
    responses.extend(historical_data_response_pair());
    responses
}

fn substituted_stream_responses() -> Vec<ResponseMessage> {
    let mut responses = substituted_response_pair();
    responses.push(proto_response(
        IncomingMessages::HistoricalDataUpdate,
        historical_data_update_response()
            .bar(historical_data_bar(1_678_890_000).ohlc(186.0, 186.5, 185.9, 186.25))
            .encode_proto(),
    ));
    responses
}

// Issue #835: IBKR counts durations in trading time, so `.between` over-fetches
// and must trim. The first bar is overshoot from the prior session.
const TRIM_START: OffsetDateTime = datetime!(2026-04-15 00:00 UTC);
const TRIM_END: OffsetDateTime = datetime!(2026-04-16 00:00 UTC);
const TRIM_BAR_BEFORE: OffsetDateTime = datetime!(2026-04-14 19:00 UTC);
const TRIM_BARS_INSIDE: [OffsetDateTime; 2] = [datetime!(2026-04-15 13:30 UTC), datetime!(2026-04-15 19:00 UTC)];

fn overshooting_response_pair() -> Vec<ResponseMessage> {
    response_pair(
        std::iter::once(TRIM_BAR_BEFORE)
            .chain(TRIM_BARS_INSIDE)
            .map(|dt| historical_data_bar(dt.unix_timestamp()).ohlc(1.0, 1.0, 1.0, 1.0))
            .collect(),
    )
}

fn assert_trimmed(data: &HistoricalData) {
    let dates: Vec<BarTimestamp> = data.bars.iter().map(|bar| bar.date).collect();
    assert_eq!(
        dates,
        TRIM_BARS_INSIDE.map(BarTimestamp::from),
        "bars outside the requested range were not trimmed"
    );
    assert_eq!((data.start, data.end), (TRIM_START, TRIM_END), "window should report the requested range");
}
const SPLIT_START: OffsetDateTime = datetime!(2026-11-23 15:00 UTC);
const SPLIT_END: OffsetDateTime = datetime!(2026-11-23 16:30 UTC);
const SPLIT_REQUESTS: [(OffsetDateTime, i32); 3] = [
    (SPLIT_END, 2000),
    (datetime!(2026-11-23 15:56:40 UTC), 2000),
    (datetime!(2026-11-23 15:23:20 UTC), 1400),
];
const SPLIT_BARS: [OffsetDateTime; 6] = [
    datetime!(2026-11-23 15:00:00 UTC),
    datetime!(2026-11-23 15:23:19 UTC),
    datetime!(2026-11-23 15:23:20 UTC),
    datetime!(2026-11-23 15:56:39 UTC),
    datetime!(2026-11-23 15:56:40 UTC),
    datetime!(2026-11-23 16:29:59 UTC),
];
const NO_DATA_MESSAGE: &str = "Historical Market Data Service error message:HMDS query returned no data: AAPL@SMART Trades";
/// The pacing refusal's text, as the paper Gateway sent it
/// (`docs/wire-facts/market-data.md#one-second-bar-requests-are-refused-under-three-pacing-rules`).
const PACING_MESSAGE: &str = "Historical Market Data Service error message:Historical data request pacing violation";
const OTHER_SPLIT_ERRORS: [(i32, &str); 4] = [
    (162, PACING_MESSAGE),
    (162, "Historical Market Data Service error message:API historical data query cancelled"),
    (162, "Historical Market Data Service error message:invalid step: 1"),
    (200, NO_DATA_MESSAGE),
];

fn bars_at(times: &[OffsetDateTime]) -> Vec<ResponseMessage> {
    response_pair(
        times
            .iter()
            .map(|time| historical_data_bar(time.unix_timestamp()).ohlc(1.0, 1.0, 1.0, 1.0))
            .collect(),
    )
}

fn split_replies() -> Vec<Vec<ResponseMessage>> {
    vec![
        bars_at(&[datetime!(2026-11-23 15:56:40 UTC), datetime!(2026-11-23 16:29:59 UTC)]),
        bars_at(&[
            datetime!(2026-11-23 15:23:20 UTC),
            datetime!(2026-11-23 15:56:39 UTC),
            datetime!(2026-11-23 15:56:40 UTC),
        ]),
        bars_at(&[
            datetime!(2026-11-23 14:59:59 UTC),
            datetime!(2026-11-23 15:00:00 UTC),
            datetime!(2026-11-23 15:23:19 UTC),
        ]),
    ]
}

fn no_data_reply(request_offset: i32) -> Vec<ResponseMessage> {
    vec![proto_error_response(TEST_REQ_ID_FIRST + request_offset, 162, NO_DATA_MESSAGE)]
}

fn split_bus(replies: Vec<Vec<ResponseMessage>>) -> std::sync::Arc<MessageBusStub> {
    std::sync::Arc::new(MessageBusStub::with_responses_per_request(replies))
}

/// The first `count` requests of the split range, each under its own request id.
fn assert_split_requests(bus: &MessageBusStub, contract: &Contract, count: usize) {
    assert_eq!(request_message_count(bus), count);
    for (index, (end, seconds)) in SPLIT_REQUESTS.into_iter().take(count).enumerate() {
        assert_request(
            bus,
            index,
            &historical_data_request()
                .request_id(TEST_REQ_ID_FIRST + index as i32)
                .contract(contract)
                .end_date(Some(end))
                .duration(Duration::seconds(seconds))
                .bar_size(BarSize::Sec)
                .what_to_show(WhatToShow::Trades)
                .use_rth(true),
        );
    }
}

fn assert_split_bars(data: &HistoricalData, expected_dates: &[OffsetDateTime]) {
    let dates: Vec<BarTimestamp> = data.bars.iter().map(|bar| bar.date).collect();
    assert_eq!(dates, expected_dates.iter().copied().map(BarTimestamp::from).collect::<Vec<_>>());
    assert_eq!((data.start, data.end), (SPLIT_START, SPLIT_END));
}

fn assert_split_failure(result: Result<HistoricalData, Error>, code: i32, message: &str, expected_dates: &[OffsetDateTime]) {
    let Err(Error::BarsBetween(partial)) = result else {
        panic!("expected BarsBetween, got: {result:?}");
    };
    assert_notice_error(partial.error, TEST_REQ_ID_FIRST + 1, code, message);
    assert_eq!((partial.fetched.start, partial.fetched.end), (SPLIT_REQUESTS[1].0, SPLIT_END));
    let dates: Vec<_> = partial.fetched.bars.iter().map(|bar| bar.date).collect();
    assert_eq!(dates, expected_dates.iter().copied().map(BarTimestamp::from).collect::<Vec<_>>());
}

/// A split fetch whose second request drew the pacing refusal: `BarsBetween` with no bars, and a
/// cause that `Notice::is_pacing_violation` recognizes.
fn assert_pacing_split_failure(result: Result<HistoricalData, Error>) {
    assert!(
        matches!(&result, Err(Error::BarsBetween(partial)) if matches!(&partial.error, Error::Notice(notice) if notice.is_pacing_violation())),
        "expected a pacing violation, got: {result:?}"
    );
    assert_split_failure(result, 162, PACING_MESSAGE, &[]);
}

/// A split fetch whose request budget ran out after the first request: `BarsBetween` with that
/// request's bars and `Timeout` as its cause.
fn assert_timed_out_after_first_request(result: Result<HistoricalData, Error>) {
    let Err(Error::BarsBetween(partial)) = result else {
        panic!("expected BarsBetween, got: {result:?}");
    };
    assert!(matches!(partial.error, Error::Timeout), "{:?}", partial.error);
    assert_eq!((partial.fetched.start, partial.fetched.end), (SPLIT_REQUESTS[1].0, SPLIT_END));
    let dates: Vec<_> = partial.fetched.bars.iter().map(|bar| bar.date).collect();
    assert_eq!(dates, SPLIT_BARS[4..].iter().copied().map(BarTimestamp::from).collect::<Vec<_>>());
}

/// The first split request answered, the second never.
fn first_request_answered_bus() -> std::sync::Arc<MessageBusStub> {
    let first = split_replies().remove(0);
    std::sync::Arc::new(MessageBusStub::with_responses_per_request(vec![first, vec![]]).keeping_channels_open())
}

fn assert_notice_error(error: Error, request_id: i32, code: i32, message: &str) {
    let Error::Notice(notice) = error else {
        panic!("expected notice error, got: {error:?}");
    };
    assert_eq!(
        (notice.request_id, notice.code, notice.message.as_str()),
        (Some(request_id), code, message)
    );
}

/// How a pacer test sends its bar request.
#[derive(Clone, Copy, Debug)]
enum PacedSend {
    Fetch,
    Subscribe,
    SubscribeWithUpdates,
}

/// Each bar request and the slots it takes from a `HistoricalPacer`: none for bars larger than
/// 30 seconds, two for `BidAsk` and one for anything else at 30 seconds or smaller.
const PACED_SENDS: [(&str, BarSize, WhatToShow, PacedSend, usize); 9] = [
    ("30-second fetch", BarSize::Sec30, WhatToShow::Trades, PacedSend::Fetch, 1),
    ("1-minute fetch", BarSize::Min, WhatToShow::Trades, PacedSend::Fetch, 0),
    ("5-second subscribe", BarSize::Sec5, WhatToShow::Trades, PacedSend::Subscribe, 1),
    (
        "1-second subscribe with updates",
        BarSize::Sec,
        WhatToShow::Trades,
        PacedSend::SubscribeWithUpdates,
        1,
    ),
    (
        "1-hour subscribe with updates",
        BarSize::Hour,
        WhatToShow::Trades,
        PacedSend::SubscribeWithUpdates,
        0,
    ),
    ("1-second midpoint fetch", BarSize::Sec, WhatToShow::MidPoint, PacedSend::Fetch, 1),
    ("1-second bid/ask fetch", BarSize::Sec, WhatToShow::BidAsk, PacedSend::Fetch, 2),
    ("30-second bid/ask subscribe", BarSize::Sec30, WhatToShow::BidAsk, PacedSend::Subscribe, 2),
    ("1-minute bid/ask fetch", BarSize::Min, WhatToShow::BidAsk, PacedSend::Fetch, 0),
];

#[cfg(feature = "sync")]
mod sync_tests {
    use std::sync::Arc;
    use time::macros::datetime;

    use std::time::Duration as StdDuration;

    use super::historical_data_response_pair;
    use crate::builder::ValidationError;
    use crate::client::blocking::Client;
    use crate::common::test_utils::helpers::{
        assert_request, count_proto_msgs, create_blocking_test_client_with_version, proto_error_response, request_message_count, TEST_REQ_ID_FIRST,
    };
    use crate::contracts::Contract;
    use crate::market_data::historical::HistoricalPacer;
    use crate::market_data::historical::{BarSize, Duration, HistoricalDataFrame, ToDuration, WhatToShow};
    use crate::market_data::TradingHours;
    use crate::messages::OutgoingMessages;
    use crate::server_versions;
    use crate::stubs::MessageBusStub;
    use crate::subscriptions::{Drained, SubscriptionItem};
    use crate::testdata::builders::market_data::historical_data_request;
    use crate::Error;

    fn client_with_data_pair() -> (Client, Arc<MessageBusStub>) {
        let bus = Arc::new(MessageBusStub::with_ordered_responses(historical_data_response_pair()));
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        (client, bus)
    }

    #[test]
    fn duration_defaults_ending_at_now() {
        let (client, bus) = client_with_data_pair();
        let contract = Contract::stock("AAPL").build();

        client
            .historical_data(&contract, BarSize::Hour)
            .duration(7.days())
            .fetch()
            .expect("fetch should succeed");

        assert_request(
            &bus,
            0,
            &historical_data_request()
                .request_id(TEST_REQ_ID_FIRST)
                .contract(&contract)
                .end_date(None)
                .duration(Duration::days(7))
                .bar_size(BarSize::Hour)
                .what_to_show(WhatToShow::Trades)
                .use_rth(true),
        );
    }

    #[test]
    fn ending_anchors_end_date() {
        let (client, bus) = client_with_data_pair();
        let contract = Contract::stock("AAPL").build();
        let end = datetime!(2026-04-15 16:00:00 UTC);

        client
            .historical_data(&contract, BarSize::Hour)
            .duration(2.days())
            .ending(end)
            .what_to_show(WhatToShow::MidPoint)
            .trading_hours(TradingHours::Extended)
            .fetch()
            .expect("fetch should succeed");

        assert_request(
            &bus,
            0,
            &historical_data_request()
                .request_id(TEST_REQ_ID_FIRST)
                .contract(&contract)
                .end_date(Some(end))
                .duration(Duration::days(2))
                .bar_size(BarSize::Hour)
                .what_to_show(WhatToShow::MidPoint)
                .use_rth(false),
        );
    }

    #[test]
    fn ending_before_duration_anchors_end_date() {
        let (client, bus) = client_with_data_pair();
        let contract = Contract::stock("AAPL").build();
        let end = datetime!(2026-04-15 16:00:00 UTC);

        client
            .historical_data(&contract, BarSize::Hour)
            .ending(end)
            .duration(2.days())
            .fetch()
            .expect("fetch should succeed");

        assert_request(
            &bus,
            0,
            &historical_data_request()
                .request_id(TEST_REQ_ID_FIRST)
                .contract(&contract)
                .end_date(Some(end))
                .duration(Duration::days(2))
                .bar_size(BarSize::Hour)
                .use_rth(true),
        );
    }

    #[test]
    fn between_computes_duration_from_range() {
        let (client, bus) = client_with_data_pair();
        let contract = Contract::stock("AAPL").build();
        let start = datetime!(2026-04-08 0:00 UTC);
        let end = datetime!(2026-04-15 0:00 UTC);

        client
            .historical_data(&contract, BarSize::Hour)
            .between(start, end)
            .fetch()
            .expect("fetch should succeed");

        // Unit choice is covered by `covering_duration_tests`; this pins the wiring.
        assert_request(
            &bus,
            0,
            &historical_data_request()
                .request_id(TEST_REQ_ID_FIRST)
                .contract(&contract)
                .end_date(Some(end))
                .duration(Duration::days(8))
                .bar_size(BarSize::Hour)
                .what_to_show(WhatToShow::Trades)
                .use_rth(true),
        );
    }

    #[test]
    fn between_on_continuous_future_sends_no_end_date() {
        let (client, bus) = client_with_data_pair();
        let contract = Contract::continuous_futures("ES").build();
        let now = time::OffsetDateTime::now_utc();
        // 10 days less an hour back: 10 whole days plus one session, whatever the exact time.
        let start = now - time::Duration::days(10) + time::Duration::hours(1);

        client
            .historical_data(&contract, BarSize::Hour)
            .between(start, start + time::Duration::days(2))
            .fetch()
            .expect("fetch should succeed");

        assert_request(
            &bus,
            0,
            &historical_data_request()
                .request_id(TEST_REQ_ID_FIRST)
                .contract(&contract)
                .end_date(None)
                .duration(Duration::days(11))
                .bar_size(BarSize::Hour)
                .what_to_show(WhatToShow::Trades)
                .use_rth(true),
        );
    }

    #[test]
    fn ending_on_continuous_future_errors() {
        let (client, bus) = create_blocking_test_client_with_version(server_versions::SIZE_RULES);
        let contract = Contract::continuous_futures("ES").build();
        let ending = || {
            client
                .historical_data(&contract, BarSize::Hour)
                .duration(2.days())
                .ending(datetime!(2026-04-15 0:00 UTC))
        };

        let fetched = ending().fetch();
        assert!(
            matches!(fetched, Err(Error::InvalidArgument(_))),
            "expected InvalidArgument, got: {fetched:?}"
        );
        let Err(err) = ending().subscribe() else {
            panic!("expected InvalidArgument")
        };
        assert!(matches!(err, Error::InvalidArgument(_)), "got: {err}");
        // Ending before duration reaches the same check.
        let reordered = client
            .historical_data(&contract, BarSize::Hour)
            .ending(datetime!(2026-04-15 0:00 UTC))
            .duration(2.days())
            .fetch();
        assert!(matches!(reordered, Err(Error::InvalidArgument(_))), "got: {reordered:?}");
        assert_eq!(request_message_count(&bus), 0, "nothing sent");
    }

    #[test]
    fn between_trims_bars_outside_range() {
        let bus = Arc::new(MessageBusStub::with_ordered_responses(super::overshooting_response_pair()));
        let client = Client::stubbed(bus, server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::stock("AAPL").build();
        let data = client
            .historical_data(&contract, BarSize::Hour)
            .between(super::TRIM_START, super::TRIM_END)
            .fetch()
            .expect("fetch should succeed");

        super::assert_trimmed(&data);
    }

    #[test]
    fn between_splits_one_second_range_over_requests() {
        let bus = super::split_bus(super::split_replies());
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::stock("AAPL").build();

        let data = client
            .historical_data(&contract, BarSize::Sec)
            .between(super::SPLIT_START, super::SPLIT_END)
            .fetch()
            .expect("fetch should succeed");

        super::assert_split_requests(&bus, &contract, 3);
        super::assert_split_bars(&data, &super::SPLIT_BARS);
    }

    #[test]
    fn between_max_requests_stops_the_split_and_reports_where_the_bars_begin() {
        let bus = super::split_bus(super::split_replies());
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::stock("AAPL").build();

        let data = client
            .historical_data(&contract, BarSize::Sec)
            .between(super::SPLIT_START, super::SPLIT_END)
            .max_requests(2)
            .fetch()
            .expect("fetch should return the bars of two requests");

        super::assert_split_requests(&bus, &contract, 2);
        assert_eq!((data.start, data.end), (super::SPLIT_REQUESTS[2].0, super::SPLIT_END));
        let dates: Vec<_> = data.bars.iter().map(|bar| bar.date).collect();
        assert_eq!(dates, super::SPLIT_BARS[2..].iter().copied().map(Into::into).collect::<Vec<_>>());
    }

    #[test]
    fn between_max_requests_at_or_over_the_split_fetches_the_range() {
        let bus = super::split_bus(super::split_replies());
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::stock("AAPL").build();

        let data = client
            .historical_data(&contract, BarSize::Sec)
            .between(super::SPLIT_START, super::SPLIT_END)
            .max_requests(3)
            .fetch()
            .expect("fetch should succeed");

        super::assert_split_requests(&bus, &contract, 3);
        super::assert_split_bars(&data, &super::SPLIT_BARS);
    }

    #[test]
    fn between_max_requests_rejects_zero_and_subscribe() {
        let bus = super::split_bus(super::split_replies());
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::stock("AAPL").build();

        let zero = client
            .historical_data(&contract, BarSize::Sec)
            .between(super::SPLIT_START, super::SPLIT_END)
            .max_requests(0)
            .fetch();
        assert!(
            matches!(&zero, Err(Error::InvalidArgument(message)) if message.contains("max_requests(): must be at least 1")),
            "fetch: {zero:?}"
        );

        // `Subscription` has no `Debug`, so this message can't print the result.
        let subscribed = client
            .historical_data(&contract, BarSize::Sec)
            .between(super::SPLIT_REQUESTS[1].0, super::SPLIT_END)
            .max_requests(1)
            .subscribe();
        assert!(
            matches!(&subscribed, Err(Error::InvalidArgument(message)) if message.contains("max_requests applies to .fetch() only")),
            "subscribe"
        );

        assert_eq!(request_message_count(&bus), 0);
    }

    #[test]
    fn between_split_no_data_page_preserves_populated_pages() {
        let mut replies = super::split_replies();
        replies[1] = super::no_data_reply(1);
        let bus = super::split_bus(replies);
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::stock("AAPL").build();

        let data = client
            .historical_data(&contract, BarSize::Sec)
            .between(super::SPLIT_START, super::SPLIT_END)
            .fetch()
            .expect("fetch should skip the no-data page");

        super::assert_split_requests(&bus, &contract, 3);
        let bars = super::SPLIT_BARS;
        super::assert_split_bars(&data, &[bars[0], bars[1], bars[4], bars[5]]);
    }

    #[test]
    fn between_split_no_data_on_every_page_returns_the_first_notice() {
        let bus = super::split_bus((0..3).map(super::no_data_reply).collect());
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::stock("AAPL").build();

        let error = client
            .historical_data(&contract, BarSize::Sec)
            .between(super::SPLIT_START, super::SPLIT_END)
            .fetch()
            .expect_err("fetch should return the no-data notice, as one request would");

        super::assert_split_requests(&bus, &contract, 3);
        super::assert_notice_error(error, TEST_REQ_ID_FIRST, 162, super::NO_DATA_MESSAGE);
    }

    #[test]
    fn between_split_pacing_error_after_empty_first_page_reports_progress() {
        let bus = super::split_bus(vec![
            super::no_data_reply(0),
            vec![proto_error_response(TEST_REQ_ID_FIRST + 1, 162, super::PACING_MESSAGE)],
        ]);
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::stock("AAPL").build();

        let result = client
            .historical_data(&contract, BarSize::Sec)
            .between(super::SPLIT_START, super::SPLIT_END)
            .fetch();

        super::assert_pacing_split_failure(result);
        super::assert_split_requests(&bus, &contract, 2);
    }

    #[test]
    fn between_split_propagates_other_errors_with_partial_bars() {
        let contract = Contract::stock("AAPL").build();
        for (code, message) in super::OTHER_SPLIT_ERRORS {
            let replies = vec![
                super::split_replies().remove(0),
                vec![proto_error_response(TEST_REQ_ID_FIRST + 1, code, message)],
            ];
            let bus = super::split_bus(replies);
            let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);

            let result = client
                .historical_data(&contract, BarSize::Sec)
                .between(super::SPLIT_START, super::SPLIT_END)
                .fetch();

            super::assert_split_failure(result, code, message, &super::SPLIT_BARS[4..]);
            super::assert_split_requests(&bus, &contract, 2);
        }
    }

    #[test]
    fn between_single_request_propagates_no_data_error() {
        let bus = super::split_bus(vec![super::no_data_reply(0)]);
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::stock("AAPL").build();

        let error = client
            .historical_data(&contract, BarSize::Sec)
            .between(super::SPLIT_REQUESTS[1].0, super::SPLIT_END)
            .fetch()
            .expect_err("fetch should return the original notice");

        super::assert_notice_error(error, TEST_REQ_ID_FIRST, 162, super::NO_DATA_MESSAGE);
        super::assert_split_requests(&bus, &contract, 1);
    }

    #[test]
    fn between_within_one_second_bar_limit_sends_one_request() {
        let (client, bus) = client_with_data_pair();
        let contract = Contract::stock("AAPL").build();
        let end = datetime!(2026-11-23 16:30 UTC);

        client
            .historical_data(&contract, BarSize::Sec)
            .between(end - time::Duration::seconds(2000), end)
            .fetch()
            .expect("fetch should succeed");

        assert_eq!(request_message_count(&bus), 1);
        assert_request(
            &bus,
            0,
            &historical_data_request()
                .request_id(TEST_REQ_ID_FIRST)
                .contract(&contract)
                .end_date(Some(end))
                .duration(Duration::seconds(2000))
                .bar_size(BarSize::Sec)
                .what_to_show(WhatToShow::Trades)
                .use_rth(true),
        );
    }

    #[test]
    fn between_max_requests_leaves_a_single_request_range_as_it_is() {
        let (client, bus) = client_with_data_pair();
        let contract = Contract::stock("AAPL").build();
        let end = datetime!(2026-11-23 16:30 UTC);
        let start = end - time::Duration::seconds(2000);

        let data = client
            .historical_data(&contract, BarSize::Sec)
            .between(start, end)
            .max_requests(1)
            .fetch()
            .expect("fetch should succeed");

        assert_eq!(request_message_count(&bus), 1);
        assert_eq!((data.start, data.end), (start, end));
    }

    #[test]
    fn between_one_request_cannot_serve_errors_up_front() {
        let (client, bus) = create_blocking_test_client_with_version(server_versions::SIZE_RULES);
        let stock = Contract::stock("AAPL").build();
        let future = Contract::continuous_futures("ES").build();
        let now = time::OffsetDateTime::now_utc();
        let (start, end) = (now - time::Duration::seconds(3000), now - time::Duration::seconds(2500));

        let Err(subscribed) = client
            .historical_data(&stock, BarSize::Sec)
            .between(super::SPLIT_START, super::SPLIT_END)
            .subscribe()
        else {
            panic!("expected InvalidRange")
        };
        let fetched = client.historical_data(&future, BarSize::Sec).between(start, end).fetch();
        let Err(future_subscribed) = client.historical_data(&future, BarSize::Sec).between(start, end).subscribe() else {
            panic!("expected InvalidRange")
        };

        assert!(
            matches!(&subscribed, Error::Validation(ValidationError::InvalidRange { start, end, .. }) if *start == super::SPLIT_START && *end == super::SPLIT_END),
            "got: {subscribed}"
        );
        assert!(
            matches!(&fetched, Err(Error::Validation(ValidationError::InvalidRange { start: s, end: e, .. })) if *s == start && *e == end),
            "got: {fetched:?}"
        );
        assert!(
            matches!(&future_subscribed, Error::Validation(ValidationError::InvalidRange { start: s, end: e, .. }) if *s == start && *e == end),
            "got: {future_subscribed}"
        );
        assert_eq!(request_message_count(&bus), 0, "nothing sent");
    }

    #[test]
    fn between_with_inverted_range_errors() {
        let (client, _bus) = create_blocking_test_client_with_version(server_versions::SIZE_RULES);
        let contract = Contract::stock("AAPL").build();

        let (start, end) = (datetime!(2026-04-15 0:00 UTC), datetime!(2026-04-08 0:00 UTC));

        let result = client.historical_data(&contract, BarSize::Hour).between(start, end).fetch();

        assert!(
            matches!(result, Err(Error::Validation(ValidationError::InvalidRange { start: s, end: e, .. })) if s == start && e == end),
            "expected InvalidRange, got: {result:?}"
        );
    }

    // ---- subscribe ----

    fn bars_only_client() -> (Client, Arc<MessageBusStub>) {
        let bus = Arc::new(MessageBusStub::with_ordered_responses(historical_data_response_pair()[..1].to_vec()));
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        (client, bus)
    }

    fn cancels(bus: &MessageBusStub) -> usize {
        count_proto_msgs(&bus.request_messages(), OutgoingMessages::CancelHistoricalData)
    }

    #[test]
    fn subscribe_sends_once_under_request_id() {
        let (client, bus) = client_with_data_pair();
        let contract = Contract::stock("AAPL").build();
        let (start, end) = (datetime!(2026-04-08 0:00 UTC), datetime!(2026-04-15 0:00 UTC));

        let request = client.historical_data(&contract, BarSize::Hour).between(start, end).buffer_limit(8);
        let request_id = request.request_id();
        assert_eq!(request_message_count(&bus), 0, "building the request sends nothing");

        let _subscription = request.subscribe().expect("subscribe failed");
        assert_eq!(request_message_count(&bus), 1);
        assert_request(
            &bus,
            0,
            &historical_data_request()
                .request_id(request_id)
                .contract(&contract)
                .end_date(Some(end))
                .duration(Duration::days(8))
                .bar_size(BarSize::Hour)
                .what_to_show(WhatToShow::Trades)
                .use_rth(true)
                .keep_up_to_date(false),
        );
        assert_eq!(*bus.buffer_limits.read().unwrap(), vec![8]);
    }

    #[test]
    fn subscribe_yields_bars_then_end_without_cancel() {
        let (client, bus) = client_with_data_pair();
        let contract = Contract::stock("AAPL").build();

        let subscription = client.historical_data(&contract, BarSize::Hour).duration(1.days()).subscribe().unwrap();

        let Some(Ok(SubscriptionItem::Data(HistoricalDataFrame::Bars(bars)))) = subscription.next() else {
            panic!("expected bars first");
        };
        assert_eq!(bars.len(), 1);
        assert!(matches!(
            subscription.next(),
            Some(Ok(SubscriptionItem::Data(HistoricalDataFrame::End { start, end }))) if end > start
        ));
        assert!(subscription.next().is_none(), "nothing follows End");

        drop(subscription);
        assert_eq!(cancels(&bus), 0, "no cancel after End");
    }

    /// `End` carries the served window `trim_to` needs, so collecting keeps it (#1329).
    #[test]
    fn subscribe_collect_to_end_within_keeps_end() {
        let (client, _bus) = client_with_data_pair();
        let contract = Contract::stock("AAPL").build();

        let subscription = client.historical_data(&contract, BarSize::Hour).duration(1.days()).subscribe().unwrap();
        let frames = subscription.collect_to_end_within(StdDuration::from_secs(2)).unwrap();

        assert!(
            matches!(frames.as_slice(), [HistoricalDataFrame::Bars(bars), HistoricalDataFrame::End { start, end }] if bars.len() == 1 && end > start),
            "got {frames:?}"
        );
    }

    #[test]
    fn subscribe_dropped_before_end_cancels() {
        let (client, bus) = bars_only_client();
        let contract = Contract::stock("AAPL").build();

        let subscription = client.historical_data(&contract, BarSize::Hour).duration(1.days()).subscribe().unwrap();
        assert!(matches!(
            subscription.next(),
            Some(Ok(SubscriptionItem::Data(HistoricalDataFrame::Bars(_))))
        ));
        drop(subscription);

        assert_eq!(cancels(&bus), 1);
    }

    #[test]
    fn subscribe_rejection_read_then_drained_writes_no_cancel() {
        let bus = Arc::new(MessageBusStub::with_ordered_responses(vec![proto_error_response(
            TEST_REQ_ID_FIRST,
            162,
            "Historical Market Data Service error message:HMDS query returned no data",
        )]));
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::stock("AAPL").build();

        let subscription = client.historical_data(&contract, BarSize::Hour).duration(1.days()).subscribe().unwrap();
        assert!(matches!(subscription.next(), Some(Err(Error::Notice(notice))) if notice.code == 162));
        let outcome = subscription.cancel_and_drain(StdDuration::from_secs(2)).unwrap();

        assert!(matches!(outcome, Drained::Rejected(notice) if notice.code == 162));
        assert_eq!(cancels(&bus), 0, "the rejection ended the request at TWS");
    }

    /// With updates, `End` is mid-stream: drop after it must still cancel, or
    /// the request keeps streaming at TWS.
    #[test]
    fn subscribe_with_updates_dropped_after_end_cancels() {
        let (client, bus) = client_with_data_pair();
        let contract = Contract::stock("AAPL").build();

        let subscription = client
            .historical_data(&contract, BarSize::Hour)
            .duration(1.days())
            .subscribe_with_updates()
            .unwrap();
        assert!(matches!(
            subscription.next(),
            Some(Ok(SubscriptionItem::Data(HistoricalDataFrame::Bars(_))))
        ));
        assert!(matches!(
            subscription.next(),
            Some(Ok(SubscriptionItem::Data(HistoricalDataFrame::End { .. })))
        ));
        drop(subscription);

        assert_eq!(cancels(&bus), 1, "End does not end a keep-up-to-date request");
    }

    /// With updates, only 200 is verified to end the request; 162 keeps the cancel.
    #[test]
    fn subscribe_with_updates_rejection_162_still_cancels() {
        let bus = Arc::new(MessageBusStub::with_ordered_responses(vec![proto_error_response(
            TEST_REQ_ID_FIRST,
            162,
            "Historical Market Data Service error message:HMDS query returned no data",
        )]));
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::stock("AAPL").build();

        let subscription = client
            .historical_data(&contract, BarSize::Hour)
            .duration(1.days())
            .subscribe_with_updates()
            .unwrap();
        assert!(matches!(subscription.next(), Some(Err(Error::Notice(notice))) if notice.code == 162));
        drop(subscription);

        assert_eq!(cancels(&bus), 1);
    }

    #[test]
    fn subscribe_rejects_invalid_arguments_unsent() {
        let (client, bus) = client_with_data_pair();
        let contract = Contract::stock("AAPL").build();

        let adjusted_with_end = client
            .historical_data(&contract, BarSize::Hour)
            .what_to_show(WhatToShow::AdjustedLast)
            .duration(1.days())
            .ending(datetime!(2026-04-15 0:00 UTC))
            .subscribe();
        let zero_limit = client
            .historical_data(&contract, BarSize::Hour)
            .duration(1.days())
            .buffer_limit(0)
            .subscribe();

        for result in [adjusted_with_end, zero_limit] {
            let Err(err) = result else { panic!("expected InvalidArgument") };
            assert!(matches!(err, Error::InvalidArgument(_)), "got: {err}");
        }
        assert_eq!(request_message_count(&bus), 0, "nothing sent");
    }

    #[test]
    fn subscribe_with_updates_rejects_agg_trades_unsent() {
        let (client, bus) = client_with_data_pair();
        // TWS answers 321 on crypto and stocks alike.
        for contract in [Contract::crypto("BTC").build(), Contract::stock("AAPL").build()] {
            let result = client
                .historical_data(&contract, BarSize::Hour)
                .what_to_show(WhatToShow::AggTrades)
                .duration(1.days())
                .subscribe_with_updates();
            let Err(err) = result else { panic!("expected InvalidArgument") };
            assert!(matches!(err, Error::InvalidArgument(_)), "got: {err}");
        }
        assert_eq!(request_message_count(&bus), 0, "nothing sent");
    }

    #[test]
    fn subscribe_connection_reset_is_not_resent() {
        let bus = Arc::new(MessageBusStub::with_ordered_responses(historical_data_response_pair()).with_connection_resets(1));
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::stock("AAPL").build();

        let subscription = client.historical_data(&contract, BarSize::Hour).duration(1.days()).subscribe().unwrap();

        assert!(matches!(subscription.next(), Some(Err(Error::ConnectionReset))));
        assert!(subscription.next().is_none());
        assert_eq!(request_message_count(&bus), 1, "subscribe never resends");
    }

    #[test]
    fn subscribe_yields_10299_as_a_notice_then_the_bars() {
        let bus = Arc::new(MessageBusStub::with_ordered_responses(super::substituted_response_pair()));
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::crypto("BTC").build();

        let subscription = client.historical_data(&contract, BarSize::Hour).duration(1.days()).subscribe().unwrap();
        let notice = subscription.next();
        let bars = subscription.next();
        let end = subscription.next();
        let after = subscription.next();
        drop(subscription);

        assert!(
            matches!(&notice, Some(Ok(SubscriptionItem::Notice(n))) if n.code == 10299),
            "got {notice:?}"
        );
        assert!(
            matches!(&bars, Some(Ok(SubscriptionItem::Data(HistoricalDataFrame::Bars(b)))) if b.len() == 1),
            "got {bars:?}"
        );
        assert!(
            matches!(&end, Some(Ok(SubscriptionItem::Data(HistoricalDataFrame::End { .. })))),
            "got {end:?}"
        );
        assert!(after.is_none());
        assert_eq!(cancels(&bus), 0, "no cancel after End");
    }

    #[test]
    fn fetch_returns_the_bars_after_10299() {
        let bus = Arc::new(MessageBusStub::with_ordered_responses(super::substituted_response_pair()));
        let client = Client::stubbed(bus, server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::crypto("BTC").build();

        let data = client
            .historical_data(&contract, BarSize::Hour)
            .duration(1.days())
            .fetch()
            .expect("10299 must not fail the fetch");

        assert_eq!(data.bars.len(), 1);
        assert_eq!(data.bars[0].close, 185.75);
    }

    #[test]
    fn stream_yields_10299_as_a_notice_then_bars_and_updates() {
        let bus = Arc::new(MessageBusStub::with_ordered_responses(super::substituted_stream_responses()));
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::crypto("BTC").build();

        let subscription = client
            .historical_data(&contract, BarSize::Min)
            .duration(1.days())
            .subscribe_with_updates()
            .unwrap();
        let mut items = Vec::new();
        for _ in 0..4 {
            items.push(subscription.next());
        }

        assert!(
            matches!(&items[0], Some(Ok(SubscriptionItem::Notice(n))) if n.code == 10299),
            "got {:?}",
            items[0]
        );
        assert!(
            matches!(&items[1], Some(Ok(SubscriptionItem::Data(HistoricalDataFrame::Bars(b)))) if b.len() == 1),
            "got {:?}",
            items[1]
        );
        assert!(
            matches!(&items[2], Some(Ok(SubscriptionItem::Data(HistoricalDataFrame::End { .. })))),
            "got {:?}",
            items[2]
        );
        assert!(
            matches!(&items[3], Some(Ok(SubscriptionItem::Data(HistoricalDataFrame::Update(b)))) if b.close == 186.25),
            "got {:?}",
            items[3]
        );

        drop(subscription);
        assert_eq!(cancels(&bus), 1, "10299 is not a rejection; drop still cancels");
    }

    #[test]
    fn request_timeout_keeps_the_bars_before_an_unanswered_request() {
        let bus = super::first_request_answered_bus();
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA).without_one_shot_timeout();
        let contract = Contract::stock("AAPL").build();

        let result = client
            .historical_data(&contract, BarSize::Sec)
            .between(super::SPLIT_START, super::SPLIT_END)
            .request_timeout(StdDuration::from_millis(800))
            .fetch();

        super::assert_timed_out_after_first_request(result);
        // The timed-out second request is cancelled at TWS
        let messages = bus.request_messages();
        assert_eq!(count_proto_msgs(&messages, OutgoingMessages::RequestHistoricalData), 2);
        assert_eq!(count_proto_msgs(&messages, OutgoingMessages::CancelHistoricalData), 1);
    }

    // The 0.5 s between split requests counts against the budget
    #[test]
    fn request_timeout_does_not_space_requests_past_it() {
        let bus = super::split_bus(super::split_replies());
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::stock("AAPL").build();

        let result = client
            .historical_data(&contract, BarSize::Sec)
            .between(super::SPLIT_START, super::SPLIT_END)
            .request_timeout(StdDuration::from_millis(450))
            .fetch();

        super::assert_timed_out_after_first_request(result);
        super::assert_split_requests(&bus, &contract, 1);
    }

    #[test]
    fn request_timeout_keeps_the_shorter_one_shot_bound() {
        let bus = super::first_request_answered_bus();
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA).with_one_shot_timeout(StdDuration::from_millis(50));
        let contract = Contract::stock("AAPL").build();
        let started = std::time::Instant::now();

        let result = client
            .historical_data(&contract, BarSize::Sec)
            .between(super::SPLIT_START, super::SPLIT_END)
            .request_timeout(StdDuration::from_secs(30))
            .fetch();

        assert!(started.elapsed() < StdDuration::from_secs(10), "took {:?}", started.elapsed());
        super::assert_timed_out_after_first_request(result);
    }

    #[test]
    fn request_timeout_at_zero_sends_nothing() {
        let bus = super::split_bus(super::split_replies());
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::stock("AAPL").build();

        let result = client
            .historical_data(&contract, BarSize::Sec)
            .between(super::SPLIT_START, super::SPLIT_END)
            .request_timeout(StdDuration::ZERO)
            .fetch();

        assert!(matches!(result, Err(Error::Timeout)), "{result:?}");
        assert_eq!(request_message_count(&bus), 0);
    }

    #[test]
    fn request_timeout_does_not_wait_for_a_pacer_slot_past_it() {
        let pacer = HistoricalPacer::new(1, StdDuration::from_secs(600));
        pacer.reserve(std::time::Instant::now(), 1);
        let bus = super::split_bus(super::split_replies());
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA).with_historical_pacer(pacer.clone());
        let contract = Contract::stock("AAPL").build();
        let started = std::time::Instant::now();

        let result = client
            .historical_data(&contract, BarSize::Sec)
            .between(super::SPLIT_START, super::SPLIT_END)
            .request_timeout(StdDuration::from_secs(5))
            .fetch();

        assert!(matches!(result, Err(Error::Timeout)), "{result:?}");
        assert!(started.elapsed() < StdDuration::from_secs(5), "took {:?}", started.elapsed());
        assert_eq!(request_message_count(&bus), 0);
        assert_eq!(pacer.reserved(std::time::Instant::now()), 1, "the refused request took no slot");
    }

    #[test]
    fn request_timeout_at_zero_takes_no_pacer_slot() {
        let pacer = HistoricalPacer::new(1, StdDuration::from_secs(600));
        let (client, bus) = client_with_data_pair();
        let client = client.with_historical_pacer(pacer.clone());
        let contract = Contract::stock("AAPL").build();

        let result = client
            .historical_data(&contract, BarSize::Sec)
            .between(super::SPLIT_START, super::SPLIT_START + time::Duration::minutes(30))
            .request_timeout(StdDuration::ZERO)
            .fetch();

        assert!(matches!(result, Err(Error::Timeout)), "{result:?}");
        assert_eq!(request_message_count(&bus), 0);
        assert_eq!(pacer.reserved(std::time::Instant::now()), 0);
    }

    #[test]
    fn request_timeout_waits_for_a_pacer_slot_within_it() {
        let window = StdDuration::from_millis(200);
        let pacer = HistoricalPacer::new(1, window);
        pacer.reserve(std::time::Instant::now(), 1);
        let (client, bus) = client_with_data_pair();
        let client = client.with_historical_pacer(pacer);
        let contract = Contract::stock("AAPL").build();
        let started = std::time::Instant::now();

        client
            .historical_data(&contract, BarSize::Sec)
            .between(super::SPLIT_START, super::SPLIT_START + time::Duration::minutes(30))
            .request_timeout(StdDuration::from_secs(5))
            .fetch()
            .expect("the slot comes within the budget");

        assert!(started.elapsed() >= window - StdDuration::from_millis(20), "took {:?}", started.elapsed());
        assert_eq!(request_message_count(&bus), 1);
    }

    #[test]
    fn request_timeout_is_rejected_by_subscribe() {
        let (client, bus) = client_with_data_pair();
        let contract = Contract::stock("AAPL").build();

        let result = client
            .historical_data(&contract, BarSize::Hour)
            .between(datetime!(2026-04-08 0:00 UTC), datetime!(2026-04-15 0:00 UTC))
            .request_timeout(StdDuration::from_secs(5))
            .subscribe();

        assert!(matches!(result, Err(Error::InvalidArgument(_))), "subscribe has no budget");
        assert_eq!(request_message_count(&bus), 0);
    }

    #[test]
    fn historical_pacer_counts_bar_requests_of_30_seconds_or_less() {
        for (name, bar_size, what_to_show, send, slots) in super::PACED_SENDS {
            let pacer = HistoricalPacer::default();
            let (client, _bus) = client_with_data_pair();
            let client = client.with_historical_pacer(pacer.clone());
            let contract = Contract::stock("AAPL").build();
            let request = client
                .historical_data(&contract, bar_size)
                .what_to_show(what_to_show)
                .duration(1800.seconds());

            match send {
                super::PacedSend::Fetch => drop(request.fetch().expect(name)),
                super::PacedSend::Subscribe => drop(request.subscribe().expect(name)),
                super::PacedSend::SubscribeWithUpdates => drop(request.subscribe_with_updates().expect(name)),
            }

            assert_eq!(pacer.reserved(std::time::Instant::now()), slots, "{name}");
        }
    }

    #[test]
    fn historical_pacer_holds_a_request_over_the_budget() {
        let window = StdDuration::from_millis(200);
        let pacer = HistoricalPacer::new(1, window);
        pacer.reserve(std::time::Instant::now(), 1);
        let (client, _bus) = client_with_data_pair();
        let client = client.with_historical_pacer(pacer);
        let contract = Contract::stock("AAPL").build();
        let started = std::time::Instant::now();

        client
            .historical_data(&contract, BarSize::Sec)
            .duration(1800.seconds())
            .fetch()
            .expect("fetch should succeed");

        assert!(started.elapsed() >= window - StdDuration::from_millis(20), "took {:?}", started.elapsed());
    }

    #[test]
    fn historical_pacer_counts_each_split_request() {
        let pacer = HistoricalPacer::default();
        let bus = super::split_bus(super::split_replies());
        let client = Client::stubbed(bus, server_versions::PROTOBUF_HISTORICAL_DATA).with_historical_pacer(pacer.clone());
        let contract = Contract::stock("AAPL").build();

        client
            .historical_data(&contract, BarSize::Sec)
            .between(super::SPLIT_START, super::SPLIT_END)
            .fetch()
            .expect("fetch should succeed");

        assert_eq!(pacer.reserved(std::time::Instant::now()), 3);
    }

    #[test]
    fn on_sent_reports_each_split_request() {
        let bus = super::split_bus(super::split_replies());
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::stock("AAPL").build();
        let mut sent = Vec::new();

        let data = client
            .historical_data(&contract, BarSize::Sec)
            .between(super::SPLIT_START, super::SPLIT_END)
            .on_sent(|id| sent.push((id, request_message_count(&bus))))
            .fetch()
            .expect("fetch should succeed");

        assert_eq!(sent, [(TEST_REQ_ID_FIRST, 1), (TEST_REQ_ID_FIRST + 1, 2), (TEST_REQ_ID_FIRST + 2, 3)]);
        super::assert_split_bars(&data, &super::SPLIT_BARS);
    }

    #[test]
    fn keep_up_to_date_computes_duration_after_reserving_a_pacing_slot() {
        let pacer = HistoricalPacer::new(1, StdDuration::from_secs(600));
        let (client, bus) = client_with_data_pair();
        let client = client.with_historical_pacer(pacer.clone());
        let contract = Contract::stock("AAPL").build();

        let _subscription = client
            .historical_data(&contract, BarSize::Sec5)
            .what_to_show(WhatToShow::MidPoint)
            .trading_hours(TradingHours::Extended)
            .duration_at_send(|| {
                assert_eq!(pacer.reserved(std::time::Instant::now()), 1);
                assert_eq!(request_message_count(&bus), 0);
                600.seconds()
            })
            .subscribe_with_updates()
            .unwrap();

        assert_eq!(request_message_count(&bus), 1);
        assert_request(
            &bus,
            0,
            &historical_data_request()
                .request_id(TEST_REQ_ID_FIRST)
                .contract(&contract)
                .duration(600.seconds())
                .bar_size(BarSize::Sec5)
                .what_to_show(WhatToShow::MidPoint)
                .use_rth(false)
                .keep_up_to_date(true),
        );
    }

    /// `subscribe` and `subscribe_with_updates` report their one write, after it, and a request
    /// refused before it is written reports nothing.
    #[test]
    fn on_sent_reports_a_subscription_write() {
        type Open = fn(crate::market_data::historical::HistoricalDataBuilder<'_, Client>) -> Result<(), Error>;
        let cases: [(&str, Open, usize); 3] = [
            ("subscribe", |b| b.duration(1.days()).subscribe().map(drop), 1),
            ("subscribe_with_updates", |b| b.duration(1.days()).subscribe_with_updates().map(drop), 1),
            (
                "subscribe refused before writing",
                |b| b.duration(1.days()).what_to_show(WhatToShow::Schedule).subscribe().map(drop),
                0,
            ),
        ];
        for (name, open, writes) in cases {
            let (client, bus) = client_with_data_pair();
            let contract = Contract::stock("AAPL").build();
            let sent = std::sync::Mutex::new(Vec::new());

            let builder = client
                .historical_data(&contract, BarSize::Min15)
                .on_sent(|id| sent.lock().unwrap().push((id, request_message_count(&bus))));
            let result = open(builder);

            assert_eq!(result.is_ok(), writes == 1, "{name}: {result:?}");
            let expected: Vec<_> = (0..writes).map(|_| (TEST_REQ_ID_FIRST, 1)).collect();
            assert_eq!(sent.into_inner().unwrap(), expected, "{name}");
        }
    }
}

#[cfg(feature = "async")]
mod async_tests {
    use std::sync::Arc;
    use time::macros::datetime;

    use futures::StreamExt;
    use std::time::Duration as StdDuration;

    use super::historical_data_response_pair;
    use crate::builder::ValidationError;
    use crate::client::r#async::Client;
    use crate::common::test_utils::helpers::{
        assert_request, count_proto_msgs, create_test_client_with_version, proto_error_response, request_message_count, TEST_REQ_ID_FIRST,
    };
    use crate::contracts::Contract;
    use crate::market_data::historical::HistoricalPacer;
    use crate::market_data::historical::{BarSize, Duration, HistoricalDataFrame, ToDuration, WhatToShow};
    use crate::messages::OutgoingMessages;
    use crate::server_versions;
    use crate::stubs::MessageBusStub;
    use crate::subscriptions::{Drained, SubscriptionItem};
    use crate::testdata::builders::market_data::historical_data_request;
    use crate::Error;

    fn client_with_data_pair() -> (Client, Arc<MessageBusStub>) {
        let bus = Arc::new(MessageBusStub::with_ordered_responses(historical_data_response_pair()));
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        (client, bus)
    }

    #[tokio::test]
    async fn duration_defaults_ending_at_now() {
        let (client, bus) = client_with_data_pair();
        let contract = Contract::stock("AAPL").build();

        client
            .historical_data(&contract, BarSize::Hour)
            .duration(7.days())
            .fetch()
            .await
            .expect("fetch should succeed");

        assert_request(
            &bus,
            0,
            &historical_data_request()
                .request_id(TEST_REQ_ID_FIRST)
                .contract(&contract)
                .end_date(None)
                .duration(Duration::days(7))
                .bar_size(BarSize::Hour)
                .what_to_show(WhatToShow::Trades)
                .use_rth(true),
        );
    }

    #[tokio::test]
    async fn between_computes_duration_from_range() {
        let (client, bus) = client_with_data_pair();
        let contract = Contract::stock("AAPL").build();
        let start = datetime!(2026-04-08 0:00 UTC);
        let end = datetime!(2026-04-15 0:00 UTC);

        client
            .historical_data(&contract, BarSize::Hour)
            .between(start, end)
            .fetch()
            .await
            .expect("fetch should succeed");

        // Unit choice is covered by `covering_duration_tests`; this pins the wiring.
        assert_request(
            &bus,
            0,
            &historical_data_request()
                .request_id(TEST_REQ_ID_FIRST)
                .contract(&contract)
                .end_date(Some(end))
                .duration(Duration::days(8))
                .bar_size(BarSize::Hour)
                .what_to_show(WhatToShow::Trades)
                .use_rth(true),
        );
    }

    #[tokio::test]
    async fn between_on_continuous_future_sends_no_end_date() {
        let (client, bus) = client_with_data_pair();
        let contract = Contract::continuous_futures("ES").build();
        let now = time::OffsetDateTime::now_utc();
        // 10 days less an hour back: 10 whole days plus one session, whatever the exact time.
        let start = now - time::Duration::days(10) + time::Duration::hours(1);

        client
            .historical_data(&contract, BarSize::Hour)
            .between(start, start + time::Duration::days(2))
            .fetch()
            .await
            .expect("fetch should succeed");

        assert_request(
            &bus,
            0,
            &historical_data_request()
                .request_id(TEST_REQ_ID_FIRST)
                .contract(&contract)
                .end_date(None)
                .duration(Duration::days(11))
                .bar_size(BarSize::Hour)
                .what_to_show(WhatToShow::Trades)
                .use_rth(true),
        );
    }

    #[tokio::test]
    async fn ending_on_continuous_future_errors() {
        let (client, bus) = create_test_client_with_version(server_versions::SIZE_RULES);
        let contract = Contract::continuous_futures("ES").build();
        let ending = || {
            client
                .historical_data(&contract, BarSize::Hour)
                .duration(2.days())
                .ending(datetime!(2026-04-15 0:00 UTC))
        };

        let fetched = ending().fetch().await;
        assert!(
            matches!(fetched, Err(Error::InvalidArgument(_))),
            "expected InvalidArgument, got: {fetched:?}"
        );
        let Err(err) = ending().subscribe().await else {
            panic!("expected InvalidArgument")
        };
        assert!(matches!(err, Error::InvalidArgument(_)), "got: {err}");
        // Ending before duration reaches the same check.
        let reordered = client
            .historical_data(&contract, BarSize::Hour)
            .ending(datetime!(2026-04-15 0:00 UTC))
            .duration(2.days())
            .fetch()
            .await;
        assert!(matches!(reordered, Err(Error::InvalidArgument(_))), "got: {reordered:?}");
        assert_eq!(request_message_count(&bus), 0, "nothing sent");
    }

    #[tokio::test]
    async fn between_trims_bars_outside_range() {
        let bus = Arc::new(MessageBusStub::with_ordered_responses(super::overshooting_response_pair()));
        let client = Client::stubbed(bus, server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::stock("AAPL").build();
        let data = client
            .historical_data(&contract, BarSize::Hour)
            .between(super::TRIM_START, super::TRIM_END)
            .fetch()
            .await
            .expect("fetch should succeed");

        super::assert_trimmed(&data);
    }

    // ---- subscribe ----

    fn bars_only_client() -> (Client, Arc<MessageBusStub>) {
        let bus = Arc::new(MessageBusStub::with_ordered_responses(historical_data_response_pair()[..1].to_vec()));
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        (client, bus)
    }

    /// Let a drop's spawned cancel run.
    async fn settle() {
        tokio::time::sleep(StdDuration::from_millis(20)).await;
    }

    fn cancels(bus: &MessageBusStub) -> usize {
        count_proto_msgs(&bus.request_messages(), OutgoingMessages::CancelHistoricalData)
    }

    #[tokio::test(start_paused = true)]
    async fn between_splits_one_second_range_over_requests() {
        let bus = super::split_bus(super::split_replies());
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::stock("AAPL").build();

        let data = client
            .historical_data(&contract, BarSize::Sec)
            .between(super::SPLIT_START, super::SPLIT_END)
            .fetch()
            .await
            .expect("fetch should succeed");

        super::assert_split_requests(&bus, &contract, 3);
        super::assert_split_bars(&data, &super::SPLIT_BARS);
    }

    #[tokio::test(start_paused = true)]
    async fn between_max_requests_stops_the_split_and_reports_where_the_bars_begin() {
        let bus = super::split_bus(super::split_replies());
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::stock("AAPL").build();

        let data = client
            .historical_data(&contract, BarSize::Sec)
            .between(super::SPLIT_START, super::SPLIT_END)
            .max_requests(2)
            .fetch()
            .await
            .expect("fetch should return the bars of two requests");

        super::assert_split_requests(&bus, &contract, 2);
        assert_eq!((data.start, data.end), (super::SPLIT_REQUESTS[2].0, super::SPLIT_END));
        let dates: Vec<_> = data.bars.iter().map(|bar| bar.date).collect();
        assert_eq!(dates, super::SPLIT_BARS[2..].iter().copied().map(Into::into).collect::<Vec<_>>());
    }

    #[tokio::test(start_paused = true)]
    async fn between_max_requests_at_or_over_the_split_fetches_the_range() {
        let bus = super::split_bus(super::split_replies());
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::stock("AAPL").build();

        let data = client
            .historical_data(&contract, BarSize::Sec)
            .between(super::SPLIT_START, super::SPLIT_END)
            .max_requests(3)
            .fetch()
            .await
            .expect("fetch should succeed");

        super::assert_split_requests(&bus, &contract, 3);
        super::assert_split_bars(&data, &super::SPLIT_BARS);
    }

    #[tokio::test(start_paused = true)]
    async fn between_max_requests_rejects_zero_and_subscribe() {
        let bus = super::split_bus(super::split_replies());
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::stock("AAPL").build();

        let zero = client
            .historical_data(&contract, BarSize::Sec)
            .between(super::SPLIT_START, super::SPLIT_END)
            .max_requests(0)
            .fetch()
            .await;
        assert!(
            matches!(&zero, Err(Error::InvalidArgument(message)) if message.contains("max_requests(): must be at least 1")),
            "fetch: {zero:?}"
        );

        // `Subscription` has no `Debug`, so this message can't print the result.
        let subscribed = client
            .historical_data(&contract, BarSize::Sec)
            .between(super::SPLIT_REQUESTS[1].0, super::SPLIT_END)
            .max_requests(1)
            .subscribe()
            .await;
        assert!(
            matches!(&subscribed, Err(Error::InvalidArgument(message)) if message.contains("max_requests applies to .fetch() only")),
            "subscribe"
        );

        assert_eq!(request_message_count(&bus), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn between_split_no_data_page_preserves_populated_pages() {
        let mut replies = super::split_replies();
        replies[1] = super::no_data_reply(1);
        let bus = super::split_bus(replies);
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::stock("AAPL").build();

        let data = client
            .historical_data(&contract, BarSize::Sec)
            .between(super::SPLIT_START, super::SPLIT_END)
            .fetch()
            .await
            .expect("fetch should skip the no-data page");

        super::assert_split_requests(&bus, &contract, 3);
        let bars = super::SPLIT_BARS;
        super::assert_split_bars(&data, &[bars[0], bars[1], bars[4], bars[5]]);
    }

    #[tokio::test(start_paused = true)]
    async fn between_split_no_data_on_every_page_returns_the_first_notice() {
        let bus = super::split_bus((0..3).map(super::no_data_reply).collect());
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::stock("AAPL").build();

        let error = client
            .historical_data(&contract, BarSize::Sec)
            .between(super::SPLIT_START, super::SPLIT_END)
            .fetch()
            .await
            .expect_err("fetch should return the no-data notice, as one request would");

        super::assert_split_requests(&bus, &contract, 3);
        super::assert_notice_error(error, TEST_REQ_ID_FIRST, 162, super::NO_DATA_MESSAGE);
    }

    #[tokio::test(start_paused = true)]
    async fn between_split_pacing_error_after_empty_first_page_reports_progress() {
        let bus = super::split_bus(vec![
            super::no_data_reply(0),
            vec![proto_error_response(TEST_REQ_ID_FIRST + 1, 162, super::PACING_MESSAGE)],
        ]);
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::stock("AAPL").build();

        let result = client
            .historical_data(&contract, BarSize::Sec)
            .between(super::SPLIT_START, super::SPLIT_END)
            .fetch()
            .await;

        super::assert_pacing_split_failure(result);
        super::assert_split_requests(&bus, &contract, 2);
    }

    #[tokio::test(start_paused = true)]
    async fn between_split_propagates_other_errors_with_partial_bars() {
        let contract = Contract::stock("AAPL").build();
        for (code, message) in super::OTHER_SPLIT_ERRORS {
            let replies = vec![
                super::split_replies().remove(0),
                vec![proto_error_response(TEST_REQ_ID_FIRST + 1, code, message)],
            ];
            let bus = super::split_bus(replies);
            let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);

            let result = client
                .historical_data(&contract, BarSize::Sec)
                .between(super::SPLIT_START, super::SPLIT_END)
                .fetch()
                .await;

            super::assert_split_failure(result, code, message, &super::SPLIT_BARS[4..]);
            super::assert_split_requests(&bus, &contract, 2);
        }
    }

    #[tokio::test]
    async fn between_single_request_propagates_no_data_error() {
        let bus = super::split_bus(vec![super::no_data_reply(0)]);
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::stock("AAPL").build();

        let error = client
            .historical_data(&contract, BarSize::Sec)
            .between(super::SPLIT_REQUESTS[1].0, super::SPLIT_END)
            .fetch()
            .await
            .expect_err("fetch should return the original notice");

        super::assert_notice_error(error, TEST_REQ_ID_FIRST, 162, super::NO_DATA_MESSAGE);
        super::assert_split_requests(&bus, &contract, 1);
    }

    #[tokio::test]
    async fn between_within_one_second_bar_limit_sends_one_request() {
        let (client, bus) = client_with_data_pair();
        let contract = Contract::stock("AAPL").build();
        let end = datetime!(2026-11-23 16:30 UTC);

        client
            .historical_data(&contract, BarSize::Sec)
            .between(end - time::Duration::seconds(2000), end)
            .fetch()
            .await
            .expect("fetch should succeed");

        assert_eq!(request_message_count(&bus), 1);
        assert_request(
            &bus,
            0,
            &historical_data_request()
                .request_id(TEST_REQ_ID_FIRST)
                .contract(&contract)
                .end_date(Some(end))
                .duration(Duration::seconds(2000))
                .bar_size(BarSize::Sec)
                .what_to_show(WhatToShow::Trades)
                .use_rth(true),
        );
    }

    #[tokio::test]
    async fn between_max_requests_leaves_a_single_request_range_as_it_is() {
        let (client, bus) = client_with_data_pair();
        let contract = Contract::stock("AAPL").build();
        let end = datetime!(2026-11-23 16:30 UTC);
        let start = end - time::Duration::seconds(2000);

        let data = client
            .historical_data(&contract, BarSize::Sec)
            .between(start, end)
            .max_requests(1)
            .fetch()
            .await
            .expect("fetch should succeed");

        assert_eq!(request_message_count(&bus), 1);
        assert_eq!((data.start, data.end), (start, end));
    }

    #[tokio::test]
    async fn between_one_request_cannot_serve_errors_up_front() {
        let (client, bus) = create_test_client_with_version(server_versions::SIZE_RULES);
        let stock = Contract::stock("AAPL").build();
        let future = Contract::continuous_futures("ES").build();
        let now = time::OffsetDateTime::now_utc();
        let (start, end) = (now - time::Duration::seconds(3000), now - time::Duration::seconds(2500));

        let Err(subscribed) = client
            .historical_data(&stock, BarSize::Sec)
            .between(super::SPLIT_START, super::SPLIT_END)
            .subscribe()
            .await
        else {
            panic!("expected InvalidRange")
        };
        let fetched = client.historical_data(&future, BarSize::Sec).between(start, end).fetch().await;
        let Err(future_subscribed) = client.historical_data(&future, BarSize::Sec).between(start, end).subscribe().await else {
            panic!("expected InvalidRange")
        };

        assert!(
            matches!(&subscribed, Error::Validation(ValidationError::InvalidRange { start, end, .. }) if *start == super::SPLIT_START && *end == super::SPLIT_END),
            "got: {subscribed}"
        );
        assert!(
            matches!(&fetched, Err(Error::Validation(ValidationError::InvalidRange { start: s, end: e, .. })) if *s == start && *e == end),
            "got: {fetched:?}"
        );
        assert!(
            matches!(&future_subscribed, Error::Validation(ValidationError::InvalidRange { start: s, end: e, .. }) if *s == start && *e == end),
            "got: {future_subscribed}"
        );
        assert_eq!(request_message_count(&bus), 0, "nothing sent");
    }

    /// Three split requests start at least 0.5 s apart (paused clock).
    #[tokio::test(start_paused = true)]
    async fn between_split_requests_are_spaced() {
        let bus = super::split_bus(super::split_replies());
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::stock("AAPL").build();
        let started = tokio::time::Instant::now();

        client
            .historical_data(&contract, BarSize::Sec)
            .between(super::SPLIT_START, super::SPLIT_END)
            .fetch()
            .await
            .expect("split fetch");

        assert!(started.elapsed() >= std::time::Duration::from_secs(1), "took {:?}", started.elapsed());
    }

    #[tokio::test]
    async fn subscribe_sends_once_under_request_id() {
        let (client, bus) = client_with_data_pair();
        let contract = Contract::stock("AAPL").build();
        let (start, end) = (datetime!(2026-04-08 0:00 UTC), datetime!(2026-04-15 0:00 UTC));

        let request = client.historical_data(&contract, BarSize::Hour).between(start, end).buffer_limit(8);
        let request_id = request.request_id();
        assert_eq!(request_message_count(&bus), 0, "building the request sends nothing");

        let _subscription = request.subscribe().await.expect("subscribe failed");
        assert_eq!(request_message_count(&bus), 1);
        assert_request(
            &bus,
            0,
            &historical_data_request()
                .request_id(request_id)
                .contract(&contract)
                .end_date(Some(end))
                .duration(Duration::days(8))
                .bar_size(BarSize::Hour)
                .what_to_show(WhatToShow::Trades)
                .use_rth(true)
                .keep_up_to_date(false),
        );
        assert_eq!(*bus.buffer_limits.read().unwrap(), vec![8]);
    }

    #[tokio::test]
    async fn subscribe_yields_bars_then_end_without_cancel() {
        let (client, bus) = client_with_data_pair();
        let contract = Contract::stock("AAPL").build();

        let mut subscription = client
            .historical_data(&contract, BarSize::Hour)
            .duration(1.days())
            .subscribe()
            .await
            .unwrap();

        let Some(Ok(SubscriptionItem::Data(HistoricalDataFrame::Bars(bars)))) = subscription.next().await else {
            panic!("expected bars first");
        };
        assert_eq!(bars.len(), 1);
        assert!(matches!(
            subscription.next().await,
            Some(Ok(SubscriptionItem::Data(HistoricalDataFrame::End { start, end }))) if end > start
        ));
        assert!(subscription.next().await.is_none(), "nothing follows End");

        drop(subscription);
        settle().await;
        assert_eq!(cancels(&bus), 0, "no cancel after End");
    }

    /// `End` carries the served window `trim_to` needs, so collecting keeps it (#1329).
    #[tokio::test]
    async fn subscribe_collect_to_end_within_keeps_end() {
        let (client, _bus) = client_with_data_pair();
        let contract = Contract::stock("AAPL").build();

        let mut subscription = client
            .historical_data(&contract, BarSize::Hour)
            .duration(1.days())
            .subscribe()
            .await
            .unwrap();
        let frames = subscription.collect_to_end_within(StdDuration::from_secs(2)).await.unwrap();

        assert!(
            matches!(frames.as_slice(), [HistoricalDataFrame::Bars(bars), HistoricalDataFrame::End { start, end }] if bars.len() == 1 && end > start),
            "got {frames:?}"
        );
    }

    #[tokio::test]
    async fn subscribe_dropped_before_end_cancels() {
        let (client, bus) = bars_only_client();
        let contract = Contract::stock("AAPL").build();

        let mut subscription = client
            .historical_data(&contract, BarSize::Hour)
            .duration(1.days())
            .subscribe()
            .await
            .unwrap();
        assert!(matches!(
            subscription.next().await,
            Some(Ok(SubscriptionItem::Data(HistoricalDataFrame::Bars(_))))
        ));
        drop(subscription);
        settle().await;

        assert_eq!(cancels(&bus), 1);
    }

    #[tokio::test]
    async fn subscribe_rejection_read_then_drained_writes_no_cancel() {
        let bus = Arc::new(MessageBusStub::with_ordered_responses(vec![proto_error_response(
            TEST_REQ_ID_FIRST,
            162,
            "Historical Market Data Service error message:HMDS query returned no data",
        )]));
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::stock("AAPL").build();

        let mut subscription = client
            .historical_data(&contract, BarSize::Hour)
            .duration(1.days())
            .subscribe()
            .await
            .unwrap();
        assert!(matches!(subscription.next().await, Some(Err(Error::Notice(notice))) if notice.code == 162));
        let outcome = subscription.cancel_and_drain(StdDuration::from_secs(2)).await.unwrap();

        assert!(matches!(outcome, Drained::Rejected(notice) if notice.code == 162));
        settle().await;
        assert_eq!(cancels(&bus), 0, "the rejection ended the request at TWS");
    }

    /// With updates, `End` is mid-stream: drop after it must still cancel, or
    /// the request keeps streaming at TWS.
    #[tokio::test]
    async fn subscribe_with_updates_dropped_after_end_cancels() {
        let (client, bus) = client_with_data_pair();
        let contract = Contract::stock("AAPL").build();

        let mut subscription = client
            .historical_data(&contract, BarSize::Hour)
            .duration(1.days())
            .subscribe_with_updates()
            .await
            .unwrap();
        assert!(matches!(
            subscription.next().await,
            Some(Ok(SubscriptionItem::Data(HistoricalDataFrame::Bars(_))))
        ));
        assert!(matches!(
            subscription.next().await,
            Some(Ok(SubscriptionItem::Data(HistoricalDataFrame::End { .. })))
        ));
        drop(subscription);
        settle().await;

        assert_eq!(cancels(&bus), 1, "End does not end a keep-up-to-date request");
    }

    /// With updates, only 200 is verified to end the request; 162 keeps the cancel.
    #[tokio::test]
    async fn subscribe_with_updates_rejection_162_still_cancels() {
        let bus = Arc::new(MessageBusStub::with_ordered_responses(vec![proto_error_response(
            TEST_REQ_ID_FIRST,
            162,
            "Historical Market Data Service error message:HMDS query returned no data",
        )]));
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::stock("AAPL").build();

        let mut subscription = client
            .historical_data(&contract, BarSize::Hour)
            .duration(1.days())
            .subscribe_with_updates()
            .await
            .unwrap();
        assert!(matches!(subscription.next().await, Some(Err(Error::Notice(notice))) if notice.code == 162));
        drop(subscription);
        settle().await;

        assert_eq!(cancels(&bus), 1);
    }

    #[tokio::test]
    async fn subscribe_rejects_invalid_arguments_unsent() {
        let (client, bus) = client_with_data_pair();
        let contract = Contract::stock("AAPL").build();

        let adjusted_with_end = client
            .historical_data(&contract, BarSize::Hour)
            .what_to_show(WhatToShow::AdjustedLast)
            .duration(1.days())
            .ending(datetime!(2026-04-15 0:00 UTC))
            .subscribe()
            .await;
        let zero_limit = client
            .historical_data(&contract, BarSize::Hour)
            .duration(1.days())
            .buffer_limit(0)
            .subscribe()
            .await;

        for result in [adjusted_with_end, zero_limit] {
            let Err(err) = result else { panic!("expected InvalidArgument") };
            assert!(matches!(err, Error::InvalidArgument(_)), "got: {err}");
        }
        assert_eq!(request_message_count(&bus), 0, "nothing sent");
    }

    #[tokio::test]
    async fn subscribe_with_updates_rejects_agg_trades_unsent() {
        let (client, bus) = client_with_data_pair();
        // TWS answers 321 on crypto and stocks alike.
        for contract in [Contract::crypto("BTC").build(), Contract::stock("AAPL").build()] {
            let result = client
                .historical_data(&contract, BarSize::Hour)
                .what_to_show(WhatToShow::AggTrades)
                .duration(1.days())
                .subscribe_with_updates()
                .await;
            let Err(err) = result else { panic!("expected InvalidArgument") };
            assert!(matches!(err, Error::InvalidArgument(_)), "got: {err}");
        }
        assert_eq!(request_message_count(&bus), 0, "nothing sent");
    }

    #[tokio::test]
    async fn subscribe_connection_reset_is_not_resent() {
        let bus = Arc::new(MessageBusStub::with_ordered_responses(historical_data_response_pair()).with_connection_resets(1));
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::stock("AAPL").build();

        let mut subscription = client
            .historical_data(&contract, BarSize::Hour)
            .duration(1.days())
            .subscribe()
            .await
            .unwrap();

        assert!(matches!(subscription.next().await, Some(Err(Error::ConnectionReset))));
        assert!(subscription.next().await.is_none());
        assert_eq!(request_message_count(&bus), 1, "subscribe never resends");
    }

    #[tokio::test]
    async fn subscribe_yields_10299_as_a_notice_then_the_bars() {
        let bus = Arc::new(MessageBusStub::with_ordered_responses(super::substituted_response_pair()));
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::crypto("BTC").build();

        let mut subscription = client
            .historical_data(&contract, BarSize::Hour)
            .duration(1.days())
            .subscribe()
            .await
            .unwrap();
        let notice = subscription.next().await;
        let bars = subscription.next().await;
        let end = subscription.next().await;
        let after = subscription.next().await;
        drop(subscription);

        assert!(
            matches!(&notice, Some(Ok(SubscriptionItem::Notice(n))) if n.code == 10299),
            "got {notice:?}"
        );
        assert!(
            matches!(&bars, Some(Ok(SubscriptionItem::Data(HistoricalDataFrame::Bars(b)))) if b.len() == 1),
            "got {bars:?}"
        );
        assert!(
            matches!(&end, Some(Ok(SubscriptionItem::Data(HistoricalDataFrame::End { .. })))),
            "got {end:?}"
        );
        assert!(after.is_none());
        assert_eq!(cancels(&bus), 0, "no cancel after End");
    }

    #[tokio::test]
    async fn fetch_returns_the_bars_after_10299() {
        let bus = Arc::new(MessageBusStub::with_ordered_responses(super::substituted_response_pair()));
        let client = Client::stubbed(bus, server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::crypto("BTC").build();

        let data = client
            .historical_data(&contract, BarSize::Hour)
            .duration(1.days())
            .fetch()
            .await
            .expect("10299 must not fail the fetch");

        assert_eq!(data.bars.len(), 1);
        assert_eq!(data.bars[0].close, 185.75);
    }

    #[tokio::test]
    async fn stream_yields_10299_as_a_notice_then_bars_and_updates() {
        let bus = Arc::new(MessageBusStub::with_ordered_responses(super::substituted_stream_responses()));
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::crypto("BTC").build();

        let mut subscription = client
            .historical_data(&contract, BarSize::Min)
            .duration(1.days())
            .subscribe_with_updates()
            .await
            .unwrap();
        let mut items = Vec::new();
        for _ in 0..4 {
            items.push(subscription.next().await);
        }

        assert!(
            matches!(&items[0], Some(Ok(SubscriptionItem::Notice(n))) if n.code == 10299),
            "got {:?}",
            items[0]
        );
        assert!(
            matches!(&items[1], Some(Ok(SubscriptionItem::Data(HistoricalDataFrame::Bars(b)))) if b.len() == 1),
            "got {:?}",
            items[1]
        );
        assert!(
            matches!(&items[2], Some(Ok(SubscriptionItem::Data(HistoricalDataFrame::End { .. })))),
            "got {:?}",
            items[2]
        );
        assert!(
            matches!(&items[3], Some(Ok(SubscriptionItem::Data(HistoricalDataFrame::Update(b)))) if b.close == 186.25),
            "got {:?}",
            items[3]
        );

        subscription.cancel().await;
        assert_eq!(cancels(&bus), 1, "10299 is not a rejection; cancel still writes one");
    }

    #[tokio::test(start_paused = true)]
    async fn request_timeout_keeps_the_bars_before_an_unanswered_request() {
        let bus = super::first_request_answered_bus();
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA).without_one_shot_timeout();
        let contract = Contract::stock("AAPL").build();

        let request = client
            .historical_data(&contract, BarSize::Sec)
            .between(super::SPLIT_START, super::SPLIT_END)
            .request_timeout(StdDuration::from_millis(800))
            .fetch();
        let result = tokio::time::timeout(StdDuration::from_secs(5), request)
            .await
            .expect("the budget should end the fetch before the guard");
        // Drop spawns the cancel; give it the chance to run.
        tokio::task::yield_now().await;

        super::assert_timed_out_after_first_request(result);
        // The timed-out second request is cancelled at TWS
        let messages = bus.request_messages();
        assert_eq!(count_proto_msgs(&messages, OutgoingMessages::RequestHistoricalData), 2);
        assert_eq!(count_proto_msgs(&messages, OutgoingMessages::CancelHistoricalData), 1);
    }

    // The 0.5 s between split requests counts against the budget
    #[tokio::test(start_paused = true)]
    async fn request_timeout_does_not_space_requests_past_it() {
        let bus = super::split_bus(super::split_replies());
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::stock("AAPL").build();

        let result = client
            .historical_data(&contract, BarSize::Sec)
            .between(super::SPLIT_START, super::SPLIT_END)
            .request_timeout(StdDuration::from_millis(450))
            .fetch()
            .await;

        super::assert_timed_out_after_first_request(result);
        super::assert_split_requests(&bus, &contract, 1);
    }

    #[tokio::test(start_paused = true)]
    async fn request_timeout_keeps_the_shorter_one_shot_bound() {
        let bus = super::first_request_answered_bus();
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA).with_one_shot_timeout(StdDuration::from_secs(2));
        let contract = Contract::stock("AAPL").build();

        let request = client
            .historical_data(&contract, BarSize::Sec)
            .between(super::SPLIT_START, super::SPLIT_END)
            .request_timeout(StdDuration::from_secs(30))
            .fetch();
        let result = tokio::time::timeout(StdDuration::from_secs(5), request)
            .await
            .expect("the one-shot bound should end the request before the guard");

        super::assert_timed_out_after_first_request(result);
    }

    #[tokio::test]
    async fn request_timeout_at_zero_sends_nothing() {
        let bus = super::split_bus(super::split_replies());
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::stock("AAPL").build();

        let result = client
            .historical_data(&contract, BarSize::Sec)
            .between(super::SPLIT_START, super::SPLIT_END)
            .request_timeout(StdDuration::ZERO)
            .fetch()
            .await;

        assert!(matches!(result, Err(Error::Timeout)), "{result:?}");
        assert_eq!(request_message_count(&bus), 0);
    }

    #[tokio::test]
    async fn request_timeout_does_not_wait_for_a_pacer_slot_past_it() {
        let pacer = HistoricalPacer::new(1, StdDuration::from_secs(600));
        pacer.reserve(std::time::Instant::now(), 1);
        let bus = super::split_bus(super::split_replies());
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA).with_historical_pacer(pacer.clone());
        let contract = Contract::stock("AAPL").build();

        let request = client
            .historical_data(&contract, BarSize::Sec)
            .between(super::SPLIT_START, super::SPLIT_END)
            .request_timeout(StdDuration::from_secs(5))
            .fetch();
        let result = tokio::time::timeout(StdDuration::from_secs(5), request)
            .await
            .expect("the fetch should not wait for the pacer");

        assert!(matches!(result, Err(Error::Timeout)), "{result:?}");
        assert_eq!(request_message_count(&bus), 0);
        assert_eq!(pacer.reserved(std::time::Instant::now()), 1, "the refused request took no slot");
    }

    #[tokio::test]
    async fn request_timeout_at_zero_takes_no_pacer_slot() {
        let pacer = HistoricalPacer::new(1, StdDuration::from_secs(600));
        let (client, bus) = client_with_data_pair();
        let client = client.with_historical_pacer(pacer.clone());
        let contract = Contract::stock("AAPL").build();

        let result = client
            .historical_data(&contract, BarSize::Sec)
            .between(super::SPLIT_START, super::SPLIT_START + time::Duration::minutes(30))
            .request_timeout(StdDuration::ZERO)
            .fetch()
            .await;

        assert!(matches!(result, Err(Error::Timeout)), "{result:?}");
        assert_eq!(request_message_count(&bus), 0);
        assert_eq!(pacer.reserved(std::time::Instant::now()), 0);
    }

    #[tokio::test]
    async fn request_timeout_waits_for_a_pacer_slot_within_it() {
        let window = StdDuration::from_millis(200);
        let pacer = HistoricalPacer::new(1, window);
        pacer.reserve(std::time::Instant::now(), 1);
        let (client, bus) = client_with_data_pair();
        let client = client.with_historical_pacer(pacer);
        let contract = Contract::stock("AAPL").build();
        let started = std::time::Instant::now();

        client
            .historical_data(&contract, BarSize::Sec)
            .between(super::SPLIT_START, super::SPLIT_START + time::Duration::minutes(30))
            .request_timeout(StdDuration::from_secs(5))
            .fetch()
            .await
            .expect("the slot comes within the budget");

        assert!(started.elapsed() >= window - StdDuration::from_millis(20), "took {:?}", started.elapsed());
        assert_eq!(request_message_count(&bus), 1);
    }

    #[tokio::test]
    async fn request_timeout_is_rejected_by_subscribe() {
        let (client, bus) = client_with_data_pair();
        let contract = Contract::stock("AAPL").build();

        let result = client
            .historical_data(&contract, BarSize::Hour)
            .between(datetime!(2026-04-08 0:00 UTC), datetime!(2026-04-15 0:00 UTC))
            .request_timeout(StdDuration::from_secs(5))
            .subscribe()
            .await;

        assert!(matches!(result, Err(Error::InvalidArgument(_))), "subscribe has no budget");
        assert_eq!(request_message_count(&bus), 0);
    }

    #[tokio::test]
    async fn historical_pacer_counts_bar_requests_of_30_seconds_or_less() {
        for (name, bar_size, what_to_show, send, slots) in super::PACED_SENDS {
            let pacer = HistoricalPacer::default();
            let (client, _bus) = client_with_data_pair();
            let client = client.with_historical_pacer(pacer.clone());
            let contract = Contract::stock("AAPL").build();
            let request = client
                .historical_data(&contract, bar_size)
                .what_to_show(what_to_show)
                .duration(1800.seconds());

            match send {
                super::PacedSend::Fetch => drop(request.fetch().await.expect(name)),
                super::PacedSend::Subscribe => drop(request.subscribe().await.expect(name)),
                super::PacedSend::SubscribeWithUpdates => drop(request.subscribe_with_updates().await.expect(name)),
            }

            assert_eq!(pacer.reserved(std::time::Instant::now()), slots, "{name}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn on_sent_fetch_waits_for_pacing_before_the_deadline_and_write() {
        let window = StdDuration::from_secs(600);
        let pacer = HistoricalPacer::new(1, window);
        pacer.reserve(std::time::Instant::now(), 1);
        let (client, bus) = client_with_data_pair();
        let client = client.with_historical_pacer(pacer).with_one_shot_timeout(StdDuration::from_secs(30));
        let contract = Contract::stock("AAPL").build();
        let sent = std::sync::Mutex::new(Vec::new());

        let mut fetch = std::pin::pin!(client
            .historical_data(&contract, BarSize::Sec)
            .duration(1800.seconds())
            .on_sent(|id| sent.lock().unwrap().push((id, request_message_count(&bus))))
            .fetch());
        assert!(futures::poll!(&mut fetch).is_pending());
        tokio::time::advance(StdDuration::from_secs(31)).await;

        assert!(futures::poll!(&mut fetch).is_pending());
        assert_eq!(request_message_count(&bus), 0);
        assert_eq!(*sent.lock().unwrap(), []);

        let data = fetch.await.expect("fetch should succeed despite pacing longer than the one-shot timeout");
        assert_eq!(*sent.lock().unwrap(), [(TEST_REQ_ID_FIRST, 1)]);
        assert_eq!(data.bars.len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn dropping_fetch_during_pacing_leaves_its_reservation_without_reporting_a_write() {
        let pacer = HistoricalPacer::new(1, StdDuration::from_secs(600));
        pacer.reserve(std::time::Instant::now(), 1);
        let (client, bus) = client_with_data_pair();
        let client = client.with_historical_pacer(pacer.clone());
        let contract = Contract::stock("AAPL").build();

        {
            let mut fetch = std::pin::pin!(client
                .historical_data(&contract, BarSize::Sec5)
                .duration(1800.seconds())
                .on_sent(|id| panic!("unexpected write {id}"))
                .fetch());
            assert!(futures::poll!(&mut fetch).is_pending());
        }

        assert_eq!(request_message_count(&bus), 0);
        assert_eq!(pacer.reserved(std::time::Instant::now()), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn on_sent_reports_each_split_request() {
        let pacer = HistoricalPacer::default();
        let bus = super::split_bus(super::split_replies());
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA).with_historical_pacer(pacer.clone());
        let contract = Contract::stock("AAPL").build();
        let sent = std::sync::Mutex::new(Vec::new());

        let data = client
            .historical_data(&contract, BarSize::Sec)
            .between(super::SPLIT_START, super::SPLIT_END)
            .on_sent(|id| sent.lock().unwrap().push((id, request_message_count(&bus))))
            .fetch()
            .await
            .expect("fetch should succeed");

        assert_eq!(
            sent.into_inner().unwrap(),
            [(TEST_REQ_ID_FIRST, 1), (TEST_REQ_ID_FIRST + 1, 2), (TEST_REQ_ID_FIRST + 2, 3)]
        );
        assert_eq!(pacer.reserved(std::time::Instant::now()), 3);
        super::assert_split_requests(&bus, &contract, 3);
        super::assert_split_bars(&data, &super::SPLIT_BARS);
    }

    #[tokio::test(start_paused = true)]
    async fn resubscribing_computes_a_new_duration_after_pacing_on_each_open() {
        use futures::StreamExt;
        use std::cell::{Cell, RefCell};

        let pacer = HistoricalPacer::new(1, StdDuration::from_secs(600));
        pacer.reserve(std::time::Instant::now(), 1);
        let bus = Arc::new(MessageBusStub::with_ordered_responses(historical_data_response_pair()).with_connection_resets(1));
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA).with_historical_pacer(pacer.clone());
        let contract = Contract::stock("AAPL").build();
        let seconds = Cell::new(600);
        let requests = RefCell::new(Vec::new());

        let mut stream = std::pin::pin!(client.resubscribing(|| {
            client
                .historical_data(&contract, BarSize::Sec5)
                .duration_at_send(|| {
                    let duration = seconds.replace(seconds.get() + 600).seconds();
                    requests.borrow_mut().push((request_message_count(&bus), duration));
                    duration
                })
                .subscribe_with_updates()
        }));
        assert!(futures::poll!(stream.next()).is_pending());
        assert!(requests.borrow().is_empty());
        assert_eq!(request_message_count(&bus), 0);
        seconds.set(1200);

        assert!(matches!(
            stream.next().await,
            Some(Ok(SubscriptionItem::Gap(crate::subscriptions::Gap::Reconnected)))
        ));
        assert!(matches!(
            stream.next().await,
            Some(Ok(SubscriptionItem::Data(HistoricalDataFrame::Bars(_))))
        ));
        assert_eq!(pacer.reserved(std::time::Instant::now()), 3);
        assert_eq!(count_proto_msgs(&bus.request_messages(), OutgoingMessages::RequestHistoricalData), 2);

        let requests = requests.borrow();
        assert_eq!(
            requests.iter().map(|&(_, duration)| duration).collect::<Vec<_>>(),
            [1200.seconds(), 1800.seconds()]
        );
        for (ordinal, &(index, duration)) in requests.iter().enumerate() {
            assert_request(
                &bus,
                index,
                &historical_data_request()
                    .request_id(TEST_REQ_ID_FIRST + ordinal as i32)
                    .contract(&contract)
                    .duration(duration)
                    .bar_size(BarSize::Sec5)
                    .what_to_show(WhatToShow::Trades)
                    .use_rth(true)
                    .keep_up_to_date(true),
            );
        }
    }

    /// `subscribe` and `subscribe_with_updates` report their one write, after it, and a request
    /// refused before it is written reports nothing.
    #[tokio::test]
    async fn on_sent_reports_a_subscription_write() {
        for (name, kind, writes) in [
            ("subscribe", 0, 1),
            ("subscribe_with_updates", 1, 1),
            ("subscribe refused before writing", 2, 0),
        ] {
            let (client, bus) = client_with_data_pair();
            let contract = Contract::stock("AAPL").build();
            let sent = std::sync::Mutex::new(Vec::new());

            let builder = client
                .historical_data(&contract, BarSize::Min15)
                .duration(1.days())
                .on_sent(|id| sent.lock().unwrap().push((id, request_message_count(&bus))));
            let result = match kind {
                0 => builder.subscribe().await.map(drop),
                1 => builder.subscribe_with_updates().await.map(drop),
                _ => builder.what_to_show(WhatToShow::Schedule).subscribe().await.map(drop),
            };

            assert_eq!(result.is_ok(), writes == 1, "{name}: {result:?}");
            let expected: Vec<_> = (0..writes).map(|_| (TEST_REQ_ID_FIRST, 1)).collect();
            assert_eq!(sent.into_inner().unwrap(), expected, "{name}");
        }
    }
}

/// The builder is `Send + Sync` in every date-spec state, whatever `on_sent` captures.
#[test]
fn builder_is_send_and_sync() {
    use crate::market_data::historical::date_spec::{Between, DurationAtSend, DurationOnly};
    use crate::market_data::historical::HistoricalDataBuilder;
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<HistoricalDataBuilder<'static, ()>>();
    assert_send_sync::<HistoricalDataBuilder<'static, (), DurationOnly>>();
    assert_send_sync::<HistoricalDataBuilder<'static, (), Between>>();
    assert_send_sync::<HistoricalDataBuilder<'static, (), DurationAtSend<fn() -> Duration>>>();
}
