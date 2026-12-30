use super::*;
use crate::common::test_utils::helpers::{
    assert_request, assert_request_proto, proto_error_response, proto_response, request_message_count, text_response, TEST_REQ_ID_FIRST,
};
use crate::contracts::tick_types::TickType;
use crate::contracts::{ComboLeg, Contract, Currency, DeltaNeutralContract, Exchange, LegAction, SecurityType, Symbol};
use crate::market_data::realtime::{DepthOperation, DepthSide, Reroute};
use crate::market_data::{IgnoreSize, MarketDataType, SmartDepth};
use crate::messages::IncomingMessages;
use crate::server_versions;
use crate::stubs::MessageBusStub;
use crate::subscriptions::SubscriptionItem;
use crate::testdata::builders::market_data::{
    depth_market_data_description, market_data_request, market_depth_exchanges_request, market_depth_request, market_depth_response,
    mkt_depth_exchanges_response, realtime_bar_tick, realtime_bars_request, reroute_market_data, reroute_market_depth, tick_bid_ask,
    tick_by_tick_bid_ask_response, tick_by_tick_last_response, tick_by_tick_midpoint_response, tick_by_tick_request, tick_generic, tick_last,
    tick_midpoint, tick_price, tick_size, tick_string,
};
use crate::testdata::builders::ResponseProtoEncoder;
use futures::StreamExt;
use std::sync::Arc;
use time::OffsetDateTime;

#[tokio::test]
async fn switch_market_data_type() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![]));
    let client = Client::stubbed(message_bus.clone(), server_versions::SIZE_RULES);

    client.switch_market_data_type(MarketDataType::Delayed).await.expect("request failed");

    assert_eq!(request_message_count(&message_bus), 1);
    let expected = crate::proto::MarketDataTypeRequest {
        market_data_type: Some(i32::from(MarketDataType::Delayed)),
    };
    assert_request_proto(&message_bus, 0, OutgoingMessages::RequestMarketDataType, &expected);
}

#[tokio::test]
async fn realtime_bars() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![
        proto_response(
            IncomingMessages::RealTimeBars,
            realtime_bar_tick()
                .time(1678323335)
                .ohlc(4028.75, 4029.00, 4028.25, 4028.50)
                .volume(2.0)
                .wap(4026.75)
                .count(1)
                .encode_proto(),
        ),
        proto_response(
            IncomingMessages::RealTimeBars,
            realtime_bar_tick()
                .time(1678323340)
                .ohlc(4028.80, 4029.10, 4028.30, 4028.55)
                .volume(3.0)
                .wap(4026.80)
                .count(2)
                .encode_proto(),
        ),
    ]));

    let client = Client::stubbed(message_bus.clone(), server_versions::SIZE_RULES);
    let contract = Contract {
        security_type: Some(SecurityType::Future),
        exchange: Exchange::from("EUREX"),
        currency: Currency::from("EUR"),
        local_symbol: "FGBL MAR 23".to_owned(),
        last_trade_date_or_contract_month: Some("202303".parse().unwrap()),
        ..Contract::default()
    };
    let what_to_show = WhatToShow::Trades;
    let trading_hours = TradingHours::Regular;

    // Test subscription creation
    let mut bars = client
        .realtime_bars(&contract)
        .what_to_show(what_to_show)
        .trading_hours(trading_hours)
        .subscribe()
        .await
        .expect("Failed to create realtime bars subscription");

    // Test receiving data
    let mut received_bars = Vec::new();
    for _ in 0..2 {
        if let Some(Ok(SubscriptionItem::Data(bar))) = bars.next().await {
            received_bars.push(bar);
        }
    }

    assert_eq!(received_bars.len(), 2, "Should receive 2 bars");

    // Verify first bar
    assert_eq!(
        received_bars[0].date,
        OffsetDateTime::from_unix_timestamp(1678323335).unwrap(),
        "Wrong timestamp for first bar"
    );
    assert_eq!(received_bars[0].open, 4028.75, "Wrong open price for first bar");
    assert_eq!(received_bars[0].volume, Some(2.0), "Wrong volume for first bar");

    // Verify second bar
    assert_eq!(
        received_bars[1].date,
        OffsetDateTime::from_unix_timestamp(1678323340).unwrap(),
        "Wrong timestamp for second bar"
    );
    assert_eq!(received_bars[1].open, 4028.80, "Wrong open price for second bar");
    assert_eq!(received_bars[1].volume, Some(3.0), "Wrong volume for second bar");

    assert_eq!(request_message_count(&message_bus), 1);
    assert_request(
        &message_bus,
        0,
        &realtime_bars_request()
            .request_id(TEST_REQ_ID_FIRST)
            .contract(&contract)
            .what_to_show(what_to_show)
            .use_rth(trading_hours.use_rth()),
    );
}

