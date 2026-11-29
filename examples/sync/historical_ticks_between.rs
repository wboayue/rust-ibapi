//! Historical ticks between two times, or the latest ticks before a time
//!
//! With `--start`, `between` pages backward from END until it has every trade in
//! `[START, END)`. With `--latest N` it fetches the latest N trades before END instead, in whole
//! seconds. Either way the result says how paging stopped, and a failed request keeps the
//! trades fetched before it, complete from `from`, so the call can be resumed from there.
//! Prints the first and last few trades.
//!
//! # Usage
//!
//! ```bash
//! cargo run --no-default-features --features sync --example historical_ticks_between -- \
//!     20261125T15:02:00Z AAPL (--start 20261125T15:00:00Z | --latest <N>) [--connection_string <HOST:PORT>]
//! ```

use clap::{arg, ArgGroup, Command};
use ibapi::client::blocking::Client;
use ibapi::contracts::Contract;
use ibapi::market_data::historical::TickLast;
use time::format_description::FormatItem;
use time::macros::format_description;
use time::{OffsetDateTime, PrimitiveDateTime};

/// Trades printed at each end of the result.
const SHOWN: usize = 5;

fn main() {
    env_logger::init();

    let matches = Command::new("historical_ticks_between")
        .about("Get every historical trade between two times, or the latest trades before a time")
        .arg(arg!(<END>).required(true).help("end of the range, excluded, e.g. 20261125T15:02:00Z"))
        .arg(arg!(<STOCK_SYMBOL>).required(true).help("stock symbol to retrieve trades for"))
        .arg(arg!(--start <TIME>).help("fetch every trade from this time to END, e.g. 20261125T15:00:00Z"))
        .arg(
            arg!(--latest <N>)
                .help("fetch the latest N trades before END")
                .value_parser(clap::value_parser!(usize)),
        )
        .group(ArgGroup::new("range").args(["start", "latest"]).required(true))
        .arg(arg!(--connection_string <VALUE>).default_value("127.0.0.1:4002"))
        .get_matches();

    let connection_string = matches.get_one::<String>("connection_string").expect("connection_string is required");
    let end = parse_time(matches.get_one::<String>("END").expect("end is required"));
    let stock_symbol = matches.get_one::<String>("STOCK_SYMBOL").expect("stock symbol is required");
    let start = matches.get_one::<String>("start").map(|text| parse_time(text));
    let latest = matches.get_one::<usize>("latest").copied();

    let client = Client::connect(connection_string, 100).expect("connection failed");
    let contract = Contract::stock(stock_symbol.as_str()).build();

    let request = client.historical_ticks(&contract);
    let result = match (start, latest) {
        (Some(start), _) => request.between(start, end).last(),
        (None, Some(limit)) => request.latest(limit, end).last(),
        (None, None) => unreachable!("clap requires --start or --latest"),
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
            match (e.from, start, latest) {
                (Some(from), Some(start), _) => println!("resume with between({start}, {from}) for the earlier trades"),
                (Some(from), None, Some(limit)) => println!(
                    "resume with latest({}, {from}) for the earlier trades",
                    limit.saturating_sub(e.ticks.len())
                ),
                _ => {}
            }
        }
    }
}

fn print_trades(trades: &[TickLast]) {
    let print = |trade: &TickLast| println!("{} {:>10.2} x {:<6} {}", trade.time, trade.price, trade.size, trade.exchange);
    if trades.len() <= 2 * SHOWN {
        trades.iter().for_each(print);
        return;
    }
    trades[..SHOWN].iter().for_each(print);
    println!("... {} more ...", trades.len() - 2 * SHOWN);
    trades[trades.len() - SHOWN..].iter().for_each(print);
}

const TIME_FORMAT: &[FormatItem] = format_description!("[year][month][day]T[hour]:[minute]:[second]Z");

fn parse_time(text: &str) -> OffsetDateTime {
    PrimitiveDateTime::parse(text, TIME_FORMAT)
        .unwrap_or_else(|e| panic!("{text}: {e}; expected e.g. 20261125T15:00:00Z"))
        .assume_utc()
}
