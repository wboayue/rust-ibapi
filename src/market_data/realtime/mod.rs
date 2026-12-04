//! Real-time market data API.
//!
//! ## Canonical paths
//!
//! Real-time methods are inherent methods on `ibapi::Client` — call
//! `client.realtime_bars(...)`, `client.tick_by_tick(...)`,
//! `client.market_depth(...)`, etc. The public types (`Bar`, `TickBidAsk`,
//! `TickMidpoint`, `TickLast`, `TickTypes`, `Quote`, `MarketDataBuilder`, `RealtimeBarsBuilder`,
//! `TickByTickBuilder`, `MarketDepthBuilder`, etc.) live at
//! `ibapi::market_data::realtime::*` and via `ibapi::prelude::*`.
//!
//! The `realtime::sync` and `realtime::r#async` submodules where the impls
//! live are crate-private.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::common::error_helpers;
use crate::contracts::{OptionComputation, SecurityType};
use crate::market_data::common::{trade_series, TradeSeries};
use crate::market_data::historical::{tick_kind, TickDecoder};
use crate::messages::{
    IncomingMessages, Notice, ResponseMessage, COMPETING_LIVE_SESSION_CODE, MARKET_DATA_DELAYED_NOT_ENABLED_CODE, MARKET_DATA_NOT_SUBSCRIBED_CODE,
    MARKET_DATA_SUBSCRIPTION_REQUIRED_CODE, MARKET_DEPTH_RESET_CODE, NO_SECURITY_DEFINITION_CODE, REALTIME_QUERY_INVALID_CODE,
    TICK_BY_TICK_FAILED_CODE,
};
use crate::subscriptions::{DecoderContext, StreamDecoder};
use crate::Error;

// Common modules
pub(crate) mod common;

mod builder;
pub use builder::{MarketDataBuilder, MarketDepthBuilder, RealtimeBarsBuilder, TickByTickBuilder};

mod generic_tick;
pub use generic_tick::GenericTick;

mod quote;
pub use quote::Quote;

pub use super::{QuoteSide, TickAttributeBidAsk, TickAttributeLast, TickBidAsk, TickLast, TickMidpoint};

// Feature-specific implementations
#[cfg(feature = "sync")]
pub(crate) mod sync;

#[cfg(feature = "async")]
pub(crate) mod r#async;

use crate::contracts::tick_types::TickType;

// === Models ===

/// The ticks of a tick-by-tick request's history replay, or `None` for any
/// other frame. TWS sends the `numberOfTicks` history as one historical-ticks
/// frame of `T`'s kind, `done` set, before the first live frame; the stream
/// goes on after it, so `done` is ignored. Live 2026-12-02,
/// `docs/wire-facts/market-data.md#tick-by-tick-history-arrives-as-a-historical-ticks-frame`.
fn history_replay<T: TickDecoder<T>>(message: &ResponseMessage) -> Option<Result<Vec<T>, Error>> {
    (tick_kind(message.message_type()) == Some(T::WHAT_TO_SHOW)).then(|| T::decode(message).map(|(ticks, _done)| ticks))
}

impl StreamDecoder<TickBidAsk> for TickBidAsk {
    /// `HistoricalTickBidAsk` carries the history replay (see [`history_replay`]).
    const RESPONSE_MESSAGE_IDS: &[IncomingMessages] = &[IncomingMessages::TickByTick, IncomingMessages::HistoricalTickBidAsk];

    fn decode(_context: &DecoderContext, message: &ResponseMessage) -> Result<Self, Error> {
        match message.message_type() {
            IncomingMessages::TickByTick => common::decoders::decode_bid_ask_tick(message),
            _ => Err(Error::unexpected_response(message)),
        }
    }

    fn decode_batch(_context: &DecoderContext, message: &ResponseMessage) -> Option<Result<Vec<Self>, Error>> {
        history_replay(message)
    }

    fn cancel_message(_server_version: i32, request_id: Option<i32>, _context: Option<&DecoderContext>) -> Result<Option<Vec<u8>>, Error> {
        let request_id = error_helpers::require_request_id_for(request_id, "encode cancel bid/ask ticks")?;
        common::encoders::encode_cancel_tick_by_tick(request_id).map(Some)
    }

