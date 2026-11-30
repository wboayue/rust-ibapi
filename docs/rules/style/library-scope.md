---
id: library-scope
title: The library states what TWS does; the application decides what to do about it
cluster: style
status: active
triggers:
  - adding a public type that keeps state across messages, requests or orders
  - adding a tracker, matcher, ledger or state machine a consumer feeds frames into
  - a PR says "every consumer writes this" as its motivation
  - adding a timer, retry budget, grace window or polling cadence to a public API
  - reviewing a PR motivated by a downstream framework's needs
symbols: [Quote, account_summary_snapshots, resubscribing, between, Notice]
related: [review-claims, restrict-after-callers, param-budget]
precedents: ["#837", "#957", "#1127", "#1135", "#1269", "#1385"]
---

A public item belongs in `ibapi` when at least one holds:

1. **It needs crate-private access**: routing, session generation, the order-id floor, the
   dispatcher's farm state. A caller cannot build it from the public API.
2. **The crate uses it itself.** Exposing an internal is a separate, smaller question.
3. **It states a wire fact with no policy**: what TWS sends, accepts, or means for one message,
   or the shape one request's replies fold into (`Notice::category`, `Quote`,
   `account_summary_snapshots`, `between()` pages split at TWS's limit).

Anything else goes to a companion crate or the consumer, even when every consumer writes it.
That covers state spanning several requests or orders keyed by the caller's identity (per-order
trackers, fill/commission ledgers across streams, combo fill assembly), and any behavior that
rests on a timer or retry budget the caller would reasonably tune.

## Tests to apply

- **Can a caller write it from the public API alone?** If yes, condition 1 fails; it needs 2
  or 3.
- **Does it pick a number?** A polling cadence, a grace window, a wait budget. A number that
  bounds a library operation is fine when the caller can set it (`one_shot_timeout`). A number
  inside a state machine the caller feeds is policy: out.
- **How many recordings back each rule?** A row resting on one paper session, or on IB's docs
  with no capture, is a guess. In the library every consumer inherits it, and a fix breaks every
  consumer.
- **Who calls it?** No caller in the crate and no named consumer means the
  [restrict after callers](../workflow/restrict-after-callers.md) problem in reverse: a public
  surface nobody exercises.

## Why

The crate is a client. Its contract is the wire: decode it, type it, route it, and say what each
message means where a probe settles it. That contract is narrow enough to verify with
`docs/wire-facts/` and fixtures. An order-management layer is not: it encodes decisions (when an
order counts as dead, how long to wait for a commission, when to reopen a stream) that differ
per application and change when TWS does. Once public, each of those decisions is a breaking
change to revise, and its tests and docs are maintained here, at several thousand lines
per subsystem.

"Every consumer writes this" is evidence of demand, not of placement. A companion crate serves
the same demand without binding the client's release cycle to it, and can depend on `ibapi`
for the wire facts it rests on.

## Precedents

- #1127 — `Quote` folds one market data stream's ticks into a value. One request, no timer: in.
- #957 — `account_summary_snapshots` folds rows into a snapshot ending at the reply's `End`
  marker: in.
- #837 — `between()` returns the requested range; later splits at TWS's per-request limit are
  a wire fact applied to one logical request: in.
- #1135 — `Client::resubscribing` reopens the caller's own request after a reconnect the crate
  observed. In under condition 1 (it needs the reconnect signal). The line runs through its
  extensions: reopening on a notice a probe recorded stays in, but timers and waits layered on
  it are policy and need a caller-settable knob or a companion crate.
- #1269 → #1385 — `OrderEvidence` was moved out of `find_order` in review: no caller, and its
  matching rules disagreed with `find_order`'s. It is the first instance of the "who calls it?"
  test failing.
