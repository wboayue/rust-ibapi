use crate::common::test_utils::helpers::{proto_error_response, proto_response, TEST_REQ_ID_FIRST};
use crate::market_data::realtime::TickTypes;
use crate::messages::{IncomingMessages, ResponseMessage};
use crate::stubs::MessageBusStub;
use crate::testdata::builders::market_data::{tick_price, tick_snapshot_end};
use crate::testdata::builders::ResponseProtoEncoder;
use crate::Error;

/// What `fetch_snapshot` returns for each way a snapshot can go: only a
/// snapshot end is `Ok`; any other exit is an error, not the ticks read so far.
struct SnapshotOutcome {
    label: &'static str,
    bus: MessageBusStub,
    expected: fn(&Result<Vec<TickTypes>, Error>) -> bool,
}

fn snapshot_outcomes() -> Vec<SnapshotOutcome> {
    let tick = || proto_response(IncomingMessages::TickPrice, tick_price().tick_type(4).price(185.50).encode_proto());
    let ticks_then = |rest: Vec<ResponseMessage>| [vec![tick()], rest].concat();
    vec![
        SnapshotOutcome {
            label: "a notice that doesn't end the request (10167), then the end",
            bus: MessageBusStub::with_ordered_responses(ticks_then(vec![
                proto_error_response(
                    TEST_REQ_ID_FIRST,
                    10167,
                    "Requested market data is not subscribed. Displaying delayed market data.",
                ),
                proto_response(IncomingMessages::TickSnapshotEnd, tick_snapshot_end().encode_proto()),
            ])),
            expected: |r| matches!(r, Ok(ticks) if ticks.len() == 1),
        },
        SnapshotOutcome {
            label: "rejected with 354",
            bus: MessageBusStub::with_ordered_responses(ticks_then(vec![proto_error_response(
                TEST_REQ_ID_FIRST,
                354,
                "Requested market data is not subscribed.",
            )])),
            expected: |r| matches!(r, Err(Error::Notice(n)) if n.code == 354),
        },
        SnapshotOutcome {
            label: "no end before the timeout",
            bus: MessageBusStub::with_ordered_responses(ticks_then(vec![])).keeping_channels_open(),
            expected: |r| matches!(r, Err(Error::Timeout)),
        },
        SnapshotOutcome {
            label: "stream closed without the end",
            bus: MessageBusStub::with_ordered_responses(ticks_then(vec![])),
            expected: |r| matches!(r, Err(Error::UnexpectedEndOfStream)),
        },
    ]
}

#[cfg(feature = "sync")]
mod sync_tests {
    use crate::common::test_utils::helpers::{
        assert_request, assert_request_msg_id, create_blocking_test_client, create_blocking_test_client_with_ordered_proto_responses,
        create_blocking_test_client_with_version, proto_response, request_message_count, TEST_REQ_ID_FIRST,
    };
    use crate::contracts::Contract;
    use crate::market_data::realtime::{GenericTick, TickTypes};
    use crate::messages::{IncomingMessages, OutgoingMessages};
    use crate::server_versions;
    use crate::testdata::builders::market_data::{market_data_request, tick_price, tick_size, tick_snapshot_end};
    use crate::testdata::builders::ResponseProtoEncoder;
    use std::sync::Arc;
    use std::time::Duration;

    #[test]
    fn market_data_builder_default() {
        let (client, bus) = create_blocking_test_client();
        let contract = Contract::stock("AAPL").build();

        let _subscription = client.market_data(&contract).subscribe().expect("Failed to create subscription");

        assert_eq!(request_message_count(&bus), 1, "Should send one request message");
        assert_request_msg_id(&bus, 0, OutgoingMessages::RequestMarketData);
    }

    #[test]
    fn market_data_builder_with_generic_ticks() {
        let (client, bus) = create_blocking_test_client();
        let contract = Contract::stock("AAPL").build();

        let _subscription = client
            .market_data(&contract)
            .generic_ticks([233, 236])
            .subscribe()
            .expect("Failed to create subscription");

        assert_eq!(request_message_count(&bus), 1, "Should send one request message");
        assert_request_msg_id(&bus, 0, OutgoingMessages::RequestMarketData);
    }

