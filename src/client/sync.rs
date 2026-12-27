//! Client implementation for connecting to and communicating with TWS and IB Gateway.
//!
//! The Client provides the main interface for establishing connections, sending requests,
//! and receiving responses from the Interactive Brokers API. It manages message routing,
//! subscriptions, and maintains the connection state.

use std::fmt::Debug;
use std::sync::Arc;
use std::time::Duration;

use log::debug;
use time::OffsetDateTime;
use time_tz::Tz;

use crate::accounts::common::split_account_list;
use crate::client::builders::client_builder::sync_impl::ClientBuilder;
use crate::client::builders::client_builder::ClientConfig;
use crate::common::request_helpers::{OneShotKind, OneShotTimeout};
use crate::connection::{sync::Connection, ConnectionMetadata};
use crate::errors::Error;
use crate::market_data::historical::HistoricalPacer;
use crate::messages::OutgoingMessages;
use crate::transport::sync::NoticeBroadcaster;
use crate::transport::{InternalSubscription, MessageBus, TcpMessageBus};

use super::id_generator::ClientIdManager;
use super::ids::{OrderId, RequestId};
use super::server_assigned::{ServerAssigned, ServerVersion};

// Client

/// TWS API Client. Manages the connection to TWS or Gateway.
/// Tracks some global information such as server version and server time.
/// Supports generation of order ids.
pub struct Client {
    /// IB server version, shared with the transport so a reconnect updates it.
    server_version: Arc<ServerVersion>,
    pub(crate) connection_time: Option<OffsetDateTime>,
    pub(crate) time_zone: Option<&'static Tz>,
    handshake_managed_accounts: Vec<String>,
    pub(crate) message_bus: Arc<dyn MessageBus>,

    client_id: i32,                   // ID of client.
    id_manager: Arc<ClientIdManager>, // Manages request and order ID generation
    /// `ClientBuilder::one_shot_timeout` / `no_one_shot_timeout`.
    one_shot_timeout: OneShotTimeout,
    /// `ClientBuilder::historical_pacer`; `None` paces nothing.
    historical_pacer: Option<HistoricalPacer>,
}

impl Client {
    /// Establishes a connection to TWS or Gateway with no extra configuration.
    ///
    /// One-liner shortcut equivalent to
    /// `Client::builder().address(address).client_id(client_id).connect()`. For
    /// `tcp_no_delay`, startup callbacks, or a pre-bound `NoticeStream`, use
    /// [`Client::builder`] instead.
    ///
    /// # Arguments
    /// * `address`   - address of server. e.g. 127.0.0.1:4002
    /// * `client_id` - id of client. e.g. 100
    ///
    /// # Errors
    ///
    /// [`Error::ClientIdInUse`] when another connection holds `client_id`;
    /// connect with a different id. [`Error::PaperDisclaimerNotAccepted`] when
    /// a paper TWS is not taking API sessions yet; accept its disclaimer, or
    /// use `ClientBuilder::connect_retry_for`. Neither is retried here.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    ///
    /// println!("server_version: {}", client.server_version());
    /// println!("connection_time: {:?}", client.connection_time());
    /// println!("next_order_id: {}", client.next_order_id());
    /// ```
    pub fn connect(address: &str, client_id: i32) -> Result<Client, Error> {
        Self::builder().address(address).client_id(client_id).connect()
    }

    /// Begin a fluent connection builder.
    ///
    /// See [`ClientBuilder`] for the configurators (`address`, `client_id`,
    /// `tcp_no_delay`, `startup_callback`) and the two terminals
    /// (`connect`, `connect_with_notice_stream`).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    ///
    /// let client = Client::builder()
    ///     .address("127.0.0.1:4002")
    ///     .client_id(100)
    ///     .tcp_no_delay(true)
    ///     .connect()
    ///     .expect("connection failed");
    /// drop(client);
    /// ```
    pub fn builder() -> ClientBuilder {
        ClientBuilder::default()
    }

