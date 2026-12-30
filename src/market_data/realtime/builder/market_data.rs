use std::time::Duration;

use crate::contracts::Contract;
use crate::market_data::realtime::{GenericTick, TickTypes};
use crate::Error;

#[cfg(test)]
#[path = "market_data_tests.rs"]
mod tests;

/// Builder for creating market data subscriptions with a fluent interface.
///
/// Defaults: no generic ticks, streaming (not snapshot), no regulatory
/// snapshot. Terminals: `.subscribe()`, or `.fetch_snapshot(timeout)` for a
/// collected one-shot snapshot.
#[must_use = "MarketDataBuilder does nothing until you call .subscribe()"]
pub struct MarketDataBuilder<'a, C> {
    client: &'a C,
    contract: &'a Contract,
    generic_ticks: Vec<GenericTick>,
    snapshot: bool,
    regulatory_snapshot: bool,
}

impl<'a, C> MarketDataBuilder<'a, C> {
    pub(crate) fn new(client: &'a C, contract: &'a Contract) -> Self {
        Self {
            client,
            contract,
            generic_ticks: Vec::new(),
            snapshot: false,
            regulatory_snapshot: false,
        }
    }

    /// Replace the generic tick list to subscribe to
    ///
    /// Each value is an IB *generic tick request ID* (the `genericTickList`
    /// parameter on `reqMktData`). To add ticks one at a time, use
    /// [`Self::add_generic_tick`] instead.
    ///
    /// # Arguments
    /// * `ticks` - The generic tick request IDs: [`GenericTick`] constants, or
    ///   the numbers themselves (`[233, 236]`) for an ID without a constant.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # #[cfg(feature = "sync")]
    /// # {
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::realtime::GenericTick;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let contract = Contract::stock("AAPL").build();
    ///
    /// let subscription = client
    ///     .market_data(&contract)
    ///     .generic_ticks([GenericTick::RT_VOLUME, GenericTick::SHORTABLE])
    ///     .subscribe()
    ///     .expect("subscription failed");
    /// # let _ = subscription;
    /// # }
    /// ```
    ///
    /// See: <https://www.interactivebrokers.com/docs/tws-api/doc/market-data-live/available-tick-types/introduction>
    pub fn generic_ticks<I>(mut self, ticks: I) -> Self
    where
        I: IntoIterator,
        I::Item: Into<GenericTick>,
    {
        self.generic_ticks = ticks.into_iter().map(Into::into).collect();
        self
    }

    /// Append a single generic tick ID to the subscription
    ///
    /// Multiple calls accumulate; use [`Self::generic_ticks`] to replace the
    /// list in one shot. Pairs naturally with conditional composition (e.g.
    /// only add [`GenericTick::SHORTABLE`] for stocks). Takes a [`GenericTick`]
    /// constant, or the number itself for an ID without a constant.
    ///
    /// See [`Self::subscribe`] for a runnable end-to-end example.
    ///
    /// [`GenericTick::SHORTABLE`]: crate::market_data::realtime::GenericTick::SHORTABLE
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::contracts::{Contract, SecurityType};
    /// use ibapi::market_data::realtime::GenericTick;
    ///
    /// # fn example(client: &ibapi::Client) {
    /// let contract = Contract::stock("AAPL").build();
    /// let mut request = client.market_data(&contract).add_generic_tick(GenericTick::RT_VOLUME);
    /// if contract.security_type == Some(SecurityType::Stock) {
    ///     request = request.add_generic_tick(GenericTick::SHORTABLE);
    /// }
    /// # }
    /// ```
    pub fn add_generic_tick(mut self, tick: impl Into<GenericTick>) -> Self {
        self.generic_ticks.push(tick.into());
        self
    }

    /// Request a one-time snapshot of market data
    ///
    /// When enabled, the subscription will receive current market data once
    /// and then automatically end with a SnapshotEnd tick type. TWS rejects a
    /// snapshot that has [generic ticks](Self::generic_ticks) with error 321.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::contracts::Contract;
    ///
    /// # fn example(client: &ibapi::Client) {
    /// let contract = Contract::stock("AAPL").build();
    /// // One round of ticks, then the subscription ends.
    /// let request = client.market_data(&contract).snapshot();
    /// # }
    /// ```
    pub fn snapshot(mut self) -> Self {
        self.snapshot = true;
        self
    }

    /// Request regulatory snapshot
    ///
    /// For U.S. stocks, a regulatory snapshot request requires the
    /// subscription of Market Data for US Securities and Futures Snapshot Bundle.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::contracts::Contract;
    ///
    /// # fn example(client: &ibapi::Client) {
    /// let contract = Contract::stock("AAPL").build();
    /// let request = client.market_data(&contract).regulatory_snapshot();
    /// # }
    /// ```
    pub fn regulatory_snapshot(mut self) -> Self {
        self.regulatory_snapshot = true;
        self
    }

