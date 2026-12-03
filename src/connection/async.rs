//! Asynchronous connection implementation

use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use log::{debug, info};
use tokio::sync::{broadcast, Mutex};

use super::common::{
    parse_handshake_ack, parse_raw_message, require_protobuf_support, startup_stall_error, AccountInfo, ConnectRetry, ConnectionConfig,
    ConnectionHandler, ConnectionProtocol, StartupCallback, StartupHandshakeContext, MAX_ACCOUNT_INFO_ATTEMPTS, PAPER_DISCLAIMER_CODE, STARTUP_STALL,
};
use super::ConnectionMetadata;
use crate::errors::Error;
use crate::messages::{encode_raw_length, ResponseMessage};
use crate::notices::NoticeEvent;
use crate::transport::common::{FibonacciBackoff, MAX_RECONNECT_ATTEMPTS, RECONNECT_BACKOFF_MAX_SECS};
use crate::transport::r#async::{AsyncSocket, AsyncStream, NoticeBroadcaster, ShutdownSignal};
use crate::transport::recorder::MessageRecorder;

type Response = Result<ResponseMessage, Error>;

/// Asynchronous connection to TWS, generic over the underlying `AsyncStream`.
/// The default `AsyncSocket` is the production wiring; tests can substitute
/// an in-memory stream to drive the bus deterministically.
pub struct AsyncConnection<S: AsyncStream = AsyncSocket> {
    pub(crate) client_id: i32,
    pub(crate) socket: S,
    pub(crate) connection_metadata: Mutex<ConnectionMetadata>,
    pub(crate) server_version_cache: AtomicI32,
    /// [`order_id_floor`](Self::order_id_floor), lock-free: the dispatcher
    /// reads it for each order error.
    order_id_floor_cache: AtomicI32,
    pub(crate) recorder: MessageRecorder,
    pub(crate) connection_handler: ConnectionHandler,
    /// Optional typed-message callback supplied via [`ClientBuilder::startup_callback`].
    /// Fires on initial handshake *and* every auto-reconnect handshake.
    startup_callback: Option<StartupCallback>,
    /// Fan-out for unrouted notices. Shared with the bus (the bus reads via
    /// `self.connection.notice_broadcaster`) and any pre-bound `NoticeStream` the
    /// user obtained from `ClientBuilder::connect_with_notice_stream`.
    pub(crate) notice_broadcaster: NoticeBroadcaster,
    /// Reconnection attempts before `reconnect` gives up; `None` retries
    /// forever. Defaults to `Some(`[`MAX_RECONNECT_ATTEMPTS`]`)`.
    pub(crate) max_reconnect_attempts: Option<u32>,
    /// Shared with the bus so `reconnect` can abandon its backoff as soon as
    /// shutdown is requested. See [`AsyncConnection::shutdown_signal`].
    shutdown: Arc<ShutdownSignal>,
    /// The last `RequestMarketDataType` packet requested. TWS does not keep
    /// the market data type across reconnects, so `establish_connection`
    /// re-sends it after every reconnect handshake.
    market_data_type_request: std::sync::Mutex<Option<Vec<u8>>>,
}

impl<S: AsyncStream> std::fmt::Debug for AsyncConnection<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AsyncConnection")
            .field("client_id", &self.client_id)
            .field("server_version_cache", &self.server_version_cache.load(Ordering::Acquire))
            .field("startup_callback", &self.startup_callback.is_some())
            .finish()
    }
}

impl AsyncConnection<AsyncSocket> {
    /// Open the stream and run the TWS handshake. Settings come from the
    /// builder's validated `ConnectionConfig`.
    ///
    /// `notice_sender` is shared with any pre-bound `NoticeStream`; the builder
    /// allocates the broadcast channel before calling here. Persists across
    /// reconnects.
    pub(crate) async fn connect(config: ConnectionConfig, notice_sender: broadcast::Sender<NoticeEvent>) -> Result<Self, Error> {
        let socket = AsyncSocket::connect(config.endpoint.into_connector()?).await?;
        let mut connection = Self::with_socket(socket, config.client_id, config.startup_callback, notice_sender);
        connection.max_reconnect_attempts = config.max_reconnect_attempts;
        connection.establish_connection().await?;
        Ok(connection)
    }