    /// Live: after 200, 10089 or 10189 TWS answers the cancel with 300 (no such request).
    fn rejection_ends_request(notice: &Notice, _context: &DecoderContext) -> bool {
        matches!(
            notice.code,
            NO_SECURITY_DEFINITION_CODE | MARKET_DATA_SUBSCRIPTION_REQUIRED_CODE | TICK_BY_TICK_FAILED_CODE
        )
    }
}

impl StreamDecoder<TickMidpoint> for TickMidpoint {
    /// `HistoricalTick` carries the history replay (see [`history_replay`]).
    const RESPONSE_MESSAGE_IDS: &[IncomingMessages] = &[IncomingMessages::TickByTick, IncomingMessages::HistoricalTick];

    fn decode(_context: &DecoderContext, message: &ResponseMessage) -> Result<Self, Error> {
        match message.message_type() {
            IncomingMessages::TickByTick => common::decoders::decode_mid_point_tick(message),
            _ => Err(Error::unexpected_response(message)),
        }
    }

    fn decode_batch(_context: &DecoderContext, message: &ResponseMessage) -> Option<Result<Vec<Self>, Error>> {
        history_replay(message)
    }

    fn cancel_message(_server_version: i32, request_id: Option<i32>, _context: Option<&DecoderContext>) -> Result<Option<Vec<u8>>, Error> {
        let request_id = error_helpers::require_request_id_for(request_id, "encode cancel mid point ticks")?;
        common::encoders::encode_cancel_tick_by_tick(request_id).map(Some)
    }

    /// Live: after 200, 10089 or 10189 TWS answers the cancel with 300 (no such request).
    fn rejection_ends_request(notice: &Notice, _context: &DecoderContext) -> bool {
        matches!(
            notice.code,
            NO_SECURITY_DEFINITION_CODE | MARKET_DATA_SUBSCRIPTION_REQUIRED_CODE | TICK_BY_TICK_FAILED_CODE
        )
    }
}

/// Represents a real-time bar with OHLCV data
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Bar {
    /// The timestamp of the bar in market timezone
    pub date: OffsetDateTime,
    /// Opening price during the bar period
    pub open: f64,
    /// Highest price during the bar period
    pub high: f64,
    /// Lowest price during the bar period
    pub low: f64,
    /// Closing price of the bar period
    pub close: f64,
    /// Total volume traded during the bar period.
    ///
    /// `None` when TWS omits volume or sends the sentinel `-1`, as observed for MIDPOINT,
    /// BID, and ASK. BTC AGGTRADES bars can carry volume. A quiet TRADES bar reports
    /// `Some(0.0)`.
    pub volume: Option<f64>,
    /// Volume weighted average price. `None` when [`volume`](Self::volume) is.
    pub wap: Option<f64>,
    /// Number of trades during the bar period. `None` when TWS sends none or `-1`, which it
    /// does on a MIDPOINT, BID or ASK bar; a quiet TRADES bar reports `Some(0)`.
    pub count: Option<i32>,
}

impl Default for Bar {
    /// A zero-price bar with no volume, WAP or count, timestamped at the Unix epoch.
    fn default() -> Self {
        Self {
            date: OffsetDateTime::UNIX_EPOCH,
            open: 0.0,
            high: 0.0,
            low: 0.0,
            close: 0.0,
            volume: None,
            wap: None,
            count: None,
        }
    }
}

/// The 420 texts verified live to end a realtime bars request at TWS
/// (`docs/wire-facts/protocol.md#cancel-after-a-request-bound-terminal-error`).
const REALTIME_QUERY_ENDED_TEXTS: &[&str] = &["No market data permissions", "No historical market data"];

impl StreamDecoder<Bar> for Bar {
    const RESPONSE_MESSAGE_IDS: &[IncomingMessages] = &[IncomingMessages::RealTimeBars];

