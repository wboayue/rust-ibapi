use time::OffsetDateTime;

use crate::client::ids::RequestId;
use crate::contracts::Contract;
use crate::market_data::historical::common::bar_pages::BarPages;
use crate::market_data::historical::{BarRequest, BarSize, Duration, HistoricalData, HistoricalDataFrame, WhatToShow};
use crate::market_data::TradingHours;
use crate::Error;

use super::date_spec::{max_request_span, Between, DateSpec, DurationEnding, DurationOnly, EndingOnly, Resolved};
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
/// combine with `duration` or `ending`.
///
/// Three terminals: `fetch` collects the bars, retrying after a connection
/// reset; `subscribe` sends once and hands back the frames;
/// `subscribe_with_updates`, only after `duration` alone, also keeps the bars
/// up to date.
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

    /// Anchor the query at a specific end date (defaults to now); [`duration`](Self::duration)
    /// must follow before a terminal. TWS rejects an end date for a
    /// [`ContinuousFuture`](crate::contracts::SecurityType::ContinuousFuture) (error 10339), so
    /// for one the request fails with [`Error::InvalidArgument`] and nothing is sent; use
    /// `duration` alone or [`between`](Self::between) instead.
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
    /// violation; see `fetch`. `subscribe` sends a single request and rejects a range that needs
    /// splitting. Other bar sizes are never split. TWS still applies its
    /// bar-size step limit (error 162), and a large request is slow: a month of 1-minute ES
    /// bars took over a minute (live: 2026-11-22).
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
    /// before `duration`.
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
        self.dates.resolve(self.contract, self.bar_size)
    }

    /// The pager for a `between` range one request cannot serve, or `None` when one can.
    fn bar_pages(&self, resolved: &Resolved) -> Option<BarPages> {
        let (start, end) = resolved.range?;
        // No pager without an end date to page back from: a continuous future's request has
        // none, and `resolve` already rejected its range if it needs paging.
        resolved.end_date?;
        let limit = max_request_span(self.bar_size).filter(|limit| end - start > *limit)?;
        Some(BarPages::new(start, end, limit))
    }

    fn resolve_for_subscribe(&self) -> Result<Resolved, Error> {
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
    /// timeout. An HMDS no-data reply (error 162) counts as an empty page; when every request
    /// draws one, the first is returned, as for a single request. IB documents a limit of 60
    /// requests for bars of 30 seconds or less in any ten minutes, shared with every other
    /// historical request on the account, and refuse more with a pacing violation (error 162),
    /// as they do a request identical to one sent in the last 15 seconds (live: 2026-12-03). A
    /// failure after the first request returns [`Error::BarsBetween`] with the bars already
    /// fetched: to finish the range, fetch `between(start, partial.fetched.start)` once the
    /// pacing window allows. A client built with a [`HistoricalPacer`](crate::market_data::historical::HistoricalPacer)
    /// holds each request until the pacer has a slot for it.
    ///
    /// # Errors
    /// - [`Error::Validation`] with [`ValidationError::InvalidRange`](crate::builder::ValidationError::InvalidRange)
    ///   for a [`between`](HistoricalDataBuilder::between) range with `end` not after `start`, or,
    ///   on a continuous future, `start` not before now, or, with 1-second bars, more than 2000 s
    ///   before now; with
    ///   [`ValidationError::InvalidField`](crate::builder::ValidationError::InvalidField) for a
    ///   [`Duration`] that is not positive. Nothing is sent.
    /// - [`Error::InvalidArgument`] for [`ending`](HistoricalDataBuilder::ending) on a continuous
    ///   future, [`WhatToShow::Schedule`] (use `historical_schedule`), or if
    ///   [`buffer_limit`](Self::buffer_limit) is set; nothing is sent.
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
        self.fetch_with_send_callback(|_| {})
    }

    /// Fetch bars and call `on_sent` with the request ID after each successful write,
    /// before collecting the reply. Split ranges and resends report each write with its own ID.
    ///
    /// Use the callback to start your own reply deadline when the write completes while
    /// keeping [`fetch`](Self::fetch)'s paging and retry behavior. Plain `fetch` already
    /// starts the library's one-shot deadline after historical pacing.
    /// The callback runs inline and confirms the local write. TWS may still reject the request.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::historical::{BarSize, ToDuration};
    ///
    /// # fn example(client: &Client, contract: &Contract) -> Result<(), ibapi::Error> {
    /// let data = client
    ///     .historical_data(contract, BarSize::Sec5)
    ///     .duration(300.seconds())
    ///     .fetch_with_send_callback(|id| println!("Sent historical request {id}"))?;
    /// println!("Received {} bars", data.bars.len());
    /// # Ok(())
    /// # }
    /// ```
    pub fn fetch_with_send_callback(self, on_sent: impl Fn(i32)) -> Result<HistoricalData, Error> {
        let resolved = self.resolve_for_fetch()?;
        if let Some(pages) = self.bar_pages(&resolved) {
            let request = self.bar_request(resolved.end_date, resolved.duration);
            return crate::market_data::historical::sync::historical_data_between(self.client, request, self.request_id, pages, &on_sent);
        }
        let data = crate::market_data::historical::sync::historical_data(
            self.client,
            self.bar_request(resolved.end_date, resolved.duration),
            self.request_id,
            &on_sent,
        )?;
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
    /// [`Duration`] that is not positive; [`Error::InvalidArgument`] for
    /// [`ending`](HistoricalDataBuilder::ending) on a continuous future,
    /// [`WhatToShow::AdjustedLast`] with an end date, [`WhatToShow::Schedule`], or a `buffer_limit`
    /// outside `1..=`[`MAX_BUFFER_LIMIT`](crate::subscriptions::MAX_BUFFER_LIMIT).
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
        crate::market_data::historical::sync::historical_data_subscription(
            self.client,
            self.bar_request(resolved.end_date, resolved.duration),
            self.request_id,
            self.buffer_limit,
        )
    }
}

