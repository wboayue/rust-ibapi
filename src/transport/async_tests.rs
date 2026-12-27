//! Async transport routing tests.
//!
//! Mirror of `transport/sync/tests.rs` routing tests on the async stack.
//! `MemoryStream` lets tests push response frames freely and drive
//! `bus.read_and_route_message()` directly. Frames use the
//! binary-text-payload framing that `parse_raw_message` expects post-floor-213:
//! `[4-byte BE msg_id][NUL-delimited remaining fields]`, produced by `body()`.

use crate::client::server_assigned::{ServerAssigned, ServerVersion};
use crate::common::test_utils::helpers::order_status_frame;
use crate::orders::OrderStatusKind;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

use super::*;
use crate::client::ids::{OrderId, RequestId};
use crate::common::test_utils::helpers;
use crate::common::test_utils::helpers::{
    binary_proto, body, error_frame, execution_data_frame, farm_ok_frame_42, farm_ok_frame_unrouted, handshake_frames, wait_for_async,
    NoticeTestData, FARM_OK_MSG,
};
use crate::connection::common::ConnectionProtocol;
use crate::connection::r#async::AsyncConnection;
use crate::messages::{encode_raw_length, IncomingMessages, OutgoingMessages};
use crate::server_versions;
use crate::subscriptions::Gap;
use crate::testdata::builders::contracts::contract_data;
use crate::testdata::builders::orders::order_bound;
use crate::testdata::builders::ResponseProtoEncoder;
use crate::transport::common::poison_with;
use crate::transport::tests::open_orders_reply;

/// The client id the test buses connect with. Order fixtures default to
/// client 100, so a frame for this client's own order sets it explicitly.
const CLIENT_ID: i32 = 28;

/// Wrap a fresh `MemoryStream` in a stubbed `AsyncTcpMessageBus`. Pins
/// `server_version` to the current floor so `parse_raw_message` produces
/// binary-text-payload frames from `body()` inputs.
fn make_bus() -> (MemoryStream, Arc<AsyncTcpMessageBus<MemoryStream>>) {
    let stream = MemoryStream::default();
    let connection = AsyncConnection::stubbed(stream.clone(), CLIENT_ID);
    connection.set_server_version_for_test(server_versions::PROTOBUF_REST_MESSAGES_3);
    let bus = Arc::new(AsyncTcpMessageBus::new(connection));
    (stream, bus)
}

const TICK: Duration = Duration::from_millis(100);

/// `with_channel_capacity` reaches the per-request channels: a capacity-2
/// channel holds at most 2 queued frames, evicting the oldest (#779).
#[tokio::test]
async fn with_channel_capacity_bounds_request_channels() {
    let stream = MemoryStream::default();
    let connection = AsyncConnection::stubbed(stream.clone(), 28);
    connection.set_server_version_for_test(server_versions::PROTOBUF_REST_MESSAGES_3);
    let bus = Arc::new(AsyncTcpMessageBus::with_channel_capacity(connection, 2));

    let _sub = bus.send_request(RequestId::nth(1), vec![]).await.unwrap();
    let sender = bus.requests.sender(&RequestId::nth(1)).unwrap();
    for _ in 0..3 {
        sender.send(RoutedItem::Error(Error::Cancelled)).unwrap();
    }
    assert_eq!(sender.len(), 2, "capacity-2 channel retains only the newest 2 frames");
}

/// Send `capacity + 1` items through `send`, then expect `subscription` to
/// report exactly one dropped frame: proof that its channel holds `capacity`.
/// The class, which picks the lag's log level, is checked on the subscription.
async fn assert_capacity_and_class(name: &str, subscription: &mut AsyncInternalSubscription, send: impl Fn(), capacity: usize, class: ChannelClass) {
    assert_eq!(subscription.class, class, "{name}");
    for _ in 0..=capacity {
        send();
    }
    match subscription.next_routed().await {
        Some(RoutedItem::Gap(Gap::Lagged { skipped: 1 })) => {}
        other => panic!("{name}: expected a one-frame lag gap, got {other:?}"),
    }
}

/// A small `channel_capacity` sizes market-data channels but never shrinks
/// the order-class floors, and each subscription carries its channel's class
/// (#896).
#[tokio::test]
async fn channel_classes_under_small_channel_capacity() {
    let stream = MemoryStream::default();
    let connection = AsyncConnection::stubbed(stream.clone(), 28);
    connection.set_server_version_for_test(server_versions::PROTOBUF_REST_MESSAGES_3);
    let bus = Arc::new(AsyncTcpMessageBus::with_channel_capacity(connection, 1));
    let cancelled = || RoutedItem::Error(Error::Cancelled);

    let mut market = bus.send_request(RequestId::nth(1), vec![]).await.unwrap();
    let sender = bus.requests.sender(&RequestId::nth(1)).unwrap();
    let send = || drop(sender.send(cancelled()));
    assert_capacity_and_class("request", &mut market, send, 1, ChannelClass::MarketData).await;

    let mut executions = bus.send_executions_request(RequestId::nth(2), vec![], None).await.unwrap();
    let sender = bus.requests.sender(&RequestId::nth(2)).unwrap();
    let send = || drop(sender.send(cancelled()));
    assert_capacity_and_class("executions", &mut executions, send, ORDER_CAPACITY, ChannelClass::Order).await;

    let mut order = bus.send_order_request(OrderId::new(3), vec![]).await.unwrap();
    let sender = bus.orders.sender(&OrderId::new(3)).unwrap();
    let send = || drop(sender.send(cancelled()));
    assert_capacity_and_class("order", &mut order, send, ORDER_CAPACITY, ChannelClass::Order).await;

    let mut updates = bus.create_order_update_subscription().await.unwrap();
    let sender = bus.order_taps.updates_sender().unwrap();
    let send = || drop(sender.send(cancelled()));
    assert_capacity_and_class(
        "order update stream",
        &mut updates,
        send,
        ORDER_STREAM_CAPACITY,
        ChannelClass::OrderStream,
    )
    .await;

    // Shared channels: `notify_all` reaches every allocated one, so each is
    // subscribed only when its turn comes.
    let notify = || bus.shared_channels.notify_all(cancelled);
    let mut positions = bus.send_shared_request(OutgoingMessages::RequestPositions, vec![]).await.unwrap();
    assert_capacity_and_class("positions", &mut positions, notify, 1, ChannelClass::MarketData).await;
    let mut open_orders = bus.send_shared_request(OutgoingMessages::RequestOpenOrders, vec![]).await.unwrap();
    assert_capacity_and_class("open orders", &mut open_orders, notify, ORDER_STREAM_CAPACITY, ChannelClass::OrderStream).await;
}

/// A `channel_capacity` above a floor raises the order-class channels too.
#[test]
fn channel_class_capacity() {
    assert_eq!(ChannelClass::MarketData.capacity(4), 4);
    assert_eq!(ChannelClass::Order.capacity(4), ORDER_CAPACITY);
    assert_eq!(ChannelClass::OrderStream.capacity(4), ORDER_STREAM_CAPACITY);
    let large = ORDER_STREAM_CAPACITY * 2;
    assert_eq!(ChannelClass::Order.capacity(large), large);
    assert_eq!(ChannelClass::OrderStream.capacity(large), large);
}

#[test]
fn shared_order_channels_are_order_class() {
    for request in [
        OutgoingMessages::RequestOpenOrders,
        OutgoingMessages::RequestAllOpenOrders,
        OutgoingMessages::RequestAutoOpenOrders,
        OutgoingMessages::RequestCompletedOrders,
    ] {
        assert_eq!(ChannelClass::of_shared(request), ChannelClass::OrderStream, "{request:?}");
    }
    assert_eq!(ChannelClass::of_shared(OutgoingMessages::RequestPositions), ChannelClass::MarketData);
}

/// A lag on an order-class subscription surfaces a lag gap, and clones keep
/// the class.
#[tokio::test]
async fn order_class_lag_surfaces_gap() {
    let (sender, receiver) = broadcast::channel(1);
    let mut subscription = AsyncInternalSubscription::new(receiver).class(ChannelClass::Order);
    let mut clone = subscription.clone();
    for _ in 0..4 {
        sender.send(RoutedItem::Error(Error::Cancelled)).unwrap();
    }

    for sub in [&mut subscription, &mut clone] {
        assert_eq!(sub.class, ChannelClass::Order);
        match sub.next_routed().await {
            Some(RoutedItem::Gap(Gap::Lagged { skipped: 3 })) => {}
            other => panic!("expected order lag gap, got {other:?}"),
        }
    }
}

/// Receive next message with a deadline; panics with context if the channel
/// times out, closes, or surfaces an error.
async fn next_message(sub: &mut AsyncInternalSubscription) -> ResponseMessage {
    tokio::time::timeout(TICK, sub.next())
        .await
        .expect("subscription got no message before timeout")
        .expect("subscription closed")
        .expect("subscription error")
}

/// Two in-flight `send_request` subscriptions: responses arrive in reverse order
/// and each subscription receives only its own message.
#[tokio::test]
async fn request_id_correlation_with_interleaved_responses() {
    let (stream, bus) = make_bus();

    let (id_a, id_b) = (RequestId::nth(100), RequestId::nth(200));
    let mut sub_a = bus.send_request(id_a, vec![]).await.unwrap();
    let mut sub_b = bus.send_request(id_b, vec![]).await.unwrap();

    // HistogramData (msg_id 89): request_id at field index 1.
    stream.push_inbound(body(&format!("89|{id_b}|payload-b|")));
    stream.push_inbound(body(&format!("89|{id_a}|payload-a|")));

    bus.read_and_route_message().await.unwrap();
    bus.read_and_route_message().await.unwrap();

    let msg_a = next_message(&mut sub_a).await;
    let msg_b = next_message(&mut sub_b).await;
    assert_eq!(msg_a.peek_int(1).unwrap(), id_a.raw());
    assert_eq!(msg_b.peek_int(1).unwrap(), id_b.raw());

    // No cross-talk.
    assert!(sub_a.try_next_routed().is_none(), "sub_a received an extra message");
    assert!(sub_b.try_next_routed().is_none(), "sub_b received an extra message");
}

/// Same shape as the request_id test but on the orders channel: two in-flight
/// `send_order_request` subscriptions, OrderStatus responses interleaved.
#[tokio::test]
async fn order_id_correlation_with_interleaved_responses() {
    let (stream, bus) = make_bus();

    let mut sub_a = bus.send_order_request(OrderId::from(11), vec![]).await.unwrap();
    let mut sub_b = bus.send_order_request(OrderId::from(22), vec![]).await.unwrap();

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

    bus.read_and_route_message().await.unwrap();
    bus.read_and_route_message().await.unwrap();

    let msg_a = next_message(&mut sub_a).await;
    let msg_b = next_message(&mut sub_b).await;
    assert_eq!(msg_a.order_id(), Some(11));
    assert_eq!(msg_b.order_id(), Some(22));

    assert!(sub_a.try_next_routed().is_none(), "sub_a received an extra message");
    assert!(sub_b.try_next_routed().is_none(), "sub_b received an extra message");
}

/// Shared-channel fan-out: `RequestOpenOrders` and `RequestAllOpenOrders` map
/// to `[OpenOrder, OrderStatus, OpenOrderEnd]` in `CHANNEL_MAPPINGS`,
/// `RequestAutoOpenOrders` to `[OpenOrder, OrderStatus]`. The `OrderAndShared`
/// strategy fans every `OpenOrder` out to each shared subscriber, with or
/// without an order id, once none is passing over an earlier request's reply.
#[tokio::test]
async fn shared_channel_fan_out_for_open_orders() {
    use crate::messages::IncomingMessages as M;
    let (stream, bus) = make_bus();

    let mut sub_open = bus.send_shared_request(OutgoingMessages::RequestOpenOrders, vec![]).await.unwrap();
    let mut sub_all = bus.send_shared_request(OutgoingMessages::RequestAllOpenOrders, vec![]).await.unwrap();
    let mut sub_auto = bus.send_shared_request(OutgoingMessages::RequestAutoOpenOrders, vec![]).await.unwrap();

    // The end of the open-orders reply, which `sub_all` passes over.
    stream.push_inbound(binary_proto(M::OpenOrderEnd as i32, &crate::proto::OpenOrdersEnd {}));
    bus.read_and_route_message().await.unwrap();
    assert_eq!(next_message(&mut sub_open).await.message_type(), M::OpenOrderEnd);
    assert!(sub_auto.try_next_routed().is_none(), "sub_auto read another request's end marker");

    for order_id in [Some(42), None] {
        stream.push_inbound(binary_proto(
            crate::messages::IncomingMessages::OpenOrder as i32,
            &crate::proto::OpenOrder {
                order_id,
                ..Default::default()
            },
        ));
        bus.read_and_route_message().await.unwrap();

        for (name, sub) in [("open", &mut sub_open), ("all", &mut sub_all), ("auto", &mut sub_auto)] {
            let msg = next_message(sub).await;
            assert_eq!(msg.message_type(), crate::messages::IncomingMessages::OpenOrder, "sub_{name}");
            assert_eq!(msg.order_id(), order_id, "sub_{name}");
        }
    }
}

/// An order with a live `send_order_request` route still answers an
/// open-orders request: `OpenOrder` and `OrderStatus` reach both (#1033).
#[tokio::test]
async fn routed_order_also_reaches_open_orders() {
    use crate::messages::IncomingMessages as M;
    let (stream, bus) = make_bus();

    let mut order = bus.send_order_request(OrderId::from(42), vec![]).await.unwrap();
    let mut open_orders = bus.send_shared_request(OutgoingMessages::RequestOpenOrders, vec![]).await.unwrap();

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
    bus.read_and_route_message().await.unwrap();
    bus.read_and_route_message().await.unwrap();

    for (name, sub) in [("order", &mut order), ("open orders", &mut open_orders)] {
        for expected in [M::OpenOrder, M::OrderStatus] {
            let msg = next_message(sub).await;
            assert_eq!(msg.message_type(), expected, "{name}");
            assert_eq!(msg.order_id(), Some(42), "{name}");
        }
        assert!(sub.try_next_routed().is_none(), "{name} received an extra message");
    }
}

/// Shared-channel routing: `send_shared_request` for `RequestCurrentTime`
/// receives the `CurrentTime` response via the channel mapping in
/// `shared_channel_configuration::CHANNEL_MAPPINGS`.
#[tokio::test]
async fn shared_channel_routing_current_time() {
    let (stream, bus) = make_bus();

    let mut sub = bus.send_shared_request(OutgoingMessages::RequestCurrentTime, vec![]).await.unwrap();

    stream.push_inbound(body("49|1|1700000000|"));
    bus.read_and_route_message().await.unwrap();

    let msg = next_message(&mut sub).await;
    assert_eq!(msg.peek_int(0).unwrap(), 49);
    assert_eq!(msg.peek_int(2).unwrap(), 1_700_000_000);
}

/// EOF on the stream surfaces from `read_and_route_message` as `Io(UnexpectedEof)`.
/// The bus does not silently spin on the closed queue. (The production
/// `process_messages` loop catches this error and triggers reconnect; here we
/// drive `read_and_route_message` once to verify the error is surfaced rather
/// than swallowed.)
#[tokio::test]
async fn read_and_route_surfaces_eof() {
    let (stream, bus) = make_bus();

    stream.hang_up();
    let err = bus.read_and_route_message().await.expect_err("dispatch should surface an error");
    assert!(
        matches!(err, Error::Io(ref e) if e.kind() == std::io::ErrorKind::UnexpectedEof),
        "unexpected error: {err:?}"
    );
}

/// `AsyncMessageBus::send_message` writes through to the connection.
#[tokio::test]
async fn send_message_writes_through() {
    let (stream, bus) = make_bus();
    let mb: &dyn AsyncMessageBus = bus.as_ref();

    mb.send_message(b"global-cancel-bytes".to_vec()).await.unwrap();

    let captured = stream.captured();
    assert!(captured.windows(b"global-cancel-bytes".len()).any(|w| w == b"global-cancel-bytes"));
}

/// `AsyncMessageBus::create_order_update_subscription` returns
/// `AlreadySubscribed` on duplicate calls.
#[tokio::test]
async fn create_order_update_subscription_is_unique() {
    let (_, bus) = make_bus();
    let mb: &dyn AsyncMessageBus = bus.as_ref();

    let _first = mb.create_order_update_subscription().await.unwrap();
    let err = mb.create_order_update_subscription().await.err().expect("duplicate fails");
    assert!(matches!(err, Error::AlreadySubscribed), "got: {err:?}");
}

/// After shutdown, a new order-update stream is refused rather than stored
/// as a sender nothing will ever drop (#871).
#[tokio::test]
async fn create_order_update_subscription_after_shutdown_fails() {
    let (_, bus) = make_bus();
    let mb: &dyn AsyncMessageBus = bus.as_ref();
    mb.ensure_shutdown().await;

    let err = mb.create_order_update_subscription().await.err().expect("subscribe after shutdown");
    assert!(matches!(err, Error::Shutdown), "got: {err:?}");
    assert!(bus.order_taps.updates_lease().is_none());
}

/// Shutdown ends a live notice stream, and one opened afterwards is already
/// ended. Before, the connection kept the only sender alive and both waited
/// forever (#871).
#[tokio::test]
async fn notice_stream_ends_on_shutdown() {
    let (_, bus) = make_bus();
    let mb: &dyn AsyncMessageBus = bus.as_ref();
    let mut live = mb.notice_subscribe();

    mb.ensure_shutdown().await;

    let ended = tokio::time::timeout(Duration::from_millis(500), live.next()).await;
    assert!(matches!(ended, Ok(None)), "live stream: {ended:?}");

    let mut late = mb.notice_subscribe();
    bus.connection
        .notice_broadcaster
        .broadcast(crate::messages::Notice::synthesized(-1, "late".into()));
    let ended = tokio::time::timeout(Duration::from_millis(500), late.next()).await;
    assert!(matches!(ended, Ok(None)), "late stream: {ended:?}");
}

/// `request_shutdown_sync` (the `Drop` path) ends notice streams too.
#[tokio::test]
async fn notice_stream_ends_on_request_shutdown_sync() {
    let (_, bus) = make_bus();
    let mb: &dyn AsyncMessageBus = bus.as_ref();
    let mut live = mb.notice_subscribe();

    mb.request_shutdown_sync();

    let ended = tokio::time::timeout(Duration::from_millis(500), live.next()).await;
    assert!(matches!(ended, Ok(None)), "live stream: {ended:?}");
}

/// `Client::drop` calls `request_shutdown_sync`, which must end a live
/// order-update stream (whose subscription holds the bus).
#[tokio::test]
async fn order_update_stream_ends_on_request_shutdown_sync() {
    let (_, bus) = make_bus();
    bus.clone().process_messages().expect("process_messages");
    let mut updates = bus.create_order_update_subscription().await.unwrap();

    bus.request_shutdown_sync();

    let drained = tokio::time::timeout(Duration::from_millis(500), async { while updates.next().await.is_some() {} }).await;
    assert!(drained.is_ok(), "order-update stream did not end");
}

/// Like the sync bus, shutdown fails every kind of subscription with
/// `Error::Shutdown` before ending it, so a reader can tell shutdown from a
/// stream that simply closed. Through `request_shutdown_sync`, the
/// `Client::drop` path, with no dispatcher to finish it.
#[tokio::test]
async fn shutdown_fails_every_subscription_then_ends_it() {
    let (_, bus) = make_bus();
    let subscriptions = [
        ("request", bus.send_request(RequestId::nth(1), vec![]).await.unwrap()),
        ("order", bus.send_order_request(OrderId::from(7), vec![]).await.unwrap()),
        (
            "shared",
            bus.send_shared_request(OutgoingMessages::RequestPositions, vec![]).await.unwrap(),
        ),
        ("order update", bus.create_order_update_subscription().await.unwrap()),
    ];

    bus.request_shutdown_sync();

    for (name, mut subscription) in subscriptions {
        let first = tokio::time::timeout(TICK, subscription.next_routed()).await.expect(name);
        assert!(matches!(first, Some(RoutedItem::Error(Error::Shutdown))), "{name}: {first:?}");
        let end = tokio::time::timeout(TICK, subscription.next_routed()).await.expect(name);
        assert!(end.is_none(), "{name} did not end: {end:?}");
    }
}

/// A `place_order` or `executions` subscription that has received an
/// execution is also held in the execution-id map, so the commission report
/// that follows can reach it. Shutdown must drop that alias too: a sender left
/// there kept the channel open, and the subscription's reader waited forever
/// after `Client::drop`.
#[tokio::test]
async fn subscriptions_with_executions_end_on_request_shutdown_sync() {
    let (stream, bus) = make_bus();
    let mut order = bus.send_order_request(OrderId::from(7), vec![]).await.unwrap();
    let mut executions = bus.send_request(RequestId::nth(99), vec![]).await.unwrap();

    // A live fill mapped by order id, a reply row by request id.
    stream.push_inbound(execution_data_frame(CLIENT_ID, 0, 7, "exec-order"));
    stream.push_inbound(execution_data_frame(CLIENT_ID, RequestId::nth(99).raw(), 0, "exec-request"));
    bus.read_and_route_message().await.unwrap();
    bus.read_and_route_message().await.unwrap();
    for (name, sub) in [("order", &mut order), ("executions", &mut executions)] {
        let message = next_message(sub).await;
        assert_eq!(message.message_type(), crate::messages::IncomingMessages::ExecutionData, "{name}");
    }
    assert_eq!(bus.executions.len(), 1, "live execution mapped");
    assert_eq!(bus.requested_executions.len(), 1, "reply execution mapped");

    bus.clone().process_messages().expect("process_messages");
    bus.request_shutdown_sync();

    for (name, sub) in [("order", &mut order), ("executions", &mut executions)] {
        let drained = tokio::time::timeout(Duration::from_millis(500), async { while sub.next().await.is_some() {} }).await;
        assert!(drained.is_ok(), "{name} subscription with an execution did not end");
    }
    assert!(bus.executions.is_empty());
    assert!(bus.requested_executions.is_empty());
}

/// A frame with message id `-2` is `IncomingMessages::Shutdown`: the router
/// shuts the bus down and the dispatcher exits. Like `Client::drop`, that path
/// reaches `request_shutdown` with no reconnect reset before it, so it must
/// drop execution-id aliases as well.
#[tokio::test]
async fn shutdown_frame_ends_subscriptions_with_executions() {
    let (stream, bus) = make_bus();
    let mut order = bus.send_order_request(OrderId::from(7), vec![]).await.unwrap();
    stream.push_inbound(execution_data_frame(CLIENT_ID, 0, 7, "exec-order"));
    bus.read_and_route_message().await.unwrap();
    let message = next_message(&mut order).await;
    assert_eq!(message.message_type(), crate::messages::IncomingMessages::ExecutionData);

    bus.clone().process_messages().expect("process_messages");
    stream.push_inbound((crate::messages::IncomingMessages::Shutdown as i32).to_be_bytes().to_vec());

    let drained = tokio::time::timeout(Duration::from_millis(500), async { while order.next().await.is_some() {} }).await;
    assert!(drained.is_ok(), "order subscription with an execution did not end");
    assert!(!bus.is_connected());
    assert!(bus.executions.is_empty());
}

/// An order-update stream dropped while its cleanup signal is still queued
/// leaves a sender with no receivers behind. An order frame arriving in that
/// window fails the order-update send, and routing carries on: the frame still
/// reaches the order's own subscription.
#[tokio::test]
async fn order_frame_routes_while_a_dropped_order_update_stream_awaits_cleanup() {
    let (stream, bus) = make_bus();
    let mut order = bus.send_order_request(OrderId::from(22), vec![]).await.unwrap();
    let updates = bus.create_order_update_subscription().await.unwrap();

    // Stall the cleanup task, so the stream's cleanup signal cannot run
    // before the frame is routed.
    let cleanup_gate = bus.cleanup_gate.lock().await;
    drop(updates);
    assert!(bus.order_taps.updates_lease().is_some(), "the dropped stream is still registered");

    stream.push_inbound(binary_proto(
        crate::messages::IncomingMessages::OrderStatus as i32,
        &crate::proto::OrderStatus {
            order_id: Some(22),
            status: Some("Filled".into()),
            ..Default::default()
        },
    ));
    tokio::time::timeout(Duration::from_millis(500), bus.read_and_route_message())
        .await
        .expect("routing blocked")
        .unwrap();

    assert_eq!(next_message(&mut order).await.order_id(), Some(22));
    drop(cleanup_gate);
}

/// `AsyncMessageBus::is_connected` reflects the bus state — true initially,
/// false after `request_shutdown_sync` flips the flag.
#[tokio::test]
async fn is_connected_reflects_shutdown_flag() {
    let (_, bus) = make_bus();
    let mb: &dyn AsyncMessageBus = bus.as_ref();

    assert!(mb.is_connected());
    mb.request_shutdown_sync();
    assert!(!mb.is_connected());
}

/// Receive next routed envelope with a deadline.
async fn next_routed(sub: &mut AsyncInternalSubscription) -> RoutedItem {
    tokio::time::timeout(TICK, sub.next_routed())
        .await
        .expect("subscription got no item before timeout")
        .expect("subscription closed")
}

/// Warning code (2104) bound to a real request_id is delivered as a
/// `RoutedItem::Notice` to the owning subscription — stream stays open.
#[tokio::test]
async fn warning_with_request_id_delivers_notice() {
    let (stream, bus) = make_bus();
    let request_id = RequestId::nth(42);
    let mut sub = bus.send_request(request_id, vec![]).await.unwrap();

    stream.push_inbound(error_frame(request_id.raw(), 2104, FARM_OK_MSG));
    bus.read_and_route_message().await.unwrap();

    let item = next_routed(&mut sub).await;
    match item {
        RoutedItem::Notice(notice) => {
            assert_eq!(notice.request_id, Some(request_id.raw()));
            assert_eq!(notice.code, 2104);
            assert_eq!(notice.message, "Market data farm connection is OK:usfarm");
        }
        other => panic!("expected RoutedItem::Notice, got {other:?}"),
    }

    // Stream stays open: a follow-up data message is delivered.
    stream.push_inbound(body(&format!("89|{request_id}|payload|")));
    bus.read_and_route_message().await.unwrap();
    let item = next_routed(&mut sub).await;
    assert!(matches!(item, RoutedItem::Response(_)), "got: {item:?}");
}