#[tokio::test]
async fn tick_by_tick_all_last() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![
        proto_response(
            IncomingMessages::TickByTick,
            tick_by_tick_last_response(
                tick_last(1678740829, 3895.25, 7.0, "NASDAQ")
                    .unreported(true)
                    .special_conditions("Regular"),
            )
            .encode_proto(),
        ),
        proto_response(
            IncomingMessages::TickByTick,
            tick_by_tick_last_response(tick_last(1678740830, 3895.50, 5.0, "NYSE").special_conditions("Regular")).encode_proto(),
        ),
    ]));

    let client = Client::stubbed(message_bus.clone(), server_versions::TICK_BY_TICK_IGNORE_SIZE);
    let contract = Contract {
        symbol: Symbol::from("GBL"),
        security_type: Some(SecurityType::Future),
        exchange: Exchange::from("EUREX"),
        currency: Currency::from("EUR"),
        last_trade_date_or_contract_month: Some("202303".parse().unwrap()),
        ..Contract::default()
    };
    let history: u16 = 2;

    // Test subscription creation
    let mut trades = client
        .tick_by_tick(&contract)
        .history(history)
        .all_last()
        .await
        .expect("Failed to create tick-by-tick subscription");

    // Test receiving data
    let mut received_trades = Vec::new();
    for _ in 0..2 {
        if let Some(Ok(SubscriptionItem::Data(trade))) = trades.next().await {
            received_trades.push(trade);
        }
    }

    assert_eq!(received_trades.len(), 2, "Should receive 2 trades");

    // Verify first trade
    let trade = &received_trades[0];
    assert_eq!(trade.price, 3895.25, "Wrong price for first trade");
    assert_eq!(trade.size, 7.0, "Wrong size for first trade");
    assert_eq!(trade.exchange, "NASDAQ", "Wrong exchange for first trade");

    // Verify second trade
    let trade = &received_trades[1];
    assert_eq!(trade.price, 3895.50, "Wrong price for second trade");
    assert_eq!(trade.size, 5.0, "Wrong size for second trade");
    assert_eq!(trade.exchange, "NYSE", "Wrong exchange for second trade");

    assert_eq!(request_message_count(&message_bus), 1);
    assert_request(
        &message_bus,
        0,
        &tick_by_tick_request()
            .request_id(TEST_REQ_ID_FIRST)
            .contract(&contract)
            .tick_type("AllLast")
            .number_of_ticks(history.into())
            .ignore_size(false),
    );
}

#[tokio::test]
async fn tick_by_tick_last() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![proto_response(
        IncomingMessages::TickByTick,
        tick_by_tick_last_response(
            tick_last(1678740829, 3895.25, 7.0, "NASDAQ")
                .unreported(true)
                .special_conditions("Regular"),
        )
        .encode_proto(),
    )]));

    let client = Client::stubbed(message_bus.clone(), server_versions::TICK_BY_TICK_IGNORE_SIZE);
    let contract = Contract {
        symbol: Symbol::from("GBL"),
        security_type: Some(SecurityType::Future),
        exchange: Exchange::from("EUREX"),
        currency: Currency::from("EUR"),
        last_trade_date_or_contract_month: Some("202303".parse().unwrap()),
        ..Contract::default()
    };
    let history: u16 = 1;

    // Test subscription creation
    let mut trades = client
        .tick_by_tick(&contract)
        .history(history)
        .last()
        .await
        .expect("Failed to receive tick-by-tick last data");

    // Test receiving data
    let mut received_trades = Vec::new();
    if let Some(Ok(SubscriptionItem::Data(trade))) = trades.next().await {
        received_trades.push(trade);
    }

    assert_eq!(received_trades.len(), 1, "Should receive 1 trade");

    // Verify trade data
    let trade = &received_trades[0];
    assert_eq!(trade.price, 3895.25, "Wrong price");
    assert_eq!(trade.size, 7.0, "Wrong size");
    assert_eq!(trade.exchange, "NASDAQ", "Wrong exchange");

    assert_request(
        &message_bus,
        0,
        &tick_by_tick_request()
            .request_id(TEST_REQ_ID_FIRST)
            .contract(&contract)
            .tick_type("Last")
            .number_of_ticks(history.into())
            .ignore_size(false),
    );
}

#[tokio::test]
async fn tick_by_tick_bid_ask() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![proto_response(
        IncomingMessages::TickByTick,
        tick_by_tick_bid_ask_response(
            tick_bid_ask(1678745793, 3895.50, 3896.00, 9.0, 11.0)
                .bid_past_low(true)
                .ask_past_high(true),
        )
        .encode_proto(),
    )]));

    let client = Client::stubbed(message_bus.clone(), server_versions::TICK_BY_TICK_IGNORE_SIZE);
    let contract = Contract {
        symbol: Symbol::from("GBL"),
        security_type: Some(SecurityType::Future),
        exchange: Exchange::from("EUREX"),
        currency: Currency::from("EUR"),
        last_trade_date_or_contract_month: Some("202303".parse().unwrap()),
        ..Contract::default()
    };
    let history: u16 = 1;

    // Test subscription creation
    let mut subscription = client
        .tick_by_tick(&contract)
        .history(history)
        .bid_ask(IgnoreSize::No)
        .await
        .expect("Failed to create bid/ask subscription");

    // Test receiving data
    let mut received_ticks = Vec::new();
    if let Some(Ok(SubscriptionItem::Data(tick))) = subscription.next().await {
        received_ticks.push(tick);
    }

    assert_eq!(received_ticks.len(), 1, "Should receive 1 bid/ask tick");

    // Verify tick data
    let tick = &received_ticks[0];
    assert_eq!(tick.price_bid, 3895.50, "Wrong bid price");
    assert_eq!(tick.price_ask, 3896.00, "Wrong ask price");
    assert_eq!(tick.size_bid, 9.0, "Wrong bid size");
    assert_eq!(tick.size_ask, 11.0, "Wrong ask size");

    assert_request(
        &message_bus,
        0,
        &tick_by_tick_request()
            .request_id(TEST_REQ_ID_FIRST)
            .contract(&contract)
            .tick_type("BidAsk")
            .number_of_ticks(history.into())
            .ignore_size(false),
    );
}

