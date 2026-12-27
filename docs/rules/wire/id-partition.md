---
id: id-partition
title: Request ids and order ids live in disjoint ranges
cluster: wire
status: active
triggers:
  - adding a public API that accepts an order id
  - adding a request that allocates a request id
  - routing an inbound frame or error by its id
  - adding an Order field that carries another order's id
symbols: [REQUEST_ID_FLOOR, RequestId, OrderId, WireId, WireId::classify, OrderId::checked, OrderId::checked_from_caller, verify_and_reserve_order_ids, prepare_place_order, prepare_place_orders, carried_order_ids, Client::mint_request_id]
related: [proto-aware-accessors, id-parameters]
precedents: ["#789", "#1069", "#1231", "#1335", "#1391", "#1392", "#1283", "#1407", "#1596"]
---

An error frame carries one integer for both requests and orders, so the two id domains must
never share a number. The `i32` space is split at `REQUEST_ID_FLOOR` (`src/client/ids.rs`):
request ids at or above it, order ids below. An inbound id's **range** names its domain — never
which table happens to hold the number.

**Minting a request id** → `Client::mint_request_id()` (or a `RequestBuilder`), which yields a
`RequestId`. Pass `request_id.raw()` to the encoder and the `RequestId` to the bus. Request ids
are crate-minted only; callers read a live request's id from `Subscription::request_id()`,
`ContractDetailsBuilder::request_id()` or `OptionChainBuilder::request_id()`.

**Accepting an order id from a caller** → take `impl Into<OrderId>` (`orders::OrderId`, public;
`i32` converts), then check at the entry point. Anything that places an order goes through
`verify::prepare_place_order(self.id_manager(), self.server_version(), order_id.into(), contract, order)?`
(a batch through `prepare_place_orders`, which prepares every order before any is sent). It runs
`verify_and_reserve_order_ids`, then encodes the request. The check covers the id and every id
the order carries (`parent_id`, the preset attached-order ids, since TWS routes frames for those
orders by them); the reserve moves the order-id generator past them
so a client-allocated id never repeats one already sent. A bare id (`cancel_order`) takes
`order_id.into().checked_from_caller()?`, as do the place-order checks for every id. It returns
`Error::OrderIdInRequestRange` for an id in the request range and `Error::Validation` for -1:
TWS sends its replies for order -1 under `UNSPECIFIED_REQUEST_ID`, the same value, so they would
never route back. Other negative ids pass, since TWS creates hedge children under them. `checked()` alone is for ids TWS hands
out (`nextValidId`). The place-order checks also return `Error::Validation` for order id 0, which
TWS rejects with 10149, and `prepare_place_orders` returns it for an id repeated in the batch, preset ids
included, before reserving anything: TWS would apply the repeat as a silent modify. Check where the id
enters the crate, never at `OrderId` construction. An `Order` field naming another order's id
belongs in `carried_order_ids`, which checking and reserving both read.

**Routing by an inbound id** → `WireId::classify(id)` and match: `Request` looks only in the
request table, `Order` only in the order table, `None` (TWS's `-1`) is request-less. A frame with
separate request-id and order-id fields (`ExecutionData`) converts each with
`RequestId::from_raw` / `OrderId::from` — different fields, not one ambiguous number. No "try
requests, then orders" fallback, no ownership check on the error path. One error frame's id is
neither: code 100 (message rate exceeded) carries the wire type of the over-rate message (209,
259), so `decode_error_envelope` clears it to the unspecified id on decode and `classify_error`
sends the frame to the notice stream without failing one-shots
([wire facts](../../wire-facts/protocol.md#code-100-counts-message-rate-breaches-and-the-third-closes-the-connection)).

**Tests** → derive request ids from `RequestId::nth(n)` (floor + `n`) and put `.raw()` of the
same value in the frames meant for them; keep order ids small. A sub-floor id is an order frame.

## Why

The floor is 1,500,000,000: order ids span the account's lifetime (`nextValidId` persists across
sessions) plus caller numbering schemes, so they get the larger share; request ids span one
process. TWS echoes every id except `i32::MAX` and `i32::MIN` on error frames, so the allocator
stops at `REQUEST_ID_CEILING` (`i32::MAX - 1`) ([wire facts](../../wire-facts/protocol.md#request-id-range)).

**Public id types are not typed beyond `OrderId` parameters** (decided for 5.0). Order methods
take `impl Into<OrderId>`, but `next_order_id()`, `next_valid_order_id()`, the `order_id` fields
on `Order` / `OrderStatus` / `Execution` / …, `Subscription::request_id()` and
`Notice::request_id` stay `i32` / `Option<i32>`, and `RequestId` / `WireId` stay `pub(crate)`.
Typing them would break every caller's `let id: i32`, `HashMap<i32, _>` key and id arithmetic to
guard against passing a request id to `cancel_order` — a mistake no issue has reported. Revisit
only on user demand. The general form, for every id newtype, is [id parameters](../style/id-parameters.md).

## Precedents

- #789 — partitioned the id space and routed by range (fixed in #912).
- #1069 — range-checked the order id in `order_status_stream` / `wait_for_fill`.
- #1231 — the generator ignored caller-chosen ids, so `next_valid_order_id()` then
  `submit_order(id, ..)` let the next builder `submit` reuse `id`. Checking and reserving merged
  into one entry point over one carried-id list; `next_valid_order_id` reserves what it returns.
- #1335 — OCA and bracket submits checked one order, sent it, then checked the next, so an id
  check failing on a later order left the earlier ones live. `prepare_place_order` (check, reserve
  and encode) is now the shared entry point, and `prepare_place_orders` prepares a whole batch
  before any of it is sent.
- #1391 — made the batch entry point public (`submit_orders`), and added two Validation checks a
  live probe motivated: order id 0 on every place path, and a repeated id within a batch.
- #1392 — a probe found TWS sends its replies for order -1 under the "no id" value, so a
  `cancel_order(-1)` subscription waited forever. Caller ids now go through `checked_from_caller`,
  which refuses -1; `checked` stays range-only for TWS-issued ids. The first draft (#1394)
  refused every negative id from a placement-only probe; review caught that TWS creates hedge
  children under negative ids, so cancel and status calls on them would have broken.
- #1283, #1407 — an `ExecutionData` reply to `executions()` went to the order route whenever one
  was open for its order id, so the order-id field outranked the request-id field. The
  request-id field now decides: a request-range id routes to that request only, -1 to the order
  route. #1283 also deduplicated commission reports by payload per route; #1407 kept the routing
  fix and passed only the first report after a live fill to the live streams, the one wire fact
  the probe established.
- #1596 — a counter-example to "an inbound id's range names its domain": a probe found the id on a
  code-100 frame is the over-rate message's wire type (209, 259). It routed as order 209: it was
  copied to the order-update stream, and it would have ended order 209's subscription had one
  been open. Code 100's id is now cleared on decode, and the frame goes to the notice stream only.
