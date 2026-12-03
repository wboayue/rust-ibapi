//! Common connection logic shared between sync and async implementations

use std::sync::Arc;
use std::time::Duration;

use log::{debug, error, warn};
use time::macros::format_description;
use time::OffsetDateTime;
use time_tz::Tz;

use super::ConnectionMetadata;
use crate::accounts::AccountUpdate;
use crate::common::timezone::{find_timezone, resolve_local};
use crate::errors::Error;
use crate::messages::{
    encode_length, encode_protobuf_message, split_message_id, IncomingMessages, Notice, OutgoingMessages, ResponseMessage, CLIENT_ID_IN_USE_CODE,
    PROTOBUF_MSG_ID,
};
use crate::notices::DroppedFrame;
use crate::orders::{CommissionAndFeesReport, CompletedOrder, ExecutionData, OrderData, OrderStatus};
use crate::server_versions;
use crate::transport::common::{FibonacciBackoff, NoticeSink, RECONNECT_BACKOFF_MAX_SECS};

/// Domain-typed messages delivered to the startup callback during the
/// connection handshake (initial connect *and* auto-reconnect).
///
/// TWS may emit any of these unsolicited at handshake time when the connection
/// is bound to the configured Master Client ID (open-order + commission-report
/// replays), or when the previous session left outstanding orders / account
/// state worth resending. Frame kinds with no typed variant — and frames whose
/// typed decoder fails — are routed to the notice stream
/// ([`Client::notice_stream`](crate::Client::notice_stream)) instead, as
/// [`DroppedFrame::UnexpectedInHandshake`](crate::notices::DroppedFrame::UnexpectedInHandshake)
/// and [`DroppedFrame::DecodeFailed`](crate::notices::DroppedFrame::DecodeFailed).
/// A frame whose message id maps to no kind raises
/// [`DroppedFrame::UnknownType`](crate::notices::DroppedFrame::UnknownType).
#[derive(Debug)]
#[non_exhaustive]
#[allow(clippy::large_enum_variant)]
pub enum StartupMessage {
    /// Open order — typed via the order decoders.
    OpenOrder(OrderData),
    /// Order status — typed via the order decoders.
    OrderStatus(OrderStatus),
    /// End-of-open-orders marker. TWS emits this after the last `OpenOrder`
    /// frame at handshake time so callers know they've seen the full set.
    /// No payload.
    OpenOrderEnd,
    /// Account update (`AccountValue`, `PortfolioValue`, `UpdateTime`, `End`).
    /// Reuses the existing [`AccountUpdate`] enum so the same patterns work at
    /// startup and at runtime.
    AccountUpdate(AccountUpdate),
    /// Execution detail — TWS replays prior fills to the Master Client ID
    /// after `start_api` when the previous session bound them.
    ExecutionData(ExecutionData),
    /// Commission and fees report — TWS replays the per-fill commission to
    /// the Master Client ID alongside [`ExecutionData`](Self::ExecutionData).
    CommissionAndFeesReport(CommissionAndFeesReport),
    /// Completed (terminal-state) order — TWS replays the closed-order history
    /// at handshake time when a prior session requested
    /// `reqCompletedOrders`. The order's id is `order.order_id`, which can be `0`;
    /// `order.perm_id` identifies the order.
    CompletedOrder(CompletedOrder),
    /// End-of-executions marker. No payload.
    ExecutionDataEnd,
    /// End-of-completed-orders marker. No payload.
    CompletedOrdersEnd,
}

impl StartupMessage {
    /// The TWS message type that produced this startup message. Useful for
    /// telemetry / logging without unpacking the typed payload.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::{IncomingMessages, StartupMessage};
    ///
    /// let message = StartupMessage::OpenOrderEnd;
    /// assert_eq!(message.message_type(), IncomingMessages::OpenOrderEnd);
    /// ```
    pub fn message_type(&self) -> IncomingMessages {
        match self {
            StartupMessage::OpenOrder(_) => IncomingMessages::OpenOrder,
            StartupMessage::OrderStatus(_) => IncomingMessages::OrderStatus,
            StartupMessage::OpenOrderEnd => IncomingMessages::OpenOrderEnd,
            StartupMessage::AccountUpdate(au) => match au {
                AccountUpdate::AccountValue(_) => IncomingMessages::AccountValue,
                AccountUpdate::PortfolioValue(_) => IncomingMessages::PortfolioValue,
                AccountUpdate::UpdateTime(_) => IncomingMessages::AccountUpdateTime,
                AccountUpdate::End => IncomingMessages::AccountDownloadEnd,
            },
            StartupMessage::ExecutionData(_) => IncomingMessages::ExecutionData,
            StartupMessage::CommissionAndFeesReport(_) => IncomingMessages::CommissionsAndFeesReport,
            StartupMessage::CompletedOrder(_) => IncomingMessages::CompletedOrder,
            StartupMessage::ExecutionDataEnd => IncomingMessages::ExecutionDataEnd,
            StartupMessage::CompletedOrdersEnd => IncomingMessages::CompletedOrdersEnd,
        }
    }
}

