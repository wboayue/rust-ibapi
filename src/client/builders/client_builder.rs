//! Fluent builder for constructing a [`Client`](crate::Client).
//!
//! Replaces the v2-era `Client::connect_with_options` / `connect_with_callback`
//! entry points and folds the handshake-time notice surface into a single
//! linear chain. Pick one of two terminals based on whether handshake notices
//! matter:
//!
//! ```no_run
//! # #[cfg(feature = "async")]
//! # async fn run() -> Result<(), ibapi::Error> {
//! use ibapi::Client;
//!
//! // Connect, no handshake-notice stream
//! let client = Client::builder()
//!     .address("127.0.0.1:4002")
//!     .client_id(100)
//!     .connect()
//!     .await?;
//! drop(client);
//!
//! // Connect AND get a stream that captures handshake notices too
//! let (client, mut notices) = Client::builder()
//!     .address("127.0.0.1:4002")
//!     .client_id(101)
//!     .connect_with_notice_stream()
//!     .await?;
//! while let Some(n) = notices.next().await {
//!     println!("{n}");
//! }
//! # Ok(())
//! # }
//! ```
//!
//! The sync builder lives at `client::blocking::ClientBuilder` and mirrors the
//! shape exactly — no `.await`, [`crate::client::blocking::NoticeStream`]
//! instead of the async one.

use std::time::Duration;

use crate::connection::common::{ConnectionConfig, Endpoint, StartupCallback};
use crate::errors::Error;
use crate::transport::common::MAX_RECONNECT_ATTEMPTS;
use crate::transport::rate_limiter::RateLimiter;

/// Configuration state shared by [`sync_impl::ClientBuilder`] and
/// [`async_impl::ClientBuilder`]. Centralizes the field set and the
/// `InvalidArgument` validation messages so future configurators only need
/// to be added in one place. Terminals call [`BuilderState::validate`] to
/// extract the checked [`ClientConfig`].
pub(super) struct BuilderState {
    pub(super) address: Option<String>,
    /// Set by the async builder's `connector`, in place of `address`.
    #[cfg(feature = "async")]
    pub(super) connector: Option<crate::transport::r#async::Connector>,
    pub(super) client_id: Option<i32>,
    pub(super) tcp_no_delay: bool,
    pub(super) startup_callback: Option<StartupCallback>,
    /// `None` means retry forever; the default is `Some(MAX_RECONNECT_ATTEMPTS)`.
    pub(super) max_reconnect_attempts: Option<u32>,
    /// `None` (the default) sends without limit.
    pub(super) rate_limiter: Option<RateLimiter>,
    /// `None` (the default) leaves request-id one-shots unbounded.
    pub(super) one_shot_timeout: Option<Duration>,
    /// `None` (the default) fails the first connect on its first error.
    pub(super) connect_retry: Option<Duration>,
}

impl Default for BuilderState {
    fn default() -> Self {
        Self {
            address: None,
            #[cfg(feature = "async")]
            connector: None,
            client_id: None,
            tcp_no_delay: true,
            startup_callback: None,
            max_reconnect_attempts: Some(MAX_RECONNECT_ATTEMPTS),
            rate_limiter: None,
            one_shot_timeout: None,
            connect_retry: None,
        }
    }
}

/// Output of [`BuilderState::validate`]: the connection settings with
/// `address` and `client_id` unwrapped, plus the client-side settings.
pub(crate) struct ClientConfig {
    pub(crate) connection: ConnectionConfig,
    pub(crate) rate_limiter: Option<RateLimiter>,
    pub(crate) one_shot_timeout: Option<Duration>,
    pub(crate) connect_retry: Option<Duration>,
}

impl BuilderState {
    pub(super) fn validate(mut self) -> Result<ClientConfig, Error> {
        if self.rate_limiter.as_ref().is_some_and(|limiter| limiter.messages_per_second() == 0) {
            return Err(Error::InvalidArgument(
                "ClientBuilder: rate_limiter must allow at least 1 message per second".into(),
            ));
        }
        if self.one_shot_timeout == Some(Duration::ZERO) {
            return Err(Error::InvalidArgument("ClientBuilder: one_shot_timeout must be longer than zero".into()));
        }
        if self.connect_retry == Some(Duration::ZERO) {
            return Err(Error::InvalidArgument("ClientBuilder: connect_retry_for must be longer than zero".into()));
        }
        let endpoint = self.endpoint()?;
        Ok(ClientConfig {
            connection: ConnectionConfig {
                endpoint,
                client_id: self
                    .client_id
                    .ok_or_else(|| Error::InvalidArgument("ClientBuilder: client_id is required".into()))?,
                startup_callback: self.startup_callback,
                max_reconnect_attempts: self.max_reconnect_attempts,
            },
            rate_limiter: self.rate_limiter,
            one_shot_timeout: self.one_shot_timeout,
            connect_retry: self.connect_retry,
        })
    }