#[tokio::test]
async fn tick_by_tick_midpoint() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![
        proto_response(
            IncomingMessages::TickByTick,
            tick_by_tick_midpoint_response(tick_midpoint(1678740829, 3895.375)).encode_proto(),
        ),
        proto_response(
            IncomingMessages::TickByTick,
            tick_by_tick_midpoint_response(tick_midpoint(1678740830, 3895.425)).encode_proto(),
        ),
    ]));

    let client = Client::stubbed(message_bus.clone(), server_versions::TICK_BY_TICK);
    let contract = Contract {
        symbol: Symbol::from("GBL"),
        security_type: Some(SecurityType::Future),
        exchange: Exchange::from("EUREX"),
        currency: Currency::from("EUR"),
        last_trade_date_or_contract_month: Some("202303".parse().unwrap()),
        ..Contract::default()
    };
    let history: u16 = 0;

    // Test subscription creation
    let mut midpoints = client
        .tick_by_tick(&contract)
        .history(history)
        .mid_point()
        .await
        .expect("Failed to create tick-by-tick midpoint subscription");

    // Test receiving data
    let mut received_midpoints = Vec::new();
    for _ in 0..2 {
        if let Some(Ok(SubscriptionItem::Data(midpoint))) = midpoints.next().await {
            received_midpoints.push(midpoint);
        }
    }

    assert_eq!(received_midpoints.len(), 2, "Should receive 2 midpoint updates");

    // Verify first midpoint
    let midpoint = &received_midpoints[0];
    assert_eq!(midpoint.price, 3895.375, "Wrong midpoint for first update");
    assert_eq!(
        midpoint.time,
        OffsetDateTime::from_unix_timestamp(1678740829).unwrap(),
        "Wrong timestamp for first update"
    );

    // Verify second midpoint
    let midpoint = &received_midpoints[1];
    assert_eq!(midpoint.price, 3895.425, "Wrong midpoint for second update");
    assert_eq!(
        midpoint.time,
        OffsetDateTime::from_unix_timestamp(1678740830).unwrap(),
        "Wrong timestamp for second update"
    );

    assert_eq!(request_message_count(&message_bus), 1);
    assert_request(
        &message_bus,
        0,
        &tick_by_tick_request()
            .request_id(TEST_REQ_ID_FIRST)
            .contract(&contract)
            .tick_type("MidPoint")
            .number_of_ticks(history.into())
            .ignore_size(false),
    );
}

#[tokio::test]
async fn market_depth() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![
        proto_response(
            IncomingMessages::MarketDepth,
            market_depth_response()
                .position(0)
                .operation(0)
                .side(0)
                .price(4028.75)
                .size(100.0)
                .encode_proto(),
        ),
        proto_response(
            IncomingMessages::MarketDepth,
            market_depth_response()
                .position(1)
                .operation(1)
                .side(1)
                .price(4028.50)
                .size(200.0)
                .encode_proto(),
        ),
    ]));

    let client = Client::stubbed(message_bus.clone(), server_versions::SMART_DEPTH);
    let contract = Contract {
        symbol: Symbol::from("GBL"),
        security_type: Some(SecurityType::Future),
        exchange: Exchange::from("EUREX"),
        currency: Currency::from("EUR"),
        last_trade_date_or_contract_month: Some("202303".parse().unwrap()),
        ..Contract::default()
    };
    let number_of_rows = 10;
    let smart_depth = SmartDepth::No;

    // Test subscription creation
    let mut depth = client
        .market_depth(&contract, number_of_rows)
        .smart_depth(smart_depth)
        .subscribe()
        .await
        .expect("Failed to create market depth subscription");

    // Test receiving data
    let mut received_depth = Vec::new();
    for _ in 0..2 {
        if let Some(Ok(SubscriptionItem::Data(depth))) = depth.next().await {
            received_depth.push(depth);
        }
    }

    assert_eq!(received_depth.len(), 2, "Should receive 2 depth updates");

    // Verify first update (insert ask)
    if let MarketDepths::MarketDepth(depth) = &received_depth[0] {
        assert_eq!(depth.position, 0, "Wrong position for first update");
        assert_eq!(depth.operation, DepthOperation::Insert, "Wrong operation for first update");
        assert_eq!(depth.side, DepthSide::Ask, "Wrong side for first update");
        assert_eq!(depth.price, 4028.75, "Wrong price for first update");
        assert_eq!(depth.size, 100.0, "Wrong size for first update");
    } else {
        panic!("Expected MarketDepth, got {:?}", received_depth[0]);
    }

    // Verify second update (update bid)
    if let MarketDepths::MarketDepth(depth) = &received_depth[1] {
        assert_eq!(depth.position, 1, "Wrong position for second update");
        assert_eq!(depth.operation, DepthOperation::Update, "Wrong operation for second update");
        assert_eq!(depth.side, DepthSide::Bid, "Wrong side for second update");
        assert_eq!(depth.price, 4028.50, "Wrong price for second update");
        assert_eq!(depth.size, 200.0, "Wrong size for second update");
    } else {
        panic!("Expected MarketDepth, got {:?}", received_depth[1]);
    }

    assert_eq!(request_message_count(&message_bus), 1);
    assert_request(
        &message_bus,
        0,
        &market_depth_request()
            .request_id(TEST_REQ_ID_FIRST)
            .contract(&contract)
            .number_of_rows(number_of_rows.into())
            .smart_depth(matches!(smart_depth, SmartDepth::Yes)),
    );
}

