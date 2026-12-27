use std::ops::ControlFlow;

use time::OffsetDateTime;
use tokio::time::Instant;

use crate::client::ids::RequestId;
use crate::client::ClientRequestBuilders;
use crate::common::deadline::{deadline_after, earliest};
use crate::common::request_helpers::{self, empty_on_end_of_stream, OneShotKind};
use crate::common::retry::retry_on_connection_reset;
use crate::contracts::Contract;
use crate::subscriptions::r#async::Subscription;
use crate::transport::common::lock;
use crate::{Client, Error};

use super::common::bar_pages::{self, BarPages};
use super::common::tick_pages::{PagedTick, TickPages, MAX_TICKS_PER_REQUEST};
use super::common::{self, encoders};
use super::{
    interrupted, BarRequest, BarSize, Duration, HeadTimestampRequest, HistogramEntry, HistogramRequest, HistoricalData, HistoricalDataFrame, OnSent,
    PagingStop, Schedule, ScheduleRequest, TickDecoder, TickFrame, TicksBetween, TicksBetweenError, WhatToShow,
};
use crate::market_data::TradingHours;

// === Public API Functions ===

impl Client {
    /// Returns the timestamp of earliest available historical data for a contract and data type.
    ///
    /// # Arguments
    /// * `contract` - [Contract] to retrieve the head timestamp for.
    /// * `what_to_show` - requested bar type: [WhatToShow].
    /// * `trading_hours` - Use [TradingHours::Regular] for data generated only during regular trading hours, or [TradingHours::Extended] to include data from outside regular trading hours.
    ///
    /// # Errors
    /// [`Error::Timeout`] if TWS hasn't answered within the client's one-shot bound; see [`one_shot_timeout`](crate::ClientBuilder::one_shot_timeout).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::Client;
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::historical::WhatToShow;
    /// use ibapi::market_data::TradingHours;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///
    ///     let contract = Contract::stock("MSFT").build();
    ///     let result = client
    ///         .head_timestamp(&contract, WhatToShow::Trades, TradingHours::Regular)
    ///         .await
    ///         .expect("head timestamp failed");
    ///
    ///     println!("head_timestamp: {result:?}");
    /// }
    /// ```
    pub async fn head_timestamp(&self, contract: &Contract, what_to_show: WhatToShow, trading_hours: TradingHours) -> Result<OffsetDateTime, Error> {
        request_helpers::one_shot_cancelling::<HeadTimestampRequest>(self, |request_id| {
            encoders::encode_request_head_timestamp(request_id, contract, what_to_show, trading_hours.use_rth())
        })
        .await
    }

    /// Build a request for historical bar data.
    ///
    /// Required: a date spec via either [`HistoricalDataBuilder::duration`](super::HistoricalDataBuilder::duration)
    /// (with optional [`HistoricalDataBuilder::ending`](super::HistoricalDataBuilder::ending)) or
    /// [`HistoricalDataBuilder::between`](super::HistoricalDataBuilder::between). Terminals:
    /// [`HistoricalDataBuilder::fetch`](super::HistoricalDataBuilder::fetch) for a one-shot
    /// [`HistoricalData`] result; [`HistoricalDataBuilder::subscribe`](super::HistoricalDataBuilder::subscribe)
    /// and [`HistoricalDataBuilder::subscribe_with_updates`](super::HistoricalDataBuilder::subscribe_with_updates)
    /// for a `Subscription<HistoricalDataFrame>` that yields frames as they arrive.
    ///
    /// # Arguments
    /// * `contract` - Contract object that is subject of query
    /// * `bar_size` - Bar size (resolution)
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
    ///     // IBKR-native: amount of data ending at a specific time (or now)
    ///     let bars = client
    ///         .historical_data(&contract, HistoricalBarSize::Hour)
    ///         .what_to_show(HistoricalWhatToShow::Trades)
    ///         .duration(7.days())
    ///         .fetch()
    ///         .await
    ///         .expect("historical data request failed");
    ///
    ///     // Convenience: explicit date range; bars outside it are dropped
    ///     let bars = client
    ///         .historical_data(&contract, HistoricalBarSize::Hour)
    ///         .between(datetime!(2023-04-08 0:00 UTC), datetime!(2023-04-15 0:00 UTC))
    ///         .fetch()
    ///         .await
    ///         .expect("historical data request failed");
    ///     let _ = bars;
    /// }
    /// ```
    pub fn historical_data<'a>(&'a self, contract: &'a Contract, bar_size: BarSize) -> super::HistoricalDataBuilder<'a, Self> {
        super::HistoricalDataBuilder::new(self, contract, bar_size, self.mint_request_id())
    }

