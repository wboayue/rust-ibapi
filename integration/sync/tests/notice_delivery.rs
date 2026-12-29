//! Live-gateway smoke tests for Notice delivery.
//!
//! Verifies the dispatcher → `Subscription<T>` end-to-end path against a real
//! IB Gateway / TWS. Synthesized routing tests in
//! `src/transport/sync_tests.rs` cover the same matrix strictly — these exist
//! as a release-time safety net against protocol-level regressions.
//!
//! The tests are tolerant by design: TWS doesn't always emit per-subscription
//! notices in the 2100-2199 range (most farm-status notices are global /
//! `request_id == -1` and currently log-only). Any observed
//! `SubscriptionItem::Notice` is logged; tests only fail when the subscription
//! itself misbehaves.

use std::time::Duration;

use ibapi::contracts::Contract;
use ibapi::notices::NoticeCategory;
use ibapi::orders::{order_builder, Action};
use ibapi::subscriptions::SubscriptionItem;
use ibapi::Error;
use ibapi_integration_sync::connect;
use ibapi_test::ClientId;
use serial_test::serial;

const TICK_BUDGET: Duration = Duration::from_secs(15);

/// Request market data for an invalid contract. TWS responds with code 200
/// ("No security definition has been found"), which the dispatcher must
/// classify as a terminal `Error`, surfacing on the subscription as
/// `Some(Err(_))`.
#[test]
fn invalid_contract_terminates_with_error() {
    let client_id = ClientId::get();
    let client = connect(&client_id);

    let contract = Contract::stock("DOES_NOT_EXIST_XYZ").build();
    let subscription = client.market_data(&contract).subscribe().expect("market_data subscribe failed");

    let mut saw_error = false;
    for item in subscription.timeout_iter(TICK_BUDGET) {
        match item {
            Err(e) => {
                println!("subscription terminated by TWS: {e}");
                saw_error = true;
                break;
            }
            Ok(SubscriptionItem::Gap(gap)) => panic!("unexpected gap: {gap}"),
            Ok(SubscriptionItem::Notice(notice)) => {
                println!("notice (ignored for this test): code={} message={}", notice.code, notice.message);
            }
            Ok(SubscriptionItem::Data(_)) => panic!("invalid contract should not yield data"),
        }
    }

    assert!(saw_error, "expected an Err for invalid contract");
}

/// Request ids start at 1,500,000,000 (`REQUEST_ID_FLOOR`, crate-private) so
/// they never share a number with an order id (#789). TWS must echo an id
/// that large on an error frame, or the error could not be routed back to the
/// request.
#[test]
fn error_frame_routes_at_request_id_floor() {
    const REQUEST_ID_FLOOR: i32 = 1_500_000_000;

    let client_id = ClientId::get();
    let client = connect(&client_id);

    let contract = Contract::stock("DOES_NOT_EXIST_XYZ").build();
    let request = client.contract_details(&contract);
    assert!(request.request_id() >= REQUEST_ID_FLOOR, "request id {}", request.request_id());
    let subscription = request.subscribe().expect("subscribe failed");

    match subscription.next() {
        Some(Err(Error::Notice(notice))) => assert_eq!(notice.code, 200, "{notice}"),
        other => panic!("expected the code-200 error on the request, got {other:?}"),
    }
}

/// Place a non-transmit outside-RTH market order. TWS commonly emits an
/// order-channel warning in the 2100-2199 range for outside-RTH orders during
/// closed market hours; this is the most reliable in-the-wild trigger for a
/// per-subscription `SubscriptionItem::Notice`. The assertion is best-effort:
/// IBKR session settings can suppress the warning.
#[test]
#[serial(orders)]
fn outside_rth_order_subscription_smoke() {
    let client_id = ClientId::get();
    let client = connect(&client_id);

    let contract = Contract::stock("AAPL").build();
    let order_id = client.next_order_id();
    let mut order = order_builder::market_order(Action::Buy, 1.0);
    order.outside_rth = true;
    order.transmit = false;

    let subscription = client.place_order(order_id, &contract, &order).expect("place_order failed");

    let mut saw_notice = false;
    let mut rejected = false;
    for item in subscription.timeout_iter(TICK_BUDGET).take(10) {
        match item {
            Ok(SubscriptionItem::Gap(gap)) => panic!("unexpected gap: {gap}"),
            Ok(SubscriptionItem::Notice(notice)) => {
                println!("order notice: code={} message={}", notice.code, notice.message);
                saw_notice = true;
                break;
            }
            Ok(SubscriptionItem::Data(_)) => {}
            Err(e) => {
                println!("order subscription error: {e}");
                rejected = true;
                break;
            }
        }
    }

    // A held order is on no list and outlives the connection, so cancel it here.
    drop(subscription);
    if !rejected {
        let cancel = client.cancel_order(order_id).expect("cancel_order failed");
        let cancelled = cancel.timeout_iter(TICK_BUDGET).any(
            |item| matches!(item.expect("cancel refused"), SubscriptionItem::Notice(notice) if notice.category() == NoticeCategory::Cancellation),
        );
        assert!(cancelled, "no 202 for held order {order_id}");
    }

    if !saw_notice {
        eprintln!(
            "outside-RTH order did not surface a SubscriptionItem::Notice within timeout — \
             current session may suppress this warning"
        );
    }
}

/// `notice_stream()` should receive at least one globally routed notice
/// (typically 2104/2107/2108 farm-status) shortly after connect.
/// Tolerant: only logs if no notice arrives — some sessions may be quiet.
#[test]
fn notice_stream_receives_global_notices() {
    let client_id = ClientId::get();
    let client = connect(&client_id);

    let stream = client.notice_stream();

    let event = stream.next_timeout(Duration::from_secs(15));
    if let Some(event) = event {
        println!("received global notice-stream event: {event}");
    } else {
        eprintln!("no global notice within 15s — quiet session, not a failure");
    }
}
