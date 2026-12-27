use time::macros::datetime;

use super::WireTime;

fn zoned(local: time::PrimitiveDateTime, zone: &str) -> Option<WireTime> {
    Some(WireTime::Zoned {
        local,
        zone: zone.to_string(),
    })
}

fn other(text: &str) -> Option<WireTime> {
    Some(WireTime::Other(text.to_string()))
}

#[test]
fn parse_renderings() {
    let utc = Some(WireTime::Utc(datetime!(2026-11-11 02:17:28 UTC)));
    let cases = [
        // Live renderings, docs/wire-facts/orders.md#executiontime-rendering.
        ("utc with Z (Execution.time)", "20261111-02:17:28Z", utc.clone()),
        ("utc without Z (completed_time)", "20261111-02:17:28", utc),
        (
            "instrument timezone",
            "20261110 20:17:28 US/Central",
            zoned(datetime!(2026-11-10 20:17:28), "US/Central"),
        ),
        (
            "operator timezone",
            "20261111 02:17:28 Europe/London",
            zoned(datetime!(2026-11-11 02:17:28), "Europe/London"),
        ),
        // Windows zone names contain spaces.
        (
            "zone with spaces",
            "20261111 02:17:28 GMT Standard Time",
            zoned(datetime!(2026-11-11 02:17:28), "GMT Standard Time"),
        ),
        ("empty", "", None),
        ("dashed form with zone", "20261111-02:17:28 UTC", other("20261111-02:17:28 UTC")),
        ("bad month, utc", "20261311-02:17:28Z", other("20261311-02:17:28Z")),
        ("bad hour, zoned", "20261110 25:17:28 US/Central", other("20261110 25:17:28 US/Central")),
        ("no zone", "20261110 20:17:28", other("20261110 20:17:28")),
        ("blank zone", "20261110 20:17:28 ", other("20261110 20:17:28 ")),
        ("whitespace only", " ", other(" ")),
        ("unrelated text", "yesterday", other("yesterday")),
    ];

    for (name, text, expected) in cases {
        assert_eq!(WireTime::parse(text), expected, "{name}: {text:?}");
    }
}

#[test]
fn utc_reads_only_the_utc_variant() {
    let cases = [
        ("utc", "20261111-02:17:28Z", Some(datetime!(2026-11-11 02:17:28 UTC))),
        ("zoned", "20261110 20:17:28 US/Central", None),
        ("other", "yesterday", None),
    ];

    for (name, text, expected) in cases {
        assert_eq!(WireTime::parse(text).unwrap().utc(), expected, "{name}");
    }
}

#[test]
fn to_wire_text_reads_back() {
    let cases = [
        ("utc", "20261218-14:30:00"),
        ("zoned", "20261218 08:30:00 US/Central"),
        ("zone with spaces", "20261111 02:17:28 GMT Standard Time"),
        ("other", "yesterday"),
    ];

    for (name, text) in cases {
        let time = WireTime::parse(text).unwrap();
        assert_eq!(time.to_wire_text(), text, "{name}");
        assert_eq!(WireTime::parse(&time.to_wire_text()), Some(time), "{name}");
    }
}

#[test]
fn to_wire_text_renders_utc_from_any_offset() {
    let time = WireTime::Utc(datetime!(2026-12-18 09:30 -5));
    assert_eq!(time.to_wire_text(), "20261218-14:30:00");
}
