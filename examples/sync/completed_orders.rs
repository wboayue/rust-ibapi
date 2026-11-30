//! Completed Orders example
//!
//! # Usage
//!
//! ```bash
//! cargo run --no-default-features --features sync --example completed_orders
//! ```

use ibapi::client::blocking::Client;
use ibapi::orders::ApiOnly;

// This example demonstrates how to request completed orders and read each one's final status.

fn main() {
    env_logger::init();

    let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");

    let subscription = client.completed_orders(ApiOnly::No).expect("get completed orders failed");
    for completed in subscription.iter_data() {
        match completed {
            Ok(completed) => {
                // `status()` reads `order.total_quantity` as the unfilled quantity, as TWS sends it.
                let status = completed.status();
                println!(
                    "perm id {} {} {}: {} ({}), {} filled, {} unfilled",
                    completed.order.perm_id,
                    completed.order.action,
                    completed.contract.symbol,
                    status.status,
                    completed.order_state.completed_status,
                    status.filled,
                    status.remaining
                );
            }
            Err(e) => {
                eprintln!("error: {e:?}");
                break;
            }
        }
    }
}