#[tokio::test]
async fn market_depth_exchanges() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![proto_response(
        IncomingMessages::MktDepthExchanges,
        mkt_depth_exchanges_response()
            .description(
                depth_market_data_description()
                    .exchange("ISLAND")
                    .sec_type("STK")
                    .listing_exchange("NASDAQ")
                    .service_data_type("DEEP2")
                    .aggregated_group(1),
            )
            .description(
                depth_market_data_description()
                    .exchange("NYSE")
                    .sec_type("STK")
                    .listing_exchange("NYSE")
                    .service_data_type("DEEP")
                    .aggregated_group(1),
            )
            .encode_proto(),
    )]));

    let client = Client::stubbed(message_bus.clone(), server_versions::SERVICE_DATA_TYPE);

    let exchanges = client.market_depth_exchanges().await.expect("Failed to request market depth exchanges");

    assert_eq!(exchanges.len(), 2, "Should receive 2 exchange descriptions");

    let first = &exchanges[0];
    assert_eq!(first.exchange, "ISLAND", "Wrong exchange name");
    assert_eq!(first.security_type, Some(SecurityType::Stock), "Wrong security type");
    assert_eq!(first.listing_exchange, "NASDAQ", "Wrong listing exchange");
    assert_eq!(first.service_data_type, "DEEP2", "Wrong service data type");
    assert_eq!(first.aggregated_group, Some(1), "Wrong aggregated group");

    let second = &exchanges[1];
    assert_eq!(second.exchange, "NYSE", "Wrong exchange name");
    assert_eq!(second.security_type, Some(SecurityType::Stock), "Wrong security type");
    assert_eq!(second.listing_exchange, "NYSE", "Wrong listing exchange");
    assert_eq!(second.service_data_type, "DEEP", "Wrong service data type");
    assert_eq!(second.aggregated_group, Some(1), "Wrong aggregated group");

    assert_eq!(request_message_count(&message_bus), 1);
    assert_request(&message_bus, 0, &market_depth_exchanges_request());
}

#[tokio::test]
async fn basic_market_data() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![
        // tick_type 1 = Bid; size present + Bid → PriceSize variant.
        proto_response(
            IncomingMessages::TickPrice,
            tick_price().tick_type(1).price(185.50).size(100.0).encode_proto(),
        ),
        // tick_type 0 = BidSize
        proto_response(IncomingMessages::TickSize, tick_size().tick_type(0).size(150.0).encode_proto()),
        // tick_type 45 = LastTimestamp
        proto_response(
            IncomingMessages::TickString,
            tick_string().tick_type(45).value("2023-03-13 09:30:00").encode_proto(),
        ),
        // tick_type 23 = OptionHistoricalVol
        proto_response(IncomingMessages::TickGeneric, tick_generic().tick_type(23).value(20.5).encode_proto()),
    ]));

    let client = Client::stubbed(message_bus.clone(), server_versions::SIZE_RULES);
    let contract = Contract::stock("AAPL").build();
    let generic_ticks = &["100", "101", "104", "106"];

    // Test subscription creation
    let mut subscription = client
        .market_data(&contract)
        .generic_ticks([
            GenericTick::OPTION_VOLUME,
            GenericTick::OPTION_OPEN_INTEREST,
            GenericTick::OPTION_HISTORICAL_VOLATILITY,
            GenericTick::OPTION_IMPLIED_VOLATILITY,
        ])
        .subscribe()
        .await
        .expect("Failed to create market data subscription");

    // Test receiving data
    let mut received_ticks = Vec::new();
    for _ in 0..4 {
        if let Some(Ok(SubscriptionItem::Data(tick))) = subscription.next().await {
            received_ticks.push(tick);
        }
    }

    assert_eq!(received_ticks.len(), 4, "Should receive 4 market data updates");

    // Verify different tick types
    for tick in received_ticks {
        match tick {
            TickTypes::Price(tick) => {
                assert_eq!(tick.tick_type, TickType::Bid, "Wrong tick type");
                assert_eq!(tick.price, 185.50, "Wrong price");
                assert!(tick.attributes.can_auto_execute, "Wrong can auto execute flag");
            }
            TickTypes::Size(tick) => {
                assert_eq!(tick.tick_type, TickType::BidSize, "Wrong tick type");
                assert_eq!(tick.size, 150.0, "Wrong size");
            }
            TickTypes::PriceSize(tick) => {
                assert_eq!(tick.price_tick_type, TickType::Bid, "Wrong tick type");
                assert_eq!(tick.price, 185.50, "Wrong price");
                assert!(!tick.attributes.can_auto_execute, "Wrong can auto execute flag");
                assert_eq!(tick.size_tick_type, TickType::BidSize, "Wrong tick type");
                assert_eq!(tick.size, 100.0, "Wrong size");
            }
            TickTypes::String(tick) => {
                assert_eq!(tick.tick_type, TickType::LastTimestamp, "Wrong tick type");
                assert_eq!(tick.value, "2023-03-13 09:30:00", "Wrong timestamp");
            }
            TickTypes::Generic(tick) => {
                assert_eq!(tick.tick_type, TickType::OptionHistoricalVol, "Wrong tick type");
                assert_eq!(tick.value, 20.5, "Wrong value");
            }
            _ => panic!("Unexpected tick type received: {tick:?}"),
        }
    }

    assert_request(
        &message_bus,
        0,
        &market_data_request()
            .request_id(TEST_REQ_ID_FIRST)
            .contract(&contract)
            .generic_ticks(generic_ticks),
    );
}

#[tokio::test]
async fn market_data_with_combo_legs() {
    let message_bus = Arc::new(MessageBusStub::default());

    let client = Client::stubbed(message_bus.clone(), server_versions::PRICE_BASED_VOLATILITY);
    let mut contract = Contract::stock("AAPL").build();
    contract.security_type = Some(SecurityType::Spread);
    contract.combo_legs = vec![ComboLeg {
        contract_id: 12345,
        ratio: 1,
        action: LegAction::Buy,
        exchange: "SMART".to_owned(),
        ..ComboLeg::default()
    }];
    let generic_ticks: Vec<&str> = vec!["233", "456"];

    // Test subscription creation
    let result = client
        .market_data(&contract)
        .generic_ticks([GenericTick::RT_VOLUME, GenericTick::IB_DIVIDENDS])
        .subscribe()
        .await;
    assert!(result.is_ok(), "Failed to create market data subscription with combo legs");

    assert_eq!(request_message_count(&message_bus), 1);
    assert_request(
        &message_bus,
        0,
        &market_data_request()
            .request_id(TEST_REQ_ID_FIRST)
            .contract(&contract)
            .generic_ticks(&generic_ticks),
    );
}