    /// Internal entry point shared by `Client::connect` and `ClientBuilder`.
    /// Builds the `Connection`, wraps it in a `TcpMessageBus`, and kicks off
    /// the dispatcher thread.
    pub(crate) fn connect_with_config(config: ClientConfig, notice_broadcaster: Arc<NoticeBroadcaster>) -> Result<Client, Error> {
        let connection = Connection::connect_retrying(config.connection, notice_broadcaster, config.connect_retry)?;
        let connection_metadata = connection.connection_metadata();

        let message_bus = Arc::new(TcpMessageBus::new(connection));

        let mut client = Client::new(connection_metadata, message_bus.clone())?;
        client.one_shot_timeout = config.one_shot_timeout;
        client.historical_pacer = config.historical_pacer;

        // Share the state TWS assigns (order-id floor, server version) with the
        // bus, which refreshes it; must be installed before the
        // dispatcher thread starts.
        message_bus.set_server_assigned(client.server_assigned());
        if let Some(limiter) = config.rate_limiter {
            message_bus.set_rate_limiter(limiter);
        }

        // Starts thread to read messages from TWS
        message_bus.process_messages()?;

        Ok(client)
    }

    fn new(connection_metadata: ConnectionMetadata, message_bus: Arc<dyn MessageBus>) -> Result<Client, Error> {
        let client = Client {
            server_version: Arc::new(ServerVersion::new(connection_metadata.server_version)),
            connection_time: connection_metadata.connection_time,
            time_zone: connection_metadata.time_zone,
            handshake_managed_accounts: split_account_list(&connection_metadata.managed_accounts),
            message_bus,
            client_id: connection_metadata.client_id,
            id_manager: Arc::new(ClientIdManager::new(connection_metadata.next_order_id)?),
            one_shot_timeout: OneShotTimeout::Unset,
            historical_pacer: None,
        };

        Ok(client)
    }

    /// The state TWS assigns, sharing this client's, for the transport to refresh.
    fn server_assigned(&self) -> ServerAssigned {
        ServerAssigned {
            order_ids: self.id_manager.clone(),
            server_version: self.server_version.clone(),
        }
    }

    /// Returns the ID assigned to the [Client].
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// println!("client id: {}", client.client_id());
    /// ```
    pub fn client_id(&self) -> i32 {
        self.client_id
    }

    /// Returns the next order ID and advances the sequence.
    ///
    /// The client maintains a sequence of order IDs. Each call consumes one; a later
    /// call returns a higher ID.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let first = client.next_order_id();
    /// let second = client.next_order_id();
    /// assert!(second > first, "each call consumes an id");
    /// ```
    pub fn next_order_id(&self) -> i32 {
        self.id_manager.next_order_id().value()
    }

    /// Returns the ID the next call to [`next_order_id`](Self::next_order_id) would return,
    /// without reserving it.
    ///
    /// The value reflects IDs this client has allocated or placed and next-valid-ID updates
    /// from TWS. It is a snapshot: any allocation on this client, order builders included, or a
    /// later TWS update can advance it. It is safe to plan a range of IDs from it only when
    /// every order ID comes from your own allocator: the order builders, OCA groups and
    /// exercise requests call `next_order_id` themselves and can take an ID inside your range,
    /// which TWS would treat as a modify of the other order.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let peeked = client.peek_next_order_id();
    /// assert_eq!(client.next_order_id(), peeked, "peeking does not reserve the id");
    /// ```
    pub fn peek_next_order_id(&self) -> i32 {
        self.id_manager.current_order_id()
    }

    /// The pacer installed with `ClientBuilder::historical_pacer`, if any.
    pub(crate) fn historical_pacer(&self) -> Option<&HistoricalPacer> {
        self.historical_pacer.as_ref()
    }

    /// How long a request-id one-shot of `kind` waits for TWS's answer; `None`
    /// waits without a limit. Read through `request_helpers::one_shot_deadline`.
    pub(crate) fn one_shot_bound(&self, kind: OneShotKind) -> Option<Duration> {
        self.one_shot_timeout.request_id(kind)
    }

    /// How long a shared one-shot (answered without a request id) waits for
    /// TWS's answer. `no_one_shot_timeout` keeps the default bound, since a TWS
    /// error can't end the wait. Callers treat a value past the clock's range
    /// (such as `Duration::MAX`) as no deadline.
    pub(crate) fn one_shot_wait(&self) -> Duration {
        self.one_shot_timeout.shared()
    }

