---
id: timezone-free-timestamps
title: Send and parse timestamps in fixed, zone-free forms; pass zoned text through
cluster: wire
status: active
triggers:
  - adding a request option that changes how TWS renders a date or time
  - parsing a date or time string from the wire
  - reaching for find_timezone, resolve_local, time_tz, or a zone name lookup
  - assuming the gateway's, TWS login's, or host's time zone
  - formatting an OffsetDateTime for an outbound request
symbols: [find_timezone, resolve_local, parse_utc_rendering, WireTime, parse_connection_time, parse_historical_data_end_timestamp, parse_schedule_date_time, try_parse_time_as_utc, BarTimestamp, ToField, OffsetDateTime, formatDate]
related: [enum-typing, proto-only-decoding]
precedents: ["#808", "#904", "#1148", "#1467", "#1453", "#1280", "#1571", "#1573", "#1608", "#1620", "#1627"]
---

Don't add code whose result depends on knowing a time zone: no zone-name lookup, no
resolving a local wall clock to an instant, no DST handling, no assumed gateway, TWS-login or
host zone. Use a form that's the same everywhere, or hand the text to the caller unchanged.

- **Outbound:** take an `OffsetDateTime`, convert it to UTC and send the fixed
  `YYYYMMDD HH:MM:SS UTC` rendering through `ToField for OffsetDateTime` in
  `messages/to_field.rs` (callers: historical end dates, `encode_exercise_options` and
  `encode_order_cancel` in `orders/common/encoders.rs`, `manual_order_time`, `good_till_date`
  and `good_after_time` in `orders/builder/order_builder.rs`, the time-condition builder). A zone the caller names for TWS to apply (an algo's
  `active_time_tz`) passes through as their string. The crate doesn't interpret it.
