// The decoder is not exercised; each test asserts that the right wire request
// is sent. The stub sends no reply, so the terminal ends with
// `UnexpectedEndOfStream`.
#[cfg(feature = "sync")]
mod sync_tests {
    use time::macros::datetime;

    use crate::builder::ValidationError;
    use crate::common::test_utils::helpers::{assert_request, create_blocking_test_client_with_version, request_message_count, TEST_REQ_ID_FIRST};
    use crate::contracts::Contract;
    use crate::market_data::historical::WhatToShow;
    use crate::market_data::{IgnoreSize, TradingHours};
    use crate::server_versions;
    use crate::testdata::builders::market_data::historical_ticks_request;

    #[test]
    fn last_terminal_round_trip() {
        let (client, bus) = create_blocking_test_client_with_version(server_versions::HISTORICAL_TICKS);
        let contract = Contract::stock("AAPL").build();
        let start = datetime!(2026-04-15 9:30:00 UTC);

        let result = client.historical_ticks(&contract).starting(start).count(100).last();
        assert!(matches!(result, Err(crate::Error::UnexpectedEndOfStream)), "{result:?}");

        assert_request(
            &bus,
            0,
            &historical_ticks_request()
                .request_id(TEST_REQ_ID_FIRST)
                .contract(&contract)
                .start(Some(start))
                .number_of_ticks(100)
                .what_to_show(WhatToShow::Trades)
                .use_rth(true),
        );
    }

    #[test]
    fn mid_point_terminal_round_trip() {
        let (client, bus) = create_blocking_test_client_with_version(server_versions::HISTORICAL_TICKS);
        let contract = Contract::stock("AAPL").build();
        let end = datetime!(2026-04-15 16:00:00 UTC);

        let result = client
            .historical_ticks(&contract)
            .ending(end)
            .trading_hours(TradingHours::Extended)
            .count(50)
            .mid_point();
        assert!(matches!(result, Err(crate::Error::UnexpectedEndOfStream)), "{result:?}");

        assert_request(
            &bus,
            0,
            &historical_ticks_request()
                .request_id(TEST_REQ_ID_FIRST)
                .contract(&contract)
                .end(Some(end))
                .number_of_ticks(50)
                .what_to_show(WhatToShow::MidPoint)
                .use_rth(false),
        );
    }

    #[test]
    fn bid_ask_terminal_passes_ignore_size_yes() {
        let (client, bus) = create_blocking_test_client_with_version(server_versions::HISTORICAL_TICKS);
        let contract = Contract::stock("AAPL").build();
        let start = datetime!(2026-04-15 9:30:00 UTC);

        let result = client.historical_ticks(&contract).starting(start).count(25).bid_ask(IgnoreSize::Yes);
        assert!(matches!(result, Err(crate::Error::UnexpectedEndOfStream)), "{result:?}");

        assert_request(
            &bus,
            0,
            &historical_ticks_request()
                .request_id(TEST_REQ_ID_FIRST)
                .contract(&contract)
                .start(Some(start))
                .number_of_ticks(25)
                .what_to_show(WhatToShow::BidAsk)
                .use_rth(true)
                .ignore_size(true),
        );
    }

    #[test]
    fn bid_ask_terminal_passes_ignore_size_no() {
        let (client, bus) = create_blocking_test_client_with_version(server_versions::HISTORICAL_TICKS);
        let contract = Contract::stock("AAPL").build();
        let end = datetime!(2026-04-15 16:00:00 UTC);

        let result = client.historical_ticks(&contract).ending(end).bid_ask(IgnoreSize::No);
        assert!(matches!(result, Err(crate::Error::UnexpectedEndOfStream)), "{result:?}");

        // No `count`: a single request asks for 1000 ticks
        assert_request(
            &bus,
            0,
            &historical_ticks_request()
                .request_id(TEST_REQ_ID_FIRST)
                .contract(&contract)
                .end(Some(end))
                .number_of_ticks(1000)
                .what_to_show(WhatToShow::BidAsk)
                .use_rth(true)
                .ignore_size(false),
        );
    }

    /// No `count`: a single request asks for 1000 ticks.
    #[test]
    fn default_count_is_a_thousand() {
        let (client, bus) = create_blocking_test_client_with_version(server_versions::HISTORICAL_TICKS);
        let contract = Contract::stock("AAPL").build();
        let end = datetime!(2026-04-15 16:00:00 UTC);

        let result = client.historical_ticks(&contract).ending(end).last();
        assert!(matches!(result, Err(crate::Error::UnexpectedEndOfStream)), "{result:?}");

        assert_request(
            &bus,
            0,
            &historical_ticks_request()
                .request_id(TEST_REQ_ID_FIRST)
                .contract(&contract)
                .end(Some(end))
                .number_of_ticks(1000)
                .what_to_show(WhatToShow::Trades)
                .use_rth(true),
        );
    }

    /// TWS rejects 0 ticks (321) and more than 1000 (10187), so the terminal fails first and
    /// sends nothing.
    #[test]
    fn count_outside_one_to_a_thousand_is_rejected_before_sending() {
        for count in [0, 1001, usize::MAX] {
            let (client, bus) = create_blocking_test_client_with_version(server_versions::HISTORICAL_TICKS);
            let contract = Contract::stock("AAPL").build();

            let result = client
                .historical_ticks(&contract)
                .ending(datetime!(2026-04-15 16:00:00 UTC))
                .count(count)
                .last();

            assert!(
                matches!(
                    result,
                    Err(crate::Error::Validation(ValidationError::InvalidField {
                        field: "HistoricalTicksBuilder::count",
                        ..
                    }))
                ),
                "count {count}: {result:?}"
            );
            assert_eq!(request_message_count(&bus), 0, "count {count}");
        }
    }
}

#[cfg(feature = "async")]
mod async_tests {
    use time::macros::datetime;

    use crate::builder::ValidationError;
    use crate::common::test_utils::helpers::{assert_request, create_test_client_with_version, request_message_count, TEST_REQ_ID_FIRST};
    use crate::contracts::Contract;
    use crate::market_data::historical::WhatToShow;
    use crate::market_data::{IgnoreSize, TradingHours};
    use crate::server_versions;
    use crate::testdata::builders::market_data::historical_ticks_request;

    #[tokio::test]
    async fn last_terminal_round_trip() {
        let (client, bus) = create_test_client_with_version(server_versions::HISTORICAL_TICKS);
        let contract = Contract::stock("AAPL").build();
        let start = datetime!(2026-04-15 9:30:00 UTC);

        let result = client.historical_ticks(&contract).starting(start).count(100).last().await;
        assert!(matches!(result, Err(crate::Error::UnexpectedEndOfStream)), "{result:?}");

        assert_request(
            &bus,
            0,
            &historical_ticks_request()
                .request_id(TEST_REQ_ID_FIRST)
                .contract(&contract)
                .start(Some(start))
                .number_of_ticks(100)
                .what_to_show(WhatToShow::Trades)
                .use_rth(true),
        );
    }

    #[tokio::test]
    async fn mid_point_terminal_round_trip() {
        let (client, bus) = create_test_client_with_version(server_versions::HISTORICAL_TICKS);
        let contract = Contract::stock("AAPL").build();
        let end = datetime!(2026-04-15 16:00:00 UTC);

        let result = client
            .historical_ticks(&contract)
            .ending(end)
            .trading_hours(TradingHours::Extended)
            .count(50)
            .mid_point()
            .await;
        assert!(matches!(result, Err(crate::Error::UnexpectedEndOfStream)), "{result:?}");

        assert_request(
            &bus,
            0,
            &historical_ticks_request()
                .request_id(TEST_REQ_ID_FIRST)
                .contract(&contract)
                .end(Some(end))
                .number_of_ticks(50)
                .what_to_show(WhatToShow::MidPoint)
                .use_rth(false),
        );
    }

