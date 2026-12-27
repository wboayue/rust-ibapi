//! Opt-in pacing of small-bar historical requests (#1542).

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::transport::common::lock;

/// Caps how many historical bar requests of 30-second bars or smaller a client sends in a
/// window of time.
///
/// IB documents a limit of 60 such requests in any ten minutes, counted across every connection
/// to the account, and a pacing violation (error 162) for more. On a paper Gateway (server 226)
/// 1-second bars were refused that way: 60 requests served, the next refused, with the count
/// shared across client ids and, it appears, kept per group of instruments (live: 2026-12-11;
/// `docs/wire-facts/market-data.md#one-second-bar-requests-are-refused-under-three-pacing-rules`).
/// On paper TWS (server 223), going over that rate at 30-second bars slowed replies, some past
/// 20 s, and drew no error 162
/// (`docs/wire-facts/market-data.md#thirty-second-historical-bar-requests-slow-down-under-sustained-load`).
/// On the Gateway, 5-second to 15-second bars over that rate were delayed, not refused. Live
/// accounts, and 30-second bars on the Gateway, are unverified.
///
/// The library paces nothing unless a pacer is installed with `ClientBuilder::historical_pacer`.
/// With one installed, a request over the budget waits for a slot and is never rejected: the
/// sync client blocks the sending thread, and the async client awaits without blocking the
/// runtime. The wait comes before the request's one-shot timeout starts. A bar
/// `between(..).fetch()` with a `request_timeout` does not wait past it: when the next slot
/// comes at or after the deadline, the request takes no slot, is not sent, and the fetch fails
/// with `Error::Timeout`.
///
/// # What is counted
///
/// Every historical bar request with a bar size of 30 seconds or smaller: `fetch`,
/// `subscribe`, `keep_up_to_date` streams, and each request of a split
/// `between(..).fetch()`. Larger bars, historical ticks, histograms, schedules and head
/// timestamps are not counted. A request resent after a connection reset takes a slot without
/// waiting for one: the request's one-shot timeout is already running.
///
/// A [`WhatToShow::BidAsk`](crate::market_data::historical::WhatToShow::BidAsk) request takes two
/// slots, as IB counts it twice: it waits until both are free, and both are counted from the
/// time it is sent. Under a `request_timeout` it is sent only when both come before the
/// deadline. With `requests` of `1` it takes the one slot.
///
/// IB's other pacing rules are not enforced: no six requests for one contract and
/// `whatToShow` within two seconds (`between(..).fetch()` spaces its own requests 0.5 s
/// apart, so at most four fall in two seconds), and no request identical to one sent within 15
/// seconds. The paper Gateway refused 1-second requests under both, though it served an identical
/// request repeated after 5 s.
///
/// # The limit
///
/// [`new(requests, window)`](Self::new) sends at most `requests` counted requests in any
/// `window`: up to `requests` go out at once, and each one after waits until the oldest in the
/// window is `window` old. [`Default`] is `new(60, 10 minutes)`, IB's documented limit.
///
/// # Sharing
///
/// IB documents one budget for every client on the account, and the paper Gateway shared its
/// count across client ids. Clones of a pacer share one budget, so pass clones to every client
/// connected to the account. Sync and async clients can share one. Requests from other
/// applications are not seen; leave room for them with a smaller `requests`.
///
/// An async request that is cancelled while waiting (dropped by a timeout, say) still uses its
/// slot.
///
/// # Examples
///
/// ```no_run
/// # #[cfg(feature = "async")]
/// # async fn run() -> Result<(), ibapi::Error> {
/// use ibapi::market_data::historical::HistoricalPacer;
/// use ibapi::Client;
///
/// // Two clients on one account, 60 small-bar requests per ten minutes between them.
/// let pacer = HistoricalPacer::default();
/// let research = Client::builder()
///     .address("127.0.0.1:4002")
///     .client_id(100)
///     .historical_pacer(pacer.clone())
///     .connect()
///     .await?;
/// let backfill = Client::builder()
///     .address("127.0.0.1:4002")
///     .client_id(101)
///     .historical_pacer(pacer)
///     .connect()
///     .await?;
/// # drop((research, backfill));
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Debug)]
pub struct HistoricalPacer {
    inner: Arc<Mutex<SlidingLog>>,
}

