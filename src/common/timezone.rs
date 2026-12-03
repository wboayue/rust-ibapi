//! Timezone utilities for handling IB Gateway timezone names.

use std::collections::HashMap;
use std::env;
use std::sync::{LazyLock, Mutex};

use log::{debug, warn};
use time::format_description::FormatItem;
use time::macros::format_description;
use time::{Duration, OffsetDateTime, PrimitiveDateTime};
use time_tz::{timezones, Offset, OffsetDateTimeExt, OffsetResult, PrimitiveDateTimeExt, TimeZone, Tz};

use crate::Error;

/// `yyyymmdd-HH:MM:SS`. The gateway's zone-less UTC rendering under its "UTC format" setting
/// (`HistoricalDataEnd`, `Execution::time` with a trailing `Z`, `OrderState::completed_time`),
/// and the wall clock of historical-schedule session bounds.
pub(crate) const DASHED_DATE_TIME: &[FormatItem<'static>] = format_description!("[year][month][day]-[hour]:[minute]:[second]");

/// `text` in the gateway's UTC rendering ([`DASHED_DATE_TIME`], exactly) as an instant; `None`
/// for anything else.
pub(crate) fn parse_utc_rendering(text: &str) -> Option<OffsetDateTime> {
    PrimitiveDateTime::parse(text, DASHED_DATE_TIME).ok().map(PrimitiveDateTime::assume_utc)
}

/// Environment variable that seeds the timezone alias registry at startup.
/// Format: `name=iana;name=iana` (whitespace around tokens is trimmed).
const ENV_VAR: &str = "IBAPI_TIMEZONE_ALIASES";

/// Non-standard timezone names sent by IB Gateway mapped to IANA identifiers.
const TIMEZONE_ALIASES: &[(&str, &str)] = &[
    // Chinese
    ("中国标准时间", "Asia/Shanghai"),
    ("北京时间", "Asia/Shanghai"),
    // Windows English
    ("China Standard Time", "Asia/Shanghai"),
    ("Greenwich Mean Time", "Europe/London"),
    ("GMT Standard Time", "Europe/London"),
    ("British Summer Time", "Europe/London"),
    // Southeast Asia
    ("SGT", "Asia/Singapore"),
    // South America. pt-BR gateways send `BRT` (10.45) and the Windows display
    // name `Brasilia Standard Time` (10.51) (#964). The Windows registry id
    // `E. South America Standard Time` resolves through time_tz's CLDR table.
    ("BRT", "America/Sao_Paulo"),
    ("Brasilia Standard Time", "America/Sao_Paulo"),
    // European continental (Windows names sent by IB Gateway on non-English Windows)
    ("E. Europe Standard Time", "Europe/Bucharest"),
    ("Eastern European Standard Time", "Europe/Athens"),
    ("Eastern European Summer Time", "Europe/Athens"),
    ("FLE Standard Time", "Europe/Helsinki"),
    ("GTB Standard Time", "Europe/Athens"),
    ("Central European Standard Time", "Europe/Warsaw"),
    ("Central European Summer Time", "Europe/Warsaw"),
    ("W. Europe Standard Time", "Europe/Berlin"),
    ("Romance Standard Time", "Europe/Paris"),
    // US abbreviations. Each standard/daylight pair maps to one DST-observing
    // zone so `Client::time_zone` is the same whichever half of the year the
    // connection was made in. TWS sends the abbreviation in force on the date,
    // so the reading resolves to the same instant a fixed offset would give.
    // These take precedence over the exact but fixed-offset `EST` and `MST`
    // zones. `CST` also names China Standard Time, but a Chinese-locale
    // gateway sends the long names above; register an alias to override.
    // Likewise Arizona keeps MST all year: register `MST` → `America/Phoenix`.
    ("EST", "America/New_York"),
    ("EDT", "America/New_York"),
    ("CST", "America/Chicago"),
    ("CDT", "America/Chicago"),
    ("MST", "America/Denver"),
    ("MDT", "America/Denver"),
    ("PST", "America/Los_Angeles"),
    ("PDT", "America/Los_Angeles"),
];

/// Process-wide user-registered aliases. Seeded from `IBAPI_TIMEZONE_ALIASES`
/// on first access, then extended by `register_timezone_alias`. Entries here
/// take precedence over the built-in `TIMEZONE_ALIASES` table, allowing both
/// additions and overrides without rebuilding.
static TIMEZONE_REGISTRY: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(|| Mutex::new(seed_from_env()));

/// Register a custom mapping from a gateway-supplied timezone name to an IANA
/// zone. Call before `Client::connect` for the mapping to apply during the
/// connection handshake.
///
/// User-registered aliases take precedence over the built-in mappings, so this
/// can be used to override a default if you disagree with it.
///
/// Equivalent runtime configuration is available via the
/// `IBAPI_TIMEZONE_ALIASES=name=iana;name=iana` environment variable, which
/// seeds the registry on first lookup.
///
/// A mapping applies wherever the crate resolves a gateway zone name; see
/// [Gateway Time Zone](https://github.com/wboayue/rust-ibapi/blob/main/docs/troubleshooting.md#gateway-time-zone).
///
/// `iana` is looked up exactly as given (after trimming), not through other
/// aliases: an IANA name such as `America/New_York`, a backward link such as
/// `US/Eastern`, or a Windows registry id such as `Eastern Standard Time`.
///
/// # Errors
///
/// [`Error::InvalidArgument`] if `name` or `iana` is empty or blank, or if
/// `iana` is not a zone name the time zone database resolves. Nothing is
/// stored then, and any earlier mapping for `name` stays in place.
///
/// # Examples
///
/// ```no_run
/// # fn main() -> Result<(), ibapi::Error> {
/// ibapi::register_timezone_alias("Foo Standard Time", "Asia/Tokyo")?;
/// # Ok(())
/// # }
/// ```
pub fn register_timezone_alias(name: impl Into<String>, iana: impl Into<String>) -> Result<(), Error> {
    let name = name.into().trim().to_string();
    let iana = iana.into().trim().to_string();
    check_alias(&name, &iana).map_err(Error::InvalidArgument)?;
    let mut registry = TIMEZONE_REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    registry.insert(name, iana);
    Ok(())
}

/// The check `register_timezone_alias` and `IBAPI_TIMEZONE_ALIASES` entries
/// share. `iana` must resolve through the same lookup `find_timezone` ends
/// with, so a stored alias always resolves. Expects trimmed input.
fn check_alias(name: &str, iana: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("time zone alias name is empty".to_string());
    }
    if iana.is_empty() {
        return Err(format!("time zone alias {name:?} has an empty IANA zone"));
    }
    if timezones::get_by_name(iana).is_none() {
        return Err(format!(
            "time zone alias {name:?}: {iana:?} is not a time zone name (expected an IANA name such as \"America/New_York\" or a Windows zone id)"
        ));
    }
    Ok(())
}