    #[tokio::test]
    async fn bid_ask_terminal_passes_ignore_size_yes() {
        let (client, bus) = create_test_client_with_version(server_versions::HISTORICAL_TICKS);
        let contract = Contract::stock("AAPL").build();
        let start = datetime!(2026-04-15 9:30:00 UTC);

        let result = client
            .historical_ticks(&contract)
            .starting(start)
            .count(25)
            .bid_ask(IgnoreSize::Yes)
            .await;
        assert!(matches!(result, Err(crate::Error::UnexpectedEndOfStream)), "{result:?}");

        assert_request(
            &bus,
            0,
            &historical_ticks_request()
                .request_id(TEST_REQ_ID_FIRST)
                .contract(&contract)
                .start(Some(start))
                .number_of_ticks(25)
                .what_to_show(WhatToShow::BidAsk)
                .use_rth(true)
                .ignore_size(true),
        );
    }

    /// No `count`: a single request asks for 1000 ticks.
    #[tokio::test]
    async fn default_count_is_a_thousand() {
        let (client, bus) = create_test_client_with_version(server_versions::HISTORICAL_TICKS);
        let contract = Contract::stock("AAPL").build();
        let end = datetime!(2026-04-15 16:00:00 UTC);

        let result = client.historical_ticks(&contract).ending(end).last().await;
        assert!(matches!(result, Err(crate::Error::UnexpectedEndOfStream)), "{result:?}");

        assert_request(
            &bus,
            0,
            &historical_ticks_request()
                .request_id(TEST_REQ_ID_FIRST)
                .contract(&contract)
                .end(Some(end))
                .number_of_ticks(1000)
                .what_to_show(WhatToShow::Trades)
                .use_rth(true),
        );
    }

    /// TWS rejects 0 ticks (321) and more than 1000 (10187), so the terminal fails first and
    /// sends nothing.
    #[tokio::test]
    async fn count_outside_one_to_a_thousand_is_rejected_before_sending() {
        for count in [0, 1001, usize::MAX] {
            let (client, bus) = create_test_client_with_version(server_versions::HISTORICAL_TICKS);
            let contract = Contract::stock("AAPL").build();

            let result = client
                .historical_ticks(&contract)
                .starting(datetime!(2026-04-15 9:30:00 UTC))
                .count(count)
                .mid_point()
                .await;

            assert!(
                matches!(
                    result,
                    Err(crate::Error::Validation(ValidationError::InvalidField {
                        field: "HistoricalTicksBuilder::count",
                        ..
                    }))
                ),
                "count {count}: {result:?}"
            );
            assert_eq!(request_message_count(&bus), 0, "count {count}");
        }
    }
}

// A stub built with ordered responses serves the same page to every request. When the page's
// earliest tick is after `start`, paging asks for the ticks before it; the repeated page then holds
// nothing before that end, and paging stops as at an empty page.
#[cfg(feature = "sync")]
mod sync_between_tests {
    use time::macros::datetime;
    use time::OffsetDateTime;

    use crate::builder::ValidationError;
    use crate::common::test_utils::helpers::{
        assert_request, assert_tws_error_message, count_proto_msgs, create_blocking_test_client_with_ordered_proto_responses,
        create_blocking_test_client_with_responses_per_request, create_blocking_test_client_with_version, proto_error_response, proto_response,
        request_message_count, TEST_REQ_ID_FIRST,
    };
    use crate::contracts::Contract;
    use crate::market_data::historical::{HistoricalTickRows, PagingStop, TickLast, WhatToShow};
    use crate::market_data::TradingHours;
    use crate::messages::{IncomingMessages, OutgoingMessages, ResponseMessage};
    use crate::server_versions;
    use crate::stubs::MessageBusStub;
    use crate::testdata::builders::market_data::{historical_ticks_last_response, historical_ticks_request, tick_last};
    use crate::testdata::builders::ResponseProtoEncoder;
    use crate::Error;

    const START: OffsetDateTime = datetime!(2026-11-13 14:26:44 UTC);
    const END: OffsetDateTime = datetime!(2026-11-13 14:29:59.5 UTC);

    // Trades at 14:28:35 and 14:29:59 UTC
    fn page() -> ResponseMessage {
        proto_response(
            IncomingMessages::HistoricalTickLast,
            historical_ticks_last_response()
                .tick(tick_last(1_794_580_115, 7_100.25, 2.0, "CME"))
                .tick(tick_last(1_794_580_199, 7_101.50, 3.0, "CME"))
                .done(true)
                .encode_proto(),
        )
    }

    fn empty_page() -> ResponseMessage {
        proto_response(
            IncomingMessages::HistoricalTickLast,
            historical_ticks_last_response().done(true).encode_proto(),
        )
    }

    fn prices(ticks: &[TickLast]) -> Vec<f64> {
        ticks.iter().map(|tick| tick.price).collect()
    }

    // A failed page's subscription also writes a cancel when dropped, so only the requests are counted
    fn assert_request_ends(bus: &MessageBusStub, contract: &Contract, ends: &[OffsetDateTime]) {
        assert_eq!(
            count_proto_msgs(&bus.request_messages(), OutgoingMessages::RequestHistoricalTicks),
            ends.len()
        );
        for (index, end) in ends.iter().enumerate() {
            assert_request(
                bus,
                index,
                &historical_ticks_request()
                    .request_id(TEST_REQ_ID_FIRST + index as i32)
                    .contract(contract)
                    .end(Some(*end))
                    .number_of_ticks(1000)
                    .what_to_show(WhatToShow::Trades)
                    .use_rth(false),
            );
        }
    }

    #[test]
    fn between_pages_back_to_the_earliest_second() {
        let (client, bus) = create_blocking_test_client_with_ordered_proto_responses(vec![page()]);
        let contract = Contract::stock("AAPL").build();

        let result = client
            .historical_ticks(&contract)
            .between(START, END)
            .trading_hours(TradingHours::Extended)
            .last()
            .expect("between failed");

        assert_eq!(prices(&result.ticks), vec![7_100.25, 7_101.50]);
        assert_eq!(result.from, Some(datetime!(2026-11-13 14:28:35 UTC)));
        assert_eq!(result.stop, PagingStop::EmptyPage);
        assert_request_ends(&bus, &contract, &[datetime!(2026-11-13 14:30:00 UTC), datetime!(2026-11-13 14:28:35 UTC)]);
    }

    #[test]
    fn between_stops_at_a_page_reaching_the_start() {
        let (client, bus) = create_blocking_test_client_with_ordered_proto_responses(vec![proto_response(
            IncomingMessages::HistoricalTickLast,
            historical_ticks_last_response()
                // 14:26:43, before the start
                .tick(tick_last(1_794_580_003, 7_099.75, 1.0, "CME"))
                .tick(tick_last(1_794_580_115, 7_100.25, 2.0, "CME"))
                .done(true)
                .encode_proto(),
        )]);
        let contract = Contract::stock("AAPL").build();

        let result = client
            .historical_ticks(&contract)
            .between(START, END)
            .trading_hours(TradingHours::Extended)
            .last()
            .expect("between failed");

        assert_eq!(prices(&result.ticks), vec![7_100.25]);
        assert_eq!(result.from, Some(START));
        assert_eq!(result.stop, PagingStop::ReachedStart);
        assert_request_ends(&bus, &contract, &[datetime!(2026-11-13 14:30:00 UTC)]);
    }

