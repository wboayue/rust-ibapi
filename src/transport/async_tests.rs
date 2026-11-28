//! Async transport routing tests.
//!
//! Mirror of `transport/sync/tests.rs` routing tests on the async stack.
//! `MemoryStream` lets tests push response frames freely and drive
//! `bus.read_and_route_message()` directly. Frames use the
//! binary-text-payload framing that `parse_raw_message` expects post-floor-213:
//! `[4-byte BE msg_id][NUL-delimited remaining fields]`, produced by `body()`.

use crate::client::handshake_state::{HandshakeState, ServerVersion};
use crate::common::test_utils::helpers::order_status_frame;
use crate::orders::OrderStatusKind;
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

    let mut executions = bus.send_executions_request(RequestId::nth(2), vec![]).await.unwrap();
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

    // Mapped by order id, and by request id where no order channel matches.
    stream.push_inbound(execution_data_frame(CLIENT_ID, 0, 7, "exec-order"));
    stream.push_inbound(execution_data_frame(CLIENT_ID, RequestId::nth(99).raw(), 0, "exec-request"));
    bus.read_and_route_message().await.unwrap();
    bus.read_and_route_message().await.unwrap();
    for (name, sub) in [("order", &mut order), ("executions", &mut executions)] {
        let message = next_message(sub).await;
        assert_eq!(message.message_type(), crate::messages::IncomingMessages::ExecutionData, "{name}");
    }
    assert_eq!(bus.executions.len(), 2, "both executions mapped");

    bus.clone().process_messages().expect("process_messages");
    bus.request_shutdown_sync();

    for (name, sub) in [("order", &mut order), ("executions", &mut executions)] {
        let drained = tokio::time::timeout(Duration::from_millis(500), async { while sub.next().await.is_some() {} }).await;
        assert!(drained.is_ok(), "{name} subscription with an execution did not end");
    }
    assert!(bus.executions.is_empty());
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
    assert!(matches!(item, SubscriptionItem::Data(PositionUpdate::PositionEnd)), "got: {item:?}");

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

fn account(name: &str) -> crate::accounts::types::AccountId {
    crate::accounts::types::AccountId(name.to_string())
}

// The request bytes name the account so each account's writes can be counted.
fn account_updates_request(name: &str) -> Vec<u8> {
    format!("account-updates {name}").into_bytes()
}

fn account_updates_unsubscribe(name: &str) -> Vec<u8> {
    format!("account-updates off {name}").into_bytes()
}

