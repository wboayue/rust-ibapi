use futures::StreamExt;
use ibapi::contracts::{Contract, Currency, Exchange, OptionRight, SecurityType, Symbol};
use ibapi::subscriptions::SubscriptionItemStreamExt;
use ibapi::subscriptions::{Drained, SubscriptionItem};
use ibapi::Error;
use ibapi_integration_async::{connect, read_to_terminal};
use ibapi_test::{yyyymm_months_from_now, ClientId, AAPL_CON_ID};
use serial_test::serial;

#[tokio::test]
async fn contract_details_stock() {
    let client_id = ClientId::get();
    let client = connect(&client_id).await;

    let contract = Contract::stock("AAPL").build();
    let details = client.contract_details(&contract).fetch().await.expect("contract_details failed");

    assert!(!details.is_empty());
    assert_eq!(details[0].contract.symbol.0, "AAPL");
}

#[tokio::test]
async fn contract_details_subscribe_matches_fetch() {
    let client_id = ClientId::get();
    let client = connect(&client_id).await;
    let contract = Contract::stock("AAPL").build();

    let collected = client.contract_details(&contract).fetch().await.expect("contract_details failed");

    let request = client.contract_details(&contract);
    let request_id = request.request_id();
    let mut subscription = request.subscribe().await.expect("subscribe failed");
    assert_eq!(subscription.request_id(), Some(request_id));

    let mut streamed = Vec::new();
    while let Some(item) = subscription.next().await {
        match item.expect("stream item") {
            SubscriptionItem::Data(details) => streamed.push(details.contract.contract_id),
            SubscriptionItem::Gap(gap) => panic!("unexpected gap: {gap}"),
            SubscriptionItem::Notice(notice) => eprintln!("notice: {notice}"),
        }
    }

    let collected: Vec<i32> = collected.iter().map(|d| d.contract.contract_id).collect();
    assert!(!streamed.is_empty());
    assert_eq!(streamed, collected);
}

#[tokio::test]
async fn contract_details_subscribe_early_drop_leaves_client_usable() {
    let client_id = ClientId::get();
    let client = connect(&client_id).await;

    let broad = spy_calls_one_month();

    let subscription = client.contract_details(&broad).subscribe().await.expect("subscribe failed");
    let mut data = subscription.filter_data();
    for _ in 0..5 {
        data.next().await.expect("a row").expect("row");
    }
    drop(data); // writes cancelContractData

    let details = client
        .contract_details(&Contract::stock("AAPL").build())
        .fetch()
        .await
        .expect("client unusable after early drop");
    assert!(!details.is_empty());
}

/// SPY calls for one expiry month two months out: several hundred rows, which
/// TWS prepares in full before sending.
fn spy_calls_one_month() -> Contract {
    Contract {
        symbol: Symbol::from("SPY"),
        security_type: Some(SecurityType::Option),
        exchange: Exchange::from("SMART"),
        currency: Currency::from("USD"),
        last_trade_date_or_contract_month: Some(yyyymm_months_from_now(2).parse().expect("YYYYMM")),
        right: Some(OptionRight::Call),
        ..Default::default()
    }
}

#[tokio::test]
async fn contract_details_subscribe_buffer_limit_fails_a_stalled_reader() {
    let client_id = ClientId::get();
    let client = connect(&client_id).await;

    let mut subscription = client
        .contract_details(&spy_calls_one_month())
        .buffer_limit(5)
        .subscribe()
        .await
        .expect("subscribe failed");
    tokio::time::sleep(std::time::Duration::from_secs(2)).await; // stall: let TWS send far more than 5 rows

    let (rows, outcome) = read_to_terminal(&mut subscription).await;
    // At least the 5 queued rows; more if TWS was still sending when the
    // reader woke and freed slots before the overflow.
    assert!(rows >= 5, "every queued row is delivered before the error, got {rows}");
    assert!(matches!(outcome, Some(Err(Error::BufferLimitExceeded { limit: 5 }))), "got {outcome:?}");
}

#[tokio::test]
async fn contract_details_subscribe_cancel_and_drain_ends() {
    // Observed live: TWS sends the rest of the result after the cancel, then
    // the end marker, so the drain ends with `Ended`.
    let client_id = ClientId::get();
    let client = connect(&client_id).await;

    let mut subscription = client
        .contract_details(&spy_calls_one_month())
        .subscribe()
        .await
        .expect("subscribe failed");
    for _ in 0..3 {
        subscription.next().await.expect("a row").expect("row");
    }

    let timeout = std::time::Duration::from_secs(30);
    let outcome = subscription.cancel_and_drain(timeout).await.expect("drain failed");
    assert_eq!(outcome, Drained::Ended);
}

#[tokio::test]
async fn contract_details_bond() {
    // TWS answers bond queries with BondContractData (msg 18); until #876's fix
    // every row was dropped and this returned an empty Vec.
    let client_id = ClientId::get();
    let client = connect(&client_id).await;

    let bonds = Contract {
        symbol: Symbol::from("AAPL"),
        security_type: Some(SecurityType::Bond),
        exchange: Exchange::from("SMART"),
        currency: Currency::from("USD"),
        ..Default::default()
    };

    let details = client.contract_details(&bonds).fetch().await.expect("contract_details failed");

    assert!(!details.is_empty(), "bond query returned no rows");
    assert!(details.iter().all(|d| d.contract.security_type == Some(SecurityType::Bond)));
}

