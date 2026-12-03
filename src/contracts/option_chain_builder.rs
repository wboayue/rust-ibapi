//! Fluent builder for the option-chain request (TWS `reqSecDefOptParams`).
//!
//! Same shape as the WSH and historical-data builders: generic over `'a` + client
//! type, `mut self`-returning setters, per-feature terminal `impl` blocks: `subscribe`
//! to read the chain as it arrives, `fetch` to collect it.
//!
//! `option_chain` took four positional arguments. `exchange` was the one with a
//! default — `""` for all exchanges — and both it and `contract_id` were being
//! passed as sentinels (`"SMART"`, `0`) by examples in this tree that TWS answers
//! with an empty chain or a rejection. See
//! [param budget](../../docs/rules/style/param-budget.md).

use crate::client::ids::RequestId;
use crate::common::request_helpers::OneShotKind;
use crate::contracts::{ContractId, Exchange, OptionChain, SecurityType, Symbol};
use crate::Error;

/// Builder for an underlying's option chain: one [`OptionChain`] per exchange the
/// options trade on.
///
/// The request id is allocated when the builder is made, so a caller can record
/// it before anything is written; `subscribe` sends once and never retries. TWS
/// has no cancel for this request: dropping the subscription early only
/// discards the rest of the chain.
#[must_use = "OptionChainBuilder does nothing until you call .subscribe() or .fetch()"]
pub struct OptionChainBuilder<'a, C> {
    client: &'a C,
    symbol: Symbol,
    security_type: SecurityType,
    contract_id: i32,
    fut_fop_exchange: Option<Exchange>,
    request_id: RequestId,
    buffer_limit: Option<usize>,
}

impl<'a, C> OptionChainBuilder<'a, C> {
    pub(crate) fn new(
        client: &'a C,
        symbol: impl Into<Symbol>,
        security_type: SecurityType,
        contract_id: impl Into<ContractId>,
        request_id: RequestId,
    ) -> Self {
        Self {
            client,
            symbol: symbol.into(),
            security_type,
            contract_id: contract_id.into().value(),
            fut_fop_exchange: None,
            request_id,
            buffer_limit: None,
        }
    }

    /// The request id `subscribe` will send. Allocated when the builder was
    /// made; nothing has been written yet. A dropped builder skips the id.
    pub fn request_id(&self) -> i32 {
        self.request_id.raw()
    }

    /// Restrict the chain to options trading on one exchange: TWS's `futFopExchange`.
    ///
    /// A futures underlying needs it: left unset, TWS answers 321 ("Missing exchange
    /// for security type FUT"). For a stock underlying leave it unset: naming an
    /// exchange, `SMART` included, returns no chain (live: 2026-11-15, paper; see
    /// `docs/wire-facts/contracts.md#option-chain-fut_fop_exchange-is-a-futures-options-filter`).
    ///
    /// # Examples
    #[cfg_attr(
        feature = "sync",
        doc = r#"
```no_run
use ibapi::client::blocking::Client;
use ibapi::contracts::SecurityType;

let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");

// Options on the ES future, listed on CME. The id is the underlying future's contract id.
let es_contract_id = 495512563; // replace with a current ES contract id from `contract_details`
let subscription = client
    .option_chain("ES", SecurityType::Future, es_contract_id)
    .fut_fop_exchange("CME")
    .subscribe()
    .expect("request option chain failed");
for chain in subscription.iter_data() {
    let chain = chain.expect("option chain error");
    println!("{} {}: {} expirations", chain.exchange, chain.trading_class, chain.expirations.len());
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

    // Options on the ES future, listed on CME. The id is the underlying future's contract id.
    let es_contract_id = 495512563; // replace with a current ES contract id from `contract_details`
    let subscription = client
        .option_chain("ES", SecurityType::Future, es_contract_id)
        .fut_fop_exchange("CME")
        .subscribe()
        .await
        .expect("request option chain failed");
    let mut chains = subscription.filter_data();
    while let Some(chain) = chains.next().await {
        let chain = chain.expect("option chain error");
        println!("{} {}: {} expirations", chain.exchange, chain.trading_class, chain.expirations.len());
    }
}
```
"#
    )]
    pub fn fut_fop_exchange(mut self, exchange: impl Into<Exchange>) -> Self {
        self.fut_fop_exchange = Some(exchange.into());
        self
    }

    /// Fail the stream instead of queueing more than `limit` unread chains.
    ///
    /// When `limit` items are unread and another arrives, the subscription
    /// yields every queued item, then [`Error::BufferLimitExceeded`], then
    /// ends. The end marker and errors always get through. Same semantics
    /// and caveats as
    /// [`ContractDetailsBuilder::buffer_limit`](crate::contracts::ContractDetailsBuilder::buffer_limit);
    /// `limit` must be `1..=`[`MAX_BUFFER_LIMIT`](crate::subscriptions::MAX_BUFFER_LIMIT).
    ///
    /// # Examples
    #[cfg_attr(
        feature = "sync",
        doc = r#"
