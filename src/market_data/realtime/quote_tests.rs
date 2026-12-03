use super::*;
use crate::market_data::realtime::{TickGeneric, TickPrice, TickPriceSize, TickRequestParameters, TickSize, TickString};

fn price_size(price_tick_type: TickType, price: f64, size: f64) -> TickTypes {
    let size_tick_type = match price_tick_type {
        TickType::Bid => TickType::BidSize,
        TickType::Ask => TickType::AskSize,
        TickType::DelayedBid => TickType::DelayedBidSize,
        TickType::DelayedAsk => TickType::DelayedAskSize,
        TickType::Last => TickType::LastSize,
        TickType::DelayedLast => TickType::DelayedLastSize,
        other => panic!("no size tick for {other:?}"),
    };
    TickTypes::PriceSize(TickPriceSize {
        price_tick_type,
        price,
        size_tick_type,
        size,
        ..Default::default()
    })
}

fn price(tick_type: TickType, price: f64) -> TickTypes {
    TickTypes::Price(TickPrice {
        tick_type,
        price,
        ..Default::default()
    })
}

fn size(tick_type: TickType, size: f64) -> TickTypes {
    TickTypes::Size(TickSize { tick_type, size })
}

fn greeks(tick_type: TickType, delta: f64) -> OptionComputation {
    OptionComputation {
        tick_type,
        delta: Some(delta),
        ..Default::default()
    }
}

type Field<T> = fn(&Quote) -> Option<T>;

/// (real-time tick, delayed tick, field it fills)
const PRICE_FIELDS: &[(TickType, TickType, Field<f64>)] = &[
    (TickType::Bid, TickType::DelayedBid, |q| q.bid),
    (TickType::Ask, TickType::DelayedAsk, |q| q.ask),
    (TickType::Last, TickType::DelayedLast, |q| q.last),
    (TickType::Open, TickType::DelayedOpen, |q| q.open),
    (TickType::High, TickType::DelayedHigh, |q| q.high),
    (TickType::Low, TickType::DelayedLow, |q| q.low),
    (TickType::Close, TickType::DelayedClose, |q| q.close),
];

const SIZE_FIELDS: &[(TickType, TickType, Field<f64>)] = &[
    (TickType::BidSize, TickType::DelayedBidSize, |q| q.bid_size),
    (TickType::AskSize, TickType::DelayedAskSize, |q| q.ask_size),
    (TickType::LastSize, TickType::DelayedLastSize, |q| q.last_size),
    (TickType::Volume, TickType::DelayedVolume, |q| q.volume),
];

const GREEKS_FIELDS: &[(TickType, TickType, Field<OptionComputation>)] = &[
    (TickType::BidOption, TickType::DelayedBidOption, |q| q.bid_greeks.clone()),
    (TickType::AskOption, TickType::DelayedAskOption, |q| q.ask_greeks.clone()),
    (TickType::LastOption, TickType::DelayedLastOption, |q| q.last_greeks.clone()),
    (TickType::ModelOption, TickType::DelayedModelOption, |q| q.model_greeks.clone()),
];

#[test]
fn price_ticks_fill_their_field() {
    for &(realtime, delayed, field) in PRICE_FIELDS {
        for tick_type in [realtime, delayed] {
            let quote = Quote::from_ticks(&[price(tick_type, 1.5)]);
            assert_eq!(field(&quote), Some(1.5), "{tick_type:?}");
        }
    }
}

#[test]
fn size_ticks_fill_their_field() {
    for &(realtime, delayed, field) in SIZE_FIELDS {
        for tick_type in [realtime, delayed] {
            let quote = Quote::from_ticks(&[size(tick_type, 300.0)]);
            assert_eq!(field(&quote), Some(300.0), "{tick_type:?}");
        }
    }
}

#[test]
fn option_computations_route_by_field() {
    for &(realtime, delayed, field) in GREEKS_FIELDS {
        for tick_type in [realtime, delayed] {
            let quote = Quote::from_ticks(&[TickTypes::OptionComputation(greeks(tick_type, 0.4))]);
            assert_eq!(field(&quote), Some(greeks(tick_type, 0.4)), "{tick_type:?}");
        }
    }
}

/// Each tick fills only its own field.
#[test]
fn one_tick_fills_one_field() {
    let quote = Quote::from_ticks(&[price(TickType::Bid, 1.5)]);

    assert_eq!(
        quote,
        Quote {
            bid: Some(1.5),
            bid_attributes: Some(TickAttribute::default()),
            ..Quote::default()
        }
    );
}

#[test]
fn latest_tick_wins() {
    let quote = Quote::from_ticks(&[price(TickType::Bid, 1.0), price(TickType::DelayedBid, 1.5), price(TickType::Bid, 2.0)]);

    assert_eq!(quote.bid, Some(2.0));
}

#[test]
fn price_size_sets_price_and_size() {
    let quote = Quote::from_ticks(&[TickTypes::PriceSize(TickPriceSize {
        price_tick_type: TickType::Ask,
        price: 101.5,
        size_tick_type: TickType::AskSize,
        size: 300.0,
        ..Default::default()
    })]);

    assert_eq!(quote.ask, Some(101.5));
    assert_eq!(quote.ask_size, Some(300.0));
    assert_eq!(quote.bid, None);
    assert_eq!(quote.bid_size, None);
}

