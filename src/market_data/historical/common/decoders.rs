use time::macros::format_description;
use time::{Date, OffsetDateTime, PrimitiveDateTime, Time};
use time_tz::Tz;

use crate::common::timezone::{find_timezone, parse_utc_rendering, resolve_local, DASHED_DATE_TIME};
use crate::messages::ResponseMessage;
use crate::Error;

use crate::market_data::common::decoders::{decode_bar_trade_fields, decode_tick_bid_ask, decode_tick_last, decode_tick_midpoint, BarTradeFields};
use crate::market_data::historical::{Bar, BarTimestamp, HistogramEntry, Schedule, Session, TickBidAsk, TickLast, TickMidpoint};

fn parse_unix_seconds_str(s: &str) -> Result<OffsetDateTime, Error> {
    let mk_err = |e: &dyn std::fmt::Display| Error::invalid_value(s, format!("invalid unix-second timestamp: {e}"));
    let secs: i64 = s.parse().map_err(|e: std::num::ParseIntError| mk_err(&e))?;
    OffsetDateTime::from_unix_timestamp(secs).map_err(|e| mk_err(&e))
}

/// The bars of a `HistoricalData` wire message. The window's start and end
/// come on the separate `HistoricalDataEnd` wire message
/// ([`decode_historical_data_end`]).
pub(crate) fn decode_historical_data(message: &ResponseMessage) -> Result<Vec<Bar>, Error> {
    decode_historical_data_proto(message.proto()?)
}

pub(crate) fn decode_historical_data_end(message: &ResponseMessage) -> Result<(OffsetDateTime, OffsetDateTime), Error> {
    decode_historical_data_end_proto(message.proto()?)
}

pub(crate) fn decode_historical_ticks_bid_ask(message: &ResponseMessage) -> Result<(Vec<TickBidAsk>, bool), Error> {
    decode_historical_ticks_bid_ask_proto(message.proto()?)
}

pub(crate) fn decode_historical_ticks_mid_point(message: &ResponseMessage) -> Result<(Vec<TickMidpoint>, bool), Error> {
    decode_historical_ticks_proto(message.proto()?)
}

pub(crate) fn decode_historical_ticks_last(message: &ResponseMessage) -> Result<(Vec<TickLast>, bool), Error> {
    decode_historical_ticks_last_proto(message.proto()?)
}

/// Decode a HistoricalDataUpdate message (message type 90).
///
/// Sent when historical data is requested with `keepUpToDate=true`. IBKR
/// emits updates approximately every 4-6 seconds for the current (incomplete) bar.
pub(crate) fn decode_historical_data_update(message: &ResponseMessage) -> Result<Bar, Error> {
    decode_historical_data_update_proto(message.proto()?)
}

fn parse_time_zone(name: &str) -> Result<&'static Tz, Error> {
    find_timezone(name).ok_or_else(|| Error::UnsupportedTimeZone(name.to_string()))
}

fn parse_schedule_date_time(text: &str, time_zone: &Tz) -> Result<OffsetDateTime, Error> {
    let schedule_date_time = PrimitiveDateTime::parse(text, DASHED_DATE_TIME).map_err(|e| Error::invalid_value(text, e.to_string()))?;
    Ok(resolve_local(schedule_date_time, time_zone))
}

fn parse_yyyymmdd(text: &str) -> Result<Date, Error> {
    Date::parse(text, format_description!("[year][month][day]")).map_err(|e| Error::invalid_value(text, e.to_string()))
}