/// Handshake-time context bundling the client id `start_api` sent, the
/// optional typed-message callback and the mandatory notice sink. Internal use only; the public surface is
/// `ClientBuilder` (`crate::client::ClientBuilder` for async,
/// `crate::client::blocking::ClientBuilder` for sync).
pub(crate) struct StartupHandshakeContext<'a> {
    /// The id `start_api` sent, named by [`Error::ClientIdInUse`].
    pub client_id: i32,
    pub startup: Option<&'a (dyn Fn(StartupMessage) + Send + Sync)>,
    pub notice_sink: &'a (dyn NoticeSink + Sync),
}

/// User callback for typed startup messages; fires on every handshake.
pub(crate) type StartupCallback = Arc<dyn Fn(StartupMessage) + Send + Sync>;

/// Validated connection settings shared by both transports. Each side passes
/// its notice sink alongside.
#[derive(Clone)]
pub(crate) struct ConnectionConfig {
    pub(crate) endpoint: Endpoint,
    pub(crate) client_id: i32,
    pub(crate) startup_callback: Option<StartupCallback>,
    /// `None` means retry forever.
    pub(crate) max_reconnect_attempts: Option<u32>,
}

/// Where a connection reaches TWS: exactly one of the builder's `address` or
/// `connector`. The async client turns it into a socket connector with
/// `Endpoint::into_connector`, in `transport/async/io.rs`, beside the TCP one;
/// the blocking client in `Connection::connect`.
#[derive(Clone)]
pub(crate) enum Endpoint {
    /// The built-in TCP socket.
    Tcp {
        address: String,
        // The async client has no TCP socket on wasm, so only the blocking one reads it there.
        #[cfg_attr(all(target_family = "wasm", not(feature = "sync")), allow(dead_code))]
        tcp_no_delay: bool,
    },
    /// A caller's stream for the async client, opened again on every reconnect.
    #[cfg(feature = "async")]
    Stream(crate::transport::r#async::Connector),
    /// A caller's stream for the blocking client, opened again on every reconnect.
    #[cfg(feature = "sync")]
    BlockingStream(crate::transport::sync::Connector),
}

/// Notice 10141, "Paper trading disclaimer must first be accepted for API
/// connection.". A restarting paper TWS sent it during the handshake, with no
/// disclaimer dialog shown, reset the connection, and accepted the next attempt
/// (`docs/wire-facts/protocol.md#tws-restart-and-reconnect`). After a weekend
/// restart it waited at its disclaimer dialog and sent it on every attempt for
/// at least 19 minutes
/// (`docs/wire-facts/protocol.md#a-paper-tws-waiting-at-its-disclaimer-after-a-restart`).
/// A live account has no paper disclaimer and never sends it.
pub(crate) const PAPER_DISCLAIMER_CODE: i32 = 10141;

/// The first connect's retry while TWS restarts, for
/// `ClientBuilder::connect_retry_for`. Live, a restarting TWS refused the port
/// for 11 to 19 s, then accepted one connection, sent notice 10141 during the
/// handshake and reset it, then accepted the next attempt
/// (`docs/wire-facts/protocol.md#tws-restart-and-reconnect`). Paced like the
/// reconnect, within a budget. The table in `common_tests.rs`, mirrored in
/// `docs/state-machines.md`, gives each rule its evidence.
pub(crate) struct ConnectRetry {
    budget: Duration,
    backoff: FibonacciBackoff,
    /// The last [`PAPER_DISCLAIMER_CODE`] notice an attempt delivered.
    disclaimer: Option<Notice>,
}

impl ConnectRetry {
    pub(crate) fn new(budget: Duration) -> Self {
        Self {
            budget,
            backoff: FibonacciBackoff::new(RECONNECT_BACKOFF_MAX_SECS),
            disclaimer: None,
        }
    }

