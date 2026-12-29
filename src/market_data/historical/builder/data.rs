use std::sync::{Mutex, PoisonError};

use time::OffsetDateTime;

use crate::client::ids::RequestId;
use crate::contracts::Contract;
use crate::market_data::historical::common::bar_pages::BarPages;
use crate::market_data::historical::{BarRequest, BarSize, Duration, HistoricalData, HistoricalDataFrame, OnSent, WhatToShow};
use crate::market_data::TradingHours;
use crate::Error;

use super::date_spec::{max_request_span, Between, DateSpec, DurationAtSend, DurationEnding, DurationOnly, EndingOnly, Resolved, UpdatesSpec};
use crate::builder::{Missing, ValidationError};

#[cfg(test)]
#[path = "data_tests.rs"]
mod tests;

/// Builder for historical bar data requests.
///
/// Required: a date range, either [`duration`](Self::duration) (with optional
/// [`ending`](Self::ending), in either order) or [`between`](Self::between). The
/// third type parameter records which (see [`date_spec`](super::date_spec)): the
/// terminals exist only once the range is complete, and `between` does not
/// combine with `duration` or `ending`. For a keep-up-to-date request,
/// [`duration_at_send`](Self::duration_at_send) computes the duration when the
/// request is sent instead.
///
/// Three terminals: `fetch` collects the bars, retrying after a connection
/// reset; `subscribe` sends once and hands back the frames;
/// `subscribe_with_updates`, only after `duration` or `duration_at_send` alone,
/// also keeps the bars up to date. [`on_sent`](Self::on_sent) reports each
/// request a terminal writes.
#[must_use = "HistoricalDataBuilder does nothing until you call .fetch(), .subscribe() or .subscribe_with_updates()"]
pub struct HistoricalDataBuilder<'a, C, D = Missing> {
    client: &'a C,
    contract: &'a Contract,
    request_id: RequestId,
    bar_size: BarSize,
    what_to_show: WhatToShow,
    trading_hours: TradingHours,
    dates: D,
    buffer_limit: Option<usize>,
    request_timeout: Option<std::time::Duration>,
    max_requests: Option<u32>,
    // In a `Mutex` only so the builder stays `Sync` for an `on_sent` that is not; never locked.
    on_sent: Mutex<Box<OnSent<'a>>>,
}

impl<'a, C> HistoricalDataBuilder<'a, C> {
    pub(crate) fn new(client: &'a C, contract: &'a Contract, bar_size: BarSize, request_id: RequestId) -> Self {
        Self {
            client,
            contract,
            request_id,
            bar_size,
            what_to_show: WhatToShow::Trades,
            trading_hours: TradingHours::Regular,
            dates: Missing,
            buffer_limit: None,
            request_timeout: None,
            max_requests: None,
            // A zero-sized closure: boxing it does not allocate.
            on_sent: Mutex::new(Box::new(|_| {})),
        }
    }

    /// Amount of data going back from the end date: now, unless [`ending`](Self::ending)
    /// follows.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::historical::{BarSize, ToDuration};
    ///
    /// # fn example(client: &ibapi::Client) {
    /// let contract = Contract::stock("AAPL").build();
    /// // The 30 days of daily bars up to now; `.fetch()` sends the request.
    /// let request = client.historical_data(&contract, BarSize::Day).duration(30.days());
    /// # }
    /// ```
    pub fn duration(self, duration: Duration) -> HistoricalDataBuilder<'a, C, DurationOnly> {
        self.with_dates(DurationOnly(duration))
    }

    /// Like [`duration`](Self::duration), but `duration` is called when the request is sent:
    /// after a [`HistoricalPacer`](crate::market_data::historical::HistoricalPacer) admits it, just
    /// before it is encoded. Use it for a lookback measured from a fixed instant, which a pacing
    /// wait would otherwise leave short. The general rate limiter and the socket writer can still
    /// delay the encoded request.
    ///
    /// Only `subscribe_with_updates` follows, and it calls `duration` once per open. Inside the
    /// opener passed to `Client::resubscribing`, each reopen computes a fresh duration. A
    /// [`Duration`] that is not positive, or over 2000 S with 1-second bars, is rejected after the
    /// pacer slot is taken, and still uses it.
    ///
    /// On the async client, the `subscribe_with_updates` future is `Send` only if `duration` is.
    ///
    /// The request ends now, so `ending` does not follow:
    ///
    /// ```compile_fail,E0599
    /// # use ibapi::market_data::historical::{HistoricalDataBuilder, ToDuration};
    /// # use time::macros::datetime;
    /// # fn f<C>(request: HistoricalDataBuilder<'_, C>) {
    /// let request = request
    ///     .duration_at_send(|| 1.days())
    ///     .ending(datetime!(2026-04-15 0:00 UTC));
    /// # }
    /// ```
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::historical::{BarSize, ToDuration};
    /// use time::OffsetDateTime;
    ///
    /// # fn example(client: &ibapi::Client, since: OffsetDateTime) {
    /// let contract = Contract::stock("AAPL").build();
    /// // The bars since `since`, measured when the request is sent. TWS takes `S` durations of
    /// // 30 to 86400 seconds.
    /// let request = client.historical_data(&contract, BarSize::Sec5).duration_at_send(move || {
    ///     let seconds = (OffsetDateTime::now_utc() - since).whole_seconds();
    ///     (seconds.clamp(30, 86_400) as i32).seconds()
    /// });
    /// # }
    /// ```
    pub fn duration_at_send<F: FnOnce() -> Duration>(self, duration: F) -> HistoricalDataBuilder<'a, C, DurationAtSend<F>> {
        self.with_dates(DurationAtSend(duration))
    }

    /// Anchor the query at a specific end date (defaults to now); [`duration`](Self::duration)
    /// must follow before a terminal. TWS rejects an end date for a
    /// [`ContinuousFuture`](crate::contracts::SecurityType::ContinuousFuture) (error 10339), so
    /// for one the request fails with [`Error::InvalidArgument`] and nothing is sent; use
    /// `duration` alone or [`between`](Self::between) instead.
    ///
    /// A daily or weekly bar includes the whole of the session that contains `end_date`, so it
    /// can hold prices from after `end_date`. No hourly bar starting after `end_date` came
    /// (live: 2026-12-28, paper TWS, a past session;
    /// `docs/wire-facts/market-data.md#a-daily-or-weekly-bar-holds-its-whole-session-past-the-requests-end`).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::historical::{BarSize, ToDuration};
    /// use time::macros::datetime;
    ///
    /// # fn example(client: &ibapi::Client) {
    /// let contract = Contract::stock("AAPL").build();
    /// // The 5 days of hourly bars before 2026-11-13 21:00 UTC.
    /// let request = client
    ///     .historical_data(&contract, BarSize::Hour)
    ///     .ending(datetime!(2026-11-13 21:00 UTC))
    ///     .duration(5.days());
    /// # }
    /// ```
    pub fn ending(self, end_date: OffsetDateTime) -> HistoricalDataBuilder<'a, C, EndingOnly> {
        self.with_dates(EndingOnly(end_date))
    }

    /// Convenience: specify an explicit date range.
    ///
    /// IBKR measures request durations in trading time, so no duration maps exactly onto a
    /// wall-clock range. The request asks for a duration that covers `[start, end)`, and the
    /// result is trimmed to that range with [`HistoricalData::trim_to`], whose docs say which
    /// bar at each edge survives for intraday, daily, weekly and monthly bars.
    ///
    /// TWS rejects any end date for a
    /// [`ContinuousFuture`](crate::contracts::SecurityType::ContinuousFuture) (error 10339), so
    /// for one the request has no end date and covers `[start, now)`; the bars after `end` are
    /// then dropped. Such a range must start before now. The request size grows with
    /// `now - start`, not `end - start`: a short range far in the past fetches every bar since
    /// `start`. A continuous future's one-second request cannot be split, so a start more than
    /// 2000 seconds before now returns [`Error::Validation`] without sending.
    ///
    /// For other contracts, `fetch` splits a range of one-second bars over 2000 seconds into
    /// requests of up to 2000 seconds each. A full 6.5-hour U.S. equities regular session takes
    /// 12 requests when each full page covers exactly 2000 seconds of wall-clock time. IB's pacing
    /// rules allow 60 such requests in any ten minutes, so a longer range can end in a pacing
    /// violation; see `fetch`. [`max_requests`](HistoricalDataBuilder::max_requests) stops the
    /// split after a number of requests. `subscribe` sends a single request and rejects a range
    /// that needs splitting. Other bar sizes are never split. TWS still applies its
    /// bar-size step limit (error 162), and a large request is slow: a month of 1-minute ES
    /// bars took over a minute (live: 2026-11-22).
    ///
    /// A daily or weekly bar whose period contains `end` can hold prices from after `end`, and
    /// the trim keeps it when its date is before `end`; see [`ending`](Self::ending).
    ///
    /// The range is complete: `between` takes no `duration` or `ending`.
    ///
    /// ```compile_fail,E0599
    /// # use ibapi::market_data::historical::{HistoricalDataBuilder, ToDuration};
    /// # use time::macros::datetime;
    /// # fn f<C>(request: HistoricalDataBuilder<'_, C>) {
    /// let request = request
    ///     .between(datetime!(2026-04-08 0:00 UTC), datetime!(2026-04-15 0:00 UTC))
    ///     .duration(7.days());
    /// # }
    /// ```
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::historical::BarSize;
    /// use time::macros::datetime;
    ///
    /// # fn example(client: &ibapi::Client) {
    /// let contract = Contract::stock("AAPL").build();
    /// // Hourly bars for the week of 2026-04-08; `.fetch()` trims the reply to the range.
    /// let request = client
    ///     .historical_data(&contract, BarSize::Hour)
    ///     .between(datetime!(2026-04-08 0:00 UTC), datetime!(2026-04-15 0:00 UTC));
    /// # }
    /// ```
    pub fn between(self, start: OffsetDateTime, end: OffsetDateTime) -> HistoricalDataBuilder<'a, C, Between> {
        self.with_dates(Between { start, end })
    }
}

