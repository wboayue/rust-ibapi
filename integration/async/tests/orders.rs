use std::time::Instant;

use futures::StreamExt;
use ibapi::contracts::Contract;
use ibapi::notices::{CancelReply, NoticeCategory};
use ibapi::orders::{
    Action, ApiOnly, BracketOrderIds, CancelOrder, ExecutionFilter, Order, OrderOutcome, OrderStatusKind, OrderType, OrderUpdate, Orders, PlaceOrder,
};
use ibapi::subscriptions::{Subscription, SubscriptionItem};
use ibapi::{Client, Error};
use ibapi_integration_async::client_builder;
use ibapi_test::{require_globex_open, ClientId};
use serial_test::serial;
use tokio::time::{timeout, Duration};

async fn connect() -> (Client, ClientId) {
    let client_id = ClientId::get();
    let client = ibapi_integration_async::connect(&client_id).await;
    (client, client_id)
}

fn limit_order(action: Action, quantity: f64, price: f64) -> Order {
    Order {
        action,
        total_quantity: quantity,
        order_type: Some(OrderType::Limit),
        limit_price: Some(price),
        ..Default::default()
    }
}

async fn place_bracket_order(client: &Client, contract: &Contract) -> BracketOrderIds {
    let ids = client
        .order(contract)
        .buy(1)
        .bracket()
        .entry_limit(1.0)
        .take_profit(300.0)
        .stop_loss(0.50)
        .submit_all()
        .await
        .expect("bracket order submit failed");
    tokio::time::sleep(tokio::time::Duration::from_millis(500)).await;
    ids
}

async fn place_and_cleanup(client: &Client, contract: &Contract) -> i32 {
    let order_id = client
        .order(contract)
        .buy(1)
        .limit(1.0)
        .submit()
        .await
        .expect("placing order after cancel should succeed");
    assert!(order_id > 0, "new order id should be positive");
    let _ = client.cancel_order(order_id).await.expect("cleanup cancel failed");
    order_id
}

#[tokio::test]
#[serial(orders)]
async fn next_valid_order_id() {
    let (client, _client_id) = connect().await;

    let id = client.next_valid_order_id().await.expect("next_valid_order_id failed");
    assert!(id > 0, "order id should be positive");
}

#[tokio::test]
#[serial(orders)]
async fn open_orders() {
    let (client, _client_id) = connect().await;

    let mut subscription = client.open_orders().await.expect("open_orders failed");
    let _item = tokio::time::timeout(tokio::time::Duration::from_secs(5), subscription.next()).await;
}

#[tokio::test]
#[serial(orders)]
async fn all_open_orders() {
    let (client, _client_id) = connect().await;

    let mut subscription = client.all_open_orders().await.expect("all_open_orders failed");
    let _item = tokio::time::timeout(tokio::time::Duration::from_secs(5), subscription.next()).await;
}

#[tokio::test]
#[serial(orders)]
async fn completed_orders() {
    let (client, _client_id) = connect().await;

    let mut subscription = client.completed_orders(ApiOnly::No).await.expect("completed_orders failed");
    let _item = tokio::time::timeout(tokio::time::Duration::from_secs(5), subscription.next()).await;
}

#[tokio::test]
#[serial(orders)]
async fn completed_orders_api_only() {
    let (client, _client_id) = connect().await;

    let mut subscription = client.completed_orders(ApiOnly::Yes).await.expect("completed_orders api_only failed");
    let _item = tokio::time::timeout(tokio::time::Duration::from_secs(5), subscription.next()).await;
}

#[tokio::test]
#[serial(orders)]
async fn place_limit_buy() {
    let (client, _client_id) = connect().await;

    let contract = Contract::stock("AAPL").build();
    let order = limit_order(Action::Buy, 1.0, 1.0);

    let order_id = client.next_order_id();
    let mut subscription = client.place_order(order_id, &contract, &order).await.expect("place_order failed");

    let item = tokio::time::timeout(tokio::time::Duration::from_secs(10), subscription.next()).await;
    assert!(item.is_ok(), "order status timed out");
    assert!(item.unwrap().is_some(), "expected order status update");

    let _ = client.cancel_order(order_id).await.expect("cancel_order failed");
}

