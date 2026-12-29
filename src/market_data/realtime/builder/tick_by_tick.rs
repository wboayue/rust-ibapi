use crate::contracts::Contract;
use crate::market_data::IgnoreSize;
use crate::market_data::{TickBidAsk, TickLast, TickMidpoint};
use crate::Error;

#[cfg(test)]
#[path = "tick_by_tick_tests.rs"]
mod tests;

/// Builder for tick-by-tick real-time subscriptions.
///
/// Pick a tick stream with the terminal method matching the data you want:
/// [`.last()`](Self::last) / [`.all_last()`](Self::all_last) /
/// [`.bid_ask(...)`](Self::bid_ask) / [`.mid_point()`](Self::mid_point). Each
/// terminal returns its own correctly-typed [`Subscription`] —
/// [`TickLast`] for the two trade variants, [`TickBidAsk`] for bid/ask, and
/// [`TickMidpoint`] for mid-point.
///
/// `ignore_size` is only meaningful for the bid/ask stream — IBKR ignores the
/// flag on the trade and mid-point streams — so it lives on the
/// [`.bid_ask(...)`](Self::bid_ask) terminal alone.
///
/// Defaults: `numberOfTicks` 0, no historical ticks requested (see [`.history(n)`](Self::history)).
///
/// # Limits
///
/// Plan for at most five instruments with tick-by-tick data at a time. On paper TWS 228 the
/// stream of a sixth ended with [`Error::Notice`] code 10190 "Max number of tick-by-tick requests
/// has been reached.", while a second tick type on one of the five was served. Whether the limit
/// differs by account, or counts other clients, was not probed (live: 2026-12-28, paper;
/// `docs/wire-facts/market-data.md#tick-by-tick-requests-are-limited-to-five-instruments`).
///
/// [`Subscription`]: crate::subscriptions::Subscription
#[must_use = "TickByTickBuilder does nothing until you call .last(), .all_last(), .bid_ask(...), or .mid_point()"]
pub struct TickByTickBuilder<'a, C> {
    client: &'a C,
    contract: &'a Contract,
    history: u16,
}

impl<'a, C> TickByTickBuilder<'a, C> {
    pub(crate) fn new(client: &'a C, contract: &'a Contract) -> Self {
        Self {
            client,
            contract,
            history: 0,
        }
    }

    /// Sets `numberOfTicks`, the count of recent ticks TWS replays before the live stream
    /// (defaults to 0).
    ///
    /// The subscription yields the replayed ticks first, as the same item type as the live
    /// ticks; nothing marks where the replay ends. TWS doesn't replay exactly `n`:
    /// live, `n` of 1 to 10 drew from 0 to 38 ticks and larger `n` a few more than `n`, always
    /// whole seconds of ticks. With a replay, the first tick came 2-3 s after the request
    /// rather than under 0.5 s (live 2026-12-02,
    /// `docs/wire-facts/market-data.md#tick-by-tick-history-arrives-as-a-historical-ticks-frame`).
    ///
    /// # Examples
    #[cfg_attr(
        feature = "sync",
        doc = r#"
```no_run
use ibapi::client::blocking::Client;
use ibapi::contracts::Contract;

let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
let contract = Contract::stock("AAPL").build();

let trades = client
    .tick_by_tick(&contract)
    .history(10)
    .last()
    .expect("tick-by-tick last request failed");

for trade in trades.iter_data().take(20) {
    match trade {
        Ok(trade) => println!("{trade:?}"),
        Err(e) => { eprintln!("error: {e:?}"); break; }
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

#[tokio::main]
async fn main() {
    let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    let contract = Contract::stock("AAPL").build();

    let mut trades = client
        .tick_by_tick(&contract)
        .history(10)
        .last()
        .await
        .expect("tick-by-tick last request failed");

    while let Some(item) = trades.next().await {
        match item {
            Ok(SubscriptionItem::Data(t)) => println!("{t:?}"),
            Ok(SubscriptionItem::Notice(n)) => eprintln!("notice: {n}"),
            Ok(SubscriptionItem::Gap(gap)) => eprintln!("gap: {gap}"),
            Err(e) => { eprintln!("error: {e}"); break; }
        }
    }
}
```
"#
    )]
    pub fn history(mut self, n: u16) -> Self {
        self.history = n;
        self
    }
}