impl<C> HistoricalDataBuilder<'_, C, Between> {
    /// Set a time budget for the whole [`fetch`](HistoricalDataBuilder::fetch), every request
    /// and resend of a split range included, starting when the request starts (on the async
    /// client, when the future is first polled).
    ///
    /// Each request waits for its reply until the earlier of this deadline and the client's
    /// one-shot bound. The deadline also bounds the 0.5 s spacing between the requests of a split
    /// range and the wait for a [`HistoricalPacer`](crate::market_data::historical::HistoricalPacer)
    /// slot: a request whose slot comes at or after it takes no slot and is not sent. By default only the one-shot bound
    /// applies, per request. A duration beyond the clock's range leaves the budget unset.
    ///
    /// On expiry, `fetch` returns [`Error::Timeout`] if the first request had not finished, and
    /// otherwise [`Error::BarsBetween`] with [`Error::Timeout`] as its cause and the bars fetched
    /// before it: fetch `between(start, partial.fetched.start)` to finish the range. The send
    /// itself, including a wait at the client's rate limiter, is not bounded and can delay the
    /// return past the deadline.
    ///
    /// `subscribe` sends one request and has no budget: with one set, it fails with
    /// [`Error::InvalidArgument`] and sends nothing.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::historical::BarSize;
    /// use std::time::Duration;
    /// use time::macros::datetime;
    ///
    /// # fn example(client: &ibapi::Client) {
    /// let contract = Contract::stock("AAPL").build();
    /// // An hour of 1-second bars, two requests' worth, within 30 seconds in all.
    /// let request = client
    ///     .historical_data(&contract, BarSize::Sec)
    ///     .between(datetime!(2026-12-23 15:00 UTC), datetime!(2026-12-23 16:00 UTC))
    ///     .request_timeout(Duration::from_secs(30));
    /// # }
    /// ```
    pub fn request_timeout(mut self, timeout: std::time::Duration) -> Self {
        self.request_timeout = Some(timeout);
        self
    }

    /// Stop a split `fetch` after `requests` requests, and return the bars fetched so far.
    ///
    /// `fetch` splits a range of one-second bars over 2000 seconds into one request per 2000
    /// seconds or less, from `end` backward (see [`between`](HistoricalDataBuilder::between)).
    /// With a maximum, it sends at most `requests` of them, counting a request that drew the
    /// no-data reply, and then returns `Ok` with the bars it has. [`HistoricalData::start`] says
    /// where they begin: the range's `start` when the requests covered the range, and a later
    /// time when the maximum stopped them. The bars are complete from that time to `end`, so
    /// `between(start, data.start)` fetches the rest. A result that stopped early can hold no
    /// bars, when each of its requests drew the no-data reply.
    ///
    /// The maximum bounds what one `fetch` spends of IB's pacing budget: each request counts
    /// toward the 60 allowed in ten minutes, a no-data reply included
    /// (`docs/wire-facts/market-data.md#one-second-bar-requests-are-refused-under-three-pacing-rules`).
    /// A request resent after a connection reset is not counted again here.
    ///
    /// It has no effect on a range one request serves. `fetch` returns
    /// [`Error::InvalidArgument`] for a maximum of `0`, and `subscribe`, which sends one request,
    /// returns it for any maximum.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::historical::{BarSize, HistoricalData};
    /// use time::macros::datetime;
    /// use time::OffsetDateTime;
    ///
    /// # fn example(client: &ibapi::Client) {
    /// let contract = Contract::stock("AAPL").build();
    /// let (start, end) = (datetime!(2026-12-11 14:30 UTC), datetime!(2026-12-11 21:00 UTC));
    /// // A full session is 12 requests; `fetch` on this takes the latest 4.
    /// let request = client
    ///     .historical_data(&contract, BarSize::Sec)
    ///     .between(start, end)
    ///     .max_requests(4);
    /// # }
    ///
    /// // `request.fetch()` (`.fetch().await` on the async client) returns the `HistoricalData`.
    /// // Given that, and the start of the range asked for:
    /// fn report(data: &HistoricalData, start: OffsetDateTime) {
    ///     if data.start > start {
    ///         println!("{} bars from {}; [{start}, {}) is still to fetch", data.bars.len(), data.start, data.start);
    ///     }
    /// }
    /// ```
    pub fn max_requests(mut self, requests: u32) -> Self {
        self.max_requests = Some(requests);
        self
    }
}

impl<'a, C> HistoricalDataBuilder<'a, C, EndingOnly> {
    /// Amount of data going back from the end date set by
    /// [`ending`](HistoricalDataBuilder::ending).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::historical::{BarSize, ToDuration};
    /// use time::macros::datetime;
    ///
    /// # fn example(client: &ibapi::Client) {
    /// let contract = Contract::stock("AAPL").build();
    /// let request = client
    ///     .historical_data(&contract, BarSize::Hour)
    ///     .ending(datetime!(2026-11-13 21:00 UTC))
    ///     .duration(5.days());
    /// # }
    /// ```
    pub fn duration(self, duration: Duration) -> HistoricalDataBuilder<'a, C, DurationEnding> {
        let ending = self.dates.0;
        self.with_dates(DurationEnding { duration, ending })
    }
}

impl<'a, C> HistoricalDataBuilder<'a, C, DurationOnly> {
    /// Anchor the query at a specific end date instead of now, with the same
    /// continuous-future restriction as [`ending`](HistoricalDataBuilder::ending)
    /// before `duration`. As there, a daily or weekly bar can hold prices from after
    /// `end_date`.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::historical::{BarSize, ToDuration};
    /// use time::macros::datetime;
    ///
    /// # fn example(client: &ibapi::Client) {
    /// let contract = Contract::stock("AAPL").build();
    /// let request = client
    ///     .historical_data(&contract, BarSize::Hour)
    ///     .duration(5.days())
    ///     .ending(datetime!(2026-11-13 21:00 UTC));
    /// # }
    /// ```
    pub fn ending(self, end_date: OffsetDateTime) -> HistoricalDataBuilder<'a, C, DurationEnding> {
        let duration = self.dates.0;
        self.with_dates(DurationEnding { duration, ending: end_date })
    }
}