/// Data advisory (code 10167) bound to a real request_id is informational:
/// TWS proceeds with delayed data, so it is delivered as a `RoutedItem::Notice`
/// and the stream stays open for the follow-up data — not routed as an error
/// that would terminate the subscription.
#[tokio::test]
async fn data_advisory_with_request_id_keeps_stream_open() {
    let (stream, bus) = make_bus();
    let request_id = RequestId::nth(42);
    let mut sub = bus.send_request(request_id, vec![]).await.unwrap();

    let code = 10167; // data advisory: "Displaying delayed market data."
    stream.push_inbound(error_frame(request_id.raw(), code, "Displaying delayed market data."));
    bus.read_and_route_message().await.unwrap();

    let item = next_routed(&mut sub).await;
    match item {
        RoutedItem::Notice(notice) => {
            assert_eq!(notice.code, code);
            assert!(notice.is_data_advisory());
        }
        other => panic!("expected RoutedItem::Notice, got {other:?}"),
    }

    // Stream stays open: the delayed data the advisory promised arrives.
    stream.push_inbound(body(&format!("89|{request_id}|payload|")));
    bus.read_and_route_message().await.unwrap();
    let item = next_routed(&mut sub).await;
    assert!(matches!(item, RoutedItem::Response(_)), "got: {item:?}");
}

/// Hard error (code 200) bound to a real request_id is delivered as a
/// `RoutedItem::Error` to the owning subscription.
#[tokio::test]
async fn hard_error_with_request_id_terminates_subscription() {
    let (stream, bus) = make_bus();
    let request_id = RequestId::nth(42);
    let mut sub = bus.send_request(request_id, vec![]).await.unwrap();

    stream.push_inbound(error_frame(request_id.raw(), 200, "No security definition found"));
    bus.read_and_route_message().await.unwrap();

    let item = next_routed(&mut sub).await;
    match item {
        RoutedItem::Error(Error::Notice(notice)) => {
            assert_eq!(notice.request_id, Some(request_id.raw()));
            assert_eq!(notice.code, 200);
            assert_eq!(notice.message, "No security definition found");
        }
        other => panic!("expected RoutedItem::Error(Notice), got {other:?}"),
    }
}

/// Warning with `UNSPECIFIED_REQUEST_ID` has no owner — log only, no channel
/// write to an in-flight subscription.
#[tokio::test]
async fn warning_with_unspecified_id_is_log_only() {
    let (stream, bus) = make_bus();
    let mut sub = bus.send_request(RequestId::nth(42), vec![]).await.unwrap();

    stream.push_inbound(error_frame(-1, 2104, FARM_OK_MSG));
    bus.read_and_route_message().await.unwrap();

    assert!(sub.try_next_routed().is_none(), "unrouted notice must not be delivered to a subscription");
}