/// An order with a live `place_order` subscription still answers this
/// client's open-orders requests (#1033).
#[tokio::test]
#[serial(orders)]
async fn open_orders_include_order_with_live_subscription() {
    let (client, _client_id) = connect().await;

    let contract = Contract::stock("AAPL").build();
    let order = limit_order(Action::Buy, 1.0, 1.0); // Far below market

    let order_id = client.next_order_id();
    let mut subscription = client.place_order(order_id, &contract, &order).await.expect("place_order failed");
    // Until TWS acknowledges the order, an open-orders reply can predate it.
    let acknowledged = timeout(Duration::from_secs(10), async {
        while let Some(item) = subscription.next().await {
            if matches!(item, Ok(SubscriptionItem::Data(PlaceOrder::OpenOrder(_)))) {
                return true;
            }
        }
        false
    })
    .await
    .unwrap_or(false);
    assert!(acknowledged, "no OpenOrder for order {order_id}");

    for name in ["open_orders", "all_open_orders"] {
        let reply = match name {
            "open_orders" => client.open_orders().await,
            _ => client.all_open_orders().await,
        };
        let rows = reply
            .unwrap_or_else(|e| panic!("{name} failed: {e}"))
            .collect_to_end_within(Duration::from_secs(10))
            .await
            .unwrap_or_else(|e| panic!("{name} did not end: {e}"));
        let found = rows
            .iter()
            .any(|row| matches!(row, Orders::OpenOrder(data) if data.order.order_id == order_id && data.order.client_id == client.client_id()));
        assert!(found, "{name} is missing order {order_id}: {rows:?}");
    }

    let _ = client.cancel_order(order_id).await.expect("cancel_order failed");
}

#[tokio::test]
#[serial(orders)]
async fn place_limit_sell() {
    let (client, _client_id) = connect().await;

    let contract = Contract::stock("AAPL").build();
    let order = limit_order(Action::Sell, 1.0, 9999.0);

    let order_id = client.next_order_id();
    let mut subscription = client.place_order(order_id, &contract, &order).await.expect("place_order failed");

    let item = tokio::time::timeout(tokio::time::Duration::from_secs(10), subscription.next()).await;
    assert!(item.is_ok(), "order status timed out");
    assert!(item.unwrap().is_some(), "expected order status update");

    let _ = client.cancel_order(order_id).await.expect("cancel_order failed");
}

#[tokio::test]
#[serial(orders)]
async fn cancel_order_succeeds() {
    let (client, _client_id) = connect().await;

    let contract = Contract::stock("AAPL").build();
    let order = limit_order(Action::Buy, 1.0, 1.0);

    let order_id = client.next_order_id();
    let _subscription = client.place_order(order_id, &contract, &order).await.expect("place_order failed");

    tokio::time::sleep(tokio::time::Duration::from_millis(500)).await;

    let mut cancel_sub = client.cancel_order(order_id).await.expect("cancel_order failed");
    let _item = tokio::time::timeout(tokio::time::Duration::from_secs(10), cancel_sub.next()).await;
}

#[tokio::test]
#[serial(orders)]
async fn global_cancel() {
    let (client, _client_id) = connect().await;

    client.global_cancel().await.expect("global_cancel failed");
}

#[tokio::test]
#[serial(orders)]
async fn order_builder_limit() {
    let (client, _client_id) = connect().await;

    let contract = Contract::stock("AAPL").build();

    let order_id = client
        .order(&contract)
        .buy(1)
        .limit(1.0)
        .submit()
        .await
        .expect("order builder submit failed");

    assert!(order_id > 0, "order id should be positive");

    // Cancel the placed order
    let _ = client.cancel_order(order_id).await.expect("cancel_order failed");
}

