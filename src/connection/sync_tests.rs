use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use time_tz::timezones;

use super::*;
use crate::client::ids::RequestId;
use crate::client::sync::Client;
use crate::common::test_utils::helpers::{
    assert_startup_stall, binary_text, error_frame, handshake_frames, handshake_response_frame, managed_accounts_frame, next_valid_id_frame,
    wait_for, TEST_ACCOUNT,
};
use crate::market_data::realtime::common::encode_request_market_data_type;
use crate::market_data::MarketDataType;
use crate::messages::{encode_raw_length, IncomingMessages};
use crate::server_versions;
use crate::transport::sync::{Io, MemoryStream, Reconnect, ShutdownSignal, Stream, TcpMessageBus, STARTUP_TIMEOUT_LIMIT};
use crate::transport::MessageBus;

const CLIENT_ID: i32 = 100;
const SERVER_VERSION: i32 = server_versions::PROTOBUF_REST_MESSAGES_3;

fn push_handshake(stream: &MemoryStream) {
    push_handshake_in_zone(stream, "EST");
}

fn push_handshake_in_zone(stream: &MemoryStream, zone: &str) {
    for frame in handshake_frames(SERVER_VERSION, zone, 90) {
        stream.push_inbound(frame);
    }
}

/// `-2` is the clean-shutdown sentinel TWS sends when it wants the client
/// to stop reading. The dispatcher detects it via `is_shutdown()` and exits
/// without touching the reconnect path.
fn shutdown_frame() -> Vec<u8> {
    binary_text(IncomingMessages::Shutdown as i32, "1\0")
}

#[test]
fn establish_connection_rejects_pre_protobuf_server() {
    let stream = MemoryStream::default();
    let connection = Connection::stubbed(stream.clone(), CLIENT_ID);

    let too_old = server_versions::PROTOBUF_REST_MESSAGES_3 - 1;
    stream.push_inbound(handshake_response_frame(too_old, "EST"));

    let err = connection.establish_connection().expect_err("must reject old server");
    match err {
        crate::errors::Error::ServerVersion {
            required,
            actual: got,
            feature: ref msg,
        } => {
            assert_eq!(required, server_versions::PROTOBUF_REST_MESSAGES_3);
            assert_eq!(got, too_old);
            assert!(msg.contains("protobuf"), "message should mention protobuf: {msg}");
        }
        other => panic!("expected Error::ServerVersion, got {other:?}"),
    }

    // We must not have sent the StartApi request: only the handshake bytes reach the wire.
    let captured = stream.captured();
    let expected = connection.connection_handler.format_handshake();
    assert_eq!(captured, expected, "no bytes should follow the handshake when version check fails");
}

#[test]
fn establish_connection_populates_metadata() {
    let stream = MemoryStream::default();
    let connection = Connection::stubbed(stream.clone(), CLIENT_ID);
    push_handshake(&stream);

    connection.establish_connection().expect("establish_connection failed");

    assert_eq!(connection.client_id, CLIENT_ID);
    assert_eq!(connection.server_version(), SERVER_VERSION);

    let metadata = connection.connection_metadata();
    assert_eq!(metadata.next_order_id, 90);
    assert_eq!(metadata.managed_accounts, TEST_ACCOUNT);
    assert_eq!(metadata.time_zone, Some(timezones::db::america::NEW_YORK));
}

#[test]
fn establish_connection_tolerates_unknown_time_zone() {
    let stream = MemoryStream::default();
    let connection = Connection::stubbed(stream.clone(), CLIENT_ID);
    push_handshake_in_zone(&stream, "Bogus Standard Time");

    connection.establish_connection().expect("unknown zone must not fail the handshake");

    let metadata = connection.connection_metadata();
    assert_eq!(metadata.time_zone, None);
    assert_eq!(metadata.connection_time, None);
    assert_eq!(metadata.managed_accounts, TEST_ACCOUNT);
}

