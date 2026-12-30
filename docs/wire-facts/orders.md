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

*Live 2026-11-25 19:12 UTC (US RTH), paper TWS, server 223.*

- An unrelated AAPL BUY 1 LMT with `transmit=true` on the same client did not release a held AAPL
  BUY 1 LMT: 8 s later the held order had sent no frame on its own stream and `all_open_orders`
  did not list it. What does release a held order, its listings and its cancel sequence are in
  [Held orders: listings, cancel sequence, other clients,
  release](#held-orders-listings-cancel-sequence-other-clients-release).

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
- An order sent with no `ocaType` (`OcaType::None` is left off the wire) echoes `ocaType` 3: a
  plain limit order and the bracket parent, both with an empty group, came back as 3. So an
  echoed `ReduceWithoutBlock` with an empty group means "no OCA group", not that the type was
  set. A caller-named group sent with no type also echoes 3; see [OCA groups](#oca-groups).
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

### Trailing order echo

*Live 2026-11-23 23:13-23:14Z, paper TWS, server 223; EUR.USD SELL 20000 GTC, placed with
`trailing_stop` and `trailing_stop_limit`. Rows marked † live 2026-12-03 17:35Z, paper Gateway,
server 226, EUR.USD SELL 20000 DAY; the absolute-limit row was a `trailing_stop_limit` order with
`limit_price_offset` cleared and `limit_price` set by hand, since the builder sets only an offset.*

| Placed | `order_type` | `aux_price` | `trailing_percent` | `trail_stop_price` | `limit_price_offset` | `limit_price` |
| ------ | ------------ | ----------- | ------------------ | ------------------ | -------------------- | ------------- |
| `TrailBy::Amount(0.3)`, stop 0.7 | `TRAIL` | 0.3 | absent | 0.7, then 0.79043 | absent | 0 |
| `TrailBy::Percent(20.0)`, stop 0.7 | `TRAIL` | absent | 20 | 0.7 | absent | 1.09047 |
| `TrailBy::Amount(0.3)`, stop 0.7, offset 0.007 | `TRAIL LIMIT` | 0.3 | absent | 0.7 | 0.007 | 0 |
| † `TrailBy::Percent(20.0)`, stop 0.7, offset 0.007 | `TRAIL LIMIT` | absent | 20 | 0.7, then 0.86512 | 0.007 | 0, then 0.85812 |
| † `TrailBy::Amount(0.3)`, stop 0.7, `limit_price` 0.69, no offset | `TRAIL LIMIT` | 0.3 | absent | 0.7, then 0.78141 | absent, then 0.01 | 0.69, then 0.77141 |

- The echo carries the fields the builder sets, so `TrailBy` reads back from `aux_price` or
  `trailing_percent`. TWS trails the stop, by amount and by percent: within a second of
  placement the amount order's stop moved from 0.7 to 0.79043 (market 1.0905 less 0.3), and each
  later echo carried the new stop.
- Once a `TRAIL LIMIT` trails, its echo carries the offset and the current limit (stop less
  offset) in `limit_price`. One placed with an absolute limit is echoed with that limit first,
  then converted to an offset (0.7 - 0.69 = 0.01).
- A `TRAIL LIMIT` with both `limit_price` and `limit_price_offset` draws 321 "You must specify
  one value: limit price or limit price offset value" and is not placed.
- The percent `TRAIL` echoed `limit_price` 1.09047, about the market price, where the amount
  orders echoed 0.
- Plain AAPL LMT orders echoed `trail_stop_price` 2.0 on the first echoes and none after a
  modify; the field is not a sign of a trailing order.
- A modify of the stop price alone draws 10067 "Stop price must be changed together with the
  trailing amount for a trailing order", and the order keeps working unchanged.
- **Not probed:** stocks or futures, `TRAIL LIT` / `TRAIL MIT`, and the echo after a trigger.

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

### What-if answer frames

*Live 2026-11-24 off-hours (04:15 ET), paper TWS, server 223; raw capture of `openOrder`
frames; #1289.*

| Order (what-if)                                              | Frames | Margin fields           | Commission             | Then    |
| ------------------------------------------------------------ | ------ | ----------------------- | ---------------------- | ------- |
| AAPL BUY 10 LMT 100, SELL 5 LMT 900                          | 2      | 1st absent, 2nd present | 1st `0`, 2nd `1.00003` | nothing |
| AAPL BUY 5 MKT; ES H7 LMT; EUR.USD LMT and MKT; SAP IBIS LMT | 1      | present                 | present                | nothing |
| AAPL BUY 10,000,000 LMT 1                                    | 2      | 1st absent, 2nd present | 1st `0`, 2nd absent    | 201     |
| AAPL BUY 10,000,000 MKT; ES H7 BUY or SELL 100,000           | 1      | present                 | absent                 | 201     |

- The first frame of a two-frame answer carries only `status` (PreSubmitted), `commission_and_fees
  = 0` and `warning_text` (the limit-price collar warning, "If your order is not immediately
  executable..."): no margin fields, no currencies. The second, 0 to 80 ms later (three runs),
  carries the margins, commission and currencies and no `warning_text`. A consumer that
  takes the first frame reports no margins and a zero commission. A stock market order drew no
  warning and one frame.
- An order the account's margin cannot carry: the frame with margins has `suggested_size` set
  (`"4000"`, `"14"`, `"16"`) and no commission or commission currency; an error 201 "YOUR ORDER
  IS NOT ACCEPTED. IN ORDER TO OBTAIN THE DESIRED POSITION ... MUST EXCEED ..." follows within
  1 ms on TWS 223 (about 75 ms on Gateway 226, below). No accepted what-if carried `suggested_size`.
- No `orderStatus`, `openOrderEnd` or other end marker follows any what-if answer; the reply
  stays silent for the 6 to 10 s read.
- Rejected before any frame: unknown symbol, 200; EUR.USD LMT -1, 110; EUR.USD 500,000,000,
  201 "Order size is not within the limits".
- The answer's frames reach `order_update_stream` as well as the place-order reply, each with
  `order.what_if = true` (live 2026-11-24 10:59 UTC, `Client::analyze_order`: AAPL BUY 10 LMT
  100 two frames 33 ms apart, EUR.USD BUY 20,000 LMT 1.0 one frame with commission `2`).
- *Live 2026-12-03 12:57-13:00 ET (RTH), paper Gateway, server 226; raw capture:* one frame,
  with margins and commission and no warning, for AAPL BUY 10 LMT 100, SELL 5 LMT 900, BUY 5
  MKT, a marketable LMT 900, LMT with `outside_rth`, LMT GTC, LMT with `what_if_type` 0 and 1,
  SPY BUY 10 LMT 100 and EUR.USD BUY 20,000 LMT 1.0. AAPL BUY 10,000,000 LMT 1 and MKT: one
  frame with margins, `suggested_size` `"1100"` and no commission, then 201 about 75 ms later.
  No order drew the warning-only frame. Every frame's nested `order.order_id` equaled the
  top-level id.
- **Not probed:** off-hours on Gateway; options, combos and other warnings.

### What-if order ids

*Live 2026-11-24 21:53 UTC (US stocks closed), paper TWS, server 223; #1289.*

- One connection per step, same client id, AAPL BUY 1 LMT 100: what-if under id 1000 answered
  with two frames (PreSubmitted, then the margins); a real order under 1000 then drew 103
  "Duplicate order id: 1000", and so did a second what-if under 1000. A what-if under 1005
  answered; a second what-if under 1005, a what-if under 1003 and a real order under 1005 each
  drew 103.
- Settles that a what-if uses its order id like a placed order: the id and every id below it are
  spent for that client, although no order is left working. A caller that keeps its own id
  sequence must take what-if ids from it, or its next order collides.
- *Live 2026-12-03 RTH, paper Gateway, server 226:* a what-if under 1000 answered; a what-if
  under 1000 again and one under 999 each drew 103 "Duplicate order id"; one under 1001
  answered, and `next_order_id()` then gave 1002.
- **Not probed:** whether the spent id survives a TWS restart.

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
- *Live 2026-12-01 10:04 ET RTH, paper Gateway, server 226; #1399:* AAPL BUY 1 LMT 1.00 on
  IBKRATS, `not_held` false, no 10311 this time: OpenOrder and OrderStatus `Inactive` (+214 ms),
  then 201 "Order rejected - reason:IBKRATS order must be a not-held" (+285 ms). So the October
  silent `Inactive` now ends in a 201. A cancel 3 s later drew 10148 "cannot be cancelled,
  state: Cancelled" alone, with no `Inactive` echo and no 202.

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
  - **Not probed:** whether the order is alphabetical in general (two pairs: this one, and
    `AAPL,IBM` on TWS 223 below); three or more legs; other order types (MKT, REL) on a stock combo;
    whether a single-underlying stock combo needs `NonGuaranteed`.
- *Live 2026-11-23 17:24-17:35 ET off-hours (CME Globex closed 17:00-18:00 ET), paper TWS,
  server 223; what-if orders on AAPL, SPY, MSFT and IBM options and stock, ES and CL futures.
  Guard: `SpreadBuilder::build` (ratios), `SpreadBuilder::leg` (symbol, currency, futures leg
  exchange):*
  - **Symbol**: another symbol than the legs' draws 478 "Requested symbol MSFT, in legs AAPL".
    For legs on several underlyings TWS accepts any one leg's symbol or all of them sorted and
    comma-joined, and echoes the joined form (`AAPL,IBM`, though IBM's con id sorts first).
    `IBM,AAPL` draws 478 "... in legs AAPL,IBM".
  - **Currency**: required on SMART (empty: 321 "Currency null isn't supported for smart
    combo"), but its value is not checked: `EUR` on USD legs echoed `USD`. Empty was accepted
    on CME.
  - **Exchange**: required (empty: 321 "Missing order exchange"). Options take `SMART` or
    `CBOE`. A stock leg takes only `SMART` (10125). A futures calendar takes the legs' exchange
    (`CME`, `NYMEX`), or `SMART` only when each leg names that exchange; `SMART` with blank leg
    exchanges, or a wrong exchange, draws 200. SMART and CME gave the same margin for the ES
    calendar.
  - **Leg exchange**: ignored for options (blank, `SMART` and `CBOE` all echoed the combo
    exchange). Blank is fine for futures on their own exchange; `NYMEX` on ES legs drew 200.
  - **Ratios**: positive and with no common factor. 2:2, 2:4 and a single leg at 3 draw 321
    "Invalid leg ratio"; 1:3 and 2:3 were accepted. A zero or negative ratio draws 321 "The
    combo details for leg ... are invalid", as on Gateway above.
  - **Not answered** in this session (no reply within 20-40 s, no error): a BAG with one leg at
    ratio 1 (option or stock), the same leg twice, and the collar, with or without
    `NonGuaranteed`. Gateway accepted the collar on 2026-10-29 (above), so the collar was this
    session, not a rule; the other two hold on Gateway (next bullet).
  - **Stock pair** (AAPL/MSFT, AAPL/IBM): 10043 unless the order is `NonGuaranteed`, as on
    Gateway below.
  - **Not probed:** RTH; other directed option exchanges; non-USD combos; legs in different
    currencies; a stock leg with a listing exchange (`NASDAQ`, as `positions()` reports it).
    ES/NQ on CME drew 201 "Unknown contract" (no native inter-commodity listing), so a
    directed multi-underlying combo stays untested.
- *Live 2026-12-03 19:02 ET off-hours, paper Gateway, server 226; AAPL 20261231 C300/C305
  (944454093, 944454099) and ES Z6/H7 (515416632, 649180684) what-if, legs from
  `contract_details` via `SpreadBuilder::leg`; #1271:*
  - The C300/C305 vertical on SMART and the ES calendar on SMART with leg exchange `CME`:
    `PreSubmitted`.
  - A BAG with one leg (C300 Buy 1), and C300 Buy 1 twice: no reply and no error before
    `analyze` timed out. The two accepted combos above were answered in the same session.
  - **Not probed:** the same leg as Buy and Sell; a one-leg BAG in RTH.
- *Live 2026-11-24 US market open, paper TWS, server 223, AAPL Dec 2026 350/355 call vertical
  on `SMART`; #1275:* a combo buy sent while a single-leg sell of one of its legs was still
  working → OrderStatus `Inactive`, then 201 "Order rejected - reason:Cannot have open orders
  on both sides of the same US Option contract."

- *Live 2026-12-01 10:12 ET RTH, paper Gateway, server 226; #1243.* Stock combo `QQQ,SPY`
  sent with legs QQQ (320227571) Buy, then SPY (756733) Sell, `NonGuaranteed`, BUY 1 LMT,
  per-leg prices in `orderComboLegs`:
  - First leg priced only (1.0, none) → 321 "The combo details for leg '1' are invalid. ...
    m_code=10056 m_msg=All leg prices are needed when specifying per-leg prices."
  - Second leg priced only (none, 2000.0), combo limit -1000 → `PreSubmitted`; the echo
    carried no `perLegPrice` on either leg. TWS dropped the one price without an error.
  - Both legs priced with a combo limit → 321 "Cannot specify combo price when using per-leg
    prices."
  - Both priced (1.0, 2000.0), no combo limit → accepted, and the echo listed the legs as SPY
    then QQQ: conid order, not the order sent. Each leg kept its own `perLegPrice` (SPY 2000,
    QQQ 1). Absent on no leg, so an unpriced leg in a priced order was never observed.
  - That order **filled at once**: the echo's `lmtPrice` was 0, and buying the spread
    (QQQ − SPY ≈ −72.9) at 0 is marketable. SPY sold at 735.91 against its 2000 leg price,
    QQQ bought at 663.01 against 1.0. On paper, the per-leg prices did not hold back the
    fill.
  - **Not probed:** option combos; whether a live account enforces per-leg prices.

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

### Combo (BAG) identity and echo

*Live 2026-11-23 17:24-17:35 ET off-hours, paper TWS, server 223; the session in
[Combo (BAG) orders](#combo-bag-orders); three AAPL and MSFT verticals placed at 0.01 and
cancelled.*

- **No combo contract id**: the echoed BAG `contract_id` is a placeholder per combo exchange,
  the same for every combo there: 28812380 for every SMART combo (AAPL, SPY, MSFT and AAPL/IBM
  combos, and futures combos sent to SMART), 14442663 on CBOE, 16472979 on CME (Z6/H7 and H7/M7
  ES calendars), 40348702 on NYMEX. Placed orders echo the same id in `open_orders` and
  `completed_orders`. So the legs identify a combo, not the id.
- **Echo**: legs come back sorted by con id ascending, whatever order they were sent in; ratio
  positive with the side in `action`; leg exchange filled (`SMART`, or the futures exchange).
  `local_symbol` repeats the symbol, `trading_class` is `COMB`, and `combo_legs_description` is
  `conid|signed ratio` per leg (`692808040|-1,838697388|1`), with `|CME` appended per leg when a
  futures combo goes to SMART.
- **Not probed:** Gateway; non-US combo exchanges.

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

### `OrderState` fields 31–43 not sent by Gateway 226

*Live 2026-12-02 00:55 ET (off-hours for US stocks, FX open), paper IB Gateway, server 226; #1436.*

TWS API 1053.01 added `OrderState` proto fields 31–43 (`averagePrice` through `scaleProgress`)
with no server-version gate. Raw capture (`IBAPI_RAW_CAPTURE_DIR`) of 29 `OpenOrder` and 17
`CompletedOrder` frames: no `OrderState` tag above 30 in any of them.

- Orders: AAPL BUY 1 LMT 1.00 (`PreSubmitted`), the same modified to 1.01, AAPL BUY TRAIL 10%,
  AAPL BUY 2 LMT with scale fields (accepted, echoed as LMT), an AAPL what-if, and EUR.USD 20,000
  MKT buy and sell (filled).
- Sources: `place_order` echoes, `open_orders`, `all_open_orders`, `completed_orders(ApiOnly::No)`.
- Present tags were 1–15 and 28–30 (what-if margins and commissions, `warningText`,
  `completedTime`, `completedStatus`). `completedTime` read `20261202 00:55:13 US/Eastern`.
- **Not probed:** a newer Gateway or TWS (with no gate, which build starts sending them is
  unknown), a filled stock order in RTH, a scale order TWS works as scale, orders entered in TWS.

### OrderStatus `filled` / `remaining` always sent

*Live 2026-10-26, paper Gateway, EUR.USD; #1089.*

- Present in every state: PreSubmitted, Submitted, Cancelled carry `filled="0"`; Filled
  carries `remaining="0"`. TWS does not drop zero decimal strings, so both decode as required.
- Exception: a filled cash-quantity order reports `Filled` with `remaining` above 0; see
  [cash quantity](#cash-quantity).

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
- **Not probed:** filled orders on the Gateway (assumed the same; paper TWS below).

*Live 2026-11-30 12:26-12:54 UTC (Monday; CME and LSE open, US stocks pre-market), paper TWS,
server 223; AAPL BUY 1 LMT 1.00 cancelled, and MES BUY 1 MKT filled and sold back. Client A sent
`reqOpenOrders`, client B `reqAllOpenOrders`, and both `reqCompletedOrders`, at +0, 0.05, 0.1,
0.25, 0.5, 1, 2, 5, 10, 30, 60, 120 and 300 s after the cancel or fill, and again every 14 ms for
2.5 s.*

- A list request sent at once after the cancel was held 102 ms. Its reply was the order's open-order
  and `PendingCancel` status frames, then `OpenOrderEnd`.
- Cancelled AAPL order: at +0.05 s and +0.1 s both open lists held it as `PendingCancel` and the
  completed list did not. From +0.25 s to +300 s every poll found it absent from both open lists
  and `Cancelled` in `reqCompletedOrders`, on both clients. The 14 ms run (175 polls from +111 ms)
  gave the same on every poll. A connection opened 35 minutes later still listed it as completed.
- Filled MES order (181 polls): the completed list held it `Filled`, and the open lists were empty
  in 180 polls. Poll 0 (+118 ms) read `Filled` in the open list. The raw capture shows the reply
  to that request was `OpenOrderEnd` alone: the open-order and status frames with `Filled`
  before and after it were the fill's own pushes. A fill nobody polled for sends the same two
  open-order and status pairs and no `OpenOrderEnd`.
- Settles that `PendingCancel` is the only state of a cancelled order an open list showed, and
  only for about 0.1 s. A lookup of a finished order has to use `reqCompletedOrders`.
- **Not probed:** a `Cancelled` row between +0.1 s and +0.25 s (the fine run started at +111 ms
  because the first reply was held).

### Open-order list replies: rows, statuses and order

*Live 2026-11-30 12:20-12:48 UTC (Monday; CME open, US stocks pre-market), paper TWS, server 223.
Client 901 held AAPL id 1 (`PreSubmitted`) and MES id 2 (`Submitted`), client 902 held AAPL id 1;
`reqOpenOrders` and `reqAllOpenOrders` from both clients, three rounds: 11 populated replies.*

- Every open-order frame was followed 0.1 to 0.5 ms later by its own status frame with the same
  perm id, and the reply ended with `OpenOrderEnd` (`O` open order, `S` status, `E` end):

  ```text
  901 reqOpenOrders     O2 S2 O1 S1 E
  901 reqAllOpenOrders  O1(902) S1 O2(901) S2 O1(901) S1 E
  902 reqAllOpenOrders  O1(902) S1 O2(901) S2 O1(901) S1 E
  ```

- The own-client list ran from the higher order id to the lower. The all-open list gave both
  clients the same order: neither perm id order nor placement order. Client id descending, then
  order id descending, fits these three rows.
- A client's own pushed open-order and status pairs arrive among its reply's frames on the same
  stream.
- No live order produced an open-order frame without a status. Placing a working order sent
  pairs only (AAPL: four pairs and a 399 notice; MES: one pair).
- A what-if order is the exception: AAPL BUY 1 LMT 1.00 sent two open-order frames, both
  `PreSubmitted` (+175 ms with a warning text and margin fields, +201 ms with an empty warning),
  and no status.
- The reverse also occurs: a status with no open-order frame
  ([Orders TWS never acknowledges](#orders-tws-never-acknowledges-apipending-and-apicancelled-with-perm-id-0)).
- **Not probed:** lists of more than three rows, so the all-open order is a fit and not a
  rule; states other than `PreSubmitted` and `Submitted`.

### Orders TWS never acknowledges: `ApiPending` and `ApiCancelled` with perm id 0

*Live 2026-11-30 12:34-12:38 UTC (Monday; US stocks pre-market, CME open), paper TWS, server 223;
a battery of new orders, each watched for 5 s of the update stream unless noted.*

- A held order (`transmit` false) drew no frame at all; see [Held orders: listings, cancel
  sequence, other clients, release](#held-orders-listings-cancel-sequence-other-clients-release).
- A BAG whose two legs are the same contract, one bought and one sold with ratio 1, on SMART (AAPL
  watched 45 s; SPY and MES 15 s): no frame and no notice of any code for the watch. No 355 or 10242
  under order id 0 came either.
- `reqOpenOrders` then answered a status `ApiPending` with perm id 0 and `OpenOrderEnd`, with no
  open-order frame. Another client's `reqAllOpenOrders` answered `OpenOrderEnd` alone.
- The cancel drew a status `ApiCancelled` with perm id 0 and no 202; a second cancel drew 10147.
  Raw capture:

  ```text
  12:37:03.430 OrderStatus(ApiPending) OpenOrderEnd
  12:37:03.434 OrderStatus(ApiCancelled)
  ```

- So TWS stays silent for at least 45 s (AAPL) on an order it does not acknowledge, and the first sign
  is a status-only `ApiPending` row in a `reqOpenOrders` reply. On a healthy link `ApiPending`
  appeared only in a list reply and only for an order TWS had not acknowledged; the outage case
  is in [Orders TWS names in 1104](#orders-tws-names-in-1104).
- Tried without result: a 201 "riskless combination" for the same BAG (AAPL, SPY, MES).
- **Not probed:** whether TWS answers such an order later (the 905 s run below saw no answer). On
  server 228, two unacknowledged EUR.USD orders worked after their cancels; see [TWS can work an order after its cancel drew
  `ApiCancelled`](#tws-can-work-an-order-after-its-cancel-drew-apicancelled).
  There a held order (`transmit` false) can also draw `ApiPending` in a list reply; see [Held
  orders](#held-orders-listings-cancel-sequence-other-clients-release).

*Live 2026-11-30 14:05-14:21 UTC (Monday; CME open, US stocks pre-market), paper TWS, server 223; one
AAPL BAG (the same leg bought and sold, ratio 1, BUY 1 LMT 1.00, id 8) held 905 s, and the BAG
cases of the 38-order battery in [Order rejections outside the 200-399
band](#order-rejections-outside-the-200-399-band). Client 915 placed the order and sent
`reqOpenOrders` and `reqAllOpenOrders` at +5 s and every 60 s to +905 s (16 polls); client 916 sent
`reqAllOpenOrders` at each poll. Raw captures.*

- **No frame in 905 s**: the update stream carried nothing for the order between the place and the
  cancel. Each of the 16 polls drew, from both of client 915's lists, a status-only `ApiPending`
  (perm id 0, filled 0, remaining 1) directly before `OpenOrderEnd`: 32 rows, none between polls, no
  open-order frame. Client 916's list drew `OpenOrderEnd` alone. The completed list (four polls) did
  not hold the order.
- **Cancel**: sent at +905 s, it drew `ApiCancelled` (perm id 0, remaining 1) 2.3 ms later and no
  202. Both lists were empty afterwards. A second cancel 4 s later drew 10147 "OrderId 8 that needs
  to be cancelled is not found." 1.2 ms after it was sent.
- **Other BAGs**: a BAG of one AAPL leg drew no frame and no notice in 6 s. The poll after 6 s
  drew `ApiPending` (perm id 0), and the cancel drew `ApiCancelled` with no 202. Two AAPL+MSFT
  BAGs refused with 10043 (ratios 1:1 and 1:1000000) drew the same `ApiPending` and `ApiCancelled`,
  not 10147. A BAG refused with 321 (ratio 0, or a leg with conid 0) drew 10147.
- **Not probed:** an answer after more than 905 s; more than one such order.

### TWS can work an order after its cancel drew `ApiCancelled`

*Live 2026-12-28 09:31-11:57 UTC (Monday; FX open), paper TWS, server 228; two orders, EUR.USD BUY
20000 LMT 0.85475 DAY, sent as raw protobuf `placeOrder` by client 948 without this library. Raw
captures.*

- Both `placeOrder` frames carried `transmit` (field 66) as true, so neither was a held order. TWS
  reads an absent `transmit` as false ([`transmit` absent means held](#transmit-absent-means-held)).
- TWS did not acknowledge the new orders: neither got an `orderStatus` or `openOrder` frame in the
  8 s before its cancel, and both cancels drew perm id 0. The cancel replies differ from those of a
  held order (`transmit` false), which draws `Cancelled`, 202 and 161.
- A likely cause, not proven, is a TWS window. At 09:27:23, before both orders, a MES buy limit from
  another client opened one within 0.1 s, with no error. That order and later API orders stayed
  blocked until someone answered the window 2 h 27 min later; that these two were among them is
  inferred.
- Each cancel drew `ApiCancelled` (filled 0, remaining 20000, perm id 0) within 1 ms, and no 202.
- Both orders worked later. More than 2 hours after the cancels, both were listed `Submitted` with
  perm ids, and a second cancel of each drew `Cancelled` and 202:

  ```text
  09:31:10.896 placeOrder 1
  09:31:18.908 cancelOrder 1
  09:31:18.909 orderStatus ApiCancelled filled=0 remaining=20000 permId=0
  09:47:03.722 placeOrder 2
  09:47:11.731 cancelOrder 2
  09:47:11.732 orderStatus ApiCancelled filled=0 remaining=20000 permId=0
  11:56:18.375 open orders: 1 Submitted perm=962733799, 2 Submitted perm=962733802
  11:57:44.554 orderStatus 1 Cancelled perm=962733799, then 202
  11:57:44.648 orderStatus 2 Cancelled perm=962733802, then 202
  ```

- So `ApiCancelled` with perm id 0 ends the cancel request, but does not prove that TWS will never
  work the order. To confirm, read the open orders again later, and cancel an order that shows up.
- **Not probed:** whether the window blocked these two orders, its text, why TWS opened it, and when
  they started to work; whether the same can follow the `ApiCancelled` of a fast cancel while TWS
  acknowledges orders; IB Gateway; live accounts.

### 202 follows its own connection's `Cancelled`

*Live 2026-11-30 12:48 UTC (Monday; US stocks pre-market), paper TWS, server 223; clients 905 and
906 each placed AAPL BUY 1 LMT 1.00 as order id 41 (different perm ids), and again as id 42, and
cancelled both in the same millisecond.*

- Client 905's `reqAllOpenOrders` listed `O41(905) S41 O41(906) S41 E`.
- Cancel frames, in ms after the cancels:

  ```text
  id 41: 905  +83.5 Cancelled  +83.6 202;   906  +181.5 Cancelled  +181.6 202
  id 42: 906  +83.3 Cancelled  +83.5 202;   905  +187.5 Cancelled  +187.6 202
  ```

- On each connection the 202 came within 0.2 ms after that connection's own `Cancelled`,
  whichever client TWS served first. Neither client received the other's frames.
- **Not probed:** more than two clients. A cancel of one client's order by the other drew 10147
  ([A fill overtakes a cancel](#a-fill-overtakes-a-cancel)).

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
- **Not probed:** `completed_orders(true)`; a raw capture to settle the two `open_orders()` hits;
  the Gateway. Other 201 reasons are in the 2026-11-30 entries below; a 201 on a modify is in
  [Refused modifies](#refused-modifies-leave-the-order-working).

*Live 2026-11-30 12:30-12:53 UTC (Monday; CME open, US stocks pre-market), paper TWS, server 223;
about 20 rejected new orders: AAPL BUY 10,000,000 LMT 1.00, MES 20,000 LMT, AAPL GTD before the
open, and the rejected-order trials of [A fill overtakes a cancel](#a-fill-overtakes-a-cancel).*

- Every rejected new order began with an open-order or status frame carrying a state, never with
  the 201. AAPL 10,000,000: `O S PreSubmitted, O S Inactive, 201, O S Inactive`. MES 20,000:
  `O S Inactive, 201, O S Inactive`.
- A 201 for a working order arrived only after a modify, so a request was pending then.
- Tried without result, 12 attempts: a 201 with no status before it, and a 201 for a working order
  with nothing pending. The 15:13 run below made 29 more refusals with 201; none came before a
  frame. An `ext_operator` of 17 letters was refused by the client before anything was sent.

*Live 2026-11-30 14:08-14:12 UTC (Monday; CME open, US stocks pre-market), paper TWS, server 223; six
rejected orders (AAPL BUY 10,000,000 LMT 1.00 and MES 20,000 LMT, three each), each of which drew
`Inactive` and 201. Client 918 sent `reqOpenOrders`, client 919 `reqAllOpenOrders`, and client 920
`reqCompletedOrders`. Raw captures.*

- In the run where one task polled the three lists in turn (85 to 100 polls of each list in 2.5 s,
  about 25 ms per cycle), AAPL trial 0 had two full cycles with the order in none of the three
  lists: the last open row replied at 356 ms and the first completed row was sent at 432 ms, so the
  gap was up to 76 ms. AAPL trial 4 had one such cycle: 153 to 199 ms, up to 46 ms. AAPL trial 2 had
  none. MES had none in 3 trials.
- In MES trial 1 the order was in the open list as `Inactive` (sent at 125 ms) and in the completed
  list in the same cycle, and then left the open list at 150 ms.
- Updates in all six trials: `PendingSubmit`, `PreSubmitted` in some, `Inactive`, 201, `Inactive`. A
  cancel of the finished order drew 10148 "state: Cancelled" in all six.
- The two runs that polled the lists concurrently got replies on a 100 ms grid and could not resolve
  14 ms. In them the completed list held the order `Cancelled` from +27 to +408 ms while the open
  list still read `PendingSubmit` or `Inactive`.
- The gap exists and is short: 0 to 76 ms in these six trials, within the range of the 19 to 204 ms
  above.

*Live 2026-11-30 14:13-14:32 UTC (Monday; CME and LSE open, US stocks pre-market until 14:30), paper
TWS, server 223; raw captures; the 38 new orders of [Order rejections outside the 200-399
band](#order-rejections-outside-the-200-399-band).*

- 9 of the 38 orders drew 201: EUR.USD BUY 100,000,000 LMT; AAPL BUY 1 LMT 1e9 and LMT 0; MES BUY 1
  MOO; AAPL BUY 1 LMT with a GTD in the past (two cases); AAPL BUY 1 FOK; MES BUY 1000 LMT; AAPL
  SELL 100,000 LMT 1000.
- Each of the 9 began with open-order and status frames in state `Inactive`, 87 to 220 ms after the
  place. The 201 followed 0 to 39 ms after the first frame, then came `Inactive` open-order and
  status frames again. A cancel 6 s later drew 10148 "state: Cancelled" in all 9. No 201 came before
  a frame (0 of 9).
- 201 reasons: "Order size is not within the limits." (100,000,000), "Invalid value in field # 44"
  (limit 1e9), "Message must contain field # 44" (limit 0), "The time-in-force OPG is invalid for
  this combination of exchange and security type." (MOO), "Order is already expired." (GTD, 2
  cases), "The time-in-force FOK is invalid for this combination of exchange and security type.",
  and a margin text (MES BUY 1000, AAPL SELL 100,000).
- The other 29 orders drew no 201: 12 refusals with the codes above, 1 one-leg BAG with no frame, 3
  TWS-initiated cancels (AAPL MOO, LOO, and OPG after the open drew `PreSubmitted`, `PendingCancel`
  twice, `Cancelled`, and 202), and 13 accepted orders.

*Live 2026-11-30 15:13-15:21 UTC (Monday; US regular hours, CME and LSE open), paper TWS, server 223;
raw capture. 102 new orders in nine groups (US ETFs without trading permission, closed-market time
in force, size and price limits, `account` values, routing, order types, held orders released later,
child orders, OCA groups), each sent alone, watched 3.5 s, then cancelled.*

- 29 of the 102 drew 201. Each began with open-order and status frames in state `Inactive`. The
  201 was the third frame in 29 of 29, 0 to 51 ms after the first frame, and `Inactive` open-order
  and status frames followed it. A 201 came first in 0 of 29.
- 201 reasons: MiFID "No Trading Permission, Customer Ineligible" (11), "Order is already
  expired." (4), time-in-force FOK (3), IOC (2), AUC (1), and OPG (1) "invalid for this combination
  of exchange and security type", "The Available Funds in your Commodities segment are
  insufficient" (2), "Invalid value in field # 44" (1), "OCA handling method mismatch." (1), "OCA
  group is already filled" (1), "Parent order is being cancelled." (1), and "Unable to find parent
  order." (1).
- **Child orders**: a child of a filled parent drew 201 "Parent order is being cancelled."; a
  child of a cancelled parent drew 201 "Unable to find parent order." Both came after `Inactive`
  frames, 5 ms and 0 ms after the first frame. A child sent before its parent, with itself as its
  parent, or with another client's order as its parent drew 135 "Can't find order with id" under
  its own id and no frame (3 of 3).
- **Codes before any order frame**: 37 of the 102 orders. 28 got no order frame at all: 387 (11),
  200 (5), 321 (4), 110 (3), 135 (3), 439 (1), and 478 (1). 9 got 399 (7) or 2109 (2, each
  followed by 399) before the first open-order frame and then went on with open-order frames.
- The other 36 orders began with `PreSubmitted` (23) or `Submitted` (13).

### Overlapping open-order requests

*Live 2026-11-25 off-hours, paper TWS, server 223; client with 3 resting EUR.USD limits, a
second client with 1, other clients' orders resting too.*

- Two requests written back to back on one client, before any reply frame: TWS sends one full
  reply per request, each with its own end marker, in the order sent, never interleaved. Seen
  for `reqOpenOrders` twice (`5 3 5 3 5 3 53`, then the same again), `reqAllOpenOrders`
  twice, both mixed orders (the own-client list of 3 orders and `53`, then the all-clients
  list and `53`, or the reverse), and `reqCompletedOrders` twice (76 `CompletedOrder` and
  `102`, twice). The second reply came about 100 ms after the first.
- `reqPositions` twice behaves the same: 14 `Position` and `62`, twice.
- A second request written after the first reply's first frame arrived draws the same: the
  rest of the first reply, its end marker, then a full second reply.
- At connect, before `nextValidId`, TWS sends this client's open orders and an `OpenOrderEnd`
  that answers no request.
- So routing these replies by message type alone is not enough: every reply reaches every
  live subscription of its types, and a subscription must pass over the replies outstanding
  when its request was written (`ChannelMapping::reply_end`). Without that, a second
  `open_orders` made mid-reply read 4 of 6 frames and ended, and `all_open_orders` written
  after `open_orders` read the 3 own orders instead of all of them.
- A request can go unanswered or be held: during the farm outage runs of #1315, a
  `reqPositions` sent after a 1100 got no `PositionEnd` for 1554 s and 348 s, and a
  `reqOpenOrders` sent 1 s after the 1100 was held 1196.9 s and 103.2 s. In the TWS stall of
  #1299, `reqCompletedOrders` got nothing in 10 s, three times, and 8 orders once after the
  restart.
- 2026-11-28 (weekend, 5-minute cut, one resting order): a `reqOpenOrders` sent 1 s after the
  1100 was held and answered 2.0 s before the 1102, as the farms came back and before the first
  farm OK. The reply listed the one resting order twice. A `reqCompletedOrders` sent at the same
  moment was not held: its end marker came 1.03 s later, with no rows:

  ```text
  22:32:10.701 [notice/client] code=1100 req=- "Connectivity between IBKR and Trader Workstation has been lost."
  22:32:11.774 [list] open orders: sent
  22:32:11.774 [list] completed orders: sent
  22:32:12.804 [list] completed orders: 0 rows, end (1030 ms after sending)
  22:37:06.312 [list] open orders: 2 rows, end (294538 ms after sending)
  22:37:06.370 [notice/client] code=2158 req=- "Sec-def data farm connection is OK:secdefnj" farm=SecurityDefinition/Ok/secdefnj
  22:37:08.130 [notice/client] code=1102 req=- "Connectivity between IBKR and Trader Workstation has been restored - data maintained. All data farms are connected: cashfarm; usopt; usfarm; cashhmds; ushmds; secdefnj."
  ```

  The first row arrived at 22:37:06.111; both rows read `71000009 PreSubmitted client 9875`.
- **Not probed:** whether a busier account ever interleaves two replies, an unsolicited
  `OpenOrderEnd` while a request is outstanding; a `cancelPositions` sent mid-dump (one sent
  before the first frame does not stop the reply: see
  [accounts.md](accounts.md#cancelpositions-does-not-stop-the-reply-it-cancels)); whether a held
  `reqOpenOrders` reply arrives before or after the reply to one sent later (the 2026-11-28 run
  sent no later one); whether a held reply lists the orders as they were when it was sent or
  when it was answered. `reqAutoOpenOrders`: see
  [`auto_open_orders` draws no reply](#auto_open_orders-draws-no-reply).

### `auto_open_orders` draws no reply

*Live 2026-11-25 10:09-10:11 UTC off-hours, paper TWS, server 223, client id 0, async client
with `IBAPI_RECORDING_DIR`.*

- `reqAutoOpenOrders(autoBind=true)` drew no frame at all in the next 5 to 6 s, with no open
  order on the account, and again with a resting EUR.USD limit of client 0 and one of another
  client. No `OpenOrder`, no `OrderStatus`, no `OpenOrderEnd`: the request has no reply and
  no end marker.
- A far EUR.USD limit placed by another API client while the request was live sent client 0
  nothing.
- `reqAllOpenOrders` on client 0 while the request was live drew `5 3 53` (the other client's
  order). The client fanned that reply out to the `auto_open_orders` stream as well, which
  yielded the order and its status and then ended at the `53`. `reqOpenOrders` on client 0
  (with its own resting order) did the same. So every `OpenOrderEnd` a client 0 connection
  sees ends some other request's reply, and the auto stream now ignores it
  (`ChannelMapping` for `RequestAutoOpenOrders` lists no `OpenOrderEnd`).
- At connect, TWS sent client 0 its resting order, its status and an `OpenOrderEnd` before
  `nextValidId`; a connection whose client had no open order got none of the three.
- **Not probed:** an order placed in the TWS window, the case `autoBind` exists for (no manual
  order was placed); `autoBind=false`.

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

*Live 2026-11-25 19:15 UTC, paper TWS, server 223; `time` with `last_n_days = 7`.*

- `time` from 1978-01-01 00:00 UTC to the present was accepted: the dates 1978-01-01, 1980, 2002,
  and 30, 60, 365 and 3,650 days back returned the same 317 executions as the 7-day window,
  which reaches back no further than 7 days. 1977-12-31 and earlier (1977-08-14, 1975,
  1970-01-02, 1970-01-01) drew 10314 "The date, time, or time-zone entered is invalid." A `time`
  one day ahead returned no executions and no error.
- A `time` one day back also returned the 317, although fills of 2026-11-24 around 16:30 UTC (the
  option exercises recorded in the exercise entries below) lay before that cutoff. A later run
  did not reproduce this; see [`Execution.time` rendering](#executiontime-rendering).

*Live 2026-12-29 18:59 and 19:05 UTC (Tuesday), paper TWS 10.54, server 228; two runs, 316
executions that day.*

- `last_n_days` 0 returned the 316 and the end marker in about 10 ms.
- Each of `last_n_days` 1 to 7 returned the same 316 and no end marker within 30 s. For 2 to 7,
  which reach back past today, no execution of an earlier day came. A request with `last_n_days` 0
  sent right after was answered as usual.
- `last_n_days` 2 with a `time` one day back drew 322 "Error processing request.", alone and two at
  once.
- That morning, in an earlier TWS session, a 7-day request ended and held executions of 2026-12-28.
- So a caller that sets `last_n_days` needs a time limit on the reply, and rows that came without
  an end marker may lack earlier days. `Subscription::collect_to_end_within` sets the limit; on
  `Error::Timeout` it discards the rows it read.
- **Not probed:** the cause; whether a TWS restart brings the earlier days back; `specific_dates`;
  IB Gateway.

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

### Executions: request id on replies and live fills

*Live 2026-11-23 23:56Z off-hours, paper TWS, server 223; EUR.USD BUY 20,000 MKT, then
`executions(ExecutionFilter::default())`; #1283.*

- The live `ExecutionData` frame carried request id -1; the same execution in the
  `executions` reply carried the request's id (`1500000000`). The request id alone tells a
  reply from a live fill.
- The reply carried a commission report for each execution, other clients' executions
  included. A commission report carries no request id or client id, so only the execution id
  links it to its execution.

*Live 2026-11-24 00:26Z–00:32Z off-hours, paper TWS, server 223; raw captures; EUR.USD BUY
20,000 MKT with `executions()` sent on the live execution (5 runs), before the fill (2 runs),
and every 10 ms across the fill (5 runs, 40 requests each); #1283.*

- TWS sends one commission report for the live fill and one more inside each reply that lists
  the fill, before that reply's end marker.
- In 5 runs a reply landed between the live execution and its commission report. Each time that
  reply listed the execution without a report, its end marker followed, and then the live
  report arrived on its own. The fill's reports matched the replies that listed it one for one
  (38 replies, 38 reports in one run): the live one stood in for the racing reply's.
- A reply sent before the fill does not list it, and the fill's live report follows as usual.
- So the first report after a live execution is the live one; ibapi sends only that one to
  `place_order` and `order_update_stream`.

*Live 2026-12-01 04:09Z–04:15Z off-hours, paper Gateway, server 226; #1407's branch; EUR.USD
BUY 20,000 MKT with `place_order` and `order_update_stream` held, then SELL 20,000 MKT to flatten.
One run with `executions()` 4 s after each fill; 20 runs with 40 `executions()` 10 ms apart, sent
0 to 300 ms after the BUY, 10 of them with raw captures.*

- The same split as on TWS 223: live `ExecutionData` with request id -1, reply rows with the
  request's id (`1500000000` up).
- In every run `place_order` and `order_update_stream` each got the live execution and one
  commission report, once per fill, and no reply row. Requests got every row of their reply.
- Two captured runs (and at least one uncaptured) hit the race: the first reply listed the fill
  without a report, its end marker followed, then the live report. Each later reply carried its
  own report before its end marker: 41 rows for the fill (1 live, 40 replies) and 40 reports.
- One uncaptured run had a reply list the fill 6 ms after the live execution, then one report
  130 ms later, before that reply's end marker. The live streams and the reply each got it
  once. Without a capture, whether TWS sent one report or two (live and reply) is unknown.
- **Not probed:** a captured live report inside a reply, before its end marker; a later
  corrected report, which would reach only `executions` requests.

### `optExerciseOrLapseType` is `-1` on an ordinary fill

*Live 2026-12-01 10:15 ET RTH, paper Gateway, server 226; #1175.*

- `executions` for the day: 25 leg and single-contract Execution frames (ES 16, NQ 2, F 2,
  QQQ 2, SPY stock 2, an SPY option buy 1), decoded with `protoc --decode_raw`. Every frame carried tag 21 as varint
  `18446744073709551615`, an `int32` -1. TWS sends -1; it does not omit the field.
  `Execution::option_exercise_type` reads it as `OptionExerciseType::None`.
- Exercises carry 1: [`exercise_options` replies](#exercise_options-replies).
- **Not probed:** a lapse, and an assignment.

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

*Live 2026-12-03 19:21Z (US hours), paper Gateway, server 226, setting Instrument timezone;
`executions()` and `completed_orders(ApiOnly::No)`, read-only; #1280.*

- `completed_orders()` renders `OrderState.completed_time` like `Execution.time`: 12 completed
  orders, 8 ES/NQ fills as `20261203 09:21:43 US/Central`, 4 cancelled EUR.USD orders as
  `20261203 12:40:19 US/Eastern` (the instrument zone, with the cancel time). The 8 executions
  of the same day read `20261203 09:02:43 US/Central`.
- **Not probed:** `completed_orders()` under UTC format (so whether its `completed_time` drops
  the `Z`, as in the table above, is unconfirmed), and TWS desktop.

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
  together with `specific_dates`; TWS as opposed to the Gateway (the 2026-11-30 TWS run
  below sent the UTC form only).

*Live 2026-11-30 12:51-12:53 UTC (Monday), paper TWS, server 223 (TWS started 12:05); `time` sent
as `yyyymmdd hh:mm:ss UTC`. `last_n_days` 7 without `time` returned 292 executions: 135 dated
2026-11-24, 127 dated 2026-11-25 and 30 dated 2026-11-30 (the default filter returned the 30 of
the day). Row times below are `Execution.time` converted to UTC from their zone names.*

| `time` (`last_n_days` 7)                                | Rows | Earliest row returned |
| ------------------------------------------------------- | ---- | --------------------- |
| now minus 1 day (2026-11-29 12:51Z), or minus 2 days    | 30   | all dated 2026-11-30  |
| now minus 6 days (2026-11-24 12:51Z)                    | 254  | 2026-11-24 15:49:53Z  |
| 2026-11-24 21:49:29Z (1 s after that day's last row)    | 157  | 2026-11-25 06:29:02Z  |
| 2026-11-25 12:51:27Z                                    | 69   | 2026-11-25 14:27:32Z  |
| 2026-11-25 19:13:53Z                                    | 30   | all dated 2026-11-30  |
| last 2026-11-30 row minus 1 s                           | 1    | that row              |
| last 2026-11-30 row plus 1 s                            | 0    |                       |
| first 2026-11-30 row plus 1 s                           | 29   |                       |
| now plus 1 day                                          | 0    |                       |

- TWS cut at the second: none of the 26 cutoff requests (13 cutoffs, each with `last_n_days` 7
  and 0; the table shows a subset) returned a row older than its cutoff. The cut matches a UTC
  reading of `time`; London and UTC coincide in November, so the run cannot tell that from a
  London wall clock.
- A cutoff never reached past the days `last_n_days` covers: with `last_n_days` 0 every cutoff on
  an earlier day returned the 30 rows of 2026-11-30, as the default filter does.
- A cutoff one day back returned 30 of the 292 rows. The 2026-11-25 TWS run in [Executions:
  `last_n_days` and `specific_dates`](#executions-last_n_days-and-specific_dates) recorded the
  same rows as the 7-day window for that cutoff; this run did not reproduce it, and the cause is
  not known.
- The first `reqExecutions` after the TWS start returned 232 rows and later requests 292, so the
  history was incomplete early in the session. Whether that affects the 2026-11-25 run was not
  tested.
- **Not probed:** a zone suffix, the dashed form and a date-only string on TWS. The client renders
  `time` as UTC only.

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
- **Again during US hours** (*live 2026-11-24 16:23 and 16:31 UTC, paper TWS, server 223;
  AAPL Nov 27 2026 calls, bought by one client and exercised by another*): the same frames and
  order. The 340 call (in the money, AAPL at 352): 10349, OpenOrder and OrderStatus
  `PreSubmitted`, 6 ms later ExecutionData BOT 100 AAPL at 340, OpenOrder and OrderStatus Filled
  with 100, then ExecutionData SLD 1 call at 0 and Filled with 1, all within 20 ms. The two
  execution ids share their first two fields and differ in the third (`.01.01` stock, `.02.01`
  option), like a combo's. No commission report for either, live or in `executions` 3 minutes
  later. An exercise of the out-of-the-money 380 call (AAPL at 351) went through the same way,
  buying 100 AAPL at 380.
- Lapse before the last trading day (paper TWS 223, on or before 2026-11-26; time not recorded):
  10349, OpenOrder and OrderStatus `Inactive`, 201 "Order
  rejected - reason:trade date must match last trade date of the contract", then 322
  "Error processing request.Exercise/Lapse failed due to server rejection." on the same id.
- Futures option (ES Dec 2026 6800 put, held; paper TWS 223, on or before 2026-11-26; time not
  recorded): 10349, `Inactive`, 201 "Order rejected -
  reason:Real time exercise of FOP is not available. Please send TMS ticket to request this
  exercise.", then 322. The position was unchanged.
- **IB Gateway** (*live 2026-12-01 10:02-10:11 ET RTH, paper Gateway, server 226; #1210;
  SPY 20261204 704 call, 2 held, `cargo run --example async_options_exercise`, then the sync
  example*): 10349, OpenOrder (BUY LMT 0, quantity 1), OrderStatus `PreSubmitted`, then nothing
  else, waiting 140 s (async) and 7 min (sync). No execution; the option position stayed at 2. A
  new connection's `all_open_orders` did not list the exercise, and the next connect drew 2133
  "Warning: 1 order(s) were excluded because they represent option exercise instructions". The
  exercise was still pending at the gateway, not lost. Unlike the paper TWS 223 runs above,
  paper Gateway does not exercise in real time.
  - **Cancel** (*13:55 ET RTH, same gateway*): both exercises were still `PreSubmitted`,
    unexercised, 3 h 45 min after they were sent. For each, `cancel_order(id)` from a new
    connection with the placing client id (100) drew OrderStatus `Cancelled` (filled 0, remaining 1), then 202 "Order Canceled - reason:". A
    second cancel of the same id drew 10148 "cannot be cancelled, state: Cancelled." The option
    position stayed at 2 until a separate sell closed it. So an exercise that `all_open_orders`
    leaves out can still be cancelled by its id.
  - **Not probed:** when (or whether) the pending exercise runs: at the close, overnight, or
    never; a cancel from another client id.
- **Not probed:** a lapse on the last trading day, assignment, automatic exercise at expiry,
  and equity-option puts.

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
- Plain orders did not repeat: on paper Gateway 226 (2026-11-30), a new connection's
  `nextValidId` was past every id the earlier one used; see [Refused modifies from a new
  connection](#refused-modifies-from-a-new-connection).
- **Not probed:** whether it depends on the client id, and whether TWS rejects the reused id
  later.

### Orders TWS names in 1104

*Live 2026-11-25 (US pre-market), 2026-11-26 (US Thanksgiving holiday, FX open) and 2026-11-28
(weekend), paper TWS, server 223; internet cut for 15 s, 2 min, 5 min, 20 min (Wi-Fi) and 2 min
(router uplink); AAPL BUY 1 LMT 1.00; #1300, #1315.*

- With the 1100, TWS sent 1104 with request id -1, listing the orders it had not created, and a
  second 1104 1 s later naming the order placed since. Run of 2026-11-26, 20 minutes:

  ```text
  12:00:53.861 status order 55 ApiPending filled 0 remaining 1
  12:01:12.622 NOTICE code=1104 req=None msg="Pending to create 1 orders: 55"
  12:01:13.627 NOTICE code=1104 req=None msg="Pending to create 2 orders: 55, 57"
  12:01:14.621 NOTICE code=200 req=Some(57) msg="No security definition has been found for the request"
  12:27:13.069 [10147] OrderId 55 that needs to be cancelled is not found.
  ```

- An order placed after the cut and before the 1100 (55, 60, 71000009) was never created, also
  after the 1102: no status after ApiPending, no error, absent from every open-orders reply (25
  in the 20-minute run), and a cancel at the end drew 10147. 5 of 5 runs.
- EUR.USD orders placed at that point were created instead (*live 2026-12-04 to 2026-12-29, paper
  TWS, server 223 and 228; Wi-Fi cuts of 2, 6 and 20 minutes; EUR.USD BUY 20000 LMT GTC away from
  the market, FX open*). In 23 of 23 cuts, TWS answered `PendingSubmit` with a perm id to an order
  sent within 1 s of the cut, did not name it in a 1104, and reported it `Submitted` before the
  1102. So an order placed before the 1100 can be lost or worked. These runs differ from the AAPL
  runs in instrument, market hours, time in force, date and server, and which of those decides is
  not known.
- An order placed 1.0 s after the 1100 (57, 62) was named in the second 1104, then rejected
  with 200 on its order id, 1.0 s and 21.0 s after it was placed (2026-11-26, US holiday).
- 2026-11-28 (weekend, 5-minute cut): orders placed 1 s and 30 s after the 1100 (71000010,
  71000011) were each named at once in a 1104, and TWS created both at the restore: `openOrder`
  and status PreSubmitted with permanent ids, and notice 399 (the closed-market warning), about
  1.5 s before the 1102. So an order named after the 1100 was rejected with 200 in one run and
  created at the restore in another.
- In that run the 1104 for 71000010 did not repeat 71000009, and the next one named 71000011 and
  71000010. No 1104 came after the 1102:

  ```text
  22:32:10.701 [notice/client] code=1104 req=- "Pending to create 1 orders: 71000009" pending_ids=[71000009]
  22:32:11.706 [notice/client] code=1104 req=- "Pending to create 1 orders: 71000010" pending_ids=[71000010]
  22:32:40.708 [notice/client] code=1104 req=- "Pending to create 2 orders: 71000011, 71000010" pending_ids=[71000011, 71000010]
  22:37:06.568 [updates/client] openOrder order 71000011 PreSubmitted perm=177518169 client=9870
  22:37:06.621 [updates/client] openOrder order 71000010 PreSubmitted perm=177518170 client=9870
  22:37:08.130 [notice/client] code=1102 req=- "Connectivity between IBKR and Trader Workstation has been restored - data maintained. All data farms are connected: cashfarm; usopt; usfarm; cashhmds; ushmds; secdefnj."
  22:39:08.137 [updates/client] notice code=10147 req=71000009 "OrderId 71000009 that needs to be cancelled is not found."
  ```

- In the EUR.USD cuts above, 20 orders placed after the 1100 were each named in a 1104. TWS created
  15 at the restore. The other 5 got no open-order frame in the 1.8 to 3.9 minutes between the 1102
  and the probe's cancel, so an outage that ends in 1102 can leave a named order uncreated. In the
  three of those with a frame capture, `reqOpenOrders` answered a status-only `ApiPending` (perm id
  0) after the 1102, and the cancel drew `ApiCancelled` (the 2026-12-29 run, server 228):

  ```text
  06:14:23.169 placeOrder 931000047
  06:14:23.172 code=1104 "Pending to create 1 orders: 931000047"
  06:15:50.393 code=1102
  06:15:50.398 orderStatus 931000047 ApiPending permId=0   (8 rows, the last at 06:19:10.991)
  06:19:41.060 cancelOrder 931000047
  06:19:41.161 orderStatus 931000047 ApiCancelled permId=0
  ```

- A cancel sent while the link was lost, for an order named in 1104, drew `ApiCancelled` (perm id
  0) within 0.3 s. After the 1102 no list held the order, and a second cancel drew 10147. 4 of 4
  orders (*live 2026-12-29 05:18-05:23 UTC, paper TWS, server 228; EUR.USD*).
- A refusal can still arrive while the link is lost: an unknown `algo_strategy` drew 439 on the
  order's id in 5 of 5 sends (same run).
- The ids follow `": "` and are separated by `", "`, in English message text; the frame carries
  them nowhere else.
- `Notice::pending_order_ids` reads the ids from that text. The client delivers the 1104 to
  each named order's `place_order` subscription and status streams and once to
  `order_update_stream`, as a notice that ends none of them; `wait_for_fill` returns
  `OrderOutcome::PendingCreation`. It fails no in-flight request (#1322).
- The 10147 is the probe's own cancel at the end, not part of the loss. TWS pushes nothing else
  for a never-created order, so a caller learns of it from the 1104, or from a status-only
  `ApiPending` in a later list. A named order can still be created at the restore, so a 1104
  alone does not say the order will never exist.
- Held orders (`transmit` false) during a cut: [Held orders: listings, cancel sequence, other
  clients, release](#held-orders-listings-cancel-sequence-other-clients-release).
- **Not probed:** a 1104 without a 1100; an outage that ends in 1101; which outcome an order
  named after the 1100 gets, and why; TWS set to another language; IB Gateway; live
  accounts; several API clients during one outage, i.e. whether a client's 1104 lists only its
  own orders (order ids are per client id, so another client's id would reach a same-numbered
  local order).

### Order and execution lists during an internet cut

*Live 2026-11-30 (Monday, US regular hours), paper TWS, server 223; internet cuts of 19.1 s to
1503.1 s, runs A to F of [Internet cut](protocol.md#internet-cut-restore-notices-and-which-streams-resume);
a resting AAPL BUY 1 LMT 1.00 order placed before the cut, none placed during it; #1300.*

- **Open orders, executions, contract details**: a request sent after the 1100 was held until the
  farms returned, then answered with its end marker. Open orders and executions came 101.9 and
  101.7 s (C), 351.3 and 351.0 s (D), and 1174.1 and 1173.8 s (F) after send, 7.0 s (C, D) and
  30.1 s (F) before the 1102. Contract details came 109.3 s (C), 358.6 s (D), and 1204.1 s (F)
  after send, 0.2 to 0.3 s after the 1102. In B, whose 1100 lasted 6.7 s, the answers took 2.4 s
  (executions), 2.7 s (open orders), and 5.8 s (contract details, 0.2 s after the 1102). In E,
  none of the three ended in 1573.1 s.
- *Live 2026-12-04, paper TWS, server 223:* several listings held at once get one end marker,
  not one each. In three cuts the client sent 6, 6, and 4 `reqOpenOrders` or `reqAllOpenOrders`
  requests after the 1100 on an intact API socket, and the socket received no `OpenOrderEnd`
  during the cuts. At each restore one `OpenOrderEnd` followed the first new listing request,
  before the 1102, so the client's count of unanswered listings stayed at 6, 6, and 4. This fits
  the bullet above, where a single held listing was answered at the farms' return: in both, TWS
  sent one end marker at the restore. The end marker carries no request ID, so the capture leaves
  open which request it answered, and whether a listing in flight when the 1100 arrives is ever
  answered. Run labels, cut durations and the issue are not recorded for these cuts (#1576).
- **Completed orders**: every request sent between the 1100 and the first farm OK returned 0 rows in 0.0 to 0.8 s (B, C,
  D, E, F; E 26 requests over 24 min), except one in B: sent 0.2 s before the 1102, it took 4.4 s
  and returned 0 rows as well. Before the 1100 the same request returned 780 (B), 783 (D), 784
  (E), and 785 (F) rows. The request sent at the first farm OK after the cut returned 779 (C),
  781 (D), and 782 (F) rows, 4.8 to 27.6 s before the 1102. In C the pre-1100 reply held 2 rows
  (one the client's own filled order), and the 779 rows after the farms returned held none of the
  client's. In A, with no 1100, all 4 requests returned 0 rows, the first 5.2 s into the cut and
  the last sent 31.4 s after the internet returned. The C and A results are unexplained.
- **Order status**: the resting order showed `Submitted` in every open-order reply and never
  changed status in any run. No 1104, 202, or other order notice came, until the probe's
  own cancel at the end.
- **Fill before the cut**: in C a market buy filled 0.8 s before the cut. All 4 `executions`
  replies (5.1 s into the cut, held 101.7 s, at the first farm OK, 30 s after it) listed
  that 1 execution and 1 commission report: no duplicate and no new fill.
- Related: [positions](accounts.md#a-positions-request-during-an-internet-outage-gets-2151-then-nothing)
  draw 2151 instead of being held.
- Earlier runs (*live 2026-11-25, US pre-market, and 2026-11-26, US Thanksgiving holiday with FX
  open; paper TWS, server 223; AAPL BUY 1 LMT 1.00 resting PreSubmitted; Wi-Fi off for 15 s,
  2 min, 6 min and 20 min, router uplink unplugged for 2 min; #1315*): the resting order stayed
  PreSubmitted. At the 6-minute restore TWS re-sent `openOrder` and `orderStatus` for every open
  order 2 s before the 1102, unrequested.
- Earlier runs, 2026-11-25: `reqOpenOrders` sent 65 s in (after the 1100) was answered 82.6 s
  later; before TWS noticed the outage it was answered at once. Earlier runs, 2026-11-26: sent
  1 s after the 1100, it was held 1196.9 s and 103.2 s; contract details sent then were answered
  0.1 s after the 1102.
- **Not probed** (in the 2026-11-30 runs): an order placed or cancelled during a cut (no 1104
  came because none was placed; earlier runs that placed orders are in [Orders TWS names in
  1104](#orders-tws-names-in-1104)); a fill during a cut; the time a cancel took effect when
  sent into the cut (E: the cancel at the end drew no reply within 10 s, and 0 open orders
  remained after the run); a 1101.

### Orders across a TWS restart

*Live 2026-11-29 07:04-07:07 UTC (Sunday, markets closed), paper TWS, server 223; automatic
restart at 07:07:00 UTC; AAPL BUY 1 LMT 1.00; #1315.*

- Before the restart, client 9873 held order 71000037 (`transmit` false) and one resting order,
  71000038 (`transmit` true, PreSubmitted, permanent id 779390452). TWS closed the socket and
  refused the port for 12 s; client 9873 connected again at 07:07:16.395 with the same client id,
  and its farms were back by 07:07:21.410:

  ```text
  07:04:42.193 [order] place order 71000037: AAPL Buy 1 LMT Some(1.0) transmit=false
  07:04:44.364 [order] order 71000038 place reply: openOrder status PreSubmitted perm=779390452 transmit=true
  07:07:00.750 [step] socket dropped at 07:07:00.750; reconnecting with a fresh client
  07:07:16.395 [tws] client 9873 connected to 127.0.0.1:7497, server version 223, paper account verified
  ```

- The resting order survived with the same order id and permanent id, still PreSubmitted, in the
  open-orders and all-open-orders replies, and a cancel afterwards ended it:

  ```text
  07:07:21.866 [list] Open: 1 rows in 469 ms; probe order client 9873 id 71000038 perm 779390452 PreSubmitted
  07:07:21.873 [list] AllOpen: 4 rows in 7 ms; probe order client 9873 id 71000038 perm 779390452 PreSubmitted
  07:07:22.223 [order] order 71000038 cancel reply: status Cancelled filled=0 remaining=1 perm=779390452
  ```

- The held order did not survive: its cancel drew 10147 (capture in [Held orders: listings, cancel
  sequence, other clients, release](#held-orders-listings-cancel-sequence-other-clients-release)). A
  held order is in no list either way, so the lists do not tell a lost held order from a live one;
  the cancel reply does.
- This restart showed no paper disclaimer dialog. Resting orders also survived the two restarts
  of 2026-11-26, where TWS re-sent the open orders unrequested after the reconnect; see
  [TWS restart and reconnect](protocol.md#tws-restart-and-reconnect).
- **Not probed:** a held order across a restart that waits at the paper disclaimer or needs a
  login; a restart on IB Gateway; whether re-sending the held order's id after the restart is
  accepted as a new order.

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
- Settled, for the client as it was then, that `all_open_orders()` could leave its order-id
  counter below the floor TWS enforces for duplicates; `next_valid_order_id()` returns the
  raised value. The client now raises its counter past each other client's open order it
  receives (#1266); the two bullets above describe the client before that.
- Re-run against the #1266 branch (paper TWS, server 223, before 2026-11-23 22:00Z): after
  `all_open_orders()` listed another client's order 500001, the builder's `submit()` took id
  500002 and TWS accepted it (PreSubmitted).
- **Not probed:** whether `reqCompletedOrders` or `reqExecutions` raise the id within the same
  session (no `reqIds` between the listing and the disconnect); `reqOpenOrders` with rows to
  list (it listed nothing in both runs, so it had nothing to raise the id above); whether TWS
  sends a `nextValidId` frame after the listing; `reqCompletedOrders(apiOnly=true)`; client
  id 0; the Gateway; whether another client's `OpenOrder` that TWS sends unrequested (to a
  master client id) raises this client's id, though the client raises its counter on those
  too.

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
- Gateway 226 drew the same 103 from a new connection; see [Refused modifies from a new
  connection](#refused-modifies-from-a-new-connection).
- **Not probed:** client id 0, which can see other clients' orders.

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

### Manual order time and manual cancel time

*Live 2026-12-02 01:48 ET (overnight), paper Gateway, server 226; #1447.*

- **Order, `manualOrderTime`:** AAPL BUY 1 LMT $1, sent with `20261202-06:47:07` (IB's documented
  UTC form) and with `20261202 06:47:07 UTC`. Both were accepted (PreSubmitted, then the usual
  399 "will not be placed at the exchange until" warning). `notatime` drew 10300 "Manual Order
  Time: The date, time, or time-zone entered is invalid" and no order. The 10300 text names
  `yyyymmdd hh:mm:ss xx/xxxx` (zone optional) and `yyyymmdd-hh:mm:ss` in UTC.
- **The open-order echo has `manualOrderTime` empty** for both accepted forms.
- **Cancel, `manualOrderCancelTime`:** each form above cancelled a PreSubmitted AAPL order
  (OrderStatus Cancelled + 202). `notatime` drew 10301 "Manual Order Cancel Time: ... invalid"
  with the order left working; a plain cancel then cancelled it.
- The client sends `yyyymmdd hh:mm:ss UTC` for both, and for `ExerciseOptionsBuilder::manual_order_time`.
- **Not probed:** exercise requests (`ExerciseOptionsRequest.manualOrderTime`; needs an option
  position), whether TWS records or acts on either time, a time in the future or far past,
  futures, and live (non-paper) accounts.

### `good_till_date`, `good_after_time` and time-condition formats

*Live 2026-12-02 09:55 ET (US RTH), paper Gateway, server 226; #1453. AAPL `SMART` BUY 1 LMT $1,
one order per form, cancelled after 5 s. Times named 2026-12-03 19:00 UTC (14:00 US/Eastern).*

| Sent | `good_till_date` (GTD) | `good_after_time` | `TimeCondition.time` |
|---|---|---|---|
| `20261203 19:00:00 UTC` | accepted | accepted | accepted |
| `20261203-19:00:00` | accepted | accepted | accepted |
| `20261203 14:00:00 US/Eastern` | accepted | accepted | accepted |
| `20261203 19:00:00` (no zone) | accepted + 2174 | accepted | accepted |
| `20261203` (date only) | accepted | 337 | 10314 |
| `20261203 19:00:00 GMT` | 343 | 337 | 10314 |
| `20261203 19:00:00 Etc/UTC` | 343 | 337 | 10314 |
| `20261203-19:00:00 UTC` | 343 | 337 | 10314 |
| `20261203 19:00 UTC` (no seconds) | 343 | 337 | 10314 |

- 343 "End Time", 337 "Start Time" and 10314 "Time" all read "The date, time, or time-zone
  entered is invalid", and no order is created. They give the same format help as 10300.
- **The echo is zoned text.** Every accepted UTC or dash form came back as
  `20261203 14:00:00 US/Eastern` in all three fields: the same instant, rendered as US/Eastern,
  AAPL's zone. Whether that is the instrument's zone or the operator's, and whether
  `send_instrument_timezone` (`instrument` here; the proto scopes it to historical data) governs
  it, is not settled. The date-only GTD echoed `20261203`.
- **A zone-less time is read as US/Eastern, not UTC.** It echoed `20261203 19:00:00 US/Eastern`,
  five hours later than the UTC forms. Only the GTD drew 2174 ("date-time attributes without
  explicit time zone ... Implied time zone functionality will be removed"). It was the first
  zone-less order on the connection; the zone-less GAT and time condition after it drew none, so
  the 2174 is either once per connection or GTD-only. The run doesn't separate the two.
- So `yyyymmdd hh:mm:ss UTC`, the form the client already sends for manual order times, works
  for all three fields. Read back, each time-bearing field is zoned text that can't be parsed
  without resolving a zone.
- **Not probed:** a non-US instrument (whether a zone-less time follows the instrument or the
  operator zone); `send_instrument_timezone` set to `operator` or `utc`; whether the 2174 repeats
  on a new connection; times in the past; futures.

### `good_till_date` with DAY, GTC, and GTD

*Live 2026-12-30 17:58–17:59 ET (off-hours), paper Gateway, server 228; #1641.
AAPL SMART BUY 1 LMT, full-order what-if, `duration` unset.*

| Time in force | Without `good_till_date` | With `20270106 20:00:00 UTC` |
|---|---|---|
| DAY | `OpenOrder` with margin | 321: “GoodTilDate field is only valid with time-in-force of GTD” |
| GTC | `OpenOrder` with margin | 321: same message |
| GTD | 391: “End Time: The date, time, or time-zone entered is invalid.” | `OpenOrder` with margin; date echoed as `20270106 15:00:00 US/Eastern` |

- For these requests, removing the date from DAY or GTC changes a rejection into an accepted
  what-if. The gateway does not silently ignore the extra date.
- **Not probed:** transmitted orders, other time-in-force values, GTD with `duration` set,
  other instruments, or other server versions.

### `clearing_intent` is ignored on a paper order

*Live 2026-12-02 09:56 ET (US RTH), paper Gateway, server 226; #1453. AAPL `SMART` BUY 1 LMT $1,
cancelled after 5 s.*

- `IB`, `Away`, `PTA`, `Bogus` and `ib` were all accepted (PreSubmitted, then Submitted). No
  notice came back, and every open-order echo carried `clearing_intent` `IB`.
- The proto comment says "Valid values are: IB"; the C# `Order.ClearingIntent` doc lists `IB`,
  `Away` and `PTA`. TWS doesn't validate the field here, so this run can't confirm or bound either
  vocabulary.
  The [delta-neutral hedge fields](#delta-neutral-hedge-fields-echo) entry has `Away` coming back
  empty on the hedge.
- **Not probed:** an account set up for away clearing; `hedge_type` values other than those in
  the delta-neutral entries.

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
- **Not probed:** whether a VOL order is kept during market hours (paper TWS kept it on 2026-11-30:
  [VOL order with a delta-neutral hedge order type](#vol-order-with-a-delta-neutral-hedge-order-type); the echo of a set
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
  order during market hours on the Gateway (paper TWS: [VOL order with a delta-neutral hedge order type](#vol-order-with-a-delta-neutral-hedge-order-type)); `delta_neutral_aux_price` with a hedge type that takes one (`REL`);
  TWS as opposed to the Gateway.

### VOL order with a delta-neutral hedge order type

*Live 2026-11-30 14:30-14:47 UTC (Monday; US regular hours), paper TWS, server 223; raw captures.
SPY 2026-12-18 731 call (conid 927883148), BUY 1 as VOL, annual volatility, reference price
`AverageOfNBBO`, `delta_neutral_con_id` 756733 (SPY). Variants at 5 % rested; one run at 21 % and
one at 60 % used a marketable price.*

| Variant (VOL BUY 1, 5 % annual)                                | Reply                                                                                                                                                                                   |
| -------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| hedge `MKT`, con id 756733                                     | accepted; hedge child and parent frames below                                                                                                                                           |
| hedge `MKT`, no con id sent                                    | accepted the same way; the parent echo read `delta_neutral_con_id` 756733, the underlying                                                                                               |
| hedge `LMT`, no aux price                                      | accepted; the child is Sell 100 SPY LMT 1.0                                                                                                                                             |
| no hedge type                                                  | parent only: `PreSubmitted` open-order and status frames                                                                                                                                |
| hedge `LMT` with aux price 1.0; hedge `MKT` with aux price 1.0 | 321 "Error validating request.-'v' : cause - Delta hedge order type requires that no delta hedge aux price be specified." 2 ms after the place, no order; a cancel drew 10147 (3 cases) |

```text
hedge MKT, con id   +873 O S -2 PreSubmitted (Sell 100 SPY MKT, why_held "child", parent 1, hedge_type "D",
                         ref "Hedge Delta for <parent perm id>")  +891 the same again
                    +908 O S 1 PreSubmitted (VOL, limit 4.93 computed by TWS, hedge MKT, con id 756733)
cancel of parent    S 1 Cancelled  202 (id 1)  S -2 Cancelled  202 (id -2)
```

- **Hedge child**: it exists from the placement. Its order id is negative (-2, -3, ...), its client
  id is the parent's, its status carries the parent's order id, `why_held` "child", and `hedge_type`
  "D". Another client's `reqAllOpenOrders` listed both the child and the parent. The child's first
  frames (two or three open-order and status pairs) came before the parent's. A cancel of the parent
  cancelled the child: its `Cancelled` and 202 came 6 ms after the parent's `Cancelled`.
- **Fill** (21 %, TWS-computed limit 15.16): the child's two `PreSubmitted` pairs (Sell 100) came
  282 ms before the parent's. The parent drew `PreSubmitted`, then execution Bought 1 option @ 14.69
  (6 ms after the echo), then `Filled` twice and a commission report. 90 ms after the option fill,
  the child changed to Sell 54 (three `PreSubmitted` pairs, remaining 54). Then execution Sold 40
  SPY @ 732.5 (ARCA), Sold 14 SPY @ 732.5 (BATS), `Filled` three times, and commission reports. A
  cancel of the filled parent drew 10148.
- **Marketable price** (60 %): TWS cancelled the parent itself. The child's `PreSubmitted` pairs
  came first, then the parent drew `PendingCancel` twice (+148 ms and +783 ms after the child's
  first frame), `Cancelled`, and 202 "Order Canceled - reason:We cannot accept an order at a limit
  price at or more aggressive than 15.22. Please submit your order using a limit price that is
  closer to the current market price of 14.42. ...". The child drew `Cancelled` and 202 with an
  empty reason 5 ms later. A cancel of the parent 11 s later drew 10147.
- **Not probed:** hedge types other than `MKT` and `LMT`; a parent of more than one lot; whether the
  child's re-sized quantity (54) follows a delta computed at the fill.

### Short-sale slot and designated location

*Live 2026-12-01 19:34 ET (Tuesday, off-hours), paper Gateway, server 226; #1376. Real
placements, cancelled after 5 s. Order: AAPL LMT 1 @ 1000. Combo: QQQ (320227571) Buy 1, SPY
(756733) Sell 1, `NonGuaranteed`, BUY 1 LMT -1000, slot on the SPY leg. Each run five ways:
slot `Broker`; `ThirdParty` with location `XYZ`; `ThirdParty` with no location; `Broker` with
`XYZ`; `None` with `XYZ`.*

- **Order, `Action::Sell`:** all five accepted (`PreSubmitted`, 399 "will not be placed until
  09:30"). Every echo had slot `0` and no location. TWS clears both rather than rejecting them,
  as it does for a hedge slot sent without the short-sale flag
  ([Delta-neutral hedge fields echo](#delta-neutral-hedge-fields-echo)).
- **Order, `Action::SellShort`:** 321 "Invalid side field was entered" on all five, and with no
  slot either. On this account the side is what TWS rejects, so these runs say nothing about the
  slot.
- **Combo leg, `LegAction::Sell`:** slot `Broker` or `ThirdParty`, with or without a location →
  321 "The combo details for leg '1' are invalid. ... m_code=346 m_msg=Not an institutional
  account, or an away clearing order". `ThirdParty` with no location draws the same text, not a
  separate error. Slot `None` with location `XYZ` → accepted, and the echo's legs had slot `0`
  and no location.
- **Combo leg, `LegAction::SellShort`:** the same 346 on all five, and with no slot or location.
- Like the hedge, TWS never echoed a location on this account, so the location was never seen
  without `ThirdParty`.
- **Not probed:** an institutional or away-clearing account, so neither a slot nor a location
  was ever accepted on an order or a leg. Untested there: whether TWS keeps a location sent
  with `Broker` or `None`, and whether it rejects `ThirdParty` with no location. Also untested:
  TWS as opposed to the Gateway, and a what-if with a slot or location. A what-if of the side
  alone is in [`SSHORT` and `SLONG` on a paper account](#sshort-and-slong-on-a-paper-account).

### `SSHORT` and `SLONG` on a paper account

*Live 2026-12-08 08:27 ET (Tuesday, pre-market), paper Gateway, server 226; #1586. Every order
1 AAPL, `Day`, priced so it could not fill: sell LMT 1000 or 1100, buy LMT 1, buy STP 1100, sell
STP 1. Brackets sent parent and first child with `transmit` off, last child with it on.*

- **Alone:** `Action::SellShort` and `Action::SellLong` LMT 1000 each drew 321 "Invalid side
  field was entered", placed and as a what-if. The same order as `Action::Sell` was accepted as a
  what-if (`PreSubmitted`).
- **`SellShort` parent, `Buy` children** (what `bracket_order` builds since #1586): 321 on the
  parent, then 135 "Can't find order with id = 9" on each child, 9 being the parent's id.
- **`SellShort` parent, `SellLong` children:** 321 on all three.
- **`Sell` parent, `SellLong` children:** 321 on each child. The parent drew no status; a cancel
  then drew `Cancelled` with 202 "Order Canceled - reason:Order was discarded.", then 161 "Cancel
  attempted when order is not in a cancellable state."
- **`Sell` parent, `Buy` children** (control): all three `PreSubmitted`.
- A cancel of each order refused with 321 or 135 drew 10147 "OrderId N that needs to be cancelled
  is not found". `all_open_orders` listed nothing after the runs.
- On this account TWS rejects the side itself, so these runs do not show what it does with a
  short-sale bracket.
- **Not probed:** an institutional account, where `SSHORT` or `SLONG` is accepted: whether TWS
  takes a `SellLong` child of a `SellShort` parent there. A `SellLong` parent,
  `attach_adjustable_stop`, a regular session, and TWS as opposed to the Gateway.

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
("not found"), so TWS created no order for these four codes. A code before any order frame does
not by itself mean that: some codes in the 2026-11-30 run below left an order TWS then cancelled.

| Code | Order | Message |
| ---- | ----- | ------- |
| 110 | AAPL BUY 1 LMT 1.001; EUR.USD BUY 20000 LMT 0.900001 | "The price does not conform to the minimum price variation for this contract." |
| 103 | an id re-sent after a 110 for it; an id below the highest this client had used; a negative id ([Negative order ids](#negative-order-ids), Gateway) | "Duplicate order id: 1" |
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

*Live 2026-11-30 14:13-14:33 UTC (Monday; CME and LSE open, US stocks pre-market until 14:30), paper
TWS, server 223; raw captures. Two batteries of 38 new orders in all, before and after the US open,
each order sent alone, watched 6 s, and then cancelled.*

Each code below answered a new order's `placeOrder` with no open-order and no status frame. The
notice carried the order id as its request id. 321, 387 and 392 are inside the 200-399 band; they
are listed here because they answered the same way.

| Code  | Order                                              | First frame (ms) | Message                                                                                                                      | Reply to a cancel 6 s later  |
| ----- | -------------------------------------------------- | ---------------- | ---------------------------------------------------------------------------------------------------------------------------- | ---------------------------- |
| 110   | AAPL BUY 1 LMT -1                                  | 80               | "The price does not conform to the minimum price variation for this contract."                                               | 10147                        |
| 117   | AAPL BUY 1 LMT 1, block order                      | 84               | "The block order size must be at least 50."                                                                                  | `Cancelled`, 202, 161        |
| 135   | AAPL BUY 1 LMT 1, parent id 999999                 | 4                | "Can't find order with id = 999999"                                                                                          | 10147                        |
| 321   | BAG AAPL+MSFT ratio 1:0; BAG with a leg of conid 0 | 3; 2             | "Error validating request.-'v' : cause - The combo details for leg '1' are invalid. -  conid, ratio, side: ..."              | 10147                        |
| 387   | MES BUY 1 MOC                                      | 9                | "Unsupported order type for this exchange and security type."                                                                | `Cancelled`, 202, 161        |
| 392   | expired ES Sep 2026 future, BUY 1 LMT 1            | 6                | "Invalid Order: contract expired"                                                                                            | `Cancelled`, 202, 161        |
| 10043 | BAG AAPL+MSFT ratio 1:1 and 1:1000000              | 397; 321         | "Missing or invalid NonGuaranteed value. REL+MKT, LMT+MKT, and REL+LMT order of two legs can only be set as non-guaranteed." | `ApiPending`, `ApiCancelled` |
| 10257 | MES BUY 1 LMT, all-or-none                         | 7                | "The 'All or None' order attribute may not be specified for this order."                                                     | `Cancelled`, 202, 161        |
| 10289 | BTC PAXOS BUY 0.01 MKT                             | 4                | "You must set Cash Quantity for this order"                                                                                  | 10147                        |
| 10345 | SPX index BUY 1 LMT 1                              | 81               | "You cannot trade a Index."                                                                                                  | 10147                        |

- 12 of the 38 orders drew one of these 10 codes. No open-order or status frame came before any of
  the 12 notices. A 201 always followed `Inactive` frames ([Order rejected with
  201](#order-rejected-with-201-events-and-listings)).
- The cancel reply split three ways. 110, 135, 321, 10289, and 10345 drew 10147. 117, 387, 392, and
  10257 drew `Cancelled`, then 202 "Order Canceled - reason:Order was discarded.", then 161 "Cancel
  attempted when order is not in a cancellable state.  Order permId =..." (4 of 4), as after [461
  and 10311](#orders-tws-discards-461-and-10311). 10043 drew `ApiPending` in the open-order poll and
  `ApiCancelled` on the cancel, in both cases.
- After 135 for parent id 999999, the next order id the library used was 1,000,000.
- **Not probed:** these codes on IB Gateway or a live account.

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

- A working cash-quantity order also refuses a new price or time in force with 10241 (*live
  2026-12-28 13:28 UTC, paper TWS, server 228; EUR.USD BUY LMT DAY, `cash_qty` 12000,
  Submitted*). A changed limit price and DAY -> GTC each drew it, both with `total_quantity` unset
  and with the 13485.29 TWS had echoed. The order stayed Submitted with its earlier price and time
  in force.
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
- **Not probed:** live accounts. IB Gateway is in the 2026-11-30 18:54 and 2026-12-01 05:42 runs
  below. Modifies during US RTH and of a partly filled order are in the 14:31 and 15:13 runs below;
  an accepted modify of a locate-held order is in [Short
  sales](#short-sales-locate-hold-and-not-available-for-short-sale).

*Live 2026-11-30 12:27-12:53 UTC (Monday; CME open, US stocks pre-market), paper TWS, server 223;
AAPL BUY 1 LMT 1.00 (`PreSubmitted`) and a resting MES limit (`Submitted`), each working 3 s,
then modified with an off-tick price (three times), 10,000,000 AAPL or 20,000 MES, or a
fractional size.*

- 18 refused modifies on the two orders: none drew `Inactive`. Each order stayed working with its
  old terms in `open_orders` and `all_open_orders`.
- TWS echoed the order first (open-order and status frames, same state, old terms) and sent the
  201 0.0 to 5.7 ms after the first echo frame (16 refusals: AAPL 0.0 to 5.7 ms, MES 0.1 to
  2.8 ms). After the 201 more frames of the same state followed (AAPL one status frame, MES two
open-order and status pairs):

  ```text
  AAPL price 1.001  +107 O S PreSubmitted  +109 O S PreSubmitted  +112 201 "Invalid Price"  +113 S PreSubmitted
  MES               +95.4 O S Submitted (old price 7042.75)  +95.6 201  then O S, O S
  ```

- A fractional modify drew 10242 on AAPL and 10318 "This order doesn't support fractional quantity
  trading" on MES, both under request id **0**.
- A fractional new order drew 10243 "Fractional-sized order cannot be placed via API" (AAPL 0.5 and
  1.5, +80 ms) or 10318 (MES, +3 ms) under its own order id, also while a refused modify was
  pending. So id 0 came with modifies only; 355 or 10242 under id 0 for a new order was not
  produced.
- **Not probed:** a partly filled order. Two attempts made none: BUY 2 MES at market filled in one
  execution of 2, and a resting BUY 2 MES limit was not hit in 90 s. The 14:31 run below made one.

*Live 2026-11-30 14:31-14:32 UTC (Monday; US regular hours), paper TWS, server 223; raw capture. BUY
20,000 BAC LMT 49.1 and BUY 100,000 F LMT, each at the ask, filled in pieces of 100 to 700 shares
over several seconds (BAC 4,822 and F 14,986 shares filled at 5 s). Four modifies, a cancel, and a
second cancel for each order.*

| Modify sent                                  | Reply (BAC; F alike unless noted)                                                                                                       |
| -------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------- |
| limit 49.101 (off tick)                      | `Submitted` echo with the old terms (filled 4,822) at +84 ms, 201 "Order rejected - reason:Invalid Price" at +88 ms, `Submitted` again  |
| size below the filled quantity (BAC 4821)    | 355 "Order size does not conform to market rule." under order id **0**, 1 ms after the modify; no echo; the order kept filling          |
| size 100,000,000                             | `Submitted` echo at +162 ms, 201 "... EQUITY WITH LOAN VALUE ... MUST EXCEED THE INITIAL MARGIN ..." at +171 ms, `Submitted` at +172 ms |
| size equal to the filled quantity (BAC 4822) | BAC: 104 "Cannot modify a filled order." (the order had filled by then); F: 355                                                         |

- Every status after a refusal was `Submitted`, with no `Inactive` and no other status change. BAC
  went from 4,822 to 20,000 shares filled across the modifies.
- The 355 under id 0 is the first recording for a partly filled order. It names no order id, as
  the 10242 and 10318 of a fractional modify earlier in this entry.
- Cancel of F (98,119 filled, 1,881 remaining): `Cancelled` 102 ms later and 202 with an empty
  reason. A second cancel drew 10148 "state: Cancelled". Two cancels of the filled BAC order drew
  10148 "state: Filled" each.
- **Not probed:** a modify of a partly filled order that TWS holds; IB Gateway.

*Live 2026-11-30 15:13-15:19 UTC (Monday; US regular hours, CME open, TSE closed), paper TWS, server
223; raw captures. 28 modifies of working or held orders, each case alone, watched 3.5 s, then
cancelled. MES limit, stop, and market-if-touched orders were `Submitted` or `PreSubmitted`; the
AAPL stop and the TSE limit were `PreSubmitted`.*

| Modify sent                                                                                                                                                                                                                                                                                           | Reply                                                                                                                            | Request id |
| ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------- | ---------- |
| MES quantity 0.5, 1.5, 2.5, or 1e-9, alone or with an off-tick price, a valid price, a display size, GTC, or `transmit` false; two or three modifies in a row; a valid modify 5 or 50 ms before or 5 ms after; a modify 0, 20, or 30 ms after the place; a stop, a market-if-touched, or a held order | 10318 "This order doesn't support fractional quantity trading" (27 notices, 22 cases)                                            | 0          |
| AAPL quantity 0.5 on a limit or a stop order, or two in a row; TSE 7203 quantity 100.5                                                                                                                                                                                                                | 10242 "Fractional-sized order cannot be modified via API. Please use desktop version to revise this order." (4 notices, 3 cases) | 0          |
| TSE 7203 limit quantity 50 (lot size 100)                                                                                                                                                                                                                                                             | 388 "Order size 50 is smaller than the minimum required size of 100."                                                            | order id   |
| A fractional modify sent 0 or 30 ms after a cancel (2 cases)                                                                                                                                                                                                                                          | 104 "Cannot modify a filled order."                                                                                              | order id   |

- 10318 came under request id 0 in 27 of 27 notices, never under the order's own id. The 10318 of
  a new fractional order in the 12:27-12:53 entry above carried the order id.
- In the 22 cases with 10318 the status frames stayed `Submitted` or `PreSubmitted` (`PendingSubmit`
  then `Submitted` for the modify 20 ms after the place). No `Inactive` and no cancel came, and the
  open listing read the same before and after. A held order stayed unlisted.
- 388 and 104 carried the order id. A fractional
  modify of a cancelled order drew 104, not 10318 or 10242.

*Live 2026-11-30 18:54 UTC (Monday; US regular hours, CME open, TSE closed), paper IB Gateway,
server 226; raw capture. Observed through the library: the modify's `place_order` subscription,
an `order_status_stream` and a `wait_for_fill` opened before the modify, and `order_update_stream`.*

- **388**: TSE 7203 BUY 100 LMT (`PreSubmitted`, 399 "will not be placed at the exchange until
  2026-12-01 09:00:00 Japan") modified to 50 drew 388 under the order id 86 ms after the modify,
  with no echo frame. The modify's `place_order` subscription ended with it as an error; the
  order's `order_status_stream` and `wait_for_fill` received nothing and stayed open. `open_orders`
  4 s later listed the order `PreSubmitted` with quantity 100, and a modify to 200 was then
  accepted. So 388 refuses the modify only, as on TWS.
- **10318**: a resting MES BUY 1 LMT (`Submitted`) modified to 0.5 drew 10318 under request id 0,
  78 ms after the modify. It reached `order_update_stream` only; the modify's `place_order`
  subscription received no notice, and the order stayed `Submitted` with quantity 1.
- **Not probed:** 10242 and 355 under id 0 on Gateway.

*Live 2026-12-01 08:26-08:34 UTC (Tuesday; US stocks and TSE closed), paper TWS, server 223 (build
not recorded); raw capture of the inbound stream. TSE 7203 BUY 100 LMT 2523.5 or 2523.7 (lot size
100) on TSEJ, SMART, and JPNNEXT, `PreSubmitted` each time (399 "will not be placed at the
exchange until 2026-12-02 09:00:00 Japan"), about 27 percent below the last close so none could
fill. The TWS side of the Gateway 388 entry above; six 30 s watches (TSEJ, SMART, and JPNNEXT, two
runs each) and two runs each of the two cancel orderings on TSEJ. Each modify kept the order id and
price and set quantity 50.*

- **388 alone**: 388 "Order size 50 is smaller than the minimum required size of 100." came under
  the order id, 4.5 to 8.7 ms after the modify in the six watches (TSEJ 8.7 and 6.3 ms, SMART 6.9
  and 4.5, JPNNEXT 6.2 and 6.3), against 86 ms on Gateway. No open-order echo, no status, and no
  other notice followed in the 30 s: it was the only frame under the order id. The request id
  was the order id, not 0, in all 8 runs that drew a 388.
- **Order unchanged**: `open_orders` and `all_open_orders` read after the 30 s listed the order
  `PreSubmitted`, quantity 100, limit 2523.5 or 2523.7, filled 0, remaining 100. `completed_orders`
  had no row for it.
- **Later valid modify**: a modify to quantity 200 was accepted in 6 of 6: two open-order and
  status pairs, both `PreSubmitted` with quantity 200, no notice. The accepted AAPL modifies in
  [Frames after an accepted modify](#frames-after-an-accepted-modify) drew three pairs. The cancel
  that followed drew `Cancelled` and 202 "Order Canceled - reason:" 283 to 287 ms later (TSEJ), and
  the order read `Cancelled` with quantity 200 in `completed_orders`.
- **Cancel 1 ms after the 388's modify** (TSEJ, 2 runs): the 388 came 3.7 and 4.8 ms after the
  modify, `Cancelled` 383.1 and 384.0 ms after it, and the 202 0.1 to 0.2 ms after `Cancelled`.
  No echo or status came between. The cancel was not affected: the order cancelled with quantity
  100.
  On the build tested, the 388 ended the `cancel_order` subscription before `Cancelled`, as did the
  201 in the 12 runs below. Since #1438 that subscription takes such an error as a notice and
  reads on to the 202: paper IB Gateway 226, 2026-12-02 00:27 ET, AAPL BUY 1 LMT 1.00
  (`PreSubmitted`) modified to 1.001 with the cancel 1 ms later, 3 runs on each client. The
  cancel subscription yielded 201 "Invalid Price" 150 to 210 ms after the modify, then
  `Cancelled` and 202, and ended.
- **Cancel 0 to 1 ms before the modify** (TSEJ, 2 runs): the modify drew 104 "Cannot modify a
  filled order." under the order id, 100.6 and 101.0 ms after the cancel, then `Cancelled` at
  282.7 and 282.6 ms and the 202. No 388 came and no status or echo went with the 104.
- **Settles**: on TWS as on Gateway, a 388 refuses the modify only. The reply is the 388 alone,
  with no echo and no status, unlike the 201 refusals above, which echo before and after.
- **Not probed:** a 388 on a `Submitted` order (every run fell outside the TSE session, so every
  order rested `PreSubmitted`; a 388 needs a venue with a lot above 1 that is open, such as TSE or
  SEHK in session; the next entry has `Submitted` orders but no lot above 1); a partly filled
  order; a 388 from a new connection.

*Live 2026-12-01 08:55-09:01 UTC (Tuesday; LSE open) and 09:03-09:07 UTC (04:03-04:07 ET, US
pre-market), paper TWS, server 223 (build not recorded); raw captures. SHEL on LSE (rule 1919) BUY 1
LMT 2560, resting `PreSubmitted` with no 399, and AAPL on SMART (`outside_rth` true) BUY 1 LMT
264.08, resting `Submitted`; both limits were 70 to 75 percent of the lowest recent bar low, so
neither could fill. The refused modify kept the order id and set the limit off its tick (SHEL
2560.25, AAPL 264.085). Each case ran 3 times per venue: refused modify alone, refused modify then
cancel (0 to 1 ms apart in 3 runs, 50 ms apart in 3), and cancel then a valid modify to quantity 2
(the same two gaps).*

- **201 on a refused modify**: 201 "Order rejected - reason:Invalid Price" under the order id, 83
  to 97 ms after the modify in 17 of 18 runs and 118 ms in the other. Open-order and status
  echoes with the old terms (quantity 1, limit 264.08 or 2560, same status) came around it: three
  pairs in all 18 runs, one or two before the 201 and the rest after. No `Inactive` came. A new
  SHEL order at an off-grid price drew 110, not 201
  ([Price magnifier units](contracts.md#price-magnifier-units)). The 201 shape matches the
  refusals above and Gateway 226.
- **Order still working** (alone, 3 per venue): `open_orders` and `all_open_orders` listed the
  order `Submitted` (AAPL) or `PreSubmitted` (SHEL) with quantity 1, the old limit, and the same
  perm id. A valid modify to quantity 2 was accepted in 6 of 6: two open-order and status pairs
  with quantity 2 and no notice, where the AAPL modifies on `PreSubmitted` above drew three. The
  cancel then drew `Cancelled` and 202 about 80 ms (AAPL) and 163 ms (SHEL) later, and the
  completed row read "Cancelled by Trader" with quantity 2.
- **Cancel after the refused modify** (6 per venue): the 201 came before `Cancelled` in 12 of 12.
  `Cancelled` and 202 followed 162 to 187 ms (AAPL) and 241 to 266 ms (SHEL) after the modify, with
  no `Inactive`. `PendingCancel` appeared in 1 of 6 AAPL runs (0 to 1 ms gap), none in 6 SHEL
  runs: the 201 came at +118 ms instead of +83 to 97 ms, then `PendingCancel` echoes in the same
  millisecond, `Submitted` echoes 6 ms later, and `Cancelled` three times (+180, +181, +183 ms)
  before the 202. The completed row for that order read `Cancelled` with quantity 0, limit 0, and
  "Rejected by System:\nDuplicate ID"; the other 11 read "Cancelled by Trader" with quantity 1. The
  cause was not established. In [Cancel sent after a refused
  modify](#cancel-sent-after-a-refused-modify) a cancel 0 and 30 ms after the modify drew no
  `PendingCancel`.
- **Valid modify after a cancel** (6 per venue): 104 "Cannot modify a filled order." under the
  order id in 12 of 12, with no echo and no `PendingCancel`; the modify never applied. On
  `PreSubmitted` (SHEL) the 104 came before `Cancelled` in 6 of 6 (102 to 103 ms after the cancel
  with no gap, 56 to 57 ms with 50 ms; `Cancelled` at 165 to 208 ms). On `Submitted` (AAPL) it came
  before `Cancelled` in 4 of 6 (all three 50 ms runs and one no-gap run) and after it in 2 of 3 no-gap
  runs (`Cancelled` at +86 and +82 ms, 104 at +102 ms). So the order of the 104 and `Cancelled`
  is not fixed on a `Submitted` order.
- **Not probed:** a 388 on a `Submitted` order (TSE and SEHK were closed and no open venue showed
  a lot above 1); a `Submitted` order on LSE (limits 20 percent or more below the market stayed
  `PreSubmitted`); a refused modify of a partly filled order.

*Live 2026-12-01 05:42 UTC (Tuesday, 00:42 ET; US stocks closed), paper IB Gateway, server 226;
PR #1409 probe, one run each with the async and the blocking client, read through the library.
AAPL BUY 1 LMT 1.00 (`PreSubmitted`, 399 "will not be placed at the exchange until 2026-12-01
09:30:00 US/Eastern"), then on the same order id a modify to 1.001, a modify to 1.01, a modify to
1.011, a cancel, and a second cancel.*

- **201**, four refusals (two off-tick modifies per client): each drew one open-order and status
  echo (`PreSubmitted`), then 201 "Order rejected - reason:Invalid Price", then two more open-order
  and status pairs, all `PreSubmitted`. No `Inactive` came. This has the same shape as the Gateway
  226 refusal in [Refused modifies from a new connection](#refused-modifies-from-a-new-connection)
  (one echo pair, 201, two pairs), now on the connection that placed the order. The order matches
  TWS 223 above (echo, 201, more echoes), but the counts differ: TWS sent two pairs before the 201
  and one status after.
- The order stayed working: the next modify was accepted and the cancel drew `Cancelled`.
- The modify to 1.01 drew no notice, and two open-order and status pairs, `PreSubmitted`. TWS
  sent three pairs; see [Frames after an accepted modify](#frames-after-an-accepted-modify).
- The cancel drew `Cancelled` and 202 with an empty reason. The second cancel drew 10148 "state:
  Cancelled", as on TWS ([Cancel refusals](#cancel-refusals)).
- **Subscriptions** (on the build with #1409): the routing matches the TWS **Subscriptions**
  bullet of the 2026-11-24 entry below.
  - A refused modify's 201 ended that modify's own `place_order` subscription as an error.
  - The 201 reached the earlier `place_order` subscriptions, including the accepted modify's, as a
    notice. Those subscriptions kept receiving frames.
  - The 202 reached every open `place_order` subscription and the `cancel_order` one.
  - The second cancel's 10148 ended its `cancel_order` subscription as an error and reached the
    open `place_order` subscriptions as a notice.
- **Not probed:**
  - the echoed terms and `open_orders`, since only status names were logged;
  - frame timing, since frames were read in 2.5 s batches without a raw capture, so counts are as
    the subscriptions received them;
  - a 201 for size or margin on Gateway;
  - a resting order that is `Submitted`.

*Live 2026-11-24 04:25-04:36 ET (off-hours) and 16:14-16:21 UTC (US regular hours), paper TWS,
server 223; EUR.USD BUY 20,000 LMT 0.95 (`Submitted`), then MSFT BUY LMT at or above the ask,
modified after its first partial fill; #1282.*

- Accepted: limit 0.95 -> 0.96, quantity 20,000 -> 25,000, and `DAY` -> `GTC`, each answered
  with OpenOrder and OrderStatus `Submitted` with the new terms and the same perm id.
- An order type change LMT -> STP drew 329 "Order modify failed. Cannot change to the new order
  type.STP" on the order id, and the order kept working.
- A modify sent before TWS acknowledged the order (one run took 7 s to send the first OpenOrder)
  drew 103 "Duplicate order id".
- A held order (`transmit` false) modified with a new price drew no frames; the modify that set
  `transmit` released it with the newest price.
- Partly filled MSFT order:

  | Modify sent                                    | Reply                                                                       |
  | ---------------------------------------------- | --------------------------------------------------------------------------- |
  | limit to 480 (below the market), filled 100    | OpenOrder with the new price, status `PendingSubmit`, then `Submitted`      |
  | quantity 2000 -> filled + 100                  | OpenOrder and OrderStatus `PreSubmitted`, then `Submitted`, `remaining` 100 |
  | quantity below the filled quantity             | 355 "Order size does not conform to market rule." under order id 0          |
  | quantity equal to the filled quantity          | 434 "The order size cannot be zero." on the order id                        |
  | limit change while the order was still filling | fills at the old price, status `PendingSubmit`; once `Filled`, 201          |

  - The quantity is the order's total, filled shares included: after 2000 -> 299 with 199
    filled, the cancel reported `filled` 199 and `remaining` 100.
  - Modify overtaken by fills: the OpenOrder that answered the modify echoed the new price with
    status `PendingSubmit` while seven more fills at the old price completed the order; after
    `Filled` came 201 "Order rejected - reason:Order is already filled" on the order id, and
    further modifies drew 104.
- **Subscriptions** (on the build with #1282): a refused modify's 201, 104 or 434 ended the
  modify's own `place_order` subscription and reached the earlier `place_order` subscription as a
  notice; that one kept receiving the order's frames. The 355 under id 0 reached neither, only
  `order_update_stream`.
- **Not probed:** a modify of a partly filled order's limit back into the market; IB Gateway.

### Refused modifies from a new connection

*Live 2026-11-30 14:00-14:02 ET (RTH), paper Gateway, server 226; client 7743, AAPL; #1398. Two
runs. In each, connection A placed orders and disconnected; connection B connected 3 s later with
the same client id and sent each request before any lookup, so it had seen no status for the
order. Run 1: A placed BUY 1 LMT 1.00 as ids 2, 3 and 4 and cancelled 4. Run 2: A bought 1 at
market (id 6) and sold it back (id 7), both filled.*

| Run | Order (from A)           | Sent from B         | Reply on B                                                                                                  |
| --- | ------------------------ | ------------------- | ----------------------------------------------------------------------------------------------------------- |
| 1   | id 2, working            | limit 1.00 -> 1.001 | OpenOrder and OrderStatus `Submitted` (old terms); 201 "Invalid Price" 67 ms later; then two more echo pairs |
| 1   | id 3, working            | quantity 1 -> 0     | 321 "... The size value cannot be zero:", with no status before it                                          |
| 1   | id 4, cancelled on A     | limit 1.02          | 104 "Cannot modify a filled order."                                                                         |
| 2   | id 6, filled             | BUY 1 LMT 1.00      | 104 "Cannot modify a filled order."                                                                         |
| 2   | id 1, never sent         | BUY 1 LMT 1.00      | 103 "Duplicate order id: 1"                                                                                 |

- The 201 came after a status echo, as on the placing connection ([above](#refused-modifies-leave-the-order-working)),
  but 67 ms after it, not the 0 to 5.7 ms recorded there on TWS 223.
- After the 321, nothing arrived for id 3 for 4 s, until a lookup solicited its frames:
  `find_order(3)` (which reads `open_orders`) returned it `Working`, `Submitted` with limit 1.00
  and quantity 1. A 321 for a new order also comes with no status, and that order never exists
  ([Order rejections outside the 200-399 band](#order-rejections-outside-the-200-399-band)), so
  a client that has seen no status for the order cannot tell the two apart.
- The 103 for id 1 named an order that does not exist, as on TWS in [Order ids are per client
  id](#order-ids-are-per-client-id): `find_order(1)` returned `NotFound`, `open_orders` listed
  nothing, and a cancel of id 1 drew 10147 "... is not found."
- A cancel of filled id 6 from B drew 10148 "... cannot be cancelled, state: Filled.", not the
  10147 a contributor reported on Gateway 226 for that case (see [Cancel refusals](#cancel-refusals)).
- TWS 223 answered a modify of a filled order from a new connection with 103, not 104 (the MES and
  EUR.USD run in [Cancel from a new connection of an order finished on an earlier
  one](#cancel-from-a-new-connection-of-an-order-finished-on-an-earlier-one)).
- B's `nextValidId` was past every id A had used: 5 after A's 2-4, 8 after A's 6-7. Plain orders
  only: after an exercise, TWS 223 repeated the exercise's id
  ([`nextValidId` can repeat an exercise's order id after a disconnect](#nextvalidid-can-repeat-an-exercises-order-id-after-a-disconnect)).
- **Not probed:** TWS (the 201 and 321 from a new connection, and a modify of a cancelled order);
  a 201 with a margin reason; other band codes on a modify from a new connection (388 on the
  placing connection is above); a reconnect inside one session; client id 0.

### Cancel sent after a refused modify

*Live 2026-11-30 12:30-12:32 UTC (Monday; CME open, US stocks pre-market), paper TWS, server 223;
AAPL (`PreSubmitted`) and MES (`Submitted`) working orders, a modify refused with 201 (AAPL
10,000,000 "too large", MES 20,000 margin), then a cancel 0, 30, 150 or 400 ms later;
`reqOpenOrders` and `reqAllOpenOrders` every 40 ms; 8 trials.*

- AAPL, cancel at +150 ms (MES alike), in ms after the modify:

  ```text
  +0     modify sent
  +84    S PreSubmitted (echo)  201 "Order rejected - reason:Your order is too large..."  S PreSubmitted
  +103   poll: open and all-open list it PreSubmitted
  +150   cancel sent
  +194   O S PendingCancel      poll: PendingCancel
  +233   S Cancelled  202      poll: absent
  ```

- Cancel at +0 and +30 ms, before the 201: no `PendingCancel`; `S PreSubmitted, 201, S x3,
  Cancelled` at +335 ms, then 202. A list request sent in that window was held until +335 ms and
  read `PreSubmitted` just before `Cancelled`.
- Cancel at +400 ms: `PendingCancel` twice, then `Cancelled` and 202.
- All 8 orders ended `Cancelled` in `reqCompletedOrders`, and the refused modify's terms never
  applied.
- Settles that the 201 refused the modify only and never the cancel. At the 201 the lists showed
  `PreSubmitted` (AAPL) or `Submitted` (MES), not `PendingCancel`.
- **Not probed:** a partly filled order; US stock orders during RTH.

### Frames after an accepted modify

*Live 2026-11-30 12:27 and 12:53 UTC (Monday; US stocks pre-market, CME open), paper TWS, server
223; AAPL BUY 1 LMT 1.00 (`PreSubmitted`) and a resting MES limit (`Submitted`): limit price
+0.25, then size 1 to 2. Client 903 sent `reqOpenOrders` and client 904 `reqAllOpenOrders` at
+0, 50, 250 and 1000 ms after the previous poll.*

- AAPL price modify: three open-order and status pairs at +93, +94 and +104 ms, all
  `PreSubmitted` with the new price 1.25, then nothing. The size modify drew three pairs the same
  way, `remaining` 2. MES: three `Submitted` pairs at +85, +90 and +101 ms.
- No status change and no notice came with them. Every poll listed the order with the new terms,
  in both lists.
- **Not probed:** other order types; a modify during US RTH.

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
- A filled or cancelled order drew 10148, never 161, when the cancel came within seconds of its
  end. On server 228 the same order draws 10147 later, on the same connection or a new one; see
  [Cancel from a new connection of an order finished on an earlier one](#cancel-from-a-new-connection-of-an-order-finished-on-an-earlier-one).
- A contributor reports 10147 on paper Gateway (server 226, 2026-11-15) for an order cancelled or
  filled on an earlier connection. For a filled order that did not reproduce: Gateway 226 drew
  10148 "state: Filled" on 2026-11-30 ([Refused modifies from a new
  connection](#refused-modifies-from-a-new-connection)); a cancelled one is unchecked on the
  Gateway.
- On the same connection, Gateway 226 also drew 10148 "state: Cancelled" for a second cancel
  (2026-12-01 05:42 run in [Refused modifies](#refused-modifies-leave-the-order-working)).
- A held order that TWS lost in a restart draws 10147 as well; see
  [Held orders: listings, cancel sequence, other clients, release](#held-orders-listings-cancel-sequence-other-clients-release).
- A partly filled order (F, 2026-11-30 14:31) drew `Cancelled` and 202; see [Refused
  modifies](#refused-modifies-leave-the-order-working). Filled orders cancelled from a new
  connection seconds after the fill drew 10148 on TWS server 223; see the 12:42 entry of [Cancel
  from a new connection](#cancel-from-a-new-connection-of-an-order-finished-on-an-earlier-one). A cancel sent while a fill is in flight drew `PendingCancel` and the fill, or 10148
  ([A fill overtakes a cancel](#a-fill-overtakes-a-cancel)).

### Cancel from a new connection of an order finished on an earlier one

*Live 2026-11-28 weekend, paper TWS, server 223; AAPL BUY 1 LMT 1.00 cancelled, disconnect,
reconnect with the same client id after 3 s, cancel again. On server 228 the time since the order
finished decides the answer, not the connection; the 2026-12-29 11:22 run below has the timing.*

- The cancel on the first connection drew OrderStatus Cancelled and 202. The cancel from the new
  connection drew 10148, not 10147, and ended the `cancel_order` subscription:

  ```text
  15:55:34.290 code=10148 req=1 "OrderId 1 that needs to be cancelled cannot be cancelled, state: Cancelled."
  ```

- The paper Gateway report of 10147 for an order finished on an earlier connection (see
  [Cancel refusals](#cancel-refusals)) did not show here, 3 s after the disconnect. On server 228
  a longer gap draws 10147 (below).
- **Not probed:** a longer gap on server 223; a TWS restart between the connections; IB Gateway.

*Live 2026-11-30 12:42-12:43 UTC (Monday; CME and FX open), paper TWS, server 223; MES BUY 1 MKT
(id 1), SELL 1 MKT (id 2) and a far resting limit (id 3, cancelled), then EUR.USD BUY and SELL
20,000 MKT (ids 4 and 5) and a resting BUY 20,000 LMT 0.50 (id 6, cancelled). The client
disconnected, reconnected with the same client id after 3 s, then cancelled and modified.*

- Cancel from the new connection: ids 1, 2, 4 and 5 (filled) drew 10148 "... state: Filled.", 1.5
  ms after the cancel for id 1; ids 3 and 6 (cancelled) drew 10148 "... state: Cancelled."
- A modify of filled id 1 from the new connection drew 103 "Duplicate order id: 1" (EUR.USD id 4:
  103 as well). On the original connection it drew 104 "Cannot modify a filled order." A cancel
  of that id after the 103 drew 10147.
- On the original connection a cancel of a filled order drew 10148 "state: Filled" four times,
  including a cancel sent with the fill and a second cancel.
- Another client id cancelling filled id 4 drew 10147. Cancelling working id 6, which a second
  client owned, drew 10147 and the order went on working; its owner's cancel drew `Cancelled` and
  202.
- 161 on a filled order was not produced (0 of 12 cancels of filled orders).
- Settles that 10148 names a finished order of this client id (filled or cancelled), also across
  connections. It does not settle how long: every cancel here came within seconds of the end.

*Live 2026-12-29 07:35-09:10 UTC (Tuesday; FX open, before US regular hours), paper TWS 10.54,
server 228; AAPL BUY 1 LMT 1.00 working and then cancelled, EUR.USD BUY and SELL 20,000 MKT, and
held AAPL orders discarded by their cancel; the client disconnected and reconnected with the same
client id.*

- A cancel from a new connection drew 10147, not 10148, for 5 of 5 cancelled orders that had been
  working and 2 of 2 filled ones, from 18 s to 91 minutes after they finished:

  ```text
  09:06:42.368 code=10147 req=8 "OrderId 8 that needs to be cancelled is not found."
  ```

- A held order discarded by its cancel drew 10148 "state: Cancelled" from a new connection (21 of
  21), 4 min 51 s to 14 min 25 s after the discard. That is long after a working order's answer
  turns from 10148 to 10147 (timing below).
- `reqCompletedOrders` listed 6 of the 7 orders that drew 10147, with order id, client id, perm id
  and `Cancelled` or `Filled`; it was not requested after the seventh finished. Requesting it, or
  the open listings, before the cancel changed nothing.
- **Not probed:** a TWS restart between the connections; a partly filled order; IB Gateway.
- Settles for server 228 that 10147 does not mean the order never existed: read the completed
  orders first.

*Live 2026-12-29 11:22-12:35 UTC (Tuesday; FX open, before US regular hours), paper TWS 10.54,
server 228; 64 AAPL BUY 1 LMT 1.00 working and then cancelled, 8 EUR.USD BUY 20,000 MKT filled;
each cancelled again once, after a set delay, on the connection that placed it.*

| Delay after `Cancelled` | 10148 "state: Cancelled" | 10147 |
| ----------------------- | ------------------------ | ----- |
| 1 to 8 s                | 36                       | 0     |
| 10 s                    | 3                        | 1     |
| 15 s                    | 0                        | 20    |
| 30 s                    | 0                        | 4     |

- After a fill, 10148 "state: Filled" came at 5 s (5 of 5) and 15 s (1), and 10147 at 60 s (1) and
  180 s (1). Other runs that day drew 10148 at 20 s (3 of 3).
- A new connection with the same client id drew the same answers: 10148 at 3 s after a `Cancelled`
  and at 6 s after a fill, 10147 at 56 s after a `Cancelled` and at 48 to 59 s after a fill (3 of
  3). So the time since the order finished decides, not the connection.
- A server time request, an open orders request, another order's cancel, or another order's
  placement before the second cancel changed neither answer (at 2 s and 15 s after a `Cancelled`,
  at 5 s after a fill).
- The runs on server 223 above sent their cancels within seconds, so they do not show whether that
  version differs.
- **Not probed:** what decides the answer between 8 s and 15 s (mixed at 10 s), and where between
  20 s and 48 s it changes for a fill; how long a discarded held order draws 10148 (still at
  14 min 25 s); other order types and contracts.

### TWS-side cancels: IOC and GTD expiry

*Live 2026-11-30 12:41-12:48 UTC (Monday; CME open, US stocks pre-market), paper TWS, server 223;
IOC limits on AAPL and MES, and GTD limits expiring about 50 s after placing; no cancel sent.*

```text
MES IOC far limit       +152 O S Submitted  +502 O S PendingCancel  +504 S Cancelled  +505 202 "Order Canceled - reason:"
AAPL IOC limit 1.00     +184 O S Submitted (x2)  +1412 O S PendingCancel  +1420 S Cancelled  +1420 202
MES GTD, 12:47:41       +105 O S Submitted  +49590 O S PendingCancel (12:47:41.0)  +49592 S Cancelled  +49592 202
AAPL GTD (pre-market)   O S Inactive  +196 201 "Order will be expired before market opens"
```

- A TWS-side cancel of a working order went `PendingCancel`, then `Cancelled` 2 to 8 ms later, then
  202 with an empty reason. The GTD cancel began at the GTD second.
- **Not probed:** a cancel typed in the TWS window.

### A fill overtakes a cancel

*Live 2026-11-30 12:39-12:41 UTC (Monday; CME open), paper TWS, server 223; 14 MES orders (6 market,
8 marketable limit; alternating buy and sell, 1 lot), each cancelled 0 to 10 ms after the place.
Also 10 trials of orders TWS rejects (AAPL 10,000,000 LMT 1.00 and MES 20,000 LMT), cancelled 0 to
300 ms after the place.*

```text
cancel at +0..+1 ms   O S PreSubmitted, ExecutionData, O S Filled (x2), 10148 "state: Filled"   6 of 14
cancel at +0..+10 ms  O S PendingCancel, ExecutionData, O S Filled (x2), no notice               5 of 14
cancel at +0.6, +1.5  S ApiCancelled alone, no fill, no PreSubmitted (limit orders)              2 of 14
one trial             O S PreSubmitted, ExecutionData, O S Filled (x2), no reply to the cancel
```

- A fill beat a cancel in two ways: `PendingCancel`, fill, `Filled` and no 202; or `PreSubmitted`,
  fill, `Filled` and 10148. A cancel that reached TWS before it acknowledged the order drew
  `ApiCancelled`, and the run recorded no order for it. That status alone does not prove that none
  will work; see [TWS can work an order after its cancel drew
  `ApiCancelled`](#tws-can-work-an-order-after-its-cancel-drew-apicancelled).
- Rejected orders (AAPL 10,000,000, cancel at 0, 20 and 60 ms): `S ApiCancelled` alone (+2, +25 and
  +63 ms), with no `PreSubmitted`, `Inactive` or 201, and the order absent from the completed
  list. At 120 ms: `O S PendingCancel` +164, `O S Inactive` +167, 201 +210, `O S Inactive` +210,
  no `Cancelled` and no 202 in 6 s, and `reqCompletedOrders` lists it `Cancelled`. At 300 ms:
  `PreSubmitted`, `Inactive` and 201 by +170 ms, then 10148 at +303 ms.
- Rejected orders (MES 20,000): a cancel at 0 to 60 ms drew `Inactive` frames and a 201 and no reply
  to the cancel; at 120 and 300 ms it drew 10148.
- **Not observed:** `Filled` as the first status (14 trials; 0 of 404 more in the 15:21 entry
  below); `Cancelled` or 202 after `Inactive` (10 trials): an `Inactive` overtook the
  `PendingCancel`.

*Live 2026-11-30 14:38-14:44 UTC (Monday; US regular hours), paper TWS, server 223; BAC BUY 1 MKT
cancelled 0 to 2000 ms after the place (raw capture), then 12 BAC and 24 MES alternating 1-lot
market orders (MES from the raw capture, BAC from the probe log).*

- Cancels at 0, 10, 60, 120, and 250 ms won: `Cancelled` and 202. `PendingCancel` came first at 10
  and 60 ms only.
- Cancels at 3 and 30 ms lost: `PendingCancel`, execution, `Filled`, and no 202.
- Cancels at 500, 1000, and 2000 ms came after `PreSubmitted`, execution, and `Filled`. Each drew
  10148 "state: Filled", 4, 9, and 47 ms after the cancel.
- With the two cancels of a filled BAC order in [Refused modifies leave the order
  working](#refused-modifies-leave-the-order-working), 5 of 5 cancels of a filled order drew 10148
  "state: Filled". 161 did not come (0 of 5 here; 0 of 17 with the 12 in [Cancel from a new
  connection](#cancel-from-a-new-connection-of-an-order-finished-on-an-earlier-one)).
- First status of the 36 market orders: `PreSubmitted` or `Submitted` (BAC trials 3 and 10
  `Submitted`), then execution, then `Filled`. `Filled` as the first status came 0 of 36 times (0 of
  50 with the 14 trials above; 0 of 454 with the 404 orders of the 15:21 entry below).

*Live 2026-11-30 15:21-15:29 UTC (Monday; US regular hours), paper TWS, server 223; raw captures.
188 trials, each a market order of 1 BAC share or 1 MES lot (BUY and SELL alternating), cancelled
after a delay measured from the place: `plain` (one cancel, delays 0, 1, 5, 20, 50, 100, 150, 200,
and 300 ms, 6 trials per delay and instrument, 108 trials), `double` (the same cancel sent twice
back to back, delays 0, 100, 150, and 200 ms, 5 trials each, 40), and `other-client` (a second
client id cancels the first client's order, same delays as `double`, 40).*

`plain` trials, BAC and MES together (12 per delay):

| Delay (ms) | `Cancelled`, 202 | `ApiCancelled` | `PendingCancel`, fill, no notice | `Filled`, then 10148 | `Filled`, no reply |
| ---------- | ---------------- | -------------- | -------------------------------- | -------------------- | ------------------ |
| 0          | 4                | 0              | 3                                | 4                    | 1                  |
| 1          | 1                | 10             | 1                                | 0                    | 0                  |
| 5          | 3                | 0              | 9                                | 0                    | 0                  |
| 20         | 3                | 0              | 9                                | 0                    | 0                  |
| 50         | 0                | 0              | 12                               | 0                    | 0                  |
| 100        | 1                | 0              | 2                                | 9                    | 0                  |
| 150        | 1                | 1              | 0                                | 10                   | 0                  |
| 200        | 4                | 0              | 0                                | 8                    | 0                  |
| 300        | 2                | 0              | 0                                | 10                   | 0                  |
| Total      | 19               | 11             | 36                               | 41                   | 1                  |

- **`double`**: 33 of 40 trials ended `Filled` with 10148 and no 202; 7 ended `Cancelled` with 202
  (all BAC). The 69 notices of 10148 read state `Filled` (61), `PendingCancel` (4), and `Cancelled`
  (4). In 29 trials both cancels drew 10148; the two replies of the `double` MES trial below
  came at +105 and +204 ms.
- **`other-client`**: the second client's cancel drew 10147 "OrderId N that needs to be cancelled
  is not found." in 40 of 40. The order filled and the placing client received no notice.
- **Totals over 188 trials**: 10148 110 (state `Filled` 102), 202 26, 10147 40; 161, 135, and 104
  0. 161 came 0 times in the 188 trials, and 0 times in the 17 cancels of filled orders above.
- The fill frame came 92 to 247 ms after the place (median 101 ms) in the 68 `plain` and `double`
  trials with a delay of 100 ms or less that showed a fill, so those cancels met the fill in
  flight.
- Frames (ms after the place; `O` open-order, `S` status, `X` execution):

  ```text
  plain BAC 150 ms    +89 O S PreSubmitted  +91 O S PreSubmitted  +93 X  +93 O S Filled  +99 O S Filled  (cancel sent 152.5)  +154 10148
  plain BAC 20 ms     +89 O S PendingCancel  +92 X  +92 O S Filled  +135 O S Filled  (cancel sent 22.3; no notice, no 202)
  plain MES 1 ms      +4 S ApiCancelled  (cancel sent 2.5; no open-order frame, no fill)
  double MES 100 ms   +96 O S PreSubmitted  +99 X  +100 O S Filled x2  (cancels sent 101.9)  +105 10148  +204 10148
  ```

- **First frame of the 188 orders**: `O PreSubmitted` 106, `O Submitted` 27, `O PendingCancel` 44,
  and `S ApiCancelled` 11 (a status frame with no open-order frame); `Filled` 0. `PendingCancel`
  and `ApiCancelled` came first only where the cancel reached TWS first.
- **First frame of 216 orders** of 1 share or 1 lot (AAPL, BAC, F, MES; market, marketable limit,
  IOC, FOK, and market IOC; 185 filled; 40 sent alone, 176 in bursts of 8 sent together): `O
  PreSubmitted` 142, `O Submitted` 58, `O Inactive` 16 (all FOK, 201 "The time-in-force FOK is
  invalid for this combination of exchange and security type."); `Filled` 0, `PendingSubmit` 0.
  The status frame came in the same millisecond as the open-order frame.
- **Second client**: a client that repeated `reqAllOpenOrders` a few milliseconds apart saw the
  first client's order first as `PendingSubmit` (66), `Submitted` (49), or `PreSubmitted` (3),
  never `Filled`; it never saw 98 of the 216.
- **`Cancelled` after `Filled`**: one trial (`double`, BAC SELL, cancels at 0 ms) drew a
  `Cancelled` status with filled 0 and remaining 0, 1 ms after `Filled` with filled 1. Another
  `Filled` followed 1 ms later:

  ```text
  15:25:56.904  O S PendingCancel
  15:25:57.003  10148 "OrderId 119 that needs to be cancelled cannot be cancelled, state: PendingCancel."
  15:25:57.048  O S Filled  filled=1 remaining=0
  15:25:57.049  S Cancelled filled=0 remaining=0
  15:25:57.050  O S Filled  filled=1 remaining=0
  ```

  The same capture holds no other `Cancelled` or `ApiCancelled` after a `Filled`.

*Live 2026-11-30 18:55-18:56 UTC (Monday; US regular hours), paper IB Gateway, server 226; raw
capture. Four MES market orders of 1 lot (BUY and SELL alternating), each cancelled 50 ms after
the place, observed through the library's `cancel_order` and `order_status_stream` subscriptions
for 12 s.*

- 3 of 4: `PendingCancel`, then `Filled` twice, then nothing. The `cancel_order` subscription
  received the three statuses, no notice, and stayed open to the end of the watch.
- 1 of 4: `PreSubmitted`, `Filled` twice, then 10148 "state: Filled" 1 ms after the last
  `Filled`, which ended the `cancel_order` subscription.
- So a cancel that a fill overtakes may draw no reply after `Filled`, on Gateway as on TWS. The
  `cancel_order` subscription ends on `Filled` for that reason.

### `conditions_include_overnight` and `include_overnight` on a conditional order

*Live 2026-12-01 10:11 ET RTH, paper Gateway, server 226; #1045.* AAPL BUY 1 LMT 1.00 on
SMART, one price condition (AAPL last above 1000).

- `conditions_include_overnight` with `include_overnight` → 10371 "Condition 'Include
  Overnight' is not supported for this instrument or is not enabled for this account." No
  order was created (the cancel drew 10147).
- `conditions_include_overnight` without `include_overnight` → the same 10371. So TWS checks the
  flag alone; it does not wait for `include_overnight`.
- `include_overnight` with the condition → OpenOrder and OrderStatus `Inactive`, then 201
  "Order rejected - reason:Conditional orders not supported for this combination of exchange
  and security type." The echo carried `includeOvernight` true.
- Controls: the conditional order with neither flag → `PreSubmitted`; `include_overnight`
  without a condition → `Submitted`, echoed `true` in `open_orders`. Both cancelled with 202.
- **Not probed:** an instrument or account where 10371 does not fire, so whether TWS echoes
  `conditionsIncludeOvernight`, is still open.

### `outside_rth` draws 2109 where TWS ignores it

*Live 2026-11-30 12:47 UTC (Monday; CME, LSE and FX open, US stocks pre-market), paper TWS, server
223; `outside_rth` true on MES LMT far from the market, AAPL LMT 1.00, VOD LMT 50, EUR.USD LMT
0.50, AAPL MKT and MES MKT.*

- MES LMT, VOD LMT, EUR.USD LMT, AAPL MKT and MES MKT drew 2109 "Order Event Warning:Attribute
  'Outside Regular Trading Hours' is ignored based on the order type and destination. PlaceOrder
  is now being processed." It came before the open-order frame, then the usual open-order and
  status frames (`Submitted` or `PreSubmitted`).
- AAPL LMT 1.00 in the US pre-market drew no notice and went `Submitted`.
- All six orders went on working (open lists `Submitted` or `PreSubmitted`; MES MKT filled), so
  2109 is an advisory.
- **Not probed:** other venues; `outside_rth` during US RTH.

### Combo (BAG) executions on an MES calendar spread

*Live 2026-11-30 12:46 UTC (Monday; CME open), paper TWS, server 223; BAG on CME with legs MESZ6
Buy and MESH7 Sell, BUY 1 MKT then SELL 1 MKT, then `reqExecutions` for MES. The shape matches the
ES combos of #1275; this entry records what differs or adds.*

- Buy, in ms after the send (`ExecutionData` with request id -1):

  ```text
  +1572  ExecutionData BAG conid 362869532, Bought 1 @ -68.35, sec type Spread, exec id ...1265.01.01
  +1573  O S Filled (avg -68.35)
  +1577  ExecutionData MESH7 (conid 840227391) Sold 1 @ 7409.35,  exec id ...1265.02.01
  +1579  ExecutionData MESZ6 (conid 815824257) Bought 1 @ 7341,    exec id ...1265.03.01
  +1594  Commission ...02.01 0.61 USD    +1596  Commission ...03.01 0.61 USD
  ```

- The BAG's price is the net: 7341 - 7409.35 = -68.35. The BAG execution carried the contract id
  362869532, not the 16472979 that #1275 records for ES calendars on CME, so the placeholder id
  differs by product, not only by exchange.
- The sell followed the same order, with execution ids `...1268.01`, `.02` and `.03`: BAG Sold 1
  @ -68.5, MESH7 Bought @ 7409.25, MESZ6 Sold @ 7340.75, with realized pnl on the two leg reports
  (-0.72 and -2.47).
- `reqExecutions` returned the BAG and leg executions and the leg commissions only.
- Two fills showed no commission report for the BAG, no corrected report, and no leg before its
  BAG execution.
- **Not probed:** a corrected report; legs of ratio 2; SMART-routed futures combos.

### Held orders: listings, cancel sequence, other clients, release

*Live 2026-11-28 weekend, paper TWS, server 223; AAPL BUY 1 LMT 1.00 with `transmit` false, one
client id and a second one. The TWS run of [Held orders survive a reconnect](#held-orders-survive-a-reconnect)
(Gateway) and of the Held row of [Cancel refusals](#cancel-refusals).*

- A held order gets no status or `openOrder` frame, and is absent from the open, all-open and
  completed order listings requested 3 s after the placement. A listing sent sooner can draw a
  status on server 228 (below).
- Its cancel draws OrderStatus Cancelled, then 202, then 161, all in the same millisecond. The
  `cancel_order` subscription ends on the 202, so the 161 does not reach it:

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

- During an internet cut (*live 2026-11-28 weekend, paper TWS, server 223; 5-minute Wi-Fi cut;
  #1315*): a held order placed before the cut and cancelled 2 s after the 1100 answered
  Cancelled, 202 and 161 at once, as with the link up. One placed after the 1100 was named in a
  1104, and its cancel 3 s later drew 10147. After the 1102 neither was in an open-orders,
  all-open-orders or completed-orders reply:

  ```text
  22:32:13.105 [updates/placer] status order 71000023 Cancelled perm=177518165 client=9873
  22:32:13.105 [updates/placer] notice code=202 req=71000023 "Order Canceled - reason:Order was discarded."
  22:32:13.105 [updates/placer] notice code=161 req=71000023 "Cancel attempted when order is not in a cancellable state.  Order permId =177518165"
  22:32:13.107 [notice/placer] code=1104 req=- "Pending to create 1 orders: 71000024" pending_ids=[71000024]
  22:32:16.110 [updates/placer] notice code=10147 req=71000024 "OrderId 71000024 that needs to be cancelled is not found."
  ```

- **Not probed:** a Gateway restart; on IB Gateway, everything here but the reconnect
  ([Held orders survive a reconnect](#held-orders-survive-a-reconnect)); client id 0.

*Live 2026-12-29 08:55-09:05 UTC (Tuesday, before US regular hours), paper TWS 10.54, server 228;
AAPL BUY 1 LMT 1.00 with `transmit` false; raw frames.*

- A held order left alone for 8 s drew no frame (7 of 7). Listings requested from then on, on the
  same connection or a new one, named none of them.
- A `reqOpenOrders` or `reqAllOpenOrders` sent within 100 ms of the placement drew, in 7 of 9
  cases, an OrderStatus for the held order: `ApiPending`, perm id 0, with no `openOrder`. The
  status reaches the `place_order` subscription as well as the listing.

  ```text
  09:01:16.630 placeOrder 3, then reqOpenOrders
  09:01:16.731 status 3 ApiPending filled=0 remaining=1 perm=0
  09:01:16.731 openOrderEnd
  ```

- The same listings sent 150 ms or 1 s after the placement drew nothing (3 of 3), and a later
  listing did not repeat the status.
- Another client id's `reqAllOpenOrders` sent right after the placement (1 case) and
  `reqCompletedOrders` (2) drew no status.
- The cancel answers as above, also after an `ApiPending`: Cancelled, 202, 161, then 10148 for a
  second cancel.
- **Not probed:** server 223 with a listing sent at once; delays between 100 and 150 ms; why 2 of
  9 drew nothing.

### Orders held for a precaution: `ApiPending` with 354 or 383

*Live 2026-12-29 13:44 and 15:45 UTC (Tuesday), paper TWS 10.54, server 228; "Bypass Order
Precautions for API Orders" off; AAPL BUY 2 LMT 1.00 over a stock size limit of 1, and MES BUY 1 LMT
2% below the market without a MES market data subscription.*

- Each order drew status `ApiPending` with perm id 0, then an error under its order id: 383 "...
  size exceeds the Size Limit of 1." for AAPL, and 354 "You are trying to submit an order without
  having market data for this instrument." for MES.
- Neither order was seen to go past `ApiPending` before its cancel: the open orders request listed
  each with that status. For MES no window opened.
- The cancel drew `Cancelled` with a perm id, then 202 "Order was discarded" and 161, as for a held
  order (`transmit` false). The MES order did not work in the next 3 minutes, and a second cancel
  then drew 10148 "state: Cancelled".
- These replies differ from those of the orders that [worked after
  `ApiCancelled`](#tws-can-work-an-order-after-its-cancel-drew-apicancelled), whose cancels drew
  perm id 0 and no 202.
- **Not probed:** whether either order can appear later than that (the orders that worked after
  `ApiCancelled` were found more than 2 hours after their cancels); the AAPL order after its cancel;
  other precautions; a TWS restart while such an order is held; IB Gateway; live accounts.

### Short sales: locate hold and `not available for short sale`

*Live 2026-11-30 14:19-14:43 UTC (Monday; US stocks pre-market until 14:30, then regular hours),
paper TWS, server 223; delayed data, generic tick 236. Raw captures. Three scans of about 140 symbol
requests returned 80 `Shortable` ticks (tick type 46).*

- **Ticks**: 74 `Shortable` ticks read 3 (`ShortableShares`, tick type 89, came with them: WOLF
  22,377; OCGN 55,285; BKKT 58,071; EOSE 125,283). 6 read 2 with no share count (SPCE, BYND, LAES,
  AEHL, MNDR, JAGX). No symbol read 1 or 1.5.

| `Shortable`                     | Orders                                                                                              | Reply                                                                                                                                                                                                                                                                               |
| ------------------------------- | --------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 2 (SPCE, BYND, LAES)            | SELL 1 LMT and SELL 1 MKT on each (6 orders)                                                        | `Inactive` open-order and status frames at +99 to 174 ms, 201 "Order rejected - reason:The contract is not available for short sale.", `Inactive` again; absent from the open lists, `Cancelled` in the completed list; a cancel of the limit orders drew 10148 "state: Cancelled." |
| 3 (WOLF, OCGN, BKKT)            | SELL 1 LMT at 1.3 times the ask                                                                     | `PreSubmitted` or `Submitted`, no notice, listed `Submitted` in the open and all-open lists; a cancel drew `Cancelled` and 202 with an empty reason                                                                                                                                 |
| 3                               | SELL 1 MKT                                                                                          | `PreSubmitted` or `Submitted`, then `Filled`                                                                                                                                                                                                                                        |
| 3, size above `ShortableShares` | WOLF SELL 30,000 LMT (22,377 shares), OCGN SELL 100,000 LMT (55,285), a second WOLF SELL 30,000 LMT | 404 "Order held while securities are located." at +162, +332, and +388 ms, before any open-order frame; then `Submitted` with an empty `why_held`                                                                                                                                   |

- **Hold**: in the 90 s run (WOLF, id 19), polls at 15, 30, 45, 60, 75, and 90 s listed the order
  `Submitted` in the open and all-open lists. TWS sent no frame between the polls and the order was
  not in the completed list. A modify to 1,000 shares at 90 s drew one `Submitted` open-order frame,
  and the order stayed listed `Submitted`. The cancel drew `Cancelled` 86 ms later and 202 with an
  empty reason. So the 404 reports a hold, not a rejection: the library classifies it as a
  warning, and the `place_order` subscription goes on to the order's frames.
- **Other replies**: WOLF SELL 1,000,000 LMT drew `Inactive` frames and 201 "...Equity with Loan
  Value [...] must exceed the new total Initial Margin of [...]." No 399
  "Warning:" line, 10349, or 161 came in any case.
- **Not probed:** how a hold ends (none did in 90 s); a `Shortable` value of 1 or 1.5 (none among
  the 80 ticks); a market order above `ShortableShares`; 404 on IB Gateway (the run below met a
  funds refusal first).

*Live 2026-11-30 18:54-18:55 UTC (Monday; US regular hours), paper IB Gateway, server 226; raw
capture; delayed data, generic tick 236 read just before each order.*

- WOLF read `Shortable` 3 and `ShortableShares` 45,791; WOLF SELL 50,791 LMT 25.14 (1.3 times the
  ask) drew `Inactive` and 201 "Order rejected - reason:We are unable to accept your order. Your
  Available Funds are in sufficient [sic] to cover the change in the account's margin
  requirements…", no 404.
- OCGN read `ShortableShares` 300,595; OCGN SELL 150,000 LMT 0.9035, below that count, drew the same
  201. The account's funds refused both orders, so the locate check was not reached.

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
- A refused middle child does not stop the chain (*live 2026-12-28 21:46 UTC, paper TWS, server
  228; EUR.USD BUY 20000 LMT held, then a held child STP with an unknown `algo_strategy`, then a
  child LMT with `transmit` true*). The STP drew 439 and was not created. The LMT released the
  rest: the parent went `Submitted` and the LMT child `PreSubmitted` with `why_held` "child", so
  the parent worked without its stop. `bracket_order` sends the take-profit
  before the stop-loss, and only the stop-loss transmits, so by the same rule a refused take-profit
  should leave the parent working with its stop and no take-profit (not probed).
- **Not probed:** id 0 on TWS; a child sent before its parent; a repeated id where the earlier
  order was already transmitted (a modify of a working order, see
  [Order ids are per client id](#order-ids-are-per-client-id)). Negative ids: see
  [Negative order ids](#negative-order-ids).

### Negative order ids

*Live 2026-11-30 12:04 ET (RTH), paper Gateway, server 226; client 7312, next valid id 1, AAPL BUY
1 LMT 1.00 with `transmit` true under ids -5, -1 and -1000, each then cancelled; #1392.*

- Each drew 103 "Duplicate order id: <id>" within 160 ms, with no OpenOrder or OrderStatus. The
  cancel drew 10147 (not found), `all_open_orders` listed nothing, and `reqIds` still returned 1:
  TWS created no order. The code is 103, not the 10149 that id 0 draws, which fits 103 for any
  id below the client's next valid id.
- The replies for -5 and -1000 carried the order id and reached `order_update_stream` and the
  cancel's subscription. Those for -1 arrived with id -1, TWS's "no id" value on error frames, so
  the crate routed them to `notice_stream` as unbound (`request_id: None`). The
  `cancel_order(-1)` subscription got no reply and ended only on the probe's 4 s deadline.
- TWS itself creates delta-neutral hedge children under negative ids (-2, -3, ...), and their
  frames route by those ids; see [VOL order with a delta-neutral hedge order type](#vol-order-with-a-delta-neutral-hedge-order-type).
  So a negative id names a real order there, and only -1 collides with the "no id" value.
- **Not probed:** TWS; a client whose next valid id is far above 1; `place_order(-1, ..)` (its
  replies route by the same id, so expected to wait the same way); cancel, status or modify of an
  existing negative-id order (a hedge child, or a manual order bound through `auto_open_orders`).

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

- **Not probed:** a global cancel of a PendingCancel order (the earlier 161 there left the order
  unchanged); a partly filled order; IB Gateway. A cancel of a filled order drew 10148, not 161
  ([Cancel refusals](#cancel-refusals)).

### Non-US orders outside and during the trading session

*Live 2026-11-24 22:03-22:17 UTC (SEHK, HKFE, TSE, OSE and KSE closed) and 2026-11-24
23:46 to 2026-11-25 04:07 UTC (in session and at lunch), paper TWS, server 223;
non-marketable limit orders, each cancelled after 5 to 10 s.*

| Order                                                                | Reply                                                                                                              | Cancel                                                                                                                                    |
| -------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------- |
| 700 SEHK BUY 100 LMT 320                                             | 399 "Warning: Your order will not be placed at the exchange until 2026-11-25 09:30:00 Hongkong", then PreSubmitted | Cancelled, 202                                                                                                                            |
| HSI future HKFE BUY 1 LMT 20000; HSI option `HSI25600L6` BUY 1 LMT 1 | the same 399 with `09:15:00 Hongkong`, PreSubmitted, then Submitted within 1.3 s                                   | Cancelled, 202                                                                                                                            |
| HSI futures option `PHS25600L6` BUY 1 LMT 1                          | 399 with `09:15:00`, PreSubmitted twice                                                                            | Cancelled, 202                                                                                                                            |
| N225M future OSE.JPN BUY 1 LMT 40000                                 | PreSubmitted, no 399                                                                                               | Cancelled, 202                                                                                                                            |
| 7203 SMART BUY 100 LMT 2000                                          | Submitted, no 399                                                                                                  | Cancelled, 202                                                                                                                            |
| K200 future KSE BUY 1 LMT 300                                        | nothing in 5 s                                                                                                     | nothing in 5 s; `PendingCancel` in `all_open_orders` 21 s after placing; at 22:17 a second cancel drew 10147 and no open order was listed |

- The 399 carries a `Warning:` line and the order goes on, so it is a warning, not a rejection.
  The time is the exchange's next open in its own zone, as text.
- HKFE orders reached `Submitted` while the exchange was closed: `Submitted` does not mean the
  order is at the exchange.
- The KSE order neither acknowledged nor cancelled promptly, like the
  [weekend ES cancel](#weekend-cancel-of-a-presubmitted-es-order-wedges-in-pendingcancel), and
  cleared without a terminal status reaching the probe.
- The same orders while the venue traded or was at lunch (2026-11-25, each cancelled after 10 s):

  | Order                                                   | Session                                           | Lunch break                                          |
  | ------------------------------------------------------- | ------------------------------------------------- | ---------------------------------------------------- |
  | 700 SEHK BUY 100 LMT 320 (last 344)                     | 01:36 UTC: PreSubmitted, no 399                   | 04:05: PreSubmitted, no 399                          |
  | HSI option `HSI25600L6` BUY 1 LMT 1                     | 01:36: Submitted                                  | 04:05: Submitted                                     |
  | HSI future BUY 1 LMT 20000                              | not run (connection timed out)                    | 04:07: Submitted                                     |
  | 7203 SMART BUY 100 LMT 2000                             | 00:01: PreSubmitted                               | 02:35: PreSubmitted; 03:35 after lunch: PreSubmitted |
  | K200 future BUY 1 LMT 700; N225M future BUY 1 LMT 50000 | 23:46 (day session): Submitted, cancelled at once |                                                      |

- No 399 came during a session or a lunch break. The SEHK and TSE stock orders stayed
  PreSubmitted with an empty `why_held` while their venue traded, and 7203 had been Submitted at
  22:03 when TSE was closed, so neither status tells whether the order is at the exchange.
- Distance from the market decides the SEHK status (06:25, bid 339, ask 339.2): BUY 100 LMT 336
  and LMT 330 went PreSubmitted, then Submitted 0.2 s later; LMT 320 stayed PreSubmitted, and so
  did 7203 LMT 2000 again. Inferred: IB holds a limit that far from the market without sending
  it on, and says so in no field.
- **Not probed:** fills; marketable orders; orders during the SEHK closing auction.

### Auction orders on SEHK and TSE

*Live 2026-11-24 22:04-22:06 UTC (both closed), paper TWS, server 223.*

| Order                 | 700 SEHK                                                                                             | 7203 SMART (JPY)                                                                                 |
| --------------------- | ---------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------ |
| LMT, `tif` OPG (LOO)  | Inactive, 201 "The time-in-force OPG is invalid for this combination of exchange and security type." | not run (connection timed out)                                                                   |
| MKT, `tif` OPG (MOO)  | not run (connection timed out)                                                                       | Submitted; cancelled                                                                             |
| MOC                   | 387 "Unsupported order type for this exchange and security type."                                    | no frame in 5 s; `PendingSubmit` in `all_open_orders`; cancelled (PendingCancel, Cancelled, 202) |
| LOC                   | 387                                                                                                  | as MOC                                                                                           |
| MTL or LMT, `tif` AUC | Inactive, 201 "The time-in-force AUC is invalid ..."                                                 | Inactive, 201 (MTL)                                                                              |

- The unsupported time in force drew an Inactive status before the 201, as the other 201s in
  [Order rejected with 201](#order-rejected-with-201-events-and-listings) did; the unsupported order
  type drew 387 with no status.
- The 7203 MOC and LOC orders sat in `PendingSubmit` with no frame on their `place_order`
  replies while two other connections in the same minute timed out at the handshake, so the
  silence may be TWS load rather than the order type.
- **Not probed:** SEHK's closing auction order types (`tif` AUC was refused; no other type
  tried), TSE MOC and LOC during a session.

### Crypto orders on PAXOS: time in force and cash quantity

*Live 2026-11-25 11:01-11:03 UTC, paper TWS, server 223; BTC.USD (`CRYPTO`, PAXOS), BUY limits at
1000 and SELL limits at 1000000, 0.01 BTC or 10 USD. This TWS login has no crypto trading
permission, so an order that passes every other check is rejected for that.*

| Order                                                             | Reply                                                                                                |
| ----------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------- |
| BUY LMT, `tif` DAY or GTC                                         | Inactive, 201 "The crypto buy order must be Minutes or IOC."                                         |
| BUY LMT, `tif` IOC or `Minutes`; SELL LMT, `tif` DAY or `Minutes` | Inactive, 201 for the missing permission                                                             |
| BUY LMT or BUY MKT, `tif` FOK                                     | 10052 "Invalid time in force:FOK", no open order or status                                           |
| SELL LMT, `tif` FOK                                               | Inactive, 201 "The time-in-force FOK is invalid for this combination of exchange and security type." |
| BUY MKT `Minutes` with cash quantity; SELL MKT DAY                | Inactive, 201 "The crypto MKT order must be IOC."                                                    |
| BUY MKT IOC with a quantity and no cash quantity                  | 10289 "You must set Cash Quantity for this order", no open order                                     |
| BUY MKT IOC with cash quantity 10; SELL MKT IOC with a quantity   | Inactive, 201 for the missing permission                                                             |
| BUY LMT `Minutes` or SELL MKT IOC with cash quantity 10           | 10244 "Cash Quantity cannot be used for this order", no open order                                   |

- A crypto BUY order takes only IOC or `Minutes`, a market order only IOC, and FOK was refused on
  every order tried (BUY LMT, BUY MKT, SELL LMT). A market BUY needs a cash quantity; BUY LMT
  `Minutes` and SELL MKT IOC refused one (SELL LMT with a cash quantity was not tried).
- `Minutes` was sent as the order's `tif` text, and TWS echoes it on the open order. It decodes as
  `TimeInForce::Minutes` (#1314). IB cancels an unfilled `Minutes` order after 5 minutes; this
  run could not observe that, as every order was rejected.
- The open order and the Inactive status came before the 201 in all 21 orders that drew both,
  0.1 to 33 ms apart; the open order and status were then sent again.
- The 10052, 10289 and 10244 refusals came within 4 ms, with no open order: these orders are not
  in completed orders either. Each order that drew a 201 is in `completed_orders` with its order
  id and perm id, status `Cancelled`, and `completed_status` "Rejected by System:" followed by
  the 201 text. A market order shows the price cap IB set (`lmt` 58796.25 on a SELL, 58798 on a
  10 USD BUY, whose quantity became 0.00017006).
- **Not probed:** fills and the 5-minute cancel of a `Minutes` order (needs crypto permission);
  ZEROHASH; other crypto symbols; GTD and OPG.

### Cash quantity

*Live 2026-11-23 23:18-23:20 UTC (US stocks closed, EUR.USD trading) and 2026-11-24 16:28-16:31
UTC (US regular hours), paper TWS, server 223; EUR.USD on IDEALPRO; #1273.*

- **EUR.USD**: `cash_qty` 1000 with quantity 0 was accepted on MKT BUY, MKT SELL, LMT BUY (0.9)
  and LMT SELL (1.5). TWS echoed a quantity estimate of 1100.39 and sent 399 "Order Message: SELL
  1,000 USD EUR.USD Forex Warning: ... below the EUR 20000 IdealPro minimum ..." for the BUY, which
  states the order as its USD leg.
- **`Filled` with `remaining` above 0**: the two market orders filled 916.88 and 917.09 EUR. The
  first reported OrderStatus `Filled` with `filled` 916.88 and `remaining` 183.51, measured
  against the echoed estimate. This is the exception to
  [`filled` / `remaining` always sent](#orderstatus-filled--remaining-always-sent), where `Filled`
  carries `remaining` 0.
- **Full sequence, US hours** (EUR.USD MKT BUY, `cash_qty` 1000): 399 (the USD leg warning,
  twice), OpenOrder `PreSubmitted` with quantity 1093.82; OrderStatus `PreSubmitted` with `filled`
  911.41 and `remaining` 182.41 before any execution; the ExecutionData (911.41 EUR at 1.0972);
  `Submitted`; `PendingCancel`; `Filled` with `filled` 911.41 and `remaining` 182.41; OpenOrder
  with the 2 USD commission; the report. TWS cancels the rest of the estimate, and `Filled` keeps
  the cancelled remainder in `remaining`.
- The 911.41 EUR could not be sold by quantity: a new order for a fractional EUR quantity (0.21)
  without `cash_qty` drew 10318 "This order doesn't support fractional quantity trading". A SELL
  with `cash_qty` 1000 sold 911.57, and a BUY with `cash_qty` 0.18 bought 0.16 (`remaining` 0.04
  after `Filled`). A cash quantity that is not a multiple of 0.01 draws 10317 (see
  [order rejections](#order-rejections-outside-the-200-399-band)).
- **Other security types**: AAPL on every order type and side tried, and an AAPL option and ESZ6
  on LMT BUY, drew 10244 and were not created; see
  [order rejections](#order-rejections-outside-the-200-399-band). For BTC on PAXOS a market BUY
  passes the 10244 check (then 201 for its time in force or the missing crypto permission) and
  the other orders tried do not; see
  [crypto orders on PAXOS](#crypto-orders-on-paxos-time-in-force-and-cash-quantity).
- **Not probed:** an account with fractional-share or crypto trading permission; other currency
  pairs; other order types on EUR.USD.

### `why_held` values

*Live 2026-11-23 23:13-23:21 UTC (US stocks closed, EUR.USD trading), paper TWS, server 223;
#1273. Values seen elsewhere in this file are linked.*

| `why_held`         | When                                                                                              |
| ------------------ | ------------------------------------------------------------------------------------------------- |
| `trigger`          | a simulated EUR.USD TRAIL or TRAIL LIMIT, `PreSubmitted` until cancelled                          |
| `child`            | a child order waiting on its parent ([linked orders](#linked-orders-a-repeated-id-and-order-id-0), [delta-neutral hedge](#vol-order-with-a-delta-neutral-hedge-order-type)) |
| `child,trigger`    | a child STP waiting on its parent ([linked orders](#linked-orders-a-repeated-id-and-order-id-0))  |
| empty              | the cancel's `Cancelled` status of the trailing stop; an order TWS held for a locate               |

- The value is a comma-joined list (`child,trigger`), not a single token.
- IB documents `locate` for a short sale waiting for shares; it was not seen. An order TWS held
  for a locate drew notice 404 "Order held while securities are located." and went `Submitted`
  with an empty `why_held` (see [short sales](#short-sales-locate-hold-and-not-available-for-short-sale)).
  Watch for 404, not `why_held`.
- Short sales of 1 share (LMT 9999, outside RTH, no position) of BYND, GME, CVNA, SPCE, UPST and
  LCID went `PreSubmitted` or `Submitted` with an empty `why_held` and no `Inactive` status. During
  RTH, BYND and SPCE (`Shortable` 2) were rejected with 201, so off-hours TWS had not yet run the
  short-sale check; this run says nothing about `locate`.
- **Not probed:** a `locate` value on any account; live accounts.

### OCA groups

*Live 2026-11-25 19:12-19:14 UTC (US RTH), paper TWS, server 223; AAPL limits far below the
market, EUR.USD market orders.*

- Cancelling one member cancels the others: with two AAPL BUY limits in one group (`ocaType` 1),
  a cancel of the first sent the second `PendingCancel`, then `Cancelled` with 202, on its own
  stream; `all_open_orders` no longer listed it.
- A member placed after another member filled is rejected: EUR.USD BUY 20,000 MKT in a group
  filled at once; a second BUY 20,000 MKT in the same group went `Inactive`, then drew 201 "Order
  rejected - reason:OCA group is already filled" (also counted in [Order rejected with
  201](#order-rejected-with-201-events-and-listings)).
- A caller-named group sent with no `ocaType` (`OcaType::None`) is accepted and echoed as
  `ocaType` 3, the same as a group sent with 3 (live 2026-12-02 00:27 ET, paper Gateway, server
  226; two AAPL BUY 1 LMT at $1 per group, `PreSubmitted`). So `submit_oca_orders` rejects
  `OcaType::None` (#1361).
- Cancelling one member cancelled the other for `ocaType` 2 and 3 as for 1, and for a group sent
  with no type (same 2026-12-02 run): the other member went `PendingCancel`, then `Cancelled` with 202; a cancel of it
  then drew 10148 "state: Cancelled". The echoed type doesn't change on a cancel.
- **Not probed:** a fill under `ocaType` 2 or 3, or with no type (whether TWS cancels or reduces
  the others). The only fill seen so far is the `ocaType` 1 case above.

### Bracket child quantity follows the parent

*Live 2026-11-25 19:12 UTC (US RTH), paper TWS, server 223.*

- Parent AAPL BUY 1 LMT with `transmit=false`, then a child SELL 5,000,000 LMT with `parent_id` set
  to the parent and `transmit=true`: TWS echoed the child with `totalQuantity` 1 and `remaining` 1,
  `PreSubmitted` with `whyHeld` `child`, and no error. The child released the parent, which went
  `Submitted`.
- So TWS cuts a child larger than its parent to the parent's quantity without telling the
  caller. Compare the echo with what was sent. Release and parent cancel: [Linked orders, a
  repeated id, and order id 0](#linked-orders-a-repeated-id-and-order-id-0).
- **Not probed:** a child smaller than its parent; a stop or other child order type; IB Gateway.

### Modify and directed routing refusals

*Live 2026-11-25 19:13 UTC (US RTH), paper TWS, server 223; AAPL BUY 1 LMT far below the market.*

| Request                                                        | Reply                                                                               |
| -------------------------------------------------------------- | ----------------------------------------------------------------------------------- |
| Modify a working SMART order with the exchange changed to ARCA | 105 "Order being modified does not match original order." The order kept working, as for the side and contract changes in [Refused modifies](#refused-modifies-leave-the-order-working). |
| Modify the same order's price, exchange unchanged              | `PreSubmitted`, `Submitted`                                                         |
| New order directed to LSE, which does not list AAPL            | 200 "No security definition has been found for the request"                         |
| New order directed to IEX                                      | `PreSubmitted`, `Submitted`, no 10311                                               |


- The cancels of the order rejected with 200 (10147) and of an order cancelled 3 s before (10148)
  drew the replies in [Cancel refusals](#cancel-refusals).
- 10311 ("This order will be directly routed to ...") did not appear. Whether it fires depends on
  the TWS API precautionary setting
  ([Orders TWS discards](#orders-tws-discards-461-and-10311)).
- **Not probed:** a modify that changes the exchange of a held order.

### Option orders acknowledged late

*Live 2026-11-25 19:14 UTC (US RTH), paper TWS, server 223; AAPL 2026-12-18 245 call (deep in the
money) BUY 1 LMT 0.05.*

- The order's own stream received nothing from TWS for 13.1 s, then an `OpenOrder` past
  `PendingSubmit` (`PreSubmitted` or `Submitted`; the log does not say which). Before that,
  each `all_open_orders` request (at 5 s and 10 s) listed the order as `PendingSubmit`, and that
  reply also reached the order's stream as an `OpenOrder` and an `OrderStatus` `PendingSubmit`.
- A second order cancelled 3.5 s after placing went `PendingCancel` 1.7 s after the cancel, then
  `Cancelled`.
- **Not probed:** option orders on IB Gateway or a live account; other option roots; a re-run that
  logs the status of the first frame after 13 s.

### The `account` field of a new order is not checked

*Live 2026-11-30 15:16-15:19 UTC (Monday; US regular hours), paper TWS, server 223; a single-account
login; raw capture. Orders sent alone, watched 3.5 s, then cancelled.*

- AAPL BUY 1 LMT 1.00 was accepted (`PreSubmitted`, then `Submitted`, no notice) with `account` set
  to a code of the paper form that belongs to no login, to the login's own code in lower case, to
  the own code plus a trailing space, to a 3-character code, and to `ALL`. MES BUY 1 LMT with the
  unknown code was accepted as `Submitted`. The unknown code on a held AAPL order, released 2 s
  later, was accepted as `Submitted`. That is 7 orders with an account value that is not the
  login's, none refused.
- An unknown `clearing_account` on AAPL BUY 1 LMT 1.00 was accepted too (`PreSubmitted`, then
  `Submitted`).
- **Not probed:** multi-account (FA) logins; live accounts; the account booked on a fill, since
  none of these orders filled.