    /// Exactly one of `address` and `connector`.
    fn endpoint(&mut self) -> Result<Endpoint, Error> {
        #[cfg(feature = "async")]
        if let Some(connector) = self.connector.take() {
            if self.address.is_some() {
                return Err(Error::InvalidArgument("ClientBuilder: set address or connector, not both".into()));
            }
            return Ok(Endpoint::Stream(connector));
        }
        let address = self
            .address
            .take()
            .ok_or_else(|| Error::InvalidArgument("ClientBuilder: address is required".into()))?;
        Ok(Endpoint::Tcp {
            address,
            tcp_no_delay: self.tcp_no_delay,
        })
    }
}

#[cfg(feature = "sync")]
pub mod sync_impl {
    //! Sync `ClientBuilder` for the blocking transport.

    use std::sync::Arc;
    use std::time::Duration;

    use super::BuilderState;
    use crate::client::sync::Client;
    use crate::connection::common::StartupMessage;
    use crate::errors::Error;
    use crate::subscriptions::notice_stream::sync_impl::NoticeStream;
    use crate::transport::rate_limiter::RateLimiter;
    use crate::transport::sync::NoticeBroadcaster;

    /// Builder for a synchronous [`Client`]. Acquire via
    /// [`Client::builder`](crate::client::blocking::Client::builder).
    ///
    /// Configurators (`address`, `client_id`, `tcp_no_delay`, `startup_callback`)
    /// chain on `self`. Terminate with [`connect`](Self::connect) or
    /// [`connect_with_notice_stream`](Self::connect_with_notice_stream).
    #[derive(Default)]
    #[must_use = "ClientBuilder does nothing until you call connect() or connect_with_notice_stream()"]
    pub struct ClientBuilder {
        pub(super) state: BuilderState,
    }

    impl ClientBuilder {
        /// TWS / IB Gateway address, e.g. `"127.0.0.1:4002"`. Required.
        ///
        /// # Examples
        ///
        /// ```no_run
        /// # use ibapi::client::blocking::Client;
        /// let _ = Client::builder().address("127.0.0.1:4002").client_id(100).connect();
        /// ```
        pub fn address(mut self, addr: impl Into<String>) -> Self {
            self.state.address = Some(addr.into());
            self
        }

        /// Client id, e.g. `100`. Required.
        ///
        /// # Examples
        ///
        /// ```no_run
        /// # use ibapi::client::blocking::Client;
        /// let _ = Client::builder().address("127.0.0.1:4002").client_id(100).connect();
        /// ```
        pub fn client_id(mut self, id: i32) -> Self {
            self.state.client_id = Some(id);
            self
        }

        /// Set `TCP_NODELAY` on the socket. Default: `true`, matching the
        /// official IB clients.
        ///
        /// With Nagle's algorithm on, a small write issued while the previous
        /// segment is still unacknowledged is held back until that ACK arrives —
        /// up to ~40 ms (Linux) or ~200 ms (macOS) against TWS's delayed ACK.
        /// A single request never notices; a burst of orders does, because each
        /// one queues behind the ACK of the one before. Pass `false` only if you
        /// want Nagle's coalescing back.
        ///
        /// # Examples
        ///
        /// ```no_run
        /// # use ibapi::client::blocking::Client;
        /// let _ = Client::builder().address("127.0.0.1:4002").client_id(100).tcp_no_delay(false).connect();
        /// ```
        pub fn tcp_no_delay(mut self, enabled: bool) -> Self {
            self.state.tcp_no_delay = enabled;
            self
        }

        /// Overrides the reconnection attempt count. Default: 20 attempts
        /// (~7.5 minutes with the capped Fibonacci backoff). Useful when
        /// TWS/IB Gateway may be unreachable for longer, such as when a
        /// scheduled nightly restart needs a manual re-login. `0` disables
        /// reconnection entirely.
        ///
        /// # Examples
        ///
        /// ```no_run
        /// # use ibapi::client::blocking::Client;
        /// let _ = Client::builder().address("127.0.0.1:4002").client_id(100).max_reconnect_attempts(50).connect();
        /// ```
        pub fn max_reconnect_attempts(mut self, attempts: u32) -> Self {
            self.state.max_reconnect_attempts = Some(attempts);
            self
        }

