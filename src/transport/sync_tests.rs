use super::*;
use crate::client::id_generator::ClientIdManager;
use crate::client::ids::{OrderId, RequestId};
use crate::client::server_assigned::{ServerAssigned, ServerVersion};
use crate::common::test_utils::helpers::order_status_frame;
use crate::connection::common::{ConnectionHandler, ConnectionProtocol};
use crate::connection::sync::Connection;
use crate::orders::OrderStatusKind;
use crate::subscriptions::DecoderContext;
use crate::tests::assert_send_and_sync;
use crate::transport::common::poison_with;
use crate::transport::common::MAX_RECONNECT_ATTEMPTS;
use crate::transport::tests::open_orders_reply;

// Additional imports for connection tests
use crate::client::sync::Client;
use crate::common::test_utils::helpers;
use crate::common::test_utils::helpers::{
    binary_proto, body, error_frame, execution_data_frame, farm_ok_frame_42, farm_ok_frame_unrouted, proto_response, NoticeTestData, FARM_OK_MSG,
};
use crate::contracts::Contract;
use crate::messages::{encode_length, encode_raw_length, OutgoingMessages, RequestMessage};
use crate::orders::common::encode_place_order;
use crate::orders::{order_builder, Action};
use crate::testdata::builders::contracts::contract_data;
use crate::testdata::builders::orders::next_valid_id;
use crate::testdata::builders::orders::order_bound;
use crate::testdata::builders::ResponseProtoEncoder;
use crate::transport::raw_capture::{test_support, RawFrameTap};
use crate::transport::sync::MemoryStream;
use crate::transport::MessageBus;
use log::{debug, trace};
use std::collections::VecDeque;
use std::io::ErrorKind;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn encode_request_contract_data(_server_version: i32, request_id: i32, contract: &Contract) -> Result<Vec<u8>, Error> {
    // Build the protobuf-encoded contract data request directly
    use crate::messages::{encode_protobuf_message, OutgoingMessages};
    use prost::Message;
    let request = crate::proto::ContractDataRequest {
        req_id: Some(request_id),
        contract: Some(crate::proto::encoders::encode_contract(contract)),
    };
    Ok(encode_protobuf_message(
        OutgoingMessages::RequestContractData as i32,
        &request.encode_to_vec(),
    ))
}

#[test]
fn thread_safe() {
    assert_send_and_sync::<Connection<Socket>>();
    assert_send_and_sync::<TcpMessageBus<Socket>>();
}

// Connection test helpers

fn mock_socket_error(kind: ErrorKind) -> Error {
    let message = format!("Simulated {} error", kind);
    debug!("mock -> {message}");
    let io_error = std::io::Error::new(kind, message);
    Error::Io(io_error)
}

#[derive(Debug)]
struct MockSocket {
    // Read only
    exchanges: Vec<Exchange>,
    expected_retries: usize,
    reconnect_call_count: AtomicUsize,

    // Accessed from reader thread
    // Mutated by reader thread
    keep_alive: AtomicBool,

    // Accessed from reader thread
    // Mutated by writer threads
    write_call_count: AtomicUsize,
    responses_len: AtomicUsize,

    // Accessed from read thread
    // Mutated by reader thread & writer threads
    read_call_count: AtomicUsize,
}

impl MockSocket {
    pub fn new(exchanges: Vec<Exchange>, expected_retries: usize) -> Self {
        Self {
            exchanges,
            expected_retries,
            keep_alive: AtomicBool::new(false),
            reconnect_call_count: AtomicUsize::new(0),
            write_call_count: AtomicUsize::new(0),
            responses_len: AtomicUsize::new(0),
            read_call_count: AtomicUsize::new(0),
        }
    }
}

impl Reconnect for MockSocket {
    fn reconnect(&self) -> Result<(), Error> {
        let reconnect_call_count = self.reconnect_call_count.load(Ordering::SeqCst);

        if reconnect_call_count == self.expected_retries {
            return Ok(());
        }

        self.reconnect_call_count.fetch_add(1, Ordering::SeqCst);
        Err(mock_socket_error(ErrorKind::ConnectionRefused))
    }
    fn sleep(&self, _duration: std::time::Duration, _shutdown: &ShutdownSignal) {}
}

impl Stream for MockSocket {}

impl Io for MockSocket {
    fn read_message(&self) -> Result<Vec<u8>, Error> {
        trace!("===== mock read =====");

        if self.keep_alive.load(Ordering::SeqCst) {
            return Err(mock_socket_error(ErrorKind::WouldBlock));
        }

        // if response_index > responses len (too many reads for the given exchange)
        // the next read executed before the next write
        // and happens if the mock socket is used with the dispatcher thread
        // this blocks the dispatcher thread until the write has executed
        while self.read_call_count.load(Ordering::SeqCst) >= self.responses_len.load(Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }

        // The state may have changed while waiting
        let write_call_count = self.write_call_count.load(Ordering::SeqCst);
        let read_call_count = self.read_call_count.load(Ordering::SeqCst);
        let exchange = &self.exchanges[write_call_count - 1];
        let responses = &exchange.responses;

        trace!(
            "mock read: responses.len(): {}, read_call_count: {}, write_call_count: {}, exchange_index: {}",
            responses.len(),
            read_call_count,
            write_call_count,
            write_call_count - 1
        );

        let response = responses.get(read_call_count).unwrap();

        // disconnect if a null byte response is encountered. Protobuf fixtures
        // carry no text fields at all, so this reads the first one if present.
        if response.fields.first().is_some_and(|field| field == "\0") {
            return Err(mock_socket_error(ErrorKind::ConnectionReset));
        }

        let encoded = response.encode();

        // if there are no more remaining exchanges or responses
        // set keep_alive - so the client can gracefully disconnect
        if write_call_count >= self.exchanges.len() && read_call_count >= responses.len() - 1 {
            self.keep_alive.store(true, Ordering::SeqCst);
        }

        self.read_call_count.fetch_add(1, Ordering::SeqCst);

        debug!("mock read {:?}", &encoded);

        // Handshake responses use pure text format.
        // Protobuf-framed responses: 4-byte BE (msg_id + PROTOBUF_MSG_ID) + proto bytes.
        // Other responses use binary-text format (4-byte BE msg_id + text payload).
        if exchange.is_handshake {
            let expected = encode_length(&encoded);
            read_message(&mut expected.as_slice(), &RawFrameTap::disabled())
        } else if let Some(raw) = response.raw_bytes() {
            let msg_id = response.message_type() as i32;
            Ok(crate::messages::encode_protobuf_message(msg_id, raw))
        } else {
            let fields: Vec<&str> = encoded.split_terminator('\0').collect();
            let msg_id: i32 = fields[0].parse().unwrap_or(0);
            let text_payload: String = fields[1..].iter().map(|f| format!("{f}\0")).collect();
            let mut data = Vec::new();
            data.extend_from_slice(&msg_id.to_be_bytes());
            data.extend_from_slice(text_payload.as_bytes());
            Ok(data)
        }
    }

    fn write_all(&self, buf: &[u8]) -> Result<(), Error> {
        trace!("===== mock write =====");
        let write_call_count = self.write_call_count.load(Ordering::SeqCst);
        trace!("mock write: write_call_count: {write_call_count}");

        let exchange = self.exchanges.get(write_call_count).unwrap();
        let request = &exchange.request;

        let is_handshake = buf.starts_with(b"API\0");

        // strip API\0 if handshake
        let buf = if is_handshake {
            &buf[4..] // strip prefix
        } else {
            buf
        };

        // Length-prefix the expected request bytes
        let expected = crate::messages::encode_raw_length(request);
        let expected = &expected;

        debug!("mock write {:?}", &buf[4..]);
        debug!("mock write: write_call_count={write_call_count}, is_handshake={is_handshake}");

        assert_eq!(expected, buf, "mock write mismatch");

        self.read_call_count.store(0, Ordering::SeqCst);
        self.write_call_count.fetch_add(1, Ordering::SeqCst);
        self.responses_len.store(exchange.responses.len(), Ordering::SeqCst);

        Ok(())
    }

    fn close(&self) {
        self.keep_alive.store(true, Ordering::SeqCst);
    }
}

#[derive(Debug)]
struct Exchange {
    request: Vec<u8>,
    responses: VecDeque<ResponseMessage>,
    /// True for handshake exchanges where responses are pure text (no binary msg_id prefix).
    is_handshake: bool,
}

impl Exchange {
    fn new(request: Vec<u8>, responses: Vec<ResponseMessage>) -> Self {
        Self {
            request,
            responses: VecDeque::from(responses),
            is_handshake: false,
        }
    }
    fn simple(request: &str, responses: &[&str]) -> Self {
        let responses = responses
            .iter()
            .map(|s| ResponseMessage::from_simple(s))
            .collect::<Vec<ResponseMessage>>();
        // Convert pipe-delimited text to NUL-delimited, then extract msg_id for binary encoding
        let nul_delimited = request.replace('|', "\0");
        let mut exchange = Self::new(nul_delimited.into_bytes(), responses);
        exchange.is_handshake = true;
        exchange
    }
    fn request(request: Vec<u8>, responses: &[&str]) -> Self {
        let responses = responses
            .iter()
            .map(|s| ResponseMessage::from_simple(s))
            .collect::<Vec<ResponseMessage>>();
        Self::new(request, responses)
    }
}

/// Builds the handshake request string the client sends, derived from the
/// handler's advertised version range (mirrors `format_handshake`). Deriving it
/// from the constants keeps these fixtures correct across floor/max ratchets
/// (docs/rules/testing/derive-from-constants.md).
fn handshake_request(handler: &ConnectionHandler) -> String {
    format!("v{}..{}", handler.min_version, handler.max_version)
}

fn managed_accounts_response(accounts: &str) -> ResponseMessage {
    use prost::Message;
    let bytes = crate::proto::ManagedAccounts {
        accounts_list: Some(accounts.to_string()),
    }
    .encode_to_vec();
    proto_response(crate::messages::IncomingMessages::ManagedAccounts, bytes)
}

fn next_valid_id_response(order_id: i32) -> ResponseMessage {
    proto_response(
        crate::messages::IncomingMessages::NextValidId,
        next_valid_id().order_id(order_id).encode_proto(),
    )
}

#[test]
fn bus_send_order_request() -> Result<(), Error> {
    use prost::Message;
    let handler = ConnectionHandler::default();
    let sv = handler.min_version;

    let start_api_bytes = handler.format_start_api(28);
    let order = order_builder::market_order(Action::Buy, 100.0);
    let contract = &Contract::stock("AAPL").build();
    let request = encode_place_order(5, contract, &order)?;

    let open_order_proto = |status: &str| {
        proto_response(
            crate::messages::IncomingMessages::OpenOrder,
            crate::proto::OpenOrder {
                order_id: Some(5),
                order_state: Some(crate::proto::OrderState {
                    status: Some(status.into()),
                    ..Default::default()
                }),
                ..Default::default()
            }
            .encode_to_vec(),
        )
    };
    let order_status_proto = |status: &str, filled: i64| {
        proto_response(
            crate::messages::IncomingMessages::OrderStatus,
            crate::proto::OrderStatus {
                order_id: Some(5),
                status: Some(status.into()),
                filled: Some(filled.to_string()),
                ..Default::default()
            }
            .encode_to_vec(),
        )
    };
    let execution_data_proto = proto_response(
        crate::messages::IncomingMessages::ExecutionData,
        crate::proto::ExecutionDetails {
            req_id: Some(-1),
            contract: None,
            execution: Some(crate::proto::Execution {
                order_id: Some(5),
                exec_id: Some("0000e0d5.67fe667b.01.01".into()),
                ..Default::default()
            }),
        }
        .encode_to_vec(),
    );

    let events = vec![
        Exchange::simple(&handshake_request(&handler), &[&format!("{sv}|20250415 19:38:30 British Summer Time|")]),
        Exchange::new(start_api_bytes, vec![managed_accounts_response("DU1234567"), next_valid_id_response(5)]),
        Exchange::new(
            request.clone(),
            vec![
                open_order_proto("PreSubmitted"),
                order_status_proto("PreSubmitted", 0),
                execution_data_proto,
                open_order_proto("Filled"),
                order_status_proto("Filled", 100),
            ],
        ),
    ];

    let stream = MockSocket::new(events, 0);
    let connection = Connection::with_socket(stream, 28, None, std::sync::Arc::new(crate::transport::sync::NoticeBroadcaster::new()));
    connection.establish_connection()?;
    let bus = Arc::new(TcpMessageBus::new(connection));

    let subscription = bus.send_order_request(OrderId::from(5), &request)?;

    bus.dispatch()?;
    bus.dispatch()?;
    bus.dispatch()?;
    bus.dispatch()?;
    bus.dispatch()?;

    subscription.next().unwrap()?;

    Ok(())
}

#[test]
fn connection_establish_connection() -> Result<(), Error> {
    let handler = ConnectionHandler::default();
    let sv = handler.min_version;

    let start_api_bytes = handler.format_start_api(28);
    let events = vec![
        Exchange::simple(&handshake_request(&handler), &[&format!("{sv}|20250323 22:21:01 Greenwich Mean Time|")]),
        Exchange::new(
            start_api_bytes,
            vec![
                managed_accounts_response("DU1234567"),
                next_valid_id_response(1),
                ResponseMessage::from_simple("4|2|-1|2104|Market data farm connection is OK:usfarm||"),
            ],
        ),
    ];
    let stream = MockSocket::new(events, 0);
    let connection = Connection::stubbed(stream, 28);
    connection.establish_connection()?;

    Ok(())
}

#[test]
fn reconnect_failed() -> Result<(), Error> {
    let handler = ConnectionHandler::default();
    let sv = handler.min_version;

    let start_api_bytes = handler.format_start_api(28);
    let events = vec![
        Exchange::simple(&handshake_request(&handler), &[&format!("{sv}|20250323 22:21:01 Greenwich Mean Time|")]),
        Exchange::new(
            start_api_bytes,
            vec![
                managed_accounts_response("DU1234567"),
                next_valid_id_response(1),
                ResponseMessage::from_simple("\0"),
            ],
        ),
    ];
    let socket = MockSocket::new(events, MAX_RECONNECT_ATTEMPTS as usize + 1);

    let connection = Connection::stubbed(socket, CLIENT_ID);
    connection.establish_connection()?;

    let _ = connection.read_message();

    // Exhausted attempts surface the last attempt's error, not a generic
    // `Error::ConnectionFailed`.
    match connection.reconnect() {
        Err(Error::Io(e)) if e.kind() == ErrorKind::ConnectionRefused => Ok(()),
        other => panic!("expected the last reconnect error, got {other:?}"),
    }
}

#[test]
fn reconnect_success() -> Result<(), Error> {
    let handler = ConnectionHandler::default();
    let sv = handler.min_version;

    let start_api_bytes = handler.format_start_api(28);
    let events = vec![
        Exchange::simple(&handshake_request(&handler), &[&format!("{sv}|20250323 22:21:01 Greenwich Mean Time|")]),
        Exchange::new(
            start_api_bytes.clone(),
            vec![
                managed_accounts_response("DU1234567"),
                next_valid_id_response(1),
                ResponseMessage::from_simple("\0"),
            ],
        ),
        Exchange::simple(&handshake_request(&handler), &[&format!("{sv}|20250323 22:21:01 Greenwich Mean Time|")]),
        Exchange::new(start_api_bytes, vec![managed_accounts_response("DU1234567"), next_valid_id_response(1)]),
    ];
    let socket = MockSocket::new(events, MAX_RECONNECT_ATTEMPTS as usize - 1);

    let connection = Connection::stubbed(socket, CLIENT_ID);
    connection.establish_connection()?;

    let _ = connection.read_message();

    connection.reconnect()
}

#[test]
fn client_reconnect() -> Result<(), Error> {
    let handler = ConnectionHandler::default();
    let sv = handler.min_version;

    let start_api_bytes = handler.format_start_api(28);
    let managed_req = crate::accounts::common::encode_request_managed_accounts().unwrap();
    let events = vec![
        Exchange::simple(&handshake_request(&handler), &[&format!("{sv}|20250323 22:21:01 Greenwich Mean Time|")]),
        Exchange::new(
            start_api_bytes.clone(),
            vec![managed_accounts_response("DU1234567"), next_valid_id_response(1)],
        ),
        Exchange::new(managed_req.clone(), vec![ResponseMessage::from_simple("\0")]),
        Exchange::simple(&handshake_request(&handler), &[&format!("{sv}|20250323 22:21:01 Greenwich Mean Time|")]),
        Exchange::new(start_api_bytes, vec![managed_accounts_response("DU1234567"), next_valid_id_response(1)]),
        Exchange::new(managed_req, vec![managed_accounts_response("DU1234567")]),
    ];
    let stream = MockSocket::new(events, 0);
    let connection = Connection::stubbed(stream, 28);
    connection.establish_connection()?;
    let server_version = connection.server_version();
    let bus = Arc::new(TcpMessageBus::new(connection));
    bus.process_messages()?;
    let client = Client::stubbed(bus.clone(), server_version);

    client.managed_accounts()?;

    Ok(())
}

/// Regression: a previous version of `reset()` cleared `connected` *after* the
/// dispatcher had restored it to true on successful reconnect, so
/// `is_connected()` was permanently false after the first network blip.
#[test]
fn is_connected_stays_true_after_reconnect() -> Result<(), Error> {
    let handler = ConnectionHandler::default();
    let sv = handler.min_version;

    let start_api_bytes = handler.format_start_api(28);
    let events = vec![
        Exchange::simple(&handshake_request(&handler), &[&format!("{sv}|20250323 22:21:01 Greenwich Mean Time|")]),
        Exchange::new(
            start_api_bytes.clone(),
            vec![
                managed_accounts_response("DU1234567"),
                next_valid_id_response(1),
                ResponseMessage::from_simple("\0"),
            ],
        ), // RESTART
        Exchange::simple(&handshake_request(&handler), &[&format!("{sv}|20250323 22:21:01 Greenwich Mean Time|")]),
        Exchange::new(start_api_bytes, vec![managed_accounts_response("DU1234567"), next_valid_id_response(1)]),
    ];
    let stream = MockSocket::new(events, 0);
    let connection = Connection::stubbed(stream, 28);
    connection.establish_connection()?;
    let bus = TcpMessageBus::new(connection);

    assert!(bus.is_connected(), "bus should be connected after initial handshake");

    bus.dispatch()?; // reads "\0", reconnects, restores connected=true

    assert!(bus.is_connected(), "bus should still be connected after reconnect");

    Ok(())
}

/// A successful automatic reconnect replays the handshake, which carries a
/// fresh server floor for order IDs (`NextValidId`) and may negotiate a
/// different server version (the gateway restarted on another build). The
/// bus must refresh both on the client: before this, only the initial
/// connection set them (#1105).
#[test]
fn reconnect_refreshes_server_assigned() -> Result<(), Error> {
    let handler = ConnectionHandler::default();
    let sv = handler.min_version;
    let new_sv = handler.max_version;
    assert_ne!(sv, new_sv, "the reconnect must negotiate a different version to test anything");

    let start_api_bytes = handler.format_start_api(28);
    let events = vec![
        Exchange::simple(&handshake_request(&handler), &[&format!("{sv}|20250323 22:21:01 Greenwich Mean Time|")]),
        Exchange::new(
            start_api_bytes.clone(),
            vec![
                managed_accounts_response("DU1234567"),
                next_valid_id_response(100),
                ResponseMessage::from_simple("\0"),
            ],
        ), // RESTART
        Exchange::simple(
            &handshake_request(&handler),
            &[&format!("{new_sv}|20250323 22:21:01 Greenwich Mean Time|")],
        ),
        Exchange::new(
            start_api_bytes,
            vec![managed_accounts_response("DU1234567"), next_valid_id_response(5000)],
        ),
    ];
    let stream = MockSocket::new(events, 0);
    let connection = Connection::stubbed(stream, 28);
    connection.establish_connection()?;
    let bus = TcpMessageBus::new(connection);

    let order_ids = Arc::new(ClientIdManager::new(100)?);
    let server_version = Arc::new(ServerVersion::new(sv));
    bus.set_server_assigned(ServerAssigned {
        order_ids: order_ids.clone(),
        server_version: server_version.clone(),
    });

    bus.dispatch()?; // reads "\0", reconnects, handshake re-receives NextValidId(5000)

    assert_eq!(
        order_ids.current_order_id(),
        5000,
        "order-id generator should be raised from the reconnect handshake"
    );
    assert_eq!(server_version.get(), new_sv, "server version should be the reconnect handshake's");

    Ok(())
}

/// Listing another client's open order makes TWS raise this client's next
/// valid order id past it without saying so; the dispatcher raises the local
/// floor to match. Only another client's `OpenOrder` does: this client's own
/// order and a completed order leave it, and it never lowers the counter.
#[test]
fn foreign_open_order_raises_order_id_floor() -> Result<(), Error> {
    use crate::common::test_utils::listed_orders::{listed_order_cases, next_two_checked};

    for case in listed_order_cases(CLIENT_ID) {
        let (stream, bus) = make_bus();
        let order_ids = Arc::new(ClientIdManager::new(case.start)?);
        bus.set_server_assigned(ServerAssigned {
            order_ids: order_ids.clone(),
            server_version: Arc::new(ServerVersion::new(crate::server_versions::PROTOBUF_REST_MESSAGES_3)),
        });

        stream.push_inbound(case.frame);
        bus.dispatch()?;

        assert_eq!(next_two_checked(&order_ids, case.label), case.expected, "{}", case.label);
    }
    Ok(())
}

const AAPL_CONTRACT_RESPONSE: &str  = "AAPL|STK||0||SMART|USD|AAPL|NMS|NMS|265598|0.01||ACTIVETIM,AD,ADDONT,ADJUST,ALERT,ALGO,ALLOC,AON,AVGCOST,BASKET,BENCHPX,CASHQTY,COND,CONDORDER,DARKONLY,DARKPOLL,DAY,DEACT,DEACTDIS,DEACTEOD,DIS,DUR,GAT,GTC,GTD,GTT,HID,IBKRATS,ICE,IMB,IOC,LIT,LMT,LOC,MIDPX,MIT,MKT,MOC,MTL,NGCOMB,NODARK,NONALGO,OCA,OPG,OPGREROUT,PEGBENCH,PEGMID,POSTATS,POSTONLY,PREOPGRTH,PRICECHK,REL,REL2MID,RELPCTOFS,RPI,RTH,SCALE,SCALEODD,SCALERST,SIZECHK,SMARTSTG,SNAPMID,SNAPMKT,SNAPREL,STP,STPLMT,SWEEP,TRAIL,TRAILLIT,TRAILLMT,TRAILMIT,WHATIF|SMART,AMEX,NYSE,CBOE,PHLX,ISE,CHX,ARCA,NASDAQ,DRCTEDGE,BEX,BATS,EDGEA,BYX,IEX,EDGX,FOXRIVER,PEARL,NYSENAT,LTSE,MEMX,IBEOS,OVERNIGHT,TPLUS0,PSX|1|0|APPLE INC|NASDAQ||Technology|Computers|Computers|US/Eastern|20250324:0400-20250324:2000;20250325:0400-20250325:2000;20250326:0400-20250326:2000;20250327:0400-20250327:2000;20250328:0400-20250328:2000|20250324:0930-20250324:1600;20250325:0930-20250325:1600;20250326:0930-20250326:1600;20250327:0930-20250327:1600;20250328:0930-20250328:1600|||1|ISIN|US0378331005|1|||26,26,26,26,26,26,26,26,26,26,26,26,26,26,26,26,26,26,26,26,26,26,26,26,26||COMMON|0.0001|0.0001|100|";

#[test]
fn send_request_after_disconnect() -> Result<(), Error> {
    let handler = ConnectionHandler::default();
    let sv = handler.min_version;

    let start_api_bytes = handler.format_start_api(28);
    let request_id = RequestId::nth(0);
    let packet = encode_request_contract_data(sv, request_id.raw(), &Contract::stock("AAPL").build())?;

    let expected_response = &format!("10|{request_id}|{AAPL_CONTRACT_RESPONSE}");

    let events = vec![
        Exchange::simple(&handshake_request(&handler), &[&format!("{sv}|20250323 22:21:01 Greenwich Mean Time|")]),
        Exchange::new(
            start_api_bytes.clone(),
            vec![
                managed_accounts_response("DU1234567"),
                next_valid_id_response(1),
                ResponseMessage::from_simple("\0"),
            ],
        ), // RESTART
        Exchange::simple(&handshake_request(&handler), &[&format!("{sv}|20250323 22:21:01 Greenwich Mean Time|")]),
        Exchange::new(start_api_bytes, vec![managed_accounts_response("DU1234567"), next_valid_id_response(1)]),
        Exchange::request(packet.clone(), &[expected_response, &format!("52|1|{}|", RequestId::nth(1))]),
    ];

    let stream = MockSocket::new(events, 0);
    let connection = Connection::stubbed(stream, 28);
    connection.establish_connection()?;
    let bus = TcpMessageBus::new(connection);

    bus.dispatch()?;

    let subscription = bus.send_request(request_id, &packet)?;

    bus.dispatch()?;
    bus.dispatch()?;

    let result = subscription.next().unwrap()?;

    assert_eq!(result.encode_simple(), *expected_response);

    Ok(())
}

// If a request is sent before a restart
// the waiter should receive Error::ConnectionReset
#[test]
fn request_before_disconnect_raises_error() -> Result<(), Error> {
    let handler = ConnectionHandler::default();
    let sv = handler.min_version;

    let start_api_bytes = handler.format_start_api(28);
    let request_id = RequestId::nth(0);
    let packet = encode_request_contract_data(sv, request_id.raw(), &Contract::stock("AAPL").build())?;

    let events = vec![
        Exchange::simple(&handshake_request(&handler), &[&format!("{sv}|20250323 22:21:01 Greenwich Mean Time|")]),
        Exchange::new(
            start_api_bytes.clone(),
            vec![managed_accounts_response("DU1234567"), next_valid_id_response(1)],
        ),
        Exchange::request(packet.clone(), &["\0"]), // RESTART
        Exchange::simple(&handshake_request(&handler), &[&format!("{sv}|20250323 22:21:01 Greenwich Mean Time|")]),
        Exchange::new(start_api_bytes, vec![managed_accounts_response("DU1234567"), next_valid_id_response(1)]),
    ];

    let stream = MockSocket::new(events, 0);
    let connection = Connection::stubbed(stream, 28);
    connection.establish_connection()?;
    let bus = TcpMessageBus::new(connection);

    let notices = bus.connection.notice_broadcaster.subscribe();

    let subscription = bus.send_request(request_id, &packet)?;

    bus.dispatch()?;

    match subscription.next() {
        Some(Err(Error::ConnectionReset)) => {}
        _ => panic!(),
    }

    // The restart also publishes `Gap::Reconnected` to the notice fan-out:
    // the notice channel is how a connection-state consumer without live
    // subscriptions learns the socket generation changed.
    loop {
        let event = notices
            .recv_timeout(Duration::from_millis(100))
            .expect("no reconnect gap on the notice fan-out");
        if event == NoticeEvent::Gap(Gap::Reconnected) {
            break;
        }
    }

    Ok(())
}

// If a request is sent during a restart
// the waiter should receive Error::ConnectionReset
#[test]
fn request_during_disconnect_raises_error() -> Result<(), Error> {
    let handler = ConnectionHandler::default();
    let sv = handler.min_version;

    let start_api_bytes = handler.format_start_api(28);
    let request_id = RequestId::nth(0);
    let packet = encode_request_contract_data(sv, request_id.raw(), &Contract::stock("AAPL").build())?;

    let events = vec![
        Exchange::simple(&handshake_request(&handler), &[&format!("{sv}|20250323 22:21:01 Greenwich Mean Time|")]),
        Exchange::new(
            start_api_bytes.clone(),
            vec![
                managed_accounts_response("DU1234567"),
                next_valid_id_response(1),
                ResponseMessage::from_simple("\0"),
            ],
        ), // RESTART
        Exchange::simple(&handshake_request(&handler), &[&format!("{sv}|20250323 22:21:01 Greenwich Mean Time|")]),
        Exchange::request(packet.clone(), &[]),
        Exchange::new(start_api_bytes, vec![managed_accounts_response("DU1234567"), next_valid_id_response(1)]),
    ];

    let stream = MockSocket::new(events, 0);
    let connection = Connection::stubbed(stream, 28);
    connection.establish_connection()?;

    match connection.read_message() {
        Ok(_) => panic!(""),
        Err(_) => {
            connection.socket.reconnect()?;
            connection.handshake()?;
            connection.write_message(&packet)?;
            connection.start_api()?;
            connection.receive_account_info()?;
        }
    };

    Ok(())
}

#[test]
fn contract_details_disconnect_raises_error() -> Result<(), Error> {
    let handler = ConnectionHandler::default();
    let sv = handler.min_version;

    let start_api_bytes = handler.format_start_api(28);
    let contract = &Contract::stock("AAPL").build();

    // The stubbed client allocates the first request id.
    let packet = encode_request_contract_data(sv, RequestId::nth(0).raw(), contract)?;

    let events = vec![
        Exchange::simple(&handshake_request(&handler), &[&format!("{sv}|20250323 22:21:01 Greenwich Mean Time|")]),
        Exchange::new(
            start_api_bytes.clone(),
            vec![managed_accounts_response("DU1234567"), next_valid_id_response(1)],
        ),
        Exchange::request(packet.clone(), &["\0"]),
        Exchange::simple(&handshake_request(&handler), &[&format!("{sv}|20250323 22:21:01 Greenwich Mean Time|")]),
        Exchange::new(start_api_bytes, vec![managed_accounts_response("DU1234567"), next_valid_id_response(1)]),
    ];

    let stream = MockSocket::new(events, 0);
    let connection = Connection::stubbed(stream, 28);
    connection.establish_connection()?;
    let server_version = connection.server_version();
    let bus = Arc::new(TcpMessageBus::new(connection));
    bus.process_messages()?;
    let client = Client::stubbed(bus.clone(), server_version);

    match client.contract_details(contract).fetch() {
        Err(Error::ConnectionReset) => {}
        _ => panic!(),
    }

    Ok(())
}

#[test]
fn request_simple_encoding_roundtrip() {
    let expected = "17|1|";
    let req = RequestMessage::from_simple(expected);
    assert_eq!(req.fields, vec!["17", "1"]);
    let simple_encoded = req.encode_simple();
    assert_eq!(simple_encoded, expected);
}

#[test]
fn request_encoding_roundtrip() {
    let expected = "17\01\0";
    let req = RequestMessage::from(expected);
    assert_eq!(req.fields, vec!["17", "1"]);
    let encoded = req.encode();
    assert_eq!(encoded, expected);
}

// ---- routing tests using MemoryStream ----
//
// `MockSocket` pairs each write with a scripted response and can't easily
// express scenarios like interleaved responses or shared-channel fan-out.
// `MemoryStream` lets tests push response frames freely and drive
// `bus.dispatch()` directly.

/// The client id the test buses connect with. Order fixtures default to
/// client 100, so a frame for this client's own order sets it explicitly.
const CLIENT_ID: i32 = 28;

/// Wrap a fresh `MemoryStream` in a stubbed `TcpMessageBus`. Pins
/// `server_version` to the current floor so `parse_raw_message` produces
/// binary-text-payload frames from `body()` inputs.
fn make_bus() -> (MemoryStream, Arc<TcpMessageBus<MemoryStream>>) {
    let stream = MemoryStream::default();
    let connection = Connection::stubbed(stream.clone(), CLIENT_ID);
    connection.set_server_version_for_test(crate::server_versions::PROTOBUF_REST_MESSAGES_3);
    let bus = Arc::new(TcpMessageBus::new(connection));
    (stream, bus)
}