impl<'a, C, D> HistoricalDataBuilder<'a, C, D> {
    /// The request id the terminal will send. Allocated when the builder was
    /// made; nothing has been written yet. A dropped builder skips the id.
    /// `fetch` sends its first attempt under it, and a resend after a
    /// connection reset under a new one.
    pub fn request_id(&self) -> i32 {
        self.request_id.raw()
    }

    /// Override the data type to retrieve (defaults to [`WhatToShow::Trades`]).
    /// [`WhatToShow::Schedule`] is answered with a schedule, not bars, so the terminals reject it
    /// with [`Error::InvalidArgument`]; use `historical_schedule` for one.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::historical::{BarSize, ToDuration, WhatToShow};
    ///
    /// # fn example(client: &ibapi::Client) {
    /// let contract = Contract::stock("AAPL").build();
    /// // Midpoint bars instead of trades.
    /// let request = client
    ///     .historical_data(&contract, BarSize::Day)
    ///     .duration(30.days())
    ///     .what_to_show(WhatToShow::MidPoint);
    /// # }
    /// ```
    pub fn what_to_show(mut self, what_to_show: WhatToShow) -> Self {
        self.what_to_show = what_to_show;
        self
    }

    /// Override regular- vs extended-hours (defaults to [`TradingHours::Regular`]).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::historical::{BarSize, ToDuration};
    /// use ibapi::market_data::TradingHours;
    ///
    /// # fn example(client: &ibapi::Client) {
    /// let contract = Contract::stock("AAPL").build();
    /// // Include pre-market and after-hours bars.
    /// let request = client
    ///     .historical_data(&contract, BarSize::Min5)
    ///     .duration(1.days())
    ///     .trading_hours(TradingHours::Extended);
    /// # }
    /// ```
    pub fn trading_hours(mut self, trading_hours: TradingHours) -> Self {
        self.trading_hours = trading_hours;
        self
    }

    /// Fail the subscription from `subscribe` or `subscribe_with_updates` instead of queueing
    /// more than `limit` unread items.
    ///
    /// When `limit` items are unread and another arrives, the subscription
    /// yields every queued item, then [`Error::BufferLimitExceeded`], then
    /// ends. Same semantics and caveats as
    /// [`ContractDetailsBuilder::buffer_limit`](crate::contracts::ContractDetailsBuilder::buffer_limit),
    /// with one difference: `subscribe_with_updates` has no end marker (the
    /// [`HistoricalDataFrame::End`] after the initial bars is an item and
    /// counts), so a reader that stops reading always overflows eventually.
    /// On `subscribe`, `Bars` and `End` are two items: with a `limit` of 1,
    /// `End` overflows unless `Bars` was read first.
    /// `limit` must be `1..=`[`MAX_BUFFER_LIMIT`](crate::subscriptions::MAX_BUFFER_LIMIT).
    ///
    /// [`fetch`](Self::fetch) returns a single response, so it rejects a
    /// builder with a `buffer_limit` ([`Error::InvalidArgument`]).
    ///
    /// # Examples
    #[cfg_attr(
        feature = "sync",
        doc = r#"
```no_run
use ibapi::client::blocking::Client;
use ibapi::contracts::Contract;
use ibapi::market_data::historical::{BarSize, HistoricalDataFrame, ToDuration};
use ibapi::Error;

let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");

let contract = Contract::stock("SPY").build();
let subscription = client
    .historical_data(&contract, BarSize::Min15)
    .duration(1.days())
    .buffer_limit(64)
    .subscribe_with_updates()
    .expect("streaming request failed");
for update in subscription.iter_data() {
    match update {
        Ok(HistoricalDataFrame::Update(bar)) => println!("{bar:?}"),
        Ok(other) => println!("{other:?}"),
        Err(Error::BufferLimitExceeded { limit }) => {
            eprintln!("fell {limit} updates behind; stopping");
            break;
        }
        Err(e) => {
            eprintln!("error: {e}");
            break;
        }
    }
}
```
"#
    )]
    #[cfg_attr(
        feature = "async",
        doc = r#"
```no_run
use ibapi::prelude::*;
use ibapi::market_data::historical::HistoricalDataFrame;
use ibapi::Error;

#[tokio::main]
async fn main() {
    let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");

    let contract = Contract::stock("SPY").build();
    let subscription = client
        .historical_data(&contract, HistoricalBarSize::Min15)
        .duration(1.days())
        .buffer_limit(64)
        .subscribe_with_updates()
        .await
        .expect("streaming request failed");
    let mut updates = subscription.filter_data();
    while let Some(update) = updates.next().await {
        match update {
            Ok(HistoricalDataFrame::Update(bar)) => println!("{bar:?}"),
            Ok(other) => println!("{other:?}"),
            Err(Error::BufferLimitExceeded { limit }) => {
                eprintln!("fell {limit} updates behind; stopping");
                break;
            }
            Err(e) => {
                eprintln!("error: {e}");
                break;
            }
        }
    }
}
```
"#
    )]
    pub fn buffer_limit(mut self, limit: usize) -> Self {
        self.buffer_limit = Some(limit);
        self
    }

    /// Call `on_sent` with the request id after each request the terminal writes, before its
    /// reply is read. `fetch` reports every write under its own id: each page of a split
    /// `between` range and each resend after a connection reset. `subscribe` and
    /// `subscribe_with_updates` report their one write. A request refused before it is written
    /// reports nothing, and TWS may still reject one that was written.
    ///
    /// The callback runs inline on the sending thread or task. On the async client, use it to
    /// start your own reply deadline once a pacing wait is over. The sync `fetch` blocks until
    /// its reply or its one-shot bound, so there the callback can only observe: log or count
    /// the writes.
    ///
    /// # Examples
    #[cfg_attr(
        feature = "sync",
        doc = r#"
```no_run
use ibapi::client::blocking::Client;
use ibapi::contracts::Contract;
use ibapi::market_data::historical::{BarSize, ToDuration};

# fn example(client: &Client) -> Result<(), ibapi::Error> {
let contract = Contract::stock("AAPL").build();
let data = client
    .historical_data(&contract, BarSize::Sec5)
    .duration(300.seconds())
    .on_sent(|id| println!("sent historical request {id}"))
    .fetch()?;
println!("received {} bars", data.bars.len());
# Ok(())
# }
```
"#
    )]
    #[cfg_attr(
        feature = "async",
        doc = r#"
```no_run
use ibapi::contracts::Contract;
use ibapi::market_data::historical::{BarSize, ToDuration};

# async fn example(client: &ibapi::Client) -> Result<(), ibapi::Error> {
let contract = Contract::stock("AAPL").build();
let data = client
    .historical_data(&contract, BarSize::Sec5)
    .duration(300.seconds())
    .on_sent(|id| println!("sent historical request {id}"))
    .fetch()
    .await?;
println!("received {} bars", data.bars.len());
# Ok(())
# }
```
"#
    )]
    pub fn on_sent(mut self, on_sent: impl FnMut(i32) + Send + 'a) -> Self {
        self.on_sent = Mutex::new(Box::new(on_sent));
        self
    }

    fn with_dates<E>(self, dates: E) -> HistoricalDataBuilder<'a, C, E> {
        HistoricalDataBuilder {
            client: self.client,
            contract: self.contract,
            request_id: self.request_id,
            bar_size: self.bar_size,
            what_to_show: self.what_to_show,
            trading_hours: self.trading_hours,
            dates,
            buffer_limit: self.buffer_limit,
            request_timeout: self.request_timeout,
            max_requests: self.max_requests,
            on_sent: self.on_sent,
        }
    }

    /// The request's parameters, with the resolved date spec.
    fn bar_request<T>(&self, end_date: Option<OffsetDateTime>, duration: T) -> BarRequest<'a, T> {
        BarRequest {
            contract: self.contract,
            end_date,
            duration,
            bar_size: self.bar_size,
            what_to_show: self.what_to_show,
            trading_hours: self.trading_hours,
        }
    }
}

