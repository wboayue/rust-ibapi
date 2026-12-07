use std::time::Duration;

use time::OffsetDateTime;

use crate::contracts::Contract;
use crate::market_data::historical::common::tick_pages::{PagedTick, MAX_TICKS_PER_REQUEST, MAX_TICKS_PER_REQUEST_COUNT};
use crate::market_data::historical::{TickBidAsk, TickDecoder, TickLast, TickMidpoint};
use crate::market_data::{IgnoreSize, TradingHours};
use crate::Error;

use super::tick_anchor::{Ending, Starting, TickAnchor};
use crate::builder::{Missing, ValidationError};

#[cfg(test)]
#[path = "ticks_tests.rs"]
mod tests;

/// Builder for the historical-ticks API.
///
/// Required: exactly one anchor, [`starting`](Self::starting) or [`ending`](Self::ending), as
/// TWS takes; or one of the paging entry points, [`between`](Self::between) and
/// [`latest`](Self::latest). The third type parameter records which (see
/// [`tick_anchor`](super::tick_anchor)): the terminals and [`count`](Self::count) exist only
/// once the request is anchored, and the paging entry points only before.
///
/// The terminals ([`last`](Self::last), [`mid_point`](Self::mid_point),
/// [`bid_ask`](Self::bid_ask)) send the request and return the whole reply as
/// a `Vec`, oldest tick first as TWS sends them. TWS returns whole seconds, so
/// the `Vec` can be much longer than asked for. A
/// [`mid_point`](Self::mid_point) or [`bid_ask`](Self::bid_ask) reply holds
/// only one tick of its earliest second; with [`starting`](Self::starting) that
/// tick is stamped before the start. TWS serves at most 1000 ticks a request
/// (paper, 2026-11); [`count`](Self::count) is checked against that before sending. For a contract without trade ticks (forex pairs,
/// metals, index CFDs) TWS answers a trades request with midpoint ticks, so
/// [`last`](Self::last) fails with [`Error::UnexpectedTickKind`]. Use
/// [`mid_point`](Self::mid_point) or [`bid_ask`](Self::bid_ask) there (live
/// 2026-11-24, paper; `docs/wire-facts/market-data.md#historical-ticks-of-another-kind`).
///
/// One request returns at most one page. To fetch every tick in a range, use
/// [`between`](Self::between), or [`latest`](Self::latest) for the latest ticks before a time.
///
/// # Errors
///
/// Each terminal returns:
/// - [`Error::Validation`] if [`count`](Self::count) is outside 1 to 1000; nothing is sent.
/// - the TWS rejection, as [`Error::Notice`], if TWS refuses the request.
/// - [`Error::UnexpectedEndOfStream`] if the connection closes before TWS
///   marks the reply complete.
/// - [`Error::UnexpectedTickKind`] if TWS answers with ticks of another kind,
///   as it does when the contract has none of the requested kind.
/// - [`Error::Timeout`] if the reply isn't complete within the client's
///   one-shot bound (`ClientBuilder::one_shot_timeout`).
/// - [`Error::ConnectionReset`] or [`Error::Reconnecting`] if the connection
///   is still down after the request is resent.
/// - [`Error::Gap`] (async only) if the client fell behind and lost a frame of
///   the reply.
///
/// If the request fails after receiving ticks and before TWS marks the reply complete, the
/// error above arrives wrapped in [`Error::TicksInterrupted`], with the ticks received. Code
/// that matches on one of those variants should also check
/// [`TicksInterruptedError::error`]. A failure before any ticks arrive returns the error
/// directly. Only a reply TWS splits across frames can be interrupted that way, and none has
/// been seen split (live 2026-12-26, paper, 1000-tick requests;
/// `docs/wire-facts/market-data.md#historical-ticks-reply`).
///
/// After `no_one_shot_timeout`, a terminal waits without a time limit. Any
/// error before the reply is complete cancels the request at TWS.
#[must_use = "HistoricalTicksBuilder does nothing until you anchor it with .starting()/.ending() (or page with .between()/.latest()) and call a terminal"]
pub struct HistoricalTicksBuilder<'a, C, A = Missing> {
    client: &'a C,
    contract: &'a Contract,
    anchor: A,
    number_of_ticks: usize,
    trading_hours: TradingHours,
}

impl<'a, C> HistoricalTicksBuilder<'a, C> {
    pub(crate) fn new(client: &'a C, contract: &'a Contract) -> Self {
        Self {
            client,
            contract,
            anchor: Missing,
            number_of_ticks: MAX_TICKS_PER_REQUEST_COUNT,
            trading_hours: TradingHours::Regular,
        }
    }