const TICK: Duration = Duration::from_millis(100);

/// Two in-flight `send_request` subscriptions: responses arrive in reverse order
/// and each subscription receives only its own message. Validates `requests`
/// `SenderHash` lookup by request_id.
#[test]
fn request_id_correlation_with_interleaved_responses() -> Result<(), Error> {
    let (stream, bus) = make_bus();

    let (id_a, id_b) = (RequestId::nth(100), RequestId::nth(200));
    let sub_a = bus.send_request(id_a, &[])?;
    let sub_b = bus.send_request(id_b, &[])?;

    // HistogramData (msg_id 89): request_id at field index 1.
    stream.push_inbound(body(&format!("89|{id_b}|payload-b|")));
    stream.push_inbound(body(&format!("89|{id_a}|payload-a|")));

    bus.dispatch()?;
    bus.dispatch()?;

    let msg_a = sub_a.next_timeout(TICK).expect("sub_a got no message")?;
    let msg_b = sub_b.next_timeout(TICK).expect("sub_b got no message")?;
    assert_eq!(msg_a.peek_int(1)?, id_a.raw());
    assert_eq!(msg_b.peek_int(1)?, id_b.raw());

    // No cross-talk.
    assert!(sub_a.try_next().is_none(), "sub_a received an extra message");
    assert!(sub_b.try_next().is_none(), "sub_b received an extra message");
    Ok(())
}

/// Same shape as the request_id test but on the orders channel: two in-flight
/// `send_order_request` subscriptions, OrderStatus responses interleaved.
#[test]
fn order_id_correlation_with_interleaved_responses() -> Result<(), Error> {
    let (stream, bus) = make_bus();

    let sub_a = bus.send_order_request(OrderId::from(11), &[])?;
    let sub_b = bus.send_order_request(OrderId::from(22), &[])?;

    // OrderStatus carries `order_id` at proto tag 1.
    stream.push_inbound(binary_proto(
        crate::messages::IncomingMessages::OrderStatus as i32,
        &crate::proto::OrderStatus {
            order_id: Some(22),
            status: Some("Filled".into()),
            ..Default::default()
        },
    ));
    stream.push_inbound(binary_proto(
        crate::messages::IncomingMessages::OrderStatus as i32,
        &crate::proto::OrderStatus {
            order_id: Some(11),
            status: Some("Submitted".into()),
            ..Default::default()
        },
    ));

    bus.dispatch()?;
    bus.dispatch()?;

    let msg_a = sub_a.next_timeout(TICK).expect("sub_a got no message")?;
    let msg_b = sub_b.next_timeout(TICK).expect("sub_b got no message")?;
    assert_eq!(msg_a.order_id(), Some(11));
    assert_eq!(msg_b.order_id(), Some(22));

    // No cross-talk.
    assert!(sub_a.try_next().is_none(), "sub_a received an extra message");
    assert!(sub_b.try_next().is_none(), "sub_b received an extra message");
    Ok(())
}

/// Shared-channel fan-out: `RequestOpenOrders` and `RequestAllOpenOrders` map
/// to `[OpenOrder, OrderStatus, OpenOrderEnd]` in `CHANNEL_MAPPINGS`,
/// `RequestAutoOpenOrders` to `[OpenOrder, OrderStatus]`. The `OrderAndShared`
/// strategy in `process_orders` fans every `OpenOrder` out to each shared
/// subscriber, with or without an order id, once none is passing over an
/// earlier request's reply.
#[test]
fn shared_channel_fan_out_for_open_orders() -> Result<(), Error> {
    use crate::messages::IncomingMessages as M;
    let (stream, bus) = make_bus();

    let sub_open = bus.send_shared_request(OutgoingMessages::RequestOpenOrders, &[])?;
    let sub_all = bus.send_shared_request(OutgoingMessages::RequestAllOpenOrders, &[])?;
    let sub_auto = bus.send_shared_request(OutgoingMessages::RequestAutoOpenOrders, &[])?;

    // The end of the open-orders reply, which `sub_all` passes over.
    stream.push_inbound(binary_proto(M::OpenOrderEnd as i32, &crate::proto::OpenOrdersEnd {}));
    bus.dispatch()?;
    let msg = sub_open.next_timeout(TICK).expect("sub_open got no end")?;
    assert_eq!(msg.message_type(), M::OpenOrderEnd);
    assert!(sub_all.try_next_routed().is_none(), "sub_all read the open-orders reply");
    assert!(sub_auto.try_next_routed().is_none(), "sub_auto read another request's end marker");

    for order_id in [Some(42), None] {
        stream.push_inbound(binary_proto(
            crate::messages::IncomingMessages::OpenOrder as i32,
            &crate::proto::OpenOrder {
                order_id,
                ..Default::default()
            },
        ));
        bus.dispatch()?;

        for (name, sub) in [("open", &sub_open), ("all", &sub_all), ("auto", &sub_auto)] {
            let msg = sub.next_timeout(TICK).unwrap_or_else(|| panic!("sub_{name} got no message"))?;
            assert_eq!(msg.message_type(), crate::messages::IncomingMessages::OpenOrder);
            assert_eq!(msg.order_id(), order_id);
        }
    }
    Ok(())
}

/// An order with a live `send_order_request` route still answers an
/// open-orders request: `OpenOrder` and `OrderStatus` reach both (#1033).
#[test]
fn routed_order_also_reaches_open_orders() -> Result<(), Error> {
    use crate::messages::IncomingMessages as M;
    let (stream, bus) = make_bus();

    let order = bus.send_order_request(OrderId::from(42), &[])?;
    let open_orders = bus.send_shared_request(OutgoingMessages::RequestOpenOrders, &[])?;

    stream.push_inbound(binary_proto(
        M::OpenOrder as i32,
        &crate::proto::OpenOrder {
            order_id: Some(42),
            ..Default::default()
        },
    ));
    stream.push_inbound(binary_proto(
        M::OrderStatus as i32,
        &crate::proto::OrderStatus {
            order_id: Some(42),
            status: Some("Submitted".into()),
            ..Default::default()
        },
    ));
    bus.dispatch()?;
    bus.dispatch()?;

    for (name, sub) in [("order", &order), ("open orders", &open_orders)] {
        for expected in [M::OpenOrder, M::OrderStatus] {
            let msg = sub.next_timeout(TICK).unwrap_or_else(|| panic!("{name} got no {expected:?}"))?;
            assert_eq!(msg.message_type(), expected, "{name}");
            assert_eq!(msg.order_id(), Some(42), "{name}");
        }
        assert!(sub.try_next().is_none(), "{name} received an extra message");
    }
    Ok(())
}

/// Shared-channel routing: `send_shared_request` for `RequestCurrentTime` should
/// receive the `CurrentTime` response via the channel mapping in
/// `shared_channel_configuration::CHANNEL_MAPPINGS`.
#[test]
fn shared_channel_routing_current_time() -> Result<(), Error> {
    let (stream, bus) = make_bus();

    let sub = bus.send_shared_request(OutgoingMessages::RequestCurrentTime, &[])?;

    // CurrentTime (msg_id 49): "49|version|epoch_seconds|"
    stream.push_inbound(body("49|1|1700000000|"));
    bus.dispatch()?;

    let msg = sub.next_timeout(TICK).expect("shared subscription got no message")?;
    assert_eq!(msg.peek_int(0)?, 49);
    assert_eq!(msg.peek_int(2)?, 1_700_000_000);
    Ok(())
}

/// EOF on the stream classifies as a connection error in `dispatch`, which
/// triggers reconnect; the stub's reconnect "succeeds" but the subsequent
/// handshake also reads EOF, so `dispatch` ultimately returns `ConnectionFailed`
/// rather than hanging or silently dropping the error. In-flight subscriptions
/// are notified of `Error::ConnectionReset` before the reconnect is attempted,
/// and the `Error::Shutdown` the failed reconnect then requests finds the
/// channel already cleared - so the reset is the only notification. The
/// session is left `Failed`: later sends and `wait_connected` get
/// `ConnectionFailed`, not the `ConnectionReset` that means "reconnecting"
/// (#1052).
#[test]
fn dispatch_surfaces_connection_failure_after_eof() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let sub = bus.send_request(RequestId::nth(100), &[])?;

    stream.hang_up();
    let err = bus.dispatch().expect_err("dispatch should surface an error");
    assert!(matches!(err, Error::ConnectionFailed), "unexpected error: {err:?}");

    let resp = sub.next_timeout(TICK).expect("subscription got no notification");
    assert!(matches!(resp, Err(Error::ConnectionReset)), "got: {resp:?}");
    assert!(sub.try_next().is_none(), "subscription received a second notification");

    assert!(matches!(bus.wait_connected(None), Err(Error::ConnectionFailed)));
    let sent = bus.send_request(RequestId::nth(101), &[]).err();
    assert!(matches!(sent, Some(Error::ConnectionFailed)), "send_request: {sent:?}");
    // Streams that skip the send gate report the same reason.
    let updates = bus.create_order_update_subscription().err();
    assert!(matches!(updates, Some(Error::ConnectionFailed)), "order updates: {updates:?}");
    let status = bus.create_order_status_subscription(OrderId::from(7)).err();
    assert!(matches!(status, Some(Error::ConnectionFailed)), "order status: {status:?}");
    Ok(())
}

/// Cleanup thread observes shutdown immediately via `crossbeam::select!`
/// over the signal channel + shutdown-notify channel, instead of polling
/// with `recv_timeout(1s)`. Regression guard for issue #523.
#[test]
fn cleanup_thread_exits_promptly_on_shutdown() {
    let (_stream, bus) = make_bus();
    let handle = bus.start_cleanup_thread();

    let start = Instant::now();
    bus.request_shutdown();
    handle.join().expect("cleanup thread join");
    let elapsed = start.elapsed();

    // 500ms is 2x headroom over the 1s bug being guarded; comfortable
    // margin for slow CI runners while still failing loudly on regression.
    assert!(
        elapsed < Duration::from_millis(500),
        "cleanup-thread join took {elapsed:?}, expected <500ms"
    );
}

/// Dispatcher thread's blocked socket read is interrupted by
/// `Io::close` from `request_shutdown`, instead of waiting
/// up to the 1s `TWS_READ_TIMEOUT`. Companion to the cleanup-thread test;
/// together they cover both threads `Client::drop` joins. Issue #523.
#[test]
fn dispatcher_thread_exits_promptly_on_shutdown() {
    let (_stream, bus) = make_bus();
    bus.process_messages().expect("process_messages");

    let start = Instant::now();
    bus.ensure_shutdown();
    let elapsed = start.elapsed();

    assert!(elapsed < Duration::from_millis(500), "ensure_shutdown took {elapsed:?}, expected <500ms");
}

/// `cancel()` notifies the subscription's own queue with `Error::Cancelled`
/// and unregisters its route through the cleanup thread.
#[test]
fn cancel_notifies_and_unregisters() -> Result<(), Error> {
    let (_, bus) = make_bus();
    let handle = bus.start_cleanup_thread();
    let (request_id, order_id) = (RequestId::nth(100), OrderId::from(42));
    let request = bus.send_request(request_id, &[])?;
    let order = bus.send_order_request(order_id, &[])?;

    request.cancel();
    order.cancel();

    for sub in [&request, &order] {
        let resp = sub.next_timeout(TICK).expect("subscription got no notification");
        assert!(matches!(resp, Err(Error::Cancelled)), "got: {resp:?}");
    }
    drain_cleanup_signals(&bus);
    assert!(!bus.requests.contains(&request_id), "request route outlived its cancel");
    assert!(!bus.orders.contains(&order_id), "order route outlived its cancel");

    bus.request_shutdown();
    handle.join().expect("cleanup thread join");
    Ok(())
}

/// Regression test for #894: cancelling an old subscription must neither
/// notify nor unregister a newer one under the same id (cancel used to send
/// `Cancelled` to, then remove, whatever was registered under the key).
#[test]
fn cancel_preserves_newer_subscription_under_same_id() -> Result<(), Error> {
    let (_, bus) = make_bus();
    let handle = bus.start_cleanup_thread();

    let (request_id, order_id) = (RequestId::nth(100), OrderId::from(42));
    let request_a = bus.send_request(request_id, &[])?;
    let request_b = bus.send_request(request_id, &[])?;
    let order_a = bus.send_order_request(order_id, &[])?;
    let order_b = bus.send_order_request(order_id, &[])?;

    request_a.cancel();
    order_a.cancel();
    drain_cleanup_signals(&bus);

    assert!(bus.requests.contains(&request_id), "cancel removed the newer request registration");
    assert!(bus.orders.contains(&order_id), "cancel removed the newer order registration");
    assert!(request_b.try_next_routed().is_none(), "cancel notified the newer request subscription");
    assert!(order_b.try_next_routed().is_none(), "cancel notified the newer order subscription");

    bus.request_shutdown();
    handle.join().expect("cleanup thread join");
    Ok(())
}

/// `MessageBus::cancel_shared_subscription` with no counted subscription of
/// the type writes the cancel bytes through to the connection.
#[test]
fn cancel_shared_subscription_writes_through() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let mb: &dyn MessageBus = bus.as_ref();

    let ticket = SharedTicket {
        message_type: OutgoingMessages::RequestCurrentTime,
        generation: 0,
        reply: None,
    };
    mb.cancel_shared_subscription(ticket, Some(b"cancel-bytes"))?;

    let captured = stream.captured();
    assert!(captured.windows(b"cancel-bytes".len()).any(|w| w == b"cancel-bytes"));
    Ok(())
}

/// Number of length-prefixed frames in `captured` whose payload is `payload`.
fn count_frames(captured: &[u8], payload: &[u8]) -> usize {
    frame_payloads(captured).into_iter().filter(|frame| *frame == payload).count()
}

/// The payloads of the length-prefixed frames in `captured`, in write order.
fn frame_payloads(captured: &[u8]) -> Vec<&[u8]> {
    helpers::captured_frames(captured)
}

/// TWS keeps one positions stream per client (`CancelPositions` carries no id),
/// so with two live `RequestPositions` subscriptions the first drop must not
/// write the cancel, the survivor must keep receiving, and the last drop writes
/// exactly one cancel.
#[test]
fn shared_subscription_cancel_waits_for_last_subscriber() -> Result<(), Error> {
    use crate::accounts::PositionUpdate;
    use crate::subscriptions::{StreamDecoder, SubscriptionItem};

    let (stream, bus) = make_bus();
    let cancel = <PositionUpdate as StreamDecoder<PositionUpdate>>::cancel_message(0, None, None)?.expect("type has a cancel");
    let cancels_written = || count_frames(&stream.captured(), &cancel);

    let first: crate::subscriptions::sync::Subscription<PositionUpdate> =
        wrap_subscription(bus.clone(), bus.send_shared_request(OutgoingMessages::RequestPositions, b"positions")?);
    let second: crate::subscriptions::sync::Subscription<PositionUpdate> =
        wrap_subscription(bus.clone(), bus.send_shared_request(OutgoingMessages::RequestPositions, b"positions")?);

    drop(first);
    assert_eq!(cancels_written(), 0, "cancel written while a subscription is still live");

    // TWS answers each request: the survivor passes over the first reply.
    for _ in 0..2 {
        stream.push_inbound(binary_proto(
            crate::messages::IncomingMessages::PositionEnd as i32,
            &crate::proto::PositionEnd {},
        ));
        bus.dispatch()?;
    }
    let item = second.next_timeout(TICK).expect("survivor received nothing")?;
    assert!(matches!(item, SubscriptionItem::Data(PositionUpdate::End)), "got: {item:?}");

    drop(second);
    assert_eq!(cancels_written(), 1, "last drop must write exactly one cancel");
    Ok(())
}

/// `Orders` has no cancel message, so its drop writes nothing; the count for
/// its request type must still return to zero, or a later cancel for the
/// type would be withheld.
#[test]
fn shared_subscription_without_cancel_message_releases_count() -> Result<(), Error> {
    use crate::orders::Orders;

    let (stream, bus) = make_bus();
    let count = || bus.shared_channels.counts.lock().unwrap().live(OutgoingMessages::RequestOpenOrders);

    let sub: crate::subscriptions::sync::Subscription<Orders> =
        wrap_subscription(bus.clone(), bus.send_shared_request(OutgoingMessages::RequestOpenOrders, b"open-orders")?);
    assert_eq!(count(), 1);

    drop(sub);
    assert_eq!(count(), 0, "count leaked for a type with no cancel message");
    assert_eq!(count_frames(&stream.captured(), b"open-orders"), 1, "only the request was written");
    Ok(())
}

type PositionsSubscription = crate::subscriptions::sync::Subscription<crate::accounts::PositionUpdate>;

fn positions_subscription(bus: &Arc<TcpMessageBus<MemoryStream>>) -> Result<PositionsSubscription, Error> {
    Ok(wrap_subscription(
        bus.clone(),
        bus.send_shared_request(OutgoingMessages::RequestPositions, b"positions")?,
    ))
}

fn positions_cancel() -> Vec<u8> {
    use crate::subscriptions::StreamDecoder;
    <crate::accounts::PositionUpdate as StreamDecoder<crate::accounts::PositionUpdate>>::cancel_message(0, None, None)
        .unwrap()
        .expect("type has a cancel")
}

/// A reset ends every shared subscription, so the count restarts at zero for
/// the new session: a resubscription made after the reset is the only live one
/// and its drop writes the cancel even while the dead handle is still held.
#[test]
fn shared_count_restarts_after_reset() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let cancel = positions_cancel();

    let old = positions_subscription(&bus)?;
    bus.reset();
    assert_eq!(bus.shared_channels.counts.lock().unwrap().live(OutgoingMessages::RequestPositions), 0);

    let new = positions_subscription(&bus)?;
    drop(new);
    assert_eq!(count_frames(&stream.captured(), &cancel), 1, "cancel withheld by a dead handle");

    drop(old);
    assert_eq!(count_frames(&stream.captured(), &cancel), 1, "dead handle wrote a cancel");
    Ok(())
}

/// A handle from before the reset is dead: its drop must neither cancel on the
/// new session, which has no such stream, nor touch the new session's count.
#[test]
fn stale_shared_handle_neither_cancels_nor_decrements() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let cancel = positions_cancel();

    let old = positions_subscription(&bus)?;
    bus.reset();
    let new = positions_subscription(&bus)?;

    drop(old);
    assert_eq!(count_frames(&stream.captured(), &cancel), 0, "dead handle wrote a cancel");
    assert_eq!(bus.shared_channels.counts.lock().unwrap().live(OutgoingMessages::RequestPositions), 1);

    drop(new);
    assert_eq!(count_frames(&stream.captured(), &cancel), 1);
    assert_eq!(bus.shared_channels.counts.lock().unwrap().live(OutgoingMessages::RequestPositions), 0);
    Ok(())
}

type AccountUpdatesSubscription = crate::subscriptions::sync::Subscription<crate::accounts::AccountUpdate>;

fn account(name: &str) -> crate::accounts::AccountId {
    crate::accounts::AccountId(name.to_string())
}

// The request bytes name the account so each account's writes can be counted.
fn account_updates_request(name: &str) -> Vec<u8> {
    format!("account-updates {name}").into_bytes()
}

fn account_updates_subscription(bus: &Arc<TcpMessageBus<MemoryStream>>, name: &str) -> Result<AccountUpdatesSubscription, Error> {
    let internal = bus.send_account_updates_request(&account(name), &account_updates_request(name))?;
    Ok(wrap_subscription(bus.clone(), internal))
}

fn account_updates_cancel() -> Vec<u8> {
    use crate::subscriptions::StreamDecoder;
    <crate::accounts::AccountUpdate as StreamDecoder<crate::accounts::AccountUpdate>>::cancel_message(0, None, None)
        .unwrap()
        .expect("type has a cancel")
}

fn account_updates_slot(bus: &TcpMessageBus<MemoryStream>) -> Option<crate::accounts::AccountId> {
    bus.shared_channels.counts.lock().unwrap().account_updates().cloned()
}

/// The same account again shares the one TWS stream: only the first request
/// goes out, and only the last drop cancels and frees the slot.
#[test]
fn account_updates_same_account_shares() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let cancel = account_updates_cancel();

    let first = account_updates_subscription(&bus, "DU1")?;
    let second = account_updates_subscription(&bus, "DU1")?;
    assert_eq!(count_frames(&stream.captured(), &account_updates_request("DU1")), 1);
    assert_eq!(bus.shared_channels.counts.lock().unwrap().live(OutgoingMessages::RequestAccountData), 2);

    drop(first);
    assert_eq!(
        count_frames(&stream.captured(), &cancel),
        0,
        "cancel written while a subscription is still live"
    );
    assert_eq!(account_updates_slot(&bus), Some(account("DU1")));

    drop(second);
    assert_eq!(count_frames(&stream.captured(), &cancel), 1);
    assert_eq!(account_updates_slot(&bus), None);
    Ok(())
}

/// The labels of the account updates `subscription` has queued.
fn queued_account_updates(subscription: &AccountUpdatesSubscription) -> Vec<String> {
    use crate::transport::tests::account_update_label;
    std::iter::from_fn(|| subscription.next_timeout(TICK))
        .map(|item| match item {
            Ok(crate::subscriptions::SubscriptionItem::Data(update)) => account_update_label(&update),
            other => panic!("unexpected item {other:?}"),
        })
        .collect()
}

/// A second subscription to the live account writes no request and starts
/// from the stream's latest frames: each value as last sent, then `End` once
/// the initial dump has ended, whether it subscribed after the dump or
/// during it. The first subscription gets nothing extra.
#[test]
fn account_updates_second_subscription_starts_from_the_stream() -> Result<(), Error> {
    use crate::transport::tests::{account_download_end_frame, account_value_frame, portfolio_value_frame};
    let first_reads = [
        "NetLiquidation=100",
        "position 1",
        "End",
        "NetLiquidation=150",
        "position 2",
        "position 1",
        "NetLiquidation=200",
    ];
    // Frames routed before the second subscription, out of: value 100,
    // position 1, End, value 150, position 2, an update of position 1, then
    // value 200 after it.
    let cases: [(&str, usize, &[&str]); 2] = [
        (
            "after the dump",
            6,
            &["NetLiquidation=150", "position 1", "position 2", "End", "NetLiquidation=200"],
        ),
        ("during the dump", 1, &first_reads),
    ];
    for (label, before, second_reads) in cases {
        let (stream, bus) = make_bus();
        let frames = [
            account_value_frame("NetLiquidation", "100"),
            portfolio_value_frame(1),
            account_download_end_frame(),
            account_value_frame("NetLiquidation", "150"),
            portfolio_value_frame(2),
            portfolio_value_frame(1),
            account_value_frame("NetLiquidation", "200"),
        ];
        let first = account_updates_subscription(&bus, "DU1")?;
        for frame in &frames[..before] {
            stream.push_inbound(frame.clone());
            bus.dispatch()?;
        }
        let second = account_updates_subscription(&bus, "DU1")?;
        for frame in &frames[before..] {
            stream.push_inbound(frame.clone());
            bus.dispatch()?;
        }

        assert_eq!(count_frames(&stream.captured(), &account_updates_request("DU1")), 1, "{label}");
        assert_eq!(queued_account_updates(&first), first_reads, "{label}: first");
        assert_eq!(queued_account_updates(&second), second_reads, "{label}: second");
    }
    Ok(())
}

/// The stream's frames are forgotten when its last subscription ends or the
/// session resets: the next subscription writes its request and starts
/// empty.
#[test]
fn account_updates_seed_ends_with_the_stream() -> Result<(), Error> {
    use crate::transport::tests::{account_download_end_frame, account_value_frame};
    for reset in [false, true] {
        let (stream, bus) = make_bus();
        let first = account_updates_subscription(&bus, "DU1")?;
        for frame in [account_value_frame("NetLiquidation", "100"), account_download_end_frame()] {
            stream.push_inbound(frame);
            bus.dispatch()?;
        }
        if reset {
            bus.reset();
        } else {
            drop(first);
        }

        let next = account_updates_subscription(&bus, "DU1")?;
        assert_eq!(count_frames(&stream.captured(), &account_updates_request("DU1")), 2, "reset: {reset}");
        assert!(queued_account_updates(&next).is_empty(), "reset: {reset}: started from the ended stream");
    }
    Ok(())
}

/// TWS has one account-updates slot: a second account would switch the live
/// subscription to its data. It is refused before anything is written, and
/// the live subscription keeps its registration and its data.
#[test]
fn account_updates_other_account_refused() -> Result<(), Error> {
    use crate::accounts::AccountUpdate;
    use crate::subscriptions::SubscriptionItem;

    let (stream, bus) = make_bus();
    let first = account_updates_subscription(&bus, "DU1")?;
    let subscribers = bus.shared_channels.subscribers().live.len();

    let refused = account_updates_subscription(&bus, "DU2").map(|_| ());
    assert!(
        matches!(&refused, Err(Error::AccountUpdatesInUse { active, requested }) if active == "DU1" && requested == "DU2"),
        "got: {refused:?}"
    );
    assert_eq!(
        count_frames(&stream.captured(), &account_updates_request("DU2")),
        0,
        "refused request was written"
    );
    assert_eq!(bus.shared_channels.counts.lock().unwrap().live(OutgoingMessages::RequestAccountData), 1);
    assert_eq!(
        bus.shared_channels.subscribers().live.len(),
        subscribers,
        "refused registration left behind"
    );

    stream.push_inbound(binary_proto(
        crate::messages::IncomingMessages::AccountDownloadEnd as i32,
        &crate::proto::AccountDataEnd {
            account_name: Some("DU1".to_string()),
        },
    ));
    bus.dispatch()?;
    let item = first.next_timeout(TICK).expect("live subscription received nothing")?;
    assert!(matches!(item, SubscriptionItem::Data(AccountUpdate::End)), "got: {item:?}");
    Ok(())
}

/// Once the last subscription of an account ends, another account is accepted.
#[test]
fn account_updates_other_account_after_cancel() -> Result<(), Error> {
    let (stream, bus) = make_bus();

    let first = account_updates_subscription(&bus, "DU1")?;
    drop(first);
    assert_eq!(count_frames(&stream.captured(), &account_updates_cancel()), 1);

    let _second = account_updates_subscription(&bus, "DU2")?;
    assert_eq!(count_frames(&stream.captured(), &account_updates_request("DU2")), 1);
    assert_eq!(account_updates_slot(&bus), Some(account("DU2")));
    Ok(())
}

/// A reset ends every subscription, so the slot is free on the new session,
/// and a dead handle's drop must not free the new account's slot.
#[test]
fn account_updates_slot_restarts_after_reset() -> Result<(), Error> {
    let (stream, bus) = make_bus();

    let old = account_updates_subscription(&bus, "DU1")?;
    bus.reset();
    let _new = account_updates_subscription(&bus, "DU2")?;

    drop(old);
    assert_eq!(
        count_frames(&stream.captured(), &account_updates_cancel()),
        0,
        "dead handle wrote a cancel"
    );
    assert_eq!(account_updates_slot(&bus), Some(account("DU2")));
    Ok(())
}

/// `MessageBus::send_message` writes through to the connection.
#[test]
fn send_message_writes_through() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let mb: &dyn MessageBus = bus.as_ref();

    mb.send_message(b"global-cancel-bytes")?;

    let captured = stream.captured();
    assert!(captured.windows(b"global-cancel-bytes".len()).any(|w| w == b"global-cancel-bytes"));
    Ok(())
}

/// `MessageBus::create_order_update_subscription` returns `AlreadySubscribed`
/// on duplicate calls while the first is held; dropping it frees the slot at
/// once (see `drop_then_recreate_order_update_stream`).
#[test]
fn create_order_update_subscription_is_unique() -> Result<(), Error> {
    let (_, bus) = make_bus();
    let mb: &dyn MessageBus = bus.as_ref();

    let _first = mb.create_order_update_subscription()?;
    let err = mb.create_order_update_subscription().expect_err("duplicate fails");
    assert!(matches!(err, Error::AlreadySubscribed), "got: {err:?}");
    Ok(())
}

/// `Subscription::cancel` frees the order-update slot while the handle is
/// still held, once the cleanup thread processes the signal (#911).
#[test]
fn order_update_stream_cancel_frees_slot() -> Result<(), Error> {
    let (_, bus) = make_bus();
    let handle = bus.start_cleanup_thread();

    let first = wrap_subscription::<crate::orders::OrderUpdate>(bus.clone(), bus.create_order_update_subscription()?);
    first.cancel();
    drain_cleanup_signals(&bus);
    let _second = bus.create_order_update_subscription().expect("slot still taken after cancel");

    bus.request_shutdown();
    handle.join().expect("cleanup thread join");
    Ok(())
}

/// Shutdown ends a live order-update stream with `Error::Shutdown` and frees
/// the slot. Before #871 the stream got nothing and blocked forever.
#[test]
fn order_update_stream_ends_on_shutdown() -> Result<(), Error> {
    let (_, bus) = make_bus();
    let updates = bus.create_order_update_subscription()?;

    bus.ensure_shutdown();

    let item = updates.next_before_routed(Instant::now() + TICK);
    assert!(matches!(item, Some(RoutedItem::Error(Error::Shutdown))), "got: {item:?}");
    assert!(bus.order_taps.updates_lease().is_none(), "slot should be released");
    Ok(())
}

/// After shutdown, a new order-update stream is refused rather than
/// returned as a stream nothing will ever end (#871).
#[test]
fn create_order_update_subscription_after_shutdown_fails() {
    let (_, bus) = make_bus();
    bus.ensure_shutdown();

    let err = bus.create_order_update_subscription().expect_err("subscribe after shutdown");
    assert!(matches!(err, Error::Shutdown), "got: {err:?}");
}

/// After shutdown, the send gate refuses with `Shutdown` - not the
/// `ConnectionReset` that means "reconnecting", which would invite a retry
/// against a client that is gone (#1052).
#[test]
fn send_after_shutdown_fails_with_shutdown() {
    let (_, bus) = make_bus();
    bus.ensure_shutdown();

    let sent = bus.send_request(RequestId::nth(1), &[]).err();
    assert!(matches!(sent, Some(Error::Shutdown)), "send_request: {sent:?}");
    assert!(matches!(bus.wait_connected(None), Err(Error::Shutdown)));
}

/// A notice stream opened after shutdown is already at end-of-stream, like
/// the streams shutdown closed (#871).
#[test]
fn notice_subscribe_after_shutdown_is_closed() {
    let (_, bus) = make_bus();
    bus.ensure_shutdown();

    let notices = bus.connection.notice_broadcaster.subscribe();
    bus.connection
        .notice_broadcaster
        .broadcast(crate::messages::Notice::synthesized(-1, "late".into()));
    let got = notices.recv_timeout(TICK);
    assert!(matches!(got, Err(crossbeam::channel::RecvTimeoutError::Disconnected)), "{got:?}");
}

/// Warning code (2104) bound to a real request_id is delivered as a
/// `RoutedItem::Notice` to the owning subscription — stream stays open.
#[test]
fn warning_with_request_id_delivers_notice() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let request_id = RequestId::nth(42);
    let sub = bus.send_request(request_id, &[])?;

    stream.push_inbound(error_frame(request_id.raw(), 2104, FARM_OK_MSG));
    bus.dispatch()?;

    let item = sub.next_before_routed(Instant::now() + TICK).expect("notice not delivered");
    match item {
        RoutedItem::Notice(notice) => {
            assert_eq!(notice.request_id, Some(request_id.raw()));
            assert_eq!(notice.code, 2104);
            assert_eq!(notice.message, "Market data farm connection is OK:usfarm");
        }
        other => panic!("expected RoutedItem::Notice, got {other:?}"),
    }

    // Stream stays open: a follow-up send delivers normally.
    stream.push_inbound(body(&format!("89|{request_id}|payload|")));
    bus.dispatch()?;
    let item = sub.next_before_routed(Instant::now() + TICK).expect("follow-up message lost");
    assert!(matches!(item, RoutedItem::Response(_)), "got: {item:?}");
    Ok(())
}

