use crate::client::ClientRequestBuilders;
use crate::common::request_helpers::{self, empty_on_end_of_stream, expect_proto};
use crate::contracts::{Contract, TagValue};
use crate::messages::OutgoingMessages;
use crate::{Client, Error};

use super::common::{decoders, encoders};
use super::{
    Bar, DepthMarketDataDescription, GenericTick, MarketDataBuilder, MarketDepthBuilder, MarketDepths, RealtimeBarsBuilder, TickByTickBuilder,
    TickTypes, WhatToShow,
};
use crate::market_data::{SmartDepth, TradingHours};
use crate::subscriptions::{StreamDecoder, Subscription};

impl Client {
    /// Switches the [`MarketDataType`](crate::market_data::MarketDataType) that later
    /// [`market_data`](Self::market_data) requests return.
    ///
    /// TWS does not keep the type across reconnects. The client re-sends the
    /// last type after every automatic reconnect, before the
    /// [`Gap::Reconnected`](crate::subscriptions::Gap::Reconnected) event on
    /// the notice stream, so a reconnect does not revert it to realtime.
    ///
    /// The type is kept even when this call returns `Err` (say, a write
    /// refused while the session is down) and is sent on the next reconnect.
    /// After an `Err`, call again to apply it to the current session; a
    /// repeated call is harmless.
    ///
    /// # Arguments
    /// * `market_data_type` - Type of market data to retrieve.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::prelude::*;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///
    ///     let market_data_type = MarketDataType::Realtime;
    ///     client.switch_market_data_type(market_data_type).await.expect("request failed");
    ///     println!("market data switched: {market_data_type:?}");
    /// }
    /// ```
    pub async fn switch_market_data_type(&self, market_data_type: crate::market_data::MarketDataType) -> Result<(), Error> {
        let message = encoders::encode_request_market_data_type(market_data_type)?;
        self.message_bus.send_market_data_type(message).await
    }

    /// Returns a builder for a streaming level-1 market data subscription.
    ///
    /// Streams by default; `.snapshot()` switches to a one-shot request. See
    /// [`MarketDataBuilder`] for the chained methods.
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
    ///     // Subscribe to real-time streaming data with specific tick types
    ///     let mut subscription = client
    ///         .market_data(&contract)
    ///         .generic_ticks([GenericTick::RT_VOLUME, GenericTick::SHORTABLE])
    ///         .subscribe()
    ///         .await
    ///         .expect("subscription failed");
    ///
    ///     while let Some(item) = subscription.next().await {
    ///         match item {
    ///             Ok(SubscriptionItem::Data(TickTypes::Price(price))) => println!("Price: {price:?}"),
    ///             Ok(SubscriptionItem::Data(TickTypes::Size(size))) => println!("Size: {size:?}"),
    ///             Ok(SubscriptionItem::Data(_)) => {}
    ///             Ok(SubscriptionItem::Notice(n)) => eprintln!("notice: {n}"),
    ///             Ok(SubscriptionItem::Gap(gap)) => eprintln!("gap: {gap}"),
    ///             Err(e) => { eprintln!("error: {e}"); break; }
    ///         }
    ///     }
    /// }
    /// ```
    ///
    /// A one-shot snapshot, driven manually. To just collect the ticks and stop, prefer
    /// [`MarketDataBuilder::fetch_snapshot`], which wraps this loop with a timeout and
    /// returns a rejection as an error.
    ///
    /// ```no_run
    /// use ibapi::prelude::*;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///     let contract = Contract::stock("AAPL").build();
    ///
    ///     let mut subscription = client
    ///         .market_data(&contract)
    ///         .snapshot()
    ///         .subscribe()
    ///         .await
    ///         .expect("subscription failed");
    ///
    ///     while let Some(item) = subscription.next().await {
    ///         match item {
    ///             Ok(SubscriptionItem::Data(TickTypes::SnapshotEnd)) => { println!("Snapshot complete"); break; }
    ///             Ok(SubscriptionItem::Data(tick)) => println!("tick: {tick:?}"),
    ///             Ok(SubscriptionItem::Notice(n)) => eprintln!("notice: {n}"),
    ///             Ok(SubscriptionItem::Gap(gap)) => eprintln!("gap: {gap}"),
    ///             Err(e) => { eprintln!("error: {e}"); break; }
    ///         }
    ///     }
    /// }
    /// ```
    pub fn market_data<'a>(&'a self, contract: &'a Contract) -> MarketDataBuilder<'a, Self> {
        MarketDataBuilder::new(self, contract)
    }