        /// Remove the reconnection attempt limit: keep retrying (30 s apart
        /// once the backoff caps) until the connection is re-established.
        ///
        /// # Examples
        ///
        /// ```no_run
        /// # use ibapi::client::blocking::Client;
        /// let _ = Client::builder().address("127.0.0.1:4002").client_id(100).reconnect_forever().connect();
        /// ```
        pub fn reconnect_forever(mut self) -> Self {
            self.state.max_reconnect_attempts = None;
            self
        }

        /// Retry the first connect while TWS turns it away as it did while
        /// restarting, starting attempts for up to `budget`. Default: the
        /// first error fails the connect.
        ///
        /// Live, a restarting paper TWS refused the port for 11 to 19 s, then
        /// accepted one connection, sent notice 10141 ("Paper trading
        /// disclaimer must first be accepted for API connection.") during the
        /// handshake and reset it, then accepted the next attempt at most 15 s
        /// later. No disclaimer dialog was shown. So these are retried:
        ///
        /// - a refused port. TWS that is not running, or whose API is
        ///   disabled, refuses the port too, and the error is the same: those
        ///   are retried for the whole budget as well;
        /// - a connection reset during the handshake;
        /// - any failure of an attempt that delivered notice 10141, whatever
        ///   the close looks like.
        ///
        /// Only a paper account sends 10141, and a client cannot tell its two
        /// forms apart. After two weekday restarts it cleared within 15 s. After
        /// a weekend restart, TWS showed its disclaimer dialog and answered
        /// every connection with 10141 and a reset for at least 19 minutes, as
        /// it does until a person accepts the disclaimer; the attempts then
        /// spend the whole budget. When the budget ends after any attempt
        /// delivered a 10141, the error returned is that notice
        /// ([`Error::Notice`] with code 10141), not the reset or end of file
        /// that followed it: accept the disclaimer in TWS. A live account never
        /// sends 10141, so there only a refused port and a reset are retried.
        ///
        /// Everything else fails at once: a handshake TWS closes
        /// ([`Error::ConnectionRejected`], as for a host it does not trust), a
        /// client id in use, a bad address. The run that showed the reset was
        /// on macOS; on another platform the close may surface differently, and
        /// without a 10141 such an attempt would fail at once. Attempts are
        /// paced like the reconnect (1, 2, 3, 5 s ... up to 30 s apart); the
        /// last wait is cut so the last attempt starts as `budget` ends. Each
        /// attempt runs to its own limits (a startup reply waits up to 30 s), and
        /// the last attempt's error is returned, or the 10141 as above.
        /// `budget` must be longer than zero, or the connect fails with
        /// [`Error::InvalidArgument`].
        ///
        /// How the close after a 10141 presents on Linux and Windows, how an
        /// untrusted host and a disabled API present, and what a live account's
        /// restart sends, are not yet probed; see `docs/block-issues.md`.
        ///
        /// # Examples
        ///
        /// ```no_run
        /// # use ibapi::client::blocking::Client;
        /// use std::time::Duration;
        ///
        /// let client = Client::builder()
        ///     .address("127.0.0.1:4002")
        ///     .client_id(100)
        ///     .connect_retry_for(Duration::from_secs(60))
        ///     .connect()
        ///     .expect("TWS did not accept the connection within 60 s");
        /// println!("connected, server version {}", client.server_version());
        /// ```
        pub fn connect_retry_for(mut self, budget: Duration) -> Self {
            self.state.connect_retry = Some(budget);
            self
        }

        /// Cap the messages sent to TWS with a [`RateLimiter`]. Default: no
        /// limit. Pass clones of one limiter to every client connected to the
        /// same gateway; see [`RateLimiter`] for what is counted and how.
        ///
        /// # Examples
        ///
        /// ```no_run
        /// # use ibapi::client::blocking::Client;
        /// use ibapi::RateLimiter;
        ///
        /// let _ = Client::builder()
        ///     .address("127.0.0.1:4002")
        ///     .client_id(100)
        ///     .rate_limiter(RateLimiter::default())
        ///     .connect();
        /// ```
        pub fn rate_limiter(mut self, limiter: RateLimiter) -> Self {
            self.state.rate_limiter = Some(limiter);
            self
        }