// Regression test for https://github.com/wboayue/rust-ibapi/issues/426
#[tokio::test]
#[serial(orders)]
async fn cancel_bracket_order() {
    let (client, _client_id) = connect().await;
    let contract = Contract::stock("AAPL").build();
    let ids = place_bracket_order(&client, &contract).await;

    let mut cancel_sub = client.cancel_order(ids.parent).await.expect("cancel_order failed");

    // TWS may push the parent's current working status (Submitted / PendingCancel)
    // before the terminal Cancelled confirmation, so drain status updates until
    // cancellation is observed rather than asserting on the first item.
    let cancelled = tokio::time::timeout(tokio::time::Duration::from_secs(10), async {
        while let Some(item) = cancel_sub.next().await {
            match item.expect("cancel subscription error") {
                SubscriptionItem::Data(CancelOrder::OrderStatus(s)) => {
                    if matches!(
                        s.status,
                        OrderStatusKind::Cancelled | OrderStatusKind::ApiCancelled | OrderStatusKind::Inactive
                    ) {
                        return true;
                    }
                    // ignore transitional statuses (Submitted, PreSubmitted, PendingCancel, ...)
                }
                SubscriptionItem::Gap(gap) => panic!("unexpected gap: {gap}"),
                SubscriptionItem::Notice(n) => {
                    // Only a cancellation confirmation (code 202) counts; an unrelated
                    // warning could otherwise mask a failed cancel.
                    if n.category() == NoticeCategory::Cancellation {
                        return true;
                    }
                }
            }
        }
        false
    })
    .await;
    assert!(matches!(cancelled, Ok(true)), "parent order should be cancelled");
}

// Regression test for https://github.com/wboayue/rust-ibapi/issues/426
#[tokio::test]
#[serial(orders)]
async fn cancel_bracket_order_then_place_new_order() {
    let (client, _client_id) = connect().await;
    let contract = Contract::stock("AAPL").build();
    let ids = place_bracket_order(&client, &contract).await;

    let _cancel_sub = client.cancel_order(ids.parent).await.expect("cancel_order failed");
    tokio::time::sleep(tokio::time::Duration::from_millis(500)).await;

    place_and_cleanup(&client, &contract).await;
}

// Regression test for https://github.com/wboayue/rust-ibapi/issues/426
#[tokio::test]
#[serial(orders)]
async fn global_cancel_bracket_order_then_place_new_order() {
    let (client, _client_id) = connect().await;
    let contract = Contract::stock("AAPL").build();
    place_bracket_order(&client, &contract).await;

    client.global_cancel().await.expect("global_cancel failed");
    tokio::time::sleep(tokio::time::Duration::from_millis(500)).await;

    place_and_cleanup(&client, &contract).await;
}

#[tokio::test]
#[serial(orders)]
async fn executions_returns_subscription() {
    let (client, _client_id) = connect().await;

    let mut subscription = client.executions(ExecutionFilter::default()).await.expect("executions failed");
    let _item = tokio::time::timeout(tokio::time::Duration::from_secs(5), subscription.next()).await;
}

