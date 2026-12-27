//! Test utilities shared across all modules for testing

#[cfg(test)]
#[allow(dead_code)] // These utilities will be used by other modules
pub mod helpers {
    use crate::stubs::MessageBusStub;
    use crate::{server_versions, Client};
    use std::sync::Arc;

    /// Creates a test client with an empty message bus
    pub fn create_test_client() -> (Client, Arc<MessageBusStub>) {
        create_test_client_with_version(server_versions::SIZE_RULES)
    }

    /// Creates a test client with a specific server version
    pub fn create_test_client_with_version(server_version: i32) -> (Client, Arc<MessageBusStub>) {
        let message_bus = Arc::new(MessageBusStub::default());
        let client = Client::stubbed(message_bus.clone(), server_version);
        (client, message_bus)
    }

    /// Creates a test client backed by [`MessageBusStub::with_ordered_responses`].
    /// Pairs with [`proto_response`] for proto-framed fixtures.
    pub fn create_test_client_with_ordered_proto_responses(responses: Vec<crate::messages::ResponseMessage>) -> (Client, Arc<MessageBusStub>) {
        let message_bus = Arc::new(MessageBusStub::with_ordered_responses(responses));
        let client = Client::stubbed(message_bus.clone(), server_versions::SIZE_RULES);
        (client, message_bus)
    }

    /// Creates a test client backed by [`MessageBusStub::with_responses_per_request`].
    pub fn create_test_client_with_responses_per_request(responses: Vec<Vec<crate::messages::ResponseMessage>>) -> (Client, Arc<MessageBusStub>) {
        let message_bus = Arc::new(MessageBusStub::with_responses_per_request(responses));
        let client = Client::stubbed(message_bus.clone(), server_versions::SIZE_RULES);
        (client, message_bus)
    }

    #[cfg(feature = "sync")]
    pub fn create_blocking_test_client() -> (crate::client::blocking::Client, Arc<MessageBusStub>) {
        create_blocking_test_client_with_version(server_versions::SIZE_RULES)
    }

    #[cfg(feature = "sync")]
    pub fn create_blocking_test_client_with_version(server_version: i32) -> (crate::client::blocking::Client, Arc<MessageBusStub>) {
        let message_bus = Arc::new(MessageBusStub::default());
        let client = crate::client::blocking::Client::stubbed(message_bus.clone(), server_version);
        (client, message_bus)
    }

    /// Sync sibling of [`create_test_client_with_ordered_proto_responses`].
    #[cfg(feature = "sync")]
    pub fn create_blocking_test_client_with_ordered_proto_responses(
        responses: Vec<crate::messages::ResponseMessage>,
    ) -> (crate::client::blocking::Client, Arc<MessageBusStub>) {
        let message_bus = Arc::new(MessageBusStub::with_ordered_responses(responses));
        let client = crate::client::blocking::Client::stubbed(message_bus.clone(), server_versions::SIZE_RULES);
        (client, message_bus)
    }

    /// Sync sibling of [`create_test_client_with_responses_per_request`].
    #[cfg(feature = "sync")]
    pub fn create_blocking_test_client_with_responses_per_request(
        responses: Vec<Vec<crate::messages::ResponseMessage>>,
    ) -> (crate::client::blocking::Client, Arc<MessageBusStub>) {
        let message_bus = Arc::new(MessageBusStub::with_responses_per_request(responses));
        let client = crate::client::blocking::Client::stubbed(message_bus.clone(), server_versions::SIZE_RULES);
        (client, message_bus)
    }

    /// Asserts that the nth request message has the expected protobuf message ID
    pub fn assert_request_msg_id(message_bus: &MessageBusStub, index: usize, expected: crate::messages::OutgoingMessages) {
        let request_messages = message_bus.request_messages.read().unwrap();
        assert!(
            request_messages.len() > index,
            "Expected at least {} request messages, got {}",
            index + 1,
            request_messages.len()
        );
        assert_proto_msg_id(&request_messages[index], expected);
    }

    /// Gets request message count from the message bus
    pub fn request_message_count(message_bus: &MessageBusStub) -> usize {
        message_bus.request_messages.read().unwrap().len()
    }

    /// Decodes a protobuf request message (skips the msg_id header)
    pub fn decode_request_proto<T: prost::Message + Default>(message_bus: &MessageBusStub, index: usize) -> T {
        let request_messages = message_bus.request_messages.read().unwrap();
        T::decode(&request_messages[index][crate::messages::MESSAGE_ID_LEN..]).unwrap()
    }

    /// Asserts that the nth request matches the expected message id AND decodes to `expected`.
    /// Strict counterpart to `assert_request_msg_id`, which only checks the 4-byte header.
    pub fn assert_request_proto<T>(message_bus: &MessageBusStub, index: usize, expected_msg_id: crate::messages::OutgoingMessages, expected: &T)
    where
        T: prost::Message + Default + PartialEq + std::fmt::Debug,
    {
        assert_request_msg_id(message_bus, index, expected_msg_id);
        let actual: T = decode_request_proto(message_bus, index);
        assert_eq!(&actual, expected, "request {index} body mismatch");
    }

    /// Builder-aware variant of [`assert_request_proto`]: pulls the expected message id and
    /// proto body from the builder's `RequestEncoder` impl, so tests don't repeat the msg id.
    pub fn assert_request<B: crate::testdata::builders::RequestEncoder>(message_bus: &MessageBusStub, index: usize, expected: &B) {
        assert_request_proto(message_bus, index, B::MSG_ID, &expected.to_proto());
    }