#[tokio::test]
async fn contract_details_futures() {
    let client_id = ClientId::get();
    let client = connect(&client_id).await;

    let contract = Contract::futures("ES").next_quarter().on_exchange("CME").build();
    let details = client.contract_details(&contract).fetch().await.expect("contract_details failed");

    assert!(!details.is_empty());
    assert_eq!(details[0].contract.symbol.0, "ES");
}

#[tokio::test]
async fn contract_details_continuous_futures() {
    let client_id = ClientId::get();
    let client = connect(&client_id).await;

    let contract = Contract::continuous_futures("ES").on_exchange("CME").build();
    let details = client.contract_details(&contract).fetch().await.expect("contract_details failed");

    assert!(!details.is_empty());
    assert_eq!(details[0].contract.symbol.0, "ES");
}

#[tokio::test]
async fn front_month_resolves_the_future() {
    let client_id = ClientId::get();
    let client = connect(&client_id).await;

    let es = Contract::continuous_futures("ES").on_exchange("CME").build();
    let front = client.front_month(&es).await.expect("front_month failed");

    assert_eq!(front.contract.symbol.0, "ES");
    assert_eq!(front.contract.security_type, Some(SecurityType::Future));
    assert!(front.contract.contract_id > 0);
}

#[tokio::test]
async fn contract_details_forex() {
    let client_id = ClientId::get();
    let client = connect(&client_id).await;

    let contract = Contract::forex("EUR", "USD").build();
    let details = client.contract_details(&contract).fetch().await.expect("contract_details failed");

    assert!(!details.is_empty());
    assert_eq!(details[0].contract.security_type, Some(SecurityType::ForexPair));
}

#[tokio::test]
#[serial(matching_symbols)]
async fn matching_symbols_exact() {
    let client_id = ClientId::get();
    let client = connect(&client_id).await;

    let symbols = client.matching_symbols("AAPL").await.expect("matching_symbols failed");

    assert!(!symbols.is_empty());
    assert!(symbols.iter().any(|s| s.contract.symbol.0 == "AAPL"));
}

#[tokio::test]
#[serial(matching_symbols)]
async fn matching_symbols_partial() {
    let client_id = ClientId::get();
    let client = connect(&client_id).await;

    let symbols = client.matching_symbols("Micro").await.expect("matching_symbols failed");

    assert!(!symbols.is_empty());
}

#[tokio::test]
async fn market_rule_returns_increments() {
    let client_id = ClientId::get();
    let client = connect(&client_id).await;

    let rule = client.market_rule(26).await.expect("market_rule failed");

    assert!(!rule.price_increments.is_empty());
}

#[tokio::test]
async fn option_chain_returns_data() {
    let client_id = ClientId::get();
    let client = connect(&client_id).await;

    // Get AAPL contract_id first
    let contract = Contract::stock("AAPL").build();
    let details = client.contract_details(&contract).fetch().await.expect("contract_details failed");
    let con_id = details[0].contract.contract_id;

    let mut subscription = client
        .option_chain("AAPL", SecurityType::Stock, con_id)
        .subscribe()
        .await
        .expect("option_chain failed");

    let chain = (&mut subscription)
        .filter_data()
        .next()
        .await
        .expect("expected at least one option chain result")
        .expect("option chain subscription error");
    assert!(!chain.expirations.is_empty());
    assert!(!chain.strikes.is_empty());
}

#[tokio::test]
async fn option_chain_request_id_and_buffer_limit_read_to_end() {
    let client_id = ClientId::get();
    let client = connect(&client_id).await;

    let request = client.option_chain("AAPL", SecurityType::Stock, AAPL_CON_ID).buffer_limit(256);
    assert!(request.request_id() > 0, "request id is known before sending");

    let mut subscription = request.subscribe().await.expect("option_chain failed");
    let (chains, outcome) = read_to_terminal(&mut subscription).await;
    // A reader that keeps up never hits the cap; the stream ends on TWS's end marker.
    assert!(outcome.is_none(), "got {outcome:?}");
    assert!(chains > 0, "expected at least one chain");
}

#[tokio::test]
async fn option_chain_buffer_limit_fails_a_stalled_reader() {
    let client_id = ClientId::get();
    let client = connect(&client_id).await;

    let mut subscription = client
        .option_chain("AAPL", SecurityType::Stock, AAPL_CON_ID)
        .buffer_limit(3)
        .subscribe()
        .await
        .expect("option_chain failed");
    tokio::time::sleep(std::time::Duration::from_secs(2)).await; // stall: AAPL lists far more than 3 exchanges

    let (chains, outcome) = read_to_terminal(&mut subscription).await;
    assert!(chains >= 3, "every queued chain is delivered before the error, got {chains}");
    assert!(matches!(outcome, Some(Err(Error::BufferLimitExceeded { limit: 3 }))), "got {outcome:?}");
}