/// Data advisory (code 10167) bound to a real request_id is informational:
/// TWS proceeds with delayed data, so it is delivered as a `RoutedItem::Notice`
/// and the stream stays open for the follow-up data — not routed as an error
/// that would terminate the subscription.
#[test]
fn data_advisory_with_request_id_keeps_stream_open() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let request_id = RequestId::nth(42);
    let sub = bus.send_request(request_id, &[])?;

    let code = 10167; // data advisory: "Displaying delayed market data."
    stream.push_inbound(error_frame(request_id.raw(), code, "Displaying delayed market data."));
    bus.dispatch()?;

    let item = sub.next_before_routed(Instant::now() + TICK).expect("notice not delivered");
    match item {
        RoutedItem::Notice(notice) => {
            assert_eq!(notice.code, code);
            assert!(notice.is_data_advisory());
        }
        other => panic!("expected RoutedItem::Notice, got {other:?}"),
    }

    // Stream stays open: the delayed data the advisory promised arrives.
    stream.push_inbound(body(&format!("89|{request_id}|payload|")));
    bus.dispatch()?;
    let item = sub.next_before_routed(Instant::now() + TICK).expect("delayed data lost");
    assert!(matches!(item, RoutedItem::Response(_)), "got: {item:?}");
    Ok(())
}

/// Hard error (code 200) bound to a real request_id is delivered as a
/// `RoutedItem::Error` to the owning subscription. The subscription
/// terminates: subsequent reads return `None`.
#[test]
fn hard_error_with_request_id_terminates_subscription() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let request_id = RequestId::nth(42);
    let sub = bus.send_request(request_id, &[])?;

    stream.push_inbound(error_frame(request_id.raw(), 200, "No security definition found"));
    bus.dispatch()?;

    let item = sub.next_before_routed(Instant::now() + TICK).expect("error not delivered");
    match item {
        RoutedItem::Error(Error::Notice(notice)) => {
            assert_eq!(notice.request_id, Some(request_id.raw()));
            assert_eq!(notice.code, 200);
            assert_eq!(notice.message, "No security definition found");
        }
        other => panic!("expected RoutedItem::Error(Notice), got {other:?}"),
    }
    Ok(())
}

/// Warning with `UNSPECIFIED_REQUEST_ID` has no owner — log only, no channel
/// write. An in-flight subscription should not see anything.
#[test]
fn warning_with_unspecified_id_is_log_only() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let sub = bus.send_request(RequestId::nth(42), &[])?;

    stream.push_inbound(error_frame(-1, 2104, FARM_OK_MSG));
    bus.dispatch()?;

    assert!(sub.try_next_routed().is_none(), "unrouted notice must not be delivered to a subscription");
    Ok(())
}

/// Request-less hard error (id = -1) is uncorrelatable, so it fails every
/// in-flight *one-shot* shared request fast (`RequestIds` here) while leaving
/// *streaming* shared requests (`RequestPositions`) untouched — and still fans
/// out to the global notice stream. Regression for #694 (callers hung forever).
#[test]
fn request_less_hard_error_fails_one_shot_and_spares_stream() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let notice_stream = bus.notice_subscribe();
    let one_shot = bus.send_shared_request(OutgoingMessages::RequestIds, &[])?;
    let streaming = bus.send_shared_request(OutgoingMessages::RequestPositions, &[])?;

    // 321 "read-only mode" is the live-reproduced case; non-warning, id = -1.
    stream.push_inbound(error_frame(-1, 321, READ_ONLY_MSG));
    bus.dispatch()?;

    // One-shot caller fails fast with the real error instead of hanging. Read via
    // the legacy `next()` projection — the same path `next_valid_order_id` and the
    // `one_shot_shared` helper consume — so a `Some(Err(..))` surfaces to callers.
    match one_shot.next_timeout(TICK).expect("one-shot got no error") {
        Err(Error::Notice(notice)) => {
            assert_eq!(notice.code, 321);
            assert_eq!(notice.message, READ_ONLY_MSG);
        }
        other => panic!("expected Err(Notice), got {other:?}"),
    }
    // Streaming shared subscription is not terminated by the unrelated error.
    assert!(
        streaming.try_next_routed().is_none(),
        "streaming shared sub must not receive the request-less error"
    );
    // Global notice stream still observes it.
    let notice = notice_stream.next_timeout(TICK).expect("notice stream missed hard error").expect_notice();
    assert_eq!(notice.request_id, None);
    assert_eq!(notice.code, 321);
    Ok(())
}

/// A request-less *warning* stays notice-only: it must not fail an in-flight
/// one-shot shared request (only non-warning hard errors trip fail-fast).
#[test]
fn request_less_warning_does_not_fail_one_shot() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let one_shot = bus.send_shared_request(OutgoingMessages::RequestIds, &[])?;

    stream.push_inbound(error_frame(-1, 2104, "Market data farm connection is OK:usfarm"));
    bus.dispatch()?;

    assert!(one_shot.try_next_routed().is_none(), "warning must not fail a one-shot shared request");
    Ok(())
}

/// A request-less *system message* (1102, connectivity restored with data
/// maintained) reports a connection-wide state change, not a failed request.
/// It must reach the notice stream without failing in-flight one-shot shared
/// requests - `managed_accounts`, `server_time`, `next_valid_order_id`.
#[test]
fn request_less_system_message_does_not_fail_one_shot() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let notice_stream = bus.notice_subscribe();
    let one_shot = bus.send_shared_request(OutgoingMessages::RequestIds, &[])?;

    let code = crate::messages::CONNECTIVITY_RESTORED_DATA_MAINTAINED_CODE;
    stream.push_inbound(error_frame(-1, code, CONNECTIVITY_RESTORED_MSG));
    bus.dispatch()?;

    assert!(
        one_shot.try_next_routed().is_none(),
        "system message must not fail a one-shot shared request"
    );

    let notice = notice_stream
        .next_timeout(TICK)
        .expect("notice stream missed system message")
        .expect_notice();
    assert_eq!(notice.code, code);
    assert!(notice.is_system_message());
    Ok(())
}

/// A request-less error fanned out while no one-shot request was in flight
/// reaches nobody: a one-shot request made afterwards has a queue of its own
/// and reads only its own response.
#[test]
fn one_shot_shared_request_does_not_see_earlier_error() -> Result<(), Error> {
    let (stream, bus) = make_bus();

    stream.push_inbound(error_frame(-1, 321, READ_ONLY_MSG));
    bus.dispatch()?;

    let one_shot = bus.send_shared_request(OutgoingMessages::RequestIds, &[])?;
    assert!(
        one_shot.try_next_routed().is_none(),
        "error from before the request must not be delivered"
    );

    stream.push_inbound(binary_proto(
        crate::messages::IncomingMessages::NextValidId as i32,
        &next_valid_id().order_id(90).to_proto(),
    ));
    bus.dispatch()?;

    let message = one_shot.next_timeout(TICK).expect("one-shot response missing")?;
    assert_eq!(message.message_type(), crate::messages::IncomingMessages::NextValidId);
    Ok(())
}

/// Two one-shot requests of the same type in flight at once each read the
/// reply: neither takes it from the other.
#[test]
fn concurrent_one_shot_shared_requests_each_receive_reply() -> Result<(), Error> {
    let (stream, bus) = make_bus();

    let first = bus.send_shared_request(OutgoingMessages::RequestCurrentTime, &[])?;
    let second = bus.send_shared_request(OutgoingMessages::RequestCurrentTime, &[])?;

    stream.push_inbound(body("49|1|1700000000|"));
    bus.dispatch()?;

    for (name, sub) in [("first", &first), ("second", &second)] {
        let message = sub.next_timeout(TICK).unwrap_or_else(|| panic!("{name} one-shot got no reply"))?;
        assert_eq!(message.peek_int(2)?, 1_700_000_000, "{name}");
        assert!(sub.try_next_routed().is_none(), "{name} one-shot received more than the reply");
    }
    Ok(())
}

/// Every live subscription of a shared streaming type receives every frame
/// from its own reply on, as with the async broadcast. TWS answers each
/// `RequestPositions` with a full list and a `PositionEnd`: the first
/// subscription, a live stream, reads both replies; the second passes over
/// the first reply and reads its own.
#[test]
fn live_shared_subscriptions_each_receive_every_frame() -> Result<(), Error> {
    use crate::messages::IncomingMessages as M;
    let (stream, bus) = make_bus();

    let first = bus.send_shared_request(OutgoingMessages::RequestPositions, &[])?;
    let second = bus.send_shared_request(OutgoingMessages::RequestPositions, &[])?;

    for _ in 0..2 {
        stream.push_inbound(binary_proto(
            M::Position as i32,
            &crate::proto::Position {
                account: Some("DU123".to_string()),
                ..Default::default()
            },
        ));
        stream.push_inbound(binary_proto(M::PositionEnd as i32, &crate::proto::PositionEnd {}));
        bus.dispatch()?;
        bus.dispatch()?;
    }

    let both_replies = [M::Position, M::PositionEnd, M::Position, M::PositionEnd];
    for (name, sub, expected) in [("first", &first, &both_replies[..]), ("second", &second, &both_replies[2..])] {
        for message_type in expected {
            let message = sub.next_timeout(TICK).unwrap_or_else(|| panic!("{name} got no {message_type:?}"))?;
            assert_eq!(message.message_type(), *message_type, "{name}");
        }
        assert!(sub.try_next_routed().is_none(), "{name} received an extra frame");
    }
    Ok(())
}

/// Frames dispatched before a subscription existed never reach it: a
/// `RequestPositions` subscription made after a `PositionEnd` was delivered to
/// an earlier one starts empty, and the earlier one keeps its frame.
#[test]
fn later_shared_subscription_does_not_see_earlier_frames() -> Result<(), Error> {
    let (stream, bus) = make_bus();

    let earlier = bus.send_shared_request(OutgoingMessages::RequestPositions, &[])?;
    stream.push_inbound(binary_proto(
        crate::messages::IncomingMessages::PositionEnd as i32,
        &crate::proto::PositionEnd {},
    ));
    bus.dispatch()?;

    let later = bus.send_shared_request(OutgoingMessages::RequestPositions, &[])?;
    assert!(later.try_next_routed().is_none(), "frame from before the request was delivered");

    let message = earlier.next_timeout(TICK).expect("earlier subscription lost its frame")?;
    assert_eq!(message.message_type(), crate::messages::IncomingMessages::PositionEnd);
    Ok(())
}

/// A reset with no subscription in flight leaves nothing behind: a streaming
/// shared request made after it reads its own responses, not a stale
/// `ConnectionReset`.
#[test]
fn later_shared_subscription_does_not_see_earlier_reset() -> Result<(), Error> {
    let (stream, bus) = make_bus();

    bus.reset();

    let sub = bus.send_shared_request(OutgoingMessages::RequestOpenOrders, &[])?;
    assert!(sub.try_next_routed().is_none(), "reset from before the request was delivered");

    stream.push_inbound(binary_proto(
        crate::messages::IncomingMessages::OpenOrderEnd as i32,
        &crate::proto::OpenOrdersEnd {},
    ));
    bus.dispatch()?;

    let message = sub.next_timeout(TICK).expect("response missing")?;
    assert_eq!(message.message_type(), crate::messages::IncomingMessages::OpenOrderEnd);
    Ok(())
}

/// A data frame and the end frame of a reply to each shared request TWS
/// answers one request at a time (`ChannelMapping::reply_end`).
struct ReplyFrames {
    request: OutgoingMessages,
    data: (IncomingMessages, Vec<u8>),
    end: (IncomingMessages, Vec<u8>),
}

fn reply_frames() -> Vec<ReplyFrames> {
    use crate::messages::IncomingMessages as M;
    let frame = |message_type: M, body: &dyn Fn(M) -> Vec<u8>| (message_type, body(message_type));
    let open_order = || {
        frame(M::OpenOrder, &|m| {
            binary_proto(
                m as i32,
                &crate::proto::OpenOrder {
                    order_id: Some(7),
                    ..Default::default()
                },
            )
        })
    };
    let open_orders_end = || frame(M::OpenOrderEnd, &|m| binary_proto(m as i32, &crate::proto::OpenOrdersEnd {}));
    vec![
        ReplyFrames {
            request: OutgoingMessages::RequestOpenOrders,
            data: open_order(),
            end: open_orders_end(),
        },
        ReplyFrames {
            request: OutgoingMessages::RequestAllOpenOrders,
            data: open_order(),
            end: open_orders_end(),
        },
        ReplyFrames {
            request: OutgoingMessages::RequestCompletedOrders,
            data: frame(M::CompletedOrder, &|m| binary_proto(m as i32, &crate::proto::CompletedOrder::default())),
            end: frame(M::CompletedOrdersEnd, &|m| binary_proto(m as i32, &crate::proto::CompletedOrdersEnd {})),
        },
        ReplyFrames {
            request: OutgoingMessages::RequestPositions,
            data: frame(M::Position, &|m| binary_proto(m as i32, &crate::proto::Position::default())),
            end: frame(M::PositionEnd, &|m| binary_proto(m as i32, &crate::proto::PositionEnd {})),
        },
    ]
}

/// A second request made while the first one's reply is arriving reads its
/// own full reply, not the tail of the first: TWS answers each request with
/// a full reply and its own end marker, in the order sent.
#[test]
fn overlapping_shared_request_reads_its_own_reply() -> Result<(), Error> {
    for ReplyFrames {
        request,
        data: (data_type, data),
        end: (end_type, end),
    } in reply_frames()
    {
        let (stream, bus) = make_bus();
        let first = bus.send_shared_request(request, &[])?;
        stream.push_inbound(data.clone());
        bus.dispatch()?;

        let second = bus.send_shared_request(request, &[])?;
        for frame in [end.clone(), data.clone(), end.clone()] {
            stream.push_inbound(frame);
            bus.dispatch()?;
        }

        let read = |sub: &InternalSubscription, count| -> Vec<IncomingMessages> {
            (0..count)
                .map(|_| sub.next_timeout(TICK).expect("reply cut short").unwrap().message_type())
                .collect()
        };
        assert_eq!(read(&second, 2), [data_type, end_type], "{request:?}: second request read another reply");
        assert!(second.try_next_routed().is_none(), "{request:?}: second request read past its reply");
        assert_eq!(read(&first, 3), [data_type, end_type, data_type], "{request:?}");
    }
    Ok(())
}

#[test]
fn restored_outages_survive_without_a_notice_subscriber() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let client = crate::client::blocking::Client::stubbed(bus.clone(), crate::server_versions::PROTOBUF_REST_MESSAGES_3);

    let before = client.restored_outages();
    stream.push_inbound(error_frame(-1, 1100, "Connectivity lost"));
    bus.dispatch()?;
    stream.push_inbound(error_frame(-1, 1101, "Connectivity restored, data lost"));
    bus.dispatch()?;
    let after = client.restored_outages();

    assert_eq!(before, RestoredOutages { socket: 0, count: 0 });
    assert_eq!(after, RestoredOutages { socket: 0, count: 1 });
    Ok(())
}

/// While TWS reports its link lost, a listing is refused before it is written
/// or counted, so a listing after the 1102 reads the next reply TWS sends.
#[test]
fn open_orders_refused_while_tws_link_is_lost() -> Result<(), Error> {
    use crate::messages::IncomingMessages as M;
    use crate::messages::OutgoingMessages as O;

    let (stream, bus) = make_bus();
    let _before_loss = bus.send_shared_request(O::RequestOpenOrders, b"before loss")?;
    let before_loss = stream.captured();

    stream.push_inbound(error_frame(-1, 1100, "Connectivity lost"));
    bus.dispatch()?;

    for request in [O::RequestOpenOrders, O::RequestAllOpenOrders] {
        let result = bus.send_shared_request(request, b"refused");
        assert!(matches!(result, Err(Error::TwsLinkLost)), "{request:?} was not refused");
        assert_eq!(stream.captured(), before_loss, "{request:?} wrote to the socket");
        assert_eq!(unanswered(&bus, M::OpenOrderEnd), 1, "{request:?} changed the reply queue");
    }

    stream.push_inbound(error_frame(-1, 1102, "Connectivity restored"));
    bus.dispatch()?;
    let restored = bus.send_shared_request(O::RequestAllOpenOrders, b"restored")?;
    for frame in open_orders_reply(41).into_iter().chain(open_orders_reply(42)) {
        stream.push_inbound(frame);
        bus.dispatch()?;
    }

    let reply: Vec<_> = std::iter::from_fn(|| restored.try_next_routed())
        .map(|item| match item {
            RoutedItem::Response(message) => (message.message_type(), message.order_id()),
            other => panic!("unexpected item {other:?}"),
        })
        .collect();
    assert_eq!(stream.captured(), [before_loss, encode_raw_length(b"restored")].concat());
    assert_eq!(reply, [(M::OpenOrder, Some(42)), (M::OpenOrderEnd, None)]);
    assert_eq!(unanswered(&bus, M::OpenOrderEnd), 0);
    Ok(())
}

/// `all_open_orders` overlapping `open_orders` reads its own result set:
/// both replies carry `OpenOrder` frames and `OpenOrderEnd`, and TWS sends
/// the own-orders reply first.
#[test]
fn overlapping_open_orders_and_all_open_orders_read_own_result_sets() -> Result<(), Error> {
    use crate::messages::IncomingMessages as M;
    let (stream, bus) = make_bus();
    let open_order = |order_id| {
        binary_proto(
            M::OpenOrder as i32,
            &crate::proto::OpenOrder {
                order_id: Some(order_id),
                ..Default::default()
            },
        )
    };
    let end = || binary_proto(M::OpenOrderEnd as i32, &crate::proto::OpenOrdersEnd {});

    let own = bus.send_shared_request(OutgoingMessages::RequestOpenOrders, &[])?;
    let all = bus.send_shared_request(OutgoingMessages::RequestAllOpenOrders, &[])?;
    for frame in [open_order(1), end(), open_order(1), open_order(2), end()] {
        stream.push_inbound(frame);
        bus.dispatch()?;
    }

    let read = |sub: &InternalSubscription, count| -> Vec<(M, Option<i32>)> {
        (0..count)
            .map(|_| {
                let message = sub.next_timeout(TICK).expect("reply cut short").unwrap();
                (message.message_type(), message.order_id())
            })
            .collect()
    };
    assert_eq!(read(&own, 2), [(M::OpenOrder, Some(1)), (M::OpenOrderEnd, None)]);
    assert_eq!(read(&all, 3), [(M::OpenOrder, Some(1)), (M::OpenOrder, Some(2)), (M::OpenOrderEnd, None)]);
    assert!(all.try_next_routed().is_none(), "all_open_orders read past its reply");
    Ok(())
}

/// TWS draws no reply to `reqAutoOpenOrders` and its stream has no end
/// marker: an `open_orders` reply on the same client ends only that request,
/// and the auto stream reads on.
#[test]
fn auto_open_orders_survives_open_orders_reply() -> Result<(), Error> {
    use crate::messages::IncomingMessages as M;
    let (stream, bus) = make_bus();
    let open_order = |order_id| {
        binary_proto(
            M::OpenOrder as i32,
            &crate::proto::OpenOrder {
                order_id: Some(order_id),
                ..Default::default()
            },
        )
    };
    let end = || binary_proto(M::OpenOrderEnd as i32, &crate::proto::OpenOrdersEnd {});

    let auto = bus.send_shared_request(OutgoingMessages::RequestAutoOpenOrders, &[])?;
    let own = bus.send_shared_request(OutgoingMessages::RequestOpenOrders, &[])?;
    for frame in [open_order(1), end(), open_order(2)] {
        stream.push_inbound(frame);
        bus.dispatch()?;
    }

    let read = |sub: &InternalSubscription, count| -> Vec<(M, Option<i32>)> {
        (0..count)
            .map(|_| {
                let message = sub.next_timeout(TICK).expect("stream cut short").unwrap();
                (message.message_type(), message.order_id())
            })
            .collect()
    };
    assert_eq!(read(&own, 2), [(M::OpenOrder, Some(1)), (M::OpenOrderEnd, None)]);
    assert_eq!(read(&auto, 2), [(M::OpenOrder, Some(1)), (M::OpenOrder, Some(2))]);
    assert!(auto.try_next_routed().is_none(), "auto_open_orders read an end marker");
    Ok(())
}

/// A reset ends every unanswered request with its session: a request made
/// after it reads the first reply that arrives.
#[test]
fn reset_forgets_unanswered_replies() -> Result<(), Error> {
    use crate::messages::IncomingMessages as M;
    let (stream, bus) = make_bus();

    let _unanswered = bus.send_shared_request(OutgoingMessages::RequestOpenOrders, &[])?;
    bus.reset();
    let after = bus.send_shared_request(OutgoingMessages::RequestOpenOrders, &[])?;
    stream.push_inbound(binary_proto(M::OpenOrderEnd as i32, &crate::proto::OpenOrdersEnd {}));
    bus.dispatch()?;

    let message = after.next_timeout(TICK).expect("request after the reset passed over its reply")?;
    assert_eq!(message.message_type(), M::OpenOrderEnd);
    Ok(())
}

/// A `cancelPositions` written right after `reqPositions` does not stop the reply: live, all
/// four positions and the `PositionEnd` arrived after it. The cancelled request stays counted,
/// so a request written next passes over that reply and reads its own.
#[test]
fn cancelled_positions_request_stays_counted() -> Result<(), Error> {
    use crate::messages::IncomingMessages as M;
    let ReplyFrames { data, end, .. } = reply_frames()
        .into_iter()
        .find(|frames| frames.request == OutgoingMessages::RequestPositions)
        .expect("positions frames");
    let (stream, bus) = make_bus();
    let mb: &dyn MessageBus = bus.as_ref();

    let cancelled = bus.send_shared_request(OutgoingMessages::RequestPositions, &[])?;
    let ticket = cancelled.shared.expect("a shared subscription carries its ticket");
    mb.cancel_shared_subscription(ticket, Some(&positions_cancel()))?;
    drop(cancelled);
    let after = bus.send_shared_request(OutgoingMessages::RequestPositions, &[])?;
    for frame in [&data.1, &end.1] {
        stream.push_inbound(frame.clone());
        bus.dispatch()?;
    }
    assert!(after.try_next_routed().is_none(), "read the cancelled request's reply");
    for frame in [&data.1, &end.1] {
        stream.push_inbound(frame.clone());
        bus.dispatch()?;
    }

    let first = after.next_timeout(TICK).expect("own position missing")?;
    let second = after.next_timeout(TICK).expect("own end missing")?;
    assert_eq!(first.message_type(), M::Position);
    assert_eq!(second.message_type(), M::PositionEnd);
    assert_eq!(unanswered(&bus, M::PositionEnd), 0, "both replies answered");
    Ok(())
}

/// A request-less 2151 retires one outstanding positions reply even when no subscription still
/// waits for it: the first request here was cancelled, so the first 2151 ends only the second
/// and retires one reply, and the second 2151 retires the other. A request made after them
/// reads the first `PositionEnd` that arrives instead of waiting for a reply that never comes.
#[test]
fn positions_unavailable_retires_one_outstanding_reply() -> Result<(), Error> {
    use crate::messages::{IncomingMessages as M, POSITIONS_UNAVAILABLE_CODE};
    let (stream, bus) = make_bus();
    let mb: &dyn MessageBus = bus.as_ref();

    let cancelled = bus.send_shared_request(OutgoingMessages::RequestPositions, &[])?;
    mb.cancel_shared_subscription(cancelled.shared.expect("a shared subscription carries its ticket"), None)?;
    drop(cancelled);
    let _second = bus.send_shared_request(OutgoingMessages::RequestPositions, &[])?;
    let mut counts = Vec::new();
    for _ in 0..2 {
        stream.push_inbound(error_frame(-1, POSITIONS_UNAVAILABLE_CODE, POSITIONS_UNAVAILABLE_MSG));
        bus.dispatch()?;
        counts.push(unanswered(&bus, M::PositionEnd));
    }
    let after = bus.send_shared_request(OutgoingMessages::RequestPositions, &[])?;
    stream.push_inbound(position_end_frame());
    bus.dispatch()?;

    assert_eq!(counts, [1, 0]);
    let message = after.next_timeout(TICK).expect("request after the 2151 passed over its reply")?;
    assert_eq!(message.message_type(), M::PositionEnd);
    Ok(())
}

/// One request-less 2151 ends every positions request still waiting for its `PositionEnd`
/// (#1359), so it retires one outstanding reply for each request it ends. A request made after
/// it reads the next `PositionEnd` even when TWS sends a single 2151 for several requests.
#[test]
fn one_positions_unavailable_retires_every_waiting_request() -> Result<(), Error> {
    use crate::messages::{IncomingMessages as M, POSITIONS_UNAVAILABLE_CODE};
    let (stream, bus) = make_bus();

    let first = bus.send_shared_request(OutgoingMessages::RequestPositions, &[])?;
    let second = bus.send_shared_request(OutgoingMessages::RequestPositions, &[])?;
    stream.push_inbound(error_frame(-1, POSITIONS_UNAVAILABLE_CODE, POSITIONS_UNAVAILABLE_MSG));
    bus.dispatch()?;
    let count = unanswered(&bus, M::PositionEnd);
    let after = bus.send_shared_request(OutgoingMessages::RequestPositions, &[])?;
    stream.push_inbound(position_end_frame());
    bus.dispatch()?;

    assert_eq!(count, 0, "a reply of an ended request still counted");
    for waiting in [&first, &second] {
        assert!(
            matches!(waiting.try_next_routed(), Some(RoutedItem::Notice(notice)) if notice.code == POSITIONS_UNAVAILABLE_CODE),
            "a waiting request missed the 2151"
        );
    }
    let message = after.next_timeout(TICK).expect("request after the 2151 passed over its reply")?;
    assert_eq!(message.message_type(), M::PositionEnd);
    Ok(())
}

/// A 2151 that arrives while a positions request is still being written
/// answers an earlier request: it ends the earlier subscription and retires
/// its reply, but the new subscription is not notified, stays counted, and
/// reads its own reply.
#[test]
fn positions_unavailable_during_a_write_spares_the_request_being_written() -> Result<(), Error> {
    use crate::messages::{IncomingMessages as M, POSITIONS_UNAVAILABLE_CODE};
    let (stream, bus) = make_bus();

    let first = bus.send_shared_request(OutgoingMessages::RequestPositions, &[])?;
    let (sender, receiver) = channel::unbounded();
    let lease = Lease::new();
    bus.shared_channels
        .subscribe(OutgoingMessages::RequestPositions, None, sender, lease.downgrade(), || {
            stream.push_inbound(error_frame(-1, POSITIONS_UNAVAILABLE_CODE, POSITIONS_UNAVAILABLE_MSG));
            bus.dispatch()
        })?;

    assert!(
        matches!(first.try_next_routed(), Some(RoutedItem::Notice(notice)) if notice.code == POSITIONS_UNAVAILABLE_CODE),
        "the earlier request missed the 2151"
    );
    assert!(receiver.try_recv().is_err(), "the request being written read the 2151");
    assert_eq!(unanswered(&bus, M::PositionEnd), 1, "the request being written lost its count");

    stream.push_inbound(position_end_frame());
    bus.dispatch()?;
    match receiver.try_recv() {
        Ok(RoutedItem::Response(message)) => assert_eq!(message.message_type(), M::PositionEnd),
        other => panic!("expected the request's own PositionEnd, got {other:?}"),
    }
    assert_eq!(unanswered(&bus, M::PositionEnd), 0);
    drop(lease);
    Ok(())
}

/// A shared request without a cancel stays counted when its subscription
/// ends without a cancel: TWS still sends its reply, and a later request
/// passes over it.
#[test]
fn ending_without_a_cancel_keeps_the_request_counted() -> Result<(), Error> {
    use crate::messages::IncomingMessages as M;
    let (stream, bus) = make_bus();
    let mb: &dyn MessageBus = bus.as_ref();

    let dropped = bus.send_shared_request(OutgoingMessages::RequestOpenOrders, &[])?;
    let ticket = dropped.shared.expect("a shared subscription carries its ticket");
    mb.cancel_shared_subscription(ticket, None)?;
    drop(dropped);
    let after = bus.send_shared_request(OutgoingMessages::RequestOpenOrders, &[])?;
    let end = || binary_proto(M::OpenOrderEnd as i32, &crate::proto::OpenOrdersEnd {});
    stream.push_inbound(end());
    bus.dispatch()?;
    assert!(after.try_next_routed().is_none(), "read the dropped request's reply");
    stream.push_inbound(end());
    bus.dispatch()?;

    let message = after.next_timeout(TICK).expect("own reply missing")?;
    assert_eq!(message.message_type(), M::OpenOrderEnd);
    Ok(())
}

/// Replies of `end` still counted as outstanding.
fn unanswered<S: Stream>(bus: &TcpMessageBus<S>, end: IncomingMessages) -> usize {
    bus.shared_channels.subscribers.lock().unwrap().unanswered.pending(end)
}

/// The registered shared subscriptions matching `predicate`.
fn shared_subscriber_count<S: Stream>(bus: &TcpMessageBus<S>, predicate: impl Fn(&SharedSubscriber) -> bool) -> usize {
    bus.shared_channels
        .subscribers
        .lock()
        .unwrap()
        .live
        .iter()
        .filter(|s| predicate(s))
        .count()
}

/// Dropping a shared subscription removes its registration, so no response
/// type it was registered under delivers to it any more. `RequestOpenOrders`
/// maps to three response types; one drop signal clears all three.
#[test]
fn dropped_shared_subscription_is_unregistered() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let handle = bus.start_cleanup_thread();

    let sub = bus.send_shared_request(OutgoingMessages::RequestOpenOrders, &[])?;
    let survivor = bus.send_shared_request(OutgoingMessages::RequestOpenOrders, &[])?;
    let registered = |bus: &TcpMessageBus<MemoryStream>| shared_subscriber_count(bus, |s| s.request == OutgoingMessages::RequestOpenOrders);
    assert_eq!(registered(&bus), 2);

    drop(sub);
    drain_cleanup_signals(&bus);
    assert_eq!(registered(&bus), 1, "dropped subscription still registered");

    // TWS answers the dropped request first; the survivor passes over that
    // reply.
    stream.push_inbound(binary_proto(
        crate::messages::IncomingMessages::OpenOrderEnd as i32,
        &crate::proto::OpenOrdersEnd {},
    ));
    bus.dispatch()?;
    assert!(survivor.try_next_routed().is_none(), "survivor read the dropped request's reply");

    // The survivor is the one still registered: every response type of the
    // mapping still delivers to it, once.
    for message_type in shared_channel_configuration::response_types(OutgoingMessages::RequestOpenOrders).unwrap() {
        stream.push_inbound(match message_type {
            crate::messages::IncomingMessages::OpenOrder => binary_proto(
                *message_type as i32,
                &crate::proto::OpenOrder {
                    order_id: Some(7),
                    ..Default::default()
                },
            ),
            crate::messages::IncomingMessages::OrderStatus => binary_proto(
                *message_type as i32,
                &crate::proto::OrderStatus {
                    order_id: Some(7),
                    ..Default::default()
                },
            ),
            crate::messages::IncomingMessages::OpenOrderEnd => binary_proto(*message_type as i32, &crate::proto::OpenOrdersEnd {}),
            other => panic!("unexpected response type {other:?} in the RequestOpenOrders mapping"),
        });
        bus.dispatch()?;
        let message = survivor
            .next_timeout(TICK)
            .unwrap_or_else(|| panic!("survivor got no {message_type:?}"))?;
        assert_eq!(message.message_type(), *message_type);
    }
    assert!(survivor.try_next_routed().is_none(), "survivor received a frame twice");

    bus.request_shutdown();
    handle.join().expect("cleanup thread join");
    Ok(())
}

