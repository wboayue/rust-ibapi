use std::cell::Cell;
use std::sync::Arc;

use crate::common::test_utils::helpers::{proto_error_response, proto_response, TEST_REQ_ID_FIRST};
use crate::contracts::Contract;
use crate::market_data::historical::HistoricalDataFrame;
use crate::market_data::realtime::Bar;
use crate::messages::IncomingMessages;
use crate::server_versions;
use crate::stubs::MessageBusStub;
use crate::subscriptions::{Gap, SubscriptionItem};
use crate::testdata::builders::market_data::realtime_bar_tick;
use crate::testdata::builders::ResponseProtoEncoder;
use crate::Error;

/// `open` call index, and the error it fails with before sending.
type OpenFailure = (usize, fn() -> Error);

struct Case {
    name: &'static str,
    /// Requests whose subscription gets a `ConnectionReset` instead of bars.
    resets: usize,
    open_fails: &'static [OpenFailure],
    reconnect_fails: bool,
    /// TWS error code sent on the first request after its bars.
    stream_error: Option<i32>,
    expected: &'static [&'static str],
    open_calls: usize,
}

const CASES: &[Case] = &[
    Case {
        name: "streams items, no gap on the first open",
        resets: 0,
        open_fails: &[],
        reconnect_fails: false,
        stream_error: None,
        expected: &["bar", "bar"],
        open_calls: 1,
    },
    Case {
        name: "resubscribes after a reset, gap first",
        resets: 1,
        open_fails: &[],
        reconnect_fails: false,
        stream_error: None,
        expected: &["gap", "bar", "bar"],
        open_calls: 2,
    },
    Case {
        name: "lost again while reopening, still one gap",
        resets: 1,
        open_fails: &[(1, || Error::ConnectionReset)],
        reconnect_fails: false,
        stream_error: None,
        expected: &["gap", "bar", "bar"],
        open_calls: 3,
    },
    Case {
        name: "first open lost, retried without a gap",
        resets: 0,
        open_fails: &[(0, || Error::ConnectionReset)],
        reconnect_fails: false,
        stream_error: None,
        expected: &["bar", "bar"],
        open_calls: 2,
    },
    Case {
        name: "other open error ends the stream",
        resets: 0,
        open_fails: &[(0, || Error::AlreadySubscribed)],
        reconnect_fails: false,
        stream_error: None,
        expected: &["AlreadySubscribed"],
        open_calls: 1,
    },
    Case {
        name: "reconnect gave up: its error ends the stream",
        resets: 1,
        open_fails: &[],
        reconnect_fails: true,
        stream_error: None,
        expected: &["ConnectionFailed"],
        open_calls: 1,
    },
    Case {
        name: "reconnect gave up while reopening: its error ends the stream",
        resets: 0,
        open_fails: &[(0, || Error::ConnectionReset)],
        reconnect_fails: true,
        stream_error: None,
        expected: &["ConnectionFailed"],
        open_calls: 1,
    },
    Case {
        name: "other stream error ends the stream, no resubscribe",
        resets: 0,
        open_fails: &[],
        reconnect_fails: false,
        stream_error: Some(420),
        expected: &["bar", "bar", "error 420"],
        open_calls: 1,
    },
];

fn bus(case: &Case) -> Arc<MessageBusStub> {
    let bar = |time| proto_response(IncomingMessages::RealTimeBars, realtime_bar_tick().time(time).encode_proto());
    let mut responses = vec![bar(1678323335), bar(1678323340)];
    if let Some(code) = case.stream_error {
        responses.push(proto_error_response(TEST_REQ_ID_FIRST, code, "Invalid Real-time Query"));
    }
    let mut stub = MessageBusStub::with_ordered_responses(responses).with_connection_resets(case.resets);
    if case.reconnect_fails {
        stub = stub.with_failed_reconnect();
    }
    Arc::new(stub)
}

/// The scripted failure for `open` call `call`, if any.
fn open_failure(case: &Case, call: usize) -> Option<Error> {
    case.open_fails.iter().find(|(i, _)| *i == call).map(|(_, error)| error())
}

fn label(item: Result<SubscriptionItem<Bar>, Error>) -> String {
    match item {
        Ok(SubscriptionItem::Data(_)) => "bar".into(),
        Ok(SubscriptionItem::Gap(Gap::Reconnected)) => "gap".into(),
        Ok(SubscriptionItem::Gap(gap)) => format!("gap {gap}"),
        Ok(SubscriptionItem::Notice(n)) => format!("notice {n}"),
        Err(Error::Notice(n)) => format!("error {}", n.code),
        Err(e) => format!("{e:?}"),
    }
}