impl<C, D: DateSpec> HistoricalDataBuilder<'_, C, D> {
    /// Resolve the builder for a one-shot `fetch`: the date spec, and no
    /// `buffer_limit` (a single response has nothing to cap).
    fn resolve_for_fetch(&self) -> Result<Resolved, Error> {
        if self.buffer_limit.is_some() {
            return Err(Error::InvalidArgument(
                "historical_data().fetch(): buffer_limit applies to .subscribe() and .subscribe_with_updates() only".to_owned(),
            ));
        }
        if self.max_requests == Some(0) {
            return Err(Error::InvalidArgument(
                "historical_data().between().max_requests(): must be at least 1".to_owned(),
            ));
        }
        self.dates.resolve(self.contract, self.bar_size)
    }

    /// The pager for a `between` range one request cannot serve, or `None` when one can.
    fn bar_pages(&self, resolved: &Resolved) -> Option<BarPages> {
        let (start, end) = resolved.range?;
        // No pager without an end date to page back from: a continuous future's request has
        // none, and `resolve` already rejected its range if it needs paging.
        resolved.end_date?;
        let limit = max_request_span(self.bar_size).filter(|limit| end - start > *limit)?;
        Some(BarPages::new(start, end, limit).with_max_requests(self.max_requests))
    }

    fn resolve_for_subscribe(&self) -> Result<Resolved, Error> {
        if self.request_timeout.is_some() {
            return Err(Error::InvalidArgument(
                "historical_data().subscribe(): request_timeout applies to .fetch() only".to_owned(),
            ));
        }
        if self.max_requests.is_some() {
            return Err(Error::InvalidArgument(
                "historical_data().subscribe(): max_requests applies to .fetch() only".to_owned(),
            ));
        }
        let resolved = self.dates.resolve(self.contract, self.bar_size)?;
        if let (Some(_), Some((start, end))) = (self.bar_pages(&resolved), resolved.range) {
            return Err(ValidationError::InvalidRange {
                start,
                end,
                reason:
                    "TWS serves at most 2000 S of 1-second bars per request (error 162): fetch splits a longer range, subscribe sends one request",
            }
            .into());
        }
        Ok(resolved)
    }
}

impl<'a, C, D: UpdatesSpec> HistoricalDataBuilder<'a, C, D> {
    /// The keep-up-to-date request, its duration still to compute, and the send callback; the
    /// error for a fixed duration TWS refuses.
    fn into_updates_request(self) -> Result<(BarRequest<'a, impl FnOnce() -> Duration>, Box<OnSent<'a>>), ValidationError> {
        // Before pacing, so a request TWS would refuse takes no pacer slot.
        self.dates.check_before_pacing(self.bar_size)?;
        // `bar_request` borrows `self`, so the request is built before `dates` moves out and
        // the duration is filled in afterwards.
        let request = self.bar_request(None, ());
        let dates = self.dates;
        Ok((request.map_duration(|()| move || dates.into_duration()), into_callback(self.on_sent)))
    }
}