/// Until the cleanup thread processes the drop signal, a send to the dropped
/// subscription's queue fails; the dispatcher removes the registration then,
/// so nothing accumulates and a queue with no reader is not left registered.
#[test]
fn send_to_dropped_shared_subscription_unregisters_it() -> Result<(), Error> {
    let (stream, bus) = make_bus();

    let sub = bus.send_shared_request(OutgoingMessages::RequestPositions, &[])?;
    drop(sub);
    assert_eq!(
        shared_subscriber_count(&bus, |_| true),
        1,
        "no cleanup thread: the drop signal is still queued"
    );

    stream.push_inbound(binary_proto(
        crate::messages::IncomingMessages::PositionEnd as i32,
        &crate::proto::PositionEnd {},
    ));
    bus.dispatch()?;

    assert_eq!(shared_subscriber_count(&bus, |_| true), 0, "send to a dropped queue must unregister it");
    Ok(())
}

/// `cancel()` on a shared subscription delivers `Error::Cancelled` to its own
/// queue, so a thread blocked in `next()` on the same handle returns, and
/// unregisters it: a frame of its type dispatched afterwards is not queued on
/// the cancelled handle, while a subscription made afterwards receives it.
#[test]
fn shared_subscription_cancel_notifies_and_unregisters() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let handle = bus.start_cleanup_thread();

    let sub = bus.send_shared_request(OutgoingMessages::RequestPositions, &[])?;
    sub.cancel();
    drain_cleanup_signals(&bus);
    assert_eq!(shared_subscriber_count(&bus, |_| true), 0, "cancelled subscription still registered");

    let later = bus.send_shared_request(OutgoingMessages::RequestPositions, &[])?;
    // TWS answers the cancelled request too; `later` passes over that reply.
    for _ in 0..2 {
        stream.push_inbound(binary_proto(
            crate::messages::IncomingMessages::PositionEnd as i32,
            &crate::proto::PositionEnd {},
        ));
        bus.dispatch()?;
    }

    let resp = sub.next_timeout(TICK).expect("cancelled shared subscription got no notification");
    assert!(matches!(resp, Err(Error::Cancelled)), "{resp:?}");
    assert!(sub.try_next_routed().is_none(), "frame queued on a cancelled handle");
    let message = later.next_timeout(TICK).expect("later subscription got nothing")?;
    assert_eq!(message.message_type(), crate::messages::IncomingMessages::PositionEnd);

    drop(sub);
    drain_cleanup_signals(&bus);
    assert_eq!(
        shared_subscriber_count(&bus, |_| true),
        1,
        "drop after cancel removed the wrong registration"
    );

    bus.request_shutdown();
    handle.join().expect("cleanup thread join");
    Ok(())
}

/// `Subscription::cancel()` on a shared stream unregisters the handle through
/// the same path, so a cancelled `positions()` handle kept in a struct stops
/// collecting frames while the count is released for the cancel.
#[test]
fn subscription_cancel_unregisters_shared_handle() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let handle = bus.start_cleanup_thread();
    let cancel = positions_cancel();

    let sub = positions_subscription(&bus)?;
    sub.cancel();
    drain_cleanup_signals(&bus);
    assert_eq!(count_frames(&stream.captured(), &cancel), 1);
    assert_eq!(shared_subscriber_count(&bus, |_| true), 0, "cancelled subscription still registered");

    bus.request_shutdown();
    handle.join().expect("cleanup thread join");
    Ok(())
}

/// `reset` unregisters every shared subscription after failing it once (not
/// once per response type): a frame of the type dispatched afterwards is not
/// queued on the dead handle, and a resubscription made after the reset
/// receives it.
#[test]
fn reset_unregisters_shared_subscriptions() -> Result<(), Error> {
    let (stream, bus) = make_bus();

    let old = bus.send_shared_request(OutgoingMessages::RequestPositions, &[])?;
    bus.reset();
    assert_eq!(shared_subscriber_count(&bus, |_| true), 0, "reset left a registration behind");

    let new = bus.send_shared_request(OutgoingMessages::RequestPositions, &[])?;
    stream.push_inbound(binary_proto(
        crate::messages::IncomingMessages::PositionEnd as i32,
        &crate::proto::PositionEnd {},
    ));
    bus.dispatch()?;

    let resp = old.next_timeout(TICK).expect("dead handle got no reset");
    assert!(matches!(resp, Err(Error::ConnectionReset)), "{resp:?}");
    assert!(
        old.try_next_routed().is_none(),
        "dead handle got a second reset or a frame; a reset is delivered once, not once per response type"
    );
    let message = new.next_timeout(TICK).expect("resubscription got nothing")?;
    assert_eq!(message.message_type(), crate::messages::IncomingMessages::PositionEnd);
    Ok(())
}

/// A notice bound to an id below the request floor is an order's: it goes to
/// the order subscription for that id.
#[test]
fn warning_with_order_id_routes_to_order_channel() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let sub = bus.send_order_request(OrderId::from(7), &[])?;

    stream.push_inbound(error_frame(7, 2104, "Order warning"));
    bus.dispatch()?;

    let item = sub.next_before_routed(Instant::now() + TICK).expect("order notice not delivered");
    match item {
        RoutedItem::Notice(notice) => {
            assert_eq!(notice.code, 2104);
            assert_eq!(notice.message, "Order warning");
        }
        other => panic!("expected RoutedItem::Notice, got {other:?}"),
    }
    Ok(())
}

// ---- end-to-end Subscription consumer tests for Notice delivery ----
//
// Mirror the dispatcher routing tests above, one layer up: drive bytes through
// the production dispatcher and assert via the public `Subscription<T>::next()`
// / `iter_data()` API that the consumer sees `SubscriptionItem::Notice` /
// `Err(_)` / `None` as expected.

const CONNECTIVITY_RESTORED_MSG: &str = "Connectivity between IB and TWS has been restored - data maintained.";
const READ_ONLY_MSG: &str = "The API interface is currently in Read-Only mode.";

fn wrap_subscription<T: crate::subscriptions::StreamDecoder<T>>(
    bus: Arc<TcpMessageBus<MemoryStream>>,
    internal: InternalSubscription,
) -> crate::subscriptions::sync::Subscription<T> {
    crate::subscriptions::sync::Subscription::new(bus, internal, DecoderContext::default())
}

type NoticeFixture = (
    MemoryStream,
    Arc<TcpMessageBus<MemoryStream>>,
    crate::subscriptions::sync::Subscription<NoticeTestData>,
);

fn make_request_subscription(request_id: RequestId) -> Result<NoticeFixture, Error> {
    let (stream, bus) = make_bus();
    let internal = bus.send_request(request_id, &[])?;
    let sub = wrap_subscription(bus.clone(), internal);
    Ok((stream, bus, sub))
}

fn make_order_subscription(order_id: OrderId) -> Result<NoticeFixture, Error> {
    let (stream, bus) = make_bus();
    let internal = bus.send_order_request(order_id, &[])?;
    let sub = wrap_subscription(bus.clone(), internal);
    Ok((stream, bus, sub))
}

/// Code 2104 on a request id surfaces as `SubscriptionItem::Notice` without
/// terminating; a follow-up data message arrives normally on the same stream.
#[test]
fn subscription_notice_delivery_request_keyed() -> Result<(), Error> {
    use crate::subscriptions::SubscriptionItem;

    let (stream, bus, subscription) = make_request_subscription(RequestId::nth(42))?;

    stream.push_inbound(farm_ok_frame_42());
    bus.dispatch()?;

    match subscription.next_timeout(TICK) {
        Some(Ok(SubscriptionItem::Notice(notice))) => {
            assert_eq!(notice.code, 2104);
            assert_eq!(notice.message, FARM_OK_MSG);
        }
        other => panic!("expected SubscriptionItem::Notice, got {other:?}"),
    }

    stream.push_inbound(body(&format!("89|{}|payload|", RequestId::nth(42))));
    bus.dispatch()?;
    match subscription.next_timeout(TICK) {
        Some(Ok(SubscriptionItem::Data(_))) => {}
        other => panic!("expected SubscriptionItem::Data, got {other:?}"),
    }
    Ok(())
}

/// Partial entitlement can precede delayed Greeks on the same request.
#[test]
fn subscription_10091_preserves_later_option_computation() -> Result<(), Error> {
    use crate::contracts::tick_types::TickType;
    use crate::market_data::realtime::TickTypes;
    use crate::messages::IncomingMessages;
    use crate::subscriptions::SubscriptionItem;
    use crate::testdata::builders::{market_data::tick_option_computation, ResponseProtoEncoder};

    let (stream, bus) = make_bus();
    let request_id = RequestId::nth(42);
    let internal = bus.send_request(request_id, &[])?;
    let subscription = wrap_subscription::<TickTypes>(bus.clone(), internal);
    let computation = tick_option_computation()
        .request_id(request_id.raw())
        .tick_type(i32::from(TickType::DelayedModelOption))
        .tick_attrib(0)
        .delta(0.5)
        .to_proto();

    // Both frames are dispatched before polling: the error must not hide
    // an already-queued computation on the same request.
    stream.push_inbound(error_frame(request_id.raw(), 10091, "Synthetic partial-entitlement advisory"));
    stream.push_inbound(binary_proto(IncomingMessages::TickOptionComputation as i32, &computation));
    bus.dispatch()?;
    bus.dispatch()?;

    match subscription.next_timeout(TICK) {
        Some(Ok(SubscriptionItem::Notice(notice))) => {
            assert_eq!(notice.request_id, Some(request_id.raw()));
            assert_eq!(notice.code, 10091);
            assert_eq!(notice.message, "Synthetic partial-entitlement advisory");
            assert!(notice.is_data_advisory());
        }
        other => panic!("expected nonterminal 10091 notice, got {other:?}"),
    }
    match subscription.next_timeout(TICK) {
        Some(Ok(SubscriptionItem::Data(TickTypes::OptionComputation(greeks)))) => {
            assert_eq!(greeks.tick_type, TickType::DelayedModelOption);
            assert_eq!(greeks.tick_attribute, Some(0));
            assert_eq!(greeks.delta, Some(0.5));
            assert_eq!(greeks.implied_volatility, None);
        }
        other => panic!("option computation after 10091 lost: {other:?}"),
    }
    Ok(())
}

/// A depth-book reset (317) precedes the rows that rebuild it on the same
/// request. It must not end the depth stream (#806), and arrives as
/// `MarketDepths::Reset` so `iter_data()` keeps it (#899).
#[test]
fn subscription_317_yields_reset_then_rows() -> Result<(), Error> {
    use crate::market_data::realtime::{DepthOperation, DepthSide, MarketDepths};
    use crate::messages::IncomingMessages;
    use crate::testdata::builders::{market_data::market_depth_response, ResponseProtoEncoder};

    let (stream, bus) = make_bus();
    let request_id = RequestId::nth(42);
    let internal = bus.send_request(request_id, &[])?;
    let subscription = wrap_subscription::<MarketDepths>(bus.clone(), internal);
    let row = market_depth_response()
        .request_id(request_id.raw())
        .position(0)
        .operation(0)
        .side(1)
        .price(101.5)
        .size(3.0)
        .to_proto();

    // Both frames are dispatched before polling: the reset must not hide the
    // first row of the rebuilt book.
    stream.push_inbound(error_frame(
        request_id.raw(),
        317,
        "Market depth data has been RESET. Please empty deep book contents before applying any new entries.",
    ));
    stream.push_inbound(binary_proto(IncomingMessages::MarketDepth as i32, &row));
    bus.dispatch()?;
    bus.dispatch()?;

    let mut depths = subscription.timeout_iter_data(TICK);
    match depths.next() {
        Some(Ok(MarketDepths::Reset)) => {}
        other => panic!("expected MarketDepths::Reset, got {other:?}"),
    }
    match depths.next() {
        Some(Ok(MarketDepths::MarketDepth(depth))) => {
            assert_eq!(depth.position, 0);
            assert_eq!(depth.operation, DepthOperation::Insert);
            assert_eq!(depth.side, DepthSide::Bid);
            assert_eq!(depth.price, 101.5);
            assert_eq!(depth.size, 3.0);
        }
        other => panic!("market depth row after 317 lost: {other:?}"),
    }
    Ok(())
}

/// Hard error (code 200) surfaces as `Some(Err(_))`; subsequent reads return `None`.
#[test]
fn subscription_hard_error_terminates_stream() -> Result<(), Error> {
    let (stream, bus, subscription) = make_request_subscription(RequestId::nth(42))?;

    let request_id = RequestId::nth(42);
    stream.push_inbound(error_frame(request_id.raw(), 200, "No security definition found"));
    stream.push_inbound(body(&format!("89|{request_id}|payload|")));
    bus.dispatch()?;
    bus.dispatch()?;

    match subscription.next_timeout(TICK) {
        Some(Err(Error::Notice(notice))) => {
            assert_eq!(notice.code, 200);
            assert_eq!(notice.message, "No security definition found");
        }
        other => panic!("expected Some(Err(Error::Notice)), got {other:?}"),
    }

    assert!(subscription.next_timeout(TICK).is_none(), "terminal error must hide even queued data");
    Ok(())
}

/// Order-keyed notice: an id below the request floor reaches the order subscription.
#[test]
fn subscription_notice_delivery_order_keyed() -> Result<(), Error> {
    use crate::subscriptions::SubscriptionItem;

    let (stream, bus, subscription) = make_order_subscription(OrderId::from(7))?;

    stream.push_inbound(error_frame(7, 2109, "Outside RTH order warning"));
    bus.dispatch()?;

    match subscription.next_timeout(TICK) {
        Some(Ok(SubscriptionItem::Notice(notice))) => {
            assert_eq!(notice.code, 2109);
            assert_eq!(notice.message, "Outside RTH order warning");
        }
        other => panic!("expected SubscriptionItem::Notice, got {other:?}"),
    }
    Ok(())
}

/// Unrouted notice (UNSPECIFIED request_id) is log-only; no channel write.
#[test]
fn subscription_unspecified_notice_not_delivered() -> Result<(), Error> {
    let (stream, bus, subscription) = make_request_subscription(RequestId::nth(42))?;

    stream.push_inbound(farm_ok_frame_unrouted());
    bus.dispatch()?;

    assert!(
        subscription.try_next().is_none(),
        "unrouted notice must not be delivered to a subscription"
    );
    Ok(())
}

/// `iter_data()` filters `SubscriptionItem::Notice` and yields only data.
#[test]
fn subscription_iter_data_filters_notices() -> Result<(), Error> {
    let (stream, bus, subscription) = make_request_subscription(RequestId::nth(42))?;

    let request_id = RequestId::nth(42);
    stream.push_inbound(body(&format!("89|{request_id}|first|")));
    stream.push_inbound(farm_ok_frame_42());
    stream.push_inbound(body(&format!("89|{request_id}|second|")));
    for _ in 0..3 {
        bus.dispatch()?;
    }

    let mut iter = subscription.timeout_iter_data(TICK);
    assert!(matches!(iter.next(), Some(Ok(NoticeTestData))), "first data missing");
    assert!(matches!(iter.next(), Some(Ok(NoticeTestData))), "second data missing");
    assert!(iter.next().is_none(), "iterator should drain after both data items");
    Ok(())
}

// ---- end-to-end NoticeStream tests (PR 5) ----
//
// Drive bytes through the production dispatcher and assert that unrouted
// notices reach `MessageBus::notice_subscribe()` consumers, while routed
// notices stay with their owning subscription.

/// An unrouted warning (`request_id == -1`, code 2104) is delivered to a
/// `notice_stream` subscriber.
#[test]
fn notice_stream_receives_unrouted_warning() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let notice_stream = bus.notice_subscribe();

    stream.push_inbound(farm_ok_frame_unrouted());
    bus.dispatch()?;

    let notice = notice_stream.next_timeout(TICK).expect("notice not delivered").expect_notice();
    assert_eq!(notice.code, 2104);
    assert_eq!(notice.message, FARM_OK_MSG);
    Ok(())
}

/// Two `notice_subscribe` calls each receive every unrouted notice.
#[test]
fn notice_stream_fans_out_to_multiple_subscribers() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let s1 = bus.notice_subscribe();
    let s2 = bus.notice_subscribe();

    stream.push_inbound(farm_ok_frame_unrouted());
    bus.dispatch()?;

    let n1 = s1.next_timeout(TICK).expect("subscriber 1 missed notice").expect_notice();
    let n2 = s2.next_timeout(TICK).expect("subscriber 2 missed notice").expect_notice();
    assert_eq!(n1.code, 2104);
    assert_eq!(n2.code, 2104);
    Ok(())
}

/// Severity-agnostic: an unrouted hard error (e.g. code 504) also fans out.
#[test]
fn notice_stream_receives_unrouted_hard_error() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let notice_stream = bus.notice_subscribe();

    // code 504 — "Not connected" — is non-warning.
    stream.push_inbound(error_frame(-1, 504, "Not connected"));
    bus.dispatch()?;

    let notice = notice_stream.next_timeout(TICK).expect("hard-error notice missed").expect_notice();
    assert_eq!(notice.code, 504);
    Ok(())
}

/// A routed notice (real `request_id`) goes to the owning subscription, NOT
/// to the global notice stream.
#[test]
fn notice_stream_skips_routed_notices() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let notice_stream = bus.notice_subscribe();
    let request_sub = bus.send_request(RequestId::nth(42), &[])?;

    stream.push_inbound(farm_ok_frame_42());
    bus.dispatch()?;

    // Routed to the owner.
    let routed = request_sub.try_next_routed();
    assert!(
        matches!(&routed, Some(crate::subscriptions::common::RoutedItem::Notice(notice)) if notice.code == 2104),
        "owner subscription missed notice: {routed:?}"
    );
    // NOT delivered to the global stream.
    assert!(notice_stream.try_next().is_none(), "routed notice leaked to global stream");
    Ok(())
}

/// Late subscribers don't see prior notices (no replay buffer).
#[test]
fn notice_stream_late_subscriber_misses_prior() -> Result<(), Error> {
    let (stream, bus) = make_bus();

    stream.push_inbound(farm_ok_frame_unrouted());
    bus.dispatch()?;

    // Subscribe AFTER the notice was broadcast.
    let late = bus.notice_subscribe();
    assert!(late.try_next().is_none(), "late subscriber should not see prior notices");
    Ok(())
}

/// Shutdown closes the broadcaster; receivers see channel-closed via `next() == None`.
#[test]
fn notice_stream_closes_on_shutdown() -> Result<(), Error> {
    let (_stream, bus) = make_bus();
    let notice_stream = bus.notice_subscribe();

    bus.ensure_shutdown();
    assert!(notice_stream.next().is_none(), "stream should close on shutdown");
    Ok(())
}

// ---- order-routing strategy tests ----
//
// `process_orders` dispatches by `order_routing_strategy(message_type, ..)`.
// Each strategy has its own route (order_id, request_id, by execution_id,
// shared-only). For each strategy we cover the positive route and the
// orphan-fallthrough.

#[test]
fn execution_data_routes_to_order_channel() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let sub = bus.send_order_request(OrderId::from(7), &[])?;

    stream.push_inbound(execution_data_frame(CLIENT_ID, -1, 7, "exec-1"));
    bus.dispatch()?;

    let msg = sub.next_timeout(TICK).expect("order sub got no message")?;
    assert_eq!(msg.message_type(), crate::messages::IncomingMessages::ExecutionData);
    assert_eq!(msg.order_id(), Some(7));
    Ok(())
}

#[test]
fn execution_data_reply_routes_to_request_channel() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let request_id = RequestId::nth(99);
    let sub = bus.send_request(request_id, &[])?;

    stream.push_inbound(execution_data_frame(CLIENT_ID, request_id.raw(), 7, "exec-1"));
    bus.dispatch()?;

    let msg = sub.next_timeout(TICK).expect("request sub got no message")?;
    assert_eq!(msg.request_id(), Some(request_id.raw()));
    Ok(())
}

#[test]
fn execution_data_end_routes_to_request_channel() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let request_id = RequestId::nth(7);
    let sub = bus.send_request(request_id, &[])?;

    stream.push_inbound(binary_proto(
        crate::messages::IncomingMessages::ExecutionDataEnd as i32,
        &crate::proto::ExecutionDetailsEnd {
            req_id: Some(request_id.raw()),
        },
    ));
    bus.dispatch()?;

    let msg = sub.next_timeout(TICK).expect("request sub got no end")?;
    assert_eq!(msg.message_type(), crate::messages::IncomingMessages::ExecutionDataEnd);
    Ok(())
}

/// `ByExecutionId`: the prior ExecutionData stores `exec-abc → order_id 7`'s
/// sender, and the CommissionsAndFeesReport rides that mapping back to the same sub.
#[test]
fn commission_and_fees_report_routes_via_execution_id_mapping() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let sub = bus.send_order_request(OrderId::from(7), &[])?;

    stream.push_inbound(execution_data_frame(CLIENT_ID, -1, 7, "exec-abc"));
    stream.push_inbound(binary_proto(
        crate::messages::IncomingMessages::CommissionsAndFeesReport as i32,
        &crate::proto::CommissionAndFeesReport {
            exec_id: Some("exec-abc".into()),
            ..Default::default()
        },
    ));

    bus.dispatch()?;
    bus.dispatch()?;

    let exec_msg = sub.next_timeout(TICK).expect("exec data missing")?;
    assert_eq!(exec_msg.message_type(), crate::messages::IncomingMessages::ExecutionData);

    let commission = sub.next_timeout(TICK).expect("commission report missing")?;
    assert_eq!(commission.message_type(), crate::messages::IncomingMessages::CommissionsAndFeesReport);
    Ok(())
}

/// `cancel_order` registers its own subscription under the order id. The
/// `place_order` subscription keeps the order's frames that follow, the fill
/// a cancel races included, and each subscription gets each frame once.
#[test]
fn order_subscription_keeps_frames_after_a_cancel_subscription_opens() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let place = bus.send_order_request(OrderId::from(7), &[])?;
    let cancel = bus.send_order_request(OrderId::from(7), &[])?;

    stream.push_inbound(order_status_frame(CLIENT_ID, 7, OrderStatusKind::PendingCancel));
    stream.push_inbound(execution_data_frame(CLIENT_ID, -1, 7, "exec-1"));
    stream.push_inbound(commission_frame("exec-1"));
    stream.push_inbound(order_status_frame(CLIENT_ID, 7, OrderStatusKind::Cancelled));
    stream.push_inbound(error_frame(7, 202, "Order Canceled - reason:"));
    for _ in 0..5 {
        bus.dispatch()?;
    }

    let expected = ["OrderStatus", "ExecutionData", "CommissionsAndFeesReport", "OrderStatus", "notice 202"];
    for (name, sub) in [("place", &place), ("cancel", &cancel)] {
        let items: Vec<String> = std::iter::from_fn(|| sub.next_before_routed(Instant::now() + TICK))
            .map(routed_label)
            .collect();
        assert_eq!(items, expected, "{name}");
    }
    Ok(())
}

/// A refused modify draws a TWS error on the order id while the order goes on
/// working. Only the newest subscription on the id, the modify's, ends on it;
/// the `place_order` subscription receives it as a notice and keeps the
/// order's frames that follow.
#[test]
fn order_error_ends_only_the_newest_subscription_on_the_order_id() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let place = bus.send_order_request(OrderId::from(7), &[])?;
    let modify = bus.send_order_request(OrderId::from(7), &[])?;

    stream.push_inbound(error_frame(7, 105, "Order being modified does not match original order."));
    stream.push_inbound(order_status_frame(CLIENT_ID, 7, OrderStatusKind::Submitted));
    for _ in 0..2 {
        bus.dispatch()?;
    }

    let place_items: Vec<String> = std::iter::from_fn(|| place.next_before_routed(Instant::now() + TICK))
        .map(routed_label)
        .collect();
    let modify_first = modify.next_before_routed(Instant::now() + TICK).map(routed_label);
    assert_eq!(place_items, ["notice 105", "OrderStatus"]);
    assert_eq!(
        modify_first.as_deref(),
        Some("error [105] Order being modified does not match original order.")
    );
    Ok(())
}

/// `let _ = client.cancel_order(id)?;` drops the cancel's subscription before
/// TWS answers. Its refusal still reaches the `place_order` subscription as a
/// notice: the later request superseded it, so it does not end on the error.
#[test]
fn order_error_after_the_newer_subscription_drops_is_a_notice() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let handle = bus.start_cleanup_thread();
    let place = bus.send_order_request(OrderId::from(7), &[])?;
    let cancel = bus.send_order_request(OrderId::from(7), &[])?;
    drop(cancel);
    drain_cleanup_signals(&bus);

    stream.push_inbound(error_frame(7, 10148, "OrderId 7 that needs to be cancelled can not be cancelled."));
    stream.push_inbound(order_status_frame(CLIENT_ID, 7, OrderStatusKind::Filled));
    for _ in 0..2 {
        bus.dispatch()?;
    }

    let place_items: Vec<String> = std::iter::from_fn(|| place.next_before_routed(Instant::now() + TICK))
        .map(routed_label)
        .collect();
    bus.request_shutdown();
    handle.join().expect("cleanup thread join");
    assert_eq!(place_items, ["notice 10148", "OrderStatus"]);
    Ok(())
}

fn routed_label(item: RoutedItem) -> String {
    match item {
        RoutedItem::Response(message) => format!("{:?}", message.message_type()),
        RoutedItem::Notice(notice) => format!("notice {}", notice.code),
        RoutedItem::Gap(gap) => format!("gap {gap}"),
        RoutedItem::Error(e) => format!("error {e}"),
    }
}

#[test]
fn completed_order_routes_to_shared_channel() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let sub = bus.send_shared_request(OutgoingMessages::RequestCompletedOrders, &[])?;

    stream.push_inbound(body("101|265598|AAPL|STK|"));
    bus.dispatch()?;

    let msg = sub.next_timeout(TICK).expect("completed orders got no message")?;
    assert_eq!(msg.peek_int(0)?, 101);
    Ok(())
}

#[test]
fn completed_orders_end_routes_to_shared_channel() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let sub = bus.send_shared_request(OutgoingMessages::RequestCompletedOrders, &[])?;

    stream.push_inbound(body("102|"));
    bus.dispatch()?;

    let msg = sub.next_timeout(TICK).expect("completed orders end got no message")?;
    assert_eq!(msg.peek_int(0)?, 102);
    Ok(())
}

/// `send_order_update` fan-out: an OpenOrder reaches both an order subscription
/// and the order-update stream when both are registered for the same order.
#[test]
fn order_update_stream_receives_open_order() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let order_sub = bus.send_order_request(OrderId::from(42), &[])?;
    let stream_sub = bus.create_order_update_subscription()?;

    stream.push_inbound(binary_proto(
        crate::messages::IncomingMessages::OpenOrder as i32,
        &crate::proto::OpenOrder {
            order_id: Some(42),
            ..Default::default()
        },
    ));
    bus.dispatch()?;

    let message = order_sub.next_timeout(TICK).expect("order sub missed open order")?;
    assert_eq!(message.message_type(), crate::messages::IncomingMessages::OpenOrder);
    let message = stream_sub.next_timeout(TICK).expect("update stream missed open order")?;
    assert_eq!(message.message_type(), crate::messages::IncomingMessages::OpenOrder);
    Ok(())
}

/// A targeted hard error reaches the order-update stream as a notice so the
/// stream can continue with later order updates.
#[test]
fn order_update_stream_receives_order_error_as_notice() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let stream_sub = bus.create_order_update_subscription()?;

    stream.push_inbound(error_frame(42, 201, "Order rejected"));
    bus.dispatch()?;

    match stream_sub
        .next_before_routed(Instant::now() + TICK)
        .expect("update stream missed order error")
    {
        RoutedItem::Notice(notice) => {
            assert_eq!(notice.request_id, Some(42));
            assert_eq!(notice.code, 201);
            assert_eq!(notice.message, "Order rejected");
        }
        other => panic!("expected RoutedItem::Notice, received {other:?}"),
    }

    stream.push_inbound(binary_proto(
        crate::messages::IncomingMessages::OpenOrder as i32,
        &crate::proto::OpenOrder {
            order_id: Some(42),
            ..Default::default()
        },
    ));
    bus.dispatch()?;

    assert!(
        matches!(stream_sub.next_before_routed(Instant::now() + TICK), Some(RoutedItem::Response(_))),
        "update stream did not remain open"
    );
    Ok(())
}

/// An error with a request-range id stays on that request's subscription:
/// the order-update stream must not receive a copy.
#[test]
fn order_update_stream_skips_data_request_error() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let stream_sub = bus.create_order_update_subscription()?;
    let request_id = RequestId::nth(42);
    let sub = bus.send_request(request_id, &[])?;

    stream.push_inbound(error_frame(request_id.raw(), 200, "No security definition found"));
    bus.dispatch()?;

    let item = sub.next_before_routed(Instant::now() + TICK).expect("error not delivered");
    assert!(matches!(item, RoutedItem::Error(Error::Notice(_))), "got: {item:?}");
    assert!(
        stream_sub.next_before_routed(Instant::now() + TICK).is_none(),
        "order-update stream must not receive a data-request error"
    );
    Ok(())
}

/// Drop signals exercise `clean_request` / `clean_order` / `clear_order_update_stream`.
/// The cleanup thread is signal-driven; `drain_cleanup_signals` bounds the
/// wait without adding an ack channel to production code.
#[test]
fn cleanup_thread_processes_drop_signals() -> Result<(), Error> {
    let (_, bus) = make_bus();
    let handle = bus.start_cleanup_thread();

    let (request_id, order_id) = (RequestId::nth(42), OrderId::from(99));
    let req = bus.send_request(request_id, &[])?;
    let order = bus.send_order_request(order_id, &[])?;
    let stream_sub = bus.create_order_update_subscription()?;

    drop(req);
    drop(order);
    drop(stream_sub);

    drain_cleanup_signals(&bus);

    assert!(!bus.requests.contains(&request_id), "request not cleaned");
    assert!(!bus.orders.contains(&order_id), "order not cleaned");
    assert!(bus.order_taps.updates_lease().is_none(), "order update stream not cleared");

    bus.request_shutdown();
    handle.join().expect("cleanup thread join");
    Ok(())
}

/// One warning per watermark multiple — not one per message, not never.
#[test]
fn backlog_watermark_fires_on_multiples_only() {
    assert!(!backlog_watermark_crossed(0));
    assert!(!backlog_watermark_crossed(1));
    assert!(!backlog_watermark_crossed(BACKLOG_WATERMARK - 1));
    assert!(backlog_watermark_crossed(BACKLOG_WATERMARK));
    assert!(!backlog_watermark_crossed(BACKLOG_WATERMARK + 1));
    assert!(backlog_watermark_crossed(2 * BACKLOG_WATERMARK));
}

