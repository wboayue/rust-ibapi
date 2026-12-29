use futures::StreamExt;
use ibapi::contracts::Contract;
use ibapi::market_data::historical::{Bar, BarSize, BarTimestamp, Duration, HistoricalDataFrame, PagingStop, WhatToShow};
use ibapi::market_data::IgnoreSize;
use ibapi::market_data::TradingHours;
use ibapi::subscriptions::SubscriptionItem;
use ibapi::Error;
use ibapi_integration_async::{client_builder, connect, read_to_terminal};
use ibapi_test::ClientId;
use serial_test::serial;
use time::macros::datetime;
use time::OffsetDateTime;

#[tokio::test]
#[serial(historical)]
async fn head_timestamp_stock() {
    let client_id = ClientId::get();
    let client = connect(&client_id).await;

    let contract = Contract::stock("AAPL").build();
    let ts = client
        .head_timestamp(&contract, WhatToShow::Trades, TradingHours::Regular)
        .await
        .expect("head_timestamp failed");

    let now = time::OffsetDateTime::now_utc();
    assert!(ts.year() <= now.year(), "head timestamp should be in the past");
}

#[tokio::test]
#[serial(historical)]
async fn head_timestamp_forex() {
    let client_id = ClientId::get();
    let client = connect(&client_id).await;

    let contract = Contract::forex("EUR", "USD").build();
    let ts = client
        .head_timestamp(&contract, WhatToShow::MidPoint, TradingHours::Extended)
        .await
        .expect("head_timestamp failed");

    assert!(ts.year() > 2000, "head timestamp year should be valid");
}

#[tokio::test]
#[serial(historical)]
async fn historical_data_daily() {
    let client_id = ClientId::get();
    let client = connect(&client_id).await;

    let contract = Contract::stock("AAPL").build();
    let data = client
        .historical_data(&contract, BarSize::Day)
        .duration(Duration::days(5))
        .fetch()
        .await
        .expect("historical_data failed");

    assert!(!data.bars.is_empty(), "expected non-empty bars");
    assert!(
        data.bars[0].volume.is_some_and(|v| v >= 0.0),
        "TRADES volume should be present and non-negative"
    );
}

#[tokio::test]
#[serial(historical)]
async fn historical_data_hourly() {
    let client_id = ClientId::get();
    let client = connect(&client_id).await;

    let contract = Contract::stock("MSFT").build();
    let data = client
        .historical_data(&contract, BarSize::Hour)
        .duration(Duration::days(1))
        .fetch()
        .await
        .expect("historical_data failed");

    assert!(!data.bars.is_empty(), "expected non-empty bars");
}

#[tokio::test]
#[serial(historical)]
async fn historical_data_minute() {
    let client_id = ClientId::get();
    let client = connect(&client_id).await;

    let contract = Contract::stock("AAPL").build();
    let data = client
        .historical_data(&contract, BarSize::Min)
        .duration(Duration::seconds(1800))
        .fetch()
        .await
        .expect("historical_data failed");

    assert!(!data.bars.is_empty(), "expected non-empty bars");
}

#[tokio::test]
#[serial(historical)]
async fn historical_data_bid_ask() {
    let client_id = ClientId::get();
    let client = connect(&client_id).await;

    let contract = Contract::stock("AAPL").build();
    let data = client
        .historical_data(&contract, BarSize::Hour)
        .what_to_show(WhatToShow::BidAsk)
        .duration(Duration::days(1))
        .fetch()
        .await
        .expect("historical_data failed");

    assert!(!data.bars.is_empty(), "expected non-empty bars");
}

#[tokio::test]
#[serial(historical)]
async fn historical_data_midpoint() {
    let client_id = ClientId::get();
    let client = connect(&client_id).await;

    let contract = Contract::stock("AAPL").build();
    let data = client
        .historical_data(&contract, BarSize::Hour)
        .what_to_show(WhatToShow::MidPoint)
        .duration(Duration::days(1))
        .fetch()
        .await
        .expect("historical_data failed");

    assert!(!data.bars.is_empty(), "expected non-empty bars");
}

#[tokio::test]
#[serial(historical)]
async fn historical_schedule() {
    let client_id = ClientId::get();
    let client = connect(&client_id).await;

    let contract = Contract::stock("AAPL").build();
    let schedule = client
        .historical_schedule(&contract, Duration::months(1))
        .fetch()
        .await
        .expect("historical_schedule failed");

    assert!(!schedule.sessions.is_empty(), "expected at least one session");
}

