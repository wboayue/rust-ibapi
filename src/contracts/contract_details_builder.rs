//! Fluent builder for a contract-details request (TWS `reqContractDetails`).
//!
//! Same shape as [`OptionChainBuilder`](crate::contracts::OptionChainBuilder):
//! generic over `'a` + client type, per-feature terminal `impl` blocks. The
//! request id is allocated when the builder is made, so a caller can record it
//! before anything is written; `fetch` and `subscribe` send once and never retry.

use crate::client::ids::RequestId;
use crate::common::deadline::deadline_after;
use crate::contracts::{Contract, ContractDetails, ContractDetailsWithLastTrade};
use crate::subscriptions::StreamDecoder;
use crate::Error;

/// Shared by every client's `fetch` and `subscribe`, so it sits outside the per-feature impls.
impl<C> ContractDetailsBuilder<'_, C> {
    /// TWS answers a BAG (`SecurityType::Spread`) with 321 "'BAG' isn't supported for contract
    /// data request", with or without legs, for stock combos and a futures calendar alike (live:
    /// 2026-11-23, server 223, and 2026-12-03, server 226, paper). No value makes a BAG valid
    /// here, so it is [`Error::InvalidArgument`], before anything is sent.
    fn check_request(&self) -> Result<(), Error> {
        if self.contract.is_bag() {
            return Err(Error::InvalidArgument(
                "contract_details: TWS has no contract details for a BAG (spread); request each leg by its contract id".into(),
            ));
        }
        Ok(())
    }
}

/// Builder for a contract-details request that yields one [`ContractDetails`]
/// per matching contract.
///
/// Made by `Client::contract_details`. Terminals: `fetch` collects every row;
/// `subscribe` returns a subscription that can be read incrementally and
/// dropped early. The request id is known before the request is sent.
///
/// Dropping the subscription before TWS's end marker has been read sends the
/// native cancel (server 215+); dropping the builder sends nothing. Observed
/// live, TWS keeps sending after the cancel, so the cancel saves no gateway
/// work; rows arriving after the drop are discarded. To know when TWS is done
/// with the request, use `cancel_and_drain` instead of dropping.
#[must_use = "ContractDetailsBuilder does nothing until you call .fetch() or .subscribe()"]
pub struct ContractDetailsBuilder<'a, C> {
    client: &'a C,
    contract: &'a Contract,
    request_id: RequestId,
    buffer_limit: Option<usize>,
}

impl<'a, C> ContractDetailsBuilder<'a, C> {
    pub(crate) fn new(client: &'a C, contract: &'a Contract, request_id: RequestId) -> Self {
        Self {
            client,
            contract,
            request_id,
            buffer_limit: None,
        }
    }

    /// The request id `fetch` or `subscribe` will send. Allocated when the builder was
    /// made; nothing has been written yet. A dropped builder skips the id.
    pub fn request_id(&self) -> i32 {
        self.request_id.raw()
    }