    /// Asserts that the nth request is exactly `expected`, for requests not sent as protobuf.
    pub fn assert_request_bytes(message_bus: &MessageBusStub, index: usize, expected: &[u8]) {
        let request_messages = message_bus.request_messages.read().unwrap();
        assert!(
            request_messages.len() > index,
            "Expected at least {} request messages, got {}",
            index + 1,
            request_messages.len()
        );
        assert_eq!(request_messages[index], expected, "request {index} mismatch");
    }

    /// Build a text-format `ResponseMessage` for use with
    /// [`MessageBusStub::with_ordered_responses`]. Accepts pipe-delimited or
    /// raw NUL-delimited literals.
    pub fn text_response(s: impl Into<String>) -> crate::messages::ResponseMessage {
        crate::messages::ResponseMessage::from(&s.into().replace('|', "\0"))
    }

    /// Build a proto-framed `ResponseMessage` for use with
    /// [`MessageBusStub::with_ordered_responses`]. Pairs with
    /// `Builder::encode_proto()`.
    pub fn proto_response(msg_type: crate::messages::IncomingMessages, bytes: Vec<u8>) -> crate::messages::ResponseMessage {
        crate::messages::ResponseMessage::from_protobuf(msg_type as i32, bytes)
    }

    /// Build a proto-framed wire payload (4-byte BE `msg_id + PROTOBUF_MSG_ID`
    /// followed by `proto.encode_to_vec()`). For `MemoryStream::push_inbound`
    /// and `spawn_handshake_listener` fixtures that need raw bytes, not a
    /// parsed `ResponseMessage`.
    pub fn binary_proto<M: prost::Message>(msg_id: i32, proto: &M) -> Vec<u8> {
        crate::messages::encode_protobuf_message(msg_id, &proto.encode_to_vec())
    }

    /// A message id that maps to no [`IncomingMessages`](crate::messages::IncomingMessages)
    /// variant — what a mis-framed read produces once the length prefix has
    /// slipped. Assertions on the resulting diagnostic name this value, so it
    /// lives here rather than being spelled at each site.
    pub const UNKNOWN_MESSAGE_ID: i32 = 9799;

    /// Proto-framed wire payload whose message id maps to no known kind, for
    /// driving the unroutable-frame reporting. Payload is filler — nothing
    /// decodes it, because nothing can route it.
    pub fn unknown_message_frame() -> Vec<u8> {
        crate::messages::encode_protobuf_message(UNKNOWN_MESSAGE_ID, &[0x08, 0x64])
    }

    /// `NextValidId` proto-framed handshake frame.
    pub fn next_valid_id_frame(order_id: i32) -> Vec<u8> {
        use crate::testdata::builders::{orders::next_valid_id, ResponseProtoEncoder};
        binary_proto(
            crate::messages::IncomingMessages::NextValidId as i32,
            &next_valid_id().order_id(order_id).to_proto(),
        )
    }

    /// `ManagedAccounts` proto-framed handshake frame.
    pub fn managed_accounts_frame(accounts: &str) -> Vec<u8> {
        binary_proto(
            crate::messages::IncomingMessages::ManagedAccounts as i32,
            &crate::proto::ManagedAccounts {
                accounts_list: Some(accounts.to_string()),
            },
        )
    }

    /// Build a `proto::ErrorMessage` envelope with `error_time` and
    /// `advanced_order_reject_json` defaulted (set those fields on the returned
    /// struct when a test needs them). `None` for `request_id` / `code`
    /// expresses a request-less / code-less frame — the fields are optional on
    /// the wire and IB Gateway omits both on informational notices.
    pub fn error_envelope(request_id: Option<i32>, code: Option<i32>, msg: impl Into<String>) -> crate::proto::ErrorMessage {
        crate::proto::ErrorMessage {
            id: request_id,
            error_time: None,
            error_code: code,
            error_msg: Some(msg.into()),
            advanced_order_reject_json: None,
        }
    }

    /// Proto-framed `Error` [`ResponseMessage`](crate::messages::ResponseMessage)
    /// for `MessageBusStub::with_ordered_responses` fixtures.
    pub fn proto_error_response(request_id: i32, code: i32, msg: impl Into<String>) -> crate::messages::ResponseMessage {
        proto_response(
            crate::messages::IncomingMessages::Error,
            prost::Message::encode_to_vec(&error_envelope(Some(request_id), Some(code), msg)),
        )
    }

    /// Proto-framed `Error` wire payload (`[4-byte BE msg_id][proto bytes]`)
    /// for `MemoryStream::push_inbound` / `spawn_handshake_listener` fixtures.
    pub fn error_frame(request_id: i32, code: i32, msg: impl Into<String>) -> Vec<u8> {
        binary_proto(
            crate::messages::IncomingMessages::Error as i32,
            &error_envelope(Some(request_id), Some(code), msg),
        )
    }

    /// Binary-text wire payload: `[4-byte BE msg_id][payload]`. `payload` is
    /// passed through verbatim — NUL-delimit the fields yourself, or use
    /// [`body`] for the pipe-delimited shorthand.
    pub fn binary_text(msg_id: i32, payload: &str) -> Vec<u8> {
        let mut data = Vec::with_capacity(4 + payload.len());
        data.extend_from_slice(&msg_id.to_be_bytes());
        data.extend_from_slice(payload.as_bytes());
        data
    }

