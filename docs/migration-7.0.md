# Migration Guide: 6.x to 7.0

This guide covers the breaking changes parked on `release/7.x` for `ibapi` 7.0. The sections are
grouped by area, and each has a row in its area's table in [Contents](#contents) with its class.
For 5.x → 6.0, see [`migration-6.0.md`](migration-6.0.md).

## Contents

Each row's class says what code written for 6.x sees:

- **compile**: code that used the changed API stops compiling, so the compiler finds every site.
- **compile + serde**: the same, and the only runtime difference is the serialized form (serde
  JSON, `utoipa` schema).
- **serde**: code compiles unchanged, and the only runtime difference is the serialized form.
- **runtime**: code compiles unchanged and behaves differently beyond serde; find the sites by hand.
- **mixed**: a compile break plus a behavior change beyond serde, named in the Audit column.
- **none**: changes an API new in 7.0, so no 6.x code breaks.

A row counts serde when the serialized form changes, not when the type derives `Serialize`.

**[Orders and executions](#orders-and-executions)**

| Change | Class | Audit |
|---|---|---|
| [`ExecutionData::request_id` is `Option<i32>`](#executiondatarequest_id-is-optioni32) | compile + serde | serde: a live fill is `null`; 6.x JSON loads `-1` as `Some(-1)`; `utoipa` schema: the field is nullable |
| [Order id fields that used `0` for "none" are `Option<i32>`](#order-id-fields-that-used-0-for-none-are-optioni32) | compile + serde | serde: unset is `null`; 6.x JSON loads `0` as `None`; `utoipa` schema: the fields are nullable |

**[Accounts and portfolio](#accounts-and-portfolio)**

| Change | Class | Audit |
|---|---|---|
| [`AccountPortfolioValue::unrealized_pnl` is `Option<f64>`](#accountportfoliovalueunrealized_pnl-is-optionf64) | compile + serde | serde: unset is `null` |
| [`AccountValue::account` and `AccountPortfolioValue::account` are `String`](#accountvalueaccount-and-accountportfoliovalueaccount-are-string) | compile + serde | serde: a stored `null` no longer deserializes; `utoipa` schema: the fields are required |

**[Contracts](#contracts)**

| Change | Class | Audit |
|---|---|---|
| [`ContractDetails::last_trade_time` is `Option<time::Time>`](#contractdetailslast_trade_time-is-optiontimetime) | compile + serde | serde: unset is `null` where it was `""`; `utoipa` schema: the field is nullable |
| [`ContractDetails::last_trade` replaces `ContractDetailsWithLastTrade`](#contractdetailslast_trade-replaces-contractdetailswithlasttrade) | compile + serde | serde: a new `last_trade` key, text or `null`; `utoipa` schema: a new nullable field |

**[Time zones](#time-zones)**

| Change | Class | Audit |
|---|---|---|
| [`ibapi::Tz` and `ibapi::TimeZone` come from `time-tz` 4](#ibapitz-and-ibapitimezone-come-from-time-tz-4) | compile | — |

## Orders and executions

### `ExecutionData::request_id` is `Option<i32>`

`ExecutionData::request_id` was an `i32`: the request's id on a row that answers `executions`,
`-1` on a live fill (TWS's value for "no request"), and `0` when TWS left the field out. It is
now `Option<i32>`: `Some(id)` on a row that answers `executions`, and `None` on an execution
that answers no request, such as a live fill on `place_order` or `order_update_stream`
([wire facts](wire-facts/orders.md#executions-request-id-on-replies-and-live-fills)). An id
below `1_500_000_000`, where the crate's request ids start, also reads `None`: the same test
the client uses to route the row.

```rust,ignore
// 6.x
if data.request_id == -1 {
    record_live_fill(&data);
}

// 7.0
if data.request_id.is_none() {
    record_live_fill(&data);
}
```

The compiler flags every comparison with an integer, every use as an `i32` and every struct
literal. It does not catch `{:?}` formatting, which now prints `Some(..)` or `None` where 6.x
printed the number, including in the `Debug` output of `ExecutionData`.

It does not catch the serialized form either. A live fill's `request_id` now serializes as
`null`, where it was `-1`, and in the `utoipa` schema the field is nullable and no longer
required. JSON written by 6.x still deserializes, but as stored: `-1` reads back as `Some(-1)`
and `0` as `Some(0)`, not `None`. Neither is a value the 7.0 decoder produces, so normalize
stored rows with `request_id.filter(|id| *id >= 1_500_000_000)` if you compare them with new
ones.

### Order id fields that used `0` for "none" are `Option<i32>`

Four id fields were `i32`, with `0` meaning "none":

- `Order::parent_id`
- `Order::reference_contract_id`
- `DeltaNeutralHedge::contract_id`
- `OrderStatus::parent_id`

They are now `Option<i32>`, `None` when unset. A `0` from TWS decodes as `None`, as a missing
field does: TWS sends `parent_id` `0` for an order with no parent. A request sends nothing for
`None` or `Some(0)`, as 6.x sent nothing for `0`, so the wire is unchanged. `OrderBuilder::parent`,
`OrderBuilder::pegged_to_benchmark` and the `order_builder` functions keep their signatures.

```rust,ignore
// 6.x
if status.parent_id != 0 {
    track_child(status.order_id, status.parent_id);
}
let hedge = DeltaNeutralHedge { contract_id: 265598, ..DeltaNeutralHedge::new(OrderType::Market) };

// 7.0
if let Some(parent) = status.parent_id {
    track_child(status.order_id, parent);
}
let hedge = DeltaNeutralHedge { contract_id: Some(265598), ..DeltaNeutralHedge::new(OrderType::Market) };
```

The compiler flags every comparison with an integer, every use as an `i32` and every struct
literal. It does not catch `{:?}` formatting, which now prints `Some(..)` or `None` where 6.x
printed the number, including in the `Debug` output of `Order`, `OrderStatus` and
`DeltaNeutralHedge`.

An unset id now serializes as `null`, where it was `0`, and in the `utoipa` schema the fields are
nullable and no longer required. JSON written by 6.x still loads: a stored `0` reads back as
`None`.

## Accounts and portfolio

### `AccountPortfolioValue::unrealized_pnl` is `Option<f64>`

`AccountPortfolioValue::unrealized_pnl` was `f64`. TWS leaves the figure out of a flat position's
`PortfolioValue` frame ([wire facts](wire-facts/accounts.md#flat-position-sends-0)), which read
as `0.0`. It is now `Option<f64>`, `None` for a figure TWS left out, as the
[PnL figures](migration-6.0.md#pnl-figures-are-optionf64) are since 6.0. On a flat row, `None`
means nothing is unrealized; IB's C# client reads it as `0`.

```rust,ignore
// 6.x
println!("unrealized {:.2}", row.unrealized_pnl);

// 7.0
if let Some(unrealized) = row.unrealized_pnl {
    println!("unrealized {unrealized:.2}");
}
let unrealized = row.unrealized_pnl.unwrap_or(0.0); // where the 6.x reading is wanted
```

The compiler finds every use of the field as `f64`, struct literals included.

It does not catch the serialized form. `AccountPortfolioValue` derives `Serialize` /
`Deserialize`, and an unset figure now serializes as `null`, where it was `0.0`. JSON written by
6.x still deserializes: a stored `0.0` reads back as `Some(0.0)`, not `None`.

`realized_pnl` stays `f64`: TWS sent it on every probed row, as an explicit `0` on held
positions.

### `AccountValue::account` and `AccountPortfolioValue::account` are `String`

`AccountValue::account` and `AccountPortfolioValue::account` were `Option<String>`, a leftover from
the text protocol, where older message versions left the account out. They are now `String`, as
the account is on `Position`, `PositionMulti`, `AccountSummary`, `AccountMultiValue` and
`FamilyCode`: an account TWS leaves out reads as `""`, as IB's C# client reads it. TWS sent the
account on every row of a live dump ([wire facts](wire-facts/accounts.md#accountname-is-on-every-account-updates-row)), so 6.x code reading it saw `Some`.

```rust,ignore
// 6.x
if let Some(account) = &value.account {
    println!("{account}: {} = {}", value.key, value.value);
}

// 7.0
println!("{}: {} = {}", value.account, value.key, value.value);
```

The compiler finds every use of the field as an `Option`, struct literals included. It does not
catch `{:?}` formatting, which prints `"DU1234567"` where 6.x printed `Some("DU1234567")`.

It does not catch the serialized form either. The field now serializes as a string, as it did
for `Some`, and in the `utoipa` schema it is required and no longer nullable. JSON written by 6.x
deserializes unless it stored `null`, which 6.x wrote only for a row without an account; set the
field to `""` before loading such a row.

## Contracts

### `ContractDetails::last_trade_time` is `Option<time::Time>`

`ContractDetails::last_trade_time` was a `String`: `HH:MM:SS`, or empty when TWS sends the
expiry date alone, so every caller parsed it. It is now `Option<time::Time>`, `None` when TWS
sent no time. Every live row had `HH:MM:SS` or nothing
([wire facts](wire-facts/contracts.md#contract-details-date-fields)); a bond's `HH:MM` parses
too, and text in any other form decodes to `None` rather than failing the response.
`last_trade_date_time()` loses its `Result`: it returned `Error::Parse` only for a time in
another form, which can no longer reach it.

```rust,ignore
// 6.x
let time = time::Time::parse(&details.last_trade_time, format)?;
let at = details.last_trade_date_time()?;

// 7.0
let time: Option<time::Time> = details.last_trade_time; // `None` where 6.x held ""
let at = details.last_trade_date_time();
```

The time is still wall clock with no zone. Don't localize it with `time_zone_id` for an option
on a US stock or ETF: see `last_trade_date_time`.

The compiler flags every use of the field as text, every struct literal and every `?` or
`match` on `last_trade_date_time()`. It does not catch `{:?}` formatting, which now prints
`Some(8:30:00.0)` or `None` where 6.x printed the text (`"08:30:00"`).

It does not catch the serialized form. A set time serializes as `"08:30:00"`, as in 6.x; an
unset one as `null`, where it was `""`, and in the `utoipa` schema the field is nullable and no
longer required. JSON written by 6.x still loads: `""` reads back as `None`.

### `ContractDetails::last_trade` replaces `ContractDetailsWithLastTrade`

6.x returned the last trade timestamp as TWS rendered it, zone or UTC included, only from
`fetch_with_last_trade()` and `subscribe_with_last_trade()`, wrapped with the row in
`ContractDetailsWithLastTrade { details, last_trade }`. In 7.0 it is a field of
`ContractDetails`, filled by `fetch()` and `subscribe()`, and the wrapper and both methods are
gone.

```rust,ignore
// 6.x
let rows = client.contract_details(&contract).fetch_with_last_trade()?;
let symbol = &rows[0].details.contract.local_symbol;
let last_trade = &rows[0].last_trade;

// 7.0
let rows = client.contract_details(&contract).fetch()?;
let symbol = &rows[0].contract.local_symbol;
let last_trade = &rows[0].last_trade; // Option<WireTime>
```

`last_trade_time` stays: it holds the wall clock alone, and is set for a bond's `HH:MM` time,
where `last_trade` is `None`.

The compiler flags every call to the removed methods, every use of the wrapper and every
`ContractDetails` struct literal. It does not catch the serialized form: `ContractDetails` gains
a `last_trade` key holding the text TWS sent (`"20261218 08:30:00 US/Central"`,
`"20261218-14:30:00"`) or `null`, and a nullable field in the `utoipa` schema. JSON written by
6.x, without the key, loads with `last_trade` `None`.

## Time zones

### `ibapi::Tz` and `ibapi::TimeZone` come from `time-tz` 4

`ibapi::Tz` and `ibapi::TimeZone`, the type `Client::time_zone()` returns and the trait that
reads it, are re-exports from `time-tz`, which moved from 2.x to 4.x. Code that only calls
`client.time_zone()` and `tz.name()` through the re-exports is unchanged. Code with its own
`time-tz` dependency that hands `ibapi::Tz` to it breaks:

- A `time-tz` 2 dependency's traits don't apply to the 4.x `Tz`. Move it to `time-tz = "4"`,
  with `features = ["db_impl"]` if the code names `time_tz::Tz` itself (4.x exports it only
  under that feature).
- `TimeZone` takes a lifetime: a bound `T: TimeZone` becomes `T: TimeZone<'a>`.
- Converting an `OffsetDateTime` into the zone is the `ToTimezone` trait, where it was
  `OffsetDateTimeExt`.
- `OffsetResult` is a `Result`: `Ok(v)`, `Err(OffsetError::Ambiguous(earlier, later))` and
  `Err(OffsetError::Undefined)`, where it was `Some`, `Ambiguous` and `None`.

```rust,ignore
// 6.x (time-tz 2)
use time_tz::{OffsetDateTimeExt, OffsetResult, PrimitiveDateTimeExt};
let local = now.to_timezone(tz);
match wall.assume_timezone(tz) {
    OffsetResult::Some(at) => at,
    OffsetResult::Ambiguous(earlier, _) => earlier,
    OffsetResult::None => return None,
}

// 7.0 (time-tz 4)
use time_tz::{OffsetError, PrimitiveDateTimeExt, ToTimezone};
let local = now.to_timezone(tz);
match wall.assume_timezone(tz) {
    Ok(at) => at,
    Err(OffsetError::Ambiguous(earlier, _)) => earlier,
    Err(OffsetError::Undefined) => return None,
}
```

The compiler flags every site. The crate's own decoding is unchanged: a wall-clock reading
TWS sends still resolves the same way in an ambiguous or skipped hour.
