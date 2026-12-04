use crate::client::blocking::{ClientRequestBuilders, Subscription};
use crate::common::request_helpers::{self, empty_on_end_of_stream, expect_proto};
use crate::contracts::{Contract, TagValue};
use crate::messages::OutgoingMessages;
use crate::{client::sync::Client, Error};

use super::common::{decoders, encoders};
use super::{
    Bar, DepthMarketDataDescription, GenericTick, MarketDataBuilder, MarketDepthBuilder, MarketDepths, RealtimeBarsBuilder, TickByTickBuilder,
    TickTypes, WhatToShow,
};
use crate::market_data::{SmartDepth, TradingHours};
use crate::subscriptions::StreamDecoder;

impl Client {
    /// Returns a builder for a streaming level-1 market data subscription.
    ///
    /// Streams by default; `.snapshot()` switches to a one-shot request. See
    /// [`MarketDataBuilder`] for the chained methods.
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
    /// // Subscribe to real-time streaming data with specific tick types
    /// let subscription = client.market_data(&contract)
    ///     .generic_ticks([GenericTick::RT_VOLUME, GenericTick::SHORTABLE])
    ///     .subscribe()
    ///     .expect("subscription failed");
    ///
    /// for tick in subscription.iter_data() {
    ///     match tick? {
    ///         TickTypes::Price(price) => println!("Price: {price:?}"),
    ///         TickTypes::Size(size) => println!("Size: {size:?}"),
    ///         _ => {}
    ///     }
    /// }
    /// # Ok::<(), ibapi::Error>(())
    /// ```
    ///
    /// A one-shot snapshot, driven manually. To just collect the ticks and stop, prefer
    /// [`MarketDataBuilder::fetch_snapshot`], which wraps this loop with a timeout and
    /// returns a rejection as an error.
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::realtime::TickTypes;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let contract = Contract::stock("AAPL").build();
    ///
    /// let subscription = client.market_data(&contract)
    ///     .snapshot()
    ///     .subscribe()
    ///     .expect("subscription failed");
    ///
    /// for tick in subscription.iter_data() {
    ///     if let TickTypes::SnapshotEnd = tick? {
    ///         println!("Snapshot complete");
    ///         break;
    ///     }
    /// }
    /// # Ok::<(), ibapi::Error>(())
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
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::realtime::WhatToShow;
    /// use ibapi::market_data::TradingHours;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    ///
    /// let contract = Contract::stock("TSLA").build();
    /// let subscription = client
    ///     .realtime_bars(&contract)
    ///     .what_to_show(WhatToShow::Trades)
    ///     .trading_hours(TradingHours::Extended)
    ///     .subscribe()
    ///     .expect("realtime bars request failed");
    ///
    /// for (i, bar) in subscription.iter_data().enumerate().take(60) {
    ///     match bar {
    ///         Ok(bar) => println!("bar[{i}]: {bar:?}"),
    ///         Err(e) => { eprintln!("error: {e:?}"); break; }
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
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::SmartDepth;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    ///
    /// let contract = Contract::stock("AAPL").build();
    /// let subscription = client
    ///     .market_depth(&contract, 5)
    ///     .smart_depth(SmartDepth::Yes)
    ///     .subscribe()
    ///     .expect("error requesting market depth");
    ///
    /// for row in subscription.iter_data() {
    ///     match row {
    ///         Ok(row) => println!("row: {row:?}"),
    ///         Err(e) => {
    ///             eprintln!("error: {e:?}");
    ///             break;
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
    /// [`Error::Timeout`] if TWS sends no answer within 30 seconds, or within [`one_shot_timeout`](crate::client::blocking::ClientBuilder::one_shot_timeout) when set.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let exchanges = client.market_depth_exchanges().expect("error requesting market depth exchanges");
    /// for exchange in &exchanges {
    ///     println!("{exchange:?}");
    /// }
    /// ```
    pub fn market_depth_exchanges(&self) -> Result<Vec<DepthMarketDataDescription>, Error> {
        request_helpers::blocking::one_shot_shared(
            self,
            OutgoingMessages::RequestMktDepthExchanges,
            encoders::encode_request_market_depth_exchanges,
            expect_proto(decoders::decode_market_depth_exchanges_proto),
        )
        .or_else(empty_on_end_of_stream)
    }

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
    /// use ibapi::client::blocking::Client;
    /// use ibapi::market_data::{MarketDataType};
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    ///
    /// let market_data_type = MarketDataType::Realtime;
    /// client.switch_market_data_type(market_data_type).expect("request failed");
    /// println!("market data switched: {market_data_type:?}");
    /// ```
    pub fn switch_market_data_type(&self, market_data_type: crate::market_data::MarketDataType) -> Result<(), Error> {
        let message = encoders::encode_request_market_data_type(market_data_type)?;
        self.message_bus.send_market_data_type(&message)
    }
}

pub(crate) fn market_data(
    client: &Client,
    contract: &Contract,
    generic_ticks: &[GenericTick],
    snapshot: bool,
    regulatory_snapshot: bool,
) -> Result<Subscription<TickTypes>, Error> {
    let builder = client.request();
    let request = encoders::encode_request_market_data(builder.request_id(), contract, generic_ticks, snapshot, regulatory_snapshot)?;
    let context = client.decoder_context().with_snapshot(snapshot || regulatory_snapshot);

    builder.send_with_context(request, context)
}

pub(crate) fn realtime_bars(
    client: &Client,
    contract: &Contract,
    what_to_show: &WhatToShow,
    trading_hours: TradingHours,
    options: &[TagValue],
) -> Result<Subscription<Bar>, Error> {
    let builder = client.request();
    let request = encoders::encode_request_realtime_bars(builder.request_id(), contract, what_to_show, trading_hours.use_rth(), options)?;

    builder.send(request)
}

pub(crate) fn market_depth(
    client: &Client,
    contract: &Contract,
    number_of_rows: u16,
    smart_depth: SmartDepth,
) -> Result<Subscription<MarketDepths>, Error> {
    let is_smart_depth = matches!(smart_depth, SmartDepth::Yes);

    let builder = client.request();
    let request = encoders::encode_request_market_depth(builder.request_id(), contract, number_of_rows, is_smart_depth)?;
    builder.send_with_context(request, client.decoder_context().with_smart_depth(is_smart_depth))
}

pub(crate) fn tick_by_tick<T: StreamDecoder<T>>(
    client: &Client,
    contract: &Contract,
    tick_type: &str,
    history: u16,
    ignore_size: bool,
) -> Result<Subscription<T>, Error> {
    let builder = client.request();
    let request = encoders::encode_tick_by_tick(builder.request_id(), contract, tick_type, history, ignore_size)?;
    builder.send(request)
}

#[cfg(test)]
#[path = "sync_tests.rs"]
mod tests;