    /// Anchor the query at the start date (fetch forward in time).
    ///
    /// The anchor is the request's only one. TWS takes a start or an end: given both, it
    /// ignores the end and answers from the start (live: 2026-11-28), so `ending` is not
    /// available after `starting`.
    ///
    /// ```compile_fail,E0599
    /// # use ibapi::market_data::historical::HistoricalTicksBuilder;
    /// # use time::macros::datetime;
    /// # fn f<C>(request: HistoricalTicksBuilder<'_, C>) {
    /// let request = request
    ///     .starting(datetime!(2026-11-13 14:30 UTC))
    ///     .ending(datetime!(2026-11-13 14:35 UTC));
    /// # }
    /// ```
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::contracts::Contract;
    /// use time::macros::datetime;
    ///
    /// # fn example(client: &ibapi::Client) {
    /// let contract = Contract::stock("AAPL").build();
    /// // The first 100 ticks at or after the open; `.last()`, `.mid_point()` or
    /// // `.bid_ask(..)` sends the request.
    /// let request = client
    ///     .historical_ticks(&contract)
    ///     .starting(datetime!(2026-11-13 14:30 UTC))
    ///     .count(100);
    /// # }
    /// ```
    pub fn starting(self, start: OffsetDateTime) -> HistoricalTicksBuilder<'a, C, Starting> {
        self.with_anchor(Starting(start))
    }

    /// Anchor the query at the end date (fetch backward in time).
    ///
    /// TWS reads the end to the whole second and excludes that second: ending at 14:30:00.5
    /// returns ticks up to 14:29:59. A reply holds whole seconds, so it can carry more ticks
    /// than requested, except that a bid/ask or midpoint reply holds one tick of its earliest
    /// second. To fetch every tick in a range, use [`between`](Self::between).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::contracts::Contract;
    /// use time::macros::datetime;
    ///
    /// # fn example(client: &ibapi::Client) {
    /// let contract = Contract::stock("AAPL").build();
    /// // The last 100 ticks before the close.
    /// let request = client
    ///     .historical_ticks(&contract)
    ///     .ending(datetime!(2026-11-13 21:00 UTC))
    ///     .count(100);
    /// # }
    /// ```
    pub fn ending(self, end: OffsetDateTime) -> HistoricalTicksBuilder<'a, C, Ending> {
        self.with_anchor(Ending(end))
    }

    /// Fetch every tick in `[start, end)`, by paging backward from `end`.
    ///
    /// Ticks compare by TWS's whole-second stamps, so a tick stamped `S` counts as before an
    /// `end` of `S.5`. The terminals send requests until one reaches back to `start` or returns
    /// no ticks, and return the ticks oldest first in a [`TicksBetween`], which says which of
    /// the two ended the paging.
    ///
    /// - Each request asks for 1000 ticks, the most TWS serves.
    /// - A failed request returns a [`TicksBetweenError`] holding the ticks fetched before it.
    ///   Resume with `between(start, error.from)`: the end is excluded, so no tick repeats.
    /// - Requests are sent back to back. A long range on a busy contract takes many requests
    ///   (at over 1000 ticks a second, one per second of range), and TWS may slow its answers
    ///   or reject one for pacing; resume from `from` as above.
    /// - Each request is resent after a connection reset. It fails with [`Error::Timeout`] when
    ///   TWS has not finished its answer within the client's one-shot bound
    ///   (`ClientBuilder::one_shot_timeout`), and is then cancelled at TWS.
    ///   `no_one_shot_timeout` removes the per-page bound.
    /// - Use [`request_timeout`](HistoricalTicksBetweenBuilder::request_timeout) to bound
    ///   the entire paged request and keep the ticks if the deadline expires.
    /// - [`limit`](HistoricalTicksBetweenBuilder::limit) keeps only the latest ticks;
    ///   [`latest`](Self::latest) pages with no start.
    /// - The range is complete: `between` takes no anchor or count.
    ///
    /// ```compile_fail,E0599
    /// # use ibapi::market_data::historical::HistoricalTicksBuilder;
    /// # use time::macros::datetime;
    /// # fn f<C>(request: HistoricalTicksBuilder<'_, C>) {
    /// let request = request
    ///     .ending(datetime!(2026-11-13 14:35 UTC))
    ///     .between(datetime!(2026-11-13 14:30 UTC), datetime!(2026-11-13 14:35 UTC));
    /// # }
    /// ```
    ///
    /// # Examples
    #[cfg_attr(
        feature = "sync",
        doc = r#"
```no_run
use ibapi::client::blocking::Client;
use ibapi::contracts::Contract;
use ibapi::market_data::TradingHours;
use time::macros::datetime;

let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
let contract = Contract::stock("AAPL").build();

let ticks = client
    .historical_ticks(&contract)
    .between(datetime!(2026-11-13 14:30 UTC), datetime!(2026-11-13 14:35 UTC))
    .trading_hours(TradingHours::Extended)
    .last()
    .expect("historical ticks request failed")
    .ticks;

println!("{} trades", ticks.len());
```
"#
    )]
    #[cfg_attr(
        feature = "async",
        doc = r#"