#[tokio::test]
#[serial(orders)]
async fn place_pegged_to_benchmark() {
    let (client, _client_id) = connect().await;

    let contract = Contract::stock("AAPL").build();

    let details = client.contract_details(&contract).fetch().await.expect("contract_details failed");
    let reference_id = details[0].contract.contract_id;

    let order = Order::builder()
        .buy(1)
        .pegged_to_benchmark(1.0, reference_id, "ISLAND")
        .pegged_change_amount(0.01)
        .reference_change_amount(0.01)
        .stock_reference_price(1.0)
        .reference_range(0.5, 9999.0)
        .build()
        .expect("pegged-to-benchmark build failed");

    let order_id = client.next_order_id();
    let mut subscription = client.place_order(order_id, &contract, &order).await.expect("place_order failed");

    let mut acknowledged = false;
    while let Ok(Some(result)) = timeout(Duration::from_secs(5), subscription.next()).await {
        match result {
            Ok(SubscriptionItem::Data(PlaceOrder::OrderStatus(_) | PlaceOrder::OpenOrder(_))) => {
                acknowledged = true;
                break;
            }
            Ok(SubscriptionItem::Gap(gap)) => panic!("unexpected gap: {gap}"),
            Ok(SubscriptionItem::Notice(notice)) => {
                if notice.message.contains("rejected") {
                    panic!("TWS rejected pegged-to-benchmark order: {}", notice.message);
                }
                acknowledged = true;
                break;
            }
            Ok(SubscriptionItem::Data(_)) => continue,
            Err(Error::Notice(n)) if n.code == 201 => panic!("TWS rejected pegged-to-benchmark order [201]: {}", n.message),
            Err(Error::Notice(_)) => {
                acknowledged = true;
                break;
            }
            Err(e) => panic!("subscription error: {e}"),
        }
    }
    assert!(acknowledged, "no acknowledgement from TWS within timeout");

    let _ = client.cancel_order(order_id).await;
}

fn market_order(action: Action, quantity: f64) -> Order {
    Order {
        action,
        total_quantity: quantity,
        order_type: Some(OrderType::Market),
        ..Default::default()
    }
}

/// Front-month ES: the CME listing with the earliest last-trade date that is
/// still more than a week out, so a test never trades into expiry.
async fn front_month_es(client: &Client) -> Contract {
    let query = Contract::futures("ES").on_exchange("CME").any_month().build();
    let details = client.contract_details(&query).fetch().await.expect("contract_details failed");
    let cutoff = time::OffsetDateTime::now_utc().date() + time::Duration::days(7);
    details
        .into_iter()
        .map(|d| d.contract)
        .filter(|c| c.last_trade_date.is_some_and(|d| d > cutoff))
        .min_by_key(|c| c.last_trade_date)
        .expect("no ES listing beyond the cutoff")
}

/// Drain `sub` until both the `ExecutionData` and its `CommissionAndFeesReport` have
/// arrived, and check they share an `execution_id`. Returns `Err` instead of
/// panicking so the caller can flatten the position before failing.
async fn observe_execution_then_commission(sub: &mut Subscription<PlaceOrder>) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut execution_id: Option<String> = None;
    let mut commission_id: Option<String> = None;
    while execution_id.is_none() || commission_id.is_none() {
        match timeout(deadline.saturating_duration_since(Instant::now()), sub.next()).await {
            Ok(Some(Ok(SubscriptionItem::Data(PlaceOrder::ExecutionData(exec))))) => execution_id = Some(exec.execution.execution_id),
            Ok(Some(Ok(SubscriptionItem::Data(PlaceOrder::CommissionAndFeesReport(report))))) => commission_id = Some(report.execution_id),
            Ok(Some(Ok(_))) => continue,
            Ok(Some(Err(e))) => return Err(format!("subscription error: {e}")),
            Ok(None) => return Err(format!("subscription ended: execution={execution_id:?} commission={commission_id:?}")),
            // A commission that reached TWS's wire before its execution is dropped
            // by routing (#788), so that ordering shows up here as a missing commission.
            Err(_) => {
                return Err(format!(
                    "fill incomplete after 15s: execution={execution_id:?} commission={commission_id:?}"
                ))
            }
        }
    }
    if execution_id != commission_id {
        return Err(format!(
            "commission keyed to a different execution: {execution_id:?} vs {commission_id:?}"
        ));
    }
    Ok(())
}