#[cfg(feature = "sync")]
impl HistoricalDataBuilder<'_, crate::client::sync::Client, DurationOnly> {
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
    /// Only after [`duration`](HistoricalDataBuilder::duration) alone: IBKR requires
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
    /// [`Duration`] that is not positive; [`Error::InvalidArgument`] for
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
        crate::market_data::historical::sync::historical_data_updates(
            self.client,
            self.bar_request(None, || self.dates.0),
            self.request_id,
            self.buffer_limit,
        )
    }
}

#[cfg(feature = "sync")]
impl HistoricalDataBuilder<'_, crate::client::sync::Client> {
    /// Open a keep-up-to-date bar subscription with a duration computed after historical
    /// pacing admits the request. The callback runs once per open that reaches encoding.
    /// The general rate limiter and socket writer can still delay the encoded request.
    /// Call this method inside the opener passed to `Client::resubscribing` to refresh the
    /// lookback on each reopen.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::historical::{BarSize, ToDuration};
    ///
    /// # fn example(client: &Client, contract: &Contract, start: time::OffsetDateTime) -> Result<(), ibapi::Error> {
    /// let stream = client
    ///     .historical_data(contract, BarSize::Sec5)
    ///     .subscribe_with_updates_using_duration(|| {
    ///         let seconds = (time::OffsetDateTime::now_utc() - start).whole_seconds();
    ///         (seconds.clamp(30, i32::MAX.into()) as i32).seconds()
    ///     })?;
    /// println!("{:?}", stream.next());
    /// # Ok(())
    /// # }
    /// ```
    pub fn subscribe_with_updates_using_duration(
        self,
        duration: impl FnOnce() -> Duration,
    ) -> Result<crate::subscriptions::sync::Subscription<HistoricalDataFrame>, Error> {
        crate::market_data::historical::sync::historical_data_updates(
            self.client,
            self.bar_request(None, duration),
            self.request_id,
            self.buffer_limit,
        )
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
    /// timeout. An HMDS no-data reply (error 162) counts as an empty page; when every request
    /// draws one, the first is returned, as for a single request. IB documents a limit of 60
    /// requests for bars of 30 seconds or less in any ten minutes, shared with every other
    /// historical request on the account, and refuse more with a pacing violation (error 162),
    /// as they do a request identical to one sent in the last 15 seconds (live: 2026-12-03). A
    /// failure after the first request returns [`Error::BarsBetween`] with the bars already
    /// fetched: to finish the range, fetch `between(start, partial.fetched.start)` once the
    /// pacing window allows. A client built with a [`HistoricalPacer`](crate::market_data::historical::HistoricalPacer)
    /// holds each request until the pacer has a slot for it.
    ///
    /// # Errors
    /// - [`Error::Validation`] with [`ValidationError::InvalidRange`](crate::builder::ValidationError::InvalidRange)
    ///   for a [`between`](HistoricalDataBuilder::between) range with `end` not after `start`, or,
    ///   on a continuous future, `start` not before now, or, with 1-second bars, more than 2000 s
    ///   before now; with
    ///   [`ValidationError::InvalidField`](crate::builder::ValidationError::InvalidField) for a
    ///   [`Duration`] that is not positive. Nothing is sent.
    /// - [`Error::InvalidArgument`] for [`ending`](HistoricalDataBuilder::ending) on a continuous
    ///   future, [`WhatToShow::Schedule`] (use `historical_schedule`), or if
    ///   [`buffer_limit`](Self::buffer_limit) is set; nothing is sent.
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
        self.fetch_with_send_callback(|_| {}).await
    }

    /// Fetch bars and call `on_sent` with the request ID after each successful write,
    /// before collecting the reply. Split ranges and resends report each write with its own ID.
    ///
    /// Use the callback to start your own reply deadline when the write completes while
    /// keeping [`fetch`](Self::fetch)'s paging and retry behavior. Plain `fetch` already
    /// starts the library's one-shot deadline after historical pacing.
    /// The callback runs inline and confirms the local write. TWS may still reject the request.
    /// Dropping the future during pacing leaves its reservation without reporting a write.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::Client;
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::historical::{BarSize, ToDuration};
    ///
    /// # async fn example(client: &Client, contract: &Contract) -> Result<(), ibapi::Error> {
    /// let data = client
    ///     .historical_data(contract, BarSize::Sec5)
    ///     .duration(300.seconds())
    ///     .fetch_with_send_callback(|id| println!("Sent historical request {id}"))
    ///     .await?;
    /// println!("Received {} bars", data.bars.len());
    /// # Ok(())
    /// # }
    /// ```
    pub async fn fetch_with_send_callback(self, on_sent: impl Fn(i32) + Sync) -> Result<HistoricalData, Error> {
        let resolved = self.resolve_for_fetch()?;
        if let Some(pages) = self.bar_pages(&resolved) {
            let request = self.bar_request(resolved.end_date, resolved.duration);
            return crate::market_data::historical::r#async::historical_data_between(self.client, request, self.request_id, pages, &on_sent).await;
        }
        let data = crate::market_data::historical::r#async::historical_data(
            self.client,
            self.bar_request(resolved.end_date, resolved.duration),
            self.request_id,
            &on_sent,
        )
        .await?;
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
    /// [`Duration`] that is not positive; [`Error::InvalidArgument`] for
    /// [`ending`](HistoricalDataBuilder::ending) on a continuous future,
    /// [`WhatToShow::AdjustedLast`] with an end date, [`WhatToShow::Schedule`], or a `buffer_limit`
    /// outside `1..=`[`MAX_BUFFER_LIMIT`](crate::subscriptions::MAX_BUFFER_LIMIT).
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
        crate::market_data::historical::r#async::historical_data_subscription(
            self.client,
            self.bar_request(resolved.end_date, resolved.duration),
            self.request_id,
            self.buffer_limit,
        )
        .await
    }
}

