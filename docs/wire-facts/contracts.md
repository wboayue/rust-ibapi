# Contracts wire facts

Contract details and option chains. Format: [README](README.md).

### Front-month futures: ask TWS, not the calendar

*Live 2026-12-02 23:20 ET off-hours, paper, server 226, `contract_details`; #1512.*

`ContractMonth::front()` (removed in 6.0) picked the current month through the 15th, then the
next; on this date, December 2026.

| Product | December 2026 | Earliest listing (`any_month`) | `CONTFUT` row |
| --- | --- | --- | --- |
| ES CME | ESZ6 | ESZ6, last trade 12-18 | ESZ6 |
| NQ CME | NQZ6 | NQZ6, 12-18 | NQZ6 |
| ZN CBOT | ZNZ6 | ZNZ6, 12-21 | ZNH7 |
| GC COMEX | GCZ6 | GCZ6, 12-29 | GCG7 |
| CL NYMEX | error 200 | CLF7 (contract month 202701), 12-21 | CLF7 |
| EUR CME (6E) | not run | not run | 6EZ6, 12-14 |

- `contract_details` on a `CONTFUT` answers with one row, IB's current front contract. Its
  `security_type` is still `CONTFUT`; a lookup by its `contract_id` (with the exchange) returns
  the same contract as `FUT` (checked for ES, EUR, CL and GC). `Client::front_month` relies on
  this.
- IB's choice follows its own roll, not the earliest listing: GC and ZN had moved on while
  December was still listed.
- CL's contract month is the month after its last trade date, so a calendar month names an
  expired contract.
- 6E's IB symbol is `EUR`: `6E` on CME draws 200 for every form.
- Earlier, *2026-11-03 22:39 ET, #1149*: ES for November drew 200 in `historical_schedule`;
  `next_quarter()` (December) resolved.
- **Not probed:** when IB rolls the ES `CONTFUT` before the 2026-12-18 expiry; whether the `CONTFUT`
  row itself works for orders or market data without the lookup by id.

### `Contract.lastTradeDate` (tag 21)

*Live 2026-10-26, server 226, contract_details; #1099.*

- Plain `YYYYMMDD` for OPT, FUT and FOP; absent for STK and BOND.
- The `YYYYMMDD HH:MM:SS Zone` form appears only in tag 4 `lastTradeDateOrContractMonth`
  (FUT/FOP).
- C# never encodes tag 21, so `ContractBuilder::last_trade_date` has no wire effect.

### `lastTradeDateOrContractMonth` (tag 4) on a future

*Live 2026-11-13 09:55 ET RTH, paper TWS, server 223; contract_details for ES 202612.*

- Tag 4 arrives as `20261218 08:30:00 US/Central`; `time_zone_id` is `US/Central` too.
- Sent back as the date alone or in that full form, `contract_details`, `head_timestamp`
  and a market-data snapshot all succeed: this build accepts both forms.
- **Paper Gateway accepts every form too** (*live 2026-11-14 14:15 ET off-hours, paper
  Gateway, server 226*): ES sent as `20261218 08:30:00 US/Central`, `20261218 08:30:00`,
  `20261218` and `202612` each resolved in `contract_details`, `head_timestamp`, a market-data
  snapshot and a what-if limit order (same margin for all four). No 10372.
