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
- *Live 2026-11-15 weekend (Sunday 12:05 ET), paper Gateway, server 226; BTC/PAXOS after a buy
  and a sell:* the flat position's PortfolioValue frame carries `position = "0"`,
  `marketPrice`, `marketValue = 0`, `averageCost = 0` and `realizedPNL = -1.99`, and omits
  `unrealizedPNL`; `AccountPortfolioValue::unrealized_pnl` reads it as `None` (from 7.0; 6.x
  read `0.0`). The two held stocks (AAPL, SNOW) carried every figure, `realizedPNL` as an
  explicit 0, so `realized_pnl` stays `f64`. PositionMulti for the flat row carries
  `avgCost = 0`. A rerun on 2026-12-02 (23:15 ET) found no flat row on the account, so the
  omission was not seen again.
- The same omission on flat futures PnLSingle rows is in
  [unset PnL figures are omitted](#unset-pnl-figures-are-omitted-not-f64max). For
  PortfolioValue the C# decoder substitutes `0` for the missing figure (`EDecoder.cs`, not
  `double.MaxValue` as for PnL), which is the true value on a flat row.
- **Not probed:** PortfolioValue for a flat forex position (forex is not in the portfolio);
  a flat stock or futures PortfolioValue row. The closed F stock row in
  [a closed position stays in the account updates](#a-closed-position-stays-in-the-account-updates-as-a-zero-row)
  reads `unrealizedPNL = 0`; that entry does not say whether the 0 was on the wire or the
  crate's decode of an absent figure, which it then read as 0.

### `modelCode` omitted when no model is requested

*Live 2026-11-15 weekend (Sunday 12:05 ET), paper Gateway, server 226; single account, no
models.*

- `positions_multi()` with no account or model code: the three PositionMulti frames omit
  `modelCode`.
- `account_updates_multi(LedgerOnly::Yes)` for the account, no model code: the 75
  AccountUpdateMulti frames omit `modelCode`.
- `PositionMulti::model_code` and `AccountMultiValue::model_code` read the absent field as an
  empty string, as IB's C# client does: an absent and an empty code mean the same.
- **Not probed:** an account with models, or a request naming one.

### Unset PnL figures are omitted, not `f64::MAX`

*Live 2026-11-05 off-hours (16:51 ET), paper, server 226; #1170.*

- `pnl` on the account: the PnL frame carried all three figures (tags 2–4); `unrealizedPnL`
  was an explicit `0.0`.
- `pnl_single` on two flat futures positions (NQ, ES; `position = "0"`): each PnLSingle frame
  carried tags 1, 2, 3, 5, 6 and no tag 4, so `unrealizedPnL` is left out of the frame. `value`
  was an explicit `0.0`. Each frame came after a 2150 notice.
- No frame carried `f64::MAX`. The C# decoder substitutes `double.MaxValue` for a missing
  field (`HasUnrealizedPnL` false), so the sentinel C# callers see is the client's, not TWS's.
- **Held positions** (*live 2026-12-01 10:00 ET RTH, paper Gateway, server 226*): `pnl_single`
  on AAPL (100 shares, 11 frames in 12 s) and F (1 share, 1 frame) carried tags 1, 2, 3, 4, 6
  and no tag 5: `realizedPnL` is left out when nothing was realized that day. Daily, unrealized
  and value were all present and finite; no `f64::MAX`.
- **Not probed:** a held position with a realized gain or loss the same day.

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

### Account summary tag names are exact

*Live 2026-11-15 weekend (Sunday 08:07 ET), paper Gateway, server 226; group "All"; #1506.*

- `account_summary` with `RegTEquity`, `ReqTEquity`, `RegTMargin`, `ReqTMargin` and
  `AccountType` returned rows for `AccountType`, `RegTEquity` and `RegTMargin` only, then End.
  The misspelled `ReqT...` tags drew no row and no error.
- IB's documentation disagrees: `interactivebrokers.com/docs/tws-api/ref/account-summary-tags`
  spells the tags `ReqTEquity` / `ReqTMargin`, and the tag table of
  `interactivebrokers.com/docs/tws-api/doc/accounts/summary` gives `RegTEquity` / `RegTMargin`
  (its Java sample passes `ReqTEquity,ReqTMargin`). The C# client's `AccountSummaryTags.cs`
  defines `ReqTEquity` / `ReqTMargin` and sends them from `GetAllTags()`. TWS answers only the
  `RegT` form.
- **Not probed:** other misspelled tags; whether TWS ever reports an unknown tag.

### IB Gateway ignores the protobuf account summary cancel

*Live 2026-12-27 21:40-21:50 UTC (Sunday, off-hours), paper IB Gateway, server 228, single
account, sync, client ids 461 to 465; reported on server 226 in #1609.*

- Each variant ran on a fresh connection: five `account_summary` reads in a row (group `All`,
  tags `AvailableFunds,$LEDGER:ALL`), each read to its `AccountSummaryEnd` (76 rows), then the
  cancel, then 0.5 s.
- No cancel: reads 1 and 2 served, reads 3 to 5 got 322 "Error processing request.-'Q' : cause -
  Maximum number of account summary requests exceeded; desubscribe to previous request first".
- The protobuf cancel, as the C# client sends it at this server version (message 63 + 200,
  `CancelAccountSummary { reqId }`, sent explicitly after each read): the same as no cancel.
  The Gateway ignores it.