#[test]
fn reconnect_retries_after_transient_handshake_failure() {
    let stream = MemoryStream::default();
    let connection = Connection::stubbed(stream.clone(), CLIENT_ID);

    push_handshake(&stream);
    connection.establish_connection().expect("initial establish_connection failed");

    let too_old = server_versions::PROTOBUF_REST_MESSAGES_3 - 1;
    stream.push_inbound(handshake_response_frame(too_old, "EST"));
    push_handshake(&stream);

    connection.reconnect().expect("reconnect must retry a failed handshake");

    assert_eq!(connection.server_version(), SERVER_VERSION);
    let metadata = connection.connection_metadata();
    assert_eq!(metadata.next_order_id, 90);
    assert_eq!(metadata.managed_accounts, TEST_ACCOUNT);
}

/// TWS does not keep the market data type across reconnects, so a reconnect
/// must re-send the remembered request after the handshake. Nothing is sent
/// until one has been remembered.
#[test]
fn reconnect_replays_market_data_type() {
    let stream = MemoryStream::default();
    let connection = Connection::stubbed(stream.clone(), CLIENT_ID);

    let session_start = [
        connection.connection_handler.format_handshake(),
        encode_raw_length(&connection.connection_handler.format_start_api(CLIENT_ID)),
    ]
    .concat();

    push_handshake(&stream);
    connection.establish_connection().expect("initial establish_connection failed");
    assert_eq!(stream.captured(), session_start, "nothing remembered: only the session start is sent");

    let packet = encode_request_market_data_type(MarketDataType::Delayed).expect("encode");
    connection.remember_market_data_type(packet.clone());

    push_handshake(&stream);
    connection.reconnect().expect("reconnect failed");

    let expected = [session_start.clone(), session_start, encode_raw_length(&packet)].concat();
    assert_eq!(
        stream.captured(),
        expected,
        "the reconnect must re-send the market data type after the session start"
    );
}

#[test]
fn disconnect_completes() {
    let (client, stream) = make_client();

    stream.push_inbound(shutdown_frame());
    let start = Instant::now();
    client.disconnect();

    assert!(start.elapsed() < Duration::from_secs(2), "disconnect did not complete in time");
    assert!(!client.is_connected());
}

#[test]
fn disconnect_is_idempotent() {
    let (client, stream) = make_client();

    stream.push_inbound(shutdown_frame());
    let start = Instant::now();
    client.disconnect();
    client.disconnect();

    assert!(start.elapsed() < Duration::from_secs(2), "repeated disconnect did not complete in time");
    assert!(!client.is_connected());
}

fn make_client() -> (Client, MemoryStream) {
    let stream = MemoryStream::default();
    let connection = Connection::stubbed(stream.clone(), CLIENT_ID);
    push_handshake(&stream);
    connection.establish_connection().expect("establish_connection failed");
    let server_version = connection.server_version();

    let bus = Arc::new(TcpMessageBus::new(connection));
    bus.process_messages().expect("process_messages");

    let client = Client::stubbed(bus, server_version);
    (client, stream)
}

/// Drive `establish_connection` twice through the same `Connection<S>` with a
/// startup callback attached and a `NoticeStream` subscribed pre-handshake,
/// simulating an initial connect followed by the post-flap reconnect handshake.
/// Both handshakes should re-fire the startup callback AND deliver any 21xx
/// farm-status notices to the same stream (the broadcaster is reused across
/// reconnects because it lives on `Connection`, not on the bus).
#[test]
fn handshake_callbacks_and_notice_stream_survive_reconnect() {
    let stream = MemoryStream::default();
    let mut connection = Connection::stubbed(stream.clone(), CLIENT_ID);

    let startup_count = Arc::new(Mutex::new(0_usize));
    let startup_count_clone = startup_count.clone();

    connection.startup_callback = Some(Arc::new(move |_msg: crate::connection::common::StartupMessage| {
        *startup_count_clone.lock().unwrap() += 1;
    }));

    // Subscribe to the connection's broadcaster BEFORE the handshake — same
    // shape as ClientBuilder::connect_with_notice_stream's pre-bind.
    let notice_rx = connection.notice_broadcaster.subscribe();

    // First handshake: handshake bytes + OpenOrderEnd marker + farm-status notice + NextValidId + ManagedAccounts.
    // OpenOrderEnd is a unit marker (no payload to decode), so the typed
    // callback fires regardless of wire framing.
    let handshake_bytes = handshake_response_frame(SERVER_VERSION, "EST");
    stream.push_inbound(handshake_bytes.clone());
    stream.push_inbound(binary_text(IncomingMessages::OpenOrderEnd as i32, "1\0"));
    stream.push_inbound(error_frame(-1, 2104, "farm OK"));
    stream.push_inbound(next_valid_id_frame(90));
    stream.push_inbound(managed_accounts_frame(TEST_ACCOUNT));

    connection.establish_connection().expect("first establish_connection failed");
    assert_eq!(*startup_count.lock().unwrap(), 1, "startup callback should fire on first handshake");
    let n1 = notice_rx
        .try_recv()
        .expect("first farm-status notice should be on the stream")
        .expect_notice();
    assert_eq!(n1.code, 2104);

    // Second handshake (simulating post-reconnect): same shape.
    stream.push_inbound(handshake_bytes);
    stream.push_inbound(binary_text(IncomingMessages::OpenOrderEnd as i32, "1\0"));
    stream.push_inbound(error_frame(-1, 2106, "HMDS farm OK"));
    stream.push_inbound(next_valid_id_frame(91));
    stream.push_inbound(managed_accounts_frame(TEST_ACCOUNT));

    connection.establish_connection().expect("second establish_connection failed");
    assert_eq!(*startup_count.lock().unwrap(), 2, "startup callback should fire on reconnect handshake");
    let n2 = notice_rx
        .try_recv()
        .expect("second farm-status notice should be on the same stream")
        .expect_notice();
    assert_eq!(n2.code, 2106);
}