/// Request-less hard error (id = -1) is uncorrelatable, so it fails every
/// in-flight *one-shot* shared request fast (`RequestIds` here) while leaving
/// *streaming* shared requests (`RequestPositions`) untouched — and still fans
/// out to the global notice stream. Regression for #694 (callers hung forever).
#[tokio::test]
async fn request_less_hard_error_fails_one_shot_and_spares_stream() {
    let (stream, bus) = make_bus();
    let mut notice_stream = bus.notice_subscribe();
    let mut one_shot = bus.send_shared_request(OutgoingMessages::RequestIds, vec![]).await.unwrap();
    let mut streaming = bus.send_shared_request(OutgoingMessages::RequestPositions, vec![]).await.unwrap();

    // 321 "read-only mode" is the live-reproduced case; non-warning, id = -1.
    stream.push_inbound(error_frame(-1, 321, READ_ONLY_MSG));
    bus.read_and_route_message().await.unwrap();

    // One-shot caller fails fast with the real error instead of hanging. Read via
    // the legacy `next()` projection — the same path `next_valid_order_id` and the
    // `one_shot_shared` helper consume — so a `Some(Err(..))` surfaces to callers.
    let item = tokio::time::timeout(TICK, one_shot.next())
        .await
        .expect("one-shot got no error before timeout")
        .expect("subscription closed");
    match item {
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
    let notice = tokio::time::timeout(TICK, notice_stream.next()).await.unwrap().unwrap().expect_notice();
    assert_eq!(notice.request_id, None);
    assert_eq!(notice.code, 321);
}

/// A request-less *warning* stays notice-only: it must not fail an in-flight
/// one-shot shared request (only non-warning hard errors trip fail-fast).
#[tokio::test]
async fn request_less_warning_does_not_fail_one_shot() {
    let (stream, bus) = make_bus();
    let mut one_shot = bus.send_shared_request(OutgoingMessages::RequestIds, vec![]).await.unwrap();

    stream.push_inbound(error_frame(-1, 2104, FARM_OK_MSG));
    bus.read_and_route_message().await.unwrap();

    assert!(one_shot.try_next_routed().is_none(), "warning must not fail a one-shot shared request");
}

/// A request-less *system message* (1102, connectivity restored with data
/// maintained) reports a connection-wide state change, not a failed request.
/// It must reach the notice stream without failing in-flight one-shot shared
/// requests - `managed_accounts`, `server_time`, `next_valid_order_id`.
#[tokio::test]
async fn request_less_system_message_does_not_fail_one_shot() {
    let (stream, bus) = make_bus();
    let mut notice_stream = bus.notice_subscribe();
    let mut one_shot = bus.send_shared_request(OutgoingMessages::RequestIds, vec![]).await.unwrap();

    let code = crate::messages::CONNECTIVITY_RESTORED_DATA_MAINTAINED_CODE;
    stream.push_inbound(error_frame(-1, code, CONNECTIVITY_RESTORED_MSG));
    bus.read_and_route_message().await.unwrap();

    assert!(
        one_shot.try_next_routed().is_none(),
        "system message must not fail a one-shot shared request"
    );

    let notice = tokio::time::timeout(TICK, notice_stream.next()).await.unwrap().unwrap().expect_notice();
    assert_eq!(notice.code, code);
    assert!(notice.is_system_message());
}

/// A notice bound to an id below the request floor is an order's: it goes to
/// the order subscription for that id.
#[tokio::test]
async fn warning_with_order_id_routes_to_order_channel() {
    let (stream, bus) = make_bus();
    let mut sub = bus.send_order_request(OrderId::from(7), vec![]).await.unwrap();

    stream.push_inbound(error_frame(7, 2104, "Order warning"));
    bus.read_and_route_message().await.unwrap();

    let item = next_routed(&mut sub).await;
    match item {
        RoutedItem::Notice(notice) => {
            assert_eq!(notice.code, 2104);
            assert_eq!(notice.message, "Order warning");
        }
        other => panic!("expected RoutedItem::Notice, got {other:?}"),
    }
}

// ---- end-to-end Subscription consumer tests for Notice delivery ----
//
// Mirror the dispatcher routing tests above, one layer up: drive bytes through
// the production dispatcher and assert via the public async `Subscription<T>`
// API that the consumer sees `SubscriptionItem::Notice` / `Err(_)` / `None` as
// expected.

use crate::subscriptions::r#async::Subscription;
use crate::subscriptions::{DecoderContext, StreamDecoder, SubscriptionItem, SubscriptionItemStreamExt};
use futures::StreamExt;

const CONNECTIVITY_RESTORED_MSG: &str = "Connectivity between IB and TWS has been restored - data maintained.";
const READ_ONLY_MSG: &str = "The API interface is currently in Read-Only mode.";

async fn make_request_subscription(request_id: RequestId) -> (MemoryStream, Arc<AsyncTcpMessageBus<MemoryStream>>, Subscription<NoticeTestData>) {
    let (stream, bus) = make_bus();
    let internal = bus.send_request(request_id, vec![]).await.unwrap();
    let sub = Subscription::new_from_internal(internal, bus.clone(), Some(request_id.raw()), None, DecoderContext::default());
    (stream, bus, sub)
}

async fn make_order_subscription(order_id: OrderId) -> (MemoryStream, Arc<AsyncTcpMessageBus<MemoryStream>>, Subscription<NoticeTestData>) {
    let (stream, bus) = make_bus();
    let internal = bus.send_order_request(order_id, vec![]).await.unwrap();
    let sub = Subscription::new_from_internal(internal, bus.clone(), None, Some(order_id.value()), DecoderContext::default());
    (stream, bus, sub)
}

/// Number of length-prefixed frames in `captured` whose payload is `payload`.
fn count_frames(captured: &[u8], payload: &[u8]) -> usize {
    frame_payloads(captured).into_iter().filter(|frame| *frame == payload).count()
}

/// The payloads of the length-prefixed frames in `captured`, in write order.
fn frame_payloads(captured: &[u8]) -> Vec<&[u8]> {
    helpers::captured_frames(captured)
}

/// Wait until `captured` holds `expected` frames equal to `payload`, or the
/// deadline passes. Async `Drop` spawns the cancel send, so a count can only
/// be asserted after that task has had a chance to run.
async fn wait_for_frames(stream: &MemoryStream, payload: &[u8], expected: usize) -> usize {
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    loop {
        let count = count_frames(&stream.captured(), payload);
        if count >= expected || std::time::Instant::now() >= deadline {
            return count;
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

/// TWS keeps one positions stream per client (`CancelPositions` carries no id),
/// so with two live `RequestPositions` subscriptions the first drop must not
/// write the cancel, the survivor must keep receiving, and the last drop writes
/// exactly one cancel. Subscriptions are built through the production
/// `SubscriptionBuilder::send_shared`.
#[tokio::test]
async fn shared_subscription_cancel_waits_for_last_subscriber() {
    use crate::accounts::PositionUpdate;
    use crate::client::builders::r#async::SubscriptionBuilder;

    let (stream, bus) = make_bus();
    let cancel = <PositionUpdate as StreamDecoder<PositionUpdate>>::cancel_message(0, None, None)
        .unwrap()
        .expect("type has a cancel");

    let make = || async {
        let message_bus: Arc<dyn AsyncMessageBus> = bus.clone();
        SubscriptionBuilder::<PositionUpdate>::new_with_components(DecoderContext::default(), message_bus)
            .send_shared(OutgoingMessages::RequestPositions, b"positions".to_vec())
            .await
            .unwrap()
    };
    let first = make().await;
    let mut second = make().await;

    drop(first);
    // Give a wrongly spawned cancel time to land before asserting its absence.
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert_eq!(
        count_frames(&stream.captured(), &cancel),
        0,
        "cancel written while a subscription is still live"
    );

    // TWS answers each request: the survivor passes over the first reply.
    for _ in 0..2 {
        stream.push_inbound(binary_proto(
            crate::messages::IncomingMessages::PositionEnd as i32,
            &crate::proto::PositionEnd {},
        ));
        bus.read_and_route_message().await.unwrap();
    }
    let item = next_item(&mut second).await.expect("survivor received nothing").unwrap();
    assert!(matches!(item, SubscriptionItem::Data(PositionUpdate::End)), "got: {item:?}");

    drop(second);
    assert_eq!(wait_for_frames(&stream, &cancel, 1).await, 1, "last drop must write exactly one cancel");
}

/// `Orders` has no cancel message, so its drop writes nothing; the count for
/// its request type must still return to zero, or a later cancel for the
/// type would be withheld. The release runs in the task `Drop` spawns.
///
/// Built the way `open_orders()` builds it: `send_shared_request` then
/// `new_from_internal_simple`, with nothing naming the request type. The
/// drop can only reach the count because the subscription derives the type
/// from the internal subscription's cleanup signal.
#[tokio::test]
async fn shared_subscription_without_cancel_message_releases_count() {
    use crate::orders::Orders;

    let (stream, bus) = make_bus();
    let count = || async { bus.shared_channels.live(OutgoingMessages::RequestOpenOrders).await };

    let internal = bus
        .send_shared_request(OutgoingMessages::RequestOpenOrders, b"open-orders".to_vec())
        .await
        .unwrap();
    let sub = Subscription::<Orders>::new_from_internal_simple(internal, bus.clone(), DecoderContext::default());
    assert_eq!(count().await, 1);

    drop(sub);
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while count().await != 0 && std::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    assert_eq!(count().await, 0, "count leaked for a type with no cancel message");
    assert_eq!(count_frames(&stream.captured(), b"open-orders"), 1, "only the request was written");
}

/// A shared subscription that reads its end marker still releases its count on
/// drop: the cancel-after-end guard applies only to request-id subscriptions.
#[tokio::test]
async fn shared_subscription_ended_natively_still_releases_count() {
    use crate::orders::Orders;

    let (stream, bus) = make_bus();
    let count = || async { bus.shared_channels.live(OutgoingMessages::RequestOpenOrders).await };

    let internal = bus
        .send_shared_request(OutgoingMessages::RequestOpenOrders, b"open-orders".to_vec())
        .await
        .unwrap();
    let mut sub = Subscription::<Orders>::new_from_internal_simple(internal, bus.clone(), DecoderContext::default());

    stream.push_inbound(binary_proto(
        crate::messages::IncomingMessages::OpenOrderEnd as i32,
        &crate::proto::OpenOrdersEnd {},
    ));
    bus.read_and_route_message().await.unwrap();
    assert!(next_item(&mut sub).await.is_none(), "OpenOrderEnd ends the stream");
    assert!(sub.ended_natively());

    drop(sub);
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while count().await != 0 && std::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    assert_eq!(count().await, 0, "count leaked after a natural end");
}

type PositionsSubscription = Subscription<crate::accounts::PositionUpdate>;

async fn positions_subscription(bus: &Arc<AsyncTcpMessageBus<MemoryStream>>) -> PositionsSubscription {
    let internal = bus
        .send_shared_request(OutgoingMessages::RequestPositions, b"positions".to_vec())
        .await
        .unwrap();
    Subscription::new_from_internal(internal, bus.clone(), None, None, DecoderContext::default())
}

fn positions_cancel() -> Vec<u8> {
    <crate::accounts::PositionUpdate as StreamDecoder<crate::accounts::PositionUpdate>>::cancel_message(0, None, None)
        .unwrap()
        .expect("type has a cancel")
}

async fn positions_live(bus: &Arc<AsyncTcpMessageBus<MemoryStream>>) -> usize {
    bus.shared_channels.live(OutgoingMessages::RequestPositions).await
}

/// Wait until the count for `RequestPositions` reaches `expected`, or the
/// deadline passes; the release runs in the task `Drop` spawns.
async fn wait_for_positions_live(bus: &Arc<AsyncTcpMessageBus<MemoryStream>>, expected: usize) -> usize {
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    loop {
        let live = positions_live(bus).await;
        if live == expected || std::time::Instant::now() >= deadline {
            return live;
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

/// A shared subscription dropped on a thread with no runtime still writes its
/// cancel and releases its count, so the next subscription of the type can
/// cancel too (#848). Before, the count leaked and every later drop of the
/// type withheld its cancel until the next reconnect.
#[tokio::test]
async fn shared_subscription_dropped_outside_runtime_cancels() {
    let (stream, bus) = make_bus();
    let cancel = positions_cancel();

    let sub = positions_subscription(&bus).await;
    std::thread::spawn(move || drop(sub)).join().expect("drop outside a runtime panicked");
    assert_eq!(wait_for_frames(&stream, &cancel, 1).await, 1, "off-runtime drop must write the cancel");

    drop(positions_subscription(&bus).await);
    assert_eq!(
        wait_for_frames(&stream, &cancel, 2).await,
        2,
        "count leaked: next drop withheld its cancel"
    );
}

/// A reset ends every shared subscription, so the count restarts at zero for
/// the new session: a resubscription made after the reset is the only live one
/// and its drop writes the cancel even while the dead handle is still held.
#[tokio::test]
async fn shared_count_restarts_after_reset() {
    let (stream, bus) = make_bus();
    let cancel = positions_cancel();

    let old = positions_subscription(&bus).await;
    bus.reset_channels().await;
    assert_eq!(positions_live(&bus).await, 0);

    let new = positions_subscription(&bus).await;
    drop(new);
    assert_eq!(wait_for_frames(&stream, &cancel, 1).await, 1, "cancel withheld by a dead handle");

    drop(old);
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert_eq!(count_frames(&stream.captured(), &cancel), 1, "dead handle wrote a cancel");
}

/// A handle from before the reset is dead: its drop must neither cancel on the
/// new session, which has no such stream, nor touch the new session's count.
#[tokio::test]
async fn stale_shared_handle_neither_cancels_nor_decrements() {
    let (stream, bus) = make_bus();
    let cancel = positions_cancel();

    let old = positions_subscription(&bus).await;
    bus.reset_channels().await;
    let new = positions_subscription(&bus).await;

    drop(old);
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert_eq!(count_frames(&stream.captured(), &cancel), 0, "dead handle wrote a cancel");
    assert_eq!(positions_live(&bus).await, 1);

    drop(new);
    assert_eq!(wait_for_frames(&stream, &cancel, 1).await, 1);
    assert_eq!(wait_for_positions_live(&bus, 0).await, 0);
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
    let open_order = || {
        (
            M::OpenOrder,
            binary_proto(
                M::OpenOrder as i32,
                &crate::proto::OpenOrder {
                    order_id: Some(7),
                    ..Default::default()
                },
            ),
        )
    };
    let open_orders_end = || (M::OpenOrderEnd, binary_proto(M::OpenOrderEnd as i32, &crate::proto::OpenOrdersEnd {}));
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
            data: (
                M::CompletedOrder,
                binary_proto(M::CompletedOrder as i32, &crate::proto::CompletedOrder::default()),
            ),
            end: (
                M::CompletedOrdersEnd,
                binary_proto(M::CompletedOrdersEnd as i32, &crate::proto::CompletedOrdersEnd {}),
            ),
        },
        ReplyFrames {
            request: OutgoingMessages::RequestPositions,
            data: (M::Position, binary_proto(M::Position as i32, &crate::proto::Position::default())),
            end: (M::PositionEnd, binary_proto(M::PositionEnd as i32, &crate::proto::PositionEnd {})),
        },
    ]
}

/// A second request made while the first one's reply is arriving reads its
/// own full reply, not the tail of the first: TWS answers each request with
/// a full reply and its own end marker, in the order sent.
#[tokio::test]
async fn overlapping_shared_request_reads_its_own_reply() {
    for ReplyFrames {
        request,
        data: (data_type, data),
        end: (end_type, end),
    } in reply_frames()
    {
        let (stream, bus) = make_bus();
        let mut first = bus.send_shared_request(request, vec![]).await.unwrap();
        stream.push_inbound(data.clone());
        bus.read_and_route_message().await.unwrap();

        let mut second = bus.send_shared_request(request, vec![]).await.unwrap();
        for frame in [end.clone(), data.clone(), end.clone()] {
            stream.push_inbound(frame);
            bus.read_and_route_message().await.unwrap();
        }

        let mut second_reply = Vec::new();
        for _ in 0..2 {
            second_reply.push(next_message(&mut second).await.message_type());
        }
        assert_eq!(second_reply, [data_type, end_type], "{request:?}: second request read another reply");
        assert!(second.try_next_routed().is_none(), "{request:?}: second request read past its reply");

        let mut first_reply = Vec::new();
        for _ in 0..3 {
            first_reply.push(next_message(&mut first).await.message_type());
        }
        assert_eq!(first_reply, [data_type, end_type, data_type], "{request:?}");
    }
}

/// `all_open_orders` overlapping `open_orders` reads its own result set:
/// both replies carry `OpenOrder` frames and `OpenOrderEnd`, and TWS sends
/// the own-orders reply first.
#[tokio::test]
async fn overlapping_open_orders_and_all_open_orders_read_own_result_sets() {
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

    let mut own = bus.send_shared_request(OutgoingMessages::RequestOpenOrders, vec![]).await.unwrap();
    let mut all = bus.send_shared_request(OutgoingMessages::RequestAllOpenOrders, vec![]).await.unwrap();
    for frame in [open_order(1), end(), open_order(1), open_order(2), end()] {
        stream.push_inbound(frame);
        bus.read_and_route_message().await.unwrap();
    }

    async fn read(sub: &mut AsyncInternalSubscription, count: usize) -> Vec<(M, Option<i32>)> {
        let mut reply = Vec::new();
        for _ in 0..count {
            let message = next_message(sub).await;
            reply.push((message.message_type(), message.order_id()));
        }
        reply
    }
    assert_eq!(read(&mut own, 2).await, [(M::OpenOrder, Some(1)), (M::OpenOrderEnd, None)]);
    assert_eq!(
        read(&mut all, 3).await,
        [(M::OpenOrder, Some(1)), (M::OpenOrder, Some(2)), (M::OpenOrderEnd, None)]
    );
    assert!(all.try_next_routed().is_none(), "all_open_orders read past its reply");
}

/// TWS draws no reply to `reqAutoOpenOrders` and its stream has no end
/// marker: an `open_orders` reply on the same client ends only that request,
/// and the auto stream reads on.
#[tokio::test]
async fn auto_open_orders_survives_open_orders_reply() {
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

    let mut auto = bus.send_shared_request(OutgoingMessages::RequestAutoOpenOrders, vec![]).await.unwrap();
    let mut own = bus.send_shared_request(OutgoingMessages::RequestOpenOrders, vec![]).await.unwrap();
    for frame in [open_order(1), end(), open_order(2)] {
        stream.push_inbound(frame);
        bus.read_and_route_message().await.unwrap();
    }

    async fn read(sub: &mut AsyncInternalSubscription, count: usize) -> Vec<(M, Option<i32>)> {
        let mut items = Vec::new();
        for _ in 0..count {
            let message = next_message(sub).await;
            items.push((message.message_type(), message.order_id()));
        }
        items
    }
    assert_eq!(read(&mut own, 2).await, [(M::OpenOrder, Some(1)), (M::OpenOrderEnd, None)]);
    assert_eq!(read(&mut auto, 2).await, [(M::OpenOrder, Some(1)), (M::OpenOrder, Some(2))]);
    assert!(auto.try_next_routed().is_none(), "auto_open_orders read an end marker");
}

/// A reset ends every unanswered request with its session: a request made
/// after it reads the first reply that arrives.
#[tokio::test]
async fn reset_forgets_unanswered_replies() {
    use crate::messages::IncomingMessages as M;
    let (stream, bus) = make_bus();

    let _unanswered = bus.send_shared_request(OutgoingMessages::RequestOpenOrders, vec![]).await.unwrap();
    bus.reset_channels().await;
    let mut after = bus.send_shared_request(OutgoingMessages::RequestOpenOrders, vec![]).await.unwrap();
    stream.push_inbound(binary_proto(M::OpenOrderEnd as i32, &crate::proto::OpenOrdersEnd {}));
    bus.read_and_route_message().await.unwrap();

    assert_eq!(next_message(&mut after).await.message_type(), M::OpenOrderEnd);
}

/// A `cancelPositions` written right after `reqPositions` does not stop the reply: live, all
/// four positions and the `PositionEnd` arrived after it. The cancelled request stays counted,
/// so a request written next passes over that reply and reads its own.
#[tokio::test]
async fn cancelled_positions_request_stays_counted() {
    use crate::messages::IncomingMessages as M;
    let ReplyFrames { data, end, .. } = reply_frames()
        .into_iter()
        .find(|frames| frames.request == OutgoingMessages::RequestPositions)
        .expect("positions frames");
    let (stream, bus) = make_bus();

    let cancelled = bus.send_shared_request(OutgoingMessages::RequestPositions, vec![]).await.unwrap();
    let ticket = cancelled.shared_ticket().expect("a shared subscription carries its ticket");
    bus.cancel_shared_subscription(ticket, Some(positions_cancel())).await.unwrap();
    drop(cancelled);
    let mut after = bus.send_shared_request(OutgoingMessages::RequestPositions, vec![]).await.unwrap();
    for frame in [&data.1, &end.1] {
        stream.push_inbound(frame.clone());
        bus.read_and_route_message().await.unwrap();
    }
    assert!(after.try_next_routed().is_none(), "read the cancelled request's reply");
    for frame in [&data.1, &end.1] {
        stream.push_inbound(frame.clone());
        bus.read_and_route_message().await.unwrap();
    }

    assert_eq!(next_message(&mut after).await.message_type(), M::Position);
    assert_eq!(next_message(&mut after).await.message_type(), M::PositionEnd);
    assert_eq!(bus.shared_channels.unanswered(M::PositionEnd), 0, "both replies answered");
}

/// A request-less 2151 retires one outstanding positions reply even when no subscription still
/// waits for it: the first request here was cancelled, so the first 2151 ends only the second
/// and retires one reply, and the second 2151 retires the other. A request made after them
/// reads the first `PositionEnd` that arrives instead of waiting for a reply that never comes.
#[tokio::test]
async fn positions_unavailable_retires_one_outstanding_reply() {
    use crate::messages::{IncomingMessages as M, POSITIONS_UNAVAILABLE_CODE};
    let (stream, bus) = make_bus();

    let cancelled = bus.send_shared_request(OutgoingMessages::RequestPositions, vec![]).await.unwrap();
    let ticket = cancelled.shared_ticket().expect("a shared subscription carries its ticket");
    bus.cancel_shared_subscription(ticket, None).await.unwrap();
    drop(cancelled);
    let _second = bus.send_shared_request(OutgoingMessages::RequestPositions, vec![]).await.unwrap();
    let mut counts = Vec::new();
    for _ in 0..2 {
        stream.push_inbound(error_frame(-1, POSITIONS_UNAVAILABLE_CODE, POSITIONS_UNAVAILABLE_MSG));
        bus.read_and_route_message().await.unwrap();
        counts.push(bus.shared_channels.unanswered(M::PositionEnd));
    }
    let mut after = bus.send_shared_request(OutgoingMessages::RequestPositions, vec![]).await.unwrap();
    stream.push_inbound(position_end_frame());
    bus.read_and_route_message().await.unwrap();

    assert_eq!(counts, [1, 0]);
    assert_eq!(next_message(&mut after).await.message_type(), M::PositionEnd);
}

/// One request-less 2151 ends every positions request still waiting for its `PositionEnd`
/// (#1359), so it retires one outstanding reply for each request it ends. A request made after
/// it reads the next `PositionEnd` even when TWS sends a single 2151 for several requests.
#[tokio::test]
async fn one_positions_unavailable_retires_every_waiting_request() {
    use crate::messages::{IncomingMessages as M, POSITIONS_UNAVAILABLE_CODE};
    let (stream, bus) = make_bus();

    let mut first = bus.send_shared_request(OutgoingMessages::RequestPositions, vec![]).await.unwrap();
    let mut second = bus.send_shared_request(OutgoingMessages::RequestPositions, vec![]).await.unwrap();
    stream.push_inbound(error_frame(-1, POSITIONS_UNAVAILABLE_CODE, POSITIONS_UNAVAILABLE_MSG));
    bus.read_and_route_message().await.unwrap();
    let count = bus.shared_channels.unanswered(M::PositionEnd);
    let mut after = bus.send_shared_request(OutgoingMessages::RequestPositions, vec![]).await.unwrap();
    stream.push_inbound(position_end_frame());
    bus.read_and_route_message().await.unwrap();

    assert_eq!(count, 0, "a reply of an ended request still counted");
    for waiting in [&mut first, &mut second] {
        assert!(
            matches!(waiting.try_next_routed(), Some(RoutedItem::Notice(notice)) if notice.code == POSITIONS_UNAVAILABLE_CODE),
            "a waiting request missed the 2151"
        );
    }
    assert_eq!(next_message(&mut after).await.message_type(), M::PositionEnd);
}

/// A 2151 that arrives while a positions request is still being written
/// answers an earlier request: it ends the earlier subscription and retires
/// its reply, but the new subscription passes over it, stays counted, and
/// reads its own reply.
#[tokio::test]
async fn positions_unavailable_during_a_write_spares_the_request_being_written() {
    use crate::messages::{IncomingMessages as M, POSITIONS_UNAVAILABLE_CODE};
    use futures::FutureExt;
    let (stream, bus) = make_bus();

    let mut first = bus.send_shared_request(OutgoingMessages::RequestPositions, vec![]).await.unwrap();
    let (finish_write, can_finish) = tokio::sync::oneshot::channel();
    let started = AtomicBool::new(false);
    let mut pending = std::pin::pin!(bus
        .shared_channels
        .subscribe(OutgoingMessages::RequestPositions, None, &started, || async {
            can_finish.await.unwrap();
            Ok(())
        }));
    assert!(pending.as_mut().now_or_never().is_none());

    stream.push_inbound(error_frame(-1, POSITIONS_UNAVAILABLE_CODE, POSITIONS_UNAVAILABLE_MSG));
    bus.read_and_route_message().await.unwrap();
    finish_write.send(()).unwrap();
    let shared = pending.await.unwrap();
    let mut second = AsyncInternalSubscription::with_cleanup(shared.receiver, bus.cleanup_sender.clone()).shared(shared.ticket, shared.skip);

    assert!(
        matches!(first.try_next_routed(), Some(RoutedItem::Notice(notice)) if notice.code == POSITIONS_UNAVAILABLE_CODE),
        "the earlier request missed the 2151"
    );
    assert!(second.try_next_routed().is_none(), "the request being written read the 2151");
    assert_eq!(
        bus.shared_channels.unanswered(M::PositionEnd),
        1,
        "the request being written lost its count"
    );

    stream.push_inbound(position_end_frame());
    bus.read_and_route_message().await.unwrap();
    assert_eq!(next_message(&mut second).await.message_type(), M::PositionEnd);
    assert_eq!(bus.shared_channels.unanswered(M::PositionEnd), 0);
}

/// A shared request without a cancel stays counted when its subscription
/// ends without a cancel: TWS still sends its reply, and a later request
/// passes over it.
#[tokio::test]
async fn ending_without_a_cancel_keeps_the_request_counted() {
    use crate::messages::IncomingMessages as M;
    let (stream, bus) = make_bus();

    let dropped = bus.send_shared_request(OutgoingMessages::RequestOpenOrders, vec![]).await.unwrap();
    let ticket = dropped.shared_ticket().expect("a shared subscription carries its ticket");
    bus.cancel_shared_subscription(ticket, None).await.unwrap();
    drop(dropped);
    let mut after = bus.send_shared_request(OutgoingMessages::RequestOpenOrders, vec![]).await.unwrap();
    stream.push_inbound(binary_proto(M::OpenOrderEnd as i32, &crate::proto::OpenOrdersEnd {}));
    bus.read_and_route_message().await.unwrap();
    assert!(after.try_next_routed().is_none(), "read the dropped request's reply");
    stream.push_inbound(binary_proto(M::OpenOrderEnd as i32, &crate::proto::OpenOrdersEnd {}));
    bus.read_and_route_message().await.unwrap();

    assert_eq!(next_message(&mut after).await.message_type(), M::OpenOrderEnd);
    assert_eq!(bus.shared_channels.unanswered(M::OpenOrderEnd), 0, "both replies answered");
}

/// The open-orders channel maps three response types. A reset that walked the
/// channels by response type failed it three times; it must fail it once.
#[tokio::test]
async fn reset_fails_a_shared_channel_once() {
    let (_stream, bus) = make_bus();
    let mut open_orders = bus.send_shared_request(OutgoingMessages::RequestOpenOrders, vec![]).await.unwrap();

    bus.reset_channels().await;

    let items: Vec<_> = std::iter::from_fn(|| open_orders.try_next_routed()).collect();
    assert!(matches!(items.as_slice(), [RoutedItem::Error(Error::ConnectionReset)]), "{items:?}");
}

type AccountUpdatesSubscription = Subscription<crate::accounts::AccountUpdate>;

fn account(name: &str) -> crate::accounts::AccountId {
    crate::accounts::AccountId(name.to_string())
}

// The request bytes name the account so each account's writes can be counted.
fn account_updates_request(name: &str) -> Vec<u8> {
    format!("account-updates {name}").into_bytes()
}

async fn account_updates_subscription(bus: &Arc<AsyncTcpMessageBus<MemoryStream>>, name: &str) -> Result<AccountUpdatesSubscription, Error> {
    let internal = bus.send_account_updates_request(&account(name), account_updates_request(name)).await?;
    Ok(Subscription::new_from_internal(
        internal,
        bus.clone(),
        None,
        None,
        DecoderContext::default(),
    ))
}

fn account_updates_cancel() -> Vec<u8> {
    <crate::accounts::AccountUpdate as StreamDecoder<crate::accounts::AccountUpdate>>::cancel_message(0, None, None)
        .unwrap()
        .expect("type has a cancel")
}

async fn account_updates_slot(bus: &AsyncTcpMessageBus<MemoryStream>) -> Option<crate::accounts::AccountId> {
    bus.shared_channels.account_updates().await
}

/// The same account again shares the one TWS stream: both requests go out,
/// and only the last cancel frees the slot.
#[tokio::test]
async fn account_updates_same_account_shares() {
    let (stream, bus) = make_bus();
    let cancel = account_updates_cancel();

    let first = account_updates_subscription(&bus, "DU1").await.unwrap();
    let second = account_updates_subscription(&bus, "DU1").await.unwrap();
    assert_eq!(count_frames(&stream.captured(), &account_updates_request("DU1")), 1);
    assert_eq!(bus.shared_channels.live(OutgoingMessages::RequestAccountData).await, 2);

    first.cancel().await;
    assert_eq!(
        count_frames(&stream.captured(), &cancel),
        0,
        "cancel written while a subscription is still live"
    );
    assert_eq!(account_updates_slot(&bus).await, Some(account("DU1")));

    second.cancel().await;
    assert_eq!(count_frames(&stream.captured(), &cancel), 1);
    assert_eq!(account_updates_slot(&bus).await, None);
}

/// What `sub` has queued: the order id of each `OpenOrder`, `None` for each
/// `OpenOrderEnd`.
fn queued_open_orders(sub: &mut AsyncInternalSubscription) -> Vec<Option<i32>> {
    std::iter::from_fn(|| sub.try_next_routed())
        .map(|item| match item {
            RoutedItem::Response(message) if message.message_type() == IncomingMessages::OpenOrder => message.order_id(),
            RoutedItem::Response(message) if message.message_type() == IncomingMessages::OpenOrderEnd => None,
            other => panic!("unexpected item {other:?}"),
        })
        .collect()
}

async fn open_orders_subscription(bus: &AsyncTcpMessageBus<MemoryStream>) -> AsyncInternalSubscription {
    bus.send_shared_request(OutgoingMessages::RequestOpenOrders, b"open-orders".to_vec())
        .await
        .unwrap()
}

async fn route_frames(stream: &MemoryStream, bus: &AsyncTcpMessageBus<MemoryStream>, frames: impl IntoIterator<Item = Vec<u8>>) {
    for frame in frames {
        stream.push_inbound(frame);
        bus.read_and_route_message().await.unwrap();
    }
}

#[tokio::test]
async fn restored_outages_survive_without_a_notice_subscriber() {
    let (stream, bus) = make_bus();
    let client = crate::Client::stubbed(bus.clone(), server_versions::PROTOBUF_REST_MESSAGES_3);

    let before = client.restored_outages();
    route_frames(&stream, &bus, [error_frame(-1, 1102, "Connectivity restored")]).await;
    let after_lone_restore = client.restored_outages();

    route_frames(
        &stream,
        &bus,
        [
            error_frame(-1, 1100, "Connectivity lost"),
            error_frame(-1, 1100, "Connectivity still lost"),
            error_frame(-1, 1102, "Connectivity restored"),
        ],
    )
    .await;
    let after_outage = client.restored_outages();

    let initial = RestoredOutages { socket: 0, count: 0 };
    assert_eq!(before, initial);
    assert_eq!(after_lone_restore, initial);
    assert_eq!(after_outage, RestoredOutages { socket: 0, count: 1 });
}

/// While TWS reports its link lost, a listing is refused before it is written
/// or counted, so a listing after the 1102 reads the next reply TWS sends.
#[tokio::test]
async fn open_orders_refused_while_tws_link_is_lost() {
    use crate::messages::IncomingMessages as M;
    use crate::messages::OutgoingMessages as O;

    let (stream, bus) = make_bus();
    let _before_loss = open_orders_subscription(&bus).await;
    let before_loss = stream.captured();

    route_frames(&stream, &bus, [error_frame(-1, 1100, "Connectivity lost")]).await;

    for request in [O::RequestOpenOrders, O::RequestAllOpenOrders] {
        let result = bus.send_shared_request(request, b"refused".to_vec()).await;
        assert!(matches!(result, Err(Error::TwsLinkLost)), "{request:?} was not refused");
        assert_eq!(stream.captured(), before_loss, "{request:?} wrote to the socket");
        assert_eq!(bus.shared_channels.unanswered(M::OpenOrderEnd), 1, "{request:?} changed the reply queue");
    }

    route_frames(&stream, &bus, [error_frame(-1, 1102, "Connectivity restored")]).await;
    let mut restored = bus.send_shared_request(O::RequestAllOpenOrders, b"restored".to_vec()).await.unwrap();
    route_frames(&stream, &bus, open_orders_reply(41).into_iter().chain(open_orders_reply(42))).await;

    assert_eq!(stream.captured(), [before_loss, encode_raw_length(b"restored")].concat());
    assert_eq!(queued_open_orders(&mut restored), [Some(42), None]);
    assert_eq!(bus.shared_channels.unanswered(M::OpenOrderEnd), 0);
}

/// A clone of a subscription still skipping an earlier reply skips what the
/// original has left to skip, whether or not the earlier end marker was
/// dispatched before the clone was made, and reads the same own reply.
#[tokio::test]
async fn shared_clone_skips_what_its_original_has_left() {
    for old_end_dispatched in [false, true] {
        let (stream, bus) = make_bus();
        let _first = open_orders_subscription(&bus).await;
        let mut second = open_orders_subscription(&bus).await;
        let old_reply = open_orders_reply(1);
        let queued = if old_end_dispatched { old_reply.len() } else { 0 };
        route_frames(&stream, &bus, old_reply[..queued].to_vec()).await;
        let mut clone = second.clone();
        route_frames(&stream, &bus, old_reply.into_iter().skip(queued).chain(open_orders_reply(2))).await;

        for subscriber in [&mut second, &mut clone] {
            assert_eq!(
                queued_open_orders(subscriber),
                [Some(2), None],
                "old end dispatched: {old_end_dispatched}"
            );
        }
    }
}

/// A reset ends every receiver of the old session, clones made before or
/// after it included, with or without replies left to skip; a subscription
/// made after the reset reads only its own reply.
#[tokio::test]
async fn shared_reset_retires_old_receivers() {
    for skip_pending in [false, true] {
        let (stream, bus) = make_bus();
        let first = open_orders_subscription(&bus).await;
        let mut old = if skip_pending {
            open_orders_subscription(&bus).await
        } else {
            first.clone()
        };
        let mut cloned_before_reset = old.clone();

        bus.reset_channels().await;
        let mut cloned_after_reset = old.clone();
        let mut fresh = open_orders_subscription(&bus).await;
        route_frames(&stream, &bus, open_orders_reply(2)).await;

        for old_receiver in [&mut old, &mut cloned_before_reset, &mut cloned_after_reset] {
            assert!(
                matches!(old_receiver.try_next_routed(), Some(RoutedItem::Error(Error::ConnectionReset))),
                "skip pending: {skip_pending}"
            );
            assert!(old_receiver.try_next_routed().is_none(), "skip pending: {skip_pending}");
        }
        assert_eq!(queued_open_orders(&mut fresh), [Some(2), None], "skip pending: {skip_pending}");
    }
}

/// Lag while a subscription still skips an earlier reply ends it: the
/// dropped frames may hold the end marker that separates the two replies. A
/// subscription with nothing to skip yields the gap and reads on.
#[tokio::test]
async fn shared_lag_before_skipped_end_is_terminal() {
    let (stream, bus) = make_bus();
    let capacity = ChannelClass::of_shared(OutgoingMessages::RequestOpenOrders).capacity(bus.channel_capacity);
    let mut first = open_orders_subscription(&bus).await;
    let mut second = open_orders_subscription(&bus).await;
    let mut clone = second.clone();
    let [_, first_end] = open_orders_reply(1);
    let [order, second_end] = open_orders_reply(2);
    // A full channel of the second reply evicts the first reply's end marker
    // and the second reply's first frame.
    let second_reply = std::iter::repeat_n(order, capacity).chain([second_end]);
    route_frames(&stream, &bus, std::iter::once(first_end).chain(second_reply)).await;

    for subscriber in [&mut second, &mut clone] {
        assert!(matches!(
            subscriber.try_next_routed(),
            Some(RoutedItem::Error(Error::Gap(Gap::Lagged { skipped: 2 })))
        ));
        assert!(subscriber.try_next_routed().is_none());
    }
    assert!(matches!(first.try_next_routed(), Some(RoutedItem::Gap(Gap::Lagged { skipped: 2 }))));
    // Read in turns: a long `now_or_never` loop runs out of tokio's budget.
    let mut rest = Vec::new();
    while let Some(item) = try_next_routed(&mut first).await {
        match item {
            RoutedItem::Response(message) => rest.push(message.message_type()),
            other => panic!("unexpected item {other:?}"),
        }
    }
    assert_eq!(rest.len(), capacity, "the first subscription lost frames after the gap");
    assert_eq!(rest.last(), Some(&IncomingMessages::OpenOrderEnd));
}

/// A reset while a shared write is pending ends the existing receivers at
/// once, refuses the pending subscription when its write returns, and leaves
/// the next session's subscription its own reply.
#[tokio::test]
async fn shared_reset_retires_receivers_during_pending_write() {
    use futures::FutureExt;

    let (stream, bus) = make_bus();
    let mut original = open_orders_subscription(&bus).await;
    let (finish_write, can_finish) = tokio::sync::oneshot::channel();
    let started = AtomicBool::new(false);
    let mut pending = std::pin::pin!(bus
        .shared_channels
        .subscribe(OutgoingMessages::RequestOpenOrders, None, &started, || async {
            can_finish.await.unwrap();
            Ok(())
        }));
    assert!(pending.as_mut().now_or_never().is_none());

    let mut reset = std::pin::pin!(bus.reset_channels());
    assert!(reset.as_mut().now_or_never().is_none());
    let mut clone = original.clone();
    for subscriber in [&mut original, &mut clone] {
        assert!(matches!(subscriber.try_next_routed(), Some(RoutedItem::Error(Error::ConnectionReset))));
        assert!(subscriber.try_next_routed().is_none());
    }

    finish_write.send(()).unwrap();
    assert!(matches!(pending.await, Err(Error::ConnectionReset)));
    reset.await;

    let mut fresh = open_orders_subscription(&bus).await;
    route_frames(&stream, &bus, open_orders_reply(2)).await;
    assert_eq!(queued_open_orders(&mut fresh), [Some(2), None]);
}

#[derive(Clone, Default)]
struct StagedFrameWriter {
    state: Arc<std::sync::Mutex<FrameWriterState>>,
    wrote: Arc<tokio::sync::Notify>,
    flushing: Arc<tokio::sync::Notify>,
    write_pending: Arc<tokio::sync::Notify>,
    resume: Arc<futures::task::AtomicWaker>,
}

#[derive(Default)]
struct FrameWriterState {
    accepted: Vec<u8>,
    send_times: Vec<tokio::time::Instant>,
    remaining: Option<usize>,
    hold_flush: bool,
    flushed: usize,
}

impl tokio::io::AsyncRead for StagedFrameWriter {
    fn poll_read(
        self: std::pin::Pin<&mut Self>,
        _context: &mut std::task::Context<'_>,
        _buffer: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Pending
    }
}

impl tokio::io::AsyncWrite for StagedFrameWriter {
    fn poll_write(self: std::pin::Pin<&mut Self>, context: &mut std::task::Context<'_>, bytes: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
        self.resume.register(context.waker());
        let mut state = self.state.lock().unwrap();
        let len = state.remaining.map_or(bytes.len(), |remaining| bytes.len().min(remaining));
        if len == 0 {
            self.write_pending.notify_one();
            return std::task::Poll::Pending;
        }
        state.accepted.extend_from_slice(&bytes[..len]);
        state.send_times.push(tokio::time::Instant::now());
        if let Some(remaining) = &mut state.remaining {
            *remaining -= len;
        }
        self.wrote.notify_one();
        std::task::Poll::Ready(Ok(len))
    }

    fn poll_flush(self: std::pin::Pin<&mut Self>, context: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        self.resume.register(context.waker());
        let mut state = self.state.lock().unwrap();
        if state.hold_flush {
            self.flushing.notify_one();
            return std::task::Poll::Pending;
        }
        state.flushed += 1;
        std::task::Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: std::pin::Pin<&mut Self>, _context: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }
}

async fn staged_writer_bus(writer: &StagedFrameWriter) -> Arc<AsyncTcpMessageBus<AsyncSocket>> {
    let writer = writer.clone();
    let connector = Connector::from_stream(move || std::future::ready(Ok(writer.clone())));
    let socket = AsyncSocket::connect(connector).await.unwrap();
    let connection = AsyncConnection::stubbed(socket, CLIENT_ID);
    connection.set_server_version_for_test(server_versions::PROTOBUF_REST_MESSAGES_3);
    Arc::new(AsyncTcpMessageBus::new(connection))
}

#[tokio::test]
async fn shared_request_dropped_before_write_withdraws_reply() {
    assert_shared_write_progress(Some(0)).await;
}

#[tokio::test]
async fn shared_request_dropped_mid_frame_keeps_reply_until_reset() {
    assert_shared_write_progress(Some(2)).await;
}

#[tokio::test]
async fn shared_request_dropped_during_flush_keeps_reply_until_reset() {
    assert_shared_write_progress(None).await;
}

async fn assert_shared_write_progress(limit: Option<usize>) {
    use futures::FutureExt;

    let writer = StagedFrameWriter::default();
    {
        let mut state = writer.state.lock().unwrap();
        state.remaining = limit;
        state.hold_flush = true;
    }
    let bus = staged_writer_bus(&writer).await;
    let payload = b"synthetic-open-orders";
    {
        let mut request = std::pin::pin!(bus.send_shared_request(OutgoingMessages::RequestOpenOrders, payload.to_vec()));
        assert!(request.as_mut().now_or_never().is_none());
    }

    let expected = encode_raw_length(payload);
    let len = limit.unwrap_or(expected.len());
    assert_eq!(writer.state.lock().unwrap().accepted, expected[..len]);
    assert_eq!(bus.shared_channels.unanswered(IncomingMessages::OpenOrderEnd), usize::from(len > 0));

    if len > 0 {
        assert!(matches!(bus.read_and_route_message().now_or_never(), Some(Err(Error::ConnectionReset))));
        assert!(matches!(
            bus.send_shared_request(OutgoingMessages::RequestOpenOrders, payload.to_vec()).await,
            Err(Error::ConnectionReset)
        ));
        bus.reset_channels().await;
        assert_eq!(bus.shared_channels.unanswered(IncomingMessages::OpenOrderEnd), 0);
    } else {
        writer.state.lock().unwrap().remaining = None;
        writer.state.lock().unwrap().hold_flush = false;
        let _sub = bus
            .send_shared_request(OutgoingMessages::RequestOpenOrders, payload.to_vec())
            .await
            .unwrap();
        assert_eq!(writer.state.lock().unwrap().accepted, expected);
    }
}

#[tokio::test]
async fn shared_request_blocked_on_flush_does_not_hold_reset() {
    use futures::FutureExt;

    let writer = StagedFrameWriter::default();
    writer.state.lock().unwrap().hold_flush = true;
    let bus = staged_writer_bus(&writer).await;
    let request = bus.send_shared_request(OutgoingMessages::RequestOpenOrders, b"pending".to_vec());
    let mut request = std::pin::pin!(request);
    assert!(request.as_mut().now_or_never().is_none());
    assert_eq!(writer.state.lock().unwrap().accepted, encode_raw_length(b"pending"));

    bus.connection_state.set_disconnected();
    let (result, ()) = tokio::time::timeout(TICK, async { tokio::join!(request, bus.reset_channels()) })
        .await
        .unwrap();
    assert!(matches!(result, Err(Error::ConnectionReset)));
    assert_eq!(bus.shared_channels.unanswered(IncomingMessages::OpenOrderEnd), 0);
}

/// A positions cancel whose future is dropped mid-flush is still written
/// exactly once: the clone yields `Cancelled`, a replacement request goes out
/// after it, and the cancelled request's reply stays counted ahead of it.
#[tokio::test]
async fn dropped_positions_cancel_completes_exactly_once() {
    use futures::FutureExt;

    let writer = StagedFrameWriter::default();
    let bus = staged_writer_bus(&writer).await;
    let client = crate::Client::stubbed(bus.clone(), server_versions::PROTOBUF_REST_MESSAGES_3);
    let positions = client.positions().await.unwrap();
    let mut clone = positions.clone();
    writer.state.lock().unwrap().hold_flush = true;
    {
        let mut cancel = std::pin::pin!(positions.cancel());
        assert!(cancel.as_mut().now_or_never().is_none());
        tokio::time::timeout(TICK, writer.flushing.notified()).await.unwrap();
    }

    assert!(matches!(clone.next().now_or_never(), Some(Some(Err(Error::Cancelled)))));
    assert!(matches!(clone.next().now_or_never(), Some(None)));
    writer.state.lock().unwrap().hold_flush = false;
    writer.resume.wake();
    let _replacement = tokio::time::timeout(TICK, client.positions()).await.unwrap().unwrap();
    drop((positions, clone));

    let accepted = writer.state.lock().unwrap();
    let expected = [
        OutgoingMessages::RequestPositions,
        OutgoingMessages::CancelPositions,
        OutgoingMessages::RequestPositions,
    ];
    let kinds: Vec<_> = frame_payloads(&accepted.accepted)
        .into_iter()
        .map(crate::messages::outgoing_message_type)
        .collect();
    assert_eq!(kinds, expected.map(Some));
    assert_eq!(accepted.flushed, 3);
    assert_eq!(
        bus.shared_channels.unanswered(IncomingMessages::PositionEnd),
        2,
        "the cancelled request's reply stays counted ahead of the replacement's"
    );
}

/// The labels of the account updates `subscription` has queued.
fn queued_account_updates(subscription: &mut AccountUpdatesSubscription) -> Vec<String> {
    use crate::transport::tests::account_update_label;
    use futures::FutureExt;
    std::iter::from_fn(|| subscription.next().now_or_never().flatten())
        .map(|item| match item {
            Ok(SubscriptionItem::Data(update)) => account_update_label(&update),
            other => panic!("unexpected item {other:?}"),
        })
        .collect()
}

/// A second subscription to the live account writes no request and starts
/// from the stream's latest frames: each value as last sent, then `End` once
/// the initial dump has ended, whether it subscribed after the dump or
/// during it. The first subscription gets nothing extra, and a clone of the
/// second starts after the frames it was seeded with.
#[tokio::test]
async fn account_updates_second_subscription_starts_from_the_stream() {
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
        let mut first = account_updates_subscription(&bus, "DU1").await.unwrap();
        for frame in &frames[..before] {
            stream.push_inbound(frame.clone());
            bus.read_and_route_message().await.unwrap();
        }
        let mut second = account_updates_subscription(&bus, "DU1").await.unwrap();
        let mut clone = second.clone();
        for frame in &frames[before..] {
            stream.push_inbound(frame.clone());
            bus.read_and_route_message().await.unwrap();
        }

        assert_eq!(count_frames(&stream.captured(), &account_updates_request("DU1")), 1, "{label}");
        assert_eq!(queued_account_updates(&mut first), first_reads, "{label}: first");
        assert_eq!(queued_account_updates(&mut second), second_reads, "{label}: second");
        let live = &first_reads[before..];
        assert_eq!(queued_account_updates(&mut clone), live, "{label}: clone");
    }
}

/// The stream's frames are forgotten when its last subscription ends or the
/// session resets: the next subscription writes its request and starts
/// empty.
#[tokio::test]
async fn account_updates_seed_ends_with_the_stream() {
    use crate::transport::tests::{account_download_end_frame, account_value_frame};
    for reset in [false, true] {
        let (stream, bus) = make_bus();
        let first = account_updates_subscription(&bus, "DU1").await.unwrap();
        for frame in [account_value_frame("NetLiquidation", "100"), account_download_end_frame()] {
            stream.push_inbound(frame);
            bus.read_and_route_message().await.unwrap();
        }
        if reset {
            bus.reset_channels().await;
        } else {
            first.cancel().await;
        }

        let mut next = account_updates_subscription(&bus, "DU1").await.unwrap();
        assert_eq!(count_frames(&stream.captured(), &account_updates_request("DU1")), 2, "reset: {reset}");
        assert!(
            queued_account_updates(&mut next).is_empty(),
            "reset: {reset}: started from the ended stream"
        );
    }
}

/// TWS has one account-updates slot: a second account would switch the live
/// subscription to its data. It is refused before anything is written, and
/// the live subscription keeps its data.
#[tokio::test]
async fn account_updates_other_account_refused() {
    use crate::accounts::AccountUpdate;

    let (stream, bus) = make_bus();
    let mut first = account_updates_subscription(&bus, "DU1").await.unwrap();

    let refused = account_updates_subscription(&bus, "DU2").await.map(|_| ());
    assert!(
        matches!(&refused, Err(Error::AccountUpdatesInUse { active, requested }) if active == "DU1" && requested == "DU2"),
        "got: {refused:?}"
    );
    assert_eq!(
        count_frames(&stream.captured(), &account_updates_request("DU2")),
        0,
        "refused request was written"
    );
    assert_eq!(bus.shared_channels.live(OutgoingMessages::RequestAccountData).await, 1);

    stream.push_inbound(binary_proto(
        crate::messages::IncomingMessages::AccountDownloadEnd as i32,
        &crate::proto::AccountDataEnd {
            account_name: Some("DU1".to_string()),
        },
    ));
    bus.read_and_route_message().await.unwrap();
    let item = next_item(&mut first).await.expect("live subscription received nothing").unwrap();
    assert!(matches!(item, SubscriptionItem::Data(AccountUpdate::End)), "got: {item:?}");
}

/// Once the last subscription of an account is cancelled, another account is
/// accepted. `cancel().await` releases before it returns; a plain drop
/// releases in a spawned task, so it is not used to switch.
#[tokio::test]
async fn account_updates_other_account_after_cancel() {
    let (stream, bus) = make_bus();

    let first = account_updates_subscription(&bus, "DU1").await.unwrap();
    first.cancel().await;
    assert_eq!(count_frames(&stream.captured(), &account_updates_cancel()), 1);

    let _second = account_updates_subscription(&bus, "DU2").await.unwrap();
    assert_eq!(count_frames(&stream.captured(), &account_updates_request("DU2")), 1);
    assert_eq!(account_updates_slot(&bus).await, Some(account("DU2")));
}

/// A reset ends every subscription, so the slot is free on the new session,
/// and a dead handle's drop must not free the new account's slot.
#[tokio::test]
async fn account_updates_slot_restarts_after_reset() {
    let (stream, bus) = make_bus();

    let old = account_updates_subscription(&bus, "DU1").await.unwrap();
    bus.reset_channels().await;
    let _new = account_updates_subscription(&bus, "DU2").await.unwrap();

    drop(old);
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert_eq!(
        count_frames(&stream.captured(), &account_updates_cancel()),
        0,
        "dead handle wrote a cancel"
    );
    assert_eq!(account_updates_slot(&bus).await, Some(account("DU2")));
}

/// Bound a `Subscription::next()` await with the test tick so a missing item
/// surfaces as a panic rather than hanging the test thread.
async fn next_item<T: StreamDecoder<T> + Send + 'static>(sub: &mut Subscription<T>) -> Option<Result<SubscriptionItem<T>, Error>> {
    tokio::time::timeout(TICK, sub.next())
        .await
        .expect("subscription got no item before timeout")
}

/// Code 2104 on a request id surfaces as `SubscriptionItem::Notice` without
/// terminating; a follow-up data message arrives normally on the same stream.
#[tokio::test]
async fn subscription_notice_delivery_request_keyed() {
    let (stream, bus, mut subscription) = make_request_subscription(RequestId::nth(42)).await;

    stream.push_inbound(farm_ok_frame_42());
    bus.read_and_route_message().await.unwrap();

    match next_item(&mut subscription).await {
        Some(Ok(SubscriptionItem::Notice(notice))) => {
            assert_eq!(notice.code, 2104);
            assert_eq!(notice.message, FARM_OK_MSG);
        }
        other => panic!("expected SubscriptionItem::Notice, got {other:?}"),
    }

    stream.push_inbound(body(&format!("89|{}|payload|", RequestId::nth(42))));
    bus.read_and_route_message().await.unwrap();
    match next_item(&mut subscription).await {
        Some(Ok(SubscriptionItem::Data(_))) => {}
        other => panic!("expected SubscriptionItem::Data, got {other:?}"),
    }
}

/// Partial entitlement can precede delayed Greeks on the same request.
#[tokio::test]
async fn subscription_10091_preserves_later_option_computation() {
    use crate::contracts::tick_types::TickType;
    use crate::market_data::realtime::TickTypes;
    use crate::testdata::builders::{market_data::tick_option_computation, ResponseProtoEncoder};

    let (stream, bus) = make_bus();
    let request_id = RequestId::nth(42);
    let internal = bus.send_request(request_id, vec![]).await.unwrap();
    let mut subscription = Subscription::new_from_internal(internal, bus.clone(), Some(request_id.raw()), None, DecoderContext::default());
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
    bus.read_and_route_message().await.unwrap();
    bus.read_and_route_message().await.unwrap();

    match next_item(&mut subscription).await {
        Some(Ok(SubscriptionItem::Notice(notice))) => {
            assert_eq!(notice.request_id, Some(request_id.raw()));
            assert_eq!(notice.code, 10091);
            assert_eq!(notice.message, "Synthetic partial-entitlement advisory");
            assert!(notice.is_data_advisory());
        }
        other => panic!("expected nonterminal 10091 notice, got {other:?}"),
    }
    match next_item(&mut subscription).await {
        Some(Ok(SubscriptionItem::Data(TickTypes::OptionComputation(greeks)))) => {
            assert_eq!(greeks.tick_type, TickType::DelayedModelOption);
            assert_eq!(greeks.tick_attribute, Some(0));
            assert_eq!(greeks.delta, Some(0.5));
            assert_eq!(greeks.implied_volatility, None);
        }
        other => panic!("option computation after 10091 lost: {other:?}"),
    }
}

/// A depth-book reset (317) precedes the rows that rebuild it on the same
/// request. It must not end the depth stream (#806), and arrives as
/// `MarketDepths::Reset` so `filter_data()` keeps it (#899).
#[tokio::test]
async fn subscription_317_yields_reset_then_rows() {
    use crate::market_data::realtime::{DepthOperation, DepthSide, MarketDepths};
    use crate::testdata::builders::{market_data::market_depth_response, ResponseProtoEncoder};

    let (stream, bus) = make_bus();
    let request_id = RequestId::nth(42);
    let internal = bus.send_request(request_id, vec![]).await.unwrap();
    let subscription: Subscription<MarketDepths> =
        Subscription::new_from_internal(internal, bus.clone(), Some(request_id.raw()), None, DecoderContext::default());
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
    bus.read_and_route_message().await.unwrap();
    bus.read_and_route_message().await.unwrap();

    let mut depths = subscription.filter_data();
    match depths.next().await {
        Some(Ok(MarketDepths::Reset)) => {}
        other => panic!("expected MarketDepths::Reset, got {other:?}"),
    }
    match depths.next().await {
        Some(Ok(MarketDepths::MarketDepth(depth))) => {
            assert_eq!(depth.position, 0);
            assert_eq!(depth.operation, DepthOperation::Insert);
            assert_eq!(depth.side, DepthSide::Bid);
            assert_eq!(depth.price, 101.5);
            assert_eq!(depth.size, 3.0);
        }
        other => panic!("market depth row after 317 lost: {other:?}"),
    }
}

/// Hard error (code 200) surfaces as `Some(Err(_))`; subsequent reads return `None`.
#[tokio::test]
async fn subscription_hard_error_terminates_stream() {
    let (stream, bus, mut subscription) = make_request_subscription(RequestId::nth(42)).await;

    let request_id = RequestId::nth(42);
    stream.push_inbound(error_frame(request_id.raw(), 200, "No security definition found"));
    stream.push_inbound(body(&format!("89|{request_id}|payload|")));
    bus.read_and_route_message().await.unwrap();
    bus.read_and_route_message().await.unwrap();

    match next_item(&mut subscription).await {
        Some(Err(Error::Notice(notice))) => {
            assert_eq!(notice.code, 200);
            assert_eq!(notice.message, "No security definition found");
        }
        other => panic!("expected Some(Err(Error::Notice)), got {other:?}"),
    }

    assert!(next_item(&mut subscription).await.is_none(), "terminal error must hide even queued data");
}

/// Order-keyed notice: an id below the request floor reaches the order subscription.
#[tokio::test]
async fn subscription_notice_delivery_order_keyed() {
    let (stream, bus, mut subscription) = make_order_subscription(OrderId::from(7)).await;

    stream.push_inbound(error_frame(7, 2109, "Outside RTH order warning"));
    bus.read_and_route_message().await.unwrap();

    match next_item(&mut subscription).await {
        Some(Ok(SubscriptionItem::Notice(notice))) => {
            assert_eq!(notice.code, 2109);
            assert_eq!(notice.message, "Outside RTH order warning");
        }
        other => panic!("expected SubscriptionItem::Notice, got {other:?}"),
    }
}

/// Unrouted notice (UNSPECIFIED request_id) is log-only; no channel write.
#[tokio::test]
async fn subscription_unspecified_notice_not_delivered() {
    let (stream, bus, mut subscription) = make_request_subscription(RequestId::nth(42)).await;

    stream.push_inbound(farm_ok_frame_unrouted());
    bus.read_and_route_message().await.unwrap();

    let item = tokio::time::timeout(TICK, subscription.next()).await;
    assert!(item.is_err(), "unrouted notice must not be delivered to a subscription, got {item:?}");
}

/// `data_stream()` filters `SubscriptionItem::Notice` and yields only data.
#[tokio::test]
async fn subscription_data_stream_filters_notices() {
    let (stream, bus, subscription) = make_request_subscription(RequestId::nth(42)).await;

    let request_id = RequestId::nth(42);
    stream.push_inbound(body(&format!("89|{request_id}|first|")));
    stream.push_inbound(farm_ok_frame_42());
    stream.push_inbound(body(&format!("89|{request_id}|second|")));
    for _ in 0..3 {
        bus.read_and_route_message().await.unwrap();
    }

    let collected: Vec<_> = subscription.filter_data().take(2).collect().await;
    assert_eq!(collected.len(), 2, "filter_data() must yield the two data items");
    for item in collected {
        assert!(matches!(item, Ok(NoticeTestData)), "unexpected stream item");
    }
}

// ---- end-to-end NoticeStream tests (PR 5) ----
//
// Mirror of the sync `notice_stream` dispatcher tests on the async stack.

/// An unrouted warning is delivered to a `notice_stream` subscriber.
#[tokio::test]
async fn notice_stream_receives_unrouted_warning() {
    let (stream, bus) = make_bus();
    let mut notice_stream = bus.notice_subscribe();

    stream.push_inbound(farm_ok_frame_unrouted());
    bus.read_and_route_message().await.unwrap();

    let notice = tokio::time::timeout(TICK, notice_stream.next())
        .await
        .expect("notice not delivered before timeout")
        .expect("stream closed early")
        .expect_notice();
    assert_eq!(notice.code, 2104);
    assert_eq!(notice.message, FARM_OK_MSG);
}

/// Two `notice_subscribe` calls each receive every unrouted notice.
#[tokio::test]
async fn notice_stream_fans_out_to_multiple_subscribers() {
    let (stream, bus) = make_bus();
    let mut s1 = bus.notice_subscribe();
    let mut s2 = bus.notice_subscribe();

    stream.push_inbound(farm_ok_frame_unrouted());
    bus.read_and_route_message().await.unwrap();

    let n1 = tokio::time::timeout(TICK, s1.next()).await.unwrap().unwrap().expect_notice();
    let n2 = tokio::time::timeout(TICK, s2.next()).await.unwrap().unwrap().expect_notice();
    assert_eq!(n1.code, 2104);
    assert_eq!(n2.code, 2104);
}

/// Severity-agnostic: an unrouted hard error also fans out.
#[tokio::test]
async fn notice_stream_receives_unrouted_hard_error() {
    let (stream, bus) = make_bus();
    let mut notice_stream = bus.notice_subscribe();

    stream.push_inbound(error_frame(-1, 504, "Not connected"));
    bus.read_and_route_message().await.unwrap();

    let notice = tokio::time::timeout(TICK, notice_stream.next()).await.unwrap().unwrap().expect_notice();
    assert_eq!(notice.code, 504);
}

/// A routed notice (real `request_id`) goes to the owning subscription, NOT
/// to the global notice stream.
#[tokio::test]
async fn notice_stream_skips_routed_notices() {
    let (stream, bus, mut subscription) = make_request_subscription(RequestId::nth(42)).await;
    let mut notice_stream = bus.notice_subscribe();

    stream.push_inbound(farm_ok_frame_42());
    bus.read_and_route_message().await.unwrap();

    // Routed to the owner.
    let item = tokio::time::timeout(TICK, subscription.next()).await.unwrap();
    assert!(matches!(item, Some(Ok(SubscriptionItem::Notice(_)))), "owner missed notice");

    // NOT delivered to the global stream.
    let leaked = tokio::time::timeout(TICK, notice_stream.next()).await;
    assert!(leaked.is_err(), "routed notice leaked to global stream");
}

/// Late subscribers don't see prior notices (no replay buffer on broadcast).
#[tokio::test]
async fn notice_stream_late_subscriber_misses_prior() {
    let (stream, bus) = make_bus();

    stream.push_inbound(farm_ok_frame_unrouted());
    bus.read_and_route_message().await.unwrap();

    // Subscribe AFTER the broadcast.
    let mut late = bus.notice_subscribe();
    let leaked = tokio::time::timeout(TICK, late.next()).await;
    assert!(leaked.is_err(), "late subscriber should not see prior notices");
}

// ---- order-routing strategy tests ----
//
// Mirror of the sync-side `process_orders` strategy tests. `route_to_order_channel`
// dispatches by `order_routing_strategy(message_type, ..)`; each strategy has
// its own route (order_id, request_id, by execution_id, shared-only).

#[tokio::test]
async fn execution_data_routes_to_order_channel() {
    let (stream, bus) = make_bus();
    let mut sub = bus.send_order_request(OrderId::from(7), vec![]).await.unwrap();

    stream.push_inbound(execution_data_frame(CLIENT_ID, -1, 7, "exec-1"));
    bus.read_and_route_message().await.unwrap();

    let msg = next_message(&mut sub).await;
    assert_eq!(msg.order_id(), Some(7));
}

#[tokio::test]
async fn execution_data_reply_routes_to_request_channel() {
    let (stream, bus) = make_bus();
    let request_id = RequestId::nth(99);
    let mut sub = bus.send_request(request_id, vec![]).await.unwrap();

    stream.push_inbound(execution_data_frame(CLIENT_ID, request_id.raw(), 7, "exec-1"));
    bus.read_and_route_message().await.unwrap();

    let msg = next_message(&mut sub).await;
    assert_eq!(msg.request_id(), Some(request_id.raw()));
}

#[tokio::test]
async fn execution_data_orphan_dropped() {
    let (stream, bus) = make_bus();
    let mut unrelated = bus.send_request(RequestId::nth(42), vec![]).await.unwrap();

    stream.push_inbound(execution_data_frame(CLIENT_ID, RequestId::nth(99).raw(), 7, "exec-1"));
    bus.read_and_route_message().await.unwrap();

    assert!(unrelated.try_next_routed().is_none(), "unrelated sub got an orphan message");
}

#[tokio::test]
async fn execution_data_end_routes_to_request_channel() {
    let (stream, bus) = make_bus();
    let request_id = RequestId::nth(7);
    let mut sub = bus.send_request(request_id, vec![]).await.unwrap();

    stream.push_inbound(binary_proto(
        crate::messages::IncomingMessages::ExecutionDataEnd as i32,
        &crate::proto::ExecutionDetailsEnd {
            req_id: Some(request_id.raw()),
        },
    ));
    bus.read_and_route_message().await.unwrap();

    next_message(&mut sub).await;
}

#[tokio::test]
async fn execution_data_end_orphan_dropped() {
    let (stream, bus) = make_bus();
    let mut unrelated = bus.send_request(RequestId::nth(42), vec![]).await.unwrap();

    stream.push_inbound(binary_proto(
        crate::messages::IncomingMessages::ExecutionDataEnd as i32,
        &crate::proto::ExecutionDetailsEnd {
            req_id: Some(RequestId::nth(999).raw()),
        },
    ));
    bus.read_and_route_message().await.unwrap();

    assert!(unrelated.try_next_routed().is_none(), "unrelated sub got an orphan end");
}

/// `ByExecutionId`: the prior ExecutionData stores `exec-abc → order_id 7`'s
/// sender, and the CommissionsAndFeesReport rides that mapping back to the same sub.
#[tokio::test]
async fn commission_and_fees_report_routes_via_execution_id_mapping() {
    let (stream, bus) = make_bus();
    let mut sub = bus.send_order_request(OrderId::from(7), vec![]).await.unwrap();

    stream.push_inbound(execution_data_frame(CLIENT_ID, -1, 7, "exec-abc"));
    stream.push_inbound(binary_proto(
        crate::messages::IncomingMessages::CommissionsAndFeesReport as i32,
        &crate::proto::CommissionAndFeesReport {
            exec_id: Some("exec-abc".into()),
            ..Default::default()
        },
    ));

    bus.read_and_route_message().await.unwrap();
    bus.read_and_route_message().await.unwrap();

    let exec_msg = next_message(&mut sub).await;
    assert_eq!(exec_msg.message_type(), crate::messages::IncomingMessages::ExecutionData);
    let commission = next_message(&mut sub).await;
    assert_eq!(commission.message_type(), crate::messages::IncomingMessages::CommissionsAndFeesReport);
}

#[tokio::test]
async fn commission_and_fees_report_without_mapping_dropped() {
    let (stream, bus) = make_bus();
    let mut unrelated = bus.send_order_request(OrderId::from(7), vec![]).await.unwrap();

    stream.push_inbound(binary_proto(
        crate::messages::IncomingMessages::CommissionsAndFeesReport as i32,
        &crate::proto::CommissionAndFeesReport {
            exec_id: Some("exec-not-mapped".into()),
            ..Default::default()
        },
    ));
    bus.read_and_route_message().await.unwrap();

    assert!(unrelated.try_next_routed().is_none(), "unrelated sub got an unmapped commission");
}

/// #880: an execution-id alias holds a sender clone, so it must go when the
/// order or request subscription that owns it is dropped.
#[tokio::test]
async fn execution_aliases_pruned_when_subscriptions_drop() {
    let (stream, bus) = make_bus();
    let order = bus.send_order_request(OrderId::from(7), vec![]).await.unwrap();
    let executions = bus.send_request(RequestId::nth(99), vec![]).await.unwrap();
    stream.push_inbound(execution_data_frame(CLIENT_ID, 0, 7, "exec-order"));
    stream.push_inbound(execution_data_frame(CLIENT_ID, RequestId::nth(99).raw(), 0, "exec-request"));
    bus.read_and_route_message().await.unwrap();
    bus.read_and_route_message().await.unwrap();
    assert!(bus.executions.contains(&"exec-order".to_string()), "order execution mapped");
    assert!(bus.requested_executions.contains(&"exec-request".to_string()), "reply execution mapped");

    drop(order);
    drain_cleanup_signals(&bus).await;
    assert!(bus.executions.is_empty(), "order alias leaked");
    assert!(
        bus.requested_executions.contains(&"exec-request".to_string()),
        "live request alias pruned"
    );

    drop(executions);
    drain_cleanup_signals(&bus).await;
    assert!(bus.requested_executions.is_empty(), "request alias leaked");
}

/// Each clone sends its own cleanup signal; the alias stays while any clone
/// can still read the channel and goes with the last one.
#[tokio::test]
async fn execution_alias_kept_while_a_clone_is_alive() {
    let (stream, bus) = make_bus();
    let order = bus.send_order_request(OrderId::from(7), vec![]).await.unwrap();
    stream.push_inbound(execution_data_frame(CLIENT_ID, 0, 7, "exec-order"));
    bus.read_and_route_message().await.unwrap();

    let clone = order.clone();
    drop(order);
    drain_cleanup_signals(&bus).await;
    assert!(bus.executions.contains(&"exec-order".to_string()), "alias pruned while a clone is alive");

    drop(clone);
    drain_cleanup_signals(&bus).await;
    assert!(bus.executions.is_empty(), "alias leaked");
}

/// A stale drop signal releases the old subscription's aliases and keeps those
/// of a newer registration under the same order id.
#[tokio::test]
async fn stale_cleanup_keeps_newer_execution_aliases() {
    let (stream, bus) = make_bus();
    let sub_a = bus.send_order_request(OrderId::from(42), vec![]).await.unwrap();
    stream.push_inbound(execution_data_frame(CLIENT_ID, 0, 42, "exec-a"));
    bus.read_and_route_message().await.unwrap();
    let sub_b = bus.send_order_request(OrderId::from(42), vec![]).await.unwrap();
    stream.push_inbound(execution_data_frame(CLIENT_ID, 0, 42, "exec-b"));
    bus.read_and_route_message().await.unwrap();

    drop(sub_a);
    drain_cleanup_signals(&bus).await;
    assert!(!bus.executions.contains(&"exec-a".to_string()), "stale subscription's alias leaked");
    assert!(bus.executions.contains(&"exec-b".to_string()), "newer subscription's alias pruned");

    drop(sub_b);
    drain_cleanup_signals(&bus).await;
    assert!(bus.executions.is_empty());
}

/// `cancel_order` registers its own subscription under the order id. The
/// `place_order` subscription keeps the order's frames that follow, the fill
/// a cancel races included, and each subscription gets each frame once.
#[tokio::test]
async fn order_subscription_keeps_frames_after_a_cancel_subscription_opens() {
    let (stream, bus) = make_bus();
    let mut place = bus.send_order_request(OrderId::from(7), vec![]).await.unwrap();
    let mut cancel = bus.send_order_request(OrderId::from(7), vec![]).await.unwrap();

    stream.push_inbound(order_status_frame(CLIENT_ID, 7, OrderStatusKind::PendingCancel));
    stream.push_inbound(execution_data_frame(CLIENT_ID, -1, 7, "exec-1"));
    stream.push_inbound(commission_frame("exec-1"));
    stream.push_inbound(order_status_frame(CLIENT_ID, 7, OrderStatusKind::Cancelled));
    stream.push_inbound(error_frame(7, 202, "Order Canceled - reason:"));
    for _ in 0..5 {
        bus.read_and_route_message().await.unwrap();
    }

    let expected = ["OrderStatus", "ExecutionData", "CommissionsAndFeesReport", "OrderStatus", "notice 202"];
    for (name, sub) in [("place", &mut place), ("cancel", &mut cancel)] {
        let items: Vec<String> = std::iter::from_fn(|| sub.try_next_routed()).map(routed_label).collect();
        assert_eq!(items, expected, "{name}");
    }
}

/// A refused modify draws a TWS error on the order id while the order goes on
/// working. Only the newest subscription on the id, the modify's, ends on it;
/// the `place_order` subscription receives it as a notice and keeps the
/// order's frames that follow.
#[tokio::test]
async fn order_error_ends_only_the_newest_subscription_on_the_order_id() {
    let (stream, bus) = make_bus();
    let mut place = bus.send_order_request(OrderId::from(7), vec![]).await.unwrap();
    let mut modify = bus.send_order_request(OrderId::from(7), vec![]).await.unwrap();

    stream.push_inbound(error_frame(7, 105, "Order being modified does not match original order."));
    stream.push_inbound(order_status_frame(CLIENT_ID, 7, OrderStatusKind::Submitted));
    for _ in 0..2 {
        bus.read_and_route_message().await.unwrap();
    }

    let place_items: Vec<String> = std::iter::from_fn(|| place.try_next_routed()).map(routed_label).collect();
    let modify_first = modify.try_next_routed().map(routed_label);
    assert_eq!(place_items, ["notice 105", "OrderStatus"]);
    assert_eq!(
        modify_first.as_deref(),
        Some("error [105] Order being modified does not match original order.")
    );
}

/// `let _ = client.cancel_order(id).await?;` drops the cancel's subscription
/// before TWS answers. Its refusal still reaches the `place_order`
/// subscription as a notice: the later request superseded it, so it does not
/// end on the error.
#[tokio::test]
async fn order_error_after_the_newer_subscription_drops_is_a_notice() {
    let (stream, bus) = make_bus();
    let mut place = bus.send_order_request(OrderId::from(7), vec![]).await.unwrap();
    let cancel = bus.send_order_request(OrderId::from(7), vec![]).await.unwrap();
    drop(cancel);
    drain_cleanup_signals(&bus).await;

    stream.push_inbound(error_frame(7, 10148, "OrderId 7 that needs to be cancelled can not be cancelled."));
    stream.push_inbound(order_status_frame(CLIENT_ID, 7, OrderStatusKind::Filled));
    for _ in 0..2 {
        bus.read_and_route_message().await.unwrap();
    }

    let place_items: Vec<String> = std::iter::from_fn(|| place.try_next_routed()).map(routed_label).collect();
    assert_eq!(place_items, ["notice 10148", "OrderStatus"]);
}

fn routed_label(item: RoutedItem) -> String {
    match item {
        RoutedItem::Response(message) => format!("{:?}", message.message_type()),
        RoutedItem::Notice(notice) => format!("notice {}", notice.code),
        RoutedItem::Gap(gap) => format!("gap {gap}"),
        RoutedItem::Error(e) => format!("error {e}"),
    }
}

#[tokio::test]
async fn completed_order_routes_to_shared_channel() {
    let (stream, bus) = make_bus();
    let mut sub = bus.send_shared_request(OutgoingMessages::RequestCompletedOrders, vec![]).await.unwrap();

    stream.push_inbound(body("101|265598|AAPL|STK|"));
    bus.read_and_route_message().await.unwrap();

    let msg = next_message(&mut sub).await;
    assert_eq!(msg.peek_int(0).unwrap(), 101);
}

#[tokio::test]
async fn completed_orders_end_routes_to_shared_channel() {
    let (stream, bus) = make_bus();
    let mut sub = bus.send_shared_request(OutgoingMessages::RequestCompletedOrders, vec![]).await.unwrap();

    stream.push_inbound(body("102|"));
    bus.read_and_route_message().await.unwrap();

    let msg = next_message(&mut sub).await;
    assert_eq!(msg.peek_int(0).unwrap(), 102);
}

// ---- order-update stream + lifecycle tests ----

/// `send_order_update` fan-out: an OpenOrder reaches both an order subscription
/// and the order-update stream when both are registered for the same order.
#[tokio::test]
async fn order_update_stream_receives_open_order() {
    let (stream, bus) = make_bus();
    let mut order_sub = bus.send_order_request(OrderId::from(42), vec![]).await.unwrap();
    let mut stream_sub = bus.create_order_update_subscription().await.unwrap();

    stream.push_inbound(binary_proto(
        crate::messages::IncomingMessages::OpenOrder as i32,
        &crate::proto::OpenOrder {
            order_id: Some(42),
            ..Default::default()
        },
    ));
    bus.read_and_route_message().await.unwrap();

    next_message(&mut order_sub).await;
    next_message(&mut stream_sub).await;
}

/// A targeted hard error reaches the order-update stream as a notice so the
/// stream can continue with later order updates.
#[tokio::test]
async fn order_update_stream_receives_order_error_as_notice() {
    let (stream, bus) = make_bus();
    let mut stream_sub = bus.create_order_update_subscription().await.unwrap();

    stream.push_inbound(error_frame(42, 201, "Order rejected"));
    bus.read_and_route_message().await.unwrap();

    match next_routed(&mut stream_sub).await {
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
    bus.read_and_route_message().await.unwrap();

    assert!(matches!(next_routed(&mut stream_sub).await, RoutedItem::Response(_)));
}

/// An error with a request-range id stays on that request's subscription:
/// the order-update stream must not receive a copy.
#[tokio::test]
async fn order_update_stream_skips_data_request_error() {
    let (stream, bus) = make_bus();
    let mut stream_sub = bus.create_order_update_subscription().await.unwrap();
    let request_id = RequestId::nth(42);
    let mut sub = bus.send_request(request_id, vec![]).await.unwrap();

    stream.push_inbound(error_frame(request_id.raw(), 200, "No security definition found"));
    bus.read_and_route_message().await.unwrap();

    let item = next_routed(&mut sub).await;
    assert!(matches!(item, RoutedItem::Error(Error::Notice(_))), "got: {item:?}");
    assert!(
        stream_sub.try_next_routed().is_none(),
        "order-update stream must not receive a data-request error"
    );
}

/// #789: an order-range error id reaches the order subscription and the
/// order-update stream, never a request. A range-routing guard: the request
/// below sits at the same small number plus the floor, so the ids cannot
/// collide; the collision itself is what the floor rules out.
#[tokio::test]
async fn issue_789_order_error_reaches_order_side() {
    let (stream, bus) = make_bus();
    let order_id = OrderId::from(7);
    let mut request = bus.send_request(RequestId::nth(order_id.value()), vec![]).await.unwrap();
    let mut order = bus.send_order_request(order_id, vec![]).await.unwrap();
    let mut updates = bus.create_order_update_subscription().await.unwrap();

    stream.push_inbound(error_frame(order_id.value(), 202, "Order Canceled"));
    stream.push_inbound(error_frame(order_id.value(), 201, "Order rejected"));
    bus.read_and_route_message().await.unwrap();
    bus.read_and_route_message().await.unwrap();

    match next_routed(&mut order).await {
        RoutedItem::Notice(notice) => assert_eq!(notice.code, 202),
        other => panic!("expected the 202 notice, got {other:?}"),
    }
    match next_routed(&mut order).await {
        RoutedItem::Error(Error::Notice(notice)) => assert_eq!(notice.code, 201),
        other => panic!("expected the 201 error, got {other:?}"),
    }
    for code in [202, 201] {
        match next_routed(&mut updates).await {
            RoutedItem::Notice(notice) => {
                assert_eq!(notice.request_id, Some(order_id.value()));
                assert_eq!(notice.code, code);
            }
            other => panic!("expected the {code} notice on the order-update stream, got {other:?}"),
        }
    }
    assert!(request.try_next_routed().is_none(), "request received an order's error");
}

/// #789: an error for a request that is gone is not published as order-bound.
#[tokio::test]
async fn issue_789_late_request_error_stays_off_order_stream() {
    let (stream, bus) = make_bus();
    let request_id = RequestId::nth(5);
    drop(bus.send_request(request_id, vec![]).await.unwrap());
    drain_cleanup_signals(&bus).await;
    let mut updates = bus.create_order_update_subscription().await.unwrap();

    stream.push_inbound(error_frame(request_id.raw(), 200, "No security definition found"));
    bus.read_and_route_message().await.unwrap();

    assert!(
        try_next_routed(&mut updates).await.is_none(),
        "late request error reached the order-update stream"
    );
}

/// Routed-but-orphan notice (real request_id, no matching sub) takes the
/// `log_orphan` path, NOT the global notice stream.
#[tokio::test]
async fn warning_with_orphan_request_id_logs() {
    let (stream, bus) = make_bus();
    let mut unrelated = bus.send_request(RequestId::nth(42), vec![]).await.unwrap();
    let mut notice_stream = bus.notice_subscribe();

    stream.push_inbound(error_frame(RequestId::nth(99).raw(), 2104, "orphan warning"));
    bus.read_and_route_message().await.unwrap();

    assert!(unrelated.try_next_routed().is_none(), "unrelated sub got the notice");
    let leaked = tokio::time::timeout(TICK, notice_stream.next()).await;
    assert!(leaked.is_err(), "global notice stream got a routed-but-orphan notice");
}

/// Queue a marker cleanup signal behind everything already queued and wait
/// until the cleanup task has processed it. Signals are processed FIFO by a
/// single task, so once the marker's registration is gone, every signal sent
/// before it has been handled too.
pub(super) async fn drain_cleanup_signals<S: AsyncStream>(bus: &Arc<AsyncTcpMessageBus<S>>) {
    const MARKER_REQUEST_ID: RequestId = RequestId::nth(987_654);
    let marker = bus.send_request(MARKER_REQUEST_ID, vec![]).await.unwrap();
    drop(marker);

    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while std::time::Instant::now() < deadline {
        if !bus.requests.contains(&MARKER_REQUEST_ID) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    panic!("cleanup task did not process the marker signal");
}

/// Regression test for #773: dropping an old order subscription must not
/// unregister a newer subscription under the same order id (place then cancel
/// on one id). The stale signal has to find the replacement live and skip it.
#[tokio::test]
async fn stale_order_cleanup_preserves_newer_subscription() {
    let (_, bus) = make_bus();

    let order_id = OrderId::from(42);
    let sub_a = bus.send_order_request(order_id, vec![]).await.unwrap();
    let mut sub_b = bus.send_order_request(order_id, vec![]).await.unwrap();
    drop(sub_a);

    drain_cleanup_signals(&bus).await;

    let sender = bus.orders.sender(&order_id).expect("stale cleanup removed the newer subscription");
    sender
        .send(RoutedItem::Error(Error::Cancelled))
        .expect("registered channel has no receivers");
    let item = tokio::time::timeout(TICK, sub_b.next_routed()).await.expect("sub_b got nothing");
    assert!(matches!(item, Some(RoutedItem::Error(Error::Cancelled))), "{item:?}");
    drop(sender);

    // The replacement's own drop still cleans up.
    drop(sub_b);
    drain_cleanup_signals(&bus).await;
    assert!(!bus.orders.contains(&order_id), "order channel leaked");
}

/// Dropping a clone must not unregister the channel while a sibling is still
/// consuming it; the registration goes away with the last holder.
#[tokio::test]
async fn dropping_clone_keeps_order_channel_registered() {
    let (_, bus) = make_bus();

    let order_id = OrderId::from(7);
    let sub = bus.send_order_request(order_id, vec![]).await.unwrap();
    let clone = sub.clone();
    drop(clone);

    drain_cleanup_signals(&bus).await;
    assert!(bus.orders.contains(&order_id), "clone drop unregistered a live subscription");

    drop(sub);
    drain_cleanup_signals(&bus).await;
    assert!(!bus.orders.contains(&order_id), "order channel leaked");
}

/// The lease is released before the cleanup signal is sent, not by the field
/// drops after it: otherwise a concurrently processed signal could find the
/// registration still live and skip the removal, leaking it.
#[tokio::test]
async fn cleanup_signal_follows_lease_release() {
    let (_, bus) = make_bus();
    let request_id = RequestId::nth(5);
    let mut sub = bus.send_request(request_id, vec![]).await.unwrap();
    let is_live = || bus.requests.newest(&request_id, |route| route.lease.is_live());
    assert_eq!(is_live(), Some(true));

    sub.send_cleanup_signal();
    assert_eq!(is_live(), Some(false), "signal sent while the handle still held the lease");

    drain_cleanup_signals(&bus).await;
    assert!(!bus.requests.contains(&request_id), "request channel leaked");
    drop(sub);
}

/// Regression test for #778: drop then immediately recreate the order update
/// stream. The dead registration is replaced without waiting for the cleanup
/// task, and the old stream's stale signal must not clear the replacement.
#[tokio::test]
async fn drop_then_recreate_order_update_stream() {
    let (_, bus) = make_bus();

    let s1 = bus.create_order_update_subscription().await.unwrap();
    drop(s1);

    // No yielding: recreation must succeed even before the stale signal is
    // processed.
    let mut s2 = bus.create_order_update_subscription().await.expect("immediate recreation failed");

    // Process s1's stale OrderUpdateStream signal; s2's registration survives.
    drain_cleanup_signals(&bus).await;
    let sender = bus.order_taps.updates_sender().expect("stale cleanup cleared the replacement stream");
    sender
        .send(RoutedItem::Error(Error::Cancelled))
        .expect("replacement stream has no receivers");
    let item = tokio::time::timeout(TICK, s2.next_routed()).await.expect("s2 got nothing");
    assert!(matches!(item, Some(RoutedItem::Error(Error::Cancelled))), "{item:?}");
    drop(sender);

    drop(s2);
    drain_cleanup_signals(&bus).await;
    assert!(bus.order_taps.updates_lease().is_none(), "order update stream leaked");
}

/// `reset_channels` after reconnect: every in-flight request and order
/// subscription receives `Error::ConnectionReset`, then the channel maps are
/// cleared.
#[tokio::test]
async fn reset_channels_notifies_in_flight_subscriptions() {
    let (_, bus) = make_bus();

    let mut req = bus.send_request(RequestId::nth(100), vec![]).await.unwrap();
    let mut order = bus.send_order_request(OrderId::from(200), vec![]).await.unwrap();
    // Streaming shared subscription — the population that hung forever when
    // reset skipped shared channels (#776).
    let mut shared = bus.send_shared_request(OutgoingMessages::RequestOpenOrders, vec![]).await.unwrap();

    bus.reset_channels().await;

    for (name, sub) in [("request", &mut req), ("order", &mut order), ("shared", &mut shared)] {
        let item = tokio::time::timeout(TICK, sub.next_routed())
            .await
            .unwrap_or_else(|_| panic!("{name} got no notification"))
            .unwrap_or_else(|| panic!("{name} channel closed early"));
        assert!(matches!(item, RoutedItem::Error(Error::ConnectionReset)), "{name}: {item:?}");
    }

    assert!(bus.requests.is_empty());
    assert!(bus.orders.is_empty());
    assert!(bus.executions.is_empty());

    // A shared subscription created after reset has a fresh channel.
    let mut late = bus.send_shared_request(OutgoingMessages::RequestOpenOrders, vec![]).await.unwrap();
    assert!(late.try_next_routed().is_none(), "post-reset shared subscription read a stale reset");
}

/// A finished reconnect publishes `Gap::Reconnected` to the notice stream:
/// a connection-state consumer subscribed there learns the socket generation
/// changed even with no live subscription to carry a `ConnectionReset`. TWS
/// never replays 1101/1102 on the new connection, so this notice is the only
/// signal that un-strands state recorded from the previous one (a held 1100).
/// It is published once the session is live again - the channel reset runs
/// before the reconnect, so the notice cannot ride on it - and a consumer
/// that resubscribes on it lands on the new session.
#[tokio::test]
async fn reconnect_publishes_reconnect_notice_to_notice_stream() {
    let stream = MemoryStream::default();
    let connection = AsyncConnection::stubbed(stream.clone(), 28);
    connection.set_server_version_for_test(server_versions::PROTOBUF_REST_MESSAGES_3);

    // First read is a body too short for the message id: InvalidFrame, which
    // the processing loop classifies as connection lost, so this also guards
    // the #891 short-body path end to end (it used to panic the dispatcher).
    // Then the frames the reconnect handshake consumes.
    stream.push_inbound(b"xx".to_vec());
    for frame in handshake_frames(server_versions::PROTOBUF_REST_MESSAGES_3, "EST", 5000) {
        stream.push_inbound(frame);
    }

    let bus = Arc::new(AsyncTcpMessageBus::new(connection));
    let mut notices = bus.connection.notice_broadcaster.subscribe();

    bus.clone().process_messages().expect("process_messages");

    let notice = tokio::time::timeout(Duration::from_secs(2), notices.recv())
        .await
        .expect("no reconnect gap on the notice stream")
        .expect("notice stream closed");
    assert_eq!(notice, NoticeEvent::Gap(Gap::Reconnected));
    assert!(bus.is_connected(), "the notice must follow the session going live");
}

/// The order-update stream survives a reconnect and yields `Gap::Reconnected`
/// once the session is live, ahead of the new session's first order frame:
/// a consumer snapshots on the gap, so no update may land before it.
#[tokio::test]
async fn reconnect_sends_gap_to_order_update_stream() {
    let (stream, bus) = make_bus();
    let mut updates = bus.create_order_update_subscription().await.unwrap();

    stream.push_inbound(b"xx".to_vec());
    for frame in handshake_frames(server_versions::PROTOBUF_REST_MESSAGES_3, "EST", 5000) {
        stream.push_inbound(frame);
    }
    stream.push_inbound(order_status_frame(CLIENT_ID, 7, OrderStatusKind::Submitted));

    bus.clone().process_messages().expect("process_messages");

    let mut next = async || {
        tokio::time::timeout(Duration::from_secs(2), updates.next_routed())
            .await
            .expect("order update stream went quiet")
    };
    match next().await {
        Some(RoutedItem::Gap(Gap::Reconnected)) => {}
        other => panic!("expected Gap::Reconnected, got {other:?}"),
    }
    match next().await {
        Some(RoutedItem::Response(message)) => assert_eq!(message.message_type(), IncomingMessages::OrderStatus),
        other => panic!("expected the order status after the gap, got {other:?}"),
    }
    assert!(updates.try_next_routed().is_none(), "one gap per reconnect");
}

/// A market data type sent through the bus is re-sent by the reconnect, on
/// the wire before the reconnect gap: a consumer acting on the gap
/// already sees the new session with the type applied.
#[tokio::test]
async fn reconnect_replays_market_data_type_before_notice() {
    let (stream, bus) = make_bus();
    let mut notices = bus.connection.notice_broadcaster.subscribe();

    let packet = crate::market_data::realtime::common::encode_request_market_data_type(crate::market_data::MarketDataType::Delayed).unwrap();
    bus.send_market_data_type(packet.clone()).await.unwrap();

    stream.push_inbound(b"xx".to_vec());
    for frame in handshake_frames(server_versions::PROTOBUF_REST_MESSAGES_3, "EST", 5000) {
        stream.push_inbound(frame);
    }

    bus.clone().process_messages().expect("process_messages");

    let notice = tokio::time::timeout(Duration::from_secs(2), notices.recv())
        .await
        .expect("no reconnect gap on the notice stream")
        .expect("notice stream closed");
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
}

/// `ensure_shutdown` joins the running message-processing task and reports
/// `is_connected() == false` afterwards. The handle is in place as soon as
/// `process_messages` returns.
#[tokio::test]
async fn ensure_shutdown_joins_processing_task() {
    let (_, bus) = make_bus();
    bus.clone().process_messages().expect("process_messages");
    let mb: &dyn AsyncMessageBus = bus.as_ref();

    assert!(lock(&bus.process_task).is_some(), "process_task installed by process_messages");

    mb.ensure_shutdown().await;
    assert!(!mb.is_connected());
}

/// A successful automatic reconnect replays the handshake, whose
/// `NextValidId` is a fresh server floor for order IDs, and it may negotiate a
/// different server version (the gateway restarted on another build). The
/// bus must refresh both on the client: before this, only the initial
/// connection set them (#1105).
#[tokio::test]
async fn reconnect_refreshes_server_assigned() {
    let stream = MemoryStream::default();
    let connection = AsyncConnection::stubbed(stream.clone(), 28);
    connection.set_server_version_for_test(server_versions::PROTOBUF_REST_MESSAGES_3);

    // First read fails as InvalidFrame (a body too short to hold a message
    // id), which the processing loop classifies as connection lost.
    stream.push_inbound(b"xx".to_vec());
    // Frames the reconnect handshake consumes, in order.
    let new_version = server_versions::CONDITIONS_INCLUDE_OVERNIGHT;
    for frame in handshake_frames(new_version, "EST", 5000) {
        stream.push_inbound(frame);
    }

    let bus = Arc::new(AsyncTcpMessageBus::new(connection));
    let order_ids = Arc::new(crate::client::id_generator::ClientIdManager::new(100).unwrap());
    let server_version = Arc::new(ServerVersion::new(server_versions::PROTOBUF_REST_MESSAGES_3));
    bus.set_server_assigned(ServerAssigned {
        order_ids: order_ids.clone(),
        server_version: server_version.clone(),
    });

    bus.clone().process_messages().expect("process_messages");

    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while order_ids.current_order_id() < 5000 {
        assert!(
            tokio::time::Instant::now() < deadline,
            "order-id generator was never raised from the reconnect handshake"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // Refreshed in the same step as the order ids.
    assert_eq!(server_version.get(), new_version, "server version should be the reconnect handshake's");
}

/// Listing another client's open order makes TWS raise this client's next
/// valid order id past it without saying so; the dispatcher raises the local
/// floor to match. Only another client's `OpenOrder` does: this client's own
/// order and a completed order leave it, and it never lowers the counter.
#[tokio::test]
async fn foreign_open_order_raises_order_id_floor() {
    use crate::client::id_generator::ClientIdManager;
    use crate::common::test_utils::listed_orders::{listed_order_cases, next_two_checked};

    for case in listed_order_cases(CLIENT_ID) {
        let (stream, bus) = make_bus();
        let order_ids = Arc::new(ClientIdManager::new(case.start).unwrap());
        bus.set_server_assigned(ServerAssigned {
            order_ids: order_ids.clone(),
            server_version: Arc::new(ServerVersion::new(server_versions::PROTOBUF_REST_MESSAGES_3)),
        });
        // Read last: once it routes, the frame before it has been dispatched.
        let mut end = bus.send_shared_request(OutgoingMessages::RequestAllOpenOrders, vec![]).await.unwrap();

        stream.push_inbound(case.frame);
        stream.push_inbound(helpers::binary_proto(
            IncomingMessages::OpenOrderEnd as i32,
            &crate::testdata::builders::orders::open_order_end().to_proto(),
        ));
        bus.clone().process_messages().expect("process_messages");
        loop {
            let item = tokio::time::timeout(Duration::from_secs(2), end.next_routed())
                .await
                .expect("open orders reply never ended")
                .expect("channel closed");
            if matches!(&item, RoutedItem::Response(m) if m.message_type() == IncomingMessages::OpenOrderEnd) {
                break;
            }
        }

        assert_eq!(next_two_checked(&order_ids, case.label), case.expected, "{}", case.label);
    }
}

#[tokio::test]
async fn send_shared_request_unsupported_returns_error() {
    let (_, bus) = make_bus();
    let mb: &dyn AsyncMessageBus = bus.as_ref();

    match mb.send_shared_request(OutgoingMessages::PlaceOrder, b"x".to_vec()).await {
        Err(Error::InvalidArgument(_)) => {}
        other => panic!("expected Error::InvalidArgument, got {:?}", other.err()),
    }
}

/// An unknown message id must reach the notice stream, not vanish. This is the
/// observable form of a framing desync: before this, `route_to_shared_channel`
/// dropped anything no channel claimed without a log or an error, so a
/// desynchronized stream was indistinguishable from an idle one.
#[tokio::test]
async fn unknown_message_id_reaches_the_notice_stream() {
    let (stream, bus) = make_bus();
    let mut notice_stream = bus.notice_subscribe();

    stream.push_inbound(crate::common::test_utils::helpers::unknown_message_frame());

    bus.read_and_route_message().await.unwrap();

    let notice = tokio::time::timeout(TICK, notice_stream.next())
        .await
        .expect("unknown frame must raise a notice")
        .expect("notice stream closed");
    // The id survives the protobuf path, where `kind` alone would have lost it.
    assert_eq!(
        notice,
        NoticeEvent::DroppedFrame(crate::notices::DroppedFrame::UnknownType {
            message_id: Some(helpers::UNKNOWN_MESSAGE_ID)
        })
    );
}

/// Every send is refused while the session is down: nothing reaches the socket
/// the reconnect is replacing, and nothing is registered on a channel no reset
/// would clear again.
#[tokio::test]
async fn sends_are_refused_while_disconnected() {
    let (stream, bus) = make_bus();
    let mb: &dyn AsyncMessageBus = bus.as_ref();

    bus.connection_state.set_disconnected();

    assert!(matches!(
        mb.send_request(RequestId::nth(100), b"req-bytes".to_vec()).await,
        Err(Error::Reconnecting)
    ));
    assert!(matches!(
        mb.send_order_request(OrderId::from(42), b"order-bytes".to_vec()).await,
        Err(Error::Reconnecting)
    ));
    assert!(matches!(
        mb.send_shared_request(OutgoingMessages::RequestManagedAccounts, b"shared-bytes".to_vec())
            .await,
        Err(Error::Reconnecting)
    ));
    assert!(matches!(mb.send_message(b"message-bytes".to_vec()).await, Err(Error::Reconnecting)));

    assert!(bus.requests.is_empty(), "a refused request must register nothing");
    assert!(bus.orders.is_empty(), "a refused order request must register nothing");
    assert!(stream.captured().is_empty(), "a refused send must not reach the socket");

    // The same send goes through once the handshake has put the session back.
    bus.connection_state.set_connected();
    assert!(mb.send_request(RequestId::nth(100), b"req-bytes".to_vec()).await.is_ok());
    assert!(!stream.captured().is_empty());
}

/// A send is refused for as long as the reconnect handshake is in flight,
/// even when its state check passed: the dispatcher holds the session gate
/// across the reconnect. Without the gate the request would land on the new
/// socket between the handshake and its acknowledgement. Forcing the state
/// live stands in for a check that passed; the send already past the gate
/// when the session breaks is `queued_send_is_not_written_into_the_reconnect_handshake`.
#[tokio::test]
async fn sends_are_refused_during_the_reconnect_handshake() {
    let (stream, bus) = make_bus();
    let mut notices = bus.connection.notice_broadcaster.subscribe();
    let handler = &bus.connection.connection_handler;

    // Connection lost, then nothing: the reconnect blocks on the handshake ack.
    stream.push_inbound(b"xx".to_vec());
    bus.clone().process_messages().expect("process_messages");
    wait_for_async("the handshake to be written", || stream.captured() == handler.format_handshake()).await;

    // Stands in for a sender whose check passed before the dispatcher flipped
    // the state: with the signal saying live, only the gate refuses the write.
    bus.connection_state.set_connected();
    assert!(matches!(
        bus.send_request(RequestId::nth(100), b"req-bytes".to_vec()).await,
        Err(Error::Reconnecting)
    ));
    assert!(bus.requests.is_empty(), "a refused request must register nothing");
    let order = bus.send_order_request(OrderId::from(42), b"order-bytes".to_vec()).await;
    assert!(matches!(&order, Err(Error::Reconnecting)));
    assert!(order.err().unwrap().is_unsent());
    assert!(bus.orders.is_empty(), "a refused order must register nothing");
    assert_eq!(
        stream.captured(),
        handler.format_handshake(),
        "the request must not reach the socket mid-handshake"
    );

    for frame in handshake_frames(server_versions::PROTOBUF_REST_MESSAGES_3, "EST", 5000) {
        stream.push_inbound(frame);
    }
    let notice = tokio::time::timeout(Duration::from_secs(2), notices.recv())
        .await
        .expect("no reconnect gap on the notice stream")
        .expect("notice stream closed");
    assert_eq!(notice, NoticeEvent::Gap(Gap::Reconnected));

    // The gate is open again once the session is live.
    assert!(bus.send_request(RequestId::nth(100), b"req-bytes".to_vec()).await.is_ok());
}

/// Stands in for `AsyncSocket`'s writer lock. A write carrying `marker`
/// models a sender that passed its state check and is queued on the writer
/// behind a stalled write: it waits until the test releases it or the
/// reconnect swaps the stream, and the reconnect hands the writer to it before
/// the handshake. Tokio's FIFO lock would not hand off in that order today;
/// the test pins that the session gate, not the lock, keeps the send off.
#[derive(Clone, Debug)]
struct HandoffSocket {
    stream: MemoryStream,
    marker: &'static [u8],
    state: Arc<tokio::sync::watch::Sender<Handoff>>,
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
            state: Arc::new(tokio::sync::watch::Sender::new(Handoff::default())),
        }
    }

    /// Wait up to `timeout` for `done`; whether it held.
    async fn wait(&self, timeout: Duration, done: impl Fn(&Handoff) -> bool) -> bool {
        let mut rx = self.state.subscribe();
        // The `Ref` `wait_for` resolves to borrows `rx`: drop it before `rx`.
        let held = matches!(tokio::time::timeout(timeout, rx.wait_for(|s| done(s))).await, Ok(Ok(_)));
        held
    }

    fn holds(&self, condition: impl Fn(&Handoff) -> bool) -> bool {
        condition(&self.state.borrow())
    }

    fn release(&self) {
        self.state.send_modify(|s| s.released = true);
    }

    /// The generations the sender's frame landed on.
    fn sender_generations(&self) -> Vec<usize> {
        let state = self.state.borrow();
        state.writes.iter().filter(|(_, w)| carries(w, self.marker)).map(|(g, _)| *g).collect()
    }
}

#[async_trait::async_trait]
impl AsyncIo for HandoffSocket {
    async fn read_message(&self) -> Result<Vec<u8>, Error> {
        self.stream.read_message().await
    }

    async fn write_all(&self, buf: &[u8]) -> Result<(), Error> {
        let is_sender = carries(buf, self.marker);
        if is_sender {
            self.state.send_modify(|s| s.sender_queued = true);
            self.wait(TEST_SOCKET_WAIT, |s| s.generation > 0 || s.released).await;
        }
        self.state.send_modify(|s| {
            let generation = s.generation;
            s.writes.push((generation, buf.to_vec()));
            s.sender_wrote |= is_sender;
        });
        self.stream.write_all(buf).await
    }

    async fn close(&self) {
        self.stream.close().await;
    }
}

#[async_trait::async_trait]
impl AsyncReconnect for HandoffSocket {
    async fn reconnect(&self) -> Result<(), Error> {
        self.stream.reconnect().await?;
        self.state.send_modify(|s| s.generation += 1);
        // The swap is done; a sender still queued takes the writer next,
        // ahead of the handshake.
        self.wait(TEST_SOCKET_WAIT, |s| s.sender_wrote).await;
        Ok(())
    }

    async fn sleep(&self, _duration: Duration, _shutdown: &ShutdownSignal) {}
}

impl AsyncStream for HandoffSocket {}

/// A send whose state check passed before the connection broke, and whose
/// write is still queued on the writer when the reconnect starts, finishes on
/// the old socket or is refused: it never lands on the new socket inside its
/// handshake (#1171). Unlike `sends_are_refused_during_the_reconnect_handshake`,
/// the send is already past the gate when the session breaks.
#[tokio::test]
async fn queued_send_is_not_written_into_the_reconnect_handshake() {
    const MARKER: &[u8] = b"request-queued-on-writer";

    let stream = MemoryStream::default();
    let socket = HandoffSocket::new(stream.clone(), MARKER);
    let connection = AsyncConnection::stubbed(socket.clone(), CLIENT_ID);
    connection.set_server_version_for_test(server_versions::PROTOBUF_REST_MESSAGES_3);
    let bus = Arc::new(AsyncTcpMessageBus::new(connection));
    let mut notices = bus.connection.notice_broadcaster.subscribe();

    // Passes its check on the live session, then queues on the writer.
    let sender = tokio::spawn({
        let bus = bus.clone();
        async move { bus.send_request(RequestId::nth(100), MARKER.to_vec()).await.map(|_| ()) }
    });
    assert!(
        socket.wait(TEST_SOCKET_WAIT, |s| s.sender_queued).await,
        "the sender never reached the writer"
    );

    // The session breaks while the peer keeps the socket open: InvalidFrame.
    stream.push_inbound(b"xx".to_vec());
    for frame in handshake_frames(server_versions::PROTOBUF_REST_MESSAGES_3, "EST", 5000) {
        stream.push_inbound(frame);
    }
    bus.clone().process_messages().expect("process_messages");

    // Without the gate the reconnect swaps the stream under the queued sender
    // right away, and can be done before a poll sees the session down; with
    // it, the dispatcher waits the write out with the session down. Either
    // way, give the swap a tick before the stalled write ahead of the sender
    // finishes.
    wait_for_async("the dispatcher to take the broken session", || {
        !bus.connection_state.is_connected() || socket.holds(|s| s.generation > 0)
    })
    .await;
    socket.wait(TICK, |s| s.generation > 0).await;
    socket.release();

    let notice = tokio::time::timeout(TEST_SOCKET_WAIT, notices.recv())
        .await
        .expect("no reconnect gap on the notice stream")
        .expect("notice stream closed");
    assert_eq!(notice, NoticeEvent::Gap(Gap::Reconnected));
    let sent = sender.await.expect("sender task panicked");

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
    state: Arc<tokio::sync::watch::Sender<StuckWrite>>,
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
            state: Arc::new(tokio::sync::watch::Sender::new(StuckWrite::default())),
        }
    }

    /// Wait up to `TEST_SOCKET_WAIT` for `done`; whether it held.
    async fn wait(&self, done: impl Fn(&StuckWrite) -> bool) -> bool {
        let mut rx = self.state.subscribe();
        // The `Ref` `wait_for` resolves to borrows `rx`: drop it before `rx`.
        let held = matches!(tokio::time::timeout(TEST_SOCKET_WAIT, rx.wait_for(|s| done(s))).await, Ok(Ok(_)));
        held
    }
}

#[async_trait::async_trait]
impl AsyncIo for StuckWriteSocket {
    async fn read_message(&self) -> Result<Vec<u8>, Error> {
        self.stream.read_message().await
    }

    async fn write_all(&self, buf: &[u8]) -> Result<(), Error> {
        if !carries(buf, self.marker) {
            return self.stream.write_all(buf).await;
        }
        self.state.send_modify(|s| s.stuck = true);
        if self.wait(|s| s.severed).await {
            Err(Error::ConnectionReset)
        } else {
            Err(Error::Io(std::io::Error::new(std::io::ErrorKind::TimedOut, "stuck write never severed")))
        }
    }

    async fn close(&self) {
        self.stream.close().await;
    }
}

#[async_trait::async_trait]
impl AsyncReconnect for StuckWriteSocket {
    async fn reconnect(&self) -> Result<(), Error> {
        self.stream.reconnect().await
    }

    async fn sleep(&self, _duration: Duration, _shutdown: &ShutdownSignal) {}

    fn sever(&self) {
        self.state.send_modify(|s| s.severed = true);
    }
}

impl AsyncStream for StuckWriteSocket {}

/// The reconnect does not wait for a write stuck on a peer that stopped
/// reading: the dispatcher severs the lost connection before it takes the
/// session gate, which fails the write and releases the gate.
#[tokio::test]
async fn reconnect_does_not_wait_behind_a_stuck_write() {
    const MARKER: &[u8] = b"request-stuck-on-the-wire";

    let stream = MemoryStream::default();
    let socket = StuckWriteSocket::new(stream.clone(), MARKER);
    let connection = AsyncConnection::stubbed(socket.clone(), CLIENT_ID);
    connection.set_server_version_for_test(server_versions::PROTOBUF_REST_MESSAGES_3);
    let bus = Arc::new(AsyncTcpMessageBus::new(connection));
    let mut notices = bus.connection.notice_broadcaster.subscribe();

    let sender = tokio::spawn({
        let bus = bus.clone();
        async move { bus.send_request(RequestId::nth(100), MARKER.to_vec()).await.map(|_| ()) }
    });
    assert!(socket.wait(|s| s.stuck).await, "the write never got stuck");

    stream.push_inbound(b"xx".to_vec());
    for frame in handshake_frames(server_versions::PROTOBUF_REST_MESSAGES_3, "EST", 5000) {
        stream.push_inbound(frame);
    }
    bus.clone().process_messages().expect("process_messages");

    let notice = tokio::time::timeout(Duration::from_secs(1), notices.recv())
        .await
        .expect("the reconnect waited behind the stuck write")
        .expect("notice stream closed");
    assert_eq!(notice, NoticeEvent::Gap(Gap::Reconnected));

    let sent = sender.await.expect("sender task panicked");
    assert!(
        matches!(sent, Err(Error::ConnectionReset)),
        "the stuck write must fail as reset, got {sent:?}"
    );
}

/// `wait_connected` holds the one-shot retry until the session is back, and a
/// shutdown releases it rather than leaving the caller there for good.
#[tokio::test]
async fn wait_connected_returns_shutdown_when_the_bus_shuts_down() {
    let (_stream, bus) = make_bus();
    bus.connection_state.set_disconnected();

    let closer = Arc::clone(&bus);
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(20)).await;
        closer.request_shutdown_sync();
    });

    let result = tokio::time::timeout(Duration::from_secs(5), bus.wait_connected(None))
        .await
        .expect("wait_connected did not return on shutdown");
    assert!(matches!(result, Err(Error::Shutdown)), "got: {result:?}");
}