    /// Build a binary-text-payload response body from a pipe-delimited test input.
    /// `"msg_id|f1|f2|..."` → `[4-byte BE msg_id][f1\0f2\0...]`. Pipes are
    /// stand-ins for NULs so test inputs stay readable. For `Error` frames,
    /// use [`error_frame`] — they ship as protobuf post-floor-213 and the
    /// binary-text-payload path defaults to an empty Notice.
    pub fn body(text: &str) -> Vec<u8> {
        let fields: Vec<&str> = text.split_terminator('|').collect();
        let msg_id: i32 = fields[0].parse().expect("body() fixture must start with a numeric msg_id");
        debug_assert_ne!(
            msg_id,
            crate::messages::IncomingMessages::Error as i32,
            "Error frames must use error_frame() — protobuf-framed since PR-D1"
        );
        let payload: String = fields[1..].iter().map(|f| format!("{f}\0")).collect();
        binary_text(msg_id, &payload)
    }

    /// Raw-text handshake response frame: `"<sv>\0<connection-time>\0"`.
    /// For tests that interleave extra frames into the handshake; otherwise
    /// use [`handshake_frames`].
    pub fn handshake_response_frame(server_version: i32, zone: &str) -> Vec<u8> {
        format!("{server_version}\020240120 12:00:00 {zone}\0").into_bytes()
    }

    /// Connect-time frames a server sends: [`handshake_response_frame`], then
    /// `NextValidId` and `ManagedAccounts` (for [`TEST_ACCOUNT`]).
    pub fn handshake_frames(server_version: i32, zone: &str, next_order_id: i32) -> Vec<Vec<u8>> {
        vec![
            handshake_response_frame(server_version, zone),
            next_valid_id_frame(next_order_id),
            managed_accounts_frame(TEST_ACCOUNT),
        ]
    }

    /// Assert `err` is the startup-stall timeout: `Error::Io` of kind `TimedOut`.
    pub fn assert_startup_stall(err: &crate::Error) {
        match err {
            crate::Error::Io(io_err) => assert_eq!(io_err.kind(), std::io::ErrorKind::TimedOut, "unexpected error: {err:?}"),
            other => panic!("expected Error::Io(TimedOut), got {other:?}"),
        }
    }

    /// Message text of the farm-OK informational notice (code 2104).
    pub const FARM_OK_MSG: &str = "Market data farm connection is OK:usfarm";

    /// Farm-OK notice frame scoped to `RequestId::nth(42)`.
    pub fn farm_ok_frame_42() -> Vec<u8> {
        error_frame(crate::client::ids::RequestId::nth(42).raw(), 2104, FARM_OK_MSG)
    }

    /// Farm-OK notice frame with no request id (`-1`), i.e. unrouted.
    pub fn farm_ok_frame_unrouted() -> Vec<u8> {
        error_frame(-1, 2104, FARM_OK_MSG)
    }

    /// TWS's 10299 text for a crypto `TRADES` bar request (live 2026-11-24).
    pub const WHAT_TO_SHOW_SUBSTITUTED_MESSAGE: &str = "Expected what to show is AGGTRADES, please use that instead of TRADES.";

    /// What TWS sends for a crypto `TRADES` bar request (live 2026-11-24): 10299 naming
    /// `AGGTRADES`, then that series' bars and the end marker, all on `request_id`.
    pub fn substituted_bar_frames(request_id: i32) -> Vec<Vec<u8>> {
        use crate::messages::IncomingMessages;
        use crate::testdata::builders::market_data::{historical_data_bar, historical_data_end_response, historical_data_response};
        use crate::testdata::builders::ResponseProtoEncoder;

        let mut bars = historical_data_response().bar(historical_data_bar(1_678_886_400).ohlc(185.5, 186.0, 185.25, 185.75));
        bars.request_id = request_id;
        let mut end = historical_data_end_response();
        end.request_id = request_id;
        vec![
            error_frame(request_id, 10299, WHAT_TO_SHOW_SUBSTITUTED_MESSAGE),
            binary_proto(IncomingMessages::HistoricalData as i32, &bars.to_proto()),
            binary_proto(IncomingMessages::HistoricalDataEnd as i32, &end.to_proto()),
        ]
    }

    /// Proto-framed ExecutionData frame. `request_id` is at proto tag 1; the
    /// dispatcher's `order_id` / `execution_id` accessors read the nested
    /// `execution.{order_id, exec_id}` sub-message via `ExecutionDetailsMinimal`.
    pub fn execution_data_frame(client_id: i32, request_id: i32, order_id: i32, execution_id: &str) -> Vec<u8> {
        use crate::testdata::builders::ResponseProtoEncoder;
        let response = crate::testdata::builders::orders::execution_data()
            .client_id(client_id)
            .request_id(request_id)
            .order_id(order_id)
            .execution_id(execution_id);
        binary_proto(crate::messages::IncomingMessages::ExecutionData as i32, &response.to_proto())
    }

    /// Proto-framed OrderStatus frame for `client_id`'s order; `order_id` is at proto tag 1.
    pub fn order_status_frame(client_id: i32, order_id: i32, status: crate::orders::OrderStatusKind) -> Vec<u8> {
        use crate::testdata::builders::ResponseProtoEncoder;
        let response = crate::testdata::builders::orders::order_status()
            .client_id(client_id)
            .order_id(order_id)
            .status(status);
        binary_proto(crate::messages::IncomingMessages::OrderStatus as i32, &response.to_proto())
    }

    /// [`proto_response`] for an OrderStatus builder.
    pub fn order_status_response(status: crate::testdata::builders::orders::OrderStatusResponse) -> crate::messages::ResponseMessage {
        use crate::testdata::builders::ResponseProtoEncoder;
        proto_response(crate::messages::IncomingMessages::OrderStatus, status.encode_proto())
    }

    /// Stub [`StreamDecoder`](crate::subscriptions::StreamDecoder) that
    /// accepts `HistogramData` and decodes every frame to a unit value. For
    /// tests that care about routing/notices, not payloads.
    #[derive(Debug)]
    pub struct NoticeTestData;