/// During a reconnect, any caller of `connection_metadata()` must see cleared
/// state rather than the prior session's `server_version` / `next_order_id` /
/// `managed_accounts`. Sync mirror of the async test.
#[test]
fn reconnect_clears_metadata_while_waiting_for_handshake() {
    let stream = MemoryStream::default();
    let connection = Connection::stubbed(stream.clone(), CLIENT_ID);

    push_handshake(&stream);
    connection.establish_connection().expect("initial establish_connection failed");

    let metadata = connection.connection_metadata();
    assert_eq!(metadata.server_version, SERVER_VERSION);
    assert_eq!(metadata.next_order_id, 90);
    assert_eq!(metadata.managed_accounts, TEST_ACCOUNT);

    let initial_capture_len = stream.captured().len();

    // Spawn reconnect on a thread with no handshake responses queued: it will
    // write the new handshake magic and block on the first read.
    let connection = Arc::new(connection);
    let conn_for_thread = Arc::clone(&connection);
    let reconnect_thread = thread::spawn(move || conn_for_thread.reconnect());

    let deadline = Instant::now() + Duration::from_secs(2);
    while stream.captured().len() == initial_capture_len {
        assert!(Instant::now() < deadline, "reconnect must reach handshake-write phase");
        thread::sleep(Duration::from_millis(5));
    }

    let metadata = connection.connection_metadata();
    assert_eq!(metadata.client_id, CLIENT_ID);
    assert_eq!(metadata.server_version, 0);
    assert_eq!(metadata.next_order_id, 0);
    assert_eq!(metadata.managed_accounts, "");
    assert!(metadata.connection_time.is_none());
    assert!(metadata.time_zone.is_none());

    push_handshake(&stream);

    reconnect_thread.join().expect("reconnect thread panicked").expect("reconnect failed");

    let metadata = connection.connection_metadata();
    assert_eq!(metadata.server_version, SERVER_VERSION);
    assert_eq!(metadata.next_order_id, 90);
    assert_eq!(metadata.managed_accounts, TEST_ACCOUNT);
    assert_eq!(metadata.time_zone, Some(timezones::db::america::NEW_YORK));
}

/// A closed stream surfaces `Io(UnexpectedEof)` from `read_message`, which
/// `handshake` must translate to `Error::ConnectionRejected` — the
/// user-visible signal for a host allow-list mismatch.
#[test]
fn handshake_unexpected_eof_returns_connection_rejected() {
    let stream = MemoryStream::default();
    let connection = Connection::stubbed(stream.clone(), CLIENT_ID);

    // EOF before any handshake response: read_message → UnexpectedEof.
    stream.hang_up();

    let err = connection.handshake().expect_err("must surface rejection error");
    match err {
        crate::errors::Error::ConnectionRejected(ref msg) => {
            assert!(msg.contains("server may be rejecting"), "unexpected message: {msg}");
        }
        other => panic!("expected Error::ConnectionRejected, got {other:?}"),
    }
}

