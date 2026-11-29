# Blocked issues

Work that can't move until something outside the code changes: a capture from a gateway in a
particular configuration, or account setup on the paper account. Each entry says what unblocks it.
When that happens, open a GitHub issue from the entry (or do the work directly) and delete the
entry here.

Moved from GitHub issues labeled `blocked` on 2026-10-04. The original issue numbers are kept so
links from commits, PRs and code comments still lead somewhere.

- [HistoricalDataEnd timestamp renderings](#historicaldataend-timestamp-renderings-904) (#904): needs a raw capture of a new rendering
- [Preset attached orders: child lifecycle](#preset-attached-orders-child-lifecycle-905) (#905): needs order presets defined on the paper account
- [State machines: open assumptions](#state-machines-open-assumptions): needs live runs of the probes below

## HistoricalDataEnd timestamp renderings (#904)

**Unblocked by:** a raw capture (`IBAPI_RAW_CAPTURE_DIR`) of a `HistoricalDataEnd` timestamp in a
shape below, with the gateway version and API date/time setting that produced it.

`parse_historical_data_end_timestamp` (`src/market_data/historical/common/decoders.rs`) accepts exactly the shapes captured on a 213+ gateway. #808 first proposed six; review narrowed it to two, because a zone-less wall clock resolved in a guessed zone is a silently wrong instant, while an unknown shape is a loud decode error that a capture can fix.

### Verified (accepted)

| Rendering | Source | Resolution |
| --- | --- | --- |
| `20260101 09:30:00 US/Eastern` | default "instrument timezone" setting; fixtures since 2.x | wall clock in the named zone; the zone is everything after the time (`China Standard Time` works) |
| `20260910-04:33:56` | IB Gateway 10.50, "Send instrument-specific attributes ... in: UTC format", raw capture in #808 | UTC |

### Candidates (rejected today: parse error)

Promote one only with a capture (`IBAPI_RAW_CAPTURE_DIR`), recording the gateway version and the API date/time setting that produced it.

| Rendering | Why it was proposed | What it would need |
| --- | --- | --- |
| `20260101 09:30:00` (zone-less) | ib_insync `parseIBDatetime` tolerates it; pre-10.17 TWS | capture, and which zone it means (instrument? gateway host? UTC?). Most likely to be wrong if assumed UTC |
| `20260101  09:30:00 ...` (two spaces) | ib_insync e286b0b; old text `historicalDataEnd` | capture on protobuf transport; if seen, collapse whitespace rather than special-case |
| `2026-01-01 09:30:00[.0]` | news `try_parse_time_as_utc` parses this on `NewsArticle`; ib_async#230 | capture; if seen, share the parser with `src/news/common/decoders.rs` |
| `2026-01-01 09:30:00 UTC` | dashed date + zone | capture |

### Consolidation, when triggered

- If a dashed-date shape is verified, fold `news::common::decoders::try_parse_time_as_utc` and this parser into one helper under `common::timezone` (review item 6 on #808).
- `parse_schedule_date_time` shares `DASHED_DATE_TIME` with the UTC rendering; keep that single constant if the format list grows.
- `YYYYMMDD HH:MM:SS <zone>` splitter (from #859): `parse_connection_time` (`src/connection/common.rs`, soft on an unknown zone) and `parse_historical_data_end_timestamp` (hard on every failure) both split with `splitn(3, ' ')`. Error policies differ, so a shared helper could only return the parts (date, time, zone text). Land it when a third parser of this rendering appears.

## Preset attached orders: child lifecycle (#905)

**Unblocked by:** stock order presets with an attached stop-loss and profit-taker defined for the
paper user (see "Unblock first").

Follow-up to #842 (shipped in #849). The encoding shipped, but the paper account had no order presets, so every attach ended in 10355 with the parent discarded, and these behaviors were never observed.

### Unblock first

Define stock presets with an attached stop-loss and profit-taker in TWS (Global Configuration → Presets) for the paper user, stored on the server so IB Gateway picks them up. Confirm with `preset_attached_orders_accepted` (sync or async): its printed outcome flips from `no preset` to `attached`.

### Open questions

1. **Child frames.** For the SL/PT ids: `OpenOrder` / `OrderStatus` shape, `order.parent_id`, the `order_type` / prices TWS chose, ordering relative to the parent, and whether they arrive at placement (held) or only after the parent fills. Also any `OrderBound` frames for the child ids.
2. **`transmit = false`.** Are the children created held with the parent, and does a later re-send of the parent with `transmit = true` release them? A re-send after a discard gets 103 (duplicate order id), so test against a *working* held parent.
3. **Parent cancel.** Do the children cancel with the parent (OCA-like), and which frames/notices arrive for each id?
4. **Modify.** Re-sending the parent (same id, new limit) with the same preset ids: does TWS keep, re-create, or reject the children? Without the preset ids?

### Decisions that hang on the answers

- **Routing.** Shipped as option A: child frames reach only `order_update_stream`. If (1) shows callers need the family on one subscription, option B registers the child ids onto the parent's order channel in `send_order_request` (both transports; run the integration crate builds).
- **Integration test.** Tighten `preset_attached_orders_accepted` to require `attached`, assert both children's `parent_id`, and add a parent-cancel assertion from (3).
- **Docs.** `Order::preset_*_order_id`, `OrderBuilder::preset_*`, `docs/order-types.md` and `examples/async/preset_attached_orders.rs` describe only the no-preset failure; add the observed child lifecycle and `transmit` behavior.

### Harness

Rebuild the probe as a temporary `#[ignore]`d in-crate async test: open `order_update_stream()`, place a far-from-market parent via `.preset_stop_loss().preset_profit_taker().submit()`, print every item for ~6 s, cancel the parent, print again, then cancel the child ids.

## State machines: open assumptions

**Unblocked by:** a live run of each probe below, recorded in `docs/wire-facts/`.

A row of a table in [`docs/state-machines.md`](state-machines.md) that rests on an assumption
carries `ASSUMED:` and links to its probe here, and a test fails when the probe has no heading
here. When a probe runs, record the wire fact, point the rows at its heading, and delete the probe.

### Cancel from a new connection an order filled on an earlier one (TWS and Gateway), and on Gateway one cancelled on an earlier one

- **Rows:** cancel replies: 10147 is `NotFound`, not "never created".
- **Run on paper TWS and IB Gateway:** fill 20,000 EUR.USD, flatten it, reconnect with the same
  client id, and cancel the filled order: 10148 "state: Filled" or 10147? On IB Gateway, also
  cancel a cancelled order from a new connection; on TWS that drew 10148
  ([cancel from a new connection](wire-facts/orders.md#cancel-from-a-new-connection-of-an-order-finished-on-an-earlier-one)).
  Also cancel a working order from another client id: 10147, as for a held order?
- **When:** needs FX open.

### A 201 for a working order with no request of the caller pending

- **Rows:** order frames: a 201 after a working status with no request pending is `Unsettled`.
  The library logs a `spec gap: order frames` warning when it meets one.
- **Run on paper TWS:** no run forces it. When the warning appears, record the notices and
  statuses around the 201 and what the order lists show.
- **When:** nothing to schedule; record it when it appears.

### A 201 that arrives before any status for the order

- **Rows:** order frames: a 201 with no status before it, and no request but a new order pending,
  is a rejection TWS holds a record of.
- **Run on paper TWS:** with `IBAPI_RAW_CAPTURE_DIR` set, place an order that TWS rejects with 201
  (an `ext_operator` of 17 letters, as in
  [`ext_operator` and `manual_order_indicator` on orders and cancels](wire-facts/orders.md#ext_operator-and-manual_order_indicator-on-orders-and-cancels))
  and record whether any OpenOrder or OrderStatus frame comes before the 201.
- **When:** a weekend is fine.

### A 404 and a locate hold on the short sale of a hard-to-borrow stock

- **Rows:** order frames: a 404 means the order works, held for a locate; an `Inactive` status
  with `why_held` "locate" works the same way.
- **Run on paper TWS:** during US hours, sell short a stock IB lists as hard to borrow, record the
  notices, the statuses and `why_held` while the order waits, and whether open orders list it;
  then cancel it and record the reply.
- **When:** needs a trading day, US regular hours.

### A 135 for an order id TWS does not know

- **Rows:** order frames: a 135 settles nothing about the order. The library logs a
  `spec gap: order frames` warning when it meets one.
- **Run on paper TWS:** none known: TWS answered every cancel of an unknown id with 10147
  ([Cancel refusals](wire-facts/orders.md#cancel-refusals)). When the warning appears, record the
  notices around the 135.
- **When:** nothing to schedule; record it when it appears.

### A 2109 for an order that outside_rth does not suit

- **Rows:** order frames: a 2109 is an advisory: TWS goes on with the order.
- **Run on paper TWS:** place a limit order with `outside_rth` set on a contract and in a session
  where TWS ignores the attribute, and record the notices and statuses, including whether the
  order works afterwards.
- **When:** needs a session where the attribute does not apply; a weekday is fine.

### An Inactive status after a refused modify of a working order

- **Rows:** order frames: an `Inactive` status with a modify pending after a working status is
  `Unsettled`.
- **Run on paper TWS:** during US regular hours, modify a partly filled order and a resting order
  with an off-tick price, a size below the filled quantity, and a margin it cannot meet, and
  record every status after each refusal. Seven variants off-hours showed no `Inactive`
  ([Refused modifies leave the order working](wire-facts/orders.md#refused-modifies-leave-the-order-working)).
- **When:** needs a trading day and a fill.

### A status after ApiPending for an order created at the restore of an outage

- **Rows:** order frames: a `PreSubmitted` or `Submitted` status after `ApiPending`, with nothing
  pending, is working.
- **Run on paper TWS:** place an order after the loss of TWS's link to IB, with
  `IBAPI_RAW_CAPTURE_DIR` set, and keep every status for it through the restore. Record whether an
  `ApiPending` status comes first, and which status follows it. On 2026-11-28 TWS created two such
  orders at the restore and sent `PreSubmitted`; the log shows no `ApiPending` before it
  ([Orders TWS names in 1104](wire-facts/orders.md#orders-tws-names-in-1104)).
- **When:** needs an outage; a weekend is fine.

### Statuses and listed rows of an order with an accepted modify

- **Rows:** order frames: a status or an open-orders row that arrives while a modify is still
  pending, after TWS accepted it: `PreSubmitted` with `trigger` after a status, `PendingCancel`,
  `Filled` or `Cancelled` after `PendingCancel`, and an open row. TWS answers an accepted modify
  with no notice, so the caller's `Modify` stays pending until a status or the caller ends it.
- **Run on paper TWS:** modify the price of a resting order and of a trigger-held trailing order,
  keep each order, and record every status and the open-orders reply that follows. Then cancel one
  order, and fill another, with its modify still pending, and record the statuses.
- **When:** needs US regular hours to fill; the rest runs off-hours.

### The delay between a modify's echoed status and its refusal

- **Rows:** order frames: a 201 or 321 for a modify of a working order. Recorded refusals came
  within a few milliseconds of the echoed status, and one after `Filled`.
- **Run on paper TWS:** send modifies that TWS refuses (an off-tick price, a size below the filled
  quantity, a margin the account cannot meet) for resting and partly filled orders, and record the
  time from each echoed status to the notice. The longest delay shows how long a caller should
  keep `Modify` pending before it stops waiting.
- **When:** needs US regular hours for the partly filled orders; the rest runs off-hours.

### A 355 or 10242 under request id 0 for a new order

- **Rows:** order frames: a 355 or 10242 names no order, and is read as the refusal of the one
  modify a caller has pending. If TWS sends one for another request, the rule that attributes it is
  wrong.
- **Run on paper TWS:** accept a modify of a resting order and keep it pending, then place a new
  order whose size breaks the market rule (below the minimum size increment of a stock, or a size
  that is not a multiple of the lot), and record the notice and its request id. This settles which
  request an id-0 notice belongs to.
- **When:** a weekday is fine; a limit order far from the market rests at any time.