    fn decode(_context: &DecoderContext, message: &ResponseMessage) -> Result<Self, Error> {
        match message.message_type() {
            IncomingMessages::RealTimeBars => common::decoders::decode_realtime_bar(message),
            _ => Err(Error::unexpected_response(message)),
        }
    }

    fn cancel_message(_server_version: i32, request_id: Option<i32>, _context: Option<&DecoderContext>) -> Result<Option<Vec<u8>>, Error> {
        let request_id = error_helpers::require_request_id_for(request_id, "encode cancel realtime bars")?;
        common::encoders::encode_cancel_realtime_bars(request_id).map(Some)
    }

    /// Live: after 200, 354, 10089 or a probed 420 TWS answers the cancel with 300 (no such request).
    /// 420 is a family of "Invalid Real-time Query:" texts; only the probed ones skip the
    /// cancel, and any other 420 keeps it.
    fn rejection_ends_request(notice: &Notice, _context: &DecoderContext) -> bool {
        match notice.code {
            NO_SECURITY_DEFINITION_CODE | MARKET_DATA_NOT_SUBSCRIBED_CODE | MARKET_DATA_SUBSCRIPTION_REQUIRED_CODE => true,
            REALTIME_QUERY_INVALID_CODE => REALTIME_QUERY_ENDED_TEXTS.iter().any(|text| notice.message.contains(text)),
            _ => false,
        }
    }
}

impl StreamDecoder<TickLast> for TickLast {
    /// `HistoricalTickLast` carries the history replay (see [`history_replay`]).
    const RESPONSE_MESSAGE_IDS: &[IncomingMessages] = &[IncomingMessages::TickByTick, IncomingMessages::HistoricalTickLast];

    fn decode(_context: &DecoderContext, message: &ResponseMessage) -> Result<Self, Error> {
        match message.message_type() {
            IncomingMessages::TickByTick => common::decoders::decode_trade_tick(message),
            _ => Err(Error::unexpected_response(message)),
        }
    }

    fn decode_batch(_context: &DecoderContext, message: &ResponseMessage) -> Option<Result<Vec<Self>, Error>> {
        history_replay(message)
    }

    fn cancel_message(_server_version: i32, request_id: Option<i32>, _context: Option<&DecoderContext>) -> Result<Option<Vec<u8>>, Error> {
        let request_id = error_helpers::require_request_id_for(request_id, "encode cancel trade ticks")?;
        common::encoders::encode_cancel_tick_by_tick(request_id).map(Some)
    }

    /// Live: after 200, 10089 or 10189 TWS answers the cancel with 300 (no such request).
    fn rejection_ends_request(notice: &Notice, _context: &DecoderContext) -> bool {
        matches!(
            notice.code,
            NO_SECURITY_DEFINITION_CODE | MARKET_DATA_SUBSCRIPTION_REQUIRED_CODE | TICK_BY_TICK_FAILED_CODE
        )
    }
}

/// Specifies the type of data to show for real-time bars.
///
/// Serde and utoipa use the wire string (`"MIDPOINT"`). `FromStr` matches it exactly and fails
/// with [`ValidationError::InvalidField`](crate::builder::ValidationError::InvalidField); the historical
/// [`WhatToShow`](crate::market_data::historical::WhatToShow) ignores case.
#[derive(Clone, Debug, Copy, PartialEq, Eq)]
pub enum WhatToShow {
    /// Trade data.
    Trades,
    /// Midpoint between bid and ask.
    MidPoint,
    /// Bid prices.
    Bid,
    /// Ask prices.
    Ask,
    /// Aggregated trade data (wire value `AGGTRADES`).
    ///
    /// For crypto. TWS also accepts [`Trades`](Self::Trades) for crypto on
    /// `reqRealTimeBars` and sends the same bars (see [`trades_for`](Self::trades_for)).
    /// Forex pairs and `XAUUSD` drew error 420 "No historical market data for … AggLast 0":
    /// they have no trade series. Other types were not probed with real-time permission.
    AggTrades,
}