/// Socket whose reads time out `timeouts_per_frame` times before each frame,
/// like a `TcpSocket` whose 1s read timeout fires while a loaded gateway is
/// slow to answer. Delegates to a `MemoryStream` once the timeouts are spent.
#[derive(Debug)]
struct SlowSocket {
    stream: MemoryStream,
    timeouts_per_frame: u32,
    pending: AtomicU32,
    reads: AtomicU32,
}

impl SlowSocket {
    fn new(stream: MemoryStream, timeouts_per_frame: u32) -> Self {
        Self {
            stream,
            timeouts_per_frame,
            pending: AtomicU32::new(timeouts_per_frame),
            reads: AtomicU32::new(0),
        }
    }
}

impl Io for SlowSocket {
    fn read_message(&self) -> Result<Vec<u8>, Error> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        if self.pending.load(Ordering::SeqCst) > 0 {
            self.pending.fetch_sub(1, Ordering::SeqCst);
            return Err(Error::Io(std::io::Error::new(std::io::ErrorKind::WouldBlock, "read timed out")));
        }
        self.pending.store(self.timeouts_per_frame, Ordering::SeqCst);
        self.stream.read_message()
    }

    fn write_all(&self, buf: &[u8]) -> Result<(), Error> {
        self.stream.write_all(buf)
    }

    fn close(&self) {
        self.stream.close()
    }
}

impl Reconnect for SlowSocket {
    fn reconnect(&self) -> Result<(), Error> {
        Ok(())
    }

    fn sleep(&self, _duration: Duration, _shutdown: &ShutdownSignal) {}
}

impl Stream for SlowSocket {}

/// A gateway slower than one read timeout must not fail connect: each startup
/// read waits out the timeouts (macOS reports them as `WouldBlock`).
#[test]
fn establish_connection_waits_out_read_timeouts() {
    let stream = MemoryStream::default();
    let connection = Connection::stubbed(SlowSocket::new(stream.clone(), 3), CLIENT_ID);
    push_handshake(&stream);

    connection.establish_connection().expect("read timeouts must not fail connect");

    let metadata = connection.connection_metadata();
    assert_eq!(metadata.server_version, SERVER_VERSION);
    assert_eq!(metadata.next_order_id, 90);
    assert_eq!(metadata.managed_accounts, TEST_ACCOUNT);
}

/// A gateway that never answers fails connect with `TimedOut` after
/// [`STARTUP_TIMEOUT_LIMIT`] read timeouts rather than hanging.
#[test]
fn establish_connection_times_out_when_gateway_silent() {
    let stream = MemoryStream::default();
    let connection = Connection::stubbed(SlowSocket::new(stream, u32::MAX), CLIENT_ID);

    let err = connection.establish_connection().expect_err("silent gateway must fail connect");
    assert_startup_stall(&err);
    assert_eq!(connection.socket.reads.load(Ordering::SeqCst), STARTUP_TIMEOUT_LIMIT);
}

/// Socket for the shutdown-during-reconnect tests. Reads and writes delegate
/// to a `MemoryStream` and the backoff wait goes through the production
/// `ShutdownSignal`, so the loop spends its time exactly where the shutdown
/// has to be observed. `reconnect` either fails immediately (TWS stays down)
/// or waits for the test to open the gate and then succeeds.
///
/// Cloning yields another handle to the same state, so the test keeps one
/// while the connection owns the other.
#[derive(Clone, Debug)]
struct TestSocket {
    stream: MemoryStream,
    state: Arc<SocketState>,
}

#[derive(Debug)]
struct SocketState {
    sleep_started: AtomicBool,
    reconnect_started: AtomicBool,
    /// `Some`: `reconnect` waits on the gate, then succeeds. `None`: it fails
    /// immediately.
    gate: Option<(Mutex<bool>, Condvar)>,
}

impl TestSocket {
    fn unreachable(stream: MemoryStream) -> Self {
        Self::new(stream, None)
    }

    fn gated(stream: MemoryStream) -> Self {
        Self::new(stream, Some((Mutex::new(false), Condvar::new())))
    }

