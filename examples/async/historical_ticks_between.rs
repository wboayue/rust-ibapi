//! Async historical ticks between two times, and the latest ticks before a time
//!
//! `between` pages backward from the end until it has every tick in `[start, end)`; `latest`
//! fetches the latest N ticks before a time, in whole seconds. Both report how paging stopped,
//! and a failed request keeps the ticks fetched before it, complete from `from`, so the call can
//! be resumed with `between(start, from)`.
//!
//! # Usage
//!
//! Make sure IB Gateway or TWS is running with API connections enabled, then run:
//!
//! ```bash
//! cargo run --example async_historical_ticks_between
//! ```

use ibapi::prelude::*;
use time::macros::datetime;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    env_logger::init();

    let client = Client::connect("127.0.0.1:4002", 100).await?;
    let contract = Contract::stock("AAPL").build();

    // Two minutes of a past regular session. A long range on a busy contract takes many
    // back-to-back requests, and TWS answers about every 6 s after the first 20 or so.
    let start = datetime!(2026-11-25 15:00:00 UTC);
    let end = datetime!(2026-11-25 15:02:00 UTC);

    println!("=== Every midpoint in [{start}, {end}) ===");
    match client.historical_ticks(&contract).between(start, end).mid_point().await {
        Ok(midpoints) => {
            if let (Some(first), Some(last)) = (midpoints.ticks.first(), midpoints.ticks.last()) {
                println!("first {} {:.3}, last {} {:.3}", first.time, first.price, last.time, last.price);
            }
            println!(
                "{} midpoints, complete from {:?}, stopped at {:?}",
                midpoints.ticks.len(),
                midpoints.from,
                midpoints.stop
            );
        }
        Err(e) => {
            println!("{e}");
            if let Some(from) = e.from {
                println!("kept {} midpoints; resume with between({start}, {from})", e.ticks.len());
            }
        }
    }

    println!("\n=== The latest 500 trades before {end} ===");
    // `?` turns a failed request into `ibapi::Error`, dropping the ticks it kept
    let trades = client.historical_ticks(&contract).latest(500, end).last().await?;
    for trade in trades.ticks.iter().take(5) {
        println!("{} {:.2} x {} {}", trade.time, trade.price, trade.size, trade.exchange);
    }
    println!(
        "{} trades (whole seconds, so possibly more than 500) from {:?}, stopped at {:?}",
        trades.ticks.len(),
        trades.from,
        trades.stop
    );

    Ok(())
}
