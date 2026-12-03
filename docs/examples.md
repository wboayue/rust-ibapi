# Examples Guide

## Running Examples

Examples are organized by sync/async mode:

```bash
# Async examples (async is the default feature)
cargo run --example async_connect
cargo run --example async_market_data
cargo run --example async_positions

# Sync examples
cargo run --no-default-features --features sync --example connect
cargo run --no-default-features --features sync --example market_data
cargo run --no-default-features --features sync --example positions
```

## Example Categories

### Connection & Setup
- `connect` / `async_connect` - Basic connection to TWS/Gateway
- `connection_monitoring` / `async_connection_monitoring` - Monitor connection status

### Market Data
- `market_data` / `async_market_data` - Real-time quotes
- `historical_data` / `async_historical_data` - Historical bars
- `historical_ticks_between` / `async_historical_ticks_between` - Every historical tick in a range, or the latest N, paged
- `tick_by_tick_*` - Tick-by-tick data streams
- `stream_bars` / `async_realtime_bars` - 5-second bars

### Account & Portfolio
- `positions` / `async_positions` - Current positions
- `account_summary` / `async_account_summary` - Account values
- `pnl` / `async_pnl` - Profit and loss tracking

### Orders & Execution
- `place_order` / `async_place_order` - Submit orders
- `cancel_orders` - Cancel orders
- `executions` - Execution reports

### Options
- `option_chain` / `async_option_chain` - Option contracts
- `calculate_option_price` / `async_calculate_option_price` - Option pricing

### News & Events
- `news_bulletins` / `async_news_bulletins` - News headlines
- `wsh_metadata` / `async_wsh_metadata` - Wall Street Horizon events

## Writing Examples

### Basic Structure (Sync)
```rust
use ibapi::client::blocking::Client;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Connect
    let client = Client::connect("127.0.0.1:4002", 100)?;
    println!("Connected to TWS version {}", client.server_version());
    
    // Perform operations
    let time = client.server_time()?;
    println!("Server time: {}", time);
    
    Ok(())
}
```

### Basic Structure (Async)
```rust
use ibapi::Client;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Connect
    let client = Client::connect("127.0.0.1:4002", 100).await?;
    println!("Connected to TWS version {}", client.server_version());
    
    // Perform operations
    let time = client.server_time().await?;
    println!("Server time: {}", time);
    
    Ok(())
}
```

## Common Patterns in Examples

### Handling Subscriptions (Sync)
```rust
let subscription = client.market_data(&contract).subscribe()?;

for update in subscription.timeout_iter_data(Duration::from_secs(30)) {
    match update? {
        TickTypes::Price(price) => {
            println!("Price: {:?}", price);
        },
        TickTypes::Size(size) => {
            println!("Size: {:?}", size);
        },
        _ => {}
    }
}
```

### Handling Subscriptions (Async)
```rust
use futures::StreamExt;
use ibapi::subscriptions::SubscriptionItemStreamExt;
use tokio::time::timeout;

let subscription = client.market_data(&contract).subscribe().await?;
let mut data = subscription.filter_data();

while let Ok(Some(update)) = timeout(
    Duration::from_secs(30),
    data.next()
).await {
    match update? {
        TickTypes::Price(price) => {
            println!("Price: {:?}", price);
        },
        TickTypes::Size(size) => {
            println!("Size: {:?}", size);
        },
        _ => {}
    }
}
```

### Error Handling
```rust
fn main() {
    if let Err(e) = run() {
        eprintln!("Error: {}", e);
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    // Main logic here
    Ok(())
}
```

### Contract Creation
```rust
use ibapi::contracts::{Contract, ContractMonth, ExpirationDate, OptionRight};

// Stock — `.build()` finalises the typestate builder
let stock = Contract::stock("AAPL").build();

// Future — `.expires_in(ContractMonth::new(...))` or `.next_quarter()`
let future = Contract::futures("ES")
    .expires_in(ContractMonth::new(2023, 12)?)
    .build();

// Option — the loose-typed constructor returns a Contract directly
let option = Contract::option("AAPL", ExpirationDate::new(2024, 1, 19)?, 150.0, OptionRight::Call);

// Forex
let forex = Contract::forex("EUR", "USD").build();
```

## Environment Setup for Examples

### Enable Logging
```bash
# Basic info
RUST_LOG=info cargo run --no-default-features --features sync --example market_data

# Debug messages
RUST_LOG=debug cargo run --no-default-features --features sync --example market_data

# Trace everything
RUST_LOG=trace cargo run --no-default-features --features sync --example market_data

# Module-specific
RUST_LOG=ibapi::transport=debug cargo run --no-default-features --features sync --example market_data
```

### Record Messages
```bash
# Save all TWS communication, one file per message
IBAPI_RECORDING_DIR=/tmp/tws-messages cargo run --no-default-features --features sync --example market_data

# Files created, under a per-run timestamped subdirectory:
# /tmp/tws-messages/2024-03-15-14-30-0/0000-request.msg
# /tmp/tws-messages/2024-03-15-14-30-0/0001-response.msg
```

### Capture the Raw Wire

Responses above are recorded *after* parsing, so they carry no length prefixes.
When the framing itself is suspect, tap the socket instead:

```bash
IBAPI_RAW_CAPTURE_DIR=/tmp/tws-raw cargo run --no-default-features --features sync --example market_data

# The inbound stream byte for byte, plus a per-frame index:
# /tmp/tws-raw/2024-03-15-14-30-0-inbound-000.bin
# /tmp/tws-raw/2024-03-15-14-30-0-inbound-000.idx

cargo run --example replay_raw_capture -- /tmp/tws-raw/*-inbound-000.bin
```

See [Troubleshooting](troubleshooting.md#capture-the-raw-wire-framing-problems)
for what the output means. Captures are unredacted — they hold account ids,
positions, and orders.

## Adding New Examples

1. Create file in appropriate directory:
   - `examples/sync/` for synchronous
   - `examples/async/` for asynchronous

2. Add to `Cargo.toml`:
```toml
[[example]]
name = "your_example"
path = "examples/sync/your_example.rs"
required-features = ["sync"]

[[example]]
name = "async_your_example"
path = "examples/async/your_example.rs"
required-features = ["async"]
```

3. Follow naming convention:
   - Sync: `example_name.rs`
   - Async: `async_example_name.rs` (if there's a sync version)

4. Include helpful comments and error handling

5. Test both modes if applicable