    /// Fail the stream instead of queueing more than `limit` unread items.
    ///
    /// Items are rows and any TWS notices for the request. When `limit` are
    /// waiting to be read and another row or notice arrives, the subscription
    /// yields every queued item, then [`Error::BufferLimitExceeded`], then
    /// ends; anything TWS sends after that is discarded. TWS's end marker and
    /// errors always get through, so a result that fills the cap exactly still
    /// ends normally. A reader that keeps up never hits the cap, however many
    /// rows the query returns. Use it when the reader can stall (a slow sink,
    /// batching) and unbounded queueing is not acceptable.
    ///
    /// Without it, queueing is unbounded on the sync client, and on the async
    /// client capped by `ClientBuilder::channel_capacity` with the oldest rows
    /// dropped (reported as [`Gap::Lagged`](crate::subscriptions::Gap::Lagged)).
    ///
    /// `limit` must be `1..=`[`MAX_BUFFER_LIMIT`](crate::subscriptions::MAX_BUFFER_LIMIT); otherwise `fetch`
    /// and `subscribe` return [`Error::InvalidArgument`] without sending.
    ///
    /// On the async client only the original subscription's reads count. A
    /// clone's reads don't: if the original stops reading (or is dropped), the
    /// stream overflows after `limit` more items even when a clone keeps up.
    ///
    /// # Examples
    #[cfg_attr(
        feature = "sync",
        doc = r#"
```no_run
use ibapi::client::blocking::Client;
use ibapi::contracts::Contract;
use ibapi::Error;

let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");

let contract = Contract::stock("AAPL").build();
let subscription = client.contract_details(&contract).buffer_limit(64).subscribe().expect("request failed");
for details in subscription.iter_data() {
    match details {
        Ok(details) => println!("{}", details.contract.contract_id),
        Err(Error::BufferLimitExceeded { limit }) => eprintln!("fell {limit} rows behind; stopping"),
        Err(e) => eprintln!("error: {e}"),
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
use ibapi::Error;

#[tokio::main]
async fn main() {
    let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");

    let contract = Contract::stock("AAPL").build();
    let subscription = client.contract_details(&contract).buffer_limit(64).subscribe().await.expect("request failed");
    let mut details = subscription.filter_data();
    while let Some(details) = details.next().await {
        match details {
            Ok(details) => println!("{}", details.contract.contract_id),
            Err(Error::BufferLimitExceeded { limit }) => eprintln!("fell {limit} rows behind; stopping"),
            Err(e) => eprintln!("error: {e}"),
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
}

#[cfg(feature = "sync")]
impl<'a> ContractDetailsBuilder<'a, crate::client::sync::Client> {
    /// Send the request once and collect every [`ContractDetails`] TWS
    /// returns, waiting for its end marker.
    ///
    /// The wait is bounded only when the client sets
    /// [`one_shot_timeout`](crate::client::blocking::ClientBuilder::one_shot_timeout): that
    /// timeout, counted from the call, bounds the wait for the reply. Without it, the default
    /// bounds don't apply and the wait has no time bound, since a large reply can take long. For
    /// a bound on one call, use [`subscribe`](Self::subscribe) and
    /// [`collect_to_end_within`](crate::subscriptions::sync::Subscription::collect_to_end_within).
    /// There is no retry: after a connection reset, build a new request (new id).
    ///
    /// # Errors
    /// - [`Error::InvalidArgument`] if [`buffer_limit`](Self::buffer_limit) is outside
    ///   `1..=`[`MAX_BUFFER_LIMIT`](crate::subscriptions::MAX_BUFFER_LIMIT), before anything is sent.
    /// - [`Error::InvalidArgument`] for a [`SecurityType::Spread`](crate::contracts::SecurityType::Spread)
    ///   (BAG) contract, before anything is sent. TWS rejects a BAG with code 321 (live: 2026-12-03, paper).
    /// - [`Error::Notice`] with the error TWS sends for the request, such as code 200 when no
    ///   contract matches; on server 215+ that error also sends the native cancel.
    /// - [`Error::ConnectionReset`] if the connection resets before TWS's end marker.
    /// - [`Error::UnexpectedEndOfStream`] if the stream closes without TWS's end marker.
    /// - [`Error::Timeout`] if the client's `one_shot_timeout` runs out before TWS's end marker;
    ///   on server 215+ that also sends the native cancel.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    ///
    /// let contract = Contract::stock("AAPL").build();
    /// let details = client.contract_details(&contract).fetch().expect("request failed");
    /// for detail in &details {
    ///     println!("{} on {}", detail.contract.symbol, detail.contract.exchange);
    /// }
    /// ```
    pub fn fetch(self) -> Result<Vec<ContractDetails>, Error> {
        self.fetch_details()
    }

    /// Fetch contract details with each row's last trade date and time as TWS rendered it,
    /// zone or UTC included: see [`ContractDetailsWithLastTrade::last_trade`].
    ///
    /// The request, timeout, and errors are the same as for [`fetch`](Self::fetch).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    ///
    /// # fn example(client: &Client) -> Result<(), ibapi::Error> {
    /// let contract = Contract::futures("ES").on_exchange("CME").any_month().build();
    /// for row in client.contract_details(&contract).fetch_with_last_trade()? {
    ///     println!("{} {:?}", row.details.contract.local_symbol, row.last_trade);
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub fn fetch_with_last_trade(self) -> Result<Vec<ContractDetailsWithLastTrade>, Error> {
        self.fetch_details()
    }

    fn fetch_details<D: StreamDecoder<D>>(self) -> Result<Vec<D>, Error> {
        let deadline = self.client.one_shot_fixed().and_then(deadline_after::<std::time::Instant>);
        let subscription = self.subscribe_details()?;
        match deadline {
            Some(deadline) => subscription.collect_to_end_before(deadline),
            None => subscription.collect_to_end(),
        }
    }

