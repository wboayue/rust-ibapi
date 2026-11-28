use std::cell::Cell;
use std::sync::Arc;
use std::time::Duration;

use crate::client::ids::RequestId;
use crate::common::test_utils::helpers::{binary_proto, error_frame, handshake_frames, proto_error_response, proto_response, TEST_REQ_ID_FIRST};
use crate::contracts::Contract;
use crate::market_data::historical::{BarSize, HistoricalDataFrame, ToDuration};
use crate::messages::{outgoing_message_type, IncomingMessages, OutgoingMessages};
use crate::server_versions;
use crate::stubs::MessageBusStub;
use crate::subscriptions::{Gap, SubscriptionItem};
use crate::testdata::builders::market_data::{historical_data_bar, realtime_bar_tick, HistoricalDataResponse};
use crate::testdata::builders::ResponseProtoEncoder;
use crate::Error;

use super::FARM_RECOVERY_LIMIT;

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
        expected: &["data", "data"],
        open_calls: 1,
    },
    Case {
        name: "resubscribes after a reset, gap first",
        resets: 1,
        open_fails: &[],
        reconnect_fails: false,
        stream_error: None,
        expected: &["gap", "data", "data"],
        open_calls: 2,
    },
    Case {
        name: "lost again while reopening, still one gap",
        resets: 1,
        open_fails: &[(1, || Error::ConnectionReset)],
        reconnect_fails: false,
        stream_error: None,
        expected: &["gap", "data", "data"],
        open_calls: 3,
    },
    Case {
        name: "first open lost, retried without a gap",
        resets: 0,
        open_fails: &[(0, || Error::ConnectionReset)],
        reconnect_fails: false,
        stream_error: None,
        expected: &["data", "data"],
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
        expected: &["data", "data", "error 420"],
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

fn label<T>(item: Result<SubscriptionItem<T>, Error>) -> String {
    match item {
        Ok(SubscriptionItem::Data(_)) => "data".into(),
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
        Ok(SubscriptionItem::Data(HistoricalDataFrame::Update(_))) => "update".into(),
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

// A keep-up-to-date bar request across an internet outage, on a real bus over
// a `MemoryStream`. The notice sequences are those of the paper TWS runs
// (server 223) in `docs/wire-facts/market-data.md#streams-across-an-internet-outage`.

/// One step of an outage script.
enum Step {
    /// TWS sends this frame.
    Push(Vec<u8>),
    /// The transport drops; TWS answers the reconnect's handshake.
    TransportLost,
    /// The wrapper yields an item with this label.
    Item(&'static str),
    /// `open` has been called exactly this often, also a moment later.
    Opens(usize),
    /// The requests (`R`) and cancels (`C`) written so far, in order.
    Wire(&'static str),
}

const LOST: (i32, &str) = (1100, "Connectivity between IBKR and Trader Workstation has been lost.");
const RESTORED: (i32, &str) = (
    1102,
    "Connectivity between IBKR and Trader Workstation has been restored - data maintained. All data farms are connected: cashfarm; usfarm; usopt; cashhmds; ushmds; secdefnj.",
);
const USHMDS_BROKEN: (i32, &str) = (2105, "HMDS data farm connection is broken:ushmds");
const CASHHMDS_BROKEN: (i32, &str) = (2105, "HMDS data farm connection is broken:cashhmds");
const USHMDS_OK: (i32, &str) = (2106, "HMDS data farm connection is OK:ushmds");
const CASHHMDS_OK: (i32, &str) = (2106, "HMDS data farm connection is OK:cashhmds");
const CASHHMDS_INACTIVE: (i32, &str) = (2107, "HMDS data farm connection is inactive but should be available upon demand.cashhmds");
const JFARM_BROKEN: (i32, &str) = (2103, "Market data farm connection is broken:jfarm");
const JFARM_INACTIVE: (i32, &str) = (2108, "Market data farm connection is inactive but should be available upon demand.jfarm");

/// A global notice (request id -1).
fn notice(&(code, message): &(i32, &str)) -> Step {
    Step::Push(error_frame(-1, code, message))
}

/// The 10182 ending the request `open` sent on call `call`.
fn disconnected(call: i32) -> Step {
    Step::Push(error_frame(
        RequestId::nth(call).raw(),
        10182,
        "Failed to request live updates (disconnected).",
    ))
}

/// The initial bars of the request `open` sent on call `call`.
fn bars(call: i32) -> Step {
    let response = HistoricalDataResponse {
        request_id: RequestId::nth(call).raw(),
        bars: vec![historical_data_bar(1_764_074_520 + 60 * i64::from(call))],
    };
    Step::Push(binary_proto(IncomingMessages::HistoricalData as i32, &response.to_proto()))
}

/// The request is open and has delivered its bars; then the HMDS farms break
/// with the 10182, as at every cut.
fn broken_with_10182(farms: &[(i32, &'static str)]) -> Vec<Step> {
    let mut steps = vec![Step::Opens(1), bars(0), Step::Item("data")];
    steps.extend(farms.iter().map(notice));
    steps.extend([
        disconnected(0),
        Step::Item("notice [10182] Failed to request live updates (disconnected)."),
    ]);
    steps
}

/// 2- and 6-minute runs: no reopen until the last HMDS farm is back, exactly
/// one after it, and its bars are yielded.
fn reopens_after_last_hmds_ok() -> Vec<Step> {
    let mut steps = broken_with_10182(&[USHMDS_BROKEN, CASHHMDS_BROKEN]);
    steps.extend([
        notice(&LOST),
        notice(&USHMDS_OK),
        Step::Opens(1),
        notice(&CASHHMDS_OK),
        Step::Opens(2),
        bars(1),
        Step::Item("data"),
        notice(&RESTORED),
        Step::Opens(2),
        Step::Wire("RR"),
    ]);
    steps
}

/// 15-second run: jfarm broke, went inactive and never reported OK; it does
/// not hold the reopen back.
fn market_data_farm_without_ok_does_not_block() -> Vec<Step> {
    let mut steps = broken_with_10182(&[USHMDS_BROKEN, JFARM_BROKEN, JFARM_INACTIVE, CASHHMDS_BROKEN]);
    steps.extend([
        notice(&USHMDS_OK),
        Step::Opens(1),
        notice(&CASHHMDS_OK),
        Step::Opens(2),
        Step::Wire("RR"),
        bars(1),
        Step::Item("data"),
    ]);
    steps
}

/// The reopened request draws 10182 again: the wrapper waits again.
fn repeated_10182_waits_again() -> Vec<Step> {
    let mut steps = broken_with_10182(&[CASHHMDS_BROKEN]);
    steps.extend([
        notice(&CASHHMDS_OK),
        Step::Opens(2),
        notice(&CASHHMDS_BROKEN),
        disconnected(1),
        Step::Item("notice [10182] Failed to request live updates (disconnected)."),
        Step::Opens(2),
        notice(&CASHHMDS_OK),
        Step::Opens(3),
        Step::Wire("RRR"),
        bars(2),
        Step::Item("data"),
    ]);
    steps
}

/// The transport drops during the wait: the reconnect path reopens, behind
/// `Gap::Reconnected`.
fn transport_loss_during_wait_reconnects() -> Vec<Step> {
    let mut steps = broken_with_10182(&[CASHHMDS_BROKEN]);
    steps.extend([
        Step::Opens(1),
        Step::TransportLost,
        Step::Item("gap"),
        Step::Opens(2),
        Step::Wire("RR"),
        bars(1),
        Step::Item("data"),
    ]);
    steps
}

/// The HMDS farm went inactive instead of reporting OK: the wrapper reopens,
/// and when the farm reports OK before a bar arrives it cancels and reopens
/// once more. A later 1102 reopens nothing.
fn inactive_then_ok_reopens_again() -> Vec<Step> {
    let mut steps = broken_with_10182(&[CASHHMDS_BROKEN]);
    steps.extend([
        notice(&CASHHMDS_INACTIVE),
        Step::Opens(2),
        Step::Wire("RR"),
        notice(&CASHHMDS_OK),
        Step::Opens(3),
        Step::Wire("RRCR"),
        bars(2),
        Step::Item("data"),
        notice(&RESTORED),
        Step::Opens(3),
    ]);
    steps
}

/// As above, with a 1102 instead of the farm's OK.
fn inactive_then_restored_reopens_again() -> Vec<Step> {
    let mut steps = broken_with_10182(&[CASHHMDS_BROKEN]);
    steps.extend([
        notice(&CASHHMDS_INACTIVE),
        Step::Opens(2),
        notice(&RESTORED),
        Step::Opens(3),
        Step::Wire("RRCR"),
        bars(2),
        Step::Item("data"),
    ]);
    steps
}

/// The outage outlasts the wait: the wrapper reopens at the limit, and again
/// at the farm's OK, since no bar arrived in between.
fn timeout_then_ok_reopens_again() -> Vec<Step> {
    let mut steps = broken_with_10182(&[CASHHMDS_BROKEN]);
    steps.extend([
        Step::Opens(1),
        Step::Opens(2),
        Step::Wire("RR"),
        notice(&CASHHMDS_OK),
        Step::Opens(3),
        Step::Wire("RRCR"),
        bars(2),
        Step::Item("data"),
    ]);
    steps
}

/// The transport drops while the request reopened at the limit waits for the
/// farms: the old session's farms are gone, which confirms nothing, so the
/// reconnect path reopens behind the gap notice and cancels nothing.
fn timeout_then_transport_loss_reconnects() -> Vec<Step> {
    let mut steps = broken_with_10182(&[CASHHMDS_BROKEN]);
    steps.extend([
        Step::Opens(2),
        Step::Wire("RR"),
        Step::TransportLost,
        Step::Item("gap"),
        Step::Opens(3),
        Step::Wire("RRR"),
        bars(2),
        Step::Item("data"),
    ]);
    steps
}

/// The request reopened at the limit delivers before the OK: the OK reopens
/// nothing.
fn timeout_then_data_keeps_request() -> Vec<Step> {
    let mut steps = broken_with_10182(&[CASHHMDS_BROKEN]);
    steps.extend([
        Step::Opens(2),
        bars(1),
        Step::Item("data"),
        notice(&CASHHMDS_OK),
        Step::Opens(2),
        Step::Wire("RR"),
    ]);
    steps
}

/// Two HMDS farms down past the limit: the first OK leaves the other farm
/// broken, the second confirms both and reopens once; a later 1102 does not.
fn timeout_then_staggered_oks_reopen_once() -> Vec<Step> {
    let mut steps = broken_with_10182(&[USHMDS_BROKEN, CASHHMDS_BROKEN]);
    steps.extend([
        Step::Opens(2),
        notice(&USHMDS_OK),
        Step::Opens(2),
        notice(&CASHHMDS_OK),
        Step::Opens(3),
        Step::Wire("RRCR"),
        bars(2),
        Step::Item("data"),
        notice(&RESTORED),
        Step::Opens(3),
    ]);
    steps
}

/// A prior farm cycle during the request does not confirm recovery from a later
/// bare 10182. The wrapper waits before reopening, including after a repeat.
fn no_broken_farm_waits_the_minimum() -> Vec<Step> {
    vec![
        Step::Opens(1),
        bars(0),
        Step::Item("data"),
        notice(&USHMDS_BROKEN),
        notice(&USHMDS_OK),
        disconnected(0),
        Step::Item("notice [10182] Failed to request live updates (disconnected)."),
        Step::Opens(1),
        Step::Opens(2),
        disconnected(1),
        Step::Item("notice [10182] Failed to request live updates (disconnected)."),
        Step::Opens(2),
        Step::Opens(3),
        Step::Wire("RRR"),
        bars(2),
        Step::Item("data"),
    ]
}

type Script = fn() -> Vec<Step>;

/// A wait limit the scripts that reach it pass in place of [`FARM_RECOVERY_LIMIT`].
const SHORT_LIMIT: Duration = Duration::from_millis(500);

const SCRIPTS: &[(&str, Duration, Script)] = &[
    ("reopens after the last HMDS OK", FARM_RECOVERY_LIMIT, reopens_after_last_hmds_ok),
    (
        "market data farm without OK does not block",
        FARM_RECOVERY_LIMIT,
        market_data_farm_without_ok_does_not_block,
    ),
    ("repeated 10182 waits again", FARM_RECOVERY_LIMIT, repeated_10182_waits_again),
    (
        "transport loss during the wait reconnects",
        FARM_RECOVERY_LIMIT,
        transport_loss_during_wait_reconnects,
    ),
    ("inactive then OK reopens again", FARM_RECOVERY_LIMIT, inactive_then_ok_reopens_again),
    (
        "inactive then 1102 reopens again",
        FARM_RECOVERY_LIMIT,
        inactive_then_restored_reopens_again,
    ),
    ("timeout then OK reopens again", SHORT_LIMIT, timeout_then_ok_reopens_again),
    ("timeout then data keeps the request", SHORT_LIMIT, timeout_then_data_keeps_request),
    (
        "timeout then transport loss reconnects",
        SHORT_LIMIT,
        timeout_then_transport_loss_reconnects,
    ),
    (
        "timeout then staggered OKs reopen once",
        SHORT_LIMIT,
        timeout_then_staggered_oks_reopen_once,
    ),
    ("no broken farm waits the minimum", SHORT_LIMIT, no_broken_farm_waits_the_minimum),
];

/// How long a step waits for the wrapper, and how long `Opens` watches for an
/// extra call.
const STEP_TIMEOUT: Duration = Duration::from_secs(5);
const SETTLE: Duration = Duration::from_millis(100);

fn recovered_before_poll() -> [Vec<u8>; 3] {
    [notice(&CASHHMDS_BROKEN), disconnected(0), notice(&CASHHMDS_OK)].map(|step| {
        let Step::Push(frame) = step else { unreachable!() };
        frame
    })
}

#[cfg(feature = "sync")]
#[test]
fn resubscribing_recovers_after_all_farm_frames_are_dispatched_sync() {
    use crate::client::sync::Client;
    use crate::connection::sync::Connection;
    use crate::transport::sync::{MemoryStream, TcpMessageBus};

    let stream = MemoryStream::default();
    let version = server_versions::PROTOBUF_REST_MESSAGES_3;
    let connection = Connection::stubbed(stream.clone(), 28);
    connection.set_server_version_for_test(version);
    let bus = Arc::new(TcpMessageBus::new(connection));
    bus.process_messages().unwrap();
    let client = Client::stubbed(bus, version);
    let contract = Contract::forex("EUR", "USD").build();
    let mut first = Some(
        client
            .historical_data(&contract, BarSize::Min)
            .duration(1.days())
            .buffer_limit(1)
            .subscribe_with_updates()
            .unwrap(),
    );
    let notices = client.notice_stream();
    for frame in recovered_before_poll() {
        stream.push_inbound(frame);
    }
    assert_eq!(notices.next_timeout(STEP_TIMEOUT).unwrap().expect_notice().code, CASHHMDS_BROKEN.0);
    assert_eq!(notices.next_timeout(STEP_TIMEOUT).unwrap().expect_notice().code, CASHHMDS_OK.0);

    let (reopened, result) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        let mut items = client.resubscribing(move || first.take().ok_or(Error::AlreadySubscribed));
        scope.spawn(move || {
            assert_eq!(
                items.next().map(label).as_deref(),
                Some("notice [10182] Failed to request live updates (disconnected).")
            );
            reopened.send(items.next().map(label)).unwrap();
        });
        let _disconnect = Disconnect(&client);
        assert_eq!(result.recv_timeout(STEP_TIMEOUT).unwrap().as_deref(), Some("AlreadySubscribed"));
    });
}

#[cfg(feature = "async")]
#[tokio::test(start_paused = true)]
async fn resubscribing_recovers_after_all_farm_frames_are_dispatched_async() {
    use futures::StreamExt;

    use crate::connection::r#async::AsyncConnection;
    use crate::transport::r#async::{AsyncTcpMessageBus, MemoryStream};
    use crate::Client;

    let stream = MemoryStream::default();
    let version = server_versions::PROTOBUF_REST_MESSAGES_3;
    let connection = AsyncConnection::stubbed(stream.clone(), 28);
    connection.set_server_version_for_test(version);
    let bus = Arc::new(AsyncTcpMessageBus::new(connection));
    let client = Client::stubbed(bus.clone(), version);
    let contract = Contract::forex("EUR", "USD").build();
    let mut first = Some(
        client
            .historical_data(&contract, BarSize::Min)
            .duration(1.days())
            .buffer_limit(1)
            .subscribe_with_updates()
            .await
            .unwrap(),
    );
    let mut clone = first.as_ref().unwrap().clone();
    for frame in recovered_before_poll() {
        stream.push_inbound(frame);
        bus.read_and_route_message().await.unwrap();
    }

    assert!(matches!(
        clone.next().await,
        Some(Err(Error::Notice(notice))) if notice.code == crate::SUBSCRIPTION_DISCONNECTED_CODE
    ));
    assert!(clone.next().await.is_none());
    let mut items = std::pin::pin!(client.resubscribing(move || std::future::ready(first.take().ok_or(Error::AlreadySubscribed))));
    assert_eq!(
        items.next().await.map(label).as_deref(),
        Some("notice [10182] Failed to request live updates (disconnected).")
    );
    assert_eq!(
        tokio::time::timeout(STEP_TIMEOUT, items.next()).await.unwrap().map(label).as_deref(),
        Some("AlreadySubscribed")
    );
}

/// Disconnects the client when dropped.
#[cfg(feature = "sync")]
struct Disconnect<'a>(&'a crate::client::sync::Client);

#[cfg(feature = "sync")]
impl Drop for Disconnect<'_> {
    fn drop(&mut self) {
        self.0.disconnect();
    }
}

#[cfg(feature = "sync")]
#[test]
fn resubscribing_across_farm_outage_sync() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;

    use crate::client::sync::Client;
    use crate::common::test_utils::helpers::wait_for;
    use crate::connection::sync::Connection;
    use crate::transport::sync::{MemoryStream, TcpMessageBus};

    for (name, limit, script) in SCRIPTS {
        let stream = MemoryStream::default();
        let connection = Connection::stubbed(stream.clone(), 28);
        connection.set_server_version_for_test(server_versions::PROTOBUF_REST_MESSAGES_3);
        let bus = Arc::new(TcpMessageBus::new(connection));
        bus.process_messages().unwrap();
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_REST_MESSAGES_3);
        let contract = Contract::forex("EUR", "USD").build();
        let opens = AtomicUsize::new(0);
        let (items_send, items) = mpsc::channel();

        std::thread::scope(|scope| {
            scope.spawn(|| {
                let open = || {
                    opens.fetch_add(1, Ordering::SeqCst);
                    client
                        .historical_data(&contract, BarSize::Min)
                        .duration(1.days())
                        .subscribe_with_updates()
                };
                for item in super::Resubscribing::within(&client, open, *limit) {
                    if items_send.send(label(item)).is_err() {
                        break;
                    }
                }
            });

            // Ends the wrapper, also when a step panics, so the scope can join it.
            let _disconnect = Disconnect(&client);
            for step in script() {
                match step {
                    Step::Push(frame) => stream.push_inbound(frame),
                    Step::TransportLost => {
                        stream.push_hang_up();
                        for frame in handshake_frames(server_versions::PROTOBUF_REST_MESSAGES_3, "EST", 5000) {
                            stream.push_inbound(frame);
                        }
                    }
                    Step::Item(expected) => {
                        let item = items
                            .recv_timeout(STEP_TIMEOUT)
                            .unwrap_or_else(|_| panic!("{name}: no item, expected {expected}"));
                        assert_eq!(item, expected, "{name}");
                    }
                    Step::Opens(expected) => {
                        wait_for("open calls", || opens.load(Ordering::SeqCst) >= expected);
                        std::thread::sleep(SETTLE);
                        assert_eq!(opens.load(Ordering::SeqCst), expected, "{name}: open calls");
                    }
                    Step::Wire(expected) => {
                        wait_for("the writes", || historical_wire(&stream.captured()).len() >= expected.len());
                        assert_eq!(historical_wire(&stream.captured()), expected, "{name}: requests and cancels");
                    }
                }
            }
        });
        assert_eq!(items.try_iter().last().as_deref(), Some("Shutdown"), "{name}: ends on the disconnect");
    }
}

#[cfg(feature = "async")]
#[tokio::test]
async fn resubscribing_across_farm_outage_async() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use futures::StreamExt;

    use crate::client::r#async::Client;
    use crate::connection::r#async::AsyncConnection;
    use crate::transport::r#async::{AsyncTcpMessageBus, MemoryStream};

    for (name, limit, script) in SCRIPTS {
        let stream = MemoryStream::default();
        let connection = AsyncConnection::stubbed(stream.clone(), 28);
        connection.set_server_version_for_test(server_versions::PROTOBUF_REST_MESSAGES_3);
        let bus = Arc::new(AsyncTcpMessageBus::new(connection));
        bus.clone().process_messages().unwrap();
        let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_REST_MESSAGES_3);
        let contract = Contract::forex("EUR", "USD").build();
        let opens = AtomicUsize::new(0);

        let open = || {
            opens.fetch_add(1, Ordering::SeqCst);
            client
                .historical_data(&contract, BarSize::Min)
                .duration(1.days())
                .subscribe_with_updates()
        };
        let mut items = std::pin::pin!(super::async_impl::resubscribing_within(&client, open, *limit));

        for step in script() {
            match step {
                Step::Push(frame) => stream.push_inbound(frame),
                Step::TransportLost => {
                    stream.push_hang_up();
                    for frame in handshake_frames(server_versions::PROTOBUF_REST_MESSAGES_3, "EST", 5000) {
                        stream.push_inbound(frame);
                    }
                }
                Step::Item(expected) => {
                    let item = tokio::time::timeout(STEP_TIMEOUT, items.next())
                        .await
                        .unwrap_or_else(|_| panic!("{name}: no item, expected {expected}"))
                        .map(label);
                    assert_eq!(item.as_deref(), Some(expected), "{name}");
                }
                Step::Opens(expected) => {
                    // Polls the wrapper meanwhile, so it can call `open`.
                    let deadline = tokio::time::Instant::now() + STEP_TIMEOUT;
                    while opens.load(Ordering::SeqCst) < expected {
                        assert!(tokio::time::Instant::now() < deadline, "{name}: timed out waiting for open calls");
                        if let Ok(item) = tokio::time::timeout(Duration::from_millis(5), items.next()).await {
                            panic!("{name}: unexpected item while waiting for open: {:?}", item.map(label));
                        }
                    }
                    if let Ok(item) = tokio::time::timeout(SETTLE, items.next()).await {
                        panic!("{name}: unexpected item: {:?}", item.map(label));
                    }
                    assert_eq!(opens.load(Ordering::SeqCst), expected, "{name}: open calls");
                }
                Step::Wire(expected) => {
                    let deadline = tokio::time::Instant::now() + STEP_TIMEOUT;
                    while historical_wire(&stream.captured()).len() < expected.len() && tokio::time::Instant::now() < deadline {
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                    assert_eq!(historical_wire(&stream.captured()), expected, "{name}: requests and cancels");
                }
            }
        }
    }
}

