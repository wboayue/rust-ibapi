//! Cancel Orders example
//!
//! # Usage
//!
//! ```bash
//! cargo run --no-default-features --features sync --example cancel_orders
//! ```

use clap::{arg, Command};

use ibapi::client::blocking::Client;
use ibapi::orders::OrderCancel;
use ibapi::subscriptions::SubscriptionItem;
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

fn main() -> anyhow::Result<()> {
    env_logger::init();

    let matches = Command::new("cancel_order")
        .version("1.0")
        .author("Wil Boayue <wil.boayue@gmail.com>")
        .about("Cancels an open order")
        .arg(arg!(--order_id <ORDER_ID>).value_parser(clap::value_parser!(i32)).default_value("-1"))
        .arg(arg!(--connection_string <CONNECTION_STRING>).default_value("127.0.0.1:4002"))
        .arg(arg!(--manual_order_cancel_time <CANCEL_TIME> "RFC 3339, e.g. 2026-11-10T14:30:00Z").default_value(""))
        .arg(arg!(--global).default_value("false"))
        .get_matches();

    let connection_string = matches.get_one::<String>("connection_string").unwrap();
    let order_id = matches.get_one::<i32>("order_id").unwrap();
    let manual_order_cancel_time = match matches.get_one::<String>("manual_order_cancel_time").unwrap().as_str() {
        "" => None,
        text => Some(OffsetDateTime::parse(text, &Rfc3339)?),
    };
    let global = matches.get_one::<bool>("global").unwrap();

    let client = Client::connect(connection_string, 100)?;

    let cancel = OrderCancel {
        manual_order_cancel_time,
        ..OrderCancel::default()
    };

    if *global {
        println!("Requesting global cancel.");

        client.global_cancel_with(&cancel)?
    } else {
        println!("Cancelling order {order_id}");

        let results = client.cancel_order_with(*order_id, &cancel)?;
        // The subscription ends at the cancel's outcome: after the 202 that
        // follows a Cancelled status, after a Filled status, or on an error.
        for result in results {
            match result {
                Ok(SubscriptionItem::Notice(n)) if n.is_cancellation() => println!("cancelled: {n}"),
                Ok(item) => println!("{item:?}"),
                Err(e) => eprintln!("error: {e:?}"),
            }
        }
    };

    Ok(())
}