    /// The bound set with `ClientBuilder::one_shot_timeout`; `None` when the
    /// client keeps the defaults or set `no_one_shot_timeout`.
    pub(crate) fn one_shot_fixed(&self) -> Option<Duration> {
        self.one_shot_timeout.fixed()
    }

    /// Allocates a request ID for a request this crate sends.
    pub(crate) fn mint_request_id(&self) -> RequestId {
        self.id_manager.next_request_id()
    }

    /// The client's request- and order-ID generators: the one way in for
    /// minting, reserving and reading ids.
    pub(crate) fn id_manager(&self) -> &ClientIdManager {
        &self.id_manager
    }

    /// Returns the version of the TWS API server to which the client is connected,
    /// as negotiated in the connection handshake. Updated when the client
    /// reconnects, since the gateway may come back on a different build.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let server_version = client.server_version();
    /// println!("Connected to TWS server version: {server_version:?}");
    /// ```
    pub fn server_version(&self) -> i32 {
        self.server_version.get()
    }

    /// Returns the gateway's clock reading when the client connected, or
    /// `None` if the zone is unrecognized (see [`time_zone`](Self::time_zone))
    /// or the reading is malformed.
    ///
    /// From the initial connection; a reconnect doesn't update it.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// match client.connection_time() {
    ///     Some(time) => println!("gateway clock at connect: {time}"),
    ///     None => println!("gateway clock unavailable"),
    /// }
    /// ```
    pub fn connection_time(&self) -> Option<OffsetDateTime> {
        self.connection_time
    }

