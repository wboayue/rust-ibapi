---
id: validation-vs-invalid-argument
title: Bad data values are Validation, wrong request shape or settings are InvalidArgument
cluster: style
status: active
triggers:
  - returning an error for a bad input from a builder, constructor, FromStr or client method
  - adding a check on a field of a caller-built Order, Contract or request
  - about to write Error::InvalidArgument(format!(..))
symbols: [Error::Validation, Error::InvalidArgument, ValidationError, ibapi::builder]
related: [builder-enum-coverage, param-budget, id-partition]
precedents: ["#1169", "#1249", "#1331", "#1332", "#1333", "#1354", "#1374", "#1379", "#1428", "#1444", "#1467", "#1482", "#1495", "#1483", "#1518", "#1527", "#1271"]
---

Classify by what the check rejects, not by where the value probably came from or who is likely
to fix it:

- **A data value fails a check on its value.** Data is what the request is about: a quantity,
  price or strike, an expiry, a date or a date range (`between` with `end <= start`), a symbol,
  an id, a field of a caller-built `Order` or `Contract`, text parsed into a request parameter.
  An id check that has its own `Error` variant keeps it (`OrderIdInRequestRange`, see
  [id partition](../wire/id-partition.md)). Otherwise it is a typed
  `ibapi::builder::ValidationError` variant: returned bare from a constructor, `FromStr`, or a
  builder's `build()` whose checks are all `ValidationError`s (`Result<Self, ValidationError>`);
  a builder that can also return `InvalidArgument` returns `ibapi::Error`. Anything returning
  `ibapi::Error` wraps it as `Error::Validation`.
- **The request's shape or the client's configuration is wrong**: a missing or conflicting call
  the type can't track, a call that no value makes valid for this request (`.ending()` on a
  continuous future, `AdjustedLast` with an end date), or a tuning knob (`buffer_limit(0)`,
  a `ClientBuilder` setting). A setting is not data even when it is a number: it tunes how the
  client fetches or buffers, not what it asks TWS for. That is `Error::InvalidArgument(String)`.

A date range is data even when code computes it, as a quantity is. If a check still fits both,
it is `Validation`: a variant costs a caller who doesn't match it nothing, and a message string
costs a caller who does match it a text parser.

Add a `ValidationError` variant rather than formatting a value into a string. When the invalid
state is a missing or conflicting call, prefer typestate (`ibapi::builder::Missing`) to either
error; a defaulted parameter (`= Missing`) keeps callers that don't name the type compiling.
`InvalidArgument` is for what the type can't track, such as a price that depends on the
`OrderType` value passed to `OrderBuilder::order_type(..)`. `ValidationError` has no
missing-field variant.

The exception is `ClientBuilder`: a missing `address` or `client_id`, or `address` with
`connector`, stays `InvalidArgument` from `connect()`. It fires once, at startup, before any
request, so typestate would buy little, and it would break callers that set the builder up
conditionally from config.

`Error::Parse` is for text that came from TWS: decoders, and the `impl_wire_enum!` and
`BarTimestamp` parsers they call. A `FromStr` whose text comes from the caller returns
`ValidationError`: `Duration`, `BarSize`, historical `WhatToShow`, and realtime `WhatToShow`
through the `impl_wire_enum!` `caller_input` form. Use that form for a new wire enum no decoder
reads. The expiry types return `ValidationError` too, though `Expiry::from_wire` also parses TWS
text with them: it turns a failure into `Expiry::Unknown`, so no decode error surfaces.
`ValidationError` is `#[non_exhaustive]`, so a new variant is not a breaking change.

## Why

Before #1249 the split was by module, not by meaning: order builders returned `Validation`,
everything else `InvalidArgument`. So one call could fail both ways. `place_order` returned
`Validation` for a bad quantity built through `OrderBuilder` but `InvalidArgument` for a bad
`ext_operator`. A caller re-prompting for a mistyped expiry had to match on message text. A
data value needs a variant to match on, because it can come from a user, a file or an earlier
response, and the caller re-prompts, skips or clamps it. A wrong request shape or setting only
needs a message that says what to change, because no value fixes it and no one catches it.

