#![allow(clippy::uninlined_format_args)]
use futures::StreamExt;
use ibapi::scanner::ScannerSubscription;
use ibapi::subscriptions::SubscriptionItemStreamExt;
use ibapi::Client;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    env_logger::init();

    // Connect to IB Gateway or TWS
    let client = Client::connect("127.0.0.1:4002", 100).await?;

    println!("=== Market Scanner Subscription ===");

    // Create scanner subscription for top percentage gainers
    let subscription = ScannerSubscription {
        number_of_rows: Some(10),
        location_code: Some("STK.US.MAJOR".to_string()),
        above_price: Some(5.0),
        below_price: Some(1000.0),
        above_volume: Some(100000),
        ..ScannerSubscription::new("STK", "TOP_PERC_GAIN")
    };

    println!("Scanning for top percentage gainers...");
    println!("Criteria:");
    println!("  - US Major stocks");
    println!("  - Price between $5 and $1000");
    println!("  - Volume above 100,000");
    println!("  - Top 10 results");

    let scanner_results = client.scanner_subscription(&subscription).await?;

    println!("\nScanning market... (Press Ctrl+C to stop)");

    let mut scanner_results = scanner_results.filter_data();
    while let Some(result) = scanner_results.next().await {
        match result {
            Ok(scanner_data_list) => {
                println!("\n=== Scanner Results ===");
                for data in scanner_data_list {
                    println!("\nRank #{}", data.rank);
                    println!("Symbol: {}", data.contract.symbol);
                    println!("Exchange: {}", data.contract.exchange);
                    println!("Currency: {}", data.contract.currency);
                    // A scanner row carries no long name, industry or other details;
                    // request them with `client.contract_details(&data.contract)`.
                    if let Some(market_name) = &data.market_name {
                        println!("Market Name: {}", market_name);
                    }
                    if let Some(combo_key) = &data.combo_key {
                        println!("Combo Key: {}", combo_key);
                    }
                }
            }
            Err(e) => {
                eprintln!("Error: {e:?}");
                break;
            }
        }
    }

    Ok(())
}