    /// After an attempt failed with `error`, `elapsed` after the first attempt
    /// began, having delivered `disclaimer` (a [`PAPER_DISCLAIMER_CODE`]
    /// notice, if any): `Ok` with the wait before the next attempt, the
    /// reconnect's next delay cut to what is left of the budget, so the last
    /// attempt starts as the budget ends; `Err` with the error to fail with.
    /// That is `error` when a restarting TWS was not seen to fail that way,
    /// and also when the budget is spent, unless an attempt delivered a 10141:
    /// then it is the notice, which says more than the reset or end of file
    /// after it.
    pub(crate) fn delay(&mut self, error: Error, disclaimer: Option<Notice>, elapsed: Duration) -> Result<Duration, Error> {
        let retried = disclaimer.is_some() || is_startup_refusal(&error);
        if disclaimer.is_some() {
            self.disclaimer = disclaimer;
        }
        if !retried {
            return Err(error);
        }
        let left = self.budget.saturating_sub(elapsed);
        if left.is_zero() {
            return Err(self.disclaimer.take().map_or(error, Error::Notice));
        }
        Ok(self.backoff.next_delay().min(left))
    }
}

/// Whether the connect failed the way it did against a restarting TWS: the port
/// refused, or the connection reset (seen on the read on macOS; a broken pipe
/// or a broken socket is the same reset met on a write). A refused port looks
/// the same when TWS is not running or its API is disabled. A handshake TWS
/// closes (`ConnectionRejected`, as for a host it does not trust) and a client
/// id in use (326) are not retried, unless the attempt saw a 10141.
fn is_startup_refusal(error: &Error) -> bool {
    use std::io::ErrorKind;
    match error {
        Error::Io(e) => matches!(
            e.kind(),
            ErrorKind::ConnectionRefused | ErrorKind::ConnectionReset | ErrorKind::BrokenPipe
        ),
        Error::ConnectionReset => true,
        _ => false,
    }
}

/// How long connect, and each reconnect attempt, waits for each startup frame
/// (handshake ack, account info) before giving up: bounds a gateway that
/// accepts TCP but never answers, while leaving a loaded one time to reply.
pub(crate) const STARTUP_STALL: Duration = Duration::from_secs(30);

/// The error a startup read fails with after [`STARTUP_STALL`] without a frame.
pub(crate) fn startup_stall_error() -> Error {
    Error::Io(std::io::Error::new(
        std::io::ErrorKind::TimedOut,
        format!("no startup reply from TWS within {STARTUP_STALL:?}"),
    ))
}

/// Data exchanged during the connection handshake
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct HandshakeData {
    pub min_version: i32,
    pub max_version: i32,
    pub server_version: i32,
    pub server_time: String,
}

/// Protocol for establishing connections to TWS
pub trait ConnectionProtocol {
    type Error;

    /// Format the initial handshake message
    fn format_handshake(&self) -> Vec<u8>;

    /// Parse the handshake response from the server
    fn parse_handshake_response(&self, response: &mut ResponseMessage) -> Result<HandshakeData, Self::Error>;

    /// Format the start API message as raw bytes (without length prefix).
    fn format_start_api(&self, client_id: i32) -> Vec<u8>;

