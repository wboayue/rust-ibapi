use super::*;
use crate::common::test_utils::helpers::{order_status_response, proto_response};
use crate::messages::Notice;
use crate::orders::OrderStatusKind;
use crate::testdata::builders::orders::{execution_data, order_status};
use crate::testdata::builders::ResponseProtoEncoder;
use crossbeam::channel::{Receiver, Sender};

type Taps = OrderTaps<Sender<RoutedItem>>;

fn taps() -> Taps {
    Taps::new()
}

fn publish(taps: &Taps, order_id: i32, status: OrderStatusKind) {
    taps.publish_status(&order_status_response(order_status().order_id(order_id).status(status)));
}

fn status_stream(taps: &Taps, order_id: i32) -> (Receiver<RoutedItem>, Lease) {
    let NewTap { receiver, lease, .. } = taps.subscribe_status(OrderId::from(order_id), 0).expect("subscribe");
    (receiver, lease)
}

/// Drop the stream's lease and send its cleanup, as a dropped subscription does.
fn release(taps: &Taps, order_id: i32, lease: Lease) {
    let lease_ref = lease.downgrade();
    drop(lease);
    taps.release_status(OrderId::from(order_id), &lease_ref);
}

fn next_response(receiver: &Receiver<RoutedItem>) -> ResponseMessage {
    match receiver.try_recv() {
        Ok(RoutedItem::Response(message)) => message,
        other => panic!("expected a response, got {other:?}"),
    }
}

#[test]
fn status_stream_starts_with_latest_status() {
    let taps = taps();
    publish(&taps, 7, OrderStatusKind::Submitted);
    publish(&taps, 7, OrderStatusKind::Cancelled);

    let (receiver, _lease) = status_stream(&taps, 7);

    let cancelled = order_status().order_id(7).status(OrderStatusKind::Cancelled).encode_proto();
    assert_eq!(next_response(&receiver).raw_bytes(), Some(cancelled.as_slice()), "latest only");
    assert!(receiver.try_recv().is_err());
}

#[test]
fn status_stream_of_unseen_order_starts_empty() {
    let taps = taps();
    publish(&taps, 7, OrderStatusKind::Filled);

    assert!(status_stream(&taps, 8).0.try_recv().is_err());
}

#[test]
fn publish_reaches_every_stream_on_the_order_only() {
    let taps = taps();
    let (first, _a) = status_stream(&taps, 7);
    let (second, _b) = status_stream(&taps, 7);
    let (other, _c) = status_stream(&taps, 8);

    publish(&taps, 7, OrderStatusKind::Submitted);

    assert_eq!(next_response(&first).order_id(), Some(7));
    assert_eq!(next_response(&second).order_id(), Some(7));
    assert!(other.try_recv().is_err());
}

#[test]
fn publish_ignores_other_frames() {
    let taps = taps();
    let (receiver, _lease) = status_stream(&taps, 7);

    taps.publish_status(&proto_response(
        IncomingMessages::ExecutionData,
        execution_data().order_id(7).encode_proto(),
    ));

    assert!(receiver.try_recv().is_err());
}

/// The order-id floor the tests' connection read at its handshake: ids at
/// or above it are this connection's own.
const FLOOR: i32 = 1;

/// Route an error frame with `code` for `id`, as the dispatcher does, on a
/// connection whose order-id floor is [`FLOOR`].
fn reject(taps: &Taps, id: i32, code: i32) {
    reject_with_floor(taps, id, code, FLOOR);
}

fn reject_with_floor(taps: &Taps, id: i32, code: i32, floor: i32) {
    let payload = crate::transport::routing::DecodedError {
        request_id: id,
        error_code: code,
        error_message: format!("error {code}"),
        ..Default::default()
    };
    let item = match crate::transport::routing::classify_error(payload) {
        crate::transport::routing::ErrorDisposition::Route(_, item) => item,
        other => panic!("{id} should route, got {other:?}"),
    };
    taps.publish_rejection(WireId::classify(id).expect("routable id"), &item, OrderId::from(floor));
}

fn next_rejection(receiver: &Receiver<RoutedItem>) -> Notice {
    match receiver.try_recv() {
        Ok(RoutedItem::Error(Error::Notice(notice))) => notice,
        other => panic!("expected a rejection, got {other:?}"),
    }
}

#[test]
fn rejection_reaches_open_streams_and_starts_later_ones() {
    let taps = taps();
    let (open, _lease) = status_stream(&taps, 7);

    reject(&taps, 7, 110);

    assert_eq!(next_rejection(&open).code, 110);
    assert_eq!(next_rejection(&status_stream(&taps, 7).0).code, 110, "a later stream starts with it");
}