    fn new(stream: MemoryStream, gate: Option<(Mutex<bool>, Condvar)>) -> Self {
        Self {
            stream,
            state: Arc::new(SocketState {
                sleep_started: AtomicBool::new(false),
                reconnect_started: AtomicBool::new(false),
                gate,
            }),
        }
    }

    /// Let the pending `reconnect` complete.
    fn release(&self) {
        let (open, opened) = self.state.gate.as_ref().expect("socket has no gate");
        *open.lock().unwrap() = true;
        opened.notify_all();
    }

    fn sleep_started(&self) -> bool {
        self.state.sleep_started.load(Ordering::SeqCst)
    }

    fn reconnect_started(&self) -> bool {
        self.state.reconnect_started.load(Ordering::SeqCst)
    }
}

impl Io for TestSocket {
    fn read_message(&self) -> Result<Vec<u8>, Error> {
        self.stream.read_message()
    }

    fn write_all(&self, buf: &[u8]) -> Result<(), Error> {
        self.stream.write_all(buf)
    }

    fn close(&self) {
        self.stream.close()
    }
}

impl Reconnect for TestSocket {
    fn reconnect(&self) -> Result<(), Error> {
        self.state.reconnect_started.store(true, Ordering::SeqCst);
        let Some((open, opened)) = self.state.gate.as_ref() else {
            return Err(Error::Io(std::io::Error::new(
                std::io::ErrorKind::ConnectionRefused,
                "simulated connect failure",
            )));
        };
        let mut open = open.lock().unwrap();
        while !*open {
            open = opened.wait(open).unwrap();
        }
        Ok(())
    }

    fn sleep(&self, duration: Duration, shutdown: &ShutdownSignal) {
        self.state.sleep_started.store(true, Ordering::SeqCst);
        shutdown.wait_timeout(duration)
    }
}

impl Stream for TestSocket {}

/// A shutdown requested while `reconnect` is waiting out its backoff must end
/// the wait and return `Error::Shutdown`, not run the whole Fibonacci
/// schedule. With `max_reconnect_attempts = None` the pre-fix loop never
/// returned at all, so the receive timeout is what fails a regression.
#[test]
fn reconnect_returns_shutdown_while_waiting_out_backoff() {
    let stream = MemoryStream::default();
    let socket = TestSocket::unreachable(stream);
    let mut connection = Connection::stubbed(socket.clone(), CLIENT_ID);
    connection.max_reconnect_attempts = None;

    let connection = Arc::new(connection);
    let shutdown = connection.shutdown_signal();

    let (sender, receiver) = std::sync::mpsc::channel();
    let conn_for_thread = Arc::clone(&connection);
    thread::spawn(move || {
        let _ = sender.send(conn_for_thread.reconnect());
    });

    // The first backoff delay is a second; request shutdown well inside it.
    wait_for("reconnect backoff to start", || socket.sleep_started());
    let requested_at = Instant::now();
    shutdown.request();

    let result = receiver.recv_timeout(Duration::from_secs(5)).expect("reconnect did not return");
    assert!(matches!(result, Err(Error::Shutdown)), "expected Error::Shutdown, got {result:?}");
    // The wait is against a 1 s backoff, so a few hundred milliseconds is
    // slack enough under load while still failing a non-interruptible wait.
    assert!(
        requested_at.elapsed() < Duration::from_millis(250),
        "reconnect waited out the backoff: {:?}",
        requested_at.elapsed()
    );
    assert!(!socket.reconnect_started(), "reconnect must not attempt a connect after shutdown");
}