/// Sell one contract at market and wait for the fill, so a failing assertion
/// never leaves the paper account long ES.
async fn flatten(client: &Client, contract: &Contract) {
    let sell_id = client.next_order_id();
    let mut sell = client
        .place_order(sell_id, contract, &market_order(Action::Sell, 1.0))
        .await
        .expect("sell failed");
    let deadline = Instant::now() + Duration::from_secs(15);
    while let Ok(Some(item)) = timeout(deadline.saturating_duration_since(Instant::now()), sell.next()).await {
        if let Ok(SubscriptionItem::Data(PlaceOrder::OrderStatus(status))) = item {
            if status.status == OrderStatusKind::Filled {
                return;
            }
        }
    }
    eprintln!("warning: ES sell did not report Filled within 15s; check the paper account");
}

/// A live fill delivers `ExecutionData` and then its `CommissionAndFeesReport` on the
/// `place_order` subscription. The commission is routed by the `execution_id`
/// mapping the execution establishes, so this also guards against the
/// commission-first wire order described in #788.
#[tokio::test]
#[serial(orders)]
async fn es_fill_delivers_execution_then_commission() {
    require_globex_open();
    let (client, _client_id) = connect().await;
    let contract = front_month_es(&client).await;

    let order_id = client.next_order_id();
    let mut sub = client
        .place_order(order_id, &contract, &market_order(Action::Buy, 1.0))
        .await
        .expect("buy failed");

    let outcome = observe_execution_then_commission(&mut sub).await;
    flatten(&client, &contract).await;
    if let Err(reason) = outcome {
        panic!("{reason}");
    }
}

// #842: TWS accepts the attached-orders encoding. It resolves the children from
// its order presets, so the outcome depends on the account: with presets, child
// OpenOrders point back at the parent; without, TWS discards the parent with 10355.
// Either proves the request was read; a malformed one gets 320 instead.
#[tokio::test]
#[serial(orders)]
async fn preset_attached_orders_accepted() {
    let (client, _client_id) = connect().await;
    let contract = Contract::stock("AAPL").build();
    let mut updates = client.order_update_stream().await.expect("order_update_stream failed");

    let ids = client
        .order(&contract)
        .buy(1)
        .limit(1.0)
        .preset_stop_loss()
        .preset_profit_taker()
        .submit()
        .await
        .expect("preset attached orders submit failed");
    let (stop_loss, profit_taker) = (ids.stop_loss.expect("stop-loss id"), ids.profit_taker.expect("profit-taker id"));
    let children = [stop_loss, profit_taker];

    let outcome = timeout(Duration::from_secs(15), async {
        while let Some(item) = updates.next().await {
            match item.expect("order update stream error") {
                SubscriptionItem::Data(OrderUpdate::OpenOrder(o)) if children.contains(&o.order.order_id) => {
                    assert_eq!(o.order.parent_id, ids.parent, "child should point at the parent");
                    return "attached";
                }
                SubscriptionItem::Notice(n) if n.request_id == Some(ids.parent) => match n.code {
                    10355 => return "no preset",
                    320 => panic!("TWS could not read the attached-orders request: {n:?}"),
                    _ => {}
                },
                _ => {}
            }
        }
        panic!("order update stream ended");
    })
    .await
    .expect("no attach outcome within 15s");
    println!("preset attached orders: {outcome}");

    let _ = client.cancel_order(ids.parent).await;
}