#[test]
fn rejection_after_a_status_is_ignored() {
    let taps = taps();
    publish(&taps, 7, OrderStatusKind::Submitted);
    let (receiver, _lease) = status_stream(&taps, 7);
    next_response(&receiver);

    // e.g. a refused modify: the order keeps working.
    reject(&taps, 7, 110);

    assert!(receiver.try_recv().is_err());
    assert_eq!(next_response(&status_stream(&taps, 7).0).order_id(), Some(7), "latest status kept");
}

#[test]
fn first_rejection_is_kept() {
    let taps = taps();
    reject(&taps, 7, 110);
    let (receiver, _lease) = status_stream(&taps, 7);
    next_rejection(&receiver);

    // A second order rejection (103); a refused cancel such as 10147 is no
    // longer a rejection at all, so it can't test this.
    reject(&taps, 7, 103);

    assert!(receiver.try_recv().is_err(), "no second rejection");
    assert_eq!(next_rejection(&status_stream(&taps, 7).0).code, 110);
}

#[test]
fn status_after_rejection_replaces_it() {
    let taps = taps();
    reject(&taps, 7, 110);

    publish(&taps, 7, OrderStatusKind::Inactive);

    assert_eq!(next_response(&status_stream(&taps, 7).0).order_id(), Some(7));
}

#[test]
fn only_order_rejections_end_the_stream() {
    let taps = taps();
    let (open, _lease) = status_stream(&taps, 7);

    // A cancel of an order filled before this connection (10148), or of an id
    // with no order (10147), and a refused modify (105) change nothing. 161
    // (not cancellable) and 10363 (non-ASCII extOperator) are uncategorized:
    // no recording shows TWS discarding the order on them (#1382).
    for code in [10148, 10147, 105, 161, 10363] {
        reject(&taps, 7, code);
    }

    assert!(open.try_recv().is_err(), "nothing reaches an open stream");
    assert!(status_stream(&taps, 7).0.try_recv().is_err(), "nothing starts a later stream");
    reject(&taps, 7, 110);
    assert_eq!(next_rejection(&open).code, 110, "a rejection still follows");
}

fn next_notice(receiver: &Receiver<RoutedItem>) -> Notice {
    match receiver.try_recv() {
        Ok(RoutedItem::Notice(notice)) => notice,
        other => panic!("expected a notice, got {other:?}"),
    }
}

/// Below the connection's order-id floor, a rejection with no status may
/// refuse a modify of an order placed on an earlier connection (321, live
/// 2026-11-30): it reaches the streams as a notice, which ends none (#1398).
/// At the floor the order is this connection's own, and the rejection ends
/// them as before.
#[test]
fn rejection_below_the_floor_is_unsettled() {
    let taps = taps();
    let (below, _a) = status_stream(&taps, 9);
    let (at, _b) = status_stream(&taps, 10);

    reject_with_floor(&taps, 9, 321, 10);
    reject_with_floor(&taps, 10, 321, 10);

    assert_eq!(next_notice(&below).code, 321, "below the floor");
    assert_eq!(next_notice(&status_stream(&taps, 9).0).code, 321, "a later stream starts with it");
    assert_eq!(next_rejection(&at).code, 321, "at the floor");
}

/// An unsettled rejection is not final: the order's next status replaces it,
/// a later rejection replaces it, and a reconnect drops it.
#[test]
fn unsettled_rejection_is_replaced_or_dropped() {
    let taps = taps();
    reject_with_floor(&taps, 9, 321, 10);
    publish(&taps, 9, OrderStatusKind::Submitted);
    assert_eq!(next_response(&status_stream(&taps, 9).0).order_id(), Some(9), "status replaces it");

    reject_with_floor(&taps, 8, 321, 10);
    reject_with_floor(&taps, 8, 103, 10);
    assert_eq!(next_notice(&status_stream(&taps, 8).0).code, 103, "a later rejection replaces it");

    taps.reset();
    assert!(status_stream(&taps, 8).0.try_recv().is_err(), "a reconnect drops it");
}

#[test]
fn informational_and_request_errors_are_not_rejections() {
    let taps = taps();
    let (order, _a) = status_stream(&taps, 7);

    reject(&taps, 7, 2109); // a warning on the order
    let request_id = crate::client::ids::REQUEST_ID_FLOOR;
    reject(&taps, request_id, 200);

    assert!(order.try_recv().is_err(), "warning");
    assert!(!taps.has_status_entry(OrderId::from(request_id)), "request id");
}

#[test]
fn release_removes_only_its_stream_then_the_empty_entry() {
    let taps = taps();
    let (_kept_receiver, kept) = status_stream(&taps, 7);
    let (_receiver, released) = status_stream(&taps, 7);

    release(&taps, 7, released);
    assert_eq!(taps.status_streams(OrderId::from(7)), 1);

    release(&taps, 7, kept);
    assert!(
        !taps.has_status_entry(OrderId::from(7)),
        "an entry with no stream and no status is removed"
    );
}

