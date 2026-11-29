# Blocked issues

Work that can't move until something outside the code changes: a capture from a gateway in a
particular configuration, or account setup on the paper account. Each entry says what unblocks it.
When that happens, open a GitHub issue from the entry (or do the work directly) and delete the
entry here.

Moved from GitHub issues labeled `blocked` on 2026-10-04. The original issue numbers are kept so
links from commits, PRs and code comments still lead somewhere.

- [HistoricalDataEnd timestamp renderings](#historicaldataend-timestamp-renderings-904) (#904): needs a raw capture of a new rendering
- [Preset attached orders: child lifecycle](#preset-attached-orders-child-lifecycle-905) (#905): needs order presets defined on the paper account
- [State machines: open assumptions](#state-machines-open-assumptions): needs live runs of the probes below

## HistoricalDataEnd timestamp renderings (#904)

**Unblocked by:** a raw capture (`IBAPI_RAW_CAPTURE_DIR`) of a `HistoricalDataEnd` timestamp in a
shape below, with the gateway version and API date/time setting that produced it.

`parse_historical_data_end_timestamp` (`src/market_data/historical/common/decoders.rs`) accepts exactly the shapes captured on a 213+ gateway. #808 first proposed six; review narrowed it to two, because a zone-less wall clock resolved in a guessed zone is a silently wrong instant, while an unknown shape is a loud decode error that a capture can fix.

### Verified (accepted)

| Rendering | Source | Resolution |
| --- | --- | --- |
| `20260101 09:30:00 US/Eastern` | default "instrument timezone" setting; fixtures since 2.x | wall clock in the named zone; the zone is everything after the time (`China Standard Time` works) |
| `20260910-04:33:56` | IB Gateway 10.50, "Send instrument-specific attributes ... in: UTC format", raw capture in #808 | UTC |

### Candidates (rejected today: parse error)

Promote one only with a capture (`IBAPI_RAW_CAPTURE_DIR`), recording the gateway version and the API date/time setting that produced it.

| Rendering | Why it was proposed | What it would need |
| --- | --- | --- |
| `20260101 09:30:00` (zone-less) | ib_insync `parseIBDatetime` tolerates it; pre-10.17 TWS | capture, and which zone it means (instrument? gateway host? UTC?). Most likely to be wrong if assumed UTC |
| `20260101  09:30:00 ...` (two spaces) | ib_insync e286b0b; old text `historicalDataEnd` | capture on protobuf transport; if seen, collapse whitespace rather than special-case |
| `2026-01-01 09:30:00[.0]` | news `try_parse_time_as_utc` parses this on `NewsArticle`; ib_async#230 | capture; if seen, share the parser with `src/news/common/decoders.rs` |
| `2026-01-01 09:30:00 UTC` | dashed date + zone | capture |

### Consolidation, when triggered

- If a dashed-date shape is verified, fold `news::common::decoders::try_parse_time_as_utc` and this parser into one helper under `common::timezone` (review item 6 on #808).
- `parse_schedule_date_time` shares `DASHED_DATE_TIME` with the UTC rendering; keep that single constant if the format list grows.
- `YYYYMMDD HH:MM:SS <zone>` splitter (from #859): `parse_connection_time` (`src/connection/common.rs`, soft on an unknown zone) and `parse_historical_data_end_timestamp` (hard on every failure) both split with `splitn(3, ' ')`. Error policies differ, so a shared helper could only return the parts (date, time, zone text). Land it when a third parser of this rendering appears.

## Preset attached orders: child lifecycle (#905)

**Unblocked by:** stock order presets with an attached stop-loss and profit-taker defined for the
paper user (see "Unblock first").

Follow-up to #842 (shipped in #849). The encoding shipped, but the paper account had no order presets, so every attach ended in 10355 with the parent discarded, and these behaviors were never observed.

### Unblock first

Define stock presets with an attached stop-loss and profit-taker in TWS (Global Configuration → Presets) for the paper user, stored on the server so IB Gateway picks them up. Confirm with `preset_attached_orders_accepted` (sync or async): its printed outcome flips from `no preset` to `attached`.

### Open questions

1. **Child frames.** For the SL/PT ids: `OpenOrder` / `OrderStatus` shape, `order.parent_id`, the `order_type` / prices TWS chose, ordering relative to the parent, and whether they arrive at placement (held) or only after the parent fills. Also any `OrderBound` frames for the child ids.
2. **`transmit = false`.** Are the children created held with the parent, and does a later re-send of the parent with `transmit = true` release them? A re-send after a discard gets 103 (duplicate order id), so test against a *working* held parent.
3. **Parent cancel.** Do the children cancel with the parent (OCA-like), and which frames/notices arrive for each id?
4. **Modify.** Re-sending the parent (same id, new limit) with the same preset ids: does TWS keep, re-create, or reject the children? Without the preset ids?

### Decisions that hang on the answers

- **Routing.** Shipped as option A: child frames reach only `order_update_stream`. If (1) shows callers need the family on one subscription, option B registers the child ids onto the parent's order channel in `send_order_request` (both transports; run the integration crate builds).
- **Integration test.** Tighten `preset_attached_orders_accepted` to require `attached`, assert both children's `parent_id`, and add a parent-cancel assertion from (3).
- **Docs.** `Order::preset_*_order_id`, `OrderBuilder::preset_*`, `docs/order-types.md` and `examples/async/preset_attached_orders.rs` describe only the no-preset failure; add the observed child lifecycle and `transmit` behavior.

### Harness

Rebuild the probe as a temporary `#[ignore]`d in-crate async test: open `order_update_stream()`, place a far-from-market parent via `.preset_stop_loss().preset_profit_taker().submit()`, print every item for ~6 s, cancel the parent, print again, then cancel the child ids.

## State machines: open assumptions

**Unblocked by:** a live run of each probe below, recorded in `docs/wire-facts/`.

A row of a table in [`docs/state-machines.md`](state-machines.md) that rests on an assumption
carries `ASSUMED:` and links to its probe here, and a test fails when the probe has no heading
here. When a probe runs, record the wire fact, point the rows at its heading, and delete the probe.

### Cancel from a new connection an order filled on an earlier one (TWS and Gateway), and on Gateway one cancelled on an earlier one

- **Rows:** cancel replies: 10147 is `NotFound`, not "never created".
- **Run on paper TWS and IB Gateway:** fill 20,000 EUR.USD, flatten it, reconnect with the same
  client id, and cancel the filled order: 10148 "state: Filled" or 10147? On IB Gateway, also
  cancel a cancelled order from a new connection; on TWS that drew 10148
  ([cancel from a new connection](wire-facts/orders.md#cancel-from-a-new-connection-of-an-order-finished-on-an-earlier-one)).
  Also cancel a working order from another client id: 10147, as for a held order?
- **When:** needs FX open.

### An outage that ends in 1101

- **Rows:** link state: `Lost` or `Unknown` and a 1101.
- **Run on paper TWS:** cut the network long enough for TWS to drop the farms (longer than 20
  minutes, or across IB's server reset), then restore it. Record whether TWS sends 1101 rather than
  1102. Cuts of 20 minutes (2026-11-26) and 12 minutes (2026-11-28) ended in 1102.
- **When:** needs an outage, on a weekday.

### A 10182 with no historical-data farm reported down

- **Rows:** resubscribe: wait 30 s after such a 10182; farm wait: with no farm down at the mark
  and none broken since, nothing confirms the farms.
- **Run on paper TWS:** during the outage runs, record each 10182 with the HMDS farm notices
  before it.
- **When:** needs an outage.

### 2107 on a historical-data farm that reported broken

- **Rows:** resubscribe: reopen unconfirmed after an inactive farm; link state: a historical-data
  farm inactive after broken; farm wait: such a farm is not confirmed back.
- **Run on paper TWS:** make one historical request so an HMDS farm is active, cut the network
  until 2105 arrives, restore it, and record whether the farm reports 2106 or 2107. Idling does
  not bring 2107: none came in 35 minutes
  ([2107 on historical-data farms](wire-facts/protocol.md#2107-on-historical-data-farms)).
  A 300 s cut does not either: both HMDS farms sent 2105, then 2106 before the 1102
  ([Internet outage: notices and timing](wire-facts/protocol.md#internet-outage-notices-and-timing)).
  Repeat with a cut of 20 minutes or more, and with the farm idle for 10 minutes before the cut.
- **When:** needs an outage; a weekend is fine.

### A 1101 or 1102 with no 1100 before it on the session

- **Rows:** link state: `Up` and a 1101 or 1102, counted as a gap.
- **Run on paper TWS:** cuts of 5 s and 10 s bring no link or farm notice, and a 15 s cut brought
  1100 as the network returned
  ([Internet outage: notices and timing](wire-facts/protocol.md#internet-outage-notices-and-timing)).
  Cut the network for 11 to 16 s, and connect a client after a cut but before TWS sends 1100;
  record whether a 1101 or 1102 comes with no 1100 or 2110 before it.
- **When:** needs an outage; a weekend is fine.

### An outage that drops the API socket

- **Rows:** link state: `Lost` and a lost connection go to `Unknown`.
- **Run on paper TWS:** during an outage, end the API socket (restart TWS, or close the client's
  socket from TWS) and record whether the next session's handshake brings a 1100 or a 2110. The
  outage alone does not end it: the socket stayed up through a 12-minute cut.
- **When:** needs an outage; a weekend is fine.

### Record every data-farm notice through outages and TWS restarts

- **Rows:** link state: farm transitions never seen (a repeated status, a farm going inactive or
  connecting, and what follows an inactive farm that never reported broken).
- **Run on paper TWS:** log every farm notice with the farm's previous status through the outage
  and restart runs, and add each new pair to
  [data-farm notices](wire-facts/protocol.md#data-farm-notices).
- **When:** a weekend is fine.

### A 1300 during an outage or a TWS restart

- **Rows:** link state: 1300 changes nothing.
- **Run on paper TWS:** record whether TWS sends 1300 (socket port reset) in the outage and restart
  runs, and what follows. None came in the 2026-11-28 outages, nor before the socket closed at
  the restart that night.
- **When:** needs an outage; a weekend is fine.

### A 2110 on a session whose link a notice already reported

- **Rows:** link state: `Lost` and a 2110 keep the loss and its time; `Up` and a 2110 go to
  `Lost`, counted as a gap.
- **Run on paper TWS:** TWS sent 2110 only in the handshake of a session that connected during an
  outage
  ([A session that connects during an internet outage](wire-facts/protocol.md#a-session-that-connects-during-an-internet-outage)).
  In the outage runs, record every 2110 with the 1100, 1101 or 1102 the session had before it,
  including a session that connects during an outage and stays connected through a second one.
- **When:** needs an outage; a weekend is fine.

### A 1101 or 1102 while a historical-data farm still reports broken

- **Rows:** farm wait: a 1101 or 1102 confirms the farms back and ends a wait.
- **Run on paper TWS:** in the outage runs, record whether a 1101 or 1102 ever comes before every
  HMDS farm has reported OK. In seven runs both HMDS OKs came before the 1102.
- **When:** needs an outage; a weekend is fine.

### Start a client with connect_retry_for while TWS restarts, and record each attempt's error

- **Rows:** connect retry: a refused port and a reset handshake are retried, any failure after a
  10141 is retried, and how other failures of a restarting TWS present.
- **Run on paper TWS:** on macOS a first connect met the refusals and the reset after 10141, and
  ended on notice 10141 when the budget ran out at a disclaimer that waited
  ([A paper TWS waiting at its disclaimer after a restart](wire-facts/protocol.md#a-paper-tws-waiting-at-its-disclaimer-after-a-restart)),
  and at a restart without 10141 it retried two refusals and connected after 5.8 s
  ([A paper TWS restart that refuses the port, then connects](wire-facts/protocol.md#a-paper-tws-restart-that-refuses-the-port-then-connects)).
  Repeat on Linux or Windows: restart TWS, start a client with `connect_retry_for(60 s)` during
  it, log each attempt's error and notice, and record whether the close after 10141 surfaces as a
  reset or as end of file, and whether a startup reply can time out.
- **Run, live account:** connect to a live TWS while it restarts, and record that no 10141
  arrives, so only the refused port and the reset are retried there.
- **When:** a weekend is fine.

### Subscriptions and orders after a restart that waited at the disclaimer

- **Rows:** none yet; [TWS restart and reconnect](wire-facts/protocol.md#tws-restart-and-reconnect)
  records a restart that cleared by itself.
- **Run on paper TWS:** keep streams in `Client::resubscribing`, plain subscriptions, a held order
  and a resting order open across a weekend restart. Accept the disclaimer after some minutes and
  record which streams reopen, whether both orders are listed, and whether 1100, 1101 or 1102
  arrive on the new session. The 2026-11-29 00:30 run could not connect again before the disclaimer
  was accepted. What decides whether the dialog appears is not known: the same paper TWS showed it
  at that restart and not at the 07:07 one ([A paper TWS restart that refuses the port, then
  connects](wire-facts/protocol.md#a-paper-tws-restart-that-refuses-the-port-then-connects)), so
  the run needs a restart that shows it. A held order did not survive the 07:07 restart
  ([Held and resting orders across a TWS restart](wire-facts/orders.md#held-and-resting-orders-across-a-tws-restart)).
- **When:** a weekend, with a person to accept the disclaimer.

### Connect to TWS with its API disabled, and from a host it does not trust, and record each error

- **Rows:** connect retry: a refused port is retried, a closed handshake is not.
- **Run on paper TWS:** disable "Enable ActiveX and Socket Clients" and connect; then connect from
  a host missing from "Trusted IPs" (TWS asks, or refuses); record the error each gives.
- **When:** a weekend is fine.
