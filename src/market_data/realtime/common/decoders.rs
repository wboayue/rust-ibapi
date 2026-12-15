use crate::contracts::OptionComputation;
use crate::messages::ResponseMessage;
use crate::proto::decoders::{optional_f64, parse_decimal_or_zero, parse_optional, parse_optional_decimal, required, ts};
use crate::Error;

use crate::market_data::common::decoders::{decode_bar_trade_fields, decode_tick_bid_ask, decode_tick_last, decode_tick_midpoint, BarTradeFields};
use crate::market_data::realtime::{
    Bar, DepthMarketDataDescription, MarketDepth, MarketDepthL2, Reroute, TickAttribute, TickBidAsk, TickGeneric, TickLast, TickMidpoint, TickPrice,
    TickPriceSize, TickRequestParameters, TickSize, TickString, TickType, TickTypes,
};
use crate::market_data::MarketDataType;

pub(crate) fn decode_realtime_bar(message: &ResponseMessage) -> Result<Bar, Error> {
    decode_realtime_bar_proto(message.proto()?)
}

pub(crate) fn decode_trade_tick(message: &ResponseMessage) -> Result<TickLast, Error> {
    decode_trade_tick_proto(message.proto()?)
}

pub(crate) fn decode_bid_ask_tick(message: &ResponseMessage) -> Result<TickBidAsk, Error> {
    decode_bid_ask_tick_proto(message.proto()?)
}

pub(crate) fn decode_mid_point_tick(message: &ResponseMessage) -> Result<TickMidpoint, Error> {
    decode_mid_point_tick_proto(message.proto()?)
}

pub(crate) fn decode_market_depth(message: &ResponseMessage) -> Result<MarketDepth, Error> {
    decode_market_depth_proto(message.proto()?)
}

pub(crate) fn decode_market_depth_l2(message: &ResponseMessage) -> Result<MarketDepthL2, Error> {
    decode_market_depth_l2_proto(message.proto()?)
}

pub(crate) fn decode_tick_price(message: &ResponseMessage) -> Result<TickTypes, Error> {
    decode_tick_price_proto(message.proto()?)
}

pub(crate) fn decode_tick_size(message: &ResponseMessage) -> Result<TickSize, Error> {
    decode_tick_size_proto(message.proto()?)
}

pub(crate) fn decode_tick_string(message: &ResponseMessage) -> Result<TickString, Error> {
    decode_tick_string_proto(message.proto()?)
}

pub(crate) fn decode_tick_generic(message: &ResponseMessage) -> Result<TickGeneric, Error> {
    decode_tick_generic_proto(message.proto()?)
}

pub(crate) fn decode_tick_option_computation(message: &ResponseMessage) -> Result<OptionComputation, Error> {
    decode_tick_option_computation_proto(message.proto()?)
}

pub(crate) fn decode_tick_request_parameters(message: &ResponseMessage) -> Result<TickRequestParameters, Error> {
    decode_tick_request_parameters_proto(message.proto()?)
}

pub(crate) fn decode_market_data_type(message: &ResponseMessage) -> Result<MarketDataType, Error> {
    decode_market_data_type_proto(message.proto()?)
}

pub(crate) fn decode_reroute_market_data(message: &ResponseMessage) -> Result<Reroute, Error> {
    decode_reroute_market_data_proto(message.proto()?)
}

pub(crate) fn decode_reroute_market_depth(message: &ResponseMessage) -> Result<Reroute, Error> {
    decode_reroute_market_depth_proto(message.proto()?)
}

// === Protobuf decoders ===

pub(crate) fn decode_realtime_bar_proto(msg: crate::proto::RealTimeBarTick) -> Result<Bar, Error> {
    let BarTradeFields { volume, wap, count } = decode_bar_trade_fields(msg.volume.as_deref(), msg.wap.as_deref(), msg.count)?;
    Ok(Bar {
        date: ts(msg.time.unwrap_or_default()),
        open: msg.open.unwrap_or_default(),
        high: msg.high.unwrap_or_default(),
        low: msg.low.unwrap_or_default(),
        close: msg.close.unwrap_or_default(),
        volume,
        wap,
        count,
    })
}

pub(crate) fn decode_trade_tick_proto(msg: crate::proto::TickByTickData) -> Result<TickLast, Error> {
    let tick_type = msg.tick_type.unwrap_or_default();
    if !(tick_type == 1 || tick_type == 2) {
        return Err(Error::invalid_value(tick_type.to_string(), "unexpected tick type").in_field("tick_type"));
    }
    let Some(crate::proto::tick_by_tick_data::Tick::HistoricalTickLast(t)) = msg.tick else {
        return Err(Error::invalid_field("tick", "missing HistoricalTickLast in TickByTickData"));
    };
    let time = ts(t.time.unwrap_or_default());
    decode_tick_last(t, time)
}