    impl crate::subscriptions::StreamDecoder<NoticeTestData> for NoticeTestData {
        const RESPONSE_MESSAGE_IDS: &'static [crate::messages::IncomingMessages] = &[crate::messages::IncomingMessages::HistogramData];

        fn decode(_context: &crate::subscriptions::DecoderContext, _msg: &crate::messages::ResponseMessage) -> Result<NoticeTestData, crate::Error> {
            Ok(NoticeTestData)
        }
    }

    /// [`NoticeSink`](crate::transport::common::NoticeSink) that captures
    /// every delivered event.
    #[derive(Default)]
    pub struct CapturingSink {
        events: std::sync::Mutex<Vec<crate::notices::NoticeEvent>>,
    }

    impl CapturingSink {
        /// Snapshot of every event delivered so far.
        pub fn events(&self) -> Vec<crate::notices::NoticeEvent> {
            self.events.lock().unwrap().clone()
        }
        /// Most recently delivered event, if any.
        pub fn last(&self) -> Option<crate::notices::NoticeEvent> {
            self.events.lock().unwrap().last().cloned()
        }
        /// The most recent event's notice; `None` when nothing was delivered.
        /// Panics when the most recent event is not a notice.
        pub fn last_notice(&self) -> Option<crate::messages::Notice> {
            self.last().map(crate::notices::NoticeEvent::expect_notice)
        }
        /// Number of events delivered so far.
        pub fn count(&self) -> usize {
            self.events.lock().unwrap().len()
        }
    }

    impl crate::transport::common::NoticeSink for CapturingSink {
        fn deliver(&self, event: crate::notices::NoticeEvent) {
            self.events.lock().unwrap().push(event);
        }
    }

    /// A request-less IB notice for tests (no error_time / advanced-reject
    /// payload). Field-for-field [`Notice::synthesized`](crate::messages::Notice::synthesized);
    /// named separately so TWS-code tests don't read as client-sentinel tests.
    pub fn test_notice(code: i32, message: impl Into<String>) -> crate::messages::Notice {
        crate::messages::Notice::synthesized(code, message.into())
    }

    /// Common test constants that can be used across modules
    pub mod constants {
        /// Test account identifiers
        pub const TEST_ACCOUNT: &str = "DU1234567";
        pub const TEST_ACCOUNT_2: &str = "DU7654321";
        pub const TEST_ACCOUNT_3: &str = "DU9876543";

        /// Test model codes
        pub const TEST_MODEL_CODE: &str = "TARGET2024";
        pub const TEST_MODEL_CODE_2: &str = "GROWTH2024";

        /// Test contract IDs
        pub const TEST_CONTRACT_ID: i32 = 1001;
        pub const TEST_CONTRACT_ID_2: i32 = 2002;

        /// Test order IDs
        pub const TEST_ORDER_ID: i32 = 5001;
        pub const TEST_ORDER_ID_2: i32 = 5002;

        /// Test ticker IDs
        pub const TEST_TICKER_ID: i32 = 100;
        pub const TEST_TICKER_ID_2: i32 = 200;

        /// First request_id assigned by `Client::mint_request_id()`: the
        /// request-range floor (`client::ids::REQUEST_ID_FLOOR`).
        pub const TEST_REQ_ID_FIRST: i32 = crate::client::ids::REQUEST_ID_FLOOR;

        /// Order-id seed of `Client::stubbed`; any value below the request-id
        /// floor works.
        pub const TEST_ORDER_ID_SEED: i32 = 9000;
    }

    /// Re-export constants at module level for easier access
    pub use constants::*;

    /// The raw msg_id header of an encoded message, `None` if too short to hold one.
    fn wire_msg_id(bytes: &[u8]) -> Option<i32> {
        bytes
            .split_first_chunk::<{ crate::messages::MESSAGE_ID_LEN }>()
            .map(|(header, _)| i32::from_be_bytes(*header))
    }

    /// Asserts the msg_id header of a protobuf-encoded message matches the expected OutgoingMessages variant + `PROTOBUF_MSG_ID` offset.
    pub fn assert_proto_msg_id(bytes: &[u8], expected: crate::messages::OutgoingMessages) {
        assert_eq!(wire_msg_id(bytes), Some(expected as i32 + crate::messages::PROTOBUF_MSG_ID));
    }

    /// The payloads of the length-prefixed frames a `MemoryStream` captured, in write order.
    pub fn captured_frames(captured: &[u8]) -> Vec<&[u8]> {
        let mut rest = captured;
        let mut frames = Vec::new();
        while rest.len() >= 4 {
            let len = u32::from_be_bytes([rest[0], rest[1], rest[2], rest[3]]) as usize;
            let (frame, tail) = rest[4..].split_at(len);
            frames.push(frame);
            rest = tail;
        }
        frames
    }

    /// Counts how many messages in `messages` carry the given protobuf message id (variant + `PROTOBUF_MSG_ID` offset).
    pub fn count_proto_msgs(messages: &[Vec<u8>], expected: crate::messages::OutgoingMessages) -> usize {
        let target = Some(expected as i32 + crate::messages::PROTOBUF_MSG_ID);
        messages.iter().filter(|m| wire_msg_id(m) == target).count()
    }

    /// Builds an `Error::Notice` carrying a synthesized [`Notice`](crate::messages::Notice)
    /// — no wire timestamp, no advanced-order-reject JSON. Test-only sugar for the
    /// `Error::Notice(Notice::synthesized(code, msg))` shape used by Result-path tests
    /// (production code never builds these; the wire path goes through
    /// `From<ResponseMessage> for Error`).
    pub fn tws_error_notice(code: i32, message: impl Into<String>) -> crate::Error {
        crate::Error::Notice(crate::messages::Notice::synthesized(code, message.into()))
    }