impl WhatToShow {
    /// The `whatToShow` that requests trade-price bars for `security_type`, or `None` where TWS
    /// has no trade data for it or the security type is not recognized.
    ///
    /// - Crypto: [`AggTrades`](Self::AggTrades). TWS sends the same bars for `TRADES`; this
    ///   returns `AGGTRADES` by convention, to match the historical
    ///   [`trades_for`](crate::market_data::historical::WhatToShow::trades_for).
    /// - Forex pairs and commodities (`XAUUSD`): `None`. TWS answers `TRADES` with error 420
    ///   "No historical market data for … Last 0", a missing trade series rather than a missing
    ///   permission: `MIDPOINT` bars stream for the same contracts. Request
    ///   [`MidPoint`](Self::MidPoint), [`Bid`](Self::Bid) or [`Ask`](Self::Ask) instead.
    /// - CFDs: `None`, following the historical rule; not live-checked for realtime bars (the
    ///   paper account lacks CFD real-time permission).
    /// - News and [`SecurityType::Unknown`]: `None`.
    /// - Every other security type: [`Trades`](Self::Trades); not live-checked for realtime bars
    ///   with real-time permission.
    ///
    /// Live-checked for crypto, forex and `XAUUSD`
    /// (`docs/wire-facts/market-data.md#trade-price-whattoshow-by-security-type`).
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::SecurityType;
    /// use ibapi::market_data::realtime::WhatToShow;
    ///
    /// assert_eq!(WhatToShow::trades_for(&SecurityType::Crypto), Some(WhatToShow::AggTrades));
    /// assert_eq!(WhatToShow::trades_for(&SecurityType::Future), Some(WhatToShow::Trades));
    /// assert_eq!(WhatToShow::trades_for(&SecurityType::ForexPair), None);
    /// ```
    pub fn trades_for(security_type: &SecurityType) -> Option<Self> {
        trade_series(security_type).map(|series| match series {
            TradeSeries::Aggregated => Self::AggTrades,
            TradeSeries::Trades => Self::Trades,
        })
    }

    fn as_str(&self) -> &'static str {
        match self {
            Self::Trades => "TRADES",
            Self::MidPoint => "MIDPOINT",
            Self::Bid => "BID",
            Self::Ask => "ASK",
            Self::AggTrades => "AGGTRADES",
        }
    }

    fn from_wire(s: &str) -> Option<Self> {
        match s {
            "TRADES" => Some(Self::Trades),
            "MIDPOINT" => Some(Self::MidPoint),
            "BID" => Some(Self::Bid),
            "ASK" => Some(Self::Ask),
            "AGGTRADES" => Some(Self::AggTrades),
            _ => None,
        }
    }
}

impl_wire_enum!(WhatToShow as "RealtimeWhatToShow", caller_input {
    Trades,
    MidPoint,
    Bid,
    Ask,
    AggTrades
});

/// Market depth data types.
///
/// Apply `MarketDepth` / `MarketDepthL2` rows to the book you hold; on
/// [`Reset`](Self::Reset), drop every row first. The stream stays open
/// through a reset. Code 316 ("Market depth data has been HALTED") is
/// terminal: the stream ends with `Err`, and the caller re-subscribes.
/// [`Reroute`](Self::Reroute) names the underlying contract to request in
/// place of the CFD; it is the last item, and the stream ends after it.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum MarketDepths {
    /// Depth update with no market maker or exchange per row (TWS `updateMktDepth`). Live
    /// probes of EUR.USD and ES depth received only this form; rows that name the market maker,
    /// or the exchange for SMART depth, arrive as [`MarketDepthL2`](Self::MarketDepthL2).
    MarketDepth(MarketDepth),
    /// Level-2 (per exchange/MPID) depth update.
    MarketDepthL2(MarketDepthL2),
    /// TWS discarded the book on its side (code 317, "Market depth data has
    /// been RESET"): empty every row held, then rebuild from the updates that
    /// follow. Delivered as data so it survives `filter_data` / `iter_data`.
    Reset,
    /// Request depth for the CFD's underlying contract instead. The last
    /// item: the stream ends after it.
    Reroute(Reroute),
}