        /// Fail a one-shot request, one that returns a value rather than a
        /// subscription, with [`Error::Timeout`] when TWS hasn't answered
        /// within `timeout`. Default: requests answered on their own request id,
        /// such as `historical_data(..).fetch()`, `head_timestamp` and the
        /// option calculations, wait without a limit; the rest fail after 30 s.
        ///
        /// The clock starts when the call does and keeps running across a
        /// reconnect and the resends after it: a reconnect that outlasts the
        /// timeout ends the call with [`Error::Timeout`]. A request TWS can
        /// cancel is cancelled on timeout.
        /// Subscriptions are not affected: bound those with
        /// `collect_to_end_within`. `timeout` must be longer than zero, or the
        /// connect fails with [`Error::InvalidArgument`].
        ///
        /// # Examples
        ///
        /// ```no_run
        /// # use ibapi::client::blocking::Client;
        /// use std::time::Duration;
        ///
        /// let _ = Client::builder()
        ///     .address("127.0.0.1:4002")
        ///     .client_id(100)
        ///     .one_shot_timeout(Duration::from_secs(60))
        ///     .connect();
        /// ```
        pub fn one_shot_timeout(mut self, timeout: Duration) -> Self {
            self.state.one_shot_timeout = Some(timeout);
            self
        }

        /// Set a callback for unsolicited typed messages during the handshake.
        ///
        /// Fires for `OpenOrder`, `OrderStatus`, account updates, and other
        /// frames TWS emits before `next_valid_id` lands. Callback fires on the
        /// initial connect *and* every auto-reconnect handshake.
        ///
        /// # Examples
        ///
        /// ```no_run
        /// # use ibapi::client::blocking::Client;
        /// # use ibapi::StartupMessage;
        /// let _ = Client::builder()
        ///     .address("127.0.0.1:4002")
        ///     .client_id(100)
        ///     .startup_callback(|msg| if let StartupMessage::OpenOrder(o) = msg {
        ///         println!("startup open order: {}", o.order.order_id);
        ///     })
        ///     .connect();
        /// ```
        pub fn startup_callback(mut self, callback: impl Fn(StartupMessage) + Send + Sync + 'static) -> Self {
            self.state.startup_callback = Some(Arc::new(callback));
            self
        }

        /// Establish the connection and return a [`Client`].
        ///
        /// Handshake-time notices are not surfaced to the caller — see
        /// [`connect_with_notice_stream`](Self::connect_with_notice_stream) if
        /// you need them. Post-connect, `client.notice_stream()` still works
        /// for runtime-only unrouted notices.
        ///
        /// # Errors
        ///
        /// [`Error::ClientIdInUse`] when another connection holds the client
        /// id; connect with a different id. Not retried here.
        ///
        /// # Examples
        ///
        /// ```no_run
        /// # use ibapi::client::blocking::Client;
        /// let client = Client::builder()
        ///     .address("127.0.0.1:4002")
        ///     .client_id(100)
        ///     .connect()
        ///     .expect("connection failed");
        /// drop(client);
        /// ```
        pub fn connect(self) -> Result<Client, Error> {
            let broadcaster = Arc::new(NoticeBroadcaster::new());
            self.connect_with_broadcaster(broadcaster)
        }

        /// Establish the connection AND a pre-bound [`NoticeStream`] that
        /// captures handshake-time notices (farm-status 2104/2106/2158,
        /// connectivity 1100/1101/1102, etc.) plus every unrouted notice for
        /// the lifetime of the connection. Survives auto-reconnects.
        ///
        /// # Errors
        ///
        /// [`Error::ClientIdInUse`] when another connection holds the client
        /// id; connect with a different id. Not retried here.
        ///
        /// # Examples
        ///
        /// ```no_run
        /// # use ibapi::client::blocking::Client;
        /// let (client, notices) = Client::builder()
        ///     .address("127.0.0.1:4002")
        ///     .client_id(100)
        ///     .connect_with_notice_stream()
        ///     .expect("connection failed");
        /// for n in notices.iter() {
        ///     println!("{n}");
        /// }
        /// drop(client);
        /// ```
        pub fn connect_with_notice_stream(self) -> Result<(Client, NoticeStream), Error> {
            let broadcaster = Arc::new(NoticeBroadcaster::new());
            let stream = NoticeStream::new(broadcaster.subscribe());
            let client = self.connect_with_broadcaster(broadcaster)?;
            Ok((client, stream))
        }