    /// Asserts that `err` is `Error::Notice(notice)` where `notice.code == expected_code`
    /// and `notice.message` contains `expected_substring`.
    pub fn assert_tws_error_message(err: crate::Error, expected_code: i32, expected_substring: &str) {
        match err {
            crate::Error::Notice(notice) => {
                assert_eq!(notice.code, expected_code, "wrong error code");
                assert!(
                    notice.message.contains(expected_substring),
                    "error message {:?} does not contain {expected_substring:?}",
                    notice.message
                );
            }
            other => panic!("expected Error::Notice(code={expected_code}), got {other:?}"),
        }
    }

    /// Asserts that a decoder rejected a malformed decimal wire field, naming the
    /// offending value in the error.
    ///
    /// Used by the per-decoder "is this field wired to `parse_optional_decimal`"
    /// tests. The helper's own semantics are covered exhaustively in
    /// `src/proto/decoders_tests.rs`; these call sites only prove the wiring, so
    /// they all want this one assertion rather than their own `matches!`.
    pub fn assert_decimal_parse_error<T: std::fmt::Debug>(result: Result<T, crate::Error>, offending_value: &str) {
        match result {
            Err(crate::Error::Parse { value, reason: msg, .. }) => {
                assert_eq!(value, offending_value, "error should carry the offending wire value");
                assert!(msg.contains("invalid decimal wire value"), "unexpected message: {msg}");
            }
            other => panic!("expected Error::Parse for {offending_value:?}, got {other:?}"),
        }
    }

    /// Asserts that a decoder failed on an absent required field, via
    /// `proto::decoders::required`: `Error::Parse` naming the field and the
    /// message that should have carried it.
    pub fn assert_missing_field<T: std::fmt::Debug>(result: Result<T, crate::Error>, field: &str, message: &str) {
        match result {
            Err(crate::Error::Parse { field: name, reason, .. }) => {
                assert_eq!(name, Some(field));
                assert_eq!(reason, format!("missing in {message}"));
            }
            other => panic!("expected Error::Parse for a missing {field} in {message}, got {other:?}"),
        }
    }

    /// Asserts that a proto-only decoder rejects a text-framed frame of the type
    /// it handles, with [`Error::UnexpectedWireFormat`](crate::Error::UnexpectedWireFormat).
    ///
    /// One assertion for every `*_rejects_text_framing` test. The 22 of them
    /// spelled it four ways (`expect_err` + `matches!`, `unwrap_err` + `matches!`,
    /// a `match` with `panic!`, and three different panic messages), which is why
    /// #731's rename of a single variant produced ~600 test-side lines.
    ///
    /// `expected` is checked against the frame's own leading discriminant before
    /// the decoder runs. That is not ceremony: `require_proto` fails on framing
    /// without reading the type, so a fixture naming the wrong message id passes
    /// the assertion anyway — #738 found exactly that in four fixtures (`87` for
    /// `MarketRule`, which is 93; a literal `"newsProviders"` that parses as no
    /// discriminant at all). A fixture field no assertion depends on will be
    /// wrong eventually.
    pub fn assert_rejects_text_framing<T: std::fmt::Debug>(
        expected: crate::messages::IncomingMessages,
        text_frame: &str,
        decode: impl FnOnce(&crate::messages::ResponseMessage) -> Result<T, crate::Error>,
    ) {
        let message = crate::messages::ResponseMessage::from(text_frame);
        assert_eq!(
            message.message_type(),
            expected,
            "fixture is framed as the wrong message type; the decoder never reads it"
        );

        match decode(&message) {
            Err(crate::Error::UnexpectedWireFormat(_)) => {}
            other => panic!("expected Error::UnexpectedWireFormat for a text-framed {expected:?}, got {other:?}"),
        }
    }