#[cfg(feature = "sync")]
#[test]
fn resubscribing_sync() {
    use crate::client::sync::Client;

    for case in CASES {
        let bus = bus(case);
        let client = Client::stubbed(bus.clone(), server_versions::SIZE_RULES);
        let contract = Contract::stock("AAPL").build();
        let calls = Cell::new(0);

        let open = || {
            let call = calls.replace(calls.get() + 1);
            match open_failure(case, call) {
                Some(error) => Err(error),
                None => client.realtime_bars(&contract).subscribe(),
            }
        };
        let labels: Vec<String> = client.resubscribing(open).map(label).collect();

        assert_eq!(labels, case.expected, "{}", case.name);
        assert_eq!(calls.get(), case.open_calls, "{}: open calls", case.name);
    }
}

#[cfg(feature = "async")]
#[tokio::test]
async fn resubscribing_async() {
    use crate::client::r#async::Client;
    use futures::StreamExt;

    for case in CASES {
        let bus = bus(case);
        let client = Client::stubbed(bus.clone(), server_versions::SIZE_RULES);
        let contract = Contract::stock("AAPL").build();
        let calls = Cell::new(0);

        let open = || {
            let call = calls.replace(calls.get() + 1);
            let failure = open_failure(case, call);
            let (client, contract) = (&client, &contract);
            async move {
                match failure {
                    Some(error) => Err(error),
                    None => client.realtime_bars(contract).subscribe().await,
                }
            }
        };
        let labels: Vec<String> = client.resubscribing(open).map(label).collect().await;

        assert_eq!(labels, case.expected, "{}", case.name);
        assert_eq!(calls.get(), case.open_calls, "{}: open calls", case.name);
    }
}

/// `historical_data(..).subscribe()` through `resubscribing`: `resets` cut the
/// first requests before any frame.
struct HistoricalCase {
    name: &'static str,
    resets: usize,
    expected: &'static [&'static str],
    requests: usize,
}

const HISTORICAL_CASES: &[HistoricalCase] = &[
    HistoricalCase {
        name: "ends after End, though the channel stays open",
        resets: 0,
        expected: &["bars", "end"],
        requests: 1,
    },
    HistoricalCase {
        name: "cut before End: the whole request again",
        resets: 1,
        expected: &["gap", "bars", "end"],
        requests: 2,
    },
];

fn historical_bus(case: &HistoricalCase) -> Arc<MessageBusStub> {
    use crate::testdata::builders::market_data::{historical_data_bar, historical_data_end_response, historical_data_response};
    let responses = vec![
        proto_response(
            IncomingMessages::HistoricalData,
            historical_data_response()
                .bar(historical_data_bar(1_678_886_400).ohlc(1.0, 2.0, 0.5, 1.5))
                .encode_proto(),
        ),
        proto_response(
            IncomingMessages::HistoricalDataEnd,
            historical_data_end_response()
                .start_date_str("20230315 09:30:00 UTC")
                .end_date_str("20230315 10:30:00 UTC")
                .encode_proto(),
        ),
    ];
    // Open channels, as in production: without the snapshot check the
    // reader would wait after End instead of ending.
    Arc::new(
        MessageBusStub::with_ordered_responses(responses)
            .with_connection_resets(case.resets)
            .keeping_channels_open(),
    )
}

fn historical_label(item: Result<SubscriptionItem<HistoricalDataFrame>, Error>) -> String {
    match item {
        Ok(SubscriptionItem::Data(HistoricalDataFrame::Bars(_))) => "bars".into(),
        Ok(SubscriptionItem::Data(HistoricalDataFrame::End { .. })) => "end".into(),
        Ok(SubscriptionItem::Data(HistoricalDataFrame::Update(bar))) => format!("update {}", bar.close),
        other => label_notice_or_error(other),
    }
}

fn label_notice_or_error<T>(item: Result<SubscriptionItem<T>, Error>) -> String {
    match item {
        Ok(SubscriptionItem::Data(_)) => "data".into(),
        Ok(SubscriptionItem::Gap(Gap::Reconnected)) => "gap".into(),
        Ok(SubscriptionItem::Gap(gap)) => format!("gap {gap}"),
        Ok(SubscriptionItem::Notice(n)) => format!("notice {n}"),
        Err(Error::Notice(n)) => format!("error {}", n.code),
        Err(e) => format!("{e:?}"),
    }
}

/// Requests sent match the case, and a request read through `End` is not
/// cancelled. Cancels are checked only without resets: the sync stub's
/// `wait_connected` starts no new session, so the request the reset killed
/// still looks live to its drop.
fn assert_historical_requests(bus: &MessageBusStub, case: &HistoricalCase) {
    use crate::common::test_utils::helpers::count_proto_msgs;
    use crate::messages::OutgoingMessages;
    let messages = bus.request_messages();
    let requests = count_proto_msgs(&messages, OutgoingMessages::RequestHistoricalData);
    assert_eq!(requests, case.requests, "{}: requests", case.name);
    if case.resets == 0 {
        let cancels = count_proto_msgs(&messages, OutgoingMessages::CancelHistoricalData);
        assert_eq!(cancels, 0, "{}: no cancel after End", case.name);
    }
}