/// Dropping the wrapper while it waits for the farms leaves no waiter behind.
#[cfg(feature = "async")]
#[tokio::test]
async fn resubscribing_dropped_during_farm_wait_async() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use futures::StreamExt;

    use crate::client::r#async::Client;
    use crate::connection::r#async::AsyncConnection;
    use crate::transport::r#async::{AsyncMessageBus, AsyncTcpMessageBus, MemoryStream};

    let stream = MemoryStream::default();
    let connection = AsyncConnection::stubbed(stream.clone(), 28);
    connection.set_server_version_for_test(server_versions::PROTOBUF_REST_MESSAGES_3);
    let bus = Arc::new(AsyncTcpMessageBus::new(connection));
    bus.clone().process_messages().unwrap();
    let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_REST_MESSAGES_3);
    let contract = Contract::forex("EUR", "USD").build();
    let opens = AtomicUsize::new(0);

    let open = || {
        opens.fetch_add(1, Ordering::SeqCst);
        client
            .historical_data(&contract, BarSize::Min)
            .duration(1.days())
            .subscribe_with_updates()
    };
    let mut items = Box::pin(client.resubscribing(open));
    for step in broken_with_10182(&[CASHHMDS_BROKEN]) {
        match step {
            Step::Push(frame) => stream.push_inbound(frame),
            Step::Item(expected) => assert_eq!(items.next().await.map(label).as_deref(), Some(expected)),
            Step::Opens(_) | Step::TransportLost | Step::Wire(_) => {}
        }
    }
    assert!(tokio::time::timeout(SETTLE, items.next()).await.is_err(), "the wrapper should be waiting");
    assert_eq!(bus.farm_watch().waiters(), 1);

    drop(items);
    assert_eq!(bus.farm_watch().waiters(), 0);
    assert_eq!(opens.load(Ordering::SeqCst), 1);
}

