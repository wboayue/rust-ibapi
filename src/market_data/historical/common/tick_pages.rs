//! Shared paging for historical ticks backward from an end time.
//!
//! TWS answers a historical ticks request ending at `end` with ticks before `end`, read at whole
//! seconds: a fractional `end` is truncated and the end second itself is excluded. A page asked
//! for `n` ticks holds whole seconds, so it can exceed `n`, except at its earliest second: a trade
//! page holds every trade of that second, but a bid/ask or midpoint page holds only one of its
//! ticks. [`TickPages`] pages backward under those rules: each request ends where the previous
//! page's complete seconds begin, which neither skips nor repeats a tick. The range is
//! `[start, end)`. Paging stops at `start`, at an empty page, or once a limit of ticks is
//! collected. See the wire facts in `docs/wire-facts/market-data.md`.

use std::ops::ControlFlow;

use time::{Duration, OffsetDateTime};

use crate::builder::ValidationError;
use crate::market_data::historical::{PagingStop, TicksBetween, TicksBetweenError};
use crate::market_data::{TickBidAsk, TickLast, TickMidpoint};
use crate::Error;

/// The ticks asked for per page: the most TWS serves. A request for more is rejected with 10187
/// (paper, 2026-11), and smaller pages return the same ticks in more requests.
pub(crate) const MAX_TICKS_PER_REQUEST: i32 = 1000;

/// [`MAX_TICKS_PER_REQUEST`] as a `usize`, the type of `HistoricalTicksBuilder::count`.
pub(crate) const MAX_TICKS_PER_REQUEST_COUNT: usize = 1000;

/// A historical tick type, as [`TickPages`] pages it.
pub(crate) trait PagedTick {
    /// Whether a page holds every tick of its earliest second.
    const PAGE_HOLDS_EARLIEST_SECOND: bool;

    fn time(&self) -> OffsetDateTime;
}

impl PagedTick for TickLast {
    const PAGE_HOLDS_EARLIEST_SECOND: bool = true;

    fn time(&self) -> OffsetDateTime {
        self.time
    }
}

// Probed with sizes; `IgnoreSize::Yes` pages were not, but refetching the earliest second never
// loses a tick if TWS sends it whole.
impl PagedTick for TickBidAsk {
    const PAGE_HOLDS_EARLIEST_SECOND: bool = false;

    fn time(&self) -> OffsetDateTime {
        self.time
    }
}

impl PagedTick for TickMidpoint {
    const PAGE_HOLDS_EARLIEST_SECOND: bool = false;

    fn time(&self) -> OffsetDateTime {
        self.time
    }
}

/// The pages of ticks fetched backward from `end`, back to `start` when there is one, and the end
/// of the next request.
pub(crate) struct TickPages<T> {
    start: Option<OffsetDateTime>,
    end: OffsetDateTime,
    limit: Option<usize>,
    request_end: OffsetDateTime,
    pages: Vec<Vec<T>>,
    /// Ticks in the earliest second awaiting a re-fetch. Keep them for a failed request.
    partial_earliest: Vec<T>,
    /// The ticks in the pages that fall in the range, which `limit` counts.
    collected: usize,
}

impl<T: PagedTick> TickPages<T> {
    /// Starts paging backward from `end`, back to `start` when given, until `limit` ticks are
    /// collected when given. TWS excludes a request's end second and reads its end to the whole
    /// second, so the first request ends at `end` rounded up to a whole second: that keeps the
    /// ticks stamped with a fractional `end`'s own second, which compare as before `end` since
    /// TWS stamps ticks to the whole second.
    pub(crate) fn new(start: Option<OffsetDateTime>, end: OffsetDateTime, limit: Option<usize>) -> Result<Self, TicksBetweenError<T>> {
        if let Some(start) = start.filter(|&start| end <= start) {
            return Err(TicksBetweenError {
                error: ValidationError::reversed_range(start, end).into(),
                ticks: Vec::new(),
                from: None,
            });
        }

        Ok(Self {
            start,
            end,
            limit,
            request_end: if end == whole_second(end) {
                end
            } else {
                whole_second(end) + Duration::SECOND
            },
            pages: Vec::new(),
            partial_earliest: Vec::new(),
            collected: 0,
        })
    }

    /// Whether the pages hold the limit of ticks, so no further request is needed.
    pub(crate) fn limit_reached(&self) -> bool {
        self.limit.is_some_and(|limit| self.collected >= limit)
    }

    /// The end of the next request.
    pub(crate) fn request_end(&self) -> OffsetDateTime {
        self.request_end
    }

