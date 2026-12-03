#![allow(clippy::uninlined_format_args)]
//! Async historical schedules example
//!
//! This example demonstrates how to retrieve trading schedule information
//! for a contract using the async API. It exercises the
//! `historical_schedule` builder both without `.ending()` (anchors at
//! current time) and with `.ending(date)` (anchors at a specific end date),
//! and compares regular- with extended-hours sessions for a future.
//!
//! # Usage
//!
//! Make sure IB Gateway or TWS is running with API connections enabled, then run:
//!
//! ```bash
//! cargo run --example async_historical_schedule
//! ```
//!
//! # Configuration
//!
//! - Adjust the connection address if needed (default: 127.0.0.1:4002)
//! - Change the contract and time period as desired

use std::sync::Arc;

use ibapi::{
    contracts::{Contract, ContractBuilder},
    market_data::{historical::ToDuration, TradingHours},
    Client,
};
use time::macros::datetime;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    env_logger::init();

    // Connect to IB Gateway (port 4002) or TWS (port 7497)
    let client = Arc::new(Client::connect("127.0.0.1:4002", 102).await?);
    println!("Connected to IB Gateway");

    // Create different contract types
    let contracts = vec![
        ("AAPL", Contract::stock("AAPL").build(), "NASDAQ"),
        ("SPY", Contract::stock("SPY").build(), "NYSE"),
        ("GC", front_month(&client, "GC", "COMEX").await?, "COMEX"),
    ];

    // Request trading schedule for each contract
    for (name, contract, exchange) in contracts {
        println!("\n{name} Trading Schedule ({exchange}):");

        // Get last 30 days of trading schedule, anchored to current time
        let duration = 30.days();

        match client.historical_schedule(&contract, duration).fetch().await {
            Ok(schedule) => {
                println!("  Schedule from {} to {}", schedule.start, schedule.end);
                println!("  Timezone: {}", schedule.time_zone);

                // Show last 5 sessions
                let session_count = schedule.sessions.len();
                let sessions_to_show = session_count.min(5);

                println!("\n  Last {sessions_to_show} trading sessions:");
                for session in schedule.sessions.iter().rev().take(sessions_to_show).rev() {
                    println!("    {} - Trading: {} to {}", session.reference, session.start, session.end);
                }

                println!("  Total sessions in period: {session_count}");
            }
            Err(e) => {
                println!("  Error: {e:?}");
            }
        }

        // Small delay to avoid rate limiting
        tokio::time::sleep(tokio::time::Duration::from_millis(500)).await;
    }

    // Example with specific date range
    println!("\n\nSpecific date range example (Thanksgiving week 2023):");
    let contract = Contract::stock("AAPL").build();
    let end_date = datetime!(2023-11-26 00:00 UTC);
    let duration = 7.days();

    match client.historical_schedule(&contract, duration).ending(end_date).fetch().await {
        Ok(schedule) => {
            println!("Schedule for Thanksgiving week:");
            for session in &schedule.sessions {
                println!("  {} - Trading: {} to {}", session.reference, session.start, session.end);
            }
        }
        Err(e) => {
            println!("Error: {e:?}");
        }
    }

    // Regular vs extended hours: a future's full session opens the prior
    // evening, and each session is dated by its trade date.
    println!("\n\nRegular vs extended hours (ES futures, last 3 sessions):");
    let contract = Contract::futures("ES").next_quarter().on_exchange("CME").build();
    for trading_hours in [TradingHours::Regular, TradingHours::Extended] {
        match client.historical_schedule(&contract, 5.days()).trading_hours(trading_hours).fetch().await {
            Ok(schedule) => {
                println!("  {trading_hours:?}:");
                for session in schedule.sessions.iter().rev().take(3).rev() {
                    println!("    {} - Trading: {} to {}", session.reference, session.start, session.end);
                }
            }
            Err(e) => println!("  {trading_hours:?} error: {e:?}"),
        }
    }

    println!("\nExample completed!");
    Ok(())
}

/// The contract IB treats as the front month: `contract_details` on a continuous future
/// answers with that one contract, then a lookup by its id returns it as a `FUT`.
async fn front_month(client: &Client, symbol: &str, exchange: &str) -> Result<Contract, Box<dyn std::error::Error>> {
    let query = Contract::continuous_futures(symbol).on_exchange(exchange).build();
    let rows = client.contract_details(&query).fetch().await?;
    let contract_id = rows.first().ok_or("no front month")?.contract.contract_id;
    let by_id = ContractBuilder::new().contract_id(contract_id).exchange(exchange).build()?;
    Ok(client.contract_details(&by_id).fetch().await?.remove(0).contract)
}