/// TWS's answer to a market data or depth request for a CFD: the underlying
/// contract's `contract_id` and `exchange`, to request in place of the CFD.
/// Delivered as [`TickTypes::Reroute`] and [`MarketDepths::Reroute`], the
/// last item of either subscription: TWS has ended the CFD request, so the
/// stream ends after it and writes no cancel. Stock CFDs are rerouted to the
/// stock; index CFDs are not (live 2026-11-10).
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Reroute {
    /// Contract id of the underlying.
    pub contract_id: i32,
    /// Exchange to request the underlying on.
    pub exchange: String,
}

/// How a [`MarketDepth`] / [`MarketDepthL2`] row changes the book.
///
/// On EUR.USD depth from IDEALPRO, treat `position` as a fixed slot: `Insert` and `Update` set
/// the row at `position`, and `Delete` clears it. TWS inserted rows only past the end of a side,
/// re-priced rows in place with `Update`, and deleted the last row; a longer downstream
/// recording showed a few deletes of a lower row, where a model that shifts rows went unsorted.
/// Other instruments and SMART depth were not probed (live: 2026-11-25, server 223;
/// `docs/wire-facts/market-data.md#eurusd-depth-rows-are-fixed-positions`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DepthOperation {
    /// Insert a new row at `position`. Wire code `0`. Also the value when TWS omits the field.
    #[default]
    Insert,
    /// Update the row at `position`. Wire code `1`.
    Update,
    /// Delete the row at `position`. On EUR.USD depth TWS sent price and size 0. Wire code `2`.
    Delete,
    /// Operation code not modeled by this version of the API.
    Unknown(i32),
}

impl_wire_code!(DepthOperation {
    Insert = 0,
    Update = 1,
    Delete = 2,
});

/// Which side of the book a [`MarketDepth`] / [`MarketDepthL2`] row belongs to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DepthSide {
    /// Ask side. Wire code `0`. Also the value when TWS omits the field.
    #[default]
    Ask,
    /// Bid side. Wire code `1`.
    Bid,
    /// Side code not modeled by this version of the API.
    Unknown(i32),
}

impl_wire_code!(DepthSide {
    Ask = 0,
    Bid = 1,
});

/// Returns the order book.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq)]
pub struct MarketDepth {
    /// The order book's row being updated
    pub position: i32,
    /// How to refresh the row.
    pub operation: DepthOperation,
    /// Which side of the book the row is on.
    pub side: DepthSide,
    /// The order's price.
    pub price: f64,
    /// The order's size.
    pub size: f64,
}

/// Returns the order book.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq)]
pub struct MarketDepthL2 {
    /// The order book's row being updated
    pub position: i32,
    /// The exchange holding the order if `is_smart_depth` is `true`, otherwise the MPID of the market maker
    pub market_maker: String,
    /// How to refresh the row.
    pub operation: DepthOperation,
    /// Which side of the book the row is on.
    pub side: DepthSide,
    /// The order's price.
    pub price: f64,
    /// The order's size.
    pub size: f64,
    /// Flag indicating if this is smart depth response (aggregate data from multiple exchanges)
    pub is_smart_depth: bool,
}

impl StreamDecoder<MarketDepths> for MarketDepths {
    const RESPONSE_MESSAGE_IDS: &[IncomingMessages] = &[
        IncomingMessages::MarketDepth,
        IncomingMessages::MarketDepthL2,
        IncomingMessages::RerouteMktDepthReq,
    ];

    fn decode(_context: &DecoderContext, message: &ResponseMessage) -> Result<Self, Error> {
        match message.message_type() {
            IncomingMessages::MarketDepth => Ok(MarketDepths::MarketDepth(common::decoders::decode_market_depth(message)?)),
            IncomingMessages::MarketDepthL2 => Ok(MarketDepths::MarketDepthL2(common::decoders::decode_market_depth_l2(message)?)),
            IncomingMessages::RerouteMktDepthReq => Ok(MarketDepths::Reroute(common::decoders::decode_reroute_market_depth(message)?)),
            _ => Err(Error::unexpected_response(message)),
        }
    }

    fn data_from_notice(notice: &Notice) -> Option<Self> {
        (notice.code == MARKET_DEPTH_RESET_CODE).then_some(MarketDepths::Reset)
    }