    #[test]
    fn between_stops_at_an_empty_first_page() {
        let (client, bus) = create_blocking_test_client_with_ordered_proto_responses(vec![empty_page()]);
        let contract = Contract::stock("AAPL").build();

        let result = client
            .historical_ticks(&contract)
            .between(START, END)
            .trading_hours(TradingHours::Extended)
            .last()
            .expect("between failed");

        assert!(result.ticks.is_empty());
        assert_eq!(result.from, None);
        assert_eq!(result.stop, PagingStop::EmptyPage);
        assert_request_ends(&bus, &contract, &[datetime!(2026-11-13 14:30:00 UTC)]);
    }

    #[test]
    fn between_stops_at_an_empty_page_after_a_page() {
        let (client, bus) = create_blocking_test_client_with_responses_per_request(vec![vec![page()], vec![empty_page()]]);
        let contract = Contract::stock("AAPL").build();

        let result = client
            .historical_ticks(&contract)
            .between(START, END)
            .trading_hours(TradingHours::Extended)
            .last()
            .expect("between failed");

        assert_eq!(prices(&result.ticks), vec![7_100.25, 7_101.50]);
        assert_eq!(result.from, Some(datetime!(2026-11-13 14:28:35 UTC)));
        assert_eq!(result.stop, PagingStop::EmptyPage);
        assert_request_ends(&bus, &contract, &[datetime!(2026-11-13 14:30:00 UTC), datetime!(2026-11-13 14:28:35 UTC)]);
    }

    #[test]
    fn between_failing_on_the_first_page_keeps_nothing() {
        let (client, bus) = create_blocking_test_client_with_ordered_proto_responses(vec![proto_error_response(
            TEST_REQ_ID_FIRST,
            162,
            "Historical Market Data Service error message:No market data permissions",
        )]);
        let contract = Contract::stock("AAPL").build();

        let error = client
            .historical_ticks(&contract)
            .between(START, END)
            .trading_hours(TradingHours::Extended)
            .last()
            .expect_err("between succeeded");

        assert!(error.ticks.is_empty());
        assert_eq!(error.from, None);
        assert_tws_error_message(Error::from(error), 162, "No market data permissions");
        assert_request_ends(&bus, &contract, &[datetime!(2026-11-13 14:30:00 UTC)]);
    }

    #[test]
    fn between_failing_after_a_page_keeps_its_ticks() {
        let (client, bus) = create_blocking_test_client_with_responses_per_request(vec![
            vec![page()],
            vec![proto_error_response(
                TEST_REQ_ID_FIRST + 1,
                162,
                "Historical Market Data Service error message:pacing violation",
            )],
        ]);
        let contract = Contract::stock("AAPL").build();

        let error = client
            .historical_ticks(&contract)
            .between(START, END)
            .trading_hours(TradingHours::Extended)
            .last()
            .expect_err("between succeeded");

        assert_eq!(prices(&error.ticks), vec![7_100.25, 7_101.50]);
        assert_eq!(error.from, Some(datetime!(2026-11-13 14:28:35 UTC)));
        assert_tws_error_message(error.error, 162, "pacing violation");
        assert_request_ends(&bus, &contract, &[datetime!(2026-11-13 14:30:00 UTC), datetime!(2026-11-13 14:28:35 UTC)]);
    }

    // A later page cut off before its end marker: the paging error keeps the earlier pages'
    // ticks, and its cause carries the cut-off page's ticks, untrimmed
    #[test]
    fn between_cut_off_after_a_page_keeps_both_pages_ticks() {
        let cut_off = proto_response(
            IncomingMessages::HistoricalTickLast,
            historical_ticks_last_response()
                // 14:28:00, before the first page's earliest second
                .tick(tick_last(1_794_580_080, 7_099.50, 1.0, "CME"))
                .done(false)
                .encode_proto(),
        );
        let (client, bus) = create_blocking_test_client_with_responses_per_request(vec![vec![page()], vec![cut_off]]);
        let contract = Contract::stock("AAPL").build();

        let error = client
            .historical_ticks(&contract)
            .between(START, END)
            .trading_hours(TradingHours::Extended)
            .last()
            .expect_err("between succeeded");

        assert_eq!(prices(&error.ticks), vec![7_100.25, 7_101.50]);
        assert_eq!(error.from, Some(datetime!(2026-11-13 14:28:35 UTC)));
        let Error::TicksInterrupted(partial) = error.error else {
            panic!("expected the cut-off page's ticks, got {:?}", error.error);
        };
        assert!(matches!(partial.error, Error::UnexpectedEndOfStream), "{partial:?}");
        let HistoricalTickRows::Trades(rows) = partial.ticks else {
            panic!("expected trade ticks, got {:?}", partial.ticks);
        };
        assert_eq!(prices(&rows), vec![7_099.50]);
        assert_request_ends(&bus, &contract, &[datetime!(2026-11-13 14:30:00 UTC), datetime!(2026-11-13 14:28:35 UTC)]);
    }

    // A tick dated 1970 would read as reaching the start, so a bad time fails the page instead
    #[test]
    fn between_failing_on_an_invalid_tick_time_keeps_the_ticks_before_it() {
        let bad_page = proto_response(
            IncomingMessages::HistoricalTickLast,
            historical_ticks_last_response()
                .tick(tick_last(i64::MAX, 7_099.00, 1.0, "CME"))
                .tick(tick_last(1_794_580_080, 7_099.50, 1.0, "CME"))
                .done(true)
                .encode_proto(),
        );
        let (client, bus) = create_blocking_test_client_with_responses_per_request(vec![vec![page()], vec![bad_page]]);
        let contract = Contract::stock("AAPL").build();

        let error = client
            .historical_ticks(&contract)
            .between(START, END)
            .trading_hours(TradingHours::Extended)
            .last()
            .expect_err("between succeeded");

        assert!(matches!(error.error, Error::Parse { field: Some("time"), .. }), "got {:?}", error.error);
        assert_eq!(prices(&error.ticks), vec![7_100.25, 7_101.50]);
        assert_eq!(error.from, Some(datetime!(2026-11-13 14:28:35 UTC)));
        assert_request_ends(&bus, &contract, &[datetime!(2026-11-13 14:30:00 UTC), datetime!(2026-11-13 14:28:35 UTC)]);
    }

    // A page is one `historical_ticks` call, so a connection reset resends it
    #[test]
    fn between_resends_a_page_after_a_connection_reset() {
        let bus = std::sync::Arc::new(MessageBusStub::with_ordered_responses(vec![empty_page()]).with_connection_resets(1));
        let client = crate::client::blocking::Client::stubbed(bus.clone(), server_versions::CANCEL_CONTRACT_DATA);
        let contract = Contract::stock("AAPL").build();

        let result = client
            .historical_ticks(&contract)
            .between(START, END)
            .trading_hours(TradingHours::Extended)
            .last()
            .expect("the reset must be retried, not surfaced");

        assert_eq!(result.stop, PagingStop::EmptyPage);
        assert_eq!(
            count_proto_msgs(&bus.request_messages(), OutgoingMessages::RequestHistoricalTicks),
            2,
            "the page is sent again after the reset"
        );
    }