        fn connect_with_broadcaster(self, broadcaster: Arc<NoticeBroadcaster>) -> Result<Client, Error> {
            Client::connect_with_config(self.state.validate()?, broadcaster)
        }
    }
}

#[cfg(feature = "async")]
pub mod async_impl {
    //! Async `ClientBuilder` for the tokio-backed transport.

    use std::future::Future;
    use std::sync::Arc;
    use std::time::Duration;

    use tokio::io::{AsyncRead, AsyncWrite};
    use tokio::sync::broadcast;

    use super::BuilderState;
    use crate::client::r#async::Client;
    use crate::connection::common::StartupMessage;
    use crate::errors::Error;
    use crate::subscriptions::notice_stream::async_impl::NoticeStream;
    use crate::subscriptions::NoticeEvent;
    use crate::transport::r#async::{Connector, BROADCAST_CHANNEL_CAPACITY};
    use crate::transport::rate_limiter::RateLimiter;

    /// Builder for an async [`Client`]. Acquire via
    /// [`Client::builder`](crate::Client::builder).
    ///
    /// Configurators (`address` or `connector`, `client_id`, `tcp_no_delay`,
    /// `startup_callback`) chain on `self`. Terminate with
    /// [`connect`](Self::connect) or
    /// [`connect_with_notice_stream`](Self::connect_with_notice_stream).
    #[derive(Default)]
    #[must_use = "ClientBuilder does nothing until you call connect() or connect_with_notice_stream()"]
    pub struct ClientBuilder {
        pub(super) state: BuilderState,
        channel_capacity: Option<usize>,
    }

    impl ClientBuilder {
        /// TWS / IB Gateway address, e.g. `"127.0.0.1:4002"`. Required unless
        /// [`connector`](Self::connector) opens the stream instead.
        ///
        /// # Examples
        ///
        /// ```no_run
        /// # async fn run() -> Result<(), ibapi::Error> {
        /// use ibapi::Client;
        /// let _client = Client::builder().address("127.0.0.1:4002").client_id(100).connect().await?;
        /// # Ok(()) }
        /// ```
        pub fn address(mut self, addr: impl Into<String>) -> Self {
            self.state.address = Some(addr.into());
            self
        }

        /// Client id, e.g. `100`. Required.
        ///
        /// # Examples
        ///
        /// ```no_run
        /// # async fn run() -> Result<(), ibapi::Error> {
        /// use ibapi::Client;
        /// let _client = Client::builder().address("127.0.0.1:4002").client_id(100).connect().await?;
        /// # Ok(()) }
        /// ```
        pub fn client_id(mut self, id: i32) -> Self {
            self.state.client_id = Some(id);
            self
        }

        /// Connect over a stream you open, in place of [`address`](Self::address).
        ///
        /// `open` opens one byte stream to TWS or IB Gateway: a TLS or SSH
        /// tunnel, a proxy, or a socket on a target without tokio's `net`, such
        /// as WASI. The client calls it to connect and again on every
        /// reconnect. The client speaks the TWS wire protocol over the stream as it
        /// does over its own TCP socket: framing, handshake, routing, frame
        /// validation and `IBAPI_RAW_CAPTURE_DIR` capture all apply.
        /// [`tcp_no_delay`](Self::tcp_no_delay) does not: set socket options in
        /// `open`. Put a timeout inside `open` if the stream can stall while
        /// opening; [`Client::disconnect`] still ends a reconnect stuck there.
        ///
        /// On wasm targets this is the only way to connect.
        ///
        /// # Errors
        ///
        /// [`Error::InvalidArgument`] from the terminal when
        /// [`address`](Self::address) is also set. An error from `open` fails
        /// [`connect`](Self::connect), or counts as one failed reconnect
        /// attempt.
        ///
        /// # Examples
        ///
        /// ```no_run
        /// # async fn run() -> Result<(), ibapi::Error> {
        /// use ibapi::Client;
        /// use tokio::net::TcpStream;
        ///
        /// let client = Client::builder()
        ///     .connector(|| TcpStream::connect("127.0.0.1:4002"))
        ///     .client_id(100)
        ///     .connect()
        ///     .await?;
        /// drop(client);
        /// # Ok(()) }
        /// ```
        pub fn connector<F, Fut, T>(mut self, open: F) -> Self
        where
            F: Fn() -> Fut + Send + Sync + 'static,
            Fut: Future<Output = std::io::Result<T>> + Send + 'static,
            T: AsyncRead + AsyncWrite + Send + Unpin + 'static,
        {
            self.state.connector = Some(Connector::from_stream(open));
            self
        }

