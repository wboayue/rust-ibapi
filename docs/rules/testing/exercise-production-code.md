---
id: exercise-production-code
title: A test must traverse production code
cluster: testing
status: active
triggers:
  - writing a test that builds a value and asserts on the same value
  - reviewing a new test
  - a test suite is green but a bug reached an example
  - a mock client defines a method the real Client already has
  - deleting an unreachable match arm or the tests that covered it
symbols: [assert_request, RequestEncoder, decode_proto, MessageBusStub, Client::stubbed]
related: [fixture-builders, coverage-floor, sibling-test-files]
precedents: ["#534", "#543", "#734", "#735", "#750", "#1387", "#1401"]
---

Ask of every new test: **what production code does this traverse?** If none, drop it. A
self-loop — builder → encode → decode → assert the builder's own fields — verifies only
pass-through and `prost`.

- **Outgoing requests**: drive the real client API (`Client::stubbed`), then assert on the
  captured bytes with `assert_request(&message_bus, index, &builder)` — it takes both the
  message id and the expected proto body from the builder's `RequestEncoder` impl.
- **Incoming responses**: feed builder bytes through the production decoder (`decode_*_proto`).

Pick the lightest fixture that reaches the seam: `MessageBusStub` (below the dispatcher),
`MemoryStream` (transport), handshake-replay listener (connection setup). See
[docs/testing-patterns.md](../../testing-patterns.md).

**The stub is below the seam for anything the dispatcher decides.** Its
`create_order_status_subscription` replays every routed item, so `OrderTaps`' rules (which
error is a rejection, the latest status, a pending 1104) never run: a `wait_for_fill` test on
`Client::stubbed` passes whatever those rules say. Test them in `order_taps_tests.rs` and
through `MemoryStream` in `transport/{sync,async}_tests.rs`. Check by restoring the old rule:
the test must fail.

## Why

A self-loop is green by construction and stays green through any bug in the code it appears
to cover — and it reads as coverage, so nobody writes the test that would catch the defect.
`assert!(result.is_some())` / `is_ok()` is the weaker form: a `Subscription` yielding `Err`
items satisfies it. Running the matching example surfaces what the test swallowed.

**A mock that hosts a copy of the code under test** is the strongest self-loop. The orders
builder mock client carried its own `submit` / `analyze`, and the copy had drifted: its
`submit_all` numbered a bracket `base_id + i` from one `next_order_id()` call, where production
reserves three ids up front — identical output while ids increment by one, so four bracket
tests never noticed. Drive `Client::stubbed` instead. When the copy dies, the mock and the rest
of its file usually go with it (#750, then #1054 deleted `src/orders/builder/tests.rs`).

## Deleting tests and dead arms

- When a structural change makes a bug class impossible, delete the regression tests at the
  bypassed layer along with the dead code — a test of an unreachable path traverses nothing.
- **Read a dead arm before deleting it.** It marks where someone expected a case to arrive.
  Blocking `matching_symbols` had an unreachable `IncomingMessages::Error` arm, so a routed
  error fell through to `Ok(Vec::new())` — a rejected pattern looked like "no matches".
  `OrderBuilder::analyze` had the same hole.
- **"Covered at a lower layer" is not a reason to delete.** Transport tests prove the
  dispatcher *produces* `RoutedItem::Error`, not that a given public API hands it to the caller;
  ask once per public entry point (see
  [subscription consumer idiom](../parity/subscription-consumer-idiom.md)). If a test looks
  deletable because only `MessageBusStub` could produce its input, make the stub behave like the
  wire instead; see [fixture builders](fixture-builders.md).

## Precedents

- #508 — `market_data_streaming` integration tests asserted `next_timeout(..).is_some()`, which
  `Some(Err(NotImplemented))` satisfies; `examples/sync/market_data.rs` printed the error at once.
- #517 — deleted `test_realtime_bars_error_handling` (from #434) with the dead `Error` arms: the
  dispatcher now classifies error frames before decode, so only the stub could deliver its input.
- #534 — field-minimal builders driven from what validators actually assert.
- #543 — /simplify moved positional-arg fixture helpers under `<domain>/common/` into named
  builders.
- #734 — deleted decoder tests as "covered elsewhere"; two were a public API's only error-path
  coverage, restored in #735.
- #735 — moved `analyze` off its shadow and taught `MessageBusStub` to classify error frames.
- #1387 — narrowing the rejection latch in `OrderTaps`: the first `wait_for_fill` tests on
  `Client::stubbed` passed with and without the change. Moved to the taps and the
  `MemoryStream` dispatcher, where restoring the old rule fails all three.
- #1401 — the unsettled rejection below the order-id floor: the routing decision is tested in
  the taps and over `MemoryStream` with a reconnect handshake, and `wait_for_fill`'s lookup on
  `Client::stubbed` with the notice injected (`MessageBusStub::with_items_then_responses`). Each
  side has its own mutation check: disabling the floor fails the four routing tests, skipping
  the lookup fails both waits.
- #750 — deleted the `submit` shadows and their mock client; 12 shadow tests became 14 against
  `Client::stubbed`.
