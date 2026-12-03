---
id: place-vs-submit
title: place returns the order's event stream, submit does not
cluster: style
status: active
triggers:
  - naming a method or builder terminal that places an order with TWS
  - a client method or terminal returns Subscription<PlaceOrder>
  - renaming a submit or place method
symbols: [place_order, submit_order, submit_orders, submit_oca_orders, OrderBuilder, AttachedOrdersBuilder, BracketOrderBuilder, ExerciseOptionsBuilder, PlaceOrder]
related: [id-parameters, domain-module-layout]
precedents: ["#901", "#1210", "#1509"]
---

A call that places a live order and returns that order's event stream
(`Subscription<PlaceOrder>`) is named `place*`. A call that places one and returns without a
stream (`()`, an order id, an id struct) is named `submit*`; the caller watches
`order_update_stream()` for what follows. Pick the name from the return type, not from the
builder it sits on.

## Detail

As of #1509, the order-placing surface splits cleanly:

| `place*` → `Subscription<PlaceOrder>` | `submit*` → no stream |
|---|---|
| `Client::place_order` | `Client::submit_order`, `submit_orders` → `()` |
| `ExerciseOptionsBuilder::place` | `OrderBuilder::submit` → `i32` |
| | `AttachedOrdersBuilder::submit` → `AttachedOrderIds` |
| | `BracketOrderBuilder::submit_all` → `BracketOrderIds` |
| | `submit_oca_orders` → `Vec<i32>` |

Each name exists in both the async and blocking client. List the names on each side with:

```bash
grep -rnE 'pub (async )?fn (place|submit)[a-z_]*' src --include=*.rs | grep -v -e _tests.rs -e testdata
```

That finds only names already following the rule. To catch a terminal under another name,
search by behavior and check each enclosing fn:

```bash
grep -rnE 'Subscription<PlaceOrder>|\.(place_order|submit_order|submit_orders)\(' src --include=*.rs \
  | grep -v -e _tests.rs -e testdata -e '///' -e '//!'
```

Out of scope:
- `OrderBuilder::analyze` sends a what-if order through `place_order`, but nothing is placed and
  it returns the computed `OrderState`, not a stream or ids.
- `UpdateConfigBuilder::submit` sends a config update, not an order, and returns the one-shot
  response.

A new terminal that streams the order's events goes on the `place` side even when its siblings
on the same builder are `submit`. One that stops returning the stream (or starts) is renamed in
the same PR, with a `docs/migration-7.0.md` section ([user docs sync](../docs/user-docs-sync.md)).

## Why

The two families differ in what the caller must do next. With `place`, status, executions and
rejections for this order arrive on the returned subscription. With `submit`, nothing comes back
but ids; status and rejections arrive on `order_update_stream()`, where rejections are
`SubscriptionItem::Notice` items that `filter_data()` drops. A caller who sees `submit` expects
only ids back and drops the returned value, and with it the order's events. Dropping the stream
does not cancel the order, so nothing errors to flag the mistake.

## Precedents

- #901 — introduced `ExerciseOptionsBuilder` with a `submit` terminal returning
  `Subscription<ExerciseOptions>`: the one `submit` that streams.
- #1210 — changed that stream's item type to `PlaceOrder`; the name stayed `submit`.
- #1509 — renamed `ExerciseOptionsBuilder::submit` to `place` (async and blocking), with a
  migration section. `submit` was the builder's only terminal, so every `exercise_options`
  caller met the name. No other order-placing terminal returned the stream.