#[cfg(feature = "sync")]
#[test]
fn resubscribing_historical_subscribe_sync() {
    use crate::client::sync::Client;
    use crate::market_data::historical::{BarSize, ToDuration};
    use std::sync::mpsc;
    use std::time::Duration;

    for case in HISTORICAL_CASES {
        let bus = historical_bus(case);
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        // On a thread, so a reader stuck after End fails the test instead of hanging it.
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let contract = Contract::stock("AAPL").build();
            let open = || client.historical_data(&contract, BarSize::Hour).duration(1.days()).subscribe();
            let labels: Vec<String> = client.resubscribing(open).map(historical_label).collect();
            let _ = tx.send(labels);
        });
        let labels = rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap_or_else(|_| panic!("{}: did not end", case.name));

        assert_eq!(labels, case.expected, "{}", case.name);
        assert_historical_requests(&bus, case);
    }
}

#[cfg(feature = "async")]
#[tokio::test]
async fn resubscribing_historical_subscribe_async() {
    use crate::client::r#async::Client;
    use crate::market_data::historical::{BarSize, ToDuration};
    use futures::StreamExt;
    use std::time::Duration;

    for case in HISTORICAL_CASES {
        let bus = historical_bus(case);
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::stock("AAPL").build();

        let open = || client.historical_data(&contract, BarSize::Hour).duration(1.days()).subscribe();
        let labels = tokio::time::timeout(
            Duration::from_secs(5),
            client.resubscribing(open).map(historical_label).collect::<Vec<_>>(),
        )
        .await
        .unwrap_or_else(|_| panic!("{}: did not end", case.name));

        assert_eq!(labels, case.expected, "{}", case.name);
        assert_historical_requests(&bus, case);
    }
}

// ---- 10182: TWS ends a keep-up-to-date request when its HMDS farm breaks ----
//
// Through the real dispatcher over `MemoryStream`: the order between the
// request's 10182 and the unrouted farm notices is the dispatcher's.

mod farm_loss {
    use crate::common::test_utils::helpers::{binary_proto, captured_frames, count_proto_msgs, error_frame, TEST_REQ_ID_FIRST};
    use crate::messages::{IncomingMessages, OutgoingMessages};
    use crate::testdata::builders::market_data::{
        historical_data_bar, historical_data_end_response, historical_data_response, historical_data_update_response,
    };
    use crate::testdata::builders::ResponseProtoEncoder;

    pub(super) const FIRST: i32 = TEST_REQ_ID_FIRST;
    pub(super) const SECOND: i32 = TEST_REQ_ID_FIRST + 1;

    pub(super) fn bars(request_id: i32) -> Vec<Vec<u8>> {
        let mut bars = historical_data_response().bar(historical_data_bar(1_678_886_400).ohlc(1.0, 2.0, 0.5, 1.5));
        bars.request_id = request_id;
        let mut end = historical_data_end_response();
        end.request_id = request_id;
        vec![
            binary_proto(IncomingMessages::HistoricalData as i32, &bars.to_proto()),
            binary_proto(IncomingMessages::HistoricalDataEnd as i32, &end.to_proto()),
        ]
    }

    pub(super) fn ended(request_id: i32) -> Vec<u8> {
        error_frame(request_id, 10182, "Failed to request live updates (disconnected).")
    }

    pub(super) fn hmds_broken() -> Vec<u8> {
        error_frame(-1, 2105, "HMDS data farm connection is broken:cashhmds")
    }

    pub(super) fn hmds_ok() -> Vec<u8> {
        error_frame(-1, 2106, "HMDS data farm connection is OK:cashhmds")
    }

    pub(super) fn restored() -> Vec<u8> {
        error_frame(
            -1,
            1102,
            "Connectivity between IBKR and Trader Workstation has been restored - data maintained.",
        )
    }

    pub(super) fn cashfarm_ok() -> Vec<u8> {
        error_frame(-1, 2104, "Market data farm connection is OK:cashfarm")
    }

    pub(super) fn queue_interruption(mut push: impl FnMut(Vec<u8>)) {
        for frame in [hmds_broken(), update(1.25), update(1.75), ended(FIRST), hmds_ok()] {
            push(frame);
        }
    }

    pub(super) fn update(close: f64) -> Vec<u8> {
        let update = historical_data_update_response().bar(historical_data_bar(1_678_886_400).ohlc(1.0, 2.0, 0.5, close));
        binary_proto(IncomingMessages::HistoricalDataUpdate as i32, &update.to_proto())
    }