```no_run
use ibapi::client::blocking::Client;
use ibapi::contracts::SecurityType;
use ibapi::Error;

let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");

let request = client.option_chain("AAPL", SecurityType::Stock, 265598).buffer_limit(8);
println!("request id: {}", request.request_id());

let subscription = request.subscribe().expect("request option chain failed");
for chain in subscription.iter_data() {
    match chain {
        Ok(chain) => println!("{}: {} strikes", chain.exchange, chain.strikes.len()),
        Err(Error::BufferLimitExceeded { limit }) => eprintln!("fell {limit} chains behind; stopping"),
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

    let request = client.option_chain("AAPL", SecurityType::Stock, 265598).buffer_limit(8);
    println!("request id: {}", request.request_id());

    let subscription = request.subscribe().await.expect("request option chain failed");
    let mut chains = subscription.filter_data();
    while let Some(chain) = chains.next().await {
        match chain {
            Ok(chain) => println!("{}: {} strikes", chain.exchange, chain.strikes.len()),
            Err(Error::BufferLimitExceeded { limit }) => eprintln!("fell {limit} chains behind; stopping"),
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
impl<'a> OptionChainBuilder<'a, crate::client::sync::Client> {
    /// Submit the request once and return a subscription yielding one
    /// [`OptionChain`] per exchange. The subscription ends when TWS has sent
    /// every exchange. There is no retry: after a connection reset, build a
    /// new request (new id).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::SecurityType;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    ///
    /// // Every exchange listing AAPL options (contract id 265598):
    /// let subscription = client
    ///     .option_chain("AAPL", SecurityType::Stock, 265598)
    ///     .subscribe()
    ///     .expect("request option chain failed");
    ///
    /// for chain in subscription.iter_data() {
    ///     let chain = chain.expect("decode error");
    ///     println!("{}: {} expirations, {} strikes", chain.exchange, chain.expirations.len(), chain.strikes.len());
    /// }
    ///
    /// // Futures options on one exchange:
    /// let subscription = client
    ///     .option_chain("ES", SecurityType::Future, 495512563)
    ///     .fut_fop_exchange("CME")
    ///     .subscribe()
    ///     .expect("request option chain failed");
    /// ```
    pub fn subscribe(self) -> Result<crate::subscriptions::sync::Subscription<OptionChain>, Error> {
        crate::contracts::sync::option_chain(
            self.client,
            self.symbol.as_str(),
            self.fut_fop_exchange.as_ref().map(Exchange::as_str),
            self.security_type,
            self.contract_id,
            self.request_id,
            self.buffer_limit,
        )
    }

    /// Submit the request once and collect every [`OptionChain`], one per exchange, ending at
    /// TWS's end marker. [`subscribe`](Self::subscribe) without the reading loop.
    ///
    /// # Errors
    /// [`Error::Timeout`] if TWS hasn't sent the whole chain within the client's one-shot bound;
    /// see [`one_shot_timeout`](crate::client::blocking::ClientBuilder::one_shot_timeout). There is no retry, after a timeout or a connection
    /// reset: build a new request (new id).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::SecurityType;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    ///
    /// let chains = client
    ///     .option_chain("AAPL", SecurityType::Stock, 265598)
    ///     .fetch()
    ///     .expect("request option chain failed");
    /// for chain in &chains {
    ///     println!("{}: {} expirations, {} strikes", chain.exchange, chain.expirations.len(), chain.strikes.len());
    /// }
    /// ```
    pub fn fetch(self) -> Result<Vec<OptionChain>, Error> {
        let bound = self.client.one_shot_bound(OneShotKind::Lookup);
        let subscription = self.subscribe()?;
        match bound {
            Some(bound) => subscription.collect_to_end_within(bound),
            None => subscription.collect_to_end(),
        }
    }
}