    /// Enable real-time streaming data (default)
    ///
    /// This is the default behavior - data will stream continuously
    /// until the subscription is cancelled. Clears both
    /// [`snapshot`](Self::snapshot) and
    /// [`regulatory_snapshot`](Self::regulatory_snapshot).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::contracts::Contract;
    ///
    /// # fn example(client: &ibapi::Client, want_snapshot: bool) {
    /// let contract = Contract::stock("AAPL").build();
    /// let request = client.market_data(&contract);
    /// let request = if want_snapshot { request.snapshot() } else { request.streaming() };
    /// # }
    /// ```
    pub fn streaming(mut self) -> Self {
        self.snapshot = false;
        self.regulatory_snapshot = false;
        self
    }
}

#[cfg(feature = "sync")]
impl<'a> MarketDataBuilder<'a, crate::client::sync::Client> {
    /// Subscribe to market data
    ///
    /// Returns a subscription that yields TickTypes as market data arrives.
    ///
    /// TWS sends error 10197 ("No market data during competing live session") during a long
    /// internet outage (6 minutes or more in the probes) and while the account is logged in from
    /// a live session. In both it resumed the ticks on the same request once the farms were back
    /// or the live session logged out (live: 2026-11-25 and 2026-11-30, TWS 223; 2026-12-01, IB
    /// Gateway 226). A stream yields the 10197 as a
    /// [`SubscriptionItem::Notice`](crate::subscriptions::SubscriptionItem::Notice) and reads on;
    /// a [`snapshot`](Self::snapshot) still ends on it with `Err(Error::Notice)`.
    ///
    /// TWS can send delayed data even if no market data type was set: check for
    /// [`TickTypes::MarketDataType`] before treating a price as real-time (live: 2026-12-28,
    /// paper TWS; `docs/wire-facts/market-data.md#delayed-data-without-a-reqmarketdatatype`).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::realtime::{GenericTick, TickTypes};
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let contract = Contract::stock("AAPL").build();
    ///
    /// let subscription = client.market_data(&contract)
    ///     .add_generic_tick(GenericTick::RT_VOLUME)
    ///     .add_generic_tick(GenericTick::SHORTABLE)
    ///     .subscribe()
    ///     .expect("subscription failed");
    ///
    /// for tick in subscription.iter_data() {
    ///     match tick {
    ///         Ok(tick) => println!("{tick:?}"),
    ///         Err(e) => eprintln!("error: {e}"),
    ///     }
    /// }
    /// ```
    pub fn subscribe(self) -> Result<crate::subscriptions::sync::Subscription<TickTypes>, Error> {
        crate::market_data::realtime::sync::market_data(self.client, self.contract, &self.generic_ticks, self.snapshot, self.regulatory_snapshot)
    }

    /// Request a one-shot snapshot and return its ticks.
    ///
    /// Forces [`snapshot`](Self::snapshot) mode, subscribes, and collects every
    /// tick until TWS's snapshot end, returning the [`TickTypes`] without the
    /// end marker; fold them with
    /// [`Quote::from_ticks`](crate::market_data::realtime::Quote::from_ticks).
    /// TWS ends a snapshot itself, with the ticks it has, about 11 s after the
    /// request at the latest: live, stocks, ES and EUR.USD ended in 0.2 to 0.6 s
    /// and an after-hours option in 11.5 to 11.7 s, real-time and delayed alike
    /// (2026-12-02, paper IB Gateway 226). Give `timeout` more than 11 s; it
    /// bounds only a snapshot TWS never ends.
    ///
    /// # Errors
    ///
    /// A snapshot that doesn't complete is an error, never a shorter `Vec`
    /// ([`Subscription::collect_to_end_within`](crate::subscriptions::sync::Subscription::collect_to_end_within)):
    ///
    /// | Outcome | Result |
    /// |---|---|
    /// | Snapshot end | `Ok(ticks)` |
    /// | TWS rejects the request, such as 354 (no market data permission), 10089, or 321 when the builder has [generic ticks](Self::generic_ticks) | [`Error::Notice`] |
    /// | `timeout` passes first | [`Error::Timeout`]; ticks read so far are dropped |
    /// | Stream closed without the end | [`Error::UnexpectedEndOfStream`] |
    ///
    /// Notices that don't end the request, such as 10167 (delayed data
    /// follows), are logged at `warn!`.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::realtime::Quote;
    /// use std::time::Duration;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let contract = Contract::stock("AAPL").build();
    ///
    /// let ticks = client.market_data(&contract).fetch_snapshot(Duration::from_secs(15)).expect("snapshot failed");
    /// let quote = Quote::from_ticks(&ticks);
    /// println!("bid {:?} ask {:?} last {:?}", quote.bid, quote.ask, quote.last);
    /// ```
    pub fn fetch_snapshot(mut self, timeout: Duration) -> Result<Vec<TickTypes>, Error> {
        self.snapshot = true;
        self.subscribe()?.collect_to_end_within(timeout)
    }
}

