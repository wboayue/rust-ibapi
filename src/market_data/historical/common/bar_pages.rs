//! Shared paging for a historical bars range longer than one request may ask for.
//!
//! TWS serves at most 2000 S of 1-second bars per request and answers more with error 162
//! "invalid step: 1". It counts a duration in trading time back from the end date and serves the
//! bars before it: a request ending at 09:40 on a Monday also returns the previous Friday's last
//! bars. [`BarPages`] pages backward from `end` under those rules. Each request ends at the
//! earliest bar the one before returned, which neither skips nor repeats a bar, or one limit
//! before its own end in wall-clock time if that is earlier: a duration in trading time covers at
//! least as much wall-clock time, so the bars in between, if any, came back already. Each request
//! so moves back at least one limit, and a range of `n` limits takes at most `n` requests. Paging
//! stops once a request covers `start`, or after the caller's maximum number of requests.
//!
//! Unlike [`TickPages`](super::tick_pages::TickPages), an empty page does not stop paging: an
//! empty window of trading time (a halt, a session break, an illiquid contract) says nothing about
//! the windows before it. See the wire facts in `docs/wire-facts/market-data.md`.

use time::OffsetDateTime;

use crate::market_data::historical::builder::date_spec::covering_duration;
use crate::market_data::historical::{Bar, BarTimestamp, BarsBetweenError, Duration, HistoricalData};
use crate::Error;

/// The least time between the starts of two requests. IB's pacing rules refuse six or more
/// requests for the same contract and `whatToShow` within two seconds.
pub(crate) const REQUEST_SPACING: std::time::Duration = std::time::Duration::from_millis(500);

/// How long to wait before the next request, `elapsed` after the previous one started.
pub(crate) fn request_wait(elapsed: std::time::Duration) -> std::time::Duration {
    REQUEST_SPACING.saturating_sub(elapsed)
}

/// The requests of a `between` range, sent from `end` backward, and the bars they returned.
pub(crate) struct BarPages {
    start: OffsetDateTime,
    end: OffsetDateTime,
    limit: time::Duration,
    /// The end of the next request; `None` once the requests reach `start`.
    request_end: Option<OffsetDateTime>,
    pages: Vec<Vec<Bar>>,
    /// The first HMDS no-data notice, returned by [`finish`](Self::finish) when every request
    /// drew one, as a single request's would be.
    no_data: Option<Error>,
    /// Whether any request returned bars, even none in the range.
    any_reply: bool,
    /// The most requests to send, when the caller set one.
    max_requests: Option<u32>,
    /// The requests answered so far, empty pages included.
    requests: u32,
}

impl BarPages {
    /// Pages `[start, end)` backward in requests spanning at most `limit` each.
    pub(crate) fn new(start: OffsetDateTime, end: OffsetDateTime, limit: time::Duration) -> Self {
        Self {
            start,
            end,
            limit,
            request_end: Some(end),
            pages: Vec::new(),
            no_data: None,
            any_reply: false,
            max_requests: None,
            requests: 0,
        }
    }

    /// Stops paging after `max_requests` requests, empty pages included; `None` pages to `start`.
    pub(crate) fn with_max_requests(mut self, max_requests: Option<u32>) -> Self {
        self.max_requests = max_requests;
        self
    }

    /// The end date and duration of the next request, or `None` once the requests reach `start`
    /// or number the caller's maximum.
    pub(crate) fn next_request(&self) -> Option<(OffsetDateTime, Duration)> {
        if self.max_requests.is_some_and(|max| self.requests >= max) {
            return None;
        }
        let end = self.request_end?;
        Some((end, covering_duration((end - self.start).min(self.limit))))
    }

    /// Adds the reply to the request from [`next_request`](Self::next_request). An HMDS no-data
    /// notice counts as an empty page; any other error ends paging, as [`fail`](Self::fail)
    /// returns it.
    pub(crate) fn with_response(mut self, result: Result<HistoricalData, Error>) -> Result<Self, Error> {
        match result {
            Ok(data) => {
                self.any_reply = true;
                self.push(data.bars);
            }
            Err(Error::Notice(notice)) if notice.is_hmds_no_data() => {
                self.no_data.get_or_insert(Error::Notice(notice));
                self.push(Vec::new());
            }
            Err(error) => return Err(self.fail(error)),
        }
        Ok(self)
    }

    /// Adds the bars a request returned. Bars at or after its end belong to the request before
    /// and are dropped.
    fn push(&mut self, bars: Vec<Bar>) {
        let Some(request_end) = self.request_end else {
            return;
        };
        self.requests += 1;
        let before = BarTimestamp::from(request_end);
        let bars: Vec<Bar> = bars.into_iter().filter(|bar| bar.date < before).collect();
        let next_end = match bars.iter().map(|bar| bar.date).min() {
            Some(BarTimestamp::DateTime(earliest)) => earliest,
            Some(BarTimestamp::Date(earliest)) => earliest.midnight().assume_utc(),
            None => request_end,
        }
        .min(request_end - self.limit);
        let covered_start = request_end - self.start <= self.limit || next_end <= self.start;
        self.request_end = (!covered_start).then_some(next_end);
        self.pages.push(bars);
    }

    /// The bars in `[start, end)`, oldest first, or the first no-data notice when every request
    /// drew one. When the caller's maximum stopped the requests short of `start`: the bars in
    /// `[from, end)`, where `from` is the end the next request would have had, as the result's
    /// `start`.
    pub(crate) fn finish(mut self) -> Result<HistoricalData, Error> {
        if let Some(from) = self.request_end {
            let end = self.end;
            return Ok(self.fetched(from).trim_to(from, end));
        }
        if !self.any_reply {
            if let Some(no_data) = self.no_data.take() {
                return Err(no_data);
            }
        }
        let (start, end) = (self.start, self.end);
        Ok(self.fetched(start).trim_to(start, end))
    }

    /// The error a failed request returns: as it is for the first request, and as
    /// [`Error::BarsBetween`] with the bars fetched before it for a later one.
    pub(crate) fn fail(self, error: Error) -> Error {
        if self.pages.is_empty() {
            return error;
        }
        // A request only fails while `next_request` returned one, so `request_end` is set.
        let Some(from) = self.request_end else {
            debug_assert!(false, "a request failed after the requests reached start");
            return error;
        };
        let end = self.end;
        let fetched = self.fetched(from).trim_to(from, end);
        Error::BarsBetween(Box::new(BarsBetweenError { error, fetched }))
    }

    fn fetched(self, start: OffsetDateTime) -> HistoricalData {
        HistoricalData {
            start,
            end: self.end,
            bars: self.pages.into_iter().rev().flatten().collect(),
        }
    }
}

#[cfg(test)]
#[path = "bar_pages_tests.rs"]
mod tests;