    /// Poll `condition` until it holds, failing rather than hanging.
    pub fn wait_for(label: &str, condition: impl Fn() -> bool) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !condition() {
            assert!(std::time::Instant::now() < deadline, "timed out waiting for {label}");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// [`wait_for`] for async tests: sleeps on the runtime, not the thread.
    #[cfg(feature = "async")]
    pub async fn wait_for_async(label: &str, condition: impl Fn() -> bool) {
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while !condition() {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("timed out waiting for {label}"));
    }
}

/// Generic round-trip / reject-unknown helpers for typed wire enums built with `impl_wire_enum!`.
#[cfg(test)]
#[allow(dead_code)] // Consumers grow as the typed-status sweep lands.
pub mod wire_enum {
    /// Assert `Display`, `FromStr`, `ToField` and serde agree on a hand-written
    /// `(variant, wire)` table. One helper covers every trait impl generated
    /// by `impl_wire_enum!` — independent verification (the table is not
    /// derived from `as_str()`, so a typo in either direction surfaces).
    /// Serde is the bare wire string both ways.
    pub fn check_wire_enum_round_trip<T>(table: &[(T, &'static str)])
    where
        T: std::fmt::Display + std::fmt::Debug + PartialEq + std::str::FromStr + crate::ToField + serde::Serialize + serde::de::DeserializeOwned,
        T::Err: std::fmt::Debug,
    {
        for (variant, wire) in table {
            assert_eq!(variant.to_string(), *wire, "Display for {variant:?}");
            assert_eq!(&T::from_str(wire).unwrap(), variant, "FromStr({wire})");
            assert_eq!(variant.to_field(), *wire, "ToField for {variant:?}");
            check_serde_form(variant, serde_json::json!(wire));
        }
    }

    /// `impl_wire_enum!(.., integer { .. })`: the text form through `FromStr` / `ToField`, serde
    /// as the bare code, and `unlisted` rejected by Deserialize.
    pub fn check_integer_wire_enum<T>(table: &[(T, i32)], unlisted: i32)
    where
        T: std::fmt::Debug + PartialEq + std::str::FromStr<Err = crate::Error> + crate::ToField + serde::Serialize + serde::de::DeserializeOwned,
    {
        for (variant, code) in table {
            assert_eq!(variant.to_field(), code.to_string(), "ToField for {variant:?}");
            assert_eq!(&code.to_string().parse::<T>().unwrap(), variant, "FromStr({code})");
            check_serde_form(variant, serde_json::json!(code));
        }
        assert!(serde_json::from_value::<T>(serde_json::json!(unlisted)).is_err(), "code {unlisted}");
    }

    /// Assert `value` serializes as exactly `json` and deserializes back to itself.
    pub fn check_serde_form<T>(value: &T, json: serde_json::Value)
    where
        T: std::fmt::Debug + PartialEq + serde::Serialize + serde::de::DeserializeOwned,
    {
        assert_eq!(serde_json::to_value(value).unwrap(), json, "serialize {value:?}");
        assert_eq!(&serde_json::from_value::<T>(json.clone()).unwrap(), value, "deserialize {json}");
    }

    /// Assert every input string in `unknowns` produces `Err(Error::Parse { .. })`.
    pub fn check_wire_enum_rejects_unknown<T>(unknowns: &[&str])
    where
        T: std::str::FromStr<Err = crate::Error> + std::fmt::Debug,
    {
        for &s in unknowns {
            let err = T::from_str(s);
            assert!(
                matches!(err, Err(crate::Error::Parse { .. })),
                "expected Parse error for {s:?}, got {err:?}",
            );
        }
    }

    /// Codes probed for the completeness half of [`check_wire_code_round_trip`].
    /// Wide enough to cover any code IB would plausibly add to one of these
    /// enums — the largest sequential code in use is `TriggerMethod::Midpoint`
    /// at 8; `AdjustableTrailingUnit::Percent` (100) is a sparse code its test's
    /// table covers — and the negative end guards a `From<i32>` that reaches
    /// for `.abs()` or `as u32`.
    const PROBE_CODES: std::ops::RangeInclusive<i32> = -8..=64;

    /// Assert `From<i32>` and `From<T> for i32` agree on a hand-written
    /// `(variant, code)` table for an integer-coded wire enum,
    /// **and that the table lists every code the enum models**.
    ///
    /// The completeness half is what the `_every_wire_code` in the callers'
    /// names claims, and the reason this takes `unknown`: `From<i32>` is total,
    /// so every code outside the table has to land on `unknown(code)`. A
    /// variant added without a table row is modeled, so the probe finds it —
    /// the gap `all_tifs_covers_every_variant` closes for the string enums
    /// (docs/rules/wire/enum-typing.md).
    ///
    /// Listing `Unknown(code)` rows in the table is still useful — only those
    /// exercise `Into<i32>` on the payload variant — and costs
    /// nothing: a listed code is skipped by the probe that would re-derive it.
    ///
    /// Serde is the bare code both ways, for every table row.
    pub fn check_wire_code_round_trip<T>(table: &[(T, i32)], unknown: fn(i32) -> T)
    where
        T: From<i32> + Into<i32> + Copy + PartialEq + std::fmt::Debug + serde::Serialize + serde::de::DeserializeOwned,
    {
        for &(variant, code) in table {
            assert_eq!(T::from(code), variant, "From({code})");
            assert_eq!(variant.into(), code, "i32::from({variant:?})");
            check_serde_form(&variant, serde_json::json!(code));
        }

        for code in PROBE_CODES {
            if table.iter().any(|&(_, listed)| listed == code) {
                continue;
            }
            assert_eq!(
                T::from(code),
                unknown(code),
                "code {code} is modeled by a variant the table does not list"
            );
        }
    }
}

/// Walking the crate's own source, for the gates that check a hand-listed roster
/// against the tree.
#[cfg(test)]
pub mod source_scan {
    use std::path::Path;

    /// Hand every production `.rs` file under `src/` to `visit` as
    /// `(path, contents)`.
    ///
    /// **What counts as production source is defined here and nowhere else.**
    /// `tests.rs` and `*_tests.rs` are skipped: they hold test-only decoders and
    /// fixtures that exist to exercise the drivers, not to decode a wire
    /// message, and a roster gate that counted them would report failures no
    /// production change could fix. `response_message_ids_tests` is the one gate
    /// that depends on this definition, since #749 replaced the other — the
    /// one-shot pairing roster — with a trait the compiler enumerates.
    ///
    /// Takes a visitor rather than returning a `Vec` so a caller looking for
    /// several things reads each file once.
    pub fn visit_production_sources(visit: &mut impl FnMut(&Path, &str)) {
        visit_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), visit);
    }

    fn visit_dir(dir: &Path, visit: &mut impl FnMut(&Path, &str)) {
        let entries = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("read_dir {}: {e}", dir.display()));

        for entry in entries.flatten() {
            let path = entry.path();
            // `file_type()` reuses what `readdir` already returned; `is_dir()`
            // would re-`stat` every entry.
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                visit_dir(&path, visit);
                continue;
            }

            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            if !name.ends_with(".rs") || name == "tests.rs" || name.ends_with("_tests.rs") {
                continue;
            }

            let contents = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
            visit(&path, &contents);
        }
    }
}