/// Queue a marker drop signal behind everything already queued and wait until
/// the cleanup thread has processed it. Signals are handled FIFO by a single
/// thread, so once the marker's registration is gone, every signal sent
/// before it has been handled too.
fn drain_cleanup_signals(bus: &Arc<TcpMessageBus<MemoryStream>>) {
    const MARKER_REQUEST_ID: RequestId = RequestId::nth(987_654);
    let marker = bus.send_request(MARKER_REQUEST_ID, &[]).expect("marker request failed");
    drop(marker);

    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if !bus.requests.contains(&MARKER_REQUEST_ID) {
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("cleanup thread did not process the marker signal");
}

/// #893: drop then immediately recreate the order update stream. The dead
/// registration is replaced without waiting for the cleanup thread (which
/// used to return `AlreadySubscribed` here), and the old stream's stale signal
/// must not clear the replacement.
#[test]
fn drop_then_recreate_order_update_stream() -> Result<(), Error> {
    let (_, bus) = make_bus();

    // Cleanup thread not running yet: the old stream's signal stays queued.
    drop(bus.create_order_update_subscription()?);
    let replacement = bus.create_order_update_subscription().expect("immediate recreation failed");

    let handle = bus.start_cleanup_thread();
    drain_cleanup_signals(&bus);
    assert!(
        bus.send_order_update_item(Error::Cancelled.into()),
        "stale cleanup cleared the replacement"
    );
    let item = replacement.next_before_routed(Instant::now() + TICK);
    assert!(matches!(item, Some(RoutedItem::Error(Error::Cancelled))), "{item:?}");

    bus.request_shutdown();
    handle.join().expect("cleanup thread join");
    Ok(())
}

/// #932: cancel then recreate the order update stream, the old handle still
/// held. `cancel()` releases the lease, so the registration is replaced
/// without waiting for the cleanup thread; the old stream sends one signal,
/// none at drop, and that stale signal must not clear the replacement.
#[test]
fn cancel_then_recreate_order_update_stream() -> Result<(), Error> {
    let (_, bus) = make_bus();

    // Cleanup thread not running yet: the old stream's signal stays queued.
    let cancelled = bus.create_order_update_subscription()?;
    cancelled.cancel();
    let replacement = bus.create_order_update_subscription().expect("recreation after cancel failed");
    drop(cancelled);
    assert_eq!(bus.signals_recv.len(), 1, "cancel then drop should send one signal");

    let handle = bus.start_cleanup_thread();
    drain_cleanup_signals(&bus);
    assert!(
        bus.send_order_update_item(Error::Cancelled.into()),
        "stale cleanup cleared the replacement"
    );
    let item = replacement.next_before_routed(Instant::now() + TICK);
    assert!(matches!(item, Some(RoutedItem::Error(Error::Cancelled))), "{item:?}");

    bus.request_shutdown();
    handle.join().expect("cleanup thread join");
    Ok(())
}

/// Regression test for #773: dropping an old order subscription must not
/// unregister a newer subscription under the same order id (place then cancel
/// on one id). The stale signal carries the old subscription's lease and skips
/// the replacement.
#[test]
fn stale_order_cleanup_preserves_newer_subscription() -> Result<(), Error> {
    let (_, bus) = make_bus();
    let handle = bus.start_cleanup_thread();

    let order_id = OrderId::from(42);
    let sub_a = bus.send_order_request(order_id, &[])?;
    let sub_b = bus.send_order_request(order_id, &[])?;
    drop(sub_a);

    drain_cleanup_signals(&bus);

    let sender = bus.orders.copy_sender(order_id).expect("stale cleanup removed the newer subscription");
    sender
        .send(RoutedItem::Error(Error::Cancelled))
        .expect("send to registered channel failed");
    let item = sub_b.next_before_routed(Instant::now() + TICK);
    assert!(matches!(item, Some(RoutedItem::Error(Error::Cancelled))), "{item:?}");
    drop(sender);

    // The replacement's own drop still cleans up.
    drop(sub_b);
    drain_cleanup_signals(&bus);
    assert!(!bus.orders.contains(&order_id), "order channel leaked");

    bus.request_shutdown();
    handle.join().expect("cleanup thread join");
    Ok(())
}

/// The identity guards directly: a cleanup carrying a foreign lease must not
/// remove a live registration, and one carrying the registered lease must.
#[test]
fn cleanup_identity_guards() -> Result<(), Error> {
    let (_, bus) = make_bus();

    let order_id = OrderId::from(7);
    let _order_sub = bus.send_order_request(order_id, &[])?;
    let foreign = Lease::new().downgrade();
    bus.clean_order(order_id, &foreign);
    assert!(bus.orders.contains(&order_id), "foreign lease removed a live order registration");
    let registered = bus.orders.lease(order_id).unwrap();
    bus.clean_order(order_id, &registered);
    assert!(!bus.orders.contains(&order_id), "matching lease failed to remove the registration");

    let stream_sub = bus.create_order_update_subscription()?;
    bus.clear_order_update_stream(&foreign);
    assert!(
        bus.order_taps.updates_lease().is_some(),
        "foreign lease cleared a live order update stream"
    );
    let registered = bus.order_taps.updates_lease().unwrap();
    drop(stream_sub);
    bus.clear_order_update_stream(&registered);
    assert!(bus.order_taps.updates_lease().is_none(), "matching lease failed to clear");

    Ok(())
}

/// #789: an order-range error id reaches the order subscription and the
/// order-update stream, never a request. A range-routing guard: the request
/// below sits at the same small number plus the floor, so the ids cannot
/// collide; the collision itself is what the floor rules out.
#[test]
fn issue_789_order_error_reaches_order_side() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let order_id = OrderId::from(7);
    let request = bus.send_request(RequestId::nth(order_id.value()), &[])?;
    let order = bus.send_order_request(order_id, &[])?;
    let updates = bus.create_order_update_subscription()?;

    stream.push_inbound(error_frame(order_id.value(), 202, "Order Canceled"));
    stream.push_inbound(error_frame(order_id.value(), 201, "Order rejected"));
    bus.dispatch()?;
    bus.dispatch()?;

    match order.next_before_routed(Instant::now() + TICK) {
        Some(RoutedItem::Notice(notice)) => assert_eq!(notice.code, 202),
        other => panic!("expected the 202 notice, got {other:?}"),
    }
    match order.next_before_routed(Instant::now() + TICK) {
        Some(RoutedItem::Error(Error::Notice(notice))) => assert_eq!(notice.code, 201),
        other => panic!("expected the 201 error, got {other:?}"),
    }
    for code in [202, 201] {
        match updates.next_before_routed(Instant::now() + TICK) {
            Some(RoutedItem::Notice(notice)) => {
                assert_eq!(notice.request_id, Some(order_id.value()));
                assert_eq!(notice.code, code);
            }
            other => panic!("expected the {code} notice on the order-update stream, got {other:?}"),
        }
    }
    assert!(request.try_next_routed().is_none(), "request received an order's error");
    Ok(())
}

/// #789: an error for a request that is gone is not published as order-bound.
#[test]
fn issue_789_late_request_error_stays_off_order_stream() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let handle = bus.start_cleanup_thread();
    let request_id = RequestId::nth(5);
    drop(bus.send_request(request_id, &[])?);
    drain_cleanup_signals(&bus);
    assert!(!bus.requests.contains(&request_id), "request still registered");
    let updates = bus.create_order_update_subscription()?;

    stream.push_inbound(error_frame(request_id.raw(), 200, "No security definition found"));
    bus.dispatch()?;

    assert!(
        updates.next_before_routed(Instant::now() + TICK).is_none(),
        "late request error reached the order-update stream"
    );

    bus.request_shutdown();
    handle.join().expect("cleanup thread join");
    Ok(())
}

/// Routed-but-orphan notice (real request_id, no matching sub) takes the
/// `log_orphan` path, NOT the global notice stream.
#[test]
fn warning_with_orphan_request_id_logs() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let unrelated = bus.send_request(RequestId::nth(42), &[])?;
    let notice_stream = bus.notice_subscribe();

    stream.push_inbound(error_frame(RequestId::nth(99).raw(), 2104, "orphan warning"));
    bus.dispatch()?;

    assert!(unrelated.try_next_routed().is_none(), "unrelated sub got the notice");
    assert!(notice_stream.try_next().is_none(), "global notice stream got a routed-but-orphan notice");
    Ok(())
}

#[test]
fn is_connected_reflects_shutdown() {
    let (_, bus) = make_bus();

    assert!(bus.is_connected());
    bus.request_shutdown();
    assert!(!bus.is_connected());
}

/// `ExecutionData` with no matching order or request subscription falls
/// through both branches; an unrelated subscription must not see it.
#[test]
fn execution_data_orphan_dropped() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let unrelated = bus.send_request(RequestId::nth(42), &[])?;

    stream.push_inbound(execution_data_frame(CLIENT_ID, RequestId::nth(99).raw(), 7, "exec-1"));
    bus.dispatch()?;

    assert!(unrelated.try_next().is_none(), "unrelated sub got an orphan message");
    Ok(())
}

#[test]
fn execution_data_end_orphan_dropped() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let unrelated = bus.send_request(RequestId::nth(42), &[])?;

    stream.push_inbound(binary_proto(
        crate::messages::IncomingMessages::ExecutionDataEnd as i32,
        &crate::proto::ExecutionDetailsEnd {
            req_id: Some(RequestId::nth(999).raw()),
        },
    ));
    bus.dispatch()?;

    assert!(unrelated.try_next().is_none(), "unrelated sub got an orphan end");
    Ok(())
}

#[test]
fn commission_and_fees_report_without_mapping_dropped() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let unrelated = bus.send_order_request(OrderId::from(7), &[])?;

    stream.push_inbound(binary_proto(
        crate::messages::IncomingMessages::CommissionsAndFeesReport as i32,
        &crate::proto::CommissionAndFeesReport {
            exec_id: Some("exec-not-mapped".into()),
            ..Default::default()
        },
    ));
    bus.dispatch()?;

    assert!(unrelated.try_next().is_none(), "unrelated sub got an unmapped commission");
    Ok(())
}

/// #880: an execution-id alias holds a sender clone, so it must go when the
/// order or request subscription that owns it is dropped.
#[test]
fn execution_aliases_pruned_when_subscriptions_drop() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let handle = bus.start_cleanup_thread();

    let order = bus.send_order_request(OrderId::from(7), &[])?;
    let executions = bus.send_request(RequestId::nth(99), &[])?;
    stream.push_inbound(execution_data_frame(CLIENT_ID, 0, 7, "exec-order"));
    stream.push_inbound(execution_data_frame(CLIENT_ID, RequestId::nth(99).raw(), 0, "exec-request"));
    bus.dispatch()?;
    bus.dispatch()?;
    assert!(bus.executions.contains(&"exec-order".to_string()), "order execution mapped");
    assert!(bus.requested_executions.contains(&"exec-request".to_string()), "reply execution mapped");

    drop(order);
    drain_cleanup_signals(&bus);
    assert_eq!(bus.executions.len(), 0, "order alias leaked");
    assert!(
        bus.requested_executions.contains(&"exec-request".to_string()),
        "live request alias pruned"
    );

    drop(executions);
    drain_cleanup_signals(&bus);
    assert_eq!(bus.requested_executions.len(), 0, "request alias leaked");

    bus.request_shutdown();
    handle.join().expect("cleanup thread join");
    Ok(())
}

/// `cancel()` releases the registration and its aliases; the drop that
/// follows finds nothing left to release.
#[test]
fn execution_aliases_pruned_on_cancel() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let handle = bus.start_cleanup_thread();

    let order_id = OrderId::from(7);
    let order = bus.send_order_request(order_id, &[])?;
    stream.push_inbound(execution_data_frame(CLIENT_ID, 0, 7, "exec-order"));
    bus.dispatch()?;
    order.cancel();
    drain_cleanup_signals(&bus);
    assert!(!bus.orders.contains(&order_id), "order route outlived its cancel");
    assert_eq!(bus.executions.len(), 0, "alias leaked after cancel");

    drop(order);
    drain_cleanup_signals(&bus);
    assert_eq!(bus.executions.len(), 0);

    bus.request_shutdown();
    handle.join().expect("cleanup thread join");
    Ok(())
}

/// A stale drop signal releases the old subscription's aliases and keeps those
/// of a newer registration under the same order id.
#[test]
fn stale_cleanup_keeps_newer_execution_aliases() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let handle = bus.start_cleanup_thread();

    let sub_a = bus.send_order_request(OrderId::from(42), &[])?;
    stream.push_inbound(execution_data_frame(CLIENT_ID, 0, 42, "exec-a"));
    bus.dispatch()?;
    let sub_b = bus.send_order_request(OrderId::from(42), &[])?;
    stream.push_inbound(execution_data_frame(CLIENT_ID, 0, 42, "exec-b"));
    bus.dispatch()?;

    drop(sub_a);
    drain_cleanup_signals(&bus);
    assert!(!bus.executions.contains(&"exec-a".to_string()), "stale subscription's alias leaked");
    assert!(bus.executions.contains(&"exec-b".to_string()), "newer subscription's alias pruned");

    drop(sub_b);
    drain_cleanup_signals(&bus);
    assert_eq!(bus.executions.len(), 0);

    bus.request_shutdown();
    handle.join().expect("cleanup thread join");
    Ok(())
}

/// `process_response_with_id` routes by range: a non-order message
/// (HistogramData) whose id is below the request floor goes to the order
/// subscription for that id.
#[test]
fn response_with_order_range_id_routes_to_order_channel() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let order_sub = bus.send_order_request(OrderId::from(7), &[])?;

    stream.push_inbound(body("89|7|payload|"));
    bus.dispatch()?;

    order_sub.next_timeout(TICK).expect("order sub got no message")?;
    Ok(())
}

#[test]
fn response_with_no_recipient_dropped() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let unrelated = bus.send_request(RequestId::nth(42), &[])?;

    stream.push_inbound(body(&format!("89|{}|payload|", RequestId::nth(999))));
    bus.dispatch()?;

    assert!(unrelated.try_next().is_none(), "unrelated sub got a stray message");
    Ok(())
}

/// `reset` notifies every channel category — requests, orders, shared — and
/// clears the channel maps. All three categories must be live before the call
/// to exercise each `fail_all` branch. A shared subscription receives the
/// reset once, however many response types its request maps to
/// (`RequestAccountData` maps to four).
#[test]
fn reset_notifies_all_channel_categories() -> Result<(), Error> {
    let (_, bus) = make_bus();

    let (request_id, order_id) = (RequestId::nth(100), OrderId::from(200));
    let req = bus.send_request(request_id, &[])?;
    let order = bus.send_order_request(order_id, &[])?;
    let shared = bus.send_shared_request(OutgoingMessages::RequestAccountData, &[])?;

    bus.reset();

    for (name, sub) in [("request", &req), ("order", &order), ("shared", &shared)] {
        let resp = sub.next_timeout(TICK).unwrap_or_else(|| panic!("{name} sub got no notification"));
        assert!(matches!(resp, Err(Error::ConnectionReset)), "{name}: {resp:?}");
    }
    assert!(
        shared.try_next_routed().is_none(),
        "shared subscription received the reset more than once"
    );

    assert!(!bus.requests.contains(&request_id));
    assert!(!bus.orders.contains(&order_id));
    Ok(())
}

/// A garbage length prefix must fail the read rather than size an allocation
/// from it. Before this guard the oversized case reached `vec![0u8; 4 GiB]`,
/// and on a live socket the subsequent `read_exact` would consume every real
/// message until it was satisfied — permanently desynchronizing the stream.
#[test]
fn read_message_rejects_out_of_range_length_prefix() {
    use crate::transport::common::{MAX_FRAME_LENGTH, MIN_FRAME_LENGTH};

    for prefix in [0, MIN_FRAME_LENGTH as u32 - 1, MAX_FRAME_LENGTH as u32 + 1, u32::MAX] {
        // Prefix only: a valid frame's body never arrives, so if the length were
        // accepted this would block or allocate before noticing anything is wrong.
        let framed = prefix.to_be_bytes().to_vec();

        let err = read_message(&mut framed.as_slice(), &RawFrameTap::disabled()).expect_err("an out-of-range length prefix must be rejected");
        assert!(
            matches!(err, Error::InvalidFrame(_)),
            "prefix {prefix} must raise InvalidFrame, got {err:?}"
        );
    }

    // The smallest legal frame still reads: a bare message id with no payload.
    let framed = encode_raw_length(&9_i32.to_be_bytes());
    assert_eq!(
        read_message(&mut framed.as_slice(), &RawFrameTap::disabled()).unwrap(),
        9_i32.to_be_bytes()
    );
}

/// The blocking frame reader taps the wire, and taps it *below* validation.
///
/// Both halves matter. A capture that only holds frames the reader accepted
/// would be missing the one byte sequence worth capturing: the desync in #891
/// announces itself as a length prefix that cannot describe a frame, and that
/// prefix is rejected before any caller sees it.
#[test]
fn read_message_taps_raw_bytes_including_rejected_prefixes() {
    let dir = tempfile::TempDir::new().unwrap();
    let tap = RawFrameTap::capturing_to(dir.path());

    let good = encode_raw_length(&[0, 0, 0, 9, 42]);
    let bad_prefix = u32::MAX.to_be_bytes();

    assert_eq!(read_message(&mut good.as_slice(), &tap).unwrap(), [0, 0, 0, 9, 42]);
    let err = read_message(&mut bad_prefix.as_slice(), &tap).expect_err("prefix must be rejected");
    assert!(matches!(err, Error::InvalidFrame(_)), "got {err:?}");

    let mut expected = good.clone();
    expected.extend_from_slice(&bad_prefix);
    assert_eq!(test_support::frames(dir.path()), expected);
}

// ---- frame reads across socket read timeouts (#892) ----

/// A `Read` that replays one scripted result per `read` call. Each `Ok` chunk
/// must fit the caller's buffer; a test that splits differently has a bug.
struct ScriptedReader(VecDeque<std::io::Result<Vec<u8>>>);

impl ScriptedReader {
    fn new(script: impl IntoIterator<Item = std::io::Result<Vec<u8>>>) -> Self {
        Self(script.into_iter().collect())
    }
}

impl std::io::Read for ScriptedReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self.0.pop_front() {
            Some(Ok(chunk)) => {
                assert!(
                    chunk.len() <= buf.len(),
                    "scripted chunk of {} exceeds the {}-byte read",
                    chunk.len(),
                    buf.len()
                );
                buf[..chunk.len()].copy_from_slice(&chunk);
                Ok(chunk.len())
            }
            Some(Err(e)) => Err(e),
            None => Ok(0),
        }
    }
}

fn timed_out() -> std::io::Result<Vec<u8>> {
    Err(std::io::ErrorKind::WouldBlock.into())
}

const FRAME_BODY: [u8; 5] = [0, 0, 0, 9, 42];

/// The split frame also lands in the raw capture byte-exact.
#[test]
fn read_message_keeps_prefix_bytes_across_a_timeout() {
    let dir = tempfile::TempDir::new().unwrap();
    let tap = RawFrameTap::capturing_to(dir.path());
    let framed = encode_raw_length(&FRAME_BODY);
    let mut reader = ScriptedReader::new([Ok(framed[..2].to_vec()), timed_out(), Ok(framed[2..4].to_vec()), Ok(framed[4..].to_vec())]);

    assert_eq!(read_message(&mut reader, &tap).unwrap(), FRAME_BODY);
    assert_eq!(test_support::frames(dir.path()), framed);
}

/// The frame after a split one still decodes: framing stayed aligned.
#[test]
fn read_message_keeps_body_bytes_across_a_timeout() {
    let first = encode_raw_length(&FRAME_BODY);
    let second = encode_raw_length(&[0, 0, 0, 7]);
    let mut reader = ScriptedReader::new([
        Ok(first[..4].to_vec()),
        Ok(first[4..6].to_vec()),
        Err(std::io::ErrorKind::TimedOut.into()),
        Ok(first[6..].to_vec()),
        Ok(second[..4].to_vec()),
        Ok(second[4..].to_vec()),
    ]);

    assert_eq!(read_message(&mut reader, &RawFrameTap::disabled()).unwrap(), FRAME_BODY);
    assert_eq!(read_message(&mut reader, &RawFrameTap::disabled()).unwrap(), [0, 0, 0, 7]);
}

/// A timeout before any byte of the frame is still idle: the dispatcher polls
/// its shutdown flag and the handshake fails fast.
/// Both kinds: Unix reports an `SO_RCVTIMEO` expiry as `WouldBlock`, Windows
/// as `TimedOut`.
#[test]
fn read_message_returns_timeout_before_the_first_byte() {
    for kind in [std::io::ErrorKind::WouldBlock, std::io::ErrorKind::TimedOut] {
        let mut reader = ScriptedReader::new([Err(kind.into())]);

        let err = read_message(&mut reader, &RawFrameTap::disabled()).expect_err("idle read must time out");
        assert!(err.is_read_timeout(), "{kind:?}: got {err:?}");
    }
}

#[test]
fn read_message_eof_mid_frame_is_connection_lost() {
    let framed = encode_raw_length(&FRAME_BODY);
    let mut reader = ScriptedReader::new([Ok(framed[..4].to_vec()), Ok(framed[4..6].to_vec())]);

    let err = read_message(&mut reader, &RawFrameTap::disabled()).expect_err("truncated frame must fail");
    assert!(err.is_connection_lost(), "got {err:?}");
}

#[test]
fn read_message_retries_interrupted_reads() {
    let framed = encode_raw_length(&FRAME_BODY);
    let mut reader = ScriptedReader::new([
        Ok(framed[..3].to_vec()),
        Err(std::io::ErrorKind::Interrupted.into()),
        Ok(framed[3..4].to_vec()),
        Ok(framed[4..].to_vec()),
    ]);

    assert_eq!(read_message(&mut reader, &RawFrameTap::disabled()).unwrap(), FRAME_BODY);
}

/// The stall budget belongs to the frame: timeouts in the prefix and the body
/// count together, and only progress resets them.
#[test]
fn read_message_mid_frame_stall_limit() {
    let framed = encode_raw_length(&FRAME_BODY);
    let stalls = |n: u32| (0..n).map(|_| timed_out());
    let limit = MID_FRAME_TIMEOUT_LIMIT;

    // At the limit, split across prefix and body around a progress reset: reads.
    let script = std::iter::once(Ok(framed[..2].to_vec()))
        .chain(stalls(limit))
        .chain([Ok(framed[2..4].to_vec())])
        .chain(stalls(limit))
        .chain([Ok(framed[4..].to_vec())]);
    let mut reader = ScriptedReader::new(script);
    assert_eq!(read_message(&mut reader, &RawFrameTap::disabled()).unwrap(), FRAME_BODY);

    // One past the limit without progress: the frame is abandoned.
    let script = std::iter::once(Ok(framed[..2].to_vec())).chain(stalls(limit + 1));
    let mut reader = ScriptedReader::new(script);
    let err = read_message(&mut reader, &RawFrameTap::disabled()).expect_err("stalled frame must fail");
    assert!(matches!(err, Error::InvalidFrame(_)), "got {err:?}");
    assert!(err.is_connection_lost(), "a stalled frame must reconnect");
}

/// Connect to a peer thread that runs `peer` on the accepted socket. The client
/// gets `read_timeout`; `ready` fires once the peer has sent its first bytes, so
/// the client's first read can't time out before anything was sent.
fn socket_pair(
    read_timeout: Duration,
    peer: impl FnOnce(std::net::TcpStream, &std::sync::mpsc::Sender<()>) + Send + 'static,
) -> (std::net::TcpStream, std::sync::mpsc::Receiver<()>, std::thread::JoinHandle<()>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let (ready_send, ready) = std::sync::mpsc::channel();
    let handle = std::thread::spawn(move || {
        let (socket, _) = listener.accept().unwrap();
        peer(socket, &ready_send);
    });
    let client = std::net::TcpStream::connect(address).unwrap();
    client.set_read_timeout(Some(read_timeout)).unwrap();
    (client, ready, handle)
}

/// The #892 repro on a real socket: the peer sends half a length prefix, stalls
/// past the read timeout, then sends the rest and a second frame. Both frames
/// must read intact.
#[test]
fn read_message_survives_a_socket_read_timeout_mid_frame() {
    let read_timeout = Duration::from_millis(50);
    let first = encode_raw_length(&FRAME_BODY);
    let second = encode_raw_length(&[0, 0, 0, 7]);
    let (head, rest) = first.split_at(2);
    let (head, mut rest) = (head.to_vec(), rest.to_vec());
    rest.extend_from_slice(&second);

    let (mut client, ready, peer) = socket_pair(read_timeout, move |mut socket, ready| {
        socket.write_all(&head).unwrap();
        ready.send(()).unwrap();
        std::thread::sleep(read_timeout * 3);
        socket.write_all(&rest).unwrap();
    });
    ready.recv().unwrap();

    assert_eq!(read_message(&mut client, &RawFrameTap::disabled()).unwrap(), FRAME_BODY);
    assert_eq!(read_message(&mut client, &RawFrameTap::disabled()).unwrap(), [0, 0, 0, 7]);
    peer.join().unwrap();
}

/// The socket shutdown `Io::close` performs still breaks a read that is waiting
/// out a stalled frame: the read ends as a lost connection right away, not after
/// the stall limit.
#[test]
fn close_breaks_a_mid_frame_wait() {
    let read_timeout = Duration::from_millis(50);
    let (release_send, release) = std::sync::mpsc::channel::<()>();
    let (mut client, ready, peer) = socket_pair(read_timeout, move |mut socket, ready| {
        socket.write_all(&[0, 0]).unwrap();
        ready.send(()).unwrap();
        // Hold the connection open, mid-frame, until the test is done.
        let _ = release.recv();
    });
    ready.recv().unwrap();

    let close_handle = client.try_clone().unwrap();
    let shutdown = std::thread::spawn(move || {
        std::thread::sleep(read_timeout * 3);
        close_handle.shutdown(std::net::Shutdown::Both).unwrap();
    });

    let started = Instant::now();
    let err = read_message(&mut client, &RawFrameTap::disabled()).expect_err("shutdown must end the read");
    let elapsed = started.elapsed();
    assert!(err.is_connection_lost(), "got {err:?}");
    let stall_limit = read_timeout * MID_FRAME_TIMEOUT_LIMIT;
    assert!(
        elapsed < stall_limit,
        "read ended after {elapsed:?}, not before the {stall_limit:?} stall limit"
    );

    shutdown.join().unwrap();
    drop(release_send);
    peer.join().unwrap();
}

/// Blocking twin of the async unknown-message-id test. This path already had an
/// `info!` log, which is exactly why the 2026-07-07 desync went unnoticed —
/// nothing a consumer could act on. It now raises a notice.
#[test]
fn unknown_message_id_reaches_the_notice_stream() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let notice_stream = bus.notice_subscribe();

    stream.push_inbound(helpers::unknown_message_frame());

    bus.dispatch()?;

    let notice = notice_stream.next_timeout(TICK).expect("unknown frame must raise a notice");
    // The id survives the protobuf path, where `kind` alone would have lost it.
    assert_eq!(
        notice,
        NoticeEvent::DroppedFrame(crate::notices::DroppedFrame::UnknownType {
            message_id: Some(helpers::UNKNOWN_MESSAGE_ID)
        })
    );
    Ok(())
}

/// A frame body too short to hold the message id must send the dispatcher down
/// its reconnect branch, not kill it. `parse_raw_message` rejects the body as
/// `InvalidFrame`, which counts as connection lost; before that guard it
/// indexed past the end and panicked the dispatcher thread (#891).
#[test]
fn short_frame_body_reconnects() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let notices = bus.connection.notice_broadcaster.subscribe();

    stream.push_inbound(b"xx".to_vec());
    for frame in helpers::handshake_frames(crate::server_versions::PROTOBUF_REST_MESSAGES_3, "EST", 5000) {
        stream.push_inbound(frame);
    }

    bus.dispatch()?;

    let notice = notices.recv_timeout(TICK).expect("no reconnect gap on the notice fan-out");
    assert_eq!(notice, NoticeEvent::Gap(Gap::Reconnected));
    assert!(bus.is_connected());
    Ok(())
}

/// The order-update stream survives a reconnect and yields `Gap::Reconnected`
/// once the session is live, ahead of the new session's first order frame:
/// a consumer snapshots on the gap, so no update may land before it.
#[test]
fn reconnect_sends_gap_to_order_update_stream() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let updates = bus.create_order_update_subscription()?;

    stream.push_inbound(b"xx".to_vec());
    for frame in helpers::handshake_frames(crate::server_versions::PROTOBUF_REST_MESSAGES_3, "EST", 5000) {
        stream.push_inbound(frame);
    }
    stream.push_inbound(helpers::order_status_frame(CLIENT_ID, 7, crate::orders::OrderStatusKind::Submitted));

    bus.dispatch()?; // the reconnect
    bus.dispatch()?; // the new session's order status

    match updates.next_before_routed(Instant::now() + TICK) {
        Some(RoutedItem::Gap(Gap::Reconnected)) => {}
        other => panic!("expected Gap::Reconnected, got {other:?}"),
    }
    match updates.next_before_routed(Instant::now() + TICK) {
        Some(RoutedItem::Response(message)) => assert_eq!(message.message_type(), IncomingMessages::OrderStatus),
        other => panic!("expected the order status after the gap, got {other:?}"),
    }
    assert!(updates.next_before_routed(Instant::now() + TICK).is_none(), "one gap per reconnect");
    Ok(())
}

/// A market data type sent through the bus is re-sent by the reconnect, on
/// the wire before the reconnect gap: a consumer acting on the gap
/// already sees the new session with the type applied.
#[test]
fn reconnect_replays_market_data_type_before_notice() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let notices = bus.connection.notice_broadcaster.subscribe();

    let packet = crate::market_data::realtime::common::encode_request_market_data_type(crate::market_data::MarketDataType::Delayed)?;
    bus.send_market_data_type(&packet)?;

    stream.push_inbound(b"xx".to_vec());
    for frame in helpers::handshake_frames(crate::server_versions::PROTOBUF_REST_MESSAGES_3, "EST", 5000) {
        stream.push_inbound(frame);
    }

    bus.dispatch()?;

    let notice = notices.recv_timeout(TICK).expect("no reconnect gap on the notice fan-out");
    assert_eq!(notice, NoticeEvent::Gap(Gap::Reconnected));

    let handler = &bus.connection.connection_handler;
    let expected = [
        encode_raw_length(&packet),
        handler.format_handshake(),
        encode_raw_length(&handler.format_start_api(28)),
        encode_raw_length(&packet),
    ]
    .concat();
    assert_eq!(
        stream.captured(),
        expected,
        "the replay must be on the wire by the time the notice is published"
    );
    Ok(())
}

/// Every send is refused while the session is down: nothing reaches the socket
/// the reconnect is replacing, and nothing is registered on a channel no reset
/// would clear again.
#[test]
fn sends_are_refused_while_disconnected() {
    let (stream, bus) = make_bus();
    let mb: &dyn MessageBus = bus.as_ref();

    bus.connection_state.set_disconnected();

    assert!(matches!(mb.send_request(RequestId::nth(100), b"req-bytes"), Err(Error::Reconnecting)));
    assert!(matches!(
        mb.send_order_request(OrderId::from(42), b"order-bytes"),
        Err(Error::Reconnecting)
    ));
    assert!(matches!(
        mb.send_shared_request(OutgoingMessages::RequestManagedAccounts, b"shared-bytes"),
        Err(Error::Reconnecting)
    ));
    assert!(matches!(mb.send_message(b"message-bytes"), Err(Error::Reconnecting)));

    assert_eq!(bus.requests.len(), 0, "a refused request must register nothing");
    assert_eq!(bus.orders.len(), 0, "a refused order request must register nothing");
    assert_eq!(
        shared_subscriber_count(&bus, |_| true),
        0,
        "a refused shared request must register nothing"
    );
    assert!(stream.captured().is_empty(), "a refused send must not reach the socket");

    // The same send goes through once the handshake has put the session back.
    bus.connection_state.set_connected();
    assert!(mb.send_request(RequestId::nth(100), b"req-bytes").is_ok());
    assert!(!stream.captured().is_empty());
}