/// Writes fail while the flag is set, reads delegate to a `MemoryStream`.
/// Stands in for a write refused after the registration went in: the session
/// went down between the registering call's first state check and its write.
#[derive(Clone, Debug)]
struct FailingWriteStream(MemoryStream, Arc<AtomicBool>);

#[async_trait::async_trait]
impl AsyncIo for FailingWriteStream {
    async fn read_message(&self) -> Result<Vec<u8>, Error> {
        self.0.read_message().await
    }

    async fn write_all(&self, buf: &[u8]) -> Result<(), Error> {
        if self.1.load(Ordering::SeqCst) {
            return Err(Error::ConnectionReset);
        }
        self.0.write_all(buf).await
    }

    async fn close(&self) {
        self.0.close().await;
    }
}

#[async_trait::async_trait]
impl AsyncReconnect for FailingWriteStream {
    async fn reconnect(&self) -> Result<(), Error> {
        self.0.reconnect().await
    }

    async fn sleep(&self, duration: Duration, shutdown: &ShutdownSignal) {
        self.0.sleep(duration, shutdown).await
    }
}

impl AsyncStream for FailingWriteStream {}

/// A send whose write fails takes its registration with it, so no channel is
/// left waiting on a response that was never requested. Covers the session
/// going down between the registering call's first `ensure_connected` check
/// and its write.
#[tokio::test]
async fn failed_write_leaves_no_registration() {
    let stream = FailingWriteStream(MemoryStream::default(), Arc::new(AtomicBool::new(true)));
    let connection = AsyncConnection::stubbed(stream, 28);
    connection.set_server_version_for_test(server_versions::PROTOBUF_REST_MESSAGES_3);
    let bus = Arc::new(AsyncTcpMessageBus::new(connection));
    let mb: &dyn AsyncMessageBus = bus.as_ref();

    assert!(mb.send_request(RequestId::nth(100), b"req-bytes".to_vec()).await.is_err());
    assert!(bus.requests.is_empty(), "a failed write must leave no request registered");

    assert!(mb.send_order_request(OrderId::from(42), b"order-bytes".to_vec()).await.is_err());
    assert!(bus.orders.is_empty(), "a failed write must leave no order registered");

    assert!(mb
        .send_shared_request(OutgoingMessages::RequestPositions, b"positions".to_vec())
        .await
        .is_err());
    assert_eq!(
        bus.shared_channels.unanswered(IncomingMessages::PositionEnd),
        0,
        "a failed write must leave no request awaiting a reply"
    );
}