    /// Constants, plain numbers and a borrowed list all reach the wire as the numbers.
    #[test]
    fn market_data_builder_generic_ticks_accepts_constants_numbers_and_references() {
        let contract = Contract::stock("AAPL").build();
        let held = vec![GenericTick::RT_VOLUME, GenericTick::SHORTABLE];
        let held_numbers: Vec<u16> = vec![233, 236];
        let expected = market_data_request()
            .request_id(TEST_REQ_ID_FIRST)
            .contract(&contract)
            .generic_ticks(&["233", "236"]);

        let (client, bus) = create_blocking_test_client();
        let _constants = client
            .market_data(&contract)
            .generic_ticks([GenericTick::RT_VOLUME, GenericTick::SHORTABLE])
            .subscribe()
            .expect("subscribe with constants");
        assert_request(&bus, 0, &expected);

        let (client, bus) = create_blocking_test_client();
        let _numbers = client
            .market_data(&contract)
            .generic_ticks([233, 236])
            .subscribe()
            .expect("subscribe with numbers");
        assert_request(&bus, 0, &expected);

        let (client, bus) = create_blocking_test_client();
        let _borrowed = client
            .market_data(&contract)
            .generic_ticks(&held)
            .subscribe()
            .expect("subscribe with a borrowed list");
        assert_request(&bus, 0, &expected);

        let (client, bus) = create_blocking_test_client();
        let _borrowed_numbers = client
            .market_data(&contract)
            .generic_ticks(&held_numbers)
            .subscribe()
            .expect("subscribe with a borrowed list of numbers");
        assert_request(&bus, 0, &expected);

        let (client, bus) = create_blocking_test_client();
        let _appended = client
            .market_data(&contract)
            .add_generic_tick(GenericTick::RT_VOLUME)
            .add_generic_tick(236)
            .subscribe()
            .expect("subscribe with appended ticks");
        assert_request(&bus, 0, &expected);
    }

    #[test]
    fn market_data_builder_add_generic_tick_appends() {
        let (client, bus) = create_blocking_test_client();
        let contract = Contract::stock("AAPL").build();

        let _subscription = client
            .market_data(&contract)
            .add_generic_tick(233)
            .add_generic_tick(236)
            .subscribe()
            .expect("Failed to create subscription");

        assert_request(
            &bus,
            0,
            &market_data_request()
                .request_id(TEST_REQ_ID_FIRST)
                .contract(&contract)
                .generic_ticks(&["233", "236"]),
        );
    }

    #[test]
    fn market_data_builder_add_generic_tick_after_bulk() {
        let (client, bus) = create_blocking_test_client();
        let contract = Contract::stock("AAPL").build();

        let _subscription = client
            .market_data(&contract)
            .generic_ticks([233])
            .add_generic_tick(236)
            .subscribe()
            .expect("Failed to create subscription");

        assert_request(
            &bus,
            0,
            &market_data_request()
                .request_id(TEST_REQ_ID_FIRST)
                .contract(&contract)
                .generic_ticks(&["233", "236"]),
        );
    }

    #[test]
    fn market_data_builder_snapshot() {
        let (client, bus) = create_blocking_test_client();
        let contract = Contract::stock("AAPL").build();

        let _subscription = client
            .market_data(&contract)
            .snapshot()
            .subscribe()
            .expect("Failed to create subscription");

        assert_eq!(request_message_count(&bus), 1, "Should send one request message");
        assert_request_msg_id(&bus, 0, OutgoingMessages::RequestMarketData);
    }

    #[test]
    fn market_data_builder_regulatory_snapshot() {
        let (client, bus) = create_blocking_test_client_with_version(server_versions::REQ_SMART_COMPONENTS);
        let contract = Contract::stock("AAPL").build();

        let _subscription = client
            .market_data(&contract)
            .regulatory_snapshot()
            .subscribe()
            .expect("Failed to create subscription");

        assert_eq!(request_message_count(&bus), 1, "Should send one request message");
        assert_request_msg_id(&bus, 0, OutgoingMessages::RequestMarketData);
    }

    #[test]
    fn market_data_builder_streaming_after_snapshot() {
        let (client, bus) = create_blocking_test_client();
        let contract = Contract::stock("AAPL").build();

        let _subscription = client
            .market_data(&contract)
            .snapshot() // First set to snapshot
            .streaming() // Then back to streaming
            .subscribe()
            .expect("Failed to create subscription");

        assert_eq!(request_message_count(&bus), 1, "Should send one request message");
        assert_request_msg_id(&bus, 0, OutgoingMessages::RequestMarketData);
    }