        /// Set `TCP_NODELAY` on the socket. Default: `true`, matching the
        /// official IB clients.
        ///
        /// With Nagle's algorithm on, a small write issued while the previous
        /// segment is still unacknowledged is held back until that ACK arrives —
        /// up to ~40 ms (Linux) or ~200 ms (macOS) against TWS's delayed ACK.
        /// A single request never notices; a burst of orders does, because each
        /// one queues behind the ACK of the one before. Pass `false` only if you
        /// want Nagle's coalescing back.
        /// Ignored with [`connector`](Self::connector); set socket options there.
        ///
        /// # Examples
        ///
        /// ```no_run
        /// # async fn run() -> Result<(), ibapi::Error> {
        /// use ibapi::Client;
        /// let _client = Client::builder().address("127.0.0.1:4002").client_id(100).tcp_no_delay(false).connect().await?;
        /// # Ok(()) }
        /// ```
        pub fn tcp_no_delay(mut self, enabled: bool) -> Self {
            self.state.tcp_no_delay = enabled;
            self
        }

        /// Overrides the reconnection attempt count. Default: 20 attempts
        /// (~7.5 minutes with the capped Fibonacci backoff). Useful when
        /// TWS/IB Gateway may be unreachable for longer, such as when a
        /// scheduled nightly restart needs a manual re-login. `0` disables
        /// reconnection entirely.
        ///
        /// # Examples
        ///
        /// ```no_run
        /// # async fn run() -> Result<(), ibapi::Error> {
        /// use ibapi::Client;
        /// let _client = Client::builder().address("127.0.0.1:4002").client_id(100).max_reconnect_attempts(50).connect().await?;
        /// # Ok(()) }
        /// ```
        pub fn max_reconnect_attempts(mut self, attempts: u32) -> Self {
            self.state.max_reconnect_attempts = Some(attempts);
            self
        }

        /// Remove the reconnection attempt limit: keep retrying (30 s apart
        /// once the backoff caps) until the connection is re-established.
        ///
        /// # Examples
        ///
        /// ```no_run
        /// # async fn run() -> Result<(), ibapi::Error> {
        /// use ibapi::Client;
        /// let _client = Client::builder().address("127.0.0.1:4002").client_id(100).reconnect_forever().connect().await?;
        /// # Ok(()) }
        /// ```
        pub fn reconnect_forever(mut self) -> Self {
            self.state.max_reconnect_attempts = None;
            self
        }

        /// Retry the first connect while TWS turns it away as it did while
        /// restarting, starting attempts for up to `budget`. Default: the
        /// first error fails the connect.
        ///
        /// Live, a restarting paper TWS refused the port for 11 to 19 s, then
        /// accepted one connection, sent notice 10141 ("Paper trading
        /// disclaimer must first be accepted for API connection.") during the
        /// handshake and reset it, then accepted the next attempt at most 15 s
        /// later. No disclaimer dialog was shown. So these are retried:
        ///
        /// - a refused port. TWS that is not running, or whose API is
        ///   disabled, refuses the port too, and the error is the same: those
        ///   are retried for the whole budget as well;
        /// - a connection reset during the handshake;
        /// - any failure of an attempt that delivered notice 10141, whatever
        ///   the close looks like.
        ///
        /// Only a paper account sends 10141, and a client cannot tell its two
        /// forms apart. After two weekday restarts it cleared within 15 s. After
        /// a weekend restart, TWS showed its disclaimer dialog and answered
        /// every connection with 10141 and a reset for at least 19 minutes, as
        /// it does until a person accepts the disclaimer; the attempts then
        /// spend the whole budget. When the budget ends after any attempt
        /// delivered a 10141, the error returned is that notice
        /// ([`Error::Notice`] with code 10141), not the reset or end of file
        /// that followed it: accept the disclaimer in TWS. A live account never
        /// sends 10141, so there only a refused port and a reset are retried.
        ///
        /// Everything else fails at once: a handshake TWS closes
        /// ([`Error::ConnectionRejected`], as for a host it does not trust), a
        /// client id in use, a bad address. The run that showed the reset was
        /// on macOS; on another platform the close may surface differently, and
        /// without a 10141 such an attempt would fail at once. Attempts are
        /// paced like the reconnect (1, 2, 3, 5 s ... up to 30 s apart); the
        /// last wait is cut so the last attempt starts as `budget` ends. Each
        /// attempt runs to its own limits (a startup reply waits up to 30 s), and
        /// the last attempt's error is returned, or the 10141 as above.
        /// `budget` must be longer than zero, or the connect fails with
        /// [`Error::InvalidArgument`].
        ///
        /// How the close after a 10141 presents on Linux and Windows, how an
        /// untrusted host and a disabled API present, and what a live account's
        /// restart sends, are not yet probed; see `docs/block-issues.md`.
        ///
        /// # Examples
        ///
        /// ```no_run
        /// # async fn run() -> Result<(), ibapi::Error> {
        /// use ibapi::Client;
        /// use std::time::Duration;
        ///
        /// let client = Client::builder()
        ///     .address("127.0.0.1:4002")
        ///     .client_id(100)
        ///     .connect_retry_for(Duration::from_secs(60))
        ///     .connect()
        ///     .await?;
        /// println!("connected, server version {}", client.server_version());
        /// # Ok(()) }
        /// ```
        pub fn connect_retry_for(mut self, budget: Duration) -> Self {
            self.state.connect_retry = Some(budget);
            self
        }

