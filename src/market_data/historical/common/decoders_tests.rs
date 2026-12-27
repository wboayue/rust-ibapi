use crate::common::test_utils::helpers::{assert_decimal_parse_error, assert_missing_field};

use super::*;
use time::macros::{date, datetime};

use crate::common::test_utils::helpers::assert_rejects_text_framing;
use crate::market_data::historical::BarTimestamp;
use crate::messages::IncomingMessages;
use crate::testdata::builders::market_data::{histogram_data_response, histogram_entry, historical_data_daily_bar, historical_data_response};
use crate::testdata::builders::ResponseProtoEncoder;

// ---------------------------------------------------------------------------
// Happy-path proto decoders. Each test hands the proto struct to the `*_proto`
// helper directly (scanner precedent: src/scanner/common/decoders_tests.rs).
// ---------------------------------------------------------------------------

#[test]
fn decode_historical_data_proto_works() {
    let proto_msg = crate::proto::HistoricalData {
        req_id: Some(1),
        historical_data_bars: vec![
            crate::proto::HistoricalDataBar {
                date: Some("1681133400".into()),
                open: Some(185.50),
                high: Some(186.00),
                low: Some(185.00),
                close: Some(185.75),
                volume: Some("1000".into()),
                wap: Some("185.625".into()),
                bar_count: Some(150),
            },
            crate::proto::HistoricalDataBar {
                date: Some("20230411".into()),
                open: Some(186.00),
                high: Some(187.00),
                low: Some(185.50),
                close: Some(186.50),
                volume: Some("2000".into()),
                wap: Some("186.25".into()),
                bar_count: Some(300),
            },
        ],
    };

    let bars = decode_historical_data_proto(proto_msg).unwrap();
    assert_eq!(bars.len(), 2);

    assert_eq!(bars[0].date, BarTimestamp::DateTime(datetime!(2023-04-10 13:30:00 UTC)));
    assert_eq!(bars[0].open, 185.50);
    assert_eq!(bars[0].high, 186.00);
    assert_eq!(bars[0].low, 185.00);
    assert_eq!(bars[0].close, 185.75);
    assert_eq!(bars[0].volume, Some(1000.0));
    assert_eq!(bars[0].wap, Some(185.625));
    assert_eq!(bars[0].count, Some(150));

    assert_eq!(bars[1].open, 186.00);
    assert_eq!(bars[1].date, BarTimestamp::Date(date!(2023 - 04 - 11)));
    assert_eq!(bars[1].count, Some(300));
}

#[test]
fn decode_historical_ticks_last_proto_works() {
    let proto_msg = crate::proto::HistoricalTicksLast {
        req_id: Some(1),
        historical_ticks_last: vec![
            crate::proto::HistoricalTickLast {
                time: Some(1681133400),
                tick_attrib_last: Some(crate::proto::TickAttribLast {
                    past_limit: Some(true),
                    unreported: Some(false),
                }),
                price: Some(11.63),
                size: Some("100".into()),
                exchange: Some("ISLAND".into()),
                special_conditions: Some("O X".into()),
            },
            crate::proto::HistoricalTickLast {
                time: Some(1681133401),
                tick_attrib_last: Some(crate::proto::TickAttribLast {
                    past_limit: Some(false),
                    unreported: Some(true),
                }),
                price: Some(11.73),
                size: Some("50".into()),
                exchange: Some("FINRA".into()),
                special_conditions: Some("I".into()),
            },
        ],
        is_done: Some(true),
    };

    let (ticks, done) = decode_historical_ticks_last_proto(proto_msg).unwrap();
    assert!(done);
    assert_eq!(ticks.len(), 2);

    assert_eq!(ticks[0].time, datetime!(2023-04-10 13:30:00 UTC));
    assert!(ticks[0].attributes.past_limit);
    assert!(!ticks[0].attributes.unreported);
    assert_eq!(ticks[0].price, 11.63);
    assert_eq!(ticks[0].size, 100.0);
    assert_eq!(ticks[0].exchange, "ISLAND");
    assert_eq!(ticks[0].special_conditions, "O X");

    assert_eq!(ticks[1].time, datetime!(2023-04-10 13:30:01 UTC));
    assert!(!ticks[1].attributes.past_limit);
    assert!(ticks[1].attributes.unreported);
    assert_eq!(ticks[1].size, 50.0);
    assert_eq!(ticks[1].exchange, "FINRA");
}

