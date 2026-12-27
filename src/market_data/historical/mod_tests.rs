use super::*;

#[test]
fn what_to_show_to_string() {
    assert_eq!("TRADES", WhatToShow::Trades.to_string());
    assert_eq!("MIDPOINT", WhatToShow::MidPoint.to_string());
    assert_eq!("BID", WhatToShow::Bid.to_string());
    assert_eq!("ASK", WhatToShow::Ask.to_string());
    assert_eq!("BID_ASK", WhatToShow::BidAsk.to_string());
    assert_eq!("AGGTRADES", WhatToShow::AggTrades.to_string());
    assert_eq!("HISTORICAL_VOLATILITY", WhatToShow::HistoricalVolatility.to_string());
    assert_eq!("OPTION_IMPLIED_VOLATILITY", WhatToShow::OptionImpliedVolatility.to_string());
    assert_eq!("FEE_RATE", WhatToShow::FeeRate.to_string());
    assert_eq!("SCHEDULE", WhatToShow::Schedule.to_string());
    assert_eq!("ADJUSTED_LAST", WhatToShow::AdjustedLast.to_string());
}

#[test]
fn what_to_show_parse() {
    for (text, expected) in [
        ("TRADES", WhatToShow::Trades),
        ("MIDPOINT", WhatToShow::MidPoint),
        ("BID", WhatToShow::Bid),
        ("ASK", WhatToShow::Ask),
        ("BID_ASK", WhatToShow::BidAsk),
        ("AGGTRADES", WhatToShow::AggTrades),
        ("HISTORICAL_VOLATILITY", WhatToShow::HistoricalVolatility),
        ("OPTION_IMPLIED_VOLATILITY", WhatToShow::OptionImpliedVolatility),
        ("FEE_RATE", WhatToShow::FeeRate),
        ("SCHEDULE", WhatToShow::Schedule),
        ("ADJUSTED_LAST", WhatToShow::AdjustedLast),
    ] {
        assert_eq!(text.parse::<WhatToShow>().unwrap(), expected, "{text}");
    }
}

/// `(variant, wire text, 5.x variant name)` for every variant, written independently of the
/// `Display` and `FromStr` matches.
const BAR_SIZES: [(BarSize, &str, &str); 22] = [
    (BarSize::Sec, "1 secs", "Sec"),
    (BarSize::Sec5, "5 secs", "Sec5"),
    (BarSize::Sec10, "10 secs", "Sec10"),
    (BarSize::Sec15, "15 secs", "Sec15"),
    (BarSize::Sec30, "30 secs", "Sec30"),
    (BarSize::Min, "1 min", "Min"),
    (BarSize::Min2, "2 mins", "Min2"),
    (BarSize::Min3, "3 mins", "Min3"),
    (BarSize::Min4, "4 mins", "Min4"),
    (BarSize::Min5, "5 mins", "Min5"),
    (BarSize::Min10, "10 mins", "Min10"),
    (BarSize::Min15, "15 mins", "Min15"),
    (BarSize::Min20, "20 mins", "Min20"),
    (BarSize::Min30, "30 mins", "Min30"),
    (BarSize::Hour, "1 hour", "Hour"),
    (BarSize::Hour2, "2 hours", "Hour2"),
    (BarSize::Hour3, "3 hours", "Hour3"),
    (BarSize::Hour4, "4 hours", "Hour4"),
    (BarSize::Hour8, "8 hours", "Hour8"),
    (BarSize::Day, "1 day", "Day"),
    (BarSize::Week, "1 week", "Week"),
    (BarSize::Month, "1 month", "Month"),
];

/// IB paces bars of 30 seconds or smaller: exactly the sizes whose wire text is in seconds.
#[test]
fn bar_size_is_paced_for_second_sizes_only() {
    for (bar_size, wire, _) in BAR_SIZES {
        assert_eq!(bar_size.is_paced(), wire.ends_with("secs"), "{wire}");
    }
}