/// The evidence column of the state machine tables, and their mirror in
/// `docs/state-machines.md`.
pub mod spec_evidence {
    /// Prefix of a row resting on an assumption; the probe after it must be
    /// listed in `docs/block-issues.md`.
    pub const ASSUMED: &str = "ASSUMED: ";
    /// Prefix of a row whose event the library itself produces, with the reason
    /// for its outcome; it makes no claim about TWS.
    pub const LIBRARY: &str = "LIBRARY: ";

    const BLOCK_ISSUES: &str = include_str!("../../docs/block-issues.md");
    const STATE_MACHINES: &str = include_str!("../../docs/state-machines.md");

    fn wire_facts(file: &str) -> &'static str {
        match file {
            "protocol.md" => include_str!("../../docs/wire-facts/protocol.md"),
            "market-data.md" => include_str!("../../docs/wire-facts/market-data.md"),
            "orders.md" => include_str!("../../docs/wire-facts/orders.md"),
            "accounts.md" => include_str!("../../docs/wire-facts/accounts.md"),
            other => panic!("add docs/wire-facts/{other} to spec_evidence::wire_facts"),
        }
    }

    /// The GitHub anchor of a Markdown heading.
    pub fn anchor(heading: &str) -> String {
        heading
            .to_lowercase()
            .chars()
            .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
            .map(|c| if c == ' ' { '-' } else { c })
            .collect()
    }

    /// The `### ` heading of `text` whose GitHub anchor is `wanted`.
    fn heading(text: &'static str, wanted: &str) -> Option<&'static str> {
        text.lines()
            .filter_map(|line| line.strip_prefix("### "))
            .find(|heading| anchor(heading) == wanted)
    }

    /// Panics unless `evidence` is not empty and each item is a heading anchor
    /// in `docs/wire-facts` (`file.md#anchor`), an [`ASSUMED`] probe that is a
    /// heading in `docs/block-issues.md`, or a [`LIBRARY`] reason.
    pub fn check(row: &str, evidence: &[&str]) {
        assert!(!evidence.is_empty(), "{row}: no evidence");
        for item in evidence {
            if let Some(probe) = item.strip_prefix(ASSUMED) {
                assert!(
                    heading(BLOCK_ISSUES, &anchor(probe)).is_some(),
                    "{row}: docs/block-issues.md has no heading for the probe \"{probe}\""
                );
            } else if item.strip_prefix(LIBRARY).is_some_and(|reason| !reason.is_empty()) {
            } else {
                let (file, wanted) = item
                    .split_once('#')
                    .unwrap_or_else(|| panic!("{row}: evidence {item:?} is not file.md#anchor"));
                assert!(
                    heading(wire_facts(file), wanted).is_some(),
                    "{row}: no heading in docs/wire-facts/{file} has the anchor #{wanted}"
                );
            }
        }
    }

    /// Panics unless `text` appears in the section under one of the wire-fact
    /// headings `evidence` cites, with runs of whitespace (a line wrap) read as
    /// one space: the row claims TWS sent it.
    pub fn check_recorded(row: &str, text: &str, evidence: &[&str]) {
        let words = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
        let found = evidence
            .iter()
            .filter(|item| !item.starts_with(ASSUMED) && !item.starts_with(LIBRARY))
            .filter_map(|item| item.split_once('#'))
            .any(|(file, wanted)| {
                wire_facts(file)
                    .split("\n### ")
                    .find(|section| section.lines().next().is_some_and(|heading| anchor(heading) == wanted))
                    .is_some_and(|section| words(section).contains(&words(text)))
            });
        assert!(found, "{row}: no cited wire fact records the text {text:?}");
    }

    /// One evidence cell for the Markdown mirror: a wire fact as a link named by
    /// its heading, an [`ASSUMED`] probe as a link to it in `docs/block-issues.md`.
    pub fn cell(evidence: &[&str]) -> String {
        evidence
            .iter()
            .map(|item| {
                if let Some(probe) = item.strip_prefix(ASSUMED) {
                    format!("{ASSUMED}[{probe}](block-issues.md#{})", anchor(probe))
                } else if item.starts_with(LIBRARY) {
                    item.to_string()
                } else {
                    let (file, wanted) = item.split_once('#').unwrap_or_else(|| panic!("evidence {item:?} is not file.md#anchor"));
                    let title =
                        heading(wire_facts(file), wanted).unwrap_or_else(|| panic!("no heading in docs/wire-facts/{file} has the anchor #{wanted}"));
                    format!("[{title}](wire-facts/{file}#{wanted})")
                }
            })
            .collect::<Vec<_>>()
            .join("<br>")
    }

    /// Panics unless `docs/state-machines.md` holds `table` verbatim, printing
    /// the table to paste there.
    pub fn assert_mirrored(machine: &str, table: &str) {
        assert!(
            STATE_MACHINES.contains(table),
            "docs/state-machines.md does not mirror the {machine} table; replace it with:\n\n{table}"
        );
    }
}

/// The frame sequences TWS sends on an order's id after a cancel, live
/// 2026-11-30 (`docs/wire-facts/orders.md#a-fill-overtakes-a-cancel`), shared
/// by the sync and async dispatcher tests of the `cancel_order` subscription.
pub mod cancel_outcomes {
    use crate::messages::{CANCEL_REFUSED_STATE_CODE, ORDER_CANCELLED_CODE};
    use crate::orders::{CancelOrder, OrderStatusKind};
    use crate::subscriptions::SubscriptionItem;

    /// One frame on the cancelled order's id.
    #[derive(Clone, Debug)]
    pub enum CancelFrame {
        Status(OrderStatusKind),
        Notice(i32),
    }

    /// A sequence and what the subscription does with it: it yields the first
    /// `yielded` frames, then ends (`ends`) or stays open.
    pub struct CancelOutcomeCase {
        pub label: &'static str,
        pub frames: Vec<CancelFrame>,
        pub yielded: usize,
        pub ends: bool,
    }