```no_run
use ibapi::market_data::TradingHours;
use ibapi::prelude::*;
use time::macros::datetime;

#[tokio::main]
async fn main() {
    let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    let contract = Contract::stock("AAPL").build();

    let ticks = client
        .historical_ticks(&contract)
        .between(datetime!(2026-11-13 14:30 UTC), datetime!(2026-11-13 14:35 UTC))
        .trading_hours(TradingHours::Extended)
        .last()
        .await
        .expect("historical ticks request failed")
        .ticks;

    println!("{} trades", ticks.len());
}
```
"#
    )]
    pub fn between(self, start: OffsetDateTime, end: OffsetDateTime) -> HistoricalTicksBetweenBuilder<'a, C> {
        HistoricalTicksBetweenBuilder {
            client: self.client,
            contract: self.contract,
            start: Some(start),
            end,
            limit: None,
            trading_hours: self.trading_hours,
            request_timeout: None,
        }
    }

    /// Fetch the latest `limit` ticks before `end`, by paging backward from `end`.
    ///
    /// Pages as [`between`](Self::between) does, with no start: requests go on until the pages
    /// hold `limit` ticks or one returns no ticks. The result keeps whole seconds, so it can hold
    /// more than `limit` ticks; see [`HistoricalTicksBetweenBuilder::limit`]. A `limit` of 0
    /// sends nothing and returns no ticks.
    ///
    /// # Examples
    #[cfg_attr(
        feature = "sync",
        doc = r#"
```no_run
use ibapi::client::blocking::Client;
use ibapi::contracts::Contract;
use time::macros::datetime;

let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
let contract = Contract::stock("AAPL").build();

let trades = client
    .historical_ticks(&contract)
    .latest(2500, datetime!(2026-11-13 21:00 UTC))
    .last()
    .expect("historical ticks request failed");

println!("{} trades from {:?}, stopped at {:?}", trades.ticks.len(), trades.from, trades.stop);
```
"#
    )]
    #[cfg_attr(
        feature = "async",
        doc = r#"
```no_run
use ibapi::prelude::*;
use time::macros::datetime;

#[tokio::main]
async fn main() {
    let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    let contract = Contract::stock("AAPL").build();

    let trades = client
        .historical_ticks(&contract)
        .latest(2500, datetime!(2026-11-13 21:00 UTC))
        .last()
        .await
        .expect("historical ticks request failed");

    println!("{} trades from {:?}, stopped at {:?}", trades.ticks.len(), trades.from, trades.stop);
}
```
"#
    )]
    pub fn latest(self, limit: usize, end: OffsetDateTime) -> HistoricalTicksBetweenBuilder<'a, C> {
        HistoricalTicksBetweenBuilder {
            client: self.client,
            contract: self.contract,
            start: None,
            end,
            limit: Some(limit),
            trading_hours: self.trading_hours,
            request_timeout: None,
        }
    }
}

impl<'a, C, A> HistoricalTicksBuilder<'a, C, A> {
    /// Override regular- vs extended-hours (defaults to `TradingHours::Regular`).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::TradingHours;
    /// use time::macros::datetime;
    ///
    /// # fn example(client: &ibapi::Client) {
    /// let contract = Contract::stock("AAPL").build();
    /// // Include ticks from outside regular trading hours.
    /// let request = client
    ///     .historical_ticks(&contract)
    ///     .ending(datetime!(2026-11-13 23:00 UTC))
    ///     .trading_hours(TradingHours::Extended);
    /// # }
    /// ```
    pub fn trading_hours(mut self, trading_hours: TradingHours) -> Self {
        self.trading_hours = trading_hours;
        self
    }

    fn with_anchor<B>(self, anchor: B) -> HistoricalTicksBuilder<'a, C, B> {
        HistoricalTicksBuilder {
            client: self.client,
            contract: self.contract,
            anchor,
            number_of_ticks: self.number_of_ticks,
            trading_hours: self.trading_hours,
        }
    }
}

impl<C, A: TickAnchor> HistoricalTicksBuilder<'_, C, A> {
    /// The number of ticks to ask for, 1 to 1000 (defaults to 1000, the most TWS serves). TWS
    /// returns whole seconds, so the reply can hold more. A count outside that range fails the
    /// terminal with [`Error::Validation`] and nothing is sent.
    ///
    /// Only a single request takes a count: [`between`](HistoricalTicksBuilder::between) and
    /// [`latest`](HistoricalTicksBuilder::latest) always page in 1000-tick requests, so `count`
    /// exists only after [`starting`](HistoricalTicksBuilder::starting) or
    /// [`ending`](HistoricalTicksBuilder::ending).
    ///
    /// ```compile_fail,E0599
    /// # use ibapi::market_data::historical::HistoricalTicksBuilder;
    /// # fn f<C>(request: HistoricalTicksBuilder<'_, C>) {
    /// let request = request.count(100);
    /// # }
    /// ```
    ///
    /// # Examples
    #[cfg_attr(
        feature = "sync",
        doc = r#"