- **Zone equals `time_zone_id`** under the gateway's default "instrument timezone" setting
  (*live 2026-11-14 14:00 ET off-hours, paper Gateway, server 226*): every contract carrying a
  zone in tag 4 matched its `time_zone_id`. FUT on CME (ES), NYMEX (CL), CBOT (ZN), CFE (VIX), EUREX (DAX, ESTX50 → `MET`), ICEEU (Z → `GB-Eire`),
  OSE.JPN (N225 → `Japan`), HKFE (HSI → `Hongkong`); FOP ES 202612 (6943 contracts); OPT SPX
  (`US/Central`) and SAP on EUREX. AAPL OPT on SMART sends the date alone (`20261218`), no time
  or zone. Under the other two settings tag 4 is in UTC or the operator's zone and
  `time_zone_id` does not follow: [gateway date setting](#last-trade-time-and-the-gateway-date-setting).
- *Live 2026-11-23, paper TWS, server 223:* the label still matches `time_zone_id` when the
  clock does not: AAPL options on CBOE carry New York times under `US/Central`
  ([last trade time](#last-trade-time-and-the-expiry-session)).
- **Not probed:** the gateway build behind server 226 (the handshake doesn't report it), so
  an NT adapter note of 10372 on Gateway 10.51 is neither confirmed nor ruled out; live
  (non-what-if) orders; bonds.

*Live 2026-11-30, paper TWS, server 223, archived raw `ContractData` responses.*

- `MESZ6` (FUT) sent `20261218 08:30:00 US/Central`. The expired `ESU6` (FUT) sent
  the date `20260918` alone. SPY options sent `20261218` and
  `20261204 16:15:00 US/Eastern` for different contracts.
- No tag 4 in these captures held a bare time or a dash between date and time; they ran under
  the default setting.

### `GB-Eire` last trade dates

*Live 2026-11-23 18:45 ET off-hours, paper TWS, server 223; contract_details.*

- ICE Europe sends tag 4 with a hyphenated zone: `20261218 16:30:00 GB-Eire` (VOD options,
  144 contracts), `20261218 10:15:00 GB-Eire` (Z 202612), `20270325 11:00:00 GB-Eire` (R
  202703), `20270315 10:00:00 GB-Eire` (I 202703). `time_zone_id` is `GB-Eire`, and an LSE
  stock (VOD, BARC, HSBA) carries it too.
- C#'s `SetLastTradeDate` splits on `-` whenever the text holds one, so it cuts these inside the
  zone name: date `20261218 16:30:00 GB`, time `Eire`. The decoder splits text holding
  whitespace on whitespace and keeps the `-` split for text without it.
- *Answered 2026-12-09:* TWS sends the `YYYYMMDD-HH:MM:SS` form the `-` split exists for under
  the gateway's "UTC format" setting: [gateway date setting](#last-trade-time-and-the-gateway-date-setting).

### Last trade time and the gateway date setting

*Live 2026-12-09 00:14-00:16 UTC (19:14 ET, off-hours), paper Gateway, server 226;
contract_details, raw tag 4 printed from the decoder; #1591. First reported from a paper
Gateway in UTC mode in nautechsystems/nautilus_trader#5846.*

The gateway setting "Send instrument-specific attributes for dual-mode API client in" (Configure
→ Settings → API → Settings) picks the rendering of tag 4. The same four requests under each:

| Contract | Instrument timezone (default) | UTC format | Operator timezone | `timeZoneId` |
| --- | --- | --- | --- | --- |
| M6EZ6 (CME) | `20261214 09:16:00 US/Central` | `20261214-15:16:00` | `20261214 10:16:00 America/New_York` | `US/Central` |
| ESZ6 (CME) | `20261218 08:30:00 US/Central` | `20261218-14:30:00` | `20261218 09:30:00 America/New_York` | `US/Central` |
| ZZ6 (ICEEU) | `20261218 10:15:00 GB-Eire` | `20261218-10:15:00` | `20261218 05:15:00 America/New_York` | `GB-Eire` |
| AAPL 20261218 250 C (CBOE) | `20261218 16:15:00 US/Central` | `20261218-22:15:00` | `20261218 17:15:00 America/New_York` | `US/Central` |
| Bond 912810TM0 (by CUSIP and by conid) | empty | empty | empty | `US/Eastern` |

- `timeZoneId` is the same under every setting; only tag 4 changes. So a wall clock split from
  tag 4 and localized with `timeZoneId` is right only under the default: six hours off for
  M6EZ6 under UTC format, five for ZZ6 under operator timezone.
- The UTC form has seconds and no trailing `Z`, unlike `Execution::time`'s `20261111-02:17:28Z`
  under the same setting. The operator zone comes as an IANA name (`America/New_York`), not
  the legacy `US/Eastern`.
- TWS converts from its own label. The AAPL CBOE time, New York time labeled `US/Central`
  ([last trade time](#last-trade-time-and-the-expiry-session)), came back as 22:15 UTC and
  17:15 New York: the label's one-hour error carries into both conversions.
- **Not probed:** bonds with tag 4 set (this account sends it empty), so whether a bond's
  `HH:MM` time keeps its form under UTC format; US equity options on CBOE2 or PSE under the
  non-default settings; summer time; live TWS; other operator zones.

### Open-order echo of `lastTradeDateOrContractMonth` (tag 4)

*Live 2026-11-14 weekend, paper Gateway, server 226; #1214.*

- Buy limits far from the market, read back with `open_orders`. ES on CME sent as `202612`,
  as `20261218` and as `20261218 08:30:00 US/Central` all came back as `20261218` (conid
  515416632, PreSubmitted). AAPL OPT sent as `20261218` came back as `20261218`.
- So TWS normalizes tag 4 to the last trading day: a contract sent as a month comes back as a
  date, and the open-order echo carries no time or zone. `Expiry` therefore doesn't promise the
  variant round-trips.
- **Positions and executions** (*live 2026-12-01 10:00-10:15 ET RTH, paper Gateway, server
  226*): tag 4 is the date alone there too. Positions: ES and NQ (flat) `20261218`, SPY OPT
  `20261204`. Executions: 18 ES/NQ fills `20261218`, one SPY OPT fill `20261204`.
- **Not probed:** portfolio (`account_updates`), and live TWS.

### `settlementMethod` values

*Live 2026-12-01 10:12 ET RTH, paper Gateway, server 226; #1045.*

- `contract_details`: `"Cash"` for ES and VIX futures and an SPX option; `"Physical Delivery"`
  for GC and ZN futures, an SPY option and ES futures options; `""` for AAPL stock.
- C#'s comment and the proto's ("Physical" and "Cash") are wrong about the physical value.
- **Not probed:** bonds, forex, CFDs, and non-US products.

### Fund fields 42 and 43 are omitted

*Live 2026-12-01 10:11 ET RTH, paper Gateway, server 226; #1071.*

- `contract_details` for four US mutual funds on FUNDSERV (VFIAX, FXAIX, PIMIX, AGTHX) and two
  stocks (AAPL, SPY): no frame carried `fundDistributionPolicyIndicator` (42) or
  `fundAssetType` (43); `protoc --decode_raw` of each frame. No literal `"None"`, which C#
  would show (`values[0]`).
- The other fund fields were present (name, family, loads, fees, minimums, blue-sky lists);
  `fundType` was `"Bond"` for PIMIX and empty for the rest.
- **Not probed:** non-US funds (UCITS) and ETFs, where 42 and 43 may be set.

### Last trade time and the expiry session

The `last_trade_time` format across 5,723 rows: [contract-details date
fields](#contract-details-date-fields).

*Live 2026-11-23 18:45-19:00 ET off-hours (Thanksgiving week), paper TWS, server 223;
contract_details.*

| Contract | Exchange | Tag 4 | `timeZoneId` | `realExpirationDate` | Session on the expiry date |
| --- | --- | --- | --- | --- | --- |
| AAPL OPT weekly 20261127 | SMART | `20261127 13:15:00 US/Eastern` | `US/Eastern` | 20261127 | `0930-1315` |
| AAPL OPT weekly 20261127 | CBOE | `20261127 13:15:00 US/Central` | `US/Central` | 20261127 | `0830-1215` |
| AAPL OPT weekly 20261204 | SMART | `20261204 16:15:00 US/Eastern` | `US/Eastern` | 20261204 | not listed |
| AAPL OPT 20261218, 20270115 | SMART, CBOE | `20261218` (date alone) | `US/Eastern`, `US/Central` | same date | not listed |
| SPXW OPT 20261124 | CBOE | `20261124 15:00:00 US/Central` | `US/Central` | 20261124 | `0830-1500` |
| SPXW OPT 20261218 | CBOE | `20261218 15:00:00 US/Central` | `US/Central` | 20261218 | not listed |
| SPX OPT (AM) Dec 2026 | CBOE | `20261217 16:00:00 US/Central` | `US/Central` | 20261218 | not listed |
| ES FUT, ES FOP 202612 | CME | `20261218 08:30:00 US/Central` | `US/Central` | 20261218 | not listed |
| ES FOP weekly EW4 | CME | `20261127 12:00:00 US/Central` | `US/Central` | 20261127 | `1700-1200` |
| CL FUT 202701 | NYMEX | `20261221 14:30:00 US/Eastern` | `US/Eastern` | 20261221 | not listed |
| ZC FUT 202703 | CBOT | `20270312 12:01:00 US/Central` | `US/Central` | 20270312 | not listed |
| FESX, OESX 202612 | EUREX | `20261218 12:00:00 MET` | `MET` | 20261218 | not listed |
| FDAX 202612 | EUREX | `20261218 13:00:00 MET` | `MET` | 20261218 | not listed |
| N225 FUT 202612 | OSE.JPN | `20261210 15:45:00 Japan` | `Japan` | 20261211 | not listed |
| HSI FUT 202612 | HKFE | `20261230 16:00:00 Hongkong` | `Hongkong` | 20261230 | not listed |
| Z FUT 202612 | ICEEU | `20261218 10:15:00 GB-Eire` | `GB-Eire` | 20261218 | not listed |

- A time comes with every future, futures option, index option, EUREX, OSE, HKFE and ICE
  Europe contract seen, and with US equity weeklies. Standard monthly US equity options sent
  the date alone in this sweep; that is not a fixed rule (see the table below).
- The zone in tag 4 always equaled `timeZoneId`, but for US equity options the clock does not
  follow it: on CBOE, AAPL and MSFT 20261127 send `13:15:00 US/Central` while CBOE's session
  that day ends at `12:15` Central, and AAPL 20261204 sends `16:15:00 US/Central`. The time is
  the contract's New York time under the requested exchange's zone label. SPXW on CBOE and
  SMART carries Central times under `US/Central`. The AM SPX row's `16:00:00 US/Central`
  matches no session seen and is unexplained.
- Zone names seen: `US/Eastern`, `US/Central`, `MET`, `GB-Eire`, `Japan`, `Hongkong`. All are
  legacy aliases, none a canonical IANA name.
- A contract's own `tradingHours` end on its expiry date when that date falls in the listed
  week, and that last session closes at the last trade time (SPXW 20261124 closes at 15:00
  against 16:00 on other days; AAPL 20261125 lists nothing after it). Later expiries have no
  session in the list, and a regular session's close is not the last trade time: ES trades to
  16:00 Central on other days but stops at 08:30 on its last day, CL at 14:30 against 17:00,
  FESX at 12:00 against 22:05.
- An AM-settled SPX option's tag 4 is its last trading day, a Thursday (20261217), and
  `realExpirationDate` holds the Friday. Querying it by 20261218 draws 200. N225 has the
  same shape (trades to 20261210, expires 20261211).
- AAPL OPT sessions on SMART run to 16:15 New York and its weeklies carry `16:15:00`: the
  time matches IB's session close. Not compared against any exchange's published hours.
- **Not probed:** UK or HK stock options (VOD options on ICEEU answered; `700` on HKFE drew
  200), bonds, and whether a date-alone contract gains a time once its expiry enters the
  listed week.

#### Per exchange, against the expiry session

*Live 2026-11-24 04:15-04:45 ET off-hours (Thanksgiving week), paper TWS, server 223;
contract_details per exchange, every contract of one expiry.*

The last trade time compared with the requested exchange's own `tradingHours` on an expiry
date inside the listed week (20261124, 20261125 or 20261127; 20261127 is a half day):

| Contract | Exchange | `lastTradeTime` | `timeZoneId` | `tradingHours` on the expiry date | Stated in |
| --- | --- | --- | --- | --- | --- |
| AAPL OPT 20261127 | SMART, AMEX | `13:15:00` | `US/Eastern` | `0930-1315` | New York |
| AAPL OPT 20261127 | PHLX, ISE, BOX, NASDAQOM, MIAX, BATS, EDGX, GEMINI, EMERALD, PEARL | `13:15:00` | `US/Eastern` | `0930-1300` | New York |
| AAPL, MSFT, TSLA, QQQ, IWM OPT 20261127 | CBOE | `13:15:00` | `US/Central` | `0830-1215` | New York |
| AAPL OPT 20261127 | CBOE2 | `13:15:00` | `US/Central` | `0830-1200` | New York |
| AAPL OPT 20261127 | PSE | `13:15:00` | `US/Pacific` | `0630-1000` | New York |
| SPY OPT 20261124 | CBOE | `16:15:00` | `US/Central` | `0830-1515` | New York |
| SPY OPT 20261124, 20261125 | SMART, AMEX | `16:15:00` | `US/Eastern` | `0930-1615` | New York |
| SPXW OPT 20261124 | CBOE, SMART | `15:00:00` | `US/Central` | `0830-1500` | Chicago |
| SPXW OPT 20261127 | CBOE | `12:00:00` | `US/Central` | `0830-1200` | Chicago |
| XSP, RUTW OPT 20261124 | CBOE | `15:00:00` | `US/Central` | `0830-1500` | Chicago |
| OEX, XEO OPT 20261127 | CBOE | `12:15:00` | `US/Central` | `0830-1215` | Chicago |
| VIXW OPT 20261130 | CBOE | `15:15:00` | `US/Central` | `0830-1515` | Chicago |
| NDXP OPT 20261124, 20261127 | SMART, ISE | `16:00:00`, `13:00:00` | `US/Eastern` | `0930-1600`, `0930-1300` | New York |
| ES FOP E4B, E4C, EW4 | CME | `15:00:00`, `15:00:00`, `12:00:00` | `US/Central` | ends `1500`, `1500`, `1200` | Chicago |
| 6E FOP 4EU 20261127 | CME | `09:00:00` | `US/Central` | ends `0900` | Chicago |
| ZC FOP 20261127 | CBOT | `12:00:00` | `US/Central` | `0830-1200` | Chicago |
| CL FOP 20261124, 20261127 | NYMEX | `14:30:00` | `US/Eastern` | ends `1430` | New York |
| GC FOP OG 20261124 | COMEX | `13:30:00` | `US/Eastern` | ends `1330` | New York |
| OESX, OEXP 20261124, 20261127 | EUREX | `12:00:00`, `17:30:00` | `MET` | ends `1200`, `1730` | `MET` |

- Every option whose underlying is a US stock or ETF (`underSecType` `STK`) states its last
  trade time in New York time on all 15 exchanges probed. CBOE and CBOE2 label it
  `US/Central` and PSE `US/Pacific`, so localizing it with `timeZoneId` puts the expiry one or
  three hours late.
  Everything else seen states it in `timeZoneId`: index options on CBOE (SPXW, XSP, RUTW,
  OEX, XEO, VIXW; not SPX, RUT or VIX themselves, none in the listed week), Nasdaq index
  options (NDXP), CME, CBOT, NYMEX and COMEX futures options, and
  EUREX. Options on non-US stocks state their exchange's zone (SAP on EUREX `17:30:00 MET`, RY
  on CDE `16:00:00 US/Eastern`, VOD on ICEEU `16:30:00 GB-Eire`); none was in the listed week.
- Compare with `tradingHours`, not `liquidHours`: on SMART, AAPL's liquid session on
  20261127 ends at `1300` while its trading session and last trade time end at `1315`.
  Exchange sessions do not pin the time either: most US option exchanges end the half day at
  13:00 New York against the contracts' `13:15:00`, and their regular liquid sessions at
  16:00 (AMEX 16:15).
- A date alone (no time) came for the standard monthly and quarterly options on US stocks and
  ETFs on every exchange (AAPL, TSLA, MSFT 20261218; SPY 20261218 and 20261231), none in the
  listed week, so no session can stand in for the time. This is not a monthly-versus-weekly
  rule: a contributor's captures of 2026-11-15 (AAPL calls on SMART) had the November monthly
  20261120 as `20261120 16:15:00 US/Eastern` and the 20261204 and 20261211 weeklies as the date
  alone, and 20261127 then carried `16:15:00`, not the `13:15:00` seen here a week later.
  Inferred: whether a time comes, and which, depends on how near the expiry is. The exchange
  sessions near them close at 16:00 or 16:15 New York depending on the exchange, which is the
  uncertainty a fallback would carry.
- An expired contract TWS still lists sends neither: VIXW 20261123, queried on 20261124,
  has empty `lastTradeTime` and empty `timeZoneId`. AAPL 20261120 drew 200.
- Reply times for one expiry, every strike: 0.2-14 s (SPY 20261231 on CBOE, 650 contracts,
  13.6 s; SPXW 20261124 on CBOE, 702 contracts, 1.6 s).
- **Not probed:** a date-alone expiry inside the listed week (the next is 20261218), options
  on US stocks quoted outside CBOE, CBOE2 and PSE in a non-Eastern zone, and index options
  listed on an exchange whose zone differs from the index's home.

### Bond contract details on a paper account

*Live 2026-11-25 19:16 UTC (US RTH), paper TWS, server 223; raw capture of `ContractData`. First
seen 2026-11-14 on paper Gateway, server 226; #1214.*

- `Contract::bond_cusip("912810TM0")` (UST 4 11/15/42) returns one contract (conid 598796519). Its
  contract message carries only the conid, `BOND`, strike 0, exchange `SMART`, local symbol
  `IBCID598796519` and trading class `US-T`. The details carry `minTick` 0.00001, order types,
  `validExchanges` `SMART`, `priceMagnifier` 1, `contractMonth` `204211`, time zone `US/Eastern`,
  trading and liquid hours, the CUSIP and ISIN in `secIdList`, `aggGroup` 7, `cusip` and
  `descAppend` `T 4 11/15/42`.
- TWS sends no symbol, currency, tag 4, coupon, maturity or issue date, so these fields are empty
  because TWS leaves them out, not because the decoder drops them. `912810TW8` (UST 4 3/4
  11/15/43) on 2026-11-14 had the same gaps. It looks permission-stripped.
- Re-querying by conid resolves. With conid 0 the query draws 200, even with the fields as
  returned. A `SecurityType::Bond` query by CUSIP without exchange and currency also draws 200;
  `bond_cusip` sets `SMART` and `USD`.
- `UKT`/GBP bonds: 190 contracts, all with tag 4 empty.
- So the zoned bond form (`"20430504 16:00 Europe/London"`, from C#'s `isBond` split) was not
  seen here, and whether a bond sent back with the date alone resolves is unanswered. The
  decoder leaves a bond's tag 4 as sent (`Expiry::Unknown` when zoned), as C# does, so nothing
  depends on the answer.
- **Not probed:** an account with bond permissions; the text protocol (the handshake requires
  server 213, where contract details are protobuf only).

### `tradingHours` and `liquidHours` sessions

*Live 2026-11-13 09:55 ET RTH, paper TWS, server 223; contract_details for ES 202612.*

- Both fields arrive as `;`-separated entries, each `YYYYMMDD:HHMM-YYYYMMDD:HHMM` or
  `YYYYMMDD:CLOSED`, covering about a week: `20261112:1700-20261113:1600;20261114:CLOSED;...`.
- The close carries its own date, so an overnight session (17:00 to 16:00) needs no rule. The
  pre-970 form (`20090507:0700-1830,1830-2330`) did not appear.
- `liquidHours` lists a closed day the full session still trades (`20261115:CLOSED` beside
  `20261115:1700-20261116:1600` in `tradingHours`) and can hold two sessions for one date
  (`20261118:0830-20261118:1600;20261118:1700-20261119:1600`).
- Times are wall clock in `timeZoneId` (`US/Central` here).
- *Live 2026-11-15 15:42 ET (Sunday), paper Gateway, server 226; AAPL STK SMART, EUR.USD CASH
  IDEALPRO, SPX OPT CBOE 20261120 (1014 contracts), SAP STK IBIS EUR:* every entry is one of the
  two forms; `TradingSession` parsed all of them. EUR.USD (both fields) and SPX `tradingHours`
  start with an empty entry (`;20261115:1715-20261116:1700;...`), so a parser must skip empty
  items. SPX `tradingHours` holds two sessions per date (`1915-0825` overnight, `0830-1600`);
  `timeZoneId` was `US/Eastern`, `US/Central` (SPX) and `MET` (SAP), not always IANA.
- **Not probed:** futures options, bonds, and products whose `timeZoneId` differs from the
  exchange's.

### Price magnifier units

*Live 2026-11-23 18:50-19:10 ET off-hours, paper TWS, server 223; contract_details,
option_chain, delayed-frozen market data, historical bars, calculate_option_price.*

`priceMagnifier` by product:

| Magnifier | Contracts |
| --- | --- |
| `100` | FUT ZC, ZS, ZW, ZL (CBOT), HE, LE (CME), KC, SB (NYBOT); FOP ZC; STK VOD, BARC, HSBA (LSE); OPT VOD (ICEEU); FUT and IND Z (ICEEU) |
| `1` | FUT ES, GC, CL, ZM, N225, HSI, FESX, FDAX, R; FOP ES; OPT AAPL, SPX, SAP, 9984; STK AAPL, 7203 (TSEJ), 700 (SEHK), SAP; CASH EUR.USD; IND SPX, N225; CFD AAPL |

No contract sent `0` or a negative value.

Units for the magnified contracts probed (ZC FUT 202703, ZC OPT OZC Jan 2027 450 C, VOD
STK LSE, VOD OPT ICEEU Dec 2026 100 C, Z FUT 202612):

| Value | Unit | ZC future / ZC option | VOD stock / VOD option |
| --- | --- | --- | --- |
| Market data bid, ask, last, close | sub-unit | `449` / `7.875` | `102.85` / `6.25` |
| Historical bar prices | sub-unit | `449` / `7.75` | `103` / error 200 with the details strike `1` |
| `option_chain` strikes | sub-unit | `360`, `365`, ... | `50`, `60`, ... |
| Strike TWS accepts in a request | sub-unit | `450` (`4.5` draws 200) | `120` (`1.2` draws 200) |
| Strike in contract details | currency | `4.5` | `1.2`, `1` |
| Option computation `optPrice` | currency | `0.07875` | `0.0525` |
| Option computation `undPrice` | currency | `4.4875` | `1.0293` |
| `calculateOptionPrice` underlying price | currency | `4.49` gives `0.0767`; `449` treats the option as deep in the money | not tried |
| `minTick` | currency for ZC (its quarter-cent tick is `0.0025`); for the VOD stock, pounds, inferred from its rule being in pounds (2026-12-01 run below) | `0.0025` / `0.00125` | `0.000001` / `0.0025` |

- Price × multiplier / magnifier gives the notional value: ZC `449` × `5000` / `100` =
  $22,450. Z on ICEEU quotes index points (`10524`) with magnifier `100` and multiplier `1000`,
  so its sub-unit is not a currency unit.
- The contract details return for the ZC option (conid 896736796, strike `4.5`) drew 200 from
  `historical_data`. The same contract with strike `450`, strike `0` (which the crate omits)
  or the contract id alone returned bars. A delayed market-data request accepted it with
  strike `4.5`.
- IB's documentation says the magnifier is not used for futures-option strikes from TWS 972.
  That holds only for the strike in contract details.
- **Not probed:** orders and executions for products other than VOD on LSE (see below), HKD and
  JPY products with a magnifier above 1 (none found), real-time market data (no CME or LSE
  subscription; values are delayed-frozen).

*Live 2026-11-30 12:44 UTC (Monday; LSE open), paper TWS, server 223; VOD on LSE in GBP
(conid 140148322): contract details, market rules, a delayed quote, a resting BUY 1 LMT 52.4, then
BUY 1 and SELL 1 at market.*

- `priceMagnifier` 100, `minTick` `1e-06`, market rules 1918 (six exchanges) and 3060, time zone
  `GB-Eire`. Rule 1918 bands run from `0` (`1e-06`) through `50` (`0.02`), `100` (`0.05`), `200`
  (`0.1`) and `500` (`0.2`).
- Delayed quote: bid 104.8, ask 104.9, last 105.175. The limit 52.4 was accepted and echoed as
  52.4 (`PreSubmitted`).
- BUY 1 at market: `Bought 1 @ 105.2` on `LSE`, status `Filled` with average price 105.2. The
  SELL filled `Sold 1 @ 105.15`, average 105.15, `Execution.time` `20261130 12:45:00 GB-Eire`.
- So order limit prices, execution prices and average fill prices were in the same units as the
  quote, about 105: the wire applied no magnifier, and these are the units the table above calls
  sub-unit. `minTick` is the smallest increment of the rule's table, not the tick at the current
  price.
- The unit of the rule's edges and increments is pounds; the 2026-12-01 run below settles it.
  This run could not: at about 105 both readings give 0.05 pence.
- **Not probed:** an LSE order with a price off the rule's grid (the 14:06 run below sent one); other
  LSE stocks.

*Live 2026-11-30 14:06-14:08 UTC (Monday; LSE open, US stocks pre-market), paper TWS, server 223; two
overlapping runs with raw captures: contract details, market rules, and delayed quotes for five LSE
instruments, VOD limit orders, and CSPX and VUSA market round trips.*

| Instrument    | Currency | `priceMagnifier` | Rule at the quote (band and increment in the currency) | Bid, ask |
| ------------- | -------- | ---------------- | -------------------- | ---------------- |
| VOD (LSE)     | GBP      | 100              | 1918, band 1: 0.0005 | 104.80, 104.90   |
| ISF (LSEETF)  | GBP      | 100              | 1919, band 10: 0.002 | 1047.6, 1048.2   |
| VUSA (LSEETF) | GBP      | 1                | 753, band 0: 0.0025  | 106.485, 106.505 |
| CSPX (LSEETF) | USD      | 1                | 983, band 25: 0.01   | 790.86, 790.97   |
| IWDA (LSEETF) | USD      | 1                | 983, band 25: 0.01   | 139.74, 139.77   |

- **Unit**: for a GBP stock with `priceMagnifier` 100 (VOD, ISF), quotes, limit prices, and fill
  prices were in pence. With magnifier 1, prices were in the contract currency: VUSA in pounds,
  CSPX and IWDA in dollars. This run read the rule's edges and increments as pence too; the
  [2026-12-01 run below](#price-magnifier-units) shows they are in pounds. Below 1000 pence the
  two readings of rule 1918 give the same grid, so VOD could not tell them apart.
- **Grid**: VOD bid 104.8 and ask 104.9 are multiples of 0.05 (rule 1918: band 1 GBP, 0.0005 GBP).
  ISF bid 1047.6 and ask 1048.2 are multiples of 0.2 (rule 1919: band 10 GBP, 0.002 GBP), as the
  pounds reading gives; the pence reading (band 500: 0.1) allows them too. No ISF order was sent. `minTick` is the smallest increment of the rule: `1e-06`
  for VOD and ISF, `0.0025` for VUSA, `0.0005` for CSPX and IWDA.
- **Cross-check**: the VOD ADR (NASDAQ, USD) quoted 13.62 / 13.65 and GBP.USD 1.30311. At an assumed
  10 ordinary shares per ADR, the ADR mid 13.635 USD is 104.6 pence per share. The LSE quote read
  104.8 / 104.9. Pounds would read 1.05.
- **Limit prices**: VOD BUY 1 LMT 1.05 drew `PreSubmitted` with limit 1.05 (+310 ms),
  `PendingCancel` twice (+389 and +472 ms), `Cancelled` (+479 ms), and 202 "Order Canceled -
  reason:Order limit price is too far from market (probably because of currency units misuse)". TWS
  read 1.05 as 1.05 pence and cancelled the order itself. BUY 1 LMT 52.4 drew `PreSubmitted` with
  52.4 echoed and stayed listed `PreSubmitted` at 4 s; the caller's cancel drew `Cancelled` and 202
  with an empty reason. BUY 1 LMT 52.43 drew 110 "The price does not conform to the minimum price
  variation for this contract." 2.3 ms after the place, with no other frame, and the cancel drew
  10147. 52.43 is off the 0.02 pence grid, which both readings give at 52 pence (band 0.5 GBP:
  0.0002 GBP, or band 50: 0.02).
- **Fills**: CSPX BUY 1 at market filled at 790.91 and SELL 1 at 790.68 (USD). VUSA filled at 106.57
  and 106.55 (GBP). `Execution.time` for the CSPX fills read `20261130 15:07:57 MET`. VOD,
  CSPX, and VUSA positions were 0 before and after.
- **Not probed:** an order on ISF or IWDA; a GBP common stock with magnifier 1; HKD and JPY products
  with a magnifier above 1 (none found).

*Live 2026-12-01 06:38-06:39 UTC (Tuesday; LSE closed), paper IB Gateway, server 226; DGE on LSE
in GBP (conid 3310674, `priceMagnifier` 100, rule 1918 on LSE), BUY 1 limit orders, each canceled after its reply.*

| Limit (pence) | Pounds reading: band, grid | Pence reading: band, grid | Reply |
| ------------- | -------------------------- | ------------------------- | ----- |
| 1800.0        | 10: 0.005, 0.5p            | 500: 0.2, 0.2p            | accepted |
| 1800.2        | off                        | on                        | 110 |
| 1800.5        | on                         | off                       | accepted |
| 1800.3        | off                        | off                       | 110 |
| 1999.5        | 10: 0.005, 0.5p, on        | off                       | accepted |
| 2000.4        | 20: 0.01, 1p, off          | on                        | 110 |
| 2000.5        | off                        | off                       | 110 |
| 2001.0        | on                         | on                        | accepted |

- TWS enforces rule 1918 read in pounds: multiply each band's edge and increment by
  `priceMagnifier` to get the pence grid. The grid steps from 0.5 to 1 pence at 2000 pence, the 20
  GBP edge; the pence reading has no edge there and would have accepted 1800.2 and 2000.4.
- That explains the Diageo ticks recorded in #1342, every one on a 0.5 pence grid at about 1930
  pence. Rule 1918's bands (GBP) are `0: 0.000001, 0.001: 0.000001, 0.002: 0.000001, 0.005:
  0.000002, 0.01: 0.000005, 0.02: 0.00001, 0.05: 0.00002, 0.1: 0.00005, 0.2: 0.0001, 0.5: 0.0002,
  1: 0.0005, 2: 0.001, 5: 0.002, 10: 0.005, 20: 0.01, 50: 0.02, 100: 0.05, 200: 0.1, 500: 0.2`.
  From 0.005 to 5 GBP each band is a band of the 0.5 to 500 range scaled by 1/100, so both
  readings give the same pence grid below 1000 pence (5 GBP: 0.002 GBP and 500 pence: 0.2 pence
  are both 0.2 pence). From 1000 pence (10 GBP: 0.005) they differ.
- An accepted order went `PreSubmitted`, then `Submitted`; a refused one drew 110 alone, within
  100 ms. 1999.5 and 2001 also drew 2161, saying IB will cap the limit at 1965.00; the open order
  still echoed the limit as sent (1999.5, 2001), so the grid check ran on the caller's price.
- **Not probed:** other LSE rules above 1000 pence by order (1919 on ISF and SHEL: next entry); a
  SELL; LSE open.

*Live 2026-12-01 08:10-08:20 UTC (Tuesday; LSE, CBOT, JSE, and TASE open), paper TWS, server 223;
BUY 1 DAY limit orders, 2.5 to 10 percent below the lowest recent price, each accepted order
canceled after its reply (`Cancelled` and 202). Extends the DGE run above to more rules and
venues, and to SMART; #1417, #1418.*

The two readings of a rule row: **currency** (band from `price / priceMagnifier`, tick is the
increment times `priceMagnifier`) and **wire unit** (band from the price as sent, tick as listed).
Rows as returned, in the contract currency:

| Rule | Contracts | Bands (low edge: increment) |
| ---- | --------- | --------------------------- |
| 1919 | SHEL, AZN, ISF | `0: 0.000001, 0.001: 0.000001, 0.002: 0.000001, 0.005: 0.000001, 0.01: 0.000002, 0.02: 0.000005, 0.05: 0.00001, 0.1: 0.00002, 0.2: 0.00005, 0.5: 0.0001, 1: 0.0002, 2: 0.0005, 5: 0.001, 10: 0.002, 20: 0.005, 50: 0.01, 100: 0.02, 200: 0.05, 500: 0.1` |
| 753 | VUSA (magnifier 1) | `0: 0.0025` |
| 151 | ZC | `0: 0.0025` |
| 205 | ZL | `0: 0.0001` |
| 182 | NPN (JSE) | `0: 0.01` |
| 1266 | TEVA (TASE) | `0: 0.001, 10: 0.01, 100: 0.1, 1000: 1` |

Limit prices sent (magnifier 100 unless noted; stocks on the listing exchange and on SMART, with
the same answer on both routes):

| Contract (rule) | Accepted | Refused with 110 |
| --------------- | -------- | ---------------- |
| VOD (1918) | 98, 99.98, 100, 100.05, 100.1 | 97.19, 97.23, 99.97, 100.02, 100.04 |
| DGE (1918) | 1723.5, 1724 | 1723.6, 1723.7 |
| SHEL (1919) | 3312 | 3312.05, 3312.1 |
| AZN (1919) | 12560 | 12558.65, 12559 |
| ISF on LSEETF (1919) | 1001 | 1000.75, 1000.9 |
| VUSA on LSEETF (753, magnifier 1) | 96 | 95.89625 |
| ZC March 2027 on CBOT (151) | 410 | 409.95125, 410.1 |
| ZL January 2027 on CBOT (205) | 53 | 52.83005, 52.831 |
| TEVA on TASE (1266) | 11690 | 11682, 11682.5 |
| NPN on JSE (182) | none | 57513.6, 57513.605 |

- **Reading**: of 69 orders that drew an accepted or 110 answer, the currency reading was right
  for 69 and the wire-unit reading for 53. The 16 misses are 14 refusals of a price on the
  wire-unit grid (DGE 1723.6, SHEL 3312.1, AZN 12559, and ISF 1000.9 on each route; ZC 395.6 and
  410.1; ZL 52.515 and 52.831; TEVA 11682; NPN 57513.6) and 2 acceptances off it (DGE 1723.5 on
  LSE and on SMART). This confirms the LSE result of the Gateway run above on TWS, and extends it
  to rules 1919, 151, 205, and 1266, and to SMART. Rule 753 has magnifier 1, so the readings
  coincide there.
- **VOD at 100 pence**: rule 1918 in pounds gives a 0.02 pence tick below 100 pence and 0.05
  pence from 100 pence. 99.98 was accepted and 99.97 refused; 100.02 and 100.04 were refused and
  100.05 and 100.1 accepted.
- **Futures**: rows are in dollars and the wire price is in cents. ZC accepted 410 and refused
  410.1 (tick 0.25 cents); ZL accepted 53 and refused 52.831 (tick 0.01 cents).
- **TASE**: rows are in shekels and the wire price is in agorot. 11690 (116.9 shekels, band 100:
  0.1 shekel) was accepted; 11682, on the wire-unit grid (band 1000: 1), was refused.
- **JSE**: both off-grid prices drew 110. The on-grid price 57514 drew 460 "No trading
  permissions.", so no JSE order was accepted. TWS checked the price grid before permissions.
  The JSE result rests on refusals alone.
- **Reply**: each of the 41 refusals logged only the 110, 2 to 200 ms after the place was sent. An
  accepted order drew `PreSubmitted` on LSE and LSEETF, `PreSubmitted` and in some runs
  `Submitted` on SMART, and `Submitted` on the CBOT second months. No 202 "too far from market"
  came.
- **Front-month futures**: ZC and ZL for December 2026 refused off-grid prices with 110 (ZC
  395.55125 and 395.6; ZL 52.515 and 52.51505) and refused the on-grid 396 and 53 with 201 "This
  order does not comply with our order handling rules for derivatives subject to IBKR
  near-expiration ...". The orders appeared in `completed_orders` as `Cancelled` with a "Rejected
  by System" status text.
- **Traded prices are finer than the order grid**: 5-minute `TRADES` bars of VOD carried
  prices on a 0.02 pence grid (104.64, 104.94) while the quote sat on 0.05 (bid 104.75, ask
  104.85), and 100.02 and 100.04 are on the bar grid. DGE bars had a 0.2 pence grid at about 1930
  pence against a 0.5 pence order grid (1723.6 is on the bar grid and was refused). A rule cannot
  be read back from bar prices. Why prints are finer than the order grid was not probed.
- **`minTick`**: `1e-06` for VOD, DGE, SHEL, AZN, and ISF on both routes, equal to the first
  increment as returned, as in #1418. SMART resolved the same rule as the listing exchange
  (1918 or 1919) for each stock.
- **Not probed:** a SELL; rules 3060 and 3061 (EUIBSI) by order; an accepted JSE order; an
  accepted order on the front-month futures; TASE bands other than 100.

### Option chain `futFopExchange`: required for futures, empty chain for stocks

*Live 2026-09-03, paper Gateway, server 220, `reqSecDefOptParams`; #792. Futures results below:
2026-11-15, server 226; #1513.*

| futFopExchange | contract_id | Result |
|---|---|---|
| `""` | 265598 (AAPL) | 39 chains across 20 exchanges |
| `SMART` / `CBOE` / `NASDAQOM` | 265598 | clean end, zero chains |
| any | 0 | 321 "Invalid contract id" |
| `""` | 756733 (SPY) | 39 chains |

- The field is TWS's `futFopExchange`. Stock underlyings must leave it unset; a named exchange
  returns an empty chain, silently.
- `contract_id` is required; "0 for underlying" was wrong. Re-run 2026-11-23 18:43 ET
  (off-hours), paper TWS, server 223, and 2026-12-03 02:37 ET, paper Gateway, server 226: AAPL
  with contract id 0 still drew `321 Error validating request.-'ao' : cause - Invalid contract
  id`. `option_chain` and `futures_option_chain`
  return `Error::Validation` for contract id 0 without sending
  (`OptionChainBuilder::check_request`).
- *Live 2026-11-15 weekend (Sunday 08:07–08:18 ET), paper Gateway, server 226:* ES FUT (conid
  515416632) with `"CME"` → 21 chains, one per trading class (ES, EW1–EW4, E1A, ...); with
  `""` or unset → 321 "Missing exchange for security type FUT". IB's `SecDefOptParamsRequest.proto`
  says the field "Can be set to the empty string" for all exchanges; for a futures
  underlying TWS rejects that. AAPL unset → 22 chains (39 on server 220 in the table above);
  with `"CBOE"` or `"SMART"` → no chains, as on server 220. `multiplier` arrives as integer text
  (`"100"` AAPL, `"50"` ES FOP); expirations are `YYYYMMDD`.
- **Not probed:** FOP underlyings other than ES on CME; index underlyings (`IND`, e.g. SPX) and
  continuous futures (`CONTFUT`) with the field unset or named; the stock-side count difference (22 here, 39 on server 220).

### `ContractDetails` field presence by security type

*Live 2026-11-15 weekend (Sunday 08:07-12:06 ET), paper Gateway, server 226; AAPL STK, ES FUT
(21 months) and Z FUT, AAPL OPT C250, C260 and C270 (125 frames), ES FOP, nine IND, BTC CRYPTO, 679 bond
frames.*

| Field | Present | Absent |
|---|---|---|
| `min_tick`, `price_magnifier` | all | |
| `under_con_id` | FUT, OPT, FOP | STK, IND, CRYPTO, BOND |
| `agg_group` | STK 1, OPT 2, BOND 7 | FUT, FOP, IND, CRYPTO |
| `contract_month` (`YYYYMM`) | FUT, OPT, FOP, BOND | STK, IND, CRYPTO |
| `real_expiration_date` (`YYYYMMDD`) | FUT, OPT, FOP | STK, IND, CRYPTO, BOND |
| `settlement_method` | FUT `Cash`; OPT, FOP `Physical Delivery` | STK, IND, CRYPTO, BOND |
| `stock_type` | STK `COMMON` | all others |
| `sec_id_list` | STK (`ISIN`), BOND (`ISIN`, on 588 also `CUSIP`) | FUT, OPT, FOP, IND, CRYPTO |
| `ev_multiplier`, `md_size_multiplier` | | all |

- `price_magnifier` is 1 except 100 for Z (IND and FUT on ICEEU). `agg_group` is never -1.
- `minAlgoSize` and the precision fields are in
  [their own entry](#event-contract-minalgosize-and-precision-fields).
- The contract's `multiplier` arrives as a double (`100.0` OPT, `50.0` ES FUT and FOP,
  `1000.0` Z FUT), absent on STK, IND, CRYPTO and BOND. No message in the 2026-11-15 to
  2026-11-17 captures carried a multiplier of `0`.
- **Not probed:** FUND, WAR, CFD, event contracts; more than one stock and more than one
  crypto contract.

### No contract details for a BAG

*Live 2026-11-23 Mon 18:43 ET (off-hours), paper TWS, server 223; re-run 2026-12-03 Thu 02:37 ET
(off-hours), paper Gateway, server 226.*

- `reqContractDetails` with `secType` `BAG` drew `321 Error validating request.-'y' : cause -
  'BAG' isn't supported for contract data request. Please enter a valid security type`, and no
  rows, for every shape tried: AAPL on `SMART` with one combo leg and with none (server 223);
  AAPL with no legs, an AAPL/MSFT stock combo on `SMART`, and an ES futures calendar on `CME`
  (legs 515416632 and 649180684) (server 226).
- `contract_details(..).fetch()` and `.subscribe()` return `Error::InvalidArgument` for a
  `SecurityType::Spread` contract without sending (`ContractDetailsBuilder::check_request`).
- **Not probed:** option combos and BAGs on non-US exchanges.

### Futures spreads are BAGs

*Live 2026-11-23 17:26 ET off-hours, paper TWS, server 223.*

- TWS answers a BAG's contract details with 321, see
  [No contract details for a BAG](#no-contract-details-for-a-bag). The combo placeholder con id
  alone (no `secType`) draws 200.
- IB lists no futures calendar as a contract of its own: `FUT` with local symbol `ESZ6-ESH7`
  draws 200, and none of the 134 CL rows on NYMEX has a spread local symbol. `matching_symbols`
  reports `BAG` among the ES index's derivative types. A calendar is a BAG of the two futures'
  con ids; see [orders](orders.md#combo-bag-orders).
- **Not probed:** other futures exchanges (ICE, EUREX), and products IB might list as
  exchange spreads.

### `f64::MAX` strike is read as unset in contract details

*Live 2026-11-23 Mon 18:43 ET (off-hours), paper TWS, server 223.*

- The Python client marks an unset strike with `UNSET_DOUBLE` (`sys.float_info.max`). This
  crate leaves a strike unset with `None`; `Some(f64::MAX)` is sent as given.
- `reqContractDetails` for AAPL `OPT` 20261127 calls on `SMART` returned the same 78 rows
  (strikes [110, 425]) with no strike sent and with `f64::MAX`. ES `FOP` 20261218 puts on `CME`,
  trading class `ES`, returned the same 359 rows (strikes [100, 12000]) either way.
- **Not probed:** `f64::MAX` on orders, market data, or other requests that carry a contract.

### `underSecType` is a security type code

*Live 2026-11-16 Mon 02:30 ET (US equities closed, CME Globex open), paper, server 223.*

- `reqContractDetails`: AAPL stock and SPX index send none (empty); the ES future sends `IND`;
  680 AAPL options for 202612 all send `STK`; 7582 ES futures options for 202612 all send `FUT`.
- Settles typing `ContractDetails::underlying_security_type` as an optional `SecurityType`.
- **Not probed:** bonds, warrants, CFDs, forex, and futures on other underlyings.

### `secType` is optional with a `conId`, required without one

*Live 2026-11-27 Fri 11:15–12:35 ET (US RTH, half day), paper, server 226; #1330, #1353.*

- `reqContractDetails` by `conId` alone (exchange and currency empty) for AAPL stock, the ESZ6
  future, a SPY option, SPX and EUR.USD, with `secType` `STK`, absent, or the contract's own type:
  each returned the one contract, with its real security type.
- `reqHeadTimestamp` by `conId` and exchange for the same five, with the same three `secType`
  values: the same timestamp for each. One EUR.USD call with `STK` returned a different one; the
  rerun matched.
- Without a `conId`, an absent `secType` is error 321 "Please enter a valid security type": AAPL
  (with `SMART`/`USD`, and with neither), ES on `CME`, SPX. A `localSymbol` alone is no
  different: ESZ6 (with and without `CME`), AAPL on `SMART`/`USD`, EUR.USD on `IDEALPRO`, and a
  symbol with a primary exchange are each 321.
- A security id needs no `secType`: AAPL's ISIN `US0378331005` on `SMART`/`USD` returned the
  stock, and with no exchange or currency 46 rows, all with their types. A CUSIP bond with no type
  was 200 (not found), not 321.
- With its type, a `localSymbol` needs nothing else that names the contract: ESZ6 (`FUT`, with
  and without `CME`) and ESH7 (`FUT`, `CME`) with no contract month; `SPY   270115C00580000`
  (`OPT`, with and without `SMART`) and `ESZ6 C7000` (`FOP`, `CME`) with no strike, right or
  expiry. Each resolved its contract. `ESZ6 C7000` with no exchange timed out at 40s (#1353).
- A symbol with no month or expiry is an open query: ES `FUT` on `CME` returned all 21 futures;
  SPY `OPT` on `SMART` timed out at 40s (#1353).
- None of the 622 contracts these requests returned lacked a `secType`.
- Settles that an unset `Contract::security_type` sends nothing: TWS resolves a `conId` without
  it and rejects a symbol lookup loudly, with no silent fallback to `STK`.
- `ContractBuilder::build` follows this: a type is required unless a contract id or security id
  identifies the contract, and a contract id or local symbol waives the month, strike, right and
  expiry (#1353).
- **Not probed:** orders, market data, scanners; a `conId` with a wrong type other than `STK`;
  a CUSIP that resolves; warrants, CFDs.

### Matching-symbols `derivativeSecTypes` are security type codes

*Live 2026-11-22 Sun 23:54 ET (markets closed), paper, server 226; #1261.*

- `reqMatchingSymbols` for 30 patterns (AAPL, SPX, ES, EUR, BTC, GOLD, SAP, DAX, ZN, CL, HSI,
  7203, and others): 1330 descriptions across STK, IND, BOND, FUND, CASH, CMDTY and CRYPTO.
  953 carry an empty list; the rest carry only `BAG`, `CFD`, `EC`, `FOP`, `FUT`, `IOPT`, `OPT` and
  `WAR`. No entry was an empty string.
- `IOPT` appeared on 93 descriptions (68 STK, 23 IND, 2 CASH); `EC` on 12, all IND, among them
  event-contract indices such as `KXBTCY` and `KXGOLDD`. #1261 models both as `SecurityType`
  variants.
- Settles typing `ContractDescription::derivative_security_types` as `Vec<SecurityType>`.
- **Not probed:** patterns outside this list; only one session; whether TWS accepts `IOPT` or `EC`
  as a request contract's `secType`.

### Option chain expirations are `YYYYMMDD` dates

*Live 2026-11-16 Mon 02:30 ET (US equities closed, CME Globex open), paper, server 223; #1253.*

- `reqSecDefOptParams` for AAPL (22 chains), SPX (9 chains) and ES futures options on `CME`
  (21 chains, one per trading class such as `EW1`, `E3B`): every `expirations` entry is an
  8-digit `YYYYMMDD` date, weeklies and dailies included.
- Settles typing `OptionChain::expirations` as dates. No contract month (`YYYYMM`) form appeared.
- **Not probed:** bond or warrant chains; other futures roots.

### Listing option contracts: `option_chain` against one `contract_details` query

*Live 2026-11-24 04:50-05:20 ET off-hours, paper TWS, server 223; `reqSecDefOptParams` and
`reqContractDetails` with no strike.*

| Underlying | `option_chain` | Contracts from `contract_details` |
| --- | --- | --- |
| AAPL (265598) | 22 chains, one per exchange (SMART, CBOE, ... IBUSOPT), each 24 expiries x 133 strikes | 3,546 on SMART (49 s), 3,546 on CBOE (62 s); 980 for 202612 (0.8 s); 156 for 20261127 (0.4 s) |
| SPX (416904, IND) | 9 chains: SPX, SPXW and SPXO each on SMART, CBOE and IBUSOPT; SPXW 38 x 843 | 33,502 on SMART (72 s); 23,248 for class SPXW (38 s); 13,156 for 202612 (20 s) |
| ESZ6 (515416632, CME) | 19 chains, one per trading class (ES, EW, EW1-EW4, E1A-E4C), 1 expiry each | `FOP` ES on CME: 25,847 over 13 underlying futures (66 s); 11,583 for 202612 over ESZ6 and ESH7 (4.9 s) |
| ZCH7 (748101140, CBOT) | 12 chains, strikes `360`, `365`, ... | `FOP` ZC 202612: 776 over ZCH7 and ZCZ7, strikes `3.6` to `5.85`, magnifier 100 |
| VOD (ICEEU) | not run | 2,140 options, 60 expiries (41 s) |

- `option_chain` answers in 2 ms to 1.2 s with expiry and strike lists. Their combinations
  far exceed the listed contracts: AAPL's 24 x 133 x 2 = 6,384 per exchange, against 3,546
  real ones. The chain also lists the expiry that ended the day before (20261123).
- A `contract_details` query with symbol, security type, exchange and currency and no strike
  returns every listed contract, each once, when the exchange is named. With an empty exchange,
  AAPL 20261127 came back 3,432 times for 156 contracts: once per listing exchange.
- The query contract's security type follows the underlying: `OPT` for a stock, ETF or index,
  `FOP` for a future, with the future's exchange.
- A futures-option query returns options on several futures. Neither a date nor a month
  narrows it to one: ZC 20261224 returned 266 `OZC` options on ZCH7 and 204 `OCD` options on
  ZCZ7. Select one future's options by `underConId`.
- Expiry narrows to one date or one month. For `OPT` the month is the expiry month (SPX
  202612: 20261201 to 20261231). For `FOP` it is the option's contract month: `OZC` January
  2027 options expire 20261224, `202701` with class `OZC` returned 266, and `202612` with class
  `OZC` drew 200.
- Without an expiry a reply takes 40 to 75 s, and the rows can all come at the end: AAPL on
  CBOE sent its first row at 61 s of 62, SPX on SMART at 49 s of 72 (AAPL on SMART at 2.7 s
  of 49).
- Right narrows: AAPL calls only returned 1,773 of 3,546. A strike narrows to that strike, and
  one not listed draws 200 (AAPL 20261127 267.5).
- Strikes in contract details are in currency units, and in `option_chain` they are in the
  sub-unit for a magnified product (ZC `3.6` against `360`, `priceMagnifier` 100).
- Every row carries the underlying's contract id in `underConId` for stock and index options
  (2026-12-03, server 226: AAPL 202612, 1,226 rows, all 265598; SPX 202701, 4,882 rows, all
  416904). For futures options it names the row's own future: ES 202612 split 10,366 on ESZ6
  (515416632) and 4,454 on ESH7 (649180684). `contract_details` on the ES continuous future
  returns ESZ6's id, so filtering by it keeps the front future's options.
- `FOP` with an empty exchange draws no error: ES 202612 returned 14,998 rows against 14,820
  on CME, where the same CME query returned 11,583 on 2026-11-24.
- **Not probed:** pacing of many back-to-back per-strike requests, queries during market
  hours, and chains of more than one currency.

### Market rule ids align with valid exchanges

*Live 2026-11-25 19:13-19:16 UTC (US RTH; TSE, SEHK and LSE closed), paper TWS, server 223;
`contract_details`, `market_rule` and orders. First seen 2026-11-10 on paper Gateway, server
226; #1198. Re-probed 2026-12-01 (US closed), paper Gateway, server 226; #1418.*

- `contract_details` for STK (AAPL SMART and any exchange, SAP@IBIS, 7203@TSEJ), FUT (ES,
  GC), OPT (SPY 20261120), FOP (ES 202612), CASH, CRYPTO, IND, CFD, CMDTY and FUND on
  2026-11-10: 5,834 rows, 16,598 `marketRuleIds` tokens. Every token is a plain integer: no
  whitespace, no empty entries.
- In every row the id count equals the `validExchanges` count: id *i* is the rule for exchange
  *i*, as IB's `ContractDetails` doc says. The 2026-11-25 run matched in all 1,084 rows of the
  contracts below. Usually all ids are equal (AAPL: 4563 ×27); some contracts mix them (SAP@IBIS:
  1874, 1943, 3055; 7203: 3407 on SMART and JPNNEXT, 1460 on TSEJ; LSE stocks: 1918, with 3060 on
  EUIBSI).
- TWS checks an order's price against the rule of the exchange the order is sent to, and SMART
  has its own rule. 7203 BUY 100 LMT 2000.1 on SMART was accepted (`PreSubmitted`, with a 399
  "will not be placed at the exchange until 2026-11-26 09:00:00 Japan"); the same order on TSEJ
  drew 110 "The price does not conform to the minimum price variation for this contract." Rule
  3407 has a 0.1 increment below 10,000 JPY; rule 1460 has 0.5 above 1,000.
- `minTick` equals the increment of the first band of the contract's rules in every row: AAPL
  0.01, CTXR 0.0001, 7203 0.1, DGE and VOD 0.000001 (pounds), 700 and 5 0.001, ES 0.25, ZC 0.0025, CL
  0.01, NG 0.001, GC 0.1, and 718 ES options 0.05. It is not the increment at the contract's
  price.
- When a contract's rules have different first bands, `minTick` is the first band of the rule
  for the row's `contract.exchange`, the exchange the request named. Live 2026-12-01
  02:15 ET (US closed), paper IB Gateway, server 226, the same conid queried on each exchange:

  | Contract | Rules (first band) | Query exchange: `minTick` |
  | --- | --- | --- |
  | SNDL 2026-12-18 2 C (conid 935148169) | 32 (0.01) on SMART, NASDAQOM, NASDAQBX, IBUSOPT; 110 (0.05) on the other 18 | SMART, NASDAQOM, NASDAQBX: 0.01; CBOE, AMEX, ISE: 0.05 |
  | WOLF stock (conid 817815740) | 557 (0.0001) on 26 venues including SMART; 26 (0.01) on TXSE | SMART, NASDAQ, ARCA: 0.0001; TXSE: 0.01 |

  - Not the majority venue's rule: SNDL with SMART reports 0.01 though 18 of its 22 venues use
    rule 110. A scan of about 50 contracts found differing first bands only on low-priced US
    stocks (WOLF: TXSE) and on low-priced option classes (SNDL, BKKT, OCGN, CTXR, ACB: rule 110),
    and in each SMART carried the finer rule. Stocks elsewhere, CFDs, crypto, forex and liquid
    option classes had equal first bands (DGE, VOD, SHEL: 0.000001; SAP, BMW: 0.0001; 7203: 0.1
    in both 1460 and 3407).

| Rule                | Contracts                             | Bands (low edge: increment)              |
| ------------------- | ------------------------------------- | ---------------------------------------- |
| 4563                | AAPL                                  | 0: 0.01                                  |
| 557                 | CTXR (US stock below 1 USD)           | 0: 0.0001, 1: 0.01                       |
| 67, 151, 32, 98, 65 | ES, ZC, CL, NG, GC futures            | one band: 0.25, 0.0025, 0.01, 0.001, 0.1 |
| 235                 | ES options (FOP, 718 rows for 202612) | 0: 0.05, 5: 0.1, 20: 0.25, 100: 0.5      |

- **Not probed:** bonds, warrants, structured products; contracts with no market rule; an order
  on JPNNEXT; a contract whose SMART rule is coarser than another venue's (none found); futures
  and futures options listed on more than one exchange; `minTick` on rows from a request with an
  empty exchange.

### Event-contract, `minAlgoSize` and precision fields

*Live 2026-11-15 Sun 23:52 ET (off-hours), paper, server 226; raw capture of `ContractData`; #1251.*

| Contract | `eventContract1` / `Description1` / `Description2` | `minAlgoSize` | `lastPricePrecision` / `lastSizePrecision` |
|---|---|---|---|
| AAPL STK | absent | `"0"` | `"0.000001"` / `"0.000001"` |
| ES FUT (front month) | absent | `"0"` | absent |
| EUR.USD CASH | absent | `"0"` | absent |
| BTC CRYPTO (PAXOS) | absent | `"0"` | absent |
| FF OPT on FORECASTX (62 rows) | `"US Fed Funds Target Rate"` / `"FF Jan28'27 3.125"` / `"Will the US Fed Funds Target Rate be set above 3.125% at the FOMC meeting ending January 27, 2027?"` | `"0"` | absent |

- The event-contract strings are present and meaningful only on event contracts.
- `minAlgoSize` was `"0"` on every row, including AAPL, which takes algo orders, so no
  contract probed carried a usable value.
- The precision fields are steps (`0.000001`), not digit counts, and only AAPL sent them.
  `TickReqParams` matched ([market data](market-data.md#tickreqparams-precision-fields)).
- `ContractDetails` decodes all three as `Option<f64>` (#1443).
- **Not probed:** equity and index options, bonds, funds, non-US stocks; a contract with a non-zero
  `minAlgoSize`; what the AAPL step governs (sub-penny prices and fractional shares are both
  smaller than its `minTick` 0.01 and `minSize` 0.0001).

### An empty currency lets TWS resolve it

*Live 2026-11-24 off-hours, paper TWS, server 223.*

`contract_details` with the currency empty, then set:

| Contract | Empty | `USD` | Native |
| --- | --- | --- | --- |
| FUT HSI HKFE 202612 | 1 row, HKD | 200 | HKD: 1 row |
| FUT `localSymbol` HSIZ6 HKFE | 1 row, HKD | 200 | not run |
| FUT ES CME 202612 | 1 row, USD | 1 row | = USD |
| CONTFUT HSI HKFE / ES CME | 1 row, HKD / USD | 200 / 1 row | HKD: 1 row |
| FOP HSI HKFE 202612 C | 127 rows, HKD | 200 | HKD: 127 rows |
| FOP ES CME 20261218 6500 C | 2 rows (ES, EW3), USD | 2 rows | = USD |
| OPT AAPL SMART 20261218 250 C | 1 row, USD | 1 row | = USD |
| IND HSI HKFE / DAX EUREX | 1 row, HKD / EUR | 200 | not run |
| IND SPX CBOE | 1 row, USD | 1 row | = USD |
| STK 700 SEHK | 1 row, HKD | 200 | HKD: 1 row |
| STK BP, TM SMART | 1 row, USD | 1 row | = USD |
| STK AAPL SMART | 3 rows: USD, CHF (EBS), CAD (TSE) | 1 row | = USD |
| STK SAP, BHP SMART | 4 rows each, one per currency | 1 row | - |
| STK SHEL, VOD, RY SMART | 2-3 rows, one per currency | 1 row | - |
| CASH EUR IDEALPRO | 27 rows, one per quote currency | 1 row | - |

- Market data snapshot with an empty currency: HSI future streams (HKD); AAPL, SAP and EUR
  CASH fail with 200 "The contract description specified for AAPL is ambiguous; you must
  specify the currency". What-if orders behave the same: HSI future accepted, AAPL, SAP and
  EUR CASH ambiguous (200), HSI future in USD 200.
- A contract id resolves whatever the currency: the HSI future's id with `USD` returns the HKD
  contract.
- `Contract::futures("HSI").on_exchange("HKFE")` and `Contract::stock("700").on_exchange("SEHK")`
  keep the builders' USD and draw 200; adding `in_currency("HKD")` resolves them.
- `Currency::default()` stays `USD`. #1292 made it empty and was reverted: an empty default
  breaks the common literal, a US stock on `SMART`, at runtime where the compiler can't flag it,
  to fix non-USD single-listing contracts that the caller can fix by setting the currency.
- **Not probed:** RTH, bonds, warrants, combos (BAG), `Contract::news`, and placing a real order.

### Index exchanges that resolve

*Live 2026-11-15 Sun 08:07 and 08:15 ET (off-hours), 2026-11-16 Mon 18:04 ET (off-hours) and
2026-11-29 Sun 09:11-09:21 ET (weekend), paper Gateway, server 226; IND requests.*

- Resolve, one row each: SPX/CBOE, DAX/EUREX (EUR), NDX/NASDAQ, RUT/RUSSELL, VIX/CBOE,
  DJX/CBOE, INDU/CME, Z/ICEEU (GBP), ESTX50/EUREX (EUR). Currency USD unless shown.
- Draw 200 "No security definition has been found for the request": NDX/CBOE, DJI/CBOE,
  RUT/CBOE, FTSE/LSE (GBP), VIX/SMART (USD), DJI/CME, FTSE/ICEEU (GBP), and NDX, RUT, VIX, DJI,
  FTSE with exchange and currency both empty.
- With the exchange set and the currency empty, SPX/CBOE, VIX/CBOE, NDX/NASDAQ, DAX/EUREX,
  ESTX50/EUREX and N225/OSE.JPN each resolved to one row in the index's own currency (USD, EUR,
  JPY). DAX/EUREX with USD drew 200.
- SPX also resolved with exchange and currency both empty; the five symbols above did not.
- 2026-11-29, the same six pairs, currency empty against the index's own currency:
  `contract_details` repeated the result above; `historical_data` (5 D of 1-hour TRADES bars,
  regular hours) returned the same bar counts, first bars and last closes; `historical_ticks`
  (10 TRADES ticks ending now) the same first tick; `market_data` with `DelayedFrozen` returned
  delayed ticks for both forms; `head_timestamp` (TRADES, regular hours) the same timestamp,
  except N225 once (empty 2005-06-30 00:00 UTC, own 2005-06-29 23:00 UTC; four later requests,
  two of each form, all gave 23:00). SPX with EUR and DAX with USD drew 200 on each of these
  requests and on `realtime_bars`.
- `market_data` also drew 354 ("Requested market data is not subscribed ...") on some repeat
  subscriptions to the same index, with either form. Sent empty then own, the own form drew 354
  for all six; sent own, empty, own, empty, each index drew 354 once, four times on the empty
  form and twice on the own form, never on the first subscription. The 354 most likely follows
  the repeat, not the currency.
- `realtime_bars` (TRADES) returned no bars for either form: 420 (`Invalid Real-time Query:No
  market data permissions for <exchange> IND`) on the first request for each index in a run,
  then 354 (420 once, DAX with EUR), with either form. Since the wrong currency drew 200
  instead, the empty-currency contract most likely got past contract resolution there.
- Before 6.0, `Contract::index` filled in SPX/CBOE, NDX/CBOE, DJI/CBOE, RUT/CBOE, DAX/EUREX,
  FTSE/LSE and SMART for any other symbol: of the probed outputs, only SPX and DAX resolved.
  `Contract::index` now requires the exchange and leaves the currency unset.
- **Not probed:** real-time bars and live (non-delayed) market data with a data permission
  (the paper account has none for these indices); `WhatToShow` values other than TRADES;
  extended hours; a run during market hours; a wrong currency for indices other than SPX and
  DAX; IND on SMART for symbols other than VIX; indices outside this list.

### Local symbols of HKFE, OSE and KSE options

*Live 2026-11-24 21:47-21:51 UTC (HKFE, OSE and KSE closed) and 2026-11-25 06:21 UTC (SEHK
options), paper TWS, server 223; contract details of every listed contract.*

| Query                   | Rows  | `localSymbol`                                            | `tradingClass` |
| ----------------------- | ----- | -------------------------------------------------------- | -------------- |
| OPT HSI HKFE            | 2,572 | `HSI25600L6`, `HSI25600X6`, `HSI19200L6W04`              | `HSI`          |
| OPT MHI HKFE            | 866   | `MHI12800L6`, `MHI12800X6`                               | `MHI`          |
| FOP HSI HKFE            | 1,942 | `PHS25600L6`, `PHS25600X6`                               | `PHS`          |
| OPT N225 OSE.JPN 202612 | 706   | `131126218` (16250 P), `141127718` (17750 C)             | `225`          |
| OPT K200 KSE 202612     | 1,134 | `K200270L6.KS`, `K200992L6.KS` (992.5 C), `K200220X6.KS` | `01`           |
| OPT 700 SEHK 202612 C   | 139   | `TCH DEC26 640 C`                                        | `TCH`          |

- HKFE and KSE: the trading class on HKFE or the symbol on KSE (`K200`; its trading class is
  `01`), strike, one letter for month and right, last digit of the expiry year, then `.KS` on KSE.
  Calls take `A` (January) to `L` (December), puts `M` to `X`. All 5,380 HKFE rows matched the contract's own strike, right and expiry month and year.
  KSE drops a strike's decimals: `K200992L6.KS` is the 992.5 call.
- The year is one digit: `HSI19200L6` expires in 2026 and `HSI19200L0` in 2030, so the symbol
  alone does not give the decade.
- The one HSI weekly series listed, expiring 2026-12-04, carried `W04` after the year
  (`HSI19200L6W04`). Whether the digits are the expiry day or a week number is not settled by a
  single series.
- FOP HSI (class `PHS`) is an option on the HSI future: `underSymbol` `HSIZ6`, expiring
  2026-12-18, where OPT HSI (class `HSI`) is on the index and expires 2026-12-30. FOP MHI and OPT
  700 on HKFE drew 200.
- OSE.JPN local symbols are 9-digit exchange codes. Seen: the second digit is `3` or `8` for
  puts and `4` or `9` for calls; the last two are `18` (also on the N225 future, `161120018`;
  the N225 mini future ends in `19`). The middle digits change with the strike range. Read the
  strike, right and expiry from the contract fields; the code does not spell them.
- SEHK stock options list under the stock's symbol on `SEHK` (OPT 700 on HKFE drew 200), with a
  short class (`TCH` for 700), a spelled-out local symbol `TCH DEC26 640 C` and multiplier 100.
- **Not probed:** KSE weekly options, OSE weekly options and other OSE products.

### Board lots: `min_size` and `size_increment`

*Live 2026-11-24 21:47-22:23 UTC (TSE, SEHK and LSE closed), paper TWS, server 223.*

| Contract                                                | `minSize` | `sizeIncrement` | `suggestedSizeIncrement` |
| ------------------------------------------------------- | --------- | --------------- | ------------------------ |
| 7203 TSEJ (Toyota)                                      | 100       | 100             | 100                      |
| 700 SEHK (Tencent)                                      | 100       | 100             | 100                      |
| 5 SEHK (HSBC)                                           | 400       | 400             | 400                      |
| VOD LSE                                                 | 0.0001    | 0.0001          | 1                        |
| HSI, N225, N225M, K200 futures; HSI, K200, N225 options | 1         | 1               | 1                        |

- The board lot is `minSize`, and `sizeIncrement` equals it on TSE and SEHK. It differs per
  stock on SEHK (100 for 700, 400 for 5).
- An order below it is rejected before TWS creates it: 700 BUY 50, 7203 BUY 50 and 5 BUY 100 drew
  388 "Order size 50 is smaller than the minimum required size of 100." (400 for 5).
- A size above the lot but not a multiple of it is discarded with 461: 700 BUY 150 and 7203
  (SMART) BUY 150 drew "Order size 150 is not correct; it should be a multiple of 100".
- **Not probed:** SEHK and TSE odd-lot order types; a modify to an odd size.

### Tick-size bands of TSE, SEHK and LSE stocks

*Live 2026-11-24 21:47 and 22:03-22:10 UTC (all three closed), paper TWS, server 223;
`market_rule`, orders and what-if orders. LSE units and bars: 2026-11-25 19:16 UTC (LSE closed),
historical ticks and bars.*

| Contract (exchanges)                                           | Rule             | Bands (low edge: increment)                                                 |
| -------------------------------------------------------------- | ---------------- | --------------------------------------------------------------------------- |
| 7203 (TSEJ)                                                    | 1460             | 0: 0.1, 1,000: 0.5, 3,000: 1, 10,000: 5, 30,000: 10, ... 30,000,000: 10,000 |
| 7203 (SMART, JPNNEXT)                                          | 3407             | 0: 0.1, 10,000: 0.5, 30,000: 1, 100,000: 5, 300,000: 10, 1,000,000: 100     |
| 700, 5 (SEHK)                                                  | 1910, 1852       | 0: 0.001, 0.25: 0.005, 10: 0.01, 20: 0.02, 50: 0.05, 100: 0.1, ... 5,000: 5 |
| VOD (LSE and 5 others; EUIBSI 3060)                            | 1918             | in GBP, not pence: 0: 0.000001, ... 1: 0.0005, 2: 0.001, ... 500: 0.2       |
| HSI future and options; N225 future; N225M future; K200 future | 68, 197, 380, 11 | one band: 1, 10, 5, 0.05                                                    |

- `minTick` is the first band's increment (7203: 0.1, SEHK: 0.001); see
  [market rule ids](#market-rule-ids-align-with-valid-exchanges). One stock can carry different
  rules per venue: 7203's TSEJ rule moves to 0.5 at 1,000 JPY, its SMART rule at 10,000.
- Off-tick prices drew 110 "The price does not conform to the minimum price variation": 700 LMT
  320.01 (HKD band 0.2 above 200), 7203 TSEJ LMT 2000.1 (band 0.5 above 1,000).
- LSE stocks are quoted and ordered in pence (`priceMagnifier` 100, currency `GBP`; IB sends no
  `GBX`), while their rule's bands are in pounds; scale them as
  [price magnifier units](#price-magnifier-units) says (settled by DGE orders on 2026-12-01).
- Diageo (DGE, rule 1918) prices first showed it. On 2026-11-25 (LSE closed, historical data),
  9,066 historical bid/ask ticks on LSE, from nine 1,000-tick windows over the session, quoted 18,132 prices in [1921, 1946.5] pence. Every one sits
  on a 0.5 pence grid, which is rule 1918 read in pounds (GBP 19.21 is in the 10: 0.005 band).
  Read in pence, the rule gives 0.2 pence (the 500: 0.2 band), and 9,453 half-pence prices such as
  1921.5 are off that grid.
- VOD cannot tell the readings apart: at about 100 pence both give 0.05 pence (bands 1: 0.0005 and
  100: 0.05). A what-if VOD BUY 100 LMT 100 cost commission 3.5 (stamp duty on GBP 100 plus the
  GBP 3 minimum); LMT 1.0 cost 3.005 (GBP 1). LMT 100.05 was accepted and LMT 100.01 and 100.001
  drew 110.
- Historical bars are not book prices: half of DGE's 1-minute bar prices that day were off the
  0.5 pence grid (TRADES 1,012 of 2,040 open, high, low and close values, BID 1,082, ASK 1,027;
  for example BID 1941.4).
- **Not probed:** an LSE order or fill (what-if only); real-time quotes (no TSE permission: 162
  "No market data permissions for TSEJ STK").

### Local symbols of TSE, KRX and EUREX contracts

*Live 2026-11-25 19:15-19:23 UTC (TSE, KRX and EUREX closed), paper TWS, server 223;
`contract_details` and `matching_symbols`.*

| Contract                           | Query                 | `localSymbol`     | Notes                                       |
| ---------------------------------- | --------------------- | ----------------- | ------------------------------------------- |
| Toyota 7203                        | STK on TSEJ or SMART  | `7203.T`          | primary `TSEJ`                              |
| Toyota 7203                        | STK on JPNNEXT        | `7203`            | same conid 13905804                         |
| Samsung Electronics 005930 (KOSPI) | by conid              | `005930.KS`       | primary `KRX`, exchange `SMART`             |
| Ecopro BM 247540 (KOSDAQ)          | by conid              | `247540.KQ`       | primary `KRX`                               |
| DAX future, December 2026          | FUT `DAX` on EUREX    | `FDAX 20261218 M` | class `FDAX`; the mini is `FDXM 20261218 M` |
| Euro Stoxx 50 index                | IND `ESTX50` on EUREX | `SX5E`            | IND `SX5E` draws 200                        |

- A TSE stock's local symbol depends on the exchange in the query: `7203.T` on TSEJ and SMART,
  `7203` on JPNNEXT.
- Korean stocks list under primary exchange `KRX`, with `.KS` for KOSPI and `.KQ` for KOSDAQ
  (also `005935.KS`, `068270.KS`, `068760.KQ`, `086520.KQ`). A query on `KSE` with the stock code
  and `KRW` draws 200: `KSE` lists the derivatives.
- EUREX futures local symbols are the trading class, the last trading day and `M`. A query by
  trading class `FDAX` and contract month 202612 resolves with symbol `FDAX` or `DAX`; with no
  symbol it draws 321 "The symbol or the local-symbol or the security id must be entered".
- IB's symbol for the Euro Stoxx 50 index is `ESTX50`; its local symbol is `SX5E`.
- **Not probed:** other EUREX products; Korean preferred shares beyond `005935`.

### KSE contracts report the `Japan` time zone

*Live 2026-11-24 21:47 and 22:08 UTC, paper TWS, server 223.*

- `contract_details` for the K200 future and K200 options on KSE: `timeZoneId` `Japan`, trading
  hours `20261124:1800-20261125:0600;20261125:0845-20261125:1545`. Korea and Japan share UTC+9, so
  the hours are right in either zone, but a caller mapping `timeZoneId` to a market calendar gets
  Japan's.
- A historical K200 request echoed its window in `+09:00`.
- **Not probed:** KSE stocks (005930 on KSE drew 200).

### Multiplier is fractional; MBT and MET use `0.1`

*Live 2026-12-02 09:54 ET (US RTH), paper Gateway, server 226; #1453.*

- Contract details for MBT and MET (`CME` futures, 10 months each) returned `multiplier` `0.1`
  on every month, and so did all 5,516 MBT futures options (checked over every row). ES (21) and
  ES options (23) `50`; AAPL options (5) `100`; ZN (3) and CL (134) `1000`; AAPL stock empty.
- The request side compares the value numerically: an MBT query sent with `0.1` or `.1`
  resolved all 10 months, and one sent with `1` drew 200 "No security definition has been
  found". A `u32` multiplier can't express a contract that exists.
- **Not probed:** other fractional multipliers (`0.01`, `2.5`).

### Contract-details date fields

*Live 2026-12-02 09:54 and 10:02 ET (US RTH), paper Gateway, server 226; #1453. MBT, MET, ES, ZN
and CL futures; MBT and ES futures options; AAPL options and stock; 5,723 rows, each checked.*

- `contract_month` was `YYYYMM` and `real_expiration_date` `YYYYMMDD` on every derivative row, and
  both were empty on the stock. `last_trade_time` was a bare `HH:MM:SS` or empty (`10:00:00` and
  `11:00:00` MBT, `08:30:00` ES, `16:15:00` AAPL weeklies, empty on the AAPL December monthly).
  Which zone that time is in: [last trade time](#last-trade-time-and-the-expiry-session).
  `issue_date`, `next_option_date`, `next_option_type` and `maturity` were empty on every row.
- **`contract_month` is not always the expiry's month.** On all 134 CL rows it differed from
  the month of `real_expiration_date`: `CLF7` sent `contract_month` `202701` with
  `real_expiration_date` `20261221`, and `CLG7` `202702` with `20270120`. On every other row the
  two agreed.
- ES end-of-month and weekly options (`EW3Z6`, `EWZ6`) under a `202612` contract month have
  `underlying_symbol` `ESH7`, so the underlying future is a later month than the option.
- **Not probed:** `issue_date`, `next_option_date` and `maturity` with a value. They are
  bond-only, and the paper account's bonds come back permission-stripped
  ([Bond contract details](#bond-contract-details-on-a-paper-account)). A CUSIP query built by
  hand, without `bond_cusip`, drew 200 this time.

### Option calculations report `tick_attribute` 0

*Live 2026-12-02 09:54 ET (US RTH), paper Gateway, server 226; #1453.*

- `calculate_option_price` (AAPL 20261218 C250, volatility 0.3, underlying 280) and
  `calculate_implied_volatility` (price 35, underlying 280) each returned `tick_type`
  `CustOptionComputation` with `tick_attribute` `0` (return based).
- Together with the delayed option computations in
  [market data](market-data.md), every frame seen so far carried 0. Value 1 (price based) has
  not been observed.
- **Not probed:** real-time option computations (no option data permission); index and
  futures options.

### Strike on non-option contracts

*Live 2026-11-15 weekend and 2026-11-16 RTH and off-hours, paper Gateway, server 226; 65
capture files; #1486.*

- Counted over every decoded object carrying `sec_type`. `strike: 0.0` present / no `strike`:
  STK 279 / 181, FUT 100 / 53, BOND 694 / 43. OPT: 127 non-zero, 33 absent, none zero.
- Every object without a `strike` was in `SymbolSamples` or `MktDepthExchanges`. In
  `ContractData`, `BondContractData`, `OpenOrder`, `CompletedOrder`, `ExecutionData`,
  `Position`, `PositionMulti`, `PortfolioValue` and `ScannerData`, `strike` was always present:
  `0.0` on STK, FUT, BOND, IND, CRYPTO and BAG, non-zero on OPT and FOP. IND, CRYPTO, BAG and
  FOP were seen in that pass but not counted.
- Settles decoding both an absent strike and `0.0` as `Contract::strike` `None`: TWS sends `0.0`
  where a contract has no strike, so the value does not distinguish between the two.
- **Not probed:** whether TWS ever sends strike 0 as a real value (a zero-strike warrant or
  structured product; the 19 WAR and 6 IOPT objects captured had no `strike` key).

### An explicit `strike` 0.0 matches no contract

*Live 2026-11-15 weekend (Sunday 11:11 ET), paper Gateway, server 226; a scratch build of the
crate that sends `Contract::strike` when it is 0.0; #1486.*

- `contract_details` for AAPL OPT C 20261218 on SMART with `strike` left off (what
  `strike: None` sends): 102 rows, strikes 5 to 600, none 0.
- The same with `strike` 0.0 sent as a present field (what `strike: Some(0.0)` sends): 200 "No
  security definition has been found for the request".
- TWS most likely reads 0.0 as a strike of zero, not as "any strike": the query that listed
  every strike of the expiry is the one with no `strike` field.
- The crate never sends it: the encoder omits a strike of `0.0` as it omits `None`.
- **Not probed:** other security types (FOP, WAR, IOPT), other requests than
  `contract_details`, and `strike` 0.0 sent beside a contract id.
