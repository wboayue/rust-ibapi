//! Executions example
//!
//! # Usage
//!
//! ```bash
//! cargo run --no-default-features --features sync --example executions
//! ```

use ibapi::client::blocking::Client;
use ibapi::orders::ExecutionFilter;

fn main() -> anyhow::Result<()> {
    env_logger::init();

    let filter = ExecutionFilter {
        client_id: Some(32),
        ..Default::default()
    };
    // filter.account = account.to_owned();
    // filter.time = Some(time::macros::datetime!(2026-11-15 15:52 UTC));
    // filter.symbol = symbol.to_owned();
    // filter.security_type = Some(ibapi::contracts::SecurityType::Stock);
    // filter.exchange = exchange.to_owned();
    // filter.side = Some(ibapi::orders::ExecutionFilterSide::Buy);

    let client = Client::connect("127.0.0.1:4002", 100)?;

    let subscription = client.executions(filter)?;
    for execution in subscription.iter_data() {
        println!("{:?}", execution?);
    }

    Ok(())
}
