//! Live-gateway smoke tests for Notice delivery — async mirror.
//!
//! Verifies the dispatcher → `Subscription<T>` end-to-end path against a real
//! IB Gateway / TWS. Synthesized routing tests in
//! `src/transport/async_tests.rs` cover the same matrix strictly — these exist
//! as a release-time safety net against protocol-level regressions.
//!
//! The tests are tolerant by design: TWS doesn't always emit per-subscription
//! notices in the 2100-2199 range (most farm-status notices are global /
//! `request_id == -1` and currently log-only). Any observed
//! `SubscriptionItem::Notice` is logged; tests only fail when the subscription
//! itself misbehaves.

use std::time::Duration;

use futures::StreamExt;
use ibapi::contracts::Contract;
use ibapi::notices::NoticeCategory;
use ibapi::orders::{order_builder, Action};
use ibapi::subscriptions::SubscriptionItem;
use ibapi_integration_async::connect;
use ibapi_test::ClientId;
use serial_test::serial;

const TICK_BUDGET: Duration = Duration::from_secs(15);

/// Request market data for an invalid contract. TWS responds with code 200
/// which the dispatcher classifies as a terminal `Error`.
#[tokio::test]
async fn invalid_contract_terminates_with_error() {
    let client_id = ClientId::get();
    let client = connect(&client_id).await;

    let contract = Contract::stock("DOES_NOT_EXIST_XYZ").build();
    let mut subscription = client.market_data(&contract).subscribe().await.expect("market_data subscribe failed");

    let mut saw_error = false;
    for _ in 0..20 {
        let Ok(Some(item)) = tokio::time::timeout(TICK_BUDGET, subscription.next()).await else {
            break;
        };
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

/// Async mirror of `sync::outside_rth_order_subscription_smoke`.
#[tokio::test]
#[serial(orders)]
async fn outside_rth_order_subscription_smoke() {
    let client_id = ClientId::get();
    let client = connect(&client_id).await;

    let contract = Contract::stock("AAPL").build();
    let order_id = client.next_order_id();
    let mut order = order_builder::market_order(Action::Buy, 1.0);
    order.outside_rth = true;
    order.transmit = false;

    let mut subscription = client.place_order(order_id, &contract, &order).await.expect("place_order failed");

    let mut saw_notice = false;
    let mut rejected = false;
    for _ in 0..10 {
        let Ok(Some(item)) = tokio::time::timeout(TICK_BUDGET, subscription.next()).await else {
            break;
        };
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
        let mut cancel = client.cancel_order(order_id).await.expect("cancel_order failed");
        let mut cancelled = false;
        while let Some(item) = tokio::time::timeout(TICK_BUDGET, cancel.next()).await.expect("cancel did not end") {
            if let SubscriptionItem::Notice(notice) = item.expect("cancel refused") {
                cancelled |= notice.category() == NoticeCategory::Cancellation;
            }
        }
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
#[tokio::test]
async fn notice_stream_receives_global_notices() {
    let client_id = ClientId::get();
    let client = connect(&client_id).await;

    let mut stream = client.notice_stream();

    let notice = tokio::time::timeout(Duration::from_secs(15), stream.next()).await;
    match notice {
        Ok(Some(event)) => {
            println!("received global notice-stream event: {event}");
        }
        Ok(None) => eprintln!("notice stream closed unexpectedly"),
        Err(_) => eprintln!("no global notice within 15s — quiet session, not a failure"),
    }
}