#[tokio::test]
#[serial(historical)]
async fn historical_ticks_trade() {
    let client_id = ClientId::get();
    // A stalled reply fails the test instead of hanging the run
    let client = client_builder(&client_id)
        .one_shot_timeout(std::time::Duration::from_secs(60))
        .connect()
        .await
        .expect("connection failed");

    let contract = Contract::stock("AAPL").build();
    let end = time::OffsetDateTime::now_utc() - time::Duration::hours(1);
    let ticks = client
        .historical_ticks(&contract)
        .ending(end)
        .count(100)
        .last()
        .await
        .expect("historical_ticks_trade failed");

    assert!(!ticks.is_empty(), "expected historical ticks");
}

#[tokio::test]
#[serial(historical)]
async fn historical_ticks_bid_ask() {
    let client_id = ClientId::get();
    // A stalled reply fails the test instead of hanging the run
    let client = client_builder(&client_id)
        .one_shot_timeout(std::time::Duration::from_secs(60))
        .connect()
        .await
        .expect("connection failed");

    let contract = Contract::stock("AAPL").build();
    let end = time::OffsetDateTime::now_utc() - time::Duration::hours(1);
    let ticks = client
        .historical_ticks(&contract)
        .ending(end)
        .count(100)
        .bid_ask(IgnoreSize::No)
        .await
        .expect("historical_ticks_bid_ask failed");

    assert!(!ticks.is_empty(), "expected historical ticks");
}

#[tokio::test]
#[serial(historical)]
async fn historical_ticks_mid_point() {
    let client_id = ClientId::get();
    // A stalled reply fails the test instead of hanging the run
    let client = client_builder(&client_id)
        .one_shot_timeout(std::time::Duration::from_secs(60))
        .connect()
        .await
        .expect("connection failed");

    let contract = Contract::stock("AAPL").build();
    let end = time::OffsetDateTime::now_utc() - time::Duration::hours(1);
    let ticks = client
        .historical_ticks(&contract)
        .ending(end)
        .count(100)
        .mid_point()
        .await
        .expect("historical_ticks_mid_point failed");

    assert!(!ticks.is_empty(), "expected historical ticks");
}

// A past regular-hours window on AAPL, ten seconds that hold several hundred ticks of each kind
const TICKS_START: OffsetDateTime = datetime!(2026-11-25 15:00:00 UTC);
const TICKS_END: OffsetDateTime = datetime!(2026-11-25 15:00:10 UTC);

/// Ticks sorted oldest first, all in `[from, end)`.
fn assert_ticks_in(times: impl IntoIterator<Item = OffsetDateTime>, from: OffsetDateTime, end: OffsetDateTime) {
    let times: Vec<OffsetDateTime> = times.into_iter().collect();
    if let Some(index) = times.windows(2).position(|pair| pair[0] > pair[1]) {
        panic!("ticks out of order at {index}: {} then {}", times[index], times[index + 1]);
    }
    if let Some(time) = times.iter().find(|time| !(from..end).contains(*time)) {
        panic!("tick at {time} is outside [{from}, {end})");
    }
}

#[tokio::test]
#[serial(historical)]
async fn historical_ticks_between_pages_back_to_the_start() {
    let client_id = ClientId::get();
    let client = client_builder(&client_id)
        .one_shot_timeout(std::time::Duration::from_secs(60))
        .connect()
        .await
        .expect("connection failed");
    let contract = Contract::stock("AAPL").build();

    let result = client
        .historical_ticks(&contract)
        .between(TICKS_START, TICKS_END)
        .mid_point()
        .await
        .expect("between failed");

    assert_eq!(result.stop, PagingStop::ReachedStart);
    assert_eq!(result.from, Some(TICKS_START));
    assert!(!result.ticks.is_empty(), "expected ticks in the window");
    assert_ticks_in(result.ticks.iter().map(|tick| tick.time), TICKS_START, TICKS_END);
}

/// Bid/ask quotes are the densest stream, and a quote page holds only one tick of its earliest
/// second, which the pager fetches again.
#[tokio::test]
#[serial(historical)]
async fn historical_ticks_between_bid_ask_pages_back_to_the_start() {
    let client_id = ClientId::get();
    let client = client_builder(&client_id)
        .one_shot_timeout(std::time::Duration::from_secs(60))
        .connect()
        .await
        .expect("connection failed");
    let contract = Contract::stock("AAPL").build();

    let result = client
        .historical_ticks(&contract)
        .between(TICKS_START, TICKS_END)
        .bid_ask(IgnoreSize::No)
        .await
        .expect("between failed");

    assert_eq!(result.stop, PagingStop::ReachedStart);
    assert_eq!(result.from, Some(TICKS_START));
    assert!(!result.ticks.is_empty(), "expected quotes in the window");
    assert_ticks_in(result.ticks.iter().map(|tick| tick.time), TICKS_START, TICKS_END);
}

