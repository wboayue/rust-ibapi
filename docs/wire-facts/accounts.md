# Accounts wire facts

Positions, PnL and account updates by model. End-marker behavior for account streams is in
[protocol](protocol.md#end-markers-come-after-the-initial-dump-only). Format: [README](README.md).

### Flat position sends `"0"`

*Live 2026-10-26, paper Gateway, EUR.USD 25k buy then sell; #1088.*

- After closing, Position and PositionMulti frames carry `position = "0"`. TWS does not omit
  a zero quantity, so an absent `position` is not the flat case and decoding it as required
  does not end streams on a close.
- PnLSingle on the flat position also sent `"0"`.
- `pnl_single` for a never-held conid sends no frame at all (held ones get a 2150 notice
  first).
- **Not probed:** PortfolioValue (forex is not in the portfolio; needs STK in RTH).

### Unset PnL figures are omitted, not `f64::MAX`

*Live 2026-11-05 off-hours (16:51 ET), paper, server 226; #1170.*

- `pnl` on the account: the PnL frame carried all three figures (tags 2–4); `unrealizedPnL`
  was an explicit `0.0`.
- `pnl_single` on two flat futures positions (NQ, ES; `position = "0"`): each PnLSingle frame
  carried tags 1, 2, 3, 5, 6 and no tag 4, so `unrealizedPnL` is left out of the frame. `value`
  was an explicit `0.0`. Each frame came after a 2150 notice.
- No frame carried `f64::MAX`. The C# decoder substitutes `double.MaxValue` for a missing
  field (`HasUnrealizedPnL` false), so the sentinel C# callers see is the client's, not TWS's.
- **Not probed:** an open (non-flat) position, and RTH updates. Which figures TWS omits for a
  held position is unknown.

### `ledgerAndNLV = true` selects the ledger keys; a TWS setting decides the `$LEDGER-` prefix

*Live 2026-11-14 weekend (01:44 and 01:50 ET), paper, server 226; #1223.*

- `reqAccountUpdates` and `reqAccountUpdatesMulti` (one account, no model code, `ledgerAndNLV`
  `false` then `true`), each read to its end marker, run twice: once as the Gateway was, once
  after turning on Global Configuration → API → Settings → "Prepend '$LEDGER-' prefix to
  per-currency account values".
- `ledgerAndNLV = true`: 75 values, the same 25 ledger keys for each of BASE, EUR and USD
  (`CashBalance`, `AccruedCash`, `NetLiquidationByCurrency`, `ExchangeRate`, ...), and nothing
  else. `false`: those 75 plus the account-level keys, 216 values. Same counts with the
  setting off and on.
- Setting off: no key carries `$LEDGER-`. The ledger row and the account-level row of a key
  that is both collide: with `false`, `AccruedCash`/`USD` arrived twice, `31.99` (account
  level, equal to the BASE ledger row) and `212.85` (the USD ledger row). Key plus currency
  does not tell them apart.
- Setting on: exactly the 75 ledger rows carry `$LEDGER-` (`$LEDGER-AccruedCash`/`USD` =
  `212.85`); the account-level rows keep the bare key (`AccruedCash`/`USD` = `31.99`). BASE
  ledger rows are prefixed too.
- `reqAccountUpdates` is unaffected: 215 values, never a `$LEDGER-` key, and no duplicate
  key/currency pair under either setting.
- So the prefix is opt-in per Gateway/TWS install, not fixed protocol. The setting's default for
  new vs upgrading installs is IB's claim (10.47 release notes), not observed here.
- Earlier: 2026-11-05, a live account through a read-only Gateway (server 226, #1183) saw the
  prefix, so its setting was on; the `true`/`false` subset finding matched.
- **Not probed:** a model code, an FA master account, later update frames (only the initial
  dump to the end marker was read), whether the Gateway applies a changed setting to an
  already-open subscription (each run reconnected).

### A positions request during an internet outage gets 2151, then nothing

*Live 2026-11-25 around 12:00 UTC (US pre-market) and 2026-11-26 around 12:00 UTC (US
Thanksgiving holiday, FX open), paper TWS, server 223; internet outages of 15 s to 20 min
that kept the API socket up (#1300, #1315, #1323).*

- `reqPositions` sent after the 1100 drew one 2151 with request id -1, then no `Position` and no
  `PositionEnd`. Nothing more came in 323 s, 1554 s and 348 s, and none came after the restore:

  ```text
  12:01:43.831 code=2151 "Positions info is not available yet." (request id -1)
  ```

- A positions request opened before the outage kept its subscription. TWS re-sent the 4 open
  positions on it, with no `PositionEnd`, 2.0 to 3.3 s before the 1102.
- Sent 0.1 s after the network returned, `reqPositions` got all 4 open positions and
  `PositionEnd`.
- `positions()` ends a subscription that is still waiting for its `PositionEnd` on a 2151, with
  `Err(Error::Notice)`. A subscription that already has its `PositionEnd` yields the 2151 as a
  `Notice` and stays open (`PositionUpdate::notice_fails_initial_batch`).
- *Live 2026-11-30 (US regular hours), paper TWS, server 223; internet cuts of 19.1 s to 1503.1
  s, runs B to F of [Internet cut](protocol.md#internet-cut-restore-notices-and-which-streams-resume).*
  Each positions request sent during the 1100 drew a 2151 after 30.1 to 31.0 s with no
  `Position`: 52 of 52 (C 1, D 6, E 25, F 20), one request per minute. A request sent as the
  internet returned, before the farms' OKs, ended with all 16 position rows and `PositionEnd`
  instead, after 16.1 s (C) and 21.5 s (D).
- On those runs a request opened before the cut resumed with its 4 open positions (5 in C) and
  no `PositionEnd`, 3.1 s (B), 7.1 s (C, D), and 30.2 s (F) before the 1102.
- A request sent after the 1102 completed with all 16 rows and `PositionEnd` in 0.0 to 0.3 s on
  clients whose earlier requests had drawn 2151 (C, D, F).
- **Not probed:** two positions requests pending at once (one 2151 or one each), including one
  still mid-dump when a newer request draws the 2151, which `positions()` also ends;
  `positions_multi` (which has a request id) during an outage.

### A second `reqAccountUpdates` for the subscribed account draws no reply unless unsubscribed first

*Live 2026-11-25 10:20-10:28 UTC off-hours, paper TWS, server 223, single account, sync.*

- `reqAccountUpdates(true, account)` gets the initial dump: 242 `AccountValue`, 12
  `PortfolioValue`, 13 `AccountUpdateTime`, then `AccountDownloadEnd`.
- The same request again on the same connection while the first is live, after its
  `AccountDownloadEnd`: no frame in the next 6 s. Two written back to back (the second before
  the first dump ends): one dump only.
- `reqAccountUpdates(false)` then `true` back to back while subscribed: TWS sends a request-less
  2100 "API client has been unsubscribed from account data.", then the full dump again with its
  `AccountDownloadEnd` (same counts). Written right after the first `true`, before its dump
  ended: two full dumps, each with its end marker.
- `false`, a 5 s wait, then `true`: 2100, nothing during the wait, then the full dump.
- `true` for another account code (`DU0000000`) while subscribed: no frame and no error; `true`
  for the subscribed account after it: no frame either, so TWS still counted that account as
  subscribed.
- So a second `reqAccountUpdates` for the subscribed account draws no initial values unless an
  unsubscribe goes out first. `account_updates` sends no unsubscribe, so a second caller for the
  same account reads only the updates after its request.
- Follow-up (*live 2026-11-26 23:59 UTC, paper TWS, server 223, single account*): the last
  subscriber's cancel sends an explicit `subscribe=false` with the account field omitted.
  Sending `true` then that cancel before reading produced the initial dump and
  `AccountDownloadEnd`, followed by 2100. A replacement `true` produced a second complete dump
  whether it was sent immediately after the cancel or after a 3 s wait. A named unsubscribe
  (`false` with the account) also produced the first end marker before 2100 and the second dump
  afterward.
- **Not probed:** updates for the subscribed account after the other-account request (the
  account has no second account to switch to, and no change happened in the window), an FA
  account, RTH, or an unsubscribe while a dump is stalled.

### A PnL stream can start with an all-zero frame

*Live 2026-11-30 (US regular hours), paper TWS, server 223; 6 internet-cut runs (see
[Internet cut](protocol.md#internet-cut-restore-notices-and-which-streams-resume)); #1300.*

- The first frame of a `pnl` stream carried `daily 0.0, unrealized 0.0, realized 0.0` in three
  situations. The frames after it carried real values wherever the stream stayed open:
  - **New request at connect**: 2 of 18 streams (6 runs, 3 PnL streams each).
  - **Old request after the outage**: 2 of 8 streams that resumed (B, C, D, F, two streams
    each), the first frame after the silence, at N+17.0 s in C and N+34.8 s in F.
  - **New request after the cut**: after a cancel and a farm notice, 5 of 15 answered requests:
    B 2 of 3, C 2 of 2, F 1 of 5, D 0 of 2, A 0 of 3.
- During the cut a `pnl` stream was silent for 21.0 s (B), 140.0 s (C), 388.0 s (D), and 1190.0 s
  (F, after one frame 50 s into the cut), then resumed with the first item N+2.4, +17.0, +23.9,
  and +34.8 s after the internet returned. N is the return of the internet.
- Earlier runs (*live 2026-11-25, US pre-market, and 2026-11-26, US Thanksgiving holiday with FX
  open; paper TWS, server 223; Wi-Fi off for 15 s, 2 min, 6 min and 20 min, router uplink unplugged
  for 2 min; #1315*): PnL resumed on the same subscription with no action, and pushed twice during
  the 6-minute outage. At restore one client's stream carried one value far off (unrealized -63,090
  between values near -86,000); a `reqPnL` sent at restore first answered all zeros.
- 2026-11-26: at the restore every PnL stream, old or new, carried one item with all values zero,
  then normal values within 1 s (2 of 2 runs). The 2026-11-30 runs above saw it on 2 of 8 resumed
  streams:

  ```text
  12:34:01.191 [pnl/raw] data n=1 last=daily=Some(0.0) unrealized=Some(0.0) realized=Some(0.0)
  12:34:02.192 [pnl/raw] data n=1 last=daily=Some(16966.52181) unrealized=Some(-21835.02651958752) realized=Some(-227.25718285)
  ```

- **Not probed:** what makes TWS send the zero frame; a 1101; `pnl_single`.

### Exchange on positions, executions and order echoes

*Live 2026-11-24 21:45-22:10 UTC (US closed), paper TWS, server 223; `positions`,
`executions` with an empty filter, and order replies.*

| Frame                                   | `contract.exchange`                                                                                                | `contract.primaryExchange` |
| --------------------------------------- | ------------------------------------------------------------------------------------------------------------------ | -------------------------- |
| Position, AAPL options (3 contracts)    | `AMEX`                                                                                                             | empty                      |
| Position, AAPL and MSFT stock           | `NASDAQ`                                                                                                           | empty                      |
| Position, SPY                           | `ARCA`                                                                                                             | empty                      |
| Position, ES future and futures options | `CME`                                                                                                              | empty                      |
| Execution (129 of the day's)            | the executing venue: `IEX`, `IBKRATS`, `ARCA` for AAPL stock; `MX2`, `BOX`, `PHLX`, `ISE`, `EDGX` for AAPL options; `SMART` for an exercise | empty                      |
| OpenOrder echo                          | the exchange the order was sent with: `SMART` for AAPL, VOD and 7203; `SEHK`, `HKFE` when sent there               | as sent                    |

- A position names a listing exchange, not where the position traded: AAPL options came back
  with `AMEX` whatever venue filled them, stocks with their primary listing in `exchange` and an
  empty `primaryExchange`. Match a position to an order or execution by `conId`, not by
  exchange.
- An execution's `contract.exchange` equaled `execution.exchange` (the venue that filled) in all
  129. The pair from an exercise of an AAPL 2026-11-27 340 call (the option sold at 0, 100 AAPL
  bought at 340) reported `SMART` in both.
- 2026-11-25 (US RTH): AAPL echoes for orders sent to SMART and IEX carried that exchange and an
  empty `primaryExchange`; EUR.USD fills reported `IDEALPRO` in both exchange fields. A downstream
  adapter reported stock executions on `EUDARK`, `TGATE`, `FWB`, `IEX` and `ARCA` the same day;
  not re-probed (no stock fills placed).
- **Not probed:** positions in non-US contracts (none held); a stock whose primary listing is
  not its usual SMART destination.
