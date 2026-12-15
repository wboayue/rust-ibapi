//! Asynchronous implementation of contract management functionality

use super::common::stream_decoders::{ImpliedVolatilityRequest, OptionPriceRequest};
use super::common::{decoders, encoders, front_month};
use super::*;
use crate::client::ids::RequestId;
use crate::client::ClientRequestBuilders;
use crate::common::request_helpers::{self, empty_on_end_of_stream, expect_proto};
use crate::contracts::ContractId;
use crate::messages::OutgoingMessages;
use crate::subscriptions::Subscription;
use crate::{Client, Error};

impl Client {
    /// Requests contract information: one [ContractDetails] per contract matching `contract`.
    ///
    /// It can also be used to retrieve complete options and futures chains.
    ///
    /// Returns a [ContractDetailsBuilder]. Its terminals:
    /// - [`fetch`](ContractDetailsBuilder::fetch) collects every row, waiting for TWS's end marker
    ///   with no time bound unless [`one_shot_timeout`](crate::ClientBuilder::one_shot_timeout) is set.
    /// - [`subscribe`](ContractDetailsBuilder::subscribe) returns a subscription to read rows as
    ///   they arrive or stop reading early. Dropping it before the end sends TWS's native cancel
    ///   (server 215+); rows TWS sends after that are discarded.
    ///   [`collect_to_end_within`](crate::subscriptions::Subscription::collect_to_end_within)
    ///   collects the whole result within a time bound.
    ///
    /// [`fetch_with_last_trade`](ContractDetailsBuilder::fetch_with_last_trade) and
    /// [`subscribe_with_last_trade`](ContractDetailsBuilder::subscribe_with_last_trade) also
    /// return each row's last trade date and time with the zone TWS sent, which
    /// [`ContractDetails`](crate::contracts::ContractDetails) drops.
    ///
    /// The request id is allocated when the builder is made, so
    /// [`request_id`](ContractDetailsBuilder::request_id) is known before anything is sent.
    ///
    /// # Arguments
    /// * `contract` - The [Contract] used as sample to query the available contracts. Typically, it will contain the [Contract]'s symbol, currency, security_type, and exchange.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::Client;
    /// use ibapi::contracts::Contract;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///
    ///     let contract = Contract::stock("TSLA").build();
    ///     let results = client.contract_details(&contract).fetch().await.expect("request failed");
    ///     for contract_detail in results {
    ///         println!("contract: {contract_detail:?}");
    ///     }
    /// }
    /// ```
    ///
    /// Reading rows as they arrive:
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
    ///     let request_id = request.request_id(); // known before anything is sent
    ///
    ///     let subscription = request.subscribe().await.expect("request failed");
    ///     let mut details = subscription.filter_data().take(5);
    ///     while let Some(details) = details.next().await {
    ///         match details {
    ///             Ok(details) => println!("[{request_id}] {} on {}", details.contract.symbol, details.contract.exchange),
    ///             Err(e) => {
    ///                 eprintln!("error: {e}");
    ///                 break;
    ///             }
    ///         }
    ///     }
    /// }
    /// ```
    pub fn contract_details<'a>(&'a self, contract: &'a Contract) -> ContractDetailsBuilder<'a, Self> {
        ContractDetailsBuilder::new(self, contract, self.mint_request_id())
    }