#[cfg(feature = "async")]
impl HistoricalDataBuilder<'_, crate::client::r#async::Client, DurationOnly> {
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
    /// Only after [`duration`](HistoricalDataBuilder::duration) alone: IBKR requires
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
    /// [`Duration`] that is not positive; [`Error::InvalidArgument`] for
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
        crate::market_data::historical::r#async::historical_data_updates(
            self.client,
            self.bar_request(None, || self.dates.0),
            self.request_id,
            self.buffer_limit,
        )
        .await
    }
}

#[cfg(feature = "async")]
impl HistoricalDataBuilder<'_, crate::client::r#async::Client> {
    /// Open a keep-up-to-date bar subscription with a duration computed after historical
    /// pacing admits the request. The callback runs once per open that reaches encoding.
    /// The general rate limiter and socket writer can still delay the encoded request.
    /// Call this method inside the opener passed to `Client::resubscribing` to refresh the
    /// lookback on each reopen. Dropping the future during the pacing wait leaves its
    /// reservation and skips the callback.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use futures::StreamExt;
    /// use ibapi::Client;
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::historical::{BarSize, ToDuration};
    ///
    /// # async fn example(client: &Client, contract: &Contract, start: time::OffsetDateTime) -> Result<(), ibapi::Error> {
    /// let mut stream = client
    ///     .historical_data(contract, BarSize::Sec5)
    ///     .subscribe_with_updates_using_duration(|| {
    ///         let seconds = (time::OffsetDateTime::now_utc() - start).whole_seconds();
    ///         (seconds.clamp(30, i32::MAX.into()) as i32).seconds()
    ///     })
    ///     .await?;
    /// println!("{:?}", stream.next().await);
    /// # Ok(())
    /// # }
    /// ```
    pub async fn subscribe_with_updates_using_duration(
        self,
        duration: impl FnOnce() -> Duration,
    ) -> Result<crate::subscriptions::r#async::Subscription<HistoricalDataFrame>, Error> {
        crate::market_data::historical::r#async::historical_data_updates(
            self.client,
            self.bar_request(None, duration),
            self.request_id,
            self.buffer_limit,
        )
        .await
    }
}
