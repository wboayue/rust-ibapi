use time::macros::datetime;

use super::*;
use crate::messages::Notice;

const LIMIT: time::Duration = time::Duration::seconds(2000);

fn bars(times: &[OffsetDateTime]) -> Vec<Bar> {
    times
        .iter()
        .map(|time| Bar {
            date: BarTimestamp::DateTime(*time),
            ..Bar::default()
        })
        .collect()
}

fn dates(pages: BarPages) -> Vec<BarTimestamp> {
    pages.finish().expect("bars").bars.iter().map(|bar| bar.date).collect()
}

fn notice(code: i32, message: &str) -> Error {
    Error::Notice(Notice::synthesized(code, message.to_owned()))
}

const NO_DATA: &str = "Historical Market Data Service error message:HMDS query returned no data: AAPL@SMART Trades";

// TWS counts trading time, so a request ending Monday 14:40 returns Friday's last bars too
// (live: 2026-11-23). Its earliest bar reaches back past `start`: one request covers the range.
#[test]
fn earliest_bar_before_start_ends_the_requests() {
    let mut pages = BarPages::new(datetime!(2026-11-20 20:50 UTC), datetime!(2026-11-23 14:40 UTC), LIMIT);

    assert_eq!(pages.next_request(), Some((datetime!(2026-11-23 14:40 UTC), Duration::seconds(2000))));
    pages.push(bars(&[
        datetime!(2026-11-20 20:36:40 UTC),
        datetime!(2026-11-20 20:59:59 UTC),
        datetime!(2026-11-23 14:30:00 UTC),
        datetime!(2026-11-23 14:39:59 UTC),
    ]));

    assert_eq!(pages.next_request(), None);
    assert_eq!(
        dates(pages),
        [
            datetime!(2026-11-20 20:59:59 UTC),
            datetime!(2026-11-23 14:30:00 UTC),
            datetime!(2026-11-23 14:39:59 UTC),
        ]
        .map(BarTimestamp::from)
    );
}

// An empty reply, or one whose earliest bar is later than one limit back (sparse bars), steps
// back one limit: the request's trading-time duration covered at least that much wall clock.
#[test]
fn empty_or_sparse_reply_steps_back_one_limit() {
    let mut pages = BarPages::new(datetime!(2026-11-23 15:00 UTC), datetime!(2026-11-23 16:10 UTC), LIMIT);

    pages.push(Vec::new());
    assert_eq!(pages.next_request(), Some((datetime!(2026-11-23 15:36:40 UTC), Duration::seconds(2000))));
    pages.push(bars(&[datetime!(2026-11-23 15:05 UTC)]));
    assert_eq!(pages.next_request(), Some((datetime!(2026-11-23 15:03:20 UTC), Duration::seconds(200))));
    pages.push(bars(&[datetime!(2026-11-23 15:00 UTC)]));

    assert_eq!(pages.next_request(), None);
    assert_eq!(
        dates(pages),
        [datetime!(2026-11-23 15:00 UTC), datetime!(2026-11-23 15:05 UTC)].map(BarTimestamp::from)
    );
}

#[test]
fn requests_start_at_least_half_a_second_apart() {
    use std::time::Duration as Wait;

    assert_eq!(request_wait(Wait::ZERO), Wait::from_millis(500));
    assert_eq!(request_wait(Wait::from_millis(200)), Wait::from_millis(300));
    assert_eq!(request_wait(Wait::from_secs(2)), Wait::ZERO);
}

// TWS rejects a duration under 30 S (error 321, live: 2026-11-23).
#[test]
fn last_request_asks_for_at_least_thirty_seconds() {
    let mut pages = BarPages::new(datetime!(2026-11-23 15:00:00 UTC), datetime!(2026-11-23 15:33:30 UTC), LIMIT);

    pages.push(bars(&[datetime!(2026-11-23 15:00:10 UTC)]));

    assert_eq!(pages.next_request(), Some((datetime!(2026-11-23 15:00:10 UTC), Duration::seconds(30))));
}