/// The historical bar requests (`R`) and cancels (`C`) among the frames in `captured`.
fn historical_wire(captured: &[u8]) -> String {
    const HANDSHAKE_PREFIX: &[u8] = b"API\0";
    let mut rest = captured;
    let mut written = String::new();
    while rest.len() >= 4 {
        if let Some(tail) = rest.strip_prefix(HANDSHAKE_PREFIX) {
            rest = tail;
            continue;
        }
        let len = u32::from_be_bytes([rest[0], rest[1], rest[2], rest[3]]) as usize;
        let (frame, tail) = rest[4..].split_at(len);
        match outgoing_message_type(frame) {
            Some(OutgoingMessages::RequestHistoricalData) => written.push('R'),
            Some(OutgoingMessages::CancelHistoricalData) => written.push('C'),
            _ => {}
        }
        rest = tail;
    }
    written
}

/// The transition table of [`super::step`]: every pair of state and event is
/// one row, with its outcome and evidence, or one declared gap.
mod step_table {
    use super::super::{step, Action, Event, Opened, Read, Reopen, State, FARM_RECOVERY_LIMIT, FARM_REOPEN_MINIMUM, STREAM_ERRORS, STREAM_NOTICES};
    use crate::common::state_machine::take_gaps;
    use crate::common::test_utils::helpers::test_notice;
    use crate::common::test_utils::spec_evidence;
    use crate::messages::{Notice, DATA_ADVISORY_CODES, WARNING_CODE_RANGE};
    use crate::subscriptions::{Gap, SubscriptionItem};
    use crate::transport::farm_watch::{FarmMark, FarmRecovery};
    use crate::Error;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum K {
        OpeningNormal,
        OpeningTransport,
        OpeningUnconfirmed,
        Reading,
        ReadingUnconfirmed,
        Awaiting,
        AwaitingUnconfirmed,
        WaitingFarmDown,
        WaitingNoFarmDown,
        Done,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum E {
        Polled,
        Subscribed,
        OpenLost,
        OpenFailed,
        Data,
        SnapshotEnd,
        ListedNotice,
        UnlistedNotice,
        LagGap,
        Reconnect,
        FarmEndedMarked,
        FarmEndedUnmarked,
        ListedError,
        UnlistedError,
        LibraryError,
        End,
        WokenConfirmed,
        WokenNothing,
        Cancelled,
        Recovered,
        Unconfirmed,
        TimedOut,
        SessionEnded,
        Connected,
        ConnectFailed,
    }

    use E::*;
    use K::*;

    const STATES: &[K] = &[
        OpeningNormal,
        OpeningTransport,
        OpeningUnconfirmed,
        Reading,
        ReadingUnconfirmed,
        Awaiting,
        AwaitingUnconfirmed,
        WaitingFarmDown,
        WaitingNoFarmDown,
        Done,
    ];
    const EVENTS: &[E] = &[
        Polled,
        Subscribed,
        OpenLost,
        OpenFailed,
        Data,
        SnapshotEnd,
        ListedNotice,
        UnlistedNotice,
        LagGap,
        Reconnect,
        FarmEndedMarked,
        FarmEndedUnmarked,
        ListedError,
        UnlistedError,
        LibraryError,
        End,
        WokenConfirmed,
        WokenNothing,
        Cancelled,
        Recovered,
        Unconfirmed,
        TimedOut,
        SessionEnded,
        Connected,
        ConnectFailed,
    ];
    const OPENING: &[K] = &[OpeningNormal, OpeningTransport, OpeningUnconfirmed];
    const READING: &[K] = &[Reading, ReadingUnconfirmed];
    const AWAITING: &[K] = &[Awaiting, AwaitingUnconfirmed];
    const WAITING: &[K] = &[WaitingFarmDown, WaitingNoFarmDown];
    const ITEMS: &[E] = &[
        Data,
        SnapshotEnd,
        ListedNotice,
        UnlistedNotice,
        LagGap,
        Reconnect,
        FarmEndedMarked,
        FarmEndedUnmarked,
        ListedError,
        UnlistedError,
        LibraryError,
        End,
    ];
    const WAKES: &[E] = &[WokenConfirmed, WokenNothing];
    const CANCELS: &[E] = &[Cancelled];
    const FARM_WAITS: &[E] = &[Recovered, Unconfirmed, TimedOut, SessionEnded];
    const OPENS: &[E] = &[Subscribed, OpenLost, OpenFailed];
    const CONNECTS: &[E] = &[Connected, ConnectFailed];

    const OUTAGE_STREAMS: &str = "market-data.md#streams-across-an-internet-outage";
    const RESTART: &str = "protocol.md#tws-restart-and-reconnect";
    const TERMINAL_ERRORS: &str = "protocol.md#cancel-after-a-request-bound-terminal-error";
    const ADVISORY_10089: &str = "protocol.md#10089-ends-the-request-without-an-end-marker";
    const WHAT_TO_SHOW_10299: &str = "market-data.md#10299-whattoshow-substitution";
    const POSITIONS_2151: &str = "accounts.md#a-positions-request-during-an-internet-outage-gets-2151-then-nothing";
    const OUTAGE: &str = "protocol.md#internet-outage-notices-and-timing";
    const HMDS_INACTIVE_AFTER_BREAK: &str = "ASSUMED: 2107 on a historical-data farm that reported broken";
    const NO_FARM_DOWN_AT_10182: &str = "ASSUMED: a 10182 with no historical-data farm reported down";
    const STREAM_CODE_TABLE: &str = "LIBRARY: the code is in the stream code table below, with its evidence";
    const ROUTINE: &str = "LIBRARY: the crate classifies the code as a warning or a data advisory, after which TWS goes on with the request";

    /// The codes a stream reads that the wire facts describe: whether each is
    /// yielded as a notice or ends the stream as an error, and the evidence.
    const STREAM_CODES: &[(i32, Reply, &[&str])] = &[
        (165, Reply::Notice, &[OUTAGE_STREAMS]),
        (2151, Reply::Notice, &[POSITIONS_2151]),
        (10089, Reply::Notice, &[ADVISORY_10089]),
        (10167, Reply::Notice, &[ADVISORY_10089]),
        (10197, Reply::Notice, &[OUTAGE_STREAMS]),
        (10299, Reply::Notice, &[WHAT_TO_SHOW_10299]),
        (162, Reply::Error, &[TERMINAL_ERRORS]),
        (200, Reply::Error, &[TERMINAL_ERRORS, OUTAGE]),
        (321, Reply::Error, &[TERMINAL_ERRORS]),
        (354, Reply::Error, &[TERMINAL_ERRORS]),
        (420, Reply::Error, &[TERMINAL_ERRORS]),
        (2151, Reply::Error, &[POSITIONS_2151]),
        (10092, Reply::Error, &[TERMINAL_ERRORS]),
        (10168, Reply::Error, &[TERMINAL_ERRORS]),
        (10189, Reply::Error, &[TERMINAL_ERRORS]),
        (10314, Reply::Error, &[TERMINAL_ERRORS]),
    ];

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Reply {
        Notice,
        Error,
    }

    type St = State<&'static str>;
    type Ev = Event<&'static str, i32>;
    type Ac = Action<&'static str, i32>;

    const SUB: &str = "subscription";

    fn opened() -> FarmMark {
        FarmMark::at_session(1, false)
    }

    fn disconnected() -> FarmMark {
        FarmMark::at_session(2, true)
    }

    fn now() -> FarmMark {
        FarmMark::at_session(3, false)
    }

    fn hmds_ended() -> Notice {
        test_notice(10182, "Failed to request live updates (disconnected).")
    }

    fn unconfirmed(kind: K) -> bool {
        matches!(kind, OpeningUnconfirmed | ReadingUnconfirmed | AwaitingUnconfirmed)
    }

    fn state(kind: K) -> St {
        match kind {
            OpeningNormal => State::Opening(Reopen::Normal),
            OpeningTransport => State::Opening(Reopen::Transport),
            OpeningUnconfirmed => State::Opening(Reopen::BeforeFarmConfirmation),
            Reading | ReadingUnconfirmed => State::Reading(SUB, opened(), unconfirmed(kind)),
            Awaiting | AwaitingUnconfirmed => State::Awaiting(opened(), unconfirmed(kind)),
            WaitingFarmDown => State::Waiting(disconnected()),
            WaitingNoFarmDown => State::Waiting(now()),
            Done => State::Done,
        }
    }

    /// The item a read event carries.
    fn item(kind: E) -> SubscriptionItem<i32> {
        match kind {
            ListedNotice => SubscriptionItem::Notice(test_notice(10197, "No market data during competing live session")),
            UnlistedNotice => SubscriptionItem::Notice(test_notice(2999, "a notice no wire fact describes")),
            LagGap => SubscriptionItem::Gap(Gap::Lagged { skipped: 3 }),
            _ => SubscriptionItem::Data(7),
        }
    }

    /// The error a read or open event carries.
    fn error(kind: E) -> Error {
        match kind {
            ListedError => Error::Notice(test_notice(200, "No security definition has been found for the request")),
            UnlistedError => Error::Notice(test_notice(9999, "an error no wire fact describes")),
            LibraryError => Error::Shutdown,
            OpenFailed => Error::AlreadySubscribed,
            _ => Error::ConnectionFailed,
        }
    }

    fn event(kind: E) -> Ev {
        let farm_ended = |at_disconnect| {
            Event::Read(
                SUB,
                Read::WaitForFarm {
                    notice: hmds_ended(),
                    at_disconnect,
                    now: now(),
                },
            )
        };
        match kind {
            Polled => Event::Polled,
            Subscribed => Event::Opened(Opened::Subscribed(SUB), opened()),
            OpenLost => Event::Opened(Opened::Lost, opened()),
            OpenFailed => Event::Opened(Opened::Failed(error(kind)), opened()),
            Data | ListedNotice | UnlistedNotice | LagGap => Event::Read(SUB, Read::Item(item(kind), false)),
            SnapshotEnd => Event::Read(SUB, Read::Item(item(kind), true)),
            Reconnect => Event::Read(SUB, Read::Reconnect),
            FarmEndedMarked => farm_ended(Some(disconnected())),
            FarmEndedUnmarked => farm_ended(None),
            ListedError | UnlistedError | LibraryError => Event::Read(SUB, Read::Failed(error(kind))),
            End => Event::Read(SUB, Read::End),
            WokenConfirmed => Event::Woken(SUB, true),
            WokenNothing => Event::Woken(SUB, false),
            Cancelled => Event::Cancelled,
            Recovered => Event::FarmWaited(FarmRecovery::Recovered),
            Unconfirmed => Event::FarmWaited(FarmRecovery::Unconfirmed),
            TimedOut => Event::FarmWaited(FarmRecovery::TimedOut),
            SessionEnded => Event::FarmWaited(FarmRecovery::SessionEnded),
            Connected => Event::Connected(Ok(())),
            ConnectFailed => Event::Connected(Err(error(kind))),
        }
    }

    /// Whether the request is unconfirmed after a step: as before, or set.
    #[derive(Clone, Copy, Debug)]
    enum Unc {
        AsBefore,
        Confirmed,
        Unconfirmed,
    }

    /// Where a farm wait starts: the mark the subscription took when the 10182
    /// was routed, or the farm watch's at the read.
    #[derive(Clone, Copy, Debug)]
    enum At {
        Disconnect,
        Read,
    }

    #[derive(Clone, Copy, Debug)]
    enum Next {
        Same,
        Opening(Reopen),
        Reading(Unc),
        Awaiting(Unc),
        Waiting(At),
        Done,
    }

    #[derive(Clone, Copy, Debug)]
    enum Wait {
        RecoveryLimit,
        ReopenMinimum,
    }

    /// What a `Yield` hands the caller.
    #[derive(Clone, Copy, Debug)]
    enum Out {
        Gap,
        TheItem,
        The10182,
        TheError,
    }

    #[derive(Clone, Copy, Debug)]
    enum Act {
        Open,
        Read(Unc),
        Cancel,
        WaitConnected,
        /// Wait from the state's mark.
        WaitFarm(Wait),
        Yield(Out),
        End,
    }

    struct Row {
        states: &'static [K],
        events: &'static [E],
        next: Next,
        act: Act,
        /// The step also logs a spec gap.
        logs_gap: bool,
        evidence: &'static [&'static str],
    }