    /// The contract IB currently treats as the front month of a continuous future.
    ///
    /// Sends two `contract_details` requests. TWS answers the first, on `continuous_future`, with
    /// one row: IB's front contract, by IB's own roll rule, still typed
    /// [`ContinuousFuture`](SecurityType::ContinuousFuture). The second looks that row's
    /// `contract_id` up and returns it as a [`Future`](SecurityType::Future), ready to trade or
    /// request data for (live: 2026-12-02). Like
    /// [`contract_details(..).fetch()`](ContractDetailsBuilder::fetch), neither request has a time
    /// bound.
    ///
    /// IB's roll is not the earliest listing: on 2026-12-02 it returned GCG7 and ZNH7 while GCZ6
    /// and ZNZ6 were still listed. To roll by your own rule, list every month with
    /// [`FuturesBuilder::any_month`](crate::contracts::FuturesBuilder::any_month).
    ///
    /// # Errors
    /// - [`Error::InvalidArgument`] if `continuous_future` isn't a
    ///   [`ContinuousFuture`](SecurityType::ContinuousFuture), before anything is sent.
    /// - [`Error::Notice`] with the error TWS sends, such as code 200 when it lists no such
    ///   product on that exchange.
    /// - [`Error::UnexpectedResponse`] if either answer isn't exactly one contract.
    /// - The errors of [`contract_details(..).fetch()`](ContractDetailsBuilder::fetch).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::Client;
    /// use ibapi::contracts::Contract;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///
    ///     let crude = Contract::continuous_futures("CL").on_exchange("NYMEX").build();
    ///     let front = client.front_month(&crude).await.expect("request failed");
    ///     println!("{} expires {:?}", front.contract.local_symbol, front.contract.last_trade_date);
    /// }
    /// ```
    pub async fn front_month(&self, continuous_future: &Contract) -> Result<ContractDetails, Error> {
        front_month::check_continuous_future(continuous_future)?;
        let row = front_month::single_row(self.contract_details(continuous_future).fetch().await?, "continuous future")?;
        let by_id = front_month::by_id_query(&row);
        front_month::single_row(self.contract_details(&by_id).fetch().await?, "contract id lookup")
    }

    /// The option contracts listed on one underlying, from a query made by
    /// [`Contract::options_on`](crate::contracts::Contract::options_on).
    ///
    /// Sends one `contract_details` request with no strike. For futures options it keeps the rows
    /// whose [`underlying_contract_id`](ContractDetails::underlying_contract_id) is the future's
    /// `contract_id`: TWS answers an `FOP` query with the options of every future that lists them
    /// in the month asked (ES December 2026: ESZ6 and ESH7), so the result can be empty when the
    /// month's options are all on other futures. For a continuous future, the `contract_id`
    /// `contract_details` returns is the front future's, so its options are the ones kept. Stock
    /// and index option replies carry only the underlying's options (live: 2026-12-03) and are
    /// returned whole.
    ///
    /// Returns the rows together once TWS ends the reply, with no time bound, as for
    /// [`contract_details(..).fetch()`](ContractDetailsBuilder::fetch). Without an expiry that
    /// can take over a minute; narrow the query to a month or date to bound it. To read rows as
    /// they arrive, pass the query's [`build`](crate::contracts::OptionsQueryBuilder::build) to
    /// `contract_details` and filter by `underlying_contract_id` yourself.
    ///
    /// # Errors
    /// - [`Error::InvalidArgument`] if a futures underlying's `contract_id` is not set, before
    ///   anything is sent.
    /// - [`Error::Notice`] with the error TWS sends, such as code 200 when nothing matches.
    /// - The errors of [`contract_details(..).fetch()`](ContractDetailsBuilder::fetch).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::Client;
    /// use ibapi::contracts::{Contract, ContractMonth};
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///
    ///     let es = Contract::futures("ES").on_exchange("CME").expires_in(ContractMonth::new(2026, 12).unwrap()).build();
    ///     let es = client.contract_details(&es).fetch().await.expect("request failed").remove(0).contract;
    ///
    ///     let query = Contract::options_on(&es).expect("a future").expiring_in(ContractMonth::new(2026, 12).unwrap()).puts();
    ///     for option in client.option_contracts(query).await.expect("request failed") {
    ///         println!("{} {:?} {:?}", option.contract.local_symbol, option.contract.strike, option.contract.last_trade_date);
    ///     }
    /// }
    /// ```
    pub async fn option_contracts(&self, query: OptionsQueryBuilder) -> Result<Vec<ContractDetails>, Error> {
        let (contract, underlying_contract_id) = query.into_request()?;
        let mut rows = self.contract_details(&contract).fetch().await?;
        if let Some(id) = underlying_contract_id {
            rows.retain(|row| row.underlying_contract_id == id);
        }
        Ok(rows)
    }