    pub(super) fn assert_farm_notice(event: Option<crate::notices::NoticeEvent>, code: i32) {
        use crate::notices::NoticeEvent;
        match event {
            Some(NoticeEvent::Notice(notice)) => assert_eq!(notice.code, code),
            other => panic!("expected farm notice {code}, got {other:?}"),
        }
    }

    pub(super) fn assert_reported_interruption(item: crate::subscriptions::ResubscriptionItem<super::HistoricalDataFrame>) {
        use crate::messages::Notice;
        use crate::subscriptions::ResubscriptionItem;

        assert_eq!(
            item,
            ResubscriptionItem::Interrupted {
                notice: Notice {
                    request_id: Some(FIRST),
                    code: 10182,
                    message: "Failed to request live updates (disconnected).".into(),
                    error_time: None,
                    advanced_order_reject_json: None,
                },
                session: 0,
            }
        );
    }

    pub(super) fn assert_reopened_gap(item: crate::subscriptions::ResubscriptionItem<super::HistoricalDataFrame>) {
        use crate::subscriptions::{Gap, ResubscriptionItem, SubscriptionItem};
        assert_eq!(item, ResubscriptionItem::Item(SubscriptionItem::Gap(Gap::LiveUpdatesLost)));
    }

    pub(super) fn assert_buffered_update(item: crate::subscriptions::ResubscriptionItem<super::HistoricalDataFrame>, close: f64) {
        use crate::subscriptions::{ResubscriptionItem, SubscriptionItem};
        let ResubscriptionItem::Item(SubscriptionItem::Data(super::HistoricalDataFrame::Update(bar))) = item else {
            panic!("expected buffered update, got {item:?}");
        };
        assert_eq!(bar.close, close);
    }

    pub(super) fn assert_reopened_bars(item: crate::subscriptions::ResubscriptionItem<super::HistoricalDataFrame>) {
        use crate::subscriptions::{ResubscriptionItem, SubscriptionItem};
        let ResubscriptionItem::Item(SubscriptionItem::Data(super::HistoricalDataFrame::Bars(bars))) = item else {
            panic!("expected reopened bars, got {item:?}");
        };
        assert_eq!(bars.len(), 1);
        assert_eq!(bars[0].close, 1.5);
    }

    pub(super) fn count(captured: &[u8], message: OutgoingMessages) -> usize {
        let frames: Vec<Vec<u8>> = captured_frames(captured).into_iter().map(<[u8]>::to_vec).collect();
        count_proto_msgs(&frames, message)
    }

    pub(super) struct Case {
        pub name: &'static str,
        /// Dispatched before the wrapper reads past the `End`.
        pub with_ended: fn() -> Vec<Vec<u8>>,
        /// Pushed once the wrapper is seen waiting; empty when it should not wait.
        pub recovery: fn() -> Vec<Vec<u8>>,
    }

    pub(super) const CASES: &[Case] = &[
        Case {
            name: "farm back before the 10182 is read: reopens at once",
            with_ended: || vec![hmds_broken(), ended(FIRST), hmds_ok()],
            recovery: Vec::new,
        },
        Case {
            name: "waits for the farm's OK; another farm's OK does not end the wait",
            with_ended: || vec![hmds_broken(), ended(FIRST), cashfarm_ok()],
            recovery: || vec![hmds_ok()],
        },
        Case {
            name: "waits for the 1102",
            with_ended: || vec![hmds_broken(), ended(FIRST)],
            recovery: || vec![restored()],
        },
    ];
}