    /// Parse account information from incoming messages.
    ///
    /// `NextValidId` and `ManagedAccounts` are consumed internally to populate
    /// [`AccountInfo`]. Anything else is delegated to
    /// [`dispatch_unsolicited_message`] so the callbacks decide how to surface
    /// (or drop) it.
    fn parse_account_info(&self, message: &ResponseMessage, ctx: &StartupHandshakeContext<'_>) -> Result<AccountInfo, Self::Error>;
}

/// Account information received during connection establishment
#[derive(Debug, Clone, Default)]
pub struct AccountInfo {
    pub next_order_id: Option<i32>,
    pub managed_accounts: Option<String>,
}

/// `receive_account_info` gives up once more than this many frames have
/// arrived without a complete [`AccountInfo`].
pub(crate) const MAX_ACCOUNT_INFO_ATTEMPTS: i32 = 100;

impl AccountInfo {
    /// Takes each field `other` carries. Returns true once both fields are set.
    pub(crate) fn merge(&mut self, other: AccountInfo) -> bool {
        if other.next_order_id.is_some() {
            self.next_order_id = other.next_order_id;
        }
        if other.managed_accounts.is_some() {
            self.managed_accounts = other.managed_accounts;
        }
        self.next_order_id.is_some() && self.managed_accounts.is_some()
    }
}

impl ConnectionMetadata {
    /// Copies the fields `info` carries; absent fields leave the current value.
    pub(crate) fn apply_account_info(&mut self, info: AccountInfo) {
        if let Some(next_order_id) = info.next_order_id {
            self.next_order_id = next_order_id;
        }
        if let Some(managed_accounts) = info.managed_accounts {
            self.managed_accounts = managed_accounts;
        }
    }
}

/// Standard connection handler implementation
#[derive(Debug)]
pub struct ConnectionHandler {
    pub min_version: i32,
    pub max_version: i32,
}

impl Default for ConnectionHandler {
    fn default() -> Self {
        Self {
            min_version: server_versions::PROTOBUF_REST_MESSAGES_3,
            max_version: server_versions::EARLY_SESSION,
        }
    }
}

impl ConnectionProtocol for ConnectionHandler {
    type Error = Error;

    fn format_handshake(&self) -> Vec<u8> {
        let version_string = format!("v{}..{}", self.min_version, self.max_version);
        debug!("Handshake version: {version_string}");

        let mut handshake = Vec::from(b"API\0");
        handshake.extend_from_slice(&encode_length(&version_string));
        handshake
    }

    fn parse_handshake_response(&self, response: &mut ResponseMessage) -> Result<HandshakeData, Self::Error> {
        let server_version = response.next_int()?;
        let server_time = response.next_string()?;

        Ok(HandshakeData {
            min_version: self.min_version,
            max_version: self.max_version,
            server_version,
            server_time,
        })
    }

    fn format_start_api(&self, client_id: i32) -> Vec<u8> {
        use prost::Message;

        let request = crate::proto::StartApiRequest {
            client_id: Some(client_id),
            optional_capabilities: None,
        };

        encode_protobuf_message(OutgoingMessages::StartApi as i32, &request.encode_to_vec())
    }

