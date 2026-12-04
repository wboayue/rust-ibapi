//! Opt-in pacing of small-bar historical requests (#1542).

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::transport::common::lock;

/// Caps how many historical bar requests of 30-second bars or smaller a client sends in a
/// window of time.
///
/// IB documents a limit of 60 such requests in any ten minutes. At about one EUR.USD
/// 30-second bar request per second on [paper TWS server 223], replies took longer than
/// at the baseline rate. Some requests reached the local 20 s deadline, and none drew
/// error 162. One client received 78 complete replies within four minutes. The enforcement
/// scope remains unverified.
///
/// Install a pacer with `ClientBuilder::historical_pacer` to have requests over the budget
/// wait for a slot. The sync client blocks the sending thread, and the async client awaits
/// without blocking the runtime. The wait comes before the request's one-shot timeout starts.
///
/// [paper TWS server 223]: https://github.com/wboayue/rust-ibapi/blob/main/docs/wire-facts/market-data.md#thirty-second-historical-bar-requests-slow-down-under-sustained-load
///
/// # What is counted
///
/// Every historical bar request with a bar size of 30 seconds or smaller: `fetch`,
/// `subscribe`, `keep_up_to_date` streams, and each request of a split
/// `between(..).fetch()`. Larger bars, historical ticks, histograms, schedules and head
/// timestamps are not counted. A request resent after a connection reset takes a slot without
/// waiting for one: the request's one-shot timeout is already running.
///
/// IB's other pacing rules are not enforced: no six requests for one contract and
/// `whatToShow` within two seconds (`between(..).fetch()` spaces its own requests 0.5 s
/// apart, so at most four fall in two seconds), and no request identical to one sent within 15
/// seconds.
///
/// # The limit
///
/// [`new(requests, window)`](Self::new) sends at most `requests` counted requests in any
/// `window`: up to `requests` go out at once, and each one after waits until the oldest in the
/// window is `window` old. [`Default`] is `new(60, 10 minutes)`, IB's documented limit.
///
/// # Sharing
///
/// To apply one budget per account, pass clones of the same pacer to every client connected
/// to that account. Sync and async clients can share one. Requests from other applications
/// are not seen; leave room for them with a smaller `requests`.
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

    /// Reserve a slot at `now`; returns how long to wait before sending.
    pub(crate) fn reserve(&self, now: Instant) -> Duration {
        self.state().reserve(now)
    }

    /// Count a send at `now` that did not wait for a slot: a resend after a connection reset.
    pub(crate) fn record(&self, now: Instant) {
        self.state().record(now);
    }

    /// Block the calling thread until a slot is free.
    #[cfg(feature = "sync")]
    pub(crate) fn acquire_blocking(&self) {
        let wait = self.reserve(Instant::now());
        if !wait.is_zero() {
            std::thread::sleep(wait);
        }
    }

    /// Wait, without blocking the runtime, until a slot is free.
    #[cfg(feature = "async")]
    pub(crate) async fn acquire(&self) {
        let wait = self.reserve(Instant::now());
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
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
    fn reserve(&mut self, now: Instant) -> Duration {
        self.expire(now);
        let requests = self.requests as usize;
        let send_at = if self.sends.len() < requests {
            now
        } else {
            // Once the send `requests` from the latest is a window old, at most `requests - 1`
            // remain inside it. Later than now, since `expire` dropped every send a window old.
            self.sends[self.sends.len() - requests] + self.window
        };
        self.insert(send_at);
        send_at - now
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