/// The dispatcher must stop promptly when shutdown is requested while it is
/// inside `reconnect`, instead of blocking `ensure_shutdown` (and so
/// `Client::drop`) until every backoff attempt is exhausted.
#[test]
fn dispatcher_exits_when_shutdown_requested_during_reconnect() {
    let stream = MemoryStream::default();
    let socket = TestSocket::unreachable(stream.clone());
    let connection = Connection::stubbed(socket.clone(), CLIENT_ID);

    push_handshake(&stream);
    connection.establish_connection().expect("establish_connection failed");

    let bus = Arc::new(TcpMessageBus::new(connection));
    bus.process_messages().expect("process_messages");

    // Break the read: the dispatcher enters reconnect and waits out its
    // backoff between failing connects.
    stream.hang_up();
    wait_for("reconnect backoff to start", || socket.sleep_started());

    let (sender, receiver) = std::sync::mpsc::channel();
    let bus_for_thread = Arc::clone(&bus);
    let requested_at = Instant::now();
    thread::spawn(move || {
        MessageBus::ensure_shutdown(&*bus_for_thread);
        let _ = sender.send(());
    });

    receiver.recv_timeout(Duration::from_secs(5)).expect("ensure_shutdown did not return");
    // The wait is against a 1 s backoff, so a few hundred milliseconds is
    // slack enough under load while still failing a non-interruptible wait.
    assert!(
        requested_at.elapsed() < Duration::from_millis(250),
        "ensure_shutdown waited out the backoff: {:?}",
        requested_at.elapsed()
    );
    assert!(!socket.reconnect_started(), "reconnect must not attempt a connect after shutdown");
    assert!(!MessageBus::is_connected(&*bus));
}

/// Sync mirror of the async dispatcher test: a shutdown requested while a
/// connect is in flight must still stop the dispatcher, even though that
/// connect - and the handshake replay behind it - then succeeds.
///
/// Covers the path rather than the early-exit check itself: without the check
/// the dispatcher still exits, one read later, when the next read finds the
/// stream closed and the shutdown flag set.
#[test]
fn dispatcher_exits_when_shutdown_requested_during_a_successful_reconnect() {
    let stream = MemoryStream::default();
    let socket = TestSocket::gated(stream.clone());
    let connection = Connection::stubbed(socket.clone(), CLIENT_ID);

    push_handshake(&stream);
    connection.establish_connection().expect("establish_connection failed");
    let shutdown = connection.shutdown_signal();

    let bus = Arc::new(TcpMessageBus::new(connection));
    bus.process_messages().expect("process_messages");

    // Break the read: the dispatcher enters reconnect, waits out its backoff
    // and blocks on the gated connect.
    stream.hang_up();
    wait_for("reconnect to start", || socket.reconnect_started());

    // Queue the handshake the post-reconnect session replays, then request
    // shutdown (ensure_shutdown joins the dispatcher, so it runs on its own
    // thread) and only then let the connect succeed.
    push_handshake(&stream);
    let (sender, receiver) = std::sync::mpsc::channel();
    let bus_for_thread = Arc::clone(&bus);
    thread::spawn(move || {
        MessageBus::ensure_shutdown(&*bus_for_thread);
        let _ = sender.send(());
    });

    wait_for("shutdown to be requested", || shutdown.is_requested());
    socket.release();

    receiver.recv_timeout(Duration::from_secs(5)).expect("ensure_shutdown did not return");
    assert!(!MessageBus::is_connected(&*bus));
}

/// A subscription in flight when the connection drops must be failed with
/// `Error::ConnectionReset` before the reconnect runs, not after it: nothing
/// it waits for can arrive on the dead session, and the reconnect can take
/// minutes (forever with `reconnect_forever`). The receive timeout is what
/// fails a regression, which would otherwise hang until the gate opens.
///
/// The session stays disconnected for that whole window, so a caller that
/// polls `is_connected` before registering a request cannot create one in a
/// window where the channels are about to be cleared.
#[test]
fn in_flight_subscription_is_reset_before_the_reconnect_completes() {
    let stream = MemoryStream::default();
    let socket = TestSocket::gated(stream.clone());
    let connection = Connection::stubbed(socket.clone(), CLIENT_ID);

    push_handshake(&stream);
    connection.establish_connection().expect("establish_connection failed");

    let bus = Arc::new(TcpMessageBus::new(connection));
    bus.process_messages().expect("process_messages");
    let message_bus: &dyn MessageBus = bus.as_ref();

    let subscription = message_bus.send_request(RequestId::nth(0), b"req-bytes").expect("send_request");

    // Break the read: the dispatcher enters reconnect and blocks on the gated
    // connect, which only `release` below completes.
    stream.hang_up();
    wait_for("reconnect to start", || socket.reconnect_started());

    let item = subscription
        .next_timeout(Duration::from_secs(5))
        .expect("subscription was not notified during the reconnect");
    assert!(matches!(item, Err(Error::ConnectionReset)), "expected ConnectionReset, got {item:?}");
    assert!(!MessageBus::is_connected(&*bus), "session reported connected during the reconnect");

    // Let the connect and its handshake replay succeed.
    stream.reopen();
    push_handshake(&stream);
    socket.release();

    wait_for("session to report connected", || MessageBus::is_connected(&*bus));

    MessageBus::ensure_shutdown(&*bus);
}