/// A `channel_capacity` of 1 sizes market data only: an unread order update
/// stream still keeps every frame of several placed-then-cancelled orders,
/// with no lag gap (#896). Before the order-class floor, the burst evicted
/// all but the newest frame.
#[tokio::test]
#[serial(orders)]
async fn order_update_stream_keeps_frames_under_small_channel_capacity() {
    let client_id = ClientId::get();
    let client = client_builder(&client_id).channel_capacity(1).connect().await.expect("connection failed");
    let contract = Contract::stock("AAPL").build();
    let mut updates = client.order_update_stream().await.expect("order_update_stream failed");

    // Place and cancel without reading, so every frame queues.
    let mut order_ids = Vec::new();
    for _ in 0..3 {
        let order_id = client.order(&contract).buy(1).limit(1.0).submit().await.expect("submit failed");
        order_ids.push(order_id);
    }
    for &order_id in &order_ids {
        let _ = client.cancel_order(order_id).await.expect("cancel failed");
    }
    tokio::time::sleep(Duration::from_secs(3)).await;

    let mut cancelled = Vec::new();
    let outcome = timeout(Duration::from_secs(15), async {
        while let Some(item) = updates.next().await {
            match item.expect("order update stream error") {
                SubscriptionItem::Gap(gap) => panic!("order update stream gap: {gap}"),
                SubscriptionItem::Data(OrderUpdate::OrderStatus(s)) if order_ids.contains(&s.order_id) && s.status.is_terminal() => {
                    if !cancelled.contains(&s.order_id) {
                        cancelled.push(s.order_id);
                    }
                    if cancelled.len() == order_ids.len() {
                        return;
                    }
                }
                _ => {}
            }
        }
        panic!("order update stream ended");
    })
    .await;
    assert!(outcome.is_ok(), "terminal status seen for {cancelled:?} of {order_ids:?}");
}

// #951: a working order times out with its latest status; once cancelled, a
// second wait reports it ended. Asserts after the cancel, so a failure never
// leaves the order working.
#[tokio::test]
#[serial(orders)]
async fn wait_for_fill_times_out_then_ends_after_cancel() {
    let (client, _client_id) = connect().await;
    let contract = Contract::stock("AAPL").build();

    let order_id = client.order(&contract).buy(1).limit(1.0).submit().await.expect("submit failed");

    let working = client.wait_for_fill(order_id, Duration::from_secs(3)).await;
    let _cancellation = client.cancel_order(order_id).await.expect("cancel_order failed");
    let ended = client.wait_for_fill(order_id, Duration::from_secs(10)).await;

    match working.expect("first wait failed") {
        OrderOutcome::TimedOut(Some(status)) => assert_eq!(status.order_id, order_id),
        other => panic!("a far limit should time out still working: {other:?}"),
    }
    match ended.expect("second wait failed") {
        OrderOutcome::Ended(status) => assert!(
            matches!(status.status, OrderStatusKind::Cancelled | OrderStatusKind::ApiCancelled),
            "ended on {:?}",
            status.status
        ),
        other => panic!("cancelled order should end: {other:?}"),
    }
}

// #951: TWS refuses an order off the minimum tick with error 110 and no
// status; the wait reports it at once. Cancels in case TWS ever accepts it.
#[tokio::test]
#[serial(orders)]
async fn wait_for_fill_reports_rejection_without_status() {
    let (client, _client_id) = connect().await;
    let contract = Contract::stock("AAPL").build();

    let order_id = client.order(&contract).buy(1).limit(1.005).submit().await.expect("submit failed");

    let outcome = client.wait_for_fill(order_id, Duration::from_secs(10)).await;
    if !matches!(outcome, Ok(OrderOutcome::Rejected(_))) {
        let _ = client.cancel_order(order_id).await;
    }
    match outcome.expect("wait failed") {
        OrderOutcome::Rejected(notice) => assert_eq!(notice.code, 110, "{notice}"),
        other => panic!("an off-tick price should be rejected: {other:?}"),
    }
}

// #951: a market fill reports Filled with nothing remaining. Flattens only a
// fill; anything else cancels the buy, so a failure never leaves a position.
#[tokio::test]
#[serial(orders)]
async fn wait_for_fill_reports_es_market_fill() {
    require_globex_open();
    let (client, _client_id) = connect().await;
    let contract = front_month_es(&client).await;

    let order_id = client.order(&contract).buy(1).market().submit().await.expect("buy failed");

    let outcome = client.wait_for_fill(order_id, Duration::from_secs(15)).await;
    if matches!(outcome, Ok(OrderOutcome::Filled(_))) {
        flatten(&client, &contract).await;
    } else {
        let _ = client.cancel_order(order_id).await;
    }
    match outcome.expect("wait failed") {
        OrderOutcome::Filled(status) => {
            assert_eq!(status.remaining, 0.0);
            assert_eq!(status.filled, 1.0);
        }
        other => panic!("market order should fill: {other:?}"),
    }
}