    /// Returns a builder for a real-time 5-second bar subscription.
    ///
    /// Defaults to `WhatToShow::Trades` and `TradingHours::Regular`. See
    /// [`RealtimeBarsBuilder`] for the chained methods.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::prelude::*;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///     let contract = Contract::stock("TSLA").build();
    ///
    ///     let mut subscription = client
    ///         .realtime_bars(&contract)
    ///         .what_to_show(RealtimeWhatToShow::Trades)
    ///         .trading_hours(TradingHours::Extended)
    ///         .subscribe()
    ///         .await
    ///         .expect("realtime bars request failed");
    ///
    ///     while let Some(item) = subscription.next().await {
    ///         match item {
    ///             Ok(SubscriptionItem::Data(bar)) => println!("{bar:?}"),
    ///             Ok(SubscriptionItem::Notice(n)) => eprintln!("notice: {n}"),
    ///             Ok(SubscriptionItem::Gap(gap)) => eprintln!("gap: {gap}"),
    ///             Err(e) => { eprintln!("error: {e}"); break; }
    ///         }
    ///     }
    /// }
    /// ```
    pub fn realtime_bars<'a>(&'a self, contract: &'a Contract) -> RealtimeBarsBuilder<'a, Self> {
        RealtimeBarsBuilder::new(self, contract)
    }

    /// Returns a builder for a tick-by-tick real-time subscription.
    ///
    /// Pick the tick stream with the terminal — `.last()` / `.all_last()` /
    /// `.bid_ask(IgnoreSize)` / `.mid_point()`. `.history(n)` sets how many recent ticks
    /// TWS replays before the live stream (defaults to 0); the subscription yields them first.
    /// See [`TickByTickBuilder`].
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
    pub fn tick_by_tick<'a>(&'a self, contract: &'a Contract) -> TickByTickBuilder<'a, Self> {
        TickByTickBuilder::new(self, contract)
    }

    /// Returns a builder for a level-2 market-depth (order book) subscription.
    ///
    /// Defaults to `SmartDepth::No`. See [`MarketDepthBuilder`] for the chained
    /// methods, and [`MarketDepths`] for handling a book reset (317) and halt
    /// (316).
    ///
    /// TWS limits how many depth requests can be open at once, counted across every client id
    /// on the same TWS or Gateway. A request past the limit ends with [`Error::Notice`] code 309
    /// "Max number (3) of market depth requests has been reached". Paper TWS 223 refused the
    /// fourth request and an earlier Gateway 226 run the third; the two counts are not
    /// reconciled (live: 2026-11-24 and 2026-11-10;
    /// `docs/wire-facts/market-data.md#market-depth-rates-rows-and-refusals`).
    ///
    /// # Arguments
    /// * `contract` - The [Contract] to request the order book for.
    /// * `number_of_rows` - The number of rows (price levels) on each side of the book, at least 1.
    ///   For 0, `subscribe()` returns [`Error::Validation`] without sending; TWS rejects 0 with
    ///   error 321. At most 10 rows arrive on each side, with no error for asking more: 100 rows
    ///   on BTC and 50 on EUR.USD each gave positions 0-9 (live: 2026-11-15 and 2026-11-24,
    ///   paper; other instruments not probed; `docs/wire-facts/market-data.md#market-depth-rows`).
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
    ///     let mut subscription = client
    ///         .market_depth(&contract, 5)
    ///         .smart_depth(SmartDepth::Yes)
    ///         .subscribe()
    ///         .await
    ///         .expect("market depth request failed");
    ///
    ///     while let Some(item) = subscription.next().await {
    ///         match item {
    ///             Ok(SubscriptionItem::Data(row)) => println!("{row:?}"),
    ///             Ok(SubscriptionItem::Notice(n)) => eprintln!("notice: {n}"),
    ///             Ok(SubscriptionItem::Gap(gap)) => eprintln!("gap: {gap}"),
    ///             Err(e) => { eprintln!("error: {e}"); break; }
    ///         }
    ///     }
    /// }
    /// ```
    pub fn market_depth<'a>(&'a self, contract: &'a Contract, number_of_rows: u16) -> MarketDepthBuilder<'a, Self> {
        MarketDepthBuilder::new(self, contract, number_of_rows)
    }