#[test]
fn decode_head_timestamp_proto_works() {
    let proto_msg = crate::proto::HeadTimestamp {
        req_id: Some(1),
        head_timestamp: Some("1609459200".into()),
    };

    let result = decode_head_timestamp_proto(proto_msg).unwrap();
    assert_eq!(result, OffsetDateTime::from_unix_timestamp(1609459200).unwrap());
}

#[test]
fn decode_historical_ticks_proto_works() {
    let proto_msg = crate::proto::HistoricalTicks {
        req_id: Some(1),
        historical_ticks: vec![
            crate::proto::HistoricalTick {
                time: Some(1681133400),
                price: Some(150.0),
                size: Some("100".into()),
            },
            crate::proto::HistoricalTick {
                time: Some(1681133401),
                price: Some(150.5),
                size: Some("200".into()),
            },
        ],
        is_done: Some(false),
    };

    let (ticks, done) = decode_historical_ticks_proto(proto_msg).unwrap();
    assert_eq!(ticks.len(), 2);
    assert!(!done);
    assert_eq!(ticks[0].time, datetime!(2023-04-10 13:30:00 UTC));
    assert_eq!(ticks[0].price, 150.0);
}

#[test]
fn decode_historical_ticks_bid_ask_proto_works() {
    let proto_msg = crate::proto::HistoricalTicksBidAsk {
        req_id: Some(1),
        historical_ticks_bid_ask: vec![crate::proto::HistoricalTickBidAsk {
            time: Some(1681133400),
            tick_attrib_bid_ask: Some(crate::proto::TickAttribBidAsk {
                bid_past_low: Some(true),
                ask_past_high: Some(false),
            }),
            price_bid: Some(149.0),
            price_ask: Some(151.0),
            size_bid: Some("100".into()),
            size_ask: Some("200".into()),
        }],
        is_done: Some(true),
    };

    let (ticks, done) = decode_historical_ticks_bid_ask_proto(proto_msg).unwrap();
    assert_eq!(ticks.len(), 1);
    assert!(done);
    assert_eq!(ticks[0].time, datetime!(2023-04-10 13:30:00 UTC));
    assert!(ticks[0].attributes.bid_past_low);
    assert!(!ticks[0].attributes.ask_past_high);
    assert_eq!(ticks[0].price_bid, 149.0);
    assert_eq!(ticks[0].price_ask, 151.0);
    assert_eq!(ticks[0].size_bid, 100.0);
    assert_eq!(ticks[0].size_ask, 200.0);
}

#[test]
fn decode_histogram_data_proto_works() {
    let proto_msg = crate::proto::HistogramData {
        req_id: Some(1),
        histogram_data_entries: vec![
            crate::proto::HistogramDataEntry {
                price: Some(100.5),
                size: Some("50".into()),
            },
            crate::proto::HistogramDataEntry {
                price: Some(101.0),
                size: Some("75".into()),
            },
        ],
    };

    let result = decode_histogram_data_proto(proto_msg).unwrap();
    assert_eq!(result.len(), 2);
    assert_eq!(result[0].price, 100.5);
    assert_eq!(result[0].size, Some(50.0));
    assert_eq!(result[1].price, 101.0);
    assert_eq!(result[1].size, Some(75.0));
}

#[test]
fn decode_historical_data_end_proto_works() {
    // Instrument-timezone rendering, distinct start/end.
    let proto_msg = crate::proto::HistoricalDataEnd {
        req_id: Some(1),
        start_date_str: Some("20260101 09:30:00 US/Eastern".into()),
        end_date_str: Some("20260105 16:00:00 US/Eastern".into()),
    };

    let (start, end) = decode_historical_data_end_proto(proto_msg).unwrap();
    assert!(start < end);
    assert_eq!(start.year(), 2026);
    assert_eq!(end.year(), 2026);
}