#[cfg(feature = "async")]
impl<'a> OptionChainBuilder<'a, crate::client::r#async::Client> {
    /// Submit the request once and return a subscription yielding one
    /// [`OptionChain`] per exchange. The subscription ends when TWS has sent
    /// every exchange. There is no retry: after a connection reset, build a
    /// new request (new id).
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
    ///     // Every exchange listing AAPL options (contract id 265598):
    ///     let subscription = client
    ///         .option_chain("AAPL", SecurityType::Stock, 265598)
    ///         .subscribe()
    ///         .await
    ///         .expect("request option chain failed");
    ///
    ///     let mut chains = subscription.filter_data();
    ///     while let Some(chain) = chains.next().await {
    ///         let chain = chain.expect("decode error");
    ///         println!("{}: {} expirations, {} strikes", chain.exchange, chain.expirations.len(), chain.strikes.len());
    ///     }
    ///
    ///     // Futures options on one exchange:
    ///     let subscription = client
    ///         .option_chain("ES", SecurityType::Future, 495512563)
    ///         .fut_fop_exchange("CME")
    ///         .subscribe()
    ///         .await
    ///         .expect("request option chain failed");
    /// }
    /// ```
    pub async fn subscribe(self) -> Result<crate::subscriptions::r#async::Subscription<OptionChain>, Error> {
        crate::contracts::r#async::option_chain(
            self.client,
            self.symbol.as_str(),
            self.fut_fop_exchange.as_ref().map(Exchange::as_str),
            self.security_type,
            self.contract_id,
            self.request_id,
            self.buffer_limit,
        )
        .await
    }

    /// Submit the request once and collect every [`OptionChain`], one per exchange, ending at
    /// TWS's end marker. [`subscribe`](Self::subscribe) without the reading loop.
    ///
    /// # Errors
    /// [`Error::Timeout`] if TWS hasn't sent the whole chain within the client's one-shot bound;
    /// see [`one_shot_timeout`](crate::ClientBuilder::one_shot_timeout). There is no retry, after a timeout or a connection
    /// reset: build a new request (new id).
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
    ///     let chains = client
    ///         .option_chain("AAPL", SecurityType::Stock, 265598)
    ///         .fetch()
    ///         .await
    ///         .expect("request option chain failed");
    ///     for chain in &chains {
    ///         println!("{}: {} expirations, {} strikes", chain.exchange, chain.expirations.len(), chain.strikes.len());
    ///     }
    /// }
    /// ```
    pub async fn fetch(self) -> Result<Vec<OptionChain>, Error> {
        let bound = self.client.one_shot_bound(OneShotKind::Lookup);
        let mut subscription = self.subscribe().await?;
        match bound {
            Some(bound) => subscription.collect_to_end_within(bound).await,
            None => subscription.collect_to_end().await,
        }
    }
}