#[test]
fn release_keeps_entry_holding_a_latest_status() {
    let taps = taps();
    publish(&taps, 7, OrderStatusKind::Submitted);
    let (_receiver, lease) = status_stream(&taps, 7);

    release(&taps, 7, lease);

    assert!(taps.has_status_entry(OrderId::from(7)));
    assert_eq!(taps.status_streams(OrderId::from(7)), 0);
}

#[test]
fn release_ignores_a_live_lease() {
    let taps = taps();
    let (_receiver, lease) = status_stream(&taps, 7);

    taps.release_status(OrderId::from(7), &lease.downgrade());

    assert_eq!(taps.status_streams(OrderId::from(7)), 1);
}

#[test]
fn oldest_latest_statuses_are_evicted_past_capacity() {
    let taps = taps();
    let (watched, _lease) = status_stream(&taps, 0);
    for order_id in 0..=LATEST_STATUS_CAPACITY as i32 {
        publish(&taps, order_id, OrderStatusKind::Submitted);
    }
    next_response(&watched);

    assert!(status_stream(&taps, 0).0.try_recv().is_err(), "oldest status evicted");
    assert!(taps.has_status_entry(OrderId::from(0)), "entry kept while a stream is open");
    let newest = LATEST_STATUS_CAPACITY as i32;
    assert_eq!(next_response(&status_stream(&taps, newest).0).order_id(), Some(newest));
}

#[test]
fn reset_ends_status_streams_and_keeps_updates_and_final_latest() {
    let taps = taps();
    let NewTap {
        receiver: updates,
        lease: _updates_lease,
        ..
    } = taps.subscribe_updates(0).unwrap();
    publish(&taps, 7, OrderStatusKind::Filled);
    let (receiver, _lease) = status_stream(&taps, 7);
    next_response(&receiver);

    taps.reset();

    assert!(matches!(receiver.try_recv(), Ok(RoutedItem::Error(Error::ConnectionReset))));
    assert!(receiver.recv().is_err(), "sender dropped after the error");
    assert_eq!(
        next_response(&status_stream(&taps, 7).0).order_id(),
        Some(7),
        "a reset keeps a final status"
    );
    assert!(taps.send_update(order_status_response(order_status()).into()));
    assert!(updates.try_recv().is_ok(), "a reset keeps the update stream");
}

/// The order-update stream outlives a reconnect, so it gets the gap; status
/// streams have already ended on the reset and get nothing.
#[test]
fn reconnected_sends_the_gap_to_the_update_stream_only() {
    let taps = taps();
    let NewTap {
        receiver: updates,
        lease: _updates_lease,
        ..
    } = taps.subscribe_updates(0).unwrap();
    let (status, _lease) = status_stream(&taps, 7);

    taps.reconnected();

    match updates.try_recv() {
        Ok(RoutedItem::Gap(crate::subscriptions::Gap::Reconnected)) => {}
        other => panic!("expected Gap::Reconnected, got {other:?}"),
    }
    assert!(updates.try_recv().is_err(), "one gap per reconnect");
    assert!(status.try_recv().is_err(), "status streams get no gap");
}

/// TWS does not replay what happened while disconnected, so only statuses
/// no later frame can change survive a reset (#1031). An `ApiCancelled` with
/// perm id 0 is not one of them: TWS can still work the order (#1631).
#[test]
fn reset_keeps_only_latest_that_cannot_change() {
    use OrderStatusKind::*;
    let cases = [
        ("pre-submitted", PreSubmitted, 5, false),
        ("submitted", Submitted, 5, false),
        ("filled", Filled, 5, true),
        ("cancelled", Cancelled, 5, true),
        ("api-cancelled, acknowledged", ApiCancelled, 5, true),
        ("api-cancelled, perm id 0", ApiCancelled, 0, false),
        ("inactive", Inactive, 5, true),
    ];
    for (name, status, perm_id, kept) in cases {
        let taps = taps();
        taps.publish_status(&order_status_response(order_status().order_id(7).status(status).perm_id(perm_id)));

        taps.reset();

        assert_eq!(status_stream(&taps, 7).0.try_recv().is_ok(), kept, "{name}");
        assert_eq!(taps.recent_len(), usize::from(kept), "{name}: recent follows the latest");
    }
}

#[test]
fn reset_keeps_a_rejection() {
    let taps = taps();
    reject(&taps, 7, 110);

    taps.reset();

    assert_eq!(next_rejection(&status_stream(&taps, 7).0).code, 110);
}

