use super::*;
use crate::common::request_helpers::OneShot;
use crate::common::test_utils::helpers::{assert_request, proto_response, TEST_REQ_ID_FIRST};
use crate::messages::IncomingMessages;
use crate::stubs::MessageBusStub;
use crate::subscriptions::StreamDecoder;
use crate::testdata::builders::wsh::{
    cancel_wsh_event_data_request, cancel_wsh_metadata_request, wsh_event_data_request, wsh_event_data_response, wsh_metadata_request,
    wsh_metadata_response,
};
use crate::testdata::builders::ResponseProtoEncoder;
use crate::wsh::common::stream_decoders::WshMetadataRequest;
use crate::wsh::common::test_data::{self, json_responses};
use std::sync::Arc;

/// Apply a table row's optional filters to the builder. The row shape predates
/// #752's builders and keeps its `Option` fields, which is what makes this the
/// adapter rather than a second API.
fn by_contract(
    client: &Client,
    contract_id: i32,
    start_date: Option<time::Date>,
    end_date: Option<time::Date>,
    limit: Option<u16>,
    auto_fill: Option<AutoFill>,
) -> Result<WshEventData, Error> {
    let mut builder = client.wsh_event_data_by_contract(contract_id);
    if let Some(start_date) = start_date {
        builder = builder.starting(start_date);
    }
    if let Some(end_date) = end_date {
        builder = builder.ending(end_date);
    }
    if let Some(limit) = limit {
        builder = builder.limit(limit);
    }
    if let Some(auto_fill) = auto_fill {
        builder = builder.auto_fill(auto_fill);
    }
    builder.fetch()
}

fn by_filter(client: &Client, filter: &str, limit: Option<u16>, auto_fill: Option<AutoFill>) -> Result<Subscription<WshEventData>, Error> {
    let mut builder = client.wsh_event_data_by_filter(filter);
    if let Some(limit) = limit {
        builder = builder.limit(limit);
    }
    if let Some(auto_fill) = auto_fill {
        builder = builder.auto_fill(auto_fill);
    }
    builder.subscribe()
}

#[test]
fn wsh_metadata_table() {
    use crate::wsh::common::test_tables::wsh_metadata_test_cases;

    for test_case in wsh_metadata_test_cases() {
        let message_bus = Arc::new(MessageBusStub::with_ordered_responses(test_case.response_messages));

        let client = Client::stubbed(message_bus, test_case.server_version);
        let result = client.wsh_metadata();

        assert!(result.is_ok(), "Test '{}' failed: {:?}", test_case.name, result.err());
        assert_eq!(
            result.unwrap().data_json,
            test_case.expected_json,
            "Test '{}' json mismatch",
            test_case.name
        );
    }
}

#[test]
fn wsh_metadata_request_body() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![proto_response(
        IncomingMessages::WshMetaData,
        wsh_metadata_response()
            .request_id(TEST_REQ_ID_FIRST)
            .data_json(json_responses::METADATA_SIMPLE)
            .encode_proto(),
    )]));

    let client = Client::stubbed(message_bus.clone(), crate::server_versions::WSHE_CALENDAR);
    client.wsh_metadata().expect("metadata request failed");

    assert_request(&message_bus, 0, &wsh_metadata_request().request_id(TEST_REQ_ID_FIRST));
}

#[test]
fn wsh_event_data_by_contract_table() {
    use crate::wsh::common::test_tables::event_data_by_contract_test_cases;

    for test_case in event_data_by_contract_test_cases() {
        let message_bus = Arc::new(MessageBusStub::with_ordered_responses(test_case.response_messages));

        let client = Client::stubbed(message_bus.clone(), test_case.server_version);
        let result = by_contract(
            &client,
            test_case.contract_id,
            test_case.start_date,
            test_case.end_date,
            test_case.limit,
            test_case.auto_fill,
        );

        assert!(result.is_ok(), "Test '{}' failed: {:?}", test_case.name, result.err());
        assert_eq!(
            result.unwrap().data_json,
            test_case.expected_json,
            "Test '{}' json mismatch",
            test_case.name
        );
        assert_request(
            &message_bus,
            0,
            &wsh_event_data_request()
                .request_id(TEST_REQ_ID_FIRST)
                .contract_id(Some(test_case.contract_id))
                .start_date(test_case.start_date)
                .end_date(test_case.end_date)
                .limit(test_case.limit)
                .auto_fill(test_case.auto_fill),
        );
    }
}