// A held order (`transmit` false) gets no frame and no list row, outlives its
// connection, and its cancel discards it (live: 2026-11-28, server 223, and
// 2026-12-29, server 228). A listing sent within 100 ms of the placement can
// draw a status-only `ApiPending`, so the first listing waits. The assertions
// follow the cancels, so a failed one leaves no order held.
#[tokio::test]
#[serial(orders)]
async fn held_order_survives_reconnect_and_cancel_discards_it() {
    let client_id = ClientId::get();
    let client = ibapi_integration_async::connect(&client_id).await;
    let contract = Contract::stock("AAPL").build();
    let order_id = client.next_order_id();
    let mut order = limit_order(Action::Buy, 1.0, 1.0);
    order.transmit = false;

    let mut placed = client.place_order(order_id, &contract, &order).await.expect("place_order failed");
    let frame = timeout(Duration::from_secs(3), placed.next()).await;
    let listed = open_order_ids(&client).await;
    drop(placed);
    client.disconnect().await;
    // The gap the reconnect was observed with.
    tokio::time::sleep(Duration::from_secs(3)).await;

    let client = ibapi_integration_async::connect(&client_id).await;
    let listed_again = open_order_ids(&client).await;
    let first = cancel_replies(&client, order_id).await;
    // The listing also reads past the 161 that follows the 202.
    let listed_after = open_order_ids(&client).await;
    let second = cancel_replies(&client, order_id).await;

    assert!(frame.is_err(), "a held order got a frame: {frame:?}");
    for ids in [listed, listed_again, listed_after] {
        assert!(!ids.contains(&order_id), "held order {order_id} is listed: {ids:?}");
    }
    match first.as_slice() {
        [Ok(SubscriptionItem::Data(CancelOrder::OrderStatus(status))), Ok(SubscriptionItem::Notice(notice))] => {
            assert_eq!(status.order_id, order_id);
            assert_eq!(status.status, OrderStatusKind::Cancelled);
            assert_ne!(status.perm_id, 0);
            assert_eq!(notice.cancel_reply(), Some(CancelReply::Cancelled { discarded: true }), "{notice}");
        }
        other => panic!("expected Cancelled then 202: {other:?}"),
    }
    match second.as_slice() {
        [Err(Error::Notice(notice))] => assert_eq!(
            notice.cancel_reply(),
            Some(CancelReply::InState {
                state: Some(OrderStatusKind::Cancelled)
            }),
            "{notice}"
        ),
        other => panic!("expected 10148 state Cancelled: {other:?}"),
    }
}

/// The order ids `open_orders` names, in open-order rows or statuses.
async fn open_order_ids(client: &Client) -> Vec<i32> {
    let mut subscription = client.open_orders().await.expect("open_orders failed");
    let mut ids = Vec::new();
    while let Some(item) = timeout(Duration::from_secs(10), subscription.next())
        .await
        .expect("open_orders did not end")
    {
        match item.expect("open_orders item") {
            SubscriptionItem::Data(Orders::OpenOrder(data)) => ids.push(data.order.order_id),
            SubscriptionItem::Data(Orders::OrderStatus(status)) => ids.push(status.order_id),
            _ => {}
        }
    }
    ids
}

/// Everything a cancel's subscription yields until it ends.
async fn cancel_replies(client: &Client, order_id: i32) -> Vec<Result<SubscriptionItem<CancelOrder>, Error>> {
    let mut subscription = client.cancel_order(order_id).await.expect("cancel_order failed");
    let mut items = Vec::new();
    while let Some(item) = timeout(Duration::from_secs(10), subscription.next()).await.expect("cancel did not end") {
        items.push(item);
    }
    items
}