    #[test]
    fn paged_request_timeout_at_zero_sends_nothing() {
        let (client, bus) = create_blocking_test_client_with_ordered_proto_responses(vec![page()]);
        let contract = Contract::stock("AAPL").build();

        let error = client
            .historical_ticks(&contract)
            .latest(1000, END)
            .request_timeout(std::time::Duration::ZERO)
            .bid_ask(crate::market_data::IgnoreSize::No)
            .expect_err("the request budget is already exhausted");

        assert!(matches!(error.error, Error::Timeout), "{error:?}");
        assert_eq!(error.ticks, []);
        assert_eq!(error.from, None);
        assert_eq!(request_message_count(&bus), 0);
    }

    // The request deadline ends the paging partway, without a one-shot bound
    #[test]
    fn paged_request_timeout_keeps_complete_pages() {
        let bus = std::sync::Arc::new(MessageBusStub::with_responses_per_request(vec![vec![page()], vec![]]).keeping_channels_open());
        let client = crate::client::blocking::Client::stubbed(bus.clone(), server_versions::CANCEL_CONTRACT_DATA).without_one_shot_timeout();
        let contract = Contract::stock("AAPL").build();

        let error = client
            .historical_ticks(&contract)
            .between(START, END)
            .trading_hours(TradingHours::Extended)
            .request_timeout(std::time::Duration::from_millis(100))
            .last()
            .expect_err("the second page never finishes");

        assert!(matches!(error.error, Error::Timeout), "{error:?}");
        assert_eq!(prices(&error.ticks), vec![7_100.25, 7_101.50]);
        assert_eq!(error.from, Some(datetime!(2026-11-13 14:28:35 UTC)));
        assert_request_ends(&bus, &contract, &[datetime!(2026-11-13 14:30:00 UTC), datetime!(2026-11-13 14:28:35 UTC)]);
    }

    #[test]
    fn paged_request_timeout_keeps_the_shorter_one_shot_bound() {
        let bus = std::sync::Arc::new(MessageBusStub::with_responses_per_request(vec![vec![page()], vec![]]).keeping_channels_open());
        let client = crate::client::blocking::Client::stubbed(bus.clone(), server_versions::CANCEL_CONTRACT_DATA)
            .with_one_shot_timeout(std::time::Duration::from_millis(50));
        let contract = Contract::stock("AAPL").build();
        let started = std::time::Instant::now();

        let error = client
            .historical_ticks(&contract)
            .between(START, END)
            .trading_hours(TradingHours::Extended)
            .request_timeout(std::time::Duration::from_secs(30))
            .last()
            .expect_err("the second page never finishes");

        assert!(
            started.elapsed() < std::time::Duration::from_secs(10),
            "the one-shot bound should end the page"
        );
        assert!(matches!(error.error, Error::Timeout), "{error:?}");
        assert_eq!(prices(&error.ticks), vec![7_100.25, 7_101.50]);
        assert_eq!(error.from, Some(datetime!(2026-11-13 14:28:35 UTC)));
    }

    // TWS can leave a historical request unanswered for hours with no error
    #[test]
    fn between_times_out_an_unanswered_page_and_keeps_the_ticks_before_it() {
        let bus = std::sync::Arc::new(MessageBusStub::with_responses_per_request(vec![vec![page()], vec![]]).keeping_channels_open());
        let client = crate::client::blocking::Client::stubbed(bus.clone(), server_versions::CANCEL_CONTRACT_DATA)
            .with_one_shot_timeout(std::time::Duration::from_millis(50));
        let contract = Contract::stock("AAPL").build();

        let error = client
            .historical_ticks(&contract)
            .between(START, END)
            .trading_hours(TradingHours::Extended)
            .last()
            .expect_err("between succeeded");

        assert!(matches!(error.error, Error::Timeout), "got {:?}", error.error);
        assert_eq!(prices(&error.ticks), vec![7_100.25, 7_101.50]);
        assert_eq!(error.from, Some(datetime!(2026-11-13 14:28:35 UTC)));
        assert_request_ends(&bus, &contract, &[datetime!(2026-11-13 14:30:00 UTC), datetime!(2026-11-13 14:28:35 UTC)]);
        assert_eq!(count_proto_msgs(&bus.request_messages(), OutgoingMessages::CancelHistoricalTicks), 1);
    }

    // Trades at 14:27:10 and 14:28:00, the page before `page()`
    fn earlier_page() -> ResponseMessage {
        proto_response(
            IncomingMessages::HistoricalTickLast,
            historical_ticks_last_response()
                .tick(tick_last(1_794_580_030, 7_099.00, 1.0, "CME"))
                .tick(tick_last(1_794_580_080, 7_099.50, 1.0, "CME"))
                .done(true)
                .encode_proto(),
        )
    }

    #[test]
    fn between_with_a_limit_stops_mid_range() {
        let (client, bus) = create_blocking_test_client_with_ordered_proto_responses(vec![proto_response(
            IncomingMessages::HistoricalTickLast,
            historical_ticks_last_response()
                // 14:28:34
                .tick(tick_last(1_794_580_114, 7_100.00, 1.0, "CME"))
                .tick(tick_last(1_794_580_115, 7_100.25, 2.0, "CME"))
                .tick(tick_last(1_794_580_199, 7_101.50, 3.0, "CME"))
                .done(true)
                .encode_proto(),
        )]);
        let contract = Contract::stock("AAPL").build();

        let result = client
            .historical_ticks(&contract)
            .between(START, END)
            .limit(2)
            .trading_hours(TradingHours::Extended)
            .last()
            .expect("between failed");

        assert_eq!(prices(&result.ticks), vec![7_100.25, 7_101.50]);
        assert_eq!(result.from, Some(datetime!(2026-11-13 14:28:35 UTC)));
        assert_eq!(result.stop, PagingStop::LimitReached);
        assert_request_ends(&bus, &contract, &[datetime!(2026-11-13 14:30:00 UTC)]);
    }

    #[test]
    fn between_with_a_limit_larger_than_the_range_stops_at_the_start() {
        let (client, bus) = create_blocking_test_client_with_responses_per_request(vec![vec![page()], vec![earlier_page()]]);
        let contract = Contract::stock("AAPL").build();

        let result = client
            .historical_ticks(&contract)
            .between(datetime!(2026-11-13 14:28:00 UTC), END)
            .limit(1000)
            .trading_hours(TradingHours::Extended)
            .last()
            .expect("between failed");

        assert_eq!(prices(&result.ticks), vec![7_099.50, 7_100.25, 7_101.50]);
        assert_eq!(result.from, Some(datetime!(2026-11-13 14:28:00 UTC)));
        assert_eq!(result.stop, PagingStop::ReachedStart);
        assert_request_ends(&bus, &contract, &[datetime!(2026-11-13 14:30:00 UTC), datetime!(2026-11-13 14:28:35 UTC)]);
    }

    #[test]
    fn between_with_a_limit_failing_on_the_first_page_keeps_nothing() {
        let (client, bus) = create_blocking_test_client_with_ordered_proto_responses(vec![proto_error_response(
            TEST_REQ_ID_FIRST,
            162,
            "Historical Market Data Service error message:No market data permissions",
        )]);
        let contract = Contract::stock("AAPL").build();

        let error = client
            .historical_ticks(&contract)
            .between(START, END)
            .limit(10)
            .trading_hours(TradingHours::Extended)
            .last()
            .expect_err("between succeeded");

        assert!(error.ticks.is_empty());
        assert_eq!(error.from, None);
        assert_tws_error_message(error.error, 162, "No market data permissions");
        assert_request_ends(&bus, &contract, &[datetime!(2026-11-13 14:30:00 UTC)]);
    }