    /// Build a request for [`Schedule`] data over the given duration.
    ///
    /// Defaults to regular trading hours, anchored at the current time. Use
    /// [`HistoricalScheduleBuilder::trading_hours`](super::HistoricalScheduleBuilder::trading_hours)
    /// to include extended-hours sessions, and
    /// [`HistoricalScheduleBuilder::ending`](super::HistoricalScheduleBuilder::ending)
    /// to anchor at a specific end date.
    ///
    /// # Arguments
    /// * `contract` - [Contract] to retrieve [Schedule] for.
    /// * `duration` - [Duration] of the interval to retrieve.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::prelude::*;
    /// use ibapi::market_data::TradingHours;
    /// use time::macros::datetime;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///     let contract = Contract::stock("GM").build();
    ///
    ///     // Anchored to a specific end date:
    ///     let schedule = client
    ///         .historical_schedule(&contract, 30.days())
    ///         .ending(datetime!(2023-04-15 0:00 UTC))
    ///         .fetch()
    ///         .await
    ///         .expect("historical schedule request failed");
    ///
    ///     // Extended-hours sessions, ending now:
    ///     let schedule = client
    ///         .historical_schedule(&contract, 30.days())
    ///         .trading_hours(TradingHours::Extended)
    ///         .fetch()
    ///         .await
    ///         .expect("historical schedule request failed");
    ///
    ///     for session in &schedule.sessions {
    ///         println!("{session:?}");
    ///     }
    /// }
    /// ```
    pub fn historical_schedule<'a>(&'a self, contract: &'a Contract, duration: Duration) -> super::HistoricalScheduleBuilder<'a, Self> {
        super::HistoricalScheduleBuilder::new(self, contract, duration)
    }

    /// Build a request for historical time & sales data (tick-by-tick).
    ///
    /// The terminal method selects the tick type:
    /// [`HistoricalTicksBuilder::last`](super::HistoricalTicksBuilder::last) /
    /// `.mid_point()` / `.bid_ask(IgnoreSize)`. Use
    /// [`HistoricalTicksBuilder::starting`](super::HistoricalTicksBuilder::starting) /
    /// `.ending()` to anchor the query: TWS takes exactly one, and the terminals
    /// exist only once it is set. The terminal sends the request and returns the
    /// complete reply as a `Vec`; `.count(n)` sets how many ticks it asks for
    /// (default 1000, the most TWS serves). To fetch every tick in a range, use
    /// `.between(start, end)` or `.latest(limit, end)`, which page.
    ///
    /// # Arguments
    /// * `contract` - [Contract] object that is subject of query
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
    ///     // Trade ticks anchored at a start date:
    ///     let trades = client
    ///         .historical_ticks(&contract)
    ///         .starting(datetime!(2023-04-15 0:00 UTC))
    ///         .count(100)
    ///         .last()
    ///         .await
    ///         .expect("historical ticks request failed");
    ///
    ///     for tick in &trades {
    ///         println!("{tick:?}");
    ///     }
    ///
    ///     // Bid/ask ticks anchored at an end date, skipping size-only updates:
    ///     let _quotes = client
    ///         .historical_ticks(&contract)
    ///         .ending(datetime!(2023-04-15 0:00 UTC))
    ///         .count(100)
    ///         .bid_ask(IgnoreSize::Yes)
    ///         .await
    ///         .expect("historical ticks request failed");
    /// }
    /// ```
    pub fn historical_ticks<'a>(&'a self, contract: &'a Contract) -> super::HistoricalTicksBuilder<'a, Self> {
        super::HistoricalTicksBuilder::new(self, contract)
    }