/// Parses the wire-verified renderings of `HistoricalDataEnd.start_date_str`
/// and `end_date_str` (see docs/wire-facts/market-data.md).
///
/// - Unix seconds, sent by TWS 10.54 for intraday bars with `formatDate=2`.
/// - A bare `YYYYMMDD`, sent by TWS 10.54 for daily, weekly and monthly bars whatever
///   `formatDate` is. It becomes midnight UTC of that date, the instant date bars
///   already compare at ([`BarTimestamp::instant`]); no zone is resolved.
/// - Instrument timezone (default): `YYYYMMDD HH:MM:SS <zone>`, a wall clock in the
///   named zone. The zone name may contain spaces (`China Standard Time`), so
///   everything after the time is the zone.
/// - UTC format: `YYYYMMDD-HH:MM:SS`, zone-less, the UTC shape documented since
///   TWS 10.17. Captured from a 10.50 gateway in #808.
///
/// On the TWS captured at server 223 and the 10.50 Gateway, the "Send
/// instrument-specific attributes ... in" setting selected the zoned or UTC text.
/// On TWS 10.54, for intraday bars, the request's `formatDate` selects the
/// rendering: 1 gives the zoned text, 2 gives Unix seconds.
///
/// Anything else is rejected loudly rather than guessed at: a zone-less wall clock
/// resolved in the wrong zone is a silently wrong instant. Candidate shapes seen on
/// other messages or older APIs are tracked in #904.
fn parse_historical_data_end_timestamp(text: &str) -> Result<OffsetDateTime, Error> {
    let text = text.trim();
    // The marker repeats the bars' rendering (#1620), so it goes through the bars' parser.
    // Shorter digit strings are neither a date nor a plausible epoch and stay errors.
    if text.len() >= "YYYYMMDD".len() && text.bytes().all(|b| b.is_ascii_digit()) {
        return Ok(text.parse::<BarTimestamp>()?.instant());
    }
    if let Some(utc) = parse_utc_rendering(text) {
        return Ok(utc);
    }
    let mut parts = text.splitn(3, ' ');
    let (Some(date), Some(time), Some(zone_name)) = (parts.next(), parts.next(), parts.next()) else {
        return Err(Error::invalid_value(
            text,
            "expected Unix seconds, 'YYYYMMDD', 'YYYYMMDD HH:MM:SS <zone>' or 'YYYYMMDD-HH:MM:SS'",
        ));
    };
    // Wall clock before zone, so a malformed clock reports a parse error rather than
    // an unsupported timezone.
    let time = Time::parse(time, format_description!("[hour]:[minute]:[second]")).map_err(|e| Error::invalid_value(time, e.to_string()))?;
    let wall_clock = PrimitiveDateTime::new(parse_yyyymmdd(date)?, time);
    let zone = parse_time_zone(zone_name.trim())?;
    Ok(resolve_local(wall_clock, zone))
}

// === Protobuf decoders ===

use crate::proto;
use crate::proto::decoders::{parse_optional_decimal, required};

pub(crate) fn decode_historical_data_proto(msg: crate::proto::HistoricalData) -> Result<Vec<Bar>, Error> {
    // Sized up front rather than `.collect::<Result<Vec<_>, _>>()`: collecting into
    // a Result goes through `process_results`, whose `size_hint` lower bound is 0
    // (it may short-circuit), so the Vec would grow by doubling. Bar responses run
    // to tens of thousands of rows.
    let mut bars = Vec::with_capacity(msg.historical_data_bars.len());
    for bar in &msg.historical_data_bars {
        bars.push(decode_historical_data_bar(bar)?);
    }
    Ok(bars)
}

fn decode_historical_data_bar(b: &proto::HistoricalDataBar) -> Result<Bar, Error> {
    let date = required(b.date.as_deref(), "date", "HistoricalDataBar")?.parse::<BarTimestamp>()?;
    let BarTradeFields { volume, wap, count } = decode_bar_trade_fields(b.volume.as_deref(), b.wap.as_deref(), b.bar_count)?;
    Ok(Bar {
        date,
        open: b.open.unwrap_or_default(),
        high: b.high.unwrap_or_default(),
        low: b.low.unwrap_or_default(),
        close: b.close.unwrap_or_default(),
        volume,
        wap,
        count,
    })
}

pub(crate) fn decode_head_timestamp_proto(msg: crate::proto::HeadTimestamp) -> Result<OffsetDateTime, Error> {
    parse_unix_seconds_str(&msg.head_timestamp.unwrap_or_default())
}

pub(crate) fn decode_historical_ticks_proto(msg: crate::proto::HistoricalTicks) -> Result<(Vec<TickMidpoint>, bool), Error> {
    let mut ticks = Vec::with_capacity(msg.historical_ticks.len());
    for tick in msg.historical_ticks {
        let time = historical_tick_time(tick.time)?;
        ticks.push(decode_tick_midpoint(tick, time));
    }
    Ok((ticks, msg.is_done.unwrap_or_default()))
}