/// A send is refused for as long as the reconnect handshake is in flight,
/// even when its state check passed: the dispatcher holds the session gate
/// across the reconnect. Without the gate the request would land on the new
/// socket between the handshake and its acknowledgement. Forcing the state
/// live stands in for a check that passed; the send already past the gate
/// when the session breaks is `queued_send_is_not_written_into_the_reconnect_handshake`.
#[test]
fn sends_are_refused_during_the_reconnect_handshake() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let notices = bus.connection.notice_broadcaster.subscribe();
    let handler = &bus.connection.connection_handler;

    // Connection lost, then nothing: the reconnect blocks on the handshake ack.
    stream.push_inbound(b"xx".to_vec());
    let dispatcher = thread::spawn({
        let bus = bus.clone();
        move || bus.dispatch()
    });
    helpers::wait_for("the handshake to be written", || stream.captured() == handler.format_handshake());

    // Stands in for a sender whose check passed before the dispatcher flipped
    // the state: with the signal saying live, only the gate refuses the write.
    bus.connection_state.set_connected();
    assert!(matches!(bus.send_request(RequestId::nth(100), b"req-bytes"), Err(Error::Reconnecting)));
    assert_eq!(bus.requests.len(), 0, "a refused request must register nothing");
    let order = bus.send_order_request(OrderId::from(42), b"order-bytes");
    assert!(matches!(&order, Err(Error::Reconnecting)));
    assert!(order.err().unwrap().is_unsent());
    assert_eq!(bus.orders.len(), 0, "a refused order must register nothing");
    assert_eq!(
        stream.captured(),
        handler.format_handshake(),
        "the request must not reach the socket mid-handshake"
    );

    for frame in helpers::handshake_frames(crate::server_versions::PROTOBUF_REST_MESSAGES_3, "EST", 5000) {
        stream.push_inbound(frame);
    }
    dispatcher.join().expect("dispatcher thread panicked")?;
    let notice = notices.recv_timeout(TICK).expect("no reconnect gap on the notice fan-out");
    assert_eq!(notice, NoticeEvent::Gap(Gap::Reconnected));

    // The gate is open again once the session is live.
    assert!(bus.send_request(RequestId::nth(100), b"req-bytes").is_ok());
    Ok(())
}

/// Stands in for `Socket`'s writer mutex. A write carrying `marker` models
/// a sender that passed its state check and is queued on the writer behind a
/// stalled write: it waits until the test releases it or the reconnect swaps
/// the stream, and the reconnect hands the writer to it before the handshake,
/// a handoff order std's `Mutex` permits.
#[derive(Clone, Debug)]
struct HandoffSocket {
    stream: MemoryStream,
    marker: &'static [u8],
    state: Arc<(Mutex<Handoff>, std::sync::Condvar)>,
}

#[derive(Debug, Default)]
struct Handoff {
    /// Bumped by `reconnect`: 0 is the session the sender checked, 1 the new one.
    generation: usize,
    sender_queued: bool,
    /// The stalled write ahead of the sender finished.
    released: bool,
    sender_wrote: bool,
    /// Every write, tagged with the generation it landed on.
    writes: Vec<(usize, Vec<u8>)>,
}

/// Bounds every wait in the test sockets below, so a broken gate fails, not hangs.
const TEST_SOCKET_WAIT: Duration = Duration::from_secs(5);

/// Whether `buf` holds the frame a test socket singles out by `marker`.
fn carries(buf: &[u8], marker: &[u8]) -> bool {
    buf.windows(marker.len()).any(|w| w == marker)
}

impl HandoffSocket {
    fn new(stream: MemoryStream, marker: &'static [u8]) -> Self {
        Self {
            stream,
            marker,
            state: Arc::default(),
        }
    }

    /// Wait up to `timeout` for `done`; whether it held.
    fn wait(&self, timeout: Duration, done: impl Fn(&Handoff) -> bool) -> bool {
        let (mutex, changed) = &*self.state;
        let guard = mutex.lock().unwrap();
        let (_guard, result) = changed.wait_timeout_while(guard, timeout, |s| !done(s)).unwrap();
        !result.timed_out()
    }

    fn release(&self) {
        let (mutex, changed) = &*self.state;
        mutex.lock().unwrap().released = true;
        changed.notify_all();
    }

    /// The generations the sender's frame landed on.
    fn sender_generations(&self) -> Vec<usize> {
        let state = self.state.0.lock().unwrap();
        let marker = self.marker;
        state.writes.iter().filter(|(_, w)| carries(w, marker)).map(|(g, _)| *g).collect()
    }
}

impl Io for HandoffSocket {
    fn read_message(&self) -> Result<Vec<u8>, Error> {
        self.stream.read_message()
    }

    fn write_all(&self, buf: &[u8]) -> Result<(), Error> {
        let (mutex, changed) = &*self.state;
        let mut state = mutex.lock().unwrap();
        let is_sender = carries(buf, self.marker);
        if is_sender {
            state.sender_queued = true;
            changed.notify_all();
            state = changed
                .wait_timeout_while(state, TEST_SOCKET_WAIT, |s| s.generation == 0 && !s.released)
                .unwrap()
                .0;
        }
        let generation = state.generation;
        state.writes.push((generation, buf.to_vec()));
        if is_sender {
            state.sender_wrote = true;
            changed.notify_all();
        }
        drop(state);
        self.stream.write_all(buf)
    }

    fn close(&self) {
        self.stream.close()
    }
}

impl Reconnect for HandoffSocket {
    fn reconnect(&self) -> Result<(), Error> {
        self.stream.reconnect()?;
        let (mutex, changed) = &*self.state;
        let mut state = mutex.lock().unwrap();
        state.generation += 1;
        changed.notify_all();
        // The swap is done; a sender still queued takes the writer next,
        // ahead of the handshake.
        let _ = changed.wait_timeout_while(state, TEST_SOCKET_WAIT, |s| !s.sender_wrote).unwrap();
        Ok(())
    }

    fn sleep(&self, _duration: Duration, _shutdown: &ShutdownSignal) {}
}

impl Stream for HandoffSocket {}

/// A send whose state check passed before the connection broke, and whose
/// write is still queued on the writer when the reconnect starts, finishes on
/// the old socket or is refused: it never lands on the new socket inside its
/// handshake (#1171). Unlike `sends_are_refused_during_the_reconnect_handshake`,
/// the send is already past the gate when the session breaks.
#[test]
fn queued_send_is_not_written_into_the_reconnect_handshake() {
    const MARKER: &[u8] = b"request-queued-on-writer";

    let stream = MemoryStream::default();
    let socket = HandoffSocket::new(stream.clone(), MARKER);
    let connection = Connection::stubbed(socket.clone(), CLIENT_ID);
    connection.set_server_version_for_test(crate::server_versions::PROTOBUF_REST_MESSAGES_3);
    let bus = Arc::new(TcpMessageBus::new(connection));

    // Passes its check on the live session, then queues on the writer.
    let sender = thread::spawn({
        let bus = bus.clone();
        move || bus.send_request(RequestId::nth(100), MARKER).map(|_| ())
    });
    assert!(socket.wait(TEST_SOCKET_WAIT, |s| s.sender_queued), "the sender never reached the writer");

    // The session breaks while the peer keeps the socket open: InvalidFrame.
    stream.push_inbound(b"xx".to_vec());
    for frame in helpers::handshake_frames(crate::server_versions::PROTOBUF_REST_MESSAGES_3, "EST", 5000) {
        stream.push_inbound(frame);
    }
    let dispatcher = thread::spawn({
        let bus = bus.clone();
        move || bus.dispatch()
    });
    // Without the gate the reconnect swaps the stream under the queued sender
    // right away, and can be done before a poll sees the session down; with
    // it, the dispatcher waits the write out with the session down. Either
    // way, give the swap a tick before the stalled write ahead of the sender
    // finishes.
    helpers::wait_for("the dispatcher to take the broken session", || {
        !bus.is_connected() || socket.wait(Duration::ZERO, |s| s.generation > 0)
    });
    socket.wait(TICK, |s| s.generation > 0);
    socket.release();

    dispatcher
        .join()
        .expect("dispatcher thread panicked")
        .expect("the reconnect should succeed");
    assert!(bus.is_connected());
    let sent = sender.join().expect("sender thread panicked");

    let generations = socket.sender_generations();
    assert!(
        !generations.contains(&1),
        "the request was written to the new socket before its handshake finished; send returned {sent:?}"
    );
    match sent {
        Ok(()) => assert_eq!(generations, [0], "a send that succeeded must have finished on the old socket"),
        Err(Error::ConnectionReset) => assert!(generations.is_empty(), "a refused send must write nothing"),
        other => panic!("expected Ok or ConnectionReset, got {other:?}"),
    }
}

/// Writes carrying `marker` block until `sever`, then fail: a write stuck on a
/// peer that stopped reading. Everything else delegates to a `MemoryStream`.
#[derive(Clone, Debug)]
struct StuckWriteSocket {
    stream: MemoryStream,
    marker: &'static [u8],
    state: Arc<(Mutex<StuckWrite>, std::sync::Condvar)>,
}

#[derive(Debug, Default)]
struct StuckWrite {
    stuck: bool,
    severed: bool,
}

impl StuckWriteSocket {
    fn new(stream: MemoryStream, marker: &'static [u8]) -> Self {
        Self {
            stream,
            marker,
            state: Arc::default(),
        }
    }

    fn wait_stuck(&self) {
        let (mutex, changed) = &*self.state;
        let guard = mutex.lock().unwrap();
        let (_guard, result) = changed.wait_timeout_while(guard, TEST_SOCKET_WAIT, |s| !s.stuck).unwrap();
        assert!(!result.timed_out(), "the write never got stuck");
    }
}

impl Io for StuckWriteSocket {
    fn read_message(&self) -> Result<Vec<u8>, Error> {
        self.stream.read_message()
    }

    fn write_all(&self, buf: &[u8]) -> Result<(), Error> {
        if !carries(buf, self.marker) {
            return self.stream.write_all(buf);
        }
        let (mutex, changed) = &*self.state;
        let mut state = mutex.lock().unwrap();
        state.stuck = true;
        changed.notify_all();
        let (state, _) = changed.wait_timeout_while(state, TEST_SOCKET_WAIT, |s| !s.severed).unwrap();
        if state.severed {
            Err(Error::ConnectionReset)
        } else {
            Err(Error::Io(std::io::Error::new(ErrorKind::TimedOut, "stuck write never severed")))
        }
    }

    fn close(&self) {
        self.stream.close()
    }
}

impl Reconnect for StuckWriteSocket {
    fn reconnect(&self) -> Result<(), Error> {
        self.stream.reconnect()
    }

    fn sleep(&self, _duration: Duration, _shutdown: &ShutdownSignal) {}

    fn sever(&self) {
        let (mutex, changed) = &*self.state;
        mutex.lock().unwrap().severed = true;
        changed.notify_all();
    }
}

impl Stream for StuckWriteSocket {}

/// The reconnect does not wait for a write stuck on a peer that stopped
/// reading: the dispatcher severs the lost connection before it takes the
/// session gate, which fails the write and releases the gate.
#[test]
fn reconnect_does_not_wait_behind_a_stuck_write() {
    const MARKER: &[u8] = b"request-stuck-on-the-wire";

    let stream = MemoryStream::default();
    let socket = StuckWriteSocket::new(stream.clone(), MARKER);
    let connection = Connection::stubbed(socket.clone(), CLIENT_ID);
    connection.set_server_version_for_test(crate::server_versions::PROTOBUF_REST_MESSAGES_3);
    let bus = Arc::new(TcpMessageBus::new(connection));

    let sender = thread::spawn({
        let bus = bus.clone();
        move || bus.send_request(RequestId::nth(100), MARKER).map(|_| ())
    });
    socket.wait_stuck();

    stream.push_inbound(b"xx".to_vec());
    for frame in helpers::handshake_frames(crate::server_versions::PROTOBUF_REST_MESSAGES_3, "EST", 5000) {
        stream.push_inbound(frame);
    }
    let started = Instant::now();
    bus.dispatch().expect("the reconnect should succeed");
    assert!(started.elapsed() < Duration::from_secs(1), "the reconnect waited behind the stuck write");
    assert!(bus.is_connected());

    let sent = sender.join().expect("sender thread panicked");
    assert!(
        matches!(sent, Err(Error::ConnectionReset)),
        "the stuck write must fail as reset, got {sent:?}"
    );
}

/// A cancel that cannot be sent is not an error the caller has to handle:
/// the session that held the subscription is gone. The local registration goes
/// either way, so nothing is left behind.
#[test]
fn cancel_while_disconnected_clears_the_registration() -> Result<(), Error> {
    use crate::contracts::ContractDetails;
    use crate::subscriptions::sync::Subscription;
    use crate::subscriptions::DecoderContext;

    let (_stream, bus) = make_bus();
    let handle = bus.start_cleanup_thread();
    let request_id = RequestId::nth(100);
    let internal = bus.send_request(request_id, &[])?;
    let subscription: Subscription<ContractDetails> =
        Subscription::new(bus.clone(), internal, DecoderContext::new(crate::server_versions::CANCEL_CONTRACT_DATA));

    bus.connection_state.set_disconnected();
    subscription.cancel();

    // The marker request `drain_cleanup_signals` sends needs a connection.
    bus.connection_state.set_connected();
    drain_cleanup_signals(&bus);
    assert!(!bus.requests.contains(&request_id), "cancel must clear the registration anyway");

    bus.request_shutdown();
    handle.join().expect("cleanup thread join");
    Ok(())
}

/// `wait_connected` blocks the one-shot retry until the session is back, and a
/// shutdown releases it rather than leaving the caller there for good.
#[test]
fn wait_connected_returns_shutdown_when_the_bus_shuts_down() {
    let (_stream, bus) = make_bus();
    bus.connection_state.set_disconnected();

    let closer = Arc::clone(&bus);
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(20));
        closer.request_shutdown();
    });

    let start = Instant::now();
    let result = MessageBus::wait_connected(&*bus, None);
    assert!(matches!(result, Err(Error::Shutdown)), "got: {result:?}");
    assert!(start.elapsed() < Duration::from_secs(5), "wait_connected did not return on shutdown");
}

/// Writes fail while the flag is set, reads delegate to a `MemoryStream`.
/// Stands in for a write refused after the registration went in: the session
/// went down between the registering call's first state check and its write.
#[derive(Clone, Debug)]
struct FailingWriteStream(MemoryStream, Arc<AtomicBool>);

impl Io for FailingWriteStream {
    fn read_message(&self) -> Result<Vec<u8>, Error> {
        self.0.read_message()
    }

    fn write_all(&self, buf: &[u8]) -> Result<(), Error> {
        if self.1.load(Ordering::SeqCst) {
            return Err(Error::ConnectionReset);
        }
        self.0.write_all(buf)
    }

    fn close(&self) {
        self.0.close()
    }
}

impl Reconnect for FailingWriteStream {
    fn reconnect(&self) -> Result<(), Error> {
        self.0.reconnect()
    }

    fn sleep(&self, duration: Duration, shutdown: &ShutdownSignal) {
        self.0.sleep(duration, shutdown)
    }
}

impl Stream for FailingWriteStream {}

/// A send whose write fails takes its registration with it, so no channel is
/// left waiting on a response that was never requested. Covers the session
/// going down between the registering call's first `ensure_connected` check
/// and its write.
#[test]
fn failed_write_leaves_no_registration() {
    let stream = FailingWriteStream(MemoryStream::default(), Arc::new(AtomicBool::new(true)));
    let connection = Connection::stubbed(stream, 28);
    connection.set_server_version_for_test(crate::server_versions::PROTOBUF_REST_MESSAGES_3);
    let bus = Arc::new(TcpMessageBus::new(connection));
    let mb: &dyn MessageBus = bus.as_ref();

    assert!(mb.send_request(RequestId::nth(100), b"req-bytes").is_err());
    assert_eq!(bus.requests.len(), 0, "a failed write must leave no request registered");

    assert!(mb.send_order_request(OrderId::from(42), b"order-bytes").is_err());
    assert_eq!(bus.orders.len(), 0, "a failed write must leave no order registered");

    assert!(mb.send_shared_request(OutgoingMessages::RequestPositions, b"positions").is_err());
    assert_eq!(
        shared_subscriber_count(&bus, |_| true),
        0,
        "a failed write must leave no shared subscription registered"
    );
    assert_eq!(
        bus.shared_channels.subscribers().unanswered.pending(IncomingMessages::PositionEnd),
        0,
        "a failed write must leave no request awaiting a reply"
    );
}

/// The fixture fails the modify's socket write before forwarding bytes.
/// The original placement remains the newest subscription on the order id.
#[test]
fn failed_order_write_leaves_the_earlier_subscription_not_superseded() -> Result<(), Error> {
    let inbound = MemoryStream::default();
    let failing = Arc::new(AtomicBool::new(false));
    let connection = Connection::stubbed(FailingWriteStream(inbound.clone(), failing.clone()), CLIENT_ID);
    connection.set_server_version_for_test(crate::server_versions::PROTOBUF_REST_MESSAGES_3);
    let bus = Arc::new(TcpMessageBus::new(connection));
    let place = bus.send_order_request(OrderId::from(7), &[])?;
    failing.store(true, Ordering::SeqCst);
    let modify = bus.send_order_request(OrderId::from(7), &[]);

    inbound.push_inbound(error_frame(7, 201, "Order rejected - reason:"));
    bus.dispatch()?;

    let place_first = place.next_before_routed(Instant::now() + TICK).map(routed_label);
    assert!(matches!(&modify, Err(Error::ConnectionReset)), "{modify:?}");
    assert!(!modify.err().unwrap().is_unsent());
    assert_eq!(place_first.as_deref(), Some("error [201] Order rejected - reason:"));
    Ok(())
}

#[test]
fn order_binding_reaches_updates_without_using_raw_order_id() {
    let (stream, bus) = make_bus();
    let order_sub = bus.send_order_request(OrderId::from(42), &[]).unwrap();
    let update_sub = bus.create_order_update_subscription().unwrap();
    stream.push_inbound(binary_proto(
        IncomingMessages::OrderBound as i32,
        &order_bound().client_id(CLIENT_ID).to_proto(),
    ));
    bus.dispatch().unwrap();
    let message = update_sub.next_timeout(TICK).expect("update stream got no message").unwrap();
    assert_eq!(message.message_type(), IncomingMessages::OrderBound);
    assert!(order_sub.next_timeout(TICK).is_none());
}

// ---- buffer_limit: bounded request routes ------------------------------------

/// A cap of `limit`, ending on `ContractDataEnd`.
fn bound(limit: usize) -> BufferBound {
    BufferBound {
        limit,
        end: &[IncomingMessages::ContractDataEnd],
        continues: |_, _| false,
        context: DecoderContext::default(),
    }
}

/// The request id `contract_row` and `contract_end` frames carry.
const CONTRACT_REQUEST_ID: RequestId = RequestId::nth(0);

fn contract_row(contract_id: i32) -> Vec<u8> {
    binary_proto(
        IncomingMessages::ContractData as i32,
        &contract_data().request_id(CONTRACT_REQUEST_ID.raw()).contract_id(contract_id).to_proto(),
    )
}

fn contract_end() -> Vec<u8> {
    binary_proto(
        IncomingMessages::ContractDataEnd as i32,
        &crate::proto::ContractDataEnd {
            req_id: Some(CONTRACT_REQUEST_ID.raw()),
        },
    )
}

fn histogram(request_id: RequestId) -> Vec<u8> {
    // HistogramData (msg_id 89): request_id at field index 1.
    body(&format!("89|{request_id}|payload|"))
}

fn route(stream: &MemoryStream, bus: &TcpMessageBus<MemoryStream>, frames: usize, request_id: RequestId) -> Result<(), Error> {
    for _ in 0..frames {
        stream.push_inbound(histogram(request_id));
        bus.dispatch()?;
    }
    Ok(())
}

#[test]
fn bounded_request_fails_after_limit_unread() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let sub = bus.send_request_capped(RequestId::nth(100), &[], Some(bound(2)))?;

    route(&stream, &bus, 4, RequestId::nth(100))?;

    assert!(sub.next_timeout(TICK).expect("first row")?.peek_int(1)? == RequestId::nth(100).raw());
    assert!(sub.next_timeout(TICK).expect("second row").is_ok());
    assert!(matches!(sub.next_timeout(TICK), Some(Err(Error::BufferLimitExceeded { limit: 2 }))));
    assert!(sub.try_next().is_none(), "frames after the overflow are discarded");
    Ok(())
}

#[test]
fn bounded_request_counts_unread_not_total() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let sub = bus.send_request_capped(RequestId::nth(100), &[], Some(bound(2)))?;

    for _ in 0..6 {
        route(&stream, &bus, 1, RequestId::nth(100))?;
        assert!(sub.next_timeout(TICK).expect("row").is_ok(), "a reader that keeps up never overflows");
    }
    Ok(())
}

#[test]
fn reset_skips_overflowed_route() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let overflowed = bus.send_request_capped(RequestId::nth(100), &[], Some(bound(1)))?;
    let at_limit = bus.send_request_capped(RequestId::nth(200), &[], Some(bound(1)))?;

    route(&stream, &bus, 2, RequestId::nth(100))?;
    route(&stream, &bus, 1, RequestId::nth(200))?;
    bus.reset();

    assert!(overflowed.next_timeout(TICK).expect("row").is_ok());
    assert!(matches!(overflowed.next_timeout(TICK), Some(Err(Error::BufferLimitExceeded { .. }))));
    assert!(overflowed.try_next().is_none(), "no second terminal error after reset");

    assert!(at_limit.next_timeout(TICK).expect("row").is_ok());
    assert!(matches!(at_limit.next_timeout(TICK), Some(Err(Error::ConnectionReset))));
    Ok(())
}

#[test]
fn overflowed_subscription_cancels_on_drop() -> Result<(), Error> {
    use crate::contracts::ContractDetails;
    use crate::subscriptions::sync::Subscription;
    use crate::subscriptions::DecoderContext;

    let (stream, bus) = make_bus();
    let internal = bus.send_request_capped(CONTRACT_REQUEST_ID, &[], Some(bound(1)))?;
    let subscription: Subscription<ContractDetails> =
        Subscription::new(bus.clone(), internal, DecoderContext::new(crate::server_versions::CANCEL_CONTRACT_DATA));

    for contract_id in [1, 2] {
        stream.push_inbound(contract_row(contract_id));
        bus.dispatch()?;
    }

    assert!(matches!(subscription.next(), Some(Ok(_))));
    assert!(matches!(subscription.next(), Some(Err(Error::BufferLimitExceeded { limit: 1 }))));
    drop(subscription);

    let cancel = <ContractDetails as crate::subscriptions::StreamDecoder<ContractDetails>>::cancel_message(
        crate::server_versions::CANCEL_CONTRACT_DATA,
        Some(CONTRACT_REQUEST_ID.raw()),
        None,
    )?
    .expect("type has a cancel");
    assert_eq!(count_frames(&stream.captured(), &cancel), 1, "overflow leaves the cancel to drop");
    Ok(())
}

/// A `buffer_limit` route stays open after an error its decoder continues after: the
/// subscription yields 10299 as a notice, then the bars TWS sends after it.
#[test]
fn bounded_historical_route_delivers_the_bars_after_10299() -> Result<(), Error> {
    use crate::market_data::historical::HistoricalDataFrame;
    use crate::subscriptions::sync::Subscription;
    use crate::subscriptions::{DecoderContext, SubscriptionItem};

    let request_id = RequestId::nth(0);
    let context = DecoderContext::new(crate::server_versions::PROTOBUF_HISTORICAL_DATA);
    let (stream, bus) = make_bus();
    let bound = BufferBound::for_stream::<HistoricalDataFrame>(Some(4), context.clone())?;
    let internal = bus.send_request_capped(request_id, &[], bound)?;
    let subscription: Subscription<HistoricalDataFrame> = Subscription::new(bus.clone(), internal, context);

    for frame in helpers::substituted_bar_frames(request_id.raw()) {
        stream.push_inbound(frame);
        bus.dispatch()?;
    }
    let notice = subscription.next_timeout(TICK);
    let bars = subscription.next_timeout(TICK);
    let end = subscription.next_timeout(TICK);

    assert!(
        matches!(&notice, Some(Ok(SubscriptionItem::Notice(n))) if n.code == 10299),
        "got {notice:?}"
    );
    assert!(
        matches!(&bars, Some(Ok(SubscriptionItem::Data(HistoricalDataFrame::Bars(b)))) if b.len() == 1 && b[0].close == 185.75),
        "got {bars:?}"
    );
    assert!(
        matches!(&end, Some(Ok(SubscriptionItem::Data(HistoricalDataFrame::End { .. })))),
        "got {end:?}"
    );
    Ok(())
}

/// `cancel_and_drain` writes the cancel without unregistering the route, so
/// TWS's end marker, dispatched after the cancel, still reaches the drain.
/// (`cancel()` unregisters the route.)
#[test]
fn drain_route_survives_its_cancel() -> Result<(), Error> {
    use crate::contracts::ContractDetails;
    use crate::subscriptions::sync::Subscription;
    use crate::subscriptions::{DecoderContext, Drained};

    let (stream, bus) = make_bus();
    let internal = bus.send_request(CONTRACT_REQUEST_ID, &[])?;
    let subscription: Subscription<ContractDetails> =
        Subscription::new(bus.clone(), internal, DecoderContext::new(crate::server_versions::CANCEL_CONTRACT_DATA));
    let cancel = <ContractDetails as crate::subscriptions::StreamDecoder<ContractDetails>>::cancel_message(
        crate::server_versions::CANCEL_CONTRACT_DATA,
        Some(CONTRACT_REQUEST_ID.raw()),
        None,
    )?
    .expect("type has a cancel");

    let dispatcher = {
        let (stream, bus, cancel) = (stream.clone(), bus.clone(), cancel.clone());
        std::thread::spawn(move || -> Result<(), Error> {
            // Dispatch the end only once the drain's cancel is on the wire.
            let deadline = Instant::now() + Duration::from_secs(2);
            while count_frames(&stream.captured(), &cancel) == 0 && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(1));
            }
            stream.push_inbound(contract_end());
            bus.dispatch()
        })
    };

    let outcome = subscription.cancel_and_drain(Duration::from_secs(2))?;
    dispatcher.join().expect("dispatcher panicked")?;

    assert_eq!(outcome, Drained::Ended);
    assert_eq!(count_frames(&stream.captured(), &cancel), 1);
    Ok(())
}

#[test]
fn bounded_request_end_marker_at_limit_still_ends() -> Result<(), Error> {
    // A result exactly `limit` rows long, read late: the end marker gets
    // through past the cap, so the stream ends normally.
    let (stream, bus) = make_bus();
    let sub = bus.send_request_capped(CONTRACT_REQUEST_ID, &[], Some(bound(1)))?;

    for frame in [contract_row(1), contract_end(), contract_row(2)] {
        stream.push_inbound(frame);
        bus.dispatch()?;
    }

    assert_eq!(sub.next_timeout(TICK).expect("row")?.message_type(), IncomingMessages::ContractData);
    assert_eq!(sub.next_timeout(TICK).expect("end")?.message_type(), IncomingMessages::ContractDataEnd);
    assert!(sub.try_next().is_none(), "frames after the end marker are discarded");
    Ok(())
}

/// A panic under the broadcaster lock must not end notice delivery or panic
/// every later broadcast on the dispatcher thread.
#[test]
fn notice_broadcaster_recovers_from_a_poisoned_lock() {
    let broadcaster = NoticeBroadcaster::new();
    poison_with(|| broadcaster.senders.lock().unwrap());
    assert!(broadcaster.senders.is_poisoned());

    let receiver = broadcaster.subscribe();
    broadcaster.broadcast(crate::messages::Notice::synthesized(1, "after poison".into()));
    broadcaster.close();

    let received: Vec<NoticeEvent> = receiver.iter().collect();
    assert_eq!(received.len(), 1);
    assert_eq!(received[0].clone().expect_notice().message, "after poison");
}

/// A panic under the order-update slot's lock must not silently drop later
/// order updates or leave the slot uncleanable.
#[test]
fn order_update_stream_survives_a_poisoned_lock() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let stream_sub = bus.create_order_update_subscription()?;
    bus.order_taps.poison();

    stream.push_inbound(binary_proto(
        crate::messages::IncomingMessages::OpenOrder as i32,
        &crate::proto::OpenOrder {
            order_id: Some(42),
            ..Default::default()
        },
    ));
    bus.dispatch()?;
    let message = stream_sub.next_timeout(TICK).expect("update stream missed open order")?;
    assert_eq!(message.message_type(), crate::messages::IncomingMessages::OpenOrder);

    let registered = bus.order_taps.updates_lease().unwrap();
    drop(stream_sub);
    bus.clear_order_update_stream(&registered);
    assert!(bus.order_taps.updates_lease().is_none(), "poisoned slot not cleared");
    Ok(())
}

// ---- outbound rate limiter (#950) ----

fn rate_limited_bus(limiter: &crate::RateLimiter) -> (MemoryStream, Arc<TcpMessageBus<MemoryStream>>) {
    let (stream, bus) = make_bus();
    bus.set_rate_limiter(limiter.clone());
    (stream, bus)
}

#[test]
fn rate_limiter_reserves_a_slot_per_send() -> Result<(), Error> {
    let limiter = crate::RateLimiter::per_second(1000);
    let (_stream, bus) = rate_limited_bus(&limiter);

    let mut reserved = Vec::new();
    for id in 1..=3 {
        let _subscription = bus.send_request(RequestId::nth(id), b"request")?;
        reserved.push(limiter.reserved_until().expect("send did not reserve"));
    }
    assert!(reserved[0] < reserved[1] && reserved[1] < reserved[2], "{reserved:?}");
    Ok(())
}

/// A modify still being written holds an entry on the order id, but no error
/// can answer a request not yet sent: one arriving meanwhile ends the
/// `place_order` subscription. Once the write is done, the modify takes the
/// next error and the placement gets it as a notice.
#[test]
fn order_error_during_a_modify_write_answers_the_earlier_request() -> Result<(), Error> {
    let stream = MemoryStream::default();
    let socket = HandoffSocket::new(stream.clone(), b"modify");
    let connection = Connection::stubbed(socket.clone(), CLIENT_ID);
    connection.set_server_version_for_test(crate::server_versions::PROTOBUF_REST_MESSAGES_3);
    let bus = Arc::new(TcpMessageBus::new(connection));
    let order_id = OrderId::from(7);
    let placed = bus.send_order_request(order_id, b"place")?;
    let modify = {
        let bus = bus.clone();
        thread::spawn(move || bus.send_order_request(order_id, b"modify"))
    };

    assert!(socket.wait(TEST_SOCKET_WAIT, |state| state.sender_queued));
    stream.push_inbound(error_frame(7, 201, "original rejection"));
    bus.dispatch()?;
    socket.release();
    let modified = modify.join().unwrap()?;
    stream.push_inbound(error_frame(7, 105, "Order being modified does not match original order."));
    bus.dispatch()?;

    let placed_items: Vec<String> = std::iter::from_fn(|| placed.try_next_routed()).map(routed_label).collect();
    let modified_items: Vec<String> = std::iter::from_fn(|| modified.try_next_routed()).map(routed_label).collect();
    assert_eq!(placed_items, ["error [201] original rejection", "notice 105"]);
    assert_eq!(
        modified_items,
        ["notice 201", "error [105] Order being modified does not match original order."]
    );
    Ok(())
}