    /// Requests matching stock symbols.
    ///
    /// # Arguments
    /// * `pattern` - Either start of ticker symbol or (for larger strings) company name.
    ///
    /// # Retries
    ///
    /// If the connection resets mid-request, this waits for the reconnect and
    /// sends the request again with a fresh request id, up to 3 times (4
    /// attempts in all). Other errors are not retried. A caller pacing requests
    /// against TWS limits should count each reconnect (see the notice stream) as
    /// a possible extra request.
    ///
    /// # Errors
    /// [`Error::Timeout`] if TWS hasn't answered within the client's one-shot bound; see [`one_shot_timeout`](crate::ClientBuilder::one_shot_timeout).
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
    ///     let symbols = client.matching_symbols("AAP").await.expect("request failed");
    ///     for symbol in symbols {
    ///         println!("{} - {} ({})", symbol.contract.symbol,
    ///                  symbol.contract.primary_exchange, symbol.contract.currency);
    ///     }
    /// }
    /// ```
    pub async fn matching_symbols(&self, pattern: &str) -> Result<Vec<ContractDescription>, Error> {
        request_helpers::one_shot_by_request_id(
            self,
            |request_id| encoders::encode_request_matching_symbols(request_id, pattern),
            expect_proto(decoders::decode_symbol_samples_proto),
        )
        .await
        .or_else(empty_on_end_of_stream)
    }

    /// Requests details about a given market rule.
    ///
    /// The market rule for an instrument on a particular exchange provides details about how the minimum price increment changes with price.
    ///
    /// The band edges and increments are in the contract's currency. For a contract whose
    /// [`price_magnifier`](crate::contracts::ContractDetails::price_magnifier) is above 1, such as
    /// an LSE stock quoted and ordered in pence, multiply them by the magnifier before comparing
    /// them with an order or market data price: DGE's rule 1918 has a 0.005 GBP increment from
    /// 10 GBP, and TWS refused a limit of 1800.2 pence with 110 and accepted 1800.5 (live:
    /// 2026-12-01, server 226; `docs/wire-facts/contracts.md#price-magnifier-units`).
    ///
    /// # Arguments
    /// * `market_rule_id` - The market rule ID to query
    ///
    /// # Errors
    /// [`Error::Timeout`] if TWS sends no answer within 30 seconds, or within [`one_shot_timeout`](crate::ClientBuilder::one_shot_timeout) when set.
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
    ///     let rule = client.market_rule(26).await.expect("request failed");
    ///     for increment in rule.price_increments {
    ///         println!("Above ${}: increment ${}", increment.low_edge, increment.increment);
    ///     }
    /// }
    /// ```
    pub async fn market_rule(&self, market_rule_id: i32) -> Result<MarketRule, Error> {
        request_helpers::one_shot_shared_matching(
            self,
            OutgoingMessages::RequestMarketRule,
            || encoders::encode_request_market_rule(market_rule_id),
            decoders::market_rule_for(market_rule_id),
        )
        .await
    }

    /// Requests the underlying exchanges that contribute to a consolidated (BBO) feed.
    ///
    /// Given a BBO exchange code (an opaque per-session token, e.g. `"a6"`),
    /// returns the list of underlying exchanges with each entry's bit
    /// position, full exchange name, and single-letter abbreviation. Useful
    /// for decoding the `mdSize` / `mdMask` bitmaps on tick-by-tick and
    /// market-depth streams. The token is typically obtained from the
    /// `LAST_EXCHANGE` market-data tick (tick type 84).
    ///
    /// # Arguments
    /// * `bbo_exchange` - The BBO exchange token (e.g. `"a6"`).
    ///
    /// # Errors
    /// [`Error::Timeout`] if TWS hasn't answered within the client's one-shot bound; see [`one_shot_timeout`](crate::ClientBuilder::one_shot_timeout).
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
    ///     let components = client.smart_components("a6").await.expect("request failed");
    ///     for component in &components {
    ///         println!("bit {}: {} ({})", component.bit_number, component.exchange, component.exchange_letter);
    ///     }
    /// }
    /// ```
    pub async fn smart_components(&self, bbo_exchange: &str) -> Result<Vec<SmartComponent>, Error> {
        request_helpers::one_shot_by_request_id(
            self,
            |request_id| encoders::encode_request_smart_components(request_id, bbo_exchange),
            expect_proto(decoders::decode_smart_components_proto),
        )
        .await
    }