/// The fixture fails the modify's socket write before forwarding bytes.
/// The original placement remains the newest subscription on the order id.
#[tokio::test]
async fn failed_order_write_leaves_the_earlier_subscription_not_superseded() {
    let inbound = MemoryStream::default();
    let failing = Arc::new(AtomicBool::new(false));
    let connection = AsyncConnection::stubbed(FailingWriteStream(inbound.clone(), failing.clone()), CLIENT_ID);
    connection.set_server_version_for_test(server_versions::PROTOBUF_REST_MESSAGES_3);
    let bus = Arc::new(AsyncTcpMessageBus::new(connection));
    let mut place = bus.send_order_request(OrderId::from(7), vec![]).await.unwrap();
    failing.store(true, Ordering::SeqCst);
    let modify = bus.send_order_request(OrderId::from(7), vec![]).await;

    inbound.push_inbound(error_frame(7, 201, "Order rejected - reason:"));
    bus.read_and_route_message().await.unwrap();

    let place_first = place.try_next_routed().map(routed_label);
    assert!(matches!(&modify, Err(Error::ConnectionReset)));
    assert!(!modify.err().unwrap().is_unsent());
    assert_eq!(place_first.as_deref(), Some("error [201] Order rejected - reason:"));
}

#[tokio::test]
async fn order_binding_reaches_updates_without_using_raw_order_id() {
    let (stream, bus) = make_bus();
    let mut order_sub = bus.send_order_request(OrderId::from(42), vec![]).await.unwrap();
    let mut update_sub = bus.create_order_update_subscription().await.unwrap();
    stream.push_inbound(binary_proto(
        IncomingMessages::OrderBound as i32,
        &order_bound().client_id(CLIENT_ID).to_proto(),
    ));
    bus.read_and_route_message().await.unwrap();
    let message = next_message(&mut update_sub).await;
    assert_eq!(message.message_type(), IncomingMessages::OrderBound);
    assert!(tokio::time::timeout(TICK, order_sub.next()).await.is_err());
}