    /// Adds the ticks a request ending at [`request_end`](Self::request_end) returned, and
    /// returns whether another request is needed or why paging stops.
    ///
    /// The page keeps its complete seconds: ticks at or after the request end are dropped, and so
    /// is a partial earliest second, which the next request fetches whole. Paging stops at a page
    /// that holds no ticks or whose complete seconds reach back to `start`.
    pub(crate) fn push(&mut self, page: Vec<T>) -> ControlFlow<PagingStop> {
        let Some(earliest) = page.iter().map(PagedTick::time).filter(|time| *time < self.request_end).min() else {
            return ControlFlow::Break(PagingStop::EmptyPage);
        };

        let earliest_second = whole_second(earliest);
        let mut complete_from = if T::PAGE_HOLDS_EARLIEST_SECOND {
            earliest_second
        } else {
            earliest_second + Duration::SECOND
        };
        // A quote page holds its latest second whole, so a page whose ticks all fall in one
        // second has no partial earliest second, as at the start of TWS's history. Keep it,
        // so the next request moves back past it and paging ends at an empty page.
        if complete_from >= self.request_end {
            complete_from = earliest_second;
        }

        let (from, to) = (complete_from, self.request_end);
        let (page, partial): (Vec<_>, _) = page.into_iter().filter(|tick| tick.time() < to).partition(|tick| tick.time() >= from);
        self.partial_earliest = partial;
        self.collected += page.iter().filter(|tick| in_range(self.start, self.end, tick.time())).count();
        self.pages.push(page);

        if self.start.is_some_and(|start| complete_from <= start) {
            return ControlFlow::Break(PagingStop::ReachedStart);
        }

        self.request_end = complete_from;
        ControlFlow::Continue(())
    }

    /// The ticks fetched once paging stopped for `stop`.
    ///
    /// Over the limit, only the latest whole seconds holding the limit are kept: the earliest one
    /// kept is never cut, so the ticks can exceed the limit by fewer than that second holds. The
    /// stop is then [`PagingStop::LimitReached`], even when the pages reached `start`.
    pub(crate) fn finish(self, mut stop: PagingStop) -> TicksBetween<T> {
        let mut from = match stop {
            PagingStop::ReachedStart => self.start,
            PagingStop::EmptyPage | PagingStop::LimitReached => self.complete_from(),
        };
        let limit = self.limit;
        let mut ticks = self.into_ticks();

        if let Some(limit) = limit.filter(|limit| (1..=ticks.len()).contains(limit)) {
            let kept_from = whole_second(ticks[ticks.len() - limit].time());
            let dropped = ticks.partition_point(|tick| tick.time() < kept_from);
            if dropped > 0 {
                ticks.drain(..dropped);
                from = Some(kept_from);
                stop = PagingStop::LimitReached;
            }
        }

        TicksBetween { ticks, from, stop }
    }

    /// The ticks fetched before a request failed with `error`.
    pub(crate) fn fail(mut self, error: Error) -> TicksBetweenError<T> {
        let from = self.complete_from();
        let (start, end) = (self.start, self.end);
        let partial = std::mem::take(&mut self.partial_earliest);
        let ticks = partial
            .into_iter()
            .filter(|tick| in_range(start, end, tick.time()))
            .chain(self.into_ticks())
            .collect();
        TicksBetweenError { from, ticks, error }
    }

    // Each page pushed without reaching `start` moved the request end to where its complete
    // seconds begin. After `ReachedStart` the request end is stale, but neither `finish` (which
    // reports `start` for that stop) nor `fail` (paging has ended) reads it then.
    fn complete_from(&self) -> Option<OffsetDateTime> {
        (!self.pages.is_empty()).then_some(self.request_end)
    }

    /// The ticks in the range, oldest first.
    fn into_ticks(self) -> Vec<T> {
        let Self { start, end, pages, .. } = self;
        pages
            .into_iter()
            .rev()
            .flatten()
            .filter(|tick| in_range(start, end, tick.time()))
            .collect()
    }
}

/// Whether `time` is in `[start, end)`, with no lower bound when there is no start.
fn in_range(start: Option<OffsetDateTime>, end: OffsetDateTime, time: OffsetDateTime) -> bool {
    time < end && start.is_none_or(|start| time >= start)
}

fn whole_second(time: OffsetDateTime) -> OffsetDateTime {
    time.replace_nanosecond(0).expect("zero is a valid nanosecond")
}

#[cfg(test)]
#[path = "tick_pages_tests.rs"]
mod tests;
