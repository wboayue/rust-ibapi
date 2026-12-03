//! Fluent builders for the Wall Street Horizon event-data API.
//!
//! Same shape as the historical-data builders: generic over `'a` + client type,
//! defaults in `new()`, `mut self`-returning setters, per-feature terminal
//! `impl` blocks. See
//! [`HistoricalScheduleBuilder`](crate::market_data::historical::HistoricalScheduleBuilder)
//! for the canonical example.
//!
//! Both entry points took one required argument and two to four `Option`s that
//! every caller in the tree — examples and integration tests alike — passed as
//! `None`. See [param budget](../../docs/rules/style/param-budget.md).

use time::Date;

use crate::contracts::ContractId;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::wsh::common::encoders::EventTarget;
use crate::wsh::{AutoFill, WshEventData};
use crate::Error;

#[cfg(test)]
#[path = "builder_tests.rs"]
mod tests;

/// Builder for Wall Street Horizon events on one contract.
#[must_use = "WshEventDataBuilder does nothing until you call .fetch()"]
pub struct WshEventDataBuilder<'a, C> {
    client: &'a C,
    contract_id: i32,
    start_date: Option<Date>,
    end_date: Option<Date>,
    limit: Option<u16>,
    auto_fill: Option<AutoFill>,
}

impl<'a, C> WshEventDataBuilder<'a, C> {
    pub(crate) fn new(client: &'a C, contract_id: impl Into<ContractId>) -> Self {
        Self {
            client,
            contract_id: contract_id.into().value(),
            start_date: None,
            end_date: None,
            limit: None,
            auto_fill: None,
        }
    }

    /// Return events on or after `start_date`.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use time::macros::date;
    ///
    /// # fn example(client: &ibapi::Client) {
    /// // AAPL events from 2026-01-01 on; `.fetch()` sends the request.
    /// let request = client.wsh_event_data_by_contract(265598).starting(date!(2026 - 01 - 01));
    /// # }
    /// ```
    pub fn starting(mut self, start_date: Date) -> Self {
        self.start_date = Some(start_date);
        self
    }

    /// Return events on or before `end_date`.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use time::macros::date;
    ///
    /// # fn example(client: &ibapi::Client) {
    /// // AAPL events in the first quarter of 2026.
    /// let request = client
    ///     .wsh_event_data_by_contract(265598)
    ///     .starting(date!(2026 - 01 - 01))
    ///     .ending(date!(2026 - 03 - 31));
    /// # }
    /// ```
    pub fn ending(mut self, end_date: Date) -> Self {
        self.end_date = Some(end_date);
        self
    }

    /// Cap the number of events returned. Non-negative by type; the client does not check an upper bound.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # fn example(client: &ibapi::Client) {
    /// let request = client.wsh_event_data_by_contract(265598).limit(10);
    /// # }
    /// ```
    pub fn limit(mut self, limit: u16) -> Self {
        self.limit = Some(limit);
        self
    }

    /// Ask TWS to fill event data for related contracts. See [`AutoFill`].
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::wsh::AutoFill;
    ///
    /// # fn example(client: &ibapi::Client) {
    /// let auto_fill = AutoFill {
    ///     watchlist: true,
    ///     ..Default::default()
    /// };
    /// let request = client.wsh_event_data_by_contract(265598).auto_fill(auto_fill);
    /// # }
    /// ```
    pub fn auto_fill(mut self, auto_fill: AutoFill) -> Self {
        self.auto_fill = Some(auto_fill);
        self
    }
}

/// Builder for Wall Street Horizon events matching a JSON filter.
#[must_use = "WshEventFilterBuilder does nothing until you call .fetch() or .subscribe()"]
pub struct WshEventFilterBuilder<'a, C> {
    client: &'a C,
    filter: &'a str,
    start_date: Option<Date>,
    end_date: Option<Date>,
    limit: Option<u16>,
    auto_fill: Option<AutoFill>,
}

impl<'a, C> WshEventFilterBuilder<'a, C> {
    pub(crate) fn new(client: &'a C, filter: &'a str) -> Self {
        Self {
            client,
            filter,
            start_date: None,
            end_date: None,
            limit: None,
            auto_fill: None,
        }
    }

    /// Return events on or after `start_date`. Sent in the same `YYYYMMDD` form as
    /// [`WshEventDataBuilder::starting`].
    ///
    /// # Examples
    #[cfg_attr(
        feature = "sync",
        doc = r#"
```no_run
use ibapi::client::blocking::Client;
use time::macros::date;

let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");

let events = client
    .wsh_event_data_by_filter("{}")
    .starting(date!(2024 - 01 - 01))
    .ending(date!(2024 - 03 - 31))
    .fetch()
    .expect("request failed");
println!("{}", events.data_json);
```
"#
    )]
    #[cfg_attr(
        feature = "async",
        doc = r#"
