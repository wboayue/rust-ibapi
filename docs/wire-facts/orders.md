# Orders wire facts

Placement, echoes, status, executions and completed orders. Format: [README](README.md).

### `transmit` absent means held

*Live 2026-09-23, paper Gateway, server 220; #841 (closed, not a bug).*

- A placeOrder proto with `transmit` left out (what `some_bool(false)` produces): TWS holds the
  order. permId assigned, no OrderStatus, absent from open_orders; cancel returns 202 "Order was
  discarded" + 161. Control with `transmit=true` goes PreSubmitted → Submitted.
- The official clients (`EClientUtils` in C#/Java/Python/C++) also set `transmit` only when
  true. Our decoder's `unwrap_or(true)` applies to inbound messages only and says nothing about
  how TWS reads an absent flag in outbound ones.
- An untransmitted order gets no open-order or status frames, so a TWS-derived value (e.g. a
  VOL order's limit) is only visible once transmitted.

### Held orders survive a reconnect

*Live 2026-11-27, paper Gateway, server 226; #1335.*

- A held order (`transmit` false) placed before a disconnect is still there after reconnecting
  with the same client id 5s later: `cancel_order` draws OrderStatus Cancelled + 202 "Order was
  discarded" + 161, the same as cancelling it in the session that placed it. A never-used id
  draws 10147 "OrderId … that needs to be cancelled is not found" instead.
- `all_open_orders` doesn't list it, before or after the reconnect.
- `nextValidId` after the reconnect is past the held order's id.
- So after a bracket submit stops partway, the held parent and take-profit are reachable only by
  their ids.
- **Not probed:** a longer gap and a gateway restart. A different client id, TWS, and release by
  re-sending with `transmit=true` were probed later on TWS; see
  [Held orders: listings, cancel sequence, other clients, release](#held-orders-listings-cancel-sequence-other-clients-release).

### Bracket children get an OCA group; echoed `ocaType` defaults to 3

*Live 2026-11-27 RTH, paper Gateway, server 226; smoke test of #1347.*

- `submit_all` sends no OCA group on any leg. TWS echoes the take-profit and stop-loss in an
  OCA group named after the parent's permId (parent perm 1427568395 → children
  `ocaGroup` `"1427568395"`), `ocaType` 3 (reduce without block). The parent's echo has an
  empty group.
- An order sent with no `ocaType` (`OcaType::None` is left off the wire) echoes `ocaType` 3, with
  or without a group: a plain limit order and the bracket parent both came back as 3. So an
  echoed `ReduceWithoutBlock` with an empty group means "no OCA group", not that the type was
  set.
- A caller-set group comes back as sent: `submit_oca_orders("SMOKE1347-…", CancelWithBlock, ..)`
  echoed that group and `ocaType` 1 on both orders, and cancelling one cancelled the other
  (10148 "state: Cancelled" on cancelling the second). Cancelling the bracket parent cancelled
  both children.
- **Not probed:** a bracket child filling (whether TWS reduces or cancels its sibling), a
  caller-set group on a bracket leg, and TWS (vs Gateway).

### Attached orders (`attached_orders`)

*Live 2026-09-27, paper Gateway, server 220; #842.*

- `slOrderType` / `ptOrderType`: only `"PRESET"` accepted. `STP`, `LMT`, `TRAIL`, `""` or junk
  → 320 "Invalid value for Stop Loss order-id or order-type" (text always says Stop Loss).
- Id without type, or type without id → 320. Each leg needs both.
- After a 320 the parent is never created.
- `PRESET` with no preset defined → 10355 "Cannot auto-attach … Preset is not defined.", then
  OrderStatus Cancelled + 202 "Order was discarded". The id stays consumed (103 on re-send).
- `transmit=false` does not defer the preset check.
- **Not probed:** child frames and parent-cancel behavior. The paper account has no presets;
  they are defined in TWS Global Config → Presets, and Gateway has no UI for them.

### `adjustable_trailing_unit`

*Live 2026-10-04, paper Gateway, AAPL parent LMT + attached adjustable STP → TRAIL; #901.*

- 0 (amount) and 100 (percent) accepted and echoed unchanged.
- 1 → 201 "Order rejected - Invalid value in field # 6269". 50 → 364 "Invalid Adjusted
  Trailing Amount".
- C# `Order.cs` documents percent as 1; wrong. The OrderSamples comments (100) are right.

### What-if and additional order params

*Live 2026-10-27 RTH, paper Gateway, server 226, SPY BUY LMT SMART DAY; #1065.*

- `what_if_type` without `what_if` → 321 "What-If type specified but What-If flag is not set";
  nothing placed. (Docs shipped in 5.3.0 said the order is placed live; corrected.)
- None / FullOrderCheck(0) / MarginRequirements(1) all echo `what_if_type =
  MarginRequirements` with the same OrderState. No observable effect on a stock what-if. The
  encoder does send 0.
- `post_only`, `allow_pre_open`, `seek_price_improvement` echo back as sent.
- `ignore_open_auction=true` echoes as false (sent, but not reported for SMART DAY LMT).
- `seek_price_improvement` unset → open order reports `Some(false)`: TWS sends an explicit
  false.

### IBKRATS PEG BEST / PEG MID

*Live 2026-10-04 (Sunday), paper Gateway, AAPL on IBKRATS, BUY 100 @ $1; #936.*

- Gateway first blocked every IBKRATS order with 10311 "This order will be directly routed to
  IBKRATS". `advanced_error_override="10311"` did not bypass it; changing the gateway's API
  precaution setting did.
- `not_held: false` → status Inactive, no error or warning. Required.
- `min_trade_qty` (1 or 100, the C# sample value) → 10302 "Min trade quantity is not allowed".
- Accepted (PreSubmitted) without `min_compete_size`, `compete_against_best_offset`, mid
  offsets (also with the +inf up-to-mid sentinel), `limit_price`; PEG MID with a stray
  `aux_price = 0.0` too.
- PEG BEST on SMART with `not_held` → 10297 "Not Held attribute is invalid for this order".
- **Caveat:** weekend PreSubmitted is not validation at the open.

### VOL order volatility is percent

*Live 2026-10-27 RTH, paper Gateway, server 226, SPY 20261030 calls; #1112.*

- BUY VOL 0.1 Annual on C770 (SPY ~768) → TWS-derived limit 0.01. A 10% vol would price ~2.12,
  which implies 0.1 means 0.1%.
- Contrast `calculate_option_price`, which takes a fraction: [market-data](market-data.md#option-computation-volatility-is-a-fraction).

### Combo (BAG) orders

*Live 2026-10-29, paper Gateway, server 226, AAPL options, what-if via `.analyze()`; #1123,
#1131, #1132. Guard: `integration/*/tests/spreads.rs`.*

- BAG with no `symbol` → 321 "The symbol or the local-symbol or the security id must be
  entered". Hence `Contract::spread(symbol)` requires it.
- Iron condor bought to open is a credit: Buy @ -1.00 accepted. Buy @ +1 → 201
  "Guaranteed-to-Lose"; Sell @ +1 → 201 "Riskless". TWS rejects mis-signed combo prices.
- Collar (STK leg ratio 100 + long put + short call) accepted, limit ≈ 100 × spot. Unlike
  option-only combos, no 201 bounds: prices below the put floor and above the call cap were
  all accepted.
- What-if answers outside RTH; all 8 `SpreadBuilder` presets PreSubmitted at 23:55 ET.
- *Live 2026-11-15 weekend (Sunday 10:00 ET), paper Gateway, server 226; what-if AAPL
  20261218 C250 / C260 call spread:* the second leg's ratio omitted (`0`)
  → 321 "The combo details for leg '1' are invalid. -  conid, ratio, side: 692807836, 0, 2";
  both ratios 0 → the same for leg '0'. Ratios 1/1 gave a normal what-if reply. TWS does not
  read a missing ratio as 1.
- *Live 2026-11-26 off-hours (Thursday 23:40 ET, Thanksgiving), paper Gateway, server 226;
  what-if stock combo, legs SPY (conid 756733) Buy 1 then QQQ (320227571) Sell 1, Buy 1 @ LMT
  -1000:*
  - Symbol `"SPY,QQQ"` → 478 "Parameters in request conflicts with contract parameters received
    by contract id:Requested symbol SPY,QQQ, in legs QQQ,SPY". A multi-underlying combo's symbol
    must list the leg symbols in TWS's order: `QQQ,SPY` here, alphabetical, not leg or conid
    order.
  - Symbol `"QQQ,SPY"` → 10043 "Missing or invalid NonGuaranteed value. REL+MKT, LMT+MKT, and
    REL+LMT order of two legs can only be set as non-guaranteed." Adding `.non_guaranteed()`
    (`smart_combo_routing_params` `NonGuaranteed=1`) → PreSubmitted. The AAPL option combos
    above needed no such flag.
  - **Not probed:** whether the order is alphabetical in general (one pair, which also
    sorts alphabetically); three or more legs; other order types (MKT, REL) on a stock combo;
    whether a single-underlying stock combo needs `NonGuaranteed`.
- *Live 2026-11-24 US market open, paper TWS, server 223, AAPL Dec 2026 350/355 call vertical
  on `SMART`; #1275:* a combo buy sent while a single-leg sell of one of its legs was still
  working → OrderStatus `Inactive`, then 201 "Order rejected - reason:Cannot have open orders
  on both sides of the same US Option contract."

### Combo (BAG) executions and commissions

*Live 2026-11-23 23:11-23:39 UTC (CME Globex evening session), paper TWS, server 223; ES
calendars ESZ6/ESH7 (1x1 and 1x2) and an ES put vertical (P6500/P6450 Dec) as BAGs on CME,
market orders of 1 to 5 combos and a passive 10-lot limit cancelled after its first fill; 14
fills, all read in `executions`, 13 with executions on `place_order` and `order_update_stream`
(see Executions missing once); #1275.*

- **Shape**: each fill of a combo order is one execution for the combo, then one per leg. The
  combo-level execution has security type `BAG`, a placeholder contract id
  (16472979 for the ES combos on CME; 28812380 for the AAPL combos below), `local_symbol` `ES`, no `combo_legs` and an empty
  `combo_legs_description`. Its `shares` is the combo
  quantity of the fill and its `price` the net price per combo: -7397 = 7260 - 2 x 7328.5 on
  the 1x2. Each leg execution carries the leg contract, `shares` = combo shares x ratio (2 on
  the ratio-2 leg) and the leg's own price.
- **Order**: combo-level execution first in all 13 fills read live, then the legs, the three
  within 8 to 14 ms. The leg with the higher con id came first every time (ESH7 before ESZ6,
  P6450 before P6500), on buys and sells and with the legs sent in either order. An OpenOrder
  and OrderStatus pair follows each execution; the OrderStatus that reports the fill follows
  the combo-level execution, before the legs.
- **Link**: the three executions share `order_id`, `client_id` and `perm_id`. Their
  `execution_id`s share the first two fields and differ in the third: `0000e1a7.6b0717ad.01.01`
  (combo), `.02.01` (first leg), `.03.01` (second leg). Each fill of a partly filled order gets
  a new second field: a 4-lot order filled 2 + 2 as `0000e1a7.6b0719db.*` and
  `0000e1a7.6b0719de.*`, 11 s apart.
- **Commissions**: one report per leg execution, 1 to 31 ms after the second leg's execution,
  in leg order: 2.16 USD per ES future, 4.32 for the ratio-2 leg's 2 contracts, 1.41 per ES
  option. No report for the combo-level execution, live or in `executions`. `realized_pnl` is
  set on closing legs only.
- **Partial fills**: a combo-level execution and its legs per fill, sized to that fill.
  `cumulative_quantity` and `average_price` run per order and per contract: on the 4-lot 1x1
  filled 2 + 2, the combo 2 then 4, each leg 2 then 4 with the leg's running average (ESH7 7325.55 then 7325.925).
- **`executions` replay**: the same executions in the same order (per fill: combo, then legs;
  fills in time order), then all reports, none for a combo-level execution; the combo-level
  contract carries no legs there either. The replay was read on a connection with no live
  `place_order` subscription for the order.
- **Grouping in the `executions` reply** (*live 2026-11-24 09:16 UTC, paper TWS, server 223,
  `last_n_days` 7*): 91 executions and 77 reports. Every one of the 14 combo-level executions
  had exactly two executions with its `perm_id` and its first two id fields, both leg
  contracts (ES futures or options). Every execution with a combo order's `perm_id` was a
  combo-level execution or a leg of one: the orders filled in 2 and 3 parts gave 2 and 3 such
  groups, one per second field. The 14 missing reports were the combo-level executions'.
- **Leg executions vs the OpenOrder echo** (*live 2026-11-24 11:20 UTC, paper TWS, server 223,
  `last_n_days` 7*): for each of the 14 combo fills, the legs read from the leg executions
  equal the legs TWS echoed on that order's OpenOrder frames when it was placed (1x1 and
  1x2 ES calendars and an ES put vertical, bought and sold, fills of 1, 2 and 3 parts). Each
  leg execution's contract id equals the echoed leg's `con_id`. A leg's `shares` over the combo-level `shares` equals the echoed ratio.
  A leg's execution side equals the combo-level execution's side when the echoed action is
  Buy and is the opposite side when it is Sell. Each leg execution's contract carried
  exchange `CME`, as the echo's legs do. `completed_orders` no longer listed those orders; it
  listed one cancelled ES calendar order, legs sorted by contract id with ratio 1 and `CME`.
- **Executions missing once**: on one fill (1 of a 4-lot market sell, 23:26:39 UTC) the client
  got the two leg reports on both streams but none of the three executions; the OrderStatus
  for the fill came 8 s later with `last_fill_price` 0, and `executions` afterwards listed all
  three. A raw capture of the next order (3 fills) showed the normal shape, so whether TWS
  skipped the frames or the client dropped them is not settled.
- **US option combos on `SMART`** (*live 2026-11-24 16:06-16:09 UTC, US market open, paper
  TWS, server 223; AAPL Dec 2026 350/355 call vertical, BAG on `SMART` with `SMART` legs,
  market orders of 1, sold then bought back*): the same shape and order as on CME. Combo-level
  execution first, then both legs within 14 ms, the higher con id first (the 355 call,
  927346994, before the 350 call, 692808279); execution ids `.01.01`, `.02.01`, `.03.01`; one
  commission report per leg (1.03 to 1.05 USD) 1 to 9 ms after the second leg, none for the combo.
  The combo-level contract id was 28812380 for both fills and for another client's AAPL combo
  that executed on BOX.
- **Executing venue, not `SMART`**: each fill's three executions carry the venue that executed
  it as the contract's exchange, `PHLX` for the sale and `EDGX` for the buy-back, not the
  `SMART` the order was sent with. `completed_orders` echoed both orders' legs with exchange
  `SMART`, contract ids sorted, ratio 1, `Buy` 350 and `Sell` 355: the same contract ids,
  ratios and sides as the executions, except the exchange.
- **Not probed:** `SMART`-routed futures combos, more than two legs, what
  `Execution.exchange` held on the `SMART` fills, a leg filled by more than one execution within one combo fill, a leg execution before
  its combo-level execution, a combo-level report, execution corrections (an id ending `.02`),
  several combo fills interleaved, Gateway.

### `use_price_mgmt_algo` / `route_marketable_to_bbo` echo and acceptance

*Live 2026-11-05 off-hours (23:43 ET), paper Gateway, server 226; AAPL BUY 1 LMT 1.00; #1191.*

- Sent each field absent / 0 / 1, one at a time. Every `openOrder` echo carried both fields
  set: absent and 0 both came back as 0, so `decode_order` yields `Some(_)` and an echo
  never shows `None`.
- `use_price_mgmt_algo`: absent and 0 accepted (PreSubmitted, echo 0); 1 accepted (echo 1).
  This account's default is off.
- `route_marketable_to_bbo`: absent and 0 accepted (echo 0); 1 rejected with 10353
  ("...can result in higher total cost..."), "Restriction is specified in Precautionary
  Settings of Global Configuration/Presets"; the order was discarded (cancel drew 201).
- **Not probed:** an account whose default has either feature on (does 0 override it?);
  `route_marketable_to_bbo=1` with the precautionary setting relaxed; RTH routing effect;
  live TWS (Gateway only); servers below 226.

### OrderStatus `filled` / `remaining` always sent

*Live 2026-10-26, paper Gateway, EUR.USD; #1089.*

- Present in every state: PreSubmitted, Submitted, Cancelled carry `filled="0"`; Filled
  carries `remaining="0"`. TWS does not drop zero decimal strings, so both decode as required.

### Completed order `totalQuantity` is the unfilled quantity

*Live 2026-10-27, server 226, raw capture of CompletedOrder frames; #1117.*

| Order | totalQuantity | filledQuantity | status |
|---|---|---|---|
| SPY 1, filled | "0" | "1" | Filled |
| EWN 1000, filled | "0" | "1000" | Filled |
| EWN 1000 LMT, cancelled after 600 filled | "400" | "600" | Cancelled |
| cancelled, unfilled | original | "0" | Cancelled |

- Original size = total + filled. Live OrderStatus agrees (remaining 400).
- Paper partial fills: a limit BUY 1000 EWN at the ask filled in chunks (300/105/595) over
  ~10s. Late fills can arrive with the cancel reply; re-read `filled` from it.
- Bracket sibling-cancel (#1030) confirmed the same day; a fill without a Filled status never
  appeared in 8 fills.

### Completed order ids can be `0`

*Live 2026-11-25 Wed 11:10 ET (RTH), paper TWS, server 223; #1263.*

- `completed_orders(ApiOnly::No)` returned 230 records; 185 carried `order.order_id` `0`. The
  ones printed had `order.client_id` `0`, status `Cancelled` and `completed_status` "Cancelled by
  Trader", each with a distinct `perm_id`. Paper Gateway (server 226, 2026-11-15) listed three
  cancelled orders the same way.
- Settles that a completed record's order id does not identify it; `perm_id` does. The
  `CompletedOrder` message has no top-level id, so `order.order_id` is the only id it carries.
- On paper Gateway (server 226), every `OpenOrder` frame captured (226 across sessions) carried
  the same id at the top level and on its order, including an order listed to a second client
  and to client 0's `all_open_orders`. The second client saw the first client's order under id
  `1`, so an open order's id identifies it only with `order.client_id`.
- **Not probed:** how the id-`0` orders were placed (they predate this run); an order entered in
  TWS by hand; one bound with `auto_open_orders`.

### `open_orders` excludes finished orders

*Live 2026-10-18, paper Gateway, server 220; #1020.*

- After order 1 was cancelled (Cancelled status seen), `open_orders()` returned only working
  order 2, on the same connection and on a fresh one with the same client id. Finished orders
  are reachable only through `completed_orders`.
- A 201-rejected order also leaves `open_orders` within 50 ms
  ([Order rejected with 201](#order-rejected-with-201-events-and-listings)).
- **Not probed:** filled orders (assumed the same).

### Order rejected with 201: events and listings

*Live 2026-11-23 21:17-21:19Z (after the US close), paper TWS, server 223. Six orders, each from
a fresh client; listings polled at +0, 50, 100, 250 and 500 ms and +1, 2, 3 and 10 s after the
first `Inactive` event.*

- Never accepted (SPY BUY 1 LMT 1.00, 201 "No Trading Permission, Customer Ineligible", MiFID
  KID; four runs): the first OpenOrder and the first OrderStatus already carry `Inactive`, with
  a permId; no PreSubmitted step. The 201 follows 4-19 ms later.
- Accepted, then rejected (AAPL BUY 10,000,000 LMT 1.00, 201 "Your order is too large"; two
  runs): OpenOrder and OrderStatus `PreSubmitted`, then both `Inactive` 1-3 ms later, then the
  201 2-13 ms after that. The permId is the same throughout.
- The `place_order` stream ends with the 201.
- The placing client's `open_orders()` listed the order only in the +0 ms poll of 2 of 6 runs,
  polls that started 1-2 ms after the `Inactive` event: status `Inactive`, filled 0, total the
  ordered quantity, `order_id` and `order.order_id` both the placed id. From +50 ms on it was
  never listed. This crate also routes a client's own OpenOrder frames to a listening
  `open_orders()` channel, so those two hits may be pushed frames rather than rows of the
  `reqOpenOrders` reply; the probe did not tell them apart.
- Another client's `all_open_orders()` never listed it, from +0 ms on.
- `completed_orders(false)` lists it with status `Cancelled`, not `Inactive`; filled 0; total
  the ordered quantity, as for any unfilled cancelled order
  ([totalQuantity](#completed-order-totalquantity-is-the-unfilled-quantity)); the API order
  id in `order.order_id`. At the time of the probe the crate's top-level `order_id` was -1
  (#1263). The first listing that held it ended 19-204 ms after the `Inactive` event (five
  runs); two listings that ended 6 and 10 ms after it did not hold it. It stayed listed through
  +10 s and in a read minutes later. In one run the same +0 ms poll showed it `Inactive` in
  `open_orders()` and `Cancelled` in `completed_orders()`.
- Settles that a 201-rejected order leaves `open_orders` like any finished order
  ([`open_orders` excludes finished orders](#open_orders-excludes-finished-orders)), within
  50 ms. Inferred: the `Inactive` event is the terminal signal, and a lookup in
  `completed_orders` has to match on `perm_id` or `order.order_id`.
- **Not probed:** other 201 reasons; a 201 on a modify; `completed_orders(true)`; a raw capture
  to settle the two `open_orders()` hits; the Gateway.

### Executions: `last_n_days` and `specific_dates`

*Live 2026-09-27 (Sunday), paper Gateway, server 220; #858.*

- Default `ExecutionFilter` → today only (Sunday: empty).
- `last_n_days = N` counts calendar days including today: on Sunday N=1,2 → empty; N=3 →
  Friday; N=7 → Tue–Fri.
- `specific_dates = ["yyyymmdd"]` → exactly that day.
- One commission report per execution comes back alongside.

*Live 2026-11-16 01:43Z (Sunday evening ET), paper Gateway, server 226; #1235.*

- `last_n_days = 7` → 14 executions: the 2026-11-11 UTC fills (`Execution.time` dates them
  `20261110`; see below) and 2026-11-15.
- `last_n_days` 8, 14 and 30 → none, no error, only the end message, although 8 spans the same
  2026-11-11 and 2026-11-15 fills. Above 7, TWS returns nothing rather than capping the window.
  IB's `ExecutionFilter.proto` gives 7 as the maximum.
- `specific_dates` one day at a time, 2026-10-26 to 2026-11-16: 2026-11-11 and 2026-11-15
  returned their fills; every other day, including each day 8 to 21 days back, returned none,
  no error, only the end message.
- **Not probed:** a `specific_dates` day older than a week that has executions. None was
  reachable (`last_n_days` above 7 returns nothing), so whether TWS applies the "within the
  past week" in IB's `ExecutionFilter.proto` to `specific_dates` is not known.

### Commission report timing and values

*Live 2026-11-23 21:20Z (after the US close), paper TWS, server 223; EUR.USD BUY 20000 MKT, then
SELL 20000 MKT to flatten. Stocks, options and partial fills: live 2026-11-24 16:04-16:21 UTC (US
hours), paper TWS, server 223; AAPL 1 share and an AAPL Dec 2026 350 call, 1 contract, each bought
and sold at market; MSFT orders of 500 shares filled in 7 to 9 parts.*

- One `CommissionAndFeesReport` per fill on the `place_order` stream, 5.0 ms (BUY) and 5.9 ms
  (SELL) after its ExecutionData.
- BUY sequence: OpenOrder Submitted; ExecutionData; OpenOrder Filled with
  `order_state.commission_and_fees` `None`; OrderStatus Filled; OpenOrder Filled with `Some(2.0)`;
  the report. The SELL's OpenOrder Filled with `Some(2.0)` came 6 ms after its ExecutionData,
  in the same millisecond as the report.
- Each report: `commission_and_fees` 2.0 USD, `realized_pnl` `None` (also on the SELL that
  closed the position), `yields` `None`. The decoder maps an absent field and `f64::MAX` both
  to `None`; which one TWS sent was not captured.
- No `-1`, `f64::MAX` or other sentinel in `commission_and_fees`, live or in the six reports
  `executions()` replayed 8-16 s later (2.0, 2.0, 2.24, 2.24, 2.0, 2.0).
- **Stocks and options during US hours**: one report per execution, 1 to 2 ms after
  it, 20 ms for the option sale. The sequence is the forex BUY's: ExecutionData; OpenOrder
  Filled with `commission_and_fees` `None`; OrderStatus Filled; OpenOrder Filled with the
  commission; OrderStatus; the report. Values: 1.000003 and 1.007222 USD for the stock, 0.7653
  and 0.7859 for the option; `realized_pnl` `None` on the opening executions, set on the
  closing ones (-2.127225, -21.5512), unlike the forex SELL that closed its position.
- **Partial fills**: each part got its own report right after its execution. The first part
  carried the order's minimum (1.000126 USD for 42 MSFT shares), later parts the increment
  (0.00012 for 40 shares, 0.60036 for 120), and OpenOrder's `commission_and_fees` ran as the
  order's total (1.000126, 1.000246, ... 2.5015 after 500 shares).
- **Not probed:** futures; a later corrected report; a raw capture of `realized_pnl`; the
  Gateway.

### `Execution.time` rendering

*Live 2026-11-11 overnight (02:17Z to 03:09Z), paper Gateway, server 226; #1225.*

- The Gateway setting "Send instrument-specific attributes for dual-mode API client in"
  picks the rendering of `Execution.time` and `OrderState.completed_time`. One ES (CME) fill
  at 02:17:28Z, re-requested under each setting:

  | Setting | `Execution.time` | `completed_time` |
  |---|---|---|
  | Instrument timezone (the default on this install) | `20261110 20:17:28 US/Central` | `20261110 20:17:28 US/Central` |
  | Operator timezone (login zone Europe/London) | `20261111 02:17:28 Europe/London` | `20261111 02:17:28 Europe/London` |
  | UTC format | `20261111-02:17:28Z` | `20261111-02:17:28` |

- Zone-named forms are `yyyymmdd HH:MM:SS <IANA zone>`, single spaces. The UTC form is
  `yyyymmdd-HH:MM:SS`, with a trailing `Z` on `Execution.time` and none on `completed_time`.
- Stored as an instant, rendered at send time: the same fill re-rendered under each setting,
  and fills placed under UTC format and Operator timezone rendered the same way. The setting
  took effect without a restart.
- Execution filters: the default `ExecutionFilter`, `last_n_days` 1 and 2, `client_id` of the
  placing client and 0, and `time = "20261110-20:00:00"` each returned every fill of the
  session. `specific_dates = ["20261111"]` returned them and `["20261110"]` none, under all
  three settings: the filter's day is the UTC or operator day, not the instrument day
  (dated 20261110 in US/Central). A request sent in the same second as a fill did not
  include it; it was present on a later request.
- `ExecutionFilter::time` (Instrument timezone setting only; eight fills at 02:17:28Z,
  02:36:38Z, 02:37:49Z and 02:39:55Z, two each): the dashed form is UTC, as the 10314 text
  states, and the zone-less space form was read as UTC (or the operator zone,
  Europe/London, which equals UTC in November), not the instrument zone.
  `"20261111-02:30:00"` returned the six after 02:30Z and `"20261110-20:30:00"` all eight;
  `"20261110 20:30:00"` also returned eight (as Central it would have returned six) and
  `"20261111 02:30:00 Europe/London"` six. A zone suffix on the dashed form
  (`"20261110-20:30:00 US/Central"`, `"20261111-02:30:00 UTC"`) drew error 10314 ("The
  date, time, or time-zone entered is invalid") and no fills. The 10314 text itself says "If
  no time-zone is specified, local time-zone is assumed(deprecated)" and "yyyymmddd-hh:mm:ss
  time is in UTC".

*Live 2026-11-16 Mon 09:18 ET, paper Gateway, server 226, handshake zone "Greenwich Mean
Time"; four BTC (PAXOS) fills of 2026-11-15 at 15:37:22Z, 15:50:40Z, 15:53:03Z and 15:53:23Z,
`Execution.time` rendered in US/Eastern; #1255.*

- `ExecutionFilter::time` zone suffix, each string naming 15:52 on 2026-11-15 in its zone,
  with `last_n_days = 2`: `"20261115 15:52:00 UTC"` and `"20261115 15:52:00
  Europe/London"` returned the two fills after 15:52Z, as did `"20261115-15:52:00"` and the
  zone-less `"20261115 15:52:00"`. `GMT`, `Etc/UTC`, `Europe/Paris`, `US/Eastern`,
  `America/New_York`, `US/Central`, `America/Chicago`, `US/Pacific`, `Asia/Tokyo` and `EST` each
  drew 10314 and no fills, as did `"20261115-15:52:00 UTC"`; a rejection settles those strings
  whatever instant each named. So the accepted zones were `UTC` and `Europe/London`: the
  login zone of the 2026-11-11 run, and the zone the handshake's "Greenwich Mean Time" most
  likely names (Java uses that display name for both `GMT` and `Europe/London`, and `GMT`
  itself was rejected). Which of the two decides was not probed.
  The instrument's zone was rejected, although the 10314 text gives `20031126 15:59:00
  US/Eastern` as its example.
- `time` does not reach past the days the filter covers (see
  [Executions: `last_n_days` and `specific_dates`](#executions-last_n_days-and-specific_dates)).
  With `last_n_days = 0` the four accepted forms above returned nothing (the fills were a day
  old); the same strings with `last_n_days = 2` returned the two fills. Controls: default filter
  none, `last_n_days = 2` four, `last_n_days = 7` fourteen.
- The zone-less form drew warning 2174 ("... without explicit time zone. Please switch to
  use yyyymmdd-hh:mm:ss in UTC or use instrument time zone, like US/Eastern. Implied time
  zone functionality will be removed in the next API release") on the first such request of
  the connection and not on the second.
- *Live 2026-11-24 Tue 19:30 ET, paper Gateway, server 226; 32 ES fills over 2026-11-18 to
  2026-11-24, `last_n_days = 7`.* The client's `yyyymmdd hh:mm:ss UTC` form drew no 10314 and
  cut at the instant: `20261124 15:00:00 UTC` returned the four fills from 15:05:05Z on, as
  did 09:00 at −06:00 (the same instant, sent as UTC); `20261119 15:12:00 UTC` twenty, from
  15:13:06Z on. `20261124 15:05:05 UTC` still returned the fill stamped 15:05:05Z, so the
  cutoff is inclusive at whole-second precision (or the fill's sub-seconds fall after it).
- **Not probed:** live (non-paper) accounts; a space-form zone suffix against an instrument
  in that zone other than US/Eastern (BTC); the dual-mode setting other than Instrument
  timezone, which both runs used for `time`, so whether "Operator timezone" or "UTC format"
  changes the accepted zones; a Gateway running in a zone other than London's, so whether
  the accepted zone follows the Gateway and whether `specific_dates` and the zone-less
  `time` filter read UTC or the operator zone (London and UTC coincide in November); `time`
  together with `specific_dates`; TWS as opposed to the Gateway.

### `exercise_options` account

*Live 2026-10-04, paper Gateway, AAPL call, no position held; #901.*

- Account `""`, the managed account, and a bogus `DU0000000` all returned 322 "No unlapsed
  position exists in this option in account <X>"; for `""` X was the login's account. Account
  is optional on a single-account login.
- **Not probed:** multi-account (FA) logins.

### `exercise_options` customer account and professional customer

*Live 2026-11-15 20:43 ET (Sunday evening), paper Gateway, server 226, SPY 20261204 930 call, no
position held; #1226.*

- Neither field set → 322 "No unlapsed position exists in this option in account <X>", as in
  the account entry above.
- `customer_account("CUST123")` → 145 "Error in validating entry fields -Account config doesn't
  allow to specify customer account value: CUST123 for account <X>". The same with the value set
  to the account itself.
- `professional_customer()` → 145 "... Account config doesn't allow to assign 'true' value for
  ProfessionalCustomer for account <X>".
- Both set → 145 with the customer-account message only.
- So the check is per account configuration, and runs before the position check: 145 replaced
  322. The C# client documents the parameters only as "Customer Account" / "Professional
  Customer".
- **Not probed:** an account whose configuration allows either field (omnibus, FA), live
  accounts, an exercise with a position held, and `Order`'s fields of the same names on
  `place_order`.

### `exercise_options` replies

*Live 2026-11-13 11:22–11:38 ET RTH, paper TWS, server 223, SPY 20261120 calls (755, 780), exercise
with `override_natural_action`.*

- First reply: 10349 "Order TIF was set to DAY based on order preset.", bound to the exercise's
  order id. The exercise goes ahead.
- Then, on the exercise's order id: OpenOrder (BUY LMT, price 0, quantity 1, no account)
  PreSubmitted; ExecutionData for the underlying (BOT 100 at the strike); OpenOrder and
  OrderStatus Filled with quantity and `filled` **100**; ExecutionData for the option (SLD 1 at
  0); OpenOrder and OrderStatus Filled with `filled` 1. Both executions carry
  `optExerciseOrLapseType` 1 (Exercise) and the exercise order's `permId`.
- No commission report for either execution, within 40 s or by `reqExecutions` later the same
  day.
- The open order has no field marking it as an exercise; only the shared `permId` links it to the
  executions.
- **Not probed:** lapse, assignment, automatic exercise at expiry, puts, futures options, and
  exercising from a client other than the one that bought.

### Weekend cancel of a PreSubmitted ES order wedges in PendingCancel

*Live 2026-11-14 weekend (Sat 16:55 ET, CME closed), paper Gateway, server 226; #1214.*

- Plain `cancel_order(id)` (default `OrderCancel`; 5.x `cancel_order(id, "")`) on three
  PreSubmitted ES buy limits (CME, 202612) → no reply within 5s, and `all_open_orders` lists
  all three as `PendingCancel` afterwards. The same cancel on a PreSubmitted AAPL OPT order
  (SMART) in the same session → `Cancelled` at once.
- A different trigger from the hyphenated `ext_operator` wedge above: no `ext_operator`, the
  exchange closed.
- **Not probed:** whether the cancel completes at the Sunday 18:00 ET CME open or reverts at the
  daily reset, as the hyphen wedge did.

### `nextValidId` can repeat an exercise's order id after a disconnect

*Live 2026-11-13 RTH, paper TWS, server 223; observed while probing `exercise_options` (#1210).*

- Twice, a session disconnected right after its exercise; the next session's `nextValidId`
  returned the exercise's order id again, and an order sent with that id got no reply at all
  (no status, no error).
- After a session that stayed connected until the exercise finished, `nextValidId` did not
  repeat the id.
- **Not probed:** whether a plain order (not an exercise) shows the same, whether it depends on
  the client id, and whether TWS rejects the reused id later.

### Orders TWS names in 1104

*Live 2026-11-25 and 2026-11-26 (US pre-market, FX open), paper TWS, server 223; internet cut
for 15 s, 2 min, 20 min (Wi-Fi) and 2 min (router uplink); AAPL BUY 1 LMT 1.00; #1300.*

- With the 1100, TWS sent 1104 with request id -1, listing the orders it had not created, and a
  second 1104 1 s later as the list grew. Run of 2026-11-26, 20 minutes:

  ```text
  12:00:53.861 status order 55 ApiPending filled 0 remaining 1
  12:01:12.622 NOTICE code=1104 req=None msg="Pending to create 1 orders: 55"
  12:01:13.627 NOTICE code=1104 req=None msg="Pending to create 2 orders: 55, 57"
  12:01:14.621 NOTICE code=200 req=Some(57) msg="No security definition has been found for the request"
  12:27:13.069 [10147] OrderId 55 that needs to be cancelled is not found.
  ```

- An order placed after the cut and before the 1100 (55, 60) was never created, also after
  the 1102: no status after ApiPending, no error, absent from every open-orders reply (25 in
  the 20-minute run), and a cancel at the end drew 10147. 4 of 4 runs.
- An order placed 1.0 s after the 1100 (57, 62) was named in the second 1104, then rejected
  with 200 on its order id, 1.0 s and 21.0 s after it was placed.
- The ids follow `": "` and are separated by `", "`, in English message text; the frame carries
  them nowhere else.
- `Notice::pending_order_ids` reads the ids from that text. The client delivers the 1104 to
  each named order's `place_order` subscription and status streams and once to
  `order_update_stream`, as a notice that ends none of them; `wait_for_fill` returns
  `OrderOutcome::PendingCreation`. It fails no in-flight request (#1322).
- The 10147 is the probe's own cancel at the end, not part of the loss. Nothing else arrives
  for a never-created order, so a caller learns of it only from the 1104.
- **Not probed:** a 1104 without a 1100; an outage that ends in 1101; a named order TWS creates
  later; TWS set to another language; IB Gateway; live accounts; several API clients during one
  outage, i.e. whether a client's 1104 lists only its own orders (order ids are per client id,
  so another client's id would reach a same-numbered local order).

### `reqAllOpenOrders` raises the caller's next valid order id

*Live 2026-11-23 about 18:35Z and 21:19-21:20Z (after the US close), paper TWS, server 223.*

- Client 9420 placed AAPL BUY 1 LMT 1.00 as order 500001. Client 9421 connected with next valid
  id 1, listed 500001 with `all_open_orders()`, then sent its own order with id 1: TWS refused
  it 3 ms later with 103 "Duplicate order id: 1", although 9421 had never used id 1. A `reqIds`
  (`next_valid_order_id()`) 5 s later returned 500002.
- Earlier run: client 9332 read next valid id 1, still 1 after `open_orders()`, and 500002 after
  `all_open_orders()` listed client 9331's open AAPL order 500001. A fresh connection with the
  same client id read 500002 again, so the raise persists across connections.
- Control: client 9422 listed with `open_orders()` (0 rows), sent id 1, and TWS accepted it
  (PreSubmitted); `reqIds` then returned 2.
- `reqCompletedOrders(apiOnly=false)` and `reqExecutions` left it at 1 on a reconnect. Clients
  9431 and 9435 read 1 at connect, listed `completed_orders(false)` (22 rows, including other
  clients' orders 700001 and 500001 in `order.order_id`), and read 1 again on reconnect.
  Client 9437 did the same around `executions()` (six executions, the highest order id
  1000320). A client that sent no request also read 1 both times.
- The builder's `submit()` took the stale id 1 from `Client::next_order_id()` and returned
  `Ok(OrderId(1))`; the 103 arrived as a notice bound to order 1 on `order_update_stream()`.
- Settles that `all_open_orders()` can leave this crate's order-id counter below the floor TWS
  enforces for duplicates; `next_valid_order_id()` returns the raised value.
- **Not probed:** whether `reqCompletedOrders` or `reqExecutions` raise the id within the same
  session (no `reqIds` between the listing and the disconnect); `reqOpenOrders` with rows to
  list (it listed nothing in both runs, so it had nothing to raise the id above); whether TWS
  sends a `nextValidId` frame after the listing; `reqCompletedOrders(apiOnly=true)`; client
  id 0; the Gateway.

### Order ids are per client id

*Live 2026-11-24 16:35 UTC, US market open, paper TWS, server 223; clients A and B on two
connections, AAPL BUY 1 LMT 1.00 (rests), every order cancelled afterwards.*

- Both read next valid id 1 at connect. A placed id 2 (Submitted); `reqIds` then returned 3 to A
  and still 1 to B.
- B sent id 2, A's working id: TWS placed a second order with its own perm id, and
  `all_open_orders` listed both, under A's and B's client ids. `reqIds` then returned 3 to B.
- B sent id 2 again with quantity 2: TWS modified B's order (same perm id, quantity 2).
- A sent id 1, which it had never used and which is below its highest id 2: 103 "Duplicate order
  id: 1", 3 ms later.
- Settles that the next valid id and the duplicate check run per client id. An id the client has
  used names that client's order with the id (a modify, or 104 once the order is finished); an
  unused id below the client's highest draws 103.
- **Not probed:** client id 0, which can see other clients' orders; the Gateway.

### `ext_operator` and `manual_order_indicator` on orders and cancels

*Live 2026-11-14 16:33–16:42 ET (weekend), paper Gateway, server 226; #1206. Earlier run: live
2026-11-10 20:03–20:07 ET (AAPL off-hours, ES Globex overnight), server 226; #1200.*

- **Accepted `ext_operator` set, orders and cancels alike:** ASCII letters and digits, either
  case, 1–16 characters. Tried on AAPL BUY 1 LMT $1 orders: `TRADER7`, `Trader7`, `trader7`,
  `T`, 8 and 16 characters; `TRADER7` and `12345` on ES (#1200).
- **Order, rejected (201 "Order rejected - reason:Invalid value in field # 8089", order
  Inactive):** `-`, `_`, `.`, `/`, `@`, a space anywhere (`TRADER 7`, ` TRADER7`, `" "`), and
  17–64 letters and digits (tried 17, 18, 19, 20, 32, 33, 64). The rejected order echoes the
  value sent; an accepted AAPL order echoes `ext_operator` as `""`. In #1200 an ES order echoed `TRADER7`.
- **65 or more letters and digits are accepted again** (tried 65, 96, 112, 127, 128, 129, 256),
  on orders and cancels. Whether TWS keeps or drops such a value was not observable from the
  AAPL echo. The client rejects these anyway (#1206).
- **Non-ASCII** (`TRADÉR7`): 10363 "Non-ASCII symbol in field
  PlaceOrderRequest.order.extOperator" (or `CancelOrderRequest.orderCancel.extOperator`). No
  order is created and the id is not used up. A cancel refused this way leaves the order working.
- **Cancel (`cancel_order_with`), PreSubmitted AAPL / Submitted ES:** an accepted value, or
  `manual_order_indicator` 0 or 1, → OrderStatus Cancelled + 202 within ~1s. A value the order
  side rejects with 201 (`TRADER_7`, 17 characters, `" "`, and in #1200 `probe-cxl`) → **no
  reply**: the order goes PendingCancel and stays there. A later plain cancel draws 10148
  "cannot be cancelled, state: PendingCancel"; a global cancel draws 161. In #1200 the orders
  were still wedged at 20:07 ET. By 01:18 ET (inside the daily reset window) TWS had dropped
  the cancel: each order was back in its prior state, and a plain cancel then got Cancelled + 202.
  When between the two it reverted was not observed.
- **Global cancel (`global_cancel_with`):** `TRADER7` + indicator 1 → 202 for each working order.
  `probe-gcx` (hyphen) → the order went PendingCancel and wedged, as above (#1200).
- **What-if** (`what_if = true`) does not check `ext_operator`: `probe-op` returns a normal
  what-if OpenOrder.
- **Order, `manual_order_indicator`:** 0 and 1 accepted on AAPL (PreSubmitted). The OpenOrder
  echo reports it absent (`None`); only a rejected order echoed the value sent.
- **Not probed:** the 1–16 / 65+ sets on futures (#1206 ran on AAPL only; Globex was closed),
  whether a 65+ value reaches the order, `global_cancel_with` with values other than the
  hyphen, any indicator value other than 0/1, what reverts a wedged PendingCancel (the reset or
  a timeout), and live (non-paper) accounts.

### `adjusted_order_type` and `delta_neutral_order_type` echo

*Live 2026-11-15 00:44–00:46Z (Saturday evening ET, off-hours), paper Gateway, server 226; #1220.*

- **`adjusted_order_type` set:** two STP children of a resting AAPL BUY LMT, built with
  `attach_adjustable_stop`, echoed `TRAIL` and `STP LMT` as sent, with `trigger_price`,
  `adjusted_stop_price` and `adjusted_stop_limit_price` as sent, on the `place_order` echo,
  `open_orders()` and `completed_orders()`.
- **Unset:** the parent LMT order echoed the string `None` in `adjusted_order_type` on all three
  reads, and all three stock orders (none with a hedge) echoed `None` in `delta_neutral_order_type`
  on all three reads; no echo was empty. IB's Java `OrderType.get` maps `None` and `""` to its
  `OrderType.None`; the crate decodes both to `None`.
- **`delta_neutral_order_type` set:** on a non-VOL order (a one-leg option BAG with a
  `delta_neutral_contract`) → 321 "Cannot set VOL attribute on non-VOL order", order not created.
  On a VOL order (`order_builder::volatility`, 20 % annual, AAPL 20261218 C300) with
  `delta_neutral_aux_price` → 321 "Delta hedge order type requires that no delta hedge aux price be
  specified". Without the aux price (`LMT` or `MKT`), and a VOL order with no hedge, the Gateway
  gave no OpenOrder or notice in 4 s and `open_orders()` was empty 4–8 s later; `cancel_order` then
  drew 202 "Order Canceled - reason:Order was discarded." and 161. Every VOL order was discarded,
  hedged or not; off-hours is the likely cause, unverified.
- Cancelling the parent cancelled both children (`completed_status` "Cancelled by System:
  Partial Decimal Quantity"); a cancel for an id TWS never created draws 10147.
- **Modify from the echo** (*live 2026-11-15 02:19–02:20Z, same session*): a resting AAPL BUY
  LMT read back with `open_orders()` and re-sent through `place_order` with a new limit price.
  With 5.x-style `String` fields that re-sends `"None"` in `delta_neutral_order_type` and
  `adjusted_order_type`; TWS took the modify with no notice and `open_orders()` showed the new
  price. Sending neither field (this crate since #1220) behaved the same. The echoed `"None"` is
  harmless on a modify.
- **MTL with a limit price** (*live 2026-11-15 02:23–02:24Z, same session*): AAPL BUY MTL,
  `DAY` and `GTC`, with and without `lmt_price` 100 → PreSubmitted plus 399 "will not be placed
  at the exchange until" the open; every echo reported `lmt_price` 0. TWS accepts a limit price
  on a non-auction MTL and drops it. `TimeInForce::Auction` on AAPL `SMART` → 201 "The
  time-in-force AUC is invalid for this combination of exchange and security type."
- **Not probed:** whether a VOL order is kept during market hours (the echo of a set
  `delta_neutral_order_type` is under [delta-neutral hedge fields](#delta-neutral-hedge-fields-echo)); whether an auction MTL (an exchange that takes `AUC`) keeps its limit
  price; MTL during market hours; `adjusted_order_type` `STP` (`AdjustTo::Stop`); whether `None` is ever
  echoed for `order_type` itself (it was `LMT`, `STP` or `VOL` on every echo); executions and
  `order_update_stream`; TWS as opposed to the Gateway; live accounts.

### Delta-neutral hedge fields echo

*Live 2026-11-29 03:34–03:37Z (Saturday evening ET, off-hours), paper Gateway, server 226; #1364, #1375.*

VOL BUY 1 AAPL 20261218 C300 (`order_builder::volatility`, 5 % annual), one order per case.
What-if (`what_if = true`) gave two OpenOrder echoes per accepted case; that echo is the source
below.

- **Hedge type unset:** sent `delta_neutral_con_id` 265598, `clearing_intent` `Away`,
  `short_sale` true and slot `Broker`, or `open_close` `C`, with no `delta_neutral_order_type`.
  Accepted, and every hedge field came back empty (`0`, `""`, false, slot `0`, no open/close).
  TWS drops the hedge fields it is sent when no hedge type is set; `aux_price`, `settling_firm`,
  `clearing_account` and `designated_location` were not sent this way.
- **Hedge type `MKT`:** `delta_neutral_order_type`, `delta_neutral_con_id` and
  `delta_neutral_open_close` (`O`) echoed as sent. `delta_neutral_settling_firm`,
  `clearing_account` and `clearing_intent` (`FIRM1`, `ACCT1`, `Away`) came back empty, on a
  non-institutional account.
- **Short sale:** `delta_neutral_short_sale` true drew 321 "Not an institutional account, or an
  away clearing order", with slot `None`, `Broker` or `ThirdParty`, and with or without
  `clearing_intent` `Away`. A slot (`Broker`, or `ThirdParty` with a designated location) sent
  with `short_sale` false was accepted, and the echo had slot `0` and no location. TWS clears the
  slot rather than rejecting the mismatch.
- **Real placement** (`what_if = false`), same cases: no OpenOrder or notice in 6 s, and
  `open_orders()` listed none. Each `cancel_order` returned `Cancelled` with a perm id. This
  differs from the 2026-11-15 run, where the cancel drew 202 "Order was discarded". The case with
  `open_close` `O` and `clearing_intent` `Away` drew 201 "No trading permissions for the hedging
  contract. Hedge order type will be reset."
- C# agrees: its legacy encoder sends con id, settling firm, clearing account, clearing intent,
  open/close, short sale, slot and designated location only when `DeltaNeutralOrderType` is
  non-empty (`EClient.cs`, the two `!IsEmpty(order.DeltaNeutralOrderType)` blocks), and
  `EOrderDecoder.cs` reads them under the same guard. Only `DeltaNeutralAuxPrice` is sent and
  read unconditionally, so neither source settles the aux price without a hedge type.
- **Not probed:** an institutional or away-clearing account, so a short-sale hedge was never
  accepted and the clearing fields were never echoed; the echo of a real (non-what-if) hedged
  order during market hours; `delta_neutral_aux_price` with a hedge type that takes one (`REL`);
  TWS as opposed to the Gateway.

### Open order fields TWS leaves out

*Live 2026-11-15 Sun 22:27 ET (overnight), paper, server 226; raw capture.*

- An unfilled AAPL BUY 1 LMT 1.00 (`outside_rth`), read back with `open_orders()` (5 frames):
  `Order.refFuturesConId` (116) **absent** in every frame; `filledQuantity` (115) **sent** as
  `"0"`.
- Settles that a stock order carries no reference future, so absent decodes as `None`, as C#
  leaves it unset (`HasRefFuturesConId`). `filledQuantity` is always sent, so it stays `f64`.
- *Live 2026-11-15 and 2026-11-16 (several sessions), paper, server 226; raw captures:* every
  OpenOrder echo of the AAPL and BTC orders placed (limit, stop and market; none a
  delta-neutral order) omits `delta_neutral_open_close`, so absent decodes as `None`.
- A hedged VOL what-if echoes a set `delta_neutral_open_close` as sent (live 2026-11-29; see
  [delta-neutral hedge fields](#delta-neutral-hedge-fields-echo)).
- **Not probed:** a futures or EFP order, where `refFuturesConId` would be set; a filled or
  partially filled order.


### Order rejections outside the 200-399 band

*Live 2026-11-23 23:12-23:23Z (Monday evening ET; US stocks closed, EUR.USD trading), paper TWS,
server 223.*

Each code below answered a new order's `placeOrder` with no OpenOrder and no OrderStatus. The
notice carried the order id as its request id and reached both the `place_order` subscription
(which ended on it) and `order_update_stream`. A `cancel_order` of the same id then drew 10147
("not found"), so TWS created no order.

| Code | Order | Message |
| ---- | ----- | ------- |
| 110 | AAPL BUY 1 LMT 1.001; EUR.USD BUY 20000 LMT 0.900001 | "The price does not conform to the minimum price variation for this contract." |
| 103 | an id re-sent after a 110 for it; an id below the highest this client had used | "Duplicate order id: 1" |
| 10244 | AAPL `cash_qty` 100 on LMT BUY, LMT SELL, STP BUY, MKT BUY and MKT SELL | "Cash Quantity cannot be used for this order" |
| 10149 | order id 0 (paper Gateway, server 226, 2026-11-30; see [Linked orders, a repeated id, and order id 0](#linked-orders-a-repeated-id-and-order-id-0)) | "Invalid order id: 0" |
| 10317 | EUR.USD MKT BUY `cash_qty` 0.229 | "The Cash Quantity size of 0.229 does not conform to minimum variation of 0.01 for this contract" |

- Sequence for 110 (client 9602): 23:12:51.165 place sent; 23:12:51.335 notice 110 on both
  streams; 23:12:51.336 `open_orders` empty; cancel then 10147 in the same millisecond.
- 103 is not what reusing a finished order's id draws: an id whose order was cancelled drew 104
  ("Cannot modify a filled order."), and a working order's id is a modify. 103 arrived only for
  an id with no order behind it.
- 110 answers a new order only. An off-tick price on a modify of a working order drew 201 instead;
  see [refused modifies](#refused-modifies-leave-the-order-working).
- 10244 also came during US hours, on AAPL, an AAPL option, ESZ6 and BTC limit orders.
- **Not probed:** 10244 on other stocks; the same codes on IB Gateway or a live account.

### Orders TWS discards (461 and 10311)

*Live 2026-11-24 22:03-22:23 UTC (SEHK and TSE closed), paper TWS, server 223.*

| Code | Order | Message |
| ---- | ----- | ------- |
| 461 | 700 SEHK BUY 150 LMT 320; 7203 SMART BUY 150 LMT 2000 (board lot 100) | "BUY 150 700 SEHK @ 320.00: Order size 150 is not correct; it should be a multiple of 100" |
| 10311 | 7203 TSEJ BUY 100 LMT 2000 | "This order will be directly routed to TSEJ. Direct routed orders may result in higher trade fees. Restriction is specified in Precautionary Settings of Global Configuration/API." |

- Each notice carried the order id and came on the `place_order` reply with no OpenOrder or
  OrderStatus before it, 0.2 s (10311) to 2.4 s (461) after the order was sent.
  `all_open_orders` afterwards listed neither order.
- A `cancel_order` sent at once drew OrderStatus `Cancelled`, 202 "Order Canceled - reason:Order
  was discarded." and 161 "Cancel attempted when order is not in a cancellable state", for both
  codes. An order TWS never created draws 10147 instead: TWS assigned a perm id and discarded
  the order, as it does with a 201.
- The same 7203 order with `SMART` and 100 shares rested (Submitted) and was cancelled normally.
  A size below the lot drew 388 and an off-tick price 110, both before the routing check.
- 10311 names a TWS setting, so whether it fires depends on the TWS configuration.
- **Not probed:** other exchanges for 10311; the other precautionary codes; TWS with the setting
  off; 461 on a modify.

### Refused modifies leave the order working

*Live 2026-11-23 23:12-23:23Z, paper TWS, server 223. AAPL BUY 1 LMT 1.00 resting off-hours
(Submitted), and EUR.USD SELL 20000 TRAIL (PreSubmitted, `why_held` "trigger").*

Each modify below (`place_order` with the working order's id) was refused. `open_orders` right
after listed the order with its earlier terms and status. No `Inactive` status and no other status
change arrived for any of them.

| Modify sent | Reply |
| ----------- | ----- |
| limit 1.00 -> 1.001 (off tick) | OpenOrder and OrderStatus Submitted (twice), then 201 "Order rejected - reason:Invalid Price" |
| quantity 1 -> 10,000,000 | OpenOrder and OrderStatus Submitted (twice), then 201 "... YOUR EQUITY WITH LOAN VALUE ... MUST EXCEED THE INITIAL MARGIN ..." |
| quantity 1 -> 0 | 321 "Error validating request.-'v' : cause - The size value cannot be zero:" |
| quantity 1 -> 0.5 | 10242 "Fractional-sized order cannot be modified via API. ..." with request id **0**, not the order id |
| action BUY -> SELL; contract AAPL -> MSFT | 105 "Order being modified does not match original order." |
| `cash_qty` 100 added | 10241 "Order Quantity is expressed in monetary terms. Modification is not supported via API. ..." |
| TRAIL `trail_stop_price` changed, trailing amount kept | 10067 "Stop price must be changed together with the trailing amount for a trailing order" |

- A modify sent with the id of a cancelled order (AAPL BUY 1 LMT 1.00, cancelled 5 s earlier) drew
  104 "Cannot modify a filled order." with no status; the order stayed Cancelled and
  `open_orders` stayed empty.
- The 201 and 321 codes are in the order-rejection band, yet here they reject the modification
  only. The order goes on working with its previous terms.
- For the TRAIL order, a modify of stop price and amount together, and of the amount alone, was
  accepted. Sequence for 10067 (client 9605): 23:14:00.602 modify sent; 23:14:00.604 notice 10067;
  23:14:00.606 `open_orders` showed the order PreSubmitted with stop 0.79045 and amount 0.3,
  unchanged.
- A downstream claim that a refused modify can make TWS report the working order as `Inactive`
  did not reproduce in these seven variants.
- **Not probed:** modifies during RTH, of a partly filled order, or of an order TWS holds
  (`why_held` "locate"); IB Gateway; live accounts.

### Cancel refusals

*Live 2026-11-23 23:12-23:23Z, paper TWS, server 223.*

Every refusal below carried the order id as its request id, reached the `cancel_order`
subscription (which ended on it) and `order_update_stream`, and came with no status.

| Order state at the cancel | Reply |
| ------------------------- | ----- |
| Filled (EUR.USD MKT) | 10148 "OrderId 1 that needs to be cancelled cannot be cancelled, state: Filled." |
| Cancelled (a second cancel) | 10148 "... state: Cancelled." |
| Never created (rejected with 110 or 10244, or an id never sent) | 10147 "OrderId 52 that needs to be cancelled is not found." |
| Held (`transmit` false) | OrderStatus Cancelled, 202 "Order Canceled - reason:Order was discarded.", then 161 "Cancel attempted when order is not in a cancellable state.  Order permId =..." |

- 161 does not mean the order is unaffected: in the held case the same cancel ended the order,
  and 161 followed the Cancelled status and 202 in the same millisecond. Earlier entries record
  161 for a global cancel of a PendingCancel order, where the order did not change; see
  [`ext_operator`](#ext_operator-and-manual_order_indicator-on-orders-and-cancels).
- A filled or cancelled order drew 10148, never 161, on the connection that had seen it. A
  contributor reports 10147 instead on paper Gateway (server 226, 2026-11-15) for an order
  cancelled or filled on an earlier connection and cancelled from a new one. On TWS a cancelled
  one draws 10148 from a new connection too; see
  [Cancel from a new connection of an order finished on an earlier one](#cancel-from-a-new-connection-of-an-order-finished-on-an-earlier-one).
- A held order that TWS lost in a restart draws 10147 as well; see
  [Held orders: listings, cancel sequence, other clients, release](#held-orders-listings-cancel-sequence-other-clients-release).
- **Not probed:** a cancel of a partly filled order, or one sent while a fill is in flight; a
  filled order cancelled from a new connection.

### Cancel from a new connection of an order finished on an earlier one

*Live 2026-11-28 weekend, paper TWS, server 223; AAPL BUY 1 LMT 1.00 cancelled, disconnect,
reconnect with the same client id after 3 s, cancel again.*

- The cancel on the first connection drew OrderStatus Cancelled and 202. The cancel from the new
  connection drew 10148, not 10147, and ended the `cancel_order` subscription:

  ```text
  15:55:34.290 code=10148 req=1 "OrderId 1 that needs to be cancelled cannot be cancelled, state: Cancelled."
  ```

- So on TWS, 10147 still means TWS does not know the order for this client id. The paper
  Gateway report of 10147 for an order finished on an earlier connection (see
  [Cancel refusals](#cancel-refusals)) holds for Gateway only.
- **Not probed:** an order filled on the earlier connection (needs a trading day); another client
  id; a longer gap or a TWS restart between the connections; IB Gateway.

### Held orders: listings, cancel sequence, other clients, release

*Live 2026-11-28 weekend, paper TWS, server 223; AAPL BUY 1 LMT 1.00 with `transmit` false, one
client id and a second one. The TWS run of [Held orders survive a reconnect](#held-orders-survive-a-reconnect)
(Gateway) and of the Held row of [Cancel refusals](#cancel-refusals).*

- A held order gets no status or `openOrder` frame, and is absent from the open, all-open and
  completed order listings.
- Its cancel draws OrderStatus Cancelled, then 202, then 161, all in the same millisecond. The 161
  ends the `cancel_order` subscription:

  ```text
  15:54:35.974 status Cancelled filled=0 remaining=1 perm=1567012359
  15:54:35.974 code=202 req=1 "Order Canceled - reason:Order was discarded."
  15:54:35.974 code=161 req=1 "Cancel attempted when order is not in a cancellable state.  Order permId =1567012359"
  ```

- A second cancel of the discarded order draws 10148:

  ```text
  15:54:35.975 code=10148 req=1 "OrderId 1 that needs to be cancelled cannot be cancelled, state: Cancelled."
  ```

- A held order survives a disconnect and reconnect (3 s, same client id): still unlisted, and its
  cancel draws Cancelled, 202 and 161.
- Another client id's cancel of the same id draws 10147, and the owner's later cancel still
  discards it (202):

  ```text
  15:54:43.008 code=10147 req=3 "OrderId 3 that needs to be cancelled is not found."
  ```

- A later, unrelated order with `transmit` true does not release a held order. Re-sending the held
  order's own id with `transmit` true does: it went PreSubmitted.
- A held order that TWS lost in a restart draws 10147 as well (live 2026-11-29 07:07 UTC, Sunday,
  paper TWS, server 223; an automatic TWS restart at 07:07:00 UTC, the held order placed before it
  and cancelled after it on the same client id; #1315 records the run). The same session's held
  order that survived a 3 s client disconnect and reconnect drew Cancelled, 202 and 161 at
  07:04:15.153:

  ```text
  07:07:21.902 [order] order 71000037 cancel reply: error code=10147 req=71000037 "OrderId 71000037 that needs to be cancelled is not found." (ends the subscription)
  ```

- **Not probed:** a Gateway restart; on IB Gateway, everything here but the reconnect
  ([Held orders survive a reconnect](#held-orders-survive-a-reconnect)); client id 0.

### Linked orders, a repeated id, and order id 0

*Live 2026-11-30 10:32 ET (RTH), paper Gateway, server 226; client 7311 sent AAPL orders one by
one with `submit_order` and cancelled every order afterwards. The held-parent rows are from
paper TWS, server 223, 2026-11-23 off-hours (#1272).*

- A chain sent in order (parent BUY LMT 1.00 held, child SELL LMT 1000 held, child SELL STP 0.50
  with `transmit` true, both children with `parent_id` set to the parent) was released whole by
  the last child, 0.3 s after it was sent. The parent went PreSubmitted → Submitted, and the
  children went PreSubmitted with `why_held` "child" and "child,trigger".
- Cancelling the working parent cancelled both children: Cancelled plus 202 with an empty
  reason for each, 70 ms after the parent's. A later cancel of a child drew 10148 (state
  Cancelled).
- TWS (#1272): cancelling a held parent left its held child in place. Cancelling that child by
  its own id drew 202 ("discarded"), then 161. Re-sending a held parent with `transmit` true
  released its held child.
- The same id sent twice in a row, first held (BUY 1 LMT 1.00), then with `transmit` true
  (BUY 2 LMT 1.01), drew no error. TWS kept one order (one perm id), modified to quantity 2 and
  limit 1.01, and released it. So a repeated id in a batch silently overwrites the earlier order.
- Order id 0 drew 10149 "Invalid order id: 0" 76 ms after `placeOrder`, with no OpenOrder or
  OrderStatus. `submit_order` had returned `Ok(())`. A cancel of id 0 drew 10147 (not found), so
  TWS created no order. `reqIds` afterwards returned 5, the same as without the id-0 send.
- **Not probed:** id 0 on TWS; a negative id; a child sent before its parent; a repeated id
  where the earlier order was already transmitted (a modify of a working order, see
  [Order ids are per client id](#order-ids-are-per-client-id)).

### 161 after a discard, and a cancel while one is in flight

*Live 2026-11-28 weekend, paper TWS, server 223; AAPL BUY 1 LMT 1.00, held and working, one
client id.*

- After the discard of a held order, 161 follows Cancelled and 202 on the same order id, 0 ms
  apart, and the order is gone: not listed, and a second cancel draws 10148. There, 161 is not a
  refusal.
- A working order's cancel draws Cancelled and 202 with an empty reason, and no 161:

  ```text
  15:55:41.894 status Cancelled filled=0 remaining=1 perm=1567012366
  15:55:41.894 code=202 req=4 "Order Canceled - reason:"
  ```

- A second cancel sent 1 ms after the first, while the first is in flight, draws 10148 with the
  state PendingCancel. It reaches the first cancel's subscription too, as a notice, before that
  cancel's Cancelled and 202:

  ```text
  first  15:55:51.812 code=10148 req=5 "OrderId 5 that needs to be cancelled cannot be cancelled, state: PendingCancel."
  first  15:55:51.893 status Cancelled filled=0 remaining=1 perm=1567012367
  first  15:55:51.893 code=202 req=5 "Order Canceled - reason:"
  second 15:55:51.812 code=10148 req=5 "OrderId 5 that needs to be cancelled cannot be cancelled, state: PendingCancel."
  ```

- **Not probed:** a filled order's cancel (needs a trading day); a global cancel of a
  PendingCancel order (the earlier 161 there left the order unchanged); a partly filled order;
  IB Gateway.