/// Find timezone by name, handling non-standard names from IB Gateway.
///
/// Lookup precedence (highest to lowest):
/// 1. User-registered aliases (`register_timezone_alias` and `IBAPI_TIMEZONE_ALIASES`)
/// 2. Built-in `TIMEZONE_ALIASES` table
/// 3. Mojibake heuristic (GB2312/GBK decoded as UTF-8 lossy → `Asia/Shanghai`)
/// 4. Exact lookup in `time_tz` (IANA names, including backward links such as
///    `US/Eastern`, and Windows names such as `Eastern Standard Time`)
///
/// There is no partial matching: a name that none of these resolve returns `None`.
pub fn find_timezone(name: &str) -> Option<&'static Tz> {
    timezones::get_by_name(&map_timezone_name(name))
}

/// Resolve a wall-clock reading in `tz` to an instant. Never panics.
///
/// TWS renders instants as wall-clock time plus a zone name, and a wall-clock
/// reading in a zone with daylight saving is not always a unique instant.
/// `assume_timezone` has three outcomes, and this is the crate's one policy
/// for the two that are not unique:
///
/// - A unique reading resolves to itself.
/// - A reading inside a repeated hour (clocks went back) is ambiguous and
///   takes the earlier occurrence, the pre-transition offset.
/// - A reading inside a skipped hour (clocks went forward) never showed on a
///   clock, so it can only come from TWS doing date arithmetic on wall-clock
///   time — a `HistoricalDataEnd` window start computed as "end minus N
///   days", say. It is pushed forward by the length of the gap: 02:30:00 on
///   a US spring-forward day resolves to 03:30:00 EDT. The gap's leading
///   endpoint (02:00:00) is the transition instant itself and lands on
///   03:00:00 EDT.
pub(crate) fn resolve_local(dt: PrimitiveDateTime, tz: &Tz) -> OffsetDateTime {
    match dt.assume_timezone(tz) {
        OffsetResult::Some(v) => v,
        OffsetResult::Ambiguous(earlier, later) => {
            debug!("ambiguous local time {dt} in {}: taking {earlier} over {later}", tz.name());
            earlier
        }
        OffsetResult::None => {
            // The offset in force just before the gap. A day back from the
            // reading (taken as UTC) is on the far side of the transition
            // whatever the zone's offset, and no zone transitions twice in a day.
            let before = tz.get_offset_utc(&(dt.assume_utc() - Duration::DAY)).to_utc();
            let pushed = dt.assume_offset(before).to_timezone(tz);
            debug!("nonexistent local time {dt} in {} (DST gap): pushed forward to {pushed}", tz.name());
            pushed
        }
    }
}

fn map_timezone_name(name: &str) -> String {
    let registry = TIMEZONE_REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    map_timezone_name_with(&registry, name)
}

/// Pure mapping function used by `map_timezone_name` and unit tests. Tests
/// pass a fresh `HashMap` so they don't pollute the process-wide registry.
fn map_timezone_name_with(registry: &HashMap<String, String>, name: &str) -> String {
    if let Some(iana) = registry.get(name) {
        debug!("timezone alias matched (registry): {name:?} -> {iana:?}");
        return iana.clone();
    }

    for &(alias, iana) in TIMEZONE_ALIASES {
        if name == alias {
            return iana.to_string();
        }
    }

    // GB2312/GBK encoded strings decoded as UTF-8 lossy contain U+FFFD.
    // In IB Gateway context, this indicates a Chinese installation.
    if name.contains('\u{FFFD}') {
        return "Asia/Shanghai".to_string();
    }

    name.to_string()
}

fn seed_from_env() -> HashMap<String, String> {
    match env::var(ENV_VAR) {
        Ok(raw) => parse_env_aliases(&raw).into_iter().collect(),
        Err(_) => HashMap::new(),
    }
}

fn parse_env_aliases(raw: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for entry in raw.split(';') {
        let entry = entry.trim();
        if entry.is_empty() {
            continue;
        }
        match entry.split_once('=') {
            Some((name, iana)) => {
                let name = name.trim();
                let iana = iana.trim();
                if let Err(reason) = check_alias(name, iana) {
                    warn!("ignoring malformed {ENV_VAR} entry {entry:?}: {reason}");
                    continue;
                }
                out.push((name.to_string(), iana.to_string()));
            }
            None => {
                warn!("ignoring malformed {ENV_VAR} entry (missing '='): {entry:?}");
            }
        }
    }
    out
}

#[cfg(test)]
#[path = "timezone_tests.rs"]
mod tests;
