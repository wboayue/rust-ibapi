//! [`WireTime`]: a TWS text timestamp split into its rendering, with no time zone resolved.

use time::macros::format_description;
use time::{OffsetDateTime, PrimitiveDateTime};

use super::timezone::parse_utc_rendering;

/// A date and time from a TWS text field, in the rendering TWS sent it in.
///
/// The gateway setting "Send instrument-specific attributes for dual-mode API client in" picks
/// the rendering of fields such as [`Execution::time`](crate::orders::Execution::time) and
/// [`OrderState::completed_time`](crate::orders::OrderState::completed_time):
///
/// | Setting | Text | `WireTime` |
/// |---|---|---|
/// | Instrument timezone (default) | `20261110 20:17:28 US/Central` | [`Zoned`](Self::Zoned) |
/// | Operator timezone | `20261111 02:17:28 Europe/London` | [`Zoned`](Self::Zoned) |
/// | UTC format | `20261111-02:17:28Z` (`Execution::time`), `20261111-02:17:28` (`completed_time`) | [`Utc`](Self::Utc) |
///
/// Live, only `Execution::time` carried the `Z`; `completed_orders()` under UTC format is
/// unprobed, so both forms are read for every field.
///
/// A zoned time keeps the zone name as TWS sent it. The crate does not look it up or convert
/// the wall clock to an instant: zone names vary with the gateway host (Windows names contain
/// spaces), and a wall clock in a daylight-saving change is ambiguous.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum WireTime {
    /// The "UTC format" rendering `yyyymmdd-HH:MM:SS`, with or without a trailing `Z`: an
    /// instant.
    Utc(OffsetDateTime),
    /// `yyyymmdd HH:MM:SS <zone>`: a wall clock and the zone name TWS sent, unresolved.
    Zoned {
        /// The wall clock, in `zone`.
        local: PrimitiveDateTime,
        /// The zone name as TWS sent it, e.g. `US/Central`: everything after the second space,
        /// untrimmed.
        zone: String,
    },
    /// Non-empty text in neither shape, kept verbatim.
    Other(String),
}

impl WireTime {
    /// Parses a TWS text timestamp. `None` for empty text, which TWS sends for an unset field
    /// (an open order's `completed_time`).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::WireTime;
    /// use time::macros::datetime;
    ///
    /// assert_eq!(WireTime::parse("20261111-02:17:28Z"), Some(WireTime::Utc(datetime!(2026-11-11 02:17:28 UTC))));
    /// assert_eq!(
    ///     WireTime::parse("20261110 20:17:28 US/Central"),
    ///     Some(WireTime::Zoned {
    ///         local: datetime!(2026-11-10 20:17:28),
    ///         zone: "US/Central".to_string(),
    ///     })
    /// );
    /// assert_eq!(WireTime::parse("yesterday"), Some(WireTime::Other("yesterday".to_string())));
    /// assert_eq!(WireTime::parse(""), None);
    /// ```
    pub fn parse(text: &str) -> Option<WireTime> {
        if text.is_empty() {
            return None;
        }
        if let Some(instant) = parse_utc_rendering(text.strip_suffix('Z').unwrap_or(text)) {
            return Some(WireTime::Utc(instant));
        }
        Some(parse_zoned(text).unwrap_or_else(|| WireTime::Other(text.to_string())))
    }

    /// The instant of a [`Utc`](Self::Utc) time; `None` for the other variants.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::WireTime;
    /// use time::macros::datetime;
    ///
    /// let utc = WireTime::parse("20261111-02:17:28Z").unwrap();
    /// let zoned = WireTime::parse("20261110 20:17:28 US/Central").unwrap();
    /// assert_eq!(utc.utc(), Some(datetime!(2026-11-11 02:17:28 UTC)));
    /// assert_eq!(zoned.utc(), None);
    /// ```
    pub fn utc(&self) -> Option<OffsetDateTime> {
        match self {
            WireTime::Utc(instant) => Some(*instant),
            WireTime::Zoned { .. } | WireTime::Other(_) => None,
        }
    }
}

impl WireTime {
    /// The text [`parse`](Self::parse) reads back to this value: `yyyymmdd-HH:MM:SS` for
    /// [`Utc`](Self::Utc), `yyyymmdd HH:MM:SS <zone>` for [`Zoned`](Self::Zoned), the text itself
    /// for [`Other`](Self::Other). A `Utc` time renders without TWS's trailing `Z`, which `parse`
    /// accepts either way.
    pub(crate) fn to_wire_text(&self) -> String {
        match self {
            WireTime::Utc(instant) => {
                let utc = instant.to_offset(time::UtcOffset::UTC);
                PrimitiveDateTime::new(utc.date(), utc.time())
                    .format(format_description!("[year][month][day]-[hour]:[minute]:[second]"))
                    .expect("formatting a date and time cannot fail")
            }
            WireTime::Zoned { local, zone } => {
                let local = local
                    .format(format_description!("[year][month][day] [hour]:[minute]:[second]"))
                    .expect("formatting a date and time cannot fail");
                format!("{local} {zone}")
            }
            WireTime::Other(text) => text.clone(),
        }
    }
}

/// An `Option<WireTime>` field as text, `null` when unset: [`WireTime::to_wire_text`] writes it,
/// and `read` (the field's own parser) reads it back, so the field holds on load what its decoder
/// would. A `Utc` time is written without a trailing `Z`, and sub-second precision is dropped;
/// neither is in the renderings TWS sends.
pub(crate) mod option_text {
    use super::WireTime;

    pub(crate) fn serialize<S: serde::Serializer>(value: &Option<WireTime>, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::Serialize;
        value.as_ref().map(WireTime::to_wire_text).serialize(serializer)
    }

    /// `null`, a missing key (with `#[serde(default)]`) and text `read` returns `None` for are
    /// `None`.
    pub(crate) fn deserialize<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
        read: fn(&str) -> Option<WireTime>,
    ) -> Result<Option<WireTime>, D::Error> {
        use serde::Deserialize;
        Ok(Option::<String>::deserialize(deserializer)?.as_deref().and_then(read))
    }
}

/// `yyyymmdd HH:MM:SS <zone>`, split at the first two spaces so a zone name with spaces stays
/// whole.
fn parse_zoned(text: &str) -> Option<WireTime> {
    let mut parts = text.splitn(3, ' ');
    let (date, time, zone) = (parts.next()?, parts.next()?, parts.next()?);
    if zone.trim().is_empty() {
        return None;
    }
    let local = PrimitiveDateTime::parse(
        &format!("{date} {time}"),
        format_description!("[year][month][day] [hour]:[minute]:[second]"),
    )
    .ok()?;
    Some(WireTime::Zoned {
        local,
        zone: zone.to_string(),
    })
}

#[cfg(test)]
#[path = "wire_time_tests.rs"]
mod tests;