#[cfg(feature = "sync")]
impl<'a> TickByTickBuilder<'a, crate::client::sync::Client> {
    /// Subscribe to the `Last` trade stream.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let contract = Contract::stock("AAPL").build();
    ///
    /// let trades = client
    ///     .tick_by_tick(&contract)
    ///     .last()
    ///     .expect("tick-by-tick last request failed");
    ///
    /// for trade in trades.iter_data().take(10) {
    ///     match trade {
    ///         Ok(trade) => println!("{trade:?}"),
    ///         Err(e) => { eprintln!("error: {e:?}"); break; }
    ///     }
    /// }
    /// ```
    pub fn last(self) -> Result<crate::subscriptions::sync::Subscription<TickLast>, Error> {
        crate::market_data::realtime::sync::tick_by_tick::<TickLast>(self.client, self.contract, "Last", self.history, false)
    }

    /// Subscribe to the `AllLast` trade stream (includes special-condition trades).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let contract = Contract::stock("AAPL").build();
    ///
    /// let trades = client
    ///     .tick_by_tick(&contract)
    ///     .all_last()
    ///     .expect("tick-by-tick all-last request failed");
    ///
    /// for trade in trades.iter_data().take(10) {
    ///     match trade {
    ///         Ok(trade) => println!("{trade:?}"),
    ///         Err(e) => { eprintln!("error: {e:?}"); break; }
    ///     }
    /// }
    /// ```
    pub fn all_last(self) -> Result<crate::subscriptions::sync::Subscription<TickLast>, Error> {
        crate::market_data::realtime::sync::tick_by_tick::<TickLast>(self.client, self.contract, "AllLast", self.history, false)
    }

    /// Subscribe to the `BidAsk` stream. Pass [`IgnoreSize::Yes`] to skip updates
    /// that change only a size; see [`IgnoreSize`].
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::IgnoreSize;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let contract = Contract::stock("AAPL").build();
    ///
    /// let quotes = client
    ///     .tick_by_tick(&contract)
    ///     .bid_ask(IgnoreSize::No)
    ///     .expect("tick-by-tick bid/ask request failed");
    ///
    /// for quote in quotes.iter_data().take(10) {
    ///     match quote {
    ///         Ok(quote) => println!("{quote:?}"),
    ///         Err(e) => { eprintln!("error: {e:?}"); break; }
    ///     }
    /// }
    /// ```
    pub fn bid_ask(self, ignore_size: IgnoreSize) -> Result<crate::subscriptions::sync::Subscription<TickBidAsk>, Error> {
        crate::market_data::realtime::sync::tick_by_tick::<TickBidAsk>(
            self.client,
            self.contract,
            "BidAsk",
            self.history,
            matches!(ignore_size, IgnoreSize::Yes),
        )
    }

    /// Subscribe to the `MidPoint` stream.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let contract = Contract::stock("AAPL").build();
    ///
    /// let midpoints = client
    ///     .tick_by_tick(&contract)
    ///     .mid_point()
    ///     .expect("tick-by-tick mid-point request failed");
    ///
    /// for mp in midpoints.iter_data().take(10) {
    ///     match mp {
    ///         Ok(mp) => println!("{mp:?}"),
    ///         Err(e) => { eprintln!("error: {e:?}"); break; }
    ///     }
    /// }
    /// ```
    pub fn mid_point(self) -> Result<crate::subscriptions::sync::Subscription<TickMidpoint>, Error> {
        crate::market_data::realtime::sync::tick_by_tick::<TickMidpoint>(self.client, self.contract, "MidPoint", self.history, false)
    }
}

