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
- **Not probed:** a longer gap, a different client id, a gateway restart, TWS (vs Gateway), and
  whether re-sending with `transmit=true` releases a held order.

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

### Cancel replies, and a cancel that races a fill

*Live 2026-11-23 23:56Z off-hours, paper TWS, server 223; AAPL BUY 1 LMT 1.00 (PreSubmitted),
and EUR.USD BUY 20,000 MKT cancelled right after placing.*

- Resting order: `cancel_order` drew `OrderStatus` `Cancelled` and then error 202 ("Order
  Canceled - reason:"), both on the order id, within 0.2 s. No `PendingCancel` status came first.
- Market order cancelled at once: `OrderStatus` `PendingCancel`, then the fill
  (`ExecutionData`, request id -1), `OrderStatus` `Filled`, and the commission report. The cancel
  lost the race; no 202 or other error followed.
- **Not probed:** a partial fill followed by a cancel of the rest, and a cancel during RTH.

### Modifying an order

*Live 2026-11-24 off-hours (04:25-04:36 ET), paper TWS, server 223; EUR.USD BUY 20,000 LMT 0.95
(Submitted), modified with `place_order` on the same id; #1282.*

| Modify sent                                                       | Reply                                                                                |
| ----------------------------------------------------------------- | ------------------------------------------------------------------------------------ |
| limit 0.95 -> 0.96; quantity 20,000 -> 25,000; `DAY` -> `GTC`     | OpenOrder and OrderStatus Submitted (once or twice) with the new terms, same perm id |
| only `order_type` and `lmt_price` set (quantity 0)                | 321 "... The size value cannot be zero"                                              |
| action BUY -> SELL; contract EUR.USD -> GBP.USD                   | 105 "Order being modified does not match original order."                            |
| order type LMT -> STP                                             | 329 "Order modify failed. Cannot change to the new order type.STP"                   |
| id of a cancelled, filled (MKT) or rejected (201, Inactive) order | 104 "Cannot modify a filled order."                                                  |
| id of an order TWS had not acknowledged yet                       | 103 "Duplicate order id: 5"                                                          |

- Every refusal carried the order id, came with no status, and left the order working with its
  earlier terms (`open_orders` right after). A second cancel of a cancelled order drew 10148.
- **Held order** (`transmit` false): the place and a modify with a new price drew no frames and
  `open_orders` did not list it. The modify that set `transmit` released it with the newest price
  (Submitted).
- **Another client**: client 209 sending client 208's working order id placed a second, separate
  order (another perm id, both listed by `all_open_orders`); its cancel of that id before then drew
  10147.
- **Slow acknowledgment**: in one run TWS took 7 s before the OpenOrder of a new order, and in
  another sent none; modifies sent meanwhile drew 103, and the unanswered order's cancel
  drew OrderStatus ApiCancelled with perm id 0.
- **Subscriptions**: with every subscription on an order id receiving its frames (#1282), a
  refused modify's error ends the modify's own subscription and reaches the earlier `place_order`
  subscription as a notice, which keeps receiving the order's frames (201, 104 and 434 on
  2026-11-24 during US hours, on the build with #1282). On 6.0-dev before #1282, each
  `place_order` or `cancel_order` on the id replaced the earlier subscription's route: on the
  async client that subscription ended at once; on the blocking client (read from the code,
  not run) it kept a sender of its own for the cancel notification, so it stopped receiving
  and its `next()` blocked. A refused modify then ended its own subscription, leaving none.
- **Partly filled order** (*live 2026-11-24 16:14-16:21 UTC, US market open, paper TWS, server
  223; MSFT BUY LMT at or above the ask, modified with `place_order` on the same id after the
  first partial fill*):

  | Modify sent                                    | Reply                                                                       |
  | ---------------------------------------------- | --------------------------------------------------------------------------- |
  | limit to 480 (below the market), filled 100    | OpenOrder with the new price, status `PendingSubmit`, then `Submitted`      |
  | quantity 2000 -> filled + 100                  | OpenOrder and OrderStatus `PreSubmitted`, then `Submitted`, `remaining` 100 |
  | quantity below the filled quantity             | 355 "Order size does not conform to market rule." under order id 0          |
  | quantity equal to the filled quantity          | 434 "The order size cannot be zero." on the order id                        |
  | limit change while the order was still filling | fills at the old price, status `PendingSubmit`; once `Filled`, 201          |

  - The quantity is the order's total, filled shares included: after 2000 -> 299 with 199
    filled, the cancel reported `filled` 199 and `remaining` 100.
  - The 355 frame carried order id 0 (raw capture), so it reached no subscription on the
    order, only `order_update_stream`; the order kept its quantity. The 434 reached the
    modify's subscription as an error and the earlier `place_order` subscription as a notice.
  - Modify overtaken by fills: the OpenOrder that answered the modify echoed the new price with
    status `PendingSubmit` while seven more fills at the old price (493.45 to 493.47 against a
    new limit of 480) completed the order; after `Filled` came 201 "Order rejected -
    reason:Order is already filled" on the order id, and further modifies drew 104.
- **Not probed:** a modify of a partly filled order's limit back into the market; IB Gateway;
  futures orders.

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
- A held order that TWS lost in a restart draws 10147 as well (live 2026-11-29 07:07 UTC, Sunday,
  paper TWS, server 223; an automatic TWS restart at 07:07:00 UTC, the held order placed before it
  and cancelled after it on the same client id; #1315 records the run). The same session's held
  order that survived a 3 s client disconnect and reconnect drew Cancelled, 202 and 161 at
  07:04:15.153:

  ```text
  07:07:21.902 [order] order 71000037 cancel reply: error code=10147 req=71000037 "OrderId 71000037 that needs to be cancelled is not found." (ends the subscription)
  ```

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
client id and a second one.*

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
- **Not probed:** a TWS restart; IB Gateway; client id 0.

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

### Crypto orders on PAXOS: time in force and cash quantity

*Live 2026-11-25 11:01-11:03 UTC, paper TWS, server 223; BTC.USD (`CRYPTO`, PAXOS), BUY limits at
1000 and SELL limits at 1000000, 0.01 BTC or 10 USD. The account has no crypto trading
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

- A crypto BUY order takes only IOC or `Minutes`, a market order only IOC, and FOK is refused on
  every order. A market BUY needs a cash quantity, and every other order refuses one.
- The client sends `Minutes` as the order's `tif` text, and TWS echoes it on the open order. IB
  cancels an unfilled `Minutes` order after 5 minutes; this run could not observe that, as every
  order was rejected.
- The open order and the Inactive status came before the 201 in all 21 orders that drew both,
  0.1 to 33 ms apart; the open order and status were then sent again. A downstream run reported
  the 201 first in some orders, 0.1 to 0.7 s apart; this run did not reproduce it.
- The 10052, 10289 and 10244 refusals came within 4 ms, with no open order: these orders are not
  in completed orders either. Each order that drew a 201 is in `completed_orders` with its order
  id and perm id, status `Cancelled`, and `completed_status` "Rejected by System:" followed by
  the 201 text. A market order shows the price cap IB set (`lmt` 58796.25 on a SELL, 58798 on a 10 USD
  BUY, whose quantity became 0.00017006).
- Observed once, in a downstream run on 2026-11-25: an order with a refused time in force drew no
  frame at all for 55 minutes and then appeared in completed orders as rejected. Not reproduced
  here.
- **Not probed:** fills and the 5-minute cancel of a `Minutes` order (needs crypto permission);
  ZEROHASH; other crypto symbols; GTD and OPG.

### OCA groups

*Live 2026-11-25 19:12-19:14 UTC (US RTH), paper TWS, server 223; AAPL limits far below the
market, EUR.USD market orders.*

- Cancelling one member cancels the others: with two AAPL BUY limits in one group (`ocaType` 1),
  a cancel of the first sent the second `PendingCancel`, then `Cancelled` with 202, on its own
  stream; `all_open_orders` no longer listed it.
- A member placed after another member filled is rejected: EUR.USD BUY 20,000 MKT in a group
  filled at once; a second BUY 20,000 MKT in the same group went `Inactive`, then drew 201 "Order
  rejected - reason:OCA group is already filled".
- **Not probed:** `ocaType` 2 (reduce with block) and 3. Reported downstream the same day: type 2
  reduces the remaining members by the filled quantity, with block.

### Bracket child quantity follows the parent

*Live 2026-11-25 19:12 UTC (US RTH), paper TWS, server 223.*

- Parent AAPL BUY 1 LMT with `transmit=false`, then a child SELL 5,000,000 LMT with `parent_id` set
  to the parent and `transmit=true`: TWS echoed the child with `totalQuantity` 1 and `remaining` 1,
  `PreSubmitted` with `whyHeld` `child`, and no error. The child released the parent, which went
  `Submitted`.
- Cancelling the parent removed the child: `all_open_orders` listed neither afterwards.
- So TWS cuts a child's quantity to the parent's without telling the caller. Compare the echo with
  what was sent.

### Modify and directed routing refusals

*Live 2026-11-25 19:13 UTC (US RTH), paper TWS, server 223; AAPL BUY 1 LMT far below the market.*

| Request                                                        | Reply                                                                               |
| -------------------------------------------------------------- | ----------------------------------------------------------------------------------- |
| Modify a working SMART order with the exchange changed to ARCA | 105 "Order being modified does not match original order." The order kept working.   |
| Modify the same order's price, exchange unchanged              | `PreSubmitted`, `Submitted`                                                         |
| New order directed to LSE, which does not list AAPL            | 200 "No security definition has been found for the request"                         |
| New order directed to IEX                                      | `PreSubmitted`, `Submitted`, no 10311                                               |
| Cancel of the order rejected with 200                          | 10147 "OrderId 6 that needs to be cancelled is not found."                          |
| Second cancel of an order cancelled 3 s before                 | 10148 "OrderId 5 that needs to be cancelled cannot be cancelled, state: Cancelled." |

- 10311 ("This order will be directly routed to ...") did not appear because the TWS API
  precautionary setting allowed direct routes. With the setting off, a downstream adapter saw
  10311 for directed orders.
- Reported downstream the same day: 10147 for cancels of orders it had cancelled earlier. Not
  reproduced here: a second cancel within the session drew 10148.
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
- A downstream adapter reported delays from 1.5 s to 60 s on the same paper TWS. Treat an option
  order without an acknowledgement as pending, not lost.
- **Not probed:** option orders on IB Gateway or a live account; other option roots.

### Cash quantity

*Live 2026-11-23 23:18-23:20Z, paper TWS, server 223; EUR.USD on IDEALPRO and AAPL on SMART.*

- **EUR.USD**: `cash_qty` 1000 with quantity 0 was accepted on MKT BUY, MKT SELL, LMT BUY (0.9)
  and LMT SELL (1.5). TWS echoed a quantity of 1100.39 and sent 399 "Order Message: SELL 1,000 USD
  EUR.USD Forex Warning: ... below the EUR 20000 IdealPro minimum ..." for the BUY, which states
  the order as its USD leg. The market orders filled 916.88 and 917.09 EUR.
- **Filled with remaining above 0**: those fills reported OrderStatus `Filled` with `filled`
  916.88 and `remaining` 183.51, measured against the echoed estimate.
- **AAPL**: every `cash_qty` order drew 10244 and was not created: no OpenOrder or OrderStatus,
  and a `cancel_order` for the id drew 10147 "not found". A downstream rule that cash quantity
  works on MKT BUY orders only matches neither instrument: EUR.USD took every type and side,
  AAPL none.
- Cash quantity on EUR.USD must be a multiple of 0.01 (10317), and a quantity of 0.21 EUR without
  `cash_qty` drew 10318 "This order doesn't support fractional quantity trading".
- **US hours, by security type** (*live 2026-11-24 16:28-16:31 UTC, US market open, paper TWS,
  server 223*): AAPL stock (LMT BUY at 1.00 and MKT BUY), an AAPL option (LMT BUY), ESZ6 (LMT
  BUY) and BTC on PAXOS (LMT BUY) each drew 10244 within 0.2 s. BTC MKT BUY with `cash_qty` 100
  passed that check: TWS echoed a quantity of 0.001678 BTC and then rejected it with 201 "The
  crypto buy order must be Minutes or IOC"; with `tif` IOC, it echoed 0.00167857 BTC and a limit
  of 59579.75, then 201 for the account's missing crypto trading permission. BTC MKT SELL and
  LMT BUY with IOC drew 10244. So for crypto, cash quantity depends on the order type and side.
- **Filled cash-quantity order, US hours** (*EUR.USD MKT BUY, `cash_qty` 1000*): 399 (the USD
  leg warning, twice), OpenOrder `PreSubmitted` with quantity 1093.82; OrderStatus
  `PreSubmitted` with `filled` 911.41 and `remaining` 182.41 before any execution; the
  ExecutionData (911.41 EUR at 1.0972); `Submitted`; `PendingCancel`; `Filled` with `filled`
  911.41 and `remaining` 182.41; OpenOrder with the 2 USD commission; the report. TWS cancels the
  rest of the estimate, and `Filled` keeps the cancelled remainder in `remaining`. The 911.41
  EUR could not be sold by quantity (10318); a SELL with `cash_qty` 1000 sold 911.57 and a BUY
  with `cash_qty` 0.18 bought 0.16 (`remaining` 0.04 after `Filled`).
- **Not probed:** an account with fractional-share or crypto trading permission, other currency
  pairs, and other order types on EUR.USD.

### `why_held` values

*Live 2026-11-23 23:13-23:21Z, paper TWS, server 223.*

- A simulated EUR.USD TRAIL or TRAIL LIMIT order reported PreSubmitted with `why_held` "trigger"
  until cancelled. The cancel's Cancelled status carried `why_held` "".
- Short sales of 1 share (LMT 9999, outside RTH, no position) of BYND, GME, CVNA, SPCE, UPST and
  LCID went PreSubmitted or Submitted with `why_held` "" and no `Inactive` status. The paper
  account did not produce a "locate" hold off-hours.
- **Not probed:** short sales during RTH, a stock the account cannot borrow, and live accounts.

### Orders during an internet outage

*Live 2026-11-25 and 2026-11-26, and 2026-11-28 (weekend), paper TWS, server 223; AAPL BUY 1 LMT
1.00 resting PreSubmitted; Wi-Fi off 15 s, 2 min, 5 min and 20 min, router uplink unplugged 2 min;
orders placed 5 s after the cut, before TWS reported the loss, and 1.0 s after the 1100; #1300.*

- A resting order stayed PreSubmitted. At the 6-minute restore TWS re-sent `openOrder` and
  `orderStatus` for every open order 2 s before the 1102, unrequested.
- An order placed during the outage got ApiPending; with the 1100 TWS sent 1104 "Pending to
  create 1 orders: <id>". TWS never created it: no status, no error, absent from
  `reqOpenOrders`, and a later cancel drew 10147 "not found". 4 of 4 runs, the 20-minute one
  included (absent from all 25 open-order replies).
- An order placed 1.0 s after the 1100 was named in the next 1104, then rejected with 200 on its
  order id 1.0 s (20-minute run) and 21.0 s (uplink run) after it was placed; a later cancel drew
  10147:

  ```text
  12:01:13.627 code=1104 "Pending to create 2 orders: 55, 57"
  12:01:14.621 code=200 req=Some(57) category=OrderRejection "No security definition has been found for the request"
  12:27:13.169 code=10147 req=Some(57) "OrderId 57 that needs to be cancelled is not found."
  ```

- On 2026-11-28 two orders placed after the 1100 were created at the restore instead; see
  [Orders TWS names in 1104](#orders-tws-names-in-1104).
- A cancel sent 5 s later returned ApiCancelled within 1 ms.
- Held orders (`transmit` false), 2026-11-28: one placed before the cut and cancelled 2 s after
  the 1100 answered Cancelled, 202 and 161 at once, as with the link up. One placed after the
  1100 was named in a 1104, and its cancel 3 s later drew 10147. After the 1102 neither was in an
  open-orders, all-open-orders or completed-orders reply:

  ```text
  22:32:13.105 [updates/placer] status order 71000023 Cancelled perm=177518165 client=9873
  22:32:13.105 [updates/placer] notice code=202 req=71000023 "Order Canceled - reason:Order was discarded."
  22:32:13.105 [updates/placer] notice code=161 req=71000023 "Cancel attempted when order is not in a cancellable state.  Order permId =177518165"
  22:32:13.107 [notice/placer] code=1104 req=- "Pending to create 1 orders: 71000024" pending_ids=[71000024]
  22:32:16.110 [updates/placer] notice code=10147 req=71000024 "OrderId 71000024 that needs to be cancelled is not found."
  ```
- Resting orders survived two TWS restarts; see
  [TWS restart and reconnect](protocol.md#tws-restart-and-reconnect). A held order did not survive a
  third; see [Held and resting orders across a TWS restart](#held-and-resting-orders-across-a-tws-restart).
- **Not probed:** a fill during the outage; whether held and resting orders survive a restart
  that waits at the paper disclaimer; IB Gateway.

### Held and resting orders across a TWS restart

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

- The held order did **not** survive. Its cancel after the restart drew 10147, not the Cancelled,
  202 and 161 a live held order draws. A held order is in no list either way, so the lists do not
  tell the two cases apart; the cancel reply does:

  ```text
  07:07:21.894 [order] cancel order 71000037
  07:07:21.902 [order] order 71000037 cancel reply: error code=10147 req=71000037 "OrderId 71000037 that needs to be cancelled is not found." (ends the subscription)
  ```

- With TWS up, a held order survived a client disconnect and reconnect (3 s, same client id) in
  the same run, as [Held orders survive a reconnect](#held-orders-survive-a-reconnect) records for
  the Gateway: its cancel drew Cancelled, 202 and 161.

  ```text
  07:04:15.153 [order] order 71000033 cancel reply: status Cancelled filled=0 remaining=1 perm=779390446
  07:04:15.153 [order] order 71000033 cancel reply: notice code=202 req=71000033 "Order Canceled - reason:Order was discarded."
  07:04:15.153 [order] order 71000033 cancel reply: error code=161 req=71000033 "Cancel attempted when order is not in a cancellable state.  Order permId =779390446" (ends the subscription)
  ```

- This restart showed no paper disclaimer dialog (see
  [TWS restart and reconnect](protocol.md#tws-restart-and-reconnect)). The run settles that the
  held order is gone after a restart; the 10147 shows TWS no longer has the id, and the run does
  not show why.
- **Not probed:** a held order across a restart that waits at the paper disclaimer or needs a
  login; a restart on IB Gateway; whether re-sending the held order's id after the restart is
  accepted as a new order.