#[tokio::test]
async fn market_data_with_delta_neutral() {
    let message_bus = Arc::new(MessageBusStub::default());

    let client = Client::stubbed(message_bus.clone(), server_versions::PRICE_BASED_VOLATILITY);
    let mut contract = Contract::stock("AAPL").build();
    contract.delta_neutral_contract = Some(DeltaNeutralContract {
        contract_id: 12345,
        delta: 0.5,
        price: 100.0,
    });

    // Test subscription creation
    let result = client.market_data(&contract).subscribe().await;
    assert!(result.is_ok(), "Failed to create market data subscription with delta neutral");

    assert_eq!(request_message_count(&message_bus), 1);
    assert_request(&message_bus, 0, &market_data_request().request_id(TEST_REQ_ID_FIRST).contract(&contract));
}

#[tokio::test]
async fn market_data_regulatory_snapshot() {
    let message_bus = Arc::new(MessageBusStub::default());

    let client = Client::stubbed(message_bus.clone(), server_versions::REQ_SMART_COMPONENTS);
    let contract = Contract {
        symbol: Symbol::from("GBL"),
        security_type: Some(SecurityType::Future),
        exchange: Exchange::from("EUREX"),
        currency: Currency::from("EUR"),
        last_trade_date_or_contract_month: Some("202303".parse().unwrap()),
        ..Contract::default()
    };

    // Test subscription creation
    let result = client.market_data(&contract).snapshot().regulatory_snapshot().subscribe().await;
    assert!(result.is_ok(), "Failed to create regulatory snapshot market data subscription");

    assert_eq!(request_message_count(&message_bus), 1);
    assert_request(
        &message_bus,
        0,
        &market_data_request()
            .request_id(TEST_REQ_ID_FIRST)
            .contract(&contract)
            .snapshot(true)
            .regulatory_snapshot(true),
    );
}

#[tokio::test]
async fn subscription_cancel_only_sends_once() {
    let message_bus = Arc::new(MessageBusStub::default());
    let client = Client::stubbed(message_bus.clone(), server_versions::SIZE_RULES);

    let contract = Contract::stock("AAPL").build();
    let subscription = client
        .realtime_bars(&contract)
        .trading_hours(TradingHours::Extended)
        .subscribe()
        .await
        .expect("Failed to create subscription");

    assert_eq!(message_bus.request_messages.read().unwrap().len(), 1, "one request for realtime bars");

    subscription.cancel().await;
    assert_eq!(message_bus.request_messages.read().unwrap().len(), 2, "cancel adds one message");

    subscription.cancel().await;
    assert_eq!(message_bus.request_messages.read().unwrap().len(), 2, "second cancel is a no-op");

    drop(subscription);
    assert_eq!(message_bus.request_messages.read().unwrap().len(), 2, "drop after cancel is a no-op");
}

/// Async mirror of the same-named test in `sync_tests.rs`. Both drivers share
/// the terminate path, but each has its own poll loop — this pins that the async
/// one surfaces the error rather than swallowing it.
///
/// See docs/rules/testing/fixture-builders.md.
#[tokio::test]
async fn text_framed_fixture_fails_the_subscription() {
    // Payload beyond the message id and request id is irrelevant — the decoder
    // rejects on framing before reading a field.
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![text_response("50\0\09000\0")]));
    let client = Client::stubbed(message_bus, server_versions::SIZE_RULES);
    let contract = Contract::stock("AAPL").build();

    let mut bars = client
        .realtime_bars(&contract)
        .subscribe()
        .await
        .expect("Failed to create realtime bars subscription");

    match bars.next().await {
        Some(Err(Error::UnexpectedWireFormat(_))) => {}
        other => panic!("expected UnexpectedWireFormat on the subscription, got {other:?}"),
    }
}

#[tokio::test]
async fn market_data_reroute_ends_without_cancel() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![proto_response(
        IncomingMessages::RerouteMktDataReq,
        reroute_market_data().contract_id(265598).exchange("SMART").encode_proto(),
    )]));
    let client = Client::stubbed(message_bus.clone(), server_versions::SIZE_RULES);
    let contract = Contract::stock("AAPL").build();

    let mut subscription = client
        .market_data(&contract)
        .subscribe()
        .await
        .expect("Failed to create market data subscription");

    match subscription.next().await {
        Some(Ok(SubscriptionItem::Data(TickTypes::Reroute(reroute)))) => {
            assert_eq!(reroute.contract_id, 265598);
            assert_eq!(reroute.exchange, "SMART");
        }
        other => panic!("expected Reroute, got {other:?}"),
    }
    assert!(subscription.next().await.is_none(), "stream ends after Reroute");
    subscription.cancel().await;
    assert_eq!(message_bus.request_messages().len(), 1, "TWS ended the request: no cancel");
}

#[tokio::test]
async fn market_depth_reroute_ends_without_cancel() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![proto_response(
        IncomingMessages::RerouteMktDepthReq,
        reroute_market_depth().contract_id(265598).exchange("ISLAND").encode_proto(),
    )]));
    let client = Client::stubbed(message_bus.clone(), server_versions::SMART_DEPTH);
    let contract = Contract::stock("AAPL").build();

    let mut subscription = client
        .market_depth(&contract, 5)
        .subscribe()
        .await
        .expect("Failed to create market depth subscription");

    match subscription.next().await {
        Some(Ok(SubscriptionItem::Data(row))) => assert_eq!(
            row,
            MarketDepths::Reroute(Reroute {
                contract_id: 265598,
                exchange: "ISLAND".into(),
            })
        ),
        other => panic!("expected Reroute, got {other:?}"),
    }
    assert!(subscription.next().await.is_none(), "stream ends after Reroute");
    subscription.cancel().await;
    assert_eq!(message_bus.request_messages().len(), 1, "TWS ended the request: no cancel");
}

