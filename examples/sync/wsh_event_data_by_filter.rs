//! Wsh Event Data By Filter example
//!
//! # Usage
//!
//! ```bash
//! cargo run --no-default-features --features sync --example wsh_event_data_by_filter
//! ```

use ibapi::client::blocking::Client;

// This example demonstrates requesting Wall Street Horizon event data by filter.
// This featured does not appear to be released yet.

fn main() {
    env_logger::init();

    let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");

    let filter = r#"
    {
        "country": "All",
        "watchlist": ["8314"],
        "limit_region": 10,
        "limit": 10,
        "wshe_ed": "true",
        "wshe_bod": "true"
    }    
    "#;

    let filter = filter.replace("\n", "").to_string();

    let subscription = client
        .wsh_event_data_by_filter(&filter)
        .subscribe()
        .expect("request wsh event data failed");

    // TWS sends no end marker for WSH event data: stop once nothing has arrived for 10 seconds.
    for event_data in subscription.timeout_iter_data(std::time::Duration::from_secs(10)) {
        match event_data {
            Ok(event_data) => println!("{event_data:?}"),
            Err(error) => {
                println!("error: {error:?}");
                break;
            }
        }
    }
}