- **Inbound, prefer a zone-free wire form:** Unix seconds (`formatDate=2`), a bare date
  (`YYYYMMDD` → `Date`), or a rendering that is UTC by definition (`YYYYMMDD-HH:MM:SS`, the
  gateway's UTC format, parsed by `common::timezone::parse_utc_rendering`). Parse it with one
  `format_description!`, not a list of guesses. A
  zone-less text is UTC only if a doc or a live capture says so (`docs/wire-facts/`), as for
  historical news `time` (`news::common::decoders::try_parse_time_as_utc`, see
  [news wire facts](../../wire-facts/news.md#historical-news-time-is-utc)).
- **Inbound, only zoned or local text available:** pass it through as a `String` field. Don't
  resolve it. Leave the zone to the caller, who knows their gateway setup. An accessor may
  split it with `WireTime::parse` (`common/wire_time.rs`) into a wall clock and the zone name
  verbatim; that resolves nothing.
- **Don't add request options that switch TWS to a zone-dependent rendering.** `formatDate=1`
  makes bar timestamps follow the gateway's Historical Date Format setting. #1148 was declined
  because epoch seconds already give the caller exact instants.

## Existing exceptions

These were written before this rule and resolve a zone. Don't extend them, don't
copy them, and don't route a new field through them:

- `connection::common::parse_connection_time`: the handshake's `YYYYMMDD HH:MM:SS <zone>`,
  which also sets `Client::time_zone()`.
- `parse_historical_data_end_timestamp` (`market_data/historical/common/decoders.rs`): the zoned
  and UTC text `HistoricalDataEnd` shapes captured on a live gateway (#808), and Unix seconds
  captured on [TWS 10.54](../../wire-facts/market-data.md#epoch-second-and-date-end-markers-on-tws-1054).
  The bare `YYYYMMDD` 10.54 sends for daily, weekly and monthly bars (#1620) goes through
  `BarTimestamp::from_str` and becomes midnight UTC (`BarTimestamp::instant`) only because
  `HistoricalData::start` / `end` are `OffsetDateTime`. It's the instant the crate already
  compares date bars at, not a zone lookup, but it is lossy: a US/Eastern date begins at 04:00 or
  05:00 UTC. Don't copy it to a field that can hold a `Date`. An unknown shape fails loudly
  rather than being guessed (#904).
- `parse_schedule_date_time`: historical schedule sessions, resolved in the schedule's own
  `time_zone`.

A new decoder that seems to need one of these is a design question. Raise it before writing
the code.

## Why

A zone-dependent result changes with things the crate can't see: the gateway's date-format
setting, the zone chosen at TWS login, the host's tz database, and Windows-only zone names.
When it's wrong, it's *silently* wrong: an instant off by hours, with no error. DST adds a
repeated hour and a skipped hour that need a policy to resolve. A fixed form is exact or fails
loudly, and zoned text passed through is still the caller's call.

## Precedents

- #808 proposed six `HistoricalDataEnd` timestamp shapes. Review narrowed it to the two
  captured live, because a zone-less wall clock resolved in a guessed zone is a wrong instant.
- #904 tracks candidate shapes that are accepted only with a raw capture.
- #1148 (declined): `DateFormat::Text` for historical bars. It would have made
  `BarTimestamp::from_str` resolve zone names and DST, depending on the gateway's setting,
  without changing what a caller gets. SPX daily closes already decode as
  `BarTimestamp::Date` and intraday bars as exact UTC instants under `formatDate=2`.
- #1467 — `OrderBuilder::manual_order_time` and `OrderCancel::manual_order_cancel_time` took
  text sent as written (a doc example sent `US/Eastern`); they moved to `OffsetDateTime` sent
  through the same UTC formatter as `ExerciseOptionsBuilder::manual_order_time`. IB documents
  `yyyymmdd-hh:mm:ss` for these fields; a live probe (2026-12-02, server 226) found TWS accepts
  `yyyymmdd hh:mm:ss UTC` too, on a placed order and a cancel, so the shared form stayed
  (`docs/wire-facts/orders.md#manual-order-time-and-manual-cancel-time`). Not probed on an
  exercise request.
- #1453 — `OrderBuilder::good_till_date` / `good_after_time` and `TimeConditionBuilder::greater_than`
  / `less_than` moved from text to `OffsetDateTime` through the same UTC formatter, after a live
  probe (2026-12-02, server 226) found TWS accepts `yyyymmdd hh:mm:ss UTC` for all three and reads
  a zone-less time as US/Eastern for a US stock. The setter type split from the field type:
  `Order::good_till_date`, `good_after_time` and `TimeCondition::time` stay `String`, since TWS
  echoes zoned text (`... US/Eastern`) (`docs/wire-facts/orders.md`). GTD's date-only form, which
  TWS accepts for that field alone, got its own `good_till_day(Date)` setter.
- #1280 — `Execution::time_utc()` and `OrderState::completed_time_utc()` read the gateway's UTC
  format as an instant through the shared `parse_utc_rendering`, which `HistoricalDataEnd` also
  uses; the zoned renderings return `None`, unresolved, and the fields stay `String`. The
  accessors accept the form with or without a trailing `Z` on both fields: the live capture had
  it on `Execution.time` only, and `completed_orders()` under UTC format is unprobed.
- #1573 (#1551) — `WireTime` splits those fields into `Utc`, `Zoned { local, zone }` (zone verbatim,
  split with `splitn(3, ' ')` so Windows names keep their spaces) or `Other`, through
  `Execution::time_parsed()` / `OrderState::completed_time_parsed()`. Proposed as a 7.0 retype
  of the fields; shipped as non-breaking accessors, the fields still `String`, and
  `time_utc()` / `completed_time_utc()` now read through it.
- #1571 (7.0) — `ContractDetails::last_trade_time` moved from text to `Option<time::Time>`, a
  zone-free wall clock; the zone stays `time_zone_id` text and is never applied, since for US
  equity options it labels the time with the wrong zone
  (`docs/wire-facts/contracts.md#last-trade-time-and-the-expiry-session`). Text that is not
  `HH:MM:SS` or `HH:MM` decodes to `None` rather than failing the response.
- #1627 (7.0) — `ContractDetails::last_trade: Option<WireTime>` folded in from the 6.x
  `ContractDetailsWithLastTrade` wrapper. The zone stays the name TWS sent and is never resolved,
  and serde writes the wire text back rather than an instant.