        /// Set the per-subscription broadcast channel capacity for market data
        /// and other non-order streams (default 1024).
        ///
        /// Each of these subscriptions reads from a bounded broadcast channel;
        /// a consumer that falls more than `capacity` frames behind has the
        /// oldest frames evicted and receives a
        /// [`Gap::Lagged`](crate::subscriptions::Gap::Lagged)
        /// naming the dropped count. Raise the capacity if your
        /// consumers legitimately fall behind during bursts; the cost is
        /// memory per in-flight subscription.
        ///
        /// Order channels have their own floors, which this setting can raise
        /// but not lower: 1024 per order (`place_order`, `cancel_order`,
        /// `exercise_options`) and per `executions` request, 8192 for
        /// `order_update_stream` and the open/completed-order streams.
        ///
        /// # Examples
        ///
        /// ```no_run
        /// use ibapi::Client;
        /// # async fn run() -> Result<(), ibapi::Error> {
        /// let client = Client::builder()
        ///     .address("127.0.0.1:4002")
        ///     .client_id(100)
        ///     .channel_capacity(8192)
        ///     .connect()
        ///     .await?;
        /// # Ok(()) }
        /// ```
        pub fn channel_capacity(mut self, capacity: usize) -> Self {
            self.channel_capacity = Some(capacity);
            self
        }

        /// Cap the messages sent to TWS with a [`RateLimiter`]. Default: no
        /// limit. Pass clones of one limiter to every client connected to the
        /// same gateway; see [`RateLimiter`] for what is counted and how.
        ///
        /// # Examples
        ///
        /// ```no_run
        /// # async fn run() -> Result<(), ibapi::Error> {
        /// use ibapi::{Client, RateLimiter};
        ///
        /// let _client = Client::builder()
        ///     .address("127.0.0.1:4002")
        ///     .client_id(100)
        ///     .rate_limiter(RateLimiter::default())
        ///     .connect()
        ///     .await?;
        /// # Ok(()) }
        /// ```
        pub fn rate_limiter(mut self, limiter: RateLimiter) -> Self {
            self.state.rate_limiter = Some(limiter);
            self
        }

        /// Fail a one-shot request, one that returns a value rather than a
        /// subscription, with [`Error::Timeout`] when TWS hasn't answered
        /// within `timeout`. Default: requests answered on their own request id,
        /// such as `historical_data(..).fetch()`, `head_timestamp` and the
        /// option calculations, wait without a limit; the rest fail after 30 s.
        ///
        /// The clock starts when the call does and keeps running across a
        /// reconnect and the resends after it: a reconnect that outlasts the
        /// timeout ends the call with [`Error::Timeout`]. A request TWS can
        /// cancel is cancelled on timeout.
        /// Subscriptions are not affected: bound those with
        /// `collect_to_end_within`. `timeout` must be longer than zero, or the
        /// connect fails with [`Error::InvalidArgument`].
        ///
        /// # Examples
        ///
        /// ```no_run
        /// # async fn run() -> Result<(), ibapi::Error> {
        /// use ibapi::Client;
        /// use std::time::Duration;
        ///
        /// let _client = Client::builder()
        ///     .address("127.0.0.1:4002")
        ///     .client_id(100)
        ///     .one_shot_timeout(Duration::from_secs(60))
        ///     .connect()
        ///     .await?;
        /// # Ok(()) }
        /// ```
        pub fn one_shot_timeout(mut self, timeout: Duration) -> Self {
            self.state.one_shot_timeout = Some(timeout);
            self
        }