/// Exhaustive, so a new variant fails to compile here until it gets a `BAR_SIZES` row.
fn bar_size_index(bar_size: BarSize) -> usize {
    match bar_size {
        BarSize::Sec => 0,
        BarSize::Sec5 => 1,
        BarSize::Sec10 => 2,
        BarSize::Sec15 => 3,
        BarSize::Sec30 => 4,
        BarSize::Min => 5,
        BarSize::Min2 => 6,
        BarSize::Min3 => 7,
        BarSize::Min4 => 8,
        BarSize::Min5 => 9,
        BarSize::Min10 => 10,
        BarSize::Min15 => 11,
        BarSize::Min20 => 12,
        BarSize::Min30 => 13,
        BarSize::Hour => 14,
        BarSize::Hour2 => 15,
        BarSize::Hour3 => 16,
        BarSize::Hour4 => 17,
        BarSize::Hour8 => 18,
        BarSize::Day => 19,
        BarSize::Week => 20,
        BarSize::Month => 21,
    }
}

#[test]
fn bar_size_table_covers_every_variant() {
    for (i, (bar_size, _, _)) in BAR_SIZES.iter().enumerate() {
        assert_eq!(bar_size_index(*bar_size), i, "{bar_size:?} row out of place");
    }
}

#[test]
fn bar_size_round_trips_its_wire_text() {
    use crate::common::test_utils::wire_enum::check_serde_form;

    for (bar_size, wire, name) in BAR_SIZES {
        assert_eq!(bar_size.to_string(), wire, "Display for {bar_size:?}");
        assert_eq!(bar_size.to_field(), wire, "ToField for {bar_size:?}");
        check_serde_form(&bar_size, serde_json::json!(wire));
        // FromStr is case-insensitive on both the wire text and the 5.x variant name, so 5.x
        // JSON (`"Min5"`) still loads.
        for input in [
            wire.to_string(),
            wire.to_uppercase(),
            name.to_string(),
            name.to_uppercase(),
            name.to_lowercase(),
        ] {
            assert_eq!(input.parse::<BarSize>().unwrap(), bar_size, "FromStr({input})");
        }
        assert_eq!(
            serde_json::from_value::<BarSize>(serde_json::json!(name)).unwrap(),
            bar_size,
            "5.x JSON {name}"
        );
    }
    assert!("5 minutes".parse::<BarSize>().is_err());
    assert!(serde_json::from_str::<BarSize>("\"\"").is_err());
}

#[test]
fn what_to_show_serde_is_the_wire_string() {
    use crate::common::test_utils::wire_enum::check_serde_form;

    check_serde_form(&WhatToShow::BidAsk, serde_json::json!("BID_ASK"));
    check_serde_form(&WhatToShow::AdjustedLast, serde_json::json!("ADJUSTED_LAST"));
    // The 5.x variant name is not a wire string.
    assert!(serde_json::from_str::<WhatToShow>("\"BidAsk\"").is_err());
}

#[test]
fn duration() {
    assert_eq!(Duration::SECOND.to_field(), "1 S");
    assert_eq!(Duration::DAY.to_field(), "1 D");
    assert_eq!(Duration::WEEK.to_field(), "1 W");
    assert_eq!(Duration::MONTH.to_field(), "1 M");
    assert_eq!(Duration::YEAR.to_field(), "1 Y");

    assert_eq!(2.seconds().to_field(), "2 S");
    assert_eq!(3.days().to_field(), "3 D");
    assert_eq!(4.weeks().to_field(), "4 W");
    assert_eq!(5.months().to_field(), "5 M");
    assert_eq!(6.years().to_field(), "6 Y");
}

#[test]
fn duration_parse() {
    assert_eq!("1 S".parse::<Duration>().unwrap(), Duration::seconds(1));
    assert_eq!("2 D".parse::<Duration>().unwrap(), Duration::days(2));
    assert_eq!("3 W".parse::<Duration>().unwrap(), Duration::weeks(3));
    assert_eq!("4 M".parse::<Duration>().unwrap(), Duration::months(4));
    assert_eq!("5 Y".parse::<Duration>().unwrap(), Duration::years(5));

    // Each rejection is a `ValidationError::InvalidField` carrying the whole input.
    for (input, reason) in [
        ("", "empty"),
        ("1S", "needs a space between count and unit"),
        ("1 X", "unit is not S, D, W, M or Y"),
        ("abc S", "count: invalid digit found in string"),
        ("0 D", "count must be positive"),
        ("-1 S", "count must be positive"),
    ] {
        let expected = ValidationError::InvalidField {
            field: "Duration",
            value: input.to_owned(),
            reason: reason.to_owned(),
        };
        assert_eq!(input.parse::<Duration>(), Err(expected), "{input:?}");
    }
}

