# Protocol wire facts

Connection, request ids, cancels and end markers. Format: [README](README.md).

### Duplicate client id (326)

*Live 2026-10-26, paper Gateway, server 226; #1091.*

- Connecting with a client id already in use: after `start_api`, TWS sends exactly one frame, a
  protobuf Error (msg id 4, request id -1, code 326, "Unable to connect as the client id is
  already in use. Retry with a unique client id."). No NextValidId or ManagedAccounts. Socket
  closes ~0.7s later.
- A clean drop of the holder frees the id immediately.
- Half-open socket (simulated with a TCP proxy that closed the client side and held the TWS
  side 10s): each reconnect attempt got 326 until TWS closed its side, then the next attempt
  reconnected. So 326 is transient on reconnect (retry) and fatal on the initial connect.

### Request id range

*Live 2026-09-11, paper Gateway, server 220; #789, #912 (`REQUEST_ID_FLOOR` /
`REQUEST_ID_CEILING` in `src/client/ids.rs`).*

- Data frames (ContractData / End) echo every id tried: 0, 9000, 1<<24, 1<<30, i32::MAX-1,
  i32::MAX, -2, -1000, i32::MIN+1, i32::MIN.
- Error frames (code 200) echo all of those **except i32::MAX and i32::MIN**: field 1 arrives
  absent, decodes as -1, and the error cannot be routed. An allocator must stop at i32::MAX-1.
- `-1` is IB's NO_VALID_ID sentinel; the C# client does no sign validation.

### Cancel after a request-bound terminal error

*Live 2026-11-24 off-hours, paper TWS, server 223, sync and async; first sweep 2026-10-26, paper
Gateway; #1094, #1097, #1096.*

TWS reply to a cancel sent after the request already failed. Observed while the type still sent
the cancel; types whose code is verified here now skip it, so the reply no longer occurs for them.