        /// Set a callback for unsolicited typed messages during the handshake.
        ///
        /// Fires for `OpenOrder`, `OrderStatus`, account updates, and other
        /// frames TWS emits before `next_valid_id` lands. Callback fires on the
        /// initial connect *and* every auto-reconnect handshake.
        ///
        /// # Examples
        ///
        /// ```no_run
        /// # async fn run() -> Result<(), ibapi::Error> {
        /// use ibapi::{Client, StartupMessage};
        /// let _client = Client::builder()
        ///     .address("127.0.0.1:4002")
        ///     .client_id(100)
        ///     .startup_callback(|msg| if let StartupMessage::OpenOrder(o) = msg {
        ///         println!("startup open order: {}", o.order.order_id);
        ///     })
        ///     .connect()
        ///     .await?;
        /// # Ok(()) }
        /// ```
        pub fn startup_callback(mut self, callback: impl Fn(StartupMessage) + Send + Sync + 'static) -> Self {
            self.state.startup_callback = Some(Arc::new(callback));
            self
        }

        /// Establish the connection and return a [`Client`].
        ///
        /// Handshake-time notices are not surfaced to the caller — see
        /// [`connect_with_notice_stream`](Self::connect_with_notice_stream) if
        /// you need them. Post-connect, `client.notice_stream()` still works
        /// for runtime-only unrouted notices.
        ///
        /// # Errors
        ///
        /// [`Error::ClientIdInUse`] when another connection holds the client
        /// id; connect with a different id. Not retried here.
        ///
        /// # Examples
        ///
        /// ```no_run
        /// # async fn run() -> Result<(), ibapi::Error> {
        /// use ibapi::Client;
        /// let client = Client::builder()
        ///     .address("127.0.0.1:4002")
        ///     .client_id(100)
        ///     .connect()
        ///     .await?;
        /// drop(client);
        /// # Ok(()) }
        /// ```
        pub async fn connect(self) -> Result<Client, Error> {
            let (sender, _rx) = broadcast::channel::<NoticeEvent>(BROADCAST_CHANNEL_CAPACITY);
            self.connect_with_sender(sender).await
        }

        /// Establish the connection AND a pre-bound [`NoticeStream`] that
        /// captures handshake-time notices (farm-status 2104/2106/2158,
        /// connectivity 1100/1101/1102, etc.) plus every unrouted notice for
        /// the lifetime of the connection. Survives auto-reconnects.
        ///
        /// # Errors
        ///
        /// [`Error::ClientIdInUse`] when another connection holds the client
        /// id; connect with a different id. Not retried here.
        ///
        /// # Examples
        ///
        /// ```no_run
        /// # async fn run() -> Result<(), ibapi::Error> {
        /// use ibapi::Client;
        /// let (client, mut notices) = Client::builder()
        ///     .address("127.0.0.1:4002")
        ///     .client_id(100)
        ///     .connect_with_notice_stream()
        ///     .await?;
        /// while let Some(n) = notices.next().await {
        ///     println!("{n}");
        /// }
        /// drop(client);
        /// # Ok(()) }
        /// ```
        pub async fn connect_with_notice_stream(self) -> Result<(Client, NoticeStream), Error> {
            let (sender, receiver) = broadcast::channel::<NoticeEvent>(BROADCAST_CHANNEL_CAPACITY);
            let stream = NoticeStream::new(receiver);
            let client = self.connect_with_sender(sender).await?;
            Ok((client, stream))
        }

        async fn connect_with_sender(self, sender: broadcast::Sender<NoticeEvent>) -> Result<Client, Error> {
            if self.channel_capacity == Some(0) {
                // tokio's broadcast::channel panics on capacity 0; fail the
                // build instead, at the seam every other invalid input uses.
                return Err(Error::InvalidArgument("ClientBuilder: channel_capacity must be at least 1".into()));
            }
            let channel_capacity = self.channel_capacity.unwrap_or(BROADCAST_CHANNEL_CAPACITY);
            Client::connect_with_config(self.state.validate()?, sender, channel_capacity).await
        }
    }
}

#[cfg(test)]
#[path = "client_builder_tests.rs"]
mod tests;