#[test]
fn throttled_modify_leaves_the_sent_order_rejection_terminal() -> Result<(), Error> {
    let limiter = crate::RateLimiter::per_second(1);
    let (stream, bus) = rate_limited_bus(&limiter);
    let order_id = OrderId::from(7);
    let placed = bus.send_order_request(order_id, b"place")?;
    let reserved = limiter.reserved_until();
    let modified = {
        let bus = bus.clone();
        thread::spawn(move || bus.send_order_request(order_id, b"modify"))
    };

    helpers::wait_for("modify reserves a pacing slot", || limiter.reserved_until() > reserved);
    assert_eq!(count_frames(&stream.captured(), b"modify"), 0);
    stream.push_inbound(error_frame(7, 201, "original rejection"));
    bus.dispatch()?;
    let observed = placed.try_next_routed().map(routed_label);
    modified.join().unwrap()?;

    assert_eq!(observed.as_deref(), Some("error [201] original rejection"));
    Ok(())
}

#[test]
fn rate_limited_cancel_is_written_without_waiting() -> Result<(), Error> {
    // per_second(1): the first send spends the budget for a whole second.
    let limiter = crate::RateLimiter::per_second(1);
    let (stream, bus) = rate_limited_bus(&limiter);
    bus.send_message(b"request")?;

    let cancel = crate::messages::encode_protobuf_message(OutgoingMessages::CancelMarketData as i32, b"");
    let started = Instant::now();
    bus.send_message(&cancel)?;
    assert!(started.elapsed() < Duration::from_millis(200), "cancel waited {:?}", started.elapsed());
    assert_eq!(count_frames(&stream.captured(), &cancel), 1);
    Ok(())
}

/// A shared subscribe throttles before taking the `counts` lock, so a shared
/// cancel on another thread is not held up behind its wait.
#[test]
fn throttled_shared_subscribe_does_not_hold_up_shared_cancel() -> Result<(), Error> {
    // Burst of 1, then one every 500 ms.
    let limiter = crate::RateLimiter::per_second(2);
    let (stream, bus) = rate_limited_bus(&limiter);
    let positions = positions_subscription(&bus)?;

    let waiting = {
        let bus = bus.clone();
        thread::spawn(move || bus.send_shared_request(OutgoingMessages::RequestOpenOrders, b"open-orders").map(drop))
    };
    thread::sleep(Duration::from_millis(50)); // let it reach the limiter

    let started = Instant::now();
    drop(positions);
    assert!(started.elapsed() < Duration::from_millis(200), "cancel waited {:?}", started.elapsed());
    assert_eq!(count_frames(&stream.captured(), &positions_cancel()), 1);

    waiting.join().unwrap()?;
    assert_eq!(count_frames(&stream.captured(), b"open-orders"), 1);
    Ok(())
}

/// A status that arrived before the stream opened — an order filled between
/// `submit()` and `wait_for_fill` — is the stream's first item.
#[test]
fn order_status_stream_starts_with_earlier_status() -> Result<(), Error> {
    let (stream, bus) = make_bus();

    stream.push_inbound(order_status_frame(CLIENT_ID, 7, OrderStatusKind::Filled));
    bus.dispatch()?;

    let statuses = bus.create_order_status_subscription(OrderId::from(7))?;
    assert_eq!(statuses.next_timeout(TICK).expect("no status")?.order_id(), Some(7));
    Ok(())
}

/// An order TWS refused with an error and no status (110) reaches a status
/// stream opened afterwards, so `submit()` then `wait_for_fill` cannot miss it.
#[test]
fn order_status_stream_starts_with_earlier_rejection() -> Result<(), Error> {
    let (stream, bus) = make_bus();

    stream.push_inbound(helpers::error_frame(7, 110, "price off the tick"));
    bus.dispatch()?;

    let statuses = bus.create_order_status_subscription(OrderId::from(7))?;
    let item = statuses.next_timeout(TICK).expect("no item");
    assert!(matches!(&item, Err(Error::Notice(n)) if n.code == 110), "{item:?}");
    Ok(())
}

/// An error before any status that is not a `NoticeCategory::OrderRejection`
/// does not start a later stream: `wait_for_fill` goes on to look the order up,
/// or waits for its status, instead of reporting a rejection (#1382). A refused
/// cancel (live: 10148 for an order that already filled) changed nothing; the
/// uncategorized codes have no recording of TWS discarding the order.
#[test]
fn order_status_stream_skips_earlier_non_rejection_errors() -> Result<(), Error> {
    let cases = [
        (10148, "cannot be cancelled, state: Filled."),
        (161, "Cancel attempted when order is not in a cancellable state."),
        (10363, "Non-ASCII symbol in field PlaceOrderRequest.order.extOperator"),
    ];
    for (code, message) in cases {
        let (stream, bus) = make_bus();

        stream.push_inbound(helpers::error_frame(7, code, message));
        bus.dispatch()?;

        let statuses = bus.create_order_status_subscription(OrderId::from(7))?;
        assert!(statuses.next_timeout(TICK).is_none(), "{code} started the stream");
    }
    Ok(())
}

/// After a reconnect whose handshake read `nextValidId` 10, a 321 before any
/// status for order 9 may refuse a modify of an order placed on the earlier
/// connection (live 2026-11-30): a later status stream starts with it as a
/// notice. For order 10 it is this connection's own, and ends the stream (#1398).
#[test]
fn order_status_stream_unsettles_rejections_below_the_floor() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    stream.push_inbound(b"xx".to_vec());
    for frame in helpers::handshake_frames(crate::server_versions::PROTOBUF_REST_MESSAGES_3, "EST", 10) {
        stream.push_inbound(frame);
    }
    bus.dispatch()?;
    assert!(bus.is_connected(), "reconnected");

    for id in [9, 10] {
        stream.push_inbound(helpers::error_frame(id, 321, "The size value cannot be zero:"));
        bus.dispatch()?;
    }

    let below = bus.create_order_status_subscription(OrderId::from(9))?;
    assert!(
        matches!(below.next_before_routed(Instant::now() + TICK), Some(RoutedItem::Notice(n)) if n.code == 321),
        "below the floor: a notice"
    );
    let at = bus.create_order_status_subscription(OrderId::from(10))?;
    let item = at.next_timeout(TICK).expect("no item");
    assert!(matches!(&item, Err(Error::Notice(n)) if n.code == 321), "at the floor: {item:?}");
    Ok(())
}

/// The stream gets a copy: the `place_order` subscription for the same order
/// and the order-update stream still receive the frame.
#[test]
fn order_status_stream_takes_nothing_from_other_routes() -> Result<(), Error> {
    let (stream, bus) = make_bus();

    let order = bus.send_order_request(OrderId::from(7), &[])?;
    let updates = bus.create_order_update_subscription()?;
    let statuses = bus.create_order_status_subscription(OrderId::from(7))?;

    stream.push_inbound(order_status_frame(CLIENT_ID, 7, OrderStatusKind::Submitted));
    bus.dispatch()?;

    assert_eq!(statuses.next_timeout(TICK).expect("status stream got no message")?.order_id(), Some(7));
    assert_eq!(order.next_timeout(TICK).expect("order route got no message")?.order_id(), Some(7));
    assert_eq!(updates.next_timeout(TICK).expect("update stream got no message")?.order_id(), Some(7));
    Ok(())
}

/// A status for an order no route claims still reaches its status stream.
#[test]
fn order_status_stream_sees_unrouted_status() -> Result<(), Error> {
    let (stream, bus) = make_bus();

    let statuses = bus.create_order_status_subscription(OrderId::from(7))?;
    stream.push_inbound(order_status_frame(CLIENT_ID, 7, OrderStatusKind::Submitted));
    bus.dispatch()?;

    assert_eq!(statuses.next_timeout(TICK).expect("no status")?.order_id(), Some(7));
    Ok(())
}

/// Order ids are unique per client only: another client's order 7 (e.g.
/// from `all_open_orders`) is not this client's order 7.
#[test]
fn order_status_stream_ignores_other_clients_status() -> Result<(), Error> {
    let (stream, bus) = make_bus();

    let statuses = bus.create_order_status_subscription(OrderId::from(7))?;
    stream.push_inbound(order_status_frame(CLIENT_ID + 1, 7, OrderStatusKind::Filled));
    bus.dispatch()?;

    assert!(statuses.next_timeout(TICK).is_none(), "open stream got it");
    let later = bus.create_order_status_subscription(OrderId::from(7))?;
    assert!(later.next_timeout(TICK).is_none(), "later stream started with it");
    Ok(())
}

// ---- other clients' order frames (#1021) ----

fn foreign_open_order_frame(order_id: i32) -> Vec<u8> {
    let order = crate::testdata::builders::orders::open_order()
        .order_id(order_id)
        .client_id(CLIENT_ID + 1);
    binary_proto(IncomingMessages::OpenOrder as i32, &order.to_proto())
}

fn commission_frame(execution_id: &str) -> Vec<u8> {
    binary_proto(
        IncomingMessages::CommissionsAndFeesReport as i32,
        &crate::proto::CommissionAndFeesReport {
            exec_id: Some(execution_id.into()),
            ..Default::default()
        },
    )
}

/// Order ids are unique per client only: another client's `OpenOrder` and
/// `OrderStatus` for an id this client also uses answer `all_open_orders`,
/// and reach neither this client's order route nor its update stream.
#[test]
fn foreign_order_frames_reach_only_shared_channel() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let order_route = bus.send_order_request(OrderId::from(7), &[])?;
    let updates = bus.create_order_update_subscription()?;
    let all_open = bus.send_shared_request(OutgoingMessages::RequestAllOpenOrders, b"all-open-orders")?;

    stream.push_inbound(foreign_open_order_frame(7));
    stream.push_inbound(order_status_frame(CLIENT_ID + 1, 7, OrderStatusKind::Submitted));
    bus.dispatch()?;
    bus.dispatch()?;

    let types: Vec<_> = std::iter::from_fn(|| all_open.next_timeout(TICK))
        .map(|m| m.unwrap().message_type())
        .collect();
    assert_eq!(types, [IncomingMessages::OpenOrder, IncomingMessages::OrderStatus]);
    assert!(order_route.next_timeout(TICK).is_none(), "order route got it");
    assert!(updates.next_timeout(TICK).is_none(), "update stream got it");
    Ok(())
}

/// Another client's execution still answers an `executions()` request (its
/// filter can name that client), with its commission report; one TWS sends
/// unprompted reaches neither this client's order route nor its update stream.
#[test]
fn foreign_execution_answers_requests_only() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let order_route = bus.send_order_request(OrderId::from(7), &[])?;
    let updates = bus.create_order_update_subscription()?;
    let request_id = RequestId::nth(99);
    let request = bus.send_request(request_id, &[])?;

    stream.push_inbound(execution_data_frame(CLIENT_ID + 1, request_id.raw(), 7, "exec-1"));
    stream.push_inbound(commission_frame("exec-1"));
    stream.push_inbound(execution_data_frame(CLIENT_ID + 1, -1, 7, "exec-2"));
    stream.push_inbound(commission_frame("exec-2"));
    for _ in 0..4 {
        bus.dispatch()?;
    }

    let types: Vec<_> = std::iter::from_fn(|| request.next_timeout(TICK))
        .map(|m| m.unwrap().message_type())
        .collect();
    assert_eq!(types, [IncomingMessages::ExecutionData, IncomingMessages::CommissionsAndFeesReport]);
    assert!(order_route.next_timeout(TICK).is_none(), "order route got it");
    assert!(updates.next_timeout(TICK).is_none(), "update stream got it");
    Ok(())
}

fn routed_labels(sub: &InternalSubscription) -> Vec<String> {
    std::iter::from_fn(|| sub.next_before_routed(Instant::now() + TICK))
        .map(routed_label)
        .collect()
}

fn execution_data_end_frame(request_id: RequestId) -> Vec<u8> {
    binary_proto(
        IncomingMessages::ExecutionDataEnd as i32,
        &crate::proto::ExecutionDetailsEnd {
            req_id: Some(request_id.raw()),
        },
    )
}

/// How the live fill, its commission report, an `executions` reply listing
/// the fill (row, report, end marker) and the order's streams interleave.
/// TWS sends one report for the live fill plus one inside each reply that
/// lists it; a reply row carries the request's id, a live fill -1
/// (`docs/wire-facts/orders.md`). The live streams get the fill and its first
/// report once; the request gets its rows, the reports for them, and its end.
#[test]
fn executions_replies_and_live_fills_reach_their_own_streams() -> Result<(), Error> {
    #[derive(Clone, Copy)]
    enum Frame {
        Live,
        Reply,
        Commission,
        End,
    }
    use Frame::*;
    let live = ["ExecutionData", "CommissionsAndFeesReport"];
    // (name, frames, order route and update stream, request)
    type Case<'a> = (&'a str, &'a [Frame], &'a [&'a str], &'a [&'a str]);
    let cases: [Case; 5] = [
        (
            "reply after the live pair",
            &[Live, Commission, Reply, Commission, End],
            &live,
            &["ExecutionData", "CommissionsAndFeesReport", "ExecutionDataEnd"],
        ),
        (
            // The reply lists the fill without a report; the live report
            // follows its end marker and still reaches the open request.
            "reply racing the live report",
            &[Live, Reply, End, Commission],
            &live,
            &["ExecutionData", "ExecutionDataEnd", "CommissionsAndFeesReport"],
        ),
        (
            "reply with no live fill this session",
            &[Reply, Commission, End],
            &[],
            &["ExecutionData", "CommissionsAndFeesReport", "ExecutionDataEnd"],
        ),
        ("live pair, no reply", &[Live, Commission], &live, &[]),
        (
            // Not seen on the wire; the reply's report is not gated, and the
            // later live pair still reaches the live streams once.
            "reply before the live fill",
            &[Reply, Commission, End, Live, Commission],
            &live,
            &[
                "ExecutionData",
                "CommissionsAndFeesReport",
                "ExecutionDataEnd",
                "CommissionsAndFeesReport",
            ],
        ),
    ];
    for (name, frames, live_expected, request_expected) in cases {
        let (stream, bus) = make_bus();
        let order_route = bus.send_order_request(OrderId::from(7), &[])?;
        let updates = bus.create_order_update_subscription()?;
        let request_id = RequestId::nth(99);
        let request = bus.send_request(request_id, &[])?;

        for frame in frames {
            stream.push_inbound(match frame {
                Live => execution_data_frame(CLIENT_ID, -1, 7, "exec-1"),
                Reply => execution_data_frame(CLIENT_ID, request_id.raw(), 7, "exec-1"),
                Commission => commission_frame("exec-1"),
                End => execution_data_end_frame(request_id),
            });
            bus.dispatch()?;
        }

        assert_eq!(routed_labels(&order_route), live_expected, "{name}: order route");
        assert_eq!(routed_labels(&updates), live_expected, "{name}: update stream");
        assert_eq!(routed_labels(&request), request_expected, "{name}: request");
    }
    Ok(())
}

/// A commission report carries only its execution id, so two `executions`
/// replies open at once that list one execution each receive both reports.
#[test]
fn overlapping_replies_each_receive_both_reports() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let (first_id, second_id) = (RequestId::nth(98), RequestId::nth(99));
    let first = bus.send_request(first_id, &[])?;
    let second = bus.send_request(second_id, &[])?;

    stream.push_inbound(execution_data_frame(CLIENT_ID, first_id.raw(), 7, "exec-1"));
    stream.push_inbound(execution_data_frame(CLIENT_ID, second_id.raw(), 7, "exec-1"));
    stream.push_inbound(commission_frame("exec-1"));
    stream.push_inbound(commission_frame("exec-1"));
    stream.push_inbound(execution_data_end_frame(first_id));
    stream.push_inbound(execution_data_end_frame(second_id));
    for _ in 0..6 {
        bus.dispatch()?;
    }

    let expected = [
        "ExecutionData",
        "CommissionsAndFeesReport",
        "CommissionsAndFeesReport",
        "ExecutionDataEnd",
    ];
    assert_eq!(routed_labels(&first), expected, "first");
    assert_eq!(routed_labels(&second), expected, "second");
    Ok(())
}

#[test]
fn foreign_order_bound_is_ignored() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    let updates = bus.create_order_update_subscription()?;

    stream.push_inbound(binary_proto(
        IncomingMessages::OrderBound as i32,
        &order_bound().client_id(CLIENT_ID + 1).to_proto(),
    ));
    bus.dispatch()?;

    assert!(updates.next_timeout(TICK).is_none());
    Ok(())
}

/// The status in `wait_for_fill`'s open-orders snapshot reply reaches the
/// order's status stream as well as the snapshot.
#[test]
fn order_status_stream_sees_snapshot_reply() -> Result<(), Error> {
    let (stream, bus) = make_bus();

    let statuses = bus.create_order_status_subscription(OrderId::from(7))?;
    let _snapshot = bus.send_shared_request(OutgoingMessages::RequestOpenOrders, b"open-orders")?;
    stream.push_inbound(order_status_frame(CLIENT_ID, 7, OrderStatusKind::Submitted));
    bus.dispatch()?;

    assert_eq!(statuses.next_timeout(TICK).expect("no status")?.order_id(), Some(7));
    Ok(())
}

#[test]
fn order_status_stream_ends_on_reset_and_shutdown() -> Result<(), Error> {
    let (_stream, bus) = make_bus();

    let statuses = bus.create_order_status_subscription(OrderId::from(7))?;
    bus.reset();
    assert!(matches!(statuses.next_timeout(TICK), Some(Err(Error::ConnectionReset))));

    let statuses = bus.create_order_status_subscription(OrderId::from(7))?;
    bus.request_shutdown();
    assert!(matches!(statuses.next_timeout(TICK), Some(Err(Error::Shutdown))));
    assert!(matches!(bus.create_order_status_subscription(OrderId::from(7)), Err(Error::Shutdown)));
    Ok(())
}

/// Dropping a status stream (as a returning `wait_for_fill` does) releases
/// its registration, and the order's entry with it.
#[test]
fn dropped_order_status_stream_is_released() -> Result<(), Error> {
    let (_stream, bus) = make_bus();
    let handle = bus.start_cleanup_thread();

    let statuses = bus.create_order_status_subscription(OrderId::from(7))?;
    assert_eq!(bus.order_taps.status_streams(OrderId::from(7)), 1);
    drop(statuses);
    drain_cleanup_signals(&bus);

    assert!(!bus.order_taps.has_status_entry(OrderId::from(7)), "status stream outlived its drop");
    bus.request_shutdown();
    handle.join().expect("cleanup thread join");
    Ok(())
}

// ---- physical close with retained owners (#979) ----

/// A connected `Socket`, its peer, and the listener, kept for reconnects.
fn tcp_socket_pair() -> (Socket, std::net::TcpStream, std::net::TcpListener) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let socket = Socket::connect(Connector::tcp(address, true)).unwrap();
    let (peer, _) = listener.accept().unwrap();
    (socket, peer, listener)
}

/// The peer reads EOF within 1s: the other end closed, not just went quiet.
/// Bytes sent before the close are skipped.
fn assert_peer_sees_eof(mut peer: std::net::TcpStream) {
    use std::io::Read;
    peer.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
    let mut buf = [0u8; 1024];
    loop {
        match peer.read(&mut buf) {
            Ok(0) => return,
            Ok(_) => continue,
            Err(e) => panic!("TCP socket retained: {e:?}"),
        }
    }
}

/// Close sends FIN while every clone is alive, wakes a blocked read well before
/// its timeout, and is terminal.
#[test]
fn close_wakes_a_blocked_read_and_is_terminal() {
    let (socket, peer, _listener) = tcp_socket_pair();
    let socket = Arc::new(socket);
    let reading = socket.clone();
    let started = Instant::now();
    let read = std::thread::spawn(move || reading.read_message());
    std::thread::sleep(Duration::from_millis(50));

    socket.close();
    let read = read.join().unwrap();
    assert!(matches!(read, Err(Error::Shutdown)), "read: {read:?}");
    assert!(started.elapsed() < TWS_READ_TIMEOUT, "close waited out the read timeout");
    assert_peer_sees_eof(peer);

    socket.close();
    assert!(matches!(socket.read_message(), Err(Error::Shutdown)));
    assert!(matches!(socket.write_all(&[1]), Err(Error::Shutdown)));
    assert!(matches!(socket.reconnect(), Err(Error::Shutdown)));
}

/// A close while reconnect waits on a stuck writer gets through at once, and
/// the reconnect then drops its new connection instead of installing it.
#[test]
fn close_during_reconnect_closes_the_new_connection() {
    let (socket, _peer, listener) = tcp_socket_pair();
    let socket = Arc::new(socket);
    // A write stuck on the dying stream.
    let writer = socket.writer.lock().unwrap();
    let reconnect = std::thread::spawn({
        let socket = socket.clone();
        move || socket.reconnect()
    });
    let (new_peer, _) = listener.accept().unwrap();
    // Reconnect has connected and holds the reader; it now waits on the writer.
    let deadline = Instant::now() + Duration::from_secs(1);
    while socket.reader.try_lock().is_ok() {
        assert!(Instant::now() < deadline, "reconnect never took the reader");
        std::thread::yield_now();
    }

    let (closed_send, closed) = std::sync::mpsc::channel();
    std::thread::spawn({
        let socket = socket.clone();
        move || {
            socket.close();
            closed_send.send(()).unwrap();
        }
    });
    closed.recv_timeout(Duration::from_secs(1)).expect("close waited on the reconnect");

    drop(writer);
    let reconnected = reconnect.join().unwrap();
    assert!(matches!(reconnected, Err(Error::Shutdown)), "reconnect: {reconnected:?}");
    assert_peer_sees_eof(new_peer);
}

/// `sever` fails a write stuck on a peer that stopped reading, without waiting
/// for the writer it holds; later writes fail too, until a reconnect replaces
/// the connection.
#[test]
fn sever_fails_a_stuck_write_until_reconnect() {
    use std::io::Read;

    let (socket, _peer, listener) = tcp_socket_pair();
    let socket = Arc::new(socket);
    let (done_send, done) = std::sync::mpsc::channel();
    std::thread::spawn({
        let socket = socket.clone();
        // Larger than loopback send + receive buffers: stalls, as the peer
        // is not reading.
        move || done_send.send(socket.write_all(&vec![0xAA; 32 * 1024 * 1024])).unwrap()
    });
    helpers::wait_for("the write to take the writer", || socket.writer.try_lock().is_err());

    socket.sever();
    let written = done.recv_timeout(Duration::from_secs(1)).expect("sever left the write stuck");
    assert!(matches!(written, Err(Error::ConnectionReset)), "write: {written:?}");
    assert!(matches!(socket.write_all(&[1]), Err(Error::ConnectionReset)));

    let reconnect = std::thread::spawn({
        let socket = socket.clone();
        move || socket.reconnect()
    });
    let (mut new_peer, _) = listener.accept().unwrap();
    reconnect.join().unwrap().expect("reconnect after sever");
    socket.write_all(b"live").expect("the new connection must take writes");
    let mut received = [0u8; 4];
    new_peer.read_exact(&mut received).unwrap();
    assert_eq!(&received, b"live");
}

/// A blocking client on a dispatching bus over loopback TCP, and the peer end.
fn tcp_client_with_peer() -> (Client, Arc<TcpMessageBus<Socket>>, std::net::TcpStream) {
    let (socket, peer, _listener) = tcp_socket_pair();
    let connection = Connection::stubbed(socket, CLIENT_ID);
    connection.set_server_version_for_test(crate::server_versions::PROTOBUF_REST_MESSAGES_3);
    let bus = Arc::new(TcpMessageBus::new(connection));
    bus.process_messages().unwrap();
    let client = Client::stubbed(bus.clone(), crate::server_versions::PROTOBUF_REST_MESSAGES_3);
    (client, bus, peer)
}

/// Retained clients and subscriptions cannot retain a disconnected physical socket.
#[test]
fn disconnect_closes_tcp_with_retained_client_and_subscription() {
    let (client, _bus, peer) = tcp_client_with_peer();
    let _subscription = client.order_update_stream().unwrap();

    client.disconnect();
    assert_peer_sees_eof(peer);
    assert!(!client.is_connected());
    // A second disconnect on the closed socket is a no-op.
    client.disconnect();
}

/// Dropping the client closes the socket a retained subscription still holds.
#[test]
fn client_drop_closes_tcp_with_retained_subscription() {
    let (client, bus, peer) = tcp_client_with_peer();
    let _subscription = client.order_update_stream().unwrap();

    drop(client);
    assert_peer_sees_eof(peer);
    assert!(!bus.is_connected());
}

// ---- wait_for_fill lookup on a cache miss (#1020) ----

fn read_frame(peer: &mut std::net::TcpStream) {
    use std::io::Read;
    let mut len = [0u8; 4];
    peer.read_exact(&mut len).unwrap();
    peer.read_exact(&mut vec![0u8; u32::from_be_bytes(len) as usize]).unwrap();
}

/// A length-prefixed protobuf frame, as TWS writes it.
fn tws_frame(message: IncomingMessages, proto: &impl prost::Message) -> Vec<u8> {
    encode_raw_length(&helpers::binary_proto(message as i32, proto))
}

/// The order-id route selects the what-if's frames by the top-level id; the decoder fills a
/// missing nested id from it, so `analyze_order` does no id matching of its own.
#[test]
fn analyze_order_reads_only_its_order_route() {
    use crate::contracts::Contract;
    use crate::orders::{order_builder, Action, OrderStatusKind};
    use crate::testdata::builders::orders::open_order;
    use std::io::Write;

    let order_id = 9090;
    let answer = open_order()
        .order_id(order_id)
        .client_id(CLIENT_ID)
        .status(OrderStatusKind::PreSubmitted)
        .initial_margin_before(1234.5);
    let unrelated = answer.clone().order_id(order_id + 1).initial_margin_before(5678.0).to_proto();
    let later = answer.clone().initial_margin_before(6789.0).to_proto();

    for nested_id in [None, Some(order_id)] {
        let mut answer = answer.to_proto();
        answer.order.as_mut().unwrap().order_id = nested_id;
        let (client, _bus, mut peer) = tcp_client_with_peer();
        let client = client.with_one_shot_timeout(Duration::from_secs(2));

        let frames = [
            tws_frame(IncomingMessages::OpenOrder, &unrelated),
            tws_frame(IncomingMessages::OpenOrder, &answer),
            tws_frame(IncomingMessages::OpenOrder, &later),
        ];
        let tws = thread::spawn(move || {
            read_frame(&mut peer);
            for frame in frames {
                peer.write_all(&frame).unwrap();
            }
            peer
        });

        let contract = Contract::stock("AAPL").build();
        let order = order_builder::limit_order(Action::Buy, 1.0, 100.0);
        let state = client.analyze_order(order_id, &contract, &order).unwrap();
        drop(tws.join().unwrap());

        assert_eq!(state.status, OrderStatusKind::PreSubmitted, "nested id {nested_id:?}");
        assert_eq!(state.initial_margin_before, Some(1234.5), "nested id {nested_id:?}");
    }
}

fn open_orders_end_frame() -> Vec<u8> {
    tws_frame(
        IncomingMessages::OpenOrderEnd,
        &crate::testdata::builders::orders::open_order_end().to_proto(),
    )
}

fn completed_orders_end_frame() -> Vec<u8> {
    tws_frame(
        IncomingMessages::CompletedOrdersEnd,
        &crate::testdata::builders::orders::completed_orders_end().to_proto(),
    )
}

/// On a cache miss `wait_for_fill` asks for open orders, then completed
/// orders, and reads each reply to its end marker (sent late here), so the
/// caller's next request of either kind cannot end on it and come back empty.
#[test]
fn wait_for_fill_lookup_ends_do_not_end_next_requests() {
    use crate::orders::Orders;
    use crate::subscriptions::SubscriptionItem;
    use crate::testdata::builders::orders::{completed_order, open_order};
    use std::io::Write;

    let order = tws_frame(IncomingMessages::OpenOrder, &open_order().order_id(7).to_proto());
    let completed = tws_frame(IncomingMessages::CompletedOrder, &completed_order().order_id(9).to_proto());

    let (client, _bus, mut peer) = tcp_client_with_peer();
    let tws = thread::spawn(move || {
        read_frame(&mut peer); // the lookup's open orders
        thread::sleep(Duration::from_millis(50));
        peer.write_all(&open_orders_end_frame()).unwrap();
        read_frame(&mut peer); // the lookup's completed orders
        thread::sleep(Duration::from_millis(50));
        peer.write_all(&completed_orders_end_frame()).unwrap();
        read_frame(&mut peer); // the caller's completed_orders
        peer.write_all(&completed).unwrap();
        peer.write_all(&completed_orders_end_frame()).unwrap();
        read_frame(&mut peer); // the caller's open_orders
        peer.write_all(&order).unwrap();
        peer.write_all(&open_orders_end_frame()).unwrap();
        peer
    });

    let outcome = client.wait_for_fill(7, Duration::ZERO).unwrap();
    assert_eq!(outcome, crate::orders::OrderOutcome::TimedOut(None));
    let orders = client.completed_orders(crate::orders::ApiOnly::No).unwrap();
    let first = orders.next_timeout(Duration::from_secs(1));
    assert!(
        matches!(&first, Some(Ok(SubscriptionItem::Data(d))) if d.order.order_id == 9),
        "{first:?}"
    );
    let orders = client.open_orders().unwrap();
    let first = orders.next_timeout(Duration::from_secs(1));
    assert!(
        matches!(&first, Some(Ok(SubscriptionItem::Data(Orders::OpenOrder(d)))) if d.order.order_id == 7),
        "{first:?}"
    );
    drop(tws.join().unwrap());
}

/// An order missing from open orders but among completed ones (e.g. it ended
/// before this connection) ends the wait at once, with no fill prices.
#[test]
fn wait_for_fill_finds_order_among_completed() {
    use crate::orders::{OrderOutcome, OrderStatusKind};
    use crate::testdata::builders::orders::completed_order;
    use std::io::Write;

    let (client, _bus, mut peer) = tcp_client_with_peer();
    let completed = tws_frame(
        IncomingMessages::CompletedOrder,
        &completed_order()
            .client_id(client.client_id())
            .order_id(7)
            .status(OrderStatusKind::Cancelled)
            .total_quantity(60.0)
            .filled_quantity(40.0)
            .to_proto(),
    );
    let tws = thread::spawn(move || {
        read_frame(&mut peer);
        peer.write_all(&open_orders_end_frame()).unwrap();
        read_frame(&mut peer);
        peer.write_all(&completed).unwrap();
        peer.write_all(&completed_orders_end_frame()).unwrap();
        peer
    });

    let started = Instant::now();
    let outcome = client.wait_for_fill(7, Duration::from_secs(10)).unwrap();

    assert!(started.elapsed() < Duration::from_secs(5), "waited {:?}", started.elapsed());
    let OrderOutcome::Ended(status) = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(status.status, OrderStatusKind::Cancelled);
    assert_eq!((status.filled, status.remaining), (40.0, 60.0));
    assert_eq!(status.average_fill_price, None);
    drop(tws.join().unwrap());
}