    fn parse_account_info(&self, message: &ResponseMessage, ctx: &StartupHandshakeContext<'_>) -> Result<AccountInfo, Self::Error> {
        let mut info = AccountInfo::default();

        match message.message_type() {
            IncomingMessages::NextValidId => {
                let proto: crate::proto::NextValidId = message.proto()?;
                info.next_order_id = proto.order_id;
            }
            IncomingMessages::ManagedAccounts => {
                let proto: crate::proto::ManagedAccounts = message.proto()?;
                info.managed_accounts = proto.accounts_list;
            }
            // TWS answers a held client id with this one frame, then closes the
            // socket; reading on would end in an EOF that looks like a network
            // failure. Still logged and delivered like any handshake notice.
            IncomingMessages::Error if Notice::from(message).code == CLIENT_ID_IN_USE_CODE => {
                dispatch_unsolicited_message(message, ctx);
                return Err(Error::ClientIdInUse { client_id: ctx.client_id });
            }
            _ => dispatch_unsolicited_message(message, ctx),
        }

        Ok(info)
    }
}

/// Dispatch an unsolicited message that arrived during the handshake — i.e. one
/// that wasn't `NextValidId` / `ManagedAccounts` (which `parse_account_info`
/// consumes itself). Errors fan out to the notice sink (always present);
/// typed frames (`OpenOrder` / `OrderStatus` / account-update / execution /
/// commission / completed-order, plus the corresponding end markers) decode
/// into typed [`StartupMessage`] values for the optional startup callback.
/// Decode failures, recognized kinds with no typed variant, and unrecognized
/// message ids route to the notice sink as a [`DroppedFrame`] so observers via
/// [`Client::notice_stream`](crate::Client::notice_stream) can detect them.
pub(crate) fn dispatch_unsolicited_message(message: &ResponseMessage, ctx: &StartupHandshakeContext<'_>) {
    use crate::accounts::common::decode_account_update_message;
    use crate::orders::common::{
        decode_commission_and_fees_report, decode_completed_order, decode_execution_data, decode_open_order, decode_order_status,
    };

    /// Run a typed decoder; fire the callback with the typed payload on
    /// success, or report a [`DroppedFrame::DecodeFailed`] on error. The
    /// decoder only runs when a callback is present, but the failure event
    /// always fires when a decode is attempted.
    fn dispatch_typed<T>(
        ctx: &StartupHandshakeContext<'_>,
        kind: IncomingMessages,
        decode: impl FnOnce() -> Result<T, Error>,
        wrap: impl FnOnce(T) -> StartupMessage,
    ) {
        let Some(cb) = ctx.startup else { return };
        match decode() {
            Ok(t) => cb(wrap(t)),
            Err(e) => DroppedFrame::DecodeFailed { kind, error: e.to_string() }.report(ctx.notice_sink),
        }
    }

    /// Fire the typed callback with a unit-marker variant if a callback is
    /// installed. No payload to decode; no notice path.
    fn dispatch_unit(ctx: &StartupHandshakeContext<'_>, msg: StartupMessage) {
        if let Some(cb) = ctx.startup {
            cb(msg);
        }
    }

    let kind = message.message_type();
    match kind {
        IncomingMessages::Error => {
            let notice = Notice::from(message);
            notice.log();
            ctx.notice_sink.deliver(notice.into());
        }
        IncomingMessages::OpenOrder => dispatch_typed(ctx, kind, || decode_open_order(message), StartupMessage::OpenOrder),
        IncomingMessages::OrderStatus => dispatch_typed(ctx, kind, || decode_order_status(message), StartupMessage::OrderStatus),
        IncomingMessages::OpenOrderEnd => dispatch_unit(ctx, StartupMessage::OpenOrderEnd),
        IncomingMessages::AccountValue
        | IncomingMessages::PortfolioValue
        | IncomingMessages::AccountUpdateTime
        | IncomingMessages::AccountDownloadEnd => dispatch_typed(ctx, kind, || decode_account_update_message(message), StartupMessage::AccountUpdate),
        IncomingMessages::ExecutionData => dispatch_typed(ctx, kind, || decode_execution_data(message), StartupMessage::ExecutionData),
        IncomingMessages::CommissionsAndFeesReport => dispatch_typed(
            ctx,
            kind,
            || decode_commission_and_fees_report(message),
            StartupMessage::CommissionAndFeesReport,
        ),
        IncomingMessages::CompletedOrder => dispatch_typed(ctx, kind, || decode_completed_order(message), StartupMessage::CompletedOrder),
        IncomingMessages::ExecutionDataEnd => dispatch_unit(ctx, StartupMessage::ExecutionDataEnd),
        IncomingMessages::CompletedOrdersEnd => dispatch_unit(ctx, StartupMessage::CompletedOrdersEnd),
        // An id that maps to no kind is the shape a framing slip takes; it
        // reports the same `DroppedFrame::UnknownType` here as in steady-state routing, since a
        // reconnect runs through this window.
        IncomingMessages::NotValid => DroppedFrame::unknown_type(message).report(ctx.notice_sink),
        _ => {
            // Recognized kind with no typed variant: log + report the dropped
            // frame. Fires regardless of callback presence (no typed variant
            // to receive).
            DroppedFrame::UnexpectedInHandshake { kind }.report(ctx.notice_sink);
        }
    }
}

/// Reject connections to TWS/IB Gateway builds older than the protobuf transport.
///
/// rust-ibapi 3.x is protobuf-only; `start_api` and every request encoder emit
/// protobuf, so a server below the floor cannot interpret what we send. The
/// floor ratchets up alongside the per-family text→proto migration; bumping it
/// is what lets us delete the now-unreachable text-decoder branches in each
/// domain. Fail fast after the handshake with a descriptive error rather than
/// letting the gateway silently drop our messages.
pub(crate) fn require_protobuf_support(server_version: i32) -> Result<(), Error> {
    if server_version < server_versions::PROTOBUF_REST_MESSAGES_3 {
        return Err(Error::ServerVersion {
            required: server_versions::PROTOBUF_REST_MESSAGES_3,
            actual: server_version,
            feature: format!(
                "protobuf transport — rust-ibapi 3.x requires TWS or IB Gateway with server version {} or later; please upgrade",
                server_versions::PROTOBUF_REST_MESSAGES_3
            ),
        });
    }
    Ok(())
}

/// Handshake reply fields the connection keeps.
#[derive(Debug)]
pub(crate) struct HandshakeAck {
    pub server_version: i32,
    pub connection_time: Option<OffsetDateTime>,
    pub time_zone: Option<&'static Tz>,
}

/// Parses the handshake reply into a [`HandshakeAck`]. A reply that ends in `UnexpectedEof` becomes
/// [`Error::ConnectionRejected`].
///
/// The reply is read as raw text, bypassing `parse_raw_message`, which would
/// misinterpret it as binary when server_version >= PROTOBUF (on reconnect).
pub(crate) fn parse_handshake_ack(handler: &ConnectionHandler, ack: Result<Vec<u8>, Error>) -> Result<HandshakeAck, Error> {
    match ack {
        Ok(data) => {
            let raw_string = String::from_utf8_lossy(&data).into_owned();
            let mut response = ResponseMessage::from(&raw_string);
            let handshake_data = handler.parse_handshake_response(&mut response)?;
            let (connection_time, time_zone) = parse_connection_time(&handshake_data.server_time);
            Ok(HandshakeAck {
                server_version: handshake_data.server_version,
                connection_time,
                time_zone,
            })
        }
        Err(Error::Io(err)) if err.kind() == std::io::ErrorKind::UnexpectedEof => Err(Error::ConnectionRejected(format!(
            "server may be rejecting connections from this host: {err}"
        ))),
        Err(err) => Err(err),
    }
}

/// Parse connection time from TWS format
/// Format: "20230105 22:20:39 PST"
///
/// Never fails the handshake. A truncated string, an unparseable date or a
/// timezone name that no alias or IANA zone matches yields `None` for the
/// affected component; the unmatched name is logged with how to map it.
pub fn parse_connection_time(connection_time: &str) -> (Option<OffsetDateTime>, Option<&'static Tz>) {
    // The zone is everything after the time and may contain spaces ("China Standard Time").
    let mut parts = connection_time.splitn(3, ' ');
    let (Some(date), Some(time), Some(tz_name)) = (parts.next(), parts.next(), parts.next()) else {
        error!("Invalid connection time format: {connection_time}");
        return (None, None);
    };

    let Some(timezone) = find_timezone(tz_name) else {
        warn!("{}", Error::UnsupportedTimeZone(tz_name.to_string()));
        return (None, None);
    };

    let format = format_description!("[year][month][day] [hour]:[minute]:[second]");
    let date_str = format!("{date} {time}");
    let date = time::PrimitiveDateTime::parse(date_str.as_str(), format);

    match date {
        Ok(connected_at) => (Some(resolve_local(connected_at, timezone)), Some(timezone)),
        Err(err) => {
            warn!("Could not parse connection time from {date_str}: {err}");
            (None, Some(timezone))
        }
    }
}

/// Parse raw message bytes into a `ResponseMessage`.
///
/// Every message frame is `[4-byte BE msg_id][payload]`. When the 4-byte
/// binary message ID exceeds [`PROTOBUF_MSG_ID`], the payload is
/// protobuf-encoded; otherwise it is NUL-delimited text. At floor 213 the
/// text branch is unreachable through production decoders (WSH metadata/
/// event-data come through it via tests; a TWS-emitted text frame for a type
/// with a proto decoder raises `Error::UnexpectedWireFormat`, and one with no
/// decoder at all falls through to the dispatcher catch-all and is skipped).
///
/// A body too short to hold the message id yields [`Error::InvalidFrame`]. The
/// frame readers reject this length before allocating, so production callers
/// never see it; the guard stays because this is also reached from in-memory
/// stream fixtures, which supply bodies directly and skip the length prefix
/// entirely. It used to index straight past the end and panic the dispatcher.
pub fn parse_raw_message(data: &[u8]) -> Result<ResponseMessage, Error> {
    let Some((msg_id, payload)) = split_message_id(data) else {
        return Err(Error::InvalidFrame(format!(
            "frame body of {} bytes cannot hold a message id",
            data.len()
        )));
    };

    if msg_id > PROTOBUF_MSG_ID {
        let real_type = msg_id - PROTOBUF_MSG_ID;
        debug!("<- protobuf msg_id={real_type}");
        Ok(ResponseMessage::from_protobuf(real_type, payload.to_vec()))
    } else {
        // Binary message ID, NUL-delimited text payload.
        let raw = String::from_utf8_lossy(payload);
        debug!("<- {raw:?}");
        let mut fields = vec![msg_id.to_string()];
        fields.extend(raw.split_terminator('\0').map(|s| s.to_string()));
        Ok(ResponseMessage::from_text_fields(fields))
    }
}

#[cfg(test)]
#[path = "common_tests.rs"]
mod tests;