// ---- buffer_limit: bounded request routes ------------------------------------

/// A cap of `limit`, ending on `ContractDataEnd`.
pub(super) fn bound(limit: usize) -> BufferBound {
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

async fn route_histograms(stream: &MemoryStream, bus: &AsyncTcpMessageBus<MemoryStream>, frames: usize, request_id: RequestId) {
    for n in 0..frames {
        // HistogramData (msg_id 89): request_id at field index 1, `n` at 2.
        stream.push_inbound(body(&format!("89|{request_id}|{n}|")));
        bus.read_and_route_message().await.unwrap();
    }
}

/// The next routed item, or `None` if nothing arrives within `TICK`.
async fn try_next_routed(sub: &mut AsyncInternalSubscription) -> Option<RoutedItem> {
    tokio::time::timeout(TICK, sub.next_routed()).await.ok().flatten()
}

#[tokio::test]
async fn bounded_request_fails_after_limit_unread() {
    let (stream, bus) = make_bus();
    let mut sub = bus.send_request_capped(RequestId::nth(100), vec![], Some(bound(2))).await.unwrap();

    route_histograms(&stream, &bus, 4, RequestId::nth(100)).await;

    // The first frame was not evicted: the overflow error took the reserved slot.
    match try_next_routed(&mut sub).await {
        Some(RoutedItem::Response(message)) => assert_eq!(message.peek_int(2).unwrap(), 0),
        other => panic!("expected the first row, got {other:?}"),
    }
    assert!(matches!(try_next_routed(&mut sub).await, Some(RoutedItem::Response(_))));
    assert!(matches!(
        try_next_routed(&mut sub).await,
        Some(RoutedItem::Error(Error::BufferLimitExceeded { limit: 2 }))
    ));
    assert!(
        try_next_routed(&mut sub).await.is_none(),
        "no lag gap, and frames after the overflow are discarded"
    );
}

#[tokio::test]
async fn bounded_request_counts_unread_not_total() {
    let (stream, bus) = make_bus();
    let mut sub = bus.send_request_capped(RequestId::nth(100), vec![], Some(bound(2))).await.unwrap();

    for _ in 0..6 {
        route_histograms(&stream, &bus, 1, RequestId::nth(100)).await;
        assert!(
            matches!(try_next_routed(&mut sub).await, Some(RoutedItem::Response(_))),
            "a reader that keeps up never overflows"
        );
    }
}

#[tokio::test]
async fn reset_skips_overflowed_route() {
    let (stream, bus) = make_bus();
    let mut overflowed = bus.send_request_capped(RequestId::nth(100), vec![], Some(bound(1))).await.unwrap();
    let mut at_limit = bus.send_request_capped(RequestId::nth(200), vec![], Some(bound(1))).await.unwrap();

    route_histograms(&stream, &bus, 2, RequestId::nth(100)).await;
    route_histograms(&stream, &bus, 1, RequestId::nth(200)).await;
    bus.reset_channels().await;

    assert!(matches!(try_next_routed(&mut overflowed).await, Some(RoutedItem::Response(_))));
    assert!(matches!(
        try_next_routed(&mut overflowed).await,
        Some(RoutedItem::Error(Error::BufferLimitExceeded { .. }))
    ));
    assert!(try_next_routed(&mut overflowed).await.is_none(), "no second terminal error after reset");

    // At its limit but not overflowed: the reset error uses the reserved slot, evicting nothing.
    assert!(matches!(try_next_routed(&mut at_limit).await, Some(RoutedItem::Response(_))));
    assert!(matches!(
        try_next_routed(&mut at_limit).await,
        Some(RoutedItem::Error(Error::ConnectionReset))
    ));
}

/// A `buffer_limit` route stays open after an error its decoder continues after: the
/// subscription yields 10299 as a notice, then the bars TWS sends after it.
#[tokio::test]
async fn bounded_historical_route_delivers_the_bars_after_10299() {
    use crate::market_data::historical::HistoricalDataFrame;

    let request_id = RequestId::nth(0);
    let context = DecoderContext::new(server_versions::PROTOBUF_HISTORICAL_DATA);
    let (stream, bus) = make_bus();
    let bound = BufferBound::for_stream::<HistoricalDataFrame>(Some(4), context.clone()).unwrap();
    let internal = bus.send_request_capped(request_id, vec![], bound).await.unwrap();
    let mut subscription: Subscription<HistoricalDataFrame> =
        Subscription::new_from_internal(internal, bus.clone(), Some(request_id.raw()), None, context);

    for frame in helpers::substituted_bar_frames(request_id.raw()) {
        stream.push_inbound(frame);
        bus.read_and_route_message().await.unwrap();
    }
    let notice = next_item(&mut subscription).await;
    let bars = next_item(&mut subscription).await;
    let end = next_item(&mut subscription).await;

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
}

#[tokio::test]
async fn overflowed_subscription_cancels_on_drop() {
    use crate::contracts::ContractDetails;

    let (stream, bus) = make_bus();
    let internal = bus.send_request_capped(CONTRACT_REQUEST_ID, vec![], Some(bound(1))).await.unwrap();
    let mut subscription: Subscription<ContractDetails> = Subscription::new_from_internal(
        internal,
        bus.clone(),
        Some(CONTRACT_REQUEST_ID.raw()),
        None,
        DecoderContext::new(server_versions::CANCEL_CONTRACT_DATA),
    );

    for contract_id in [1, 2] {
        stream.push_inbound(contract_row(contract_id));
        bus.read_and_route_message().await.unwrap();
    }

    assert!(matches!(next_item(&mut subscription).await, Some(Ok(_))));
    assert!(matches!(
        next_item(&mut subscription).await,
        Some(Err(Error::BufferLimitExceeded { limit: 1 }))
    ));
    drop(subscription);

    let cancel = <ContractDetails as StreamDecoder<ContractDetails>>::cancel_message(
        server_versions::CANCEL_CONTRACT_DATA,
        Some(CONTRACT_REQUEST_ID.raw()),
        None,
    )
    .unwrap()
    .expect("type has a cancel");
    assert_eq!(wait_for_frames(&stream, &cancel, 1).await, 1, "overflow leaves the cancel to drop");
}

#[tokio::test]
async fn bounded_request_end_marker_at_limit_still_ends() {
    // A result exactly `limit` rows long, read late: the end marker takes the
    // spare slot, so the stream ends normally and nothing is evicted.
    let (stream, bus) = make_bus();
    let mut sub = bus.send_request_capped(CONTRACT_REQUEST_ID, vec![], Some(bound(1))).await.unwrap();

    for frame in [contract_row(1), contract_end(), contract_row(2)] {
        stream.push_inbound(frame);
        bus.read_and_route_message().await.unwrap();
    }

    match try_next_routed(&mut sub).await {
        Some(RoutedItem::Response(message)) => assert_eq!(message.message_type(), IncomingMessages::ContractData),
        other => panic!("expected the row, got {other:?}"),
    }
    match try_next_routed(&mut sub).await {
        Some(RoutedItem::Response(message)) => assert_eq!(message.message_type(), IncomingMessages::ContractDataEnd),
        other => panic!("expected the end marker, got {other:?}"),
    }
    assert!(try_next_routed(&mut sub).await.is_none(), "frames after the end marker are discarded");
}

/// Shutdown fails the request with `Error::Shutdown`; the drain reports it, as
/// the sync drain does.
#[tokio::test]
async fn drain_reports_shutdown() {
    use crate::contracts::ContractDetails;
    use crate::subscriptions::Drained;

    let (_stream, bus) = make_bus();
    let internal = bus.send_request(CONTRACT_REQUEST_ID, vec![]).await.unwrap();
    let subscription: Subscription<ContractDetails> = Subscription::new_from_internal(
        internal,
        bus.clone(),
        Some(CONTRACT_REQUEST_ID.raw()),
        None,
        DecoderContext::new(server_versions::CANCEL_CONTRACT_DATA),
    );

    let drain = tokio::spawn(subscription.cancel_and_drain(Duration::from_secs(5)));
    tokio::time::sleep(Duration::from_millis(20)).await;
    bus.request_shutdown();

    let outcome: Result<Drained, Error> = drain.await.unwrap();
    assert!(matches!(outcome, Err(Error::Shutdown)), "got {outcome:?}");
}

/// A read woken by `close` ends dispatch cleanly: requests end with
/// `Shutdown`, not the `ConnectionReset` the reconnect path fails them with.
#[tokio::test]
async fn close_ends_dispatch_without_reconnecting() {
    let (stream, bus) = make_bus();
    let mut internal = bus.send_request(CONTRACT_REQUEST_ID, vec![]).await.unwrap();
    bus.clone().process_messages().unwrap();
    tokio::task::yield_now().await;

    stream.close().await;
    let item = tokio::time::timeout(Duration::from_secs(1), internal.next())
        .await
        .expect("request never ended");
    assert!(matches!(item, Some(Err(Error::Shutdown))), "got {item:?}");
}

use super::io::tests::assert_peer_sees_eof;

/// A client on a dispatching bus over loopback TCP, and the peer end.
async fn tcp_client_with_peer() -> (crate::Client, Arc<AsyncTcpMessageBus<AsyncSocket>>, tokio::net::TcpStream) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let (socket, peer) = tokio::join!(AsyncSocket::connect(Connector::tcp(address, true)), listener.accept());
    let bus = Arc::new(AsyncTcpMessageBus::new(AsyncConnection::stubbed(socket.unwrap(), CLIENT_ID)));
    bus.clone().process_messages().unwrap();
    let client = crate::Client::stubbed(bus.clone(), server_versions::PROTOBUF_REST_MESSAGES_3);
    (client, bus, peer.unwrap().0)
}

/// Retained clients and subscriptions cannot retain a disconnected physical socket.
#[tokio::test]
async fn disconnect_closes_tcp_with_retained_client_and_subscription() {
    let (client, _bus, peer) = tcp_client_with_peer().await;
    let _subscription = client.order_update_stream().await.unwrap();

    client.disconnect().await;
    assert_peer_sees_eof(peer).await;
    assert!(!client.is_connected());
    // A second disconnect on the closed socket is a no-op.
    client.disconnect().await;
}

/// Runtime-free Client::drop requests close; the dispatcher releases both halves.
#[tokio::test]
async fn client_drop_closes_tcp_with_retained_subscription() {
    let (client, bus, peer) = tcp_client_with_peer().await;
    let _subscription = client.order_update_stream().await.unwrap();

    drop(client);
    assert_peer_sees_eof(peer).await;
    assert!(!bus.is_connected());
}

// ---- wait_for_fill lookup on a cache miss (#1020) ----

async fn read_frame(peer: &mut tokio::net::TcpStream) {
    use tokio::io::AsyncReadExt;
    let len = peer.read_u32().await.unwrap();
    peer.read_exact(&mut vec![0u8; len as usize]).await.unwrap();
}

/// A length-prefixed protobuf frame, as TWS writes it.
fn tws_frame(message: IncomingMessages, proto: &impl prost::Message) -> Vec<u8> {
    encode_raw_length(&helpers::binary_proto(message as i32, proto))
}