#[test]
fn wsh_event_data_by_filter_subscription_sync() {
    let event_response = |data| {
        proto_response(
            IncomingMessages::WshEventData,
            wsh_event_data_response()
                .request_id(test_data::REQUEST_ID_FILTER)
                .data_json(data)
                .encode_proto(),
        )
    };
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![
        event_response(json_responses::EVENT_DATA_EARNINGS),
        event_response(json_responses::EVENT_DATA_DIVIDEND),
    ]));

    let client = Client::stubbed(message_bus.clone(), crate::server_versions::WSH_EVENT_DATA_FILTERS_DATE);
    let subscription = by_filter(&client, test_data::TEST_FILTER, Some(50), None).expect("filter request failed");

    assert_request(
        &message_bus,
        0,
        &wsh_event_data_request()
            .request_id(TEST_REQ_ID_FIRST)
            .filter(Some(test_data::TEST_FILTER))
            .limit(Some(50)),
    );

    let event = subscription.next_data().expect("first event").expect("subscription error");
    assert_eq!(event.data_json, json_responses::EVENT_DATA_EARNINGS);

    let event = subscription.next_data().expect("second event").expect("subscription error");
    assert_eq!(event.data_json, json_responses::EVENT_DATA_DIVIDEND);

    assert!(subscription.next_data().is_none());
}

#[test]
fn wsh_event_data_by_filter_integration_table() {
    use crate::wsh::common::test_tables::event_data_by_filter_integration_test_cases;

    for test_case in event_data_by_filter_integration_test_cases() {
        let message_bus = Arc::new(MessageBusStub::with_ordered_responses(test_case.response_messages));

        let client = Client::stubbed(message_bus.clone(), test_case.server_version);

        let result = match test_case.name {
            "successful filter request with autofill" => {
                let filter = "filter=value";
                let auto_fill = AutoFill {
                    competitors: true,
                    portfolio: false,
                    watchlist: true,
                };
                let result = by_filter(&client, filter, Some(100), Some(auto_fill));
                if result.is_ok() {
                    assert_request(
                        &message_bus,
                        0,
                        &wsh_event_data_request()
                            .request_id(TEST_REQ_ID_FIRST)
                            .filter(Some(filter))
                            .limit(Some(100))
                            .auto_fill(Some(auto_fill)),
                    );
                }
                result
            }
            "successful filter request without autofill" => {
                let filter = "filter=value";
                let result = by_filter(&client, filter, None, None);
                if result.is_ok() {
                    assert_request(
                        &message_bus,
                        0,
                        &wsh_event_data_request().request_id(TEST_REQ_ID_FIRST).filter(Some(filter)),
                    );
                }
                result
            }
            name => panic!("unknown test case: {name}"),
        };

        assert!(result.is_ok(), "Test '{}' failed: {:?}", test_case.name, result.err());
    }
}

#[test]
fn subscription_integration_table() {
    use crate::wsh::common::test_tables::subscription_integration_test_cases;

    for test_case in subscription_integration_test_cases() {
        let message_bus = Arc::new(MessageBusStub::with_ordered_responses(test_case.response_messages));

        let client = Client::stubbed(message_bus, test_case.server_version);
        let result = by_filter(&client, "test_filter", None, None);

        assert!(result.is_ok(), "Test '{}' failed to create subscription", test_case.name);
        let subscription = result.unwrap();

        let mut events = vec![];
        while let Some(event) = subscription.next_data() {
            events.push(event.expect("subscription error").data_json);
        }

        assert_eq!(
            events.len(),
            test_case.expected_events.len(),
            "Test '{}' event count mismatch",
            test_case.name
        );

        for (i, (received, expected)) in events.iter().zip(test_case.expected_events.iter()).enumerate() {
            assert_eq!(received, expected, "Test '{}' event {} mismatch", test_case.name, i);
        }
    }
}

#[test]
fn data_stream_cancel_message() {
    let request_id = test_data::REQUEST_ID_METADATA;

    let metadata_cancel = OneShot::<WshMetadataRequest>::cancel_message(0, Some(request_id), None)
        .unwrap()
        .expect("type has a cancel");
    let metadata_expected = cancel_wsh_metadata_request().request_id(request_id);
    use crate::testdata::builders::RequestEncoder;
    assert_eq!(metadata_cancel, metadata_expected.encode_request());

    let event_cancel = WshEventData::cancel_message(0, Some(request_id), None)
        .unwrap()
        .expect("type has a cancel");
    let event_expected = cancel_wsh_event_data_request().request_id(request_id);
    assert_eq!(event_cancel, event_expected.encode_request());
}