    #[test]
    fn latest_pages_back_until_the_limit() {
        let (client, bus) = create_blocking_test_client_with_responses_per_request(vec![vec![page()], vec![earlier_page()]]);
        let contract = Contract::stock("AAPL").build();

        let result = client
            .historical_ticks(&contract)
            .latest(3, END)
            .trading_hours(TradingHours::Extended)
            .last()
            .expect("latest failed");

        assert_eq!(prices(&result.ticks), vec![7_099.50, 7_100.25, 7_101.50]);
        assert_eq!(result.from, Some(datetime!(2026-11-13 14:28:00 UTC)));
        assert_eq!(result.stop, PagingStop::LimitReached);
        assert_request_ends(&bus, &contract, &[datetime!(2026-11-13 14:30:00 UTC), datetime!(2026-11-13 14:28:35 UTC)]);
    }

    #[test]
    fn latest_stops_when_tws_runs_out() {
        let (client, bus) = create_blocking_test_client_with_responses_per_request(vec![vec![page()], vec![empty_page()]]);
        let contract = Contract::stock("AAPL").build();

        let result = client
            .historical_ticks(&contract)
            .latest(10, END)
            .trading_hours(TradingHours::Extended)
            .last()
            .expect("latest failed");

        assert_eq!(prices(&result.ticks), vec![7_100.25, 7_101.50]);
        assert_eq!(result.from, Some(datetime!(2026-11-13 14:28:35 UTC)));
        assert_eq!(result.stop, PagingStop::EmptyPage);
        assert_request_ends(&bus, &contract, &[datetime!(2026-11-13 14:30:00 UTC), datetime!(2026-11-13 14:28:35 UTC)]);
    }

    #[test]
    fn latest_failing_after_a_page_keeps_its_ticks() {
        let (client, bus) = create_blocking_test_client_with_responses_per_request(vec![
            vec![page()],
            vec![proto_error_response(
                TEST_REQ_ID_FIRST + 1,
                162,
                "Historical Market Data Service error message:pacing violation",
            )],
        ]);
        let contract = Contract::stock("AAPL").build();

        let error = client
            .historical_ticks(&contract)
            .latest(10, END)
            .trading_hours(TradingHours::Extended)
            .last()
            .expect_err("latest succeeded");

        assert_eq!(prices(&error.ticks), vec![7_100.25, 7_101.50]);
        assert_eq!(error.from, Some(datetime!(2026-11-13 14:28:35 UTC)));
        assert_tws_error_message(error.error, 162, "pacing violation");
        assert_request_ends(&bus, &contract, &[datetime!(2026-11-13 14:30:00 UTC), datetime!(2026-11-13 14:28:35 UTC)]);
    }

    #[test]
    fn latest_with_a_limit_of_zero_sends_nothing() {
        let (client, bus) = create_blocking_test_client_with_version(server_versions::HISTORICAL_TICKS);
        let contract = Contract::stock("AAPL").build();

        let result = client.historical_ticks(&contract).latest(0, END).last().expect("latest failed");

        assert!(result.ticks.is_empty());
        assert_eq!(result.from, None);
        assert_eq!(result.stop, PagingStop::LimitReached);
        assert_eq!(request_message_count(&bus), 0);
    }

    #[test]
    fn between_rejects_end_not_after_start() {
        let (client, bus) = create_blocking_test_client_with_version(server_versions::HISTORICAL_TICKS);
        let contract = Contract::stock("AAPL").build();
        let time = datetime!(2026-11-13 14:30 UTC);

        let error = client
            .historical_ticks(&contract)
            .between(time, time)
            .mid_point()
            .expect_err("end == start was accepted");

        assert!(
            matches!(error.error, Error::Validation(ValidationError::InvalidRange { .. })),
            "got {:?}",
            error.error
        );
        assert!(error.ticks.is_empty());
        assert_eq!(error.from, None);
        assert_eq!(request_message_count(&bus), 0);
    }
}

#[cfg(feature = "async")]
mod async_between_tests {
    use time::macros::datetime;
    use time::OffsetDateTime;

    use crate::builder::ValidationError;
    use crate::common::test_utils::helpers::{
        assert_request, assert_tws_error_message, count_proto_msgs, create_test_client_with_ordered_proto_responses,
        create_test_client_with_responses_per_request, proto_error_response, proto_response, request_message_count, TEST_REQ_ID_FIRST,
    };
    use crate::contracts::Contract;
    use crate::market_data::historical::{HistoricalTickRows, PagingStop, TickMidpoint, WhatToShow};
    use crate::market_data::IgnoreSize;
    use crate::messages::{IncomingMessages, OutgoingMessages, ResponseMessage};
    use crate::stubs::MessageBusStub;
    use crate::testdata::builders::market_data::{
        historical_ticks_bid_ask_response, historical_ticks_request, historical_ticks_response, tick_bid_ask, tick_midpoint,
    };
    use crate::testdata::builders::ResponseProtoEncoder;
    use crate::Error;

    const START: OffsetDateTime = datetime!(2026-11-23 09:16:00 UTC);
    const END: OffsetDateTime = datetime!(2026-11-23 09:17:01.5 UTC);

    // Midpoints at 09:16:59, 09:17:00 and 09:17:01 UTC. TWS sends one tick of a midpoint page's
    // earliest second, so the page is complete from 09:17:00.
    fn page() -> ResponseMessage {
        proto_response(
            IncomingMessages::HistoricalTick,
            historical_ticks_response()
                .tick(tick_midpoint(1_795_425_419, 7_100.125))
                .tick(tick_midpoint(1_795_425_420, 7_100.375))
                .tick(tick_midpoint(1_795_425_421, 7_100.625))
                .done(true)
                .encode_proto(),
        )
    }

    fn empty_page() -> ResponseMessage {
        proto_response(IncomingMessages::HistoricalTick, historical_ticks_response().done(true).encode_proto())
    }

    fn prices(ticks: &[TickMidpoint]) -> Vec<f64> {
        ticks.iter().map(|tick| tick.price).collect()
    }

    // A failed page's subscription also writes a cancel when dropped, so only the requests are counted
    fn assert_request_ends(bus: &MessageBusStub, contract: &Contract, ends: &[OffsetDateTime]) {
        assert_eq!(
            count_proto_msgs(&bus.request_messages(), OutgoingMessages::RequestHistoricalTicks),
            ends.len()
        );
        for (index, end) in ends.iter().enumerate() {
            assert_request(
                bus,
                index,
                &historical_ticks_request()
                    .request_id(TEST_REQ_ID_FIRST + index as i32)
                    .contract(contract)
                    .end(Some(*end))
                    .number_of_ticks(1000)
                    .what_to_show(WhatToShow::MidPoint)
                    .use_rth(true),
            );
        }
    }