/// The order-id route selects the what-if's frames by the top-level id; the decoder fills a
/// missing nested id from it, so `analyze_order` does no id matching of its own.
#[tokio::test]
async fn analyze_order_reads_only_its_order_route() {
    use crate::contracts::Contract;
    use crate::orders::{order_builder, Action, OrderStatusKind};
    use crate::testdata::builders::orders::open_order;
    use tokio::io::AsyncWriteExt;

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
        let (client, _bus, mut peer) = tcp_client_with_peer().await;
        let client = client.with_one_shot_timeout(Duration::from_secs(2));

        let frames = [
            tws_frame(IncomingMessages::OpenOrder, &unrelated),
            tws_frame(IncomingMessages::OpenOrder, &answer),
            tws_frame(IncomingMessages::OpenOrder, &later),
        ];
        let tws = tokio::spawn(async move {
            read_frame(&mut peer).await;
            for frame in frames {
                peer.write_all(&frame).await.unwrap();
            }
            peer
        });

        let contract = Contract::stock("AAPL").build();
        let order = order_builder::limit_order(Action::Buy, 1.0, 100.0);
        let state = client.analyze_order(order_id, &contract, &order).await.unwrap();
        drop(tws.await.unwrap());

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
#[tokio::test]
async fn wait_for_fill_lookup_ends_do_not_end_next_requests() {
    use crate::orders::Orders;
    use crate::testdata::builders::orders::{completed_order, open_order};
    use futures::StreamExt;
    use tokio::io::AsyncWriteExt;

    let order = tws_frame(IncomingMessages::OpenOrder, &open_order().order_id(7).to_proto());
    let completed = tws_frame(IncomingMessages::CompletedOrder, &completed_order().order_id(9).to_proto());

    let (client, _bus, mut peer) = tcp_client_with_peer().await;
    let tws = tokio::spawn(async move {
        read_frame(&mut peer).await; // the lookup's open orders
        tokio::time::sleep(Duration::from_millis(50)).await;
        peer.write_all(&open_orders_end_frame()).await.unwrap();
        read_frame(&mut peer).await; // the lookup's completed orders
        tokio::time::sleep(Duration::from_millis(50)).await;
        peer.write_all(&completed_orders_end_frame()).await.unwrap();
        read_frame(&mut peer).await; // the caller's completed_orders
        peer.write_all(&completed).await.unwrap();
        peer.write_all(&completed_orders_end_frame()).await.unwrap();
        read_frame(&mut peer).await; // the caller's open_orders
        peer.write_all(&order).await.unwrap();
        peer.write_all(&open_orders_end_frame()).await.unwrap();
        peer
    });

    let outcome = client.wait_for_fill(7, Duration::ZERO).await.unwrap();
    assert_eq!(outcome, crate::orders::OrderOutcome::TimedOut(None));
    let mut orders = client.completed_orders(crate::orders::ApiOnly::No).await.unwrap();
    let first = tokio::time::timeout(Duration::from_secs(1), orders.next()).await.expect("no reply");
    assert!(
        matches!(&first, Some(Ok(SubscriptionItem::Data(d))) if d.order.order_id == 9),
        "{first:?}"
    );
    let mut orders = client.open_orders().await.unwrap();
    let first = tokio::time::timeout(Duration::from_secs(1), orders.next()).await.expect("no reply");
    assert!(
        matches!(&first, Some(Ok(SubscriptionItem::Data(Orders::OpenOrder(d)))) if d.order.order_id == 7),
        "{first:?}"
    );
    drop(tws.await.unwrap());
}

/// An order missing from open orders but among completed ones (e.g. it ended
/// before this connection) ends the wait at once, with no fill prices.
#[tokio::test]
async fn wait_for_fill_finds_order_among_completed() {
    use crate::orders::{OrderOutcome, OrderStatusKind};
    use crate::testdata::builders::orders::completed_order;
    use tokio::io::AsyncWriteExt;

    let (client, _bus, mut peer) = tcp_client_with_peer().await;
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
    let tws = tokio::spawn(async move {
        read_frame(&mut peer).await;
        peer.write_all(&open_orders_end_frame()).await.unwrap();
        read_frame(&mut peer).await;
        peer.write_all(&completed).await.unwrap();
        peer.write_all(&completed_orders_end_frame()).await.unwrap();
        peer
    });

    let started = std::time::Instant::now();
    let outcome = client.wait_for_fill(7, Duration::from_secs(10)).await.unwrap();

    assert!(started.elapsed() < Duration::from_secs(5), "waited {:?}", started.elapsed());
    let OrderOutcome::Ended(status) = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(status.status, OrderStatusKind::Cancelled);
    assert_eq!((status.filled, status.remaining), (40.0, 60.0));
    assert_eq!(status.average_fill_price, None);
    drop(tws.await.unwrap());
}

/// An order open orders list is working: its status reaches the wait and no
/// completed-orders request follows.
#[tokio::test]
async fn wait_for_fill_skips_completed_when_order_is_open() {
    use crate::orders::{OrderOutcome, OrderStatusKind};
    use crate::testdata::builders::orders::open_order;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let order = tws_frame(IncomingMessages::OpenOrder, &open_order().order_id(7).to_proto());
    let status = encode_raw_length(&helpers::order_status_frame(CLIENT_ID, 7, OrderStatusKind::Submitted));

    let (client, _bus, mut peer) = tcp_client_with_peer().await;
    let tws = tokio::spawn(async move {
        read_frame(&mut peer).await;
        peer.write_all(&order).await.unwrap();
        peer.write_all(&status).await.unwrap();
        peer.write_all(&open_orders_end_frame()).await.unwrap();
        let next = tokio::time::timeout(Duration::from_millis(300), peer.read_u32()).await;
        assert!(next.is_err(), "unexpected request: {next:?}");
        peer
    });

    let outcome = client.wait_for_fill(7, Duration::from_millis(100)).await.unwrap();

    assert!(
        matches!(&outcome, OrderOutcome::TimedOut(Some(s)) if s.status == OrderStatusKind::Submitted),
        "{outcome:?}"
    );
    drop(tws.await.unwrap());
}

// ---- outbound rate limiter (#950) ----

/// A throttled send awaits rather than blocking the runtime: on a paused
/// clock, a ticker task keeps running while the sends wait out the limit.
#[tokio::test(start_paused = true)]
async fn rate_limiter_awaits_without_blocking_runtime() -> Result<(), Error> {
    let (stream, bus) = make_bus();
    // Burst of 1, then one every 500 ms.
    bus.set_rate_limiter(crate::RateLimiter::per_second(2));

    let ticks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let ticker = {
        let ticks = ticks.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(10)).await;
                ticks.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        })
    };

    let started = std::time::Instant::now();
    for _ in 0..4 {
        bus.send_message(b"request".to_vec()).await?;
    }
    ticker.abort();

    assert_eq!(count_frames(&stream.captured(), b"request"), 4);
    assert!(ticks.load(std::sync::atomic::Ordering::Relaxed) > 0, "runtime blocked while throttled");
    assert!(
        started.elapsed() < Duration::from_millis(500),
        "slept in real time: {:?}",
        started.elapsed()
    );
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn throttled_modify_leaves_the_sent_order_rejection_terminal() {
    let (stream, bus) = make_bus();
    bus.set_rate_limiter(crate::RateLimiter::per_second(1));
    let order_id = OrderId::from(7);
    let mut placed = bus.send_order_request(order_id, b"place".to_vec()).await.unwrap();
    let modify = bus.send_order_request(order_id, b"modify".to_vec());
    tokio::pin!(modify);

    assert!(futures::poll!(&mut modify).is_pending());
    assert_eq!(count_frames(&stream.captured(), b"modify"), 0);
    stream.push_inbound(error_frame(7, 201, "original rejection"));
    bus.read_and_route_message().await.unwrap();

    assert_eq!(
        placed.try_next_routed().map(routed_label).as_deref(),
        Some("error [201] original rejection")
    );
}

/// A modify still being written holds a route on the order id, but no error
/// can answer a request not yet sent: one arriving meanwhile ends the
/// `place_order` subscription. Once the write is done, the modify takes the
/// next error and the placement gets it as a notice.
#[tokio::test]
async fn order_error_during_a_modify_write_answers_the_earlier_request() {
    let stream = MemoryStream::default();
    let socket = HandoffSocket::new(stream.clone(), b"modify");
    let connection = AsyncConnection::stubbed(socket.clone(), CLIENT_ID);
    connection.set_server_version_for_test(server_versions::PROTOBUF_REST_MESSAGES_3);
    let bus = Arc::new(AsyncTcpMessageBus::new(connection));
    let order_id = OrderId::from(7);
    let mut placed = bus.send_order_request(order_id, b"place".to_vec()).await.unwrap();
    let modify = {
        let bus = bus.clone();
        tokio::spawn(async move { bus.send_order_request(order_id, b"modify".to_vec()).await })
    };

    assert!(socket.wait(TEST_SOCKET_WAIT, |state| state.sender_queued).await);
    stream.push_inbound(error_frame(7, 201, "original rejection"));
    bus.read_and_route_message().await.unwrap();
    socket.release();
    let mut modified = modify.await.unwrap().unwrap();
    stream.push_inbound(error_frame(7, 105, "Order being modified does not match original order."));
    bus.read_and_route_message().await.unwrap();

    let placed_items: Vec<String> = std::iter::from_fn(|| placed.try_next_routed()).map(routed_label).collect();
    let modified_items: Vec<String> = std::iter::from_fn(|| modified.try_next_routed()).map(routed_label).collect();
    assert_eq!(placed_items, ["error [201] original rejection", "notice 105"]);
    assert_eq!(
        modified_items,
        ["notice 201", "error [105] Order being modified does not match original order."]
    );
}

/// A status that arrived before the stream opened — an order filled between
/// `submit()` and `wait_for_fill` — is the stream's first item.
#[tokio::test]
async fn order_status_stream_starts_with_earlier_status() {
    let (stream, bus) = make_bus();

    stream.push_inbound(order_status_frame(CLIENT_ID, 7, OrderStatusKind::Filled));
    bus.read_and_route_message().await.unwrap();

    let mut statuses = bus.create_order_status_subscription(OrderId::from(7)).await.unwrap();
    assert_eq!(next_message(&mut statuses).await.order_id(), Some(7));
}

/// An order TWS refused with an error and no status (110) reaches a status
/// stream opened afterwards, so `submit()` then `wait_for_fill` cannot miss it.
#[tokio::test]
async fn order_status_stream_starts_with_earlier_rejection() {
    let (stream, bus) = make_bus();

    stream.push_inbound(helpers::error_frame(7, 110, "price off the tick"));
    bus.read_and_route_message().await.unwrap();

    let mut statuses = bus.create_order_status_subscription(OrderId::from(7)).await.unwrap();
    let item = tokio::time::timeout(TICK, statuses.next_routed()).await.expect("no item");
    assert!(matches!(&item, Some(RoutedItem::Error(Error::Notice(n))) if n.code == 110), "{item:?}");
}

/// An error before any status that is not a `NoticeCategory::OrderRejection`
/// does not start a later stream: `wait_for_fill` goes on to look the order up,
/// or waits for its status, instead of reporting a rejection (#1382). A refused
/// cancel (live: 10148 for an order that already filled) changed nothing; the
/// uncategorized codes have no recording of TWS discarding the order.
#[tokio::test]
async fn order_status_stream_skips_earlier_non_rejection_errors() {
    let cases = [
        (10148, "cannot be cancelled, state: Filled."),
        (161, "Cancel attempted when order is not in a cancellable state."),
        (10363, "Non-ASCII symbol in field PlaceOrderRequest.order.extOperator"),
    ];
    for (code, message) in cases {
        let (stream, bus) = make_bus();

        stream.push_inbound(helpers::error_frame(7, code, message));
        bus.read_and_route_message().await.unwrap();

        let mut statuses = bus.create_order_status_subscription(OrderId::from(7)).await.unwrap();
        let item = tokio::time::timeout(TICK, statuses.next_routed()).await;
        assert!(item.is_err(), "{code} started the stream: {item:?}");
    }
}

/// After a reconnect whose handshake read `nextValidId` 10, a 321 before any
/// status for order 9 may refuse a modify of an order placed on the earlier
/// connection (live 2026-11-30): a later status stream starts with it as a
/// notice. For order 10 it is this connection's own, and ends the stream (#1398).
#[tokio::test]
async fn order_status_stream_unsettles_rejections_below_the_floor() {
    let stream = MemoryStream::default();
    let connection = AsyncConnection::stubbed(stream.clone(), CLIENT_ID);
    connection.set_server_version_for_test(server_versions::PROTOBUF_REST_MESSAGES_3);
    stream.push_inbound(b"xx".to_vec());
    for frame in handshake_frames(server_versions::PROTOBUF_REST_MESSAGES_3, "EST", 10) {
        stream.push_inbound(frame);
    }
    for id in [9, 10] {
        stream.push_inbound(helpers::error_frame(id, 321, "The size value cannot be zero:"));
    }
    let bus = Arc::new(AsyncTcpMessageBus::new(connection));
    let mut notices = bus.connection.notice_broadcaster.subscribe();
    bus.clone().process_messages().expect("process_messages");
    tokio::time::timeout(Duration::from_secs(2), notices.recv())
        .await
        .expect("no reconnect")
        .expect("notice stream closed");

    let mut below = bus.create_order_status_subscription(OrderId::from(9)).await.unwrap();
    let mut at = bus.create_order_status_subscription(OrderId::from(10)).await.unwrap();
    assert!(
        matches!(next_routed(&mut below).await, RoutedItem::Notice(n) if n.code == 321),
        "below the floor: a notice"
    );
    let item = next_routed(&mut at).await;
    assert!(
        matches!(&item, RoutedItem::Error(Error::Notice(n)) if n.code == 321),
        "at the floor: {item:?}"
    );
}

/// The stream gets a copy: the `place_order` subscription for the same order
/// and the order-update stream still receive the frame.
#[tokio::test]
async fn order_status_stream_takes_nothing_from_other_routes() {
    let (stream, bus) = make_bus();

    let mut order = bus.send_order_request(OrderId::from(7), vec![]).await.unwrap();
    let mut updates = bus.create_order_update_subscription().await.unwrap();
    let mut statuses = bus.create_order_status_subscription(OrderId::from(7)).await.unwrap();

    stream.push_inbound(order_status_frame(CLIENT_ID, 7, OrderStatusKind::Submitted));
    bus.read_and_route_message().await.unwrap();

    assert_eq!(next_message(&mut statuses).await.order_id(), Some(7));
    assert_eq!(next_message(&mut order).await.order_id(), Some(7));
    assert_eq!(next_message(&mut updates).await.order_id(), Some(7));
}

/// A status for an order no route claims still reaches its status stream.
#[tokio::test]
async fn order_status_stream_sees_unrouted_status() {
    let (stream, bus) = make_bus();

    let mut statuses = bus.create_order_status_subscription(OrderId::from(7)).await.unwrap();
    stream.push_inbound(order_status_frame(CLIENT_ID, 7, OrderStatusKind::Submitted));
    bus.read_and_route_message().await.unwrap();

    assert_eq!(next_message(&mut statuses).await.order_id(), Some(7));
}

/// Order ids are unique per client only: another client's order 7 (e.g.
/// from `all_open_orders`) is not this client's order 7.
#[tokio::test]
async fn order_status_stream_ignores_other_clients_status() {
    let (stream, bus) = make_bus();

    let mut statuses = bus.create_order_status_subscription(OrderId::from(7)).await.unwrap();
    stream.push_inbound(order_status_frame(CLIENT_ID + 1, 7, OrderStatusKind::Filled));
    bus.read_and_route_message().await.unwrap();

    assert!(tokio::time::timeout(TICK, statuses.next_routed()).await.is_err(), "open stream got it");
    let mut later = bus.create_order_status_subscription(OrderId::from(7)).await.unwrap();
    assert!(
        tokio::time::timeout(TICK, later.next_routed()).await.is_err(),
        "later stream started with it"
    );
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
#[tokio::test]
async fn foreign_order_frames_reach_only_shared_channel() {
    let (stream, bus) = make_bus();
    let mut order_route = bus.send_order_request(OrderId::from(7), vec![]).await.unwrap();
    let mut updates = bus.create_order_update_subscription().await.unwrap();
    let mut all_open = bus.send_shared_request(OutgoingMessages::RequestAllOpenOrders, vec![]).await.unwrap();

    stream.push_inbound(foreign_open_order_frame(7));
    stream.push_inbound(order_status_frame(CLIENT_ID + 1, 7, OrderStatusKind::Submitted));
    bus.read_and_route_message().await.unwrap();
    bus.read_and_route_message().await.unwrap();

    assert_eq!(next_message(&mut all_open).await.message_type(), IncomingMessages::OpenOrder);
    assert_eq!(next_message(&mut all_open).await.message_type(), IncomingMessages::OrderStatus);
    assert!(tokio::time::timeout(TICK, order_route.next()).await.is_err(), "order route got it");
    assert!(tokio::time::timeout(TICK, updates.next()).await.is_err(), "update stream got it");
}

/// Another client's execution still answers an `executions()` request (its
/// filter can name that client), with its commission report; one TWS sends
/// unprompted reaches neither this client's order route nor its update stream.
#[tokio::test]
async fn foreign_execution_answers_requests_only() {
    let (stream, bus) = make_bus();
    let mut order_route = bus.send_order_request(OrderId::from(7), vec![]).await.unwrap();
    let mut updates = bus.create_order_update_subscription().await.unwrap();
    let request_id = RequestId::nth(99);
    let mut request = bus.send_request(request_id, vec![]).await.unwrap();

    stream.push_inbound(execution_data_frame(CLIENT_ID + 1, request_id.raw(), 7, "exec-1"));
    stream.push_inbound(commission_frame("exec-1"));
    stream.push_inbound(execution_data_frame(CLIENT_ID + 1, -1, 7, "exec-2"));
    stream.push_inbound(commission_frame("exec-2"));
    for _ in 0..4 {
        bus.read_and_route_message().await.unwrap();
    }

    assert_eq!(next_message(&mut request).await.message_type(), IncomingMessages::ExecutionData);
    assert_eq!(
        next_message(&mut request).await.message_type(),
        IncomingMessages::CommissionsAndFeesReport
    );
    assert!(
        tokio::time::timeout(TICK, request.next()).await.is_err(),
        "request got the unprompted one"
    );
    assert!(tokio::time::timeout(TICK, order_route.next()).await.is_err(), "order route got it");
    assert!(updates.try_next_routed().is_none(), "update stream got it");
}

fn routed_labels(sub: &mut AsyncInternalSubscription) -> Vec<String> {
    std::iter::from_fn(|| sub.try_next_routed()).map(routed_label).collect()
}

fn execution_data_end_frame(request_id: RequestId) -> Vec<u8> {
    binary_proto(
        IncomingMessages::ExecutionDataEnd as i32,
        &crate::proto::ExecutionDetailsEnd {
            req_id: Some(request_id.raw()),
        },
    )
}

/// Mirror of the sync test: how the live fill, its commission report, an
/// `executions` reply listing the fill (row, report, end marker) and the
/// order's streams interleave. TWS sends one report for the live fill plus
/// one inside each reply that lists it; a reply row carries the request's id,
/// a live fill -1 (`docs/wire-facts/orders.md`). The live streams get the
/// fill and its first report once; the request gets its rows, the reports for
/// them, and its end.
#[tokio::test]
async fn executions_replies_and_live_fills_reach_their_own_streams() {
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
        let mut order_route = bus.send_order_request(OrderId::from(7), vec![]).await.unwrap();
        let mut updates = bus.create_order_update_subscription().await.unwrap();
        let request_id = RequestId::nth(99);
        let mut request = bus.send_request(request_id, vec![]).await.unwrap();

        for frame in frames {
            stream.push_inbound(match frame {
                Live => execution_data_frame(CLIENT_ID, -1, 7, "exec-1"),
                Reply => execution_data_frame(CLIENT_ID, request_id.raw(), 7, "exec-1"),
                Commission => commission_frame("exec-1"),
                End => execution_data_end_frame(request_id),
            });
            bus.read_and_route_message().await.unwrap();
        }

        assert_eq!(routed_labels(&mut order_route), live_expected, "{name}: order route");
        assert_eq!(routed_labels(&mut updates), live_expected, "{name}: update stream");
        assert_eq!(routed_labels(&mut request), request_expected, "{name}: request");
    }
}

/// Mirror of the sync test: a commission report carries only its execution
/// id, so two `executions` replies open at once that list one execution each
/// receive both reports.
#[tokio::test]
async fn overlapping_replies_each_receive_both_reports() {
    let (stream, bus) = make_bus();
    let (first_id, second_id) = (RequestId::nth(98), RequestId::nth(99));
    let mut first = bus.send_request(first_id, vec![]).await.unwrap();
    let mut second = bus.send_request(second_id, vec![]).await.unwrap();

    stream.push_inbound(execution_data_frame(CLIENT_ID, first_id.raw(), 7, "exec-1"));
    stream.push_inbound(execution_data_frame(CLIENT_ID, second_id.raw(), 7, "exec-1"));
    stream.push_inbound(commission_frame("exec-1"));
    stream.push_inbound(commission_frame("exec-1"));
    stream.push_inbound(execution_data_end_frame(first_id));
    stream.push_inbound(execution_data_end_frame(second_id));
    for _ in 0..6 {
        bus.read_and_route_message().await.unwrap();
    }

    let expected = [
        "ExecutionData",
        "CommissionsAndFeesReport",
        "CommissionsAndFeesReport",
        "ExecutionDataEnd",
    ];
    assert_eq!(routed_labels(&mut first), expected, "first");
    assert_eq!(routed_labels(&mut second), expected, "second");
}

#[tokio::test]
async fn foreign_order_bound_is_ignored() {
    let (stream, bus) = make_bus();
    let mut updates = bus.create_order_update_subscription().await.unwrap();

    stream.push_inbound(binary_proto(
        IncomingMessages::OrderBound as i32,
        &order_bound().client_id(CLIENT_ID + 1).to_proto(),
    ));
    bus.read_and_route_message().await.unwrap();

    assert!(tokio::time::timeout(TICK, updates.next()).await.is_err());
}

/// The status in `wait_for_fill`'s open-orders snapshot reply reaches the
/// order's status stream as well as the snapshot.
#[tokio::test]
async fn order_status_stream_sees_snapshot_reply() {
    let (stream, bus) = make_bus();

    let mut statuses = bus.create_order_status_subscription(OrderId::from(7)).await.unwrap();
    let _snapshot = bus
        .send_shared_request(OutgoingMessages::RequestOpenOrders, b"open-orders".to_vec())
        .await
        .unwrap();
    stream.push_inbound(order_status_frame(CLIENT_ID, 7, OrderStatusKind::Submitted));
    bus.read_and_route_message().await.unwrap();

    assert_eq!(next_message(&mut statuses).await.order_id(), Some(7));
}

#[tokio::test]
async fn order_status_stream_ends_on_reset_and_shutdown() {
    let (_stream, bus) = make_bus();

    let mut statuses = bus.create_order_status_subscription(OrderId::from(7)).await.unwrap();
    bus.reset_channels().await;
    let item = tokio::time::timeout(TICK, statuses.next_routed()).await.expect("no item");
    assert!(matches!(item, Some(RoutedItem::Error(Error::ConnectionReset))), "{item:?}");

    let mut statuses = bus.create_order_status_subscription(OrderId::from(7)).await.unwrap();
    bus.request_shutdown();
    let item = tokio::time::timeout(TICK, statuses.next_routed()).await.expect("no item");
    assert!(matches!(item, Some(RoutedItem::Error(Error::Shutdown))), "{item:?}");
    assert!(matches!(
        bus.create_order_status_subscription(OrderId::from(7)).await,
        Err(Error::Shutdown)
    ));
}

/// A wait abandoned by its caller (an outer `timeout` or `select!` dropping
/// the future) releases its status stream, and the order's entry with it.
#[tokio::test]
async fn abandoned_order_status_wait_is_released() {
    let (_stream, bus) = make_bus();

    let wait = async {
        let mut statuses = bus.create_order_status_subscription(OrderId::from(7)).await.unwrap();
        statuses.next_routed().await
    };
    assert!(tokio::time::timeout(Duration::from_millis(20), wait).await.is_err(), "nothing was sent");
    drain_cleanup_signals(&bus).await;

    assert!(!bus.order_taps.has_status_entry(OrderId::from(7)), "status stream outlived its wait");
}

/// A panic under the broadcaster lock must not end notice delivery or panic
/// every later broadcast on the dispatcher task.
#[tokio::test]
async fn notice_broadcaster_recovers_from_a_poisoned_lock() {
    let broadcaster = NoticeBroadcaster::new(broadcast::channel(4).0);
    poison_with(|| broadcaster.sender.lock().unwrap());
    assert!(broadcaster.sender.is_poisoned());

    let mut receiver = broadcaster.subscribe();
    broadcaster.broadcast(crate::messages::Notice::synthesized(1, "after poison".into()));
    broadcaster.close();

    assert_eq!(receiver.recv().await.unwrap().expect_notice().message, "after poison");
    assert!(matches!(receiver.recv().await, Err(broadcast::error::RecvError::Closed)));
}