    /// Requests a histogram of the contract's traded volume by price over a period.
    ///
    /// # Arguments
    /// * `contract`      - [Contract] to retrieve [Histogram Entries](HistogramEntry) for.
    /// * `period`        - How far back the histogram reaches, ending now: any [`Duration`],
    ///   such as `3.days()`, `2.weeks()` or `Duration::MONTH`. TWS answered seconds through
    ///   years (live: 2026-12-02, paper, after hours: "1 year" took 95 s, "2 years" 166 s). A
    ///   count of seconds is not the same span as the matching days or weeks (`docs/wire-facts/market-data.md#histogram-periods-spell-the-unit-out`).
    /// * `trading_hours` - Regular trading hours only, or include extended hours.
    ///
    /// # Errors
    /// - [`Error::Validation`], with nothing sent, for a `period` whose count is zero or
    ///   negative: TWS rejects it with 321.
    /// - [`Error::Timeout`] if TWS hasn't answered within the client's one-shot bound; see [`one_shot_timeout`](crate::ClientBuilder::one_shot_timeout).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::Client;
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::historical::ToDuration;
    /// use ibapi::market_data::TradingHours;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///
    ///     let contract = Contract::stock("GM").build();
    ///     let histogram = client
    ///         .histogram_data(&contract, 3.days(), TradingHours::Regular)
    ///         .await
    ///         .expect("histogram request failed");
    ///
    ///     for item in &histogram {
    ///         println!("{item:?}");
    ///     }
    /// }
    /// ```
    pub async fn histogram_data(&self, contract: &Contract, period: Duration, trading_hours: TradingHours) -> Result<Vec<HistogramEntry>, Error> {
        let period = period.check()?;
        request_helpers::one_shot_cancelling::<HistogramRequest>(self, |request_id| {
            encoders::encode_request_histogram_data(request_id, contract, period, trading_hours.use_rth())
        })
        .await
        .or_else(empty_on_end_of_stream)
    }
}

pub(crate) async fn historical_data(
    client: &Client,
    request: BarRequest<'_>,
    request_id: RequestId,
    request_deadline: Option<Instant>,
    on_sent: &mut OnSent<'_>,
) -> Result<HistoricalData, Error> {
    common::validate_historical_data(request.end_date, request.what_to_show)?;
    // Before pacing, so a request TWS would refuse takes no pacer slot.
    request.check_duration()?;
    // Before the one-shot deadline, so a wait for the pacer is timed only by the request's. A
    // resend is counted without waiting: it is a new request to IB, but the deadline is already
    // running.
    pace_within(client, request.pacer_slots(), request_deadline).await?;
    // One deadline for both reads and every resend.
    let page_deadline = request_helpers::one_shot_deadline(client, OneShotKind::Download);
    let deadline = earliest(request_deadline, page_deadline);
    let mut first_id = Some(request_id);
    // Each attempt's future reaches the callback; the lock is held only for the call.
    let on_sent = std::sync::Mutex::new(on_sent);

    retry_on_connection_reset(client, deadline, || {
        // The first attempt uses the builder's id; a resend takes a new one.
        let first_id = first_id.take();
        let on_sent = &on_sent;
        async move {
            request_helpers::check_deadline(deadline)?;
            let builder = match first_id {
                Some(id) => client.request_with_id(id),
                None => {
                    count_resend(client, request.pacer_slots());
                    client.request()
                }
            };
            let id = builder.request_id();
            let message = request.encode(id, false)?;

            // The window frame is a second read, which is why this is not a
            // one-shot and cannot use the helpers in `common::request_helpers`.
            // Dropping the subscription before it, on any error below or with
            // the future, sends TWS's cancel; after it, nothing is sent.
            let mut subscription = builder.send::<HistoricalDataFrame>(message).await?;
            (lock(on_sent))(id);

            let bars = request_helpers::next_frame(&mut subscription, deadline).await?.into_bars()?;
            // Only the window frame proves the download is complete, so a close
            // before it is an error.
            let (start, end) = request_helpers::next_frame(&mut subscription, deadline).await?.into_window()?;

            Ok(HistoricalData { start, end, bars })
        }
    })
    .await
}