#[test]
fn parameter_parse_errors_name_the_input() {
    let cases = [
        (
            "invalid".parse::<BarSize>().unwrap_err(),
            r#"Invalid BarSize "invalid": expected wire text such as "5 mins" or a variant name such as MIN5"#,
        ),
        (
            "invalid".parse::<WhatToShow>().unwrap_err(),
            r#"Invalid WhatToShow "invalid": expected a wire code such as TRADES or BID_ASK"#,
        ),
        (
            "1 X".parse::<Duration>().unwrap_err(),
            r#"Invalid Duration "1 X": unit is not S, D, W, M or Y"#,
        ),
    ];
    for (error, expected) in cases {
        assert_eq!(error.to_string(), expected);
    }
}

#[test]
fn bar_timestamp_from_str_date() {
    let ts: BarTimestamp = "20230411".parse().unwrap();
    assert_eq!(ts, BarTimestamp::Date(time::macros::date!(2023 - 04 - 11)));
    assert!(ts.is_date());
    assert!(!ts.is_date_time());
}

#[test]
fn bar_timestamp_from_str_datetime() {
    let ts: BarTimestamp = "1681133400".parse().unwrap();
    assert_eq!(ts, BarTimestamp::DateTime(time::macros::datetime!(2023-04-10 13:30:00 UTC)));
    assert!(ts.is_date_time());
    assert!(!ts.is_date());
}

#[test]
fn bar_timestamp_from_str_invalid() {
    assert!("not-a-date".parse::<BarTimestamp>().is_err());
    assert!("".parse::<BarTimestamp>().is_err());
}

#[test]
fn bar_timestamp_display_roundtrip_date() {
    let ts = BarTimestamp::Date(time::macros::date!(2023 - 04 - 11));
    assert_eq!(ts.to_string(), "20230411");
    let round_tripped: BarTimestamp = ts.to_string().parse().unwrap();
    assert_eq!(round_tripped, ts);
}

#[test]
fn bar_timestamp_display_roundtrip_datetime() {
    let dt = time::macros::datetime!(2023-04-10 13:30:00 UTC);
    let ts = BarTimestamp::DateTime(dt);
    assert_eq!(ts.to_string(), "1681133400");
    let round_tripped: BarTimestamp = ts.to_string().parse().unwrap();
    assert_eq!(round_tripped, ts);
}

#[test]
fn bar_timestamp_from_date() {
    let d = time::macros::date!(2023 - 04 - 11);
    let ts: BarTimestamp = d.into();
    assert_eq!(ts, BarTimestamp::Date(d));
}

#[test]
fn bar_timestamp_from_offset_date_time() {
    let dt = time::macros::datetime!(2023-04-10 13:30:00 UTC);
    let ts: BarTimestamp = dt.into();
    assert_eq!(ts, BarTimestamp::DateTime(dt));
}

#[test]
fn bar_timestamp_ord_same_variant() {
    let a = BarTimestamp::Date(time::macros::date!(2023 - 04 - 10));
    let b = BarTimestamp::Date(time::macros::date!(2023 - 04 - 11));
    assert!(a < b);

    let c = BarTimestamp::DateTime(time::macros::datetime!(2023-04-10 13:00:00 UTC));
    let d = BarTimestamp::DateTime(time::macros::datetime!(2023-04-10 14:00:00 UTC));
    assert!(c < d);
}

#[test]
fn bar_timestamp_ord_cross_variant() {
    let date = BarTimestamp::Date(time::macros::date!(2023 - 04 - 11));
    let before = BarTimestamp::DateTime(time::macros::datetime!(2023-04-10 23:59:59 UTC));
    let after = BarTimestamp::DateTime(time::macros::datetime!(2023-04-11 00:00:01 UTC));
    assert!(before < date);
    assert!(date < after);
}

#[test]
fn bar_timestamp_sort() {
    let mut timestamps = [
        BarTimestamp::DateTime(time::macros::datetime!(2023-04-11 12:00:00 UTC)),
        BarTimestamp::Date(time::macros::date!(2023 - 04 - 10)),
        BarTimestamp::DateTime(time::macros::datetime!(2023-04-09 08:00:00 UTC)),
    ];
    timestamps.sort();
    assert_eq!(timestamps[0], BarTimestamp::DateTime(time::macros::datetime!(2023-04-09 08:00:00 UTC)));
    assert_eq!(timestamps[1], BarTimestamp::Date(time::macros::date!(2023 - 04 - 10)));
    assert_eq!(timestamps[2], BarTimestamp::DateTime(time::macros::datetime!(2023-04-11 12:00:00 UTC)));
}