    /// Send the request once, returning a subscription that yields one
    /// [`ContractDetails`] per matching contract and ends when TWS has sent
    /// them all.
    ///
    /// There is no retry: after a connection reset, build a new request (new id).
    ///
    /// # Errors
    /// [`Error::InvalidArgument`], with nothing sent, as for [`fetch`](Self::fetch).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    /// use ibapi::subscriptions::SubscriptionItem;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    ///
    /// let contract = Contract::stock("AAPL").build();
    /// let request = client.contract_details(&contract);
    /// println!("request id: {}", request.request_id());
    ///
    /// let subscription = request.subscribe().expect("request failed");
    /// let mut rows = 0;
    /// while let Some(item) = subscription.next() {
    ///     match item {
    ///         Ok(SubscriptionItem::Data(details)) => {
    ///             println!("{} on {}", details.contract.symbol, details.contract.exchange);
    ///             rows += 1;
    ///             if rows == 10 {
    ///                 break; // dropping the subscription sends the native cancel
    ///             }
    ///         }
    ///         Ok(SubscriptionItem::Notice(notice)) => eprintln!("notice: {notice}"),
    ///         Ok(SubscriptionItem::Gap(gap)) => eprintln!("gap: {gap}"),
    ///         Err(e) => {
    ///             eprintln!("error: {e}");
    ///             break;
    ///         }
    ///     }
    /// }
    /// ```
    pub fn subscribe(self) -> Result<crate::subscriptions::sync::Subscription<ContractDetails>, Error> {
        self.subscribe_details()
    }

    /// Subscribe to contract details with each row's last trade date and time as TWS rendered
    /// it: see [`ContractDetailsWithLastTrade::last_trade`].
    ///
    /// The stream behavior and errors are the same as for [`subscribe`](Self::subscribe).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    ///
    /// # fn example(client: &Client) -> Result<(), ibapi::Error> {
    /// let contract = Contract::futures("ES").on_exchange("CME").any_month().build();
    /// let subscription = client.contract_details(&contract).subscribe_with_last_trade()?;
    /// for row in subscription.iter_data() {
    ///     let row = row?;
    ///     println!("{} {:?}", row.details.contract.local_symbol, row.last_trade);
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub fn subscribe_with_last_trade(self) -> Result<crate::subscriptions::sync::Subscription<ContractDetailsWithLastTrade>, Error> {
        self.subscribe_details()
    }

    fn subscribe_details<D: StreamDecoder<D>>(self) -> Result<crate::subscriptions::sync::Subscription<D>, Error> {
        self.check_request()?;
        crate::contracts::sync::contract_details(self.client, self.contract, self.request_id, self.buffer_limit)
    }
}

