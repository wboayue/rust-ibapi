use crate::builder::ValidationError;
use crate::contracts::Contract;
use crate::market_data::realtime::MarketDepths;
use crate::market_data::SmartDepth;
use crate::Error;

#[cfg(test)]
#[path = "market_depth_tests.rs"]
mod tests;

/// Builder for level-2 (order book) market-depth subscriptions.
///
/// Defaults: `SmartDepth::No` (single-exchange depth). Pass
/// [`SmartDepth::Yes`] via [`.smart_depth(...)`](Self::smart_depth) to request
/// aggregated depth across exchanges. Call [`.subscribe()`](Self::subscribe)
/// (or `.subscribe().await` on async) to start streaming
/// [`MarketDepths`](crate::market_data::realtime::MarketDepths) updates.
///
/// # Limits
///
/// Plan for at most three depth requests open at a time, and as few as two. Past TWS's limit
/// the new request's stream ends with [`Error::Notice`] code 309 "Max number (3) of market depth
/// requests has been reached": TWS 223 and Gateway 226 each refused the fourth request, and one
/// earlier Gateway 226 run refused the third. On TWS the count spans every client id (live:
/// 2026-11-10, 2026-11-24 and 2026-12-04, paper;
/// `docs/wire-facts/market-data.md#market-depth-rates-rows-and-refusals`).
///
/// Expect at most 10 rows a side. Asking for more draws no error, but only positions 0-9
/// arrive: 100 rows asked on BTC gave 0-9, and 50 on EUR.USD gave 0-9 on each side. Other
/// instruments not probed (live: 2026-11-15 and 2026-11-24, paper;
/// `docs/wire-facts/market-data.md#market-depth-rows`).
///
/// # Errors
///
/// `subscribe()` returns [`Error::Validation`] with
/// [`ValidationError::InvalidField`] if `number_of_rows` is 0, which TWS rejects
/// with error 321; nothing is sent.
///
/// A stream past TWS's depth-request limit ends with [`Error::Notice`] code 309; see
/// [Limits](#limits).
#[must_use = "MarketDepthBuilder does nothing until you call .subscribe()"]
pub struct MarketDepthBuilder<'a, C> {
    client: &'a C,
    contract: &'a Contract,
    number_of_rows: u16,
    smart_depth: SmartDepth,
}

impl<'a, C> MarketDepthBuilder<'a, C> {
    pub(crate) fn new(client: &'a C, contract: &'a Contract, number_of_rows: u16) -> Self {
        Self {
            client,
            contract,
            number_of_rows,
            smart_depth: SmartDepth::default(),
        }
    }

    /// Override single-exchange vs aggregated depth (defaults to `SmartDepth::No`).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::SmartDepth;
    ///
    /// # fn example(client: &ibapi::Client) {
    /// let contract = Contract::stock("AAPL").build();
    /// // Depth aggregated across exchanges; `.subscribe()` starts the stream.
    /// let request = client.market_depth(&contract, 5).smart_depth(SmartDepth::Yes);
    /// # }
    /// ```
    pub fn smart_depth(mut self, smart_depth: SmartDepth) -> Self {
        self.smart_depth = smart_depth;
        self
    }

    /// The row count, checked before anything is sent: TWS rejects 0 (error 321).
    fn checked_number_of_rows(&self) -> Result<u16, Error> {
        if self.number_of_rows == 0 {
            return Err(Error::Validation(ValidationError::InvalidField {
                field: "MarketDepthBuilder::number_of_rows",
                value: self.number_of_rows.to_string(),
                reason: "TWS requires at least 1 row".to_owned(),
            }));
        }
        Ok(self.number_of_rows)
    }
}

#[cfg(feature = "sync")]
impl<'a> MarketDepthBuilder<'a, crate::client::sync::Client> {
    /// Submit the subscription and return a stream of
    /// [`MarketDepths`](crate::market_data::realtime::MarketDepths) updates.
    ///
    /// # Errors
    ///
    /// See [the builder's errors](MarketDepthBuilder#errors).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::SmartDepth;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let contract = Contract::stock("AAPL").build();
    ///
    /// let subscription = client
    ///     .market_depth(&contract, 5)
    ///     .smart_depth(SmartDepth::Yes)
    ///     .subscribe()
    ///     .expect("market depth request failed");
    ///
    /// for row in subscription.iter_data().take(20) {
    ///     match row {
    ///         Ok(row) => println!("{row:?}"),
    ///         Err(e) => { eprintln!("error: {e:?}"); break; }
    ///     }
    /// }
    /// ```
    pub fn subscribe(self) -> Result<crate::subscriptions::sync::Subscription<MarketDepths>, Error> {
        let number_of_rows = self.checked_number_of_rows()?;
        crate::market_data::realtime::sync::market_depth(self.client, self.contract, number_of_rows, self.smart_depth)
    }
}

#[cfg(feature = "async")]
impl<'a> MarketDepthBuilder<'a, crate::client::r#async::Client> {
    /// Submit the subscription and return a stream of
    /// [`MarketDepths`](crate::market_data::realtime::MarketDepths) updates.
    ///
    /// # Errors
    ///
    /// See [the builder's errors](MarketDepthBuilder#errors).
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
    pub async fn subscribe(self) -> Result<crate::subscriptions::r#async::Subscription<MarketDepths>, Error> {
        let number_of_rows = self.checked_number_of_rows()?;
        crate::market_data::realtime::r#async::market_depth(self.client, self.contract, number_of_rows, self.smart_depth).await
    }
}
