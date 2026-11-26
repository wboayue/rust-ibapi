# Market data wire facts

Generic ticks, option computations, tick types and historical bars. Format: [README](README.md).

### ETF NAV generic ticks

*Live 2026-10-04 overnight, paper Gateway, server 220, SPY/QQQ; #946, #952. RTH re-run
2026-10-27, server 226.*

- `576` and `578` → 321 "Incorrect generic tick list". TWS's legal list for STK includes
  `577` (EtfNavLast), `614` (EtfNavMisc high/low), `623` (EtfFrozenNavLast), not 576/578.
- `577` → tick 96 `EtfNavLast` in RTH (SPY 769.72 vs last 769.75; QQQ 17 ticks in 45s, SPY
  1–4 per 20–60s). Nothing outside RTH.
- `614` → accepted, but no tick 98/99 in 60s SPY / 45s QQQ during RTH, no error.
- `623` → nothing in RTH (expected: frozen value, after close).
- **Not probed:** 623 → tick 97 after close with Frozen; 614 over a longer window (#946).

### Option computation volatility is a fraction

*Live 2026-10-27 RTH, paper Gateway, server 226, SPY 20261030 C770 @768.*

- `calculate_option_price`: 0.4 → $10.72, 0.1 → $2.12, 40.0 → $720 (4000% vol). So 0.4 means
  40%. Rustdoc previously said "percentage (e.g. 20.0)"; corrected.
- Same concept, different unit from VOL orders: [orders](orders.md#vol-order-volatility-is-percent).

### Option snapshot computations

*Live 2026-10-29 RTH, paper Gateway, server 226, AAPL 20261113 350C; #1121.*

- A snapshot with no generic ticks delivers all four computations: Bid, Ask, Last, Model.
  Model's `present_value_dividend` is None.
- STK snapshots fill every `Quote` field (12 ticks; bid/ask/last arrive as PriceSize), RTH and
  the overnight session alike (2026-10-29 23:55 ET: AAPL/SPY/IBKR, real bid/ask). No -1 seen.
- **Not probed:** a weekend (true no-quote) snapshot.

### TickEFP is never sent

*Live 2026-05-27, paper Gateway, server 220+; removed in v3.0 (#651).*

- AAPL, SPY, IBKR, SAP@IBIS, SIE@IBIS for ~5s each: 251 frames, all proto-framed, zero msg id
  47. The Eurex single-stock futures underlyings, the likeliest EFP triggers, returned other
  ticks normally.
- C# has no `TickEFPEventProtoBuf` handler, no `TickEFP.proto`, no version constant: EFP is
  text-only by design. Reintroduce only if those appear upstream.

### Historical schedule honors useRTH

*Live 2026-11-03 off-hours, paper, server 226; #1147.*

- `reqHistoricalData` with `whatToShow=SCHEDULE`, 5 days, `useRTH=1` vs `useRTH=0`:
  - AAPL (STK): RTH 09:30–16:00 ET; extended 04:00–20:00 ET. Five sessions each.
  - ES (FUT, CME, next quarter): RTH 08:30–16:00 CT; extended 17:00 (prior day) – 16:00 CT.
- Extended futures sessions are keyed by trade date: the session dated 11-02 starts Sunday
  11-01 17:00. The window also shifts forward one trade date (the session underway counts),
  so `reference` differs from the start date and the RTH and extended lists are not
  index-aligned.
- Settles that the flag changes the result; the C# client passes it through unchanged.
- **Not probed:** holidays / early closes, non-US exchanges, `TradingHours` on other
  security types (options, FX, crypto).

### CFD reroute ends the request on the TWS side

*Live 2026-11-10 RTH, paper Gateway, server 226, SMART CFDs AAPL/BMW/IBUS500/IBDE40; #1197.*

- Stock CFDs (AAPL con 120549942, BMW con 102284037): `reqMktData` and `reqMktDepth` (5
  rows) each draw exactly one frame, `RerouteMktDataReq` / `RerouteMktDepthReq`, naming the
  underlying's stock contract (AAPL 265598, BMW 14094) and exchange `SMART`. After it
  comes nothing: no ticks, no error, for 15s.
- TWS has already ended the CFD request. `cancelMktData` on the rerouted id draws 300
  "Can't find EId with tickerId". `cancelMktDepth` draws nothing, so the depth side was
  checked by slots instead: with six rerouted depth requests left uncancelled, a SMART-depth
  stock request is still accepted. The control, real depth requests left uncancelled,
  draws 309 "Max number (3) of market depth requests" on the third.
- Index CFDs (IBUS500, IBDE40) are not rerouted: `reqMktData` draws 354 (not subscribed)
  and `reqMktDepth` draws 10092 (deep data not supported for the security type/exchange).
- **Not probed:** delayed market data (type 3/4) on a CFD; snapshot requests; FX or
  commodity CFDs; a window longer than 15s; the async client.

### Bar trade fields (volume, WAP, count)

*Live 2026-11-15 Sun 22:25 ET (FX and CME Globex open, US equities overnight), paper, server
226; raw capture.*

- `reqRealTimeBars` MIDPOINT, EUR.USD and ES: `RealTimeBarTick.volume` (7) and `WAP` (8)
  **absent** in 7 of 7 frames; `count` sent as `-1`. TRADES on ES: all three sent with real
  values. EUR.USD TRADES draws 420 (no Last data for CASH).
- `reqHistoricalData` MIDPOINT and BID, 1-hour bars, AAPL, EUR.USD and ES: `volume` and `WAP`
  **sent** as `"-1"`, `barCount` as `-1`. TRADES sends real values.
- Settles that the two bar types differ: realtime leaves the fields out, historical sends a
  `-1` sentinel. C# reads an absent realtime value as unset (`decimal.MaxValue`).

*Live 2026-11-16, paper, server 226; raw capture; #1247.*

- A TRADES bar in which nothing traded sends volume `"0"`, count `0` and WAP as a price, not
  the `-1` sentinel: 428 of 541 historical 5-second AAPL premarket bars, 6 of 597 ES, 3 of 3
  realtime BTC/PAXOS.
- Realtime BID and ASK (EUR.USD, BTC/PAXOS) match MIDPOINT: volume and WAP absent, count `-1`.
  Historical ASK and BID_ASK (ES), MIDPOINT and ASK (EUR.USD), MIDPOINT (BTC/PAXOS): `-1` for
  all three. Keep-up-to-date `HistoricalDataUpdate` bars for MIDPOINT and BID: `-1` for all
  three (16 of 16, EUR.USD and BTC/PAXOS).
- ADJUSTED_LAST and AGGTRADES carry real trade values. HISTORICAL_VOLATILITY and
  OPTION_IMPLIED_VOLATILITY (AAPL) send volume `"1"`, count `0` and a WAP.
- Keep-up-to-date TRADES on BTC/PAXOS, 8 minutes: 97 update bars, all with `bar_count` (81
  with trades, 16 quiet). TWS answered 10299 ("use AGGTRADES") and streamed anyway.
- Settles that `-1` and absence both mean no trade data, while a quiet TRADES bar is a real
  zero.
- **Not probed:** AAPL realtime bars (no data overnight); a keep-up-to-date TRADES update bar
  without `bar_count` (#1057), for which stocks and futures need up-to-the-second data (2188 on
  the probing account).

### One-second bars reach back at most 2000 S

*Live 2026-11-23 21:21-21:32Z (after the US close; the ES runs during the 21:15-21:30Z CME halt
and after it), paper TWS, server 223. TRADES, regular hours.*

- AAPL, ending 2026-11-23 21:00 UTC: 1-second bars over 1800 S return 1800 bars and over 2000 S
  2000 bars (20:26:40 to 20:59:59 UTC). 2001, 2100, 2200, 2300, 2399, 2400 and 3600 S each draw
  162 "Historical Market Data Service error message:invalid step: 1", about 0.2 s after the
  request.
- 5-second bars: 3600 S returns 720 bars (0.4 s), 14400 S 2880 (0.6 s), 28800 S 5760 (11.4 s).
  Durations count trading seconds: the 28800 S request starts at 2026-11-20 19:30 UTC, the
  Friday session, while its reported window start (08:00 ET on the 23rd) is wall clock.
- ESZ6 (CME, no end date), halted and open alike: 1-second bars over 1800 and 2000 S succeed,
  2400 and 3600 S draw the same 162; 5-second bars succeed at 3600, 14400 and 28800 S. Bar
  counts fall short of the duration (1192 bars over 1800 S with CME open); the probe did not
  establish why. 28800 S took 54 s on both runs, and its reported window ends about 11 s
  after the previous request finished, so it was sent late or re-sent; not diagnosed.
- Settles the boundary: 2000 S passes and 2001 S fails for 1-second bars (bisected on AAPL;
  ESZ6 agrees at 2000 and 2400 S). Inferred: the limit is on the step count (duration over
  bar size), not on bars returned. ESZ6 returns fewer bars than steps (1192 over 1800 S), so
  its 2400 S request would hold about 1600 bars, yet it failed. Nor is it a bar cap shared by
  every bar size: 5760 five-second bars passed.
- **Not probed:** 5-second bars above 28800 S; other bar sizes' limits; ES in the
  22:00-23:00Z closure; the Gateway.

### Weekly and monthly bars are dated at the end of the period

*Live 2026-11-23 21:20Z (Monday, after the US close), paper TWS, server 223; AAPL TRADES, 3 M
ending now, regular hours; wire dates read from a recording.*

- Each bar carries a plain `YYYYMMDD` (decoded as `BarTimestamp::Date`).
- Weekly (14 bars): `20260828`, `20260904`, ... `20261120`, every complete week dated its
  Friday, then `20261123` for the current week.
- Monthly (4 bars): `20260831` (Mon), `20260930` (Wed), `20261030` (Fri; 31 Oct 2026 is a
  Saturday), then `20261123` for the current month.
- The current, incomplete week and month are dated today, the last trading day so far. The
  first weekly bar is cut by the window start (Sun 23 Aug) and still dated its end, 28 Aug.
- Intraday bars are stamped with their start (1-second bars over 20:30:00-21:00:00 UTC run
  from 20:30:00 to 20:59:59; [above](#one-second-bars-reach-back-at-most-2000-s)). Weekly and
  monthly bars are stamped with the end of the period instead; `HistoricalData::trim_to`
  documents both rules (#1267).
- **Not probed:** daily bars in this run; a holiday on a period's last weekday, so the last
  trading day is not separated from the last weekday; other instruments; the Gateway.

### Trade-price `whatToShow` by security type

*Live 2026-11-23 Mon 18:55-19:05 ET (FX, crypto and CME Globex open, US equities after hours),
paper TWS, server 223. Contracts: AAPL, ES Dec 26, EUR.USD, SPX, an AAPL option, a CBOT corn
option (OZC), the IBUS500 index CFD, XAUUSD, BTC on PAXOS.*

Accepted trade-price `whatToShow`, or the error a rejected one drew:

| Security type      | Historical bars                      | Realtime bars       | Historical ticks   |
| ------------------ | ------------------------------------ | ------------------- | ------------------ |
| STK, FUT, OPT, FOP | TRADES                               | not probed          | TRADES             |
| IND (SPX)          | TRADES (volume `0`)                  | not probed          | TRADES             |
| CASH (EUR.USD)     | none: TRADES 162                     | none: TRADES 420    | none: see below    |
| CMDTY (XAUUSD)     | none: TRADES 162                     | none: TRADES 420    | none: no answer    |
| CFD (IBUS500)      | none: TRADES 162                     | not probed          | none: no answer    |
| CRYPTO (BTC)       | AGGTRADES; TRADES after notice 10299 | AGGTRADES or TRADES | none: TRADES 10299 |

- AGGTRADES drew 10299 on historical bars for every type except crypto, and 420 on realtime bars
  for EUR.USD and XAUUSD. After that 10299, AAPL and ES historical bars arrive anyway as the
  TRADES series; EUR.USD draws 162 (2026-11-24, #1298). "Not probed" realtime cells drew 10089,
  354 or 420 for missing real-time permission. SPX drew 10187 for BID_ASK and MIDPOINT historical ticks.
- MIDPOINT, BID and ASK bars worked for every type except IND (162). ADJUSTED_LAST follows TRADES.
  HISTORICAL_VOLATILITY and OPTION_IMPLIED_VOLATILITY drew 162 except OPTION_IMPLIED_VOLATILITY
  on AAPL and SPX.
- 10299 names the expected value: "Expected what to show is AGGTRADES, please use that instead
  of TRADES" for BTC, and the reverse for the other types. 162 reads "No historical market data
  for EUR/CASH@FXSUBPIP Last 3600" (XAUUSD: `CMDTYBBO`, IBUS500: `UKBBO`).
- Realtime TRADES and AGGTRADES on BTC sent identical bars for five 5-second intervals in a row,
  so the realtime 10299 for crypto TRADES that the `AggTrades` rustdoc stated is not what this
  server does.
- 10299 on crypto TRADES bars is a substitution notice, not a rejection: TWS then sends the bars
  and `HistoricalDataEnd`, identical to an AGGTRADES request (BTC and ETH, 2026-11-24). It is a
  rejection only for historical ticks, where nothing follows it. The first run here recorded a
  client that ended the request on the notice and so dropped the bars.
- With `keepUpToDate`, BTC and ETH TRADES draw 10299, then the bars, `HistoricalDataEnd` and live
  updates; a later cancel draws 162. AGGTRADES draws 321 "Source price not supported with live
  updates" and nothing else, so TRADES is the only way to stream crypto trade bars. AAPL, ES and
  EUR.USD AGGTRADES with `keepUpToDate` draw 10299, then 321 (2026-11-24, #1298).
- Historical ticks TRADES on EUR.USD: TWS answers with one `HistoricalTicks` frame (midpoint
  ticks, size `"0"`, `done`), not `HistoricalTicksLast`. `historical_ticks(..).last()` does not
  read it and waits until its deadline. XAUUSD and IBUS500 drew no ticks and no error in 30 s, and were not
  captured raw.
- A stock CFD (AAPL, rerouted on `reqMktData`) drew no answer to TRADES or MIDPOINT historical
  bars within 40 s; realtime bars drew notice 2127 and no bars.
- The account has crypto market data (BTC on PAXOS) though it has no crypto trading permission.
- **Streaming requests during US hours** (*live 2026-11-24 16:41-16:43 UTC, paper TWS, server
  223; BTC on PAXOS and MSFT*): BTC realtime bars stream for `TRADES`, `AGGTRADES` and
  `MIDPOINT`; keep-up-to-date `TRADES` draws 10299, then the batch, `HistoricalDataEnd` and an
  update every 5 seconds, and `AGGTRADES` draws 321 alone. Tick-by-tick `Last`, `AllLast` and
  `BidAsk` stream BTC; tick-by-tick takes no `whatToShow`. MSFT, without real-time permission:
  realtime `TRADES` bars draw 420 ("No market data permissions for ISLAND STK"), `AGGTRADES`,
  `MIDPOINT` and every tick-by-tick type draw 10089, keep-up-to-date `TRADES` draws 162 ("HMDS
  query returned no data"), and `AGGTRADES` draws 10299 and then 321.
- **Not probed:** realtime bars for STK, FUT, OPT, FOP, IND and CFD with real-time permission;
  BOND, WAR, FUND, IOPT, EC, BAG; crypto on ZEROHASH; live accounts.

### Historical bars for a continuous future take no end date

*Live 2026-11-16 Mon 02:20 ET (CME Globex open), paper, server 223.*

- `reqHistoricalData` on ES `CONTFUT`, 1-hour TRADES bars: a 2-day duration with no end date
  returns 16 bars (2026-11-12 14:30 to 2026-11-13 21:00 UTC). The same request with an end date
  of 2026-11-13 21:00 UTC returns error 10339, "Setting end date/time for continuous future
  security type is not allowed". `between` sent an end date, so it got 10339 too.
- Settles that `between` on a continuous future must omit the end date and ask for a duration
  reaching back to `start` from now.
- **Not probed:** `keepUpToDate` streaming; CONTFUT on another exchange.

### Continuous future: schedule rejects an end date, ticks accept one; bar depth and cost

*Live 2026-11-22 Sun 19:56 ET (CME Globex open), paper, server 226. ES `CONTFUT`, extended
hours, TRADES.*

- `reqHistoricalData` with `whatToShow` SCHEDULE, 5 D: with an end date of 2026-11-13 20:00 UTC,
  error 10339, the same text as for bars. With no end date, 5 sessions.
- `reqHistoricalTicks`, 100 trade ticks: with an end date of 2026-11-13 20:00 UTC, 114 ticks
  ending 19:59:52; with a start date of 15:00 UTC, 128 ticks from 15:00:00. No 10339 either way.
- Bars with no end date: the bar-size step limit still applies. 1-second bars over 1800 S
  return 1800 bars; over 1 D they draw 162 "invalid step: 1". The boundary is 2000 S
  ([one-second bars](#one-second-bars-reach-back-at-most-2000-s)).
- Longer durations are accepted but slow. 1 M of 30-second bars took 74 s (55433 bars), 1 M of
  1-minute bars 73 s (27720), 1 Y of hourly bars 41 s (5896), 5 Y of hourly bars 122 s
  (16063). 2 M of 30-second bars and 1 Y of 1-minute bars did not finish within 90 s.
- History is shallower than asked: 5 Y of hourly bars starts 2023-09-27, and 20 Y of daily bars
  returns 1391 bars from 2021-06-07.
- Settles that schedule's `ending()` needs the same up-front rejection as bars and ticks'
  does not, and that `between` on a continuous future pays for `now - start` in wall-clock
  time rather than drawing an error.
- **Not probed:** whether the 90 s timeouts end in data or an error; bid/ask and midpoint
  ticks; daily bars over 5 Y or less.

### Continuous future 1-second bars: the 2000 S limit counts from now

*Live 2026-11-23 21:22Z (CME halt) and 21:31Z (CME open), paper TWS, server 223; ES `CONTFUT`,
1-second TRADES, `between`.*

- `between` sends no end date for a continuous future and asks for `now - start`, rounded up
  to a whole second ([no end date](#historical-bars-for-a-continuous-future-take-no-end-date)).
- `[now - 3000 s, now - 2500 s)` draws 162 "invalid step: 1" on both runs, although the range
  is 500 s.
- `[now - 1500 s, now - 1000 s)` returns exactly 500 bars on both runs (21:06:07 to 21:14:26
  UTC with CME open).
- Settles that the [2000 S limit](#one-second-bars-reach-back-at-most-2000-s) applies to
  `now - start`: a 1-second `between` on a continuous future must start no more than about
  2000 s before now, however short the range.
- **Not probed:** ranges starting between 2000 and 2500 s back; other bar sizes.

### Historical tick pages: whole seconds, but one tick of a quote page's earliest second

*Live 2026-11-13 Fri near the US cash open (ES Z6, trades) and 2026-11-23 Mon 04:30 ET (ES
Z6, all three types, extended hours), paper TWS, server 223.*

- The end is read to the whole second and its second is excluded: ending at 14:30:00 returns
  trades up to 14:29:59, and ending at 14:28:35.5 returns the same ticks as 14:28:35. Ending
  at 09:17:01.5 and at 09:17:01 return the same bid/ask, midpoint and trade ticks.
- A trade page holds whole seconds, so it can exceed the count asked for: 100 trades ending
  09:17:01 returned 115, the earliest second (09:16:36) holding all 21 of its trades.
- A bid/ask or midpoint page holds whole seconds after its earliest second, but only one tick of
  that second. In all 12 quote pages probed (2 ends, 100 and 1000 ticks, both types) the
  earliest second held 1 tick; the same seconds hold 4 to 95 when they are not the earliest.
- So a page that ends where the previous page's earliest second begins loses that second's
  quotes but no trades. Over 09:16:46.5 to 09:18:46.5, paging that way returned 4345 bid/ask
  ticks with 100-tick pages and 5852 with 1000-tick pages; refetching the earliest second
  returned 6185 with both, and the same 511 trades and 992 midpoints with both.
- A stock pages the same way: AAPL trades over 2026-11-23 15:00 to 15:02 UTC (RTH) returned
  the same 5845 trades with 100-tick and 1000-tick pages.
- A request ending in a closed market returns the ticks before it: AAPL trades over Saturday
  2026-11-21 15:00 to 15:02 UTC (RTH) paged to `start` with no ticks in the range. A request
  ending before TWS's tick history returns no ticks: AAPL trades over 2005-01-03 15:00 to
  15:02 UTC (extended hours) got an empty first page. *Live 2026-11-23, paper TWS.*
- A quote page holds every tick of its latest second even when that second holds more than
  the count asked for, plus one tick of the second before it, so it always spans two seconds.
  AAPL quotes ending 2026-11-25 15:00:10 UTC (RTH): with 1 and with 10 ticks asked, midpoint
  pages held 13 ticks of 15:00:09 and 1 of 15:00:08, and bid/ask pages held 41 and 1; with
  100, midpoint held 13, 111 and 1 tick of 15:00:09, :08 and :07, and bid/ask 41, 192 and 1.
  `between(15:00:00, 15:00:10)` returned the same 463 midpoints and 821 bid/asks, the same
  per second, with 1-, 10- and 1000-tick pages, all `ReachedStart`. *Live 2026-11-28 Sat,
  paper Gateway, server 226; #1262.*
- Settles the paging rules of `HistoricalTicksBuilder::between` and `latest`, and when they
  report `PagingStop::ReachedStart` or `PagingStop::EmptyPage`. A quote page whose ticks all
  fall in one second has no partial earliest second (its latest second is whole), as at the
  start of TWS's history.
- Pacing: the two-minute ES Z6 run with 100-tick pages sent its requests back to back. After
  the first 20 or so, TWS answered about every 6 s, with no pacing error (as reported on #1262,
  2026-11-23).
- **Not probed:** `IgnoreSize::Yes` pages, trade pages smaller than one second's trades,
  whether the single tick is the first or the last of its second.

### Size fields are always sent

*Live 2026-11-15 Sun 22:25 ET, paper, server 226; raw capture, same session as above.*

- Every frame carried its size: `TickSize.size` (35 frames, tick types 0/3/5/8; `"0"` sent
  explicitly twice), tick-by-tick Last (ES, 9) and BidAsk (EUR.USD and ES, 40) sizes, and
  `MarketDepth` size (EUR.USD and ES, 80, insert and update). `TickReqParams.minTick` and
  `snapshotPermissions` were sent for all three contracts (`0` explicitly for EUR.USD).
- So decoding an absent size as `0` changes nothing observed; these stay `f64`.
- **Not probed:** `MarketDepthL2` (AAPL depth drew 10092); RTH equity ticks; AAPL
  tick-by-tick (no data overnight).

### `TickReqParams` precision fields

*Live 2026-11-15 Sun 22:25 ET, paper, server 226; raw capture; #1251.*

- `reqMktData` first frame: `lastPricePrecision` and `lastSizePrecision` sent as `"0.000001"`
  for AAPL, absent for EUR.USD and ES. Steps, not digit counts; the same values
  `ContractData` carries ([contracts](contracts.md#event-contract-minalgosize-and-precision-fields)).
- Not decoded: one stock out of three contracts, with no documented meaning.
- **Not probed:** options, crypto, non-US stocks.

### Index ticks

*Live 2026-11-24 Tue 09:41-09:44 UTC (Xetra open; CBOE, OSE and HKFE closed), paper, server 223;
#1284. US trading hours: live 2026-11-24 16:00-16:02 UTC (CBOE and Nasdaq open), paper TWS,
server 223.*

- `reqMktData` real-time on SPX (CBOE), DAX and ESTX50 (EUREX), N225 (OSE.JPN) and HSI (HKFE):
  354 for each; this account has no index subscription. Delayed data (type 3) arrives after a
  10167 notice.
- Delayed, on SPX, DAX, N225 and HSI: one `DelayedBid` and one `DelayedAsk` of `-1` with size
  `0` at the start, never a real one. `DelayedLast` is a real price with size `1`, closed markets included (SPX
  `7236.85`, N225 and HSI their last value), with a `DelayedLastTimestamp`. No `-1` last price
  arrived.
- `DelayedOpen` is `0` (a price tick, no size) on all four, DAX included while it traded.
  `DelayedHigh` and `DelayedLow` are real; SPX sent neither while CBOE was closed.
- DAX during its session: a new `DelayedLast` every 5 seconds, size `1` each time.
- Settles that an index's bid and ask are the no-quote placeholder of every other contract
  (`-1` with size `0`, #1284), and that its last price is a value, not a placeholder, even with
  the market closed. Inferred: the size `1` is not a traded size.
- **US trading hours**: delayed SPX (CBOE), NDX (NASDAQ) and VIX (CBOE) the same way. One `DelayedBid`
  and one `DelayedAsk` of `-1` with size `0` first, then a `DelayedLast` with size `1` and a
  `DelayedLastTimestamp` every 5 seconds (SPX `7158.43`, `7154.96`, ...). `DelayedOpen` was `0`
  on all three with the session open; `DelayedHigh`, `DelayedLow` and `DelayedClose` (the
  previous close) were real. `DelayedVolume` came as a small count that grew (SPX `4535`, then
  `4565` 10 s later; NDX `4561`; VIX `1776`, then `1778`); what it counts was not
  established, since an index does not trade. Real-time on SPX and VIX: 354.
- **Not probed:** real-time index data (no subscription); delayed ESTX50; an index before its
  first value of a day; snapshots.

### Delayed volume is negative or wrong on the wire

*Live 2026-11-24 01:00Z (Monday 20:00 ET, after hours), paper TWS, server 223; raw capture.*

- `reqMktData` for US stocks under market data type 3 (delayed, streaming, generic tick 165)
  and 4 (delayed frozen, snapshot). `TickSize` tick type 74 (`DelayedVolume`) carried
  negative decimal strings for MSFT (`"-235087060"`, then `"-234537060"` 10 s later), NVDA,
  INTC, F, SPY and QQQ, in both modes. The raw frame holds the text: field 3, length 10,
  `2d 32 33 35 30 38 37 30 36 30` (`-235087060`). The decoder parses that string to the same
  `f64`; nothing narrows it to 32 bits. An earlier run (snapshot, 23:49Z) saw MSFT
  `-1232329840`.
- The values also disagree with the day's volume where they are positive. Daily TRADES bars
  for 2026-11-23, extended hours: AAPL 41,406,011 against `DelayedVolume` 48,288,217; AMD
  42,241,724 against 2,119,449,190; IBKR 4,649,304 against 1,226,539,095. Neither the raw
  value nor a 32-bit unwrap of it (adding 2^32, with or without a factor of 100) matches the
  bar volumes, so a caller cannot repair the value or tell a bad positive one from a real one.
- Other size ticks in the same runs were plausible and never negative: `AvgVolume` (21, e.g.
  MSFT `"596315"`), `DelayedBidSize` (69) and `DelayedAskSize` (70).
- TSLA drew 10089 and no ticks; SPY and QQQ answered with delayed data.
- **Not probed:** real-time `Volume` (8) (no real-time US equity permission on this account);
  delayed volume during regular hours; other markets.

### Historical ticks of another kind

*Live 2026-11-24 00:46Z (Monday 19:46 ET, off-hours), paper TWS, server 223; raw capture.*

- `reqHistoricalTicks` TRADES, 50 ticks ending 2026-11-23 20:00 UTC, for EUR.USD (IDEALPRO),
  XAUUSD (CMDTY, SMART) and the IBUS500 CFD: one `HistoricalTick` (midpoint) frame each, with
  `isDone` true, then nothing for 20 s. No `HistoricalTickLast` frame and no error. EUR.USD
  sent the same 56 ticks for TRADES and for MIDPOINT (first tick 1.09043, `size` `"0"`).
  1,000 ticks and a `startDateTime` request instead of an end date answered the same way.
- AAPL TRADES got one `HistoricalTickLast` frame (114 ticks, `isDone` true). An AAPL TRADES
  window with no ticks (start 2026-11-24 00:30 UTC, regular hours) got one
  `HistoricalTickLast` frame with no ticks and `isDone` true: an empty answer keeps the
  requested kind, so a frame of another kind means TWS has none of the requested kind.
- BID_ASK and MIDPOINT were each answered with their own kind for all four contracts. Earlier
  the same day (23:56Z), SPX index BID_ASK and MIDPOINT drew error 10187 and BTC (PAXOS)
  TRADES drew 10299 ("Expected what to show is AGGTRADES"): errors, not another kind.
- So `historical_ticks(..)`'s terminals end with `Error::UnexpectedTickKind` on a frame of
  another kind. Before, the frame was skipped and the call waited forever (or until
  `one_shot_timeout`), because the channel stays open.
- **Not probed:** a BID_ASK or MIDPOINT request answered with another kind (none provoked);
  futures, options and bonds TRADES without trades; whether the substitute frame is ever
  split across several frames with `isDone` false.

### Tick-by-tick sizes and `IgnoreSize`

*Live 2026-11-16 03:33Z (Sunday evening ET), paper Gateway, server 226, BTC/PAXOS; #1244.*

- `last` / `all_last` (24 frames) and `bid_ask` (121 frames, both `IgnoreSize` values): every
  frame carried its size fields (`size`; `size_bid` and `size_ask`).
- `mid_point` (84 frames): no size field in any frame.
- `bid_ask` with `IgnoreSize::Yes` (one window, 40 updates read): every update changed a price
  (0 of 39 consecutive pairs with both prices unchanged). With `IgnoreSize::No` (two windows, 40
  updates read in each), 12 of 39 and 4 of 39 pairs changed only sizes. Consistent with `Yes`
  dropping size-only updates rather than the size fields.
- Requested right after the `IgnoreSize::No` subscription on the same contract was cancelled,
  `IgnoreSize::Yes` got no frames and no error in 25 s. Requested first, it delivered. One run,
  not explained.
- Historical ticks (live 2026-11-15 08:27 ET, Sunday, paper Gateway, server 226; AAPL ticks of
  2026-11-13): every trade tick (1018) carried `size` and every bid/ask tick (17) `size_bid` and
  `size_ask`; every midpoint tick (19) carried `size`, always `"0"`.
- Historical bid/ask ticks with `IgnoreSize` (live 2026-11-16 05:02Z, Monday 00:02 ET, paper
  Gateway, server 226; AAPL, 200 ticks requested ending 2026-11-13 21:00 UTC, all returned
  ticks fall in 20:59:58-59 UTC; each request drew notice 2188 and still delivered): decoded
  from the capture, `Yes` 475 ticks and `No` 1009, every one with `size_bid` and `size_ask`. 0
  of 474 consecutive `Yes` pairs and 534 of 1008 `No` pairs had both prices unchanged: `Yes`
  drops size-only updates here too.
- ES and EUR.USD tick-by-tick sizes, all sent: [Size fields are always sent](#size-fields-are-always-sent).
- **Not probed:** live stock ticks during RTH, live accounts, TWS rather than the Gateway.

### Historical ticks reply

*Live 2026-11-15 weekend (Sunday 08:27 ET), 2026-11-16 RTH (09:58 ET) and 2026-11-16 after the
close (17:58-18:05 ET), paper Gateway, server 226; the first two runs AAPL with `ending`
2026-11-13 20:00 UTC, the third AAPL, SEB, ES, EUR.USD and BTC/PAXOS with `starting` or `ending`;
#1317.*

- Every answered request (23) got one frame with `is_done` true. With `ending`: 10 trades asked
  → one `HistoricalTickLast` of 14 ticks; 1000 asked → 1004; 10 midpoints → one `HistoricalTick`
  of 19; 10 bid/asks → one `HistoricalTickBidAsk` of 17. Notice 2188 preceded each AAPL frame.
- TWS returns whole seconds, so a reply can be much longer than asked. AAPL trades with
  `starting` at the open (2026-11-13 14:30:00 UTC): 10 asked → 332 ticks, all in that second;
  1000 asked → 2058 ticks over three seconds. Ticks arrive oldest first.
- A midpoint or bid/ask reply holds one tick of its earliest second. That was so in all 10
  distinct replies with more than a few ticks per second (12 frames, the 20:00 requests being
  repeated in two runs), where later seconds held up to 385. With `starting`, that tick is
  stamped before the start (14:29:59 for a 14:30:00 start; 14:28:56 on the thin ES 202712). A
  trades reply with `starting` returned its first second whole: the open's second held 332 ticks
  whether 10 or 1000 were asked.
- A contract with no trades in the window gets one frame with no ticks (ES 202712).
- 1001 and 5000 trades asked → 10187 "Failed to request historical ticks:Max length exceeded"
  and no frame. 0 asked → 321 "... Number of ticks must be > 0". IB's historical-ticks page
  (interactivebrokers.com/docs/tws-api/doc/md/historical-ticks.md) reads "Max is 1000 per
  request".
- Trades asked for a forex pair (EUR.USD): no error, and the reply is a `HistoricalTick`
  (midpoint) frame, not `HistoricalTickLast`, so `last()` fails with
  `Error::UnexpectedTickKind`; see [Historical ticks of another kind](#historical-ticks-of-another-kind).
  Use `mid_point()` or `bid_ask(..)` for forex. BTC/PAXOS trades
  → 10299 "Expected what to show is AGGTRADES".
- The reply is finite and one frame here, which is why `historical_ticks` returns a `Vec`; the
  crate still reads frames until `is_done`, so a reply TWS split would be returned whole.
- Anchors (*live 2026-11-29 03:53Z (Saturday 22:53 ET), paper Gateway, server 226; #1374*),
  AAPL trades of 2026-11-25 (UTC, RTH), 1000 asked:
  - Neither a start nor an end → 10187 "Failed to request historical ticks:2 out of
    startTime/endTime/timeLength parameters have to be specified".
  - Start 15:00:00 alone → 1011 ticks, 15:00:00 to 15:00:16.
  - Start 15:00:00 with an end of 15:00:02, or of 16:00:00 → the same 1011 ticks.
  - Start 15:00:02 with end 15:00:00 (end before start) → answered from 15:00:02.
  - So TWS ignores the end when a start is given, which is why `HistoricalTicksBuilder` takes
    exactly one anchor.
- **Not probed:** whether the 1000 cap depends on the account or its market data subscriptions
  (one paper account); a reply of more than one frame, which was not seen; non-US stocks; both
  anchors with bid/ask or midpoint ticks.

  (one paper account); a reply of more than one frame, which was not seen; non-US stocks.

### 10299 `whatToShow` substitution

*Live 2026-11-24 10:20-10:35 UTC, paper TWS, server 223; #1286.*

10299 names the `whatToShow` TWS expects: "Expected what to show is AGGTRADES, please use that
instead of TRADES" on crypto, "Expected what to show is TRADES ..." on others. What follows it:

| Request | Contract, `whatToShow` | After 10299 |
| --- | --- | --- |
| Historical bars (`fetch`, `subscribe`) | BTC, ETH (PAXOS) `TRADES` | the bars and `HistoricalDataEnd`; bars identical to an `AGGTRADES` request |
| Historical bars | AAPL, ES `AGGTRADES` | the `TRADES` bars and `HistoricalDataEnd` |
| Historical bars | EUR.USD `AGGTRADES` | 162 "No historical market data" |
| `keepUpToDate` bars (`subscribe_with_updates`) | BTC, ETH `TRADES` | the bars, `HistoricalDataEnd`, then updates every few seconds; a cancel draws 162 (cancelled) |
| `keepUpToDate` bars | AAPL, EUR.USD, ES `AGGTRADES` | 321 "Source price not supported with live updates" at once (AAPL, again 2026-11-26: same millisecond, then nothing for 65 s); a cancel draws 366 |
| Historical ticks | BTC, ETH `TRADES` | nothing for 20 s; a cancel draws no reply |

- Without 10299: crypto `AGGTRADES` bars come with no notice; crypto `AGGTRADES` with
  `keepUpToDate` draws 321 and nothing else, so `TRADES` is the only way to stream crypto bars.
- `head_timestamp` with crypto `TRADES` or `AGGTRADES` answers with no 10299 (2019-03-13 for
  BTC). With `AGGTRADES` on AAPL, EUR.USD and ES it draws 162. `histogram_data` takes no
  `whatToShow` and answers for BTC and ETH.
- A cancel sent within ~1 ms of the 10299 on a crypto `TRADES` `keepUpToDate` request (earlier
  run) drew 366 while the updates kept coming: TWS had not yet set up the substituted query.
  One sent seconds later drew 162 and stopped them.
- **Not probed:** other crypto venues (ZEROHASH), RTH equities, bar sizes other than 1 hour
  and 1 minute.
