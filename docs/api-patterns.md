# API Patterns

## Prelude

`use ibapi::prelude::*;` is the canonical front door. It re-exports the
crate-root `Client` (async when the `async` feature is on, blocking otherwise),
`Contract` + the typed contract wrappers, the order-side `Action` enum, the
`Subscription` / `SubscriptionItem` / `Notice` / `NoticeCategory` types, and
the historical `BarSize` and the historical/realtime `WhatToShow` enums
(disambiguated as `HistoricalBarSize` / `HistoricalWhatToShow` /
`RealtimeWhatToShow` — see the
[`prelude` rustdoc](https://docs.rs/ibapi/latest/ibapi/prelude/) for the full
list and the naming convention for the BarSize/WhatToShow disambiguation).

Use the prelude in examples, integration tests, and idiomatic user code:

```rust
use ibapi::prelude::*;

#[tokio::main]
async fn main() {
    let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    let contract = Contract::stock("AAPL").build();
    // ...
}
```

When both `sync` and `async` features are enabled, the blocking client lives at
`ibapi::client::blocking::Client`; the prelude's `Client` is still the async
one. See [`src/client/mod.rs`](https://docs.rs/ibapi/latest/ibapi/client/) for
the canonical-path convention.

## Builder Patterns

The library provides unified builder patterns to simplify common operations in both sync and async modes.

### Contract Builder

Contracts are constructed via type-state builders that enforce required fields
at compile time and provide strongly-typed wrappers for exchanges, currencies,
and option rights:

```rust
use ibapi::contracts::Contract;

let stock = Contract::stock("AAPL").build();
let option = Contract::call("AAPL").strike(150.0).expires_on(2024, 12, 20).build()?;
```

The full per-asset-type reference (stocks, options, futures, forex, crypto,
bonds, spreads, etc.) lives in the [Contract Builder Guide](contract-builder.md);
that's the canonical home for builder usage. This section is just the pointer.

### Request-ID Requests

For a streaming request routed by request id, build on `client.request()`: the
`RequestBuilder` holds the minted id (`builder.request_id()` for the encoder).
Gate a feature newer than the connection floor with `check_version` (see
[Protocol Version Checking](#protocol-version-checking)) first:

```rust
// Sync mode (in domain/sync.rs as impl Client block)
impl Client {
    pub fn account_summary(&self, group: impl Into<AccountGroup>, tags: &[&str]) -> Result<Subscription<AccountSummaryResult>, Error> {
        let builder = self.request();
        let request = encoders::encode_request_account_summary(builder.request_id(), &group.into(), tags)?;
        builder.send(request)
    }
}

// Async mode (in domain/async.rs as impl Client block)
impl Client {
    pub async fn account_summary(&self, group: impl Into<AccountGroup>, tags: &[&str]) -> Result<Subscription<AccountSummaryResult>, Error> {
        let builder = self.request();
        let request = encoders::encode_request_account_summary(builder.request_id(), &group.into(), tags)?;
        builder.send(request).await
    }
}
```

Besides `send`, the builder sends with `send_capped` or `send_with_context`.
`send_capped` takes a builder's `buffer_limit` and reads the cap's end markers
from the decoder's `StreamDecoder::END_MESSAGES` (a test checks the list
matches the `decode` arms that end the stream). With none, only an error ends
a capped stream. A builder that exposes `request_id()` before sending mints
the id in its constructor and sends with `client.request_with_id(id)` instead.

### Shared-Channel Requests

For requests routed by message type (no request id), send through
`client.subscription()`:

```rust
// Sync mode (in domain/sync.rs)
impl Client {
    pub fn positions(&self) -> Result<Subscription<PositionUpdate>, Error> {
        let request = encoders::encode_request_positions()?;
        self.subscription().send_shared(OutgoingMessages::RequestPositions, request)
    }
}

// Async mode (in domain/async.rs)
impl Client {
    pub async fn positions(&self) -> Result<Subscription<PositionUpdate>, Error> {
        let request = encoders::encode_request_positions()?;
        self.subscription().send_shared(OutgoingMessages::RequestPositions, request).await
    }
}
```

### Order Requests

An order id must be checked against the request-id range before it reaches the
encoder or the bus (see [id partition](rules/wire/id-partition.md)). Check every
id the order carries, then send through `send_order`, which registers the
order's routing entry:

```rust
impl Client {
    pub fn place_order(&self, order_id: impl Into<OrderId>, contract: &Contract, order: &Order) -> Result<Subscription<PlaceOrder>, Error> {
        // Checks the ids and the order, reserves the ids, and encodes the request
        let (checked_id, request) =
            verify::prepare_place_order(self.id_manager(), self.server_version(), order_id.into(), contract, order)?;
        let subscription = self.send_order(checked_id, request)?;  // .await for async
        Ok(Subscription::new(Arc::clone(&self.message_bus), subscription, self.decoder_context()))
    }
}
```

A bare id with nothing attached (`cancel_order`) uses `order_id.into().checked_from_caller()?`,
which also refuses `-1`. Ids TWS hands out go through `checked()` alone.

### Subscription Context

A decoder that needs request-time settings (smart depth, the request type) gets
them through a `DecoderContext` passed with the request:

```rust
pub(crate) fn market_depth(client: &Client, contract: &Contract, number_of_rows: u16, smart_depth: SmartDepth)
    -> Result<Subscription<MarketDepths>, Error>
{
    let is_smart_depth = matches!(smart_depth, SmartDepth::Yes);
    let builder = client.request();
    let request = encoders::encode_request_market_depth(builder.request_id(), contract, number_of_rows, is_smart_depth)?;
    builder.send_with_context(request, client.decoder_context().with_smart_depth(is_smart_depth))
    // .await for async version
}
```

### Conditional Order Builder Pattern

The library provides a fluent API for building conditional orders with type-safe condition builders and ergonomic helper functions. Conditions chain off the canonical `client.order(&contract).…` builder.

#### Helper Functions

Helper functions provide a concise way to create condition builders:

```rust
use ibapi::contracts::SecurityType;
use ibapi::orders::builder::{price, time, margin, volume, execution, percent_change};
use time::macros::datetime;

// Helper functions return partially-built condition builders.
let price_cond = price(265598, "SMART").greater_than(150.0);
let time_cond = time().greater_than(datetime!(2025-12-30 14:30 -5));
let margin_cond = margin().less_than(30);
let volume_cond = volume(76792991, "SMART").greater_than(50_000_000);
let pct_change_cond = percent_change(756733, "SMART").greater_than(2.0);

// Execution condition returns OrderCondition directly (no threshold).
let exec_cond = execution("TSLA", SecurityType::Stock, "SMART");

// Attach a condition via the fluent order builder; submit() allocates the id.
let order_id = client.order(&contract)
    .buy(100)
    .market()
    .condition(price_cond)
    .submit()?;
```

#### Fluent Condition Chaining

The `OrderBuilder` provides methods for chaining conditions with AND/OR logic:

```rust
use ibapi::orders::builder::{price, time, volume, margin};
use time::macros::datetime;

// Multiple conditions with AND logic (all must be true).
let order_id = client.order(&contract)
    .buy(100)
    .limit(151.0)
    .condition(price(265598, "SMART").greater_than(150.0))
    .and_condition(volume(265598, "SMART").greater_than(80_000_000))
    .and_condition(time().greater_than(datetime!(2025-12-30 10:00 -5)))
    .submit()?;

// Multiple conditions with OR logic (any can trigger).
let order_id = client.order(&contract)
    .sell(100)
    .market()
    .condition(margin().less_than(25))
    .or_condition(price(265598, "SMART").less_than(140.0))
    .or_condition(time().greater_than(datetime!(2025-12-30 15:55 -5)))
    .submit()?;

// Mixed AND/OR logic.
let order_id = client.order(&contract)
    .buy(50)
    .limit(452.0)
    .condition(price(265598, "SMART").greater_than(150.0))
    .and_condition(volume(265598, "SMART").greater_than(50_000_000)) // Price AND Volume
    .or_condition(time().greater_than(datetime!(2025-12-30 14:00 -5))) // OR Time
    .submit()?;
```

#### Type-State Pattern for Conditions

Each condition builder uses the type-state pattern to ensure valid configuration:

```rust
use ibapi::orders::conditions::{PriceCondition, TriggerMethod};
use ibapi::orders::OrderCondition;

// Builder starts with required fields only; it has no build() yet
let builder = PriceCondition::builder(265598, "SMART");

// Threshold and direction set together: greater_than() or less_than()
let builder = builder.greater_than(150.0);

// Optional configuration
let builder = builder.trigger_method(TriggerMethod::Last); // Use last price

// build() returns the PriceCondition
let condition: PriceCondition = builder.build();

// Or convert the builder straight into an OrderCondition
let condition: OrderCondition = PriceCondition::builder(265598, "SMART").less_than(140.0).into();
```

All condition builders follow this pattern:
- **Required parameters** in the constructor (contract ID, exchange, etc.)
- **Threshold and direction** set together via `greater_than()` or `less_than()`; `build()`
  doesn't compile before one of them
- **Optional parameters** via chainable methods
- **Type conversion** via `.build()` to the concrete condition, or `Into<OrderCondition>`, which
  `OrderBuilder::condition` / `and_condition` / `or_condition` accept directly. Those three set
  the flag joining each condition to the next, overriding `.conjunction(..)`. Use
  `.conjunction(..)` only for a condition you put in `Order::conditions` yourself

#### Old vs New API Comparison

**Before (v0.x):**
```rust
// Threshold in constructor, separate trigger direction method
let price_cond = PriceCondition::builder(265598, "SMART", 150.0)
    .trigger_above()
    .build();

let time_cond = TimeCondition::builder("20251230 14:30:00 US/Eastern")
    .trigger_after()
    .build();

// Manual condition assignment
let mut order = order_builder::market_order(Action::Buy, 100.0);
order.conditions = vec![
    OrderCondition::Price(price_cond),
    OrderCondition::Time(time_cond),
];
```

**After (v3.0+):**
```rust
// Threshold and direction combined; conditions chain off the fluent order builder.
let order_id = client.order(&contract)
    .buy(100)
    .market()
    .condition(price(265598, "SMART").greater_than(150.0))
    .and_condition(time().greater_than(datetime!(2025-12-30 14:30 -5)))
    .submit()?;

// Or build the condition explicitly, then attach.
let price_cond = PriceCondition::builder(265598, "SMART")
    .greater_than(150.0)
    .build();

let time_cond = TimeCondition::builder()
    .greater_than(datetime!(2025-12-30 14:30 -5))
    .build();
```

Key improvements:
- **More ergonomic**: Helper functions reduce boilerplate
- **Type-safe**: Threshold and direction set atomically
- **Fluent**: Method chaining for AND/OR logic
- **Explicit**: `greater_than()` vs `less_than()` is clearer than `trigger_above()` vs `trigger_below()`
- **Consistent**: All condition types follow the same pattern

#### Sync and Async Usage

Conditional orders work identically in both sync and async modes:

**Sync Mode:**
```rust
use ibapi::client::blocking::Client;
use ibapi::contracts::Contract;
use ibapi::orders::builder::price;

let client = Client::connect("127.0.0.1:7497", 100)?;
let contract = Contract::stock("AAPL").build();

let order_id = client.order(&contract)
    .buy(100)
    .market()
    .condition(price(265598, "SMART").greater_than(150.0))
    .submit()?;
```

**Async Mode:**
```rust
use ibapi::Client;
use ibapi::contracts::Contract;
use ibapi::orders::builder::price;

let client = Client::connect("127.0.0.1:4002", 100).await?;
let contract = Contract::stock("AAPL").build();

let order_id = client.order(&contract)
    .buy(100)
    .market()
    .condition(price(265598, "SMART").greater_than(150.0))
    .submit().await?;
```

The only difference is the `.await` calls on client methods. The order building logic is identical.

#### Advanced Pattern: Reusable Condition Components

Create reusable condition components for common trading scenarios:

```rust
use ibapi::orders::builder::{price, time, volume, margin};
use time::macros::datetime;
use ibapi::orders::OrderCondition;

// Reusable condition builders
fn liquidity_check(contract_id: i32, min_volume: i32) -> impl Into<OrderCondition> {
    volume(contract_id, "SMART").greater_than(min_volume)
}

fn trading_hours_only() -> impl Into<OrderCondition> {
    time().greater_than(datetime!(2025-12-30 09:30 -5))
}

fn risk_guard() -> impl Into<OrderCondition> {
    margin().less_than(30)
}

// Compose conditions onto the fluent order builder.
let order_id = client.order(&contract)
    .buy(100)
    .market()
    .condition(liquidity_check(265598, 50_000_000))
    .and_condition(trading_hours_only())
    .and_condition(risk_guard())
    .submit()?;
```

For comprehensive conditional order documentation, see [Order Types - Conditional Orders](order-types.md#conditional-orders-with-conditions).

## Protocol Version Checking

The handshake refuses servers below version 213 (`PROTOBUF_REST_MESSAGES_3`), so
a feature at or below it needs no check. Gate only a feature above the floor,
with `check_version` on the line before the request. A caller sees
`Error::ServerVersion { required, actual, feature }`. `protocol` is crate-private:
callers can't change the server version, so they get the error from the call
itself rather than pre-checking.

```rust
use crate::protocol::{check_version, Features};

// Gate a request (from `config/sync.rs`)
pub fn config(&self) -> Result<Config, Error> {
    check_version(self.server_version(), Features::CONFIG)?;
    // ... implementation
}
```

`Features` holds the request gates. Order fields gated above the floor are
local `const ProtocolFeature`s in `orders/common/verify.rs`.

`verify_order` checks them, mirroring C# `ValidateOrderParameters`.

## Subscription Patterns

### Sync Mode (Iterator)
```rust
let positions = client.positions()?;

// `iter_data()` strips notice items; `update?` yields the `PositionUpdate`
// directly. Pattern-match on `iter()` instead if you also want to observe
// non-fatal notices via `SubscriptionItem::Notice`.
for update in positions.iter_data() {
    match update? {
        PositionUpdate::Position(p) => println!("Position: {p:?}"),
        PositionUpdate::End => break,
    }
}
```

### Async Mode (Stream)
```rust
use futures::StreamExt;

let positions = client.positions().await?;
let mut positions = positions.filter_data();   // strips notice items

// Stream until completion
while let Some(update) = positions.next().await {
    match update? {
        PositionUpdate::Position(p) => println!("Position: {p:?}"),
        PositionUpdate::End => break,
    }
}
```

## Trading Hours Support

The `TradingHours` enum controls whether data includes extended hours (pre-market and after-hours). However, not all market data APIs support this parameter at the TWS protocol level.

| API | TradingHours Support | Notes |
|-----|---------------------|-------|
| `realtime_bars()` | ✓ Yes | Server-side filtering via `use_rth` |
| `historical_data()` | ✓ Yes | Server-side filtering via `use_rth` |
| `market_data()` | ✗ No | TWS protocol doesn't support filtering |

### Realtime Bars (Extended Hours Supported)

```rust
use ibapi::market_data::TradingHours;

// Regular trading hours only (default)
let bars = client.realtime_bars(&contract).subscribe().await?;

// Include extended hours
let bars = client
    .realtime_bars(&contract)
    .trading_hours(TradingHours::Extended)
    .subscribe()
    .await?;
```

### Market Data Subscriptions (No Extended Hours Filtering)

The TWS API's `reqMktData` does not support a `useRth` parameter. Streaming tick data automatically includes all available data, including pre-market and after-hours quotes when the exchange reports them.

```rust
// Market data subscriptions receive ALL available data
// including extended hours - no filtering option exists
let ticks = client.market_data(&contract)
    .subscribe()
    .await?;
```

To filter for regular trading hours only, you must filter client-side based on timestamp and the trading session times for your specific exchange.

### Generic Tick Request IDs

`market_data()` accepts a list of *generic tick request IDs* — the
comma-separated values passed via the `genericTickList` parameter on
`reqMktData`. Each ID opts the stream into one or more *received* tick types
that arrive on the `tickPrice` / `tickSize` / `tickString` / `tickGeneric`
callbacks. An ID is a [`market_data::realtime::GenericTick`]: use its named
constants, or pass the number itself for an ID without one (`.generic_ticks([258])`):

```rust
use ibapi::market_data::realtime::GenericTick;

let ticks = client.market_data(&contract)
    .generic_ticks([GenericTick::RT_VOLUME, GenericTick::SHORTABLE])
    .subscribe()?;
```

Generic tick request IDs (e.g. `100`, `233`, `236`) are **not** the same as
received tick IDs (e.g. `BID_SIZE` = 0, `RT_VOLUME` = 48). Received tick IDs
live on [`contracts::tick_types::TickType`]; each `GenericTick` constant's
doc-comment names which received-tick types it subscribes to.

See: <https://www.interactivebrokers.com/docs/tws-api/doc/market-data-live/available-tick-types/introduction> (the
*Generic tick required* column on the IB docs page).

[`market_data::realtime::GenericTick`]: https://docs.rs/ibapi/latest/ibapi/market_data/realtime/struct.GenericTick.html
[`contracts::tick_types::TickType`]: https://docs.rs/ibapi/latest/ibapi/contracts/tick_types/enum.TickType.html

## Error Handling Patterns

### Connection Errors
```rust
// The client reconnects on its own. A request sent while the connection is
// down is refused with Error::Reconnecting, which is_connection_lost()
// matches. wait_connected() blocks until the session is back, or fails with
// Error::ConnectionFailed once the reconnect gives up (Error::Shutdown after
// a shutdown); later requests then fail with that same error.
match client.market_data(contract).subscribe() {
    Ok(subscription) => process_data(subscription),
    Err(e) if e.is_connection_lost() => {
        client.wait_connected()?;
        // Retry
    },
    Err(e) => return Err(e),
}
```

The automatic reconnect does not cover the first connect. A client that may start while TWS is
restarting (a scheduled restart, a supervisor bringing both up) can let the builder retry it:

```rust
let client = Client::builder()
    .address("127.0.0.1:7497")
    .client_id(100)
    // Retries a refused port, a reset handshake and notice 10141 (a paper TWS not yet taking
    // sessions), paced like the reconnect, starting attempts for up to 60 s. Anything else fails
    // at once. If the budget ends on `Error::PaperDisclaimerNotAccepted` (10141), accept the paper
    // disclaimer in TWS.
    .connect_retry_for(Duration::from_secs(60))
    .connect()?;
```

### Subscription Errors
```rust
for result in subscription {
    match result {
        Ok(SubscriptionItem::Data(data)) => process(data),
        Ok(SubscriptionItem::Notice(n)) => log::warn!("{n}"),
        Ok(SubscriptionItem::Gap(gap)) => log::warn!("{gap}"),
        Err(e) if e.is_connection_lost() => {
            // Ends before the reconnect starts: wait_connected(), then resubscribe
            break;
        },
        Err(e) => log::error!("Error: {}", e),
    }
}
```

`client.resubscribing(open)` packages that loop for streams: it waits out the reconnect, calls
`open` again, and yields `SubscriptionItem::Gap(Gap::Reconnected)` before the new subscription's
first item. Data from the outage is missing; depth books, `keep_up_to_date` bars and account
snapshots start over. Order streams are rejected at compile time. `filter_data` drops the gap, so
match the items to see it. A `keep_up_to_date` bar request that TWS ends with 10182
(`LIVE_UPDATES_DISCONNECTED_CODE`) while the connection stays up is reopened too, once TWS reports
the HMDS farm back; the wrapper yields `Gap::LiveUpdatesLost` before the reopened request's bars,
which replace the earlier ones.

```rust
for item in client.resubscribing(|| client.realtime_bars(&contract).subscribe()) {
    match item {
        Ok(SubscriptionItem::Data(bar)) => process(bar),
        Ok(SubscriptionItem::Gap(_)) => mark_gap(),
        Ok(SubscriptionItem::Notice(n)) => log::info!("{n}"),
        // Any other error, or the reconnect gave up
        Err(e) => return Err(e),
    }
}
```

Use `client.resubscribing_with_interruptions(open)` to receive the cause of the interruption
in the same stream. It yields `ResubscriptionItem::Interrupted { notice, session }` after the
items TWS sent before the 10182 and before reopening. `session` is the request's transport
session on that client, the counter `LinkState::session` reports; it is not the
`RestoredOutages::socket` that `Client::on_socket` takes. Other items arrive as
`ResubscriptionItem::Item`, including the gap before the reopened request's bars. The same
method is available on both clients.

```rust
for event in client.resubscribing_with_interruptions(|| {
    client.historical_data(&contract, BarSize::Min).duration(1.days()).subscribe_with_updates()
}) {
    match event? {
        ResubscriptionItem::Interrupted { notice, session } => log::warn!("session {session}: {notice}"),
        ResubscriptionItem::Item(SubscriptionItem::Data(frame)) => process(frame),
        ResubscriptionItem::Item(item) => log::info!("{item:?}"),
    }
}
```

### Order Update Stream Across Reconnects

`order_update_stream()` survives the client's automatic reconnects — the same
subscription keeps delivering once the connection returns. Updates TWS emitted
during the outage are **not** replayed. Once the new session is live, the stream
yields one `SubscriptionItem::Gap(Gap::Reconnected)` to mark the gap; rebuild
order state from snapshots when it arrives:

```rust
use ibapi::orders::{ApiOnly, ExecutionFilter};
use ibapi::subscriptions::{Gap, SubscriptionItem};

let updates = client.order_update_stream()?;

for item in updates.iter() {
    match item? {
        SubscriptionItem::Data(update) => apply(update),
        SubscriptionItem::Gap(Gap::Reconnected) => {
            // This client's open orders. Not `all_open_orders`: it also lists
            // other clients' orders and raises this client's next valid order
            // id past the highest id listed.
            reconcile_open(client.open_orders()?)?;
            reconcile_completed(client.completed_orders(ApiOnly::No)?)?;
            reconcile_fills(client.executions(ExecutionFilter::default())?)?;
        }
        // `Lagged` (async only: the consumer fell behind and updates were
        // dropped), or any other gap. `Gap` is `#[non_exhaustive]`.
        SubscriptionItem::Gap(_) => resync_all()?,
        SubscriptionItem::Notice(n) => log::warn!("{n}"),
    }
}
```

An IB-side outage (1100, then 1101/1102) leaves the socket up and yields no gap on
this stream; watch `notice_stream` for those codes and run the same reconciliation.

The `order_update_stream` rustdoc lists the full recovery steps, including the
client-id filter and idempotent updates.

### TWS Link State

`client.link_state()` returns what TWS has reported about its link to IB and the data farms: a
`LinkState` (in `ibapi::notices`) with `tws` (`TwsLink::Up`, `Lost { since }` or
`Unknown { since }`), the last status of each farm this session, and counters of 1101 and 1102
(`epoch`), 1101 (`data_losses`) and transport sessions ended (`session`). The client applies each
global notice before the notice stream delivers it, so read the state on the notices you care about
rather than keeping your own copy. It already includes the event in hand, and may include later
ones.

```rust
let mut learned_at = None;
for _event in client.notice_stream().iter() {
    let link = client.link_state();
    // Drop conclusions from an earlier session or epoch. `epoch` alone misses a socket that
    // dropped during an outage that then ended before the new session saw a 1101 or 1102.
    if learned_at.is_some_and(|key| key != (link.session, link.epoch)) {
        forget_refusals();
    }
    learned_at = Some((link.session, link.epoch));
    match link.tws {
        // 1100 (or, for a session that connected during the outage, 2110) seen, no 1101 or
        // 1102 since: TWS holds new requests or rejects them with 200.
        TwsLink::Lost { since } => pause_new_requests(since),
        // Up, or nothing reported since the session began, which is how a healthy session
        // looks. Resume on both: a session that replaced one lost during an outage starts
        // Unknown and may never see a 1101 or 1102. How long to distrust Unknown is your choice.
        TwsLink::Up | TwsLink::Unknown { .. } => resume_requests(),
        // A state a later version may add: keep the current behavior until you handle it.
        _ => {}
    }
}
```

Each transition cites a live observation in `docs/wire-facts/`, or names the probe it waits on in
`docs/block-issues.md`; [State machines](state-machines.md#link-state) lists them. A notice the
state does not expect is logged at `warn` as `spec gap: link state: ...`.

## Common Patterns

### Correlating Commissions with Executions

`CommissionAndFeesReport` joins to its `ExecutionData` by `execution_id` — the same value
carried on `Execution::execution_id`. TWS sends the execution first and the commission
shortly after, but order-status and open-order frames can land between them, so index
commissions by `execution_id` rather than assuming the two are adjacent. Both arrive on
the same streams (`executions`, `place_order`, `order_update_stream`).

```rust
use ibapi::orders::{ExecutionData, OrderUpdate};
use std::collections::HashMap;

let mut executions: HashMap<String, ExecutionData> = HashMap::new();

let updates = client.order_update_stream()?;
for update in updates.iter_data() {
    match update? {
        // A combo-level (BAG) execution or an option exercise gets no report.
        OrderUpdate::ExecutionData(exec) if !exec.expects_commission_report() => {
            println!("{} x {} no commission", exec.execution.shares, exec.contract.symbol);
        }
        OrderUpdate::ExecutionData(exec) => {
            // The execution arrives first: index it by execution_id.
            executions.insert(exec.execution.execution_id.clone(), exec);
        }
        OrderUpdate::CommissionAndFeesReport(report) => {
            // The commission follows: join it to the execution it belongs to.
            if let Some(exec) = executions.remove(&report.execution_id) {
                println!("{} x {} commission {}", exec.execution.shares, exec.contract.symbol, report.commission_and_fees);
            }
        }
        _ => {}
    }
}
```

An execution still in the map with no report has not had one yet; how long to wait before
treating it as a fill without a commission is up to you.

For an `executions` reply, `orders::pair_executions` does the join: read the reply to its end
and it returns the `Fill`s, in execution order, and the executions and reports that found no
partner (`Unpaired`).

```rust
use ibapi::orders::{pair_executions, ExecutionFilter};
use std::time::Duration;

let rows = client.executions(ExecutionFilter::default())?.collect_to_end_within(Duration::from_secs(10))?;
let (fills, unpaired) = pair_executions(rows);
```

### Concurrent Subscriptions
```rust
use std::sync::Arc;
use std::thread;

let client = Arc::new(client);

let handles: Vec<_> = contracts
    .into_iter()
    .map(|contract| {
        let client = Arc::clone(&client);
        thread::spawn(move || {
            let data = client.market_data(&contract).subscribe()?;
            process_market_data(data)
        })
    })
    .collect();
```

### Rate Limiting
Install a `RateLimiter` on the client instead of pacing requests by hand. Pass
clones of one limiter to every client on the same gateway; see the
`RateLimiter` docs for what is counted, how cancels are treated and the
default.
```rust
use ibapi::{Client, RateLimiter};

let client = Client::builder()
    .address("127.0.0.1:4002")
    .client_id(100)
    .rate_limiter(RateLimiter::default())
    .connect()
    .await?;
```
Historical-data pacing (error 162) is a separate limit the library does not enforce.

### Reconnection Handling
```rust
loop {
    // Returns at once while connected, blocks while the client reconnects, and
    // fails with Error::ConnectionFailed once the reconnect gives up
    // (Error::Shutdown after a shutdown).
    client.wait_connected()?;

    match perform_operation(&client) {
        Ok(result) => return Ok(result),
        // Lost mid-operation (ConnectionReset), or refused because the client
        // started reconnecting after wait_connected returned (Reconnecting)
        Err(e) if e.is_connection_lost() => continue,
        Err(e) => return Err(e),
    }
}
```

## Trait Composition Patterns

### Domain Traits for Shared Behavior
```rust
// Use domain traits when:
// - 2+ types need the same operation (encode, decode, validate)
// - You want to write generic functions over those types
pub trait Encodable {
    fn encode(&self) -> Result<Vec<u8>, Error>;
}

pub trait Decodable: Sized {
    fn decode(bytes: &[u8]) -> Result<Self, Error>;
}

// Implement for types that need this behavior
impl Encodable for Order { /* ... */ }
impl Encodable for Contract { /* ... */ }
```

### Extension via Composition
```rust
// Use composition when:
// - A type needs capabilities from multiple sources
// - Behavior should be added without modifying the original type
pub struct Subscription<T> {
    receiver: Receiver<T>,
    cancel_fn: Box<dyn Fn() + Send>,
}

// Add behavior via trait impls
impl<T> Iterator for Subscription<T> { /* ... */ }
impl<T> Drop for Subscription<T> { /* ... */ }
```

### Newtype Wrappers for Domain Ids
```rust
// Plain: only the parameter name says which i32 is which
fn lookup(contract_id: i32, order_id: i32) -> Contract { /* ... */ }

// Preferred: the type in rustdoc and IDE hints names the id
// The crate's id newtypes (ContractId, OrderId, AccountId, ModelCode) are transparent:
// a public field, From impls both ways and Display. Construction does not validate the
// value (an OrderId in the request-id range is rejected when an order uses it).
// Parameters take `impl Into<XId>`; returned ids and struct fields stay raw.
// See docs/rules/style/id-parameters.md.
pub struct ContractId(pub i32);

impl From<i32> for ContractId {
    fn from(id: i32) -> Self { Self(id) }
}

fn lookup(contract_id: impl Into<ContractId>) -> Contract { /* ... */ }
// Names the id; does not stop a swap: any i32, including an order id, converts.
```