/// A reconnect that gives up leaves the session `Failed`, not shut down: a
/// later request and `wait_connected` both get `ConnectionFailed`, the
/// documented terminal error, so a retry loop can tell "reconnecting"
/// (`ConnectionReset`) from "gone" (#1052).
#[tokio::test]
async fn exhausted_reconnect_refuses_later_sends_with_connection_failed() {
    let stream = MemoryStream::default();
    let mut connection = AsyncConnection::stubbed(stream.clone(), 28);
    connection.set_server_version_for_test(server_versions::PROTOBUF_REST_MESSAGES_3);
    connection.max_reconnect_attempts = Some(1);
    stream.set_reconnect_failures(1);
    // Too short for a message id: InvalidFrame, which triggers the reconnect.
    stream.push_inbound(b"xx".to_vec());

    let bus = Arc::new(AsyncTcpMessageBus::new(connection));
    let mut in_flight = bus.send_request(RequestId::nth(100), vec![]).await.unwrap();
    bus.clone().process_messages().expect("process_messages");

    // The reset arrives after the session is marked down, so the wait below
    // cannot see the session as still connected.
    let item = tokio::time::timeout(Duration::from_secs(5), in_flight.next_routed())
        .await
        .expect("in-flight request got no notification")
        .expect("in-flight channel closed early");
    assert!(matches!(item, RoutedItem::Error(Error::ConnectionReset)), "in-flight: {item:?}");

    let waited = tokio::time::timeout(Duration::from_secs(5), bus.wait_connected(None))
        .await
        .expect("wait_connected did not return after the reconnect gave up");
    assert!(matches!(waited, Err(Error::ConnectionFailed)), "wait_connected: {waited:?}");

    let sent = bus.send_request(RequestId::nth(1), vec![]).await.err();
    assert!(matches!(sent, Some(Error::ConnectionFailed)), "send_request: {sent:?}");
    // Streams that skip the send gate report the same reason.
    let updates = bus.create_order_update_subscription().await.err();
    assert!(matches!(updates, Some(Error::ConnectionFailed)), "order updates: {updates:?}");
    let status = bus.create_order_status_subscription(OrderId::from(7)).await.err();
    assert!(matches!(status, Some(Error::ConnectionFailed)), "order status: {status:?}");
}

/// After shutdown, the send gate refuses with `Shutdown` - not the
/// `ConnectionReset` that means "reconnecting", which would invite a retry
/// against a client that is gone (#1052).
#[tokio::test]
async fn send_after_shutdown_fails_with_shutdown() {
    let (_, bus) = make_bus();
    let mb: &dyn AsyncMessageBus = bus.as_ref();
    mb.ensure_shutdown().await;

    let sent = bus.send_request(RequestId::nth(1), vec![]).await.err();
    assert!(matches!(sent, Some(Error::Shutdown)), "send_request: {sent:?}");
    let waited = bus.wait_connected(None).await;
    assert!(matches!(waited, Err(Error::Shutdown)), "wait_connected: {waited:?}");
}

/// A reset starts a new session generation, which subscriptions made before
/// it compare against to skip a cancel the new session couldn't place.
#[tokio::test]
async fn reset_channels_starts_new_session_generation() {
    let (_stream, bus) = make_bus();
    assert_eq!(bus.session_generation(), 0);

    bus.reset_channels().await;
    bus.reset_channels().await;

    assert_eq!(bus.session_generation(), 2);
}

// ---- 1104: orders TWS has not created after a 1100 (#1322) ----

const PENDING_ORDERS_MSG: &str = "Pending to create 2 orders: 55, 57";

/// A request-less 1104 reaches the subscription and status streams of each
/// order it names, one copy reaches the order-update stream, and the notice
/// stream gets it. It is
/// a system message, so an in-flight one-shot is not failed.
#[tokio::test]
async fn pending_orders_notice_reaches_named_orders() {
    use crate::messages::ORDER_CREATION_PENDING_CODE;

    let (stream, bus) = make_bus();
    let mut notice_stream = bus.notice_subscribe();
    let mut updates = bus.create_order_update_subscription().await.unwrap();
    let mut one_shot = bus.send_shared_request(OutgoingMessages::RequestIds, vec![]).await.unwrap();
    let mut order_55 = bus.send_order_request(OrderId::from(55), vec![]).await.unwrap();
    let mut order_57 = bus.send_order_request(OrderId::from(57), vec![]).await.unwrap();
    let mut order_60 = bus.send_order_request(OrderId::from(60), vec![]).await.unwrap();
    let mut statuses_57 = bus.create_order_status_subscription(OrderId::from(57)).await.unwrap();

    stream.push_inbound(error_frame(-1, ORDER_CREATION_PENDING_CODE, PENDING_ORDERS_MSG));
    bus.read_and_route_message().await.unwrap();

    for (id, sub) in [(55, &mut order_55), (57, &mut order_57)] {
        match next_routed(sub).await {
            RoutedItem::Notice(notice) => assert_eq!(notice.code, ORDER_CREATION_PENDING_CODE, "order {id}"),
            other => panic!("order {id}: expected RoutedItem::Notice, got {other:?}"),
        }
    }
    assert!(try_next_routed(&mut order_60).await.is_none(), "an order the 1104 doesn't name got it");
    assert!(
        matches!(next_routed(&mut statuses_57).await, RoutedItem::Notice(n) if n.code == ORDER_CREATION_PENDING_CODE),
        "status stream missed the 1104"
    );

    match next_routed(&mut updates).await {
        RoutedItem::Notice(notice) => assert_eq!(notice.pending_order_ids(), Some(vec![55, 57])),
        other => panic!("order-update stream: expected RoutedItem::Notice, got {other:?}"),
    }
    assert!(
        try_next_routed(&mut updates).await.is_none(),
        "order-update stream got more than one copy"
    );

    assert!(one_shot.try_next_routed().is_none(), "1104 must not fail a one-shot shared request");
    let notice = tokio::time::timeout(TICK, notice_stream.next()).await.unwrap().unwrap().expect_notice();
    assert!(notice.is_system_message());
}

/// Code 100 reaches the notice stream only: not order 209, not the
/// order-update stream, and it fails no one-shot. Id 209 is the live case (the
/// wire type of a contract details request); a request-less non-informational
/// frame would otherwise fail the pending one-shots.
#[tokio::test]
async fn message_rate_notice_reaches_the_notice_stream_only() {
    use crate::messages::MESSAGE_RATE_EXCEEDED_CODE;
    const MESSAGE_RATE_MSG: &str = "Max rate of messages per second has been exceeded:max=50 rec=109 (1)";

    for frame_id in [209, crate::transport::routing::UNSPECIFIED_REQUEST_ID] {
        let (stream, bus) = make_bus();
        let mut notice_stream = bus.notice_subscribe();
        let mut updates = bus.create_order_update_subscription().await.unwrap();
        let mut one_shot = bus.send_shared_request(OutgoingMessages::RequestIds, vec![]).await.unwrap();
        let mut order_209 = bus.send_order_request(OrderId::from(209), vec![]).await.unwrap();

        stream.push_inbound(error_frame(frame_id, MESSAGE_RATE_EXCEEDED_CODE, MESSAGE_RATE_MSG));
        bus.read_and_route_message().await.unwrap();

        let notice = tokio::time::timeout(TICK, notice_stream.next()).await.unwrap().unwrap().expect_notice();
        assert_eq!((notice.code, notice.request_id), (MESSAGE_RATE_EXCEEDED_CODE, None), "id {frame_id}");
        assert_eq!(notice.message, MESSAGE_RATE_MSG, "id {frame_id}");
        assert!(try_next_routed(&mut order_209).await.is_none(), "id {frame_id}: order 209 got the frame");
        assert!(
            try_next_routed(&mut updates).await.is_none(),
            "id {frame_id}: order-update stream got the frame"
        );
        assert!(one_shot.try_next_routed().is_none(), "id {frame_id}: code 100 must not fail a one-shot");
    }
}

/// A 1104 whose text names no readable id reaches the notice stream only.
#[tokio::test]
async fn unreadable_pending_orders_notice_is_notice_only() {
    use crate::messages::ORDER_CREATION_PENDING_CODE;

    let (stream, bus) = make_bus();
    let mut notice_stream = bus.notice_subscribe();
    let mut updates = bus.create_order_update_subscription().await.unwrap();
    let mut order_55 = bus.send_order_request(OrderId::from(55), vec![]).await.unwrap();

    stream.push_inbound(error_frame(-1, ORDER_CREATION_PENDING_CODE, "Ordres en attente de création"));
    bus.read_and_route_message().await.unwrap();

    assert!(try_next_routed(&mut order_55).await.is_none(), "order got an unreadable 1104");
    assert!(
        try_next_routed(&mut updates).await.is_none(),
        "order-update stream got an unreadable 1104"
    );
    assert!(
        tokio::time::timeout(TICK, notice_stream.next()).await.unwrap().is_some(),
        "notice stream missed the 1104"
    );
}

/// On the public subscription the 1104 is a notice, not the end: a later
/// rejection on the order's own id (200, as TWS sent for order 57 in the
/// paper probe) still arrives and ends it.
#[tokio::test]
async fn pending_orders_notice_does_not_end_order_subscription() {
    use crate::messages::ORDER_CREATION_PENDING_CODE;

    let (stream, bus, mut subscription) = make_order_subscription(OrderId::from(57)).await;

    stream.push_inbound(error_frame(-1, ORDER_CREATION_PENDING_CODE, PENDING_ORDERS_MSG));
    stream.push_inbound(error_frame(57, 200, "No security definition has been found for the request"));
    bus.read_and_route_message().await.unwrap();
    bus.read_and_route_message().await.unwrap();

    match next_item(&mut subscription).await {
        Some(Ok(SubscriptionItem::Notice(notice))) => assert_eq!(notice.code, ORDER_CREATION_PENDING_CODE),
        other => panic!("expected the 1104 notice, got {other:?}"),
    }
    match next_item(&mut subscription).await {
        Some(Err(Error::Notice(notice))) => assert_eq!(notice.code, 200),
        other => panic!("expected the 200 rejection, got {other:?}"),
    }
}

/// 404 "Order held while securities are located" holds a short sale for a
/// locate and TWS goes on with the order (live: TWS 223, 2026-11-30), so it
/// reaches the order's subscription as a notice and leaves it open: a later
/// frame on the order still arrives.
#[tokio::test]
async fn locate_hold_does_not_end_order_subscription() {
    use crate::messages::ORDER_HELD_FOR_LOCATE_CODE;

    let (stream, bus, mut subscription) = make_order_subscription(OrderId::from(57)).await;

    stream.push_inbound(error_frame(57, ORDER_HELD_FOR_LOCATE_CODE, "Order held while securities are located."));
    // A stand-in later frame, not a recorded sequence (TWS sent `Submitted`):
    // it shows the subscription is still open after the 404.
    stream.push_inbound(error_frame(57, 201, "Order rejected - reason:"));
    bus.read_and_route_message().await.unwrap();
    bus.read_and_route_message().await.unwrap();

    match next_item(&mut subscription).await {
        Some(Ok(SubscriptionItem::Notice(notice))) => assert_eq!(notice.code, ORDER_HELD_FOR_LOCATE_CODE),
        other => panic!("expected the 404 notice, got {other:?}"),
    }
    match next_item(&mut subscription).await {
        Some(Err(Error::Notice(notice))) => assert_eq!(notice.code, 201),
        other => panic!("expected the later 201, got {other:?}"),
    }
}

// ---- 2151: positions info not available yet (#1323) ----

const POSITIONS_UNAVAILABLE_MSG: &str = "Positions info is not available yet.";

fn position_end_frame() -> Vec<u8> {
    binary_proto(crate::messages::IncomingMessages::PositionEnd as i32, &crate::proto::PositionEnd {})
}

/// A request-less 2151 ends a positions subscription still waiting for its
/// `PositionEnd` and reaches a live one as a notice that leaves it open. The
/// notice stream gets it; other shared requests don't.
#[tokio::test]
async fn positions_unavailable_ends_only_pending_positions() {
    use crate::accounts::PositionUpdate;
    use crate::messages::POSITIONS_UNAVAILABLE_CODE;

    let (stream, bus) = make_bus();
    let mut notice_stream = bus.notice_subscribe();
    let mut live = positions_subscription(&bus).await;
    stream.push_inbound(position_end_frame());
    bus.read_and_route_message().await.unwrap();
    assert!(matches!(
        next_item(&mut live).await,
        Some(Ok(SubscriptionItem::Data(PositionUpdate::End)))
    ));

    let mut pending = positions_subscription(&bus).await;
    let mut one_shot = bus.send_shared_request(OutgoingMessages::RequestIds, vec![]).await.unwrap();
    let mut open_orders = bus.send_shared_request(OutgoingMessages::RequestOpenOrders, vec![]).await.unwrap();

    stream.push_inbound(error_frame(-1, POSITIONS_UNAVAILABLE_CODE, POSITIONS_UNAVAILABLE_MSG));
    bus.read_and_route_message().await.unwrap();

    match next_item(&mut pending).await {
        Some(Err(Error::Notice(notice))) => assert_eq!(notice.code, POSITIONS_UNAVAILABLE_CODE),
        other => panic!("pending: expected Err(Notice(2151)), got {other:?}"),
    }
    assert!(next_item(&mut pending).await.is_none(), "pending subscription did not end");

    match next_item(&mut live).await {
        Some(Ok(SubscriptionItem::Notice(notice))) => assert_eq!(notice.code, POSITIONS_UNAVAILABLE_CODE),
        other => panic!("live: expected the 2151 notice, got {other:?}"),
    }
    stream.push_inbound(position_end_frame());
    bus.read_and_route_message().await.unwrap();
    assert!(
        matches!(next_item(&mut live).await, Some(Ok(SubscriptionItem::Data(PositionUpdate::End)))),
        "live subscription did not stay open"
    );

    assert!(try_next_routed(&mut one_shot).await.is_none(), "2151 reached a one-shot");
    assert!(try_next_routed(&mut open_orders).await.is_none(), "2151 reached open orders");
    let notice = tokio::time::timeout(TICK, notice_stream.next()).await.unwrap().unwrap().expect_notice();
    assert_eq!(notice.code, POSITIONS_UNAVAILABLE_CODE);
}

/// A shared request whose session ended while it waited on the rate limiter is refused with
/// `Error::Reconnecting`, as a write tried during the reset is: nothing is written, and its
/// reply is not counted.
#[tokio::test(start_paused = true)]
async fn shared_request_from_an_ended_session_is_refused_unsent() {
    const MARKER: &[u8] = b"shared-request-across-reset";
    let (stream, bus) = make_bus();
    // Burst of 1, then one a second: the first send spends it.
    bus.set_rate_limiter(crate::RateLimiter::per_second(1));
    bus.send_message(b"spends-the-burst".to_vec()).await.unwrap();

    let mut send = std::pin::pin!(bus.send_shared_request(OutgoingMessages::RequestPositions, MARKER.to_vec()));
    tokio::select! {
        biased;
        result = &mut send => panic!("the send should wait on the rate limiter, got {:?}", result.map(|_| ())),
        () = tokio::task::yield_now() => {}
    }
    // Stands in for a reconnect that completed during the wait: connected
    // again, in a new session.
    bus.reset_channels().await;
    let sent = send.await.map(|_| ());

    assert!(matches!(sent, Err(Error::Reconnecting)), "got {sent:?}");
    assert!(sent.is_err_and(|e| e.is_unsent()), "a refusal before the write must read as unsent");
    assert_eq!(count_frames(&stream.captured(), MARKER), 0);
    assert_eq!(bus.shared_channels.unanswered(crate::messages::IncomingMessages::PositionEnd), 0);
}

/// A session-bound write whose session has ended is refused with `Error::Reconnecting`, unsent.
/// Request and order routes use it, so a reset between registering and writing cannot send one
/// into the next session.
#[tokio::test]
async fn write_from_an_ended_session_is_refused_unsent() {
    const MARKER: &[u8] = b"write-across-reset";
    let (stream, bus) = make_bus();
    let session = bus.session_generation();
    bus.reset_channels().await;

    let refused = bus.write_in_session(session, None, MARKER).await;

    assert!(matches!(refused, Err(Error::Reconnecting)), "got {refused:?}");
    assert!(refused.is_err_and(|e| e.is_unsent()), "a refusal before the write must read as unsent");
    assert_eq!(count_frames(&stream.captured(), MARKER), 0);
}

// ---- cancel_order ends at the cancel's outcome ----

/// Each cancel sequence TWS sends, through the production dispatcher: the
/// subscription yields its frames up to the outcome, then ends, or stays open
/// while the cancel is unanswered.
#[tokio::test]
async fn cancel_order_subscription_ends_at_the_outcome() {
    use crate::common::test_utils::cancel_outcomes::{cancel_frame_bytes, cancel_outcome_cases, is_frame};
    use crate::orders::CancelOrder;

    for case in cancel_outcome_cases() {
        let label = case.label;
        let (stream, bus) = make_bus();
        let order_id = OrderId::from(7);
        let internal = bus.send_order_request(order_id, vec![]).await.unwrap();
        let mut sub: Subscription<CancelOrder> =
            Subscription::new_from_internal(internal, bus.clone(), None, Some(order_id.value()), DecoderContext::default());

        for frame in &case.frames {
            stream.push_inbound(cancel_frame_bytes(CLIENT_ID, order_id.value(), frame));
            bus.read_and_route_message().await.unwrap();
        }
        for i in 0..case.yielded {
            match next_item(&mut sub).await {
                Some(Ok(item)) if is_frame(&item, &case.frames[i]) => {}
                other => panic!("{label}: item {i}: got {other:?}"),
            }
        }
        if case.ends {
            assert!(next_item(&mut sub).await.is_none(), "{label}: expected the stream to end");
        } else {
            assert!(
                tokio::time::timeout(TICK, sub.next()).await.is_err(),
                "{label}: expected the stream to stay open"
            );
        }
    }
}

/// A modify refused (388) after the cancel that follows it was written: the
/// cancel's route is the newest, so it takes the error, but the error answers
/// the modify. The `cancel_order` subscription yields it as a notice and reads
/// on to its outcome; the earlier subscriptions get the same frames (#1422).
#[tokio::test]
async fn cancel_order_reads_past_an_earlier_modify_refusal() {
    use crate::messages::ORDER_CANCELLED_CODE;
    use crate::orders::CancelOrder;

    let (stream, bus) = make_bus();
    let order_id = OrderId::from(7);
    let mut place = bus.send_order_request(order_id, vec![]).await.unwrap();
    let mut modify = bus.send_order_request(order_id, vec![]).await.unwrap();
    let internal = bus.send_order_request(order_id, vec![]).await.unwrap();
    let mut cancel: Subscription<CancelOrder> =
        Subscription::new_from_internal(internal, bus.clone(), None, Some(order_id.value()), DecoderContext::default());

    stream.push_inbound(error_frame(7, 388, "Order size 50 is smaller than the minimum required size of 100."));
    stream.push_inbound(order_status_frame(CLIENT_ID, 7, OrderStatusKind::Cancelled));
    stream.push_inbound(error_frame(7, ORDER_CANCELLED_CODE, "Order Canceled - reason:"));
    for _ in 0..3 {
        bus.read_and_route_message().await.unwrap();
    }

    assert!(matches!(next_item(&mut cancel).await, Some(Ok(SubscriptionItem::Notice(n))) if n.code == 388));
    assert!(matches!(
        next_item(&mut cancel).await,
        Some(Ok(SubscriptionItem::Data(CancelOrder::OrderStatus(s)))) if s.status == OrderStatusKind::Cancelled
    ));
    assert!(matches!(next_item(&mut cancel).await, Some(Ok(SubscriptionItem::Notice(n))) if n.code == ORDER_CANCELLED_CODE));
    assert!(next_item(&mut cancel).await.is_none(), "the 202 ends the cancel");

    for (label, sub) in [("place", &mut place), ("modify", &mut modify)] {
        assert_eq!(routed_labels(sub), ["notice 388", "OrderStatus", "notice 202"], "{label}");
    }
}

/// The link state follows the transport: a dropped connection clears the
/// farms and counts the session (the same count as `session_generation`), and
/// the reconnect's socket opens before its handshake, so a 2110 and a farm
/// notice in that handshake land in the new session.
#[tokio::test]
async fn link_state_follows_a_reconnect_and_its_handshake() {
    use crate::notices::{ConnectivityStatus, DataFarm, DataFarmKind, TwsLink};

    let (stream, bus) = make_bus();
    let mut notices = bus.connection.notice_broadcaster.subscribe();

    stream.push_inbound(helpers::error_frame(-1, 2104, "Market data farm connection is OK:usfarm"));
    stream.push_inbound(b"xx".to_vec());
    let mut handshake = handshake_frames(server_versions::PROTOBUF_REST_MESSAGES_3, "EST", 5000);
    handshake.insert(
        1,
        helpers::error_frame(
            -1,
            2110,
            "Connectivity between Trader Workstation and server is broken. It will be restored automatically.",
        ),
    );
    handshake.insert(2, helpers::error_frame(-1, 2106, "HMDS data farm connection is OK:ushmds"));
    for frame in handshake {
        stream.push_inbound(frame);
    }

    bus.clone().process_messages().expect("process_messages");

    loop {
        let event = tokio::time::timeout(Duration::from_secs(2), notices.recv())
            .await
            .expect("no reconnect gap on the notice stream")
            .expect("notice stream closed");
        if event == NoticeEvent::Gap(Gap::Reconnected) {
            break;
        }
    }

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
}

#[tokio::test]
async fn recovery_requests_refuse_replacement_socket() {
    let (stream, bus) = make_bus();
    let client = crate::Client::stubbed(bus.clone(), server_versions::PROTOBUF_REST_MESSAGES_3);
    let expected = client.restored_outages().socket;
    let requests = client.on_socket(expected);

    reconnect_for_recovery(&stream, &bus).await;
    let before = stream.captured();
    let results = [
        requests.open_orders().await.map(|_| ()),
        requests.all_open_orders().await.map(|_| ()),
        requests.completed_orders(crate::orders::ApiOnly::No).await.map(|_| ()),
        requests.executions(crate::orders::ExecutionFilter::default()).await.map(|_| ()),
    ];

    let current = client.restored_outages().socket;
    assert_eq!(before, stream.captured(), "recovery request reached the replacement socket");
    for result in results {
        assert_socket_replaced(result, expected, current);
    }
    let current = client.on_socket(current);
    assert!(matches!(current.open_orders().await, Err(Error::TwsLinkLost)));
    assert_eq!(before, stream.captured());
}

#[tokio::test]
async fn recovery_requests_match_plain_wire_bytes() {
    use crate::orders::{ApiOnly, ExecutionFilter};

    let (plain_stream, plain_bus) = make_bus();
    let plain = crate::Client::stubbed(plain_bus, server_versions::PROTOBUF_REST_MESSAGES_3);
    let (scoped_stream, scoped_bus) = make_bus();
    let scoped = crate::Client::stubbed(scoped_bus, server_versions::PROTOBUF_REST_MESSAGES_3);
    let scoped = scoped.on_socket(scoped.restored_outages().socket);
    let filter = ExecutionFilter {
        client_id: Some(CLIENT_ID),
        ..ExecutionFilter::default()
    };

    let _open = plain.open_orders().await.unwrap();
    let _all = plain.all_open_orders().await.unwrap();
    let _completed = plain.completed_orders(ApiOnly::Yes).await.unwrap();
    let _executions = plain.executions(filter.clone()).await.unwrap();
    let _open = scoped.open_orders().await.unwrap();
    let _all = scoped.all_open_orders().await.unwrap();
    let _completed = scoped.completed_orders(ApiOnly::Yes).await.unwrap();
    let _executions = scoped.executions(filter).await.unwrap();

    assert_eq!(&plain_stream.captured()[..8], &[0, 0, 0, 4, 0, 0, 0, 205]);
    assert_eq!(plain_stream.captured(), scoped_stream.captured());
}

#[tokio::test(start_paused = true)]
async fn recovery_execution_refuses_socket_replaced_while_throttled() {
    let (stream, bus) = make_bus();
    let client = crate::Client::stubbed(bus.clone(), server_versions::PROTOBUF_REST_MESSAGES_3);
    let expected = client.restored_outages().socket;
    let requests = client.on_socket(expected);
    bus.set_rate_limiter(crate::RateLimiter::per_second(1));
    bus.send_message(b"spends-the-burst".to_vec()).await.unwrap();

    let mut send = std::pin::pin!(requests.executions(crate::orders::ExecutionFilter::default()));
    tokio::select! {
        biased;
        result = &mut send => panic!("expected a send waiting on the rate limiter, got {:?}", result.map(|_| ())),
        () = tokio::task::yield_now() => {}
    }
    reconnect_for_recovery(&stream, &bus).await;
    let before = stream.captured();
    let result = send.await.map(|_| ());

    assert_eq!(before, stream.captured(), "queued execution request reached the replacement socket");
    assert_socket_replaced(result, expected, client.restored_outages().socket);
}

/// A shared request reads its session before the throttle, so the reset behind the replaced
/// socket also fails the session compare; the socket check runs first.
#[tokio::test(start_paused = true)]
async fn recovery_open_orders_refuses_socket_replaced_while_throttled() {
    let (stream, bus) = make_bus();
    let client = crate::Client::stubbed(bus.clone(), server_versions::PROTOBUF_REST_MESSAGES_3);
    let expected = client.restored_outages().socket;
    let requests = client.on_socket(expected);
    bus.set_rate_limiter(crate::RateLimiter::per_second(1));
    bus.send_message(b"spends-the-burst".to_vec()).await.unwrap();

    let mut send = std::pin::pin!(requests.open_orders());
    tokio::select! {
        biased;
        result = &mut send => panic!("expected a send waiting on the rate limiter, got {:?}", result.map(|_| ())),
        () = tokio::task::yield_now() => {}
    }
    reconnect_for_recovery(&stream, &bus).await;
    let before = stream.captured();
    let result = send.await.map(|_| ());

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

async fn reconnect_for_recovery(stream: &MemoryStream, bus: &Arc<AsyncTcpMessageBus<MemoryStream>>) {
    let mut notices = bus.notice_subscribe();
    stream.push_inbound(b"xx".to_vec());
    let mut handshake = handshake_frames(server_versions::PROTOBUF_REST_MESSAGES_3, "EST", 5000);
    handshake.insert(1, error_frame(-1, 2110, "Connectivity between TWS and IB is broken."));
    for frame in handshake {
        stream.push_inbound(frame);
    }
    bus.clone().process_messages().unwrap();
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if notices.next().await.expect("notice stream closed") == NoticeEvent::Gap(Gap::Reconnected) {
                break;
            }
        }
    })
    .await
    .expect("no reconnect gap");
}