    /// [`connect`](Self::connect), tried again while TWS turns it away as it
    /// does while starting up, with attempts starting for up to `retry_for`;
    /// see [`ConnectRetry`]. Each attempt runs to its own limits.
    pub(crate) async fn connect_retrying(
        config: ConnectionConfig,
        notice_sender: broadcast::Sender<NoticeEvent>,
        retry_for: Option<Duration>,
    ) -> Result<Self, Error> {
        let Some(budget) = retry_for else {
            return Self::connect(config, notice_sender).await;
        };
        let mut notices = notice_sender.subscribe();
        let started = tokio::time::Instant::now();
        let mut retry = ConnectRetry::new(budget);
        loop {
            let error = match Self::connect(config.clone(), notice_sender.clone()).await {
                Ok(connection) => return Ok(connection),
                Err(e) => e,
            };
            let disclaimer = std::iter::from_fn(|| match notices.try_recv() {
                Ok(NoticeEvent::Notice(notice)) => Some(Some(notice)),
                Ok(_) | Err(broadcast::error::TryRecvError::Lagged(_)) => Some(None),
                Err(_) => None,
            })
            .flatten()
            .filter(|notice| notice.code == PAPER_DISCLAIMER_CODE)
            .last();
            let message = error.to_string();
            let delay = retry.delay(error, disclaimer, started.elapsed())?;
            info!("connect failed: {message}; retrying in {delay:?}");
            tokio::time::sleep(delay).await;
        }
    }
}

impl<S: AsyncStream> AsyncConnection<S> {
    pub(crate) fn with_socket(
        socket: S,
        client_id: i32,
        startup_callback: Option<StartupCallback>,
        notice_sender: broadcast::Sender<NoticeEvent>,
    ) -> Self {
        Self {
            client_id,
            socket,
            connection_metadata: Mutex::new(ConnectionMetadata {
                client_id,
                ..Default::default()
            }),
            server_version_cache: AtomicI32::new(0),
            order_id_floor_cache: AtomicI32::new(0),
            recorder: MessageRecorder::from_env(),
            connection_handler: ConnectionHandler::default(),
            startup_callback,
            notice_broadcaster: NoticeBroadcaster::new(notice_sender),
            max_reconnect_attempts: Some(MAX_RECONNECT_ATTEMPTS),
            shutdown: Arc::new(ShutdownSignal::default()),
            market_data_type_request: std::sync::Mutex::new(None),
        }
    }

    /// Handle on the shutdown flag `reconnect` observes. The bus takes a
    /// clone and requests shutdown through it.
    pub(crate) fn shutdown_signal(&self) -> Arc<ShutdownSignal> {
        Arc::clone(&self.shutdown)
    }

    /// Build a connection over an arbitrary `AsyncStream` without performing
    /// the handshake. For tests; the production path uses `connect` which
    /// runs `establish_connection` immediately after construction.
    #[cfg(test)]
    pub(crate) fn stubbed(socket: S, client_id: i32) -> Self {
        let (notice_sender, _) = broadcast::channel(crate::transport::r#async::BROADCAST_CHANNEL_CAPACITY);
        Self::with_socket(socket, client_id, None, notice_sender)
    }

    /// Pin a post-handshake server version on a stubbed connection so
    /// `parse_raw_message` sees frames in the binary-text-payload / proto
    /// regime without going through `establish_connection`.
    #[cfg(test)]
    pub(crate) fn set_server_version_for_test(&self, server_version: i32) {
        self.server_version_cache.store(server_version, Ordering::Release);
    }

    fn handshake_context(&self) -> StartupHandshakeContext<'_> {
        StartupHandshakeContext {
            client_id: self.client_id,
            startup: self.startup_callback.as_deref(),
            notice_sink: &self.notice_broadcaster,
        }
    }