```no_run
use ibapi::client::blocking::Client;
use ibapi::contracts::Contract;
use time::macros::datetime;

let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
let contract = Contract::stock("AAPL").build();

let ticks = client
    .historical_ticks(&contract)
    .ending(datetime!(2026-11-13 21:00 UTC))
    .count(100)
    .last()
    .expect("historical ticks request failed");

println!("{} trades", ticks.len());
```
"#
    )]
    #[cfg_attr(
        feature = "async",
        doc = r#"
```no_run
use ibapi::prelude::*;
use time::macros::datetime;

#[tokio::main]
async fn main() {
    let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    let contract = Contract::stock("AAPL").build();

    let ticks = client
        .historical_ticks(&contract)
        .ending(datetime!(2026-11-13 21:00 UTC))
        .count(100)
        .last()
        .await
        .expect("historical ticks request failed");

    println!("{} trades", ticks.len());
}
```
"#
    )]
    pub fn count(mut self, number_of_ticks: usize) -> Self {
        self.number_of_ticks = number_of_ticks;
        self
    }

    /// The count, checked before anything is sent: TWS rejects 0 (error 321) and more than
    /// 1000 (error 10187).
    fn checked_count(&self) -> Result<i32, Error> {
        i32::try_from(self.number_of_ticks)
            .ok()
            .filter(|n| (1..=MAX_TICKS_PER_REQUEST).contains(n))
            .ok_or_else(|| {
                Error::Validation(ValidationError::InvalidField {
                    field: "HistoricalTicksBuilder::count",
                    value: self.number_of_ticks.to_string(),
                    reason: "TWS serves 1 to 1000 ticks a request".to_owned(),
                })
            })
    }
}

/// Builder for historical ticks paged backward from an end time, returned by
/// [`HistoricalTicksBuilder::between`] and [`HistoricalTicksBuilder::latest`].
///
/// Its terminals page backward and return the ticks in `[start, end)`, or the latest ones
/// before `end` under a [`limit`](Self::limit), oldest first. A `start` not before `end` fails
/// with [`Error::Validation`] holding
/// [`ValidationError::InvalidRange`](crate::builder::ValidationError::InvalidRange), and nothing
/// is sent.
///
/// A terminal returns [`TicksBetween`] once paging stops, and [`TicksBetweenError`] when a
/// request fails. `?` converts the error into [`Error`], dropping the ticks it holds.
#[must_use = "HistoricalTicksBetweenBuilder does nothing until you call .last(), .mid_point(), or .bid_ask(...)"]
pub struct HistoricalTicksBetweenBuilder<'a, C> {
    client: &'a C,
    contract: &'a Contract,
    start: Option<OffsetDateTime>,
    end: OffsetDateTime,
    limit: Option<usize>,
    trading_hours: TradingHours,
    request_timeout: Option<Duration>,
}

impl<C> HistoricalTicksBetweenBuilder<'_, C> {
    /// Override regular- vs extended-hours (defaults to the value set on
    /// [`HistoricalTicksBuilder`], which defaults to `TradingHours::Regular`).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::TradingHours;
    /// use time::macros::datetime;
    ///
    /// # fn example(client: &ibapi::Client) {
    /// let contract = Contract::stock("AAPL").build();
    /// let request = client
    ///     .historical_ticks(&contract)
    ///     .between(datetime!(2026-11-13 13:00 UTC), datetime!(2026-11-13 14:30 UTC))
    ///     .trading_hours(TradingHours::Extended);
    /// # }
    /// ```
    pub fn trading_hours(mut self, trading_hours: TradingHours) -> Self {
        self.trading_hours = trading_hours;
        self
    }

    /// Keep only the latest `limit` ticks, and stop paging once the pages hold that many.
    ///
    /// The ticks kept are whole seconds: the earliest second kept is never cut, so the result
    /// can hold more than `limit` ticks, by fewer than that second holds. [`TicksBetween::from`]
    /// is then the start of that second and the stop is [`PagingStop::LimitReached`]. A `limit`
    /// smaller than one second's ticks returns that whole second. A `limit` of 0 sends nothing
    /// and returns no ticks.
    ///
    /// # Examples
    #[cfg_attr(
        feature = "sync",
        doc = r#"
```no_run
use ibapi::client::blocking::Client;
use ibapi::contracts::Contract;
use time::macros::datetime;

let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
let contract = Contract::stock("AAPL").build();

let trades = client
    .historical_ticks(&contract)
    .between(datetime!(2026-11-13 14:30 UTC), datetime!(2026-11-13 21:00 UTC))
    .limit(2500)
    .last()
    .expect("historical ticks request failed");

println!("{} trades from {:?}, stopped at {:?}", trades.ticks.len(), trades.from, trades.stop);
```
"#
    )]
    #[cfg_attr(
        feature = "async",
        doc = r#"