    #[test]
    fn market_data_builder_streaming_clears_both_snapshot_flags() {
        let (client, bus) = create_blocking_test_client();
        let contract = Contract::stock("AAPL").build();

        let _subscription = client
            .market_data(&contract)
            .snapshot()
            .regulatory_snapshot()
            .streaming()
            .subscribe()
            .expect("Failed to create subscription");

        assert_eq!(request_message_count(&bus), 1, "Should send one request message");
        assert_request(
            &bus,
            0,
            &market_data_request()
                .request_id(TEST_REQ_ID_FIRST)
                .contract(&contract)
                .snapshot(false)
                .regulatory_snapshot(false),
        );
    }

    #[test]
    fn market_data_builder_full_configuration() {
        let (client, bus) = create_blocking_test_client_with_version(server_versions::REQ_SMART_COMPONENTS);
        let contract = Contract::stock("AAPL").build();

        let _subscription = client
            .market_data(&contract)
            .generic_ticks([100, 101, 104, 106])
            .snapshot()
            .regulatory_snapshot()
            .subscribe()
            .expect("Failed to create subscription");

        assert_eq!(request_message_count(&bus), 1, "Should send one request message");
        assert_request_msg_id(&bus, 0, OutgoingMessages::RequestMarketData);
    }

    #[test]
    fn fetch_snapshot_collects_until_snapshot_end() {
        let (client, bus) = create_blocking_test_client_with_ordered_proto_responses(vec![
            proto_response(IncomingMessages::TickPrice, tick_price().tick_type(4).price(185.50).encode_proto()),
            proto_response(IncomingMessages::TickSize, tick_size().tick_type(5).size(100.0).encode_proto()),
            proto_response(IncomingMessages::TickSnapshotEnd, tick_snapshot_end().encode_proto()),
        ]);
        let contract = Contract::stock("AAPL").build();

        let ticks = client
            .market_data(&contract)
            .fetch_snapshot(Duration::from_secs(30))
            .expect("fetch_snapshot failed");

        // Two data ticks collected; the SnapshotEnd sentinel is excluded.
        assert_eq!(ticks.len(), 2, "Should collect both ticks before the snapshot end");
        assert!(matches!(ticks[0], TickTypes::Price(_)));
        assert!(matches!(ticks[1], TickTypes::Size(_)));

        // fetch_snapshot forces snapshot mode regardless of prior builder state.
        assert_eq!(request_message_count(&bus), 1, "Should send one request message");
        assert_request_msg_id(&bus, 0, OutgoingMessages::RequestMarketData);
    }

    #[test]
    fn fetch_snapshot_outcomes() {
        for case in super::snapshot_outcomes() {
            let client = crate::client::blocking::Client::stubbed(Arc::new(case.bus), server_versions::SIZE_RULES);
            let contract = Contract::stock("AAPL").build();

            let result = client.market_data(&contract).fetch_snapshot(Duration::from_millis(100));
            assert!((case.expected)(&result), "{}: got {result:?}", case.label);
        }
    }
}

#[cfg(feature = "async")]
mod async_tests {
    use crate::common::test_utils::helpers::{
        assert_request, assert_request_msg_id, create_test_client, create_test_client_with_ordered_proto_responses, create_test_client_with_version,
        proto_response, request_message_count, TEST_REQ_ID_FIRST,
    };
    use crate::contracts::Contract;
    use crate::market_data::realtime::TickTypes;
    use crate::messages::{IncomingMessages, OutgoingMessages};
    use crate::server_versions;
    use crate::testdata::builders::market_data::{market_data_request, tick_price, tick_size, tick_snapshot_end};
    use crate::testdata::builders::ResponseProtoEncoder;
    use std::sync::Arc;
    use std::time::Duration;

    #[tokio::test]
    async fn market_data_builder_async() {
        let (client, bus) = create_test_client();
        let contract = Contract::stock("AAPL").build();

        let _subscription = client
            .market_data(&contract)
            .generic_ticks([233, 236])
            .snapshot()
            .subscribe()
            .await
            .expect("Failed to create subscription");

        assert_eq!(request_message_count(&bus), 1, "Should send one request message");
        assert_request_msg_id(&bus, 0, OutgoingMessages::RequestMarketData);
    }