| Request | Terminal error | Cancel reply |
| --- | --- | --- |
| market_data (stream and snapshot) | 200, 354, 10089, 10168 | 300 |
| realtime_bars | 200, 354, 420, 10089 | 300 |
| tick_by_tick | 200, 354, 10089, 10189, 10190 | 300 |
| market_depth | 200, 354, 10089 | 310 |
| market_depth | 10092 (no depth for the security type and exchange) | none |
| historical_data (subscribe / fetch) | 200, 162, 10314 | 366 "No historical data query found" |
| historical_data (subscribe_with_updates) | 200, 162, 321 | 366 ([65 s capture](#cancel-after-a-rejected-keepuptodate-historical-request)) |
| pnl | 321 | 10185 |
| pnl_single | 321 | 10186 |
| scanner | 162 (disabled scan code) | 365 |
| contract_details, historical_ticks | 200 | none |
| historical_ticks | 10299 | none |
| account_summary | 321 | none |

- 354, 10168 and 10189 came from a CME future and a US stock without real-time permission. The
  same ES market data request drew 10168 in one run and 354 in the next, minutes apart.
- 354 on tick-by-tick (*live 2026-12-30 05:56 UTC, off-hours in New York, paper Gateway, server
  228*): RY, SAP, VOD, BHP and 7203, each with `Last`, `AllLast`, `BidAsk` and `MidPoint`, on a
  connection that sent no market data type and on one set to delayed. Each of the
  40 requests drew 354, and each cancel, sent right after its refusal, drew 300. No tick came in the
  1 s after the cancel, but of these markets only Tokyo (7203) was in session. The other tick types
  were asked for only where `BidAsk` drew 354. Not probed: regular US hours; TWS; live accounts.
- 10190 came from a tick-by-tick request on a sixth instrument (*live 2026-12-29, paper TWS 10.54,
  server 228, 2 of 2*; [market-data.md](market-data.md#tick-by-tick-requests-are-limited-to-five-instruments)).
- A 300 does not prove the ticks stopped: on paper TWS 228, crypto on ZEROHASH, ZEROHASHE and OSL
  kept sending ticks after 10090, 354 and a cancel that drew 300
  ([market-data.md](market-data.md#ticks-can-go-on-after-10090-and-354)). The cancel the client
  skips after 354 would not have stopped them.
- 420 on realtime bars (*live 2026-11-24 17:47-17:48 UTC, US market open, paper TWS, server
  223, market data types real-time and delayed*): IBM `TRADES` ("Invalid Real-time Query:No
  market data permissions for NYSE STK ..."), ESZ6 `TRADES` ("... for CME FUT") and EUR.USD
  `TRADES` ("... No historical market data for EUR/CASH@FXSUBPIP Last 0"). No bar followed for
  that request id, and the cancel the client sent drew 300 "Can't find EId with
  tickerId:1500000001" 1 to 2 ms later, under both types. The same session's EUR.USD `MIDPOINT`
  bars streamed. With the delayed type, ESZ6 drew 354 instead and MSFT drew 10089 under both
  types (420 at 16:42 UTC). Market data, tick-by-tick and keep-up-to-date requests on these
  contracts drew 10089, 354, 162 or 321, never 420.
- `subscribe_with_updates` skips the cancel after 200 and 321 only. After 162 it still sends
  one: 162 also carries a pacing violation. Keep-up-to-date requests have since drawn that
  refusal
  ([market-data.md](market-data.md#one-second-bar-requests-are-refused-under-three-pacing-rules)),
  but what TWS answers to a cancel after it was not recorded. Realtime bars skip it after 420
  only for the two probed texts above: other 420 texts were not probed.
- The reply has no recipient; the transport logs `no recipient for error` at INFO. It does not
  reach `notice_stream()`. Cost: one wasted write and one log line.
- A cancel that draws no reply proves nothing either way, so those types keep cancelling.
- `positions_multi` / `account_updates_multi`: TWS accepts a made-up account (DU0000000) with
  no error, so no terminal error could be provoked.
- 10314 came from a 1975 end date (IB rejects that old a date), not a format problem.
- Skipping the cancel is opt-in per verified code (`StreamDecoder::rejection_ends_request`). A
  global skip was rejected: a code we treat as terminal may not end the request at TWS (10197
  on market data, after which TWS resumed the ticks in an internet outage; 10299 on historical
  bars, after which TWS sends the bars), and skipping would
  leak TWS resources.
- 10182 on a keep-up-to-date bar request: a cancel drew 366 in the 2026-11-26 runs; no cancel
  was written after a 10182 in the 2026-11-30 runs, so their reply is not observed; see
  [Keep-up-to-date bars after an internet
  cut](market-data.md#keep-up-to-date-bars-after-an-internet-cut).
- **During US hours** (*live 2026-12-01 10:07-10:10 ET, paper Gateway, server 226; raw request
  and cancel from a temporary test*): 354 on market data (SAP IBIS, 700 SEHK, VOD LSE, 7203
  TSEJ; stream and snapshot) → cancel 300 "Can't find EId" 70-250 ms later. 354 on market depth
  for stocks (IBM ARCA, SAP IBIS, 700 SEHK) → cancel 310 "Can't find the subscribed market
  depth". Both match the table above.
  - ES, IBM and MSFT streamed on this account, so none drew 354 or 10168. With
    the delayed type, SEHK, LSE and ASX streamed delayed quotes, while SAP and 7203 still drew
    354; 7203 then drew 10197 "No market data during competing live session" 2.5 s after the
    300.
  - Depth for AAPL on NASDAQ and IBM on NYSE: no frame and no error in 4 s, then the cancel
    drew 310. TWS dropped the request without an error. On SMART, AAPL and IBM drew 10092.
- **Not probed:** 10168 (no contract drew it); the cancel reply after 10197.

### Cancel after a rejected keepUpToDate historical request

*Live 2026-11-26 16:21-16:33 UTC (US Thanksgiving holiday; FX open), paper TWS, server 223, raw
requests; first run 2026-11-25 09:57-10:01 UTC off-hours, same server.*

- Raw `reqHistoricalData` with `keepUpToDate` true. After the error the request id was watched
  for 65 s with no cancel sent, then `cancelHistoricalData` went out under the same id:

  | Error | Request | Frames in 65 s after it | Cancel reply |
  | ----- | ------- | ----------------------- | ------------ |
  | 200 "No security definition has been found for the request" | ZZZZQX stock | none | 366 within 1 ms |
  | 162 "...No market data permissions for IBIS STK" | SAP on IBIS, 1 h `TRADES`, 1 day | none | 366 within 2 ms |
  | 162 "...invalid step: 1" | EUR.USD, 1 s `MIDPOINT`, 2 days | none | 366 within 1 ms |
  | 162 "...HMDS query returned no data: ESZ8@CME Trades" | ESZ8 and ESH9, 1 min `TRADES`, 1800 S | none | 366 within 2 ms |
  | 162 "...No historical market data for EUR/CASH@FXSUBPIP Last 3600" | EUR.USD `TRADES`, 1 h, 1 day | none | 366 within 4 ms |
  | 321 "Error validating request.-'D' : cause - Source price not supported with live updates" | AAPL `ADJUSTED_LAST` | none | 366 within 1 ms |
  | 10299 "Expected what to show is TRADES ...", then the same 321 at once | AAPL `AGGTRADES` | none after the 321 | 366 within 2 ms |

  The 162 texts start "Historical Market Data Service error message:".
- A 366 alone does not show that TWS ended a request: a cancel sent within ~1 ms of a 10299 on
  a crypto `TRADES` request drew 366 while the updates kept coming. Hence the 65 s watch.
- The first run (cancel 1.5 s after the error, 366 within 1 ms each) also covered 200 on 005930
  (KSE), 321 "End date not supported with live updates" (EUR.USD with an end date, which
  `subscribe_with_updates()` rejects before sending) and 321 for BTC `AGGTRADES`. The same
  requests with `keepUpToDate` false drew the same 200 and 162 errors and the same 366.
- Requests that streamed answered the cancel with 162 "API historical data query cancelled:
  <id>" instead: EUR.USD `MIDPOINT` (updates every ~5 s), and ESZ6 (CME) and 7203 (TSE)
  `TRADES`, whose bars came without a permission error and then no update or error for 12 to
  45 s.
- Pacing violation: not provoked. Three identical requests (EUR.USD `MIDPOINT`, 1 h bars) 0.3 s
  apart, and then eight for the same contract with different durations 0.15 s apart, were all
  served.
- `HistoricalDataFrame::rejection_ends_request` matches 200 and 321 under `keep_up_to_date`. 162
  still cancels, since its pacing-violation form is unchecked.
- **Not probed:** a pacing-violation 162; 354 on a historical request (no contract tried drew
  354); RTH. 10182 came only from internet cuts, in other runs; see [Keep-up-to-date bars after
  an internet cut](market-data.md#keep-up-to-date-bars-after-an-internet-cut).

### Cancel after a request TWS finished

*Live 2026-11-24 off-hours, paper TWS, server 223.*

- Snapshot market data (EUR.USD, BTC) ends with TickSnapshotEnd; no cancel is sent after it.
- historical_data `subscribe()` (EUR.USD, ES) ends with HistoricalDataEnd; no cancel.
- historical_ticks (EUR.USD midpoint) ends on the batch flagged done; no cancel.
- contract_details (AAPL) ends with ContractDataEnd; no cancel.
- Still-live requests answer the cancel without error: streaming market data, tick-by-tick and
  market depth on EUR.USD, account_summary after its End (the stream stays open), pnl. A
  `subscribe_with_updates()` historical request answers it with 162 "API historical data query
  cancelled".

### 10089 ends the request without an end marker

*Live 2026-11-24, paper TWS, server 223.*

10089 ends a market data, snapshot, realtime bars, tick-by-tick or depth request: nothing
follows it under any market data type, and a later cancel draws 300 (310 for depth). The
client ends the subscription on it and skips the cancel. Runs, the per-type matrix and what
was not probed: [market data type and permission notices](market-data.md#market-data-type-and-permission-notices).

### Cancel of a running historical bar request (162)

*Live 2026-11-05 off-hours, paper, server 226; #1167.*

- `historical_data(..).between(..).subscribe()` (keepUpToDate false, 300 days of hourly SPY
  bars, end date set), then `cancelHistoricalData` right after the request: within ~50 ms TWS
  sends Error 162 for the request id, "Historical Market Data Service error message:API
  historical data query cancelled: <id>". No bars and no HistoricalDataEnd. 3/3 runs, sync
  and async.
- So TWS confirms the cancel, and `cancel_and_drain` returns `Drained::Rejected` (162): the
  request is over at TWS. A cancel after the request already ended draws 366 instead (see
  [Cancel after a request-bound terminal error](#cancel-after-a-request-bound-terminal-error)).
- **Not probed:** a cancel that crosses bars already in flight, and RTH. Whether the 162 still
  follows when the bars were sent first is unverified.

### One-shot requests answer once

*Live 2026-10-26, paper Gateway, off-hours; #1107.*

- `calculate_option_price`, `calculate_implied_volatility`, `head_timestamp`,
  `histogram_data`, historical schedule: exactly one frame each, then nothing for 15s. Option
  computations do not stream.
- A cancel sent after the answer draws no error (option price, head timestamp, histogram):
  harmless, unneeded. The answer acts as a snapshot end.
- **Not probed:** WSH metadata (paper account gets 10276 "News feed is not allowed").

### End markers come after the initial dump only

*Live 2026-10-05, paper Gateway, single account, group "All"; PR #957 review. Diagnostics:
`integration/async/tests/end_markers.rs` (`#[ignore]`).*

- account_summary, account_updates, account_updates_multi, positions, positions_multi send End
  after the initial dump only. No End after fill-triggered pushes (~21s, ~61s) or the 3-minute
  periodic push (~241s). Never assume one End per push.
- **account_summary sends End twice** (group "All", 3/3 reproductions; recorder showed 1
  request, 2 AccountSummaryEnd frames on the wire, so not a routing bug):
  - regular tags only: rows, End, End
  - `$LEDGER:ALL` only: ledger block, End, the same ledger block, End
  - both: rows, ledger, End, ledger, End
  - One earlier 30s run showed 1 End, so not fully deterministic.
- account_summary pushes: 111 rows within one second; pushes are ≥40s apart. Pushes include
  unchanged values.
- After `cancel().await` (the protobuf cancel, as in C#), a third account_summary request on
  the same connection still got 322 (max 2) 10s later. The protobuf cancel is ineffective; the
  text form frees the slot
  ([accounts](accounts.md#ib-gateway-ignores-the-protobuf-account-summary-cancel), #1609).

### Data-farm notices

*Live 2026-11-13 (session not recorded), paper TWS, server 223; live 2026-11-14 weekend, paper Gateway,
server 226, connect burst plus a 30-min session (Sat 15:24–15:54 ET) with a forex quote and
connectivity flaps; #1209 (`FARM_CODES`, `Notice::data_farm` in `src/messages/notice.rs`).*

- Every farm notice is global (request id -1) and carries the farm name in its text. All but
  the inactive notice put it after a `:` with no space:
  - connect burst, TWS server 223: `2104 Market data farm connection is OK:usopt`,
    `2104 ...OK:usfarm`, `2106 HMDS data farm connection is OK:ushmds`,
    `2158 Sec-def data farm connection is OK:secdefnj`.
  - connect burst, Gateway server 226: `2104 ...OK:usfuture` (earlier run only),
    `2104 ...OK:usfarm`, `2106 ...OK:ushmds`, `2158 ...OK:secdefnj`.
  - connecting, Gateway 226, on the first EUR.USD quote: `2119 Market data farm is
    connecting:cashfarm`, then `2104 ...OK:cashfarm` in the same second.
  - broken, Gateway 226, during weekend flaps: `2103 Market data farm connection is
    broken:usfarm`, `2105 HMDS data farm connection is broken:ushmds`, `2157 Sec-def data farm
    connection is broken:secdefnj`. Each flap ran broken → 1100 → OK codes → `1102 ...restored
    - data maintained. All data farms are connected: usfarm; ushmds; secdefnj.`; 1100 can come
    before or after the broken codes.
- Inactive uses a `.` instead: `2108 Market data farm connection is inactive but should be
  available upon demand.cashfarm`, about 2.5 min after the cashfarm quote was cancelled. It
  arrived as two identical frames (both in the raw capture, so TWS sends it twice).
  `Notice::data_farm` parsed every notice above to the right kind, status and name.
- Gateway 226, 2026-12-01 RTH: `2108 Market data farm connection is inactive but should be
  available upon demand.usopt` (four times in one log), the same `.` form.
- **Not probed:** 2107 (HMDS inactive): `ushmds` stayed up through 30 min idle after one
  head-timestamp request. Farms other than those named above.
- Later: non-OK codes on TWS are settled in
  [Internet cut](#internet-cut-restore-notices-and-which-streams-resume): 2103, 2105 and 2157
  came on TWS 223. In the 5 runs that had an 1100 it followed the first broken notice by 1.2 to
  45.3 s; one run had broken notices and no 1100.

### Internet cut: restore notices and which streams resume

*Live 2026-11-30 (Monday, US regular hours, 17:47 to 19:44 UTC), paper TWS, server 223; internet
cut by switching Wi-Fi off; 6 runs of 4 API connections each; #1300.*

Each run held these requests open across the cut: market data, tick-by-tick, 5-second bars, and
1-minute keep-up-to-date bars on EUR.USD and BTC/PAXOS; EUR.USD depth; PnL; positions; account
updates; account summary. A resting AAPL order stayed in place. Times are UTC. N is seconds
after the internet returned.

| Run | Cut, measured | 1100 | 1102 (N) |
|---|---|---|---|
| A | 15 s planned, 19.1 s | none | none |
| B | 15 s planned, 19.1 s | 18:09:26.3 | 18:09:32.9 (30.9) |
| C | 2 min planned, 123.4 s | 18:15:07.4, 18:16:49.0 | 18:16:57.3 (22.5) |
| D | 6 min planned, 364.6 s | 18:23:40.8 | 18:29:40.1 (28.1) |
| E | 20 min planned, 1503.1 s | 18:37:21.4, 19:03:00.7, 19:03:37.8 | none |
| F | 20 min planned, 1205.6 s | 19:10:15.9 | 19:30:20.7 (63.6) |

- **Restore notice**: B, C, D and F ended in a 1102 "data maintained". A and E drew no restore
  notice. In A, six farms broke between N+1.1 and N+21.9 and each recovered within 1.5 s, with no
  1100. In E, no farm came back and no 1102 arrived in the 140 s between the internet returning and
  the end of the run; TWS showed the 1100 again 77 s and 114 s after the return.
- **Never seen**: 0 frames of 1101, 1104, or 2110 on any connection. Every connection stayed up:
  no socket close and no client-side connection-lost error.
- **1100 timing**: it followed the first 2103 or 2105 in the 5 runs that had an 1100, B to F (by 1.2 s in E, 3.3
  s in D, 24.5 s in B, 26.0 s in C, 45.3 s in F). In B the only 1100 came 24.2 s after the
  internet returned and 6.7 s before the 1102. In C a second 1100 came 14.2 s after the return.
- **1102 text**: B, C, and D read "All data farms are connected: ...". F listed two farms as not
  connected, and the streams on those farms stayed silent until each farm's own OK:

  ```text
  19:30:20.684 NOTICE code=1102 req=None msg="Connectivity between IBKR and Trader Workstation has been restored - data maintained. The following farms are connected: cashfarm; uscrypto; usfarm; usopt; euhmds; secdefnj. The following farms are not connected: cashhmds; ushmds."
  ```

Every stream kind resumed on its old request id, with no new request, in B, C, D, and F. First
item after the cut, in seconds after N:

| Stream | B | C | D | F |
|---|---|---|---|---|
| 1102 | 30.9 | 22.5 | 28.1 | 63.6 |
| 2104 cashfarm / uscrypto | 5.4 / 1.4 | 16.5 / 16.5 | 21.9 / 22.2 | 34.7 / 34.5 |
| 2106 cashhmds / ushmds | 0.7 / 0.8 | 16.4 / 16.2 | 22.8 / 22.6 | 87.7 / 92.7 |
| Market data EUR.USD / BTC | 5.5 / 1.5 | 16.7 / 16.7 | 22.2 / 22.7 | 34.9 / 34.7 |
| Depth EUR.USD | 30.7 | 16.8 | 22.4 | 35.1 |
| Tick-by-tick bid/ask EUR.USD / BTC | 1.4 / 1.6 | 19.9 / 16.9 | 23.8 / 23.6 | 88.7 / 93.5 |
| 5-second bars EUR.USD / BTC | 0.9 / 1.0 | 16.7 / 16.4 | 23.0 / 22.9 | 87.9 / 92.9 |
| PnL | 2.4 | 17.0 | 23.9 | 34.8 |
| Positions | 27.8 | 15.4 | 21.1 | 33.4 |
| Account updates | 27.9 | 15.6 | 21.2 | 33.5 |
| Account summary | 31.0 | 22.7 | 28.3 | 63.7 |

- **Own farm decides**: the 1102 did not trigger the resume. Market data came 0.1 to 0.5 s after the
  OK for its farm (EUR.USD on cashfarm, BTC on uscrypto), and 5-second bars 0.2 to 0.3 s after
  the OK for its HMDS farm (EUR.USD on cashhmds, BTC on ushmds). Tick-by-tick came 0.7 to 3.5 s
  after its HMDS OK. So market data, tick-by-tick, and 5-second bars resumed 25.3 to 30.0 s
  before the 1102 in B and 2.6 to 6.1 s before it in C and D. In F, 5-second bars resumed 24.3 s
  (EUR.USD) and 29.3 s (BTC) after it, because the 1102 listed cashhmds and ushmds as not
  connected. With no 1102 at all, the EUR.USD 5-second bars, keep-up-to-date bars, and
  tick-by-tick resumed at 17:49:39.2 to 39.3 in A.
- **At the 1102**: account summary (one 8-row snapshot within 0.5 s) and contract details
  came 0.1 to 0.3 s after it.
- **Before the first farm OK**: positions and account updates resumed 0.4 to 1.1 s before it in
  C, D, and F. Account updates came as a refresh burst of 82 to 149 items in 2 s, against 7 to 10
  in a normal 2 s.
- **Depth**: each run drew one 317 on the old request, within 0.1 s of the 2103 for cashfarm
  (cut+23.5 s in B, +10.5 s in C, +53.9 s in D, +19.4 s in F, +63.0 s in E), and no second 317.
  At resume TWS sent the whole book as 10 inserts (5 bid, 5 ask), then updates (307, 157, and
  625 in the first 2 s in B, D, and F; 2 in C). B resumed 0.8 s after a second break and
  recovery of cashfarm (N+27.6 and N+29.9).
- **10197**: "No market data during competing live session" reached the 4 market-data requests 6.1
  to 7.2 s after the first 10182 in D, E, and F, and in none of A, B, or C. The requests kept
  their ids and delivered again in D and F.
- **E**: after the 317 at cut+63.0 s, no stream delivered an item until the run ended, 140 s
  after the internet returned.

Related entries: 10182 on [keep-up-to-date bars](market-data.md#keep-up-to-date-bars-after-an-internet-cut),
[5-second bars](market-data.md#real-time-5-second-bars-after-an-internet-cut),
[held historical requests](market-data.md#historical-requests-sent-during-an-internet-cut-are-held),
[PnL](accounts.md#a-pnl-stream-can-start-with-an-all-zero-frame),
[positions](accounts.md#a-positions-request-during-an-internet-outage-gets-2151-then-nothing),
and [order lists](orders.md#order-and-execution-lists-during-an-internet-cut).

- **Not observed**: a 1101, a socket drop, an order placed during a cut, and a cut over 20 min
  that ends in a restore notice (E regained the internet after 25 min and stayed at 1100). Gateway
  and live accounts were not probed.

*Earlier runs: live 2026-11-25 12:40-13:08 UTC (US pre-market) and 2026-11-26 12:00-12:35 UTC
(US Thanksgiving holiday, FX open), paper TWS, server 223; EUR.USD IDEALPRO; Wi-Fi off for 15 s,
2 min, 6 min and 20 min, router uplink unplugged for 2 min; four API clients connected; #1300,
#1315.*

- The API socket stayed up in all five runs: no transport reconnect, no connection-lost error.
- Loss: 1100 and broken-farm notices (2103, 2105, 2157) for every connected farm; no 2110. 1100
  came 17.5 s (as Wi-Fi returned), 36.5 s and 131.5 s after the cut; the first broken notice
  17.5 s, 50.3 s and 44.3 s. In the 6-minute run broken notices came 87 s before the 1100.
- With the 1100, TWS sent 1104 "Pending to create 1 orders: <order id>" to the client that had
  placed an order during the outage. These runs placed orders; the 2026-11-30 runs above did not
  and saw no 1104. See [Orders TWS names in 1104](orders.md#orders-tws-names-in-1104).
- Some farms went to 2108 instead of, or after, broken. jfarm went broken, then 2108, and got no
  2104.
- Restore order, every run: in the 2- and 6-minute runs a second 1100 23.7 s and 31.2 s after the
  network returned; then OKs for every farm within 1.3 to 2.1 s, including farms never reported
  broken; then 1102, 0.7 to 2.1 s after the first OK and 6.4 s, 28.5 s and 35.4 s after the
  network. Both HMDS OKs (2106 `ushmds`, `cashhmds`) came before the 1102.
- The 1102 farm list named 11, 8 and 6 farms while 11, 12 and 12 sent an OK.
- 2026-11-26: 1100 came 24.3 s after the cut (Wi-Fi, 20 minutes) and 30.2 s (uplink); broken
  notices 33 to 42 s and 35 to 36 s after it. At restore the farm OKs came 12.7 to 15.8 s and the
  1102 14.4 s and 16.3 s after the network returned. Only the Wi-Fi restore brought a second 1100
  (11.3 s in). The 20-minute outage still ended in 1102, not 1101:

  ```text
  12:01:12.622 code=1100 "Connectivity between IBKR and Trader Workstation has been lost."
  12:21:09.442 code=1100 (second 1100)
  12:21:12.589 code=1102 "... restored - data maintained. All data farms are connected: cashfarm; usopt; usfarm; cashhmds; ushmds; secdefnj."
  ```

- 2026-11-28 (weekend, paper TWS, server 223; Wi-Fi off for 300 s, 5 s, 10 s and 720 s): both long
  cuts ended in 1102 with the API socket up (no client's socket dropped). 1100 came 48 s
  (300 s cut) and 139 s (720 s cut) after the cut. The 12-minute cut brought a second 1100 26 s
  after the network returned and 3 s before the 1102:

  ```text
  22:45:39.668 [net] NET down at 22:45:37.666 (unreachable: 1.1.1.1:443: Network is unreachable (os error 51); 8.8.8.8:443: Network is unreachable (os error 51))
  22:47:56.832 [notice/client] code=1100 req=- "Connectivity between IBKR and Trader Workstation has been lost."
  22:57:48.529 [net] NET up at 22:57:48.520 (connect 1.1.1.1:443 in 8 ms)
  22:58:14.904 [notice/client] code=1100 req=- "Connectivity between IBKR and Trader Workstation has been lost."
  22:58:17.875 [notice/client] code=1102 req=- "Connectivity between IBKR and Trader Workstation has been restored - data maintained. All data farms are connected: cashfarm; usopt; usfarm; cashhmds; ushmds; secdefnj."
  ```

- The 5 s and 10 s cuts (22:41:36.525 to 22:41:45.592, 22:43:26.338 to 22:43:40.429) brought no
  1100, 1101, 1102 or farm notice.
- In the 300 s cut both HMDS farms reported 2105 (`cashhmds` 10.5 s, `ushmds` 15.4 s after the
  cut) and 2106 before the 1102; neither sent 2107.
- Streams opened before the cut: market data, tick-by-tick, depth and realtime bars resumed on
  the same request 0.5 to 1.5 s before the 1102. A re-request at the last farm OK or the 1102
  delivered 3.4 to 4.4 s later. 2026-11-26: they resumed within [-2.2, +0.9] s of the 1102;
  tick-by-tick 0.1 to 0.9 s after it.
- No tick-by-tick tick was stamped more than 5 s before arrival; the rate after restore was
  normal.
- Account summary resumed on the same subscription and pushed 0.1 to 1.9 s after the 1102.
  `reqAccountUpdates` resumed on the same subscription 2.1 s before the 1102, positions 2.2 s
  before it.
- Depth: 317 arrived in the same millisecond as 2103 for `cashfarm`, at the loss. Rows resumed on
  the same request with no second 317. 2026-11-26: the first rows after the restore inserted all
  10 rows, so the book refills from empty.
- 10197 "No market data during competing live session" was drawn 51 s into the 6-minute outage
  on all clients. On the client that sent no cancel, ticks resumed on the same id at restore.
  Tick-by-tick, depth and realtime bars got no 10197.
- Requests sent during the outage were held, or rejected with 200 in a batch: 4 at 12:01:14.620,
  2.0 s after the 1100, and 8 at 12:32:37.955, 21.9 s after it. Cancels of held requests drew
  300, 310 or 366 (351, 112 and 66 such lines in the 20-minute run), and TWS could still send 200
  on the same id afterwards (1500000006, after its cancel had drawn 300). A 200 sent during an
  outage does not show the contract is invalid.
- 2026-11-25: streaming requests sent during the outage got no frame and no error, for up to
  354 s.
- **Not probed** (in these earlier runs): 1101 (not seen in 20 minutes), so also whether TWS answers
  a cancel for a request opened before a 1101 (with 300, or at all) and whether such a request
  resumes on its own; an outage that drops the API socket; stocks, futures; IB Gateway. A
  competing session is in [10197 from a competing live
  session](#10197-from-a-competing-live-session); a TWS restart is in [TWS restart and
  reconnect](#tws-restart-and-reconnect); a client that connects during an outage is in [A
  session that connects during an internet
  outage](#a-session-that-connects-during-an-internet-outage).

### A session that connects during an internet outage

*Live 2026-11-28 22:31-22:38 UTC (weekend), paper TWS, server 223; Wi-Fi off for 300 s; client A
connected before the cut, client B connected 0.1 s after A's 1100; #1300.*

- B got no 1100. In its handshake TWS sent notice 2110, then a status for each farm (2104
  `usfuture` OK, the others broken). At the restore B got the same 1102 as A, 0.12 s later:

  ```text
  22:32:10.700 [notice/A] code=1100 req=- "Connectivity between IBKR and Trader Workstation has been lost."
  22:32:12.805 [notice/B] code=2110 req=- "Connectivity between Trader Workstation and server is broken. It will be restored automatically."
  22:32:12.805 [notice/B] code=2104 req=- "Market data farm connection is OK:usfuture" farm=MarketData/Ok/usfuture
  22:32:12.805 [notice/B] code=2103 req=- "Market data farm connection is broken:cashfarm" farm=MarketData/Broken/cashfarm
  22:37:08.130 [notice/A] code=1102 req=- "Connectivity between IBKR and Trader Workstation has been restored - data maintained. All data farms are connected: cashfarm; usopt; usfarm; cashhmds; ushmds; secdefnj."
  22:37:08.251 [notice/B] code=1102 req=- "Connectivity between IBKR and Trader Workstation has been restored - data maintained. All data farms are connected: cashfarm; usopt; usfarm; cashhmds; ushmds; secdefnj."
  ```

- B's only link notice (1100, 1101, 1102) was the 1102.
- The clients connected before the cut got no 2110, in this run and in the earlier ones (see
  [Internet cut](#internet-cut-restore-notices-and-which-streams-resume)).
- So a session that begins inside an outage learns of it from 2110, not 1100.
- **Not probed:** a session that connects after the cut but before TWS sends 1100; 2110 to a
  session that has already seen 1100, 1101 or 1102; IB Gateway.

### 10197 from a competing live session

*Live 2026-12-01 06:31-06:36 UTC (US overnight; FX open), paper IB Gateway, server 226; one
EUR.USD IDEALPRO market data stream (not a snapshot) on the paper account, while the account
holder logged into the live account from another session and then out.*

- About 5 s after the live login, every farm on the paper gateway broke and came back within 1 s
  (2103 usfarm and cashfarm, 2105 ushmds, then 2104 and 2106), and the stream got 10197 "No market
  data during competing live session" at 06:32:52, again 30 s later. No tick came in between.
- After the live logout the ticks resumed on the same request id, with no new notice and no new
  request: the first at 06:35:19, about 5 per second after. Nothing announced the end of the
  competing session.
- So 10197 from a competing session behaves as it does in an internet outage: the request stays
  live at TWS and resumes on its own.
- **Not probed:** a snapshot during a competing session; TWS (only IB Gateway); tick-by-tick, depth
  and realtime bars during a competing session; a live session that stays logged in for longer
  than about 2.5 minutes.

### TWS restart and reconnect

*Live 2026-11-26 11:06-11:31 UTC (US Thanksgiving holiday, FX open), paper TWS, server 223; two
automatic TWS restarts; four API clients reconnecting through the library's reconnect loop, and
one adapter client; #1300, #1315.*

- TWS closed the socket with EOF, then refused the port for 11 to 19 s. The first accepted
  connection got notice 10141 during the handshake and TWS reset the socket 0.5 s later. The
  next attempt, at most 15 s later, connected. No disclaimer dialog was shown and nobody clicked:

  ```text
  11:12:00.913 Connection error detected, attempting to reconnect: Io(Custom { kind: UnexpectedEof, error: "early eof" })
  11:12:01.915 reconnection attempt 1/20 failed: Connection refused (os error 61)
  11:12:11.923 reconnection attempt 4/20 failed: Connection refused (os error 61)
  11:12:21.416 [10141] Paper trading disclaimer must first be accepted for API connection.
  11:12:21.917 reconnection attempt 5/20 failed while establishing session: Connection reset by peer (os error 54)
  11:12:34.941 reconnected
  ```

- Downtime was 34.0 s (6 attempts, one 10141 per client) and 19.1 s (5 attempts, no 10141
  seen).
- After the reconnect came farm OKs, once also 2103 `usopt` broken with the handshake. TWS
  re-sent the open orders 1.9 s after the reconnect, unrequested, and the next valid order id had
  advanced (51 to 53). Resting orders survived both restarts.
- Requests sent again on the new connection got first data 0.3 to 1.6 s later. Realtime bars missed
  during the restart were not back-filled (4 slots lost), unlike the burst after an internet cut on
  the same request ([Real-time 5-second bars after an internet
  cut](market-data.md#real-time-5-second-bars-after-an-internet-cut)).
- 2026-11-29 (weekend, automatic restart at 00:30:00 UTC): TWS closed every client's socket with
  end of file:

  ```text
  00:30:00.547 [lib] ERROR ibapi::transport::r#async: Connection error detected, attempting to reconnect: Io(Custom { kind: UnexpectedEof, error: "early eof" })
  ```

- 2026-11-29 (Sunday, automatic restart at 07:07:00 UTC, server 223; the 00:30 record above ends
  at the socket loss, this one continues onto the new session): the socket dropped at 07:07:00.735,
  the port refused connections for 12 s, and the clients' library reconnect completed at
  07:07:19.666. On the new session TWS sent farm notices 2103, 2104, 2106 and 2158, the first at
  07:07:19.660 (the probe's summary dates the first farm OK after the cut at 07:07:19.664), with
  `usopt` broken, then OK 0.25 s later. No 1100, 1101 or 1102 arrived on any client: the probe
  counted `1100/1101/1102 on any client after the restart: 0`, and its summary reads
  `TWS 1101/1102:             -` and `1100: not sent`. Unlike the 00:30 run, this run got a
  session on the new connection, so it is the evidence that a new session after a restart gets no
  link notice.
- A later restart (2026-11-29) and the orders it kept and lost:
  [Orders across a TWS restart](orders.md#orders-across-a-tws-restart).
- **Not probed:** a restart that needs a login or a manual quit, IB Gateway. A restart that left
  the disclaimer waiting is in
  [A paper TWS waiting at its disclaimer after a restart](#a-paper-tws-waiting-at-its-disclaimer-after-a-restart).

### A paper TWS waiting at its disclaimer after a restart

*Live 2026-11-29 00:30-00:49 UTC (weekend, automatic restart), paper TWS, server 223, macOS;
clients connecting once a second, and one `connect_retry_for(90 s)` client started 10 s after the
drop; #1300.*

- TWS refused the port for 15 s. From then on it accepted each connection, sent notice 10141 and
  reset the socket 0.5 to 2.8 s later, on every attempt, still at 00:49:21. TWS showed its paper
  disclaimer dialog, which waits for a person to accept it:

  ```text
  00:30:15.632 [attempt] 00:30:15.632 port: Connection refused (os error 61) (ConnectionRefused)
  00:30:16.634 [attempt] 00:30:16.634 port accepts
  00:30:18.906 [lib] ERROR ibapi::messages::notice: [10141] Paper trading disclaimer must first be accepted for API connection.
  00:30:19.424 [attempt] 00:30:16.634 failed: Connection reset by peer (os error 54) (Io(Os { code: 54, kind: ConnectionReset, message: "Connection reset by peer" }))
  00:49:21.731 [lib] ERROR ibapi::messages::notice: [10141] Paper trading disclaimer must first be accepted for API connection.
  00:49:22.239 [check] ORDERS UNKNOWN: connect failed: Connection reset by peer (os error 54)
  ```

- After the two weekday restarts in
  [TWS restart and reconnect](#tws-restart-and-reconnect) the same 10141 cleared within 15 s with no
  dialog. A client cannot tell the two forms apart from the notice.
- The same paper TWS restarted again at 07:07 UTC that day and the port reopened with no 10141; see
  [A paper TWS restart that refuses the port, then connects](#a-paper-tws-restart-that-refuses-the-port-then-connects).
- The `connect_retry_for(90 s)` client retried each refusal and each reset after 10141, waited
  1, 2, 3, 5, 8, 13, 21 and 30 s, cut its last wait to 1.6 s to end on the budget, and failed with
  the notice:

  ```text
  00:30:10.596 [retry] client 9884: connect with connect_retry_for(90 s)
  00:30:10.597 [lib] INFO ibapi::connection::r#async: connect failed: Connection refused (os error 61); retrying in 1s
  00:30:19.424 [lib] INFO ibapi::connection::r#async: connect failed: Connection reset by peer (os error 54); retrying in 5s
  00:31:38.987 [lib] INFO ibapi::connection::r#async: connect failed: Connection reset by peer (os error 54); retrying in 1.609231625s
  00:31:41.114 [retry] client 9884: failed after 90.5 s: [10141] Paper trading disclaimer must first be accepted for API connection.
  ```

- No session could be established, so nothing was seen of what comes back after the restart.
- **Not probed:** how the close after 10141 presents on Linux or Windows; whether held and resting
  orders and subscriptions survive such a restart once the disclaimer is accepted; IB Gateway; a
  live account.

### A paper TWS restart that refuses the port, then connects

*Live 2026-11-29 07:04-07:07 UTC (Sunday, markets closed, automatic restart at 07:07:00 UTC), paper
TWS, server 223, macOS; clients connecting once a second from the socket loss, and one
`connect_retry_for(90 s)` client started 10 s after it; a person was present; #1368.*

- The socket dropped at 07:07:00.735. TWS refused the port on 12 attempts, once a second, accepted
  the 13th at 07:07:12.768, and the session was established at 07:07:16.355. No attempt met 10141
  or a reset. The person at the machine confirmed that no disclaimer dialog appeared and that
  nothing was clicked:

  ```text
  07:07:00.735 [attempt] 07:07:00.735 port: Connection refused (os error 61) (ConnectionRefused)
  07:07:11.767 [attempt] 07:07:11.767 port: Connection refused (os error 61) (ConnectionRefused)
  07:07:12.769 [attempt] 07:07:12.768 port accepts
  07:07:16.355 [attempt] 07:07:12.768 connected
  ```

- The `connect_retry_for(90 s)` client, started 10 s after the drop, retried its first two refusals
  after 1 s and 2 s and connected 5.8 s after it started. This is the success path of the policy
  in [First connect while TWS restarts](../state-machines.md#first-connect-while-tws-restarts) seen
  live, and the first refusal's 1 s wait is the policy's first row:

  ```text
  07:07:10.737 [retry] client 9884: connect with connect_retry_for(90 s)
  07:07:10.738 [lib] INFO ibapi::connection::r#async: connect failed: Connection refused (os error 61); retrying in 1s
  07:07:11.741 [lib] INFO ibapi::connection::r#async: connect failed: Connection refused (os error 61); retrying in 2s
  07:07:16.531 [retry] client 9884: connected after 5.8 s
  ```

- A paper TWS restart has shown three forms, each starting with the socket closing and the port
  refused:
  - refused, then connected, with no 10141 and no reset (this entry);
  - refused, then 10141 with resets for under 15 s (two weekday restarts, 2026-11-26; see
    [TWS restart and reconnect](#tws-restart-and-reconnect));
  - refused, then 10141 until a person accepts the disclaimer (2026-11-29 00:30; see
    [A paper TWS waiting at its disclaimer after a restart](#a-paper-tws-waiting-at-its-disclaimer-after-a-restart)).
- The same paper TWS showed the disclaimer dialog at the 00:30 automatic restart and none at the
  07:07 one, about 6.5 hours later. What decides it is not known; the 00:30 restart followed the
  daily reset window and four internet cuts.
- At the 07:07 restart TWS also showed a dialog saying that TWS needs to be upgraded, as reported
  by the person present; its text was not captured in a log. It did not block the API, as sessions
  were established at 07:07:16. The paper disclaimer refuses API connections until it is accepted;
  the upgrade notice does not.
- **Not probed:** the cause of the dialog; the text of the upgrade notice; how the refusal presents
  on Linux or Windows; IB Gateway; a live account.

### A TWS stall leaves historical, contract-detail and completed-order requests unanswered

*Live 2026-11-24 23:06 to 2026-11-25 06:19 UTC, paper TWS, server 223; ended by a TWS restart.*

| Request                                                                   | During the stall                                                                                | After the restart (06:21)    |
| ------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------- | ---------------------------- |
| `contract_details` OPT 700 SEHK                                           | 23:06: no reply, no error in 170 s                                                              | 139 rows in 1 s              |
| `completed_orders` (`api_only` true and false)                            | 23:09-23:10: nothing in 10 s, three times                                                       | 8 orders at once             |
| `historical_data`, keep-up-to-date or not (700 SEHK, HSI future, EUR.USD) | from 00:55: no batch, no update, no error, on new connections too, checked 10 times until 06:19 | batch and updates within 1 s |
| `reqMktData`, `realtime_bars`, orders and cancels                         | answered throughout                                                                             | answered                     |

- The N225 historical request at 23:30 still answered, so the historical service stopped
  between 23:30 and 00:55. At 00:56:40-00:57:51 the farm notices reported `usfuture`, `ushmds`,
  `cashhmds`, `usfarm`, `secdefnj`, `cashfarm`, `usopt` and `uscrypto` broken and then OK again;
  no notice marked the stall itself or its end.
- New connections took the handshake as usual, except some that timed out after 30 s ("no
  startup reply from TWS") when made seconds after another connection closed: at 01:36 and
  04:05, and twice at 22:04, before the stall began, so these timeouts may not be part of it.
- A subscription opened during the stall is created normally and then stays silent, which on a
  keep-up-to-date stream looks like a session break, and a one-shot request without a timeout
  waits for good. Only a watchdog on the caller's side detects it.
- Whether long-held keep-up-to-date streams caused it is not settled: the probe's own streams
  (up to four at once, held 1.5 h, 21:41-23:20) had all ended by 00:40, before the historical
  service stopped, but other clients on the same TWS ran their own requests.
- **Not probed:** the cause; IB Gateway; whether a reconnect of every client, short of a restart,
  clears it.

### Code 100 counts message-rate breaches, and the third closes the connection

*Live 2026-12-10 19:42-19:49 and 20:53-21:02 UTC (US regular hours, the last runs across the
close), paper Gateway, server 226, async client, one new connection and client id per run;
#1596.*

- With the gateway's API setting "Reject messages above maximum allowed message rate vs.
  applying pacing" off, 900 contract-details requests sent at once were all answered, over
  18.5 s (about 49 per second). No code 100 and no warning arrived.
- With the setting on, the same 900 drew three error frames, code 100, 0.24 s, 0.30 s and
  0.46 s after the burst started: "Max rate of messages per second has been exceeded:max=50
  rec=109 (1)", "... rec=4183 (2)", "... rec=1549 (3)". TWS closed the socket 0.50 s after the
  third. 74 requests had been answered (359 in a second run); the others were lost with the
  connection. A reconnect 1 s later was accepted.
- The frames count breaches, and the earlier ones end nothing. 150 requests at once drew no
  frame. 300 drew "(1)" alone, and 500 drew "(1)" and "(2)". In both, every request was
  answered within 0.75 s and the connection stayed up for the 10 s the run watched it.
- The count belongs to the connection and did not fall back in five minutes. On one
  connection, bursts of 300 drew "(1)", "(2)" 10 s later, and "(3)" 60 s after that, with the
  close 0.50 s after it. On another, "(2)" came five minutes after "(1)". The socket that
  reconnected after a close started again at "(1)". A second client, idle on the gateway
  while another drew three frames and the close, received nothing and stayed connected.
- A steady 60 contract-details requests per second drew "(1)" 7.2 s after the first request,
  "(2)" and "(3)" 4.2 s apart, and the close 0.50 s after the third: 16 s in all. After the
  reconnect the same rate drew the three frames again, 4.2 s apart.
- `rec=` was 60 (once 59) on the frames of the 60-per-second run. In the bursts it was 91 to
  121 on the first frame and up to 83666 on later ones, after 900 messages, far more than
  were sent. So it is most likely a rate per second, not a count.
- The id in the frame is the wire type of the message that went over the rate, not a request
  id or an order id: 209 for contract-details requests (outgoing message 9 plus the protobuf
  offset 200) and 259 for 900 `RequestMarketDataType` messages (59 plus 200), which also drew
  three frames and a close 0.46 s after the third. 100 contract-details requests followed at
  once by 300 `RequestMarketDataType` messages drew one frame, with id 259. The request ids
  were 1,500,000,000 and up and the client ids 451 to 479.
- So a code-100 frame's id is in the order range and names no order. The client delivers the
  frame to `notice_stream()` only, with `Notice::request_id` `None`.
- **Not probed:** whether the count falls back after more than five minutes; a steady rate
  between 50 and 60 per second; which type the id reports when messages of several types go
  over together; orders, including whether a code 100 can name a real order id while orders
  go over the rate (the client would no longer deliver it to that order); a live account; TWS
  rather than Gateway.

### `config` string fields

*Live 2026-12-02 09:55 ET (US RTH), paper Gateway, server 226; #1453. One `config()` read, no
update.*

- Each string field with a vocabulary in the proto comments returned a value from that list:
  `logging_level` `error`; `encode_api_messages` `ascii7`; `send_instrument_timezone`
  `instrument`; `auto_logoff_type` `restart`; `auto_logoff_period` `PM`. Of 21 message settings,
  `default_action` was `Hidden` on 12 and `Yes` on 9.
- `auto_logoff_time` was `10:00`, matching the documented `HH:MM` format.
- `option_exercise_request_type` was `editable`, a field with no vocabulary in the proto.
- **Not probed:** the other documented values (`system`, `warning`, `info`, `detail`;
  `osCodePage`; `operator`, `utc`; `logoff`; `AM`; `No`); TWS rather than Gateway; an
  `update_config` that writes an out-of-vocabulary value.