```no_run
use ibapi::prelude::*;
use time::macros::datetime;

#[tokio::main]
async fn main() {
    let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    let contract = Contract::stock("AAPL").build();

    let trades = client
        .historical_ticks(&contract)
        .between(datetime!(2026-11-13 14:30 UTC), datetime!(2026-11-13 21:00 UTC))
        .limit(2500)
        .last()
        .await
        .expect("historical ticks request failed");

    println!("{} trades from {:?}, stopped at {:?}", trades.ticks.len(), trades.from, trades.stop);
}
```
"#
    )]
    pub fn limit(mut self, limit: usize) -> Self {
        self.limit = Some(limit);
        self
    }

    /// Set a time budget for all pages and retries, starting when the request starts (on the
    /// async client, when the terminal's future is first polled).
    ///
    /// Each page uses the earlier of this deadline and the client's one-shot deadline.
    /// By default only the client's one-shot timeout applies. A duration beyond the clock's
    /// range leaves the request-wide timeout unset.
    ///
    /// On expiry, [`TicksBetweenError::ticks`] and [`TicksBetweenError::from`] describe
    /// the completed range. [`TicksBetweenError::error`] is [`Error::Timeout`] or,
    /// if the interrupted page received ticks, [`Error::TicksInterrupted`] with those ticks
    /// and [`Error::Timeout`] as its cause.
    ///
    /// The deadline is checked before each send and bounds each wait for a reply, not the send
    /// itself: on either client, a send, including a wait at the client's rate limiter, can
    /// delay the return past it.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::contracts::Contract;
    /// use std::time::Duration;
    /// use time::macros::datetime;
    ///
    /// # fn example(client: &ibapi::Client) {
    /// let contract = Contract::stock("AAPL").build();
    /// let request = client
    ///     .historical_ticks(&contract)
    ///     .between(datetime!(2026-11-13 14:30 UTC), datetime!(2026-11-13 14:35 UTC))
    ///     .request_timeout(Duration::from_secs(30));
    /// # }
    /// ```
    pub fn request_timeout(mut self, timeout: Duration) -> Self {
        self.request_timeout = Some(timeout);
        self
    }
}

#[cfg(feature = "sync")]
impl HistoricalTicksBetweenBuilder<'_, crate::client::sync::Client> {
    /// Fetch the trade ticks in the range.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    /// use time::macros::datetime;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let contract = Contract::stock("AAPL").build();
    ///
    /// let result = client
    ///     .historical_ticks(&contract)
    ///     .between(datetime!(2026-11-13 14:30 UTC), datetime!(2026-11-13 14:35 UTC))
    ///     .last();
    ///
    /// match result {
    ///     Ok(trades) => println!("{} trades, stopped at {:?}", trades.ticks.len(), trades.stop),
    ///     Err(e) => println!("{e}: kept {} trades complete from {:?}", e.ticks.len(), e.from),
    /// }
    /// ```
    pub fn last(self) -> Result<TicksBetween<TickLast>, TicksBetweenError<TickLast>> {
        self.fetch(false)
    }

    /// Fetch the midpoint ticks in the range.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    /// use time::macros::datetime;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let contract = Contract::stock("AAPL").build();
    ///
    /// let ticks = client
    ///     .historical_ticks(&contract)
    ///     .between(datetime!(2026-11-13 14:30 UTC), datetime!(2026-11-13 14:35 UTC))
    ///     .mid_point()
    ///     .expect("historical ticks request failed")
    ///     .ticks;
    ///
    /// println!("{} midpoints", ticks.len());
    /// ```
    pub fn mid_point(self) -> Result<TicksBetween<TickMidpoint>, TicksBetweenError<TickMidpoint>> {
        self.fetch(false)
    }

    /// Fetch the bid/ask ticks in the range. Pass [`IgnoreSize::Yes`] to skip updates that
    /// change only a size; see [`IgnoreSize`].
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::IgnoreSize;
    /// use time::macros::datetime;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let contract = Contract::stock("AAPL").build();
    ///
    /// let ticks = client
    ///     .historical_ticks(&contract)
    ///     .between(datetime!(2026-11-13 14:30 UTC), datetime!(2026-11-13 14:35 UTC))
    ///     .bid_ask(IgnoreSize::No)
    ///     .expect("historical ticks request failed")
    ///     .ticks;
    ///
    /// println!("{} quotes", ticks.len());
    /// ```
    pub fn bid_ask(self, ignore_size: IgnoreSize) -> Result<TicksBetween<TickBidAsk>, TicksBetweenError<TickBidAsk>> {
        self.fetch(matches!(ignore_size, IgnoreSize::Yes))
    }

    fn fetch<T: TickDecoder<T> + PagedTick>(self, ignore_size: bool) -> Result<TicksBetween<T>, TicksBetweenError<T>> {
        crate::market_data::historical::sync::historical_ticks_between::<T>(
            self.client,
            self.contract,
            self.start,
            self.end,
            self.limit,
            self.trading_hours,
            ignore_size,
            self.request_timeout,
        )
    }
}