fn trim_bar(date: BarTimestamp) -> Bar {
    Bar {
        date,
        open: 1.0,
        high: 1.0,
        low: 1.0,
        close: 1.0,
        volume: Some(0.0),
        wap: Some(0.0),
        count: Some(0),
    }
}

fn trim_data(dates: &[BarTimestamp]) -> HistoricalData {
    HistoricalData {
        start: time::macros::datetime!(2026-04-01 0:00 UTC),
        end: time::macros::datetime!(2026-05-01 0:00 UTC),
        bars: dates.iter().copied().map(trim_bar).collect(),
    }
}

fn bar_dates(data: &HistoricalData) -> Vec<BarTimestamp> {
    data.bars.iter().map(|bar| bar.date).collect()
}

#[test]
fn trim_to_keeps_start_and_drops_end() {
    use time::macros::datetime;
    let (start, end) = (datetime!(2026-04-15 0:00 UTC), datetime!(2026-04-16 0:00 UTC));
    let dates = [datetime!(2026-04-14 23:59 UTC), start, datetime!(2026-04-15 13:30 UTC), end].map(BarTimestamp::from);

    let trimmed = trim_data(&dates).trim_to(start, end);

    assert_eq!(bar_dates(&trimmed), vec![BarTimestamp::from(start), dates[2]]);
    assert_eq!((trimmed.start, trimmed.end), (start, end));
}

#[test]
fn trim_to_outside_every_bar_is_empty() {
    use time::macros::datetime;
    let (start, end) = (datetime!(2026-04-20 0:00 UTC), datetime!(2026-04-21 0:00 UTC));

    let trimmed = trim_data(&[BarTimestamp::from(datetime!(2026-04-15 13:30 UTC))]).trim_to(start, end);

    assert!(trimmed.bars.is_empty());
    assert_eq!((trimmed.start, trimmed.end), (start, end));
}

#[test]
fn trim_to_containing_every_bar_keeps_them() {
    use time::macros::datetime;
    let dates = [datetime!(2026-04-15 13:30 UTC), datetime!(2026-04-15 19:00 UTC)].map(BarTimestamp::from);
    let data = trim_data(&dates);

    let trimmed = data.clone().trim_to(data.start, data.end);

    assert_eq!(trimmed, data);
}

/// A daily bar's date counts as midnight UTC.
#[test]
fn trim_to_daily_bars() {
    use time::macros::{date, datetime};
    let dates = [date!(2026 - 04 - 14), date!(2026 - 04 - 15), date!(2026 - 04 - 16)].map(BarTimestamp::from);

    let trimmed = trim_data(&dates).trim_to(datetime!(2026-04-15 0:00 UTC), datetime!(2026-04-16 0:00 UTC));

    assert_eq!(bar_dates(&trimmed), vec![BarTimestamp::from(date!(2026 - 04 - 15))]);
}

/// A weekly bar is dated its period's Friday, so a `start` earlier that week keeps it, and a
/// `start` after midnight UTC on that Friday drops it.
#[test]
fn trim_to_weekly_bar_dated_period_end() {
    use time::macros::{date, datetime};
    let fridays = [date!(2026 - 11 - 13), date!(2026 - 11 - 20)].map(BarTimestamp::from);
    let end = datetime!(2026-11-23 0:00 UTC);

    let from_wednesday = trim_data(&fridays).trim_to(datetime!(2026-11-18 0:00 UTC), end);
    assert_eq!(bar_dates(&from_wednesday), vec![BarTimestamp::from(date!(2026 - 11 - 20))]);

    let from_friday_noon = trim_data(&fridays).trim_to(datetime!(2026-11-20 12:00 UTC), end);
    assert_eq!(bar_dates(&from_friday_noon), Vec::<BarTimestamp>::new());
}

// Destructures every field without `..`, so a new field fails to compile here until its
// default is chosen.
#[test]
fn bar_default_is_zero_at_epoch_with_no_trade_data() {
    let Bar {
        date,
        open,
        high,
        low,
        close,
        volume,
        wap,
        count,
    } = Bar::default();
    assert_eq!(date, BarTimestamp::DateTime(OffsetDateTime::UNIX_EPOCH));
    assert_eq!((open, high, low, close), (0.0, 0.0, 0.0, 0.0));
    assert_eq!((volume, wap, count), (None, None, None));
}