/// A status dropped by a reset and seen again counts once toward the capacity.
#[test]
fn status_after_reset_is_recent_once() {
    let taps = taps();
    publish(&taps, 7, OrderStatusKind::Submitted);
    taps.reset();

    publish(&taps, 7, OrderStatusKind::Submitted);

    assert_eq!(taps.recent_len(), 1);
}

#[test]
fn close_ends_every_stream_and_refuses_new_ones() {
    let taps = taps();
    let NewTap {
        receiver: updates,
        lease: _updates_lease,
        ..
    } = taps.subscribe_updates(0).unwrap();
    let (receiver, _lease) = status_stream(&taps, 7);

    taps.close();

    assert!(matches!(updates.try_recv(), Ok(RoutedItem::Error(Error::Shutdown))));
    assert!(matches!(receiver.try_recv(), Ok(RoutedItem::Error(Error::Shutdown))));
    assert!(matches!(taps.subscribe_status(OrderId::from(7), 0), Err(Error::Shutdown)));
    assert!(matches!(taps.subscribe_updates(0), Err(Error::Shutdown)));
}

#[test]
fn update_stream_is_exclusive_until_released() {
    let taps = taps();
    let NewTap {
        receiver: _receiver, lease, ..
    } = taps.subscribe_updates(0).unwrap();
    assert!(matches!(taps.subscribe_updates(0), Err(Error::AlreadySubscribed)));

    let lease_ref = lease.downgrade();
    drop(lease);
    let _replacement = taps.subscribe_updates(0).expect("a dead registration is replaced");
    assert!(!taps.release_updates(&lease_ref), "a stale release leaves the replacement");
    assert!(taps.updates_lease().is_some());
}

// ---- 1104 naming the order (#1322) ----

fn pending_notice(order_id: i32) -> Notice {
    Notice {
        request_id: None,
        code: crate::messages::ORDER_CREATION_PENDING_CODE,
        message: format!("Pending to create 1 orders: {order_id}"),
        error_time: None,
        advanced_order_reject_json: None,
    }
}

fn pending(taps: &Taps, order_id: i32) {
    taps.publish_pending(OrderId::from(order_id), &pending_notice(order_id));
}

#[test]
fn pending_reaches_open_streams_and_starts_later_ones() {
    let taps = taps();
    publish(&taps, 7, OrderStatusKind::ApiPending);
    let (open, _lease) = status_stream(&taps, 7);
    next_response(&open);

    pending(&taps, 7);

    assert_eq!(next_notice(&open).code, crate::messages::ORDER_CREATION_PENDING_CODE);
    assert_eq!(next_notice(&status_stream(&taps, 7).0), pending_notice(7), "later stream starts with it");
    assert_eq!(taps.recent_len(), 1, "replacing a latest status adds no recent entry");
}

/// The 1104 holds only until the order's next frame: a status or a
/// rejection (TWS rejected a named order with 200, live 2026-11-26) replaces it.
#[test]
fn status_or_rejection_after_pending_replaces_it() {
    let taps = taps();
    pending(&taps, 7);
    publish(&taps, 7, OrderStatusKind::Submitted);
    assert_eq!(next_response(&status_stream(&taps, 7).0).order_id(), Some(7), "status replaced it");

    pending(&taps, 8);
    reject(&taps, 8, 200);
    assert_eq!(next_rejection(&status_stream(&taps, 8).0).code, 200, "rejection replaced it");
}

/// A final latest stays: a 1104 can't make an ended or refused order pending.
#[test]
fn pending_does_not_replace_a_final_latest() {
    let taps = taps();
    publish(&taps, 7, OrderStatusKind::Filled);
    reject(&taps, 8, 110);

    pending(&taps, 7);
    pending(&taps, 8);

    assert!(matches!(status_stream(&taps, 7).0.try_recv(), Ok(RoutedItem::Response(_))));
    assert_eq!(next_rejection(&status_stream(&taps, 8).0).code, 110);
}

/// TWS can still work an order whose `ApiCancelled` carried perm id 0 (#1631),
/// so a 1104 naming it replaces that status.
#[test]
fn pending_replaces_api_cancelled_without_perm_id() {
    let taps = taps();
    taps.publish_status(&order_status_response(
        order_status().order_id(7).status(OrderStatusKind::ApiCancelled).perm_id(0),
    ));

    pending(&taps, 7);

    assert!(matches!(status_stream(&taps, 7).0.try_recv(), Ok(RoutedItem::Notice(_))));
}

/// A reconnect drops a 1104: what TWS did with the order meanwhile is unknown.
#[test]
fn reset_drops_pending() {
    let taps = taps();
    pending(&taps, 7);

    taps.reset();

    assert!(status_stream(&taps, 7).0.try_recv().is_err());
    assert_eq!(taps.recent_len(), 0);
}