#[cfg(feature = "async")]
impl HistoricalTicksBetweenBuilder<'_, crate::client::r#async::Client> {
    /// Fetch the trade ticks in the range.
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
    ///     let result = client
    ///         .historical_ticks(&contract)
    ///         .between(datetime!(2026-11-13 14:30 UTC), datetime!(2026-11-13 14:35 UTC))
    ///         .last()
    ///         .await;
    ///
    ///     match result {
    ///         Ok(trades) => println!("{} trades, stopped at {:?}", trades.ticks.len(), trades.stop),
    ///         Err(e) => println!("{e}: kept {} trades complete from {:?}", e.ticks.len(), e.from),
    ///     }
    /// }
    /// ```
    pub async fn last(self) -> Result<TicksBetween<TickLast>, TicksBetweenError<TickLast>> {
        self.fetch(false).await
    }

    /// Fetch the midpoint ticks in the range.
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
    ///     let ticks = client
    ///         .historical_ticks(&contract)
    ///         .between(datetime!(2026-11-13 14:30 UTC), datetime!(2026-11-13 14:35 UTC))
    ///         .mid_point()
    ///         .await
    ///         .expect("historical ticks request failed")
    ///         .ticks;
    ///
    ///     println!("{} midpoints", ticks.len());
    /// }
    /// ```
    pub async fn mid_point(self) -> Result<TicksBetween<TickMidpoint>, TicksBetweenError<TickMidpoint>> {
        self.fetch(false).await
    }

    /// Fetch the bid/ask ticks in the range. Pass [`IgnoreSize::Yes`] to skip updates that
    /// change only a size; see [`IgnoreSize`].
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::prelude::*;
    /// use ibapi::market_data::IgnoreSize;
    /// use time::macros::datetime;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///     let contract = Contract::stock("AAPL").build();
    ///
    ///     let ticks = client
    ///         .historical_ticks(&contract)
    ///         .between(datetime!(2026-11-13 14:30 UTC), datetime!(2026-11-13 14:35 UTC))
    ///         .bid_ask(IgnoreSize::No)
    ///         .await
    ///         .expect("historical ticks request failed")
    ///         .ticks;
    ///
    ///     println!("{} quotes", ticks.len());
    /// }
    /// ```
    pub async fn bid_ask(self, ignore_size: IgnoreSize) -> Result<TicksBetween<TickBidAsk>, TicksBetweenError<TickBidAsk>> {
        self.fetch(matches!(ignore_size, IgnoreSize::Yes)).await
    }

    async fn fetch<T: TickDecoder<T> + PagedTick + Send + 'static>(self, ignore_size: bool) -> Result<TicksBetween<T>, TicksBetweenError<T>> {
        crate::market_data::historical::r#async::historical_ticks_between::<T>(
            self.client,
            self.contract,
            self.start,
            self.end,
            self.limit,
            self.trading_hours,
            ignore_size,
            self.request_timeout,
        )
        .await
    }
}

/// The ticks a [`HistoricalTicksBetweenBuilder`] terminal fetched, and how the paging stopped.
#[derive(Debug, Clone, PartialEq)]
pub struct TicksBetween<T> {
    /// The ticks in the range, oldest first: in `[start, end)`, or before `end` with no
    /// start. Under a limit, the latest whole seconds holding it; see
    /// [`HistoricalTicksBetweenBuilder::limit`].
    pub ticks: Vec<T>,
    /// The time from which [`ticks`](Self::ticks) holds every tick TWS serves before `end`:
    /// `start` when paging reached it, the earliest second kept when the limit dropped older
    /// ticks, and otherwise the earliest complete second fetched. Always the start of a complete
    /// second unless it is `start`. `None` when no page held a tick. To fetch older ticks, page
    /// on with `between(start, from)`: the end is excluded, so no tick is fetched twice.
    pub from: Option<OffsetDateTime>,
    /// Why paging stopped.
    pub stop: PagingStop,
}

/// Why a [`HistoricalTicksBetweenBuilder`] terminal stopped paging.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PagingStop {
    /// A page reached back to `start`: the ticks cover `[start, end)`. A range with no trading,
    /// such as a weekend, ends here with no ticks, as TWS answers with earlier ticks.
    ReachedStart,
    /// A request, ending at [`TicksBetween::from`] (or at `end` when no page held a tick),
    /// returned no earlier ticks, as when the range starts before the history TWS keeps.
    EmptyPage,
    /// The pages held the [`limit`](HistoricalTicksBetweenBuilder::limit) of ticks. Older ticks
    /// may exist before [`TicksBetween::from`]. Also reported when the pages reached `start` but
    /// the limit dropped ticks after it.
    LimitReached,
}

