#![allow(clippy::uninlined_format_args)]
//! Async historical midpoint ticks example
//!
//! This example demonstrates how to retrieve historical midpoint tick data
//! using the async API.
//!
//! # Usage
//!
//! Make sure IB Gateway or TWS is running with API connections enabled, then run:
//!
//! ```bash
//! cargo run --example async_historical_ticks_mid_point
//! ```
//!
//! # Configuration
//!
//! - Adjust the connection address if needed (default: 127.0.0.1:4002)
//! - Change the contract and time range as desired

use std::sync::Arc;

use ibapi::prelude::*;
use time::{Duration, OffsetDateTime};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    env_logger::init();

    // Connect to IB Gateway (port 4002) or TWS (port 7497)
    let client = Arc::new(Client::connect("127.0.0.1:4002", 100).await?);
    println!("Connected to IB Gateway");

    // Create contract for highly liquid forex pair
    let contract = Contract::forex("EUR", "USD").build();

    println!("\nRetrieving historical midpoint ticks for EUR/USD");

    // The first ticks after a start three days back: IBKR keeps limited tick
    // history, and three days back always reaches an open forex session.
    let start = OffsetDateTime::now_utc() - Duration::days(3);
    let number_of_ticks = 1000; // Max 1000 ticks per request
    let trading_hours = TradingHours::Extended; // Include all hours for forex

    let ticks = client
        .historical_ticks(&contract)
        .starting(start)
        .trading_hours(trading_hours)
        .count(number_of_ticks)
        .mid_point()
        .await?;

    println!("Starting at: {}", start);
    println!("\nTime                     | Midpoint Price");
    println!("-------------------------|---------------");

    let mut tick_count = 0;
    let mut prices = Vec::new();

    // Process all historical ticks
    for tick in &ticks {
        tick_count += 1;
        prices.push(tick.price);

        // Format timestamp
        let time_str = format!("{}", tick.time);

        println!("{} | {:.5}", time_str, tick.price);

        // Show statistics every 20 ticks
        if tick_count % 20 == 0 {
            let min_price = prices.iter().fold(f64::INFINITY, |a, &b| a.min(b));
            let max_price = prices.iter().fold(f64::NEG_INFINITY, |a, &b| a.max(b));
            let avg_price = prices.iter().sum::<f64>() / prices.len() as f64;

            println!("\n--- Stats after {} ticks ---", tick_count);
            println!("Min: {:.5}, Max: {:.5}, Avg: {:.5}", min_price, max_price, avg_price);
            println!("Spread: {:.5} pips\n", (max_price - min_price) * 10000.0);
        }
    }

    // Final statistics
    if !prices.is_empty() {
        let min_price = prices.iter().fold(f64::INFINITY, |a, &b| a.min(b));
        let max_price = prices.iter().fold(f64::NEG_INFINITY, |a, &b| a.max(b));
        let avg_price = prices.iter().sum::<f64>() / prices.len() as f64;

        // Calculate simple volatility (standard deviation)
        let variance = prices.iter().map(|&price| (price - avg_price).powi(2)).sum::<f64>() / prices.len() as f64;
        let std_dev = variance.sqrt();

        println!("\n========== Summary ==========");
        println!("Total midpoint ticks: {tick_count:?}");
        println!("Price range: {:.5} - {:.5}", min_price, max_price);
        println!("Average price: {:.5}", avg_price);
        println!("Range in pips: {:.1}", (max_price - min_price) * 10000.0);
        println!("Standard deviation: {:.5}", std_dev);
        println!("Volatility (pips): {:.1}", std_dev * 10000.0);
    }

    // Example 2: The most recent midpoint ticks, anchored at now (IBKR needs a start or an end)
    println!("\n\nExample 2: Recent midpoint ticks");
    let contract2 = Contract::stock("AAPL").build();

    let recent_ticks = client
        .historical_ticks(&contract2)
        .ending(OffsetDateTime::now_utc())
        .count(100)
        .mid_point()
        .await?;

    println!("\nLast 10 midpoint ticks for AAPL:");
    println!("Time                     | Midpoint Price");
    println!("-------------------------|---------------");

    // Show last 10 ticks
    for tick in recent_ticks.iter().rev().take(10).rev() {
        let time_str = format!("{}", tick.time);
        println!("{} | ${:.2}", time_str, tick.price);
    }

    println!("\nExample completed!");
    Ok(())
}
