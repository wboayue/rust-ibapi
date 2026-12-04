# Contract Builder API

The Contract Builder API provides a type-safe, ergonomic way to create contracts for various financial instruments. It leverages Rust's type system to prevent invalid contracts at compile time while offering an intuitive, discoverable interface.

## Table of Contents

- [Key Features](#key-features)
- [Quick Start](#quick-start)
- [Contract Types](#contract-types)
  - [Stocks](#stocks)
  - [Options](#options)
  - [Futures](#futures)
  - [Continuous Futures](#continuous-futures)
  - [Forex](#forex)
  - [Cryptocurrency](#cryptocurrency)
  - [Index](#index)
  - [Bonds](#bonds)
  - [Spreads and Combos](#spreads-and-combos)
- [Strong Types](#strong-types)
- [Type-State Pattern](#type-state-pattern)
- [Error Handling](#error-handling)
- [Typed Entry Points vs `ContractBuilder`](#typed-entry-points-vs-contractbuilder)
- [Best Practices](#best-practices)

## Key Features

- **Type Safety**: Required fields are enforced at compile time
- **Zero Invalid States**: Impossible to build incomplete contracts
- **Smart Defaults**: Sensible defaults for exchanges, currencies, and multipliers
- **Discoverable API**: IDE autocomplete guides you through the process
- **Strongly Typed**: No more string typos for exchanges, currencies, or option rights

## Quick Start

```rust
use ibapi::contracts::Contract;

// Simple stock contract
let aapl = Contract::stock("AAPL").build();

// Stock with customization
let toyota = Contract::stock("7203")
    .on_exchange("TSEJ")
    .in_currency("JPY")
    .build();
```

## Contract Types

### Stocks

The simplest contract type. Defaults to SMART routing and USD currency.

```rust
use ibapi::contracts::Contract;

// Basic stock - uses SMART routing and USD
let stock = Contract::stock("AAPL").build();

// European stock - disambiguate which listing we want
let european_stock = Contract::stock("SAN")
    .on_exchange("SMART")  // Use SMART routing for best execution
    .primary("IBIS")       // But we want the IBIS listing (not Madrid, etc.)
    .in_currency("EUR")
    .build();

// Stock with trading class
let stock_with_class = Contract::stock("IBKR")
    .trading_class("NMS")
    .build();
```

#### Exchange vs Primary Exchange

- **`on_exchange()`** - Where to route your order (e.g., SMART, NASDAQ, NYSE)
- **`primary()`** - Which listing of the stock you want (for disambiguation)

Common patterns:
```rust
// US stock - usually no primary_exchange needed
let us_stock = Contract::stock("AAPL")
    .on_exchange("SMART")  // Route via SMART (default)
    .build();

// Dual-listed stock - specify which listing
let dual_listed = Contract::stock("BMW")
    .on_exchange("SMART")  // Route via SMART for best price
    .primary("IBIS")       // We want the German listing, not another
    .in_currency("EUR")
    .build();

// Direct routing to specific exchange
let direct_route = Contract::stock("BMW")
    .on_exchange("IBIS")   // Route directly to IBIS
    .primary("IBIS")       // And it's the IBIS listing we want
    .in_currency("EUR")
    .build();
```

### Options

Options require strike price and expiration date. The builder enforces these at compile time; `build()` returns `ValidationError::InvalidPrice` for a strike that isn't positive and finite.

```rust
use ibapi::contracts::{Contract, ExpirationDate};

// Call option
let call = Contract::call("AAPL")
    .strike(150.0)  // build() checks it is positive and finite
    .expires_on(2024, 12, 20)
    .build()?;

// Put option with custom exchange
let put = Contract::put("SPY")
    .strike(450.0)
    .expires(ExpirationDate::new(2024, 3, 15)?)
    .on_exchange("CBOE")
    .multiplier(100)
    .build()?;

// Weekly options (expires next Friday)
let weekly_call = Contract::call("QQQ")
    .strike(400.0)
    .expires_weekly()
    .build()?;

// Monthly options (third Friday of the month)
let monthly_put = Contract::put("IWM")
    .strike(200.0)
    .expires_monthly()
    .build()?;

// Note: These won't compile (type safety!)
// let invalid = Contract::call("AAPL").build();  // Missing strike and expiry
// let invalid = Contract::call("AAPL").strike(150.0).build();  // Missing expiry
```

### Futures

Futures contracts with flexible expiration options.

```rust
use ibapi::contracts::{Contract, ContractMonth};

// Next quarterly month (Mar/Jun/Sep/Dec), from today's date alone
let nq_quarter = Contract::futures("NQ")
    .next_quarter()
    .build();

// Futures with specific expiration
let cl_futures = Contract::futures("CL")
    .expires_in(ContractMonth::new(2024, 6)?)
    .build();

// Custom futures on specific exchange
let zc_futures = Contract::futures("ZC")
    .expires_in(ContractMonth::new(2024, 12)?)
    .on_exchange("ECBOT")
    .build();

// Month-less open query — enumerate every listing via contract_details(..)
// and pick the month by your own roll rule.
let es_query = Contract::futures("ES")
    .on_exchange("CME")
    .in_currency("USD")
    .any_month()
    .build();
```

#### The front month

The crate can't tell the front month from the date: ES lists only quarterly months, CL's
contracts expire the month before their contract month, and on 2026-12-02 IB had already
rolled GC and ZN while December was still listed. Ask TWS instead: `client.front_month`
takes a continuous future and returns the contract IB treats as its front month, as a `FUT`.

```rust
use ibapi::contracts::Contract;

let crude = Contract::continuous_futures("CL").on_exchange("NYMEX").build();
let front = client.front_month(&crude).await?.contract;
// CLF7 on 2026-12-02
```

**Note:** The futures builder leaves the multiplier unset (`None`) by default, allowing TWS to determine the correct value. Use `.multiplier()` only when needed for non-standard contracts.

### Continuous Futures

Continuous futures cannot be used with real time data or to place orders, only for historical data,
`contract_details` and `Client::front_month` (see [The front month](#the-front-month)).

```rust
use ibapi::contracts::Contract;

// ES contract
let es_front = Contract::continuous_futures("ES")
    .on_exchange("CME")
    .build();

// Custom futures on specific exchange
let zc_futures = Contract::continuous_futures("ZC")
    .on_exchange("ECBOT")
    .build();
```

### Forex

Foreign exchange pairs with automatic pair formatting.

```rust
use ibapi::contracts::Contract;

// EUR/USD pair
let eur_usd = Contract::forex("EUR", "USD").build();

// GBP/JPY with custom exchange
let gbp_jpy = Contract::forex("GBP", "JPY")
    .on_exchange("IDEALPRO")
    .build();
```

### Cryptocurrency

Digital assets with Paxos as the default exchange.

```rust
use ibapi::contracts::Contract;

// Bitcoin
let btc = Contract::crypto("BTC")
    .build();  // Defaults to PAXOS exchange and USD

// Ethereum with custom settings
let eth = Contract::crypto("ETH")
    .in_currency("EUR")
    .on_exchange("PAXOS")
    .build();
```

### Index

Market indices. The host exchange is required and differs by index (VIX on `SMART` drew
error 200). The currency is optional: without it, contract details, historical bars and ticks,
head timestamps and delayed market data matched the index's own currency, and a different
currency drew error 200 in the two cases probed. See
[wire facts](wire-facts/contracts.md#index-exchanges-that-resolve) for the indices and requests
probed and what was not settled.

```rust
use ibapi::contracts::Contract;

// S&P 500 on CBOE
let spx = Contract::index("SPX").on_exchange("CBOE").build();

// Nasdaq-100 on NASDAQ (not CBOE)
let ndx = Contract::index("NDX").on_exchange("NASDAQ").build();

// DAX on EUREX, currency stated
let dax = Contract::index("DAX").on_exchange("EUREX").in_currency("EUR").build();

// `build()` is not available until `on_exchange` is called
// let vix = Contract::index("VIX").build();  // does not compile
```

### Bonds

Bond contracts can be created using CUSIP or ISIN identifiers.

```rust
use ibapi::contracts::Contract;

// US Treasury bond by CUSIP
let treasury = Contract::bond_cusip("912810RN0");

// European bond by ISIN
let euro_bond = Contract::bond_isin("DE0001102309");

// Corporate bond by CUSIP
let corporate = Contract::bond_cusip("037833100");  // Apple bond
```

The bond builder automatically:
- Sets the correct security ID type (CUSIP or ISIN)
- Determines currency based on ISIN country code
- Uses SMART exchange routing

### Spreads and Combos

Complex multi-leg strategies with type-safe leg construction.

`Contract::spread` takes the combo's symbol, usually the underlying: TWS rejects a combo without one (error 321), so `build()` rejects an empty symbol.

```rust
use ibapi::contracts::{ButterflyLegs, CollarLegs, Contract, IronCondorLegs, LegAction};

// Vertical spread
let vertical = Contract::spread("AAPL")
    .vertical(11111, 22222)  // Long and short contract IDs
    .build()?;

// Long calendar: sell the near expiry, buy the far one (same strike and right)
let calendar = Contract::spread("AAPL")
    .long_calendar(20001, 20002)  // Near and far contract IDs
    .build()?;

// Straddle (same strike) and strangle (different strikes): buy a call and a put
let straddle = Contract::spread("AAPL")
    .straddle(40001, 40002)  // Call and put contract IDs
    .build()?;

// Butterfly: buy 1 lower, sell 2 middle, buy 1 upper
let butterfly = Contract::spread("AAPL")
    .butterfly(ButterflyLegs {
        lower: 30001,
        middle: 30002,
        upper: 30003,
    })
    .build()?;

// Iron condor: a put vertical plus a call vertical, legs named
let iron_condor = Contract::spread("AAPL")
    .iron_condor(IronCondorLegs {
        long_put: 10001,
        short_put: 10002,
        short_call: 10003,
        long_call: 10004,
    })
    .build()?;

// Collar: buy the stock, buy a put floor, sell a call cap
let collar = Contract::spread("AAPL")
    .collar(CollarLegs {
        stock: 265598,
        put: 10005,
        call: 10006,
        shares_per_contract: 100,  // the option's deliverable; not always 100
    })
    .build()?;

// Custom ratio spread: buy 1, sell 2
let ratio_spread = Contract::spread("AAPL")
    .add_leg(50001, LegAction::Buy)
        .done()
    .add_leg(50002, LegAction::Sell)
        .ratio(2)
        .done()
    .build()?;
```

`build()` also rejects legs TWS rejects or never answers: a ratio below 1, ratios with a common
factor (2:2 is 1:1 at twice the order quantity), fewer than two legs, and the same contract id
twice.

From the leg contracts `contract_details` returns, `Contract::spread_from_legs()` derives the
symbol (several underlyings sorted and comma-joined) and currency, and a futures leg keeps its
exchange:

```rust
use ibapi::contracts::{Contract, LegAction};

// `near` and `far`: ES futures contracts from `client.contract_details(..)`
let calendar = Contract::spread_from_legs()
    .leg(&near, LegAction::Sell)
        .done()
    .leg(&far, LegAction::Buy)
        .done()
    .build()?;
```

## Strong Types

The API uses strong types instead of strings to prevent errors:

### Exchanges

IBKR supports 160+ exchanges worldwide. `Exchange` wraps any exchange code; it has no named constants, so build one from the code.

```rust
use ibapi::contracts::Exchange;

// Create exchanges from string literals
let exchange = Exchange::from("SMART");        // Smart routing
let exchange = Exchange::from("NASDAQ");       // NASDAQ
let exchange = Exchange::from("NYSE");         // NYSE
let exchange = Exchange::from("CBOE");         // CBOE
let exchange = Exchange::from("CME");          // CME (formerly GLOBEX)
let exchange = Exchange::from("IDEALPRO");     // Forex
let exchange = Exchange::from("PAXOS");        // Crypto

// Any other exchange code
let exchange = Exchange::from("ARCA");         // NYSE Arca
let exchange = Exchange::from("IBIS");         // XETRA
let exchange = Exchange::from("SEHK");         // Hong Kong

// Builder methods accept string literals directly
let contract = Contract::stock("AAPL")
    .on_exchange("NASDAQ")  // String literal converted automatically
    .build();
```

### Currencies

IBKR supports trading in many currencies. `Currency` wraps any currency code; it has no named constants, so build one from the code.

`Currency::default()` is `USD`, and so is the currency of a `Contract` struct literal that ends in
`..Default::default()`, as with the stock, option and futures builders. A contract listed only in
another currency (an HSI future on HKFE, `700` on SEHK) draws error 200 "No security definition
has been found" until its currency is set. An empty currency lets TWS resolve a contract with one
listing, but is ambiguous for a stock on `SMART` listed in several currencies (error 200).

A `..Default::default()` literal also takes exchange `SMART` and leaves the security type unset.
`ContractBuilder::new()` leaves the exchange empty unless `.exchange(..)` sets one.

```rust
use ibapi::contracts::Currency;

// Create currencies from string literals
let currency = Currency::from("USD");          // US Dollar
let currency = Currency::from("EUR");          // Euro
let currency = Currency::from("GBP");          // British Pound
let currency = Currency::from("JPY");          // Japanese Yen
let currency = Currency::from("CHF");          // Swiss Franc
let currency = Currency::from("CAD");          // Canadian Dollar
let currency = Currency::from("AUD");          // Australian Dollar
let currency = Currency::from("HKD");          // Hong Kong Dollar
let currency = Currency::from("CNH");          // Offshore RMB

// Any other currency code
let currency = Currency::from("SEK");          // Swedish Krona
let currency = Currency::from("NOK");          // Norwegian Krone
let currency = Currency::from("INR");          // Indian Rupee

// Builder methods accept string literals directly
let contract = Contract::stock("7203")
    .in_currency("JPY")  // String literal converted automatically
    .build();
```

### Option Rights

```rust
use ibapi::contracts::OptionRight;

let right = OptionRight::Call;  // Converts to "C"
let right = OptionRight::Put;   // Converts to "P"
```

## Type-State Pattern

The builders use Rust's type system to track required fields:

```rust
use ibapi::builder::Missing;
use ibapi::contracts::{Contract, ExpirationDate, OptionBuilder};

// The option builder tracks which fields are set in its type parameters
let builder1: OptionBuilder<Missing, Missing> = Contract::call("AAPL");
let builder2: OptionBuilder<f64, Missing> = builder1.strike(150.0);
let builder3: OptionBuilder<f64, ExpirationDate> = builder2.expires_on(2024, 12, 20);
let contract = builder3.build()?;  // Build only available when all required fields are set

// A spread tracks whether it has a leg yet
use ibapi::contracts::{HasLegs, SpreadBuilder};
let spread: SpreadBuilder<Missing> = Contract::spread("AAPL");
let spread: SpreadBuilder<HasLegs> = spread.vertical(11111, 22222);
let combo = spread.build()?;

// An index needs its exchange; the type parameter holds it once set
use ibapi::contracts::{Exchange, IndexBuilder};
let index: IndexBuilder<Missing> = Contract::index("SPX");
let index: IndexBuilder<Exchange> = index.on_exchange("CBOE");
let spx = index.build();
```

## Error Handling

The API validates inputs and returns errors for invalid data. A data value that fails a check
(a strike, a date) is an `ibapi::builder::ValidationError`, which `OptionBuilder::build()` and
`SpreadBuilder::build()` return as is and `ContractBuilder::build()` wraps in
`Error::Validation`. A missing required field (an option strike, a spread's legs) is caught at
compile time where a typed builder can, and is `Error::InvalidArgument` where it can't
(`ContractBuilder` without a symbol):

```rust
use ibapi::builder::ValidationError;
use ibapi::contracts::{Contract, ContractMonth, Strike};

// Strike price validation
let result = Strike::new(-10.0);
assert_eq!(result, Err(ValidationError::InvalidPrice(-10.0)));  // Negative strikes are invalid

// Spread validation: `build()` exists only after a leg; an empty symbol is a bad value
let unnamed = Contract::spread("").vertical(11111, 22222).build();
assert!(matches!(unnamed, Err(ValidationError::InvalidField { field: "Contract::symbol", .. })));

// Option strike validation happens in build()
let bad_strike = Contract::call("AAPL").strike(-10.0).expires_on(2024, 12, 20).build();
assert!(matches!(bad_strike, Err(ValidationError::InvalidPrice(_))));  // Strikes must be positive and finite

// So does the expires_on date; ExpirationDate::new and ContractMonth::new check theirs
let bad_date = Contract::call("AAPL").strike(150.0).expires_on(2024, 2, 30).build();
assert!(bad_date.is_err());  // Not a calendar date
assert!(ContractMonth::new(2024, 13).is_err());

// Missing option fields are caught at compile time
// This won't compile:
// let invalid = Contract::call("AAPL").build();  // Missing required fields
```

## Typed Entry Points vs `ContractBuilder`

The typed entry points (`Contract::stock()`, `Contract::call()`, ...) are the
canonical way to build contracts: required fields are enforced at compile time
and common cases need little boilerplate.

```rust
use ibapi::contracts::Contract;

let contract = Contract::stock("AAPL").build();
```

`ContractBuilder::new()` is the field-minimal escape hatch for security types
with no typed entry point (warrants, `contract_id`-only lookups, ...). It
checks fields at runtime, so `build()` returns a `Result`.

```rust
use ibapi::contracts::{ContractBuilder, SecurityType};

let warrant = ContractBuilder::new()
    .symbol("AAPL")
    .security_type(SecurityType::Warrant)
    .exchange("SMART")
    .currency("USD")
    .build()?;
```

## Best Practices

1. **Use specific entry points**: Start with `Contract::stock()`, `Contract::call()`, etc. for clarity
2. **Let the compiler help**: Missing required fields will be caught at compile time
3. **Flexible types**: Builder methods accept string literals directly (e.g., `.on_exchange("SMART")`), or use `Exchange::from("SMART")` for explicit type creation
4. **Leverage defaults**: Don't specify values that match the defaults
5. **Handle errors appropriately**: Strike validation and spread building return `Result`