#[test]
fn wsh_metadata_decode_table() {
    use crate::subscriptions::DecoderContext;
    use crate::wsh::common::test_tables::WSH_METADATA_DECODE_TESTS;

    for test_case in WSH_METADATA_DECODE_TESTS {
        let message = test_case.metadata_message();
        let result = OneShot::<WshMetadataRequest>::decode(&DecoderContext::default(), &message).map(OneShot::into_inner);

        assert!(result.is_ok(), "Test '{}' failed: {:?}", test_case.name, result.err());
        assert_eq!(result.unwrap().data_json, test_case.data_json, "Test '{}' json mismatch", test_case.name);
    }
}

#[test]
fn wsh_event_data_decode_table() {
    use crate::subscriptions::DecoderContext;
    use crate::wsh::common::test_tables::WSH_EVENT_DATA_DECODE_TESTS;

    for test_case in WSH_EVENT_DATA_DECODE_TESTS {
        let message = test_case.event_data_message();
        let result = WshEventData::decode(&DecoderContext::default(), &message);

        assert!(result.is_ok(), "Test '{}' failed: {:?}", test_case.name, result.err());
        assert_eq!(result.unwrap().data_json, test_case.data_json, "Test '{}' json mismatch", test_case.name);
    }
}

#[test]
fn wsh_event_data_by_filter_sends_date_range() {
    let message_bus = Arc::new(MessageBusStub::default());
    let client = Client::stubbed(message_bus.clone(), crate::server_versions::WSH_EVENT_DATA_FILTERS_DATE);

    let _subscription = client
        .wsh_event_data_by_filter(test_data::TEST_FILTER)
        .starting(time::macros::date!(2024 - 01 - 01))
        .ending(time::macros::date!(2024 - 03 - 31))
        .subscribe()
        .expect("filter request failed");

    assert_request(
        &message_bus,
        0,
        &wsh_event_data_request()
            .request_id(TEST_REQ_ID_FIRST)
            .filter(Some(test_data::TEST_FILTER))
            .start_date(Some(time::macros::date!(2024 - 01 - 01)))
            .end_date(Some(time::macros::date!(2024 - 03 - 31))),
    );
}

/// `fetch` on a filter request sends the filter and returns TWS's first answer, as the contract
/// form does. That answer ends the request, so only the request is written: no cancel follows.
#[test]
fn wsh_event_data_by_filter_fetch_returns_first_answer() {
    let event = |data| {
        proto_response(
            IncomingMessages::WshEventData,
            wsh_event_data_response().request_id(TEST_REQ_ID_FIRST).data_json(data).encode_proto(),
        )
    };
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![
        event(json_responses::EVENT_DATA_EARNINGS),
        event(json_responses::EVENT_DATA_DIVIDEND),
    ]));
    let client = Client::stubbed(message_bus.clone(), crate::server_versions::WSH_EVENT_DATA_FILTERS_DATE);

    let events = client
        .wsh_event_data_by_filter(test_data::TEST_FILTER)
        .limit(50)
        .fetch()
        .expect("filter fetch failed");

    assert_eq!(events.data_json, json_responses::EVENT_DATA_EARNINGS, "the first answer");
    assert_request(
        &message_bus,
        0,
        &wsh_event_data_request()
            .request_id(TEST_REQ_ID_FIRST)
            .filter(Some(test_data::TEST_FILTER))
            .limit(Some(50)),
    );
    assert_eq!(message_bus.request_messages().len(), 1, "no cancel after the answer");
}

/// A TWS error on a filter `fetch`, such as 10276 on an account without WSH, is `Error::Notice`.
#[test]
fn wsh_event_data_by_filter_fetch_tws_error_is_notice() {
    use crate::common::test_utils::helpers::proto_error_response;

    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![proto_error_response(
        TEST_REQ_ID_FIRST,
        10276,
        "News feed is not allowed.",
    )]));
    let client = Client::stubbed(message_bus, crate::server_versions::WSH_EVENT_DATA_FILTERS_DATE);

    let result = client.wsh_event_data_by_filter(test_data::TEST_FILTER).fetch();

    assert!(matches!(result, Err(Error::Notice(ref notice)) if notice.code == 10276), "got {result:?}");
}
