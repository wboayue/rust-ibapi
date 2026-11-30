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

*Live 2026-10-26, paper Gateway; #1094, #1097, #1096.*

TWS reply to a cancel sent after the request already failed. Observed while every type still
sent the safety-net cancel; types whose code is verified here now skip it, so the reply no
longer occurs for them.

| Request | Terminal error | Cancel reply |
|---|---|---|
| market_data, realtime_bars, tick_by_tick | 200 | 300 |
| market_depth | 200 | 310 |
| historical_data (stream / fetch) | 200, 162, 10314 | 366 "No historical data query found" |
| pnl | 321 | 10185 |
| pnl_single | 321 | 10186 |
| scanner | 162 (disabled scan code) | 365 |
| contract_details, historical_ticks | 200 | none |
| account_summary | 321 | none |

- The reply has no recipient; the transport logs `no recipient for error` at INFO. It does not
  reach `notice_stream()`. Cost: one wasted write and one log line.
- `positions_multi` / `account_updates_multi`: TWS accepts a made-up account (DU0000000) with
  no error, so no terminal error could be provoked.
- 10314 came from a 1975 end date (IB rejects that old a date), not a format problem.
- Skipping the cancel is opt-in per verified code (`StreamDecoder::rejection_ends_request`). A
  global skip was rejected: a code we treat as terminal may not end the request at TWS (10197
  market data), and skipping would leak TWS resources.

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
- **Open:** after `cancel().await` (cancel frame on the wire with the same id, as in C#), a
  third account_summary request on the same connection still got 322 (max 2) 10s later. A fresh
  connection per request works. Unknown whether TWS keeps the slot or the cancel is
  ineffective.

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
