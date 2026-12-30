//! Asynchronous implementation of order management functionality

use crate::common::request_helpers::{self, expect_proto};
use crate::messages::OutgoingMessages;
use crate::orders::OrderId;
use crate::subscriptions::{Subscription, SubscriptionItem, SubscriptionItemStreamExt};
use crate::{Client, Error};
use futures::{FutureExt, StreamExt};

use std::time::{Duration, Instant};

use super::common::fill::FillTracker;
use super::common::lookup::{lookup_wait, recheck_delay, OrderKey};
use super::common::what_if::WhatIfReply;
use super::common::{decoders, encoders, verify};
use super::*;
use crate::common::deadline::deadline_after;

impl Client {
    /// Restricts order and execution queries to a specific API socket.
    ///
    /// Pass [`RestoredOutages::socket`](crate::notices::RestoredOutages::socket) as read
    /// from [`Client::restored_outages`] on this client, not [`LinkState::session`](crate::notices::LinkState::session),
    /// which counts something else. Each request checks the socket under the same gate that
    /// excludes a reconnect, and writes nothing if it fails. While a reconnect is in progress it
    /// returns [`Error::Reconnecting`]. Once the socket has been replaced it returns
    /// [`Error::SocketReplaced`], which never clears on this handle: read a new `socket` and
    /// restart the recovery rather than resend. A handle whose socket is already gone can still
    /// get `Reconnecting` mid-reconnect; the resend after `wait_connected` then returns
    /// `SocketReplaced`.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::Client;
    ///
    /// # async fn reconcile(client: &Client) -> Result<(), ibapi::Error> {
    /// let expected_socket = client.restored_outages().socket;
    /// let orders = client.on_socket(expected_socket).open_orders().await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn on_socket(&self, socket: u64) -> OrderRequests<'_, Self> {
        OrderRequests {
            client: self,
            expected_socket: Some(socket),
        }
    }

    /// Start building an order for the given contract
    ///
    /// This is the primary API for creating orders, providing a fluent interface
    /// that guides you through the order creation process.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::Client;
    /// use ibapi::contracts::Contract;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///     let contract = Contract::stock("AAPL").build();
    ///
    ///     let order_id = client.order(&contract)
    ///         .buy(100)
    ///         .limit(50.0)
    ///         .submit().await.expect("order submission failed");
    /// }
    /// ```
    pub fn order<'a>(&'a self, contract: &'a Contract) -> OrderBuilder<ClientBound<'a, Self>> {
        OrderBuilder::new(self, contract)
    }

    /// Subscribes to order update events. Only one subscription can be active at a time.
    ///
    /// Order-bound TWS errors and warnings (e.g. rejections, code 399 order
    /// messages) arrive as [`SubscriptionItem::Notice`](crate::subscriptions::SubscriptionItem),
    /// not as [`OrderUpdate`] variants. They surface via `next()` as below;
    /// `filter_data()` drops them (logging at `warn!` level), so match on
    /// notices explicitly when monitoring fire-and-forget orders for rejection.
    ///
    /// To pair a [`CommissionAndFeesReport`] with the
    /// [`ExecutionData`] it belongs to, join on
    /// `execution_id` — the commission follows its execution and shares that key. See
    /// the [`CommissionAndFeesReport`] docs for the idiom.
    ///
    /// The stream carries this client's live executions and the first commission
    /// report for each. [`executions`](Self::executions) replies, and the
    /// commission reports inside them, reach only the request. On a master
    /// client, another client's commission reports do not reach it.
    ///
    /// # Gaps and recovery
    ///
    /// TWS does not replay order events, so two situations leave a gap the
    /// stream cannot fill on its own:
    ///
    /// - **Reconnect.** The stream survives the client's automatic reconnects:
    ///   the same subscription keeps delivering once the connection returns,
    ///   but updates TWS emitted during the outage are lost. Once the new
    ///   session is live, the stream yields one [`SubscriptionItem::Gap`]
    ///   carrying [`Gap::Reconnected`](crate::subscriptions::Gap::Reconnected)
    ///   to mark the gap. A data-only reader does not see it: `filter_data()` drops it, as it drops every gap.
    ///   Watch [`Self::notice_stream`] for the connectivity notices (codes
    ///   1100 connectivity lost, 1101 restored with data lost, 1102 restored
    ///   with data maintained, 1300 socket reset). An IB-side outage (1100,
    ///   then 1101/1102) leaves the socket up and yields no gap here, so
    ///   reconcile on those notices too.
    ///   During an IB outage the socket stays up, and a 1104 naming orders
    ///   TWS has not created yet also arrives on `order_update_stream` itself,
    ///   one copy per 1104 frame;
    ///   [`Notice::pending_order_ids`](crate::notices::Notice::pending_order_ids) reads its ids.
    /// - **Error.** An `Err` item ends the stream; every later call returns
    ///   `None`. A frame that fails to decode is a bug in TWS or this crate,
    ///   so it is surfaced rather than skipped.
    ///
    /// Client shutdown (disconnect, drop, or a reconnect that gives up) also
    /// ends the stream; after it, `order_update_stream` returns
    /// [`Error::Shutdown`].
    ///
    /// After an error, drop the ended subscription (and any clones) and call
    /// `order_update_stream` again; while one is held, a second call
    /// returns [`Error::AlreadySubscribed`].
    /// After a reconnect, the existing subscription is still live. In both
    /// cases, rebuild state from snapshots. During an internet outage, wait
    /// for the 1102 first: TWS holds the open-orders and executions replies
    /// until its data farms return, and completed orders come back empty
    /// (`docs/wire-facts/orders.md#order-and-execution-lists-during-an-internet-cut`).
    ///
    /// 1. [`Self::open_orders`]: this client's open orders and their statuses.
    ///    Not [`Self::all_open_orders`]: it also lists other clients' orders,
    ///    and TWS raises this client's next valid order id past the highest
    ///    id it lists (the client raises its own counter to match).
    /// 2. [`Self::completed_orders`]`(ApiOnly::No)`: orders that filled or were
    ///    cancelled during the gap.
    /// 3. [`Self::executions`] with a default [`ExecutionFilter`]: fills and
    ///    their commissions. The default covers the current day only; set
    ///    `last_n_days` when the gap may span midnight, as the daily gateway
    ///    reset does. TWS may then never send the end marker, so bound the read
    ///    (see [`ExecutionFilter::last_n_days`]).
    ///
    /// `completed_orders` and `executions` cover every client's orders, while
    /// this stream reports only this client's. Keep the entries whose `order.client_id` /
    /// `execution.client_id` matches, or state will hold orders the stream
    /// never updates.
    ///
    /// Take the snapshots once the stream is live again (on
    /// `Gap::Reconnected`, or once the new subscription exists), so no event falls
    /// between the two. An event can then arrive both ways; apply updates
    /// idempotently, keyed by `perm_id` for orders and `execution_id` for fills.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::prelude::*;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///     let mut stream = client.order_update_stream().await.expect("failed to create stream");
    ///     while let Some(item) = stream.next().await {
    ///         match item {
    ///             Ok(SubscriptionItem::Data(OrderUpdate::OrderStatus(s))) => println!("status: {s:?}"),
    ///             Ok(SubscriptionItem::Data(update)) => println!("update: {update:?}"),
    ///             Ok(SubscriptionItem::Notice(notice)) if notice.is_order_rejection() => {
    ///                 eprintln!("order {:?} rejected: {}", notice.request_id, notice.message);
    ///             }
    ///             Ok(SubscriptionItem::Notice(notice)) if notice.is_error() => {
    ///                 eprintln!("order {:?} error: {}", notice.request_id, notice.message);
    ///             }
    ///             Ok(SubscriptionItem::Notice(notice)) => println!("notice: {}", notice.message),
    ///             Ok(SubscriptionItem::Gap(gap)) => eprintln!("updates missing ({gap}): resync with open_orders()"),
    ///             Err(e) => { eprintln!("err: {e:?}"); break; }
    ///         }
    ///     }
    /// }
    /// ```
    pub async fn order_update_stream(&self) -> Result<Subscription<OrderUpdate>, Error> {
        let internal_subscription = self.create_order_update_subscription().await?;
        Ok(Subscription::new_from_internal_simple(
            internal_subscription,
            self.message_bus.clone(),
            self.decoder_context(),
        ))
    }

    /// Submits or modifies an [`crate::orders::Order`] without returning a subscription.
    ///
    /// This is a fire-and-forget method that submits an [`crate::orders::Order`] for the given [Contract]
    /// but does not return a subscription for order updates. To receive order status updates,
    /// fills, and commission reports, use the [`order_update_stream`](Client::order_update_stream) method
    /// or use [`place_order`](Client::place_order) instead which returns a subscription.
    ///
    /// # Arguments
    /// * `order_id` - ID for [`crate::orders::Order`]. Get next valid ID using [Client::next_order_id].
    ///   The client's order-ID generator moves past this ID and every ID the order carries
    ///   (preset attached orders, parent), so IDs it allocates later don't reuse them. If you
    ///   number orders from your own range, client-allocated IDs (the order builder's `submit`,
    ///   `exercise_options`) then continue from your highest ID, inside that range.
    /// * `contract` - [Contract] to submit order for.
    /// * `order` - [`crate::orders::Order`] to submit.
    ///
    /// # Returns
    /// * `Ok(())` if the order was successfully sent
    /// * `Err(Error)` if validation failed or sending failed
    ///
    /// # Errors
    /// - [`Error::OrderIdInRequestRange`] if `order_id`, or a `parent_id` or preset attached-order id on `order`, is at or above 1,500,000,000 (reserved for request ids).
    /// - [`Error::Validation`], with nothing sent, for order id 0 (TWS rejects it with 10149), for `-1` here or as a `parent_id` or preset attached-order id (TWS sends its replies under its "no id" value), an [`ext_operator`](crate::orders::Order::ext_operator) TWS would reject, or an [`oca_group`](crate::orders::Order::oca_group) with [`OcaType::None`] (TWS echoes a group sent with no type as `ReduceWithoutBlock`).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use futures::StreamExt;
    /// use ibapi::orders::OrderUpdate;
    /// use ibapi::prelude::*;
    ///
    /// #[tokio::main]
    /// async fn main() -> Result<(), ibapi::Error> {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await?;
    ///
    ///     let contract = Contract::stock("MSFT").build();
    ///     let order = client.order(&contract).buy(100).market().build()?;
    ///     let order_id = client.next_order_id();
    ///
    ///     // Submit order without waiting for confirmation
    ///     client.submit_order(order_id, &contract, &order).await?;
    ///
    ///     // Monitor all order updates via the order update stream
    ///     // This will receive updates for ALL orders, not just this one
    ///     let mut events = client.order_update_stream().await?.filter_data();
    ///     while let Some(event) = events.next().await {
    ///         match event? {
    ///             OrderUpdate::OrderStatus(status) => println!("Order Status: {status:?}"),
    ///             OrderUpdate::ExecutionData(exec) => println!("Execution: {exec:?}"),
    ///             OrderUpdate::CommissionAndFeesReport(report) => println!("Commission: {report:?}"),
    ///             OrderUpdate::OrderBound(binding) => println!("Order binding: {binding:?}"),
    ///             _ => {}
    ///         }
    ///     }
    ///
    ///     Ok(())
    /// }
    /// ```
    pub async fn submit_order(&self, order_id: impl Into<OrderId>, contract: &Contract, order: &Order) -> Result<(), Error> {
        let (_, request) = verify::prepare_place_order(self.id_manager(), self.server_version(), order_id.into(), contract, order)?;
        self.send_message(request).await
    }

    /// Submits a batch of orders, each under the id paired with it, in the order given.
    ///
    /// Each order is sent exactly as built: `transmit`, `parent_id` and `oca_group` are not
    /// changed, and [`Order::order_id`] is ignored in favor of the paired id, as in
    /// [`submit_order`](Client::submit_order). Use it for orders whose ids you assign, such as a
    /// parent with children of your own design. TWS holds an order sent with `transmit` false
    /// until a later order in its chain transmits, so set `transmit` false on every order but the
    /// last of a chain. Held orders get no status and are absent from
    /// [`open_orders`](Client::open_orders); they are reachable only by id.
    ///
    /// The client's order-id generator moves past every id in the batch, as with `submit_order`.
    /// An empty batch sends nothing and returns `Ok(())`.
    ///
    /// # Errors
    /// Every order is checked and encoded before the first is sent. Nothing is sent when one of
    /// these fails, for any order:
    /// - [`Error::Validation`] for an id repeated within the batch, preset attached-order ids
    ///   included (TWS would silently apply the later order as a modify of the earlier one), order id 0 (TWS rejects it with 10149), `-1` (its replies can't route back), or
    ///   an [`ext_operator`](crate::orders::Order::ext_operator) TWS would reject, or an
    ///   [`oca_group`](crate::orders::Order::oca_group) with [`OcaType::None`] (TWS echoes a group
    ///   sent with no type as `ReduceWithoutBlock`).
    /// - [`Error::OrderIdInRequestRange`] if an id, or a `parent_id` or preset attached-order id
    ///   on an order, is at or above 1,500,000,000 (reserved for request ids).
    /// - [`Error::ServerVersion`] if an order sets a field the connected server doesn't support.
    ///
    /// Only a transport error then stops partway. That returns [`Error::OrdersPartiallySent`]:
    /// its `sent` ids may be at TWS (cancel them by id after reconnecting with the same client
    /// id), and its `not_sent` ids were never written. If the first send is refused while the
    /// client reconnects, nothing was sent, and the error is [`Error::Reconnecting`].
    ///
    /// # Cancellation
    ///
    /// Dropping the future between sends (a timeout, a `select!` branch) also stops partway, and
    /// returns nothing. Reconcile by your ids after reconnecting with the same client id: a held
    /// order is not listed by `open_orders`.
    ///
    /// # Examples
    ///
    /// A parent with two exits, released together by the last one:
    ///
    /// ```no_run
    /// use ibapi::prelude::*;
    ///
    /// #[tokio::main]
    /// async fn main() -> Result<(), ibapi::Error> {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await?;
    ///     let contract = Contract::stock("AAPL").build();
    ///
    ///     let (parent_id, first_id, last_id) = (client.next_order_id(), client.next_order_id(), client.next_order_id());
    ///
    ///     let mut entry = client.order(&contract).buy(100).limit(150.0).build()?;
    ///     entry.transmit = false;
    ///     let mut first_exit = client.order(&contract).sell(50).limit(160.0).parent(parent_id).build()?;
    ///     first_exit.transmit = false;
    ///     let last_exit = client.order(&contract).sell(50).limit(170.0).parent(parent_id).build()?;
    ///
    ///     client
    ///         .submit_orders([
    ///             (parent_id, &contract, &entry),
    ///             (first_id, &contract, &first_exit),
    ///             (last_id, &contract, &last_exit),
    ///         ])
    ///         .await?;
    ///     Ok(())
    /// }
    /// ```
    pub async fn submit_orders<'a, I: Into<OrderId>>(&self, orders: impl IntoIterator<Item = (I, &'a Contract, &'a Order)>) -> Result<(), Error> {
        let orders: Vec<_> = orders
            .into_iter()
            .map(|(order_id, contract, order)| (order_id.into(), contract, order))
            .collect();
        let requests = verify::prepare_place_orders(self.id_manager(), self.server_version(), &orders)?;
        for (i, request) in requests.into_iter().enumerate() {
            if let Err(source) = self.send_message(request).await {
                return Err(Error::orders_partially_sent(
                    orders.iter().map(|(order_id, _, _)| order_id.value()),
                    i,
                    source,
                ));
            }
        }
        Ok(())
    }

    /// Submits orders as one OCA (One-Cancels-All) group.
    ///
    /// Each order gets the next client order id and is put in `group` with `oca_type`, so a fill
    /// on one cancels or reduces the others. A group already set on an order, with
    /// [`oca_group`](OrderBuilder::oca_group) or directly, is
    /// overwritten. Returns the ids in the order of `orders`.
    ///
    /// # Errors
    /// Nothing is sent when one of these fails, for any order:
    /// - [`Error::Validation`] if `group` is empty or `oca_type` is [`OcaType::None`] (wire code 0), before any
    ///   id is allocated, or for an order's [`ext_operator`](crate::orders::Order::ext_operator)
    ///   TWS would reject. TWS echoes an OCA order sent with no type as `ReduceWithoutBlock`.
    /// - [`Error::OrderIdInRequestRange`] if an allocated id, or a `parent_id` or preset
    ///   attached-order id on an order, is at or above 1,500,000,000 (reserved for request ids).
    /// - [`Error::ServerVersion`] if an order sets a field the connected server doesn't support.
    ///
    /// Every order is checked and encoded before the first is sent, so only a transport error
    /// stops partway. That returns [`Error::OrdersPartiallySent`]: its `sent` ids may be at TWS
    /// (cancel them by id after reconnecting with the same client id), and its `not_sent` ids were
    /// never written. If the first send is refused while the client reconnects, nothing was
    /// sent, and the error is [`Error::Reconnecting`]. Dropping the returned future between sends (a timeout, a `select!` branch)
    /// also stops partway, and returns nothing: after reconnecting with the same client id,
    /// [`open_orders`](Client::open_orders) lists what was sent, unless an order was built with
    /// `transmit` false, which TWS holds without listing.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::Client;
    /// use ibapi::contracts::Contract;
    /// use ibapi::orders::OcaType;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///
    ///     let contract1 = Contract::stock("AAPL").build();
    ///     let contract2 = Contract::stock("MSFT").build();
    ///
    ///     let order1 = client.order(&contract1).buy(100).limit(50.0).build().expect("order build failed");
    ///     let order2 = client.order(&contract2).buy(100).limit(45.0).build().expect("order build failed");
    ///
    ///     let order_ids = client
    ///         .submit_oca_orders("MyOCA", OcaType::CancelWithBlock, vec![(contract1, order1), (contract2, order2)])
    ///         .await
    ///         .expect("OCA submission failed");
    /// }
    /// ```
    pub async fn submit_oca_orders(&self, group: impl Into<String>, oca_type: OcaType, orders: Vec<(Contract, Order)>) -> Result<Vec<i32>, Error> {
        let orders = verify::number_oca_orders(group.into(), oca_type, orders, || self.next_order_id())?;
        self.submit_orders(orders.iter().map(|(contract, order)| (order.order_id, contract, order)))
            .await?;
        Ok(orders.iter().map(|(_, order)| order.order_id).collect())
    }

    /// Places or modifies an [`crate::orders::Order`].
    ///
    /// Submits an [`crate::orders::Order`] using [Client] for the given [Contract].
    /// Upon successful submission, the client will start receiving events related to the order's activity via the subscription, including order status updates and execution reports.
    ///
    /// The subscription keeps receiving the order's events after
    /// [`cancel_order`](Self::cancel_order) or a modify (another `place_order`
    /// with the same ID): each opens its own subscription beside this one, and
    /// every subscription on the order ID receives each event once, fills and
    /// commission reports included.
    ///
    /// To modify a working order, call `place_order` again with its order ID, its contract and
    /// the full order with the changed fields: clone the order you placed, or take
    /// [`order`](crate::orders::OrderData::order) and [`contract`](crate::orders::OrderData::contract)
    /// from [`open_orders`](Self::open_orders). Send every field, not only the changed ones (TWS
    /// refuses a zero quantity), and give the quantity as the order's total, filled shares
    /// included. TWS keeps the order's perm ID and answers an accepted modify with the order's
    /// open order and status. Only the client that placed the order can modify it: TWS reads the
    /// same ID from another client as a new order.
    ///
    /// A refused modify leaves the order working. TWS refuses one with an
    /// [`OrderChangeRejection`](crate::notices::NoticeCategory::OrderChangeRejection) code (104, 105, ...) or
    /// with 201, 321, 329 or 434; the table is in
    /// `docs/wire-facts/orders.md#refused-modifies-leave-the-order-working`. TWS sends the refusal
    /// on the order ID without saying which request it answers: the newest subscription on the ID
    /// ends with it as an error, unless it is a [`cancel_order`](Self::cancel_order) subscription,
    /// which ends only on a cancel's own refusals. The earlier ones, this one included once a
    /// modify or cancel was sent, receive it as a [`Notice`](crate::notices::Notice) and keep going, also after the newer
    /// subscription is dropped. Some refusals (355, 10242) arrive under order ID 0 and reach only
    /// [`order_update_stream`](Self::order_update_stream). A modify sent with
    /// [`submit_order`](Self::submit_order) opens no subscription: if this is the order's only
    /// subscription, a refusal of that modify ends it while the order goes on working. Send
    /// modifies with `place_order` to keep this subscription open.
    ///
    /// # Orders placed during an outage
    ///
    /// When TWS loses its connection to IB (notice 1100) the API socket stays up, and an order
    /// placed around then can stop at `ApiPending` with no further status, even after
    /// connectivity returns. TWS then sends notice 1104, "Pending to create N orders: …", and
    /// the subscription of each order it names yields that notice as a
    /// [`SubscriptionItem::Notice`](crate::subscriptions::SubscriptionItem);
    /// [`wait_for_fill`](Self::wait_for_fill) returns
    /// [`OrderOutcome::PendingCreation`]. It does
    /// not end the subscription: TWS has neither created nor refused the order, and in the
    /// probes an order placed just after the 1100 was later rejected with 200 on its own id.
    /// Nor is the order unsent
    /// ([`Error::is_unsent`]): it was written. After connectivity returns (1101 or 1102),
    /// look the order up in `open_orders`, `completed_orders` and `executions` before
    /// re-sending it. In paper probes, an order placed before the 1100 was never created
    /// in some runs and worked at the restore in others, and some named orders were never
    /// created (live: 2026-11-26 to 2026-12-29).
    ///
    /// # Refused modifies
    ///
    /// A modify (this call with a working order's id) that TWS refuses leaves the order working
    /// with its earlier terms. A refusal under the order's id ends this subscription as an
    /// [`Error::Notice`] (388 for a size below the lot; live: 2026-11-30, Gateway 226). Once this
    /// connection has seen a status for the order, the refusal does not reach the order's
    /// [`order_status_stream`](Self::order_status_stream) or
    /// [`wait_for_fill`](Self::wait_for_fill). Before that (an order placed by an earlier
    /// connection, with no status since), a refusal can come with no status first (321 on
    /// Gateway 226). For an id below the next valid id TWS sent this connection at its
    /// handshake, the stream yields it as a notice and ends nothing, and the wait looks the
    /// order up and goes on while it is working (#1398).
    ///
    /// Some refusals come under request id 0 instead: a fractional quantity (10318 on Gateway 226,
    /// 10242 for stocks on TWS 223) and a size below a partly filled order's filled quantity (355,
    /// TWS 223). This subscription then receives nothing and may never end on its own; bound the
    /// wait (`tokio::time::timeout` around `next()`), and watch [`order_update_stream`](Self::order_update_stream), where the notice
    /// arrives.
    ///
    /// # Arguments
    /// * `order_id` - ID for [`crate::orders::Order`]. Get next valid ID using [Client::next_order_id].
    ///   The client's order-ID generator moves past this ID and every ID the order carries
    ///   (preset attached orders, parent), so IDs it allocates later don't reuse them. If you
    ///   number orders from your own range, client-allocated IDs (the order builder's `submit`,
    ///   `exercise_options`) then continue from your highest ID, inside that range.
    /// * `contract` - [Contract] to submit order for.
    /// * `order` - [`crate::orders::Order`] to submit.
    ///
    /// # Errors
    /// - [`Error::OrderIdInRequestRange`] if `order_id`, or a `parent_id` or preset attached-order id on `order`, is at or above 1,500,000,000 (reserved for request ids).
    /// - [`Error::Validation`], with nothing sent, for order id 0 (TWS rejects it with 10149), for `-1` here or as a `parent_id` or preset attached-order id (TWS sends its replies under its "no id" value), an [`ext_operator`](crate::orders::Order::ext_operator) TWS would reject, or an [`oca_group`](crate::orders::Order::oca_group) with [`OcaType::None`] (TWS echoes a group sent with no type as `ReduceWithoutBlock`).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use futures::StreamExt;
    /// use ibapi::orders::PlaceOrder;
    /// use ibapi::prelude::*;
    ///
    /// #[tokio::main]
    /// async fn main() -> Result<(), ibapi::Error> {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await?;
    ///
    ///     let contract = Contract::stock("MSFT").build();
    ///     let order = client.order(&contract).buy(100).market().build()?;
    ///     let order_id = client.next_order_id();
    ///
    ///     let mut events = client.place_order(order_id, &contract, &order).await?.filter_data();
    ///     while let Some(event) = events.next().await {
    ///         match event? {
    ///             PlaceOrder::OrderStatus(order_status) => println!("order status: {order_status:?}"),
    ///             PlaceOrder::OpenOrder(open_order) => println!("open order: {open_order:?}"),
    ///             PlaceOrder::ExecutionData(execution) => println!("execution: {execution:?}"),
    ///             PlaceOrder::CommissionAndFeesReport(report) => println!("commission report: {report:?}"),
    ///         }
    ///     }
    ///
    ///     Ok(())
    /// }
    /// ```
    pub async fn place_order(&self, order_id: impl Into<OrderId>, contract: &Contract, order: &Order) -> Result<Subscription<PlaceOrder>, Error> {
        let (checked_id, request) = verify::prepare_place_order(self.id_manager(), self.server_version(), order_id.into(), contract, order)?;
        let internal_subscription = self.send_order(checked_id, request).await?;

        Ok(Subscription::new_from_internal_simple(
            internal_subscription,
            self.message_bus.clone(),
            self.decoder_context(),
        ))
    }

    /// Analyzes `order` for margin and commission (what-if): TWS evaluates it without placing it.
    ///
    /// For an order built elsewhere; [`OrderBuilder::analyze`]
    /// calls this with the client's [`next_order_id`](Client::next_order_id). Sends a copy of
    /// `order` with [`what_if`](crate::orders::Order::what_if) set and
    /// [`order_id`](crate::orders::Order::order_id) set to `order_id`, the id it is sent under,
    /// so `order` itself is not changed and needs neither.
    ///
    /// TWS treats `order_id` as used once the what-if is sent: a later order or what-if under the
    /// same id, or under a lower one, draws 103 "Duplicate order id" (live: 2026-11-24, server
    /// 223; `docs/wire-facts/orders.md#what-if-order-ids`). Pass an id from the same sequence as
    /// the ids passed to [`place_order`](Client::place_order).
    ///
    /// Returns the order state that carries the margins and commission. TWS answers some orders
    /// (live: US stock limit orders outside regular trading hours, TWS server 223) with a
    /// warning-only frame first; the returned state keeps that frame's
    /// [`warning_text`](crate::orders::OrderState::warning_text). If nothing follows that frame
    /// within the one-shot timeout, it is the answer
    /// (`docs/wire-facts/orders.md#what-if-answer-frames`).
    ///
    /// The answer's frames also reach [`order_update_stream`](Client::order_update_stream), as
    /// every order frame does, with `order.what_if` set; a stream consumer that analyzes through
    /// this call can skip them.
    ///
    /// # Errors
    /// - [`Error::OrderIdInRequestRange`] if `order_id`, or a `parent_id` or preset attached-order id on `order`, is at or above 1,500,000,000 (reserved for request ids).
    /// - [`Error::Validation`], with nothing sent, for an [`ext_operator`](crate::orders::Order::ext_operator) TWS would reject.
    /// - The error TWS returns if it rejects the what-if order, including the 201 for an order the account's margin cannot carry.
    /// - [`Error::UnexpectedEndOfStream`] if the reply ends without the order's state.
    /// - [`Error::Timeout`] if neither the order's state nor a warning-only frame has come
    ///   within the client's [`one_shot_timeout`](crate::ClientBuilder::one_shot_timeout),
    ///   which defaults to 30 seconds. A configured duration outside the clock's range
    ///   waits without a deadline. TWS sends no end marker for a what-if order, so an
    ///   over-margin frame whose rejection never comes ends here.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::contracts::Contract;
    /// use ibapi::orders::{order_builder, Action};
    /// use ibapi::Client;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///     let contract = Contract::stock("AAPL").build();
    ///     let order = order_builder::limit_order(Action::Buy, 100.0, 150.0);
    ///
    ///     let state = client.analyze_order(client.next_order_id(), &contract, &order).await.expect("analyze failed");
    ///     println!(
    ///         "initial margin {:?} -> {:?}, commission {:?} {}",
    ///         state.initial_margin_before, state.initial_margin_after, state.commission_and_fees, state.commission_and_fees_currency
    ///     );
    /// }
    /// ```
    pub async fn analyze_order(&self, order_id: impl Into<OrderId>, contract: &Contract, order: &Order) -> Result<OrderState, Error> {
        let order_id: OrderId = order_id.into();
        let order = Order {
            order_id: order_id.value(),
            what_if: true,
            ..order.clone()
        };

        let subscription = self.place_order(order_id, contract, &order).await?;

        // `?` propagates a rejected what-if order (#735), including the 201 that follows the
        // margins of an order the account cannot carry.
        let deadline: Option<tokio::time::Instant> = deadline_after(self.one_shot_wait());
        let mut reply = WhatIfReply::default();
        let read = async {
            let mut data = subscription.filter_data();
            while let Some(response) = data.next().await {
                if let PlaceOrder::OpenOrder(order_data) = response? {
                    if let Some(state) = reply.observe(order_data.order_state) {
                        return Ok(state);
                    }
                }
            }
            Err(Error::UnexpectedEndOfStream)
        };
        match deadline {
            Some(deadline) => match tokio::time::timeout_at(deadline, read).await {
                Ok(result) => result,
                Err(_) => reply.at_deadline(),
            },
            None => read.await,
        }
    }

    /// Cancels an open [Order].
    ///
    /// The subscription ends at the cancel's outcome (live: 2026-11-30):
    ///
    /// - after the 202 "Order Canceled" [`Notice`](crate::notices::Notice) that follows
    ///   a `Cancelled` status; [`Notice::cancel_reply`](crate::notices::Notice::cancel_reply)
    ///   reads it;
    /// - after a `Filled` status, when a fill overtook the cancel (TWS often
    ///   sends no notice then, and a 10148 "state: Filled" that does follow is
    ///   not yielded), an `ApiCancelled` status (an order TWS never
    ///   acknowledged), or an `Inactive` one (rejected while the cancel was
    ///   pending);
    /// - on 10147 or 10148 (refusals) or 161 (inconclusive), as an
    ///   [`Error::Notice`].
    ///
    /// `ApiCancelled` with perm id 0 does not prove that TWS will never work the
    /// order: two orders TWS had not acknowledged were listed `Submitted` more
    /// than two hours after that reply (live: 2026-12-28, server 228;
    /// `docs/wire-facts/orders.md#tws-can-work-an-order-after-its-cancel-drew-apicancelled`).
    /// Read the open orders again later, and cancel an order that shows up.
    ///
    /// Any other TWS error on the order ID is taken to answer another request
    /// on it, such as a modify refused (201, 388) just before this cancel was
    /// sent: it arrives as a [`SubscriptionItem::Notice`] and the subscription
    /// reads on to the cancel's outcome.
    ///
    /// A cancel TWS leaves in `PendingCancel` with no answer keeps it open, as
    /// would an error that answers this cancel but is none of those three.
    ///
    /// The order's [`place_order`](Self::place_order) subscription, if one is
    /// open, keeps receiving the order's events: its statuses, the 202 notice,
    /// and the fills and commission reports this subscription does not yield
    /// ([`CancelOrder`] has no variant for them). A refusal (10147, 10148) or a 161
    /// ends only this subscription; the `place_order` subscription receives it
    /// as a notice, also when this subscription was dropped before TWS answered.
    ///
    /// Sends an immediate cancel with default [`OrderCancel`] fields (no manual cancel
    /// time, operator ID or manual order indicator). To set any of them, use
    /// [`cancel_order_with`](Self::cancel_order_with).
    ///
    /// # Arguments
    /// * `order_id` - ID of the [`crate::orders::Order`] to cancel.
    ///
    /// # Errors
    /// [`Error::OrderIdInRequestRange`] if `order_id` is at or above 1,500,000,000 (reserved for request ids);
    /// [`Error::Validation`] if it is `-1`, whose replies TWS sends under its "no id" value. Nothing
    /// is sent for either.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::orders::CancelOrder;
    /// use ibapi::prelude::*;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///     let mut subscription = client.cancel_order(42).await.expect("cancel failed");
    ///     // Ends at the outcome: no break needed.
    ///     while let Some(item) = subscription.next().await {
    ///         match item {
    ///             Ok(SubscriptionItem::Data(CancelOrder::OrderStatus(status))) => println!("status: {}", status.status),
    ///             Ok(SubscriptionItem::Notice(notice)) => match notice.cancel_reply() {
    ///                 Some(CancelReply::Cancelled { discarded }) => println!("cancelled (discarded: {discarded})"),
    ///                 _ => println!("notice: {notice}"),
    ///             },
    ///             Ok(SubscriptionItem::Gap(gap)) => eprintln!("gap: {gap}"),
    ///             Err(Error::Notice(notice)) => match notice.cancel_reply() {
    ///                 // A 161 alone says nothing: read the order lists.
    ///                 Some(CancelReply::Inconclusive) => println!("161: read the order lists"),
    ///                 reply => println!("not cancelled: {reply:?}"),
    ///             },
    ///             Err(e) => eprintln!("cancel err: {e:?}"),
    ///         }
    ///     }
    /// }
    /// ```
    pub async fn cancel_order(&self, order_id: impl Into<OrderId>) -> Result<Subscription<CancelOrder>, Error> {
        self.cancel_order_with(order_id, &OrderCancel::default()).await
    }

    /// Cancels an open [Order], sending the attributes in `order_cancel`.
    ///
    /// Use this over [`cancel_order`](Self::cancel_order) to send a manual cancel time
    /// ([`OrderCancel::manual_order_cancel_time`]), an operator ID
    /// ([`OrderCancel::ext_operator`]) or [`OrderCancel::manual_order_indicator`] with the
    /// cancel, e.g. for CFTC Tag 50 / CME Rule 576 tagging. Responses are as for
    /// [`cancel_order`](Self::cancel_order).
    ///
    /// # Errors
    /// - [`Error::OrderIdInRequestRange`] if `order_id` is at or above 1,500,000,000 (reserved for request ids).
    /// - [`Error::Validation`], with nothing sent, if `order_id` is `-1`, whose replies TWS sends under
    ///   its "no id" value.
    /// - [`Error::Validation`], with nothing sent, for an [`OrderCancel::ext_operator`] TWS would leave unanswered.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::prelude::*;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///     let order_cancel = OrderCancel {
    ///         ext_operator: "TRADER7".to_owned(),
    ///         manual_order_indicator: Some(1),
    ///         ..OrderCancel::default()
    ///     };
    ///     let mut subscription = client.cancel_order_with(42, &order_cancel).await.expect("cancel failed");
    ///     while let Some(item) = subscription.next().await {
    ///         match item {
    ///             Ok(SubscriptionItem::Notice(n)) if matches!(n.cancel_reply(), Some(CancelReply::Cancelled { .. })) => {
    ///                 println!("cancelled: {n}");
    ///                 break;
    ///             }
    ///             Ok(item) => println!("{item:?}"),
    ///             Err(e) => { eprintln!("cancel err: {e:?}"); break; }
    ///         }
    ///     }
    /// }
    /// ```
    pub async fn cancel_order_with(&self, order_id: impl Into<OrderId>, order_cancel: &OrderCancel) -> Result<Subscription<CancelOrder>, Error> {
        let order_id = order_id.into().checked_from_caller()?;
        verify::verify_order_cancel(order_cancel)?;
        let request = encoders::encode_cancel_order(order_id.value(), order_cancel)?;
        let internal_subscription = self.send_order(order_id, request).await?;

        Ok(Subscription::new_from_internal_simple(
            internal_subscription,
            self.message_bus.clone(),
            self.decoder_context(),
        ))
    }

    /// Cancels all open [Order]s.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::prelude::*;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///     client.global_cancel().await.expect("global_cancel failed");
    /// }
    /// ```
    pub async fn global_cancel(&self) -> Result<(), Error> {
        self.global_cancel_with(&OrderCancel::default()).await
    }

    /// Cancels all open [Order]s, sending the attributes in `order_cancel`.
    ///
    /// Use this over [`global_cancel`](Self::global_cancel) to send an operator ID
    /// ([`OrderCancel::ext_operator`]) or [`OrderCancel::manual_order_indicator`] with the cancel.
    ///
    /// # Errors
    /// [`Error::Validation`], with nothing sent, for an [`OrderCancel::ext_operator`] TWS would leave unanswered.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::prelude::*;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///     let order_cancel = OrderCancel {
    ///         ext_operator: "TRADER7".to_owned(),
    ///         ..OrderCancel::default()
    ///     };
    ///     client.global_cancel_with(&order_cancel).await.expect("global_cancel_with failed");
    /// }
    /// ```
    pub async fn global_cancel_with(&self, order_cancel: &OrderCancel) -> Result<(), Error> {
        verify::verify_order_cancel(order_cancel)?;
        let message = encoders::encode_global_cancel(order_cancel)?;
        self.send_message(message).await?;

        Ok(())
    }

    /// Gets next valid order id
    ///
    /// The returned id is reserved: the client's order-ID generator moves past
    /// it, so [Self::next_order_id] and the order builders never hand it out.
    /// The generator only moves up, never below order IDs already allocated
    /// locally, including IDs whose order has not yet reached the server.
    ///
    /// TWS keeps one order-ID sequence per client ID: the same ID from another client ID places
    /// a separate order, and an ID this client ID has not used, below the highest it has used,
    /// draws error 103 ("Duplicate order id") (live: 2026-11-24, server 223;
    /// `docs/wire-facts/orders.md#order-ids-are-per-client-id`).
    ///
    /// # Errors
    /// - [`Error::OrderIdInRequestRange`] if TWS returns an id at or above 1,500,000,000 (reserved for request ids).
    /// - [`Error::Timeout`] if TWS sends no answer within 30 seconds, or within [`one_shot_timeout`](crate::ClientBuilder::one_shot_timeout) when set.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::prelude::*;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///     let next = client.next_valid_order_id().await.expect("next id failed");
    ///     println!("next_valid_order_id: {next}");
    /// }
    /// ```
    pub async fn next_valid_order_id(&self) -> Result<i32, Error> {
        let next_order_id = request_helpers::one_shot_shared(
            self,
            OutgoingMessages::RequestIds,
            encoders::encode_next_valid_order_id,
            expect_proto(decoders::decode_next_valid_id_proto),
        )
        .await?;

        let next_order_id = OrderId::from(next_order_id).checked()?;
        // Reserve the id handed to the caller, as `next_order_id` does: raising only to it
        // left it free, so the next client-allocated id repeated it.
        self.id_manager().raise_order_id(next_order_id.next());
        Ok(next_order_id.value())
    }

    /// Requests completed [Order]s.
    ///
    /// Overlapping requests each read their own reply. A request dropped before its
    /// `CompletedOrdersEnd` arrives, abandoned mid-reply or after the caller's own timeout,
    /// stays counted: replies carry no request id, so the rest of an abandoned reply cannot be
    /// told from a later request's. A later `completed_orders` call passes over the abandoned
    /// reply before reading its own, and waits until TWS sends it. Reconnecting
    /// resets the count.
    ///
    /// A completed order's `total_quantity` is the quantity left unfilled, not the size
    /// ordered: `0` for a filled order. The size ordered is `total_quantity + filled_quantity`.
    /// Each record is a [`CompletedOrder`];
    /// [`CompletedOrder::status`](crate::orders::CompletedOrder::status) gives its status with
    /// `filled` and `remaining` set this way.
    /// The order's id is `order.order_id`. A record can carry `0` there (seen for
    /// cancelled orders, `docs/wire-facts/orders.md#completed-order-ids-can-be-0`); match on
    /// `order.perm_id` to find one order.
    ///
    /// During an internet outage, from TWS's 1100 until its first data farm reports OK again
    /// (2104 or 2106 on [`notice_stream`](Self::notice_stream)), TWS answers promptly with no
    /// records. An empty reply then does not mean no order finished; ask again after the 1102.
    /// Two probe runs also returned empty or incomplete replies outside that window, so
    /// cross-check against [`executions`](Self::executions) (live: 2026-11-30, TWS 223;
    /// `docs/wire-facts/orders.md#order-and-execution-lists-during-an-internet-cut`).
    ///
    /// # Arguments
    /// * `api_only` - [`ApiOnly::Yes`] for only orders placed through the API, [`ApiOnly::No`] for orders submitted from TWS as well.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::prelude::*;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///     let subscription = client.completed_orders(ApiOnly::Yes).await.expect("completed_orders failed");
    ///     let mut orders = subscription.filter_data();
    ///     while let Some(completed) = orders.next().await {
    ///         match completed {
    ///             Ok(completed) => {
    ///                 let status = completed.status();
    ///                 println!("{} {}: {} filled, {} unfilled", completed.order.perm_id, status.status, status.filled, status.remaining);
    ///             }
    ///             Err(e) => eprintln!("error: {e}"),
    ///         }
    ///     }
    /// }
    /// ```
    pub async fn completed_orders(&self, api_only: ApiOnly) -> Result<Subscription<crate::orders::CompletedOrder>, Error> {
        self.order_requests().completed_orders(api_only).await
    }

    /// Requests all open orders placed by this specific API client (identified by the API client id).
    /// For client ID 0, this will bind previous manual TWS orders.
    ///
    /// Overlapping requests each read their own reply. A request dropped before its
    /// `OpenOrderEnd` arrives, abandoned mid-reply or after the caller's own timeout, stays
    /// counted: replies carry no request id and TWS also sends `OpenOrder` frames unsolicited,
    /// so the rest of an abandoned reply cannot be told from a later request's. A later
    /// `open_orders` or [`all_open_orders`](Self::all_open_orders) call passes over the
    /// abandoned reply before reading its own, and waits until TWS sends it.
    /// If TWS reports link loss after the request goes out and never sends its
    /// `OpenOrderEnd`, later listings on the same socket can still stall after
    /// restoration. Reconnecting resets the count.
    ///
    /// # Errors
    ///
    /// Returns [`Error::TwsLinkLost`] before sending when TWS reports that its link
    /// to IB is lost. Retry after [`link_state`](Self::link_state) reports restoration.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::prelude::*;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///     let subscription = client.open_orders().await.expect("open_orders failed");
    ///     let mut orders = subscription.filter_data();
    ///     while let Some(order) = orders.next().await {
    ///         println!("{order:?}");
    ///     }
    /// }
    /// ```
    pub async fn open_orders(&self) -> Result<Subscription<Orders>, Error> {
        self.order_requests().open_orders().await
    }

    /// Requests all *current* open orders in associated accounts.
    ///
    /// Overlapping requests each read their own reply. A request dropped before its
    /// `OpenOrderEnd` arrives, abandoned mid-reply or after the caller's own timeout, stays
    /// counted: replies carry no request id and TWS also sends `OpenOrder` frames unsolicited,
    /// so the rest of an abandoned reply cannot be told from a later request's. A later
    /// `all_open_orders` or [`open_orders`](Self::open_orders) call passes over the
    /// abandoned reply before reading its own, and waits until TWS sends it.
    /// If TWS reports link loss after the request goes out and never sends its
    /// `OpenOrderEnd`, later listings on the same socket can still stall after
    /// restoration. Reconnecting resets the count.
    ///
    /// The reply lists other clients' orders too. TWS then raises this
    /// client's next valid order id above the highest order id listed, and
    /// refuses a lower one with error 103 ("Duplicate order id"), without
    /// sending the new id. The client raises its own order-id counter past
    /// each other client's order as the reply arrives, so
    /// [`next_order_id`](Self::next_order_id) and the order builders allocate
    /// above it. Read the reply to its end before placing orders: an order
    /// placed while it is still arriving can get an id TWS refuses. Use
    /// [`open_orders`](Self::open_orders) when this client's orders are enough.
    ///
    /// # Errors
    ///
    /// Returns [`Error::TwsLinkLost`] before sending when TWS reports that its link
    /// to IB is lost. Retry after [`link_state`](Self::link_state) reports restoration.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::prelude::*;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///     let subscription = client.all_open_orders().await.expect("all_open_orders failed");
    ///     let mut orders = subscription.filter_data();
    ///     while let Some(order) = orders.next().await {
    ///         println!("{order:?}");
    ///     }
    /// }
    /// ```
    pub async fn all_open_orders(&self) -> Result<Subscription<Orders>, Error> {
        self.order_requests().all_open_orders().await
    }

    /// Requests status updates about future orders placed from TWS. Can only be used with client ID 0.
    ///
    /// # Arguments
    /// * `auto_bind` - [`AutoBind::Yes`] assigns newly created orders an API order ID and implicitly associates them with this client; with [`AutoBind::No`] future orders are not bound.
    ///
    /// TWS sends nothing in reply to the request itself and the stream has no
    /// end marker: it runs until dropped. Besides orders bound from TWS, it
    /// yields the `OpenOrder` and `OrderStatus` frames of this client's own
    /// orders and of any [`open_orders`](Self::open_orders) or
    /// [`all_open_orders`](Self::all_open_orders) reply on the same
    /// connection, but not their `OpenOrderEnd`, so those requests don't end
    /// it. Live (2026-11-25), an order another API client placed reached it
    /// only through such a reply.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::prelude::*;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 0).await.expect("connection failed");
    ///     let subscription = client.auto_open_orders(AutoBind::Yes).await.expect("auto_open_orders failed");
    ///     let mut orders = subscription.filter_data();
    ///     while let Some(order) = orders.next().await {
    ///         println!("{order:?}");
    ///     }
    /// }
    /// ```
    pub async fn auto_open_orders(&self, auto_bind: AutoBind) -> Result<Subscription<Orders>, Error> {
        let request = encoders::encode_auto_open_orders(auto_bind)?;

        let internal_subscription = self.send_shared_request(OutgoingMessages::RequestAutoOpenOrders, request).await?;
        Ok(Subscription::new_from_internal_simple(
            internal_subscription,
            self.message_bus.clone(),
            self.decoder_context(),
        ))
    }

    /// Requests executions matching the filter.
    ///
    /// Covers the current day (since midnight) by default; set
    /// [`ExecutionFilter::last_n_days`] or [`ExecutionFilter::specific_dates`]
    /// to reach earlier days.
    ///
    /// Both [`ExecutionData`] and
    /// [`CommissionAndFeesReport`] are delivered on this
    /// stream. To join each commission to its execution, read the reply with
    /// `collect_to_end_within` and pass it to [`pair_executions`](crate::orders::pair_executions).
    ///
    /// The reply reaches only this subscription, never `place_order` or
    /// `order_update_stream`, even for an order whose `place_order` subscription
    /// is open. It carries a commission report for each execution it lists,
    /// except one TWS has not yet reported live: a reply that lands between a
    /// fill and its commission report lists the execution without one, and that
    /// report reaches `order_update_stream` and `place_order` after the reply
    /// ends. This subscription has ended by then and does not yield it.
    /// Overlapping `executions` calls that list one execution can each receive
    /// the other's report for it; key on `execution_id`.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::Client;
    /// use ibapi::orders::{ExecutionFilter, ExecutionFilterSide};
    /// use ibapi::subscriptions::SubscriptionItem;
    /// use futures::StreamExt;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///     let filter = ExecutionFilter {
    ///         side: Some(ExecutionFilterSide::Buy),
    ///         ..ExecutionFilter::default()
    ///     };
    ///     let mut subscription = client.executions(filter).await.expect("request failed");
    ///
    ///     while let Some(item) = subscription.next().await {
    ///         match item {
    ///             Ok(SubscriptionItem::Data(ex))  => println!("{ex:?}"),
    ///             Ok(SubscriptionItem::Notice(n)) => eprintln!("notice: {n}"),
    ///             Ok(SubscriptionItem::Gap(gap)) => eprintln!("gap: {gap}"),
    ///             Err(e) => eprintln!("Error: {e}"),
    ///         }
    ///     }
    /// }
    /// ```
    pub async fn executions(&self, filter: ExecutionFilter) -> Result<Subscription<Executions>, Error> {
        self.order_requests().executions(filter).await
    }

    /// Streams one order's status updates.
    ///
    /// Starts with the order's latest status, if this client has seen one
    /// (the latest statuses of the 10,000 most recent orders are kept), then
    /// yields each new [`OrderStatus`] as TWS sends it. A reconnect keeps only
    /// statuses of orders that ended: TWS does not replay what happened while
    /// disconnected, so a working order's stream starts empty until its next
    /// status. So does the stream of an order whose latest status was an
    /// `ApiCancelled` with perm id 0: TWS can still work it. If TWS refuses the
    /// order before any status with an order rejection
    /// ([`Notice::is_order_rejection`](crate::notices::Notice::is_order_rejection), e.g.
    /// 110, a price off the minimum tick), the stream yields that error as
    /// [`Error::Notice`] and ends; a stream opened later starts with it. Other
    /// errors on the order (a refused cancel, or a code `Notice::category`
    /// leaves at `Error`) do not reach the stream. An order rejection before
    /// any status for an order id below the next valid id TWS sent this
    /// connection at its handshake arrives as a
    /// [`SubscriptionItem::Notice`](crate::subscriptions::SubscriptionItem)
    /// and ends nothing, even when TWS never created the order: the order may
    /// be one placed on an earlier connection, and the rejection a refused
    /// modify (live: 321 for a modify to size 0, which left the order
    /// working). Call [`find_order`](Self::find_order) to tell;
    /// [`wait_for_fill`](Self::wait_for_fill) does. A 1104 naming the order
    /// (TWS lost its connection to IB and has not created it yet) arrives as
    /// a [`SubscriptionItem::Notice`](crate::subscriptions::SubscriptionItem)
    /// and ends nothing; a stream opened later starts with it, until the
    /// order's next status.
    /// Otherwise the stream does not end on its own when the order does; stop reading, or see
    /// [`wait_for_fill`](Self::wait_for_fill) for the common case.
    ///
    /// Takes nothing from [`order_update_stream`](Self::order_update_stream) or
    /// a [`place_order`](Self::place_order) subscription: all may be open at
    /// once, as may several streams on one order. Nothing is sent to TWS.
    ///
    /// # Errors
    ///
    /// [`Error::OrderIdInRequestRange`] if `order_id` is at or above 1,500,000,000 (reserved for request ids);
    /// [`Error::Validation`] if it is `-1`, whose replies TWS sends under its "no id" value. Nothing
    /// is sent for either.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use futures::StreamExt;
    /// use ibapi::contracts::Contract;
    /// use ibapi::subscriptions::SubscriptionItemStreamExt;
    /// use ibapi::Client;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///     let contract = Contract::stock("AAPL").build();
    ///     let order_id = client.order(&contract).buy(100).limit(150.0).submit().await.expect("order submission failed");
    ///
    ///     let mut statuses = client.order_status_stream(order_id).await.expect("stream failed").filter_data();
    ///     while let Some(status) = statuses.next().await {
    ///         let status = status.expect("stream error");
    ///         println!("{}: {}/{} filled", status.status, status.filled, status.filled + status.remaining);
    ///         if status.status.is_terminal() {
    ///             break;
    ///         }
    ///     }
    /// }
    /// ```
    pub async fn order_status_stream(&self, order_id: impl Into<OrderId>) -> Result<Subscription<OrderStatus>, Error> {
        let internal_subscription = self
            .message_bus
            .create_order_status_subscription(order_id.into().checked_from_caller()?)
            .await?;
        Ok(Subscription::new_from_internal_simple(
            internal_subscription,
            self.message_bus.clone(),
            self.decoder_context(),
        ))
    }

    /// Waits until an order fills or ends, or `timeout` elapses.
    ///
    /// Returns [`OrderOutcome::Filled`] when the order filled completely,
    /// [`OrderOutcome::Ended`] when it was cancelled or became inactive first,
    /// [`OrderOutcome::Rejected`] with TWS's error when TWS refused the order
    /// with an order rejection
    /// ([`Notice::is_order_rejection`](crate::notices::Notice::is_order_rejection)) and
    /// no status (e.g. 110, a price off the minimum tick) for an order id at
    /// or above this connection's handshake next valid id (below it, see the
    /// lookup below),
    /// [`OrderOutcome::PendingCreation`] with the 1104 notice when TWS, having
    /// lost its connection to IB, names the order as not created yet, and
    /// [`OrderOutcome::TimedOut`] with the last status seen when time runs
    /// out. A timeout leaves the order working; cancel it yourself if needed.
    ///
    /// Built on [`order_status_stream`](Self::order_status_stream), so an
    /// order that already finished before the call is reported at once, as
    /// long as this client saw its status since connecting. When it has seen
    /// none, the wait first looks the order up: an order this client's open
    /// orders ([`open_orders`](Self::open_orders)) list is still working, and
    /// the wait goes on; otherwise one found among
    /// [`completed_orders`](Self::completed_orders) ends the wait at once,
    /// with a status built from the completed order, whose fill prices are
    /// `None` (see [`executions`](Self::executions) for them). Each lookup
    /// reads its replies to the end, which can add a round trip to `timeout`.
    /// With client id 0, the open-orders request also binds manual TWS orders
    /// to this client. An order placed by another client, or one in neither
    /// reply, waits out the timeout. An order rejection with no status for an
    /// order id below this connection's handshake next valid id (see
    /// [`order_status_stream`](Self::order_status_stream)) is looked up the
    /// same way: an order still working was refused a modify, and the wait
    /// goes on; one finished ends the wait as above; one in neither reply was
    /// never created, and the wait returns [`OrderOutcome::Rejected`]. A
    /// lookup cut short (the deadline, a closed channel) leaves the wait to
    /// its timeout.
    /// During an internet outage (after a 1100) TWS holds the open-orders
    /// reply until its data farms return, so the lookup can take the whole
    /// `timeout` (live: 2026-11-30, TWS 223;
    /// `docs/wire-facts/orders.md#order-and-execution-lists-during-an-internet-cut`).
    ///
    /// # Errors
    ///
    /// [`Error::Validation`] if `order_id` is `-1`, whose replies TWS sends under its "no id"
    /// value, with nothing sent;
    /// [`Error::OrderIdInRequestRange`] if `order_id` is at or above 1,500,000,000
    /// (reserved for request ids), [`Error::Reconnecting`] if the connection is down,
    /// [`Error::ConnectionReset`] if it drops during the wait, [`Error::Shutdown`] if the
    /// client shuts down.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use std::time::Duration;
    ///
    /// use ibapi::contracts::Contract;
    /// use ibapi::orders::OrderOutcome;
    /// use ibapi::Client;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///     let contract = Contract::stock("AAPL").build();
    ///
    ///     let order_id = client.order(&contract).buy(100).market().submit().await.expect("order submission failed");
    ///
    ///     match client.wait_for_fill(order_id, Duration::from_secs(30)).await.expect("wait failed") {
    ///         OrderOutcome::Filled(status) => println!("filled {} @ {:?}", status.filled, status.average_fill_price),
    ///         OrderOutcome::Ended(status) => println!("ended {:?} after {} filled", status.status, status.filled),
    ///         OrderOutcome::TimedOut(status) => println!("still working: {status:?}"),
    ///         OrderOutcome::Rejected(notice) => println!("rejected: {notice}"),
    ///         OrderOutcome::PendingCreation(notice) => println!("not created yet: {notice}"),
    ///     }
    /// }
    /// ```
    pub async fn wait_for_fill(&self, order_id: impl Into<OrderId>, timeout: Duration) -> Result<OrderOutcome, Error> {
        let order_id = order_id.into();
        let mut statuses = self.order_status_stream(order_id).await?;
        let mut tracker = FillTracker::default();
        let deadline: Option<Instant> = deadline_after(timeout);
        // Nothing ready: this client has no status for the order (e.g.
        // placed on an earlier connection). Look it up.
        let first = statuses.next().now_or_never();
        if first.is_none() {
            if let Some(outcome) = tracker.looked_up(self.look_up_for_wait(order_id, deadline).await?, None) {
                return Ok(outcome);
            }
        }

        let wait = async {
            let mut items = futures::stream::iter(first.flatten()).chain(statuses);
            while let Some(item) = items.next().await {
                match item {
                    Ok(SubscriptionItem::Data(status)) => {
                        if let Some(outcome) = tracker.observe(status) {
                            return Ok(outcome);
                        }
                    }
                    // An order rejection arrives as a notice only when it is
                    // unsettled: it may have refused a modify of an order this
                    // connection has no status for. Look the order up.
                    Ok(SubscriptionItem::Notice(notice)) if notice.is_order_rejection() => {
                        if let Some(outcome) = tracker.looked_up(self.look_up_for_wait(order_id, deadline).await?, Some(notice)) {
                            return Ok(outcome);
                        }
                    }
                    Ok(SubscriptionItem::Notice(notice)) => {
                        if let Some(outcome) = FillTracker::notice(notice) {
                            return Ok(outcome);
                        }
                    }
                    Ok(SubscriptionItem::Gap(gap)) => log::warn!("order {order_id} status stream: {gap}"),
                    Err(error) => return FillTracker::error(error),
                }
            }
            Err(Error::UnexpectedEndOfStream)
        };
        let remaining = deadline.map_or(timeout, |deadline| deadline.saturating_duration_since(Instant::now()));
        match tokio::time::timeout(remaining, wait).await {
            Ok(result) => result,
            Err(_) => Ok(tracker.timed_out()),
        }
    }

    /// Look up an order this client has no status for, for `wait_for_fill`.
    /// `None` when a reply was cut short (deadline, closed channel), which
    /// proves nothing. The statuses open orders list reach the order's status
    /// streams like any other.
    async fn look_up_for_wait(&self, order_id: OrderId, deadline: Option<Instant>) -> Result<Option<OrderLookup>, Error> {
        // Not `OrderKey::id`: `wait_for_fill` accepts order id 0, which matches
        // no row, so the lookup finds nothing and the wait goes on.
        let key = OrderKey::Id {
            client_id: self.client_id(),
            order_id,
        };
        match self.look_up_order(key, Duration::ZERO, || deadline.map(lookup_wait)).await {
            Ok(lookup) => Ok(Some(lookup)),
            // A reply cut short proves nothing: keep waiting. `Notice` is
            // defensive: neither reply's decoder opts into
            // `notice_fails_initial_batch`, so a read does not end on one today.
            Err(Error::Timeout | Error::UnexpectedEndOfStream | Error::Notice(_)) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Looks up one of this client's orders by its API order id: still
    /// working, finished, or not found.
    ///
    /// Reads this client's [`open_orders`](Self::open_orders): an order they
    /// list with a status that is not [terminal](OrderStatusKind::is_terminal)
    /// is [`OrderLookup::Working`], including [`ApiPending`](OrderStatusKind::ApiPending)
    /// and statuses this crate does not recognize. Otherwise reads
    /// [`completed_orders`](Self::completed_orders), which list every client's
    /// orders: a record of this client with this nonzero id is
    /// [`OrderLookup::Finished`]. Ids are unique only per client, so another
    /// client's order with the same id never matches. TWS can list a
    /// completed order with client id and order id `0`, so id `0` names no one
    /// order and is refused; find such an order with
    /// [`find_order_by_perm_id`](Self::find_order_by_perm_id).
    ///
    /// A finished order leaves open orders before it reaches completed
    /// orders. Live, an order rejected with error 201 was gone from open
    /// orders within 50 ms of its `Inactive` status, and first listed among
    /// completed orders 19 to 204 ms after it. When neither reply lists the
    /// order, completed orders are read again every 100 ms, every second after
    /// the first second, until `within` has passed since the call, then the
    /// answer is [`OrderLookup::NotFound`]. Each completed-orders reply holds
    /// every client's completed orders (230 records on the paper
    /// account probed), and it has no request id: a concurrent
    /// [`completed_orders`](Self::completed_orders) call shares the reply.
    /// With `within` zero each reply is read once; a `within` too large to
    /// add to the current time (such as `Duration::MAX`) re-reads until
    /// completed orders list the order. Right after an order's last status,
    /// pass at least a few hundred milliseconds.
    ///
    /// Each reply is read to its end marker, within 30 seconds or the
    /// [`one_shot_timeout`](crate::ClientBuilder::one_shot_timeout) when set;
    /// a reply cut short is an error, never `NotFound`. With client id 0, the
    /// open-orders request also binds manual TWS orders to this client.
    /// During an internet outage (after a 1100) TWS holds the open-orders reply
    /// until its data farms return, so the lookup ends in [`Error::Timeout`]
    /// (see [`wait_for_fill`](Self::wait_for_fill)).
    ///
    /// Open-orders and completed-orders replies carry no request id: every live
    /// subscription of the type receives every reply. A lookup that starts while
    /// another such reply is arriving (a second lookup, a `wait_for_fill`, an
    /// `open_orders` call of yours) can read the rest of that reply as its own and
    /// answer `NotFound` for a working order. Avoid overlapping them on one client.
    ///
    /// # Errors
    ///
    /// [`Error::Validation`] if `order_id` is `0` or `-1`, with nothing sent;
    /// [`Error::OrderIdInRequestRange`] if `order_id` is at or above 1,500,000,000
    /// (reserved for request ids), [`Error::Timeout`] if a reply does not end
    /// in time, [`Error::Reconnecting`] if the send is refused while reconnecting,
    /// [`Error::ConnectionReset`] if the connection drops during the lookup,
    /// [`Error::UnexpectedEndOfStream`] if a reply ends
    /// without its end marker.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use std::time::Duration;
    ///
    /// use ibapi::orders::{OrderLookup, OrderStatusKind};
    /// use ibapi::Client;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///
    ///     match client.find_order(42, Duration::from_secs(1)).await.expect("lookup failed") {
    ///         OrderLookup::Working { status, .. } => println!("working: {status:?}"),
    ///         OrderLookup::Finished { status, .. } if status.status == OrderStatusKind::Filled => println!("filled {}", status.filled),
    ///         OrderLookup::Finished { status, .. } => println!("{} after {} filled", status.status, status.filled),
    ///         OrderLookup::NotFound => println!("unknown to TWS"),
    ///     }
    /// }
    /// ```
    pub async fn find_order(&self, order_id: impl Into<OrderId>, within: Duration) -> Result<OrderLookup, Error> {
        let key = OrderKey::id(self.client_id(), order_id.into())?;
        let reply_wait = self.one_shot_wait();
        self.look_up_order(key, within, || Some(reply_wait)).await
    }

    /// Looks up an order of any client by its TWS permanent id (`perm_id`):
    /// still working, finished, or not found.
    ///
    /// [`find_order`](Self::find_order) with the order matched by `perm_id`,
    /// on open orders and completed orders alike. Completed orders list every
    /// client's orders, so a finished order of another client is found. Open
    /// orders are this client's only: another client's working order is
    /// `NotFound`. Use [`all_open_orders`](Self::all_open_orders) to list working
    /// orders across clients.
    ///
    /// # Errors
    ///
    /// [`Error::Validation`] if `perm_id` is `0` or below (TWS assigns
    /// positive perm ids; a record without one carries `0`), with nothing
    /// sent; [`Error::Timeout`] if a reply does not end in time,
    /// [`Error::Reconnecting`] if the send is refused while reconnecting,
    /// [`Error::ConnectionReset`] if the connection drops during the lookup,
    /// [`Error::UnexpectedEndOfStream`] if a reply ends without
    /// its end marker.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use std::time::Duration;
    ///
    /// use ibapi::orders::OrderLookup;
    /// use ibapi::Client;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///
    ///     match client.find_order_by_perm_id(1290490951, Duration::ZERO).await.expect("lookup failed") {
    ///         OrderLookup::Working { order, .. } => println!("working: {order:?}"),
    ///         OrderLookup::Finished { order, status } => println!("{} ({})", status.status, order.order_state.completed_status),
    ///         OrderLookup::NotFound => println!("not listed"),
    ///     }
    /// }
    /// ```
    pub async fn find_order_by_perm_id(&self, perm_id: i64, within: Duration) -> Result<OrderLookup, Error> {
        let key = OrderKey::perm_id(perm_id)?;
        let reply_wait = self.one_shot_wait();
        self.look_up_order(key, within, || Some(reply_wait)).await
    }

    /// Reads open orders once, then completed orders until they list the
    /// order or `within` has passed since the call. `reply_wait` bounds each
    /// read; `None` reads without a bound. It is called again for every read,
    /// so `wait_for_fill`'s shrinking deadline bounds each one.
    async fn look_up_order(&self, key: OrderKey, within: Duration, reply_wait: impl Fn() -> Option<Duration>) -> Result<OrderLookup, Error> {
        async fn read<T: crate::subscriptions::StreamDecoder<T> + Send + 'static>(
            mut subscription: Subscription<T>,
            wait: Option<Duration>,
        ) -> Result<Vec<T>, Error> {
            match wait {
                Some(wait) => subscription.collect_to_end_within(wait).await,
                None => subscription.collect_to_end().await,
            }
        }
        // Not `deadline_after`: `start` also paces the rechecks.
        let start = Instant::now();
        let deadline = start.checked_add(within);
        if let Some(working) = key.working(read(self.open_orders().await?, reply_wait()).await?) {
            return Ok(working);
        }
        loop {
            if let Some(finished) = key.finished(read(self.completed_orders(ApiOnly::No).await?, reply_wait()).await?) {
                return Ok(finished);
            }
            match recheck_delay(deadline, start, Instant::now()) {
                Some(delay) => tokio::time::sleep(delay).await,
                None => return Ok(OrderLookup::NotFound),
            }
        }
    }

    /// Exercise or lapse an option position.
    ///
    /// Terminal: [`ExerciseOptionsBuilder::place`]. Pick [`exercise`](ExerciseOptionsBuilder::exercise)
    /// or [`lapse`](ExerciseOptionsBuilder::lapse); [`account`](ExerciseOptionsBuilder::account),
    /// [`override_natural_action`](ExerciseOptionsBuilder::override_natural_action) and
    /// [`manual_order_time`](ExerciseOptionsBuilder::manual_order_time) are optional.
    ///
    /// Paper IB Gateway may leave an exercise at `PreSubmitted` without exercising it; it then
    /// stays pending at the gateway, left out of `all_open_orders` (notice 2133), and
    /// `cancel_order` with its order id cancels it (live: 2026-12-01, Gateway 226;
    /// `docs/wire-facts/orders.md`).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::prelude::*;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///     let contract = Contract::option("AAPL", ExpirationDate::new(2025, 12, 19).expect("valid date"), 150.0, OptionRight::Call);
    ///     let subscription = client
    ///         .exercise_options(&contract)
    ///         .exercise(1)
    ///         .override_natural_action()
    ///         .place()
    ///         .await
    ///         .expect("exercise_options failed");
    /// }
    /// ```
    pub fn exercise_options<'a>(&'a self, contract: &'a Contract) -> ExerciseOptionsBuilder<'a, Self> {
        ExerciseOptionsBuilder::new(self, contract)
    }

    fn order_requests(&self) -> OrderRequests<'_, Self> {
        OrderRequests {
            client: self,
            expected_socket: None,
        }
    }
}