/// The builder's `on_sent`, out of the `Mutex` that keeps the builder `Sync`.
fn into_callback(on_sent: Mutex<Box<OnSent<'_>>>) -> Box<OnSent<'_>> {
    on_sent.into_inner().unwrap_or_else(PoisonError::into_inner)
}

/// Drop bars outside `[start, end)` when the request came from [`between`](HistoricalDataBuilder::between).
fn trim_to_range(data: HistoricalData, range: Option<(OffsetDateTime, OffsetDateTime)>) -> HistoricalData {
    match range {
        Some((start, end)) => data.trim_to(start, end),
        None => data,
    }
}

#[cfg(feature = "sync")]
impl<'a, D: DateSpec> HistoricalDataBuilder<'a, crate::client::sync::Client, D> {
    /// Submit a one-shot request and return the [`HistoricalData`] bars.
    ///
    /// Succeeds only after TWS sends its end marker; an empty result with the marker is valid.
    ///
    /// A large download can take minutes, and one request TWS did not serve went unanswered, with
    /// no error, for an hour, so the call ends with [`Error::Timeout`] at the bound (live:
    /// 2026-11-29, one paper probe;
    /// `docs/wire-facts/market-data.md#large-historical-bar-requests-stock-in-seconds-a-continuous-future-year-unanswered-in-an-hour`).
    /// Raise the bound with [`one_shot_timeout`](crate::client::blocking::ClientBuilder::one_shot_timeout)
    /// or remove it with [`no_one_shot_timeout`](crate::client::blocking::ClientBuilder::no_one_shot_timeout).
    ///
    /// For a `between` range over 2000 seconds of one-second bars, this sends one request per
    /// 2000 seconds or less, starting at least 0.5 seconds apart, each with its own one-shot
    /// timeout; [`request_timeout`](HistoricalDataBuilder::request_timeout) bounds them all.
    /// An HMDS no-data reply (error 162,
    /// [`Notice::is_hmds_no_data`](crate::notices::Notice::is_hmds_no_data)) counts as an empty
    /// page; when every request draws one, the first is returned, as for a single request. IB
    /// documents a limit of 60 requests for bars of 30 seconds or less in any ten minutes, shared
    /// with every other historical request on the account, and refuse more with a pacing violation
    /// (error 162), as they do a request identical to one sent in the last 15 seconds (live:
    /// 2026-12-03). A paper Gateway refused the 61st 1-second request in ten minutes, counting the
    /// no-data replies and the requests of other client ids (live: 2026-12-11;
    /// `docs/wire-facts/market-data.md#one-second-bar-requests-are-refused-under-three-pacing-rules`).
    /// A failure after the first request returns [`Error::BarsBetween`] with the bars already
    /// fetched: to finish the range, fetch `between(start, partial.fetched.start)` once the
    /// pacing window allows. A client built with a
    /// [`HistoricalPacer`](crate::market_data::historical::HistoricalPacer) holds each request
    /// until the pacer has a slot for it. With
    /// [`max_requests`](HistoricalDataBuilder::max_requests) set, the split stops after that many
    /// requests and returns `Ok` with the bars fetched: [`HistoricalData::start`] is then later
    /// than the range's `start`, and the rest is `between(start, data.start)`.
    ///
    /// # Errors
    /// - [`Error::Validation`] with [`ValidationError::InvalidRange`](crate::builder::ValidationError::InvalidRange)
    ///   for a [`between`](HistoricalDataBuilder::between) range with `end` not after `start`, or,
    ///   on a continuous future, `start` not before now, or, with 1-second bars, more than 2000 s
    ///   before now; with
    ///   [`ValidationError::InvalidField`](crate::builder::ValidationError::InvalidField) for a
    ///   [`Duration`] that is not positive, or, with 1-second bars, over 2000 S. Nothing is sent.
    /// - [`Error::InvalidArgument`] for [`ending`](HistoricalDataBuilder::ending) on a continuous
    ///   future, [`WhatToShow::Schedule`] (use `historical_schedule`), if
    ///   [`buffer_limit`](Self::buffer_limit) is set, or for a
    ///   [`max_requests`](HistoricalDataBuilder::max_requests) of `0`; nothing is sent.
    /// - [`Error::Notice`] when TWS rejects the request (e.g. 162, no data), or, for a split
    ///   range, rejects the first request.
    /// - [`Error::BarsBetween`] when a request after the first of a split range fails; it carries
    ///   that request's error and the bars fetched before it.
    /// - [`Error::UnexpectedEndOfStream`] if the response closes before the end
    ///   marker, so a partial download is never returned as complete.
    /// - [`Error::UnexpectedResponse`] if the bars and the end marker arrive out of order.
    /// - [`Error::Timeout`] if the end marker hasn't arrived within the client's one-shot bound;
    ///   see [`one_shot_timeout`](crate::client::blocking::ClientBuilder::one_shot_timeout).
    ///
    /// After error 10299 TWS goes on with the series the error names, and this returns that
    /// series' bars with nothing in the returned [`HistoricalData`] to show the substitution (the
    /// 10299 is logged): AGGTRADES bars for crypto `TRADES`,
    /// TRADES bars for `AGGTRADES` on a stock or future (`docs/wire-facts/market-data.md#10299-whattoshow-substitution`). Request
    /// [`WhatToShow::AggTrades`] for crypto and [`WhatToShow::Trades`] otherwise to get the
    /// series you name; [`WhatToShow::trades_for`] picks it.
    ///
    /// After [`no_one_shot_timeout`](crate::client::blocking::ClientBuilder::no_one_shot_timeout),
    /// waits without a time limit. Any error before the end marker cancels the request at TWS.
    ///
    /// During an internet outage (after a 1100), TWS holds the request instead of refusing it,
    /// for as long as the outage lasts (up to 1288.7 s in the probes). It releases it at the
    /// 1102, or, if the 1102 lists the contract's HMDS farm as not connected, once that farm
    /// reports OK. In one probe the internet returned with no 1102 and no held request was ever
    /// answered (up to 1609.6 s), so the call waits out its one-shot bound, or forever after
    /// `no_one_shot_timeout`; a bound shorter than the hold ends it with [`Error::Timeout`]
    /// (live: 2026-11-30, TWS 223;
    /// `docs/wire-facts/market-data.md#historical-requests-sent-during-an-internet-cut-are-held`).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::historical::{BarSize, ToDuration};
    /// use time::macros::datetime;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let contract = Contract::stock("AAPL").build();
    ///
    /// // 7 days of hourly bars, ending now:
    /// let bars = client
    ///     .historical_data(&contract, BarSize::Hour)
    ///     .duration(7.days())
    ///     .fetch()
    ///     .expect("historical data request failed");
    ///
    /// // Equivalent via explicit date range:
    /// let bars = client
    ///     .historical_data(&contract, BarSize::Hour)
    ///     .between(datetime!(2023-04-08 0:00 UTC), datetime!(2023-04-15 0:00 UTC))
    ///     .fetch()
    ///     .expect("historical data request failed");
    /// # let _ = bars;
    /// ```
    ///
    /// Without a date range there is no `fetch`:
    ///
    /// ```compile_fail,E0599
    /// # use ibapi::client::blocking::Client;
    /// # use ibapi::contracts::Contract;
    /// # use ibapi::market_data::historical::BarSize;
    /// # fn f(client: &Client, contract: &Contract) {
    /// let bars = client.historical_data(contract, BarSize::Hour).fetch();
    /// # }
    /// ```
    pub fn fetch(self) -> Result<HistoricalData, Error> {
        let resolved = self.resolve_for_fetch()?;
        let pages = self.bar_pages(&resolved);
        let request = self.bar_request(resolved.end_date, resolved.duration);
        let (client, request_id, mut on_sent) = (self.client, self.request_id, into_callback(self.on_sent));
        let request_deadline = self
            .request_timeout
            .and_then(crate::common::deadline::deadline_after::<std::time::Instant>);
        if let Some(pages) = pages {
            return crate::market_data::historical::sync::historical_data_between(
                client,
                request,
                request_id,
                pages,
                request_deadline,
                &mut *on_sent,
            );
        }
        let data = crate::market_data::historical::sync::historical_data(client, request, request_id, request_deadline, &mut *on_sent)?;
        Ok(trim_to_range(data, resolved.range))
    }

    /// Send the request once and return a subscription of its
    /// [`HistoricalDataFrame`]s: [`Bars`](HistoricalDataFrame::Bars), then
    /// [`End`](HistoricalDataFrame::End), the last frame. Stop reading on `End`:
    /// the subscription stays open after it, so a further read waits.
    ///
    /// Unlike [`fetch`](Self::fetch), the caller owns the request: its id is
    /// [`request_id`](Self::request_id), it is never resent (after a connection
    /// reset, build a new request, or open it through `Client::resubscribing`),
    /// and only the caller bounds the wait.
    /// [`ending`](Self::ending), [`between`](Self::between) and
    /// [`buffer_limit`](Self::buffer_limit) all apply. The bars come as TWS sent
    /// them: after `between`, build a [`HistoricalData`] from them and the `End`
    /// window and call [`trim_to`](HistoricalData::trim_to).
    /// `collect_to_end_within` returns both frames, `[Bars, End]`.
    ///
    /// Dropping the subscription before `End` sends `cancelHistoricalData`. To
    /// know when TWS is done with the request, use `cancel_and_drain`. Every TWS
    /// error but 10299 ends a historical request, so after one it returns `Rejected`
    /// without writing a cancel. Observed live (server 226), TWS answers a
    /// cancel of a request still running with error 162 ("API historical data
    /// query cancelled"), so `cancel_and_drain` returns `Rejected` with code
    /// 162: the request is over at TWS.
    ///
    /// A request sent during an internet outage (after a 1100) is held, not
    /// refused, until TWS's 1102 (or its HMDS farm's OK), as for
    /// [`fetch`](Self::fetch), and may never be answered; bound the wait.
    ///
    /// Error 10299, TWS substituting AGGTRADES for crypto `TRADES` or TRADES for `AGGTRADES` on a
    /// stock or future, does not end the request: the subscription yields it as a
    /// [`SubscriptionItem::Notice`](crate::subscriptions::SubscriptionItem::Notice), then the
    /// substituted series' bars (`docs/wire-facts/market-data.md#10299-whattoshow-substitution`). The notice still classifies as an error
    /// ([`Notice::is_error`](crate::notices::Notice::is_error) is `true`), so match code 10299 before
    /// stopping on an error notice, or the bars that follow are never read. On a forex pair,
    /// `AGGTRADES` draws 10299 then 162, which ends the request.
    ///
    /// # Errors
    /// With nothing sent: [`Error::Validation`] with
    /// [`ValidationError::InvalidRange`](crate::builder::ValidationError::InvalidRange) for a
    /// [`between`](HistoricalDataBuilder::between) range with `end` not after `start`, or, on a
    /// continuous future, `start` not before now; with 1-second bars, also a range over 2000 s
    /// (`fetch` splits one), or, on a continuous future, a `start` more than 2000 s before now;
    /// and with
    /// [`ValidationError::InvalidField`](crate::builder::ValidationError::InvalidField) for a
    /// [`Duration`] that is not positive, or, with 1-second bars, over 2000 S;
    /// [`Error::InvalidArgument`] for
    /// [`ending`](HistoricalDataBuilder::ending) on a continuous future,
    /// [`WhatToShow::AdjustedLast`] with an end date, [`WhatToShow::Schedule`], a `buffer_limit`
    /// outside `1..=`[`MAX_BUFFER_LIMIT`](crate::subscriptions::MAX_BUFFER_LIMIT), or a
    /// [`request_timeout`](HistoricalDataBuilder::request_timeout) or a
    /// [`max_requests`](HistoricalDataBuilder::max_requests) setting, which apply to `fetch` only.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::historical::{BarSize, HistoricalData, HistoricalDataFrame};
    /// use ibapi::subscriptions::SubscriptionItem;
    /// use std::time::{Duration, Instant};
    /// use time::macros::datetime;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let contract = Contract::stock("AAPL").build();
    /// let (start, end) = (datetime!(2023-04-10 0:00 UTC), datetime!(2023-04-15 0:00 UTC));
    ///
    /// let request = client.historical_data(&contract, BarSize::Hour).between(start, end);
    /// println!("request id: {}", request.request_id());
    /// let subscription = request.subscribe().expect("request failed");
    ///
    /// // Bars read before a timed-out wait are kept; the next read resumes.
    /// let deadline = Instant::now() + Duration::from_secs(30);
    /// let mut bars = None;
    /// loop {
    ///     let remaining = deadline.saturating_duration_since(Instant::now());
    ///     match subscription.next_timeout(remaining) {
    ///         Some(Ok(SubscriptionItem::Data(HistoricalDataFrame::Bars(received)))) => bars = Some(received),
    ///         Some(Ok(SubscriptionItem::Data(HistoricalDataFrame::End { start: served_start, end: served_end }))) => {
    ///             if let Some(bars) = bars.take() {
    ///                 let data = HistoricalData { start: served_start, end: served_end, bars };
    ///                 println!("{} bars", data.trim_to(start, end).bars.len());
    ///             }
    ///             break;
    ///         }
    ///         // Only `subscribe_with_updates` yields updates.
    ///         Some(Ok(SubscriptionItem::Data(HistoricalDataFrame::Update(_)))) => {}
    ///         Some(Ok(SubscriptionItem::Notice(notice))) => eprintln!("notice: {notice}"),
    ///         Some(Ok(SubscriptionItem::Gap(gap))) => eprintln!("gap: {gap}"),
    ///         Some(Err(e)) => {
    ///             eprintln!("error: {e}");
    ///             break;
    ///         }
    ///         None if subscription.is_terminated() => break,
    ///         None => {
    ///             // Timed out: cancel, and wait a little to learn whether TWS is done.
    ///             let outcome = subscription.cancel_and_drain(Duration::from_secs(5));
    ///             eprintln!("timed out: {outcome:?}");
    ///             break;
    ///         }
    ///     }
    /// }
    /// ```
    pub fn subscribe(self) -> Result<crate::subscriptions::sync::Subscription<HistoricalDataFrame>, Error> {
        let resolved = self.resolve_for_subscribe()?;
        let request = self.bar_request(resolved.end_date, resolved.duration);
        let mut on_sent = into_callback(self.on_sent);
        crate::market_data::historical::sync::historical_data_subscription(self.client, request, self.request_id, self.buffer_limit, &mut *on_sent)
    }
}

#[cfg(feature = "sync")]
impl<D: UpdatesSpec> HistoricalDataBuilder<'_, crate::client::sync::Client, D> {
    /// Submit a request with IBKR's `keepUpToDate` and return a
    /// [`Subscription`](crate::subscriptions::Subscription) of [`HistoricalDataFrame`]:
    /// `Bars`, `End`, then `Update` for the forming bar until cancelled.
    ///
    /// When the contract's HMDS farm breaks in an internet outage, TWS sends
    /// error 10182 ("Failed to request live updates (disconnected)") and
    /// never serves the request again, not even after the 1102. The
    /// subscription ends with it as [`Error::Notice`]. Once the 1102 has come
    /// and the farm reports OK, open a new request: its `Bars` hold the
    /// outage's bars. [`Client::resubscribing`](crate::client::blocking::Client::resubscribing) does
    /// that for you. Dropping the old subscription still writes a cancel; TWS
    /// answered one with 366 on 2026-11-26 and none was sent in the 2026-11-30 runs
    /// (`docs/wire-facts/market-data.md#keep-up-to-date-bars-after-an-internet-cut`).
    ///
    /// Only after [`duration`](HistoricalDataBuilder::duration) or
    /// [`duration_at_send`](HistoricalDataBuilder::duration_at_send) alone: IBKR requires
    /// `end_date = None` for streaming, so a builder with
    /// [`ending`](HistoricalDataBuilder::ending) or [`between`](HistoricalDataBuilder::between)
    /// has no `subscribe_with_updates`.
    ///
    /// ```compile_fail,E0599
    /// # use ibapi::client::blocking::Client;
    /// # use ibapi::contracts::Contract;
    /// # use ibapi::market_data::historical::{BarSize, ToDuration};
    /// # use time::macros::datetime;
    /// # fn f(client: &Client, contract: &Contract) {
    /// let subscription = client
    ///     .historical_data(contract, BarSize::Min15)
    ///     .duration(1.days())
    ///     .ending(datetime!(2026-04-15 0:00 UTC))
    ///     .subscribe_with_updates();
    /// # }
    /// ```
    ///
    /// # Errors
    /// With nothing sent: [`Error::Validation`] with
    /// [`ValidationError::InvalidField`](crate::builder::ValidationError::InvalidField) for a
    /// [`Duration`] that is not positive, or, with 1-second bars, over 2000 S;
    /// [`Error::InvalidArgument`] for
    /// [`WhatToShow::Schedule`], [`WhatToShow::AggTrades`] or a `buffer_limit` outside
    /// `1..=`[`MAX_BUFFER_LIMIT`](crate::subscriptions::MAX_BUFFER_LIMIT).
    ///
    /// For crypto, stream `TRADES` ([`WhatToShow::trades_for_updates`] picks it). TWS answers it
    /// with error 10299 and streams the AGGTRADES series anyway; the subscription yields the 10299
    /// as a [`SubscriptionItem::Notice`](crate::subscriptions::SubscriptionItem::Notice), then the
    /// bars and updates. The notice still classifies as an error
    /// ([`Notice::is_error`](crate::notices::Notice::is_error) is `true`), so match code 10299 before
    /// stopping on an error notice, or the bars that follow are never read. TWS refused `AGGTRADES`
    /// with live updates (321, "Source price not supported with live updates") on every type
    /// tried (crypto, stocks, futures, forex), so it is rejected before sending for every security
    /// type (`docs/wire-facts/market-data.md#10299-whattoshow-substitution`).
    ///
    /// Dropping the subscription as soon as the 10299 arrives can leave the request running at
    /// TWS. In a paper TWS capture, a cancel sent within about 1 ms of the crypto `TRADES`
    /// notice drew 366 ("No historical data query found"), and updates still arrived.
    /// A cancel sent seconds later drew 162 and stopped the updates.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::historical::{BarSize, ToDuration};
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let contract = Contract::stock("SPY").build();
    ///
    /// let subscription = client
    ///     .historical_data(&contract, BarSize::Min15)
    ///     .duration(1.days())
    ///     .subscribe_with_updates()
    ///     .expect("streaming request failed");
    /// # drop(subscription);
    /// ```
    pub fn subscribe_with_updates(self) -> Result<crate::subscriptions::sync::Subscription<HistoricalDataFrame>, Error> {
        let (client, request_id, buffer_limit) = (self.client, self.request_id, self.buffer_limit);
        let (request, mut on_sent) = self.into_updates_request()?;
        crate::market_data::historical::sync::historical_data_updates(client, request, request_id, buffer_limit, &mut *on_sent)
    }
}