pub(crate) fn decode_historical_ticks_last_proto(msg: crate::proto::HistoricalTicksLast) -> Result<(Vec<TickLast>, bool), Error> {
    let mut ticks = Vec::with_capacity(msg.historical_ticks_last.len());
    for tick in msg.historical_ticks_last {
        let time = historical_tick_time(tick.time)?;
        ticks.push(decode_tick_last(tick, time)?);
    }

    Ok((ticks, msg.is_done.unwrap_or_default()))
}

pub(crate) fn decode_historical_ticks_bid_ask_proto(msg: crate::proto::HistoricalTicksBidAsk) -> Result<(Vec<TickBidAsk>, bool), Error> {
    let mut ticks = Vec::with_capacity(msg.historical_ticks_bid_ask.len());
    for tick in msg.historical_ticks_bid_ask {
        let time = historical_tick_time(tick.time)?;
        ticks.push(decode_tick_bid_ask(tick, time)?);
    }

    Ok((ticks, msg.is_done.unwrap_or_default()))
}

/// A historical tick's time. Absent or out of range is an error, not the epoch: a tick dated
/// 1970 reads as real data, and `TickPages` would take it as reaching a `between` request's
/// start. The C# client defaults an absent time to 0; this crate departs from it here, as no
/// capture shows TWS omitting the field.
fn historical_tick_time(time: Option<i64>) -> Result<OffsetDateTime, Error> {
    let seconds = time.ok_or_else(|| Error::invalid_field("time", "missing in historical tick"))?;
    OffsetDateTime::from_unix_timestamp(seconds).map_err(|e| Error::invalid_field("time", format!("invalid Unix timestamp {seconds}: {e}")))
}

pub(crate) fn decode_historical_data_end_proto(p: crate::proto::HistoricalDataEnd) -> Result<(OffsetDateTime, OffsetDateTime), Error> {
    let start = parse_historical_data_end_timestamp(p.start_date_str.as_deref().unwrap_or(""))?;
    let end = parse_historical_data_end_timestamp(p.end_date_str.as_deref().unwrap_or(""))?;
    Ok((start, end))
}

pub(crate) fn decode_histogram_data_proto(p: crate::proto::HistogramData) -> Result<Vec<HistogramEntry>, Error> {
    let mut entries = Vec::with_capacity(p.histogram_data_entries.len());
    for e in &p.histogram_data_entries {
        entries.push(HistogramEntry {
            price: e.price.unwrap_or_default(),
            size: parse_optional_decimal(e.size.as_deref())?,
        });
    }
    Ok(entries)
}

pub(crate) fn decode_historical_schedule_proto(p: crate::proto::HistoricalSchedule) -> Result<Schedule, Error> {
    let time_zone_name = p.time_zone.unwrap_or_default();
    let time_zone = parse_time_zone(&time_zone_name)?;

    let sessions = p
        .historical_sessions
        .into_iter()
        .map(|s| -> Result<Session, Error> {
            Ok(Session {
                start: parse_schedule_date_time(s.start_date_time.as_deref().unwrap_or(""), time_zone)?,
                end: parse_schedule_date_time(s.end_date_time.as_deref().unwrap_or(""), time_zone)?,
                reference: parse_yyyymmdd(s.ref_date.as_deref().unwrap_or(""))?,
            })
        })
        .collect::<Result<Vec<Session>, Error>>()?;

    Ok(Schedule {
        start: parse_schedule_date_time(p.start_date_time.as_deref().unwrap_or(""), time_zone)?,
        end: parse_schedule_date_time(p.end_date_time.as_deref().unwrap_or(""), time_zone)?,
        time_zone: time_zone_name,
        sessions,
    })
}

pub(crate) fn decode_historical_data_update_proto(p: crate::proto::HistoricalDataUpdate) -> Result<Bar, Error> {
    decode_historical_data_bar(required(p.historical_data_bar.as_ref(), "historical_data_bar", "HistoricalDataUpdate")?)
}

#[cfg(test)]
#[path = "decoders_tests.rs"]
mod tests;