    #[tokio::test]
    async fn between_pages_back_to_the_earliest_second() {
        let (client, bus) = create_test_client_with_ordered_proto_responses(vec![proto_response(
            IncomingMessages::HistoricalTickBidAsk,
            historical_ticks_bid_ask_response()
                // 2026-11-13 14:28:35 and 14:29:59 UTC
                .tick(tick_bid_ask(1_794_580_115, 7_100.00, 7_100.25, 4.0, 5.0))
                .tick(tick_bid_ask(1_794_580_199, 7_101.25, 7_101.50, 6.0, 7.0))
                .done(true)
                .encode_proto(),
        )]);
        let contract = Contract::stock("AAPL").build();

        let result = client
            .historical_ticks(&contract)
            .between(datetime!(2026-11-13 14:26:44 UTC), datetime!(2026-11-13 14:29:59.5 UTC))
            .bid_ask(IgnoreSize::Yes)
            .await
            .expect("between failed");

        let bids: Vec<f64> = result.ticks.iter().map(|tick| tick.price_bid).collect();
        assert_eq!(bids, vec![7_100.00, 7_101.25]);
        assert_eq!(result.from, Some(datetime!(2026-11-13 14:28:35 UTC)));
        assert_eq!(result.stop, PagingStop::EmptyPage);
        // The earliest second of a bid/ask page is partial, so the second request ends after it;
        // the repeated page then holds only that second, kept as it is
        let ends = [
            datetime!(2026-11-13 14:30:00 UTC),
            datetime!(2026-11-13 14:28:36 UTC),
            datetime!(2026-11-13 14:28:35 UTC),
        ];
        assert_eq!(request_message_count(&bus), ends.len());
        for (index, end) in ends.into_iter().enumerate() {
            assert_request(
                &bus,
                index,
                &historical_ticks_request()
                    .request_id(TEST_REQ_ID_FIRST + index as i32)
                    .contract(&contract)
                    .end(Some(end))
                    .number_of_ticks(1000)
                    .what_to_show(WhatToShow::BidAsk)
                    .use_rth(true)
                    .ignore_size(true),
            );
        }
    }

    #[tokio::test]
    async fn between_stops_at_a_page_reaching_the_start() {
        let (client, bus) = create_test_client_with_ordered_proto_responses(vec![proto_response(
            IncomingMessages::HistoricalTick,
            historical_ticks_response()
                // 09:15:59, so the page is complete from 09:16:00, the start
                .tick(tick_midpoint(1_795_425_359, 7_099.875))
                .tick(tick_midpoint(1_795_425_360, 7_100.0))
                .tick(tick_midpoint(1_795_425_420, 7_100.375))
                .done(true)
                .encode_proto(),
        )]);
        let contract = Contract::stock("AAPL").build();

        let result = client
            .historical_ticks(&contract)
            .between(START, END)
            .mid_point()
            .await
            .expect("between failed");

        assert_eq!(prices(&result.ticks), vec![7_100.0, 7_100.375]);
        assert_eq!(result.from, Some(START));
        assert_eq!(result.stop, PagingStop::ReachedStart);
        assert_request_ends(&bus, &contract, &[datetime!(2026-11-23 09:17:02 UTC)]);
    }

    #[tokio::test]
    async fn between_stops_at_an_empty_first_page() {
        let (client, bus) = create_test_client_with_ordered_proto_responses(vec![empty_page()]);
        let contract = Contract::stock("AAPL").build();

        let result = client
            .historical_ticks(&contract)
            .between(START, END)
            .mid_point()
            .await
            .expect("between failed");

        assert!(result.ticks.is_empty());
        assert_eq!(result.from, None);
        assert_eq!(result.stop, PagingStop::EmptyPage);
        assert_request_ends(&bus, &contract, &[datetime!(2026-11-23 09:17:02 UTC)]);
    }

    #[tokio::test]
    async fn between_stops_at_an_empty_page_after_a_page() {
        let (client, bus) = create_test_client_with_responses_per_request(vec![vec![page()], vec![empty_page()]]);
        let contract = Contract::stock("AAPL").build();

        let result = client
            .historical_ticks(&contract)
            .between(START, END)
            .mid_point()
            .await
            .expect("between failed");

        assert_eq!(prices(&result.ticks), vec![7_100.375, 7_100.625]);
        assert_eq!(result.from, Some(datetime!(2026-11-23 09:17:00 UTC)));
        assert_eq!(result.stop, PagingStop::EmptyPage);
        assert_request_ends(&bus, &contract, &[datetime!(2026-11-23 09:17:02 UTC), datetime!(2026-11-23 09:17:00 UTC)]);
    }

    #[tokio::test]
    async fn between_failing_on_the_first_page_keeps_nothing() {
        let (client, bus) = create_test_client_with_ordered_proto_responses(vec![proto_error_response(
            TEST_REQ_ID_FIRST,
            162,
            "Historical Market Data Service error message:No market data permissions",
        )]);
        let contract = Contract::stock("AAPL").build();

        let error = client
            .historical_ticks(&contract)
            .between(START, END)
            .mid_point()
            .await
            .expect_err("between succeeded");

        assert!(error.ticks.is_empty());
        assert_eq!(error.from, None);
        assert_tws_error_message(Error::from(error), 162, "No market data permissions");
        assert_request_ends(&bus, &contract, &[datetime!(2026-11-23 09:17:02 UTC)]);
    }

    #[tokio::test]
    async fn between_failing_after_a_page_keeps_its_ticks() {
        let (client, bus) = create_test_client_with_responses_per_request(vec![
            vec![page()],
            vec![proto_error_response(
                TEST_REQ_ID_FIRST + 1,
                162,
                "Historical Market Data Service error message:pacing violation",
            )],
        ]);
        let contract = Contract::stock("AAPL").build();

        let error = client
            .historical_ticks(&contract)
            .between(START, END)
            .mid_point()
            .await
            .expect_err("between succeeded");

        assert_eq!(prices(&error.ticks), vec![7_100.125, 7_100.375, 7_100.625]);
        assert_eq!(error.from, Some(datetime!(2026-11-23 09:17:00 UTC)));
        assert_tws_error_message(error.error, 162, "pacing violation");
        assert_request_ends(&bus, &contract, &[datetime!(2026-11-23 09:17:02 UTC), datetime!(2026-11-23 09:17:00 UTC)]);
    }

    // A later page cut off before its end marker: the paging error keeps the earlier pages'
    // ticks, and its cause carries the cut-off page's ticks, untrimmed
    #[tokio::test]
    async fn between_cut_off_after_a_page_keeps_both_pages_ticks() {
        let cut_off = proto_response(
            IncomingMessages::HistoricalTick,
            historical_ticks_response()
                // 09:16:40, before the first page's earliest complete second
                .tick(tick_midpoint(1_795_425_400, 7_099.875))
                .done(false)
                .encode_proto(),
        );
        let (client, bus) = create_test_client_with_responses_per_request(vec![vec![page()], vec![cut_off]]);
        let contract = Contract::stock("AAPL").build();

        let error = client
            .historical_ticks(&contract)
            .between(START, END)
            .mid_point()
            .await
            .expect_err("between succeeded");

        assert_eq!(prices(&error.ticks), vec![7_100.125, 7_100.375, 7_100.625]);
        assert_eq!(error.from, Some(datetime!(2026-11-23 09:17:00 UTC)));
        let Error::TicksInterrupted(partial) = error.error else {
            panic!("expected the cut-off page's ticks, got {:?}", error.error);
        };
        assert!(matches!(partial.error, Error::UnexpectedEndOfStream), "{partial:?}");
        let HistoricalTickRows::Midpoint(rows) = partial.ticks else {
            panic!("expected midpoint ticks, got {:?}", partial.ticks);
        };
        assert_eq!(prices(&rows), vec![7_099.875]);
        assert_request_ends(&bus, &contract, &[datetime!(2026-11-23 09:17:02 UTC), datetime!(2026-11-23 09:17:00 UTC)]);
    }