```no_run
use ibapi::prelude::*;
use time::macros::date;

#[tokio::main]
async fn main() {
    let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");

    let events = client
        .wsh_event_data_by_filter("{}")
        .starting(date!(2024 - 01 - 01))
        .ending(date!(2024 - 03 - 31))
        .fetch()
        .await
        .expect("request failed");
    println!("{}", events.data_json);
}
```
"#
    )]
    pub fn starting(mut self, start_date: Date) -> Self {
        self.start_date = Some(start_date);
        self
    }

    /// Return events on or before `end_date`. Sent in the same `YYYYMMDD` form as
    /// [`WshEventDataBuilder::ending`].
    ///
    /// # Examples
    #[cfg_attr(
        feature = "sync",
        doc = r#"
```no_run
use ibapi::client::blocking::Client;
use time::macros::date;

let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");

let events = client
    .wsh_event_data_by_filter("{}")
    .ending(date!(2024 - 03 - 31))
    .fetch()
    .expect("request failed");
println!("{}", events.data_json);
```
"#
    )]
    #[cfg_attr(
        feature = "async",
        doc = r#"
```no_run
use ibapi::prelude::*;
use time::macros::date;

#[tokio::main]
async fn main() {
    let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");

    let events = client
        .wsh_event_data_by_filter("{}")
        .ending(date!(2024 - 03 - 31))
        .fetch()
        .await
        .expect("request failed");
    println!("{}", events.data_json);
}
```
"#
    )]
    pub fn ending(mut self, end_date: Date) -> Self {
        self.end_date = Some(end_date);
        self
    }

    /// Cap the number of events returned. Non-negative by type; the client does not check an upper bound.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # fn example(client: &ibapi::Client) {
    /// let filter = r#"{"watchlist": ["8314"]}"#;
    /// // `.fetch()` or `.subscribe()` sends the request.
    /// let request = client.wsh_event_data_by_filter(filter).limit(10);
    /// # }
    /// ```
    pub fn limit(mut self, limit: u16) -> Self {
        self.limit = Some(limit);
        self
    }

    /// Ask TWS to fill event data for related contracts. See [`AutoFill`].
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::wsh::AutoFill;
    ///
    /// # fn example(client: &ibapi::Client) {
    /// let filter = r#"{"watchlist": ["8314"]}"#;
    /// let auto_fill = AutoFill {
    ///     portfolio: true,
    ///     ..Default::default()
    /// };
    /// let request = client.wsh_event_data_by_filter(filter).auto_fill(auto_fill);
    /// # }
    /// ```
    pub fn auto_fill(mut self, auto_fill: AutoFill) -> Self {
        self.auto_fill = Some(auto_fill);
        self
    }
}

#[cfg(feature = "sync")]
impl<'a> WshEventDataBuilder<'a, crate::client::sync::Client> {
    /// Submit the request and return the [`WshEventData`].
    ///
    /// # Errors
    /// [`Error::Timeout`] if TWS hasn't answered within the client's one-shot bound; see [`one_shot_timeout`](crate::client::blocking::ClientBuilder::one_shot_timeout).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use time::macros::date;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    ///
    /// // Everything WSH has for the contract:
    /// let events = client.wsh_event_data_by_contract(76792991).fetch().expect("request failed");
    /// println!("{events:?}");
    ///
    /// // Narrowed to a date range:
    /// let events = client
    ///     .wsh_event_data_by_contract(76792991)
    ///     .starting(date!(2024 - 01 - 01))
    ///     .ending(date!(2024 - 03 - 31))
    ///     .limit(50)
    ///     .fetch()
    ///     .expect("request failed");
    /// println!("{events:?}");
    /// ```
    pub fn fetch(self) -> Result<WshEventData, Error> {
        crate::wsh::sync::fetch_event_data(
            self.client,
            EventTarget::Contract(self.contract_id),
            self.start_date,
            self.end_date,
            self.limit,
            self.auto_fill,
        )
    }
}

#[cfg(feature = "sync")]
impl<'a> WshEventFilterBuilder<'a, crate::client::sync::Client> {
    /// Submit the request and return TWS's first answer, as [`WshEventDataBuilder::fetch`] does
    /// for a contract: both send the same request message and get the same reply. The first answer
    /// ends the request on this side, so no cancel is sent after it (a request dropped before its
    /// answer is cancelled). Whether TWS sends more than one answer to a filter request, or pushes
    /// later updates, is not established (#1496); any later frame is dropped.
    /// [`subscribe`](Self::subscribe) reads every answer.
    ///
    /// # Errors
    /// [`Error::Timeout`] if TWS hasn't answered within the client's one-shot bound; see [`one_shot_timeout`](crate::client::blocking::ClientBuilder::one_shot_timeout).
    /// [`Error::Notice`] for a TWS error such as 10276, which a paper account without the WSH
    /// subscription draws.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    ///
    /// // See https://www.interactivebrokers.com/campus/ibkr-api-page/twsapi-doc/#wsheventdata-object
    /// let events = client.wsh_event_data_by_filter("{}").limit(10).fetch().expect("request failed");
    /// println!("{}", events.data_json);
    /// ```
    pub fn fetch(self) -> Result<WshEventData, Error> {
        crate::wsh::sync::fetch_event_data(
            self.client,
            EventTarget::Filter(self.filter),
            self.start_date,
            self.end_date,
            self.limit,
            self.auto_fill,
        )
    }