impl OrderRequests<'_, Client> {
    /// Requests completed orders with the selected API filter.
    /// See [`Client::completed_orders`] for request and reply details.
    pub async fn completed_orders(&self, api_only: ApiOnly) -> Result<Subscription<crate::orders::CompletedOrder>, Error> {
        let request = encoders::encode_completed_orders(api_only)?;
        self.shared(OutgoingMessages::RequestCompletedOrders, request).await
    }

    /// Requests open orders for this API client.
    /// See [`Client::open_orders`] for request and reply details.
    pub async fn open_orders(&self) -> Result<Subscription<Orders>, Error> {
        let request = encoders::encode_open_orders()?;
        self.shared(OutgoingMessages::RequestOpenOrders, request).await
    }

    /// Requests open orders across API clients.
    /// See [`Client::all_open_orders`] for request and reply details.
    pub async fn all_open_orders(&self) -> Result<Subscription<Orders>, Error> {
        let request = encoders::encode_all_open_orders()?;
        self.shared(OutgoingMessages::RequestAllOpenOrders, request).await
    }

    /// Requests executions matching the filter.
    /// See [`Client::executions`] for request and reply details.
    pub async fn executions(&self, filter: ExecutionFilter) -> Result<Subscription<Executions>, Error> {
        let request_id = self.client.mint_request_id();
        let request = encoders::encode_executions(request_id.raw(), &filter)?;
        let internal_subscription = self
            .client
            .message_bus
            .send_executions_request(request_id, request, self.expected_socket)
            .await?;
        Ok(Subscription::new_from_internal(
            internal_subscription,
            self.client.message_bus.clone(),
            Some(request_id.raw()),
            None,
            self.client.decoder_context(),
        ))
    }

    async fn shared<T: crate::subscriptions::StreamDecoder<T>>(
        &self,
        message_type: OutgoingMessages,
        request: Vec<u8>,
    ) -> Result<Subscription<T>, Error> {
        let subscription = self
            .client
            .message_bus
            .send_shared_request_on_socket(message_type, request, self.expected_socket)
            .await?;
        Ok(Subscription::new_from_internal_simple(
            subscription,
            self.client.message_bus.clone(),
            self.client.decoder_context(),
        ))
    }
}

#[cfg(test)]
#[path = "async_tests.rs"]
mod tests;