    // A tick dated 1970 would read as reaching the start, so a bad time fails the page instead
    #[tokio::test]
    async fn between_failing_on_an_invalid_tick_time_keeps_the_ticks_before_it() {
        let bad_page = proto_response(
            IncomingMessages::HistoricalTick,
            historical_ticks_response()
                .tick(tick_midpoint(i64::MAX, 7_099.875))
                .tick(tick_midpoint(1_795_425_419, 7_100.125))
                .done(true)
                .encode_proto(),
        );
        let (client, bus) = create_test_client_with_responses_per_request(vec![vec![page()], vec![bad_page]]);
        let contract = Contract::stock("AAPL").build();

        let error = client
            .historical_ticks(&contract)
            .between(START, END)
            .mid_point()
            .await
            .expect_err("between succeeded");

        assert!(matches!(error.error, Error::Parse { field: Some("time"), .. }), "got {:?}", error.error);
        assert_eq!(prices(&error.ticks), vec![7_100.125, 7_100.375, 7_100.625]);
        assert_eq!(error.from, Some(datetime!(2026-11-23 09:17:00 UTC)));
        assert_request_ends(&bus, &contract, &[datetime!(2026-11-23 09:17:02 UTC), datetime!(2026-11-23 09:17:00 UTC)]);
    }

    // A page is one `historical_ticks` call, so a connection reset resends it
    #[tokio::test]
    async fn between_resends_a_page_after_a_connection_reset() {
        let bus = std::sync::Arc::new(MessageBusStub::with_ordered_responses(vec![empty_page()]).with_connection_resets(1));
        let client = crate::Client::stubbed(bus.clone(), crate::server_versions::CANCEL_CONTRACT_DATA);
        let contract = Contract::stock("AAPL").build();

        let result = client
            .historical_ticks(&contract)
            .between(START, END)
            .mid_point()
            .await
            .expect("the reset must be retried, not surfaced");

        assert_eq!(result.stop, PagingStop::EmptyPage);
        assert_eq!(
            count_proto_msgs(&bus.request_messages(), OutgoingMessages::RequestHistoricalTicks),
            2,
            "the page is sent again after the reset"
        );
    }