/// An order open orders list is working: its status reaches the wait and no
/// completed-orders request follows.
#[test]
fn wait_for_fill_skips_completed_when_order_is_open() {
    use crate::orders::{OrderOutcome, OrderStatusKind};
    use crate::testdata::builders::orders::open_order;
    use std::io::{ErrorKind, Read, Write};

    let order = tws_frame(IncomingMessages::OpenOrder, &open_order().order_id(7).to_proto());
    let status = encode_raw_length(&helpers::order_status_frame(CLIENT_ID, 7, OrderStatusKind::Submitted));

    let (client, _bus, mut peer) = tcp_client_with_peer();
    let tws = thread::spawn(move || {
        read_frame(&mut peer);
        peer.write_all(&order).unwrap();
        peer.write_all(&status).unwrap();
        peer.write_all(&open_orders_end_frame()).unwrap();
        peer.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
        let next = peer.read(&mut [0u8; 4]);
        assert!(
            matches!(&next, Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)),
            "unexpected request: {next:?}"
        );
        peer
    });

    let outcome = client.wait_for_fill(7, Duration::from_millis(100)).unwrap();

    assert!(
        matches!(&outcome, OrderOutcome::TimedOut(Some(s)) if s.status == OrderStatusKind::Submitted),
        "{outcome:?}"
    );
    drop(tws.join().unwrap());
}

/// A reset starts a new session generation, which subscriptions made before
/// it compare against to skip a cancel the new session couldn't place.
#[test]
fn reset_starts_new_session_generation() {
    let bus = TcpMessageBus::new(Connection::stubbed(MemoryStream::default(), 28));
    assert_eq!(bus.session_generation(), 0);

    bus.reset();
    bus.reset();

    assert_eq!(bus.session_generation(), 2);
}

// ---- 1104: orders TWS has not created after a 1100 (#1322) ----

const PENDING_ORDERS_MSG: &str = "Pending to create 2 orders: 55, 57";

/// A request-less 1104 reaches the subscription and status streams of each
/// order it names, one copy reaches the order-update stream, and the notice
/// stream gets it. It is
/// a system message, so an in-flight one-shot is not failed.
#[test]
fn pending_orders_notice_reaches_named_orders() -> Result<(), Error> {
    use crate::messages::ORDER_CREATION_PENDING_CODE;

    let (stream, bus) = make_bus();
    let notice_stream = bus.notice_subscribe();
    let updates = bus.create_order_update_subscription()?;
    let one_shot = bus.send_shared_request(OutgoingMessages::RequestIds, &[])?;
    let order_55 = bus.send_order_request(OrderId::from(55), &[])?;
    let order_57 = bus.send_order_request(OrderId::from(57), &[])?;
    let order_60 = bus.send_order_request(OrderId::from(60), &[])?;
    let statuses_57 = bus.create_order_status_subscription(OrderId::from(57))?;

    stream.push_inbound(error_frame(-1, ORDER_CREATION_PENDING_CODE, PENDING_ORDERS_MSG));
    bus.dispatch()?;

    for (id, sub) in [(55, &order_55), (57, &order_57)] {
        match sub.next_before_routed(Instant::now() + TICK) {
            Some(RoutedItem::Notice(notice)) => assert_eq!(notice.code, ORDER_CREATION_PENDING_CODE, "order {id}"),
            other => panic!("order {id}: expected RoutedItem::Notice, got {other:?}"),
        }
    }
    assert!(order_60.try_next_routed().is_none(), "an order the 1104 doesn't name got it");
    assert!(
        matches!(statuses_57.next_before_routed(Instant::now() + TICK), Some(RoutedItem::Notice(n)) if n.code == ORDER_CREATION_PENDING_CODE),
        "status stream missed the 1104"
    );

    match updates.next_before_routed(Instant::now() + TICK) {
        Some(RoutedItem::Notice(notice)) => assert_eq!(notice.pending_order_ids(), Some(vec![55, 57])),
        other => panic!("order-update stream: expected RoutedItem::Notice, got {other:?}"),
    }
    assert!(updates.try_next_routed().is_none(), "order-update stream got more than one copy");

    assert!(one_shot.try_next_routed().is_none(), "1104 must not fail a one-shot shared request");
    let notice = notice_stream.next_timeout(TICK).expect("notice stream missed the 1104").expect_notice();
    assert!(notice.is_system_message());
    Ok(())
}

/// Code 100 reaches the notice stream only: not order 209, not the
/// order-update stream, and it fails no one-shot. Id 209 is the live case (the
/// wire type of a contract details request); a request-less non-informational
/// frame would otherwise fail the pending one-shots.
#[test]
fn message_rate_notice_reaches_the_notice_stream_only() -> Result<(), Error> {
    use crate::messages::MESSAGE_RATE_EXCEEDED_CODE;
    const MESSAGE_RATE_MSG: &str = "Max rate of messages per second has been exceeded:max=50 rec=109 (1)";

    for frame_id in [209, crate::transport::routing::UNSPECIFIED_REQUEST_ID] {
        let (stream, bus) = make_bus();
        let notice_stream = bus.notice_subscribe();
        let updates = bus.create_order_update_subscription()?;
        let one_shot = bus.send_shared_request(OutgoingMessages::RequestIds, &[])?;
        let order_209 = bus.send_order_request(OrderId::from(209), &[])?;

        stream.push_inbound(error_frame(frame_id, MESSAGE_RATE_EXCEEDED_CODE, MESSAGE_RATE_MSG));
        bus.dispatch()?;

        let notice = notice_stream.next_timeout(TICK).expect("notice stream missed code 100").expect_notice();
        assert_eq!((notice.code, notice.request_id), (MESSAGE_RATE_EXCEEDED_CODE, None), "id {frame_id}");
        assert_eq!(notice.message, MESSAGE_RATE_MSG, "id {frame_id}");
        assert!(order_209.try_next_routed().is_none(), "id {frame_id}: order 209 got the frame");
        assert!(updates.try_next_routed().is_none(), "id {frame_id}: order-update stream got the frame");
        assert!(one_shot.try_next_routed().is_none(), "id {frame_id}: code 100 must not fail a one-shot");
    }
    Ok(())
}

/// A 1104 whose text names no readable id reaches the notice stream only.
#[test]
fn unreadable_pending_orders_notice_is_notice_only() -> Result<(), Error> {
    use crate::messages::ORDER_CREATION_PENDING_CODE;

    let (stream, bus) = make_bus();
    let notice_stream = bus.notice_subscribe();
    let updates = bus.create_order_update_subscription()?;
    let order_55 = bus.send_order_request(OrderId::from(55), &[])?;

    stream.push_inbound(error_frame(-1, ORDER_CREATION_PENDING_CODE, "Ordres en attente de création"));
    bus.dispatch()?;

    assert!(order_55.try_next_routed().is_none(), "order got an unreadable 1104");
    assert!(updates.try_next_routed().is_none(), "order-update stream got an unreadable 1104");
    assert!(notice_stream.next_timeout(TICK).is_some(), "notice stream missed the 1104");
    Ok(())
}

/// On the public subscription the 1104 is a notice, not the end: a later
/// rejection on the order's own id (200, as TWS sent for order 57 in the
/// paper probe) still arrives and ends it.
#[test]
fn pending_orders_notice_does_not_end_order_subscription() -> Result<(), Error> {
    use crate::messages::ORDER_CREATION_PENDING_CODE;
    use crate::subscriptions::SubscriptionItem;

    let (stream, bus, subscription) = make_order_subscription(OrderId::from(57))?;

    stream.push_inbound(error_frame(-1, ORDER_CREATION_PENDING_CODE, PENDING_ORDERS_MSG));
    stream.push_inbound(error_frame(57, 200, "No security definition has been found for the request"));
    bus.dispatch()?;
    bus.dispatch()?;

    match subscription.next_timeout(TICK) {
        Some(Ok(SubscriptionItem::Notice(notice))) => assert_eq!(notice.code, ORDER_CREATION_PENDING_CODE),
        other => panic!("expected the 1104 notice, got {other:?}"),
    }
    match subscription.next_timeout(TICK) {
        Some(Err(Error::Notice(notice))) => assert_eq!(notice.code, 200),
        other => panic!("expected the 200 rejection, got {other:?}"),
    }
    Ok(())
}

/// 404 "Order held while securities are located" holds a short sale for a
/// locate and TWS goes on with the order (live: TWS 223, 2026-11-30), so it
/// reaches the order's subscription as a notice and leaves it open: a later
/// frame on the order still arrives.
#[test]
fn locate_hold_does_not_end_order_subscription() -> Result<(), Error> {
    use crate::messages::ORDER_HELD_FOR_LOCATE_CODE;
    use crate::subscriptions::SubscriptionItem;

    let (stream, bus, subscription) = make_order_subscription(OrderId::from(57))?;

    stream.push_inbound(error_frame(57, ORDER_HELD_FOR_LOCATE_CODE, "Order held while securities are located."));
    // A stand-in later frame, not a recorded sequence (TWS sent `Submitted`):
    // it shows the subscription is still open after the 404.
    stream.push_inbound(error_frame(57, 201, "Order rejected - reason:"));
    bus.dispatch()?;
    bus.dispatch()?;

    match subscription.next_timeout(TICK) {
        Some(Ok(SubscriptionItem::Notice(notice))) => assert_eq!(notice.code, ORDER_HELD_FOR_LOCATE_CODE),
        other => panic!("expected the 404 notice, got {other:?}"),
    }
    match subscription.next_timeout(TICK) {
        Some(Err(Error::Notice(notice))) => assert_eq!(notice.code, 201),
        other => panic!("expected the later 201, got {other:?}"),
    }
    Ok(())
}

// ---- 2151: positions info not available yet (#1323) ----

const POSITIONS_UNAVAILABLE_MSG: &str = "Positions info is not available yet.";

fn position_end_frame() -> Vec<u8> {
    binary_proto(crate::messages::IncomingMessages::PositionEnd as i32, &crate::proto::PositionEnd {})
}

/// A request-less 2151 ends a positions subscription still waiting for its
/// `PositionEnd` and reaches a live one as a notice that leaves it open. The
/// notice stream gets it; other shared requests don't.
#[test]
fn positions_unavailable_ends_only_pending_positions() -> Result<(), Error> {
    use crate::accounts::PositionUpdate;
    use crate::messages::POSITIONS_UNAVAILABLE_CODE;
    use crate::subscriptions::SubscriptionItem;

    let (stream, bus) = make_bus();
    let notice_stream = bus.notice_subscribe();
    let live = positions_subscription(&bus)?;
    stream.push_inbound(position_end_frame());
    bus.dispatch()?;
    assert!(matches!(live.next_timeout(TICK), Some(Ok(SubscriptionItem::Data(PositionUpdate::End)))));

    let pending = positions_subscription(&bus)?;
    let one_shot = bus.send_shared_request(OutgoingMessages::RequestIds, &[])?;
    let open_orders = bus.send_shared_request(OutgoingMessages::RequestOpenOrders, &[])?;

    stream.push_inbound(error_frame(-1, POSITIONS_UNAVAILABLE_CODE, POSITIONS_UNAVAILABLE_MSG));
    bus.dispatch()?;

    match pending.next_timeout(TICK) {
        Some(Err(Error::Notice(notice))) => assert_eq!(notice.code, POSITIONS_UNAVAILABLE_CODE),
        other => panic!("pending: expected Err(Notice(2151)), got {other:?}"),
    }
    assert!(pending.next_timeout(TICK).is_none(), "pending subscription did not end");

    match live.next_timeout(TICK) {
        Some(Ok(SubscriptionItem::Notice(notice))) => assert_eq!(notice.code, POSITIONS_UNAVAILABLE_CODE),
        other => panic!("live: expected the 2151 notice, got {other:?}"),
    }
    stream.push_inbound(position_end_frame());
    bus.dispatch()?;
    assert!(
        matches!(live.next_timeout(TICK), Some(Ok(SubscriptionItem::Data(PositionUpdate::End)))),
        "live subscription did not stay open"
    );

    assert!(one_shot.try_next_routed().is_none(), "2151 reached a one-shot");
    assert!(open_orders.try_next_routed().is_none(), "2151 reached open orders");
    let notice = notice_stream.next_timeout(TICK).expect("notice stream missed the 2151").expect_notice();
    assert_eq!(notice.code, POSITIONS_UNAVAILABLE_CODE);
    Ok(())
}

/// A session-bound write whose session has ended is refused with `Error::Reconnecting`, unsent.
/// Request, order and shared writes use it, so a reset between registering and writing cannot
/// send one into the next session.
#[test]
fn write_from_an_ended_session_is_refused_unsent() {
    const MARKER: &[u8] = b"write-across-reset";
    let (stream, bus) = make_bus();
    let session = bus.session_generation();
    bus.reset();

    let refused = bus.write_in_session(session, None, MARKER);

    assert!(matches!(refused, Err(Error::Reconnecting)), "got {refused:?}");
    assert!(refused.is_err_and(|e| e.is_unsent()), "a refusal before the write must read as unsent");
    assert_eq!(count_frames(&stream.captured(), MARKER), 0);
}

// ---- cancel_order ends at the cancel's outcome ----

/// Each cancel sequence TWS sends, through the production dispatcher: the
/// subscription yields its frames up to the outcome, then ends, or stays open
/// while the cancel is unanswered.
#[test]
fn cancel_order_subscription_ends_at_the_outcome() -> Result<(), Error> {
    use crate::common::test_utils::cancel_outcomes::{cancel_frame_bytes, cancel_outcome_cases, is_frame};
    use crate::orders::CancelOrder;

    for case in cancel_outcome_cases() {
        let label = case.label;
        let (stream, bus) = make_bus();
        let order_id = OrderId::from(7);
        let internal = bus.send_order_request(order_id, &[])?;
        let sub: crate::subscriptions::sync::Subscription<CancelOrder> = wrap_subscription(bus.clone(), internal);

        for frame in &case.frames {
            stream.push_inbound(cancel_frame_bytes(CLIENT_ID, order_id.value(), frame));
            bus.dispatch()?;
        }
        for i in 0..case.yielded {
            match sub.next_timeout(TICK) {
                Some(Ok(item)) if is_frame(&item, &case.frames[i]) => {}
                other => panic!("{label}: item {i}: got {other:?}"),
            }
        }
        assert!(sub.next_timeout(TICK).is_none(), "{label}: expected no further item");
        assert_eq!(sub.is_terminated(), case.ends, "{label}: ended");
    }
    Ok(())
}

/// A modify refused (388) after the cancel that follows it was written: the
/// cancel's route is the newest, so it takes the error, but the error answers
/// the modify. The `cancel_order` subscription yields it as a notice and reads
/// on to its outcome; the earlier subscriptions get the same frames (#1422).
#[test]
fn cancel_order_reads_past_an_earlier_modify_refusal() -> Result<(), Error> {
    use crate::messages::ORDER_CANCELLED_CODE;
    use crate::orders::CancelOrder;
    use crate::subscriptions::SubscriptionItem;

    let (stream, bus) = make_bus();
    let order_id = OrderId::from(7);
    let place = bus.send_order_request(order_id, &[])?;
    let modify = bus.send_order_request(order_id, &[])?;
    let internal = bus.send_order_request(order_id, &[])?;
    let cancel: crate::subscriptions::sync::Subscription<CancelOrder> = wrap_subscription(bus.clone(), internal);

    stream.push_inbound(error_frame(7, 388, "Order size 50 is smaller than the minimum required size of 100."));
    stream.push_inbound(order_status_frame(CLIENT_ID, 7, OrderStatusKind::Cancelled));
    stream.push_inbound(error_frame(7, ORDER_CANCELLED_CODE, "Order Canceled - reason:"));
    for _ in 0..3 {
        bus.dispatch()?;
    }

    assert!(matches!(cancel.next_timeout(TICK), Some(Ok(SubscriptionItem::Notice(n))) if n.code == 388));
    assert!(matches!(
        cancel.next_timeout(TICK),
        Some(Ok(SubscriptionItem::Data(CancelOrder::OrderStatus(s)))) if s.status == OrderStatusKind::Cancelled
    ));
    assert!(matches!(cancel.next_timeout(TICK), Some(Ok(SubscriptionItem::Notice(n))) if n.code == ORDER_CANCELLED_CODE));
    assert!(cancel.next_timeout(TICK).is_none());
    assert!(cancel.is_terminated(), "the 202 ends the cancel");

    for (label, sub) in [("place", &place), ("modify", &modify)] {
        assert_eq!(routed_labels(sub), ["notice 388", "OrderStatus", "notice 202"], "{label}");
    }
    Ok(())
}

// ---- caller-opened streams (#1483) ----

/// A caller's [`BlockingStream`] over loopback TCP that records what the
/// client asks of it.
///
/// Clones share one `read_timeout` cell, as the trait asks a timeout to reach
/// the handle and its clones, so a test can't tell which handle it was set on.
struct TrackedStream {
    stream: std::net::TcpStream,
    read_timeout: Arc<Mutex<Option<Duration>>>,
    shutdowns: Arc<AtomicUsize>,
}

impl std::io::Read for TrackedStream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.stream.read(buf)
    }
}

impl std::io::Write for TrackedStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.stream.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.stream.flush()
    }
}

impl BlockingStream for TrackedStream {
    fn try_clone(&self) -> std::io::Result<Self> {
        Ok(Self {
            stream: self.stream.try_clone()?,
            read_timeout: self.read_timeout.clone(),
            shutdowns: self.shutdowns.clone(),
        })
    }

    fn set_read_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()> {
        *self.read_timeout.lock().unwrap() = timeout;
        self.stream.set_read_timeout(timeout)
    }

    fn shutdown(&self) -> std::io::Result<()> {
        self.shutdowns.fetch_add(1, Ordering::SeqCst);
        self.stream.shutdown(std::net::Shutdown::Both)
    }
}

/// The connector opens the caller's stream on connect and again on reconnect,
/// the client sets its read timeout on each, and close shuts it down.
#[test]
fn connector_reopens_caller_stream_with_read_timeout() {
    use std::io::Read;

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let opens = Arc::new(AtomicUsize::new(0));
    let read_timeout = Arc::new(Mutex::new(None));
    let shutdowns = Arc::new(AtomicUsize::new(0));
    let connector = Connector::from_stream({
        let (opens, read_timeout, shutdowns) = (opens.clone(), read_timeout.clone(), shutdowns.clone());
        move || {
            opens.fetch_add(1, Ordering::SeqCst);
            *read_timeout.lock().unwrap() = None;
            Ok(TrackedStream {
                stream: std::net::TcpStream::connect(address)?,
                read_timeout: read_timeout.clone(),
                shutdowns: shutdowns.clone(),
            })
        }
    });

    let socket = Socket::connect(connector).unwrap();
    let (first_peer, _) = listener.accept().unwrap();
    assert_eq!(opens.load(Ordering::SeqCst), 1);
    assert_eq!(*read_timeout.lock().unwrap(), Some(TWS_READ_TIMEOUT));

    let reconnect = std::thread::spawn({
        let socket = Arc::new(socket);
        move || socket.reconnect().map(|()| socket)
    });
    let (mut new_peer, _) = listener.accept().unwrap();
    let socket = reconnect.join().unwrap().expect("reconnect");
    assert_eq!(opens.load(Ordering::SeqCst), 2);
    assert_eq!(
        *read_timeout.lock().unwrap(),
        Some(TWS_READ_TIMEOUT),
        "reconnect left the read timeout unset"
    );
    drop(first_peer);

    socket.write_all(b"live").expect("the new stream must take writes");
    let mut received = [0u8; 4];
    new_peer.read_exact(&mut received).unwrap();
    assert_eq!(&received, b"live");

    socket.close();
    assert_eq!(shutdowns.load(Ordering::SeqCst), 1);
    assert_peer_sees_eof(new_peer);
}

/// The socket reads ahead of the frame it returns. Frames sent back to back
/// come out whole and in order, and what was read ahead of a dropped stream
/// (here, half of a second frame) does not leak into the next one.
#[test]
fn socket_reads_back_to_back_frames_and_drops_read_ahead_on_reconnect() {
    use std::io::Write;

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let socket = Arc::new(Socket::connect(Connector::tcp(listener.local_addr().unwrap().to_string(), true)).unwrap());
    let (mut first_peer, _) = listener.accept().unwrap();

    let (one, two, three) = ([0, 0, 0, 1], [0, 0, 0, 2], [0, 0, 0, 3]);
    let mut burst = [one, two].iter().flat_map(|body| encode_raw_length(body)).collect::<Vec<u8>>();
    burst.extend_from_slice(&encode_raw_length(&three)[..6]);
    first_peer.write_all(&burst).unwrap();
    assert_eq!(socket.read_message().unwrap(), one);
    assert_eq!(socket.read_message().unwrap(), two);

    let reconnect = std::thread::spawn({
        let socket = socket.clone();
        move || socket.reconnect()
    });
    let (mut new_peer, _) = listener.accept().unwrap();
    reconnect.join().unwrap().expect("reconnect");
    drop(first_peer);

    new_peer.write_all(&encode_raw_length(&FRAME_BODY)).unwrap();
    assert_eq!(socket.read_message().unwrap(), FRAME_BODY);
}

/// Frames already read ahead into the buffer don't outlive `close` or
/// `sever`: the next read fails as an unbuffered stream would.
#[test]
fn socket_refuses_buffered_frames_after_close_or_sever() {
    use std::io::Write;

    let cases = [
        ("close", <Socket as Io>::close as fn(&Socket), Error::Shutdown),
        ("sever", <Socket as Reconnect>::sever, Error::ConnectionReset),
    ];
    for (name, end, expected) in cases {
        let (socket, mut peer, _listener) = tcp_socket_pair();
        let burst = [encode_raw_length(&FRAME_BODY), encode_raw_length(&FRAME_BODY)].concat();
        peer.write_all(&burst).unwrap();
        assert_eq!(socket.read_message().unwrap(), FRAME_BODY, "{name}");
        assert!(!lock(&socket.reader).buffer().is_empty(), "{name}: second frame should be buffered");

        end(&socket);
        let err = socket.read_message().unwrap_err();
        assert_eq!(std::mem::discriminant(&err), std::mem::discriminant(&expected), "{name}: got {err:?}");
    }
}

/// An error from the caller's `open` fails the connect with that error.
#[test]
fn connector_open_error_fails_connect() {
    let connector = Connector::from_stream(|| -> std::io::Result<std::net::TcpStream> {
        Err(std::io::Error::new(std::io::ErrorKind::ConnectionRefused, "tunnel down"))
    });
    let err = Socket::connect(connector).unwrap_err();
    assert!(
        matches!(&err, Error::Io(e) if e.kind() == std::io::ErrorKind::ConnectionRefused),
        "{err:?}"
    );
}

/// A request or order still waiting on the rate limiter when a reset runs is written in the new
/// session, and its subscription belongs to that session: the route is registered after the
/// wait, so the reset leaves nothing of it behind to end.
#[test]
fn throttled_request_across_a_reset_is_written_in_the_new_session() {
    type Send = fn(&TcpMessageBus<MemoryStream>, &[u8]) -> Result<InternalSubscription, Error>;
    let cases: [(&str, Send); 2] = [
        ("request", |bus, message| bus.send_request(RequestId::nth(100), message)),
        // Orders already waited before registering; this row guards that.
        ("order", |bus, message| bus.send_order_request(OrderId::from(7), message)),
    ];

    for (name, send) in cases {
        const MARKER: &[u8] = b"request-across-reset";

        // Burst of 1, then one a second: the first send spends it, so the next waits ~1 s.
        let limiter = crate::RateLimiter::per_second(1);
        let (stream, bus) = rate_limited_bus(&limiter);
        bus.send_message(b"spends-the-burst").unwrap();
        let old_session = bus.session_generation();
        let burst_spent = limiter.reserved_until();

        let sent = std::thread::scope(|scope| {
            let sender = scope.spawn(|| send(&bus, MARKER));
            // Wait until the send has reserved its slot and is parked on the limiter, then reset
            // under it.
            let deadline = Instant::now() + Duration::from_secs(5);
            while limiter.reserved_until() == burst_spent {
                assert!(Instant::now() < deadline, "{name}: the send never reached the limiter");
                std::thread::yield_now();
            }
            bus.reset();
            sender.join().unwrap()
        });

        let subscription = sent.unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(subscription.session, old_session + 1, "{name}: subscription not in the new session");
        assert_eq!(count_frames(&stream.captured(), MARKER), 1, "{name}");
    }
}

/// The link state follows the transport: a dropped connection clears the
/// farms and counts the session (the same count as `session_generation`), and
/// the reconnect's socket opens before its handshake, so a 2110 and a farm
/// notice in that handshake land in the new session.
#[test]
fn link_state_follows_a_reconnect_and_its_handshake() -> Result<(), Error> {
    use crate::notices::{ConnectivityStatus, DataFarm, DataFarmKind, TwsLink};

    let (stream, bus) = make_bus();
    let notices = bus.connection.notice_broadcaster.subscribe();

    stream.push_inbound(error_frame(-1, 2104, "Market data farm connection is OK:usfarm"));
    stream.push_inbound(b"xx".to_vec());
    let mut handshake = helpers::handshake_frames(crate::server_versions::PROTOBUF_REST_MESSAGES_3, "EST", 5000);
    handshake.insert(
        1,
        error_frame(
            -1,
            2110,
            "Connectivity between Trader Workstation and server is broken. It will be restored automatically.",
        ),
    );
    handshake.insert(2, error_frame(-1, 2106, "HMDS data farm connection is OK:ushmds"));
    for frame in handshake {
        stream.push_inbound(frame);
    }

    bus.dispatch()?;
    let before = bus.link_state();
    bus.dispatch()?;
    while notices.recv_timeout(TICK).expect("no reconnect gap") != NoticeEvent::Gap(Gap::Reconnected) {}

    assert_eq!(before.farms.len(), 1, "{before:?}");
    assert_eq!(before.session, 0);
    let after = bus.link_state();
    assert!(matches!(after.tws, TwsLink::Lost { .. }), "{:?}", after.tws);
    assert_eq!(
        after.farms,
        vec![DataFarm {
            kind: DataFarmKind::HistoricalData,
            status: ConnectivityStatus::Ok,
            name: Some("ushmds".to_string()),
        }]
    );
    assert_eq!((after.session, bus.session_generation()), (1, 1));
    assert_eq!(bus.restored_outages(), RestoredOutages { socket: 2, count: 0 });
    Ok(())
}

#[test]
fn recovery_requests_refuse_replacement_socket() {
    let (stream, bus) = make_bus();
    let client = Client::stubbed(bus.clone(), crate::server_versions::PROTOBUF_REST_MESSAGES_3);
    let expected = client.restored_outages().socket;
    let requests = client.on_socket(expected);

    reconnect_for_recovery(&stream, &bus);
    let before = stream.captured();
    let results = [
        requests.open_orders().map(|_| ()),
        requests.all_open_orders().map(|_| ()),
        requests.completed_orders(crate::orders::ApiOnly::No).map(|_| ()),
        requests.executions(crate::orders::ExecutionFilter::default()).map(|_| ()),
    ];

    let current = client.restored_outages().socket;
    assert_eq!(before, stream.captured(), "recovery request reached the replacement socket");
    for result in results {
        assert_socket_replaced(result, expected, current);
    }
    let current = client.on_socket(current);
    assert!(matches!(current.open_orders(), Err(Error::TwsLinkLost)));
    assert_eq!(before, stream.captured());
}

#[test]
fn recovery_requests_match_plain_wire_bytes() {
    use crate::orders::{ApiOnly, ExecutionFilter};
    use crate::server_versions::PROTOBUF_REST_MESSAGES_3;

    let (plain_stream, plain_bus) = make_bus();
    let plain = Client::stubbed(plain_bus, PROTOBUF_REST_MESSAGES_3);
    let (scoped_stream, scoped_bus) = make_bus();
    let scoped = Client::stubbed(scoped_bus, PROTOBUF_REST_MESSAGES_3);
    let scoped = scoped.on_socket(scoped.restored_outages().socket);
    let filter = ExecutionFilter {
        client_id: Some(CLIENT_ID),
        ..ExecutionFilter::default()
    };

    let _open = plain.open_orders().unwrap();
    let _all = plain.all_open_orders().unwrap();
    let _completed = plain.completed_orders(ApiOnly::Yes).unwrap();
    let _executions = plain.executions(filter.clone()).unwrap();
    let _open = scoped.open_orders().unwrap();
    let _all = scoped.all_open_orders().unwrap();
    let _completed = scoped.completed_orders(ApiOnly::Yes).unwrap();
    let _executions = scoped.executions(filter).unwrap();

    assert_eq!(&plain_stream.captured()[..8], &[0, 0, 0, 4, 0, 0, 0, 205]);
    assert_eq!(plain_stream.captured(), scoped_stream.captured());
}

#[test]
fn recovery_execution_refuses_socket_replaced_while_throttled() {
    let limiter = crate::RateLimiter::per_second(1);
    let (stream, bus) = rate_limited_bus(&limiter);
    let client = Client::stubbed(bus.clone(), crate::server_versions::PROTOBUF_REST_MESSAGES_3);
    let expected = client.restored_outages().socket;
    let requests = client.on_socket(expected);
    bus.send_message(b"spends-the-burst").unwrap();
    let burst_spent = limiter.reserved_until();

    let (before, result) = std::thread::scope(|scope| {
        let send = scope.spawn(|| requests.executions(crate::orders::ExecutionFilter::default()).map(|_| ()));
        let deadline = Instant::now() + Duration::from_secs(5);
        while limiter.reserved_until() == burst_spent {
            assert!(Instant::now() < deadline, "the send never reached the limiter");
            std::thread::yield_now();
        }
        reconnect_for_recovery(&stream, &bus);
        (stream.captured(), send.join().unwrap())
    });

    assert_eq!(before, stream.captured(), "queued execution request reached the replacement socket");
    assert_socket_replaced(result, expected, client.restored_outages().socket);
}

/// A shared request reads its session before the throttle, so the reset behind the replaced
/// socket also fails the session compare; the socket check runs first.
#[test]
fn recovery_open_orders_refuses_socket_replaced_while_throttled() {
    let limiter = crate::RateLimiter::per_second(1);
    let (stream, bus) = rate_limited_bus(&limiter);
    let client = Client::stubbed(bus.clone(), crate::server_versions::PROTOBUF_REST_MESSAGES_3);
    let expected = client.restored_outages().socket;
    let requests = client.on_socket(expected);
    bus.send_message(b"spends-the-burst").unwrap();
    let burst_spent = limiter.reserved_until();

    let (before, result) = std::thread::scope(|scope| {
        let send = scope.spawn(|| requests.open_orders().map(|_| ()));
        let deadline = Instant::now() + Duration::from_secs(5);
        while limiter.reserved_until() == burst_spent {
            assert!(Instant::now() < deadline, "the send never reached the limiter");
            std::thread::yield_now();
        }
        reconnect_for_recovery(&stream, &bus);
        (stream.captured(), send.join().unwrap())
    });

    assert_eq!(before, stream.captured(), "queued open-orders request reached the replacement socket");
    assert_socket_replaced(result, expected, client.restored_outages().socket);
}

/// An `on_socket` refusal on a replaced socket: unsent, and not a wait-and-resend error.
fn assert_socket_replaced(result: Result<(), Error>, expected: u64, current: u64) {
    assert_ne!(expected, current);
    match result {
        Err(error @ Error::SocketReplaced { expected: e, current: c }) => {
            assert_eq!((e, c), (expected, current));
            assert!(error.is_unsent());
            assert!(!error.is_connection_lost(), "resending on the same handle cannot succeed");
        }
        other => panic!("expected SocketReplaced, got {other:?}"),
    }
}

fn reconnect_for_recovery(stream: &MemoryStream, bus: &TcpMessageBus<MemoryStream>) {
    stream.push_inbound(b"xx".to_vec());
    let mut handshake = helpers::handshake_frames(crate::server_versions::PROTOBUF_REST_MESSAGES_3, "EST", 5000);
    handshake.insert(1, error_frame(-1, 2110, "Connectivity between TWS and IB is broken."));
    for frame in handshake {
        stream.push_inbound(frame);
    }
    bus.dispatch().unwrap();
}