// Pages `historical_data` backward over a range one request cannot serve; see `BarPages` for the
// rules. Each page is one `historical_data` call, so it takes its own one-shot deadline, capped
// by `request_deadline`, and is resent after a connection reset. The first page goes out under
// `request_id`, the builder's; later pages mint their own.
pub(crate) async fn historical_data_between(
    client: &Client,
    request: BarRequest<'_>,
    request_id: RequestId,
    mut pages: BarPages,
    request_deadline: Option<Instant>,
    on_sent: &mut OnSent<'_>,
) -> Result<HistoricalData, Error> {
    let mut first_id = Some(request_id);
    let mut last_sent: Option<Instant> = None;
    while let Some((end_date, duration)) = pages.next_request() {
        if let Some(sent) = last_sent {
            let wait = bar_pages::request_wait(sent.elapsed());
            if request_deadline.is_some_and(|deadline| Instant::now() + wait >= deadline) {
                return Err(pages.fail(Error::Timeout));
            }
            tokio::time::sleep(wait).await;
        }
        last_sent = Some(Instant::now());
        let request_id = first_id.take().unwrap_or_else(|| client.mint_request_id());
        let page = BarRequest {
            end_date: Some(end_date),
            duration,
            ..request
        };
        pages = pages.with_response(historical_data(client, page, request_id, request_deadline, &mut *on_sent).await)?;
    }
    pages.finish()
}

/// Waits for the request's `slots` when the client has a pacer and the request is counted.
async fn pace(client: &Client, slots: u32) {
    if let Some(pacer) = client.historical_pacer().filter(|_| slots > 0) {
        pacer.acquire(slots).await;
    }
}

/// As [`pace`], but `Error::Timeout`, taking no slot and sending nothing, when the slots come
/// at or after `request_deadline`.
async fn pace_within(client: &Client, slots: u32, request_deadline: Option<Instant>) -> Result<(), Error> {
    let Some(request_deadline) = request_deadline else {
        pace(client, slots).await;
        return Ok(());
    };
    let Some(pacer) = client.historical_pacer().filter(|_| slots > 0) else {
        return Ok(());
    };
    if pacer
        .acquire_within(slots, request_deadline.saturating_duration_since(Instant::now()))
        .await
    {
        Ok(())
    } else {
        Err(Error::Timeout)
    }
}

/// Records a resend's `slots` without waiting for them when the request is counted.
fn count_resend(client: &Client, slots: u32) {
    if let Some(pacer) = client.historical_pacer().filter(|_| slots > 0) {
        pacer.record(std::time::Instant::now(), slots);
    }
}

/// `request.end_date` is `None`: IBKR requires it with `keep_up_to_date`.
/// The context flag keeps the mid-stream `End` from skipping drop's cancel.
pub(crate) async fn historical_data_updates(
    client: &Client,
    request: BarRequest<'_, impl FnOnce() -> Duration>,
    request_id: RequestId,
    buffer_limit: Option<usize>,
    on_sent: &mut OnSent<'_>,
) -> Result<Subscription<HistoricalDataFrame>, Error> {
    common::validate_historical_data_updates(request.end_date, request.what_to_show)?;
    pace(client, request.pacer_slots()).await;
    let message = request.resolve_duration().encode(request_id.raw(), true)?;
    let context = client.decoder_context().with_keep_up_to_date(true);
    let subscription = client
        .request_with_id(request_id)
        .send_capped_with_context(message, buffer_limit, context)
        .await?;
    on_sent(request_id.raw());
    Ok(subscription)
}

/// Sent once, never resent: the caller owns the request. Reached through
/// [`HistoricalDataBuilder::subscribe`](super::HistoricalDataBuilder::subscribe).
pub(crate) async fn historical_data_subscription(
    client: &Client,
    request: BarRequest<'_>,
    request_id: RequestId,
    buffer_limit: Option<usize>,
    on_sent: &mut OnSent<'_>,
) -> Result<Subscription<HistoricalDataFrame>, Error> {
    common::validate_historical_data(request.end_date, request.what_to_show)?;
    // Before pacing, so a request TWS would refuse takes no pacer slot.
    request.check_duration()?;
    pace(client, request.pacer_slots()).await;
    let message = request.encode(request_id.raw(), false)?;
    let subscription = client.request_with_id(request_id).send_capped(message, buffer_limit).await?;
    on_sent(request_id.raw());
    Ok(subscription)
}