async fn account_updates_subscription(bus: &Arc<AsyncTcpMessageBus<MemoryStream>>, name: &str) -> Result<AccountUpdatesSubscription, Error> {
    let (admission, _caller) = AccountAdmission::new();
    let internal = bus
        .send_account_updates_request(
            &account(name),
            account_updates_request(name),
            account_updates_unsubscribe(name),
            &admission,
        )
        .await?;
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

async fn account_updates_slot(bus: &AsyncTcpMessageBus<MemoryStream>) -> Option<crate::accounts::types::AccountId> {
    bus.shared_channels.account_updates().await
}

/// The same account again shares the one TWS stream, and only the last
/// cancel frees the slot. TWS answers a repeated subscribe with nothing, so
/// the second goes out as unsubscribe then subscribe, which TWS answers with
/// the full dump.
#[tokio::test]
async fn account_updates_same_account_shares() {
    let (stream, bus) = make_bus();
    let cancel = account_updates_cancel();

    let first = account_updates_subscription(&bus, "DU1").await.unwrap();
    let second = account_updates_subscription(&bus, "DU1").await.unwrap();
    let (on, off) = (account_updates_request("DU1"), account_updates_unsubscribe("DU1"));
    assert_eq!(frame_payloads(&stream.captured()), [&on[..], &off[..], &on[..]]);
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

/// The dump TWS sends after the second subscription's resubscribe reaches
/// both subscriptions, so the second caller gets the initial values and the
/// end marker too. A second subscription made before the first dump ends
/// passes over that dump and reads its own whole one, not the first one's
/// tail.
#[tokio::test]
async fn account_updates_second_subscription_reads_the_dump() {
    use crate::transport::tests::{account_update_dump, account_update_value};

    let (stream, bus) = make_bus();
    let mut first = account_updates_subscription(&bus, "DU1").await.unwrap();
    let mut second = account_updates_subscription(&bus, "DU1").await.unwrap();
    // TWS answers the first subscribe and the second's resubscribe with a
    // dump each, in the order sent; the second request went out before the
    // first dump arrived.
    for frame in account_update_dump("100000").into_iter().chain(account_update_dump("100001")) {
        stream.push_inbound(frame);
        bus.read_and_route_message().await.unwrap();
    }

    let mut reads = Vec::new();
    for (subscription, count) in [(&mut first, 4), (&mut second, 2)] {
        let mut read = Vec::new();
        for _ in 0..count {
            read.push(account_update_value(next_item(subscription).await.expect("dump cut short").unwrap()));
        }
        reads.push(read);
    }
    assert_eq!(reads[0], [Some("100000".to_string()), None, Some("100001".to_string()), None]);
    assert_eq!(reads[1], [Some("100001".to_string()), None]);
}

#[tokio::test]
async fn account_updates_last_cancel_refuses_until_every_abandoned_end() {
    use crate::transport::tests::{account_update_dump, account_update_value};
    use futures::FutureExt;

    let (stream, bus) = make_bus();
    let first = account_updates_subscription(&bus, "DU1").await.unwrap();
    let second = account_updates_subscription(&bus, "DU1").await.unwrap();
    first.cancel().await;
    second.cancel().await;
    drop((first, second));

    let refused = account_updates_subscription(&bus, "DU1").await;
    assert!(matches!(refused, Err(Error::AlreadySubscribed)));
    for frame in account_update_dump("100000") {
        stream.push_inbound(frame);
        bus.read_and_route_message().await.unwrap();
    }
    let refused = account_updates_subscription(&bus, "DU2").await;
    assert!(matches!(refused, Err(Error::AlreadySubscribed)));
    assert_eq!(count_frames(&stream.captured(), &account_updates_request("DU1")), 2);
    assert_eq!(count_frames(&stream.captured(), &account_updates_request("DU2")), 0);

    for frame in account_update_dump("100001")
        .into_iter()
        .chain([error_frame(-1, 2100, "API client has been unsubscribed from account data.")])
    {
        stream.push_inbound(frame);
        bus.read_and_route_message().await.unwrap();
    }

    let mut replacement = account_updates_subscription(&bus, "DU1").await.unwrap();
    for frame in account_update_dump("100002") {
        stream.push_inbound(frame);
        bus.read_and_route_message().await.unwrap();
    }

    assert_eq!(count_frames(&stream.captured(), &account_updates_cancel()), 1);
    assert_eq!(count_frames(&stream.captured(), &account_updates_request("DU1")), 3);
    let reply: Vec<_> = std::iter::from_fn(|| replacement.next().now_or_never().flatten())
        .map(|item| account_update_value(item.unwrap()))
        .collect();
    assert_eq!(reply, [Some("100002".to_string()), None]);
}

#[tokio::test]
async fn account_updates_abandoned_reply_without_end_is_cleared_by_reset() {
    use crate::transport::tests::{account_update_dump, account_update_value};
    use futures::FutureExt;

    let (stream, bus) = make_bus();
    let original = account_updates_subscription(&bus, "DU1").await.unwrap();
    original.cancel().await;
    drop(original);

    let refused = account_updates_subscription(&bus, "DU1").await;
    assert!(matches!(refused, Err(Error::AlreadySubscribed)));
    assert_eq!(count_frames(&stream.captured(), &account_updates_request("DU1")), 1);

    bus.reset_channels().await;
    let mut replacement = account_updates_subscription(&bus, "DU1").await.unwrap();
    for frame in account_update_dump("100001") {
        stream.push_inbound(frame);
        bus.read_and_route_message().await.unwrap();
    }

    assert_eq!(count_frames(&stream.captured(), &account_updates_request("DU1")), 2);
    let reply: Vec<_> = std::iter::from_fn(|| replacement.next().now_or_never().flatten())
        .map(|item| account_update_value(item.unwrap()))
        .collect();
    assert_eq!(reply, [Some("100001".to_string()), None]);
}

#[tokio::test]
async fn account_updates_reopen_during_last_cancel_refuses_abandoned_reply() {
    use futures::FutureExt;

    let (stream, bus) = make_bus();
    let (admission, _caller) = AccountAdmission::new();
    let original = bus
        .send_account_updates_request(
            &account("DU1"),
            account_updates_request("DU1"),
            account_updates_unsubscribe("DU1"),
            &admission,
        )
        .await
        .unwrap();
    let ticket = original.shared_ticket().expect("account updates use the shared channel");
    let (finish_close, can_close) = tokio::sync::oneshot::channel();
    let mut cancel = std::pin::pin!(bus.shared_channels.unsubscribe(ticket, || async {
        can_close.await.unwrap();
        Ok(())
    }));
    assert!(cancel.as_mut().now_or_never().is_none());
    let mut reopen = std::pin::pin!(account_updates_subscription(&bus, "DU1"));
    assert!(reopen.as_mut().now_or_never().is_none());

    finish_close.send(()).unwrap();
    cancel.await.unwrap();

    assert!(matches!(reopen.await, Err(Error::AlreadySubscribed)));
    assert_eq!(count_frames(&stream.captured(), &account_updates_request("DU1")), 1);
}

#[tokio::test]
async fn account_updates_clone_before_old_end_skips_the_old_dump() {
    assert_account_updates_clone_reply(false).await;
}

#[tokio::test]
async fn account_updates_clone_after_old_end_reads_its_dump() {
    assert_account_updates_clone_reply(true).await;
}

async fn assert_account_updates_clone_reply(old_end_dispatched: bool) {
    use crate::transport::tests::{account_update_dump, account_update_value};
    use futures::FutureExt;

    let (stream, bus) = make_bus();
    let _first = account_updates_subscription(&bus, "DU1").await.unwrap();
    let mut second = account_updates_subscription(&bus, "DU1").await.unwrap();
    let old_dump = account_update_dump("100000");
    let queued = if old_end_dispatched { old_dump.len() } else { 0 };
    for frame in &old_dump[..queued] {
        stream.push_inbound(frame.clone());
        bus.read_and_route_message().await.unwrap();
    }
    let mut clone = second.clone();
    for frame in old_dump.into_iter().skip(queued).chain(account_update_dump("100001")) {
        stream.push_inbound(frame);
        bus.read_and_route_message().await.unwrap();
    }

    for subscriber in [&mut second, &mut clone] {
        let reply: Vec<_> = std::iter::from_fn(|| subscriber.next().now_or_never().flatten())
            .map(|item| account_update_value(item.unwrap()))
            .collect();
        assert_eq!(reply, [Some("100001".to_string()), None]);
    }
}

#[tokio::test]
async fn account_updates_reset_retires_receivers_without_reply_skip() {
    assert_account_updates_reset_retires_receivers(false).await;
}

#[tokio::test]
async fn account_updates_reset_retires_receivers_with_reply_skip() {
    assert_account_updates_reset_retires_receivers(true).await;
}

async fn assert_account_updates_reset_retires_receivers(skip_pending: bool) {
    use crate::transport::tests::{account_update_dump, account_update_value};
    use futures::FutureExt;

    let (stream, bus) = make_bus();
    let first = account_updates_subscription(&bus, "DU1").await.unwrap();
    let mut old = if skip_pending {
        account_updates_subscription(&bus, "DU1").await.unwrap()
    } else {
        first.clone()
    };
    let mut cloned_before_reset = old.clone();

    bus.reset_channels().await;
    let mut cloned_after_reset = old.clone();
    let mut fresh = account_updates_subscription(&bus, "DU1").await.unwrap();
    for frame in account_update_dump("200000") {
        stream.push_inbound(frame);
        bus.read_and_route_message().await.unwrap();
    }

    for old_receiver in [&mut old, &mut cloned_before_reset, &mut cloned_after_reset] {
        assert!(matches!(old_receiver.next().now_or_never(), Some(Some(Err(Error::ConnectionReset)))));
        assert!(matches!(old_receiver.next().now_or_never(), Some(None)));
    }
    let reply: Vec<_> = std::iter::from_fn(|| fresh.next().now_or_never().flatten())
        .map(|item| account_update_value(item.unwrap()))
        .collect();
    assert_eq!(reply, [Some("200000".to_string()), None]);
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

#[tokio::test]
async fn dropped_account_cancel_keeps_its_abandoned_end_counted() {
    use futures::FutureExt;

    let writer = StagedFrameWriter::default();
    let bus = staged_writer_bus(&writer).await;
    let client = crate::Client::stubbed(bus.clone(), server_versions::PROTOBUF_REST_MESSAGES_3);
    let original = client.account_updates("DU1").await.unwrap();
    let mut clone = original.clone();
    writer.state.lock().unwrap().hold_flush = true;
    {
        let mut cancel = std::pin::pin!(original.cancel());
        assert!(cancel.as_mut().now_or_never().is_none());
        tokio::time::timeout(TICK, writer.flushing.notified()).await.unwrap();
    }
    assert!(matches!(clone.next().now_or_never(), Some(Some(Err(Error::Cancelled)))));
    assert!(matches!(clone.next().now_or_never(), Some(None)));
    writer.state.lock().unwrap().hold_flush = false;
    writer.resume.wake();

    let refused = tokio::time::timeout(TICK, client.account_updates("DU1")).await.unwrap();
    assert!(matches!(refused, Err(Error::AlreadySubscribed)));
    assert_eq!(writer.state.lock().unwrap().flushed, 2);
    assert_eq!(bus.shared_channels.unanswered(IncomingMessages::AccountDownloadEnd), 1);
    drop((original, clone));

    let end = crate::testdata::builders::accounts::account_download_end().encode_proto();
    let end = helpers::proto_response(IncomingMessages::AccountDownloadEnd, end);
    bus.shared_channels.send_message(IncomingMessages::AccountDownloadEnd, &end);
    let _replacement = client.account_updates("DU1").await.unwrap();
    let state = writer.state.lock().unwrap();
    let frames = frame_payloads(&state.accepted);
    assert_eq!(frames.len(), 3);
    assert_eq!(frames[1], account_updates_cancel());
}

#[tokio::test(start_paused = true)]
async fn account_updates_paces_actual_frames_and_completes_abandoned_replay() {
    let writer = StagedFrameWriter::default();
    let bus = staged_writer_bus(&writer).await;
    let limiter = crate::RateLimiter::per_second(1);
    bus.set_rate_limiter(limiter.clone());
    let client = Arc::new(crate::Client::stubbed(bus.clone(), server_versions::PROTOBUF_REST_MESSAGES_3));
    let first = client.account_updates("DU1").await.unwrap();
    {
        let state = writer.state.lock().unwrap();
        assert_eq!(state.send_times.len(), 1);
        assert_eq!(limiter.reserved_until(), Some((state.send_times[0] + Duration::from_secs(1)).into_std()));
    }

    let replacement = tokio::spawn({
        let client = client.clone();
        async move { client.account_updates("DU1").await }
    });
    wait_for_staged_writes(&writer, 2).await;
    replacement.abort();
    assert!(matches!(replacement.await, Err(e) if e.is_cancelled()));
    wait_for_staged_writes(&writer, 3).await;

    let state = writer.state.lock().unwrap();
    let frames = frame_payloads(&state.accepted);
    assert_eq!(frames.len(), 3);
    assert_eq!(frames[0], frames[2]);
    let body = <crate::proto::AccountDataRequest as prost::Message>::decode(&frames[1][4..]).unwrap();
    assert_eq!(body.subscribe, None);
    assert_eq!(body.acct_code.as_deref(), Some("DU1"));
    assert!(state.send_times[1] - state.send_times[0] >= Duration::from_secs(1));
    assert!(state.send_times[2] - state.send_times[1] >= Duration::from_secs(1));
    drop(state);
    drop(first);
}

#[tokio::test]
async fn account_updates_dropped_before_first_poll_or_admission_sends_nothing() {
    use futures::FutureExt;

    let writer = StagedFrameWriter::default();
    let bus = staged_writer_bus(&writer).await;
    let client = crate::Client::stubbed(bus.clone(), server_versions::PROTOBUF_REST_MESSAGES_3);
    drop(client.account_updates("DU1"));

    let gate = bus.shared_channels.counts_for(OutgoingMessages::RequestAccountData).lock().await;
    {
        let mut abandoned = std::pin::pin!(client.account_updates("DU1"));
        assert!(abandoned.as_mut().now_or_never().is_none());
        tokio::task::yield_now().await;
    }
    drop(gate);
    let _fresh = client.account_updates("DU1").await.unwrap();
    let state = writer.state.lock().unwrap();
    assert_eq!(state.send_times.len(), 1);
}

#[tokio::test]
async fn account_updates_dropped_while_first_byte_is_pending_sends_nothing() {
    use futures::FutureExt;

    let writer = StagedFrameWriter::default();
    writer.state.lock().unwrap().remaining = Some(0);
    let bus = staged_writer_bus(&writer).await;
    let client = crate::Client::stubbed(bus.clone(), server_versions::PROTOBUF_REST_MESSAGES_3);
    {
        let mut abandoned = std::pin::pin!(client.account_updates("DU1"));
        assert!(abandoned.as_mut().now_or_never().is_none());
        tokio::time::timeout(TICK, writer.write_pending.notified()).await.unwrap();
    }
    writer.state.lock().unwrap().remaining = None;
    writer.resume.wake();
    let _fresh = client.account_updates("DU1").await.unwrap();
    let state = writer.state.lock().unwrap();
    assert_eq!(state.send_times.len(), 1);
    assert_eq!(bus.shared_channels.unanswered(IncomingMessages::AccountDownloadEnd), 1);
}

#[tokio::test(start_paused = true)]
async fn positions_cancel_during_account_pacing_does_not_wait_for_the_clock() {
    use futures::FutureExt;

    let (stream, bus) = make_bus();
    let client = crate::Client::stubbed(bus.clone(), server_versions::PROTOBUF_REST_MESSAGES_3);
    let positions = client.positions().await.unwrap();
    let limiter = crate::RateLimiter::per_second(1);
    bus.set_rate_limiter(limiter.clone());
    let now = tokio::time::Instant::now();
    assert_eq!(limiter.reserve(now.into_std(), false), Duration::ZERO);
    let mut account = std::pin::pin!(client.account_updates("DU1"));
    assert!(account.as_mut().now_or_never().is_none());
    for _ in 0..10 {
        if limiter.reserved_until() == Some((now + Duration::from_secs(2)).into_std()) {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert_eq!(limiter.reserved_until(), Some((now + Duration::from_secs(2)).into_std()));
    // A blocked cancel reaches this deadline, which requires advancing time.
    tokio::time::timeout(Duration::from_millis(10), positions.cancel()).await.unwrap();
    assert_eq!(tokio::time::Instant::now(), now);
    assert_eq!(count_frames(&stream.captured(), &positions_cancel()), 1);
}

#[tokio::test(start_paused = true)]
async fn account_updates_delayed_writer_preserves_two_per_second_slots() {
    let writer = StagedFrameWriter::default();
    writer.state.lock().unwrap().remaining = Some(0);
    let bus = staged_writer_bus(&writer).await;
    bus.set_rate_limiter(crate::RateLimiter::per_second(2));
    let client = Arc::new(crate::Client::stubbed(bus.clone(), server_versions::PROTOBUF_REST_MESSAGES_3));
    let first = tokio::spawn({
        let client = client.clone();
        async move { client.account_updates("DU1").await.unwrap() }
    });
    writer.write_pending.notified().await;
    tokio::time::advance(Duration::from_secs(2)).await;
    writer.state.lock().unwrap().remaining = None;
    writer.resume.wake();
    let _first = first.await.unwrap();
    let _second = client.account_updates("DU1").await.unwrap();
    let _third = client.account_updates("DU1").await.unwrap();

    let times = &writer.state.lock().unwrap().send_times;
    assert_eq!(times.len(), 5);
    for (index, time) in times.iter().enumerate() {
        assert_eq!(*time - times[0], Duration::from_millis(500 * index as u64));
    }
}

async fn wait_for_staged_writes(writer: &StagedFrameWriter, count: usize) {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if writer.state.lock().unwrap().send_times.len() >= count {
                break;
            }
            writer.wrote.notified().await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn account_updates_lag_before_skipped_end_is_terminal() {
    use crate::transport::tests::{account_update_dump, account_update_value};
    use futures::FutureExt;

    let stream = MemoryStream::default();
    let connection = AsyncConnection::stubbed(stream.clone(), CLIENT_ID);
    connection.set_server_version_for_test(server_versions::PROTOBUF_REST_MESSAGES_3);
    let bus = Arc::new(AsyncTcpMessageBus::with_channel_capacity(connection, 2));
    let _old = account_updates_subscription(&bus, "DU1").await.unwrap();
    bus.reset_channels().await;

    let mut first = account_updates_subscription(&bus, "DU1").await.unwrap();
    let mut second = account_updates_subscription(&bus, "DU1").await.unwrap();
    let mut clone = second.clone();
    let [_, first_end] = account_update_dump("100000");
    // The two-slot channel evicts the older End but retains the newer dump.
    for frame in std::iter::once(first_end).chain(account_update_dump("200000")) {
        stream.push_inbound(frame);
        bus.read_and_route_message().await.unwrap();
    }

    for subscriber in [&mut second, &mut clone] {
        assert!(matches!(
            subscriber.next().now_or_never(),
            Some(Some(Err(Error::Gap(Gap::Lagged { skipped: 1 }))))
        ));
        assert!(matches!(subscriber.next().now_or_never(), Some(None)));
    }

    assert!(matches!(
        first.next().now_or_never(),
        Some(Some(Ok(SubscriptionItem::Gap(Gap::Lagged { skipped: 1 }))))
    ));
    let reply: Vec<_> = std::iter::from_fn(|| first.next().now_or_never().flatten())
        .map(|item| account_update_value(item.unwrap()))
        .collect();
    assert_eq!(reply, [Some("200000".to_string()), None]);
}

#[tokio::test]
async fn account_updates_reset_retires_receivers_during_pending_write() {
    use crate::transport::tests::{account_update_dump, account_update_value};
    use futures::FutureExt;

    let (stream, bus) = make_bus();
    let mut original = account_updates_subscription(&bus, "DU1").await.unwrap();
    let (finish_write, can_finish) = tokio::sync::oneshot::channel();
    let account = account("DU1");
    let started = AtomicBool::new(false);
    let mut pending =
        std::pin::pin!(bus
            .shared_channels
            .subscribe(OutgoingMessages::RequestAccountData, Some(&account), None, &started, |_| async {
                can_finish.await.unwrap();
                Ok(())
            }));
    assert!(pending.as_mut().now_or_never().is_none());

    let mut reset = std::pin::pin!(bus.reset_channels());
    assert!(reset.as_mut().now_or_never().is_none());
    let mut clone = original.clone();
    for subscriber in [&mut original, &mut clone] {
        assert!(matches!(subscriber.next().now_or_never(), Some(Some(Err(Error::ConnectionReset)))));
        assert!(matches!(subscriber.next().now_or_never(), Some(None)));
    }

    finish_write.send(()).unwrap();
    assert!(matches!(pending.await, Err(Error::ConnectionReset)));
    reset.await;

    let mut fresh = account_updates_subscription(&bus, "DU1").await.unwrap();
    for frame in account_update_dump("200000") {
        stream.push_inbound(frame);
        bus.read_and_route_message().await.unwrap();
    }
    let reply: Vec<_> = std::iter::from_fn(|| fresh.next().now_or_never().flatten())
        .map(|item| account_update_value(item.unwrap()))
        .collect();
    assert_eq!(reply, [Some("200000".to_string()), None]);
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
        matches!(&refused, Err(Error::AccountUpdatesInUse { active, requested }) if *active == account("DU1") && *requested == account("DU2")),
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
    let [_, end] = crate::transport::tests::account_update_dump("100000");
    stream.push_inbound(end);
    bus.read_and_route_message().await.unwrap();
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
            assert_eq!(greeks.field, TickType::DelayedModelOption);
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
// dispatches by `order_routing_strategy(message_type)`; each strategy has a
// different fallback order (order_id → request_id, by execution_id, shared-only).

#[tokio::test]
async fn execution_data_routes_to_order_channel() {
    let (stream, bus) = make_bus();
    let mut sub = bus.send_order_request(OrderId::from(7), vec![]).await.unwrap();

    stream.push_inbound(execution_data_frame(CLIENT_ID, RequestId::nth(99).raw(), 7, "exec-1"));
    bus.read_and_route_message().await.unwrap();

    let msg = next_message(&mut sub).await;
    assert_eq!(msg.order_id(), Some(7));
}

#[tokio::test]
async fn execution_data_falls_back_to_request_channel() {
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
async fn execution_data_end_routes_to_order_channel() {
    let (stream, bus) = make_bus();
    let mut sub = bus.send_order_request(OrderId::from(7), vec![]).await.unwrap();

    stream.push_inbound(binary_proto(
        crate::messages::IncomingMessages::ExecutionDataEnd as i32,
        &crate::proto::ExecutionDetailsEnd { req_id: Some(7) },
    ));
    bus.read_and_route_message().await.unwrap();

    next_message(&mut sub).await;
}

/// ExecutionDataEnd's `req_id` doubles as the order_id key for the router; a
/// request-range id misses the order channel and falls back to the request
/// channel.
#[tokio::test]
async fn execution_data_end_falls_back_to_request_channel() {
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

    stream.push_inbound(execution_data_frame(CLIENT_ID, RequestId::nth(99).raw(), 7, "exec-abc"));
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
    assert_eq!(bus.executions.len(), 2, "both executions mapped");

    drop(order);
    drain_cleanup_signals(&bus).await;
    assert!(!bus.executions.contains(&"exec-order".to_string()), "order alias leaked");
    assert!(bus.executions.contains(&"exec-request".to_string()), "live request alias pruned");

    drop(executions);
    drain_cleanup_signals(&bus).await;
    assert!(bus.executions.is_empty(), "request alias leaked");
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
    let is_live = || bus.requests.with_route(&request_id, |route| route.lease.is_live());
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
async fn reconnect_refreshes_handshake_state() {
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
    bus.set_handshake_state(HandshakeState {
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
        NoticeEvent::DroppedFrame(crate::subscriptions::DroppedFrame::UnknownType {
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

/// Writes fail, reads delegate to a `MemoryStream`. Stands in for a write
/// refused after the registration went in: the session went down between the
/// registering call's first state check and its write.
#[derive(Clone, Debug, Default)]
struct FailingWriteStream(MemoryStream);

#[async_trait::async_trait]
impl AsyncIo for FailingWriteStream {
    async fn read_message(&self) -> Result<Vec<u8>, Error> {
        self.0.read_message().await
    }

    async fn write_all(&self, _buf: &[u8]) -> Result<(), Error> {
        Err(Error::ConnectionReset)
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
    let connection = AsyncConnection::stubbed(FailingWriteStream::default(), 28);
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

    let drain = tokio::spawn(subscription.cancel_and_drain(tokio::time::Instant::now() + Duration::from_secs(5)));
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
        matches!(&first, Some(Ok(SubscriptionItem::Data(Orders::OrderData(d)))) if d.order.order_id == 9),
        "{first:?}"
    );
    let mut orders = client.open_orders().await.unwrap();
    let first = tokio::time::timeout(Duration::from_secs(1), orders.next()).await.expect("no reply");
    assert!(
        matches!(&first, Some(Ok(SubscriptionItem::Data(Orders::OrderData(d)))) if d.order.order_id == 7),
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
    for _ in 0..3 {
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
    while let Ok(Some(item)) = tokio::time::timeout(TICK, updates.next()).await {
        let message_type = item.unwrap().message_type();
        assert_ne!(message_type, IncomingMessages::ExecutionData, "update stream got it");
    }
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
        Some(Ok(SubscriptionItem::Data(PositionUpdate::PositionEnd)))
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
        matches!(next_item(&mut live).await, Some(Ok(SubscriptionItem::Data(PositionUpdate::PositionEnd)))),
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
    bus.reset_channels().await;
    let sent = send.await.map(|_| ());

    assert!(matches!(sent, Err(Error::Reconnecting)), "got {sent:?}");
    assert!(sent.is_err_and(|e| e.is_unsent()), "a refusal before the write must read as unsent");
    assert_eq!(count_frames(&stream.captured(), MARKER), 0);
    assert_eq!(bus.shared_channels.unanswered(crate::messages::IncomingMessages::PositionEnd), 0);
}