    /// Calculates an option's price based on the provided volatility and its underlying's price.
    ///
    /// # Arguments
    /// * `contract`   - The [Contract] object representing the option for which the calculation is being requested.
    /// * `volatility` - Hypothetical annualized volatility as a fraction (`0.2` = 20%).
    /// * `underlying_price` - Hypothetical option's underlying price.
    ///
    /// # Errors
    /// [`Error::Timeout`] if TWS hasn't answered within the client's one-shot bound; see [`one_shot_timeout`](crate::ClientBuilder::one_shot_timeout).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::prelude::*;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///     let contract = Contract::call("AAPL").strike(150.0).expires_on(2026, 12, 18).build().expect("valid option");
    ///     let calculation = client
    ///         .calculate_option_price(&contract, 0.2, 235.0)
    ///         .await
    ///         .expect("request failed");
    ///     println!("price: {:?}, delta: {:?}", calculation.option_price, calculation.delta);
    /// }
    /// ```
    pub async fn calculate_option_price(&self, contract: &Contract, volatility: f64, underlying_price: f64) -> Result<OptionComputation, Error> {
        request_helpers::one_shot_cancelling::<OptionPriceRequest>(self, |request_id| {
            encoders::encode_calculate_option_price(request_id, contract, volatility, underlying_price)
        })
        .await
    }

    /// Calculates the implied volatility based on hypothetical option and its underlying prices.
    ///
    /// # Arguments
    /// * `contract`   - The [Contract] object representing the option for which the calculation is being requested.
    /// * `option_price` - Hypothetical option price.
    /// * `underlying_price` - Hypothetical option's underlying price.
    ///
    /// # Errors
    /// [`Error::Timeout`] if TWS hasn't answered within the client's one-shot bound; see [`one_shot_timeout`](crate::ClientBuilder::one_shot_timeout).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::prelude::*;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///     let contract = Contract::call("AAPL").strike(150.0).expires_on(2026, 12, 18).build().expect("valid option");
    ///     let calculation = client
    ///         .calculate_implied_volatility(&contract, 25.0, 235.0)
    ///         .await
    ///         .expect("request failed");
    ///     println!("implied volatility: {:?}", calculation.implied_volatility);
    /// }
    /// ```
    pub async fn calculate_implied_volatility(
        &self,
        contract: &Contract,
        option_price: f64,
        underlying_price: f64,
    ) -> Result<OptionComputation, Error> {
        request_helpers::one_shot_cancelling::<ImpliedVolatilityRequest>(self, |request_id| {
            encoders::encode_calculate_implied_volatility(request_id, contract, option_price, underlying_price)
        })
        .await
    }