    /// Get a copy of the connection metadata
    pub async fn connection_metadata(&self) -> ConnectionMetadata {
        let mut metadata = self.connection_metadata.lock().await.clone();
        metadata.server_version = self.server_version_cache.load(Ordering::Acquire);
        metadata
    }

    /// This connection's order-id floor: the `nextValidId` its handshake read.
    /// No earlier connection with this client id used an id at or above it
    /// (live 2026-11-30, Gateway 226); an exercise's id can repeat after a
    /// disconnect (live 2026-11-13, TWS 223).
    pub(crate) fn order_id_floor(&self) -> i32 {
        self.order_id_floor_cache.load(Ordering::Acquire)
    }

    /// Get the server version (lock-free; cached after handshake)
    pub(crate) fn server_version(&self) -> i32 {
        self.server_version_cache.load(Ordering::Acquire)
    }

    /// Reconnect to TWS with fibonacci backoff. Replays the handshake,
    /// re-fires the persisted startup / notice callbacks and re-sends the
    /// remembered market data type. When every attempt fails, returns the
    /// last attempt's error — a permanent cause (say, an incompatible server
    /// version) must not exit as a generic failure.
    ///
    /// Every failure is retried, [`Error::ClientIdInUse`] included: TWS can
    /// hold the dropped session's client id until it notices that socket is
    /// dead (live: 326 on each attempt until then, then a clean reconnect).
    ///
    /// Returns [`Error::Shutdown`] once shutdown is requested. The request
    /// ends the backoff wait and a connect in flight alike: a caller's
    /// connector has no OS connect timeout behind it, so a dropped client
    /// must not leave the dispatcher parked inside one.
    pub async fn reconnect(&self) -> Result<(), Error> {
        let mut backoff = FibonacciBackoff::new(RECONNECT_BACKOFF_MAX_SECS);
        let mut last_error = None;

        let mut attempt: u32 = 0;
        while self.max_reconnect_attempts.is_none_or(|max| attempt < max) {
            if self.shutdown.is_requested() {
                return Err(Error::Shutdown);
            }

            attempt += 1;
            let attempt_label = match self.max_reconnect_attempts {
                Some(max) => format!("{attempt}/{max}"),
                None => attempt.to_string(),
            };
            let next_delay = backoff.next_delay();
            info!("next reconnection attempt in {next_delay:#?}");

            self.socket.sleep(next_delay, &self.shutdown).await;

            if self.shutdown.is_requested() {
                return Err(Error::Shutdown);
            }

            let reconnected = tokio::select! {
                biased;
                () = self.shutdown.wait() => return Err(Error::Shutdown),
                reconnected = self.socket.reconnect() => reconnected,
            };
            match reconnected {
                Ok(_) => {
                    self.reset_connection_metadata().await;
                    match self.establish_connection().await {
                        Ok(()) => {
                            info!("reconnected");
                            return Ok(());
                        }
                        Err(e) => {
                            info!("reconnection attempt {attempt_label} failed while establishing session: {e}");
                            last_error = Some(e);
                        }
                    }
                }
                Err(e) => {
                    info!("reconnection attempt {attempt_label} failed: {e}");
                    last_error = Some(e);
                }
            }
        }

        Err(last_error.unwrap_or(Error::ConnectionFailed))
    }

    async fn reset_connection_metadata(&self) {
        self.server_version_cache.store(0, Ordering::Release);

        let mut connection_metadata = self.connection_metadata.lock().await;
        *connection_metadata = ConnectionMetadata {
            client_id: self.client_id,
            ..Default::default()
        };
    }

    /// Establish connection to TWS
    pub(crate) async fn establish_connection(&self) -> Result<(), Error> {
        // The socket is open: the session begins before the handshake's notices.
        self.notice_broadcaster.link.transport_up();
        self.handshake().await?;
        require_protobuf_support(self.server_version())?;
        self.start_api().await?;
        self.receive_account_info().await?;
        self.replay_market_data_type().await?;
        Ok(())
    }

    /// Keep `packet`, a `RequestMarketDataType`, for replay on reconnect.
    pub(crate) fn remember_market_data_type(&self, packet: Vec<u8>) {
        *self.market_data_type_request.lock().unwrap() = Some(packet);
    }