#[test]
fn decode_historical_data_end_accepted_renderings() {
    // Every captured rendering: instrument timezone (wall clock + zone, zone may
    // contain spaces) and the UTC format from a 10.50 gateway (#808); Unix seconds
    // and a bare date (as midnight UTC) from TWS 10.54 (#1620).
    let cases = [
        ("1797622800", datetime!(2026-12-18 19:40:00 UTC)),
        ("20261224", datetime!(2026-12-24 00:00:00 UTC)),
        (" 20261224 ", datetime!(2026-12-24 00:00:00 UTC)),
        ("20260101 09:30:00 US/Eastern", datetime!(2026-01-01 14:30:00 UTC)),
        ("20260101 09:30:00 China Standard Time", datetime!(2026-01-01 01:30:00 UTC)),
        ("20260101 09:30:00 UTC", datetime!(2026-01-01 09:30:00 UTC)),
        ("20260101-09:30:00", datetime!(2026-01-01 09:30:00 UTC)),
        (" 20260101-09:30:00 ", datetime!(2026-01-01 09:30:00 UTC)),
    ];

    for (rendering, expected) in cases {
        let proto_msg = crate::proto::HistoricalDataEnd {
            req_id: Some(1),
            start_date_str: Some(rendering.into()),
            end_date_str: Some(rendering.into()),
        };

        let (start, end) = decode_historical_data_end_proto(proto_msg).unwrap();
        assert_eq!(start, expected, "rendering: {rendering:?}");
        assert_eq!(end, start, "rendering: {rendering:?}");
    }
}

#[test]
fn decode_historical_data_end_epoch_seconds() {
    let proto_msg = crate::proto::HistoricalDataEnd {
        req_id: Some(9002),
        start_date_str: Some("1797622800".into()),
        end_date_str: Some("1797623040".into()),
    };

    let (start, end) = decode_historical_data_end_proto(proto_msg).unwrap();
    assert_eq!(start, datetime!(2026-12-18 19:40:00 UTC));
    assert_eq!(end, datetime!(2026-12-18 19:44:00 UTC));
}

#[test]
fn decode_historical_data_end_rejected_renderings() {
    // Unverified shapes fail loudly instead of being resolved in a guessed zone
    // (#904). A malformed clock is a parse error;
    // only a well-formed clock with an unknown zone is UnsupportedTimeZone, and the
    // error carries the whole zone name.
    // (rendering, the text `Error::Parse` reports in `value`)
    let parse_errors = [
        ("", ""),
        ("999999999999999999999999", "999999999999999999999999"),
        ("9223372036854775807", "9223372036854775807"),
        ("1234567", "1234567"),
        ("20261318", "20261318"),
        ("20260101 09:30:00", "20260101 09:30:00"),
        ("20260101  09:30:00 US/Eastern", ""),
        ("2026-01-01 09:30:00", "2026-01-01 09:30:00"),
        ("2026-01-01 09:30:00 UTC", "2026-01-01"),
        ("20260101 09:30:00.0 US/Eastern", "09:30:00.0"),
        ("20260101 09:30 US/Eastern", "09:30"),
        ("20260101-09:30", "20260101-09:30"),
        ("20260101-09:30:00Z", "20260101-09:30:00Z"),
    ];
    for (rendering, expected) in parse_errors {
        let err = super::parse_historical_data_end_timestamp(rendering).unwrap_err();
        assert!(
            matches!(err, Error::Parse { ref value, .. } if value == expected),
            "rendering: {rendering:?} -> {err:?}"
        );
    }

    let err = super::parse_historical_data_end_timestamp("20260101 09:30:00 Bogus Standard Time").unwrap_err();
    assert!(
        matches!(err, Error::UnsupportedTimeZone(ref name) if name == "Bogus Standard Time"),
        "{err:?}"
    );
}

#[test]
fn decode_historical_schedule_proto_works() {
    let proto_msg = crate::proto::HistoricalSchedule {
        req_id: Some(1),
        start_date_time: Some("20260101-09:30:00".into()),
        end_date_time: Some("20260105-16:00:00".into()),
        time_zone: Some("US/Eastern".into()),
        historical_sessions: vec![crate::proto::HistoricalSession {
            start_date_time: Some("20260102-09:30:00".into()),
            end_date_time: Some("20260102-16:00:00".into()),
            ref_date: Some("20260102".into()),
        }],
    };

    let result = decode_historical_schedule_proto(proto_msg).unwrap();
    assert_eq!(result.time_zone, "US/Eastern");
    assert_eq!(result.sessions.len(), 1);
    assert_eq!(result.sessions[0].reference, date!(2026 - 01 - 02));
}