/// How many times `request` has been written to the stream.
fn count_writes(stream: &MemoryStream, request: &[u8]) -> usize {
    let captured = stream.captured();
    captured.windows(request.len()).filter(|window| *window == request).count()
}

/// A one-shot request in flight when the connection drops is retried, not
/// failed: the reset wakes it, `wait_connected` holds the retry until the
/// handshake has replayed, and the resend is answered on the new session.
///
/// Without the wait the retry would meet the send gate and spend every attempt
/// while the reconnect was still running.
#[test]
fn one_shot_request_is_retried_after_the_reconnect() {
    let stream = MemoryStream::default();
    let socket = TestSocket::gated(stream.clone());
    let connection = Connection::stubbed(socket.clone(), CLIENT_ID);

    push_handshake(&stream);
    connection.establish_connection().expect("establish_connection failed");
    let server_version = connection.server_version();

    let bus = Arc::new(TcpMessageBus::new(connection));
    bus.process_messages().expect("process_messages");
    let client = Arc::new(Client::stubbed(bus.clone(), server_version));

    let request = crate::accounts::common::encode_request_managed_accounts().expect("encode");
    let (sender, receiver) = std::sync::mpsc::channel();
    let caller = Arc::clone(&client);
    thread::spawn(move || {
        let _ = sender.send(caller.managed_accounts());
    });

    wait_for("the first request", || count_writes(&stream, &request) == 1);

    // Break the connection while the one-shot is waiting for its answer.
    stream.hang_up();
    wait_for("reconnect to start", || socket.reconnect_started());

    // Nothing was resent into the reconnect: the retry is parked in
    // `wait_connected`.
    assert_eq!(count_writes(&stream, &request), 1, "the retry must not write while disconnected");

    stream.reopen();
    push_handshake(&stream);
    socket.release();

    wait_for("the retried request", || count_writes(&stream, &request) == 2);
    stream.push_inbound(managed_accounts_frame(TEST_ACCOUNT));

    let accounts = receiver
        .recv_timeout(Duration::from_secs(10))
        .expect("managed_accounts did not return")
        .expect("managed_accounts failed");
    assert_eq!(accounts, vec![TEST_ACCOUNT.to_string()]);

    MessageBus::ensure_shutdown(&*bus);
}

const CLIENT_ID_IN_USE: &str = "Unable to connect as the client id is already in use. Retry with a unique client id.";

/// TWS's answer to a held client id: the ack, then one 326 frame (live,
/// server 226), then it closes the socket.
fn push_client_id_in_use(stream: &MemoryStream) {
    stream.push_inbound(handshake_response_frame(SERVER_VERSION, "EST"));
    stream.push_inbound(error_frame(-1, 326, CLIENT_ID_IN_USE));
    stream.push_hang_up();
}

#[test]
fn establish_connection_reports_client_id_in_use() {
    let stream = MemoryStream::default();
    let connection = Connection::stubbed(stream.clone(), CLIENT_ID);
    push_client_id_in_use(&stream);

    let err = connection.establish_connection().expect_err("must refuse a held client id");

    assert!(matches!(err, Error::ClientIdInUse { client_id: CLIENT_ID }), "got {err:?}");
}

/// After a dropped connection TWS can hold the old session for a while; the
/// reconnect keeps trying until it lets go. Pins that 326 stays retryable
/// there; it passes without the handshake check too.
#[test]
fn reconnect_retries_client_id_in_use() {
    let stream = MemoryStream::default();
    let connection = Connection::stubbed(stream.clone(), CLIENT_ID);
    push_handshake(&stream);
    connection.establish_connection().expect("initial establish_connection failed");

    push_client_id_in_use(&stream);
    push_handshake(&stream);

    connection.reconnect().expect("reconnect must retry a held client id");
    assert_eq!(connection.connection_metadata().next_order_id, 90);
}