#[cfg(feature = "async")]
impl<'a, D: DateSpec> HistoricalDataBuilder<'a, crate::client::r#async::Client, D> {
    /// Submit a one-shot request and return the [`HistoricalData`] bars.
    ///
    /// Succeeds only after TWS sends its end marker; an empty result with the marker is valid.
    ///
    /// A large download can take minutes, and one request TWS did not serve went unanswered, with
    /// no error, for an hour, so the call ends with [`Error::Timeout`] at the bound (live:
    /// 2026-11-29, one paper probe;
    /// `docs/wire-facts/market-data.md#large-historical-bar-requests-stock-in-seconds-a-continuous-future-year-unanswered-in-an-hour`).
    /// Raise the bound with [`one_shot_timeout`](crate::ClientBuilder::one_shot_timeout) or
    /// remove it with [`no_one_shot_timeout`](crate::ClientBuilder::no_one_shot_timeout).
    ///
    /// For a `between` range over 2000 seconds of one-second bars, this sends one request per
    /// 2000 seconds or less, starting at least 0.5 seconds apart, each with its own one-shot
    /// timeout; [`request_timeout`](HistoricalDataBuilder::request_timeout) bounds them all.
    /// An HMDS no-data reply (error 162,
    /// [`Notice::is_hmds_no_data`](crate::notices::Notice::is_hmds_no_data)) counts as an empty
    /// page; when every request draws one, the first is returned, as for a single request. IB
    /// documents a limit of 60 requests for bars of 30 seconds or less in any ten minutes, shared
    /// with every other historical request on the account, and refuse more with a pacing violation
    /// (error 162), as they do a request identical to one sent in the last 15 seconds (live:
    /// 2026-12-03). A paper Gateway refused the 61st 1-second request in ten minutes, counting the
    /// no-data replies and the requests of other client ids (live: 2026-12-11;
    /// `docs/wire-facts/market-data.md#one-second-bar-requests-are-refused-under-three-pacing-rules`).
    /// A failure after the first request returns [`Error::BarsBetween`] with the bars already
    /// fetched: to finish the range, fetch `between(start, partial.fetched.start)` once the
    /// pacing window allows. A client built with a
    /// [`HistoricalPacer`](crate::market_data::historical::HistoricalPacer) holds each request
    /// until the pacer has a slot for it. With
    /// [`max_requests`](HistoricalDataBuilder::max_requests) set, the split stops after that many
    /// requests and returns `Ok` with the bars fetched: [`HistoricalData::start`] is then later
    /// than the range's `start`, and the rest is `between(start, data.start)`.
    ///
    /// # Errors
    /// - [`Error::Validation`] with [`ValidationError::InvalidRange`](crate::builder::ValidationError::InvalidRange)
    ///   for a [`between`](HistoricalDataBuilder::between) range with `end` not after `start`, or,
    ///   on a continuous future, `start` not before now, or, with 1-second bars, more than 2000 s
    ///   before now; with
    ///   [`ValidationError::InvalidField`](crate::builder::ValidationError::InvalidField) for a
    ///   [`Duration`] that is not positive, or, with 1-second bars, over 2000 S. Nothing is sent.
    /// - [`Error::InvalidArgument`] for [`ending`](HistoricalDataBuilder::ending) on a continuous
    ///   future, [`WhatToShow::Schedule`] (use `historical_schedule`), if
    ///   [`buffer_limit`](Self::buffer_limit) is set, or for a
    ///   [`max_requests`](HistoricalDataBuilder::max_requests) of `0`; nothing is sent.
    /// - [`Error::Notice`] when TWS rejects the request (e.g. 162, no data), or, for a split
    ///   range, rejects the first request.
    /// - [`Error::BarsBetween`] when a request after the first of a split range fails; it carries
    ///   that request's error and the bars fetched before it.
    /// - [`Error::UnexpectedEndOfStream`] if the response closes before the end
    ///   marker, so a partial download is never returned as complete.
    /// - [`Error::UnexpectedResponse`] if the bars and the end marker arrive out of order.
    /// - [`Error::Timeout`] if the end marker hasn't arrived within the client's one-shot bound;
    ///   see [`one_shot_timeout`](crate::ClientBuilder::one_shot_timeout).
    ///
    /// After error 10299 TWS goes on with the series the error names, and this returns that
    /// series' bars with nothing in the returned [`HistoricalData`] to show the substitution (the
    /// 10299 is logged): AGGTRADES bars for crypto `TRADES`,
    /// TRADES bars for `AGGTRADES` on a stock or future (`docs/wire-facts/market-data.md#10299-whattoshow-substitution`). Request
    /// [`WhatToShow::AggTrades`] for crypto and [`WhatToShow::Trades`] otherwise to get the
    /// series you name; [`WhatToShow::trades_for`] picks it.
    ///
    /// After [`no_one_shot_timeout`](crate::ClientBuilder::no_one_shot_timeout), waits without
    /// a time limit; to bound one call, wrap the future in `tokio::time::timeout`. Dropping it,
    /// or any error, before the end marker cancels the request at TWS.
    ///
    /// During an internet outage (after a 1100), TWS holds the request instead of refusing it,
    /// for as long as the outage lasts (up to 1288.7 s in the probes). It releases it at the
    /// 1102, or, if the 1102 lists the contract's HMDS farm as not connected, once that farm
    /// reports OK. In one probe the internet returned with no 1102 and no held request was ever
    /// answered (up to 1609.6 s), so the call waits out its one-shot bound, or forever after
    /// `no_one_shot_timeout`; a bound shorter than the hold ends it with [`Error::Timeout`]
    /// (live: 2026-11-30, TWS 223;
    /// `docs/wire-facts/market-data.md#historical-requests-sent-during-an-internet-cut-are-held`).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::prelude::*;
    /// use time::macros::datetime;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///     let contract = Contract::stock("AAPL").build();
    ///
    ///     // 7 days of hourly bars, ending now:
    ///     let bars = client
    ///         .historical_data(&contract, HistoricalBarSize::Hour)
    ///         .duration(7.days())
    ///         .fetch()
    ///         .await
    ///         .expect("historical data request failed");
    ///
    ///     // Equivalent via explicit date range:
    ///     let bars = client
    ///         .historical_data(&contract, HistoricalBarSize::Hour)
    ///         .between(datetime!(2023-04-08 0:00 UTC), datetime!(2023-04-15 0:00 UTC))
    ///         .fetch()
    ///         .await
    ///         .expect("historical data request failed");
    ///     let _ = bars;
    /// }
    /// ```
    ///
    /// Without a date range there is no `fetch`:
    ///
    /// ```compile_fail,E0599
    /// # use ibapi::client::Client;
    /// # use ibapi::contracts::Contract;
    /// # use ibapi::market_data::historical::BarSize;
    /// # async fn f(client: &Client, contract: &Contract) {
    /// let bars = client.historical_data(contract, BarSize::Hour).fetch().await;
    /// # }
    /// ```
    pub async fn fetch(self) -> Result<HistoricalData, Error> {
        let resolved = self.resolve_for_fetch()?;
        let pages = self.bar_pages(&resolved);
        let request = self.bar_request(resolved.end_date, resolved.duration);
        let (client, request_id, mut on_sent) = (self.client, self.request_id, into_callback(self.on_sent));
        let request_deadline = self
            .request_timeout
            .and_then(crate::common::deadline::deadline_after::<tokio::time::Instant>);
        if let Some(pages) = pages {
            return crate::market_data::historical::r#async::historical_data_between(
                client,
                request,
                request_id,
                pages,
                request_deadline,
                &mut *on_sent,
            )
            .await;
        }
        let data = crate::market_data::historical::r#async::historical_data(client, request, request_id, request_deadline, &mut *on_sent).await?;
        Ok(trim_to_range(data, resolved.range))
    }

    /// Send the request once and return a subscription of its
    /// [`HistoricalDataFrame`]s: [`Bars`](HistoricalDataFrame::Bars), then
    /// [`End`](HistoricalDataFrame::End), the last frame. Stop reading on `End`:
    /// the subscription stays open after it, so a further read waits.
    ///
    /// Unlike [`fetch`](Self::fetch), the caller owns the request: its id is
    /// [`request_id`](Self::request_id), it is never resent (after a connection
    /// reset, build a new request, or open it through `Client::resubscribing`),
    /// and only the caller bounds the wait.
    /// [`ending`](Self::ending), [`between`](Self::between) and
    /// [`buffer_limit`](Self::buffer_limit) all apply. The bars come as TWS sent
    /// them: after `between`, build a [`HistoricalData`] from them and the `End`
    /// window and call [`trim_to`](HistoricalData::trim_to).
    /// `collect_to_end_within` returns both frames, `[Bars, End]`.
    ///
    /// Dropping the subscription before `End` sends `cancelHistoricalData`. To
    /// know when TWS is done with the request, use `cancel_and_drain`. Every TWS
    /// error but 10299 ends a historical request, so after one it returns `Rejected`
    /// without writing a cancel. Observed live (server 226), TWS answers a
    /// cancel of a request still running with error 162 ("API historical data
    /// query cancelled"), so `cancel_and_drain` returns `Rejected` with code
    /// 162: the request is over at TWS.
    ///
    /// A request sent during an internet outage (after a 1100) is held, not
    /// refused, until TWS's 1102 (or its HMDS farm's OK), as for
    /// [`fetch`](Self::fetch), and may never be answered; bound the wait.
    ///
    /// Error 10299, TWS substituting AGGTRADES for crypto `TRADES` or TRADES for `AGGTRADES` on a
    /// stock or future, does not end the request: the subscription yields it as a
    /// [`SubscriptionItem::Notice`](crate::subscriptions::SubscriptionItem::Notice), then the
    /// substituted series' bars (`docs/wire-facts/market-data.md#10299-whattoshow-substitution`). The notice still classifies as an error
    /// ([`Notice::is_error`](crate::notices::Notice::is_error) is `true`), so match code 10299 before
    /// stopping on an error notice, or the bars that follow are never read. On a forex pair,
    /// `AGGTRADES` draws 10299 then 162, which ends the request.
    ///
    /// # Errors
    /// With nothing sent: [`Error::Validation`] with
    /// [`ValidationError::InvalidRange`](crate::builder::ValidationError::InvalidRange) for a
    /// [`between`](HistoricalDataBuilder::between) range with `end` not after `start`, or, on a
    /// continuous future, `start` not before now; with 1-second bars, also a range over 2000 s
    /// (`fetch` splits one), or, on a continuous future, a `start` more than 2000 s before now;
    /// and with
    /// [`ValidationError::InvalidField`](crate::builder::ValidationError::InvalidField) for a
    /// [`Duration`] that is not positive, or, with 1-second bars, over 2000 S;
    /// [`Error::InvalidArgument`] for
    /// [`ending`](HistoricalDataBuilder::ending) on a continuous future,
    /// [`WhatToShow::AdjustedLast`] with an end date, [`WhatToShow::Schedule`], a `buffer_limit`
    /// outside `1..=`[`MAX_BUFFER_LIMIT`](crate::subscriptions::MAX_BUFFER_LIMIT), or a
    /// [`request_timeout`](HistoricalDataBuilder::request_timeout) or a
    /// [`max_requests`](HistoricalDataBuilder::max_requests) setting, which apply to `fetch` only.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::prelude::*;
    /// use ibapi::market_data::historical::{HistoricalData, HistoricalDataFrame};
    /// use time::macros::datetime;
    /// use tokio::time::{timeout_at, Duration, Instant};
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///     let contract = Contract::stock("AAPL").build();
    ///     let (start, end) = (datetime!(2023-04-10 0:00 UTC), datetime!(2023-04-15 0:00 UTC));
    ///
    ///     let request = client.historical_data(&contract, HistoricalBarSize::Hour).between(start, end);
    ///     println!("request id: {}", request.request_id());
    ///     let mut subscription = request.subscribe().await.expect("request failed");
    ///
    ///     // `next()` is cancel-safe: bars read before a timed-out wait are kept.
    ///     let deadline = Instant::now() + Duration::from_secs(30);
    ///     let mut bars = None;
    ///     loop {
    ///         match timeout_at(deadline, subscription.next()).await {
    ///             Ok(Some(Ok(SubscriptionItem::Data(HistoricalDataFrame::Bars(received))))) => bars = Some(received),
    ///             Ok(Some(Ok(SubscriptionItem::Data(HistoricalDataFrame::End { start: served_start, end: served_end })))) => {
    ///                 if let Some(bars) = bars.take() {
    ///                     let data = HistoricalData { start: served_start, end: served_end, bars };
    ///                     println!("{} bars", data.trim_to(start, end).bars.len());
    ///                 }
    ///                 break;
    ///             }
    ///             // Only `subscribe_with_updates` yields updates.
    ///             Ok(Some(Ok(SubscriptionItem::Data(HistoricalDataFrame::Update(_))))) => {}
    ///             Ok(Some(Ok(SubscriptionItem::Notice(notice)))) => eprintln!("notice: {notice}"),
    ///             Ok(Some(Ok(SubscriptionItem::Gap(gap)))) => eprintln!("gap: {gap}"),
    ///             Ok(Some(Err(e))) => {
    ///                 eprintln!("error: {e}");
    ///                 break;
    ///             }
    ///             Ok(None) => break,
    ///             Err(_elapsed) => {
    ///                 // Timed out: cancel, and wait a little to learn whether TWS is done.
    ///                 let outcome = subscription.cancel_and_drain(Duration::from_secs(5)).await;
    ///                 eprintln!("timed out: {outcome:?}");
    ///                 break;
    ///             }
    ///         }
    ///     }
    /// }
    /// ```
    pub async fn subscribe(self) -> Result<crate::subscriptions::r#async::Subscription<HistoricalDataFrame>, Error> {
        let resolved = self.resolve_for_subscribe()?;
        let request = self.bar_request(resolved.end_date, resolved.duration);
        let mut on_sent = into_callback(self.on_sent);
        crate::market_data::historical::r#async::historical_data_subscription(self.client, request, self.request_id, self.buffer_limit, &mut *on_sent)
            .await
    }
}