#[test]
fn decode_historical_schedule_rejects_malformed_session_times() {
    let schedule = |start: &str, ref_date: &str| crate::proto::HistoricalSchedule {
        req_id: Some(1),
        start_date_time: Some("20260101-09:30:00".into()),
        end_date_time: Some("20260105-16:00:00".into()),
        time_zone: Some("US/Eastern".into()),
        historical_sessions: vec![crate::proto::HistoricalSession {
            start_date_time: Some(start.into()),
            end_date_time: Some("20260102-16:00:00".into()),
            ref_date: Some(ref_date.into()),
        }],
    };

    let err = decode_historical_schedule_proto(schedule("20260102 09:30:00", "20260102")).unwrap_err();
    assert!(matches!(err, Error::Parse { ref value, .. } if value == "20260102 09:30:00"), "{err:?}");

    let err = decode_historical_schedule_proto(schedule("20260102-09:30:00", "2026-01-02")).unwrap_err();
    assert!(matches!(err, Error::Parse { ref value, .. } if value == "2026-01-02"), "{err:?}");
}

#[test]
fn decode_historical_schedule_unknown_timezone_errors() {
    // Gateway sends an unmappable timezone — must surface as Error::UnsupportedTimeZone.
    let proto_msg = crate::proto::HistoricalSchedule {
        req_id: Some(1),
        start_date_time: Some("20230414-09:30:00".into()),
        end_date_time: Some("20230414-16:00:00".into()),
        time_zone: Some("Bogus Standard Time".into()),
        historical_sessions: vec![],
    };

    let err = decode_historical_schedule_proto(proto_msg).expect_err("unknown tz must error");
    assert!(matches!(err, Error::UnsupportedTimeZone(ref name) if name == "Bogus Standard Time"));
    let rendered = err.to_string();
    assert!(rendered.contains("Bogus Standard Time"), "missing tz name: {rendered}");
    assert!(
        rendered.contains("register_timezone_alias"),
        "missing programmatic-fix pointer: {rendered}"
    );
    assert!(rendered.contains("IBAPI_TIMEZONE_ALIASES"), "missing env-var pointer: {rendered}");
}

#[test]
fn decode_historical_data_update_proto_works() {
    let proto_msg = crate::proto::HistoricalDataUpdate {
        req_id: Some(1),
        historical_data_bar: Some(crate::proto::HistoricalDataBar {
            date: Some("1681133400".into()), // unix timestamp
            open: Some(150.0),
            high: Some(151.0),
            low: Some(149.5),
            close: Some(150.75),
            volume: Some("1000".into()),
            wap: Some("150.5".into()),
            bar_count: Some(42),
        }),
    };

    let result = decode_historical_data_update_proto(proto_msg).unwrap();
    assert_eq!(result.open, 150.0);
    assert_eq!(result.high, 151.0);
    assert_eq!(result.low, 149.5);
    assert_eq!(result.close, 150.75);
    assert_eq!(result.volume, Some(1000.0));
    assert_eq!(result.wap, Some(150.5));
    assert_eq!(result.count, Some(42));
    assert_eq!(result.date, BarTimestamp::DateTime(datetime!(2023-04-10 13:30:00 UTC)));
}

#[test]
fn decode_historical_data_update_proto_missing_bar_is_parse_error() {
    let proto_msg = crate::proto::HistoricalDataUpdate {
        req_id: Some(1),
        historical_data_bar: None,
    };

    assert_missing_field(
        decode_historical_data_update_proto(proto_msg),
        "historical_data_bar",
        "HistoricalDataUpdate",
    );
}

/// A bar without a parsable `date` is a parse error on both decode paths.
/// Previously it decoded as a bar dated `OffsetDateTime::UNIX_EPOCH`.
#[test]
fn decode_historical_data_bar_rejects_missing_or_malformed_date() {
    let bar = |date: Option<&str>| crate::proto::HistoricalDataBar {
        date: date.map(Into::into),
        ..Default::default()
    };
    let batch = |date| {
        decode_historical_data_proto(crate::proto::HistoricalData {
            req_id: Some(1),
            historical_data_bars: vec![bar(date)],
        })
    };
    let update = |date| {
        decode_historical_data_update_proto(crate::proto::HistoricalDataUpdate {
            req_id: Some(1),
            historical_data_bar: Some(bar(date)),
        })
    };

    assert_missing_field(batch(None), "date", "HistoricalDataBar");
    assert_missing_field(update(None), "date", "HistoricalDataBar");

    for malformed in ["abc", "20231345", "2023-01-01", ""] {
        for (path, result) in [
            ("batch", batch(Some(malformed)).map(|_| ())),
            ("update", update(Some(malformed)).map(|_| ())),
        ] {
            match result {
                Err(Error::Parse { value, .. }) => assert_eq!(value, malformed, "{path} path should carry the offending date"),
                other => panic!("{path} path: expected Error::Parse for {malformed:?}, got {other:?}"),
            }
        }
    }
}

