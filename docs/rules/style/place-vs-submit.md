---
id: place-vs-submit
title: place returns the order's event stream, submit does not
cluster: style
status: active
triggers:
  - naming a method or builder terminal that sends an order to TWS
  - a client method or terminal returns Subscription<PlaceOrder>
  - renaming a submit or place method
symbols: [place_order, submit_order, submit_orders, submit_oca_orders, OrderBuilder, BracketOrderBuilder, ExerciseOptionsBuilder, PlaceOrder]
related: [id-parameters, domain-module-layout]
precedents: ["#1210", "#1509"]
---

A call that sends an order and returns that order's event stream (`Subscription<PlaceOrder>`)
is named `place*`. A call that sends and returns without a stream (`()`, an order id, an id
struct) is named `submit*`; the caller watches `order_update_stream()` for what follows. Pick
the name from the return type, not from the builder it sits on.

## Detail

As of #1509, the order-sending surface splits cleanly:

| `place*` → `Subscription<PlaceOrder>` | `submit*` → no stream |
|---|---|
| `Client::place_order` | `Client::submit_order`, `submit_orders` → `()` |
| `ExerciseOptionsBuilder::place` | `OrderBuilder::submit` → `i32` |
| | attached-order `submit` → `AttachedOrderIds` |
| | `BracketOrderBuilder::submit_all` → `BracketOrderIds` |
| | `submit_oca_orders` → `Vec<i32>` |

Each name exists in both the async and blocking client. Regenerate the table with:

```bash
grep -rnE 'pub (async )?fn (place|submit)[a-z_]*' src --include=*.rs | grep -v -e _tests.rs -e testdata
```

Out of scope: `UpdateConfigBuilder::submit` sends a config update, not an order, and returns
the one-shot response. The rule is about order-sending calls only.

A new terminal that streams the order's events goes on the `place` side even when its siblings
on the same builder are `submit`. One that stops returning the stream (or starts) is renamed in
the same PR, with a `docs/migration-6.0.md` section ([user docs sync](../docs/user-docs-sync.md)).

## Why

The two families differ in what the caller must do next. With `place`, status, executions and
rejections for this order arrive on the returned subscription. With `submit`, nothing comes back
but ids; status and rejections arrive on `order_update_stream()`, where rejections are
`SubscriptionItem::Notice` items that `filter_data()` drops. A caller who reads `submit` and
assumes the second shape discards the stream that carries the first.

`ExerciseOptionsBuilder::submit` was the one break: #1210 made it return
`Subscription<PlaceOrder>`, but it kept the name of the builder terminals that return ids.
Dropping the subscription does not cancel the exercise, so the cost was a lost stream, not a
wrong order. Small, but every `exercise_options` caller met the name: `submit` was its only
terminal.

## Precedents

- #1210 — `exercise_options` started returning `Subscription<PlaceOrder>`; the terminal kept
  the name `submit`, creating the one exception.
- #1509 — renamed `ExerciseOptionsBuilder::submit` to `place` (async and blocking), with a
  migration section. No other order-sending terminal returned the stream.