    /// Submit the request and return a subscription of every answer TWS sends.
    ///
    /// The subscription does not end by itself: TWS sends no end marker for WSH event data, so
    /// a plain `for` loop blocks after the last answer. Bound the read, as below, or use
    /// [`fetch`](Self::fetch) for the first answer.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use std::time::Duration;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    ///
    /// // See https://www.interactivebrokers.com/campus/ibkr-api-page/twsapi-doc/#wsheventdata-object
    /// let subscription = client.wsh_event_data_by_filter("{}").limit(10).subscribe().expect("request failed");
    ///
    /// // Stops once no answer has arrived for 10 seconds.
    /// for event in subscription.timeout_iter_data(Duration::from_secs(10)) {
    ///     println!("{:?}", event.expect("decode error"));
    /// }
    /// ```
    pub fn subscribe(self) -> Result<crate::subscriptions::sync::Subscription<WshEventData>, Error> {
        crate::wsh::sync::wsh_event_data_by_filter(self.client, self.filter, self.start_date, self.end_date, self.limit, self.auto_fill)
    }
}

#[cfg(feature = "async")]
impl<'a> WshEventDataBuilder<'a, crate::client::r#async::Client> {
    /// Submit the request and return the [`WshEventData`].
    ///
    /// # Errors
    /// [`Error::Timeout`] if TWS hasn't answered within the client's one-shot bound; see [`one_shot_timeout`](crate::ClientBuilder::one_shot_timeout).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::Client;
    /// use time::macros::date;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///
    ///     // Everything WSH has for the contract:
    ///     let events = client.wsh_event_data_by_contract(76792991).fetch().await.expect("request failed");
    ///     println!("{events:?}");
    ///
    ///     // Narrowed to a date range:
    ///     let events = client
    ///         .wsh_event_data_by_contract(76792991)
    ///         .starting(date!(2024 - 01 - 01))
    ///         .ending(date!(2024 - 03 - 31))
    ///         .limit(50)
    ///         .fetch()
    ///         .await
    ///         .expect("request failed");
    ///     println!("{events:?}");
    /// }
    /// ```
    pub async fn fetch(self) -> Result<WshEventData, Error> {
        crate::wsh::r#async::fetch_event_data(
            self.client,
            EventTarget::Contract(self.contract_id),
            self.start_date,
            self.end_date,
            self.limit,
            self.auto_fill,
        )
        .await
    }
}

#[cfg(feature = "async")]
impl<'a> WshEventFilterBuilder<'a, crate::client::r#async::Client> {
    /// Submit the request and return TWS's first answer, as [`WshEventDataBuilder::fetch`] does
    /// for a contract: both send the same request message and get the same reply. The first answer
    /// ends the request on this side, so no cancel is sent after it (a request dropped before its
    /// answer is cancelled). Whether TWS sends more than one answer to a filter request, or pushes
    /// later updates, is not established (#1496); any later frame is dropped.
    /// [`subscribe`](Self::subscribe) reads every answer.
    ///
    /// # Errors
    /// [`Error::Timeout`] if TWS hasn't answered within the client's one-shot bound; see [`one_shot_timeout`](crate::ClientBuilder::one_shot_timeout).
    /// [`Error::Notice`] for a TWS error such as 10276, which a paper account without the WSH
    /// subscription draws.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::Client;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///
    ///     // See https://www.interactivebrokers.com/campus/ibkr-api-page/twsapi-doc/#wsheventdata-object
    ///     let events = client.wsh_event_data_by_filter("{}").limit(10).fetch().await.expect("request failed");
    ///     println!("{}", events.data_json);
    /// }
    /// ```
    pub async fn fetch(self) -> Result<WshEventData, Error> {
        crate::wsh::r#async::fetch_event_data(
            self.client,
            EventTarget::Filter(self.filter),
            self.start_date,
            self.end_date,
            self.limit,
            self.auto_fill,
        )
        .await
    }

    /// Submit the request and return a subscription of every answer TWS sends.
    ///
    /// The subscription does not end by itself: TWS sends no end marker for WSH event data, so
    /// a plain read loop waits after the last answer. Bound the read, as below, or use
    /// [`fetch`](Self::fetch) for the first answer.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use futures::StreamExt;
    /// use ibapi::prelude::*;
    /// use std::time::Duration;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///
    ///     // See https://www.interactivebrokers.com/campus/ibkr-api-page/twsapi-doc/#wsheventdata-object
    ///     let subscription = client.wsh_event_data_by_filter("{}").limit(10).subscribe().await.expect("request failed");
    ///
    ///     // Stops once no answer has arrived for 10 seconds.
    ///     let mut events = subscription.filter_data();
    ///     while let Ok(Some(event)) = tokio::time::timeout(Duration::from_secs(10), events.next()).await {
    ///         println!("{:?}", event.expect("decode error"));
    ///     }
    /// }
    /// ```
    pub async fn subscribe(self) -> Result<crate::subscriptions::r#async::Subscription<WshEventData>, Error> {
        crate::wsh::r#async::wsh_event_data_by_filter(self.client, self.filter, self.start_date, self.end_date, self.limit, self.auto_fill).await
    }
}