/// A request TWS refused with a terminal error that ends it at TWS: the
/// subscription yields the error, ends, and its cancel writes nothing (TWS
/// would answer one with 300 or 310).
async fn assert_rejection_ends_without_cancel<T: StreamDecoder<T> + Send + std::fmt::Debug + 'static>(
    message_bus: &MessageBusStub,
    mut subscription: Subscription<T>,
    code: i32,
) {
    match subscription.next().await {
        Some(Err(Error::Notice(notice))) => assert_eq!(notice.code, code),
        other => panic!("expected the {code} rejection, got {other:?}"),
    }
    assert!(subscription.next().await.is_none(), "stream ends after the rejection");
    subscription.cancel().await;
    assert_eq!(message_bus.request_messages().len(), 1, "TWS ended the request: no cancel");
}

fn rejecting_client(code: i32) -> (Arc<MessageBusStub>, Client) {
    rejecting_client_with(code, "rejected")
}

fn rejecting_client_with(code: i32, message: &str) -> (Arc<MessageBusStub>, Client) {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![proto_error_response(
        TEST_REQ_ID_FIRST,
        code,
        message,
    )]));
    let client = Client::stubbed(message_bus.clone(), server_versions::PROTOBUF_REST_MESSAGES_3);
    (message_bus, client)
}

#[tokio::test]
async fn market_data_rejected_with_10168_skips_cancel() {
    let (message_bus, client) = rejecting_client(10168);
    let contract = Contract::stock("AAPL").build();
    let subscription = client.market_data(&contract).snapshot().subscribe().await.expect("subscribe failed");
    assert_rejection_ends_without_cancel(&message_bus, subscription, 10168).await;
}

#[tokio::test]
async fn tick_by_tick_rejected_with_354_skips_cancel() {
    let (message_bus, client) = rejecting_client(354);
    let contract = Contract::stock("AAPL").build();
    let subscription = client.tick_by_tick(&contract).bid_ask(IgnoreSize::No).await.expect("subscribe failed");
    assert_rejection_ends_without_cancel(&message_bus, subscription, 354).await;
}

#[tokio::test]
async fn tick_by_tick_rejected_with_10189_skips_cancel() {
    let (message_bus, client) = rejecting_client(10189);
    let contract = Contract::stock("AAPL").build();
    let subscription = client.tick_by_tick(&contract).bid_ask(IgnoreSize::No).await.expect("subscribe failed");
    assert_rejection_ends_without_cancel(&message_bus, subscription, 10189).await;
}

#[tokio::test]
async fn tick_by_tick_rejected_with_10190_skips_cancel() {
    let (message_bus, client) = rejecting_client(10190);
    let contract = Contract::stock("AAPL").build();
    let subscription = client.tick_by_tick(&contract).bid_ask(IgnoreSize::No).await.expect("subscribe failed");
    assert_rejection_ends_without_cancel(&message_bus, subscription, 10190).await;
}

#[tokio::test]
async fn realtime_bars_rejected_with_354_skips_cancel() {
    let (message_bus, client) = rejecting_client(354);
    let contract = Contract::stock("AAPL").build();
    let subscription = client.realtime_bars(&contract).subscribe().await.expect("subscribe failed");
    assert_rejection_ends_without_cancel(&message_bus, subscription, 354).await;
}

#[tokio::test]
async fn realtime_bars_rejected_with_420_skips_cancel() {
    let (message_bus, client) = rejecting_client_with(420, "Invalid Real-time Query:No market data permissions for NYSE STK");
    let contract = Contract::stock("IBM").build();
    let subscription = client.realtime_bars(&contract).subscribe().await.expect("subscribe failed");
    assert_rejection_ends_without_cancel(&message_bus, subscription, 420).await;
}

#[tokio::test]
async fn market_depth_rejected_with_354_skips_cancel() {
    let (message_bus, client) = rejecting_client(354);
    let contract = Contract::stock("AAPL").build();
    let subscription = client.market_depth(&contract, 5).subscribe().await.expect("subscribe failed");
    assert_rejection_ends_without_cancel(&message_bus, subscription, 354).await;
}

/// A snapshot still ends on 10197 (unprobed there), and keeps its cancel.
#[tokio::test]
async fn market_data_snapshot_ends_on_10197_and_still_cancels() {
    let (message_bus, client) = rejecting_client(10197);
    let contract = Contract::stock("AAPL").build();
    let mut subscription = client.market_data(&contract).snapshot().subscribe().await.expect("subscribe failed");
    assert!(matches!(subscription.next().await, Some(Err(Error::Notice(n))) if n.code == 10197));
    subscription.cancel().await;
    assert_eq!(message_bus.request_messages().len(), 2, "request, then the cancel");
}

/// On a stream, TWS resumes the ticks after 10197 (live, internet outage): the
/// subscription yields it as a notice and reads on; cancel still writes one.
#[tokio::test]
async fn market_data_stream_reads_on_after_10197() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![
        proto_error_response(TEST_REQ_ID_FIRST, 10197, "No market data during competing live session"),
        proto_response(
            IncomingMessages::TickPrice,
            tick_price().tick_type(1).price(185.50).size(100.0).encode_proto(),
        ),
    ]));
    let client = Client::stubbed(message_bus.clone(), server_versions::PROTOBUF_REST_MESSAGES_3);
    let contract = Contract::stock("AAPL").build();
    let mut subscription = client.market_data(&contract).subscribe().await.expect("subscribe failed");

    let notice = subscription.next().await;
    assert!(matches!(&notice, Some(Ok(SubscriptionItem::Notice(n))) if n.code == 10197), "{notice:?}");
    let tick = subscription.next().await;
    assert!(matches!(&tick, Some(Ok(SubscriptionItem::Data(_)))), "{tick:?}");
    subscription.cancel().await;
    assert_eq!(message_bus.request_messages().len(), 2, "request, then the cancel");
}