#[cfg(feature = "sync")]
#[test]
fn resubscribing_reopens_after_10182_once_tws_reports_recovery_sync() {
    use crate::client::sync::Client;
    use crate::connection::sync::Connection;
    use crate::market_data::historical::{BarSize, ToDuration};
    use crate::messages::OutgoingMessages;
    use crate::notices::NoticeEvent;
    use crate::transport::sync::{MemoryStream, TcpMessageBus};
    use farm_loss::*;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    const WAIT: Duration = Duration::from_secs(5);
    const QUIET: Duration = Duration::from_millis(300);

    fn wait_for(stream: &MemoryStream, requests: usize) {
        let deadline = Instant::now() + WAIT;
        while count(&stream.captured(), OutgoingMessages::RequestHistoricalData) < requests {
            assert!(Instant::now() < deadline, "no request {requests}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    for case in CASES {
        let stream = MemoryStream::default();
        let connection = Connection::stubbed(stream.clone(), 100);
        connection.set_server_version_for_test(server_versions::PROTOBUF_REST_MESSAGES_3);
        let bus = Arc::new(TcpMessageBus::new(connection));
        bus.process_messages().unwrap();
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_REST_MESSAGES_3);
        // The test's own view of the unrouted notices, to know when one was dispatched.
        let notices = client.notice_stream();

        // One item per `go`, so the test decides when the wrapper reads.
        let (go, go_rx) = mpsc::channel::<()>();
        let (items_tx, items) = mpsc::channel();
        let consumer = std::thread::spawn(move || {
            let contract = Contract::crypto("BTC").build();
            let mut stream = client.resubscribing(|| {
                client
                    .historical_data(&contract, BarSize::Min)
                    .duration(1.days())
                    .subscribe_with_updates()
            });
            for () in go_rx {
                let _ = items_tx.send(stream.next().map(historical_label));
            }
        });
        let next = || {
            go.send(()).unwrap();
            items.recv_timeout(WAIT).unwrap_or_else(|_| panic!("{}: no item", case.name))
        };

        // The first read opens the request; its bars can be routed once it is out.
        go.send(()).unwrap();
        wait_for(&stream, 1);
        for frame in bars(FIRST) {
            stream.push_inbound(frame);
        }
        let first = items.recv_timeout(WAIT).unwrap_or_else(|_| panic!("{}: no item", case.name));
        assert_eq!(first.as_deref(), Some("bars"), "{}", case.name);
        assert_eq!(next().as_deref(), Some("end"), "{}", case.name);

        let with_ended = (case.with_ended)();
        let unrouted = with_ended.len() - 1;
        for close in [1.25, 1.75] {
            stream.push_inbound(update(close));
        }
        for frame in with_ended {
            stream.push_inbound(frame);
        }
        // Every unrouted notice is dispatched once the test's own notice stream has them all.
        let deadline = Instant::now() + WAIT;
        let mut seen = 0;
        while seen < unrouted {
            match notices.next_timeout(deadline.saturating_duration_since(Instant::now())) {
                Some(NoticeEvent::Notice(_)) => seen += 1,
                Some(_) => {}
                None => panic!("{}: notices not dispatched", case.name),
            }
        }
        assert_eq!(next().as_deref(), Some("update 1.25"), "{}", case.name);
        assert_eq!(next().as_deref(), Some("update 1.75"), "{}", case.name);

        // The 10182 is not an item: the next one is the gap, once the request is reopened.
        let recovery = (case.recovery)();
        go.send(()).unwrap();
        if !recovery.is_empty() {
            std::thread::sleep(QUIET);
            assert!(items.try_recv().is_err(), "{}: an item before TWS reported a recovery", case.name);
            let requests = count(&stream.captured(), OutgoingMessages::RequestHistoricalData);
            assert_eq!(requests, 1, "{}: reopened before TWS reported a recovery", case.name);
            for frame in recovery {
                stream.push_inbound(frame);
            }
        }
        let gap = items.recv_timeout(WAIT).unwrap_or_else(|_| panic!("{}: no gap after reopen", case.name));
        assert_eq!(gap, Some(format!("gap {}", Gap::LiveUpdatesLost)), "{}", case.name);
        assert_eq!(count(&stream.captured(), OutgoingMessages::RequestHistoricalData), 2, "{}", case.name);
        for frame in bars(SECOND) {
            stream.push_inbound(frame);
        }
        assert_eq!(next().as_deref(), Some("bars"), "{}", case.name);
        assert_eq!(
            count(&stream.captured(), OutgoingMessages::CancelHistoricalData),
            1,
            "{}: the ended request is still cancelled",
            case.name
        );

        drop(go);
        consumer.join().unwrap();
    }
}

#[cfg(feature = "async")]
#[tokio::test]
async fn resubscribing_reopens_after_10182_once_tws_reports_recovery_async() {
    use crate::client::r#async::Client;
    use crate::connection::r#async::AsyncConnection;
    use crate::market_data::historical::{BarSize, ToDuration};
    use crate::messages::OutgoingMessages;
    use crate::notices::NoticeEvent;
    use crate::transport::r#async::{AsyncTcpMessageBus, MemoryStream};
    use farm_loss::*;
    use futures::StreamExt;
    use std::time::Duration;

    const WAIT: Duration = Duration::from_secs(5);
    const QUIET: Duration = Duration::from_millis(300);

    async fn wait_for(stream: &MemoryStream, requests: usize) {
        tokio::time::timeout(WAIT, async {
            while count(&stream.captured(), OutgoingMessages::RequestHistoricalData) < requests {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("no request {requests}"));
    }

    for case in CASES {
        let stream = MemoryStream::default();
        let connection = AsyncConnection::stubbed(stream.clone(), 100);
        connection.set_server_version_for_test(server_versions::PROTOBUF_REST_MESSAGES_3);
        let bus = Arc::new(AsyncTcpMessageBus::new(connection));
        bus.clone().process_messages().unwrap();
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_REST_MESSAGES_3);
        // The test's own view of the unrouted notices, to know when one was dispatched.
        let mut notices = client.notice_stream();
        let contract = Contract::crypto("BTC").build();
        let mut items = std::pin::pin!(client
            .resubscribing(|| client
                .historical_data(&contract, BarSize::Min)
                .duration(1.days())
                .subscribe_with_updates())
            .map(historical_label));

        let first = tokio::spawn({
            let stream = stream.clone();
            async move {
                wait_for(&stream, 1).await;
                for frame in bars(FIRST) {
                    stream.push_inbound(frame);
                }
            }
        });
        let next = |item: Option<String>| item.unwrap_or_else(|| panic!("{}: stream ended", case.name));
        assert_eq!(next(tokio::time::timeout(WAIT, items.next()).await.unwrap()), "bars", "{}", case.name);
        first.await.unwrap();
        assert_eq!(next(tokio::time::timeout(WAIT, items.next()).await.unwrap()), "end", "{}", case.name);

        let with_ended = (case.with_ended)();
        let unrouted = with_ended.len() - 1;
        for close in [1.25, 1.75] {
            stream.push_inbound(update(close));
        }
        for frame in with_ended {
            stream.push_inbound(frame);
        }
        // Every unrouted notice is dispatched once the test's own notice stream has them all.
        let mut seen = 0;
        while seen < unrouted {
            match tokio::time::timeout(WAIT, notices.next()).await.expect("notices not dispatched") {
                Some(NoticeEvent::Notice(_)) => seen += 1,
                Some(_) => {}
                None => panic!("{}: notice stream ended", case.name),
            }
        }
        for expected in ["update 1.25", "update 1.75"] {
            assert_eq!(next(tokio::time::timeout(WAIT, items.next()).await.unwrap()), expected, "{}", case.name);
        }

        // The 10182 is not an item: the next one is the gap, once the request is reopened.
        let recovery = (case.recovery)();
        if !recovery.is_empty() {
            assert!(
                tokio::time::timeout(QUIET, items.next()).await.is_err(),
                "{}: an item before TWS reported a recovery",
                case.name
            );
            let requests = count(&stream.captured(), OutgoingMessages::RequestHistoricalData);
            assert_eq!(requests, 1, "{}: reopened before TWS reported a recovery", case.name);
            for frame in recovery {
                stream.push_inbound(frame);
            }
        }
        let gap = next(tokio::time::timeout(WAIT, items.next()).await.unwrap());
        assert_eq!(gap, format!("gap {}", Gap::LiveUpdatesLost), "{}", case.name);
        assert_eq!(count(&stream.captured(), OutgoingMessages::RequestHistoricalData), 2, "{}", case.name);
        for frame in bars(SECOND) {
            stream.push_inbound(frame);
        }
        assert_eq!(next(tokio::time::timeout(WAIT, items.next()).await.unwrap()), "bars", "{}", case.name);
        assert_eq!(
            count(&stream.captured(), OutgoingMessages::CancelHistoricalData),
            1,
            "{}: the ended request is still cancelled",
            case.name
        );
    }
}

#[cfg(feature = "sync")]
#[test]
fn resubscribing_reports_queued_interruption_sync() {
    use crate::client::sync::Client;
    use crate::connection::sync::Connection;
    use crate::market_data::historical::{BarSize, ToDuration};
    use crate::transport::sync::{MemoryStream, TcpMessageBus};
    use farm_loss::*;
    use std::time::Duration;

    const WAIT: Duration = Duration::from_secs(5);

    let wire = MemoryStream::default();
    let connection = Connection::stubbed(wire.clone(), 100);
    connection.set_server_version_for_test(server_versions::PROTOBUF_REST_MESSAGES_3);
    let bus = Arc::new(TcpMessageBus::new(connection));
    bus.process_messages().unwrap();
    let client = Client::stubbed(bus, server_versions::PROTOBUF_REST_MESSAGES_3);
    let (results, received) = std::sync::mpsc::channel();

    let consumer = std::thread::spawn(move || {
        let contract = Contract::crypto("BTC").build();
        let mut fence = Some(client.notice_stream());
        let items = client.resubscribing_with_interruptions(|| {
            let subscription = client
                .historical_data(&contract, BarSize::Min)
                .duration(1.days())
                .subscribe_with_updates()?;
            if let Some(notices) = fence.take() {
                queue_interruption(|frame| wire.push_inbound(frame));
                assert_farm_notice(notices.next_timeout(WAIT), 2105);
                assert_farm_notice(notices.next_timeout(WAIT), 2106);
            } else {
                for frame in bars(SECOND) {
                    wire.push_inbound(frame);
                }
            }
            Ok(subscription)
        });
        for item in items.take(5) {
            results.send(item).unwrap();
        }
    });

    assert_reported_interruption(received.recv_timeout(WAIT).unwrap().unwrap());
    assert_buffered_update(received.recv_timeout(WAIT).unwrap().unwrap(), 1.25);
    assert_buffered_update(received.recv_timeout(WAIT).unwrap().unwrap(), 1.75);
    assert_reopened_gap(received.recv_timeout(WAIT).unwrap().unwrap());
    assert_reopened_bars(received.recv_timeout(WAIT).unwrap().unwrap());
    consumer.join().unwrap();
}

#[cfg(feature = "async")]
#[tokio::test]
async fn resubscribing_reports_queued_interruption_async() {
    use crate::client::r#async::Client;
    use crate::connection::r#async::AsyncConnection;
    use crate::market_data::historical::{BarSize, ToDuration};
    use crate::transport::r#async::{AsyncTcpMessageBus, MemoryStream};
    use farm_loss::*;
    use futures::StreamExt;
    use std::time::Duration;

    let wire = MemoryStream::default();
    let connection = AsyncConnection::stubbed(wire.clone(), 100);
    connection.set_server_version_for_test(server_versions::PROTOBUF_REST_MESSAGES_3);
    let bus = Arc::new(AsyncTcpMessageBus::new(connection));
    bus.clone().process_messages().unwrap();
    let client = Client::stubbed(bus, server_versions::PROTOBUF_REST_MESSAGES_3);
    let contract = Contract::crypto("BTC").build();
    let mut fence = Some(client.notice_stream());
    let mut items = std::pin::pin!(client.resubscribing_with_interruptions(|| {
        let fence = fence.take();
        let (client, contract, wire) = (&client, &contract, &wire);
        async move {
            let subscription = client
                .historical_data(contract, BarSize::Min)
                .duration(1.days())
                .subscribe_with_updates()
                .await?;
            if let Some(mut notices) = fence {
                queue_interruption(|frame| wire.push_inbound(frame));
                assert_farm_notice(notices.next().await, 2105);
                assert_farm_notice(notices.next().await, 2106);
            } else {
                for frame in bars(SECOND) {
                    wire.push_inbound(frame);
                }
            }
            Ok(subscription)
        }
    }));

    tokio::time::timeout(Duration::from_secs(5), async {
        assert_reported_interruption(items.next().await.unwrap().unwrap());
        assert_buffered_update(items.next().await.unwrap().unwrap(), 1.25);
        assert_buffered_update(items.next().await.unwrap().unwrap(), 1.75);
        assert_reopened_gap(items.next().await.unwrap().unwrap());
        assert_reopened_bars(items.next().await.unwrap().unwrap());
    })
    .await
    .unwrap();
}

/// The decisions the sync and async drivers share, step by step. The driver
/// tests above run them through the dispatcher; these name each one.
mod steps {
    use crate::common::test_utils::helpers::test_notice;
    use crate::subscriptions::farm_recovery::{FarmRecovery, Recovery};
    use crate::subscriptions::resubscribe::{notices_ended, opened, waited, Reading, State, Step};
    use crate::subscriptions::{Gap, ResubscriptionItem, SubscriptionItem};
    use crate::transport::link_state::LinkMachine;
    use crate::Error;

    type TestStep = Step<&'static str, u32>;

    fn state(state: State<&'static str, u32>) -> String {
        match state {
            State::Opening { gap } => format!("Opening {gap:?}"),
            State::Reading(reading) if reading.watch.is_some() => format!("Reading {}, watching farms", reading.subscription),
            State::Reading(reading) => format!("Reading {}", reading.subscription),
            State::Waiting(_) => "Waiting".to_string(),
            State::Done => "Done".to_string(),
        }
    }

    fn item(item: Result<ResubscriptionItem<u32>, Error>) -> String {
        match item {
            Ok(ResubscriptionItem::Item(SubscriptionItem::Data(data))) => format!("data {data}"),
            Ok(ResubscriptionItem::Item(SubscriptionItem::Notice(notice))) => format!("notice {}", notice.code),
            Ok(ResubscriptionItem::Item(SubscriptionItem::Gap(gap))) => format!("gap {gap:?}"),
            Ok(ResubscriptionItem::Interrupted { notice, session }) => format!("interruption {} on session {session}", notice.code),
            Err(Error::Notice(notice)) => format!("error {}", notice.code),
            Err(e) => format!("error {e:?}"),
        }
    }

    fn shown(step: TestStep) -> String {
        match step {
            Step::Continue(next) => format!("continue in {}", state(next)),
            Step::Yield(yielded, next) => format!("yield {}, then {}", item(yielded), state(next)),
            Step::WaitConnected(next) => format!("wait for the reconnect, then {}", state(next)),
        }
    }

    fn watch() -> Option<FarmRecovery> {
        Some(FarmRecovery::opened(&LinkMachine::new(std::time::Instant::now()).state))
    }

    fn ended_by_farm_loss() -> Error {
        Error::Notice(test_notice(10182, "Failed to request live updates (disconnected)."))
    }

    fn rejected() -> Error {
        Error::Notice(test_notice(200, "No security definition has been found for the request"))
    }

    fn read(
        next: Option<Result<SubscriptionItem<u32>, Error>>,
        subscription: &'static str,
        watch: Option<FarmRecovery>,
        snapshot_ended: bool,
        session: u64,
    ) -> TestStep {
        let reading = Reading {
            subscription,
            watch,
            interruption_reported: false,
            buffered: None,
        };
        super::super::read(next, reading, snapshot_ended, session, |_| None)
    }

    struct Case {
        name: &'static str,
        step: fn() -> TestStep,
        expected: &'static str,
    }

    fn run(cases: &[Case]) {
        for case in cases {
            assert_eq!(shown((case.step)()), case.expected, "{}", case.name);
        }
    }

    #[test]
    fn after_open() {
        run(&[
            Case {
                name: "first open",
                step: || opened(Ok("sub"), None, None),
                expected: "continue in Reading sub",
            },
            Case {
                name: "a type TWS ends with 10182 is read with a farm watch",
                step: || opened(Ok("sub"), None, watch()),
                expected: "continue in Reading sub, watching farms",
            },
            Case {
                name: "a reopen yields its gap before the first item",
                step: || opened(Ok("sub"), Some(Gap::Reconnected), None),
                expected: "yield gap Reconnected, then Reading sub",
            },
            Case {
                name: "connection lost before the request went out: open again, keeping the gap",
                step: || opened(Err(Error::ConnectionReset), Some(Gap::LiveUpdatesLost), watch()),
                expected: "wait for the reconnect, then Opening Some(LiveUpdatesLost)",
            },
            Case {
                name: "refused: yield the error and end",
                step: || opened(Err(rejected()), None, watch()),
                expected: "yield error 200, then Done",
            },
        ]);
    }

    #[test]
    fn after_read() {
        run(&[
            Case {
                name: "an item: read on",
                step: || read(Some(Ok(SubscriptionItem::Data(1))), "sub", watch(), false, 7),
                expected: "yield data 1, then Reading sub, watching farms",
            },
            Case {
                name: "a finished snapshot's last item ends the stream",
                step: || read(Some(Ok(SubscriptionItem::Data(1))), "sub", None, true, 7),
                expected: "yield data 1, then Done",
            },
            Case {
                name: "a notice is passed on",
                step: || read(Some(Ok(SubscriptionItem::Notice(test_notice(2104, "")))), "sub", None, false, 7),
                expected: "yield notice 2104, then Reading sub",
            },
            Case {
                name: "connection lost: reopen after the reconnect, behind Gap::Reconnected",
                step: || read(Some(Err(Error::ConnectionReset)), "sub", watch(), false, 7),
                expected: "wait for the reconnect, then Opening Some(Reconnected)",
            },
            Case {
                name: "10182 on a watched request: wait for TWS to report recovery",
                step: || read(Some(Err(ended_by_farm_loss())), "sub", watch(), false, 7),
                expected: "yield interruption 10182 on session 7, then Waiting",
            },
            Case {
                name: "10182 on a type TWS does not end that way: yield it and end",
                step: || read(Some(Err(ended_by_farm_loss())), "sub", None, false, 7),
                expected: "yield error 10182, then Done",
            },
            Case {
                name: "another error ends the stream, watched or not",
                step: || read(Some(Err(rejected())), "sub", watch(), false, 7),
                expected: "yield error 200, then Done",
            },
            Case {
                name: "the subscription ended",
                step: || read(None, "sub", watch(), false, 7),
                expected: "continue in Done",
            },
        ]);
    }

    #[test]
    fn no_recovery_yet_reads_another_notice() {
        assert!(waited::<&str, u32>(Recovery::Waiting).is_none());
    }

    #[test]
    fn while_waiting() {
        run(&[
            Case {
                name: "recovery reported: reopen behind its gap",
                step: || waited(Recovery::Reopen { gap: Gap::LiveUpdatesLost }).unwrap(),
                expected: "continue in Opening Some(LiveUpdatesLost)",
            },
            Case {
                name: "reconnected while waiting: reopen behind Gap::Reconnected",
                step: || waited(Recovery::Reopen { gap: Gap::Reconnected }).unwrap(),
                expected: "continue in Opening Some(Reconnected)",
            },
            Case {
                name: "notices ended and the reconnect gave up: yield its error",
                step: || notices_ended(Err(Error::ConnectionReset)),
                expected: "yield error ConnectionReset, then Done",
            },
            Case {
                name: "notices ended with the client connected: it shut down",
                step: || notices_ended(Ok(())),
                expected: "yield error Shutdown, then Done",
            },
        ]);
    }
}