impl HistoricalPacer {
    /// At most `requests` counted requests in any `window`. A `requests` of `0`, and a `window`
    /// of zero or longer than a day, are rejected when the client connects.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use std::time::Duration;
    ///
    /// use ibapi::market_data::historical::HistoricalPacer;
    ///
    /// // Leave a third of IB's budget to another application on the account.
    /// let pacer = HistoricalPacer::new(40, Duration::from_secs(600));
    /// # #[cfg(feature = "async")]
    /// # async fn run(pacer: HistoricalPacer) -> Result<(), ibapi::Error> {
    /// let client = ibapi::Client::builder()
    ///     .address("127.0.0.1:4002")
    ///     .client_id(100)
    ///     .historical_pacer(pacer)
    ///     .connect()
    ///     .await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn new(requests: u32, window: Duration) -> Self {
        Self {
            inner: Arc::new(Mutex::new(SlidingLog {
                requests,
                window,
                sends: Vec::new(),
            })),
        }
    }

    /// The `requests` this pacer was built with.
    pub(crate) fn requests(&self) -> u32 {
        self.state().requests
    }

    /// The `window` this pacer was built with.
    pub(crate) fn window(&self) -> Duration {
        self.state().window
    }

    /// Reserve `slots` slots at `now` for one request; returns how long to wait before sending,
    /// which is the wait for the last of them.
    pub(crate) fn reserve(&self, now: Instant, slots: u32) -> Duration {
        self.state().reserve(now, slots)
    }

    /// Reserve `slots` slots at `now` if they come before `budget` runs out; returns how long to
    /// wait before sending, or `None`, reserving nothing, when the last of them is at or after
    /// it. A slot exactly at the deadline would be refused by the request's own deadline check
    /// after the wait, wasting it.
    pub(crate) fn reserve_within(&self, now: Instant, slots: u32, budget: Duration) -> Option<Duration> {
        self.state().reserve_within(now, slots, budget)
    }

    /// Count a send of `slots` slots at `now` that did not wait for them: a resend after a
    /// connection reset.
    pub(crate) fn record(&self, now: Instant, slots: u32) {
        let mut state = self.state();
        for _ in 0..slots {
            state.record(now);
        }
    }

    /// Block the calling thread until `slots` slots are free.
    #[cfg(feature = "sync")]
    pub(crate) fn acquire_blocking(&self, slots: u32) {
        let wait = self.reserve(Instant::now(), slots);
        if !wait.is_zero() {
            std::thread::sleep(wait);
        }
    }

    /// As [`acquire_blocking`](Self::acquire_blocking), when the slots come within `budget`;
    /// otherwise returns `false` at once, reserving nothing.
    #[cfg(feature = "sync")]
    pub(crate) fn acquire_within_blocking(&self, slots: u32, budget: Duration) -> bool {
        let Some(wait) = self.reserve_within(Instant::now(), slots, budget) else {
            return false;
        };
        if !wait.is_zero() {
            std::thread::sleep(wait);
        }
        true
    }

    /// Wait, without blocking the runtime, until `slots` slots are free.
    #[cfg(feature = "async")]
    pub(crate) async fn acquire(&self, slots: u32) {
        let wait = self.reserve(Instant::now(), slots);
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
    }

    /// As [`acquire`](Self::acquire), when the slots come within `budget`; otherwise returns
    /// `false` at once, reserving nothing.
    #[cfg(feature = "async")]
    pub(crate) async fn acquire_within(&self, slots: u32, budget: Duration) -> bool {
        let Some(wait) = self.reserve_within(Instant::now(), slots, budget) else {
            return false;
        };
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
        true
    }

    /// How many slots are reserved in the window ending at `now`, including later ones.
    #[cfg(test)]
    pub(crate) fn reserved(&self, now: Instant) -> usize {
        let mut state = self.state();
        state.expire(now);
        state.sends.len()
    }

    fn state(&self) -> std::sync::MutexGuard<'_, SlidingLog> {
        lock(&self.inner)
    }
}

impl Default for HistoricalPacer {
    /// `new(60, 10 minutes)`, the limit IB documents.
    fn default() -> Self {
        Self::new(60, Duration::from_secs(600))
    }
}

/// The send times of the requests in the current window, some possibly still ahead of now.
#[derive(Debug)]
struct SlidingLog {
    requests: u32,
    window: Duration,
    /// Oldest first. Can hold more than `requests` after [`record`](Self::record).
    sends: Vec<Instant>,
}

impl SlidingLog {
    /// Reserve `slots` slots for one request, all at the time it may be sent.
    fn reserve(&mut self, now: Instant, slots: u32) -> Duration {
        let Some(send_at) = self.next_slot(now, slots) else {
            return Duration::ZERO;
        };
        self.take(send_at, slots);
        send_at - now
    }

    fn reserve_within(&mut self, now: Instant, slots: u32, budget: Duration) -> Option<Duration> {
        let Some(send_at) = self.next_slot(now, slots) else {
            return Some(Duration::ZERO);
        };
        if send_at - now >= budget {
            return None;
        }
        self.take(send_at, slots);
        Some(send_at - now)
    }

    /// When a request of `slots` slots may go, at or after `now`; `None` for a request of none.
    fn next_slot(&mut self, now: Instant, slots: u32) -> Option<Instant> {
        self.expire(now);
        let requests = self.requests as usize;
        let slots = self.clamp(slots);
        if slots == 0 {
            return None;
        }
        let taken = self.sends.len() + slots;
        Some(if taken <= requests {
            now
        } else {
            // Once the send `requests - slots + 1` from the latest is a window old, at most
            // `requests - slots` remain inside it. Later than now, since `expire` dropped every
            // send a window old.
            self.sends[taken - requests - 1] + self.window
        })
    }

    /// Take a request's `slots` at `at`.
    fn take(&mut self, at: Instant, slots: u32) {
        for _ in 0..self.clamp(slots) {
            self.insert(at);
        }
    }

    /// A request of more slots than `requests` takes `requests` of them, or it could never be
    /// sent.
    fn clamp(&self, slots: u32) -> usize {
        slots.min(self.requests) as usize
    }

    /// Count a send at `now` that did not wait for a slot.
    fn record(&mut self, now: Instant) {
        self.expire(now);
        self.insert(now);
    }

    fn insert(&mut self, at: Instant) {
        let index = self.sends.partition_point(|sent| *sent <= at);
        self.sends.insert(index, at);
    }

    /// Drop the sends a whole window before `now`: they no longer count.
    fn expire(&mut self, now: Instant) {
        let window = self.window;
        self.sends.retain(|at| *at + window > now);
    }
}

#[cfg(test)]
#[path = "pacer_tests.rs"]
mod tests;