#[test]
fn reconnect_gives_up_with_client_id_in_use() {
    let stream = MemoryStream::default();
    let connection = Connection::stubbed(stream.clone(), CLIENT_ID);
    push_handshake(&stream);
    connection.establish_connection().expect("initial establish_connection failed");

    for _ in 0..MAX_RECONNECT_ATTEMPTS {
        push_client_id_in_use(&stream);
    }

    let err = connection.reconnect().expect_err("every attempt met a held id");
    assert!(matches!(err, Error::ClientIdInUse { client_id: CLIENT_ID }), "got {err:?}");
}

/// The retry loop on a fake clock: each attempt's outcome and whether it
/// delivered notice 10141, the budget, then the result and the sleeps taken.
#[test]
fn retry_connect_paces_startup_refusals_within_the_budget() {
    use std::cell::{Cell, RefCell};
    use std::io::ErrorKind;

    let secs = Duration::from_secs_f64;
    type Outcome = (fn() -> Result<u8, Error>, bool);
    type Case = (&'static str, Vec<Outcome>, Duration, &'static str, Vec<Duration>);
    let refused: Outcome = (|| Err(Error::Io(std::io::Error::from(ErrorKind::ConnectionRefused))), false);
    let disclaimer: Outcome = (|| Err(Error::Io(std::io::Error::from(ErrorKind::UnexpectedEof))), true);
    let cases: [Case; 7] = [
        (
            "refused, reset, then connected",
            vec![
                refused,
                (|| Err(Error::Io(std::io::Error::from(ErrorKind::ConnectionReset))), false),
                (|| Ok(1), false),
            ],
            secs(60.0),
            "Ok(1)",
            vec![secs(1.0), secs(2.0)],
        ),
        (
            "refused until the budget ends: the last wait is cut, the last attempt still runs",
            vec![refused; 4],
            secs(2.5),
            "connection refused",
            vec![secs(1.0), secs(1.5)],
        ),
        (
            "a handshake closed after notice 10141, then connected",
            vec![(|| Err(Error::ConnectionRejected("eof".into())), true), (|| Ok(2), false)],
            secs(60.0),
            "Ok(2)",
            vec![secs(1.0)],
        ),
        (
            "notice 10141 on every attempt until the budget ends: the error is the notice",
            vec![disclaimer; 4],
            secs(2.5),
            "[10141] Paper trading disclaimer must first be accepted for API connection.",
            vec![secs(1.0), secs(1.5)],
        ),
        (
            "notice 10141, then refused until the budget ends: the error is the notice",
            vec![disclaimer, refused, refused, refused],
            secs(2.5),
            "[10141] Paper trading disclaimer must first be accepted for API connection.",
            vec![secs(1.0), secs(1.5)],
        ),
        (
            "client id in use",
            vec![(|| Err(Error::ClientIdInUse { client_id: 100 }), false)],
            secs(60.0),
            "client id 100",
            vec![],
        ),
        (
            "closed handshake",
            vec![(|| Err(Error::ConnectionRejected("eof".into())), false)],
            secs(60.0),
            "connection rejected",
            vec![],
        ),
    ];
    for (name, outcomes, budget, expected, expected_sleeps) in cases {
        let attempt = Cell::new(0);
        let slept = RefCell::new(Vec::new());
        let result = retry_connect(
            budget,
            || {
                let (outcome, _) = outcomes[attempt.get()];
                attempt.set(attempt.get() + 1);
                outcome()
            },
            || {
                outcomes[attempt.get() - 1].1.then(|| {
                    crate::common::test_utils::helpers::test_notice(10141, "Paper trading disclaimer must first be accepted for API connection.")
                })
            },
            |delay| slept.borrow_mut().push(delay),
            || slept.borrow().iter().sum(),
        );
        let shown = match result {
            Ok(value) => format!("Ok({value})"),
            Err(e) => e.to_string(),
        };
        assert!(shown.to_lowercase().contains(&expected.to_lowercase()), "{name}: {shown}");
        assert_eq!(*slept.borrow(), expected_sleeps, "{name}: sleeps");
        assert_eq!(attempt.get(), expected_sleeps.len() + 1, "{name}: attempts");
    }
}