pub(crate) fn decode_bid_ask_tick_proto(msg: crate::proto::TickByTickData) -> Result<TickBidAsk, Error> {
    let tick_type = msg.tick_type.unwrap_or_default();
    if tick_type != 3 {
        return Err(Error::invalid_value(tick_type.to_string(), "unexpected tick type").in_field("tick_type"));
    }
    let Some(crate::proto::tick_by_tick_data::Tick::HistoricalTickBidAsk(t)) = msg.tick else {
        return Err(Error::invalid_field("tick", "missing HistoricalTickBidAsk in TickByTickData"));
    };
    let time = ts(t.time.unwrap_or_default());
    decode_tick_bid_ask(t, time)
}

pub(crate) fn decode_mid_point_tick_proto(msg: crate::proto::TickByTickData) -> Result<TickMidpoint, Error> {
    let tick_type = msg.tick_type.unwrap_or_default();
    if tick_type != 4 {
        return Err(Error::invalid_value(tick_type.to_string(), "unexpected tick type").in_field("tick_type"));
    }
    let Some(crate::proto::tick_by_tick_data::Tick::HistoricalTickMidPoint(t)) = msg.tick else {
        return Err(Error::invalid_field("tick", "missing HistoricalTickMidPoint in TickByTickData"));
    };
    let time = ts(t.time.unwrap_or_default());
    Ok(decode_tick_midpoint(t, time))
}

pub(crate) fn decode_market_depth_exchanges_proto(p: crate::proto::MarketDepthExchanges) -> Result<Vec<DepthMarketDataDescription>, Error> {
    p.depth_market_data_descriptions
        .into_iter()
        .map(|d| {
            Ok(DepthMarketDataDescription {
                exchange: d.exchange.unwrap_or_default(),
                security_type: parse_optional(d.sec_type.as_deref(), "sec_type")?,
                listing_exchange: d.listing_exch.unwrap_or_default(),
                service_data_type: d.service_data_type.unwrap_or_default(),
                aggregated_group: d.agg_group,
            })
        })
        .collect()
}

pub(crate) fn decode_market_data_type_proto(msg: crate::proto::MarketDataType) -> Result<MarketDataType, Error> {
    Ok(MarketDataType::from(msg.market_data_type.unwrap_or_default()))
}

pub(crate) fn decode_reroute_market_data_proto(msg: crate::proto::RerouteMarketDataRequest) -> Result<Reroute, Error> {
    Ok(Reroute {
        contract_id: msg.con_id.unwrap_or_default(),
        exchange: msg.exchange.unwrap_or_default(),
    })
}

pub(crate) fn decode_reroute_market_depth_proto(msg: crate::proto::RerouteMarketDepthRequest) -> Result<Reroute, Error> {
    Ok(Reroute {
        contract_id: msg.con_id.unwrap_or_default(),
        exchange: msg.exchange.unwrap_or_default(),
    })
}

pub(crate) fn decode_tick_request_parameters_proto(msg: crate::proto::TickReqParams) -> Result<TickRequestParameters, Error> {
    Ok(TickRequestParameters {
        // min_tick is StringToDoubleMax upstream, not StringToDecimal; the extra
        // integer sentinels are unreachable here (no price tick is 2147483647).
        min_tick: parse_decimal_or_zero(msg.min_tick.as_deref())?,
        bbo_exchange: msg.bbo_exchange.unwrap_or_default(),
        snapshot_permissions: msg.snapshot_permissions.unwrap_or_default(),
        last_price_precision: parse_optional_decimal(msg.last_price_precision.as_deref())?,
        last_size_precision: parse_optional_decimal(msg.last_size_precision.as_deref())?,
    })
}