    #[tokio::test]
    async fn market_data_builder_add_generic_tick_async() {
        let (client, bus) = create_test_client();
        let contract = Contract::stock("AAPL").build();

        let _subscription = client
            .market_data(&contract)
            .add_generic_tick(233)
            .add_generic_tick(236)
            .subscribe()
            .await
            .expect("Failed to create subscription");

        assert_request(
            &bus,
            0,
            &market_data_request()
                .request_id(TEST_REQ_ID_FIRST)
                .contract(&contract)
                .generic_ticks(&["233", "236"]),
        );
    }

    #[tokio::test]
    async fn market_data_builder_regulatory_snapshot_async() {
        let (client, bus) = create_test_client_with_version(server_versions::REQ_SMART_COMPONENTS);
        let contract = Contract::stock("AAPL").build();

        let _subscription = client
            .market_data(&contract)
            .regulatory_snapshot()
            .subscribe()
            .await
            .expect("Failed to create subscription");

        assert_eq!(request_message_count(&bus), 1, "Should send one request message");
        assert_request_msg_id(&bus, 0, OutgoingMessages::RequestMarketData);
    }

    #[tokio::test]
    async fn market_data_builder_streaming_clears_both_snapshot_flags_async() {
        let (client, bus) = create_test_client();
        let contract = Contract::stock("AAPL").build();

        let _subscription = client
            .market_data(&contract)
            .snapshot()
            .regulatory_snapshot()
            .streaming()
            .subscribe()
            .await
            .expect("Failed to create subscription");

        assert_eq!(request_message_count(&bus), 1, "Should send one request message");
        assert_request(
            &bus,
            0,
            &market_data_request()
                .request_id(TEST_REQ_ID_FIRST)
                .contract(&contract)
                .snapshot(false)
                .regulatory_snapshot(false),
        );
    }

    #[tokio::test]
    async fn fetch_snapshot_collects_until_snapshot_end() {
        let (client, bus) = create_test_client_with_ordered_proto_responses(vec![
            proto_response(IncomingMessages::TickPrice, tick_price().tick_type(4).price(185.50).encode_proto()),
            proto_response(IncomingMessages::TickSize, tick_size().tick_type(5).size(100.0).encode_proto()),
            proto_response(IncomingMessages::TickSnapshotEnd, tick_snapshot_end().encode_proto()),
        ]);
        let contract = Contract::stock("AAPL").build();

        let ticks = client
            .market_data(&contract)
            .fetch_snapshot(Duration::from_secs(30))
            .await
            .expect("fetch_snapshot failed");

        // Two data ticks collected; the SnapshotEnd sentinel is excluded.
        assert_eq!(ticks.len(), 2, "Should collect both ticks before the snapshot end");
        assert!(matches!(ticks[0], TickTypes::Price(_)));
        assert!(matches!(ticks[1], TickTypes::Size(_)));

        assert_eq!(request_message_count(&bus), 1, "Should send one request message");
        assert_request_msg_id(&bus, 0, OutgoingMessages::RequestMarketData);
    }

    #[tokio::test]
    async fn fetch_snapshot_skips_cancel_after_completion() {
        // A completed snapshot must not emit a cancel on drop. The async drop
        // spawns the cancel send, so yield long enough for any spawned task to
        // run before asserting only the original request was sent.
        let (client, bus) = create_test_client_with_ordered_proto_responses(vec![
            proto_response(IncomingMessages::TickPrice, tick_price().tick_type(4).price(185.50).encode_proto()),
            proto_response(IncomingMessages::TickSnapshotEnd, tick_snapshot_end().encode_proto()),
        ]);
        let contract = Contract::stock("AAPL").build();

        let ticks = client
            .market_data(&contract)
            .fetch_snapshot(Duration::from_secs(30))
            .await
            .expect("fetch_snapshot failed");
        assert_eq!(ticks.len(), 1);

        // Give a spawned cancel (if any) time to land.
        tokio::time::sleep(Duration::from_millis(20)).await;

        assert_eq!(request_message_count(&bus), 1, "Completed snapshot must not send a cancel message");
        assert_request_msg_id(&bus, 0, OutgoingMessages::RequestMarketData);
    }

    #[tokio::test]
    async fn fetch_snapshot_outcomes() {
        for case in super::snapshot_outcomes() {
            let client = crate::Client::stubbed(Arc::new(case.bus), server_versions::SIZE_RULES);
            let contract = Contract::stock("AAPL").build();

            let result = client.market_data(&contract).fetch_snapshot(Duration::from_millis(100)).await;
            assert!((case.expected)(&result), "{}: got {result:?}", case.label);
        }
    }
}