- The text cancel (4-byte message id 63, then `1` and the request id, each NUL-terminated):
  all five reads served. ibapi sends this form since #1609.
- The reporter's control on server 226: the protobuf cancel of `account_updates_multi`, the same
  shape, does take effect, so the fault is in this one message.
- **Not probed:** TWS, RTH, whether the protobuf cancel stops the summary's later pushes (only the
  slot was observed).

### A positions request during an internet outage gets 2151, then nothing

*Live 2026-11-25 around 12:00 UTC (US pre-market), 2026-11-26 around 12:00 UTC (US
Thanksgiving holiday, FX open) and 2026-11-28 22:31-22:37 UTC (weekend), paper TWS, server 223;
internet outages of 15 s to 20 min that kept the API socket up (#1300, #1315, #1323).*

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
- A request-less 2151 retires outstanding positions replies in the client's count, since TWS
  sent nothing more for the request it answered: one for each subscription it ends, and one
  when it ends none (`UnansweredReplies::refused`).
- 2026-11-28: two requests sent one after the other during the outage, the second when the
  first ended, each ended on its own 2151, 31.2 s and 30.2 s after it was sent. After the 1102 a
  request on the same client got its 4 positions and `PositionEnd` 260 ms after it was sent:

  ```text
  22:32:10.701 [notice/client] code=1100 req=- "Connectivity between IBKR and Trader Workstation has been lost."
  22:32:42.916 [positions] first request after the 1100: 0 positions, ended by error 2151 "Positions info is not available yet." after 31186 ms
  22:33:13.117 [positions] second request after the 1100: 0 positions, ended by error 2151 "Positions info is not available yet." after 30201 ms
  22:37:08.130 [notice/client] code=1102 req=- "Connectivity between IBKR and Trader Workstation has been restored - data maintained. All data farms are connected: cashfarm; usopt; usfarm; cashhmds; ushmds; secdefnj."
  22:37:08.472 [positions] right after the restore: 4 positions, PositionEnd after 260 ms
  ```

- So TWS sends one 2151 per positions request when the requests are sent one after the other.
  ASSUMED for two requests outstanding at once (both sent before either drew its 2151): one 2151
  each. The count relies on it only for a request whose subscription was cancelled or dropped,
  whose reply only a 2151 of its own retires; a single 2151 for several requests would leave that
  reply counted, and later positions requests wait until a reconnect. Probe: two positions
  requests written back to back during an internet cut, counting the 2151s.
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
  still mid-dump when a newer request draws the 2151, which `positions()` also ends; whether a
  `PositionEnd` for a request that drew 2151 can still arrive later than the 1554 s watched
  (ASSUMED that none does; probe: `positions_cancel_and_outage --outage`); `positions_multi`
  (which has a request id) during an outage.

### `cancelPositions` does not stop the reply it cancels

*Live 2026-11-28 15:55-15:58 UTC weekend, paper TWS, server 223, one client, 4 open positions;
three runs; #1312.*

- `reqPositions`, then `cancelPositions` written 91, 95, and 149 microseconds after it. In the
  runs at 95 and 149 microseconds, all 5 frames of the reply, 4 `Position` and `PositionEnd`,
  arrived after the cancel. The run at 91 microseconds logged below trace level, where the
  client reports a frame no subscription reads, so it could not show those frames. A baseline
  request on the same client got its 4 positions and `PositionEnd` within 2 ms.
- A `reqPositions` written right after the cancel got 5 frames within 1 ms and ended. A client
  that had uncounted the cancelled request handed it the cancelled request's 5 frames, and its
  own 5 then arrived with no subscription to read them:

  ```text
  15:57:27.690 TRACE ibapi::transport::r#async::registry: no shared subscription for RequestPositions
  ```

- So a cancelled positions request stays counted until its `PositionEnd` (or a 2151, or a
  reset), and the next request passes over its reply.
- **Not probed:** a cancel sent after some `Position` frames arrived; a cancel with a busier
  account whose reply takes longer than the cancel's round trip; IB Gateway.

### `accountName` is on every account-updates row

*Live 2026-12-04 01:11 ET off-hours, paper IB Gateway, server 226, single account, async; #1522.*

- `reqAccountUpdates(true, account)`: 215 `AccountValue` and 1 `PortfolioValue` before
  `AccountDownloadEnd`, each with `accountName` set to the subscribed account. The reporter of
  #1522 saw the same on server 226 captures.
- The proto field is `optional`, as on every sibling row's account; the crate reads an absent one
  as `""`, as IB's C# client does.
- **Not probed:** an FA or multi-account login, TWS (not Gateway), updates after the initial dump.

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
  unsubscribe goes out first, and an unsubscribe would put a second dump, its end marker and the
  2100 on every live subscription. `account_updates` sends neither for a second caller: it
  starts that caller from the latest frames the client recorded on the stream
  (`transport::account_snapshot`).
- Follow-up (*live 2026-11-26 23:59 UTC, paper TWS, server 223, single account*): the last
  subscriber's cancel sent an explicit `subscribe=false` with the account field omitted (it
  names the account since #1604:
  [a multi-account IB Gateway ignores the unnamed cancel](#a-multi-account-ib-gateway-ignores-an-account-updates-cancel-without-the-account)).
  Sending `true` then that cancel before reading produced the initial dump and
  `AccountDownloadEnd`, followed by 2100. A replacement `true` produced a second complete dump
  whether it was sent immediately after the cancel or after a 3 s wait. A named unsubscribe
  (`false` with the account) also produced the first end marker before 2100 and the second dump
  afterward.
- **Not probed:** updates for the subscribed account after the other-account request (the
  account has no second account to switch to, and no change happened in the window), an FA
  account, RTH, or an unsubscribe while a dump is stalled. A position that closes while the
  stream is live: [a zero row](#a-closed-position-stays-in-the-account-updates-as-a-zero-row).

### A single-account IB Gateway ends account updates with or without the account code

*Live 2026-12-15 06:51-06:53 UTC off-hours, paper IB Gateway, server 226, single account, sync;
#1601.*

- Each cancel form ran on its own fresh connection: `reqAccountUpdates(true, account)`, the
  cancel 6 s later, then `true` for the account again 10 s after that. Inbound frames were
  counted from `IBAPI_RECORDING_DIR`.
- The subscribe gets the initial dump: 215 `AccountValue`, 1 `PortfolioValue`, 2
  `AccountUpdateTime`, then `AccountDownloadEnd`.
- `subscribe=false` with the account field omitted (the cancel `account_updates` sent before
  #1601): one request-less 2100 "API client has been unsubscribed from account data.", then
  nothing for 10 s. The second `true` got the full dump again with its end marker (same counts).
- `subscribe=false` with the account, and `subscribe` omitted with the account (the C# client's
  `createAccountDataRequestProto(false, acctCode)`): the same.
- So a single-account IB Gateway, like single-account TWS
  ([above](#a-second-reqaccountupdates-for-the-subscribed-account-draws-no-reply-unless-unsubscribed-first)),
  ends the subscription whether or not the cancel names the account. A multi-account IB Gateway
  does not ([below](#a-multi-account-ib-gateway-ignores-an-account-updates-cancel-without-the-account)).
- **Not probed:** the 3-minute `AccountUpdateTime` cadence after a cancel (the window was 10 s),
  RTH, an FA login.

### A multi-account IB Gateway ignores an account updates cancel without the account

*Live 2026-12-13 weekend, IB Gateway, server 228, two managed accounts, async; contributed in
#1600.*

- `reqAccountUpdates(true, account)` for one of the two accounts, then, after its
  `AccountDownloadEnd`, `AccountDataRequest` with `subscribe=false` and no account code. No 2100
  came for the rest of the recording. `AccountUpdateTime` and `PortfolioValue` frames went on
  after the cancel, followed by a second `AccountDownloadEnd`.
- The named cancel on the same gateway, same day (account field only, `subscribe` omitted):
  2100 came right after the `AccountDownloadEnd`, and no account frame followed it for the rest
  of the session.
- Together with the single-account Gateway entry above (server 226), the second account is the
  likely factor; server 228 vs 226 is not ruled out. `account_updates` names the account since
  #1604.
- **Not probed:** a cancel that names the *other* managed account; an FA login.

### A closed position stays in the account updates as a zero row

*Live 2026-12-01 14:58-15:04 UTC RTH, paper IB Gateway, server 226, single account, async;
#1415.*

- `reqAccountUpdates` live, then a 1-share F market buy: 1 s after the fill, one
  `PortfolioValue` with `position = 1`. A market sell 62 s later: 1 s after its fill, one
  `PortfolioValue` with `position = 0`, `marketValue = 0`, `averageCost = 0`,
  `unrealizedPNL = 0` and the realized loss (`-0.25`). No frame removes the row; the zero
  `PortfolioValue` is the only portfolio signal of the close.
- Each later portfolio refresh on the live stream (21 s, 43 s and 221 s after the close) resent
  the F row at `position = 0` with a moving `marketPrice`, beside two futures rows (ES, NQ)
  closed earlier in the session, also at zero.
- A fresh `reqAccountUpdates` on a second connection 240 s after the close dumped all three
  zero rows with the open positions before `AccountDownloadEnd`.
- So a closed position stays in the portfolio at zero: seen for at least 240 s, and the ES and
  NQ rows closed earlier in the session were still there. A zero-position row means flat, and
  a second subscriber seeded from the client's copy sees the same rows a fresh dump would.
- **Not probed:** whether the zero rows survive the daily reset or a gateway restart; a partial
  close; a short position closed; an FA account.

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