pub(crate) fn decode_tick_price_proto(msg: crate::proto::TickPrice) -> Result<TickTypes, Error> {
    let tick_type = TickType::from(msg.tick_type.unwrap_or_default());
    let price = msg.price.unwrap_or_default();
    let size = parse_optional_decimal(msg.size.as_deref())?;
    let attr_mask = msg.attr_mask.unwrap_or_default();

    let attributes = TickAttribute {
        can_auto_execute: attr_mask & 0x1 != 0,
        past_limit: attr_mask & 0x2 != 0,
        pre_open: attr_mask & 0x4 != 0,
    };

    // The size tick a price tick carries, if it has one.
    let size_tick_type = match tick_type {
        TickType::Bid => Some(TickType::BidSize),
        TickType::Ask => Some(TickType::AskSize),
        TickType::Last => Some(TickType::LastSize),
        TickType::DelayedBid => Some(TickType::DelayedBidSize),
        TickType::DelayedAsk => Some(TickType::DelayedAskSize),
        TickType::DelayedLast => Some(TickType::DelayedLastSize),
        _ => None,
    };

    match (size_tick_type, size) {
        (None, _) | (_, None) => Ok(TickTypes::Price(TickPrice {
            tick_type,
            price,
            attributes,
        })),
        (Some(size_tick_type), Some(size)) => Ok(TickTypes::PriceSize(TickPriceSize {
            price_tick_type: tick_type,
            price,
            attributes,
            size_tick_type,
            size,
        })),
    }
}

pub(crate) fn decode_tick_size_proto(msg: crate::proto::TickSize) -> Result<TickSize, Error> {
    Ok(TickSize {
        tick_type: TickType::from(msg.tick_type.unwrap_or_default()),
        size: parse_decimal_or_zero(msg.size.as_deref())?,
    })
}

pub(crate) fn decode_tick_string_proto(msg: crate::proto::TickString) -> Result<TickString, Error> {
    Ok(TickString {
        tick_type: TickType::from(msg.tick_type.unwrap_or_default()),
        value: msg.value.unwrap_or_default(),
    })
}

pub(crate) fn decode_tick_generic_proto(msg: crate::proto::TickGeneric) -> Result<TickGeneric, Error> {
    Ok(TickGeneric {
        tick_type: TickType::from(msg.tick_type.unwrap_or_default()),
        value: msg.value.unwrap_or_default(),
    })
}

pub(crate) fn decode_tick_option_computation_proto(msg: crate::proto::TickOptionComputation) -> Result<OptionComputation, Error> {
    Ok(OptionComputation {
        tick_type: TickType::from(msg.tick_type.unwrap_or_default()),
        tick_attribute: msg.tick_attrib,
        implied_volatility: computed(msg.implied_vol, NOT_COMPUTED),
        delta: computed(msg.delta, NOT_COMPUTED_GREEK),
        option_price: computed(msg.opt_price, NOT_COMPUTED),
        present_value_dividend: computed(msg.pv_dividend, NOT_COMPUTED),
        gamma: computed(msg.gamma, NOT_COMPUTED_GREEK),
        vega: computed(msg.vega, NOT_COMPUTED_GREEK),
        theta: computed(msg.theta, NOT_COMPUTED_GREEK),
        underlying_price: computed(msg.und_price, NOT_COMPUTED),
    })
}

/// TWS's "not yet computed" sentinel for implied volatility and the prices.
const NOT_COMPUTED: f64 = -1.0;
/// TWS's "not yet computed" sentinel for delta, gamma, vega and theta.
const NOT_COMPUTED_GREEK: f64 = -2.0;

/// An option-computation value, or `None` if TWS has not computed it yet. TWS
/// says so with a sentinel ([`NOT_COMPUTED`], [`NOT_COMPUTED_GREEK`]) rather
/// than by leaving the field out.
fn computed(val: Option<f64>, not_computed: f64) -> Option<f64> {
    optional_f64(val).filter(|&v| v != not_computed)
}

pub(crate) fn decode_market_depth_proto(msg: crate::proto::MarketDepth) -> Result<MarketDepth, Error> {
    let data = required(msg.market_depth_data, "market_depth_data", "MarketDepth")?;

    Ok(MarketDepth {
        position: data.position.unwrap_or_default(),
        operation: data.operation.unwrap_or_default().into(),
        side: data.side.unwrap_or_default().into(),
        price: data.price.unwrap_or_default(),
        size: parse_decimal_or_zero(data.size.as_deref())?,
    })
}

pub(crate) fn decode_market_depth_l2_proto(msg: crate::proto::MarketDepthL2) -> Result<MarketDepthL2, Error> {
    let data = required(msg.market_depth_data, "market_depth_data", "MarketDepthL2")?;

    Ok(MarketDepthL2 {
        position: data.position.unwrap_or_default(),
        market_maker: data.market_maker.unwrap_or_default(),
        operation: data.operation.unwrap_or_default().into(),
        side: data.side.unwrap_or_default().into(),
        price: data.price.unwrap_or_default(),
        size: parse_decimal_or_zero(data.size.as_deref())?,
        is_smart_depth: data.is_smart_depth.unwrap_or_default(),
    })
}

#[cfg(test)]
#[path = "decoders_tests.rs"]
mod tests;