#[test]
fn market_data_type_is_recorded() {
    let quote = Quote::from_ticks(&[TickTypes::MarketDataType(MarketDataType::Delayed)]);

    assert_eq!(quote.market_data_type, Some(MarketDataType::Delayed));
}

#[test]
fn unmapped_ticks_are_ignored() {
    let quote = Quote::from_ticks(&[
        price(TickType::MarkPrice, 1.0),
        size(TickType::AvgVolume, 2.0),
        TickTypes::OptionComputation(greeks(TickType::CustOptionComputation, 0.5)),
        TickTypes::String(TickString {
            tick_type: TickType::LastTimestamp,
            value: "1700000000".to_string(),
        }),
        TickTypes::Generic(TickGeneric {
            tick_type: TickType::Shortable,
            value: 3.0,
        }),
        TickTypes::RequestParameters(TickRequestParameters::default()),
        TickTypes::SnapshotEnd,
    ]);

    assert_eq!(quote, Quote::default());
}

#[test]
fn from_ticks_matches_sequential_apply() {
    let ticks = vec![
        TickTypes::MarketDataType(MarketDataType::Realtime),
        price(TickType::Bid, 1.0),
        size(TickType::BidSize, 10.0),
        TickTypes::OptionComputation(greeks(TickType::ModelOption, 0.4)),
    ];

    let mut applied = Quote::default();
    for tick in &ticks {
        applied.apply(tick);
    }

    assert_eq!(Quote::from_ticks(&ticks), applied);
    assert_eq!(Quote::from_ticks(ticks.iter()), applied);
}

/// Live-observed empty sides (`docs/wire-facts/market-data.md#no-quote-sides`) read `None`.
#[test]
fn empty_sides_read_none() {
    let cases = [
        ("option bid, delayed", TickType::DelayedBid, -1.0),
        ("magnifier 100 bid", TickType::DelayedBid, -100.0),
        ("combo bid", TickType::Bid, 0.0),
        ("option ask, delayed", TickType::DelayedAsk, -1.0),
        ("combo ask", TickType::Ask, 0.0),
        ("option last, delayed", TickType::DelayedLast, -1.0),
        ("magnifier 100 last", TickType::Last, -100.0),
    ];
    for (label, tick_type, placeholder) in cases {
        let quote = Quote::from_ticks(&[price_size(tick_type, placeholder, 0.0)]);
        let sides = [(quote.bid, quote.bid_size), (quote.ask, quote.ask_size), (quote.last, quote.last_size)];
        assert_eq!(sides, [(None, None); 3], "{label}");
    }
}

/// A side that loses its quote reads `None`, not the placeholder; the other sides keep what TWS
/// sent.
#[test]
fn no_quote_tick_clears_only_its_side() {
    let quote = Quote::from_ticks(&[
        price_size(TickType::Bid, 5.0, 3.0),
        price_size(TickType::Ask, 5.5, 4.0),
        price_size(TickType::Last, 5.2, 1.0),
        price_size(TickType::Bid, -1.0, 0.0),
    ]);

    assert_eq!((quote.bid, quote.bid_size), (None, None));
    assert_eq!((quote.ask, quote.ask_size), (Some(5.5), Some(4.0)));
    assert_eq!((quote.last, quote.last_size), (Some(5.2), Some(1.0)));
}

/// Only a price of `0` or below with size `0` is a placeholder. A real negative combo quote has a
/// size, and EUR.USD sends real last prices with size `0`.
#[test]
fn real_quotes_are_kept() {
    let cases = [
        ("calendar spread bid", TickType::DelayedBid, -71.0, 1.0),
        ("EUR.USD last", TickType::Last, 1.0906, 0.0),
        ("positive bid, size 0", TickType::Bid, 1.0906, 0.0),
    ];
    for (label, tick_type, price, size) in cases {
        let quote = Quote::from_ticks(&[price_size(tick_type, price, size)]);
        let side = match tick_type {
            TickType::Last => (quote.last, quote.last_size),
            _ => (quote.bid, quote.bid_size),
        };
        assert_eq!(side, (Some(price), Some(size)), "{label}");
    }
}

/// A side that returns after a placeholder reads the new quote.
#[test]
fn side_returns_after_placeholder() {
    let quote = Quote::from_ticks(&[price_size(TickType::Bid, -1.0, 0.0), price_size(TickType::Bid, 5.0, 3.0)]);

    assert_eq!((quote.bid, quote.bid_size), (Some(5.0), Some(3.0)));
}

/// A far out-of-the-money option on delayed-frozen data: an offer and no bid.
#[test]
fn one_sided_quote() {
    let quote = Quote::from_ticks(&[
        price_size(TickType::DelayedBid, -1.0, 0.0),
        price_size(TickType::DelayedAsk, -1.0, 0.0),
        price_size(TickType::DelayedAsk, 0.01, 5.0),
    ]);

    assert_eq!((quote.bid, quote.bid_size), (None, None));
    assert_eq!((quote.ask, quote.ask_size), (Some(0.01), Some(5.0)));
}

