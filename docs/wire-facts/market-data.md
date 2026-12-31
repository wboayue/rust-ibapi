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
- `614` over 20 min (*live 2026-12-01 10:10-10:30 ET RTH, paper Gateway, server 226*; SPY,
  QQQ, IWM, GLD, TLT, 614 alone): no tick 98 or 99, no error, while ~17,500 other ticks arrived.
  TWS accepts 614 and sends nothing for it, at least in the first hour after the open.
- **Not probed:** 623 → tick 97 after close with Frozen; 614 near the close or with Frozen
  data (#946).

### Generic ticks 760 and 787 on server 226

*Live 2026-12-01 10:16 ET RTH, paper Gateway, server 226; #1156.*

- `760` (combo implied bid/ask, server 227) → 321 "Incorrect generic tick list of 760. Legal
  ones for (BAG) are: ..." on a `QQQ,SPY` BAG, and the same with "(STK)" on AAPL. TWS rejects
  it; it does not ignore it. The BAG without generic ticks streamed (bid, ask, sizes, high,
  low, close, volume).
- `787` (odd lot) on AAPL streamed odd-lot bid, ask, sizes and exchanges.
- **Not probed:** 760 on server 227 or later (ticks 112/113); 787 below server 225.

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

### No-quote sides

*Live 2026-11-23 Mon 18:47-19:00 ET (US equities and options closed, FX and CME Globex open,
CBOT grains closed), paper TWS, server 223. Real-time data only for EUR.USD and XAUUSD; US
stocks drew 10089 for every market data type, CME and CBOT 354 / 10167 (delayed only).*

`reqMktData`, streaming and snapshot. A side with no quote arrives as a placeholder price with
size `"0"`, in one `TickPrice` or split across a `TickPrice` and a size tick (2026-12-01, below):

| Contract                               | Data type               | Empty side (price, size) |
| -------------------------------------- | ----------------------- | ------------------------ |
| AAPL options, far strikes              | delayed                 | `-1`, `0`                |
| SPX                                    | delayed                 | `-1`, `0` (bid and ask)  |
| CBOT corn options (OZC, magnifier 100) | delayed                 | `-100`, `0`              |
| AAPL put vertical (BAG)                | delayed, delayed-frozen | `0`, `0`                 |

- The last price uses the same placeholder: `-1` / `-100` with size `0` where nothing traded.
  EUR.USD sends a real last price with size `0`, so a zero size alone does not mean "no last".
- Delayed-frozen on the AAPL 110 put: first `-1` / `0` for bid and ask, then
  `MarketDataType::DelayedFrozen` and a real ask (`0.01` x `5`) with no new bid tick, so the bid
  stays empty. The 425 put got a real frozen bid and ask.
- Negative prices with sizes are real: an ES Dec/Mar calendar (BAG, delayed) quoted `-71` x `1` /
  `-68.75` x `2`, and the reverse spread `68.75` / `71`.
- Every bid, ask and last price tick in this run carried its size. A later run sent the
  placeholder without one (below).
- Historical bid/ask ticks: an AAPL 110 put (2026-11-23 20:55-21:00 UTC) sent all 1009 ticks with
  bid `0` x `0` and a real ask. AAPL (2166) and a corn option (1001) had no zero or negative
  value; no tick carried `-1`.
- Tick-by-tick bid/ask on EUR.USD (11 frames): real prices and sizes. AAPL drew 10089, ES 10189;
  EUR.USD `last` drew 10189 ("No historical market data ... Last").
- Price tick attributes: none of 170 delayed price ticks (ES, ZC, OZC, SPX, US stocks and options,
  BAGs) set any flag, `can_auto_execute` included. Real-time EUR.USD bid and ask set
  `can_auto_execute` (10 of 12 ticks; XAUUSD did not); `pre_open` was never set.
- *Live 2026-12-01 Tue 17:30 ET, paper Gateway, server 226, snapshots after the US close:* the
  account now receives real-time US data (a delayed request got `MarketDataType::Realtime` and
  non-delayed tick types). The empty bid and ask of AAPL Dec 2026 110 put and 400 call came as
  `-1` x `0` with `can_auto_execute` set, so a placeholder can carry attributes. Real AAPL, SPX
  and EUR.USD quotes set no flag in this run, unlike the 2026-11-26 EUR.USD run; cause unknown.
- *Live 2026-12-01 Tue 17:46-18:32 ET, paper Gateway, server 226, CBOT corn options (OZC Mar and
  Jul 2027, far strikes; real-time):* the placeholder arrives in two forms. Ten snapshots in
  one session sent bid and ask as `-100` x `0` in one tick. A later session on OZCH7 C1500 sent
  `-100` with no size: streaming followed it with separate `BidSize` / `AskSize` `0` ticks,
  snapshots sent no size at all. Untraded options sent no last price, only `LastSize` `0`.
  Frozen data for the same option: a real ask `0.125` x `40869`, no bid tick.
- *Live 2026-12-01 Tue 18:53 ET, paper Gateway, server 226, combos (BAG), real-time, 20 s
  streaming and a snapshot each:* ES Z6/H7 and ZC Z6/H7 long and short calendars. Every real
  bid, ask and last, negative ones included (`-70.15` x `2`, `-14.75` x `1`), came with its size
  in one tick; no size-less negative price. Streaming then repeats each size as its own
  `BidSize` / `AskSize` / `LastSize` tick, so after a `0` x `0` placeholder the size stays `0`.
  An AAPL Dec 115/110 put vertical (US closed) streamed `0` x `0` bid and ask plus size ticks of
  `0`; its snapshot sent bid and ask `0` with no size.
- Real-time EUR.USD (IDEALPRO) for 10 minutes (*live 2026-11-26 16:28-16:38 UTC, US
  Thanksgiving holiday, paper TWS, server 223*): 427 bid and ask `TickPrice` ticks and 1157
  `BidSize` / `AskSize` ticks, none with size `0` and none with a price of `0` or below.
- In these captures, every placeholder price came with size `0`, and every real quote, negative
  ones included, with a positive size. A positive price with size `0` on a bid or ask was never
  seen.
- **Not probed:** `pre_open` during a real-time pre-open or halt (no such data on this account;
  delayed ticks carry no attributes); empty sides in tick-by-tick bid/ask or last (no real-time
  data on an illiquid contract); real-time equity and option quotes in US hours (the account had
  no real-time US data before 2026-12-01, and that run was after the close); a
  size-only tick for a side after its no-quote price tick.

### Option computation ticks during US hours

*Live 2026-11-24 15:57-16:04 UTC, US market open, paper TWS, server 223; streaming `reqMktData`
for 30 s on AAPL Dec 2026 350 call and put, Nov 27 350 call and Dec 500 call, and ES Dec 2026
7500 call and put; raw capture decoded.*

- Delayed data (type 3): `DelayedBidOption` (80), `DelayedAskOption` (81), `DelayedLastOption`
  (82) and `DelayedModelOption` (83), 172 frames in all. Bid, ask and last arrived 6 to 12 times
  per contract in 30 s, the model 1 to 4 times. No real-time computation tick (10 to 13) came.
- Real-time data (type 1) on the AAPL options and the ES option: error 354 (not subscribed), and no
  computation tick.
- A field TWS has not computed is sent as a value, never left out: `-1` for implied volatility
  and the option price, `-2` for delta, gamma, vega and theta. Every frame carried all eleven
  fields. 20 of the 158 bid, ask and last frames carried `-1` and `-2` for implied volatility
  and every greek, 11 of them also `-1` for the price (a side with no quote); the other 138
  carried them all. The first model frame of the AAPL 350 call sent present value of dividends
  `-1`, its later ones `0`; bid, ask and last sent `0` there every time.
- A real value can equal a sentinel of the other group: `DelayedLastOption` on the ES 7500 put
  sent theta `-1.0`, then `-1.25`, `-0.5` and `-0.0` as its last price aged (the other
  computations of that put had theta about `-1.9`). Theta `-1` is a value; only `-2` means not
  computed for a greek.
- `tick_attribute` was `0` (return based) on every frame. `underlying_price` was always set.
- **Not probed:** real-time computations (no option data permission); snapshots during US
  hours; index options. Whether a real greek of exactly `-2` (theta near `-1.9` was seen) is
  sent as `-2` and so read as not computed.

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

### Zero and negative durations; `SCHEDULE` through a bar request

*Live 2026-12-02 RTH, paper, server 226; #1458.*

- `reqHistoricalData`, AAPL, no end date: `0 D`, `0 S`, `0 W`, `0 M`, `0 Y` → 321 "Historical
  data requested duration is invalid"; `-1 D` and `-60 S` → 321 "When specifying a unit,
  historical data request duration format is integer{SPACE}unit (S|D|W|M|Y)". A `1 D` control
  returned bars. `historical_schedule` with `0 D` → the same 321. The client now rejects a
  count that isn't positive before sending.
- `whatToShow=SCHEDULE` with 1-day bars over `5 D` is answered with a `HistoricalSchedule`
  frame, not bars. The bar subscription skipped it as undeclared and the request ran into its
  20 s one-shot timeout. The client now rejects `WhatToShow::Schedule` on `historical_data`.
- **Not probed:** negative `W`, `M` and `Y` counts; `historical_schedule` with a zero count in
  units other than `D`; other security types; other bar sizes with a zero duration;
  `head_timestamp` with `SCHEDULE`.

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
  draws 309 "Max number (3) of market depth requests" on the third. A later TWS 223 run drew it
  on the fourth ([Market depth rates, rows and refusals](#market-depth-rates-rows-and-refusals)),
  and so did Gateway 226 on 2026-12-04 ([Depth request limit and the cancel after
  309](#depth-request-limit-and-the-cancel-after-309)).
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
- In these server 226 captures, realtime bars omit volume and WAP, while historical bars send
  the `-1` sentinel. C# reads an absent realtime value as unset (`decimal.MaxValue`).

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

*Live 2026-11-23 Mon 18:55-19:05 ET (FX, crypto and CME Globex open, US equities after
hours), paper TWS, server 223; raw capture; #1285.*

- `reqRealTimeBars` MIDPOINT, BID and ASK, EUR.USD, XAUUSD and BTC (PAXOS): `volume` (7) and
  `WAP` (8) **sent** as `"-1"` and `count` as `-1` in every frame, where server 226 left volume
  and WAP out. TRADES and AGGTRADES on BTC send real values.
- `reqHistoricalData` MIDPOINT, BID, ASK and BID_ASK, 1-hour bars (AAPL, ES, EUR.USD, an AAPL
  option, a CBOT corn option, the IBUS500 CFD, XAUUSD, BTC) and daily bars (AAPL, ES,
  EUR.USD): `-1` for all three, as on server 226. An SPX TRADES bar sends `volume` and `WAP`
  as `"0"` with a real `barCount`.
- The corn option (OZC, price magnifier 100) sends the non-TRADES `WAP` as `"-100"`, `-1` times
  the magnifier. `volume` and `barCount` stay `-1`.
- Volatility and adjusted bars (2026-11-25 Wed 11:10 ET, US equities open, same server; decoded
  values, 1-hour bars over 2 days, AAPL): ADJUSTED_LAST sent real volume, WAP and count, the
  same as TRADES (9 bars). HISTORICAL_VOLATILITY (1 bar) and OPTION_IMPLIED_VOLATILITY (10 bars)
  sent volume `1` and count `0` on every bar, with the WAP a volatility (`0.289`, `0.260`), as
  on server 226.
- Settles that a realtime bar can carry either form, and that the WAP sentinel scales with the
  price magnifier, so only a volume test can tell it from a price.
- **Not probed:** realtime bars on a magnified contract; TRADES `keepUpToDate` updates (BTC draws
  10299 for TRADES and 321 "Source price not supported with live updates" for AGGTRADES).

### One-second bars reach back at most 2000 S

*Live 2026-11-23 21:21-21:32Z (after the US close; the ES runs during the 21:15-21:30Z CME halt
and after it), paper TWS, server 223. TRADES, regular hours. The Gateway bullet: live
2026-12-11 23:13Z and 2026-12-12 02:49Z (Friday, after the US and forex closes), paper Gateway,
server 226; #1599.*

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
- The Gateway agrees, with and without `keepUpToDate`. EUR.USD `MIDPOINT` with `keepUpToDate`:
  1800 S and 2000 S returned bars; 2001 S, 3600 S, 28800 S, 86399 S, 1 D and 2 D each drew the
  same 162 in about 60 ms, twice each. Without it: 2000 S returned bars, 2001 S, 3600 S and 1 D
  drew the 162. AAPL `TRADES` with `keepUpToDate` at 3600 S, 86399 S and 1 D drew it too. In
  the second run 1 D, 1 W, 1 M and 1 Y each drew it for EUR.USD `MIDPOINT` and AAPL `TRADES`,
  with and without `keepUpToDate` (16 of 16). So every unit but `S` is refused at 1-second bars
  at a count of 1, and the crate rejects such a request before sending.
- **Not probed:** 5-second bars above 28800 S; other bar sizes' limits; ES in the
  22:00-23:00Z closure.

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
- A week cut short by a past end is dated the day of that end (probed with a Tuesday end, [measured
  2026-12-29](#a-daily-or-weekly-bar-holds-its-whole-session-past-the-requests-end)).
- **Not probed:** daily bars in this run; a holiday on a period's last weekday, so the last
  trading day is not separated from the last weekday; other instruments; the Gateway.

### A daily or weekly bar holds its whole session, past the request's end

*Live 2026-12-28 17:14 UTC (Monday), paper TWS, server 228; AAPL `TRADES` and EUR.USD
`MIDPOINT`, with end times on Tuesday 2026-12-15, 13 days before the requests.*

- AAPL 1-day bars ending 17:30, 20:30 and 22:00 UTC returned the same last bar, dated
  `20261215`: O 332.49, H 333.38, L 327.63, C 327.68, V 22566069. 17:30 UTC is 12:30 ET,
  mid-session.
- The last 1-hour bar of the request ending 17:30 UTC was the 17:00 bar, C 329.09 (compared below).
- The 1-week bar ending mid-Tuesday held all of Tuesday (C 327.68), as did the one ending after
  the close.
- `useRTH=false` did the same, and so did EUR.USD with ends of 12:30 and 21:30 UTC.
- So a daily or weekly request whose end is inside a session returns prices from after that end.
  A caller that cuts history at an instant drops that bar, or builds it from intraday bars.

*Live 2026-12-29 19:16 and 19:17 UTC (Tuesday), paper TWS 10.54, server 228; AAPL `TRADES`
(regular hours) and EUR.USD `MIDPOINT` (all hours), with end times on Tuesday 2026-12-15 and Friday
2026-12-18.*

- An hourly bar is cut at the request's end. The 17:00 bar of a request ending 17:30 UTC differed
  from the 17:00 bar of requests ending 20:30 and 22:00 UTC, and equaled the 17:00 30-minute bar of
  a request ending 17:30:

  | 17:00 bar           | Ending 17:30 UTC     | Ending 20:30 or 22:00 UTC |
  | ------------------- | -------------------- | ------------------------- |
  | AAPL low, close     | 329.01, 329.09       | 328.6, 329.06             |
  | AAPL volume, count  | 848766, 9551         | 1929153, 21004            |
  | EUR.USD high, close | 1.076865, 1.07649    | 1.077655, 1.077645        |

- The 1-week bar of a request ending Tuesday, at 17:30 or 22:00 UTC, was dated `20261215` with the
  same values (AAPL C 327.68). Ending Friday 22:00 UTC, it was dated `20261218`. So a week
  cut short by a past end is dated the day of that end, not its Friday (probed with a Tuesday end).
- **Not probed:** an end inside a session still in progress; monthly bars; an end on a day the market
  is closed; futures; IB Gateway.

### `HistoricalDataEnd` timestamps on TWS

*Live 2026-11-30 12:49 UTC (Monday), paper TWS, server 223, default "instrument timezone" setting;
raw capture of message 108; AAPL and MES, 1-minute bars over 1 hour and daily bars over 5 days.*

```text
AAPL 1 min  "20261130 06:49:07 US/Eastern"  "20261130 07:49:07 US/Eastern"
MES  1 min  "20261130 05:49:27 US/Central"  "20261130 06:49:27 US/Central"
AAPL daily  "20261125 07:49:47 US/Eastern"  "20261130 07:49:47 US/Eastern"
MES  daily  "20261125 06:50:06 US/Central"  "20261130 06:50:06 US/Central"
```

- Start and end rendered `yyyymmdd HH:MM:SS <IANA zone>` with one space, in the instrument's zone.
  No zone-less, two-space or dashed rendering came.
- The bars of the same requests: an intraday bar's date is epoch seconds (`"1795798800"`) and a
  daily bar's is `yyyymmdd` (`"20261120"`).
- **Not probed:** the other API date and time settings; the Gateway.

#### Epoch-second and date end markers on TWS 10.54

*Live 2026-12-18 19:56 UTC, US RTH, paper TWS 10.54, server 228, raw protobuf capture
(messages 217 and 308). AAPL SMART and MES March 2027 CME, TRADES, 1-minute bars, 300 S ending
20261218 19:45:00 UTC, `keepUpToDate=false`.*

| Contract | formatDate | useRTH | First bar date | start_date_str | end_date_str |
| --- | --- | --- | --- | --- | --- |
| AAPL | 2 | true | `1797622800` | `1797622800` | `1797622800` |
| MES | 2 | true | `1797622800` | `1797622800` | `1797623040` |
| AAPL | 2 | false | `1797622800` | `1797622800` | `1797622800` |
| AAPL | 1 | true | `20261218 14:40:00 US/Eastern` | `20261218 14:40:00 US/Eastern` | `20261218 14:40:00 US/Eastern` |
| MES | 1 | true | `20261218 13:40:00 US/Central` | `20261218 13:40:00 US/Central` | `20261218 13:44:00 US/Central` |

- On this TWS, the request's `formatDate` selects the rendering for the bar rows and
  `HistoricalDataEnd` for intraday bars. The library requests 2, so it gets Unix seconds.
- MES returned five bars. The end marker's bounds are the first and last bar start times
  (19:40 and 19:44 UTC), while the requested end is 19:45 UTC. AAPL returned one bar in this capture.
- Keep-up-to-date requests returned no bar data in this run.

*Live 2026-12-27 06:43 UTC (Sunday, markets closed), paper TWS 10.54.1, raw protobuf capture
(messages 217 and 308). TRADES, `useRTH=true`, no end time, `keepUpToDate=false`. The client
capped the handshake at 228, 226 and 223 in turn; the server answered with that version.*

| Contract | Bar size | Duration | formatDate | Server | First / last bar date | start_date_str / end_date_str |
| --- | --- | --- | --- | --- | --- | --- |
| AAPL | 1 day | 1 M | 2 | 228, 226, 223 | `20261125` / `20261224` | `20261125` / `20261224` |
| AAPL | 1 day | 1 M | 1 | 228 | `20261125` / `20261224` | `20261125` / `20261224` |
| AAPL | 1 week | 3 M | 2 | 228, 226, 223 | `20261002` / `20261224` | `20261002` / `20261224` |
| AAPL | 1 month | 1 Y | 2 | 228, 226, 223 | `20251231` / `20261224` | `20251231` / `20261224` |
| AAPL | 1 hour | 2 D | 2 | 228, 226, 223 | `1798036200` / `1798131600` | `1798036200` / `1798131600` |
| AAPL | 1 hour | 2 D | 1 | 228 | `20261223 09:30:00 US/Eastern` / `20261224 12:00:00 US/Eastern` | same as the bars |
| MES | 1 day | 1 M | 2 | 228 | `20261125` / `20261224` | `20261125` / `20261224` |
| MES | 1 hour | 2 D | 2 | 228 | `1798036200` / `1798135200` | `1798036200` / `1798135200` |

- The end marker repeats the first and last bar's dates, in the bars' rendering: a bare
  `YYYYMMDD` for daily, weekly and monthly bars, whatever `formatDate` is. AAPL daily bars with
  `useRTH=false`, over 10 D, and with a fixed end (20261218 21:00:00 UTC) did the same.
- The rendering does not follow the negotiated server version: this TWS sent the same markers at
  223, 226 and 228. TWS at 223 on 2026-11-30 (above) sent the zoned request window instead.
- **Not probed:** other TWS date and time settings; a 10.54 Gateway.

### Keep-up-to-date bar updates

*Live 2026-11-24 Tue 09:15-09:35 UTC (FX, crypto and Xetra open; US equities overnight), paper,
server 223; #1293.*

- `reqHistoricalData` with `keepUpToDate`, EUR.USD MIDPOINT (5-second, 30-second, 1-minute and
  5-minute bars), BTC PAXOS MIDPOINT and SAP IBIS TRADES (1-minute bars): `HistoricalDataUpdate`
  arrives on a 5-second grid of the wall clock, mostly 0.05 to 1 s after each boundary; a bar's
  last update came up to 2.6 s after it (next bullet), and one update 4.3 s after. Each carries
  the bar that holds the 5 seconds just ended, sent even when nothing changed: 16 identical
  consecutive updates in 3 minutes of SAP, 10 in 5 minutes of EUR.USD.
- A 1-minute bar gets 12 updates. The 12th arrives 0.3 to 2.6 s after the bar ends and carries
  its final values; the next bar's first update arrives 5.3 to 6.1 s after that bar starts. A
  5-second bar gets one update, 5.3 to 9.3 s after it starts, so every update is already final.
- The initial batch sometimes ends with the forming bar (1-minute at 34 s into the bar, 5-minute
  at 2 min in), and the first update repeats or revises it. Other times it ends with the last
  complete bar (30-second at 6 s into the bar), and the first update is for the next bar. Once,
  with 5-second bars, the bar between the batch and the first update was never sent: the batch
  ended at 09:16:25, the first update was for 09:16:35.
- **A request sent while a bar is open can lose the start of that bar** (*2026-12-31 07:43-08:00
  UTC, paper TWS 10.54, server 228; EUR.USD MIDPOINT, 1-minute bars*). TWS builds the bar from what
  follows the request. In 14 requests sent 8 s into a bar, the batch left that bar out every time,
  and the last update differed from the later historical reply in open, high or low in 11 of
  them. At 23 s and 38 s the batch held the forming bar, no update took back its high or low, and
  4 of 28 bars still missed a high or low from the seconds around the request. The close was right
  in all 42, and all 14 bars that a request saw from their start matched on all four.
- No update carried an earlier bar than the one before it (700+ updates).
- MIDPOINT updates send `volume`, `WAP` and `barCount` as `-1`, like the batch. TRADES updates
  send real values, but a bar's first update can report `barCount` 0 with volume 305.
- Refused or silent: crypto `AGGTRADES` and `BID_ASK` draw 321 "Source price not supported with
  live updates"; crypto `TRADES` draws notice 10299 and streams anyway. Without real-time
  permission (ES, DAX and ESTX50 indices) and for AAPL and NVDA overnight, TWS sends the batch and
  then no update and no error.
- **Batch, then nothing** (*11:23 UTC, ES Dec 26 TRADES 1-minute, no real-time permission*): the
  batch's 30 bars ended with the 21:59 UTC bar of the previous day, the last before CME's
  daily break, followed by the batch end and no update in 150 s. `BarCompletion::apply` left
  that bar forming; `BarCompletion::expire` with a 10 s grace completed it at once. EUR.USD
  MIDPOINT on the same connection: updates completed each bar 0.3 to 0.5 s after its end, and
  `expire` with a 10 s grace never fired.
- Settles `historical::BarCompletion`: a bar is final when
  an update for it arrives after its end, or when an update for a later bar arrives.
- **Not probed:** RTH-only requests; daily and longer bars; BID, ASK and other MIDPOINT
  contracts. Session ends: see
  [keep-up-to-date bars at session boundaries](#keep-up-to-date-bars-at-session-boundaries).

### Keep-up-to-date bars at session boundaries

*Live 2026-11-24 16:24-16:49 UTC (Xetra close), 21:41-22:35 UTC (FX daily break, CME close),
paper TWS, server 223; 1-minute bars; #1293.*

- **Xetra close, SAP SMART TRADES** (primary IBIS, continuous trading ends 16:30 UTC, closing
  auction after it): updates kept coming every 5 seconds through the end of the run at 16:49,
  because SMART includes German venues that trade until 21:00 UTC. The 16:30 to 16:33 bars
  carried volume 0 and `barCount` 0 at the last price, updated 12 times each. The closing
  auction reached the 16:35 bar at 16:35:25 as volume 1,053,001 with `barCount` 0; later
  updates of that bar moved its open from 189.42 to 190.1.
- The full-day historical request for the same contract afterwards returned the same zero-volume
  bars (168 of 930 bars between 06:30 and 21:59 had volume 0: 16:30 to 16:33, 16:37 and 16:42 around
  the close), so they are TWS's bars, not artifacts of the stream. Several carried a new price with
  volume 0 (16:37: 190.08 after 189.94).
- The last update of each streamed bar matched that bar in the later historical reply on open,
  high, low, close and volume, for all 26 bars from 16:23 to 16:48. WAP matched to the three
  decimals the historical reply sends, except the auction bar: streamed 189.4236, historical
  190.1.
- **FX daily break, EUR.USD MIDPOINT**: a stream opened at 22:01:57 got a batch ending with the
  21:59 bar, then no update and no notice until 22:15:06, when the first update carried the
  22:15 bar. No bar for 22:00 to 22:14 was ever sent, neither in the batch nor later. The stream
  survived the break; `BarCompletion` completed the 22:15 bar at 22:16:00.8 from its last
  update.
- **Farm disconnect ends the stream**: at 21:56:59 notice 2105 "HMDS data farm connection is
  broken:cashhmds" was followed on the EUR.USD stream (and on a second client's EUR.USD stream)
  by error 10182 "Failed to request live updates (disconnected)." No update followed it. Reuse
  the `BarCompletion` across the new subscription.
- **No real-time permission, CME close**: ES and MES TRADES streams, with and without
  `switch_market_data_type(Delayed)`, got a batch whose last bar was 10 to 11 minutes old
  (21:35 at 21:46) and no update through the 22:00 close and the break. `BarCompletion::expire`
  completed the batch's last bar one second after the batch.
- **Historical service silent** (*2026-11-25 00:55-06:19 UTC, until a TWS restart*): every
  historical request, keep-up-to-date or not, on 700 SEHK, the HSI future and EUR.USD, got no
  batch, no update and no error, while `reqMktData` and realtime bars on the same connections
  kept working. A stream gives no sign of this: it looks like a session break.
  Contract-detail and completed-order requests went unanswered in the same stall.
- **SEHK close, 700 TRADES** (*2026-11-25 07:45-08:11 UTC*; continuous trading ends 08:00,
  closing auction to 08:10): the 07:59 bar got its last update at 08:00:01.2 and
  `BarCompletion::apply` completed it then. Bars for 08:00 to 08:09 followed through the auction,
  updated every 5 seconds at volume 0 and the last price; the auction print came in the 08:08
  bar's first update (08:08:06, volume 1,521,600, `barCount` 1, 337.4). The 08:09 bar's last
  update at 08:10:01.2 was the last frame: nothing followed to 08:11. Realtime 5-second bars on
  the same contract showed the same, ending with the 08:09:55 bar at 08:10:01.2.
- **Not probed:** the last bar before the FX daily break (the farm disconnect ended that stream
  first) and before the SEHK and HKFE lunch break (historical service silent); RTH-only
  requests at a close.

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
- 10299 on crypto TRADES bars is a substitution, not a rejection, and with `keepUpToDate`
  AGGTRADES draws 321 on every type tried; see
  [10299 `whatToShow` substitution](#10299-whattoshow-substitution).
- Historical ticks TRADES on EUR.USD: TWS answers with one `HistoricalTicks` frame (midpoint
  ticks, size `"0"`, `done`), not `HistoricalTicksLast`, so `historical_ticks(..).last()` fails
  with `Error::UnexpectedTickKind`. XAUUSD and IBUS500 drew no ticks and no error in 30 s in this
  section's run; a raw capture an hour later (2026-11-24 00:46Z) showed a midpoint frame for both; see
  [Historical ticks of another kind](#historical-ticks-of-another-kind).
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
- **Realtime 420 texts: no trade series, not permission** (*live 2026-12-04 05:53Z, FX and
  metals open, paper Gateway, server 226; #1563*). 420 carries two kinds of text. Missing
  permission reads "Invalid Real-time Query:No market data permissions for `<exchange> <type>` ..."
  (MSFT above; IBM and ESZ6 in
  [Cancel after a request-bound terminal error](protocol.md#cancel-after-a-request-bound-terminal-error),
  where EUR.USD `TRADES` already drew the series text below and its `MIDPOINT` streamed, on
  2026-11-24; IBUS500 here). A missing trade series reads "Invalid
  Real-time Query:No historical market data for `<contract>@<venue>` Last 0", or `AggLast 0`
  for `AGGTRADES`. The venue differs by series: EUR.USD `TRADES` names `FXSUBPIP`, `AGGTRADES`
  `IDEALPRO`:

  | Contract | TRADES | AGGTRADES | MIDPOINT |
  | --- | --- | --- | --- |
  | EUR.USD | 420 "... for EUR/CASH@FXSUBPIP Last 0" | 420 "... for EUR/CASH@IDEALPRO AggLast 0" | a bar every 5 s |
  | XAUUSD (CMDTY, SMART) | 420 "... for XAUUSD/CMDTY@CMDTYBBO Last 0" | 420 "... for XAUUSD/CMDTY@CMDTYBBO AggLast 0" | a bar every 5 s |
  | IBUS500 (CFD, SMART) | 420 "... No market data permissions for SMART CFD" | 354 | 354 |

  MIDPOINT streamed for EUR.USD and XAUUSD in the same session, so the account has real-time
  data for them and only the trade series is missing. Each error came within 0.5 s (CFD
  `TRADES` 1.8 s) and nothing followed it. The CFD row shows only that this account lacks the
  permission.
- **Not probed:** realtime bars for STK, FUT, OPT, FOP, IND and CFD with real-time permission
  ([blocked](../block-issues.md#realtime-trade-bars-with-real-time-permission-1563));
  BOND, WAR, FUND, IOPT, EC, BAG; crypto on ZEROHASH; live accounts.

### Historical bar durations start at 30 S

*Live 2026-11-23 22:21-22:23Z (Monday, after the US close), paper TWS, server 223. AAPL TRADES,
regular hours.*

- 1-second bars ending 21:00 and 19:00 UTC: 1, 10 and 29 S each draw 321 "Error validating
  request.-'D' : cause - Historical data requested duration is invalid". 30, 59 and 60 S return
  30, 59 and 60 bars, the last one stamped one second before the end date.
- The same 321 for 29 S of 5-second, 1-minute and 1-hour bars. 30 S returns 6 five-second bars
  and one 1-minute bar.
- Settles that the minimum is 30 S for every bar size probed, so `between` asks for at least
  30 S.
- **Not probed:** 30 S of 1-hour bars; a minimum for `D`, `W`, `M` or `Y`; other instruments;
  the Gateway.

### Historical bar requests count back across closed hours

*Live 2026-11-23 22:22Z (Monday, after the US close), paper TWS, server 223. AAPL 1-second
TRADES, 2000 S.*

- Regular hours, ending after the close (23:00 UTC): 2000 bars, 20:26:40 to 20:59:59 UTC that
  day. Ending at Monday's open (14:30 UTC): Friday 2026-11-20 20:26:40 to 20:59:59. Ending at
  14:40 UTC: Friday 20:36:40 to Monday 14:39:59, 1400 seconds of Friday and 600 of Monday.
- A request ending at the earliest bar of the 14:40 reply (Friday 20:36:40) returns 20:03:20
  to 20:36:39: the end second is excluded and the start second included, so the two replies
  meet without a repeated or missing bar.
- Extended hours, ending Monday 06:00 and 09:00 UTC (in the overnight closure and at the 04:00 ET
  open): both return Saturday 00:26:40 to 00:59:59 UTC, the end of Friday's 20:00 ET session.
- The reported window is wall clock (08:56:40 to 09:30 ET for the request ending at the open),
  so it does not say where the bars start.
- Eight requests chained this way, sent back to back from 21:00 UTC, took 3.1 s (six within
  2.1 s); each returned 2000 bars with no pacing error.
- Settles how `fetch` splits a 1-second `between` range: each request ends at the earliest bar
  of the reply before, and the replies tile the range. Ends computed in wall-clock time would
  repeat bars across a closure. The 2000 S limit itself is in "One-second bars reach back at
  most 2000 S" (#1264).
- Twelve requests through `between(..).fetch()`, 0.5 s apart (*live 2026-11-26 17:36 UTC, US
  Thanksgiving holiday, same server*): EUR.USD `MIDPOINT` 1-second bars, extended hours, over the
  24,000 s before now took 10.0 s and returned 24,000 bars, one per second, with no repeat, gap
  or pacing error.
- **Not probed:** count-back across futures session breaks, more than twelve requests in a row,
  several clients paging at once, or Gateway.

### Fixed-end historical bar requests can end with a no-data error

*Live 2026-11-26 23:46-23:47 UTC (after US close), paper TWS, server 223; #1270.*

- Three fixed-end requests for 2000 S of 1-second CME futures `TRADES` bars with extended hours
  returned only error 162. ESZ7 ending 2026-11-25 16:00 UTC and 2026-11-26 06:00 UTC returned
  `Historical Market Data Service error message:HMDS query returned no data: ESZ7@CME Trades`.
  ESZ8 ending 2026-11-25 16:00 UTC returned the same message for ESZ8.
- Two AAPL `TRADES` regular-hours controls with the same duration and bar size each returned
  2000 bars in `HistoricalData` followed by `HistoricalDataEnd`. Both ended at 21:00 UTC,
  one on 2026-11-25 and the other on 2025-11-25.
- Split `between(..).fetch()` treats this no-data form of error 162 as an empty page and
  continues paging.
- **Not probed:** an empty page between populated pages of the same contract, an all-empty
  split fetch, or Gateway.

### A repeated historical bar request draws a pacing violation

*Live 2026-12-03 15:07-15:10 UTC (Thursday, US regular hours), paper Gateway over an ssh tunnel;
#1270.*

- `between(..).fetch()` of AAPL 1-second `TRADES` bars, regular hours, over 14:30-16:00 UTC on
  2026-12-01, then the same call at once: the first returned 5400 bars in 1.3 s; the second's
  first request drew 162 `Historical Market Data Service error message:Historical data request
  pacing violation` within 0.2 s.
- In an earlier run, a full session (14:30-21:00 UTC on 2026-12-02) fetched right after
  14:30-16:00 that day: its tenth request ended at 16:00 for 2000 S, the same as the earlier
  fetch's first, and drew the same 162; the nine before it returned bars. Alone 20 s later, the
  full session returned 23,400 bars, one per second, from 12 requests in 5.8 s.
- Matches IB's documented rule against identical requests within 15 seconds. Split fetches
  that overlap a recent one are refused where they repeat a request, not up front.
- **Not probed:** how long after the first request a repeat is served again; whether a repeat
  with a different `whatToShow` or bar size counts as identical.

### One-second bar requests are refused under three pacing rules

*Live 2026-12-11 21:27Z to 2026-12-12 01:06Z (Friday, from after the US close into the weekend;
forex closed from 22:00Z, crypto open), paper Gateway, server 226, client pacer off, client ids
451 to 453. Requests are 1-second bars over 1800 S or 2000 S with an end time, without
`keepUpToDate`, unless stated. The Gateway API setting that rejects messages above the allowed
message rate was on until about 22:45Z and off after. The ES and AAPL count: 2026-12-14
18:17-18:18Z (Monday, US regular hours), same Gateway, client id 451; #1597.*

Each refusal below is 162 `Historical Market Data Service error message:Historical data request
pacing violation`, answered in 60 to 250 ms. The text is the same for all three rules.

- **Identical request.** A request repeated 0.3 s after it was served drew the refusal every
  time (AAPL `TRADES` and EUR.USD `MIDPOINT`, also at 60 S; three repeats each, in both states
  of the setting). The same repeat at 5, 10, 15 and 30 seconds and 1 minute (AAPL, three
  requests per size) was served each time.
- **60 in ten minutes.** Six runs served 60 requests with distinct end times and refused the
  next: EUR.USD twice (once in each state of the setting), VOD on LSE, and AAPL three times.
  The refusals went on until about ten minutes after the first counted request (EUR.USD:
  first counted 21:27:04Z, refused at 21:36:47Z, served at 21:37:27Z). One EUR.USD request
  was served 4 s before a strict 600 s sliding window would allow, so the window's exact form
  is not settled.
- The 60 is not per contract and not one count for the login. With EUR.USD refused, GBP.USD
  was refused (6 of 6) while AAPL, MSFT and VOD were served; with AAPL and ESZ6 refused, VOD
  was served. One count per group of instruments fits: forex pairs, US stocks together with
  ES futures, LSE stocks.
- ES futures and US stocks shared a count: after ten minutes with no 1-second request on
  either, 40 ESZ6 `TRADES` requests were served, then 20 AAPL, and the next 42 AAPL and 3
  ESZ6 were refused (40 + 20 = 60). One earlier run does not fit: 13 requests (3 US stock, 10
  ES) followed within ten minutes by 53 US stock requests drew no refusal.
- The 60 is shared across client ids. After 60 EUR.USD requests were served to client ids 451
  (57) and 453 (3), the next on 451 was refused, and so were 3 of 3 on 453.
- Requests with `keepUpToDate` count. 62 EUR.USD `MIDPOINT` opens with distinct durations,
  each dropped after its first item: the first 53 were served and the last 9 refused, after 7
  other 1-second requests served in the same ten minutes (7 + 53 = 60).
- The no-data reply counts as a served request, under both rules. 162 `HMDS query returned no
  data: ESU6@CME Trades` (an expired future): an identical repeat 0.3 s later drew the pacing
  refusal on each of 3 repeats, and 60 distinct requests at 2 a second drew 24 no-data replies
  and then 36 pacing refusals, at a point where the count stood at 32 served and 4 no-data
  (32 + 28 = 60). With `keepUpToDate`: 33 no-data replies, then 27 AAPL requests served and
  the 28th refused.
- Other refusals do not count: 60 each of 321 (a future with no expiry), 200 (unknown symbol),
  10372 and 162 `No market data permissions for IBIS STK` were sent, and after them exactly 60
  requests were served before the first pacing refusal. Requests refused for pacing are not
  counted either. Nor are requests for larger bars: 21 requests at 5 seconds and larger fell
  inside a ten minutes whose count came to exactly 60 without them.
- Larger bars drew no refusal. 62 EUR.USD `MIDPOINT` requests at each of 5, 10 and 15-second
  bars, 186 in seven minutes, and 70 AAPL `TRADES` requests at 5 seconds in under three
  minutes, were all served. Many were delayed instead, in a cycle of about 25 requests.
- **Burst.** 70 EUR.USD `MIDPOINT` requests with distinct end times, each sent when the one
  before was answered, 7.8 s in all: served in runs of 5 with 4 or 5 refusals between runs,
  38 served and 32 refused. Sent at a fixed period, 12 requests each: every 200, 250 and 300
  ms the sixth was refused (and one more later); every 350 ms all 12 were served. AAPL
  `TRADES` at about 364 ms per request had its sixth refused 1.88 s after the first, and in
  another run a sixth at 1.99 s was served. BTC `AGGTRADES` at 440 and 480 ms per request: 30
  of 30 served. This fits IB's documented rule, no six requests within two seconds, for the
  AAPL runs; EUR.USD was served a sixth at 1.75 s.
- The burst count is per contract and `whatToShow`, shared across client ids. Two client ids
  in parallel, 10 requests each with no gap: AAPL `TRADES` with MSFT `TRADES`, 20 of 20
  served; AAPL `TRADES` with AAPL `MIDPOINT`, 19 of 20; AAPL `TRADES` on both, 14 of 20 (3
  refused on each). One run of each.
- Burst refusals did not count toward the 60: the 38 served in the 70-request run counted as
  38.
- Settles, for this Gateway: the 60 in ten minutes is enforced with a refusal at 1-second
  bars, and it is not per connection. `between(..).fetch()` starts its requests 0.5 s apart,
  slower than any spacing refused here.
- **Not probed:** a live account; TWS (the
  [30-second probe](#thirty-second-historical-bar-requests-slow-down-under-sustained-load) on
  paper TWS drew no refusal); 30-second bars on the Gateway; regular trading hours beyond the ES
  and AAPL count; which instruments
  share a count; the exact window of the 60 and of the burst rule; how long after a request
  an identical one is served again.

### A `BID_ASK` bar request counts twice toward the 60

*Live 2026-12-12 00:55-00:56Z (Friday evening US, LSE closed), paper Gateway, server 226; one
run; #1597.*

- VOD on LSE, 1-second `BID_ASK` bars over 2000 S, 40 requests with distinct end times about
  750 ms apart, with no VOD request in the three hours before: the first 30 returned 2000 bars
  each, and the last 10 drew the
  [pacing refusal](#one-second-bar-requests-are-refused-under-three-pacing-rules). Three
  `MIDPOINT` requests 2 s apart straight after were refused too. A `TRADES` run on VOD
  earlier that evening was served 60.
- Agrees with IB's documentation that a `BID_ASK` request counts as two.
- **Not probed:** another contract or bar size; `BID_ASK` with `keepUpToDate`; whether a
  `BID_ASK` request counts twice toward the burst rule.

### Delayed one-second bars stop 900 s (US stocks) or about 600 s (ES futures) before the request

*Live 2026-12-12 00:44-00:52Z (Friday, US after-hours session), paper Gateway, server 226. AAPL
on SMART, extended hours, on an account without live data for it. Other instruments and the
regular session: 2026-12-14 18:00-18:07Z (Monday, US regular hours), same Gateway; #1597.*

- A request ending now for 2000 S of 1-second `TRADES` bars, sent 00:46:22Z, returned 1101
  bars, 00:13:02Z to 00:31:22Z: the bars stop 900 s before the send time, and the reply does
  not reach further back to make up the count (2000 - 900 + 1). `MIDPOINT` the same. The
  window reported with the bars is the full 2000 s to now.
- The cut is at the send time less 900 s whatever the end time: requests sent 00:46:26Z to
  00:46:35Z with ends 00:41:22Z and 00:36:22Z returned 1405 and 1707 bars, each stopping at
  the send time less 900 s; ends 00:31:22Z and earlier returned 2000 bars.
- A window wholly inside the 900 s draws the no-data reply: 600 S ending now returned 162
  `Historical Market Data Service error message:HMDS query returned no data: AAPL@SMART
  Trades` in 126 ms. 900 S returned 1 bar, 905 S 6 bars and 960 S 61. With `keepUpToDate`,
  300 S drew the same 162.
- With `keepUpToDate`, 2000 S: notice 2188 ("Up-to-the-second historical data requires
  additional subscription for the API."), then 1101 bars, then the end frame for the full
  2000 s. No update arrived in 40 s (`TRADES` and `MIDPOINT`), nor in 150 s on a 1200 S
  `TRADES` request. At 5-second bars the same: 3600 S returned 538 bars, the last starting
  918 s before the send, and no update in 60 s.
- EUR.USD and crypto (BTC, ETH) on the same account were not held: their bars reached the
  second before the request.
- Settles that a caller polling the latest seconds of a delayed instrument gets the no-data
  162, not an empty reply. An expired contract's no-data reply
  [counts toward the 60](#one-second-bar-requests-are-refused-under-three-pacing-rules);
  whether this form counts was not measured.
- In the regular session the hold was the same 900 s on MSFT, SPY, IBM and BRT (2000 S ending
  now returned 1101 bars each), and 600 S ending now drew the no-data 162 on MSFT and SPY.
- ES futures (ESZ6 and ESH7, `TRADES`, extended hours) were held for less: in 11 requests sent
  18:00:40Z to 18:06:35Z the last bar started 606 to 629 s before the send, always at second
  29 or 59 (sent 18:01:11Z to 18:01:27Z: 17:50:59Z each time). That fits a cut at the send
  time less 600 s, taken down to a half minute. 600 S ending now drew the no-data 162; 610 S
  returned 6 bars.
- No update arrived in the regular session either. Each `keepUpToDate` request drew 2188, the
  bars up to the hold and the end frame, then nothing: AAPL `TRADES` in 90 s, AAPL `MIDPOINT`
  and AAPL at 5-second bars in 45 s each, BRT in 60 s, ESZ6 and ESH7 in 45 s each.
- **Not probed:** whether the no-data reply of this form counts toward the 60; delayed
  instruments other than US stocks and ES; whether `keepUpToDate` sends updates for a thinly
  traded instrument with live data (each such instrument tried was delayed).

### Thirty-second historical bar requests slow down under sustained load

*Live 2026-12-04 15:31-15:44 UTC (Friday, US regular hours), paper TWS, server 223; #1542, #1575.*

- EUR.USD IDEALPRO `MIDPOINT` bars, 30-second size, 1800 S, extended hours, with the client
  pacer off. The end timestamp changed for each request except the identical pair. A complete
  reply contained `HistoricalData` and `HistoricalDataEnd`.
- All 10 baseline requests, sent three seconds apart, completed with a median reply time of
  0.242 s. At about one request per second on one client, 48 of 80 completed with a median of
  6.935 s and a maximum of 19.847 s. The other 32 reached the local 20 s deadline.
- Another 80 requests, alternating between two client IDs at about one request per second
  without a cooldown, yielded 20 and 25 complete replies out of 40 requests per client.
  The 45 replies had a median of 8.555 s, and 35 requests reached the deadline.
  Across the baseline and both sustained phases, one client received 78 complete replies
  within four minutes.
- About 605 s after the last alternating send, six requests for the same contract,
  exchange, and data type went out in 1.262 s. All six completed. An identical pair sent
  3.002 s apart also completed. That disagrees with IB's documented 15 s rule and with the
  [repeated-request probe](#a-repeated-historical-bar-request-draws-a-pacing-violation),
  which drew 162. The two differ in host (paper TWS vs paper Gateway), series (EUR.USD
  `MIDPOINT` vs AAPL `TRADES`), bar size (30 s vs 1 s) and timing (after a 605 s rest vs
  straight after the first); which of these matters is not known.
- In all, 111 of 178 requests completed, and 67 reached the local deadline. No error 162 or
  other request refusal appeared in the capture. For this workload, paper TWS served more
  than the documented 60 small-bar requests in ten minutes. An
  [earlier paper Gateway probe](#a-repeated-historical-bar-request-draws-a-pacing-violation)
  drew error 162 for a repeated identical AAPL 1-second `TRADES` request.
- **Not probed:** whether the delays were scoped per connection or shared across clients,
  the one-minute bar boundary, or recovery time after a pacing refusal. The boundary and
  recovery phases required a refusal and did not run. Timed-out subscriptions were dropped
  (the drop sends `cancelHistoricalData`),
  and the capture contains no later replies for them. Their eventual outcome is unknown.

### Second-sized bar limits from 5 to 30 seconds

*Live 2026-11-23 22:23-22:27Z (Monday, after the US close), paper TWS, server 223. AAPL TRADES,
regular hours, ending 21:00 UTC.*

- 86400 S: 5-second bars 17280 (27.7 s), 10-second 8640 (14.7 s), 15-second 5760 (14.7 s),
  30-second 2880 (0.6 s). Each count is 86400 S over the bar size, so the duration counts
  trading seconds and reaches back to 2026-11-18 16:30 UTC.
- 2 D: 5-second bars 9360 (26.3 s), 10-second 4680, 15-second 3120, 30-second 1560, each from
  Friday's open to Monday's close.
- 10 D of 5-second bars returned nothing within 120 s; the probe cancelled it.
- Settles that these sizes take any `S` duration `between` asks for (up to 86400 S, a range of
  one day), so only 1-second bars are split.
- **Not probed:** where these sizes' limits lie, including the 3 D and longer that `between`
  asks for over a range of more than one day; whether the 10 D request ends in data or an
  error; other instruments; the Gateway.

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
  (16063). 2 M of 30-second bars and 1 Y of 1-minute bars did not finish within 90 s; a later
  run took 341 s for the first and drew nothing in an hour for the second
  ([large requests](#large-historical-bar-requests-stock-in-seconds-a-continuous-future-year-unanswered-in-an-hour)).
- History is shallower than asked: 5 Y of hourly bars starts 2023-09-27, and 20 Y of daily bars
  returns 1391 bars from 2021-06-07.
- Settles that schedule's `ending()` needs the same up-front rejection as bars and ticks'
  does not, and that `between` on a continuous future pays for `now - start` in wall-clock
  time rather than drawing an error.
- **Not probed:** bid/ask and midpoint ticks; daily bars over 5 Y or less.

### Large historical-bar requests: stock in seconds, a continuous-future year unanswered in an hour

*Live 2026-11-29 Sun 08:02-09:10 ET (off-hours: US equities and CME closed), paper Gateway,
server 226. TRADES, no end date, one request at a time with 15 s gaps, client
`one_shot_timeout` 3600 s.*

- AAPL `STK` SMART, 1-minute bars: 1 M regular hours took 4.9 s (8010 bars). 1 Y regular hours
  took 15.0 s (97350), and 1 Y with extended hours 32.1 s (240360). 2 M of 30-second bars,
  regular hours, took 3.4 s (33180).
- ES `CONTFUT`, extended hours: 2 M of 30-second bars took 340.7 s (120510 bars, from
  2026-09-28 22:00 UTC). 1 Y of 1-minute bars returned nothing in 3600 s; the call ended with
  the client's `Error::Timeout`, not with a TWS error.
- No request drew a pacing violation (162) or a duration or bar-size error. Most likely TWS
  answers a request it does not finish with silence rather than an error, so only a client-side
  bound ends it.
- The same request varies between runs: AAPL 1 M of 1-minute bars, regular hours, took 9.5 s on
  2026-11-16 ([answer times](#historical-bar-and-histogram-answer-times)) and 4.9 s here. Most
  likely this reflects Gateway or data-farm state as well as size.
- Settles that a large download can take minutes (the slowest answer measured is 341 s), and
  that a request TWS does not serve can get no answer for an hour, so a time bound is what ends
  `historical_data(..).fetch()` for it.
- **Not probed:** whether ES 1 Y of 1-minute bars ever finishes, or how long past 3600 s; the
  341 s without the cancelled 1 Y request just before it (the cancel sent on timeout was not
  checked on the wire); ES regular hours; other contracts and bar types; the same requests during
  market hours or on TWS.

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

### Histogram periods spell the unit out

*Live 2026-12-02 17:18-17:40 ET (US after-hours), paper IB Gateway, server 226; AAPL with
`useRTH` on, except where noted; #1451.*

`reqHistogramData`'s `timePeriod`, sent raw:

- Accepted: `"<count> <unit>"` with the unit a lowercase word, singular or plural
  (`second(s)`, `minute(s)`, `hour(s)`, `day(s)`, `week(s)`, `month(s)`, `year(s)`), or one of
  the abbreviations `sec`, `secs`, `min`, `mins`. `"1 days"`, `"2 day"` and `"3days"` (no
  space) were accepted too.
- Rejected with 321 "Invalid time period": the bar request's one-letter units (`"3 D"`, `"1 W"`,
  `"1 M"`, `"1 Y"`), uppercase (`"3 DAYS"`), a zero, negative or fractional count (`"0 days"`,
  `"-1 days"`, `"1.5 days"`), and unknown units (`"1 fortnight"`).
- A count of seconds is not the same span in another unit. `"86400 seconds"` returned 1106
  entries, as `"1 week"` did, where `"1 day"` returned 284. `"3600 seconds"`, `"7200 seconds"`,
  `"1 hour"` and `"2 hours"` all returned 200; with no session in the last hour or two, what
  TWS anchors those to was not established.
- Answer times grow with the period: `"1 day"` 0.3 s, `"2 weeks"` 3.8 s, `"1 month"` 8.8 s,
  `"13 weeks"` 43 s, `"2 years"` 166 s (19163 entries). `"1 year"` was cut off at 60 s; it took
  95 s in the run below.
- Through `histogram_data` on the branch: `2.weeks()` with `useRTH` off returned 1920 entries.
- **Not probed:** during market hours; non-stock contracts; why second counts map as they do.

### Historical bar and histogram answer times

*Live 2026-11-16 Mon, after the US close (bars 18:05-18:10 ET; histograms 19:52-23:23 ET), paper
Gateway, server 226, client ids 731 (bars) and 732 (histograms). Times are from the call to its
return, as `historical_data(..).fetch()` and `histogram_data` measured them.*

- Bars, one request at a time, no end date (each one `HistoricalData` frame and one
  `HistoricalDataEnd`):

  | Request | Bars | Time |
  |---|---|---|
  | AAPL 1 min, 1 W, TRADES, extended | 4672 | 151.3 s |
  | EUR.USD 1 min, 1 M, MIDPOINT | 29979 | 61.0 s |
  | ES front month 1 min, 1 M, TRADES, extended | 28980 | 60.8 s |
  | AAPL 1 min, 1 M, TRADES, regular | 8190 | 9.5 s |
  | AAPL 1 min, 1 M, TRADES, extended | 20033 | 9.5 s |
  | AAPL 1 day, 20 Y, TRADES | 5026 | 1.7 s |
  | AAPL 5 secs, 14400 S, TRADES, regular | 2880 | 1.0 s |
  | AAPL 1 secs, 1800 S, TRADES, regular | 1800 | 0.8 s |

- The time does not follow the bar count: the slowest request returned 4672 bars, and 8190 and
  20033 bars took about 9.5 s each.
- Histograms, AAPL, regular hours: a `reqHistogramData` with time period "1 year" answered with
  11742 entries after 94.8 s; "3 months" took 26 s, and the public `histogram_data(..,
  BarSize::Week)` 1.7 s. Earlier the same evening, with the Gateway reporting `euhmds` inactive and
  a 1100/1102 connectivity drop, "1 week", "3 days", "2 weeks" and "1 day" drew no answer and no
  error within 170 s (and "1 year" none within 45 s on a later run); "1 week" and "1 day" had been
  answered the day before.
- Settles that answer time is not set by size alone: a week of AAPL 1-minute extended-hours
  bars took 151 s here and a year of them 32 s on 2026-11-29. The slowest answer measured since
  is 341 s
  ([large requests](#large-historical-bar-requests-stock-in-seconds-a-continuous-future-year-unanswered-in-an-hour)).
- **Not probed:** whether the unanswered histogram requests would ever have been answered;
  requests run concurrently or queued behind others; answer times during market hours; TWS
  rather than the Gateway; the continuous-future requests that did not finish within 90 s
  ([above](#continuous-future-schedule-rejects-an-end-date-ticks-accept-one-bar-depth-and-cost)).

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
- **Not probed:** the size on `MarketDepthL2` rows (they arrive on EUR.USD smart depth,
  [Market depth rates, rows and refusals](#market-depth-rates-rows-and-refusals)); RTH equity ticks; AAPL
  tick-by-tick (no data overnight).

### `TickReqParams` precision fields

*Live 2026-11-15 Sun 22:25 ET, paper, server 226; raw capture; #1251.*

- `reqMktData` first frame: `lastPricePrecision` and `lastSizePrecision` sent as `"0.000001"`
  for AAPL, absent for EUR.USD and ES. Steps, not digit counts; the same values
  `ContractData` carries ([contracts](contracts.md#event-contract-minalgosize-and-precision-fields)).
- `TickRequestParameters` and `ContractDetails` decode both as `Option<f64>` (#1443).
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

### Open interest ticks

*Live 2026-11-24 Tue 09:47-09:50 UTC (US equities and options closed, CME Globex open) and
15:57-16:04 UTC (US market open), paper, server 223; delayed data (type 3) unless noted; #1294.*

- `reqMktData` with generic tick `101` on an AAPL Dec 2026 350 call: `OptionCallOpenInterest`
  (27) `30680` and `OptionPutOpenInterest` (28) `0`, as size ticks, 0.2 s after the request. The
  350 put: 27 `0`, 28 `9762`. ES Dec 2026 7200 futures options (FOP) the same way: call 27
  `4957` / 28 `0`, put 27 `0` / 28 `9796`. Each pair arrived once in 20 s.
- Generic tick `588` on ES Dec 2026: `FuturesOpenInterest` (86) `2111144`, once in 20 s. On an ES
  futures option, `588` (with `101`) added nothing.
- `101` on AAPL stock drew 10089 (no stock data on this account), so the stock's aggregate call and
  put open interest was not seen.
- A snapshot with generic tick `101` draws 321 "Snapshot market data subscription is not
  applicable to generic ticks". Only `101` was tried; the message names generic ticks in
  general.
- Settles that an option's own open interest is the tick for its right, and the other tick's `0`
  is not a value for the contract. IB's tick type table describes `101` as "currently for
  stocks".
- During US trading hours (15:57 UTC, paper TWS), the same shape: `101` on the AAPL Dec 2026
  350 call drew 27 `30568` and 28 `0` 0.1 s after the request, the 350 put 27 `0` and 28
  `10223`, the ES Dec 2026 7500 call 27 `7259` / 28 `0` and the put 27 `0` / 28 `13667`; each
  pair once in a 30 s window. The AAPL call read `30680` at 09:47 UTC the same day, so delayed
  open interest is not fixed for the day.
- Real-time (type 1) on the AAPL call and the ES option drew 354 and no open interest tick.
- **Not probed:** real-time data on an account with option data permission; `OpenInterest` (22),
  which never arrived; a stock's aggregate values.

### Tick-by-tick requests are limited to five instruments

*Live 2026-12-28 (Monday; FX and crypto open) 13:28 and 17:08-17:13 UTC, paper TWS, server 228;
FX pairs on IDEALPRO, and BTC and ETH on PAXOS; one client at a time.*

- Requests on five instruments streamed. A request on a sixth drew 10190 "Max number of
  tick-by-tick requests has been reached." under its own request id, about 0.1 s after it, and no
  ticks.
- The limit counts instruments, not requests: a second tick type on a held instrument streamed, so
  seven requests ran at once.
- A cancel freed a slot only when it left an instrument with no tick-by-tick request. With
  `BidAsk` and `MidPoint` running on EUR.USD, the sixth instrument still drew 10190 after one of
  the two was cancelled, and streamed after both were.
- `reqMktData` still streamed after the refusals.
- A cancel of the refused request drew 300 "Can't find EId with tickerId:<id>" under its id, and the
  other five went on (2026-12-29 19:16 and 19:17 UTC, 2 of 2, five FX pairs streaming, TWS 10.54).
- **Not probed:** whether other clients of the same TWS count toward the five; whether more market
  data lines raise it; IB Gateway; live accounts.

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

### Tick-by-tick history arrives as a historical-ticks frame

*Live 2026-12-02 10:12-10:18 ET (RTH), paper Gateway, server 226, AAPL (SMART) and EUR.USD
(IDEALPRO), 21 requests read for 6-12 s each; #1470. First seen 06:47Z the same day on EUR.USD
`BidAsk`, #1450.*

- `numberOfTicks` above 0 draws one historical-ticks frame on the request id, of the kind the
  tick type implies: `MidPoint` → `HistoricalTick` (96), `BidAsk` → `HistoricalTickBidAsk` (97),
  `Last` and `AllLast` → `HistoricalTickLast` (98). `done` was set on all 19 frames (20
  requests; one drew none, below).
- The frame came before every live `TickByTick` (99) frame, 2.2-3.4 s after the request; the
  first live frame followed within 0.1 s. With `numberOfTicks` 0 there was no frame, and the
  first live frame came at 0.44 s.
- The count is not `numberOfTicks`. `n` 10: 0, 1, 2, 5, 6, 8, 11, 11, 12, 13, 13, 13, 18 and
  29 ticks across the kinds (45 in the 06:47Z EUR.USD run); `n` 1: 1 (`MidPoint`) and 38 (`AllLast`, all in one second); `n` 50: 54;
  `n` 100: 103; `n` 1000: 1011 (`Last`, 135 s of ticks). The replay spans whole seconds, and an
  empty frame (`Last`, `n` 10, `done` set) is possible.
- One `Last` request with `n` 10 got no historical-ticks frame at all in 6 s, only live frames.
- The ticks have the historical form, which carries the same fields as the live tick: a
  midpoint tick carries `size` `"0"` (the live one none), and a `Last` replay doesn't say
  `Last` or `AllLast`. Bid/ask and trade ticks carry their attributes, exchange and special
  conditions as live ones do.
- The last replayed tick and the first live tick can share a second (`MidPoint`: both at the
  same second and price); whether that is the same tick sent twice is not determinable at
  one-second resolution.
- Before #1470 the subscription's decoders accepted only `TickByTick`, so the frame was dropped.
- **Not probed:** futures, options and crypto; outside RTH beyond the first EUR.USD run; TWS
  rather than the Gateway; whether the replay can be split across frames with `done` false;
  the order of ticks within a frame (the probe logged only each frame's first and last tick,
  and the first was never later than the last).

### Historical ticks reply

*Live 2026-11-15 weekend (Sunday 08:27 ET), 2026-11-16 RTH (09:58 ET) and 2026-11-16 after the
close (17:58-18:05 ET), paper Gateway, server 226; the first two runs AAPL with `ending`
2026-11-13 20:00 UTC, the third AAPL, SEB, ES, EUR.USD and BTC/PAXOS with `starting` or `ending`;
#1317. Frame count rechecked 2026-12-26 (Saturday 18:10 ET), paper Gateway, server 226; #1585.*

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
- 30 more requests, each 1000 asked, on 2026-12-23 RTH data: AAPL, SPY, TSLA, NVDA and QQQ;
  trades, midpoints and bid/asks; `starting` 14:30 UTC and `ending` 21:00 UTC. Each got one frame
  of its type, with 1000 to 2443 ticks; the largest, QQQ bid/asks from the open, was one frame of
  about 100 KB. No reply has been seen split across frames (53 requests over both probes).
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
  (one paper account); a reply of more than one frame, which was not seen; futures, forex or
  extended hours for the frame count; non-US stocks; both anchors with bid/ask or midpoint ticks.

### Historical trade ticks for PAXOS crypto drew no reply on TWS

*Live 2026-12-28 17:02-17:16 UTC, paper TWS, server 228; BTC and ETH on PAXOS, `TRADES`, with a
start of 16:54:46 UTC.*

- BTC and ETH, 1000 ticks asked: no frame and no error in 120 s each.
- A later BTC request for 10 ticks drew nothing in 45 s. The same request for AAPL, sent first on
  that connection, answered with 13 ticks in 0.3 s.
- Earlier runs drew 10299 for BTC/PAXOS trade ticks: paper TWS 223 and Gateway 226 (see
  [10299 `whatToShow` substitution](#10299-whattoshow-substitution)). Why this run drew none is
  unknown. `historical_ticks` ends a request with no reply with `Error::Timeout`, at the one-shot
  bound.
- **Not probed:** `AGGTRADES`, bid/ask or midpoint ticks for crypto; a wait over 120 s; other
  venues.

### Snapshot end timing

*Live 2026-12-02 16:37-16:55 ET (US after-hours), paper IB Gateway, server 226; #1452.*

`reqMktData` snapshots, timed from the request; market data types 1 (real-time) and 3
(delayed) where noted:

- AAPL, MSFT, SPY, IBKR, SIRI: `TickSnapshotEnd` 0.19-0.42 s, after 11-12 ticks, types 1 and 3.
- ES front month: 0.18-0.59 s, 12 ticks, types 1 and 3. EUR.USD: 0.19-0.65 s, 9 ticks.
- AAPL 300 call, Jan 2027: 11.49 s (type 3) and 11.70 s (type 1), 10 ticks. This matches the C#
  `EWrapper.tickSnapshotEnd` doc ("expected to occur 11 seconds after beginning of request"):
  TWS ends a snapshot that lacks some ticks itself, at about 11 s, with what it has.
- VOD (LSE, GBP; no permission on this account): 10090 at 0.5-1.7 s, then 354 right after,
  which ended the request. No `TickSnapshotEnd`.
- **Not probed:** RTH; a halted contract; futures options; delayed-frozen types (2, 4); the
  regulatory snapshot.

### Market data type and permission notices

*Live 2026-11-24 10:00-10:30 UTC (US pre-market, CME Globex and FX open), paper TWS, server 223;
#677.*

Each request under each market data type set with `switch_market_data_type`, read for 10-15 s;
"nothing" means no tick or bar for that time. A cancel sent afterwards drew 300 where TWS no
longer knew the request id. A 300 does not prove the ticks stopped: on crypto they went on after one
([Ticks can go on after 10090 and 354](#ticks-can-go-on-after-10090-and-354)).

| Request | Type 1 live / 2 frozen | Type 3 delayed / 4 delayed frozen |
| --- | --- | --- |
| AAPL market data, snapshot, realtime bars, tick-by-tick | 10089, nothing; cancel 300 | the same (10089, nothing, 300) |
| MSFT, IBM market data and snapshot | 10089, nothing; cancel 300 | `MarketDataType(Delayed)`, 10167, delayed ticks; snapshot ends |
| ES market data and snapshot | 354 | `MarketDataType(Delayed)`, 10167, delayed ticks |
| VOD (LSE) market data | 10090, then 354 (frozen snapshot: 10168) | 10090, 10167, delayed ticks |
| ES, VOD realtime bars | 420 | 420 |
| ES, VOD tick-by-tick | 354 | 354 |
| EUR.USD, all four | real-time data, `MarketDataType(Realtime)` | the same: real-time data |

- **10089 is never followed by data.** It ended the request in 36 of 36 requests across all
  four types and four request kinds; every later cancel drew 300. On types 3 and 4 TWS sends
  10167 instead when it has delayed data for the contract (MSFT, IBM), and still sends 10089
  when it does not (AAPL on this account, at this time; AAPL had delayed data at 09:22 UTC the
  same day). So the market data type does not decide what 10089 means.
- An earlier run the same day (*off-hours, market data type real-time*) matches: AAPL snapshot,
  streaming market data and realtime bars each drew 10089, then nothing for 12-15 s, and a
  cancel drew 300. In that run delayed types gave AAPL 10167 and delayed ticks, and frozen (2)
  drew 10168, where the 10:00 UTC run above drew 10089: whether TWS has delayed data for a
  contract changed within the day.
- **10167 is followed by delayed data**, after a `MarketDataType(Delayed)` tick.
- **10090 is followed by whatever else the request gets**: 354 on types 1 and 2, delayed data
  on types 3 and 4.
- Generic ticks 233, 236, 258, 456 drew 10358 (fundamentals) on stocks and futures and 321 on
  forex before any notice above.
- Market depth (*live 2026-11-26 16:27 UTC, US Thanksgiving holiday, same server, type 1*): AAPL
  `ISLAND`, 5 rows, drew 10089 ("... AAPL NASDAQ.NMS/DEEP") 0.5 s after the request, then no row
  for 65 s; the cancel then drew 310 "Can't find the subscribed market depth with tickerId", so
  TWS had ended it.
- Re-check after #1297 (*live 2026-12-01 23:55-00:00 UTC, US after-hours, paper Gateway; US
  stocks now streamed real-time data on this account*): with market data type delayed (3), TD
  (`TSE`, CAD) drew 10089 0.4 s after the request and nothing after it. RY, BHP (`ASX`) and
  7203 (`TSEJ`) streamed delayed data on the same connection. The client ended the TD stream
  on 10089 and wrote no cancel for it (recorded requests: cancels only for the three that
  streamed). With type real-time (1), RY drew 10089 once and 10168 in the three runs after it,
  minutes apart.
- Tick-by-tick refusals (*live 2026-12-30 05:56 UTC, off-hours in New York, paper Gateway, server
  228; one connection per type*): RY, SAP, VOD, BHP and 7203 drew 354 with no type sent and with
  delayed (3), and 10189 with real-time (1), where the TWS 223 run above drew 354 for VOD under
  every type. So a missing permission can draw 354 or 10189 for the same contract, besides the
  10089 above. The real-time run asked for `BidAsk` only. A cancel after 354 drew 300
  ([protocol.md](protocol.md#cancel-after-a-request-bound-terminal-error)). In the same runs MES and
  ES streamed, and AAPL drew nothing in 4 s under each type. ESTX50 (`EUREX`) drew 10189 with
  real-time, and nothing in 4 s otherwise. The cancels of the silent requests drew no reply.
- **Not probed:** 10091; RTH; 10089 on a US stock under real-time US equity permission (none
  drew it in the re-check); options; depth on other contracts.

### Delayed data without a `reqMarketDataType`

*Live 2026-12-28 13:34-13:35 and 17:06 UTC (Monday), paper TWS, server 228; AAPL and MES,
`reqMktData` with generic ticks 233,375, on a connection that sent no `reqMarketDataType`.*

- TWS sent 2186 "Warning: Requested real-time market data requires additional subscription for
  API. You elected to receive delayed market data instead. ...", then `marketDataType` 3, then
  delayed ticks (66, 67, 68 among them).
- AAPL also drew 2187 "Generic tick data is not available when using delayed market data
  fallback."
- The tick-by-tick requests for the same contracts were refused: 354 for MES, 10189 for AAPL.
- The server 223 run above, with type 1 sent, got 10089 and nothing for AAPL; which difference
  matters was not isolated. Delayed data can therefore arrive unasked: check
  `TickTypes::MarketDataType` before treating a price as real-time.
- **Not probed:** which account or TWS setting elects the delayed data; IB Gateway.

### Ticks can go on after 10090 and 354

*Live 2026-12-28 16:51-16:54 UTC (Monday), paper TWS, server 228; `reqMktData` with generic ticks
233,375 for BTC and ETH on ZEROHASH, ZEROHASHE and OSL, on an account without those
subscriptions.*

- The request drew 10090 "Part of requested market data is not subscribed. Subscription-independent
  ticks are still active.", then 354, both on its id.
- Last price (4), last size (5), volume (8) and last timestamp (45) ticks went on arriving under
  that id.
- The cancel drew 300 "Can't find EId with tickerId", and ticks still arrived after it. When the
  probe used the id again, BTC ticks of the refused requests arrived beside the ETH ones, for
  minutes, until the disconnect.
- A market data subscription ends on 354 and sends no cancel, so the caller does not see these
  ticks. The probe's cancel did not stop them either; they ended at the disconnect.
- On Gateway 226, VOD's 354 after 10090 ended the request ([Snapshot end
  timing](#snapshot-end-timing)), so not every 354 behaves this way.
- **Not probed:** whether such a request holds a market data line; other venues and security types;
  IB Gateway.

### Real-time 5-second bars after an internet cut

*Live 2026-11-30 (Monday, US regular hours), paper TWS, server 223; internet cut by switching
Wi-Fi off, runs A to F of [Internet cut](protocol.md#internet-cut-restore-notices-and-which-streams-resume);
EUR.USD and BTC/PAXOS; #1300.*

- After the restore, the old request delivered every bar of the cut window in one burst: 5, 25,
  74, and 242 bars for windows of 3, 24, 72, and 241 five-second slots (B, C, D, F: cuts of 19.1
  s, 123.4 s, 364.6 s, 1205.6 s). EUR.USD and BTC counts were equal. The count exceeds the slots by 1 or
  2 (bars at the window edges). 0 slots were missing and 0 frames were stale or repeated, in B, C,
  D, and F. In A (19.1 s, no 1102), 5 EUR.USD bars came in two frames at 17:49:40 and 17:49:41, the
  last stamped 17:49:35.
- The burst arrived 0.2 to 0.3 s after the 2106 for the contract's HMDS farm (EUR.USD on cashhmds,
  BTC on ushmds): N+0.9 and +1.0 s (B), +16.7 and +16.4 s (C), +23.0 and +22.9 s (D), +87.9 and
  +92.9 s (F), with N the seconds after the internet returned. That is 30.0 s before the 1102 in
  B and 24.3 s (EUR.USD) and 29.3 s (BTC) after it in F. The bars of one burst arrived within 0.1 s
  in C, D, and F, and within 3.2 s in B.
- A cancel followed by a new request after each farm notice returned only bars from the new
  request on: 11, 29, 80, and 260 slots were missing after the restore (B, C, D, F, EUR.USD and
  BTC alike).
- E, where TWS never sent a restore notice, delivered no bar after the cut.
- Earlier runs (*live 2026-11-25, US pre-market, and 2026-11-26, US Thanksgiving holiday with FX
  open; paper TWS, server 223; EUR.USD IDEALPRO; Wi-Fi off for 15 s, 2 min, 6 min and 20 min, router
  uplink unplugged for 2 min; #1315*): TWS sent every missed 5-second bar on the original request in
  one burst, 5, 30 and 81 bars with no slot missing; 2026-11-26, 244 bars from 12:00:50 to 12:21:05
  and 27 bars, no slot missing. A re-request delivered only new bars. Across a TWS restart nothing
  was back-filled; see [TWS restart and reconnect](protocol.md#tws-restart-and-reconnect).
- **Not probed:** a historical 5-second request across a cut, so whether a new historical
  request returns the window's 5-second bars is unknown; a 1101; a cut over 20 min that
  restores; market closed during the cut.

### Keep-up-to-date bars after an internet cut

*Live 2026-11-30 (Monday, US regular hours), paper TWS, server 223; same runs; 1-minute
keep-up-to-date bars on EUR.USD and BTC/PAXOS; #1300.*

- 10182 "Failed to request live updates (disconnected)." reached keep-up-to-date requests only. It
  never reached market data, tick-by-tick, depth, or 5-second bars. It arrived within 5 ms of the
  2105 for the contract's HMDS farm (EUR.USD on cashhmds, BTC on ushmds). The 2105 for euhmds
  came in all 6 runs and drew none. A cut of 19.1 s that broke only ushmds (A) drew it
  for the BTC requests alone; the EUR.USD keep-up-to-date request kept running with no notice.
- It came 10.2 s (C), 19.0 s (B), 19.1 s (F), 53.7 s (D), and 63.8 s (E) after the cut began, and
  20.3 s in A. Each run had 5 requests with 10182 (7 in C, 3 in A).
- The old request never delivered again: it stopped at the last bar before the cut and stayed
  silent to the end of the run, 3 to 35 minutes later (B, C, D, E, F). **Not observed:** TWS's
  reply to a cancel after the 10182. The probe called cancel 1 s after each 10182, but no
  `cancelHistoricalData` frame was written after any of them on any connection in the six runs:
  the library revision used there treated the 10182 as ending the request and skipped the
  cancel (debug log `cleanup request channel <id>: removed=true`, no frame). The 2026-11-26
  runs below did write the cancel.
- A new request for the same bars returned 31 bars (30 minutes plus the current one) holding
  every outage minute: 2 of 2 (B), 3 of 3 (C), 7 of 7 (D), and 21 of 21 (F), for EUR.USD and
  BTC. It was answered 0.2 to 1.0 s after the later of the 1102 and the contract's HMDS 2106 (B 0.8
  and 1.0 s, C 0.2 s, D 0.3 and 0.5 s after the 1102; F 0.7 s and 0.4 s after cashhmds and ushmds,
  24.8 s and 29.4 s after the 1102).
- **Not probed:** 10182 after a 1101; keep-up-to-date TRADES; bar sizes other than 1 minute.

*Earlier runs: live 2026-11-25 12:40-13:08 UTC (US pre-market) and 2026-11-26 12:00-12:35 UTC
(US Thanksgiving holiday, FX open), paper TWS, server 223; EUR.USD IDEALPRO; Wi-Fi off for 15 s,
2 min, 6 min and 20 min, router uplink unplugged for 2 min; one client never cancelled or
re-requested; #1300, #1315.*

- 10182 arrived in the same millisecond as 2105 for `cashhmds`, after it, every run, every client
  (one also got 165); 2026-11-26, about 1 ms after it. No frame followed in 270 s, 389 s, 635 s,
  1587 s and 390 s.
- **Cancel reply, observed only in these runs:** on 2026-11-26 (a 20-minute Wi-Fi cut
  and a 2-minute router uplink cut), a cancel after the 10182 drew 366 within 3 ms of the
  cancel in 4 of 4 cases. In the captured one the cancel went 3 ms after the 10182:

  ```text
  12:01:30.656 [10182] Failed to request live updates (disconnected).   (request 1500000003)
  12:01:30.659 -> cancelHistoricalData 1500000003
  12:01:30.660 no recipient for error (id=1500000003): [366] No historical data query found for ticker id:1500000003
  ```

  No cancel was written after a 10182 in the 2026-11-30 runs (above), so they show neither a
  reply nor its absence. Whether a cancel after a 10182 draws 366 or nothing in a regular-hours
  session is not observed.
- A new request after the restore returned a batch covering every outage minute, 2.5 to 3.7 s
  after the 1102. One sent at the first HMDS OK was answered 0.6 s after the 1102, one sent at the
  second HMDS OK 0.1 s before it.
- 20-minute run (2026-11-26): 10182 on request 1500000003 at 12:01:30.656. A new keep-up-to-date
  request sent at 12:16:30.660, with the HMDS farms still broken, got no frame. At 12:21:11.428
  (2106 `cashhmds` OK) it was cancelled and another request sent; the cancel drew 366 at
  12:21:11.960, and the new request's batch, holding 21 of 21 outage minutes, came at
  12:21:12.490, 0.1 s before the 1102.
- *Live 2026-11-27 (session not recorded), paper TWS, server 223; EUR.USD IDEALPRO; a 5-minute Wi-Fi
  cut.* 10182 arrived just after the `cashhmds` 2105 and 12.2 s before the 1100. A new
  keep-up-to-date request sent 5 s after that 10182, with HMDS still down, stayed outstanding. Its
  first batch arrived after the 2106 and 0.24 s after the 1102: 121 one-minute bars covering all six
  affected minute closes, followed by further updates. The probe called cancel on the ended
  request 1 s after the 10182; that run's log does not show whether a cancel frame was written,
  so the missing 366 is not evidence. The active re-request probe separately saw 366 on other
  request IDs.
- **Not probed** (in these earlier runs): the path where an HMDS farm goes inactive (2107)
  instead of reporting OK; stocks, futures.

### Historical requests sent during an internet cut are held

*Live 2026-11-30 (Monday, US regular hours), paper TWS, server 223; same runs; EUR.USD, 1-minute
bars over 1800 S, one request per minute of the cut; #1300.*

- A request sent during the cut was held and answered, not refused. It carried 31 bars, up to the
  minute of its own send: the request sent 5 s into a 1205.6 s cut returned 1 of the 21 outage
  minutes, the one sent 1205 s in returned 21 of 21.
- Held requests were released with the 1102, or, when the 1102 listed their HMDS farm as not
  connected (F), with that farm's OK. A request sent at a farm OK did not wait for the 1102.
- All held requests were answered together, 0.4 to 0.9 s after the 1102 in B, C, and D. In F they
  were answered at 19:30:45.2 to 19:30:45.5, 0.4 to 0.7 s after cashhmds returned and 24.5 s
  after the 1102. Hold times: 45.6 s (B), 81.5 and 141.4 s (C), 88.1 to 388.1 s (D, 6 requests),
  88.9 to 1288.7 s (F, 21 requests). In A, whose cashhmds never broke, the request sent 5.2 s
  into the cut was answered 14.2 s later, 0.3 s after the internet returned.
- A request sent at the first farm OK was answered 2.5 s (C) and 2.4 s (D) later, 2.3 s and 1.7 s
  after cashhmds returned. In F it waited 53.3 s, until cashhmds returned 0.4 s earlier.
- E (internet back after 25 min, no restore notice): none of 26 requests was answered by the end
  of the run, up to 1609.6 s after send.
- No 162 or 366 refusal reached any request, and no log carried pacing text. Both codes came only
  as no-recipient replies: 162 "API historical data query cancelled" (2 to 11 per run) and 366 "No
  historical data query found" (5 to 178 per run).
- Earlier runs (*live 2026-11-25, US pre-market, and 2026-11-26, US Thanksgiving holiday with FX
  open; paper TWS, server 223; Wi-Fi and router uplink cuts; #1315*): 2026-11-25, historical bar
  requests sent during the outage were answered 0.4 to 0.5 s after the 1102 (waits up to 146 s),
  each reply ending at the minute the request was sent. 2026-11-26, historical bar requests sent
  1 s after the 1100 were answered 0.3 to 0.6 s after the 1102.
- **Not probed:** 5-second historical requests across a cut; the client's own timeout; a 1101.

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

- Historical ticks: since nothing follows 10299 there, the crate ends the request on it; only
  the bar decoder continues past 10299. *Live 2026-12-04 05:45Z, paper Gateway, server 226, BTC
  (PAXOS); #1562:* `historical_ticks(..).count(50).last()` returned `Error::Notice` 10299 after
  79 ms, and `between(..).last()` a `TicksBetweenError` carrying it, with no ticks, after
  147 ms. `mid_point()` on the same contract drew 10187 "Failed to request historical ticks:No
  market data permissions for PAXOS CRYPTO": this account has crypto bars but not crypto
  midpoint ticks. On paper TWS 228 the BTC and ETH `TRADES` requests drew no 10299 and no reply
  ([above](#historical-trade-ticks-for-paxos-crypto-drew-no-reply-on-tws)).
- Without 10299: crypto `AGGTRADES` bars come with no notice; crypto `AGGTRADES` with
  `keepUpToDate` draws 321 and nothing else, so `TRADES` is the only way to stream crypto bars.
- `head_timestamp` with crypto `TRADES` or `AGGTRADES` answers with no 10299 (2019-03-13 for
  BTC). With `AGGTRADES` on AAPL, EUR.USD and ES it draws 162. `histogram_data` takes no
  `whatToShow` and answers for BTC and ETH.
- A cancel sent within ~1 ms of the 10299 on a crypto `TRADES` `keepUpToDate` request (earlier
  run) drew 366 while the updates kept coming: TWS had not yet set up the substituted query.
  One sent seconds later drew 162 and stopped them.
- **Not probed:** other crypto venues (ZEROHASH), RTH equities, bar sizes other than 1 hour
  and 1 minute; crypto bid/ask historical ticks.

### Realtime bars across the SEHK and HKFE lunch break

*Live 2026-11-25 01:38-05:00 UTC (SEHK and HKFE trading, lunch 04:00-05:00 UTC), paper TWS,
server 223; `realtime_bars` (5-second TRADES bars, all trading hours) on 700 (SEHK) and the HSI
December future (HKFE), both with real-time permission. The run fell inside the
[TWS stall](protocol.md#a-tws-stall-leaves-historical-contract-detail-and-completed-order-requests-unanswered),
during which market data kept working; re-probe on a healthy session before relying on it.*

- During the session TWS sent a bar every 5 seconds, 5 to 6 s after the bar's start, including
  bars with volume 0 at the last price (700 at 03:58:00, 03:58:15; HSI at 03:59:50, 03:59:55).
- The last bar before the break, 03:59:55, arrived at 04:00:01.3 like any other. Then nothing,
  no bar and no notice, for both contracts until 05:00:05.4, when the 05:00:00 bar arrived.
  No bar was sent for the break.
- The first 700 bar after the break carried 196,800 shares against hundreds to tens of thousands
  per bar before it.
- **Not probed:** the SEHK closing auction (08:00-08:10 UTC); RTH-only realtime bars;
  keep-up-to-date historical bars across the same break (historical requests went unanswered
  from 00:55 UTC that night in the stall above).

### EUR.USD depth rows are fixed positions

*Live 2026-11-25 19:16-19:19 UTC, paper TWS, server 223; EUR.USD on IDEALPRO, 5 rows, 150 s.
Reported downstream the same day: a 3-minute recording with 10 rows.*

- 12,336 row operations: 73 inserts, 12,139 updates and 124 deletes. The downstream recording had
  46,775.
- An update replaces the price and size of the row at `position`: 2,052 of the updates changed
  the row's price, so a row is a slot, not a price level.
- Every insert after the first dump landed at a `position` past every row present on its side,
  that is at the end of the side (73 here, all 1,322 downstream).
- Deletes target the last row and arrive with price 0 and size 0 (124 of 124). Here 64 removed
  the side's last row and 60 repeated a delete of a row already gone, at the same position.
  Downstream, 1,292 removed the last row, 17 a lower row and 18 an absent one.
- Read the operations as fixed slots: insert and update set row `position`, delete clears it and
  the rows after it. Downstream, a model that shifts rows on insert and delete left a side
  unsorted after 31,049 of the operations, against 3,775 transient states for fixed slots. In
  this run both models gave the same book, because no delete hit a lower row.
- **Not probed:** depth of other instruments (no CME or US stock depth permission); the row
  operations under SMART depth (`MarketDepthL2` rows arrive on EUR.USD:
  [Market depth rates, rows and refusals](#market-depth-rates-rows-and-refusals)).

### Market depth rows

*Live 2026-11-15 weekend (Sunday 12:04 ET), paper Gateway, server 226; BTC on PAXOS and AAPL,
8 s per request.*

- `numRows` 0 drew 321 ("Error validating request.-'ReqMktDepth(10)' : cause - Market depth rows
  requested must be greater than zero.") on BTC and on AAPL.
- BTC with 5 rows updated positions 0-4. With 100 rows it updated only positions 0-9 in 8 s,
  with no error.
- AAPL (`Contract::stock`, exchange SMART, not SMART depth) with 5 or 100 rows drew 10092 ("Deep
  market data is not supported for this combination of security type/exchange").
- How TWS applies the row operations: [EUR.USD depth rows are fixed
  positions](#eurusd-depth-rows-are-fixed-positions).
- **Not probed:** stock depth on a direct exchange, or SMART depth, with a depth permission; RTH;
  whether 10 rows is a cap on every instrument (EUR.USD also stops at 10:
  [Market depth rates, rows and refusals](#market-depth-rates-rows-and-refusals)).

### Market depth rates, rows and refusals

*Live 2026-11-24 Tue 09:16-09:59 UTC (FX and Xetra open; US equities overnight), paper, server
223; nautechsystems/nautilus_trader#5395, #1296. Two 26-minute EUR.USD runs; the GBP.USD,
USD.JPY, AAPL, SAP and ES runs were shorter, lengths not recorded.*

- `reqMktDepth` EUR.USD (IDEALPRO), 10 rows, two concurrent 26-minute subscriptions, one with
  `isSmartDepth` false and one true: both sides updated every minute, 2,400 to 9,200 updates per
  side per minute; the longest silence was 5.4 s, on both sides at the same moment. Totals per
  subscription: about 218,000 updates, 8,900 inserts and 9,000 deletes.
- `isSmartDepth` false sends `MarketDepth` rows; true sends `MarketDepthL2` rows with market
  maker `IDEALPRO` and `isSmartDepth` true, after a 2152 notice "Exchanges - Depth: IDEALPRO;".
- Rows: 50 requested on EUR.USD gives positions 0-9 on each side, the same 10-row limit as BTC
  ([Market depth rows](#market-depth-rows)). 5 requested on GBP.USD and USD.JPY gives positions
  0-4 on each side, built with 5 inserts per side and then only updates in those short runs. A
  150 s EUR.USD run saw inserts and deletes after the first rows
  ([EUR.USD depth rows are fixed positions](#eurusd-depth-rows-are-fixed-positions)).
- A fourth concurrent request, from any client id on the same TWS, draws 309 "Max number (3) of
  market depth requests has been reached" and ends the stream. Gateway 226 also refused the
  fourth on 2026-12-04 ([Depth request limit and the cancel after
  309](#depth-request-limit-and-the-cancel-after-309)); an earlier Gateway 226 run drew 309 on the
  third ([CFD reroute](#cfd-reroute-ends-the-request-on-the-tws-side)), not explained.
- Refusals: SAP `IBIS` and ES draw 354. AAPL `SMART` without smart depth draws 10092 and ends
  ([Market depth rows](#market-depth-rows)), and AAPL `ISLAND` draws 10089 and then no rows
  ([Market data type and permission notices](#market-data-type-and-permission-notices)). AAPL
  smart depth draws a 2152 notice and then no rows, overnight.
- No 317 (depth reset) or 316 (halted) arrived in 52 subscription-minutes.
- No one-sided stall (one side silent while the other updates) reproduced on FX depth.
- **Not probed:** US stock depth during US trading hours; a 317 reset (which rows TWS resends
  after it); depth longer than 26 minutes.

### Depth request limit and the cancel after 309

*Live 2026-12-04 Fri 04:14 UTC (FX open), paper Gateway, server 226; client id 917, the only
depth requests on the gateway; EUR.USD, GBP.USD, USD.JPY, AUD.USD on IDEALPRO, 5 rows; frames from
`IBAPI_RECORDING_DIR`.*

- The first three requests each streamed rows. The fourth (AUD.USD) drew 309 "Max number (3) of
  market depth requests has been reached" and no rows.
- The client then sent `cancelMktDepth` for the refused request id. TWS sent nothing back for it
  in the next 6 s: no 310, no other error frame on that id. The three open requests kept
  streaming: 980 `MarketDepth` frames between that cancel and theirs.
- Cancelling the three open requests drew no error frames either.
- **Not probed:** TWS (only Gateway this run); whether a refused request holds a slot; why the
  2026-11-10 Gateway run refused the third
  ([CFD reroute](#cfd-reroute-ends-the-request-on-the-tws-side)).

### Long historical bar requests take minutes

*Live 2026-11-25 19:12-19:16 UTC, paper TWS, server 223; one request at a time. ES `CONTFUT`
reported downstream the same day.*

| Request                                               | Time    | Bars   |
| ----------------------------------------------------- | ------- | ------ |
| EUR.USD MIDPOINT, 1-minute bars, 30 D                 | 102.8 s | 42,583 |
| EUR.USD MIDPOINT, 1-hour bars, 5 Y                    | 138.0 s | 31,072 |
| ES `CONTFUT` TRADES, 1-minute bars, 30 D (downstream) | 107.6 s | 40,877 |
| ES `CONTFUT` TRADES, 1-hour bars, 5 Y (downstream)    | 161.8 s | 16,121 |

- Inferred from the times, not run: a `one_shot_timeout` of 60 s would end each of these with
  `Error::Timeout` before the bars arrive. Size the timeout to the longest request, or split the
  range.
- **Not probed:** other bar sizes and instruments; how the time grows with concurrent requests.