/// A 420 with a text not probed (a pacing violation) keeps the cancel.
#[tokio::test]
async fn realtime_bars_rejected_with_unprobed_420_still_cancels() {
    let (message_bus, client) = rejecting_client_with(420, "Invalid Real-time Query:Historical data request pacing violation");
    let contract = Contract::stock("IBM").build();
    let mut subscription = client.realtime_bars(&contract).subscribe().await.expect("subscribe failed");
    assert!(matches!(subscription.next().await, Some(Err(Error::Notice(n))) if n.code == 420));
    subscription.cancel().await;
    assert_eq!(message_bus.request_messages().len(), 2, "request, then the cancel");
}

#[tokio::test]
async fn market_data_rejected_with_10089_skips_cancel() {
    let (message_bus, client) = rejecting_client_with(
        10089,
        "Requested market data requires additional subscription for API. Delayed market data is available.",
    );
    let contract = Contract::stock("AAPL").build();
    let subscription = client.market_data(&contract).subscribe().await.expect("subscribe failed");
    assert_rejection_ends_without_cancel(&message_bus, subscription, 10089).await;
}

#[tokio::test]
async fn market_data_snapshot_rejected_with_10089_skips_cancel() {
    let (message_bus, client) = rejecting_client_with(
        10089,
        "Requested market data requires additional subscription for API. Delayed market data is available.",
    );
    let contract = Contract::stock("AAPL").build();
    let subscription = client.market_data(&contract).snapshot().subscribe().await.expect("subscribe failed");
    assert_rejection_ends_without_cancel(&message_bus, subscription, 10089).await;
}

#[tokio::test]
async fn realtime_bars_rejected_with_10089_skips_cancel() {
    let (message_bus, client) = rejecting_client_with(
        10089,
        "Requested market data requires additional subscription for API. Delayed market data is available.",
    );
    let contract = Contract::stock("AAPL").build();
    let subscription = client.realtime_bars(&contract).subscribe().await.expect("subscribe failed");
    assert_rejection_ends_without_cancel(&message_bus, subscription, 10089).await;
}

#[tokio::test]
async fn tick_by_tick_rejected_with_10089_skips_cancel() {
    let (message_bus, client) = rejecting_client_with(
        10089,
        "Requested market data requires additional subscription for API. Delayed market data is available.",
    );
    let contract = Contract::stock("AAPL").build();
    let subscription = client.tick_by_tick(&contract).mid_point().await.expect("subscribe failed");
    assert_rejection_ends_without_cancel(&message_bus, subscription, 10089).await;
}

#[tokio::test]
async fn market_depth_rejected_with_10089_skips_cancel() {
    let (message_bus, client) = rejecting_client_with(
        10089,
        "Requested market data requires additional subscription for API. Delayed market data is available.",
    );
    let contract = Contract::stock("AAPL").build();
    let subscription = client.market_depth(&contract, 5).subscribe().await.expect("subscribe failed");
    assert_rejection_ends_without_cancel(&message_bus, subscription, 10089).await;
}

/// 10167 reports the delayed data that follows it: the stream stays open and yields the ticks.
#[tokio::test]
async fn market_data_10167_is_a_notice_before_delayed_ticks() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![
        proto_error_response(
            TEST_REQ_ID_FIRST,
            10167,
            "Requested market data is not subscribed. Displaying delayed market data.",
        ),
        // tick_type 66 = DelayedBid
        proto_response(
            IncomingMessages::TickPrice,
            tick_price().tick_type(66).price(185.50).size(100.0).encode_proto(),
        ),
    ]));
    let client = Client::stubbed(message_bus.clone(), server_versions::PROTOBUF_REST_MESSAGES_3);
    let contract = Contract::stock("AAPL").build();
    let mut subscription = client.market_data(&contract).subscribe().await.expect("subscribe failed");

    assert!(matches!(subscription.next().await, Some(Ok(SubscriptionItem::Notice(n))) if n.code == 10167));
    match subscription.next().await {
        Some(Ok(SubscriptionItem::Data(TickTypes::PriceSize(tick)))) => assert_eq!(tick.price_tick_type, TickType::DelayedBid),
        other => panic!("expected the delayed bid, got {other:?}"),
    }
}

/// Through the dispatcher over `MemoryStream`: TWS replays `history(n)` as one
/// historical-ticks frame with `done` set, ahead of the live frames. The stream
/// yields the replayed ticks first, then the live ones, and `done` doesn't end it.
#[tokio::test]
async fn tick_by_tick_yields_history_replay_before_live_ticks() {
    use crate::common::test_utils::helpers::binary_proto;
    use crate::connection::r#async::AsyncConnection;
    use crate::testdata::builders::market_data::historical_ticks_last_response;
    use crate::transport::r#async::{AsyncTcpMessageBus, MemoryStream};
    use std::time::Duration;

    const WAIT: Duration = Duration::from_secs(5);

    let stream = MemoryStream::default();
    let connection = AsyncConnection::stubbed(stream.clone(), 100);
    connection.set_server_version_for_test(server_versions::PROTOBUF_REST_MESSAGES_3);
    let bus = Arc::new(AsyncTcpMessageBus::new(connection));
    bus.clone().process_messages().unwrap();
    let client = Client::stubbed(bus.clone(), server_versions::PROTOBUF_REST_MESSAGES_3);

    let mut trades = client.tick_by_tick(&Contract::stock("AAPL").build()).history(2).last().await.unwrap();

    let replay = historical_ticks_last_response()
        .tick(tick_last(1796224548, 351.26, 40.0, "ARCA"))
        .tick(tick_last(1796224549, 351.27, 100.0, "FINRA"))
        .done(true);
    stream.push_inbound(binary_proto(IncomingMessages::HistoricalTickLast as i32, &replay.to_proto()));
    stream.push_inbound(binary_proto(
        IncomingMessages::TickByTick as i32,
        &tick_by_tick_last_response(tick_last(1796224550, 351.28, 50.0, "NASDAQ")).to_proto(),
    ));

    let mut prices = Vec::new();
    for _ in 0..3 {
        match tokio::time::timeout(WAIT, trades.next()).await.expect("no item in time") {
            Some(Ok(SubscriptionItem::Data(trade))) => prices.push(trade.price),
            other => panic!("expected a trade, got {other:?}"),
        }
    }
    assert_eq!(prices, [351.26, 351.27, 351.28]);
    assert!(
        tokio::time::timeout(Duration::from_millis(50), trades.next()).await.is_err(),
        "the replay's `done` must not end the stream"
    );
}