    /// Build a request for an underlying's option chain: one [`OptionChain`] per
    /// exchange the options trade on.
    ///
    /// Terminals: [`OptionChainBuilder::subscribe`] to read the chain as it arrives,
    /// [`OptionChainBuilder::fetch`] to collect it.
    ///
    /// For a futures underlying use [`futures_option_chain`](Self::futures_option_chain),
    /// which names the exchange TWS requires. Here `SecurityType::Future` makes the
    /// terminal return [`Error::InvalidArgument`] with nothing sent, since TWS would answer
    /// 321 ("Missing exchange for security type FUT").
    ///
    /// A chain lists expiries and strikes, not contracts, and most of their combinations are
    /// not listed. To get the contracts, use [`option_contracts`](Self::option_contracts).
    ///
    /// # Arguments
    /// * `symbol` - Symbol of the underlying.
    /// * `security_type` - Security type of the underlying, e.g. `SecurityType::Stock`.
    /// * `contract_id` - Contract id of the underlying. Required: `0` makes the terminal return
    ///   [`Error::Validation`] with nothing sent; TWS rejects it with code 321 "Invalid contract id".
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
    /// }
    /// ```
    pub fn option_chain<'a>(
        &'a self,
        symbol: impl Into<Symbol>,
        security_type: SecurityType,
        contract_id: impl Into<ContractId>,
    ) -> OptionChainBuilder<'a, Self> {
        OptionChainBuilder::new(self, symbol, security_type, contract_id, None, self.mint_request_id())
    }

    /// Build a request for a futures underlying's option chain: one [`OptionChain`] per
    /// trading class of the futures options listed on `exchange`.
    ///
    /// `exchange` is TWS's `futFopExchange`, which a futures underlying requires (321
    /// "Missing exchange for security type FUT" without it). A stock underlying goes
    /// through [`option_chain`](Self::option_chain), which leaves it unset: a named
    /// exchange there returns no chain (live: 2026-11-15, paper; see
    /// `docs/wire-facts/contracts.md#option-chain-futfopexchange-required-for-futures-empty-chain-for-stocks`).
    ///
    /// Terminals: [`OptionChainBuilder::subscribe`] to read the chain as it arrives,
    /// [`OptionChainBuilder::fetch`] to collect it.
    ///
    /// # Arguments
    /// * `symbol` - Symbol of the underlying future, e.g. `"ES"`.
    /// * `contract_id` - Contract id of the underlying future. `0` makes the terminal return
    ///   [`Error::Validation`] with nothing sent; TWS rejects it with code 321.
    /// * `exchange` - Exchange the futures options list on, e.g. `"CME"`. An empty one makes
    ///   the terminal return [`Error::Validation`] with nothing sent; TWS rejects it as missing.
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
    ///     // The id is the underlying future's; look a current one up with `contract_details`.
    ///     let es_contract_id = 495512563;
    ///     let chains = client
    ///         .futures_option_chain("ES", es_contract_id, "CME")
    ///         .fetch()
    ///         .await
    ///         .expect("request option chain failed");
    ///     for chain in &chains {
    ///         println!("{} {}: {} expirations", chain.exchange, chain.trading_class, chain.expirations.len());
    ///     }
    /// }
    /// ```
    pub fn futures_option_chain<'a>(
        &'a self,
        symbol: impl Into<Symbol>,
        contract_id: impl Into<ContractId>,
        exchange: impl Into<Exchange>,
    ) -> OptionChainBuilder<'a, Self> {
        OptionChainBuilder::new(
            self,
            symbol,
            SecurityType::Future,
            contract_id,
            Some(exchange.into()),
            self.mint_request_id(),
        )
    }
}

/// Send a contract-details request with a pre-allocated id, decoding each row as `D`. Reached
/// through the builder's `subscribe*` and `fetch*` terminals.
pub(in crate::contracts) async fn contract_details<D: crate::subscriptions::StreamDecoder<D> + Send + 'static>(
    client: &Client,
    contract: &Contract,
    request_id: RequestId,
    buffer_limit: Option<usize>,
) -> Result<Subscription<D>, Error> {
    let packet = encoders::encode_request_contract_data(request_id.raw(), contract)?;
    client.request_with_id(request_id).send_capped(packet, buffer_limit).await
}

/// Request an underlying's option chain. Reached through
/// [`OptionChainBuilder::subscribe`].
pub(in crate::contracts) async fn option_chain(
    client: &Client,
    symbol: &str,
    fut_fop_exchange: Option<&str>,
    security_type: SecurityType,
    contract_id: i32,
    request_id: RequestId,
    buffer_limit: Option<usize>,
) -> Result<Subscription<OptionChain>, Error> {
    let packet = encoders::encode_request_option_chain(request_id.raw(), symbol, fut_fop_exchange, security_type, contract_id)?;
    client.request_with_id(request_id).send_capped(packet, buffer_limit).await
}

#[cfg(test)]
#[path = "async_tests.rs"]
mod tests;