#[cfg(feature = "async")]
impl<'a> TickByTickBuilder<'a, crate::client::r#async::Client> {
    /// Subscribe to the `Last` trade stream.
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
    ///     let mut trades = client
    ///         .tick_by_tick(&contract)
    ///         .last()
    ///         .await
    ///         .expect("tick-by-tick last request failed");
    ///
    ///     while let Some(item) = trades.next().await {
    ///         match item {
    ///             Ok(SubscriptionItem::Data(t)) => println!("{t:?}"),
    ///             Ok(SubscriptionItem::Notice(n)) => eprintln!("notice: {n}"),
    ///             Ok(SubscriptionItem::Gap(gap)) => eprintln!("gap: {gap}"),
    ///             Err(e) => { eprintln!("error: {e}"); break; }
    ///         }
    ///     }
    /// }
    /// ```
    pub async fn last(self) -> Result<crate::subscriptions::r#async::Subscription<TickLast>, Error> {
        crate::market_data::realtime::r#async::tick_by_tick::<TickLast>(self.client, self.contract, "Last", self.history, false).await
    }

    /// Subscribe to the `AllLast` trade stream (includes special-condition trades).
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
    ///     let mut trades = client
    ///         .tick_by_tick(&contract)
    ///         .all_last()
    ///         .await
    ///         .expect("tick-by-tick all-last request failed");
    ///
    ///     while let Some(item) = trades.next().await {
    ///         match item {
    ///             Ok(SubscriptionItem::Data(t)) => println!("{t:?}"),
    ///             Ok(SubscriptionItem::Notice(n)) => eprintln!("notice: {n}"),
    ///             Ok(SubscriptionItem::Gap(gap)) => eprintln!("gap: {gap}"),
    ///             Err(e) => { eprintln!("error: {e}"); break; }
    ///         }
    ///     }
    /// }
    /// ```
    pub async fn all_last(self) -> Result<crate::subscriptions::r#async::Subscription<TickLast>, Error> {
        crate::market_data::realtime::r#async::tick_by_tick::<TickLast>(self.client, self.contract, "AllLast", self.history, false).await
    }

    /// Subscribe to the `BidAsk` stream. Pass [`IgnoreSize::Yes`] to skip updates
    /// that change only a size; see [`IgnoreSize`].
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
    ///     let mut quotes = client
    ///         .tick_by_tick(&contract)
    ///         .bid_ask(IgnoreSize::No)
    ///         .await
    ///         .expect("tick-by-tick bid/ask request failed");
    ///
    ///     while let Some(item) = quotes.next().await {
    ///         match item {
    ///             Ok(SubscriptionItem::Data(q)) => println!("{q:?}"),
    ///             Ok(SubscriptionItem::Notice(n)) => eprintln!("notice: {n}"),
    ///             Ok(SubscriptionItem::Gap(gap)) => eprintln!("gap: {gap}"),
    ///             Err(e) => { eprintln!("error: {e}"); break; }
    ///         }
    ///     }
    /// }
    /// ```
    pub async fn bid_ask(self, ignore_size: IgnoreSize) -> Result<crate::subscriptions::r#async::Subscription<TickBidAsk>, Error> {
        crate::market_data::realtime::r#async::tick_by_tick::<TickBidAsk>(
            self.client,
            self.contract,
            "BidAsk",
            self.history,
            matches!(ignore_size, IgnoreSize::Yes),
        )
        .await
    }

    /// Subscribe to the `MidPoint` stream.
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
    ///     let mut midpoints = client
    ///         .tick_by_tick(&contract)
    ///         .mid_point()
    ///         .await
    ///         .expect("tick-by-tick mid-point request failed");
    ///
    ///     while let Some(item) = midpoints.next().await {
    ///         match item {
    ///             Ok(SubscriptionItem::Data(m)) => println!("{m:?}"),
    ///             Ok(SubscriptionItem::Notice(n)) => eprintln!("notice: {n}"),
    ///             Ok(SubscriptionItem::Gap(gap)) => eprintln!("gap: {gap}"),
    ///             Err(e) => { eprintln!("error: {e}"); break; }
    ///         }
    ///     }
    /// }
    /// ```
    pub async fn mid_point(self) -> Result<crate::subscriptions::r#async::Subscription<TickMidpoint>, Error> {
        crate::market_data::realtime::r#async::tick_by_tick::<TickMidpoint>(self.client, self.contract, "MidPoint", self.history, false).await
    }
}