Until #1428 the directive asked "who fixes it", and the node listed a date from user input on the
`Validation` side and a `historical_data` range on the `InvalidArgument` side, both of which
describe `between(start, end)`. Asking what the check rejects gives one answer for it.

`ValidationError` lives in `ibapi::builder`, not `orders::builder`, because it is the payload of
the crate-wide `Error::Validation` and contracts use it too. A constructor that returns
`ValidationError` instead of `ibapi::Error` gives the narrowest type. `?` still converts through
`#[from]`, so callers that return `ibapi::Error` see no difference.

Typestate removes the error path entirely, as the condition builders did for a missing
comparison ([migration guide](../../migration-6.0.md#condition-builders-require-a-comparison-before-build)) and the
order builders for a side, an order type or a bracket leg
([migration guide](../../migration-6.0.md#order-builders-require-a-side-an-order-type-and-bracket-legs-at-compile-time)). `OrderBuilder` gained two parameters for it: a builder with dozens of optional
fields still pays for typestate only in the setters that change the state.

## Precedents

- #1169 — order builders' `submit` / `analyze` / `build_order` moved from `InvalidArgument`
  text to `Error::Validation(ValidationError)`; the split was still per module.
- #1249 — the rule stated: `ValidationError` moved to `ibapi::builder`, gained `InvalidField` and
  `InvalidDate`. `ext_operator`, `ExpirationDate` / `ContractMonth` / `Expiry` construction and
  parsing, `Strike::new`, and option / `ContractBuilder` strike and expiry checks moved to it.
  Required-field checks, `Contract::spread`, `historical_data` ranges and `ClientBuilder`
  stayed `InvalidArgument`. `ContractBuilder` now runs `Strike::new` too, so it rejects the
  zero / NaN strikes it used to pass. Review caught that zero was over-reach: TWS reads
  strike 0 as unset and resolves the contract from its id (`docs/wire-facts/contracts.md`),
  so zero still passes with a `contract_id` or `local_symbol`.
- #1331 — `Duration`, `BarSize` and historical and realtime `WhatToShow` `FromStr` moved from
  `Error::Parse` to `ValidationError::InvalidField`: no decoder calls them, so the text is always
  caller input. Review caught realtime `WhatToShow`, which shares the wire-enum macro but is never
  decoded; the macro gained a `caller_input` form for it. The decoded wire enums stayed on
  `Error::Parse`. `ValidationError` became `#[non_exhaustive]`.
- #1332 — `OrderBuilder` (side, order type), `BracketOrderBuilder` (entry,
  take-profit, stop-loss) and `ExerciseOptionsBuilder` (exercise / lapse) became typestate and
  `ValidationError::MissingRequiredField` was removed. What the type can't see stayed a runtime
  check, now `InvalidArgument`: `order_type(..)` without the price its value needs,
  `pegged_to_benchmark` without `reference_contract`, `GoodTillDate` without a date.
  `OrderBuilder::build()` moved from `ValidationError` to `ibapi::Error` to carry both.
- #1333 — typestate for two of the #1249 holdouts. `HistoricalDataBuilder` gained a date-range
  parameter (`date_spec::{EndingOnly, DurationOnly, DurationEnding, Between}`), so no
  range, `between` mixed with `duration` / `ending`, and `subscribe_with_updates` after an end
  date stopped compiling; checks on the values (`end <= start`, continuous-future end dates)
  stayed `InvalidArgument`. `SpreadBuilder<L = Missing>` gets `build()` only after a leg, and its
  remaining check, an empty symbol, became `ValidationError::InvalidField`, returned bare.
  `SpreadBuilder` had no type parameters before; the directive dropped "if the type already
  carries type parameters" after a defaulted one cost no caller anything. Review caught the cost
  typestate does carry: an optional end date or a runtime list of legs can't be applied in place
  any more (the [migration guide](../../migration-6.0.md#historical_data-and-contractspread-reject-a-missing-or-conflicting-setting-at-compile-time)
  shows the generic-function and first-leg patterns).
- #1354 — `ContractBuilder::build` requires a security type unless a contract id or security id
  identifies the contract (TWS's 321 otherwise). `InvalidArgument`, not typestate: the
  requirement is an OR across three optional setters on the field-minimal escape hatch, which
  typestate can't express without a parameter per setter.
- #1374 — `HistoricalTicksBuilder<A = Missing>` (`tick_anchor::{Starting, Ending}`): exactly one
  anchor before the terminals, as TWS's `reqHistoricalTicks` takes, and `between` / `latest`
  only before either. Inputs a call silently ignored became compile errors: a tick count on a
  paged request (`count` lives on the anchored states only), and an anchor set before
  `between`. The value checks (`end <= start`) stayed `InvalidArgument`.
- #1379 — `Contract::index` returned a `Contract` with an exchange guessed from the symbol, and
  most guesses drew 200. `IndexBuilder<E = Missing>` holds the exchange in its parameter and
  gets `build()` only after `on_exchange`; with nothing left to check, `build()` returns
  `Contract`, not a `Result`.
- #1428 — counter-example to the #1249, #1333 and #1374 calls on date ranges: `between` with
  `end <= start` (`historical_data` and `historical_ticks`) and a continuous-future `between`
  starting at or after now moved from `InvalidArgument` to `ValidationError::InvalidRange
  { start, end, reason }`. A backfill resuming from its last tick computes the range at runtime
  and could tell a bad one from any other `InvalidArgument` only by its text. The directive
  dropped "who fixes it", which put this check on both sides, for "what the check rejects".
  `.ending()` on a continuous future and `buffer_limit` stayed `InvalidArgument`: no end date
  makes the first valid, and the second is a tuning knob.
- #1444 — `OptionBuilder::build()` returned `Result<Contract, Error>` though its only checks
  (strike, `expires_on` date) are `ValidationError`s; it now returns `ValidationError` bare,
  like `SpreadBuilder::build()`. A builder returns `ibapi::Error` only when it also carries an
  `InvalidArgument` (`OrderBuilder`, `ContractBuilder`).
- #1467 — `pegged_to_benchmark` took the reference contract as arguments, so the #1332 runtime
  check for it became reachable only through `order_type(..)`, as a `missing_input`
  `InvalidArgument` like the other inputs that path leaves unset.
- #1482 — confirmed the split on two live-verified rejections. `historical_data` with
  `WhatToShow::Schedule` is `InvalidArgument`: no value makes that request shape valid (TWS
  answers with a schedule frame the bar decoder can't read). A non-positive `Duration` is
  `ValidationError::InvalidField`: a data value TWS rejects with 321, checked in `FromStr` and in
  the one encoder every duration is sent through.
- #1495 — `market_depth` takes its row count as `u16`, and a count of 0 is
  `ValidationError::InvalidField` from `subscribe()`: a data value TWS rejects with 321, checked
  in the builder as `HistoricalTicksBuilder::count` is.
- #1483 — counter-example to the typestate preference: `ClientBuilder` keeps `InvalidArgument`
  from `connect()` for a missing `address` or `client_id` and for `address` with `connector`.
  The owner declined typestate there for 6.0, because the error fires once at startup and the
  change would break callers that set the builder up conditionally from config.
- #1518 — `register_timezone_alias` returns `InvalidArgument` for an empty name or a target the
  tz database does not resolve: an alias configures how the client reads TWS's zone names and is
  part of no request, like a `ClientBuilder` setting.
- #1527 — `option_chain` with `SecurityType::Future` is `InvalidArgument` from `subscribe` and
  `fetch`, with nothing sent. Since #1513 only `futures_option_chain` sends the exchange TWS
  requires for a futures underlying, so no value makes that request valid (TWS answered 321),
  the same shape as `WhatToShow::Schedule` in #1482. The same check gives an empty exchange passed
  to `futures_option_chain` `ValidationError::InvalidField`: there the request shape is right and
  the value is bad, though TWS answers both with the same 321.
- #1271 — `SpreadBuilder::build()` grew from the #1333 empty-symbol check to TWS's leg rules,
  all `ValidationError` returned bare: a ratio below 1 or a contract id at or below 0 is
  `InvalidField` on that leg field, and a combo whose legs are wrong together (ratios with a
  common factor, fewer than two legs, a repeated contract id) is `InvalidCombination`. TWS
  answers the first group with 321 and leaves the one-leg and repeated-leg combos unanswered.