#[test]
fn decode_historical_data_update_proto_missing_count_is_none() {
    let proto_msg = crate::proto::HistoricalDataUpdate {
        req_id: Some(1),
        historical_data_bar: Some(crate::proto::HistoricalDataBar {
            date: Some("20230101".into()),
            ..Default::default()
        }),
    };

    let result = decode_historical_data_update_proto(proto_msg).unwrap();
    assert_eq!(result.count, None);
}

// ---------------------------------------------------------------------------
// Public-wrapper guards. Each `decode_X(message)` rejects text framing with
// `Error::UnexpectedWireFormat` via `require_proto()` — scanner precedent #532.
// ---------------------------------------------------------------------------

#[test]
fn decode_historical_data_rejects_text_framing() {
    assert_rejects_text_framing(
        IncomingMessages::HistoricalData,
        "17\09000\01\020230413\0182.94\0186.50\0180.94\0185.90\0948837.22\0184.869\0324891\0",
        decode_historical_data,
    );
}

#[test]
fn decode_historical_data_end_rejects_text_framing() {
    assert_rejects_text_framing(
        IncomingMessages::HistoricalDataEnd,
        "108\09000\020230315 09:30:00 UTC\020230315 10:30:00 UTC\0",
        decode_historical_data_end,
    );
}

#[test]
fn decode_historical_data_update_rejects_text_framing() {
    assert_rejects_text_framing(
        IncomingMessages::HistoricalDataUpdate,
        "90\09000\0-1\01681133400\0185.50\0186.00\0185.00\0185.75\01000.5\0185.625\0150\0",
        decode_historical_data_update,
    );
}

#[test]
fn decode_historical_ticks_mid_point_rejects_text_framing() {
    assert_rejects_text_framing(
        IncomingMessages::HistoricalTick,
        "96\09000\01\01681133398\00\091.36\00\01\0",
        decode_historical_ticks_mid_point,
    );
}

#[test]
fn decode_historical_ticks_bid_ask_rejects_text_framing() {
    assert_rejects_text_framing(
        IncomingMessages::HistoricalTickBidAsk,
        "97\09000\01\01681133399\00\011.63\011.83\02800\0100\01\0",
        decode_historical_ticks_bid_ask,
    );
}

#[test]
fn decode_historical_ticks_last_rejects_text_framing() {
    assert_rejects_text_framing(
        IncomingMessages::HistoricalTickLast,
        "98\09000\01\01681133400\00\011.63\024547\0ISLAND\0 O X\01\0",
        decode_historical_ticks_last,
    );
}

// === decimal wire fields are routed through parse_optional_decimal (issue #716) ===
//
// Bar volume and wap are still plain f64; the tick and histogram sizes below
// are Option<f64>.

/// The builder stringifies an f64, so a malformed wire value needs raw proto.
fn historical_data_proto(volume: &str) -> crate::proto::HistoricalData {
    crate::proto::HistoricalData {
        req_id: Some(9000),
        historical_data_bars: vec![crate::proto::HistoricalDataBar {
            date: Some("20230101".into()),
            open: Some(100.0),
            high: Some(101.0),
            low: Some(99.0),
            close: Some(100.5),
            volume: Some(volume.into()),
            wap: Some("100.25".into()),
            bar_count: Some(10),
        }],
    }
}

#[test]
fn decode_historical_data_proto_rejects_malformed_volume() {
    assert_decimal_parse_error(super::decode_historical_data_proto(historical_data_proto("abc")), "abc");
}

#[test]
fn decode_historical_data_proto_preserves_fractional_volume() {
    let p = historical_data_response()
        .bar(
            historical_data_daily_bar("20230101")
                .ohlc(100.0, 101.0, 99.0, 100.5)
                .volume(0.5)
                .wap(100.25)
                .count(10),
        )
        .to_proto();

    let bars = super::decode_historical_data_proto(p).unwrap();
    assert_eq!(bars[0].volume, Some(0.5));
}

/// TWS sends `-1` for volume, WAP and count on a bar type without trade data (MIDPOINT, BID,
/// ASK, BID_ASK; live, server 226). The value matrix is pinned on `decode_bar_trade_fields`.
#[test]
fn decode_historical_data_proto_sentinel_is_none() {
    let p = historical_data_response()
        .bar(historical_data_daily_bar("20230101").volume(-1.0).wap(-1.0).count(-1))
        .to_proto();

    let bars = super::decode_historical_data_proto(p).unwrap();
    assert_eq!((bars[0].volume, bars[0].wap, bars[0].count), (None, None, None));
}