    #[tokio::test]
    async fn paged_request_timeout_at_zero_sends_nothing() {
        let (client, bus) = create_test_client_with_ordered_proto_responses(vec![page()]);
        let contract = Contract::stock("AAPL").build();

        let error = client
            .historical_ticks(&contract)
            .latest(1000, END)
            .request_timeout(std::time::Duration::ZERO)
            .mid_point()
            .await
            .expect_err("the request budget is already exhausted");

        assert!(matches!(error.error, Error::Timeout), "{error:?}");
        assert_eq!(error.ticks, []);
        assert_eq!(error.from, None);
        assert_eq!(request_message_count(&bus), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn paged_request_timeout_keeps_complete_pages_and_in_flight_rows() {
        use std::time::Duration;

        let incomplete_page = proto_response(
            IncomingMessages::HistoricalTick,
            historical_ticks_response()
                .tick(tick_midpoint(1_795_425_419, 7_100.125))
                .done(false)
                .encode_proto(),
        );
        let bus = std::sync::Arc::new(
            MessageBusStub::with_responses_per_request(vec![vec![page()], vec![incomplete_page]])
                .with_connection_resets(1)
                .with_reconnect_delay(Duration::from_secs(3))
                .keeping_channels_open(),
        );
        let client = crate::Client::stubbed(bus.clone(), crate::server_versions::CANCEL_CONTRACT_DATA).without_one_shot_timeout();
        let contract = Contract::stock("AAPL").build();
        let request = client
            .historical_ticks(&contract)
            .between(START, END)
            .request_timeout(Duration::from_secs(5))
            .mid_point();

        let error = tokio::time::timeout(Duration::from_secs(6), request)
            .await
            .expect("the pager should time out before the guard")
            .expect_err("the last page never finishes");
        tokio::task::yield_now().await;

        let Error::TicksInterrupted(partial) = error.error else {
            panic!("expected an interrupted page, got {error:?}");
        };
        let crate::market_data::historical::HistoricalTickRows::Midpoint(rows) = partial.ticks else {
            panic!("expected midpoint rows, got {:?}", partial.ticks);
        };
        assert!(matches!(partial.error, Error::Timeout), "{:?}", partial.error);
        assert_eq!(
            rows,
            [TickMidpoint {
                time: datetime!(2026-11-23 09:16:59 UTC),
                price: 7_100.125,
            }]
        );
        assert_eq!(
            error.ticks,
            [
                TickMidpoint {
                    time: datetime!(2026-11-23 09:16:59 UTC),
                    price: 7_100.125,
                },
                TickMidpoint {
                    time: datetime!(2026-11-23 09:17:00 UTC),
                    price: 7_100.375,
                },
                TickMidpoint {
                    time: datetime!(2026-11-23 09:17:01 UTC),
                    price: 7_100.625,
                },
            ]
        );
        assert_eq!(error.from, Some(datetime!(2026-11-23 09:17:00 UTC)));
        assert_eq!(count_proto_msgs(&bus.request_messages(), OutgoingMessages::RequestHistoricalTicks), 3);
        assert_eq!(count_proto_msgs(&bus.request_messages(), OutgoingMessages::CancelHistoricalTicks), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn paged_request_timeout_keeps_the_shorter_one_shot_bound() {
        use std::time::Duration;

        let bus = std::sync::Arc::new(MessageBusStub::with_responses_per_request(vec![vec![page()], vec![]]).keeping_channels_open());
        let client = crate::Client::stubbed(bus.clone(), crate::server_versions::CANCEL_CONTRACT_DATA).with_one_shot_timeout(Duration::from_secs(2));
        let contract = Contract::stock("AAPL").build();
        let request = client
            .historical_ticks(&contract)
            .between(START, END)
            .request_timeout(Duration::from_secs(5))
            .mid_point();

        let error = tokio::time::timeout(Duration::from_secs(3), request)
            .await
            .expect("the page should time out before the guard")
            .expect_err("the last page never finishes");

        assert!(matches!(error.error, Error::Timeout), "{error:?}");
        assert_eq!(prices(&error.ticks), [7_100.125, 7_100.375, 7_100.625]);
        assert_eq!(error.from, Some(datetime!(2026-11-23 09:17:00 UTC)));
        assert_request_ends(&bus, &contract, &[datetime!(2026-11-23 09:17:02 UTC), datetime!(2026-11-23 09:17:00 UTC)]);
    }

    // TWS can leave a historical request unanswered for hours with no error
    #[tokio::test]
    async fn between_times_out_an_unanswered_page_and_keeps_the_ticks_before_it() {
        let bus = std::sync::Arc::new(MessageBusStub::with_responses_per_request(vec![vec![page()], vec![]]).keeping_channels_open());
        let client = crate::Client::stubbed(bus.clone(), crate::server_versions::CANCEL_CONTRACT_DATA)
            .with_one_shot_timeout(std::time::Duration::from_millis(50));
        let contract = Contract::stock("AAPL").build();

        let error = client
            .historical_ticks(&contract)
            .between(START, END)
            .mid_point()
            .await
            .expect_err("between succeeded");
        // Drop spawns its cancel; give it the chance to run.
        tokio::task::yield_now().await;

        assert!(matches!(error.error, crate::Error::Timeout), "got {:?}", error.error);
        assert_eq!(prices(&error.ticks), vec![7_100.125, 7_100.375, 7_100.625]);
        assert_eq!(error.from, Some(datetime!(2026-11-23 09:17:00 UTC)));
        assert_request_ends(&bus, &contract, &[datetime!(2026-11-23 09:17:02 UTC), datetime!(2026-11-23 09:17:00 UTC)]);
        assert_eq!(count_proto_msgs(&bus.request_messages(), OutgoingMessages::CancelHistoricalTicks), 1);
    }

    // Midpoints at 09:16:58 and twice at 09:16:59, the page before `page()`: complete from 09:16:59
    fn earlier_page() -> ResponseMessage {
        proto_response(
            IncomingMessages::HistoricalTick,
            historical_ticks_response()
                .tick(tick_midpoint(1_795_425_418, 7_099.500))
                .tick(tick_midpoint(1_795_425_419, 7_099.750))
                .tick(tick_midpoint(1_795_425_419, 7_099.875))
                .done(true)
                .encode_proto(),
        )
    }

    #[tokio::test]
    async fn between_with_a_limit_stops_mid_range() {
        let (client, bus) = create_test_client_with_ordered_proto_responses(vec![page()]);
        let contract = Contract::stock("AAPL").build();

        let result = client
            .historical_ticks(&contract)
            .between(START, END)
            .limit(1)
            .mid_point()
            .await
            .expect("between failed");

        assert_eq!(prices(&result.ticks), vec![7_100.625]);
        assert_eq!(result.from, Some(datetime!(2026-11-23 09:17:01 UTC)));
        assert_eq!(result.stop, PagingStop::LimitReached);
        assert_request_ends(&bus, &contract, &[datetime!(2026-11-23 09:17:02 UTC)]);
    }

    #[tokio::test]
    async fn between_with_a_limit_larger_than_the_range_stops_at_the_start() {
        let (client, bus) = create_test_client_with_responses_per_request(vec![vec![page()], vec![earlier_page()]]);
        let contract = Contract::stock("AAPL").build();

        let result = client
            .historical_ticks(&contract)
            .between(datetime!(2026-11-23 09:16:59 UTC), END)
            .limit(1000)
            .mid_point()
            .await
            .expect("between failed");

        assert_eq!(prices(&result.ticks), vec![7_099.750, 7_099.875, 7_100.375, 7_100.625]);
        assert_eq!(result.from, Some(datetime!(2026-11-23 09:16:59 UTC)));
        assert_eq!(result.stop, PagingStop::ReachedStart);
        assert_request_ends(&bus, &contract, &[datetime!(2026-11-23 09:17:02 UTC), datetime!(2026-11-23 09:17:00 UTC)]);
    }

    #[tokio::test]
    async fn between_with_a_limit_failing_on_the_first_page_keeps_nothing() {
        let (client, bus) = create_test_client_with_ordered_proto_responses(vec![proto_error_response(
            TEST_REQ_ID_FIRST,
            162,
            "Historical Market Data Service error message:No market data permissions",
        )]);
        let contract = Contract::stock("AAPL").build();

        let error = client
            .historical_ticks(&contract)
            .between(START, END)
            .limit(10)
            .mid_point()
            .await
            .expect_err("between succeeded");

        assert!(error.ticks.is_empty());
        assert_eq!(error.from, None);
        assert_tws_error_message(error.error, 162, "No market data permissions");
        assert_request_ends(&bus, &contract, &[datetime!(2026-11-23 09:17:02 UTC)]);
    }

    #[tokio::test]
    async fn latest_pages_back_until_the_limit() {
        let (client, bus) = create_test_client_with_responses_per_request(vec![vec![page()], vec![earlier_page()]]);
        let contract = Contract::stock("AAPL").build();

        let result = client
            .historical_ticks(&contract)
            .latest(3, END)
            .mid_point()
            .await
            .expect("latest failed");

        // 09:16:59 is kept whole, so the limit of three returns four
        assert_eq!(prices(&result.ticks), vec![7_099.750, 7_099.875, 7_100.375, 7_100.625]);
        assert_eq!(result.from, Some(datetime!(2026-11-23 09:16:59 UTC)));
        assert_eq!(result.stop, PagingStop::LimitReached);
        assert_request_ends(&bus, &contract, &[datetime!(2026-11-23 09:17:02 UTC), datetime!(2026-11-23 09:17:00 UTC)]);
    }

    #[tokio::test]
    async fn latest_stops_when_tws_runs_out() {
        let (client, bus) = create_test_client_with_responses_per_request(vec![vec![page()], vec![empty_page()]]);
        let contract = Contract::stock("AAPL").build();

        let result = client
            .historical_ticks(&contract)
            .latest(10, END)
            .mid_point()
            .await
            .expect("latest failed");

        assert_eq!(prices(&result.ticks), vec![7_100.375, 7_100.625]);
        assert_eq!(result.from, Some(datetime!(2026-11-23 09:17:00 UTC)));
        assert_eq!(result.stop, PagingStop::EmptyPage);
        assert_request_ends(&bus, &contract, &[datetime!(2026-11-23 09:17:02 UTC), datetime!(2026-11-23 09:17:00 UTC)]);
    }

    #[tokio::test]
    async fn latest_failing_after_a_page_keeps_its_ticks() {
        let (client, bus) = create_test_client_with_responses_per_request(vec![
            vec![page()],
            vec![proto_error_response(
                TEST_REQ_ID_FIRST + 1,
                162,
                "Historical Market Data Service error message:pacing violation",
            )],
        ]);
        let contract = Contract::stock("AAPL").build();

        let error = client
            .historical_ticks(&contract)
            .latest(10, END)
            .mid_point()
            .await
            .expect_err("latest succeeded");

        assert_eq!(prices(&error.ticks), vec![7_100.125, 7_100.375, 7_100.625]);
        assert_eq!(error.from, Some(datetime!(2026-11-23 09:17:00 UTC)));
        assert_tws_error_message(error.error, 162, "pacing violation");
        assert_request_ends(&bus, &contract, &[datetime!(2026-11-23 09:17:02 UTC), datetime!(2026-11-23 09:17:00 UTC)]);
    }

    #[tokio::test]
    async fn latest_with_a_limit_of_zero_sends_nothing() {
        let (client, bus) = create_test_client_with_ordered_proto_responses(Vec::new());
        let contract = Contract::stock("AAPL").build();

        let result = client
            .historical_ticks(&contract)
            .latest(0, END)
            .mid_point()
            .await
            .expect("latest failed");

        assert!(result.ticks.is_empty());
        assert_eq!(result.from, None);
        assert_eq!(result.stop, PagingStop::LimitReached);
        assert_eq!(request_message_count(&bus), 0);
    }

    #[tokio::test]
    async fn between_rejects_end_not_after_start() {
        let (client, bus) = create_test_client_with_ordered_proto_responses(Vec::new());
        let contract = Contract::stock("AAPL").build();
        let time = datetime!(2026-11-13 14:30 UTC);

        let error = client
            .historical_ticks(&contract)
            .between(time, time)
            .mid_point()
            .await
            .expect_err("end == start was accepted");

        assert!(
            matches!(error.error, Error::Validation(ValidationError::InvalidRange { .. })),
            "got {:?}",
            error.error
        );
        assert!(error.ticks.is_empty());
        assert_eq!(error.from, None);
        assert_eq!(request_message_count(&bus), 0);
    }
}