    fn cancel_message(_server_version: i32, request_id: Option<i32>, context: Option<&DecoderContext>) -> Result<Option<Vec<u8>>, Error> {
        let request_id = error_helpers::require_request_id_for(request_id, "encode cancel market depth")?;
        common::encoders::encode_cancel_market_depth(request_id, context.map(|c| c.is_smart_depth).unwrap_or(false)).map(Some)
    }

    /// Live: after 200, 354 or 10089 TWS answers the cancel with 310 (no such request).
    fn rejection_ends_request(notice: &Notice, _context: &DecoderContext) -> bool {
        matches!(
            notice.code,
            NO_SECURITY_DEFINITION_CODE | MARKET_DATA_NOT_SUBSCRIBED_CODE | MARKET_DATA_SUBSCRIPTION_REQUIRED_CODE
        )
    }

    /// Live: a rerouted depth request holds no depth slot (309 never fires).
    fn ends_request(&self) -> bool {
        matches!(self, MarketDepths::Reroute(_))
    }
}

/// Stores depth market data description.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct DepthMarketDataDescription {
    /// The exchange name
    pub exchange: String,
    /// The security type; `None` when TWS sends none.
    pub security_type: Option<SecurityType>,
    /// The listing exchange name
    pub listing_exchange: String,
    /// The service data type
    pub service_data_type: String,
    /// The aggregated group; `None` when TWS sends none.
    pub aggregated_group: Option<i32>,
}

/// Various types of market data ticks.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum TickTypes {
    /// Price update tick.
    Price(TickPrice),
    /// Size update tick.
    Size(TickSize),
    /// Textual market data message.
    String(TickString),
    /// Generic numeric tick (e.g., index values).
    Generic(TickGeneric),
    /// Option computation tick.
    OptionComputation(OptionComputation),
    /// Snapshot request completed for this ticker.
    SnapshotEnd,
    /// The market data request's parameters (`tickReqParams`).
    RequestParameters(TickRequestParameters),
    /// Combined price and size tick.
    PriceSize(TickPriceSize),
    /// Active market data type for this subscription (real-time / frozen / delayed / delayed-frozen).
    MarketDataType(crate::market_data::MarketDataType),
    /// Request market data for the CFD's underlying contract instead. The
    /// last item: the stream ends after it.
    Reroute(Reroute),
}

impl StreamDecoder<TickTypes> for TickTypes {
    const RESPONSE_MESSAGE_IDS: &[IncomingMessages] = &[
        IncomingMessages::TickPrice,
        IncomingMessages::TickSize,
        IncomingMessages::TickString,
        IncomingMessages::TickGeneric,
        IncomingMessages::TickOptionComputation,
        IncomingMessages::TickSnapshotEnd,
        IncomingMessages::TickReqParams,
        IncomingMessages::MarketDataType,
        IncomingMessages::RerouteMktDataReq,
    ];

    fn decode(_context: &DecoderContext, message: &ResponseMessage) -> Result<Self, Error> {
        match message.message_type() {
            IncomingMessages::TickPrice => common::decoders::decode_tick_price(message),
            IncomingMessages::TickSize => common::decoders::decode_tick_size(message).map(TickTypes::Size),
            IncomingMessages::TickString => common::decoders::decode_tick_string(message).map(TickTypes::String),
            IncomingMessages::TickGeneric => common::decoders::decode_tick_generic(message).map(TickTypes::Generic),
            IncomingMessages::TickOptionComputation => common::decoders::decode_tick_option_computation(message).map(TickTypes::OptionComputation),
            IncomingMessages::TickReqParams => common::decoders::decode_tick_request_parameters(message).map(TickTypes::RequestParameters),
            IncomingMessages::MarketDataType => common::decoders::decode_market_data_type(message).map(TickTypes::MarketDataType),
            IncomingMessages::RerouteMktDataReq => common::decoders::decode_reroute_market_data(message).map(TickTypes::Reroute),
            IncomingMessages::TickSnapshotEnd => Ok(TickTypes::SnapshotEnd),
            _ => Err(Error::unexpected_response(message)),
        }
    }