/// The ticks an interrupted historical tick request received, by the kind requested. Carried
/// by [`TicksInterruptedError`].
#[derive(Debug, Clone)]
pub enum HistoricalTickRows {
    /// Rows from a trades request.
    Trades(Vec<TickLast>),
    /// Rows from a bid/ask request.
    BidAsk(Vec<TickBidAsk>),
    /// Rows from a midpoint request.
    Midpoint(Vec<TickMidpoint>),
}

/// A historical tick request that failed after receiving ticks and before TWS marked the reply
/// complete. Carried by [`Error::TicksInterrupted`].
///
/// The ticks may be only part of the reply.
///
/// # Examples
///
/// ```
/// use ibapi::market_data::historical::{HistoricalTickRows, TickLast};
/// use ibapi::Error;
///
/// /// The trades received, complete or not, and the error that cut them short.
/// fn trades_received(result: Result<Vec<TickLast>, Error>) -> (Vec<TickLast>, Option<Error>) {
///     match result {
///         Ok(ticks) => (ticks, None),
///         Err(Error::TicksInterrupted(partial)) => match partial.ticks {
///             HistoricalTickRows::Trades(ticks) => (ticks, Some(partial.error)),
///             _ => (Vec::new(), Some(partial.error)),
///         },
///         Err(e) => (Vec::new(), Some(e)),
///     }
/// }
/// # let _ = trades_received;
/// ```
#[derive(Debug, Clone, thiserror::Error)]
#[error("historical tick request failed after receiving ticks: {error}")]
pub struct TicksInterruptedError {
    /// Why the request failed.
    #[source]
    pub error: Error,
    /// The ticks received, as TWS sent them (oldest first). After a connection reset and a
    /// resend, these are from the last attempt that received any, which may be before the
    /// attempt that produced `error`.
    pub ticks: HistoricalTickRows,
}

/// A failed request in a [`HistoricalTicksBetweenBuilder`] terminal, with the ticks fetched
/// before it.
#[derive(Debug, Clone, thiserror::Error)]
#[error("{error} ({} ticks fetched before the failed request)", .ticks.len())]
pub struct TicksBetweenError<T> {
    /// Why the request failed. If the failed page received ticks, this is
    /// [`Error::TicksInterrupted`] with them. Those ticks are the page as TWS sent it, not
    /// trimmed to the range or to whole seconds as `ticks` is, and they need not reach up to
    /// [`from`](Self::from): a page arrives oldest first, so a cut-off page lacks its latest
    /// ticks, the ones just before `from`.
    #[source]
    pub error: Error,
    /// The ticks in the range from the pages read before the failure, oldest first: complete
    /// from [`from`](Self::from) up to `end`. If a boundary re-fetch fails, this includes the
    /// ticks already observed in the partial second before `from`. Replace that second when
    /// a retry returns it whole.
    pub ticks: Vec<T>,
    /// The earliest complete second fetched, or `None` when no page held a tick.
    pub from: Option<OffsetDateTime>,
}

impl<T> From<TicksBetweenError<T>> for Error {
    fn from(error: TicksBetweenError<T>) -> Self {
        error.error
    }
}