// pub(crate) internal plumbing called from `HistoricalTicksBuilder`; the
// public API is already a builder, so flat args here are the deliberate
// seam between the typed builder and the wire encoder. Internal, so the param
// budget doesn't apply.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn historical_ticks<T: TickDecoder<T> + Send + 'static>(
    client: &Client,
    contract: &Contract,
    start: Option<OffsetDateTime>,
    end: Option<OffsetDateTime>,
    number_of_ticks: i32,
    trading_hours: TradingHours,
    ignore_size: bool,
    request_deadline: Option<Instant>,
) -> Result<Vec<T>, Error> {
    let page_deadline = request_helpers::one_shot_deadline(client, OneShotKind::Download);
    let deadline = earliest(request_deadline, page_deadline);

    let partial = std::sync::Mutex::new(Vec::new());
    retry_on_connection_reset(client, deadline, || {
        let partial = &partial;
        async move {
            request_helpers::check_deadline(deadline)?;
            let builder = client.request();
            let request = encoders::encode_request_historical_ticks(
                builder.request_id(),
                contract,
                start,
                end,
                number_of_ticks,
                T::WHAT_TO_SHOW,
                trading_hours.use_rth(),
                ignore_size,
            )?;

            // Dropping the subscription before the `done` frame, on any error
            // below or with the future, sends TWS's cancel; after it, nothing is
            // sent.
            // The send itself is not bounded, as on the blocking client: a timeout that
            // lands mid-write would break the socket and reconnect the whole client.
            let mut subscription = builder.send::<TickFrame<T>>(request).await?;

            let mut ticks = Vec::new();
            loop {
                let (batch, done) = match request_helpers::next_frame(&mut subscription, deadline)
                    .await
                    .and_then(TickFrame::into_ticks)
                {
                    Ok(frame) => frame,
                    Err(error) => {
                        if !ticks.is_empty() {
                            *lock(partial) = ticks;
                        }
                        return Err(error);
                    }
                };
                ticks.extend(batch);
                if done {
                    return Ok(ticks);
                }
            }
        }
    })
    .await
    .map_err(|error| {
        let ticks = std::mem::take(&mut *lock(&partial));
        interrupted(error, ticks)
    })
}

// Pages `historical_ticks` backward from `end`, back to `start` or until `limit` ticks; see
// `TickPages` for the rules. Each page and its retries share a one-shot deadline capped
// by the deadline for the whole request.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn historical_ticks_between<T: TickDecoder<T> + PagedTick + Send + 'static>(
    client: &Client,
    contract: &Contract,
    start: Option<OffsetDateTime>,
    end: OffsetDateTime,
    limit: Option<usize>,
    trading_hours: TradingHours,
    ignore_size: bool,
    request_timeout: Option<std::time::Duration>,
) -> Result<TicksBetween<T>, TicksBetweenError<T>> {
    let request_deadline = request_timeout.and_then(deadline_after);
    let mut pages = TickPages::new(start, end, limit)?;

    loop {
        if pages.limit_reached() {
            return Ok(pages.finish(PagingStop::LimitReached));
        }

        let page = historical_ticks::<T>(
            client,
            contract,
            None,
            Some(pages.request_end()),
            MAX_TICKS_PER_REQUEST,
            trading_hours,
            ignore_size,
            request_deadline,
        )
        .await;
        match page {
            Ok(page) => {
                if let ControlFlow::Break(stop) = pages.push(page) {
                    return Ok(pages.finish(stop));
                }
            }
            Err(error) => return Err(pages.fail(error)),
        }
    }
}

pub(crate) async fn historical_schedule(
    client: &Client,
    contract: &Contract,
    end_date: Option<OffsetDateTime>,
    duration: Duration,
    trading_hours: TradingHours,
) -> Result<Schedule, Error> {
    request_helpers::one_shot_cancelling::<ScheduleRequest>(client, |request_id| {
        encoders::encode_request_historical_data(
            request_id,
            contract,
            end_date,
            duration,
            BarSize::Day,
            WhatToShow::Schedule,
            trading_hours.use_rth(),
            false,
        )
    })
    .await
}

#[cfg(test)]
#[path = "async_tests.rs"]
mod tests;