#[cfg(feature = "async")]
impl<'a> MarketDataBuilder<'a, crate::client::r#async::Client> {
    /// Subscribe to market data
    ///
    /// Returns a subscription that yields TickTypes as market data arrives.
    ///
    /// TWS sends error 10197 ("No market data during competing live session") during a long
    /// internet outage (6 minutes or more in the probes) and while the account is logged in from
    /// a live session. In both it resumed the ticks on the same request once the farms were back
    /// or the live session logged out (live: 2026-11-25 and 2026-11-30, TWS 223; 2026-12-01, IB
    /// Gateway 226). A stream yields the 10197 as a
    /// [`SubscriptionItem::Notice`](crate::subscriptions::SubscriptionItem::Notice) and reads on;
    /// a [`snapshot`](Self::snapshot) still ends on it with `Err(Error::Notice)`.
    ///
    /// TWS can send delayed data even if no market data type was set: check for
    /// [`TickTypes::MarketDataType`] before treating a price as real-time (live: 2026-12-28,
    /// paper TWS; `docs/wire-facts/market-data.md#delayed-data-without-a-reqmarketdatatype`).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::prelude::*;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///     let contract = Contract::stock("AAPL").build();
    ///
    ///     let mut subscription = client.market_data(&contract)
    ///         .add_generic_tick(GenericTick::RT_VOLUME)
    ///         .add_generic_tick(GenericTick::SHORTABLE)
    ///         .subscribe()
    ///         .await
    ///         .expect("subscription failed");
    ///
    ///     while let Some(tick) = subscription.next().await {
    ///         println!("{tick:?}");
    ///     }
    /// }
    /// ```
    pub async fn subscribe(self) -> Result<crate::subscriptions::r#async::Subscription<TickTypes>, Error> {
        crate::market_data::realtime::r#async::market_data(self.client, self.contract, &self.generic_ticks, self.snapshot, self.regulatory_snapshot)
            .await
    }

    /// Request a one-shot snapshot and return its ticks.
    ///
    /// Forces [`snapshot`](Self::snapshot) mode, subscribes, and collects every
    /// tick until TWS's snapshot end, returning the [`TickTypes`] without the
    /// end marker; fold them with
    /// [`Quote::from_ticks`](crate::market_data::realtime::Quote::from_ticks).
    /// TWS ends a snapshot itself, with the ticks it has, about 11 s after the
    /// request at the latest: live, stocks, ES and EUR.USD ended in 0.2 to 0.6 s
    /// and an after-hours option in 11.5 to 11.7 s, real-time and delayed alike
    /// (2026-12-02, paper IB Gateway 226). Give `timeout` more than 11 s; it
    /// bounds only a snapshot TWS never ends.
    ///
    /// # Errors
    ///
    /// A snapshot that doesn't complete is an error, never a shorter `Vec`
    /// ([`Subscription::collect_to_end_within`](crate::subscriptions::Subscription::collect_to_end_within)):
    ///
    /// | Outcome | Result |
    /// |---|---|
    /// | Snapshot end | `Ok(ticks)` |
    /// | TWS rejects the request, such as 354 (no market data permission), 10089, or 321 when the builder has [generic ticks](Self::generic_ticks) | [`Error::Notice`] |
    /// | `timeout` passes first | [`Error::Timeout`]; ticks read so far are dropped |
    /// | Stream closed without the end | [`Error::UnexpectedEndOfStream`] |
    ///
    /// Notices that don't end the request, such as 10167 (delayed data
    /// follows), are logged at `warn!`.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::prelude::*;
    /// use std::time::Duration;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///     let contract = Contract::stock("AAPL").build();
    ///
    ///     let ticks = client.market_data(&contract).fetch_snapshot(Duration::from_secs(15)).await.expect("snapshot failed");
    ///     let quote = Quote::from_ticks(&ticks);
    ///     println!("bid {:?} ask {:?} last {:?}", quote.bid, quote.ask, quote.last);
    /// }
    /// ```
    pub async fn fetch_snapshot(mut self, timeout: Duration) -> Result<Vec<TickTypes>, Error> {
        self.snapshot = true;
        self.subscribe().await?.collect_to_end_within(timeout).await
    }
}