fn attributes(pre_open: bool) -> TickAttribute {
    TickAttribute {
        can_auto_execute: true,
        past_limit: false,
        pre_open,
    }
}

fn attributed_price(tick_type: TickType, pre_open: bool) -> TickTypes {
    TickTypes::Price(TickPrice {
        tick_type,
        price: 1.0,
        attributes: attributes(pre_open),
    })
}

/// Bid and ask price ticks, alone or with a size, keep their attributes; other price ticks don't.
#[test]
fn price_ticks_keep_attributes_per_side() {
    let ask_from_price_size = TickTypes::PriceSize(TickPriceSize {
        price_tick_type: TickType::DelayedAsk,
        price: 1.0,
        attributes: attributes(false),
        size_tick_type: TickType::DelayedAskSize,
        size: 1.0,
    });

    let quote = Quote::from_ticks(&[
        attributed_price(TickType::Bid, true),
        ask_from_price_size,
        attributed_price(TickType::Last, false),
        attributed_price(TickType::High, false),
    ]);

    assert_eq!(
        (quote.bid_attributes, quote.ask_attributes),
        (Some(attributes(true)), Some(attributes(false)))
    );
}

#[test]
fn latest_attributes_win() {
    let quote = Quote::from_ticks(&[attributed_price(TickType::Bid, true), attributed_price(TickType::Bid, false)]);

    assert_eq!(quote.bid_attributes, Some(attributes(false)));
}

/// A no-quote tick clears its side's attributes with its price and size.
#[test]
fn no_quote_tick_clears_attributes() {
    let quote = Quote::from_ticks(&[
        attributed_price(TickType::Bid, true),
        attributed_price(TickType::Ask, true),
        price_size(TickType::Bid, -1.0, 0.0),
    ]);

    assert_eq!((quote.bid_attributes, quote.ask_attributes), (None, Some(attributes(true))));
}

/// TWS can send the placeholder price without a size and the size `0` as its own tick, in either
/// order (live 2026-12-01, CBOT corn options streaming `-100`, then `BidSize` `0`).
#[test]
fn placeholder_split_across_ticks_clears_side() {
    let cases = [
        ("bid, price first", vec![price(TickType::Bid, -100.0), size(TickType::BidSize, 0.0)]),
        ("bid, size first", vec![size(TickType::BidSize, 0.0), price(TickType::Bid, -100.0)]),
        (
            "delayed bid",
            vec![price(TickType::DelayedBid, -1.0), size(TickType::DelayedBidSize, 0.0)],
        ),
        ("ask", vec![price(TickType::Ask, -100.0), size(TickType::AskSize, 0.0)]),
        ("ask, size first", vec![size(TickType::AskSize, 0.0), price(TickType::Ask, -100.0)]),
        ("last", vec![price(TickType::Last, -1.0), size(TickType::LastSize, 0.0)]),
        ("last, size first", vec![size(TickType::LastSize, 0.0), price(TickType::Last, -1.0)]),
    ];
    for (label, ticks) in cases {
        let quote = Quote::from_ticks(&ticks);
        let sides = [(quote.bid, quote.bid_size), (quote.ask, quote.ask_size), (quote.last, quote.last_size)];
        assert_eq!(sides, [(None, None); 3], "{label}");
    }
}

/// A split placeholder clears the side's attributes too.
#[test]
fn split_placeholder_clears_attributes() {
    let quote = Quote::from_ticks(&[price(TickType::Bid, -100.0), size(TickType::BidSize, 0.0)]);

    assert_eq!(quote.bid_attributes, None);
}

/// A placeholder price whose size never arrives (corn option snapshots) can't be told from a real
/// negative quote, so it stays stored.
#[test]
fn placeholder_without_size_is_kept() {
    let quote = Quote::from_ticks(&[price(TickType::Bid, -100.0)]);

    assert_eq!((quote.bid, quote.bid_size), (Some(-100.0), None));
}

/// A size tick of `0` on a side with a real positive price leaves it as sent.
#[test]
fn size_zero_on_positive_price_is_kept() {
    let quote = Quote::from_ticks(&[price_size(TickType::Bid, 5.0, 3.0), size(TickType::BidSize, 0.0)]);

    assert_eq!((quote.bid, quote.bid_size), (Some(5.0), Some(0.0)));
}

/// An untraded option sends `LastSize` `0` with no last price (live 2026-12-01, corn options).
#[test]
fn last_size_without_last_price_is_kept() {
    let quote = Quote::from_ticks(&[size(TickType::LastSize, 0.0)]);

    assert_eq!((quote.last, quote.last_size), (None, Some(0.0)));
}

/// Known limitation (#1430): a size `0` stored earlier clears a later real negative price sent
/// without its size.
#[test]
fn stale_size_zero_clears_sizeless_negative_price() {
    let quote = Quote::from_ticks(&[size(TickType::BidSize, 0.0), price(TickType::Bid, -71.0), size(TickType::BidSize, 1.0)]);

    assert_eq!((quote.bid, quote.bid_size), (None, Some(1.0)));
}