/// Decodes an empty frame of `message_type` as a `TickFrame<T>`: `Ok` for `T`'s
/// own kind, the requested and received kinds for another.
fn tick_frame_kind<T: TickDecoder<T>>(message_type: IncomingMessages) -> Result<(), (WhatToShow, WhatToShow)> {
    let message = crate::common::test_utils::helpers::proto_response(message_type, vec![]);
    let frame = TickFrame::<T>::decode(&DecoderContext::default(), &message).unwrap_or_else(|e| panic!("{message_type:?}: {e:?}"));
    match frame.into_ticks() {
        Ok(_) => Ok(()),
        Err(Error::UnexpectedTickKind { requested, received }) => Err((requested, received)),
        Err(other) => panic!("{message_type:?}: {other:?}"),
    }
}

/// TWS answers a request for a contract without ticks of the requested kind
/// with a frame of another kind and nothing after it, so `TickFrame` reads
/// every kind and reports a mismatch rather than skipping it.
#[test]
fn tick_frame_reports_a_frame_of_another_kind() {
    use IncomingMessages::{HistoricalTick, HistoricalTickBidAsk, HistoricalTickLast};
    use WhatToShow::{BidAsk, MidPoint, Trades};

    let cases = [
        ("last <- last", tick_frame_kind::<TickLast>(HistoricalTickLast), Ok(())),
        ("last <- midpoint", tick_frame_kind::<TickLast>(HistoricalTick), Err((Trades, MidPoint))),
        (
            "last <- bid/ask",
            tick_frame_kind::<TickLast>(HistoricalTickBidAsk),
            Err((Trades, BidAsk)),
        ),
        ("bid/ask <- bid/ask", tick_frame_kind::<TickBidAsk>(HistoricalTickBidAsk), Ok(())),
        (
            "bid/ask <- last",
            tick_frame_kind::<TickBidAsk>(HistoricalTickLast),
            Err((BidAsk, Trades)),
        ),
        (
            "bid/ask <- midpoint",
            tick_frame_kind::<TickBidAsk>(HistoricalTick),
            Err((BidAsk, MidPoint)),
        ),
        ("midpoint <- midpoint", tick_frame_kind::<TickMidpoint>(HistoricalTick), Ok(())),
        (
            "midpoint <- last",
            tick_frame_kind::<TickMidpoint>(HistoricalTickLast),
            Err((MidPoint, Trades)),
        ),
        (
            "midpoint <- bid/ask",
            tick_frame_kind::<TickMidpoint>(HistoricalTickBidAsk),
            Err((MidPoint, BidAsk)),
        ),
    ];
    for (name, actual, expected) in cases {
        assert_eq!(actual, expected, "{name}");
    }
}

/// A frame of another kind keeps its own `done`: the live substitute finishes
/// the request, so dropping the subscription after it writes no cancel.
#[test]
fn tick_frame_of_another_kind_keeps_its_done() {
    use crate::testdata::builders::market_data::{historical_ticks_response, tick_midpoint};
    use crate::testdata::builders::ResponseProtoEncoder;

    for done in [true, false] {
        let message = crate::common::test_utils::helpers::proto_response(
            IncomingMessages::HistoricalTick,
            historical_ticks_response()
                .tick(tick_midpoint(1_795_463_984, 1.09043))
                .done(done)
                .encode_proto(),
        );
        let frame = TickFrame::<TickLast>::decode(&DecoderContext::default(), &message).expect("a frame of another kind decodes");
        assert_eq!(frame.ends_request(), done, "done = {done}");
    }
}

#[test]
fn duration_check_rejects_zero_and_negative() {
    for duration in [Duration::seconds(0), Duration::days(-1), 0.weeks(), (-3).months(), Duration::years(0)] {
        let expected = ValidationError::InvalidField {
            field: "Duration",
            value: duration.to_string(),
            reason: "count must be positive".to_owned(),
        };
        assert_eq!(duration.check(), Err(expected), "{duration}");
    }
    assert_eq!(Duration::DAY.check(), Ok(Duration::DAY));
}

