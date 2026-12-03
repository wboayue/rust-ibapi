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

**[Accounts and portfolio](#accounts-and-portfolio)**

| Change | Class | Audit |
|---|---|---|
| [`AccountPortfolioValue::unrealized_pnl` is `Option<f64>`](#accountportfoliovalueunrealized_pnl-is-optionf64) | compile + serde | serde: unset is `null` |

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