/// What `finish` returns after each sequence of replies to a 2-request range: the first no-data
/// notice only when no request returned bars, as a single request over the range would.
// A range of three requests under a maximum: the requests stop at the maximum, and the result
// starts where the next request would have ended.
#[test]
fn max_requests_stops_the_requests_and_reports_where_the_bars_begin() {
    let (start, end) = (datetime!(2026-11-23 15:00 UTC), datetime!(2026-11-23 16:30 UTC));
    let replies = || -> [Result<HistoricalData, Error>; 3] {
        let ok = |times: &[OffsetDateTime]| {
            Ok(HistoricalData {
                start,
                end,
                bars: bars(times),
            })
        };
        [
            ok(&[datetime!(2026-11-23 15:56:40 UTC), datetime!(2026-11-23 16:29:59 UTC)]),
            Err(notice(162, NO_DATA)),
            ok(&[datetime!(2026-11-23 15:00:00 UTC), datetime!(2026-11-23 15:23:19 UTC)]),
        ]
    };
    // (maximum, requests sent, start of the result, bars)
    type Case = (Option<u32>, usize, OffsetDateTime, Vec<OffsetDateTime>);
    let page_1 = vec![datetime!(2026-11-23 15:56:40 UTC), datetime!(2026-11-23 16:29:59 UTC)];
    let all = vec![
        datetime!(2026-11-23 15:00:00 UTC),
        datetime!(2026-11-23 15:23:19 UTC),
        datetime!(2026-11-23 15:56:40 UTC),
        datetime!(2026-11-23 16:29:59 UTC),
    ];
    let cases: [Case; 5] = [
        (Some(1), 1, datetime!(2026-11-23 15:56:40 UTC), page_1.clone()),
        // The second request drew no data: the next would end one limit before it.
        (Some(2), 2, datetime!(2026-11-23 15:23:20 UTC), page_1),
        (Some(3), 3, start, all.clone()),
        (Some(4), 3, start, all.clone()),
        (None, 3, start, all),
    ];

    for (max_requests, sent, from, times) in cases {
        let mut pages = BarPages::new(start, end, LIMIT).with_max_requests(max_requests);
        let mut count = 0;
        for reply in replies() {
            if pages.next_request().is_none() {
                break;
            }
            count += 1;
            pages = pages.with_response(reply).expect("page");
        }
        assert_eq!(count, sent, "{max_requests:?}: requests");
        assert_eq!(pages.next_request(), None, "{max_requests:?}: no further request");
        let data = pages.finish().expect("bars");
        assert_eq!((data.start, data.end), (from, end), "{max_requests:?}: window");
        let got: Vec<_> = data.bars.iter().map(|bar| bar.date).collect();
        assert_eq!(
            got,
            times.into_iter().map(BarTimestamp::from).collect::<Vec<_>>(),
            "{max_requests:?}: bars"
        );
    }
}

// Every request under the maximum drew no data: an empty result that starts where the next
// request would have ended, not the notice, since the requests did not reach `start`.
#[test]
fn max_requests_with_only_no_data_pages_returns_an_empty_result() {
    let (start, end) = (datetime!(2026-11-23 15:00 UTC), datetime!(2026-11-23 16:30 UTC));
    let mut pages = BarPages::new(start, end, LIMIT).with_max_requests(Some(2));
    for _ in 0..2 {
        pages = pages.with_response(Err(notice(162, NO_DATA))).expect("page");
    }
    assert_eq!(pages.next_request(), None);
    let data = pages.finish().expect("an empty result");
    assert_eq!((data.start, data.end), (datetime!(2026-11-23 15:23:20 UTC), end));
    assert!(data.bars.is_empty());
}

#[test]
fn finish_returns_no_data_only_when_every_request_drew_it() {
    let (start, end) = (datetime!(2026-11-23 15:00 UTC), datetime!(2026-11-23 15:40 UTC));
    let bar = datetime!(2026-11-23 15:30 UTC);
    let ok = |times: &[OffsetDateTime]| -> Result<HistoricalData, Error> {
        Ok(HistoricalData {
            start,
            end,
            bars: bars(times),
        })
    };
    type Case = (&'static str, [Result<HistoricalData, Error>; 2], Option<Vec<OffsetDateTime>>);
    let cases: [Case; 4] = [
        ("every request no data", [Err(notice(162, NO_DATA)), Err(notice(162, NO_DATA))], None),
        (
            "no data, then bars",
            [Err(notice(162, NO_DATA)), ok(&[datetime!(2026-11-23 15:01 UTC)])],
            Some(vec![datetime!(2026-11-23 15:01 UTC)]),
        ),
        ("bars, then no data", [ok(&[bar]), Err(notice(162, NO_DATA))], Some(vec![bar])),
        ("empty replies", [ok(&[]), ok(&[])], Some(vec![])),
    ];

    for (label, replies, expected) in cases {
        let mut pages = BarPages::new(start, end, LIMIT);
        for reply in replies {
            pages = pages.with_response(reply).expect(label);
        }
        match (pages.finish(), expected) {
            (Ok(data), Some(times)) => {
                let got: Vec<_> = data.bars.iter().map(|bar| bar.date).collect();
                assert_eq!(got, times.into_iter().map(BarTimestamp::from).collect::<Vec<_>>(), "{label}");
            }
            (Err(Error::Notice(n)), None) => assert_eq!((n.code, n.message.as_str()), (162, NO_DATA), "{label}"),
            (got, _) => panic!("{label}: unexpected {got:?}"),
        }
    }
}

#[test]
fn first_request_failure_is_returned_as_it_is() {
    let pages = BarPages::new(datetime!(2026-11-23 15:00 UTC), datetime!(2026-11-23 15:40 UTC), LIMIT);

    let error = pages.with_response(Err(Error::Timeout)).err().expect("error");

    assert!(matches!(error, Error::Timeout), "got: {error:?}");
}
