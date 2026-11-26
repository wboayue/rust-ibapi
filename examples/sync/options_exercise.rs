//! Options Exercise example
//!
//! Finds a SPY call through the option chain and asks TWS to exercise one contract. Without a
//! position in that option, TWS answers with error 322.
//!
//! # Usage
//!
//! ```bash
//! cargo run --no-default-features --features sync --example options_exercise
//! ```

use ibapi::client::blocking::Client;
use ibapi::contracts::{Contract, Expiry, OptionRight, SecurityType};
use ibapi::orders::PlaceOrder;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    env_logger::init();

    let client = Client::connect("127.0.0.1:4002", 100)?;

    // SPY's contract id is 756733; the SMART chain lists every expiration and strike.
    let mut smart_chain = None;
    for chain in client.option_chain("SPY", SecurityType::Stock, 756733).subscribe()?.iter_data() {
        let chain = chain?;
        if chain.exchange == "SMART" {
            smart_chain = Some(chain);
            break;
        }
    }
    let chain = smart_chain.ok_or("no SMART option chain for SPY")?;

    let expiration = chain.expirations.iter().filter_map(Expiry::date).min().ok_or("no expirations")?;

    // The chain's strikes span every expiration. A contract with no strike asks TWS for each
    // strike this expiration lists; take the middle one.
    let every_strike = Contract {
        symbol: "SPY".into(),
        security_type: Some(SecurityType::Option),
        exchange: "SMART".into(),
        currency: "USD".into(),
        last_trade_date_or_contract_month: Some(expiration.into()),
        right: Some(OptionRight::Call),
        ..Default::default()
    };
    let mut calls = client.contract_details(&every_strike)?;
    calls.sort_by(|a, b| a.contract.strike.unwrap_or_default().total_cmp(&b.contract.strike.unwrap_or_default()));
    let contract = calls.get(calls.len() / 2).ok_or("no listed strikes")?.contract.clone();
    println!("Exercising 1 {} (contract id {})", contract.local_symbol, contract.contract_id);

    // The accounts TWS sent at connect: no round trip needed.
    let account = client.handshake_managed_accounts().first().ok_or("no managed accounts")?;

    let subscription = client
        .exercise_options(&contract)
        .exercise(1)
        .account(account)
        .override_natural_action() // exercise even if out of the money
        .submit()?;

    // The subscription does not end on its own: the execution on the option is the exercise's
    // last one.
    for event in subscription.iter_data() {
        match event {
            Ok(PlaceOrder::ExecutionData(data)) if data.contract.security_type == contract.security_type => {
                println!("Exercised: {:?}", data.execution);
                break;
            }
            Ok(event) => println!("Response: {event:?}"),
            Err(e) => {
                eprintln!("error: {e}");
                break;
            }
        }
    }

    Ok(())
}