#[test]
fn duration_check_span_rejects_second_bars_over_2000_s() {
    let rejected = [
        Duration::seconds(2001),
        Duration::seconds(86_400),
        Duration::DAY,
        Duration::WEEK,
        Duration::MONTH,
        Duration::YEAR,
    ];
    for duration in rejected {
        let expected = ValidationError::InvalidField {
            field: "Duration",
            value: duration.to_string(),
            reason: "TWS serves at most 2000 S of 1-second bars per request (error 162)".to_owned(),
        };
        assert_eq!(duration.check_span(BarSize::Sec), Err(expected), "{duration}");
    }
    let accepted = [
        (Duration::seconds(30), BarSize::Sec),
        (Duration::seconds(2000), BarSize::Sec),
        (Duration::seconds(86_400), BarSize::Sec5),
        (Duration::days(2), BarSize::Sec5),
        (Duration::YEAR, BarSize::Min),
        (Duration::YEAR, BarSize::Day),
    ];
    for (duration, bar_size) in accepted {
        assert_eq!(duration.check_span(bar_size), Ok(duration), "{duration} of {bar_size} bars");
    }
}

/// `reqHistogramData` takes the unit spelled out; the bar request's `"3 D"` draws 321.
#[test]
fn duration_histogram_period_spells_the_unit_out() {
    let cases = [
        (Duration::seconds(3600), "3600 seconds"),
        (Duration::SECOND, "1 second"),
        (Duration::days(3), "3 days"),
        (Duration::DAY, "1 day"),
        (Duration::weeks(2), "2 weeks"),
        (Duration::WEEK, "1 week"),
        (Duration::months(3), "3 months"),
        (Duration::MONTH, "1 month"),
        (Duration::years(2), "2 years"),
        (Duration::YEAR, "1 year"),
    ];
    for (duration, expected) in cases {
        assert_eq!(duration.histogram_period(), expected, "{duration}");
    }
}

#[test]
fn what_to_show_trades_for_security_type() {
    let cases = [
        (SecurityType::Crypto, Some(WhatToShow::AggTrades)),
        (SecurityType::ForexPair, None),
        (SecurityType::Commodity, None),
        (SecurityType::CFD, None),
        (SecurityType::Stock, Some(WhatToShow::Trades)),
        (SecurityType::Future, Some(WhatToShow::Trades)),
        (SecurityType::Option, Some(WhatToShow::Trades)),
        (SecurityType::FuturesOption, Some(WhatToShow::Trades)),
        (SecurityType::Index, Some(WhatToShow::Trades)),
        (SecurityType::News, None),
        (SecurityType::Unknown("XYZ".into()), None),
        (SecurityType::Bond, Some(WhatToShow::Trades)),
        (SecurityType::ContinuousFuture, Some(WhatToShow::Trades)),
        (SecurityType::Spread, Some(WhatToShow::Trades)),
        (SecurityType::Warrant, Some(WhatToShow::Trades)),
        (SecurityType::MutualFund, Some(WhatToShow::Trades)),
        (SecurityType::StructuredProduct, Some(WhatToShow::Trades)),
        (SecurityType::EventContract, Some(WhatToShow::Trades)),
    ];
    for (security_type, expected) in cases {
        assert_eq!(WhatToShow::trades_for(&security_type), expected, "{security_type:?}");
    }
}

#[test]
fn what_to_show_trades_for_updates_security_type() {
    let cases = [
        (SecurityType::Crypto, Some(WhatToShow::Trades)),
        (SecurityType::ForexPair, None),
        (SecurityType::Commodity, None),
        (SecurityType::CFD, None),
        (SecurityType::Stock, Some(WhatToShow::Trades)),
        (SecurityType::Future, Some(WhatToShow::Trades)),
        (SecurityType::Option, Some(WhatToShow::Trades)),
        (SecurityType::FuturesOption, Some(WhatToShow::Trades)),
        (SecurityType::Index, Some(WhatToShow::Trades)),
        (SecurityType::News, None),
        (SecurityType::Unknown("XYZ".into()), None),
        (SecurityType::Bond, Some(WhatToShow::Trades)),
        (SecurityType::ContinuousFuture, Some(WhatToShow::Trades)),
        (SecurityType::Spread, Some(WhatToShow::Trades)),
        (SecurityType::Warrant, Some(WhatToShow::Trades)),
        (SecurityType::MutualFund, Some(WhatToShow::Trades)),
        (SecurityType::StructuredProduct, Some(WhatToShow::Trades)),
        (SecurityType::EventContract, Some(WhatToShow::Trades)),
    ];
    for (security_type, expected) in cases {
        assert_eq!(WhatToShow::trades_for_updates(&security_type), expected, "{security_type:?}");
    }
}