    /// Returns the time zone of the gateway host, from the connection handshake.
    ///
    /// The type is [`ibapi::Tz`](crate::Tz), a re-export of `time_tz::Tz`; its name and time
    /// conversions are on the [`ibapi::TimeZone`](crate::TimeZone) trait, also re-exported, so a
    /// caller needs no `time_tz` dependency of its own.
    ///
    /// Informational: the crate does not convert any data with it. `None` if
    /// the gateway sent a name that no alias or IANA zone matches (logged as a
    /// warning at connect). Map such a name with
    /// [`register_timezone_alias`](crate::register_timezone_alias). See
    /// [Gateway Time Zone](https://github.com/wboayue/rust-ibapi/blob/main/docs/troubleshooting.md#gateway-time-zone).
    ///
    /// From the initial connection; a reconnect doesn't update it.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::TimeZone; // for name()
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// match client.time_zone() {
    ///     Some(tz) => println!("gateway time zone: {}", tz.name()),
    ///     None => println!("gateway time zone not recognized"),
    /// }
    /// ```
    pub fn time_zone(&self) -> Option<&'static Tz> {
        self.time_zone
    }

    /// Returns the accounts TWS sent when the client connected, with no round
    /// trip. Empty if TWS sent none.
    ///
    /// From the initial connection; a reconnect doesn't update it. For the
    /// current list, call [`managed_accounts`](Self::managed_accounts).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// for account in client.handshake_managed_accounts() {
    ///     println!("account: {account}");
    /// }
    /// ```
    pub fn handshake_managed_accounts(&self) -> &[String] {
        &self.handshake_managed_accounts
    }

    /// Returns a decoder context for this client
    pub(crate) fn decoder_context(&self) -> crate::subscriptions::DecoderContext {
        crate::subscriptions::DecoderContext::new(self.server_version())
    }

    /// Returns true if the client is currently connected to TWS/IB Gateway.
    ///
    /// This method checks if the underlying connection to TWS or IB Gateway is active.
    /// Returns false if the connection has been lost, shut down, or reset.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    ///
    /// if client.is_connected() {
    ///     println!("Client is connected to TWS/Gateway");
    /// } else {
    ///     println!("Client is not connected");
    /// }
    /// ```
    pub fn is_connected(&self) -> bool {
        self.message_bus.is_connected()
    }

    /// TWS's link to IB and the data farms, as TWS's notices and the transport
    /// report them: a snapshot of [`LinkState`](crate::notices::LinkState).
    ///
    /// The client applies each global notice before the notice stream
    /// delivers it, so on a notice from the stream the state already includes
    /// it; the notice stream is the way to be told of a change. A link in
    /// `TwsLink::Unknown` has reported nothing since the session began, which
    /// is what a healthy session looks like: how long to distrust it is the
    /// caller's choice. A session that connects during an outage reads
    /// `TwsLink::Lost` from the 2110 TWS sends in its handshake. Key a cache of
    /// conclusions on `(session, epoch)`; see [`LinkState`](crate::notices::LinkState).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::notices::TwsLink;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let mut learned_at = None;
    ///
    /// for event in client.notice_stream().iter() {
    ///     let link = client.link_state();
    ///     if learned_at.is_some_and(|key| key != (link.session, link.epoch)) {
    ///         println!("[{event}] link changed: drop what the old link taught");
    ///     }
    ///     learned_at = Some((link.session, link.epoch));
    ///     match link.tws {
    ///         TwsLink::Up => println!("TWS reports its link to IB up"),
    ///         TwsLink::Lost { since } => println!("link to IB lost {:?} ago", since.elapsed()),
    ///         TwsLink::Unknown { since } => println!("nothing reported for {:?}", since.elapsed()),
    ///         _ => println!("{:?}", link.tws),
    ///     }
    ///     println!("farms: {:?}, data lost {} times", link.farms, link.data_losses);
    /// }
    /// ```
    pub fn link_state(&self) -> crate::notices::LinkState {
        self.message_bus.link_state()
    }

    /// Returns the socket generation and completed TWS-to-IB link outages
    /// together, under the same lock that applies notices.
    ///
    /// The count advances when 1101 or 1102 follows a loss reported by
    /// 1100 or 2110 on that socket. Repeated loss notices during one outage
    /// count once. The transport clears the pending loss and count when
    /// it reports a socket drop or opens another socket.
    ///
    /// Compare readings from the same client to detect a completed outage
    /// even if you missed its notices. A different generation marks a socket
    /// change. A higher count within one generation marks a completed outage.
    ///
    /// # Examples
    ///
    /// ```
    /// # fn check(client: &ibapi::client::blocking::Client, previous: ibapi::notices::RestoredOutages) {
    /// let current = client.restored_outages();
    /// if current.socket != previous.socket {
    ///     println!("API socket changed. Completed outages on the new socket: {}", current.count);
    /// } else if current.count > previous.count {
    ///     println!("{} link outages ended since the last check", current.count - previous.count);
    /// }
    /// # }
    /// ```
    pub fn restored_outages(&self) -> crate::notices::RestoredOutages {
        self.message_bus.restored_outages()
    }

    /// Blocks until the client is connected to TWS/IB Gateway again, so a
    /// stream loop can resubscribe after [`Error::is_connection_lost`].
    ///
    /// Returns `Ok(())` at once while connected. While the client is
    /// reconnecting it blocks until the reconnect finishes, which with
    /// `ClientBuilder::reconnect_forever` may be never.
    ///
    /// # Errors
    ///
    /// - [`Error::ConnectionFailed`] if the reconnect gave up after its last attempt.
    /// - [`Error::Shutdown`] if the client was shut down.
    ///
    /// Both are terminal: every later request fails with the same error.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::prelude::*;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let contract = Contract::stock("AAPL").build();
    ///
    /// loop {
    ///     let subscription = match client.realtime_bars(&contract).subscribe() {
    ///         Ok(subscription) => subscription,
    ///         Err(e) if e.is_connection_lost() => {
    ///             client.wait_connected().expect("reconnect gave up");
    ///             continue;
    ///         }
    ///         Err(e) => panic!("request failed: {e}"),
    ///     };
    ///     // ... read until a connection-lost error, wait_connected, loop
    /// #   break;
    /// }
    /// ```
    pub fn wait_connected(&self) -> Result<(), Error> {
        self.message_bus.wait_connected(None)
    }

    /// Streams items from the subscription `open` returns, resubscribing after
    /// each transport reconnect: the packaged form of the
    /// [`Error::is_connection_lost`] → [`wait_connected`](Self::wait_connected) → resubscribe loop.
    ///
    /// Yields the same `Result<SubscriptionItem<T>, Error>` items as the subscription. When the
    /// connection drops, it drops the dead subscription, waits for the reconnect, calls `open`
    /// again, and yields [`SubscriptionItem::Gap`](crate::subscriptions::SubscriptionItem::Gap)`(`[`Gap::Reconnected`](crate::subscriptions::Gap::Reconnected)`)`
    /// before the new subscription's first item. Data from the outage is missing. A first `open` that
    /// fails with a lost connection is retried too, without a gap.
    ///
    /// It ends after yielding any other error, the error `wait_connected` returns when the
    /// reconnect gave up, or when the subscription itself ends (a snapshot that finished).
    ///
    /// Historical bars with live updates (`subscribe_with_updates`) also come back after an
    /// outage that ends the request without dropping the connection. When the request's HMDS
    /// farm breaks, TWS sends error 10182
    /// ([`LIVE_UPDATES_DISCONNECTED_CODE`](crate::notices::LIVE_UPDATES_DISCONNECTED_CODE)) and never
    /// serves that request again. The wrapper logs the 10182 at `warn`, waits until TWS reports
    /// a recovery, calls `open` again, and yields
    /// [`Gap::LiveUpdatesLost`](crate::subscriptions::Gap::LiveUpdatesLost) before the new
    /// request's first item. Its `Bars` hold the outage's bars and overlap the bars already
    /// received: replace them, don't append. The recoveries probed are the 1102 and the HMDS
    /// farm's OK; a 1101, or a broken farm going inactive, is treated the same, unprobed.
    /// It reads them from [`link_state`](Self::link_state), so a lagging notice stream
    /// does not hide one.
    ///
    /// The wait has no time limit: a request sent before TWS recovers is held until it does,
    /// and in the probe where TWS reported no recovery it answered no request for 27 minutes.
    /// The blocking iterator waits inside `next()`; to stop it,
    /// [`disconnect`](Self::disconnect) the client from another thread, which ends the stream
    /// with an error. A reconnect while waiting reopens with
    /// [`Gap::Reconnected`](crate::subscriptions::Gap::Reconnected), as above (live:
    /// 2026-11-30, TWS 223; `docs/wire-facts/market-data.md#keep-up-to-date-bars-after-an-internet-cut`).
    ///
    /// [`filter_data`](crate::subscriptions::SubscriptionItemIterExt::filter_data) drops notices and the gap; match the
    /// items to see it.
    ///
    /// `T` must be [`Resubscribable`](crate::subscriptions::Resubscribable): order streams are not,
    /// so a resubscribe can't place or cancel again. After a resubscribe the caller sees:
    ///
    /// | Stream | After the gap |
    /// |---|---|
    /// | market data, realtime bars, tick-by-tick, news bulletins | new data only |
    /// | market depth | the book rebuilt from scratch: reset yours on the gap |
    /// | historical bars, `subscribe_with_updates` | the initial bars again (duplicates) |
    /// | historical bars, `subscribe` | the whole request again, `Bars` then `End`, if cut before `End`; the stream ends after `End` |
    /// | account, position, PnL, account summary | the initial snapshot again |
    /// | scanner | a fresh scan |
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::prelude::*;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let contract = Contract::stock("AAPL").build();
    ///
    /// for item in client.resubscribing(|| client.realtime_bars(&contract).subscribe()) {
    ///     match item {
    ///         Ok(SubscriptionItem::Data(bar)) => println!("{bar:?}"),
    ///         Ok(SubscriptionItem::Gap(Gap::Reconnected)) => println!("reconnected; bars from the outage are missing"),
    ///         Ok(SubscriptionItem::Gap(gap)) => println!("gap: {gap}"),
    ///         Ok(SubscriptionItem::Notice(n)) => println!("notice: {n}"),
    ///         Err(e) => panic!("stream ended: {e}"),
    ///     }
    /// }
    /// ```
    ///
    /// Order streams don't compile:
    ///
    /// ```compile_fail,E0277
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    /// use ibapi::orders::Order;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let (contract, order) = (Contract::stock("AAPL").build(), Order::default());
    /// let _ = client.resubscribing(|| client.place_order(1, &contract, &order));
    /// ```
    pub fn resubscribing<T, F>(&self, open: F) -> crate::subscriptions::Resubscribing<'_, T, F>
    where
        T: crate::subscriptions::Resubscribable,
        F: FnMut() -> Result<crate::subscriptions::sync::Subscription<T>, Error>,
    {
        crate::subscriptions::Resubscribing::new(self, open)
    }

    /// Resubscribes like [`Self::resubscribing`] and also yields interruption notices.
    ///
    /// For keep-up-to-date historical bars, a TWS 10182 notice arrives as
    /// [`ResubscriptionItem::Interrupted`](crate::subscriptions::ResubscriptionItem::Interrupted)
    /// after the request's earlier items and before recovery can reopen it. The event
    /// includes the ended request's transport session, the counter
    /// [`LinkState::session`](crate::notices::LinkState::session) reports. The reopened request
    /// still starts with a gap, wrapped like other items in
    /// [`ResubscriptionItem::Item`](crate::subscriptions::ResubscriptionItem::Item).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::historical::{BarSize, ToDuration};
    /// use ibapi::subscriptions::ResubscriptionItem;
    ///
    /// # fn run(client: &Client) -> Result<(), ibapi::Error> {
    /// let contract = Contract::stock("AAPL").build();
    /// let events = client.resubscribing_with_interruptions(|| {
    ///     client.historical_data(&contract, BarSize::Min).duration(1.days()).subscribe_with_updates()
    /// });
    /// for event in events {
    ///     match event? {
    ///         ResubscriptionItem::Interrupted { notice, session } => eprintln!("session {session}: {notice}"),
    ///         item => println!("{item:?}"),
    ///     }
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub fn resubscribing_with_interruptions<T, F>(&self, open: F) -> crate::subscriptions::ResubscribingEvents<'_, T, F>
    where
        T: crate::subscriptions::Resubscribable,
        F: FnMut() -> Result<crate::subscriptions::sync::Subscription<T>, Error>,
    {
        crate::subscriptions::ResubscribingEvents::new(self, open)
    }

    /// Cleanly shuts down the message bus.
    ///
    /// All outstanding [`Subscription`](crate::subscriptions::Subscription)s see their channels
    /// close and their `next()` calls return `None`. Background worker threads are joined
    /// before this returns.
    ///
    /// Call this before dropping the final `Arc<Client>` if any spawned
    /// threads hold that `Arc` — otherwise `Drop` never runs and those
    /// threads block forever in `subscription.next()`.
    ///
    /// Safe to call multiple times.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// // ... use client, spawn threads holding Arc<Client> ...
    /// client.disconnect();
    /// ```
    pub fn disconnect(&self) {
        self.message_bus.ensure_shutdown();
    }

    /// Subscribe to globally routed IB notices (notices with no `request_id` —
    /// connectivity codes 1100/1101/1102, farm-status 2104/2105/2106/2107/2108,
    /// and any other unrouted error/warning).
    ///
    /// Each call returns a fresh, independent [`NoticeStream`](crate::notices::NoticeStream);
    /// late subscribers do not see prior notices. The stream ends when the client shuts
    /// down; one created after shutdown is already ended.
    ///
    /// It yields [`NoticeEvent`](crate::notices::NoticeEvent): TWS's notices, plus
    /// the client's own events, a gap in the stream (reconnect, or async lag) and a
    /// frame it could not deliver.
    ///
    /// Per-subscription notices (codes carrying a real `request_id`) are not
    /// delivered here — they reach their owning subscription as
    /// [`SubscriptionItem::Notice`](crate::subscriptions::SubscriptionItem::Notice)
    /// (see [`Subscription::next`](crate::client::blocking::Subscription::next)).
    ///
    /// Code 100 ("Max rate of messages per second has been exceeded") is delivered here
    /// whatever id its frame carries, and
    /// [`Notice::request_id`](crate::notices::Notice::request_id) is `None`. On the paper
    /// Gateway the id was the wire type of the message that went over the rate (209 for
    /// contract details, 259 for market data type requests), not a request or an order; the
    /// client reads no code-100 id as one, and does not keep the message type. With the
    /// gateway set to reject messages above the rate, TWS sends one for each breach and closes
    /// the connection after the third (live: 2026-12-10, paper).
    ///
    /// # Note on handshake-time notices
    ///
    /// Notices emitted during the connection handshake — the typical
    /// 2104/2106/2158 farm-status burst that arrives before `connect` returns —
    /// will not be observed by a `NoticeStream` created afterwards. Use
    /// [`ClientBuilder::connect_with_notice_stream`](crate::client::blocking::ClientBuilder::connect_with_notice_stream)
    /// to capture those (the pre-bound stream covers handshake AND post-connect
    /// notices, and survives auto-reconnects).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::notices::NoticeEvent;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let stream = client.notice_stream();
    /// for event in stream.iter() {
    ///     match event {
    ///         NoticeEvent::Notice(notice) if notice.is_system_message() => println!("system: {notice}"),
    ///         NoticeEvent::Notice(notice) if notice.is_informational() => println!("info: {notice}"),
    ///         NoticeEvent::Notice(notice) => eprintln!("error: {notice}"),
    ///         NoticeEvent::Gap(gap) => println!("gap: {gap}"),
    ///         NoticeEvent::DroppedFrame(frame) => eprintln!("dropped: {frame}"),
    ///     }
    /// }
    /// ```
    pub fn notice_stream(&self) -> crate::subscriptions::notice_stream::sync_impl::NoticeStream {
        self.message_bus.notice_subscribe()
    }

    // == Internal Use ==

    #[cfg(test)]
    pub(crate) fn stubbed(message_bus: Arc<dyn MessageBus>, server_version: i32) -> Client {
        Client {
            server_version: Arc::new(ServerVersion::new(server_version)),
            connection_time: None,
            time_zone: None,
            handshake_managed_accounts: Vec::new(),
            message_bus,
            client_id: 100,
            id_manager: Arc::new(ClientIdManager::new(crate::common::test_utils::helpers::TEST_ORDER_ID_SEED).expect("sub-floor test seed")),
            one_shot_timeout: OneShotTimeout::Unset,
            historical_pacer: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_client_id(mut self, client_id: i32) -> Client {
        self.client_id = client_id;
        self
    }

    /// [`stubbed`](Self::stubbed) with `ClientBuilder::one_shot_timeout` set.
    #[cfg(test)]
    pub(crate) fn with_one_shot_timeout(mut self, timeout: std::time::Duration) -> Client {
        self.one_shot_timeout = OneShotTimeout::Fixed(timeout);
        self
    }

    /// [`stubbed`](Self::stubbed) with `ClientBuilder::historical_pacer` set.
    #[cfg(test)]
    pub(crate) fn with_historical_pacer(mut self, pacer: HistoricalPacer) -> Client {
        self.historical_pacer = Some(pacer);
        self
    }

    /// [`stubbed`](Self::stubbed) with `ClientBuilder::no_one_shot_timeout` set.
    #[cfg(test)]
    pub(crate) fn without_one_shot_timeout(mut self) -> Client {
        self.one_shot_timeout = OneShotTimeout::Unbounded;
        self
    }

    pub(crate) fn send_request(&self, request_id: RequestId, message: Vec<u8>) -> Result<InternalSubscription, Error> {
        debug!("send_message({request_id:?})");
        self.message_bus.send_request(request_id, &message)
    }

    pub(crate) fn send_order(&self, order_id: OrderId, message: Vec<u8>) -> Result<InternalSubscription, Error> {
        debug!("send_order({order_id:?})");
        self.message_bus.send_order_request(order_id, &message)
    }

    pub(crate) fn send_message(&self, message: Vec<u8>) -> Result<(), Error> {
        debug!("send_message()");
        self.message_bus.send_message(&message)
    }

    /// Creates a subscription for order updates if one is not already active.
    pub(crate) fn create_order_update_subscription(&self) -> Result<InternalSubscription, Error> {
        self.message_bus.create_order_update_subscription()
    }

    /// Sends request for the next valid order id.
    pub(crate) fn send_shared_request(&self, message_id: OutgoingMessages, message: Vec<u8>) -> Result<InternalSubscription, Error> {
        self.message_bus.send_shared_request(message_id, &message)
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        debug!("dropping basic client");
        self.message_bus.ensure_shutdown();
    }
}

impl Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client")
            .field("server_version", &self.server_version())
            .field("connection_time", &self.connection_time)
            .field("client_id", &self.client_id)
            .finish()
    }
}

#[cfg(test)]
#[path = "sync_tests.rs"]
mod tests;