#[test]
fn decode_historical_data_update_proto_rejects_malformed_volume() {
    let p = crate::proto::HistoricalDataUpdate {
        req_id: Some(9000),
        historical_data_bar: Some(crate::proto::HistoricalDataBar {
            date: Some("20230101".into()),
            volume: Some("abc".into()),
            ..Default::default()
        }),
    };

    assert_decimal_parse_error(super::decode_historical_data_update_proto(p), "abc");
}

// === histogram sizes preserve fractional wire values (issue #716; tick sizes: market_data/common/decoders_tests.rs) ===
//
// These are the regression the issue reports: under the old `i32` typing a wire
// value of "0.5" failed `parse::<i32>()` and silently decoded as 0.

#[test]
fn decode_histogram_data_proto_preserves_fractional_size() {
    let p = histogram_data_response().entry(histogram_entry(125.5, 0.5)).to_proto();

    let entries = super::decode_histogram_data_proto(p).unwrap();
    assert_eq!(entries[0].size, Some(0.5));
}

// --- malformed sizes ---

#[test]
fn decode_histogram_data_proto_rejects_malformed_size() {
    let p = histogram_data_response()
        .entry(histogram_entry(125.5, 0.0).size_wire(Some("abc")))
        .to_proto();

    assert_decimal_parse_error(super::decode_histogram_data_proto(p), "abc");
}

/// `HistoricalDataEnd` echoes the requested window, and the schedule decoder
/// carries the same wall-clock shape; an edge inside a DST fold or gap used to
/// panic in `OffsetResult::unwrap`. The fold/gap policy itself is pinned in
/// `common::timezone` tests; this checks both entry points reach it.
#[test]
fn window_edge_in_dst_fold_or_gap_decodes() {
    // The live input from #790 (2026-08-29 04:40Z, NVDA daily bars, 300 days,
    // keepUpToDate): IB echoed the window start 300 days back, inside the
    // 2025-11-02 fold hour.
    let proto_msg = crate::proto::HistoricalDataEnd {
        req_id: Some(1),
        start_date_str: Some("20251102 01:40:26 US/Eastern".into()),
        end_date_str: Some("20260829 04:33:35 US/Eastern".into()),
    };
    let (start, end) = decode_historical_data_end_proto(proto_msg).expect("fold resolves");
    assert_eq!(start, datetime!(2025-11-02 05:40:26 UTC), "fold takes the earlier (EDT) offset");
    assert_eq!(end, datetime!(2026-08-29 08:33:35 UTC));

    // A gap reading is pushed forward, not rejected — rejecting it discarded the bars.
    let gap = super::parse_historical_data_end_timestamp("20260308 02:30:00 US/Eastern").expect("gap resolves");
    assert_eq!(gap, datetime!(2026-03-08 07:30:00 UTC));

    let tz = time_tz::timezones::get_by_name("US/Eastern").expect("tz");
    let fold = super::parse_schedule_date_time("20251102-01:30:00", tz).expect("fold resolves");
    assert_eq!(fold, datetime!(2025-11-02 05:30:00 UTC));
    let gap = super::parse_schedule_date_time("20260308-02:30:00", tz).expect("gap resolves");
    assert_eq!(gap, datetime!(2026-03-08 07:30:00 UTC));
}

#[test]
fn historical_tick_decoders_reject_invalid_wire_times() {
    for time in [None, Some(i64::MAX)] {
        let bid_ask = crate::proto::HistoricalTicksBidAsk {
            historical_ticks_bid_ask: vec![crate::proto::HistoricalTickBidAsk { time, ..Default::default() }],
            ..Default::default()
        };
        let last = crate::proto::HistoricalTicksLast {
            historical_ticks_last: vec![crate::proto::HistoricalTickLast { time, ..Default::default() }],
            ..Default::default()
        };
        let midpoint = crate::proto::HistoricalTicks {
            historical_ticks: vec![crate::proto::HistoricalTick { time, ..Default::default() }],
            ..Default::default()
        };

        for result in [
            super::decode_historical_ticks_bid_ask_proto(bid_ask).map(|_| ()),
            super::decode_historical_ticks_last_proto(last).map(|_| ()),
            super::decode_historical_ticks_proto(midpoint).map(|_| ()),
        ] {
            assert!(
                matches!(result, Err(crate::Error::Parse { field: Some("time"), .. })),
                "wire time {time:?}: {result:?}"
            );
        }
    }
}