    /// Requests venues for which market data is returned to market_depth (those with market makers)
    ///
    /// # Errors
    /// [`Error::Timeout`] if TWS sends no answer within 30 seconds, or within [`one_shot_timeout`](crate::ClientBuilder::one_shot_timeout) when set.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::prelude::*;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///     let exchanges = client.market_depth_exchanges().await.expect("error requesting market depth exchanges");
    ///     for exchange in &exchanges {
    ///         println!("{exchange:?}");
    ///     }
    /// }
    /// ```
    pub async fn market_depth_exchanges(&self) -> Result<Vec<DepthMarketDataDescription>, Error> {
        request_helpers::one_shot_shared(
            self,
            OutgoingMessages::RequestMktDepthExchanges,
            encoders::encode_request_market_depth_exchanges,
            expect_proto(decoders::decode_market_depth_exchanges_proto),
        )
        .await
        .or_else(empty_on_end_of_stream)
    }
}

pub(crate) async fn market_data(
    client: &Client,
    contract: &Contract,
    generic_ticks: &[GenericTick],
    snapshot: bool,
    regulatory_snapshot: bool,
) -> Result<Subscription<TickTypes>, Error> {
    let builder = client.request();
    let request = encoders::encode_request_market_data(builder.request_id(), contract, generic_ticks, snapshot, regulatory_snapshot)?;
    let context = client.decoder_context().with_snapshot(snapshot || regulatory_snapshot);

    builder.send_with_context::<TickTypes>(request, context).await
}

pub(crate) async fn realtime_bars(
    client: &Client,
    contract: &Contract,
    what_to_show: &WhatToShow,
    trading_hours: TradingHours,
    options: &[TagValue],
) -> Result<Subscription<Bar>, Error> {
    let builder = client.request();
    let request = encoders::encode_request_realtime_bars(builder.request_id(), contract, what_to_show, trading_hours.use_rth(), options)?;

    builder.send::<Bar>(request).await
}

pub(crate) async fn market_depth(
    client: &Client,
    contract: &Contract,
    number_of_rows: u16,
    smart_depth: SmartDepth,
) -> Result<Subscription<MarketDepths>, Error> {
    let is_smart_depth = matches!(smart_depth, SmartDepth::Yes);

    let builder = client.request();
    let request = encoders::encode_request_market_depth(builder.request_id(), contract, number_of_rows, is_smart_depth)?;
    builder
        .send_with_context::<MarketDepths>(request, client.decoder_context().with_smart_depth(is_smart_depth))
        .await
}

pub(crate) async fn tick_by_tick<T: StreamDecoder<T> + Send + 'static>(
    client: &Client,
    contract: &Contract,
    tick_type: &str,
    history: u16,
    ignore_size: bool,
) -> Result<Subscription<T>, Error> {
    let builder = client.request();
    let request = encoders::encode_tick_by_tick(builder.request_id(), contract, tick_type, history, ignore_size)?;
    builder.send::<T>(request).await
}

#[cfg(test)]
#[path = "async_tests.rs"]
mod tests;