#[cfg(feature = "sync")]
impl<A: TickAnchor> HistoricalTicksBuilder<'_, crate::client::sync::Client, A> {
    /// Submit the request and return trade ticks.
    ///
    /// # Errors
    ///
    /// See [the builder's errors](HistoricalTicksBuilder#errors).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    /// use time::macros::datetime;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let contract = Contract::stock("TSLA").build();
    ///
    /// let ticks = client
    ///     .historical_ticks(&contract)
    ///     .starting(datetime!(2023-04-15 0:00 UTC))
    ///     .count(100)
    ///     .last()
    ///     .expect("historical ticks request failed");
    ///
    /// for tick in &ticks {
    ///     println!("{tick:?}");
    /// }
    /// ```
    pub fn last(self) -> Result<Vec<TickLast>, Error> {
        self.fetch::<TickLast>(false)
    }

    /// Submit the request and return midpoint ticks.
    ///
    /// # Errors
    ///
    /// See [the builder's errors](HistoricalTicksBuilder#errors).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    /// use time::macros::datetime;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let contract = Contract::stock("TSLA").build();
    ///
    /// let ticks = client
    ///     .historical_ticks(&contract)
    ///     .ending(datetime!(2023-04-15 0:00 UTC))
    ///     .count(100)
    ///     .mid_point()
    ///     .expect("historical ticks request failed");
    ///
    /// for tick in &ticks {
    ///     println!("{tick:?}");
    /// }
    /// ```
    pub fn mid_point(self) -> Result<Vec<TickMidpoint>, Error> {
        self.fetch::<TickMidpoint>(false)
    }

    /// Submit the request and return bid/ask ticks. Pass [`IgnoreSize::Yes`]
    /// to skip updates that change only a size; see [`IgnoreSize`].
    ///
    /// # Errors
    ///
    /// See [the builder's errors](HistoricalTicksBuilder#errors).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::IgnoreSize;
    /// use time::macros::datetime;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let contract = Contract::stock("TSLA").build();
    ///
    /// let ticks = client
    ///     .historical_ticks(&contract)
    ///     .starting(datetime!(2023-04-15 0:00 UTC))
    ///     .count(100)
    ///     .bid_ask(IgnoreSize::No)
    ///     .expect("historical ticks request failed");
    ///
    /// for tick in &ticks {
    ///     println!("{tick:?}");
    /// }
    /// ```
    pub fn bid_ask(self, ignore_size: IgnoreSize) -> Result<Vec<TickBidAsk>, Error> {
        self.fetch::<TickBidAsk>(matches!(ignore_size, IgnoreSize::Yes))
    }

    fn fetch<T: TickDecoder<T>>(self, ignore_size: bool) -> Result<Vec<T>, Error> {
        let number_of_ticks = self.checked_count()?;
        let (start, end) = self.anchor.bounds();
        crate::market_data::historical::sync::historical_ticks::<T>(
            self.client,
            self.contract,
            start,
            end,
            number_of_ticks,
            self.trading_hours,
            ignore_size,
            None,
        )
    }
}

#[cfg(feature = "async")]
impl<A: TickAnchor> HistoricalTicksBuilder<'_, crate::client::r#async::Client, A> {
    /// Submit the request and return trade ticks.
    ///
    /// # Errors
    ///
    /// See [the builder's errors](HistoricalTicksBuilder#errors).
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
    ///     let contract = Contract::stock("TSLA").build();
    ///
    ///     let ticks = client
    ///         .historical_ticks(&contract)
    ///         .starting(datetime!(2023-04-15 0:00 UTC))
    ///         .count(100)
    ///         .last()
    ///         .await
    ///         .expect("historical ticks request failed");
    ///
    ///     for tick in &ticks {
    ///         println!("{tick:?}");
    ///     }
    /// }
    /// ```
    pub async fn last(self) -> Result<Vec<TickLast>, Error> {
        self.fetch::<TickLast>(false).await
    }

    /// Submit the request and return midpoint ticks.
    ///
    /// # Errors
    ///
    /// See [the builder's errors](HistoricalTicksBuilder#errors).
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
    ///     let contract = Contract::stock("TSLA").build();
    ///
    ///     let ticks = client
    ///         .historical_ticks(&contract)
    ///         .ending(datetime!(2023-04-15 0:00 UTC))
    ///         .count(100)
    ///         .mid_point()
    ///         .await
    ///         .expect("historical ticks request failed");
    ///
    ///     for tick in &ticks {
    ///         println!("{tick:?}");
    ///     }
    /// }
    /// ```
    pub async fn mid_point(self) -> Result<Vec<TickMidpoint>, Error> {
        self.fetch::<TickMidpoint>(false).await
    }

    /// Submit the request and return bid/ask ticks. Pass [`IgnoreSize::Yes`]
    /// to skip updates that change only a size; see [`IgnoreSize`].
    ///
    /// # Errors
    ///
    /// See [the builder's errors](HistoricalTicksBuilder#errors).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::prelude::*;
    /// use ibapi::market_data::IgnoreSize;
    /// use time::macros::datetime;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///     let contract = Contract::stock("TSLA").build();
    ///
    ///     let ticks = client
    ///         .historical_ticks(&contract)
    ///         .starting(datetime!(2023-04-15 0:00 UTC))
    ///         .count(100)
    ///         .bid_ask(IgnoreSize::No)
    ///         .await
    ///         .expect("historical ticks request failed");
    ///
    ///     for tick in &ticks {
    ///         println!("{tick:?}");
    ///     }
    /// }
    /// ```
    pub async fn bid_ask(self, ignore_size: IgnoreSize) -> Result<Vec<TickBidAsk>, Error> {
        self.fetch::<TickBidAsk>(matches!(ignore_size, IgnoreSize::Yes)).await
    }

    async fn fetch<T: TickDecoder<T> + Send + 'static>(self, ignore_size: bool) -> Result<Vec<T>, Error> {
        let number_of_ticks = self.checked_count()?;
        let (start, end) = self.anchor.bounds();
        crate::market_data::historical::r#async::historical_ticks::<T>(
            self.client,
            self.contract,
            start,
            end,
            number_of_ticks,
            self.trading_hours,
            ignore_size,
            None,
        )
        .await
    }
}