    /// Re-send the remembered market data type to the new session. No-op
    /// until `remember_market_data_type` has been called.
    async fn replay_market_data_type(&self) -> Result<(), Error> {
        let packet = self.market_data_type_request.lock().unwrap().clone();
        match packet {
            Some(packet) => self.write_message(&packet).await,
            None => Ok(()),
        }
    }

    /// Write a protobuf message to the connection
    pub(crate) async fn write_message(&self, data: &[u8]) -> Result<(), Error> {
        self.write_message_tracked(data, &std::sync::atomic::AtomicBool::new(false)).await
    }

    /// [`write_message`](Self::write_message) that sets `started` once any
    /// byte of the frame reaches the writer.
    pub(crate) async fn write_message_tracked(&self, data: &[u8], started: &std::sync::atomic::AtomicBool) -> Result<(), Error> {
        self.recorder.record_request(data);
        debug!("-> {:?}", data);
        self.socket.write_all_tracked(&encode_raw_length(data), started).await
    }

    /// Read a message from the connection
    pub(crate) async fn read_message(&self) -> Response {
        self.decode_frame(&self.socket.read_message().await?)
    }

    fn decode_frame(&self, data: &[u8]) -> Response {
        let message = parse_raw_message(data)?;
        self.recorder.record_response(&message);

        Ok(message)
    }

    /// Read one startup frame body, giving up with `TimedOut` after
    /// [`STARTUP_STALL`] without it: a gateway that accepts the TCP connection
    /// but never answers must not hang connect, or a reconnect's retry loop.
    ///
    /// The timeout can cancel the read mid-frame, leaving the stream out of
    /// sync, so callers must discard the socket on `Err`: `connect` drops the
    /// connection and `reconnect` dials a fresh socket for its next attempt.
    async fn read_startup_frame(&self) -> Result<Vec<u8>, Error> {
        match tokio::time::timeout(STARTUP_STALL, self.socket.read_message()).await {
            Ok(result) => result,
            Err(_elapsed) => Err(startup_stall_error()),
        }
    }

    /// Write raw bytes with a length prefix
    pub(crate) async fn write_raw(&self, data: &[u8]) -> Result<(), Error> {
        let packet = encode_raw_length(data);
        self.socket.write_all(&packet).await?;
        Ok(())
    }

    // sends server handshake
    pub(crate) async fn handshake(&self) -> Result<(), Error> {
        let handshake = self.connection_handler.format_handshake();
        debug!("-> handshake: {handshake:?}");

        self.socket.write_all(&handshake).await?;

        let ack = parse_handshake_ack(&self.connection_handler, self.read_startup_frame().await)?;

        let mut connection_metadata = self.connection_metadata.lock().await;
        self.server_version_cache.store(ack.server_version, Ordering::Release);
        connection_metadata.connection_time = ack.connection_time;
        connection_metadata.time_zone = ack.time_zone;
        Ok(())
    }

    // asks server to start processing messages
    pub(crate) async fn start_api(&self) -> Result<(), Error> {
        let data = self.connection_handler.format_start_api(self.client_id);
        self.write_raw(&data).await?;
        Ok(())
    }

    // Fetches next order id and managed accounts.
    pub(crate) async fn receive_account_info(&self) -> Result<(), Error> {
        let mut account_info = AccountInfo::default();

        let mut attempts = 0;
        let ctx = self.handshake_context();
        loop {
            let message = self.decode_frame(&self.read_startup_frame().await?)?;
            let info = self.connection_handler.parse_account_info(&message, &ctx)?;

            attempts += 1;
            if account_info.merge(info) || attempts > MAX_ACCOUNT_INFO_ATTEMPTS {
                break;
            }
        }

        let mut metadata = self.connection_metadata.lock().await;
        metadata.apply_account_info(account_info);
        self.order_id_floor_cache.store(metadata.next_order_id, Ordering::Release);

        Ok(())
    }
}

#[cfg(test)]
#[path = "async_tests.rs"]
mod tests;