#[cfg(feature = "async")]
impl<D: UpdatesSpec> HistoricalDataBuilder<'_, crate::client::r#async::Client, D> {
    /// Submit a request with IBKR's `keepUpToDate` and return a
    /// [`Subscription`](crate::subscriptions::Subscription) of [`HistoricalDataFrame`]:
    /// `Bars`, `End`, then `Update` for the forming bar until cancelled.
    ///
    /// When the contract's HMDS farm breaks in an internet outage, TWS sends
    /// error 10182 ("Failed to request live updates (disconnected)") and
    /// never serves the request again, not even after the 1102. The
    /// subscription ends with it as [`Error::Notice`]. Once the 1102 has come
    /// and the farm reports OK, open a new request: its `Bars` hold the
    /// outage's bars. [`Client::resubscribing`](crate::Client::resubscribing) does
    /// that for you. Dropping the old subscription still writes a cancel; TWS
    /// answered one with 366 on 2026-11-26 and none was sent in the 2026-11-30 runs
    /// (`docs/wire-facts/market-data.md#keep-up-to-date-bars-after-an-internet-cut`).
    ///
    /// Only after [`duration`](HistoricalDataBuilder::duration) or
    /// [`duration_at_send`](HistoricalDataBuilder::duration_at_send) alone: IBKR requires
    /// `end_date = None` for streaming, so a builder with
    /// [`ending`](HistoricalDataBuilder::ending) or [`between`](HistoricalDataBuilder::between)
    /// has no `subscribe_with_updates`.
    ///
    /// ```compile_fail,E0599
    /// # use ibapi::client::Client;
    /// # use ibapi::contracts::Contract;
    /// # use ibapi::market_data::historical::BarSize;
    /// # use time::macros::datetime;
    /// # async fn f(client: &Client, contract: &Contract) {
    /// let subscription = client
    ///     .historical_data(contract, BarSize::Min15)
    ///     .between(datetime!(2026-04-08 0:00 UTC), datetime!(2026-04-15 0:00 UTC))
    ///     .subscribe_with_updates()
    ///     .await;
    /// # }
    /// ```
    ///
    /// # Errors
    /// With nothing sent: [`Error::Validation`] with
    /// [`ValidationError::InvalidField`](crate::builder::ValidationError::InvalidField) for a
    /// [`Duration`] that is not positive, or, with 1-second bars, over 2000 S;
    /// [`Error::InvalidArgument`] for
    /// [`WhatToShow::Schedule`], [`WhatToShow::AggTrades`] or a `buffer_limit` outside
    /// `1..=`[`MAX_BUFFER_LIMIT`](crate::subscriptions::MAX_BUFFER_LIMIT).
    ///
    /// For crypto, stream `TRADES` ([`WhatToShow::trades_for_updates`] picks it). TWS answers it
    /// with error 10299 and streams the AGGTRADES series anyway; the subscription yields the 10299
    /// as a [`SubscriptionItem::Notice`](crate::subscriptions::SubscriptionItem::Notice), then the
    /// bars and updates. The notice still classifies as an error
    /// ([`Notice::is_error`](crate::notices::Notice::is_error) is `true`), so match code 10299 before
    /// stopping on an error notice, or the bars that follow are never read. TWS refused `AGGTRADES`
    /// with live updates (321, "Source price not supported with live updates") on every type
    /// tried (crypto, stocks, futures, forex), so it is rejected before sending for every security
    /// type (`docs/wire-facts/market-data.md#10299-whattoshow-substitution`).
    ///
    /// Dropping the subscription as soon as the 10299 arrives can leave the request running at
    /// TWS. In a paper TWS capture, a cancel sent within about 1 ms of the crypto `TRADES`
    /// notice drew 366 ("No historical data query found"), and updates still arrived.
    /// A cancel sent seconds later drew 162 and stopped the updates.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::prelude::*;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///     let contract = Contract::stock("SPY").build();
    ///
    ///     let subscription = client
    ///         .historical_data(&contract, HistoricalBarSize::Min15)
    ///         .duration(1.days())
    ///         .subscribe_with_updates()
    ///         .await
    ///         .expect("streaming request failed");
    ///     drop(subscription);
    /// }
    /// ```
    pub async fn subscribe_with_updates(self) -> Result<crate::subscriptions::r#async::Subscription<HistoricalDataFrame>, Error> {
        let (client, request_id, buffer_limit) = (self.client, self.request_id, self.buffer_limit);
        let (request, mut on_sent) = self.into_updates_request()?;
        crate::market_data::historical::r#async::historical_data_updates(client, request, request_id, buffer_limit, &mut *on_sent).await
    }
}