    pub fn cancel_outcome_cases() -> Vec<CancelOutcomeCase> {
        use CancelFrame::{Notice, Status};
        use OrderStatusKind::*;
        let case = |label, frames, yielded, ends| CancelOutcomeCase {
            label,
            frames,
            yielded,
            ends,
        };
        vec![
            case("cancelled, then 202", vec![Status(Cancelled), Notice(ORDER_CANCELLED_CODE)], 2, true),
            case(
                "fill overtakes, no notice",
                vec![Status(PendingCancel), Status(Filled), Status(Filled)],
                2,
                true,
            ),
            case(
                "fill overtakes, then 10148",
                vec![Status(PreSubmitted), Status(Filled), Notice(CANCEL_REFUSED_STATE_CODE)],
                2,
                true,
            ),
            case("never acknowledged", vec![Status(ApiCancelled)], 1, true),
            case(
                "rejected while cancelling",
                vec![Status(PendingCancel), Status(Inactive), Notice(201)],
                2,
                true,
            ),
            case(
                "refused modify, then cancelled",
                vec![Notice(388), Status(Cancelled), Notice(ORDER_CANCELLED_CODE)],
                3,
                true,
            ),
            case("pending cancel stays open", vec![Status(PendingCancel)], 1, false),
        ]
    }

    /// The wire bytes of `frame` on `order_id`.
    pub fn cancel_frame_bytes(client_id: i32, order_id: i32, frame: &CancelFrame) -> Vec<u8> {
        match frame {
            CancelFrame::Status(status) => super::helpers::order_status_frame(client_id, order_id, status.clone()),
            CancelFrame::Notice(code) => super::helpers::error_frame(order_id, *code, "notice"),
        }
    }

    /// Whether `item` is the subscription's rendering of `frame`.
    pub fn is_frame(item: &SubscriptionItem<CancelOrder>, frame: &CancelFrame) -> bool {
        match (item, frame) {
            (SubscriptionItem::Data(CancelOrder::OrderStatus(status)), CancelFrame::Status(kind)) => status.status == *kind,
            (SubscriptionItem::Notice(notice), CancelFrame::Notice(code)) => notice.code == *code,
            _ => false,
        }
    }
}

/// `OpenOrder` and `CompletedOrder` frames from an `all_open_orders` reply and
/// the order ids the client allocates after each, shared by the sync and async
/// dispatcher tests of the order-id raise
/// (`docs/wire-facts/orders.md#reqallopenorders-raises-the-callers-next-valid-order-id`).
pub mod listed_orders {
    use crate::client::id_generator::ClientIdManager;
    use crate::client::ids::REQUEST_ID_FLOOR;
    use crate::errors::Error;
    use crate::messages::IncomingMessages;
    use crate::testdata::builders::orders::{completed_order, open_order};
    use crate::testdata::builders::ResponseProtoEncoder;

    const OTHER_CLIENT_ID: i32 = 9420;

    /// A frame and the next two ids allocated from a counter at `start`
    /// after it is dispatched: `Ok(id)`, or `Err(id)` for an id
    /// [`OrderId::checked`](crate::orders::OrderId::checked) refuses.
    pub struct ListedOrderCase {
        pub label: &'static str,
        pub start: i32,
        pub frame: Vec<u8>,
        pub expected: [Result<i32, i32>; 2],
    }

    /// Cases for a client connected as `client_id`.
    pub fn listed_order_cases(client_id: i32) -> Vec<ListedOrderCase> {
        let open = |order_id: i32, client_id: i32| {
            super::helpers::binary_proto(
                IncomingMessages::OpenOrder as i32,
                &open_order().order_id(order_id).client_id(client_id).to_proto(),
            )
        };
        let completed = super::helpers::binary_proto(
            IncomingMessages::CompletedOrder as i32,
            &completed_order().order_id(500001).client_id(OTHER_CLIENT_ID).to_proto(),
        );
        let case = |label, start, frame, expected| ListedOrderCase {
            label,
            start,
            frame,
            expected,
        };
        vec![
            case(
                "another client's open order",
                100,
                open(500001, OTHER_CLIENT_ID),
                [Ok(500002), Ok(500003)],
            ),
            case("this client's open order", 100, open(500001, client_id), [Ok(100), Ok(101)]),
            case("another client's completed order", 100, completed, [Ok(100), Ok(101)]),
            case(
                "counter already past the listed order",
                600000,
                open(500001, OTHER_CLIENT_ID),
                [Ok(600000), Ok(600001)],
            ),
            case(
                "last usable order id",
                100,
                open(REQUEST_ID_FLOOR - 2, OTHER_CLIENT_ID),
                [Ok(REQUEST_ID_FLOOR - 1), Err(REQUEST_ID_FLOOR)],
            ),
            case(
                "foreign order near i32::MAX",
                100,
                open(i32::MAX - 1, OTHER_CLIENT_ID),
                [Err(i32::MAX), Err(i32::MAX)],
            ),
        ]
    }

    /// Allocates the next two order ids and checks each.
    pub fn next_two_checked(order_ids: &ClientIdManager, label: &str) -> [Result<i32, i32>; 2] {
        [order_ids.next_order_id(), order_ids.next_order_id()].map(|id| match id.checked() {
            Ok(id) => Ok(id.value()),
            Err(Error::OrderIdInRequestRange { order_id }) => Err(order_id),
            Err(error) => panic!("{label}: unexpected error {error}"),
        })
    }
}

#[cfg(test)]
#[path = "test_utils_tests.rs"]
mod tests;