/// `latest` keeps whole seconds holding the limit; paging on with `between(start, from)` then
/// returns the rest of the window, with no tick fetched twice.
#[tokio::test]
#[serial(historical)]
async fn historical_ticks_latest_then_between_resumes_without_overlap() {
    let client_id = ClientId::get();
    let client = client_builder(&client_id)
        .one_shot_timeout(std::time::Duration::from_secs(60))
        .connect()
        .await
        .expect("connection failed");
    let contract = Contract::stock("AAPL").build();

    let latest = client
        .historical_ticks(&contract)
        .latest(100, TICKS_END)
        .mid_point()
        .await
        .expect("latest failed");
    assert_eq!(latest.stop, PagingStop::LimitReached);
    assert!(latest.ticks.len() >= 100, "got {} ticks", latest.ticks.len());
    let from = latest.from.expect("latest held ticks");
    assert!(from > TICKS_START, "the window holds more than 100 ticks, so the limit stops inside it");

    let rest = client
        .historical_ticks(&contract)
        .between(TICKS_START, from)
        .mid_point()
        .await
        .expect("between failed");
    let whole = client
        .historical_ticks(&contract)
        .between(TICKS_START, TICKS_END)
        .mid_point()
        .await
        .expect("between failed");

    assert_ticks_in(latest.ticks.iter().map(|tick| tick.time), from, TICKS_END);
    assert_ticks_in(rest.ticks.iter().map(|tick| tick.time), TICKS_START, from);
    assert_eq!(rest.ticks.len() + latest.ticks.len(), whole.ticks.len());
}

#[tokio::test]
#[serial(historical)]
async fn histogram_data_weekly() {
    let client_id = ClientId::get();
    let client = connect(&client_id).await;

    let contract = Contract::stock("AAPL").build();
    let data = client
        .histogram_data(&contract, Duration::WEEK, TradingHours::Regular)
        .await
        .expect("histogram_data failed");

    assert!(!data.is_empty(), "expected non-empty histogram data");
    assert!(data[0].price > 0.0, "price should be positive");
}

#[tokio::test]
#[serial(historical)]
async fn historical_data_streaming() {
    let client_id = ClientId::get();
    let client = connect(&client_id).await;

    let contract = Contract::stock("SPY").build();
    let mut subscription = client
        .historical_data(&contract, BarSize::Min15)
        .duration(Duration::days(1))
        .subscribe_with_updates()
        .await
        .expect("historical_data_streaming failed");

    // Should receive initial historical bars
    let item = subscription.next().await;
    assert!(item.is_some(), "expected initial historical data");
}

// Issue #835: `.between` sent the wall-clock span as `N S`, which IBKR counts in
// trading time, so a 1-day range returned ~3.7 RTH sessions ending at `end`.
#[tokio::test]
#[serial(historical)]
async fn historical_data_between_one_day_stays_in_range() {
    let client_id = ClientId::get();
    let client = connect(&client_id).await;

    let start = datetime!(2026-09-17 00:00 UTC);
    let end = datetime!(2026-09-18 00:00 UTC);

    let contract = Contract::stock("AAPL").build();
    let data = client
        .historical_data(&contract, BarSize::Hour)
        .between(start, end)
        .fetch()
        .await
        .expect("historical_data failed");

    assert_bars_within(&data.bars, start, end);
}

// Issue #835: a multi-day range exceeds IBKR's 86400 S ceiling for the seconds unit.
#[tokio::test]
#[serial(historical)]
async fn historical_data_between_multi_day_stays_in_range() {
    let client_id = ClientId::get();
    let client = connect(&client_id).await;

    let start = datetime!(2026-09-15 00:00 UTC);
    let end = datetime!(2026-09-18 00:00 UTC);

    let contract = Contract::stock("AAPL").build();
    let data = client
        .historical_data(&contract, BarSize::Hour)
        .between(start, end)
        .fetch()
        .await
        .expect("historical_data failed");

    assert_bars_within(&data.bars, start, end);
    assert!(
        data.bars
            .first()
            .is_some_and(|bar| bar.date < BarTimestamp::from(datetime!(2026-09-16 00:00 UTC))),
        "expected bars from the first day of the range, first bar: {:?}",
        data.bars.first().map(|bar| bar.date)
    );
}