#[cfg(feature = "async")]
impl<'a> ContractDetailsBuilder<'a, crate::client::r#async::Client> {
    /// Send the request once and collect every [`ContractDetails`] TWS
    /// returns, waiting for its end marker.
    ///
    /// The wait is bounded only when the client sets
    /// [`one_shot_timeout`](crate::ClientBuilder::one_shot_timeout): that timeout, counted from
    /// the call, bounds the wait for the reply. Without it, the default bounds don't apply and the
    /// wait has no time bound, since a large reply can take long. For a bound on one call, use
    /// [`subscribe`](Self::subscribe) and
    /// [`collect_to_end_within`](crate::subscriptions::Subscription::collect_to_end_within).
    /// There is no retry: after a connection reset, build a new request (new id).
    ///
    /// # Errors
    /// - [`Error::InvalidArgument`] if [`buffer_limit`](Self::buffer_limit) is outside
    ///   `1..=`[`MAX_BUFFER_LIMIT`](crate::subscriptions::MAX_BUFFER_LIMIT), before anything is sent.
    /// - [`Error::InvalidArgument`] for a [`SecurityType::Spread`](crate::contracts::SecurityType::Spread)
    ///   (BAG) contract, before anything is sent. TWS rejects a BAG with code 321 (live: 2026-12-03, paper).
    /// - [`Error::Notice`] with the error TWS sends for the request, such as code 200 when no
    ///   contract matches; on server 215+ that error also sends the native cancel.
    /// - [`Error::ConnectionReset`] if the connection resets before TWS's end marker.
    /// - [`Error::UnexpectedEndOfStream`] if the stream closes without TWS's end marker.
    /// - [`Error::Timeout`] if the client's `one_shot_timeout` runs out before TWS's end marker;
    ///   on server 215+ that also sends the native cancel.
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
    ///     let contract = Contract::stock("AAPL").build();
    ///     let details = client.contract_details(&contract).fetch().await.expect("request failed");
    ///     for detail in &details {
    ///         println!("{} on {}", detail.contract.symbol, detail.contract.exchange);
    ///     }
    /// }
    /// ```
    pub async fn fetch(self) -> Result<Vec<ContractDetails>, Error> {
        self.fetch_details().await
    }

    /// Fetch contract details with each row's last trade date and time as TWS rendered it,
    /// zone or UTC included: see [`ContractDetailsWithLastTrade::last_trade`].
    ///
    /// The request, timeout, and errors are the same as for [`fetch`](Self::fetch).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::prelude::*;
    ///
    /// # async fn example(client: &Client) -> Result<(), ibapi::Error> {
    /// let contract = Contract::futures("ES").on_exchange("CME").any_month().build();
    /// for row in client.contract_details(&contract).fetch_with_last_trade().await? {
    ///     println!("{} {:?}", row.details.contract.local_symbol, row.last_trade);
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub async fn fetch_with_last_trade(self) -> Result<Vec<ContractDetailsWithLastTrade>, Error> {
        self.fetch_details().await
    }

    async fn fetch_details<D: StreamDecoder<D> + Send + 'static>(self) -> Result<Vec<D>, Error> {
        let deadline = self.client.one_shot_fixed().and_then(deadline_after::<tokio::time::Instant>);
        let mut subscription = self.subscribe_details().await?;
        match deadline {
            Some(deadline) => subscription.collect_to_end_before(deadline).await,
            None => subscription.collect_to_end().await,
        }
    }

    /// Send the request once, returning a subscription that yields one
    /// [`ContractDetails`] per matching contract and ends when TWS has sent
    /// them all.
    ///
    /// There is no retry: after a connection reset, build a new request (new id).
    ///
    /// # Errors
    /// [`Error::InvalidArgument`], with nothing sent, as for [`fetch`](Self::fetch).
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
    ///     let contract = Contract::stock("AAPL").build();
    ///     let request = client.contract_details(&contract);
    ///     println!("request id: {}", request.request_id());
    ///
    ///     let mut subscription = request.subscribe().await.expect("request failed");
    ///     let mut rows = 0;
    ///     while let Some(item) = subscription.next().await {
    ///         match item {
    ///             Ok(SubscriptionItem::Data(details)) => {
    ///                 println!("{} on {}", details.contract.symbol, details.contract.exchange);
    ///                 rows += 1;
    ///                 if rows == 10 {
    ///                     break; // dropping the subscription sends the native cancel
    ///                 }
    ///             }
    ///             Ok(SubscriptionItem::Notice(notice)) => eprintln!("notice: {notice}"),
    ///             Ok(SubscriptionItem::Gap(gap)) => eprintln!("gap: {gap}"),
    ///             Err(e) => {
    ///                 eprintln!("error: {e}");
    ///                 break;
    ///             }
    ///         }
    ///     }
    /// }
    /// ```
    pub async fn subscribe(self) -> Result<crate::subscriptions::r#async::Subscription<ContractDetails>, Error> {
        self.subscribe_details().await
    }

    /// Subscribe to contract details with each row's last trade date and time as TWS rendered
    /// it: see [`ContractDetailsWithLastTrade::last_trade`].
    ///
    /// The stream behavior and errors are the same as for [`subscribe`](Self::subscribe).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::prelude::*;
    /// use ibapi::subscriptions::SubscriptionItem;
    ///
    /// # async fn example(client: &Client) -> Result<(), ibapi::Error> {
    /// let contract = Contract::futures("ES").on_exchange("CME").any_month().build();
    /// let mut subscription = client.contract_details(&contract).subscribe_with_last_trade().await?;
    /// while let Some(item) = subscription.next().await {
    ///     match item? {
    ///         SubscriptionItem::Data(row) => println!("{} {:?}", row.details.contract.local_symbol, row.last_trade),
    ///         SubscriptionItem::Notice(notice) => eprintln!("notice: {notice}"),
    ///         SubscriptionItem::Gap(gap) => eprintln!("gap: {gap}"),
    ///     }
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub async fn subscribe_with_last_trade(self) -> Result<crate::subscriptions::r#async::Subscription<ContractDetailsWithLastTrade>, Error> {
        self.subscribe_details().await
    }

    async fn subscribe_details<D: StreamDecoder<D> + Send + 'static>(self) -> Result<crate::subscriptions::r#async::Subscription<D>, Error> {
        self.check_request()?;
        crate::contracts::r#async::contract_details(self.client, self.contract, self.request_id, self.buffer_limit).await
    }
}