    const fn row(states: &'static [K], events: &'static [E], next: Next, act: Act, evidence: &'static [&'static str]) -> Row {
        Row {
            states,
            events,
            next,
            act,
            logs_gap: false,
            evidence,
        }
    }

    const ROWS: &[Row] = &[
        row(OPENING, &[Polled], Next::Same, Act::Open, &["LIBRARY: the caller asks for the next item"]),
        row(
            READING,
            &[Polled],
            Next::Awaiting(Unc::AsBefore),
            Act::Read(Unc::AsBefore),
            &["LIBRARY: the caller asks for the next item"],
        ),
        row(
            &[WaitingFarmDown],
            &[Polled],
            Next::Same,
            Act::WaitFarm(Wait::RecoveryLimit),
            &[
                OUTAGE_STREAMS,
                "LIBRARY: a bound on a wait no notice may end; a reopen sent before the farms return is reopened again at their OK",
            ],
        ),
        row(
            &[WaitingNoFarmDown],
            &[Polled],
            Next::Same,
            Act::WaitFarm(Wait::ReopenMinimum),
            &[NO_FARM_DOWN_AT_10182],
        ),
        row(&[Done], &[Polled], Next::Done, Act::End, &["LIBRARY: the stream has ended"]),
        row(
            &[OpeningNormal],
            &[Subscribed],
            Next::Awaiting(Unc::Confirmed),
            Act::Read(Unc::Confirmed),
            &["LIBRARY: a first open, or a reopen after a cancel"],
        ),
        row(
            &[OpeningUnconfirmed],
            &[Subscribed],
            Next::Awaiting(Unc::Unconfirmed),
            Act::Read(Unc::Unconfirmed),
            &[OUTAGE_STREAMS],
        ),
        row(
            &[OpeningTransport],
            &[Subscribed],
            Next::Reading(Unc::Confirmed),
            Act::Yield(Out::Gap),
            &[RESTART],
        ),
        row(
            OPENING,
            &[OpenLost],
            Next::Same,
            Act::WaitConnected,
            &["LIBRARY: a request refused or cut off by a lost connection reached no live session"],
        ),
        row(
            OPENING,
            &[OpenFailed],
            Next::Done,
            Act::Yield(Out::TheError),
            &["LIBRARY: an error opening the request is the caller's"],
        ),
        row(OPENING, &[Connected], Next::Same, Act::Open, &["LIBRARY: the connection is back"]),
        row(
            OPENING,
            &[ConnectFailed],
            Next::Done,
            Act::Yield(Out::TheError),
            &["LIBRARY: the reconnect gave up"],
        ),
        row(
            &[OpeningNormal],
            &[Cancelled],
            Next::Same,
            Act::Open,
            &["LIBRARY: the cancel is written before the reopen's request"],
        ),
        row(
            &[AwaitingUnconfirmed],
            &[WokenConfirmed],
            Next::Opening(Reopen::Normal),
            Act::Cancel,
            &[OUTAGE_STREAMS],
        ),
        Row {
            states: &[Awaiting],
            events: &[WokenConfirmed],
            next: Next::Awaiting(Unc::Confirmed),
            act: Act::Read(Unc::Confirmed),
            logs_gap: true,
            evidence: &["LIBRARY: a confirmation the read did not watch for; the subscription comes back, so the read goes on"],
        },
        row(
            AWAITING,
            &[WokenNothing],
            Next::Awaiting(Unc::AsBefore),
            Act::Read(Unc::AsBefore),
            &["LIBRARY: a farm change that concerns no wake-up of this request"],
        ),
        row(
            AWAITING,
            &[Data],
            Next::Reading(Unc::Confirmed),
            Act::Yield(Out::TheItem),
            &[OUTAGE_STREAMS],
        ),
        row(
            AWAITING,
            &[ListedNotice],
            Next::Reading(Unc::AsBefore),
            Act::Yield(Out::TheItem),
            &[STREAM_CODE_TABLE],
        ),
        Row {
            states: AWAITING,
            events: &[UnlistedNotice],
            next: Next::Reading(Unc::AsBefore),
            act: Act::Yield(Out::TheItem),
            logs_gap: true,
            evidence: &["LIBRARY: no wire fact describes the code, so it is passed on and reported"],
        },
        row(
            AWAITING,
            &[LagGap],
            Next::Reading(Unc::AsBefore),
            Act::Yield(Out::TheItem),
            &["LIBRARY: a gap the library itself reports (`Gap::Lagged`)"],
        ),
        row(
            AWAITING,
            &[SnapshotEnd],
            Next::Done,
            Act::Yield(Out::TheItem),
            &["LIBRARY: nothing follows a snapshot's last item"],
        ),
        row(AWAITING, &[Reconnect], Next::Opening(Reopen::Transport), Act::WaitConnected, &[RESTART]),
        row(
            AWAITING,
            &[FarmEndedMarked],
            Next::Waiting(At::Disconnect),
            Act::Yield(Out::The10182),
            &[OUTAGE_STREAMS],
        ),
        row(
            AWAITING,
            &[FarmEndedUnmarked],
            Next::Waiting(At::Read),
            Act::Yield(Out::The10182),
            &["LIBRARY: a subscription routed no mark, so the wait starts at the read"],
        ),
        row(AWAITING, &[ListedError], Next::Done, Act::Yield(Out::TheError), &[STREAM_CODE_TABLE]),
        Row {
            states: AWAITING,
            events: &[UnlistedError],
            next: Next::Done,
            act: Act::Yield(Out::TheError),
            logs_gap: true,
            evidence: &["LIBRARY: no wire fact describes the code, so it ends the stream for the caller to see, and is reported"],
        },
        row(
            AWAITING,
            &[LibraryError],
            Next::Done,
            Act::Yield(Out::TheError),
            &["LIBRARY: the library's own error (a shutdown, a parse failure) ends the stream"],
        ),
        row(AWAITING, &[End], Next::Done, Act::End, &["LIBRARY: the subscription ended"]),
        row(WAITING, &[Recovered], Next::Opening(Reopen::Normal), Act::Open, &[OUTAGE_STREAMS]),
        row(
            WAITING,
            &[Unconfirmed],
            Next::Opening(Reopen::BeforeFarmConfirmation),
            Act::Open,
            &[HMDS_INACTIVE_AFTER_BREAK],
        ),
        row(
            WAITING,
            &[TimedOut],
            Next::Opening(Reopen::BeforeFarmConfirmation),
            Act::Open,
            &[OUTAGE_STREAMS],
        ),
        row(WAITING, &[SessionEnded], Next::Opening(Reopen::Transport), Act::WaitConnected, &[RESTART]),
    ];

    /// Pairs no driver produces. Each logs a spec gap; the outcome is the
    /// poll's in that state, except while the driver holds the subscription,
    /// where the loop cannot go on and ends.
    const GAPS: &[(&[K], &[E], &str)] = &[
        (OPENING, ITEMS, "no subscription is open"),
        (OPENING, WAKES, "no subscription is open"),
        (OPENING, FARM_WAITS, "no farm wait runs"),
        (
            &[OpeningTransport, OpeningUnconfirmed],
            CANCELS,
            "only a reopen after a confirmation cancels",
        ),
        (READING, OPENS, "the subscription is held between items; only a poll goes on"),
        (READING, ITEMS, "the subscription is held between items; only a poll goes on"),
        (READING, WAKES, "the subscription is held between items; only a poll goes on"),
        (READING, CANCELS, "the subscription is held between items; only a poll goes on"),
        (READING, FARM_WAITS, "the subscription is held between items; only a poll goes on"),
        (READING, CONNECTS, "the subscription is held between items; only a poll goes on"),
        (AWAITING, &[Polled], "the driver holds the subscription"),
        (AWAITING, OPENS, "the driver holds the subscription"),
        (AWAITING, CANCELS, "the driver holds the subscription"),
        (AWAITING, FARM_WAITS, "the driver holds the subscription"),
        (AWAITING, CONNECTS, "the driver holds the subscription"),
        (WAITING, OPENS, "no request is open"),
        (WAITING, ITEMS, "no request is open"),
        (WAITING, WAKES, "no request is open"),
        (WAITING, CANCELS, "no request is open"),
        (WAITING, CONNECTS, "no reconnect wait runs"),
        (&[Done], OPENS, "the stream has ended"),
        (&[Done], ITEMS, "the stream has ended"),
        (&[Done], WAKES, "the stream has ended"),
        (&[Done], CANCELS, "the stream has ended"),
        (&[Done], FARM_WAITS, "the stream has ended"),
        (&[Done], CONNECTS, "the stream has ended"),
    ];

    fn resolve(unc: Unc, kind: K) -> bool {
        match unc {
            Unc::AsBefore => unconfirmed(kind),
            Unc::Confirmed => false,
            Unc::Unconfirmed => true,
        }
    }

    fn wait(wait: Wait) -> std::time::Duration {
        match wait {
            Wait::RecoveryLimit => FARM_RECOVERY_LIMIT,
            Wait::ReopenMinimum => FARM_REOPEN_MINIMUM,
        }
    }

    /// The state and action `row` says follow from a state of `kind` and event `on`.
    fn expected(row: &Row, kind: K, on: E) -> (St, Ac) {
        let next = match row.next {
            Next::Same => state(kind),
            Next::Opening(reopen) => State::Opening(reopen),
            Next::Reading(unc) => State::Reading(SUB, opened(), resolve(unc, kind)),
            Next::Awaiting(unc) => State::Awaiting(opened(), resolve(unc, kind)),
            Next::Waiting(At::Disconnect) => State::Waiting(disconnected()),
            Next::Waiting(At::Read) => State::Waiting(now()),
            Next::Done => State::Done,
        };
        let act = match row.act {
            Act::Open => Action::Open,
            Act::Read(unc) => Action::Read {
                subscription: SUB,
                mark: opened(),
                confirmation: resolve(unc, kind),
            },
            Act::Cancel => Action::Cancel(SUB),
            Act::WaitConnected => Action::WaitConnected,
            Act::WaitFarm(w) => match state(kind) {
                State::Waiting(mark) => Action::WaitFarm(mark, wait(w)),
                other => panic!("a farm wait from {other:?}"),
            },
            Act::Yield(Out::Gap) => Action::Yield(Ok(SubscriptionItem::Gap(Gap::Reconnected))),
            Act::Yield(Out::TheItem) => Action::Yield(Ok(item(on))),
            Act::Yield(Out::The10182) => Action::Yield(Ok(SubscriptionItem::Notice(hmds_ended()))),
            Act::Yield(Out::TheError) => Action::Yield(Err(error(on))),
            Act::End => Action::End,
        };
        (next, act)
    }

    fn gap_outcome(kind: K) -> String {
        match kind {
            Awaiting | AwaitingUnconfirmed => format!("{:?}", (St::Done, Ac::End)),
            _ => {
                let outcome = format!("{:?}", step(state(kind), Ev::Polled, FARM_RECOVERY_LIMIT));
                take_gaps();
                outcome
            }
        }
    }

    #[test]
    fn every_state_and_event_is_one_row_or_one_gap() {
        for &kind in STATES {
            for &on in EVENTS {
                let rows: Vec<&Row> = ROWS.iter().filter(|row| row.states.contains(&kind) && row.events.contains(&on)).collect();
                let gaps = GAPS
                    .iter()
                    .filter(|(states, events, _)| states.contains(&kind) && events.contains(&on))
                    .count();
                assert_eq!(rows.len() + gaps, 1, "{kind:?} + {on:?}: {} rows, {gaps} gaps", rows.len());

                take_gaps();
                let actual = format!("{:?}", step(state(kind), event(on), FARM_RECOVERY_LIMIT));
                let logged = take_gaps();
                let (expected, gaps_expected) = match rows.first() {
                    Some(row) => (format!("{:?}", expected(row, kind, on)), usize::from(row.logs_gap)),
                    None => (gap_outcome(kind), 1),
                };
                // `Error` is not `PartialEq`; its `Debug` form names the variant.
                assert_eq!(actual, expected, "{kind:?} + {on:?}");
                assert_eq!(logged.len(), gaps_expected, "{kind:?} + {on:?}: gaps logged {logged:?}");
                assert!(logged.iter().all(|gap| gap.starts_with("spec gap: resubscribe: state ")), "{logged:?}");
            }
        }
    }

    #[test]
    fn rows_cite_evidence() {
        for row in ROWS {
            spec_evidence::check(&format!("{:?} {:?}", row.states, row.events), row.evidence);
        }
        for (code, reply, evidence) in STREAM_CODES {
            spec_evidence::check(&format!("{code} {reply:?}"), evidence);
        }
    }

    #[test]
    fn stream_codes_are_the_listed_ones() {
        let listed = |wanted: Reply| {
            STREAM_CODES
                .iter()
                .filter(|(_, reply, _)| *reply == wanted)
                .map(|(code, _, _)| *code)
                .collect::<Vec<_>>()
        };
        assert_eq!(listed(Reply::Notice), STREAM_NOTICES);
        assert_eq!(listed(Reply::Error), STREAM_ERRORS);
    }

    /// Each listed code is read without a gap, as a notice or as an error.
    #[test]
    fn listed_codes_log_no_gap() {
        for (code, reply, _) in STREAM_CODES {
            let notice = test_notice(*code, "listed");
            let read = match reply {
                Reply::Notice => Read::Item(SubscriptionItem::Notice(notice), false),
                Reply::Error => Read::Failed(Error::Notice(notice)),
            };
            take_gaps();
            let _ = step(State::Awaiting(opened(), false), Ev::Read(SUB, read), FARM_RECOVERY_LIMIT);
            assert_eq!(take_gaps(), Vec::<String>::new(), "{code} {reply:?}");
        }
    }

    fn state_name(kind: K) -> &'static str {
        match kind {
            OpeningNormal => "opening",
            OpeningTransport => "reopening after a reconnect",
            OpeningUnconfirmed => "reopening unconfirmed",
            Reading => "holding",
            ReadingUnconfirmed => "holding unconfirmed",
            Awaiting => "reading",
            AwaitingUnconfirmed => "reading unconfirmed",
            WaitingFarmDown => "waiting (farm down)",
            WaitingNoFarmDown => "waiting (no farm down)",
            Done => "ended",
        }
    }

    fn event_name(on: E) -> &'static str {
        match on {
            Polled => "caller polls",
            Subscribed => "request sent",
            OpenLost => "connection lost while sending",
            OpenFailed => "send failed",
            Data => "data",
            SnapshotEnd => "a snapshot's last item",
            ListedNotice => "listed notice",
            UnlistedNotice => "unlisted notice",
            LagGap => "lag gap",
            Reconnect => "connection lost",
            FarmEndedMarked => "10182",
            FarmEndedUnmarked => "10182 with no mark",
            ListedError => "listed error",
            UnlistedError => "unlisted error",
            LibraryError => "library error",
            End => "subscription ended",
            WokenConfirmed => "woken by a confirmation",
            WokenNothing => "woken for nothing",
            Cancelled => "cancel written",
            Recovered => "wait ends: confirmed",
            Unconfirmed => "wait ends: farm inactive",
            TimedOut => "wait ends: timed out",
            SessionEnded => "wait ends: session ended",
            Connected => "reconnected",
            ConnectFailed => "reconnect failed",
        }
    }

    fn reopen_name(reopen: Reopen) -> &'static str {
        match reopen {
            Reopen::Normal => state_name(OpeningNormal),
            Reopen::Transport => state_name(OpeningTransport),
            Reopen::BeforeFarmConfirmation => state_name(OpeningUnconfirmed),
        }
    }

    /// A state name with the request's confirmation as a step sets it.
    fn with_unc(confirmed: K, unc: Unc) -> String {
        match unc {
            Unc::Confirmed => state_name(confirmed).to_string(),
            Unc::Unconfirmed => format!("{} unconfirmed", state_name(confirmed)),
            Unc::AsBefore => format!("{} (unconfirmed kept)", state_name(confirmed)),
        }
    }

    fn next_name(next: Next) -> String {
        match next {
            Next::Same => "same".to_string(),
            Next::Opening(reopen) => reopen_name(reopen).to_string(),
            Next::Reading(unc) => with_unc(Reading, unc),
            Next::Awaiting(unc) => with_unc(Awaiting, unc),
            Next::Waiting(At::Disconnect) => "waiting (marked at the 10182)".to_string(),
            Next::Waiting(At::Read) => "waiting (marked at the read)".to_string(),
            Next::Done => state_name(Done).to_string(),
        }
    }

    fn act_name(act: Act) -> String {
        match act {
            Act::Open => "send the request".to_string(),
            Act::Read(Unc::Confirmed) => "read".to_string(),
            Act::Read(Unc::Unconfirmed) => "read; wake on a confirmation".to_string(),
            Act::Read(Unc::AsBefore) => "read; wake on a confirmation if unconfirmed".to_string(),
            Act::Cancel => "cancel".to_string(),
            Act::WaitConnected => "wait for the reconnect".to_string(),
            Act::WaitFarm(w) => {
                let secs = wait(w).as_secs();
                if secs.is_multiple_of(60) {
                    format!("wait for the farms, up to {} min", secs / 60)
                } else {
                    format!("wait for the farms, up to {secs} s")
                }
            }
            Act::Yield(Out::Gap) => "yield `Gap::Reconnected`".to_string(),
            Act::Yield(Out::TheItem) => "yield the item".to_string(),
            Act::Yield(Out::The10182) => "yield the 10182".to_string(),
            Act::Yield(Out::TheError) => "yield the error".to_string(),
            Act::End => "end the stream".to_string(),
        }
    }

    fn joined<T: Copy>(items: &[T], name: impl Fn(T) -> &'static str) -> String {
        items.iter().map(|&item| name(item)).collect::<Vec<_>>().join(", ")
    }

    /// The transition table, from the data the test compares.
    fn render_rows() -> String {
        let mut table = String::from("| In states | On event | Next state | Action | Evidence |\n| --- | --- | --- | --- | --- |\n");
        for row in ROWS {
            let gap = if row.logs_gap { "; log a spec gap" } else { "" };
            table += &format!(
                "| {} | {} | {} | {}{gap} | {} |\n",
                joined(row.states, state_name),
                joined(row.events, event_name),
                next_name(row.next),
                act_name(row.act),
                spec_evidence::cell(row.evidence)
            );
        }
        table
    }

    fn render_gaps() -> String {
        let mut table = format!(
            "<details>\n<summary>The {} groups of pairs no driver produces</summary>\n\n| In states | On events | Why no driver produces it |\n| --- | --- | --- |\n",
            GAPS.len()
        );
        for (states, events, why) in GAPS {
            table += &format!("| {} | {} | {why} |\n", joined(states, state_name), joined(events, event_name));
        }
        table + "\n</details>\n"
    }

    fn render_codes() -> String {
        let read_as = |reply| match reply {
            Reply::Notice => "notice: yielded",
            Reply::Error => "error: ends the stream",
        };
        let mut table = String::from("| Code from TWS | Read as | Evidence |\n| --- | --- | --- |\n");
        for (code, reply, evidence) in STREAM_CODES {
            table += &format!("| {code} | {} | {} |\n", read_as(*reply), spec_evidence::cell(evidence));
        }
        table += &format!(
            "| any warning or data advisory (`Notice::category()`) | {} | {} |\n",
            read_as(Reply::Notice),
            spec_evidence::cell(&[ROUTINE])
        );
        table
    }

    #[test]
    fn docs_mirror_the_table() {
        spec_evidence::assert_mirrored("resubscribe", &render_rows());
        spec_evidence::assert_mirrored("resubscribe gap", &render_gaps());
        spec_evidence::assert_mirrored("stream code", &render_codes());
    }

    #[test]
    fn read_sorts_what_the_subscription_returned() {
        let read = |next: Option<Result<SubscriptionItem<i32>, Error>>, at_disconnect| format!("{:?}", Read::new(next, true, at_disconnect, now));
        let refused = test_notice(420, "Invalid Real-time Query");

        assert_eq!(
            read(Some(Ok(SubscriptionItem::Data(1))), None),
            format!("{:?}", Read::Item(SubscriptionItem::Data(1), true))
        );
        assert_eq!(read(Some(Err(Error::ConnectionReset)), None), format!("{:?}", Read::<i32>::Reconnect));
        assert_eq!(
            read(Some(Err(Error::Notice(hmds_ended()))), Some(disconnected())),
            format!(
                "{:?}",
                Read::<i32>::WaitForFarm {
                    notice: hmds_ended(),
                    at_disconnect: Some(disconnected()),
                    now: now()
                }
            )
        );
        assert_eq!(
            read(Some(Err(Error::Notice(refused.clone()))), None),
            format!("{:?}", Read::<i32>::Failed(Error::Notice(refused)))
        );
        assert_eq!(read(None, None), format!("{:?}", Read::<i32>::End));
    }

    /// A stream that reads only routine notices logs no gap: every data
    /// advisory, and warnings across the band, including codes above IB's
    /// published table.
    #[test]
    fn routine_notices_log_no_gap() {
        let warnings = [*WARNING_CODE_RANGE.start(), 2150, 2169, 2176, *WARNING_CODE_RANGE.end()];
        for code in DATA_ADVISORY_CODES.iter().copied().chain(warnings) {
            let notice = test_notice(code, "routine");
            let read = Read::Item(SubscriptionItem::Notice(notice), false);
            take_gaps();
            let _ = step(State::Awaiting(opened(), false), Ev::Read(SUB, read), FARM_RECOVERY_LIMIT);
            assert_eq!(take_gaps(), Vec::<String>::new(), "{code}");
        }
    }

    /// The TWS texts the table's events carry are as the wire facts record them.
    #[test]
    fn sample_texts_are_recorded() {
        let texts = [
            (item(ListedNotice), OUTAGE_STREAMS),
            (SubscriptionItem::Notice(hmds_ended()), OUTAGE_STREAMS),
        ];
        for (text, evidence) in texts {
            let SubscriptionItem::Notice(notice) = text else {
                panic!("a notice");
            };
            spec_evidence::check_recorded(&notice.code.to_string(), &notice.message, &[evidence]);
        }
    }

    /// The gap for an unlisted code names the code and its text.
    #[test]
    fn unlisted_code_gap_names_the_code_and_text() {
        take_gaps();
        let _ = step(state(AwaitingUnconfirmed), event(UnlistedError), FARM_RECOVERY_LIMIT);
        assert_eq!(
            take_gaps(),
            [format!(
                "spec gap: resubscribe: state Awaiting({:?}, unconfirmed: true), event Read(Failed(notice 9999 \"an error no wire fact describes\"))",
                opened()
            )]
        );
    }
}
