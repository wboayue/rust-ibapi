use std::time::{Duration, Instant};

use ibapi::client::blocking::{Client, Subscription};
use ibapi::contracts::Contract;
use ibapi::notices::{CancelReply, NoticeCategory};
use ibapi::orders::{
    Action, ApiOnly, BracketOrderIds, CancelOrder, ExecutionFilter, Order, OrderOutcome, OrderStatusKind, OrderType, OrderUpdate, Orders, PlaceOrder,
};
use ibapi::subscriptions::SubscriptionItem;
use ibapi::Error;
use ibapi_test::{require_globex_open, ClientId};
use serial_test::serial;

fn connect() -> (Client, ClientId) {
    let client_id = ClientId::get();
    let client = ibapi_integration_sync::connect(&client_id);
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

fn place_bracket_order(client: &Client, contract: &Contract) -> BracketOrderIds {
    let ids = client
        .order(contract)
        .buy(1)
        .bracket()
        .entry_limit(1.0)
        .take_profit(300.0)
        .stop_loss(0.50)
        .submit_all()
        .expect("bracket order submit failed");
    std::thread::sleep(Duration::from_millis(500));
    ids
}

fn place_and_cleanup(client: &Client, contract: &Contract) -> i32 {
    let order_id = client
        .order(contract)
        .buy(1)
        .limit(1.0)
        .submit()
        .expect("placing order after cancel should succeed");
    assert!(order_id > 0, "new order id should be positive");
    let _ = client.cancel_order(order_id).expect("cleanup cancel failed");
    order_id
}

#[test]
#[serial(orders)]
fn next_valid_order_id() {
    let (client, _client_id) = connect();

    let id = client.next_valid_order_id().expect("next_valid_order_id failed");
    assert!(id > 0, "order id should be positive");
}

#[test]
#[serial(orders)]
fn open_orders() {
    let (client, _client_id) = connect();

    let subscription = client.open_orders().expect("open_orders failed");
    let _item = subscription.next_timeout(Duration::from_secs(5));
}

#[test]
#[serial(orders)]
fn all_open_orders() {
    let (client, _client_id) = connect();

    let subscription = client.all_open_orders().expect("all_open_orders failed");
    let _item = subscription.next_timeout(Duration::from_secs(5));
}

#[test]
#[serial(orders)]
fn completed_orders() {
    let (client, _client_id) = connect();

    let subscription = client.completed_orders(ApiOnly::No).expect("completed_orders failed");
    let _item = subscription.next_timeout(Duration::from_secs(5));
}

#[test]
#[serial(orders)]
fn completed_orders_api_only() {
    let (client, _client_id) = connect();

    let subscription = client.completed_orders(ApiOnly::Yes).expect("completed_orders api_only failed");
    let _item = subscription.next_timeout(Duration::from_secs(5));
}

#[test]
#[serial(orders)]
fn place_limit_buy() {
    let (client, _client_id) = connect();

    let contract = Contract::stock("AAPL").build();
    let order = limit_order(Action::Buy, 1.0, 1.0); // Far below market

    let order_id = client.next_order_id();
    let subscription = client.place_order(order_id, &contract, &order).expect("place_order failed");

    // Should receive order status
    let item = subscription.next_timeout(Duration::from_secs(10));
    assert!(item.is_some(), "expected order status update");

    // Cancel the order
    let _ = client.cancel_order(order_id).expect("cancel_order failed");
}

/// An order with a live `place_order` subscription still answers this
/// client's open-orders requests (#1033).
#[test]
#[serial(orders)]
fn open_orders_include_order_with_live_subscription() {
    let (client, _client_id) = connect();

    let contract = Contract::stock("AAPL").build();
    let order = limit_order(Action::Buy, 1.0, 1.0); // Far below market

    let order_id = client.next_order_id();
    let subscription = client.place_order(order_id, &contract, &order).expect("place_order failed");
    // Until TWS acknowledges the order, an open-orders reply can predate it.
    let acknowledged = std::iter::from_fn(|| subscription.next_timeout(Duration::from_secs(10)))
        .any(|item| matches!(item, Ok(SubscriptionItem::Data(PlaceOrder::OpenOrder(_)))));
    assert!(acknowledged, "no OpenOrder for order {order_id}");

    for name in ["open_orders", "all_open_orders"] {
        let reply = match name {
            "open_orders" => client.open_orders(),
            _ => client.all_open_orders(),
        };
        let rows = reply
            .unwrap_or_else(|e| panic!("{name} failed: {e}"))
            .collect_to_end_within(Duration::from_secs(10))
            .unwrap_or_else(|e| panic!("{name} did not end: {e}"));
        let found = rows
            .iter()
            .any(|row| matches!(row, Orders::OpenOrder(data) if data.order.order_id == order_id && data.order.client_id == client.client_id()));
        assert!(found, "{name} is missing order {order_id}: {rows:?}");
    }

    let _ = client.cancel_order(order_id).expect("cancel_order failed");
}

#[test]
#[serial(orders)]
fn place_limit_sell() {
    let (client, _client_id) = connect();

    let contract = Contract::stock("AAPL").build();
    let order = limit_order(Action::Sell, 1.0, 9999.0); // Far above market

    let order_id = client.next_order_id();
    let subscription = client.place_order(order_id, &contract, &order).expect("place_order failed");

    let item = subscription.next_timeout(Duration::from_secs(10));
    assert!(item.is_some(), "expected order status update");

    let _ = client.cancel_order(order_id).expect("cancel_order failed");
}

#[test]
#[serial(orders)]
fn cancel_order_succeeds() {
    let (client, _client_id) = connect();

    let contract = Contract::stock("AAPL").build();
    let order = limit_order(Action::Buy, 1.0, 1.0);

    let order_id = client.next_order_id();
    let _subscription = client.place_order(order_id, &contract, &order).expect("place_order failed");

    std::thread::sleep(Duration::from_millis(500));

    let cancel_sub = client.cancel_order(order_id).expect("cancel_order failed");
    let _item = cancel_sub.next_timeout(Duration::from_secs(10));
}

#[test]
#[serial(orders)]
fn global_cancel() {
    let (client, _client_id) = connect();

    client.global_cancel().expect("global_cancel failed");
}

#[test]
#[serial(orders)]
fn order_builder_limit() {
    let (client, _client_id) = connect();

    let contract = Contract::stock("AAPL").build();

    let order_id = client.order(&contract).buy(1).limit(1.0).submit().expect("order builder submit failed");

    assert!(order_id > 0, "order id should be positive");

    // Cancel the placed order
    let _ = client.cancel_order(order_id).expect("cancel_order failed");
}

// Regression test for https://github.com/wboayue/rust-ibapi/issues/426
#[test]
#[serial(orders)]
fn cancel_bracket_order() {
    let (client, _client_id) = connect();
    let contract = Contract::stock("AAPL").build();
    let ids = place_bracket_order(&client, &contract);

    let cancel_sub = client.cancel_order(ids.parent).expect("cancel_order failed");

    // TWS may push the parent's current working status (Submitted / PendingCancel)
    // before the terminal Cancelled confirmation, so drain status updates until
    // cancellation is observed rather than asserting on the first item.
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut cancelled = false;
    while let Some(remaining) = deadline.checked_duration_since(Instant::now()) {
        let Some(item) = cancel_sub.next_timeout(remaining) else {
            break; // timed out
        };
        match item.expect("cancel subscription error") {
            SubscriptionItem::Data(CancelOrder::OrderStatus(s)) => {
                if matches!(
                    s.status,
                    OrderStatusKind::Cancelled | OrderStatusKind::ApiCancelled | OrderStatusKind::Inactive
                ) {
                    cancelled = true;
                    break;
                }
                // ignore transitional statuses (Submitted, PreSubmitted, PendingCancel, ...)
            }
            SubscriptionItem::Gap(gap) => panic!("unexpected gap: {gap}"),
            SubscriptionItem::Notice(n) => {
                // Only a cancellation confirmation (code 202) counts; an unrelated
                // warning could otherwise mask a failed cancel.
                if n.category() == NoticeCategory::Cancellation {
                    cancelled = true;
                    break;
                }
            }
        }
    }
    assert!(cancelled, "parent order should be cancelled");
}

// Regression test for https://github.com/wboayue/rust-ibapi/issues/426
#[test]
#[serial(orders)]
fn cancel_bracket_order_then_place_new_order() {
    let (client, _client_id) = connect();
    let contract = Contract::stock("AAPL").build();
    let ids = place_bracket_order(&client, &contract);

    let _cancel_sub = client.cancel_order(ids.parent).expect("cancel_order failed");
    std::thread::sleep(Duration::from_millis(500));

    place_and_cleanup(&client, &contract);
}

// Regression test for https://github.com/wboayue/rust-ibapi/issues/426
#[test]
#[serial(orders)]
fn global_cancel_bracket_order_then_place_new_order() {
    let (client, _client_id) = connect();
    let contract = Contract::stock("AAPL").build();
    place_bracket_order(&client, &contract);

    client.global_cancel().expect("global_cancel failed");
    std::thread::sleep(Duration::from_millis(500));

    place_and_cleanup(&client, &contract);
}

#[test]
#[serial(orders)]
fn executions_returns_subscription() {
    let (client, _client_id) = connect();

    let subscription = client.executions(ExecutionFilter::default()).expect("executions failed");
    let _item = subscription.next_timeout(Duration::from_secs(5));
}

#[test]
#[serial(orders)]
fn place_pegged_to_benchmark() {
    let (client, _client_id) = connect();

    let contract = Contract::stock("AAPL").build();

    let details = client.contract_details(&contract).fetch().expect("contract_details failed");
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
    let subscription = client.place_order(order_id, &contract, &order).expect("place_order failed");

    let mut acknowledged = false;
    while let Some(result) = subscription.next_timeout(Duration::from_secs(5)) {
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

    let _ = client.cancel_order(order_id);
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
fn front_month_es(client: &Client) -> Contract {
    let query = Contract::futures("ES").on_exchange("CME").any_month().build();
    let details = client.contract_details(&query).fetch().expect("contract_details failed");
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
fn observe_execution_then_commission(sub: &Subscription<PlaceOrder>) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut execution_id: Option<String> = None;
    let mut commission_id: Option<String> = None;
    while execution_id.is_none() || commission_id.is_none() {
        match sub.next_timeout(deadline.saturating_duration_since(Instant::now())) {
            Some(Ok(SubscriptionItem::Data(PlaceOrder::ExecutionData(exec)))) => execution_id = Some(exec.execution.execution_id),
            Some(Ok(SubscriptionItem::Data(PlaceOrder::CommissionAndFeesReport(report)))) => commission_id = Some(report.execution_id),
            Some(Ok(_)) => continue,
            Some(Err(e)) => return Err(format!("subscription error: {e}")),
            // A commission that reached TWS's wire before its execution is dropped
            // by routing (#788), so that ordering shows up here as a missing commission.
            None => {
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
fn flatten(client: &Client, contract: &Contract) {
    let sell_id = client.next_order_id();
    let sell = client
        .place_order(sell_id, contract, &market_order(Action::Sell, 1.0))
        .expect("sell failed");
    let deadline = Instant::now() + Duration::from_secs(15);
    while let Some(item) = sell.next_timeout(deadline.saturating_duration_since(Instant::now())) {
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
#[test]
#[serial(orders)]
fn es_fill_delivers_execution_then_commission() {
    require_globex_open();
    let (client, _client_id) = connect();
    let contract = front_month_es(&client);

    let order_id = client.next_order_id();
    let sub = client
        .place_order(order_id, &contract, &market_order(Action::Buy, 1.0))
        .expect("buy failed");

    let outcome = observe_execution_then_commission(&sub);
    flatten(&client, &contract);
    if let Err(reason) = outcome {
        panic!("{reason}");
    }
}

// #842: TWS accepts the attached-orders encoding. It resolves the children from
// its order presets, so the outcome depends on the account: with presets, child
// OpenOrders point back at the parent; without, TWS discards the parent with 10355.
// Either proves the request was read; a malformed one gets 320 instead.
#[test]
#[serial(orders)]
fn preset_attached_orders_accepted() {
    let (client, _client_id) = connect();
    let contract = Contract::stock("AAPL").build();
    let updates = client.order_update_stream().expect("order_update_stream failed");

    let ids = client
        .order(&contract)
        .buy(1)
        .limit(1.0)
        .preset_stop_loss()
        .preset_profit_taker()
        .submit()
        .expect("preset attached orders submit failed");
    let (stop_loss, profit_taker) = (ids.stop_loss.expect("stop-loss id"), ids.profit_taker.expect("profit-taker id"));
    let children = [stop_loss, profit_taker];

    let deadline = Instant::now() + Duration::from_secs(15);
    let outcome = loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let item = updates.next_timeout(remaining).expect("no attach outcome within 15s");
        match item.expect("order update stream error") {
            SubscriptionItem::Data(OrderUpdate::OpenOrder(o)) if children.contains(&o.order.order_id) => {
                assert_eq!(o.order.parent_id, ids.parent, "child should point at the parent");
                break "attached";
            }
            SubscriptionItem::Notice(n) if n.request_id == Some(ids.parent) => match n.code {
                10355 => break "no preset",
                320 => panic!("TWS could not read the attached-orders request: {n:?}"),
                _ => {}
            },
            _ => {}
        }
    };
    println!("preset attached orders: {outcome}");

    let _ = client.cancel_order(ids.parent);
}

// #951: a working order times out with its latest status; once cancelled, a
// second wait reports it ended. Asserts after the cancel, so a failure never
// leaves the order working.
#[test]
#[serial(orders)]
fn wait_for_fill_times_out_then_ends_after_cancel() {
    let (client, _client_id) = connect();
    let contract = Contract::stock("AAPL").build();

    let order_id = client.order(&contract).buy(1).limit(1.0).submit().expect("submit failed");

    let working = client.wait_for_fill(order_id, Duration::from_secs(3));
    let _cancellation = client.cancel_order(order_id).expect("cancel_order failed");
    let ended = client.wait_for_fill(order_id, Duration::from_secs(10));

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
#[test]
#[serial(orders)]
fn wait_for_fill_reports_rejection_without_status() {
    let (client, _client_id) = connect();
    let contract = Contract::stock("AAPL").build();

    let order_id = client.order(&contract).buy(1).limit(1.005).submit().expect("submit failed");

    let outcome = client.wait_for_fill(order_id, Duration::from_secs(10));
    if !matches!(outcome, Ok(OrderOutcome::Rejected(_))) {
        let _ = client.cancel_order(order_id);
    }
    match outcome.expect("wait failed") {
        OrderOutcome::Rejected(notice) => assert_eq!(notice.code, 110, "{notice}"),
        other => panic!("an off-tick price should be rejected: {other:?}"),
    }
}

// #951: a market fill reports Filled with nothing remaining. Flattens only a
// fill; anything else cancels the buy, so a failure never leaves a position.
#[test]
#[serial(orders)]
fn wait_for_fill_reports_es_market_fill() {
    require_globex_open();
    let (client, _client_id) = connect();
    let contract = front_month_es(&client);

    let order_id = client.order(&contract).buy(1).market().submit().expect("buy failed");

    let outcome = client.wait_for_fill(order_id, Duration::from_secs(15));
    if matches!(outcome, Ok(OrderOutcome::Filled(_))) {
        flatten(&client, &contract);
    } else {
        let _ = client.cancel_order(order_id);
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
// connection, and its cancel discards it
// (docs/wire-facts/orders.md#held-orders-listings-cancel-sequence-other-clients-release).
// A listing sent within 100 ms of the placement can draw a status-only
// `ApiPending`, so the first listing waits. The frame and listing assertions
// follow the cancels, so a wrong answer leaves no order held. A failed listing
// or reconnect before the first cancel still does.
#[test]
#[serial(orders)]
fn held_order_survives_reconnect_and_cancel_discards_it() {
    let client_id = ClientId::get();
    let client = ibapi_integration_sync::connect(&client_id);
    let contract = Contract::stock("AAPL").build();
    let order_id = client.next_order_id();
    let mut order = limit_order(Action::Buy, 1.0, 1.0);
    order.transmit = false;

    let placed = client.place_order(order_id, &contract, &order).expect("place_order failed");
    let frame = placed.next_timeout(Duration::from_secs(3));
    let listed = open_order_ids(&client);
    drop(placed);
    client.disconnect();
    // The gap the reconnect was observed with.
    std::thread::sleep(Duration::from_secs(3));

    let client = ibapi_integration_sync::connect(&client_id);
    let listed_again = open_order_ids(&client);
    let first = cancel_replies(&client, order_id);
    // The listing also reads past the 161 that follows the 202.
    let listed_after = open_order_ids(&client);
    let second = cancel_replies(&client, order_id);

    assert!(frame.is_none(), "a held order got a frame: {frame:?}");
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
fn open_order_ids(client: &Client) -> Vec<i32> {
    client
        .open_orders()
        .expect("open_orders failed")
        .collect_to_end_within(Duration::from_secs(10))
        .expect("open_orders did not end")
        .into_iter()
        .map(|row| match row {
            Orders::OpenOrder(data) => data.order.order_id,
            Orders::OrderStatus(status) => status.order_id,
        })
        .collect()
}

/// Everything a cancel's subscription yields until it ends.
fn cancel_replies(client: &Client, order_id: i32) -> Vec<Result<SubscriptionItem<CancelOrder>, Error>> {
    let subscription = client.cancel_order(order_id).expect("cancel_order failed");
    let started = Instant::now();
    let items = subscription.timeout_iter(Duration::from_secs(10)).collect();
    assert!(started.elapsed() < Duration::from_secs(10), "cancel did not end");
    items
}