/// An empty replay frame, which TWS sent live for `history(10)`, yields nothing.
#[tokio::test]
async fn tick_by_tick_skips_an_empty_history_replay() {
    use crate::testdata::builders::market_data::historical_ticks_bid_ask_response;

    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![
        proto_response(IncomingMessages::HistoricalTickBidAsk, historical_ticks_bid_ask_response().encode_proto()),
        proto_response(
            IncomingMessages::TickByTick,
            tick_by_tick_bid_ask_response(tick_bid_ask(1678745793, 3895.5, 3896.0, 9.0, 11.0)).encode_proto(),
        ),
    ]));
    let client = Client::stubbed(message_bus, server_versions::PROTOBUF_REST_MESSAGES_3);

    let mut quotes = client
        .tick_by_tick(&Contract::stock("AAPL").build())
        .history(10)
        .bid_ask(IgnoreSize::No)
        .await
        .unwrap();

    match quotes.next().await {
        Some(Ok(SubscriptionItem::Data(quote))) => assert_eq!((quote.price_bid, quote.price_ask), (3895.5, 3896.0)),
        other => panic!("expected a quote, got {other:?}"),
    }
}

#[tokio::test]
async fn tick_by_tick_midpoint_yields_history_replay() {
    use crate::subscriptions::SubscriptionItemStreamExt;
    use crate::testdata::builders::market_data::historical_ticks_response;

    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![
        proto_response(
            IncomingMessages::HistoricalTick,
            historical_ticks_response()
                .tick(tick_midpoint(1796224447, 351.355))
                .tick(tick_midpoint(1796224448, 351.36))
                .encode_proto(),
        ),
        proto_response(
            IncomingMessages::TickByTick,
            tick_by_tick_midpoint_response(tick_midpoint(1796224448, 351.365)).encode_proto(),
        ),
    ]));
    let client = Client::stubbed(message_bus, server_versions::PROTOBUF_REST_MESSAGES_3);

    let midpoints = client
        .tick_by_tick(&Contract::stock("AAPL").build())
        .history(2)
        .mid_point()
        .await
        .unwrap();

    let prices: Vec<f64> = midpoints
        .filter_data()
        .take(3)
        .map(|r| r.expect("subscription error").price)
        .collect()
        .await;
    assert_eq!(prices, [351.355, 351.36, 351.365]);
}

/// A replay frame that fails to decode ends the stream with that error, as a
/// live frame would; the live tick behind it is not read.
#[tokio::test]
async fn tick_by_tick_malformed_history_replay_ends_the_stream() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![
        // Field 2 (the ticks) announces 5 bytes and carries none.
        proto_response(IncomingMessages::HistoricalTickLast, vec![0x12, 0x05]),
        proto_response(
            IncomingMessages::TickByTick,
            tick_by_tick_last_response(tick_last(1796224550, 351.28, 50.0, "NASDAQ")).encode_proto(),
        ),
    ]));
    let client = Client::stubbed(message_bus, server_versions::PROTOBUF_REST_MESSAGES_3);

    let mut trades = client.tick_by_tick(&Contract::stock("AAPL").build()).history(10).last().await.unwrap();

    match trades.next().await {
        Some(Err(e)) => assert!(e.to_string().contains("protobuf decode error"), "{e}"),
        other => panic!("expected a decode error, got {other:?}"),
    }
    assert!(trades.next().await.is_none());
}

#[tokio::test]
async fn tick_by_tick_bid_ask_yields_history_replay_in_order() {
    use crate::market_data::realtime::TickBidAsk;
    use crate::subscriptions::SubscriptionItemStreamExt;
    use crate::testdata::builders::market_data::historical_ticks_bid_ask_response;

    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![
        proto_response(
            IncomingMessages::HistoricalTickBidAsk,
            historical_ticks_bid_ask_response()
                .tick(tick_bid_ask(1796224460, 351.17, 351.28, 200.0, 120.0))
                .tick(tick_bid_ask(1796224461, 351.18, 351.27, 160.0, 80.0))
                .encode_proto(),
        ),
        proto_response(
            IncomingMessages::TickByTick,
            tick_by_tick_bid_ask_response(tick_bid_ask(1796224461, 351.19, 351.26, 100.0, 90.0)).encode_proto(),
        ),
    ]));
    let client = Client::stubbed(message_bus, server_versions::PROTOBUF_REST_MESSAGES_3);

    let quotes = client
        .tick_by_tick(&Contract::stock("AAPL").build())
        .history(2)
        .bid_ask(IgnoreSize::No)
        .await
        .unwrap();

    let received: Vec<(i64, f64, f64, f64, f64)> = quotes
        .filter_data()
        .take(3)
        .map(|r| {
            let q: TickBidAsk = r.expect("subscription error");
            (q.time.unix_timestamp(), q.price_bid, q.price_ask, q.size_bid, q.size_ask)
        })
        .collect()
        .await;
    assert_eq!(
        received,
        [
            (1796224460, 351.17, 351.28, 200.0, 120.0),
            (1796224461, 351.18, 351.27, 160.0, 80.0),
            (1796224461, 351.19, 351.26, 100.0, 90.0),
        ]
    );
}
