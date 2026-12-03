use futures::StreamExt;
use ibapi::contracts::Contract;
use ibapi::market_data::historical::{BarSize, Duration};
use ibapi_integration_async::connect;
use ibapi_test::ClientId;

#[tokio::test]
async fn concurrent_contract_details() {
    let client_id = ClientId::get();
    let client = connect(&client_id).await;

    let aapl = Contract::stock("AAPL").build();
    let msft = Contract::stock("MSFT").build();
    let tsla = Contract::stock("TSLA").build();

    let (r1, r2, r3) = tokio::join!(
        client.contract_details(&aapl).fetch(),
        client.contract_details(&msft).fetch(),
        client.contract_details(&tsla).fetch(),
    );

    let d1 = r1.expect("AAPL contract_details failed");
    let d2 = r2.expect("MSFT contract_details failed");
    let d3 = r3.expect("TSLA contract_details failed");

    assert!(!d1.is_empty());
    assert!(!d2.is_empty());
    assert!(!d3.is_empty());
    assert_eq!(d1[0].contract.symbol.0, "AAPL");
    assert_eq!(d2[0].contract.symbol.0, "MSFT");
    assert_eq!(d3[0].contract.symbol.0, "TSLA");
}

#[tokio::test]
async fn concurrent_historical_data() {
    let client_id = ClientId::get();
    let client = connect(&client_id).await;

    let aapl = Contract::stock("AAPL").build();
    let msft = Contract::stock("MSFT").build();

    let (r1, r2) = tokio::join!(
        client.historical_data(&aapl, BarSize::Day).duration(Duration::days(5)).fetch(),
        client.historical_data(&msft, BarSize::Day).duration(Duration::days(5)).fetch(),
    );

    let d1 = r1.expect("AAPL historical_data failed");
    let d2 = r2.expect("MSFT historical_data failed");

    assert!(!d1.bars.is_empty());
    assert!(!d2.bars.is_empty());
}

#[tokio::test]
async fn concurrent_subscriptions() {
    let client_id = ClientId::get();
    let client = connect(&client_id).await;

    let aapl = Contract::stock("AAPL").build();
    let msft = Contract::stock("MSFT").build();

    let mut sub1 = client.market_data(&aapl).subscribe().await.expect("AAPL market_data failed");

    let mut sub2 = client.market_data(&msft).subscribe().await.expect("MSFT market_data failed");

    let timeout = tokio::time::Duration::from_secs(15);
    let (r1, r2) = tokio::join!(tokio::time::timeout(timeout, sub1.next()), tokio::time::timeout(timeout, sub2.next()),);

    // At least one subscription should produce data
    let got_aapl = matches!(r1, Ok(Some(_)));
    let got_msft = matches!(r2, Ok(Some(_)));
    assert!(got_aapl || got_msft, "expected at least one subscription to produce data");
}

#[tokio::test]
async fn sequential_connect_disconnect() {
    // First connection
    let client_id1 = ClientId::get();
    let client1 = connect(&client_id1).await;

    let time1 = client1.server_time().await.expect("first server_time failed");
    assert!(time1.year() >= 2025);

    // Drop first connection
    drop(client1);
    drop(client_id1);

    // Brief pause to ensure disconnect
    tokio::time::sleep(tokio::time::Duration::from_millis(500)).await;

    // Second connection with new ID
    let client_id2 = ClientId::get();
    let client2 = connect(&client_id2).await;

    let time2 = client2.server_time().await.expect("second server_time failed");
    assert!(time2.year() >= 2025);
}