    fn cancel_message(_server_version: i32, request_id: Option<i32>, _context: Option<&DecoderContext>) -> Result<Option<Vec<u8>>, Error> {
        let request_id = error_helpers::require_request_id_for(request_id, "encode cancel market data")?;
        common::encoders::encode_cancel_market_data(request_id).map(Some)
    }

    /// Live: after 200, 354, 10089 or 10168 TWS answers the cancel with 300 (no such request).
    fn rejection_ends_request(notice: &Notice, _context: &DecoderContext) -> bool {
        matches!(
            notice.code,
            NO_SECURITY_DEFINITION_CODE
                | MARKET_DATA_NOT_SUBSCRIBED_CODE
                | MARKET_DATA_SUBSCRIPTION_REQUIRED_CODE
                | MARKET_DATA_DELAYED_NOT_ENABLED_CODE
        )
    }

    /// Live: after 10197, from an internet outage or a competing live session,
    /// TWS resumed the ticks on the same request once its farms were back or
    /// the live session logged out. A snapshot still ends on
    /// it: none was probed, and one that read on would wait for a
    /// `SnapshotEnd` TWS may never send.
    fn error_continues_request(notice: &Notice, context: &DecoderContext) -> bool {
        notice.code == COMPETING_LIVE_SESSION_CODE && !context.is_snapshot
    }

    fn is_snapshot_end(&self, _context: &DecoderContext) -> bool {
        matches!(self, TickTypes::SnapshotEnd)
    }

    /// Live: after a reroute TWS answers the cancel with 300 (no such request).
    fn ends_request(&self) -> bool {
        matches!(self, TickTypes::Reroute(_))
    }
}

/// Price tick data.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct TickPrice {
    /// Type of price tick (bid, ask, last, etc.).
    pub tick_type: TickType,
    /// The price value.
    pub price: f64,
    /// Additional attributes for the price tick.
    pub attributes: TickAttribute,
}

/// Attributes associated with price ticks.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct TickAttribute {
    /// Indicates if the order can be automatically executed.
    pub can_auto_execute: bool,
    /// Indicates if the price is past the limit.
    pub past_limit: bool,
    /// Indicates if this is a pre-market opening price.
    pub pre_open: bool,
}

/// Size tick data.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct TickSize {
    /// Type of size tick (bid size, ask size, etc.).
    pub tick_type: TickType,
    /// The size value.
    pub size: f64,
}

/// Combined price and size tick data.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct TickPriceSize {
    /// Type of price tick.
    pub price_tick_type: TickType,
    /// The price value.
    pub price: f64,
    /// Price tick attributes.
    pub attributes: TickAttribute,
    /// Type of size tick.
    pub size_tick_type: TickType,
    /// The size value.
    pub size: f64,
}

/// String-based tick data.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct TickString {
    /// Type of string tick.
    pub tick_type: TickType,
    /// The string value.
    pub value: String,
}

/// Generic tick data.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct TickGeneric {
    /// Type of generic tick.
    pub tick_type: TickType,
    /// The numeric value.
    pub value: f64,
}

/// Parameters related to tick data requests.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct TickRequestParameters {
    /// Minimum tick increment.
    pub min_tick: f64,
    /// Best Bid/Offer exchange.
    pub bbo_exchange: String,
    /// Snapshot permissions code.
    pub snapshot_permissions: i32,
    /// Last price precision, IBKR's `lastPricePrecision`: a step such as `0.000001`, not a digit
    /// count.
    ///
    /// A live check found it only on a stock (AAPL, `0.000001`), and `None` for EUR.USD and ES.
    /// What the step governs is undocumented
    /// (`docs/wire-facts/market-data.md#tickreqparams-precision-fields`).
    pub last_price_precision: Option<f64>,
    /// Last size precision, IBKR's `lastSizePrecision`: a step such as `0.000001`, not a digit
    /// count. Seen with [`last_price_precision`](Self::last_price_precision); see there.
    pub last_size_precision: Option<f64>,
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
