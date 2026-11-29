//! Historical ticks between two times, or the latest ticks before a time
//!
//! `between` pages backward from the end until it has every trade in `[START, END)`. With
//! `--latest N` it fetches the latest N trades before END instead, in whole seconds. Either
//! way the result says how paging stopped, and a failed request keeps the ticks fetched before
//! it, complete from `from`, so the call can be resumed with `between(start, from)`.
//!
//! # Usage
//!
//! ```bash
//! cargo run --no-default-features --features sync --example historical_ticks_between -- \
//!     20261125T15:00:00Z 20261125T15:02:00Z AAPL [--latest <N>] [--connection_string <HOST:PORT>]
//! ```

use clap::{arg, Command};
use ibapi::client::blocking::Client;
use ibapi::contracts::Contract;
use ibapi::market_data::historical::TickLast;
use time::format_description::FormatItem;
use time::macros::format_description;
use time::{OffsetDateTime, PrimitiveDateTime};

fn main() {
    env_logger::init();

    let matches = Command::new("historical_ticks_between")
        .about("Get every historical trade between two times, or the latest trades before a time")
        .arg(arg!(<START>).required(true).help("start of the range, e.g. 20261125T15:00:00Z"))
        .arg(arg!(<END>).required(true).help("end of the range, excluded, e.g. 20261125T15:02:00Z"))
        .arg(arg!(<STOCK_SYMBOL>).required(true).help("stock symbol to retrieve trades for"))
        .arg(
            arg!(--latest <N>)
                .help("fetch the latest N trades before END instead of the whole range")
                .value_parser(clap::value_parser!(usize)),
        )
        .arg(arg!(--connection_string <VALUE>).default_value("127.0.0.1:4002"))
        .get_matches();

    let connection_string = matches.get_one::<String>("connection_string").expect("connection_string is required");
    let start = parse_time(matches.get_one::<String>("START").expect("start is required"));
    let end = parse_time(matches.get_one::<String>("END").expect("end is required"));
    let stock_symbol = matches.get_one::<String>("STOCK_SYMBOL").expect("stock symbol is required");

    let client = Client::connect(connection_string, 100).expect("connection failed");
    let contract = Contract::stock(stock_symbol.as_str()).build();

    let request = client.historical_ticks(&contract);
    let result = match matches.get_one::<usize>("latest") {
        Some(limit) => request.latest(*limit, end).last(),
        None => request.between(start, end).last(),
    };

    match result {
        Ok(trades) => {
            print_trades(&trades.ticks);
            println!(
                "{} trades, complete from {:?}, stopped at {:?}",
                trades.ticks.len(),
                trades.from,
                trades.stop
            );
        }
        Err(e) => {
            // The pages read before the failure are kept, complete from `e.from`
            print_trades(&e.ticks);
            println!("{e}");
            if let Some(from) = e.from {
                println!("resume with between({start}, {from}) for the earlier trades");
            }
        }
    }
}

fn print_trades(trades: &[TickLast]) {
    for trade in trades {
        println!("{} {:>10.2} x {:<6} {}", trade.time, trade.price, trade.size, trade.exchange);
    }
}

const TIME_FORMAT: &[FormatItem] = format_description!("[year][month][day]T[hour]:[minute]:[second]Z");

fn parse_time(text: &str) -> OffsetDateTime {
    PrimitiveDateTime::parse(text, TIME_FORMAT)
        .unwrap_or_else(|e| panic!("{text}: {e}; expected e.g. 20261125T15:00:00Z"))
        .assume_utc()
}
