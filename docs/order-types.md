# Order Types Guide

This guide describes all order types supported by rust-ibapi and demonstrates how to create each type using the fluent API.

The examples start from `client.order(&contract)`. To build an `Order` without a client, start from `Order::builder()` instead: the setters are the same, and `build()` returns the `Order` for `place_order` / `submit_order`.

```rust
use ibapi::orders::Order;

let order = Order::builder().buy(100).limit(150.0).build()?;
```

## Table of Contents

- [Basic Order Types](#basic-order-types)
  - [Market Order](#market-order)
  - [Limit Order](#limit-order)
  - [Stop Order](#stop-order)
  - [Stop-Limit Order](#stop-limit-order)
- [Trailing Orders](#trailing-orders)
  - [Trailing Stop](#trailing-stop)
  - [Trailing Stop Limit](#trailing-stop-limit)
- [Time-Based Orders](#time-based-orders)
  - [Market on Close (MOC)](#market-on-close-moc)
  - [Limit on Close (LOC)](#limit-on-close-loc)
  - [Market on Open](#market-on-open)
  - [Limit on Open](#limit-on-open)
  - [At Auction](#at-auction)
- [Conditional Orders](#conditional-orders)
  - [Market if Touched (MIT)](#market-if-touched-mit)
  - [Limit if Touched (LIT)](#limit-if-touched-lit)
- [Protected Orders](#protected-orders)
  - [Market with Protection](#market-with-protection)
  - [Stop with Protection](#stop-with-protection)
- [Advanced Market Orders](#advanced-market-orders)
  - [Market to Limit](#market-to-limit)
  - [Midprice Order](#midprice-order)
- [Pegged Orders](#pegged-orders)
  - [Relative/Pegged-to-Primary](#relativepegged-to-primary)
  - [Passive Relative](#passive-relative)
  - [Pegged to Market](#pegged-to-market)
  - [Pegged to Midpoint](#pegged-to-midpoint)
  - [Pegged to Stock](#pegged-to-stock)
  - [Pegged to Benchmark](#pegged-to-benchmark)
  - [IBKRATS Pegs (PEG BEST, PEG MID)](#ibkrats-pegs-peg-best-peg-mid)
- [Special Order Types](#special-order-types)
  - [Discretionary Order](#discretionary-order)
  - [Sweep to Fill](#sweep-to-fill)
  - [Block Order](#block-order)
  - [Box Top](#box-top)
  - [Volatility Order](#volatility-order)
- [Complex Orders](#complex-orders)
  - [Bracket Orders](#bracket-orders)
  - [Preset Attached Orders](#preset-attached-orders)
  - [One-Cancels-All (OCA)](#one-cancels-all-oca)
  - [Custom Linked Orders](#custom-linked-orders)
- [Algorithmic Orders](#algorithmic-orders)
  - [VWAP](#vwap)
  - [TWAP](#twap)
  - [Percentage of Volume](#percentage-of-volume)
  - [Arrival Price](#arrival-price)
  - [Adaptive](#adaptive)
  - [Close Price](#close-price)
  - [Dark Ice](#dark-ice)
  - [Accumulate/Distribute](#accumulatedistribute)
  - [AccuDistr](#accudistr)
  - [Balance Impact Risk](#balance-impact-risk)
  - [Minimise Impact](#minimise-impact)
  - [Price Variant Percentage of Volume](#price-variant-percentage-of-volume)
  - [Size Variant Percentage of Volume](#size-variant-percentage-of-volume)
  - [Time Variant Percentage of Volume](#time-variant-percentage-of-volume)

## Basic Order Types

### Market Order

A market order executes immediately at the best available price.

```rust
let order_id = client.order(&contract)
    .buy(100)
    .market()
    .submit()?;
```

**When to use:** When immediate execution is more important than price.

### Limit Order

A limit order executes at a specific price or better.

```rust
// Buy limit order - will only execute at $150.50 or lower
let order_id = client.order(&contract)
    .buy(100)
    .limit(150.50)
    .submit()?;

// Sell limit order - will only execute at $155.00 or higher
let order_id = client.order(&contract)
    .sell(100)
    .limit(155.00)
    .submit()?;
```

**When to use:** When you want to control the execution price.

### Stop Order

A stop order becomes a market order when the stop price is reached.

```rust
// Buy stop - triggers when price rises to $152.00
let order_id = client.order(&contract)
    .buy(100)
    .stop(152.00)
    .submit()?;

// Sell stop (stop loss) - triggers when price falls to $148.00
let order_id = client.order(&contract)
    .sell(100)
    .stop(148.00)
    .submit()?;
```

**When to use:** For stop-loss orders or to enter positions on breakouts.

### Stop-Limit Order

A stop-limit order becomes a limit order when the stop price is reached.

```rust
// Stop at $148.00, then place limit order at $147.50
let order_id = client.order(&contract)
    .sell(100)
    .stop_limit(148.00, 147.50)
    .submit()?;
```

**When to use:** When you want to limit losses but also control the execution price.

## Trailing Orders

### Trailing Stop

A trailing stop adjusts the stop price as the market moves in your favor.

```rust
use ibapi::orders::builder::TrailBy;

// Trail 5% behind the market, initial stop at $95
let order_id = client.order(&contract)
    .sell(100)
    .trailing_stop(TrailBy::Percent(5.0), 95.00)
    .submit()?;

// Or trail by a fixed $2.00
let order_id = client.order(&contract)
    .sell(100)
    .trailing_stop(TrailBy::Amount(2.00), 95.00)
    .submit()?;
```

**When to use:** To protect profits while allowing for upside potential.

### Trailing Stop Limit

A trailing stop that becomes a limit order when triggered.

```rust
use ibapi::orders::builder::TrailBy;

// Trailing stop limit with 5% trail and $0.50 limit offset
let order_id = client.order(&contract)
    .sell(100)
    .trailing_stop_limit(TrailBy::Percent(5.0), 95.00, 0.50)
    .submit()?;
```

**When to use:** When you want trailing protection with price control on execution.

## Time-Based Orders

### Market on Close (MOC)

Executes as a market order at or near the closing price.

```rust
let order_id = client.order(&contract)
    .buy(100)
    .market_on_close()
    .submit()?;
```

**When to use:** To execute at the day's closing price.
**Note:** Must be submitted before exchange cutoff time (typically 15-20 minutes before close).

### Limit on Close (LOC)

Executes as a limit order at the close, only if the closing price is at or better than the limit.

```rust
let order_id = client.order(&contract)
    .buy(100)
    .limit_on_close(150.00)
    .submit()?;
```

**When to use:** To participate in closing auction with price protection.

### Market on Open

Executes as a market order at market open.

```rust
let order_id = client.order(&contract)
    .buy(100)
    .market_on_open()
    .submit()?;
```

**When to use:** To participate in opening auction.

### Limit on Open

Executes as a limit order at market open.

```rust
let order_id = client.order(&contract)
    .buy(100)
    .limit_on_open(150.00)
    .submit()?;
```

**When to use:** To participate in opening auction with price protection.

### At Auction

Executes during pre-market auction period.

```rust
let order_id = client.order(&contract)
    .buy(100)
    .at_auction(150.00)
    .submit()?;
```

**Products:** Futures (FUT), Stocks (STK)
**When to use:** For pre-market auction participation.

## Conditional Orders

### Market if Touched (MIT)

Becomes a market order when the trigger price is touched.

```rust
// Buy MIT - triggers when price falls to $145.00
let order_id = client.order(&contract)
    .buy(100)
    .market_if_touched(145.00)
    .submit()?;

// Sell MIT - triggers when price rises to $155.00
let order_id = client.order(&contract)
    .sell(100)
    .market_if_touched(155.00)
    .submit()?;
```

**When to use:** To enter positions when price reaches a specific level.
**Note:** Unlike stop orders, MIT buy orders trigger on price decline, sell orders on price rise.

### Limit if Touched (LIT)

Becomes a limit order when the trigger price is touched.

```rust
// Triggers at $145.00, then places limit order at $144.50
let order_id = client.order(&contract)
    .buy(100)
    .limit_if_touched(145.00, 144.50)
    .submit()?;
```

**When to use:** Similar to MIT but with price control on execution.

## Conditional Orders with Conditions

Conditional orders allow you to specify market conditions that must be met before an order is activated. You can combine multiple conditions using AND/OR logic to create sophisticated trading strategies.

### Available Condition Types

1. **Price Condition** - Trigger when a contract reaches a specific price
2. **Time Condition** - Trigger at or after a specific time
3. **Margin Condition** - Trigger based on account margin cushion percentage
4. **Execution Condition** - Trigger when a specific contract executes
5. **Volume Condition** - Trigger when trading volume reaches a threshold
6. **Percent Change Condition** - Trigger when price changes by a percentage

### Single Condition Example

```rust
use ibapi::orders::builder::price;

// Buy when AAPL price exceeds $150
let order_id = client.order(&contract)
    .buy(100)
    .market()
    .condition(price(265598, "SMART").greater_than(150.0))
    .submit()?;
```

### Multiple AND Conditions

Use `.and_condition()` to require all conditions to be met:

```rust
use ibapi::orders::builder::{price, margin, time};
use time::macros::datetime;

// Buy only when ALL conditions are true:
// - Price > $150 AND
// - Margin cushion > 30% AND
// - Time after 2:30 PM ET
let order_id = client.order(&contract)
    .sell(50)
    .limit(155.0)
    .condition(price(265598, "SMART").greater_than(150.0))
    .and_condition(margin().greater_than(30))
    .and_condition(time().greater_than(datetime!(2025-12-30 14:30 -5)))
    .submit()?;
```

### Multiple OR Conditions

Use `.or_condition()` to trigger when any condition is met:

```rust
use ibapi::orders::builder::{price, volume};

// Buy when EITHER condition is true:
// - Price < $100 OR
// - Volume > 50 million
let order_id = client.order(&contract)
    .buy(100)
    .market()
    .condition(price(265598, "SMART").less_than(100.0))
    .or_condition(volume(265598, "SMART").greater_than(50_000_000))
    .submit()?;
```

### Mixed AND/OR Logic

Combine AND and OR logic for complex strategies:

```rust
use ibapi::orders::builder::{price, margin, time, volume};
use time::macros::datetime;

// Logic: (price > 10 AND margin < 20) OR time > X OR volume > Y
let order_id = client.order(&contract)
    .buy(100)
    .market()
    .condition(price(123445, "SMART").greater_than(10.0))
    .and_condition(margin().less_than(20))
    .or_condition(time().greater_than(datetime!(2025-10-10 09:30 -4)))
    .or_condition(volume(123445, "SMART").greater_than(10_000_000))
    .submit()?;
```

### Condition Types Reference

#### Price Condition

Monitor price movements and trigger when threshold is crossed:

```rust
use ibapi::orders::builder::price;
use ibapi::orders::conditions::TriggerMethod;

// Trigger when price goes above $150
let condition = price(265598, "SMART")
    .greater_than(150.0)
    .trigger_method(TriggerMethod::Last);
```

**Parameters:**
- `contract_id` - Contract ID (get via `contract_details()`)
- `exchange` - Exchange to monitor (e.g., "SMART", "NASDAQ")
- `.greater_than(price)` - Trigger when price rises above threshold
- `.less_than(price)` - Trigger when price falls below threshold
- `.trigger_method(method)` - Which price to use (see [`TriggerMethod`])

**Available Trigger Methods:**
- `TriggerMethod::Default` - Last for most securities, double bid/ask for OTC and options
- `TriggerMethod::DoubleBidAsk` - Two consecutive bid or ask prices
- `TriggerMethod::Last` - Last traded price
- `TriggerMethod::DoubleLast` - Two consecutive last prices
- `TriggerMethod::BidAsk` - Current bid or ask price
- `TriggerMethod::LastOrBidAsk` - Last price or bid/ask if no last price
- `TriggerMethod::Midpoint` - Mid-point between bid and ask
- `TriggerMethod::Unknown(code)` - A catch-all in case TWS adds a new trigger method

#### Time Condition

Trigger at or after a specific date/time:

```rust
use ibapi::orders::builder::time;
use time::macros::datetime;

// Trigger after 2:30 PM Eastern on Dec 30, 2025
let condition = time()
    .greater_than(datetime!(2025-12-30 14:30 -5));

// Trigger before market close
let condition = time()
    .less_than(datetime!(2025-12-30 16:00 -5));
```

**Time:** `greater_than` / `less_than` take a `time::OffsetDateTime`, sent in UTC as
`"YYYYMMDD HH:MM:SS UTC"` (`datetime!(2025-12-30 14:30 -5)` is sent as `"20251230 19:30:00 UTC"`).
TWS echoes the condition's `time` as zoned text, such as `"20251230 14:30:00 US/Eastern"`.

#### Margin Condition

Trigger based on account margin cushion percentage:

```rust
use ibapi::orders::builder::margin;

// Trigger when margin cushion falls below 30%
let condition = margin().less_than(30);

// Trigger when margin cushion exceeds 50%
let condition = margin().greater_than(50);
```

**Use case:** Risk management - close positions when margin is low, or enter new positions when margin is high.

**Calculation:** Margin cushion = (Equity with Loan Value - Maintenance Margin) / Net Liquidation Value

#### Execution Condition

Trigger when a specific contract trades in your account:

```rust
use ibapi::contracts::SecurityType;
use ibapi::orders::builder::execution;

// Trigger when MSFT executes (any fill, any side)
let condition = execution("MSFT", SecurityType::Stock, "SMART");
```

**Parameters:**
- `symbol` - Contract symbol
- `security_type` - a `SecurityType`, e.g. `SecurityType::Stock`
- `exchange` - Exchange to monitor

**Use case:** Pairs trading - automatically hedge after initial position fills.

#### Volume Condition

Trigger when cumulative daily volume reaches threshold:

```rust
use ibapi::orders::builder::volume;

// Trigger when TSLA volume exceeds 50 million shares
let condition = volume(76792991, "SMART")
    .greater_than(50_000_000);

// Trigger when volume is below average
let condition = volume(76792991, "SMART")
    .less_than(10_000_000);
```

**Note:** Volume resets daily at market open.

**Use case:** Enter positions only after sufficient liquidity is established.

#### Percent Change Condition

Trigger based on percentage price change from session open:

```rust
use ibapi::orders::builder::percent_change;

// Trigger when SPY moves up more than 2% from open
let condition = percent_change(756733, "SMART")
    .greater_than(2.0);

// Trigger on 3% decline
let condition = percent_change(756733, "SMART")
    .less_than(-3.0);
```

**Note:** Percentage is a decimal (2.0 = 2%, not 0.02). Resets at session open.

**Use case:** Momentum trading - enter on significant moves.

### Advanced Features

#### Ignoring Regular Trading Hours

By default, conditions are only evaluated during regular trading hours. To monitor conditions outside RTH, build the `Order` offline, flip `conditions_ignore_rth`, and submit:

```rust
let mut order = client.order(&contract)
    .buy(100)
    .market()
    .condition(price(265598, "SMART").greater_than(150.0))
    .build()?;
order.conditions_ignore_rth = true;  // Monitor during extended hours

let order_id = client.next_valid_order_id()?;
client.submit_order(order_id, &contract, &order)?;
```

To also evaluate conditions during the OVERNIGHT session, set `include_overnight` and `conditions_include_overnight` (requires server version 226):

```rust
order.include_overnight = true;
order.conditions_include_overnight = true;
```

TWS API 1053.01 deprecates those two in favor of the EARLY session flags. To trade the EARLY pre-session as well as extended hours, route the order to `SMART` and set `include_early`. Add `conditions_include_early` to evaluate its conditions there too. Both require server version 228:

```rust
order.include_early = true;
order.conditions_include_early = true;
```

#### Cancel vs Activate on Condition

By default, orders activate when conditions are met. Set `conditions_cancel_order = true` to reverse this so the condition cancels an unfilled order:

```rust
// Cancel order if not filled by 3:30 PM
let mut order = client.order(&contract)
    .buy(100)
    .limit(149.0)
    .condition(time().greater_than(datetime!(2025-12-30 15:30 -5)))
    .build()?;
order.conditions_cancel_order = true;  // Cancel instead of activate

let order_id = client.next_valid_order_id()?;
client.submit_order(order_id, &contract, &order)?;
```

> The fluent builder doesn't expose these two `bool`s as named setters yet;
> `OrderBuilder::build()` is the canonical escape hatch for fields without a
> dedicated builder method.

### Getting Contract IDs

Most conditions require contract IDs. Get them via `contract_details()`:

```rust
// `contract_details` returns Vec<ContractDetails>; for a single underlying,
// take the first row.
let details = client.contract_details(&Contract::stock("AAPL").build())?
    .into_iter()
    .next()
    .expect("no contract details returned");
let contract_id = details.contract.contract_id;

// Now use in conditions
let condition = price(contract_id, "SMART").greater_than(150.0);
```

### How Conditions Work

**Conjunction Logic:**
- Each condition has an `is_conjunction` flag that determines how it combines with the NEXT condition
- `.condition()` - First condition, always uses AND logic
- `.and_condition()` - Sets previous condition to AND with this one
- `.or_condition()` - Sets previous condition to OR with this one

**Evaluation:**
- Conditions are evaluated continuously during market hours (or extended hours if configured)
- Once conditions are met, the order activates immediately
- After activation, the original conditional order is replaced with a regular order

### Best Practices

1. **Test with paper trading first** - Conditional orders can be complex
2. **Get contract IDs before trading** - Cache contract IDs to avoid repeated lookups
3. **Use time conditions for time-limited opportunities** - Automatically cancel stale orders
4. **Combine price and margin conditions for risk management** - Don't trade when margin is low
5. **Monitor extended hours carefully** - Set `Order::conditions_ignore_rth` only when needed
6. **Keep conditions simple** - Complex logic can be hard to debug
7. **Use execution conditions for hedging** - Automatically place offsetting trades

### Complete Example: Risk-Managed Entry

```rust
use ibapi::orders::builder::{price, margin, time, volume};
use time::macros::datetime;

// Enter position only when:
// 1. Price is favorable (> $150)
// 2. Sufficient liquidity (volume > 80M)
// 3. After market stabilizes (> 10:00 AM)
// 4. Account has adequate margin (> 40%)
let order_id = client.order(&contract)
    .buy(100)
    .limit(151.0)
    .condition(price(265598, "SMART").greater_than(150.0))
    .and_condition(volume(265598, "SMART").greater_than(80_000_000))
    .and_condition(time().greater_than(datetime!(2025-12-30 10:00 -5)))
    .and_condition(margin().greater_than(40))
    .good_till_canceled()
    .submit()?;
```

## Protected Orders

### Market with Protection

Market order with protection against extreme price movements.

```rust
let order_id = client.order(&contract)
    .buy(100)
    .market_with_protection()
    .submit()?;
```

**Products:** Futures
**When to use:** For futures trading when you want market execution with some price protection.

### Stop with Protection

Stop order with protection against extreme price movements.

```rust
let order_id = client.order(&contract)
    .sell(100)
    .stop_with_protection(148.00)
    .submit()?;
```

**Products:** Futures
**When to use:** For stop-loss orders in futures with price protection.

## Advanced Market Orders

### Market to Limit

Starts as a market order, unfilled portion becomes a limit order.

```rust
let order_id = client.order(&contract)
    .buy(100)
    .market_to_limit()
    .submit()?;
```

**When to use:** To get immediate partial fills while limiting price on remainder.

### Midprice Order

Seeks to fill at the midpoint between bid and ask.

```rust
// Midprice order with price cap at $151.00
let order_id = client.order(&contract)
    .buy(100)
    .midprice()
    .price_cap(151.00)
    .submit()?;

// Midprice order without price cap
let order_id = client.order(&contract)
    .buy(100)
    .midprice()
    .submit()?;
```

**Requirements:** TWS 975+, US stocks with Smart routing only
**When to use:** To potentially get better prices than the spread.

## Pegged Orders

### Relative/Pegged-to-Primary

Seeks more aggressive price than the National Best Bid/Offer (NBBO).

```rust
// Buy with $0.05 more aggressive than best bid, cap at $150.50
let order_id = client.order(&contract)
    .buy(100)
    .relative(0.05)
    .price_cap(150.50)
    .submit()?;

// Without price cap
let order_id = client.order(&contract)
    .buy(100)
    .relative(0.05)
    .submit()?;
```

**Products:** CFD, STK, OPT, FUT
**When to use:** For aggressive order placement relative to NBBO.

### Passive Relative

Seeks less aggressive price than NBBO for better queue position.

```rust
// Sell with $0.05 less aggressive offset
let order_id = client.order(&contract)
    .sell(100)
    .passive_relative(0.05)
    .submit()?;
```

**Products:** STK, WAR
**When to use:** To join the queue with passive pricing.

### Pegged to Market

Pegs to the national best offer minus the offset for a buy, or the national best bid plus the offset for a sell.

```rust
let order_id = client.order(&contract)
    .buy(100)
    .pegged_to_market(0.05)
    .submit()?;
```

**Products:** STK

### Pegged to Midpoint

Pegs to the NBBO midpoint, adjusted by the offset, and never beyond the limit price.

```rust
// Offset $0.01, limit $150.00
let order_id = client.order(&contract)
    .buy(100)
    .pegged_to_midpoint(0.01, 150.00)
    .submit()?;
```

**Products:** STK

### Pegged to Stock

An option order whose price moves by delta times the change in the underlying stock price, starting from a starting price. Enter delta as an absolute value: TWS treats it as positive for calls and negative for puts.

```rust
// Start at $2.10, move 0.5 per $1 in the stock, measured from $150.00;
// cancel if the stock leaves $140-$160
let order_id = client.order(&option_contract)
    .buy(1)
    .pegged_to_stock(0.5, 2.10)
    .stock_reference_price(150.00)
    .stock_range(140.00, 160.00)
    .submit()?;
```

Without `stock_reference_price`, the NBBO midpoint when the order is placed is used. Routed to BOX, the order is an Auction Pegged to Stock order and may enter BOX's price improvement auction.

**Products:** OPT

### Pegged to Benchmark

An order whose price tracks a different contract, given by contract id and exchange.

```rust
// Start at $50.00; move $0.02 for every $0.01 the reference contract moves,
// while it trades between $48 and $52
let order_id = client.order(&contract)
    .buy(100)
    .pegged_to_benchmark(50.00, 12345, "ISLAND")
    .pegged_change_amount(0.02)
    .reference_change_amount(0.01)
    .stock_reference_price(49.00)
    .reference_range(48.00, 52.00)
    .submit()?;
```

Add `.pegged_change_amount_decrease()` to move the order price opposite the reference contract. `reference_range` and `stock_range` write the same `Order` fields.

### IBKRATS Pegs (PEG BEST, PEG MID)

Pegged orders for IBKR's ATS. Route the contract to `IBKRATS`; the order is not held, which both methods set (TWS leaves an IBKRATS peg `Inactive` without it).

```rust
use ibapi::orders::builder::{CompeteAgainstBest, MidOffsets};

let contract = Contract::stock("AAPL").on_exchange("IBKRATS").build();

// Improve on the best bid by $0.01, up to $150, against quotes of 200+ shares
let order_id = client.order(&contract)
    .buy(100)
    .peg_best(150.00, CompeteAgainstBest::Offset(0.01))
    .min_compete_size(200)
    .submit()?;

// Compete up to the midpoint instead
let order_id = client.order(&contract)
    .buy(100)
    .peg_best(150.00, CompeteAgainstBest::UpToMid(MidOffsets { at_whole: 0.02, at_half: 0.025 }))
    .submit()?;

// Peg to the midpoint, offset by $0.02 at a whole-penny midpoint and $0.025 at a half-penny one
let order_id = client.order(&contract)
    .buy(100)
    .peg_mid(150.00, MidOffsets { at_whole: 0.02, at_half: 0.025 })
    .submit()?;
```

`peg_mid` is the IBKRATS form of PEG MID; [Pegged to Midpoint](#pegged-to-midpoint) is the offset form for other venues. For a plain not-held limit order on IBKRATS, `order_builder::limit_ibkrats`.

**Products:** STK

## Special Order Types

### Discretionary Order

Limit order with hidden discretionary amount for price improvement.

```rust
// Visible limit at $50.00, willing to pay up to $50.10
let order_id = client.order(&contract)
    .buy(100)
    .discretionary(50.00, 0.10)
    .submit()?;
```

**Products:** STK only
**When to use:** To hide your true price willingness from the market.

### Sweep to Fill

Prioritizes speed of execution over price, sweeping through multiple price levels.

```rust
let order_id = client.order(&contract)
    .sell(500)
    .sweep_to_fill(49.95)
    .submit()?;
```

**Products:** CFD, STK, WAR
**When to use:** When immediate execution of large orders is critical.

### Block Order

For large option orders with minimum 50 contracts.

```rust
let order_id = client.order(&option_contract)
    .buy(100)
    .block(2.50)
    .submit()?;
```

**Products:** OPT (ISE exchange only)
**Requirements:** Minimum 50 contracts
**When to use:** For large option trades seeking better execution.

### Box Top

Executes as a market order at the best price; any unfilled remainder becomes a limit order at the fill price.

```rust
let order_id = client.order(&option_contract)
    .buy(10)
    .box_top()
    .submit()?;
```

**Products:** OPT (BOX exchange only)

### Volatility Order

Prices an option order from a volatility figure, given as a percentage (`40.0` = 40%); TWS derives the limit price.

```rust
use ibapi::orders::VolatilityType;

let order_id = client.order(&option_contract)
    .buy(10)
    .volatility_order(40.0, VolatilityType::Annual)
    .submit()?;
```

**Products:** FOP, OPT
**Optional:** `.reference_price_type(..)` sets how TWS computes the limit price.

## Complex Orders

### Bracket Orders

Creates a parent order with attached take-profit and stop-loss orders.

```rust
let bracket_ids = client.order(&contract)
    .buy(100)
    .bracket()
    .entry_limit(50.00)    // Entry price
    .take_profit(55.00)    // Take profit at $55
    .stop_loss(45.00)      // Stop loss at $45
    .submit_all()?;

// Access individual order IDs
println!("Parent order: {}", bracket_ids.parent);
println!("Take profit: {}", bracket_ids.take_profit);
println!("Stop loss: {}", bracket_ids.stop_loss);
```

**When to use:** To automatically manage risk and profit targets.

### Preset Attached Orders

Asks TWS to attach a stop-loss and/or profit-taker to the order, priced from the order
presets configured in TWS (Global Configuration → Presets). No child prices are sent;
the client allocates the child order ids and TWS creates the children. Requires server
version 218.

```rust
let ids = client.order(&contract)
    .buy(100)
    .limit(50.00)
    .preset_stop_loss()
    .preset_profit_taker()
    .submit()?;

println!("Parent order: {}", ids.parent);
println!("Stop loss: {:?}", ids.stop_loss);      // Option<i32>
println!("Profit taker: {:?}", ids.profit_taker);
```

If no preset is defined for the instrument, TWS discards the parent too: error 10355 on the
order update stream, then status `Cancelled`. `submit()` doesn't wait for this, so watch
`client.order_update_stream()`. For a `place_order` subscription instead, set
`Order::preset_stop_loss_order_id` / `preset_profit_taker_order_id` to ids from
`client.next_order_id()`.

**When to use:** When stop-loss / profit-taker offsets are managed as TWS presets rather than
computed by your code.

### One-Cancels-All (OCA)

Groups orders where execution of one cancels all others.

```rust
use ibapi::orders::OcaType;

let order1 = client.order(&contract1)
    .buy(100)
    .limit(50.00)
    .build()?;

let order2 = client.order(&contract2)
    .buy(100)
    .limit(45.00)
    .build()?;

// Puts every order in "MyOCA" with the given type, overwriting any group already set.
let order_ids = client.submit_oca_orders("MyOCA", OcaType::CancelWithBlock, vec![
    (contract1.clone(), order1),
    (contract2.clone(), order2),
])?;
```

All orders are checked before any is sent: if one fails (an empty group, `OcaType::None`, an id in
the request range), none goes out.

**When to use:** When you want multiple entry strategies but only one execution.

### Custom Linked Orders

For a parent and children that a bracket doesn't cover, such as several exits, assign the ids
yourself and send the chain with `submit_orders`. Each order goes out as built: set `transmit`
false on every order but the last, and TWS holds the chain until the last one releases it.

```rust
let (parent_id, first_id, last_id) = (client.next_order_id(), client.next_order_id(), client.next_order_id());

let mut entry = client.order(&contract).buy(100).limit(150.0).build()?;
entry.transmit = false;
let mut first_exit = client.order(&contract).sell(50).limit(160.0).parent(parent_id).build()?;
first_exit.transmit = false;
let last_exit = client.order(&contract).sell(50).limit(170.0).parent(parent_id).build()?;

client.submit_orders([
    (parent_id, &contract, &entry),
    (first_id, &contract, &first_exit),
    (last_id, &contract, &last_exit),
])?;
```

All orders are checked before any is sent: a repeated id, id 0, an id in the request range or an
`Order::order_id` that is set and differs from the id paired with the order sends none. A held
order gets no status and isn't listed by `open_orders`, so keep the ids: if a send fails partway,
`Error::OrdersPartiallySent` names the ids that may be at TWS, and you cancel them by id after
reconnecting.

**When to use:** When your framework assigns order ids, or the chain isn't a single bracket.

## Algorithmic Orders

IB provides several algorithmic order strategies that automatically slice orders over time to minimize market impact. These algos are available for most US stocks and can significantly improve execution quality for large orders.

### VWAP

Volume Weighted Average Price seeks to achieve the VWAP from order submission to market close.

```rust
use ibapi::orders::builder::vwap;

let order_id = client.order(&contract)
    .buy(1000)
    .limit(150.0)
    .algo(vwap()
        .max_pct_vol(0.2)
        .start_time("09:00:00 US/Eastern")
        .end_time("16:00:00 US/Eastern")
        .allow_past_end_time(true)
        .no_take_liq(true)
        .build()?)
    .submit()?;
```

**Parameters:**
- `max_pct_vol(0.1-0.5)` - Maximum participation rate as % of volume
- `start_time` - Start time (format: "HH:MM:SS TZ")
- `end_time` - End time (format: "HH:MM:SS TZ")
- `allow_past_end_time` - Continue trading after end time
- `no_take_liq` - Passive only, don't take liquidity
- `speed_up` - Speed up execution in momentum

**When to use:** For large orders where you want to match the market's volume-weighted average price.

### TWAP

Time Weighted Average Price slices orders evenly over time.

```rust
use ibapi::orders::builder::{twap, TwapStrategyType};

let order_id = client.order(&contract)
    .buy(1000)
    .limit(150.0)
    .algo(twap()
        .strategy_type(TwapStrategyType::Marketable)
        .start_time("09:30:00 US/Eastern")
        .end_time("16:00:00 US/Eastern")
        .build()?)
    .submit()?;
```

**Parameters:**
- `strategy_type` - Execution style:
  - `Marketable` - Cross the spread when needed
  - `MatchingMidpoint` - Execute at midpoint
  - `MatchingSameSide` - Stay on one side of spread
  - `MatchingLast` - Match last traded price
- `start_time` - Start time
- `end_time` - End time
- `allow_past_end_time` - Continue after end time

**When to use:** For even distribution of execution across time.

### Percentage of Volume

Controls participation rate relative to market volume.

```rust
use ibapi::orders::builder::pct_vol;

let order_id = client.order(&contract)
    .buy(1000)
    .limit(150.0)
    .algo(pct_vol()
        .pct_vol(0.1)
        .start_time("09:30:00 US/Eastern")
        .end_time("16:00:00 US/Eastern")
        .no_take_liq(true)
        .build()?)
    .submit()?;
```

**Parameters:**
- `pct_vol(0.1-0.5)` - Target participation rate
- `start_time` - Start time
- `end_time` - End time
- `no_take_liq` - Passive only

**When to use:** To limit market impact while participating at a consistent rate.

### Arrival Price

Targets the bid/ask midpoint at the time of order arrival.

```rust
use ibapi::orders::builder::{arrival_price, RiskAversion};

let order_id = client.order(&contract)
    .buy(1000)
    .limit(150.0)
    .algo(arrival_price()
        .max_pct_vol(0.1)
        .risk_aversion(RiskAversion::Neutral)
        .start_time("09:30:00 US/Eastern")
        .end_time("16:00:00 US/Eastern")
        .force_completion(true)
        .build()?)
    .submit()?;
```

**Parameters:**
- `max_pct_vol(0.1-0.5)` - Maximum participation rate
- `risk_aversion` - Urgency level:
  - `GetDone` - Complete quickly
  - `Aggressive` - Favor speed over price
  - `Neutral` - Balance speed and price
  - `Passive` - Favor price over speed
- `start_time` - Start time
- `end_time` - End time
- `force_completion` - Complete by end time
- `allow_past_end_time` - Continue after end time

**When to use:** When you want to benchmark against arrival price.

### Adaptive

Combines IB's Smart Routing with a user-defined urgency level.

```rust
use ibapi::orders::builder::{adaptive, AdaptivePriority};

let order_id = client.order(&contract)
    .buy(1000)
    .limit(150.0)
    .algo(adaptive()
        .priority(AdaptivePriority::Normal)
        .build()?)
    .submit()?;
```

**Parameters:**
- `priority` - Urgency level:
  - `Urgent` - Complete quickly, less concerned with price
  - `Normal` - Balanced speed and price improvement
  - `Patient` - Prefer price improvement, accept slower execution

**When to use:** As a simple drop-in for a single-line algo decision; the algorithm handles routing and price discovery on your behalf.

### Close Price

Minimizes slippage relative to the closing auction price.

```rust
use ibapi::orders::builder::{close_price, RiskAversion};

let order_id = client.order(&contract)
    .buy(1000)
    .limit(150.0)
    .algo(close_price()
        .max_pct_vol(0.2)
        .risk_aversion(RiskAversion::Neutral)
        .start_time("15:30:00 US/Eastern")
        .force_completion(true)
        .build()?)
    .submit()?;
```

**Parameters:**
- `max_pct_vol(0.1-0.5)` - Maximum participation rate
- `risk_aversion` - Urgency level (`GetDone` / `Aggressive` / `Neutral` / `Passive`)
- `start_time` - When to begin executing
- `force_completion` - Complete by the close

**When to use:** When you want to benchmark against the closing auction price.

### Dark Ice

Hidden order with randomized display sizes - only the configured slice is visible to the market.

```rust
use ibapi::orders::builder::dark_ice;

let order_id = client.order(&contract)
    .buy(10000)
    .limit(150.0)
    .algo(dark_ice()
        .display_size(100)
        .start_time("09:30:00 US/Eastern")
        .end_time("16:00:00 US/Eastern")
        .build()?)
    .submit()?;
```

**Parameters:**
- `display_size` - Visible portion of the order
- `start_time` - Start time
- `end_time` - End time
- `allow_past_end_time` - Continue after end time

**When to use:** For large orders where you want to disguise total quantity to avoid moving the market.

### Accumulate/Distribute

Slices an order into random increments at random intervals to disguise trading intent over a long horizon.

```rust
use ibapi::orders::builder::accumulate_distribute;

let order_id = client.order(&contract)
    .buy(10000)
    .limit(150.0)
    .algo(accumulate_distribute()
        .component_size(100)
        .time_between_orders(60)
        .randomize_time_20(true)
        .randomize_size_55(true)
        .wait_for_fill(true)
        .active_time_start("20260101-09:30:00 US/Eastern")
        .active_time_end("20260101-16:00:00 US/Eastern")
        .build()?)
    .submit()?;
```

**Parameters:**
- `component_size` - Size of each child slice
- `time_between_orders` - Seconds between slices
- `randomize_time_20` - Randomize the interval by ±20%
- `randomize_size_55` - Randomize the slice size by ±55%
- `give_up` - Give-up account
- `catch_up` - Catch up if the algo falls behind schedule
- `wait_for_fill` - Wait for previous slice to fill before next
- `active_time_start` / `active_time_end` - Active period (format: "YYYYMMDD-HH:MM:SS TZ")

**When to use:** For very large orders worked over hours or days where camouflage matters more than speed.

### AccuDistr

A separate IBKR algorithm from `AD` (Accumulate/Distribute) with a smaller parameter set, plus an explicit time zone and route order type. Strategy string on the wire is `"AccuDistr"`.

```rust
use ibapi::orders::builder::accu_distr;
use ibapi::orders::OrderType;

let order_id = client.order(&contract)
    .buy(1000)
    .limit(150.0)
    .algo(accu_distr()
        .time_between_orders(60)
        .route_order_type(OrderType::Limit)
        .component_size(100)
        .active_time_start("20260101-09:30:00")
        .active_time_end("20260101-16:00:00")
        .active_time_tz("US/Eastern")
        .build()?)
    .submit()?;
```

**Parameters:**
- `time_between_orders` - Seconds between slices
- `route_order_type` - `OrderType` of the child orders (e.g. `OrderType::Limit`, `Market`, `Relative`)
- `component_size` - Size of each child slice
- `active_time_start` / `active_time_end` - Active period (format: "YYYYMMDD-HH:MM:SS")
- `active_time_tz` - Time zone for the active period (e.g., "US/Eastern", "GMT")

The IBKR algo docs page does not explicitly enumerate this algo's parameters; the parameter shape is taken from IBKR's canonical Testbed sample (`samples/CSharp/Testbed/AvailableAlgoParams.cs`).

**When to use:** When you need an Accumulate/Distribute style algo and explicit control over the routing order type and time zone matters more than the broader parameter set of `AD`.

### Balance Impact Risk

Balances market impact against the risk of adverse price movement.

```rust
use ibapi::orders::builder::{balance_impact_risk, RiskAversion};

let order_id = client.order(&contract)
    .buy(1000)
    .limit(150.0)
    .algo(balance_impact_risk()
        .max_pct_vol(0.2)
        .risk_aversion(RiskAversion::Neutral)
        .force_completion(true)
        .build()?)
    .submit()?;
```

**Parameters:**
- `max_pct_vol(0.1-0.5)` - Maximum participation rate
- `risk_aversion` - Urgency level
- `force_completion` - Complete the order

**When to use:** When you want IB's algo to choose the impact/risk tradeoff for you given your urgency.

### Minimise Impact

Slices the order to match the market average while keeping participation within a cap.

```rust
use ibapi::orders::builder::minimise_impact;

let order_id = client.order(&contract)
    .buy(1000)
    .limit(150.0)
    .algo(minimise_impact()
        .max_pct_vol(0.2)
        .build()?)
    .submit()?;
```

**Parameters:**
- `max_pct_vol(0.1-0.5)` - Maximum participation rate

**When to use:** Single-knob algo when you want to limit market impact and don't need price-time benchmarking.

### Price Variant Percentage of Volume

Participation rate varies with the market price - increases as the price improves and decreases as it deteriorates.

```rust
use ibapi::orders::builder::pct_vol_price;

let order_id = client.order(&contract)
    .buy(1000)
    .limit(150.0)
    .algo(pct_vol_price()
        .pct_vol(0.2)
        .delta_pct_vol(0.1)
        .min_pct_vol_4_px(0.1)
        .max_pct_vol_4_px(0.4)
        .start_time("09:30:00 US/Eastern")
        .end_time("16:00:00 US/Eastern")
        .build()?)
    .submit()?;
```

**Parameters:**
- `pct_vol(0.1-0.5)` - Base participation rate
- `delta_pct_vol(0.1-0.5)` - Rate delta applied as price moves
- `min_pct_vol_4_px(0.1-0.5)` - Lower participation bound
- `max_pct_vol_4_px(0.1-0.5)` - Upper participation bound
- `start_time` / `end_time` - Active window
- `no_take_liq` - Passive only

All four percentage fields are validated to IB's 10-50% range.

**When to use:** When you want participation to scale with how favorable the price is.

### Size Variant Percentage of Volume

Participation rate varies linearly between two rates as the order is filled.

```rust
use ibapi::orders::builder::pct_vol_size;

let order_id = client.order(&contract)
    .buy(1000)
    .limit(150.0)
    .algo(pct_vol_size()
        .start_pct_vol(0.1)
        .end_pct_vol(0.4)
        .start_time("09:30:00 US/Eastern")
        .end_time("16:00:00 US/Eastern")
        .build()?)
    .submit()?;
```

**Parameters:**
- `start_pct_vol(0.1-0.5)` - Rate at start
- `end_pct_vol(0.1-0.5)` - Rate at end
- `start_time` / `end_time` - Active window
- `no_take_liq` - Passive only

**When to use:** When you want to ramp participation up or down as remaining size changes.

### Time Variant Percentage of Volume

Participation rate varies linearly between two rates over the active time window.

```rust
use ibapi::orders::builder::pct_vol_time;

let order_id = client.order(&contract)
    .buy(1000)
    .limit(150.0)
    .algo(pct_vol_time()
        .start_pct_vol(0.1)
        .end_pct_vol(0.4)
        .start_time("09:30:00 US/Eastern")
        .end_time("16:00:00 US/Eastern")
        .build()?)
    .submit()?;
```

**Parameters:**
- `start_pct_vol(0.1-0.5)` - Rate at start
- `end_pct_vol(0.1-0.5)` - Rate at end
- `start_time` / `end_time` - Active window
- `no_take_liq` - Passive only

**When to use:** When you want participation to scale with elapsed time rather than filled quantity.

### Manual Algo Order Construction

For custom algo strategies or parameters not exposed by the builders, drop down to the
advanced / BYO-id path: build an `Order` value directly, allocate the id with
`next_order_id()`, and submit via `place_order` (returns a per-order subscription) or
`submit_order` (fire-and-forget):

```rust
use ibapi::contracts::TagValue;
use ibapi::orders::{Order, Action, OrderType};

let order = Order {
    order_type: Some(OrderType::Limit),
    action: Action::Buy,
    total_quantity: 1000.0,
    limit_price: Some(150.0),
    algo_strategy: "Vwap".to_string(),
    algo_params: vec![
        TagValue { tag: "maxPctVol".to_string(), value: "0.2".to_string() },
        TagValue { tag: "startTime".to_string(), value: "09:00:00 US/Eastern".to_string() },
        TagValue { tag: "endTime".to_string(), value: "16:00:00 US/Eastern".to_string() },
    ],
    ..Default::default()
};

let order_id = client.next_order_id();
client.place_order(order_id, &contract, &order)?;
```

### Algo Order Best Practices

1. **Use limit prices** - Always set a limit price as a safety cap
2. **Consider market hours** - Most algos work best during regular trading hours
3. **Start conservative** - Use lower participation rates initially (0.1-0.2)
4. **Monitor execution** - Review fills to calibrate future algo parameters
5. **Test with small orders** - Validate algo behavior before large trades

## Order Modifiers

### Time in Force

Control how long an order remains active:

```rust
// Good till canceled
let order_id = client.order(&contract)
    .buy(100)
    .limit(150.00)
    .good_till_canceled()
    .submit()?;

// Good till specific date
let order_id = client.order(&contract)
    .buy(100)
    .limit(150.00)
    .good_till_date(datetime!(2024-12-31 23:59:59 -5))
    .submit()?;

// Fill or kill - must fill entirely immediately or cancel
let order_id = client.order(&contract)
    .buy(100)
    .limit(150.00)
    .fill_or_kill()
    .submit()?;

// Immediate or cancel - fill what's possible, cancel remainder
let order_id = client.order(&contract)
    .buy(100)
    .limit(150.00)
    .immediate_or_cancel()
    .submit()?;
```

### Trading Hours

```rust
// Allow execution outside regular trading hours
let order_id = client.order(&contract)
    .buy(100)
    .limit(150.00)
    .outside_rth()
    .submit()?;

// Regular hours only (default)
let order_id = client.order(&contract)
    .buy(100)
    .limit(150.00)
    .regular_hours_only()
    .submit()?;
```

### Hidden Orders

```rust
// Hide order from market depth (NASDAQ only)
let order_id = client.order(&contract)
    .buy(100)
    .limit(150.00)
    .hidden()
    .submit()?;
```

**Note:** Hidden orders only work for NASDAQ-routed orders.

## What-If Orders

Analyze margin and commission impact without placing the order:

```rust
let analysis = client.order(&contract)
    .buy(100)
    .limit(150.00)
    .what_if()
    .analyze()?;

// Each figure is `Option<f64>`: `None` when TWS sent no value.
println!("Initial margin: {:?}", analysis.initial_margin_after);
println!("Maintenance margin: {:?}", analysis.maintenance_margin_after);
println!("Commission: {:?}", analysis.commission_and_fees);
```

## Important Notes

1. **Exchange Support:** Not all order types are supported on all exchanges
2. **Product Restrictions:** Some order types are limited to specific products (stocks, options, futures, etc.)
3. **Time Restrictions:** Orders like MOC/LOC have submission cutoff times
4. **Minimum Requirements:** Block orders require minimum quantities
5. **TWS Version:** Some features like Midprice orders require specific TWS versions

## Error Handling

An order needs a side (`buy`, `sell`, ...) and an order type (`market`, `limit`, ...). The builder tracks both in its type, so `build()`, `submit()` and `analyze()` without either don't compile; the same goes for a bracket without its entry, take-profit or stop-loss, and `exercise_options` without `exercise` or `lapse`.

Values are checked at build time:

```rust
use ibapi::builder::ValidationError;
use ibapi::Error;

// This will return an error - invalid price (NaN)
let result = client.order(&contract)
    .buy(100)
    .limit(f64::NAN)  // Invalid price
    .build();

match result {
    Err(Error::Validation(ValidationError::InvalidPrice(price))) => {
        println!("Invalid price: {}", price);
    }
    _ => {}
}
```

`build()`, `submit()` and `analyze()` return a bad value as `Error::Validation(ValidationError)`, as do `place_order`, `submit_order`, `cancel_order_with` and `global_cancel_with` for an `ext_operator` TWS would reject, and `place_order`, `submit_order` and `submit_orders` for an `Order::order_id` that is set and differs from the order id passed with the order (`ValidationError::InvalidField`). A required input the type can't track is `Error::InvalidArgument`: `.order_type(..)` with a type whose price no earlier setter wrote (`.order_type(OrderType::Limit)` with no limit price), or `time_in_force(TimeInForce::GoodTillDate)` without a date.

## Custom Order Construction

While the fluent API provides a convenient interface for creating common order types, you can also manually construct `Order` objects for more advanced or specialized scenarios. Orders can be submitted using either `place_order` or `submit_order` methods. This is the BYO-id / advanced path; reach for it when you need to set order fields not exposed by the fluent builder.

```rust
use ibapi::orders::{Order, Action, OrderType, TimeInForce};

// Manually construct an order.
let order = Order {
    action: Action::Buy,
    order_type: Some(OrderType::Limit),
    total_quantity: 100.0,
    limit_price: Some(150.50),
    tif: TimeInForce::GoodTillCanceled,
    outside_rth: true,
    ..Default::default()
};

// Get the next valid order ID.
let order_id = client.next_order_id();

// Submit using place_order (returns subscription for updates)
let subscription = client.place_order(order_id, &contract, &order)?;

// Or using submit_order (fire-and-forget; monitor via order_update_stream())
client.submit_order(order_id, &contract, &order)?;
```

This approach is useful when:
- You need to set order fields not exposed by the fluent API
- You're migrating code from other TWS API implementations
- You need maximum control over order construction
- You're implementing custom order strategies

**Note:** When manually constructing orders, you're responsible for ensuring all required fields are set correctly and the combination is valid for the target exchange and product type.

## Best Practices

1. **Use specific order types:** Choose the most appropriate order type for your strategy
2. **Set time in force:** Always consider how long your order should remain active
3. **Handle errors:** Check for validation errors when building orders
4. **Test with paper trading:** Always test new order types in paper trading first
5. **Check product support:** Verify the order type is supported for your product type