fn assert_bars_within(bars: &[Bar], start: OffsetDateTime, end: OffsetDateTime) {
    assert!(!bars.is_empty(), "expected non-empty bars");
    let (start, end) = (BarTimestamp::from(start), BarTimestamp::from(end));
    let outside: Vec<_> = bars.iter().map(|bar| bar.date).filter(|date| *date < start || *date >= end).collect();
    assert!(outside.is_empty(), "bars outside [{start:?}, {end:?}): {outside:?}");
}

#[tokio::test]
#[serial(historical)]
async fn historical_data_stream_buffer_limit_fails_a_stalled_reader() {
    let client_id = ClientId::get();
    let client = connect(&client_id).await;

    let contract = Contract::stock("SPY").build();
    let mut subscription = client
        .historical_data(&contract, BarSize::Min15)
        .duration(Duration::days(1))
        .buffer_limit(1)
        .subscribe_with_updates()
        .await
        .expect("stream failed");
    tokio::time::sleep(std::time::Duration::from_secs(2)).await; // stall: the initial bars and End both arrive

    // `End` is an item on this stream, not an end marker: it overflows a cap of 1.
    let (_, outcome) = read_to_terminal(&mut subscription).await;
    assert!(matches!(outcome, Some(Err(Error::BufferLimitExceeded { limit: 1 }))), "got {outcome:?}");
}

#[tokio::test]
#[serial(historical)]
async fn historical_data_stream_buffer_limit_reader_keeps_up() {
    let client_id = ClientId::get();
    let client = connect(&client_id).await;

    let contract = Contract::stock("SPY").build();
    let mut subscription = client
        .historical_data(&contract, BarSize::Min15)
        .duration(Duration::days(1))
        .buffer_limit(4)
        .subscribe_with_updates()
        .await
        .expect("stream failed");

    let mut saw_bars = false;
    loop {
        match tokio::time::timeout(std::time::Duration::from_secs(30), subscription.next())
            .await
            .expect("timed out")
        {
            Some(Ok(SubscriptionItem::Data(HistoricalDataFrame::Bars(bars)))) => saw_bars = !bars.is_empty(),
            Some(Ok(SubscriptionItem::Data(HistoricalDataFrame::End { .. }))) => break,
            Some(Ok(item)) => eprintln!("item: {item:?}"),
            other => panic!("expected the initial bars then End, got {other:?}"),
        }
    }
    assert!(saw_bars, "expected initial bars before End");
}

// A daily bar whose session contains the end time holds the whole session,
// where no hourly bar starts at or after the end
// (docs/wire-facts/market-data.md#a-daily-or-weekly-bar-holds-its-whole-session-past-the-requests-end).
// The async and sync copies use different symbols, so they never send TWS the
// same request.
#[tokio::test]
#[serial(historical)]
async fn historical_data_daily_bar_holds_the_session_past_its_end() {
    let client_id = ClientId::get();
    let client = connect(&client_id).await;
    let contract = Contract::stock("AAPL").build();
    let week_ago = OffsetDateTime::now_utc() - time::Duration::days(7);

    // The last session up to a week ago: completed, and never a holiday.
    let recent = client
        .historical_data(&contract, BarSize::Day)
        .ending(week_ago)
        .duration(Duration::days(1))
        .fetch()
        .await
        .expect("daily fetch failed");
    let BarTimestamp::Date(day) = recent.bars.last().expect("a daily bar").date else {
        panic!("a daily bar carries a date: {:?}", recent.bars);
    };
    // 16:00 UTC is inside the US session in summer and winter; 23:00 is after it.
    let inside = day.with_hms(16, 0, 0).expect("valid time").assume_utc();
    let after = day.with_hms(23, 0, 0).expect("valid time").assume_utc();

    let cut = client
        .historical_data(&contract, BarSize::Day)
        .ending(inside)
        .duration(Duration::days(1))
        .fetch()
        .await
        .expect("daily fetch ending inside the session failed");
    let whole = client
        .historical_data(&contract, BarSize::Day)
        .ending(after)
        .duration(Duration::days(1))
        .fetch()
        .await
        .expect("daily fetch ending after the session failed");
    let hours = client
        .historical_data(&contract, BarSize::Hour)
        .ending(inside)
        .duration(Duration::days(1))
        .fetch()
        .await
        .expect("hourly fetch failed");

    let bar = cut.bars.last().expect("a daily bar");
    assert_eq!(bar.date, BarTimestamp::Date(day));
    assert_eq!(Some(bar), whole.bars.last());
    // Hourly bars run up to the end: the last one starts an hour before it.
    let last = hours.bars.last().expect("an hourly bar");
    assert_eq!(last.date, BarTimestamp::DateTime(inside - time::Duration::hours(1)));
}
