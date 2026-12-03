//! Stream Bars example
//!
//! # Usage
//!
//! ```bash
//! cargo run --no-default-features --features sync --example stream_bars -- --stock AAPL
//! cargo run --no-default-features --features sync --example stream_bars -- --futures CL --exchange NYMEX
//! ```

use std::thread;
use std::time::Duration;

use clap::{arg, ArgMatches, Command};

use ibapi::client::blocking::Client;
use ibapi::contracts::Contract;
use ibapi::market_data::TradingHours;

fn main() -> anyhow::Result<()> {
    env_logger::init();

    let matches = Command::new("stream_bars")
        .version("1.0")
        .author("Wil Boayue <wil@wsblabs.com>")
        .about("Streams realtime bars")
        .arg(arg!(--connection_string <VALUE>).default_value("localhost:4002"))
        .arg(arg!(--stock <SYMBOL>))
        .arg(arg!(--futures <SYMBOL>))
        .arg(arg!(--exchange <EXCHANGE> "futures exchange").default_value("CME"))
        .get_matches();

    let connection_string = matches.get_one::<String>("connection_string").expect("connection_string is required");
    println!("connection_string: {connection_string:?}");

    let client = Client::connect("127.0.0.1:4002", 100).unwrap();
    let contract = extract_contract(&client, &matches)?.expect("error parsing --stock or --future");
    println!("contract: {contract:?}");

    println!("server_version: {}", client.server_version());
    println!("server_time: {:?}", client.connection_time());

    let bars = client.realtime_bars(&contract).trading_hours(TradingHours::Extended).subscribe()?;

    for (i, bar) in bars.iter_data().enumerate().take(60) {
        match bar {
            Ok(bar) => println!("bar: {i:?} {bar:?}"),
            Err(e) => {
                eprintln!("error: {e:?}");
                break;
            }
        }
    }

    thread::sleep(Duration::from_secs(5));

    Ok(())
}

fn extract_contract(client: &Client, matches: &ArgMatches) -> anyhow::Result<Option<Contract>> {
    if let Some(symbol) = matches.get_one::<String>("stock") {
        Ok(Some(Contract::stock(symbol.to_uppercase()).build()))
    } else if let Some(symbol) = matches.get_one::<String>("futures") {
        let exchange = matches.get_one::<String>("exchange").expect("exchange has a default");
        let continuous = Contract::continuous_futures(symbol.to_uppercase()).on_exchange(exchange.as_str()).build();
        Ok(Some(client.front_month(&continuous)?.contract))
    } else {
        Ok(None)
    }
}
