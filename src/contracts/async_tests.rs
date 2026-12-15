use super::*;
use crate::common::request_helpers::OneShot;
use crate::common::test_utils::helpers::{
    assert_request, assert_tws_error_message, proto_error_response, proto_response, request_message_count, text_response, TEST_REQ_ID_FIRST,
};
use crate::contracts::common::stream_decoders::OptionPriceRequest;
use crate::contracts::common::test_tables::*;
use crate::contracts::{Currency, Exchange, OptionRight, Symbol};
use crate::messages::IncomingMessages;
use crate::server_versions;
use crate::stubs::MessageBusStub;
use crate::subscriptions::{DecoderContext, StreamDecoder, SubscriptionItem};
use crate::testdata::builders::contracts::{
    calculate_implied_volatility_request, calculate_option_price_request, cancel_contract_data_request, contract_data, contract_data_end,
    contract_data_request, market_rule_request, matching_symbols_request, option_chain_request, smart_components_request,
};
use crate::testdata::builders::ResponseProtoEncoder;
use futures::StreamExt;
use std::sync::Arc;

#[tokio::test]
async fn contract_details() {
    for test_case in contract_details_test_cases() {
        let message_bus = Arc::new(MessageBusStub::with_ordered_responses(test_case.ordered_responses.clone()));

        let client = Client::stubbed(message_bus.clone(), server_versions::SIZE_RULES);
        let result = client.contract_details(&test_case.contract).fetch().await;

        assert_eq!(request_message_count(&message_bus), 1);
        assert_request(
            &message_bus,
            0,
            &contract_data_request().request_id(TEST_REQ_ID_FIRST).contract(&test_case.contract),
        );

        assert!(result.is_ok(), "Test '{}' failed: {:?}", test_case.name, result.err());
        let contracts = result.unwrap();
        assert_eq!(contracts.len(), test_case.expected_count, "Test '{}' count mismatch", test_case.name);

        (test_case.validations)(&contracts);
    }
}

#[tokio::test]
async fn matching_symbols() {
    for test_case in matching_symbols_test_cases() {
        let message_bus = Arc::new(MessageBusStub::with_ordered_responses(test_case.ordered_responses.clone()));

        let client = Client::stubbed(message_bus.clone(), server_versions::BOND_ISSUERID);
        let result = client.matching_symbols(test_case.pattern).await;

        assert_eq!(request_message_count(&message_bus), 1);
        assert_request(
            &message_bus,
            0,
            &matching_symbols_request().request_id(TEST_REQ_ID_FIRST).pattern(test_case.pattern),
        );

        assert!(result.is_ok(), "Test '{}' failed: {:?}", test_case.name, result.err());
        let symbols = result.unwrap();
        let types: Vec<_> = symbols.into_iter().map(|s| s.derivative_security_types).collect();
        assert_eq!(types, test_case.expected_derivative_security_types, "Test '{}'", test_case.name);
    }
}

#[tokio::test]
async fn market_rule() {
    for test_case in market_rule_test_cases() {
        let message_bus = Arc::new(MessageBusStub::with_ordered_responses(test_case.ordered_responses.clone()));

        let client = Client::stubbed(message_bus.clone(), server_versions::MARKET_RULES);
        let result = client.market_rule(test_case.market_rule_id).await;

        assert_eq!(request_message_count(&message_bus), 1);
        assert_request(&message_bus, 0, &market_rule_request().market_rule_id(test_case.market_rule_id));

        assert!(result.is_ok(), "Test '{}' failed: {:?}", test_case.name, result.err());
        let rule = result.unwrap();
        assert_eq!(
            rule.price_increments.len(),
            test_case.expected_price_increments,
            "Test '{}' price increments mismatch",
            test_case.name
        );
    }
}

#[tokio::test]
async fn smart_components() {
    for test_case in smart_components_test_cases() {
        let message_bus = Arc::new(MessageBusStub::with_ordered_responses(test_case.ordered_responses.clone()));

        let client = Client::stubbed(message_bus.clone(), server_versions::REQ_SMART_COMPONENTS);
        let result = client.smart_components(test_case.bbo_exchange).await;

        assert_eq!(request_message_count(&message_bus), 1);
        assert_request(
            &message_bus,
            0,
            &smart_components_request()
                .request_id(TEST_REQ_ID_FIRST)
                .bbo_exchange(test_case.bbo_exchange),
        );

        assert!(result.is_ok(), "Test '{}' failed: {:?}", test_case.name, result.err());
        let components = result.unwrap();
        assert_eq!(components.len(), test_case.expected_count, "Test '{}' count mismatch", test_case.name);

        if let Some((bit, exch, letter)) = test_case.expected_first {
            let first = &components[0];
            assert_eq!(first.bit_number, bit, "Test '{}' bit_number", test_case.name);
            assert_eq!(first.exchange, exch, "Test '{}' exchange", test_case.name);
            assert_eq!(first.exchange_letter, letter, "Test '{}' exchange_letter", test_case.name);
        }
    }
}

#[tokio::test]
async fn option_calculations() {
    for test_case in option_calculation_test_cases() {
        let message_bus = Arc::new(MessageBusStub::with_ordered_responses(test_case.ordered_responses.clone()));

        let client = Client::stubbed(message_bus.clone(), server_versions::REQ_CALC_OPTION_PRICE);

        let result = if let Some(volatility) = test_case.volatility {
            let res = client
                .calculate_option_price(&test_case.contract, volatility, test_case.underlying_price)
                .await;
            assert_request(
                &message_bus,
                0,
                &calculate_option_price_request()
                    .request_id(TEST_REQ_ID_FIRST)
                    .contract(&test_case.contract)
                    .volatility(volatility)
                    .underlying_price(test_case.underlying_price),
            );
            res
        } else if let Some(option_price) = test_case.option_price {
            let res = client
                .calculate_implied_volatility(&test_case.contract, option_price, test_case.underlying_price)
                .await;
            assert_request(
                &message_bus,
                0,
                &calculate_implied_volatility_request()
                    .request_id(TEST_REQ_ID_FIRST)
                    .contract(&test_case.contract)
                    .option_price(option_price)
                    .underlying_price(test_case.underlying_price),
            );
            res
        } else {
            panic!("Test case must have either volatility or option_price");
        };

        assert_eq!(request_message_count(&message_bus), 1);

        assert!(result.is_ok(), "Test '{}' failed: {:?}", test_case.name, result.err());
        let computation = result.unwrap();
        assert_eq!(
            computation.option_price,
            Some(test_case.expected_price),
            "Test '{}' price mismatch",
            test_case.name
        );
        assert_eq!(
            computation.delta,
            Some(test_case.expected_delta),
            "Test '{}' delta mismatch",
            test_case.name
        );
    }
}

/// `Instant + Duration::MAX` overflows; `fetch` then waits with no deadline.
#[tokio::test]
async fn option_chain_fetch_accepts_an_unrepresentable_timeout() {
    let test_case = option_chain_test_cases().into_iter().next().expect("a case");
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(test_case.ordered_responses.clone()));
    let client = Client::stubbed(message_bus.clone(), server_versions::SEC_DEF_OPT_PARAMS_REQ).with_one_shot_timeout(std::time::Duration::MAX);

    let chains = client
        .option_chain(test_case.symbol, test_case.security_type.clone(), test_case.contract_id)
        .fetch()
        .await
        .expect("a wait past the clock's range is unbounded, not a panic");

    assert_eq!(chains.len(), test_case.expected_count);
    assert_eq!(request_message_count(&message_bus), 1);
}

#[tokio::test]
async fn option_chain() {
    for test_case in option_chain_test_cases() {
        let message_bus = Arc::new(MessageBusStub::with_ordered_responses(test_case.ordered_responses.clone()));

        let client = Client::stubbed(message_bus.clone(), server_versions::SEC_DEF_OPT_PARAMS_REQ);
        let builder = match test_case.fut_fop_exchange {
            Some(exchange) => {
                // `futures_option_chain` always sends FUT; the table must agree.
                assert_eq!(test_case.security_type, SecurityType::Future, "Test '{}'", test_case.name);
                client.futures_option_chain(test_case.symbol, test_case.contract_id, exchange)
            }
            None => client.option_chain(test_case.symbol, test_case.security_type.clone(), test_case.contract_id),
        };
        let result = builder.subscribe().await;

        assert_eq!(request_message_count(&message_bus), 1);
        assert_request(
            &message_bus,
            0,
            &option_chain_request()
                .request_id(TEST_REQ_ID_FIRST)
                .symbol(test_case.symbol)
                .fut_fop_exchange(test_case.fut_fop_exchange)
                .security_type(test_case.security_type.clone())
                .contract_id(test_case.contract_id),
        );

        assert!(result.is_ok(), "Test '{}' failed: {:?}", test_case.name, result.err());
        let mut subscription = result.unwrap();

        let mut count = 0;
        while subscription.next().await.is_some() {
            count += 1;
        }
        assert_eq!(count, test_case.expected_count, "Test '{}' count mismatch", test_case.name);
    }
}

#[tokio::test]
async fn stream_decoders() {
    for test_case in stream_decoder_test_cases() {
        let message = test_case.message.clone();

        match &test_case.expected_result {
            StreamDecoderResult::OptionComputation { price, delta } => {
                let result =
                    OneShot::<OptionPriceRequest>::decode(&DecoderContext::new(server_versions::SIZE_RULES), &message).map(OneShot::into_inner);
                assert!(result.is_ok(), "Test '{}' failed: {:?}", test_case.name, result.err());
                let computation = result.unwrap();
                assert_eq!(computation.option_price, Some(*price), "Test '{}' price mismatch", test_case.name);
                assert_eq!(computation.delta, Some(*delta), "Test '{}' delta mismatch", test_case.name);
            }
            StreamDecoderResult::OptionChain { exchange, underlying_conid } => {
                let result = OptionChain::decode(&DecoderContext::new(server_versions::SIZE_RULES), &message);
                assert!(result.is_ok(), "Test '{}' failed: {:?}", test_case.name, result.err());
                let chain = result.unwrap();
                assert_eq!(chain.exchange, *exchange, "Test '{}' exchange mismatch", test_case.name);
                assert_eq!(
                    chain.underlying_contract_id, *underlying_conid,
                    "Test '{}' conid mismatch",
                    test_case.name
                );
            }
            StreamDecoderResult::Error(expected_error) => {
                if test_case.name == "option chain end of stream" {
                    let result = OptionChain::decode(&DecoderContext::new(server_versions::SIZE_RULES), &message);
                    assert!(result.is_err(), "Test '{}' should have failed", test_case.name);
                    assert!(
                        format!("{:?}", result.err()).contains(expected_error),
                        "Test '{}' wrong error",
                        test_case.name
                    );
                } else {
                    let opt_result = OneShot::<OptionPriceRequest>::decode(&DecoderContext::new(server_versions::SIZE_RULES), &message.clone())
                        .map(OneShot::into_inner);
                    let chain_result = OptionChain::decode(&DecoderContext::new(server_versions::SIZE_RULES), &message);
                    assert!(
                        opt_result.is_err() && chain_result.is_err(),
                        "Test '{}' should have failed",
                        test_case.name
                    );
                }
            }
        }
    }
}

#[tokio::test]
async fn cancel_messages() {
    for test_case in cancel_message_test_cases() {
        let result = (test_case.cancel)(test_case.request_id);

        match &test_case.expected_msg_id {
            Ok(expected_id) => {
                assert!(result.is_ok(), "Test '{}' failed: {:?}", test_case.name, result.err());
                let bytes = result.unwrap().expect("type has a cancel");
                let msg_id = i32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                assert_eq!(msg_id, *expected_id, "Test '{}' message id mismatch", test_case.name);
            }
            Err(expected_error) => {
                assert!(result.is_err(), "Test '{}' should have failed", test_case.name);
                let error_msg = format!("{:?}", result.err());
                assert!(
                    error_msg.contains(expected_error),
                    "Test '{}' error should contain '{}', got '{}'",
                    test_case.name,
                    expected_error,
                    error_msg
                );
            }
        }
    }
}

#[tokio::test]
async fn request_stock_contract_details() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![
        proto_response(
            IncomingMessages::ContractData,
            contract_data()
                .request_id(9001)
                .contract_id(76792991)
                .symbol("TSLA")
                .security_type("STK")
                .exchange("SMART")
                .currency("USD")
                .local_symbol("TSLA")
                .trading_class("NMS")
                .market_name("NMS")
                .long_name("TESLA INC")
                .primary_exchange("NASDAQ")
                .stock_type("COMMON")
                .encode_proto(),
        ),
        proto_response(
            IncomingMessages::ContractData,
            contract_data()
                .request_id(9001)
                .contract_id(76792991)
                .symbol("TSLA")
                .security_type("STK")
                .exchange("AMEX")
                .currency("USD")
                .local_symbol("TSLA")
                .trading_class("NMS")
                .market_name("NMS")
                .long_name("TESLA INC")
                .primary_exchange("NASDAQ")
                .stock_type("COMMON")
                .encode_proto(),
        ),
        text_response("52|1|9001|"),
    ]));

    let client = Client::stubbed(message_bus.clone(), server_versions::SIZE_RULES);

    let contract = Contract::stock("TSLA").build();

    let results = client.contract_details(&contract).fetch().await;

    assert_eq!(request_message_count(&message_bus), 1);
    assert_request(
        &message_bus,
        0,
        &contract_data_request().request_id(TEST_REQ_ID_FIRST).contract(&contract),
    );

    assert!(results.is_ok(), "failed to encode request: {:?}", results.err());

    let contracts: Vec<ContractDetails> = results.unwrap();
    assert_eq!(2, contracts.len());

    assert_eq!(contracts[0].contract.exchange, Exchange::from("SMART"));
    assert_eq!(contracts[1].contract.exchange, Exchange::from("AMEX"));

    assert_eq!(contracts[0].contract.symbol, Symbol::from("TSLA"));
    assert_eq!(contracts[0].contract.security_type, Some(SecurityType::Stock));
    assert_eq!(contracts[0].contract.currency, Currency::from("USD"));
    assert_eq!(contracts[0].contract.contract_id, 76792991);
    assert_eq!(contracts[0].contract.primary_exchange, Exchange::from("NASDAQ"));
    assert_eq!(contracts[0].long_name, "TESLA INC");
    assert_eq!(contracts[0].stock_type, "COMMON");
    assert_eq!(contracts[0].min_size, Some(1.0));
    assert_eq!(contracts[0].size_increment, Some(1.0));
    assert_eq!(contracts[0].suggested_size_increment, Some(100.0));
}

#[tokio::test]
async fn request_future_contract_details() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![
        proto_response(
            IncomingMessages::ContractData,
            contract_data()
                .request_id(9000)
                .contract_id(620731015)
                .symbol("ES")
                .security_type("FUT")
                .last_trade_date_or_contract_month("20250620")
                .multiplier(Some(50.0))
                .exchange("CME")
                .currency("USD")
                .local_symbol("ESM5")
                .trading_class("ES")
                .market_name("ES")
                .min_tick("0.25")
                .long_name("E-mini S&P 500")
                .encode_proto(),
        ),
        text_response("52|1|9000|"),
    ]));

    let client = Client::stubbed(message_bus.clone(), server_versions::SIZE_RULES);

    // Create a future contract
    let contract = Contract {
        symbol: Symbol::from("ES"),
        security_type: Some(SecurityType::Future),
        exchange: Exchange::from("CME"),
        currency: Currency::from("USD"),
        last_trade_date_or_contract_month: Some("202506".parse().unwrap()),
        ..Default::default()
    };

    let results = client.contract_details(&contract).fetch().await;
    assert!(results.is_ok(), "failed to encode request: {:?}", results.err());

    assert_eq!(request_message_count(&message_bus), 1);
    assert_request(
        &message_bus,
        0,
        &contract_data_request().request_id(TEST_REQ_ID_FIRST).contract(&contract),
    );

    let contracts: Vec<ContractDetails> = results.unwrap();
    assert_eq!(1, contracts.len());

    assert_eq!(contracts[0].contract.symbol, Symbol::from("ES"));
    assert_eq!(contracts[0].contract.security_type, Some(SecurityType::Future));
    assert_eq!(contracts[0].contract.exchange, Exchange::from("CME"));
    assert_eq!(contracts[0].contract.currency, Currency::from("USD"));
    assert_eq!(contracts[0].contract.contract_id, 620731015);
    assert_eq!(contracts[0].contract.local_symbol, "ESM5");
    assert_eq!(contracts[0].long_name, "E-mini S&P 500");
    assert_eq!(contracts[0].contract.multiplier, Some(50.0));
    assert_eq!(contracts[0].min_tick, 0.25);
}

#[tokio::test]
async fn contract_details_returns_server_error() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![proto_error_response(
        9000,
        200,
        "No security definition found",
    )]));
    let client = Client::stubbed(message_bus, server_versions::SIZE_RULES);
    let contract = Contract::stock("INVALID").build();

    let err = client.contract_details(&contract).fetch().await.unwrap_err();
    assert_tws_error_message(err, 200, "No security definition found");
}

#[tokio::test]
async fn contract_details_skips_undeclared_message() {
    // Skipped as undeclared by the subscription; the stub then closes.
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![text_response("79|9000|0|")]));
    let client = Client::stubbed(message_bus, server_versions::SIZE_RULES);
    let contract = Contract::stock("AAPL").build();

    let err = client.contract_details(&contract).fetch().await.unwrap_err();
    assert!(matches!(err, crate::Error::UnexpectedEndOfStream), "got {err:?}");
}

#[tokio::test]
async fn contract_details_returns_unexpected_end_of_stream() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![]));
    let client = Client::stubbed(message_bus, server_versions::SIZE_RULES);
    let contract = Contract::stock("AAPL").build();

    let err = client.contract_details(&contract).fetch().await.unwrap_err();
    assert!(matches!(err, crate::Error::UnexpectedEndOfStream), "got {err:?}");
}

#[tokio::test]
async fn matching_symbols_returns_server_error() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![proto_error_response(
        9000,
        321,
        "invalid pattern",
    )]));
    let client = Client::stubbed(message_bus, server_versions::BOND_ISSUERID);

    // The TWS error itself, not a generic UnexpectedResponse: the dispatcher
    // classifies error frames, so `matching_symbols` receives `Some(Err(_))`.
    let err = client.matching_symbols("???").await.unwrap_err();
    assert_tws_error_message(err, 321, "invalid pattern");
}

#[tokio::test]
async fn matching_symbols_rejects_unexpected_message() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![text_response("10|9000|")]));
    let client = Client::stubbed(message_bus, server_versions::BOND_ISSUERID);

    let err = client.matching_symbols("AAPL").await.unwrap_err();
    assert!(matches!(err, crate::Error::UnexpectedResponse(_)), "got {err:?}");
}

#[tokio::test]
async fn matching_symbols_returns_empty_on_closed_stream() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![]));
    let client = Client::stubbed(message_bus, server_versions::BOND_ISSUERID);

    let symbols = client.matching_symbols("AAPL").await.expect("ok on empty stream");
    assert!(symbols.is_empty());
}

#[tokio::test]
async fn market_rule_returns_eof_on_empty_stream() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![]));
    let client = Client::stubbed(message_bus, server_versions::MARKET_RULES);

    let err = client.market_rule(26).await.unwrap_err();
    assert!(matches!(err, crate::Error::UnexpectedEndOfStream), "got {err:?}");
}

#[tokio::test]
async fn market_rule_skips_another_rule_ids_frame() {
    use crate::testdata::builders::contracts::market_rule;

    // A concurrent market_rule(239) was answered first; every live
    // market_rule receives that frame too.
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![
        proto_response(IncomingMessages::MarketRule, market_rule(239).increment(0.0, 0.05).encode_proto()),
        proto_response(IncomingMessages::MarketRule, market_rule(26).increment(0.0, 0.01).encode_proto()),
    ]));
    let client = Client::stubbed(message_bus.clone(), server_versions::MARKET_RULES);

    let rule = client.market_rule(26).await.expect("market_rule failed");
    assert_eq!(rule.market_rule_id, 26);
    assert_eq!(rule.price_increments.len(), 1);
    assert_eq!(rule.price_increments[0].increment, 0.01);
    assert_eq!(request_message_count(&message_bus), 1);
}

#[tokio::test]
async fn calculate_option_price_returns_eof_on_empty_stream() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![]));
    let client = Client::stubbed(message_bus, server_versions::REQ_CALC_OPTION_PRICE);
    let contract = Contract::option("AAPL", ExpirationDate::new(2023, 12, 15).unwrap(), 150.0, OptionRight::Call);

    let err = client.calculate_option_price(&contract, 0.25, 155.0).await.unwrap_err();
    assert!(matches!(err, crate::Error::UnexpectedEndOfStream), "got {err:?}");
}

#[tokio::test]
async fn calculate_implied_volatility_returns_eof_on_empty_stream() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![]));
    let client = Client::stubbed(message_bus, server_versions::REQ_CALC_IMPLIED_VOLAT);
    let contract = Contract::option("AAPL", ExpirationDate::new(2023, 12, 15).unwrap(), 150.0, OptionRight::Call);

    let err = client.calculate_implied_volatility(&contract, 8.5, 155.0).await.unwrap_err();
    assert!(matches!(err, crate::Error::UnexpectedEndOfStream), "got {err:?}");
}

// ---- contract_details(..).subscribe() -----------------------------------

fn detail_row(contract_id: i32) -> crate::messages::ResponseMessage {
    proto_response(
        IncomingMessages::ContractData,
        contract_data()
            .request_id(TEST_REQ_ID_FIRST)
            .contract_id(contract_id)
            .symbol("AAPL")
            .encode_proto(),
    )
}

fn stream_client(responses: Vec<crate::messages::ResponseMessage>, server_version: i32) -> (Client, Arc<MessageBusStub>) {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(responses));
    (Client::stubbed(message_bus.clone(), server_version), message_bus)
}

/// Drop's cancel is spawned on the bus runtime; wait for it to land.
async fn wait_for_requests(message_bus: &MessageBusStub, count: usize) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while request_message_count(message_bus) < count && std::time::Instant::now() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(1)).await;
    }
}

#[tokio::test]
async fn contract_details_subscribe_request_id_known_before_send() {
    let (client, message_bus) = stream_client(
        vec![proto_response(
            IncomingMessages::ContractDataEnd,
            contract_data_end().request_id(TEST_REQ_ID_FIRST).encode_proto(),
        )],
        server_versions::CANCEL_CONTRACT_DATA,
    );
    let contract = Contract::stock("AAPL").build();

    let request = client.contract_details(&contract);
    let request_id = request.request_id();
    assert_eq!(request_message_count(&message_bus), 0, "building the request sends nothing");

    let _subscription = request.subscribe().await.expect("subscribe failed");
    assert_eq!(request_message_count(&message_bus), 1);
    assert_request(&message_bus, 0, &contract_data_request().request_id(request_id).contract(&contract));
}

#[tokio::test]
async fn contract_details_subscribe_unsent_builder_sends_nothing() {
    let (client, message_bus) = stream_client(vec![], server_versions::CANCEL_CONTRACT_DATA);
    let contract = Contract::stock("AAPL").build();

    let first = client.contract_details(&contract).request_id();
    let second = client.contract_details(&contract).request_id();

    assert!(second > first, "a dropped builder skips its id");
    assert_eq!(request_message_count(&message_bus), 0);
}

#[tokio::test]
async fn contract_details_subscribe_yields_rows_then_ends_without_cancel() {
    let (client, message_bus) = stream_client(
        vec![
            detail_row(1),
            detail_row(2),
            proto_response(
                IncomingMessages::ContractDataEnd,
                contract_data_end().request_id(TEST_REQ_ID_FIRST).encode_proto(),
            ),
        ],
        server_versions::CANCEL_CONTRACT_DATA,
    );
    let contract = Contract::stock("AAPL").build();

    let mut subscription = client.contract_details(&contract).subscribe().await.unwrap();
    let mut ids = Vec::new();
    while let Some(item) = subscription.next().await {
        match item.expect("row") {
            SubscriptionItem::Data(details) => ids.push(details.contract.contract_id),
            SubscriptionItem::Notice(notice) => panic!("unexpected notice {notice:?}"),
            SubscriptionItem::Gap(gap) => panic!("unexpected gap {gap:?}"),
        }
    }
    assert_eq!(ids, vec![1, 2]);

    drop(subscription);
    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    assert_eq!(request_message_count(&message_bus), 1, "no cancel after ContractDataEnd");
}

/// One `ContractData` row with tag 4 in the gateway's "UTC format", then the end marker.
fn utc_last_trade_rows() -> Vec<crate::messages::ResponseMessage> {
    vec![
        proto_response(
            IncomingMessages::ContractData,
            contract_data()
                .request_id(TEST_REQ_ID_FIRST)
                .contract_id(932)
                .security_type("FUT")
                .last_trade_date_or_contract_month("20261214-15:16:00")
                .time_zone_id("US/Central")
                .encode_proto(),
        ),
        proto_response(
            IncomingMessages::ContractDataEnd,
            contract_data_end().request_id(TEST_REQ_ID_FIRST).encode_proto(),
        ),
    ]
}

#[tokio::test]
async fn contract_details_fetch_with_last_trade_keeps_utc_rendering() {
    let (client, message_bus) = stream_client(utc_last_trade_rows(), server_versions::CANCEL_CONTRACT_DATA);
    let contract = Contract::futures("EUR").on_exchange("CME").any_month().build();

    let rows = client.contract_details(&contract).fetch_with_last_trade().await.unwrap();
    let [row] = rows.as_slice() else {
        panic!("expected exactly one contract-details row, got {rows:?}");
    };

    assert_eq!(row.details.contract.contract_id, 932);
    assert_eq!(row.details.last_trade_time, Some(time::macros::time!(15:16)));
    assert_eq!(row.details.time_zone_id, "US/Central");
    assert_eq!(row.last_trade, Some(crate::WireTime::Utc(time::macros::datetime!(2026-12-14 15:16 UTC))));
    assert_eq!(request_message_count(&message_bus), 1);
}

#[tokio::test]
async fn contract_details_subscribe_with_last_trade_keeps_utc_rendering() {
    let (client, message_bus) = stream_client(utc_last_trade_rows(), server_versions::CANCEL_CONTRACT_DATA);
    let contract = Contract::futures("EUR").on_exchange("CME").any_month().build();

    let mut subscription = client.contract_details(&contract).subscribe_with_last_trade().await.unwrap();
    let Some(Ok(SubscriptionItem::Data(row))) = subscription.next().await else {
        panic!("expected a contract-details row");
    };
    assert!(subscription.next().await.is_none());

    assert_eq!(row.details.contract.contract_id, 932);
    assert_eq!(row.details.last_trade_time, Some(time::macros::time!(15:16)));
    assert_eq!(row.details.time_zone_id, "US/Central");
    assert_eq!(row.last_trade, Some(crate::WireTime::Utc(time::macros::datetime!(2026-12-14 15:16 UTC))));
    assert_eq!(request_message_count(&message_bus), 1);
}

#[tokio::test]
async fn contract_details_subscribe_early_drop_cancels() {
    let (client, message_bus) = stream_client(vec![detail_row(1), detail_row(2), detail_row(3)], server_versions::CANCEL_CONTRACT_DATA);
    let contract = Contract::stock("AAPL").build();

    let mut subscription = client.contract_details(&contract).subscribe().await.unwrap();
    let request_id = subscription.request_id().expect("request id");
    assert!(matches!(subscription.next().await, Some(Ok(SubscriptionItem::Data(_)))));
    drop(subscription);

    wait_for_requests(&message_bus, 2).await;
    assert_eq!(request_message_count(&message_bus), 2);
    assert_request(&message_bus, 1, &cancel_contract_data_request().request_id(request_id));
}

#[tokio::test]
async fn contract_details_subscribe_early_drop_on_old_server_sends_no_cancel() {
    let (client, message_bus) = stream_client(vec![detail_row(1), detail_row(2)], server_versions::CANCEL_CONTRACT_DATA - 1);
    let contract = Contract::stock("AAPL").build();

    let mut subscription = client.contract_details(&contract).subscribe().await.unwrap();
    assert!(matches!(subscription.next().await, Some(Ok(SubscriptionItem::Data(_)))));
    drop(subscription);

    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    assert_eq!(request_message_count(&message_bus), 1, "no native cancel below server 215");
}

#[tokio::test]
async fn contract_details_subscribe_surfaces_no_definition_error() {
    let (client, _message_bus) = stream_client(
        vec![proto_error_response(TEST_REQ_ID_FIRST, 200, "No security definition found")],
        server_versions::CANCEL_CONTRACT_DATA,
    );
    let contract = Contract::stock("INVALID").build();

    let mut subscription = client.contract_details(&contract).subscribe().await.unwrap();
    let err = subscription.next().await.expect("an item").unwrap_err();
    assert_tws_error_message(err, 200, "No security definition found");
    assert!(subscription.next().await.is_none());
}

#[tokio::test]
async fn contract_details_writes_no_cancel_after_end() {
    let (client, message_bus) = stream_client(
        vec![
            detail_row(1),
            proto_response(
                IncomingMessages::ContractDataEnd,
                contract_data_end().request_id(TEST_REQ_ID_FIRST).encode_proto(),
            ),
        ],
        server_versions::CANCEL_CONTRACT_DATA,
    );

    let details = client.contract_details(&Contract::stock("AAPL").build()).fetch().await.unwrap();

    assert_eq!(details.len(), 1);
    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    assert_eq!(request_message_count(&message_bus), 1, "only the request");
}

#[tokio::test]
async fn contract_details_cancels_after_tws_error() {
    // Like any subscription dropped after an error, the collector writes the
    // native cancel; main's send_raw path wrote nothing.
    let (client, message_bus) = stream_client(
        vec![proto_error_response(TEST_REQ_ID_FIRST, 200, "No security definition found")],
        server_versions::CANCEL_CONTRACT_DATA,
    );

    let err = client.contract_details(&Contract::stock("INVALID").build()).fetch().await.unwrap_err();

    assert_tws_error_message(err, 200, "No security definition found");
    wait_for_requests(&message_bus, 2).await;
    assert_eq!(request_message_count(&message_bus), 2);
    assert_request(&message_bus, 1, &cancel_contract_data_request().request_id(TEST_REQ_ID_FIRST));
}

/// TWS has left contract-details requests unanswered with no error: the
/// client's one_shot_timeout ends the wait and cancels the request at TWS.
#[tokio::test(start_paused = true)]
async fn contract_details_times_out_at_the_one_shot_timeout() {
    let cancel_version = server_versions::CANCEL_CONTRACT_DATA;
    for (version, count) in [(cancel_version - 1, 1), (cancel_version, 2)] {
        let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![]).keeping_channels_open());
        let client = Client::stubbed(message_bus.clone(), version).with_one_shot_timeout(std::time::Duration::from_millis(50));

        let fetched = tokio::time::timeout(
            std::time::Duration::from_secs(1),
            client.contract_details(&Contract::stock("AAPL").build()).fetch(),
        )
        .await;

        assert!(matches!(fetched, Ok(Err(Error::Timeout))), "server {version}: got {fetched:?}");
        tokio::task::yield_now().await;
        wait_for_requests(&message_bus, count).await;
        assert_eq!(request_message_count(&message_bus), count, "server {version}");
        if version == cancel_version {
            assert_request(&message_bus, 1, &cancel_contract_data_request().request_id(TEST_REQ_ID_FIRST));
        }
    }
}

/// Without a caller-set one_shot_timeout neither default bound applies: a
/// large reply can take longer than any bound the library could pick.
#[tokio::test(start_paused = true)]
async fn contract_details_without_a_set_timeout_waits_past_the_default_bounds() {
    let wait = crate::common::request_helpers::DOWNLOAD_ONE_SHOT_TIMEOUT * 2;
    for unbounded in [false, true] {
        let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![]).keeping_channels_open());
        let client = Client::stubbed(message_bus.clone(), server_versions::CANCEL_CONTRACT_DATA);
        let client = if unbounded { client.without_one_shot_timeout() } else { client };

        let fetched = tokio::time::timeout(wait, client.contract_details(&Contract::stock("AAPL").build()).fetch()).await;

        assert!(fetched.is_err(), "no_one_shot_timeout {unbounded}: fetch ended with {fetched:?}");
    }
}

#[tokio::test]
async fn contract_details_within_the_one_shot_timeout_returns_every_row() {
    // `Duration::MAX` is past the clock's range: no deadline, not a panic.
    for timeout in [std::time::Duration::from_secs(5), std::time::Duration::MAX] {
        let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![
            detail_row(1),
            detail_row(2),
            proto_response(
                IncomingMessages::ContractDataEnd,
                contract_data_end().request_id(TEST_REQ_ID_FIRST).encode_proto(),
            ),
        ]));
        let client = Client::stubbed(message_bus.clone(), server_versions::CANCEL_CONTRACT_DATA).with_one_shot_timeout(timeout);

        let details = client.contract_details(&Contract::stock("AAPL").build()).fetch().await.unwrap();

        let ids: Vec<i32> = details.iter().map(|d| d.contract.contract_id).collect();
        assert_eq!(ids, vec![1, 2], "{timeout:?}");
        assert_eq!(request_message_count(&message_bus), 1, "{timeout:?}: no cancel after ContractDataEnd");
    }
}

// ---- buffer_limit ----------------------------------------------------------

#[tokio::test]
async fn contract_details_subscribe_buffer_limit_reaches_the_bus() {
    let (client, message_bus) = stream_client(
        vec![proto_response(
            IncomingMessages::ContractDataEnd,
            contract_data_end().request_id(TEST_REQ_ID_FIRST).encode_proto(),
        )],
        server_versions::CANCEL_CONTRACT_DATA,
    );
    let contract = Contract::stock("AAPL").build();

    let _bounded = client.contract_details(&contract).buffer_limit(64).subscribe().await.unwrap();
    let _unbounded = client.contract_details(&contract).subscribe().await.unwrap();

    assert_eq!(
        *message_bus.buffer_limits.read().unwrap(),
        vec![64],
        "only the bounded request carries a limit"
    );
    assert_eq!(request_message_count(&message_bus), 2);
}

// ---- option_chain request id + buffer_limit --------------------------------

#[tokio::test]
async fn option_chain_request_id_known_before_send() {
    let (client, message_bus) = stream_client(vec![], server_versions::SEC_DEF_OPT_PARAMS_REQ);

    let request = client.option_chain("AAPL", SecurityType::Stock, 265598);
    let request_id = request.request_id();
    assert_eq!(request_message_count(&message_bus), 0, "building the request sends nothing");

    let _subscription = request.subscribe().await.expect("subscribe failed");
    assert_eq!(request_message_count(&message_bus), 1);
    assert_request(
        &message_bus,
        0,
        &option_chain_request()
            .request_id(request_id)
            .symbol("AAPL")
            .fut_fop_exchange(None)
            .security_type(SecurityType::Stock)
            .contract_id(265598),
    );
}

#[tokio::test]
async fn option_chain_buffer_limit_reaches_the_bus() {
    let (client, message_bus) = stream_client(vec![], server_versions::SEC_DEF_OPT_PARAMS_REQ);

    let _bounded = client
        .option_chain("AAPL", SecurityType::Stock, 265598)
        .buffer_limit(8)
        .subscribe()
        .await
        .unwrap();
    let _unbounded = client.option_chain("AAPL", SecurityType::Stock, 265598).subscribe().await.unwrap();
    let rejected = client.option_chain("AAPL", SecurityType::Stock, 265598).buffer_limit(0).subscribe().await;

    assert!(matches!(rejected, Err(crate::Error::InvalidArgument(_))));
    assert_eq!(
        *message_bus.buffer_limits.read().unwrap(),
        vec![8],
        "only the bounded request carries a limit"
    );
    assert_eq!(request_message_count(&message_bus), 2, "the rejected request sends nothing");
}

#[tokio::test]
async fn option_chain_fetch_collects_to_end() {
    for test_case in option_chain_test_cases() {
        let message_bus = Arc::new(MessageBusStub::with_ordered_responses(test_case.ordered_responses.clone()));
        let client = Client::stubbed(message_bus.clone(), server_versions::SEC_DEF_OPT_PARAMS_REQ);

        // Owned strings, which `impl Into<Symbol>` / `impl Into<Exchange>` take.
        let builder = match test_case.fut_fop_exchange {
            Some(exchange) => {
                // `futures_option_chain` always sends FUT; the table must agree.
                assert_eq!(test_case.security_type, SecurityType::Future, "Test '{}'", test_case.name);
                client.futures_option_chain(test_case.symbol.to_string(), test_case.contract_id, exchange.to_string())
            }
            None => client.option_chain(test_case.symbol.to_string(), test_case.security_type.clone(), test_case.contract_id),
        };
        let chains = builder.fetch().await.unwrap_or_else(|e| panic!("Test '{}' failed: {e}", test_case.name));

        assert_eq!(chains.len(), test_case.expected_count, "Test '{}' count mismatch", test_case.name);
        assert_request(
            &message_bus,
            0,
            &option_chain_request()
                .request_id(TEST_REQ_ID_FIRST)
                .symbol(test_case.symbol)
                .fut_fop_exchange(test_case.fut_fop_exchange)
                .security_type(test_case.security_type.clone())
                .contract_id(test_case.contract_id),
        );
    }
}

#[tokio::test]
async fn option_chain_fetch_times_out_without_end_marker() {
    // The first chain, then silence: no end marker before the one-shot bound.
    let chain = option_chain_test_cases().remove(0).ordered_responses.remove(0);
    let bus = Arc::new(MessageBusStub::with_ordered_responses(vec![chain]).keeping_channels_open());
    let client = Client::stubbed(bus, server_versions::SEC_DEF_OPT_PARAMS_REQ).with_one_shot_timeout(std::time::Duration::from_millis(20));

    let result = client.option_chain("AAPL", SecurityType::Stock, 265598).fetch().await;
    assert!(matches!(result, Err(crate::Error::Timeout)), "{result:?}");
}

/// `option_chain` can't send the exchange a futures underlying needs, so TWS would answer
/// 321; both terminals refuse it before writing.
#[tokio::test]
async fn option_chain_for_a_future_returns_invalid_argument_and_sends_nothing() {
    let message_bus = Arc::new(MessageBusStub::default());
    let client = Client::stubbed(message_bus.clone(), server_versions::SEC_DEF_OPT_PARAMS_REQ);

    let subscribed = client.option_chain("ES", SecurityType::Future, 495512563).subscribe().await;
    assert!(
        matches!(&subscribed, Err(Error::InvalidArgument(m)) if m.contains("futures_option_chain")),
        "subscribe: {:?}",
        subscribed.err()
    );
    let fetched = client.option_chain("ES", SecurityType::Future, 495512563).fetch().await;
    assert!(
        matches!(&fetched, Err(Error::InvalidArgument(m)) if m.contains("futures_option_chain")),
        "fetch: {:?}",
        fetched.err()
    );
    assert_eq!(request_message_count(&message_bus), 0, "a refused request was written");
}

/// An empty exchange gets the same 321 from TWS as none; both terminals refuse it.
#[tokio::test]
async fn futures_option_chain_with_empty_exchange_returns_validation_error_and_sends_nothing() {
    let message_bus = Arc::new(MessageBusStub::default());
    let client = Client::stubbed(message_bus.clone(), server_versions::SEC_DEF_OPT_PARAMS_REQ);

    let subscribed = client.futures_option_chain("ES", 495512563, "").subscribe().await;
    assert!(
        matches!(&subscribed, Err(Error::Validation(crate::builder::ValidationError::InvalidField { field, .. })) if field.contains("exchange")),
        "subscribe: {:?}",
        subscribed.err()
    );
    let fetched = client.futures_option_chain("ES", 495512563, "").fetch().await;
    assert!(matches!(&fetched, Err(Error::Validation(_))), "fetch: {:?}", fetched.err());
    assert_eq!(request_message_count(&message_bus), 0, "a refused request was written");
}

#[tokio::test]
async fn option_chain_takes_references_to_newtypes() {
    let message_bus = Arc::new(MessageBusStub::default());
    let client = Client::stubbed(message_bus, server_versions::SEC_DEF_OPT_PARAMS_REQ);
    let stock = crate::contracts::Symbol::from("AAPL");
    let future = crate::contracts::Symbol::from("ES");
    let exchange = crate::contracts::Exchange::from("CME");

    assert!(client.option_chain(&stock, SecurityType::Stock, 265598).subscribe().await.is_ok());
    assert!(client.futures_option_chain(&future, 495512563, &exchange).subscribe().await.is_ok());
}

#[tokio::test]
async fn contract_details_out_of_range_buffer_limit_sends_nothing() {
    let limits = [0, crate::subscriptions::MAX_BUFFER_LIMIT + 1];
    let contract = Contract::stock("AAPL").build();

    for limit in limits {
        for terminal in ["fetch", "subscribe"] {
            let (client, message_bus) = stream_client(vec![], server_versions::CANCEL_CONTRACT_DATA);
            let builder = client.contract_details(&contract).buffer_limit(limit);
            let err = match terminal {
                "fetch" => builder.fetch().await.unwrap_err(),
                _ => builder.subscribe().await.err().expect("subscribe accepted an out-of-range limit"),
            };

            assert!(matches!(err, crate::Error::InvalidArgument(_)), "{terminal} with limit {limit}: {err:?}");
            assert_eq!(request_message_count(&message_bus), 0, "{terminal} with limit {limit} sent a request");
        }
    }
}

/// TWS answers any BAG with 321; both terminals refuse it before writing.
#[tokio::test]
async fn contract_details_for_a_bag_returns_invalid_argument_and_sends_nothing() {
    for (name, contract) in bag_contract_cases() {
        for terminal in ["fetch", "subscribe"] {
            let (client, message_bus) = stream_client(vec![], server_versions::CANCEL_CONTRACT_DATA);
            let builder = client.contract_details(&contract);
            let err = match terminal {
                "fetch" => builder.fetch().await.unwrap_err(),
                _ => builder.subscribe().await.err().expect("subscribe accepted a BAG"),
            };

            assert!(
                matches!(&err, Error::InvalidArgument(m) if m.contains("BAG")),
                "{name} {terminal}: {err:?}"
            );
            assert_eq!(request_message_count(&message_bus), 0, "{name} {terminal} sent a request");
        }
    }
}

/// TWS answers contract id 0 with 321 "Invalid contract id"; every option-chain entry point
/// and terminal refuses it before writing.
#[tokio::test]
async fn option_chain_with_contract_id_0_returns_validation_error_and_sends_nothing() {
    let message_bus = Arc::new(MessageBusStub::default());
    let client = Client::stubbed(message_bus.clone(), server_versions::SEC_DEF_OPT_PARAMS_REQ);
    let builder = |entry: &str| match entry {
        "option_chain" => client.option_chain("AAPL", SecurityType::Stock, 0),
        _ => client.futures_option_chain("ES", 0, "CME"),
    };

    for entry in ["option_chain", "futures_option_chain"] {
        for terminal in ["fetch", "subscribe"] {
            let err = match terminal {
                "fetch" => builder(entry).fetch().await.unwrap_err(),
                _ => builder(entry).subscribe().await.err().expect("subscribe accepted contract id 0"),
            };

            assert!(
                matches!(
                    &err,
                    Error::Validation(crate::builder::ValidationError::InvalidField {
                        field: "OptionChainBuilder::contract_id",
                        ..
                    })
                ),
                "{entry} {terminal}: {err:?}"
            );
            assert_eq!(request_message_count(&message_bus), 0, "{entry} {terminal} sent a request");
        }
    }
}

// ---- front_month ----------------------------------------------------------

#[tokio::test]
async fn front_month() {
    for case in front_month_cases() {
        let message_bus = Arc::new(MessageBusStub::with_responses_per_request(case.responses));
        // Below CANCEL_CONTRACT_DATA, so a TWS error sends no native cancel to count.
        let client = Client::stubbed(message_bus.clone(), server_versions::PROTOBUF_REST_MESSAGES_3);

        let result = client.front_month(&front_month_query()).await;

        assert_eq!(request_message_count(&message_bus), case.requests, "{}: requests", case.name);
        assert_request(
            &message_bus,
            0,
            &contract_data_request().request_id(TEST_REQ_ID_FIRST).contract(&front_month_query()),
        );
        if case.requests == 2 {
            assert_request(
                &message_bus,
                1,
                &contract_data_request().request_id(BY_ID_REQ).contract(&front_month_by_id()),
            );
        }
        match (result, case.expected) {
            (Ok(details), Ok(id)) => {
                assert_eq!(details.contract.contract_id, id, "{}", case.name);
                assert_eq!(details.contract.security_type, Some(SecurityType::Future), "{}", case.name);
            }
            (Err(e), Err(label)) => assert_eq!(error_label(&e), label, "{}", case.name),
            (got, want) => panic!("{}: got {got:?}, want {want:?}", case.name),
        }
    }
}

#[tokio::test]
async fn front_month_rejects_a_dated_future_before_sending() {
    let message_bus = Arc::new(MessageBusStub::with_responses_per_request(vec![]));
    let client = Client::stubbed(message_bus.clone(), server_versions::PROTOBUF_REST_MESSAGES_3);

    let err = client.front_month(&Contract::futures("CL").next_quarter().build()).await.unwrap_err();

    assert!(matches!(err, crate::Error::InvalidArgument(_)), "got {err:?}");
    assert_eq!(request_message_count(&message_bus), 0);
}

// ---- option_contracts -----------------------------------------------------

#[tokio::test]
async fn option_contracts() {
    for case in option_contracts_cases() {
        let message_bus = Arc::new(MessageBusStub::with_responses_per_request(vec![case.responses]));
        // Below CANCEL_CONTRACT_DATA, so a TWS error sends no native cancel to count.
        let client = Client::stubbed(message_bus.clone(), server_versions::PROTOBUF_REST_MESSAGES_3);

        let result = client.option_contracts(case.query.clone()).await;

        assert_eq!(request_message_count(&message_bus), 1, "{}: requests", case.name);
        assert_request(
            &message_bus,
            0,
            &contract_data_request().request_id(TEST_REQ_ID_FIRST).contract(&case.query.build()),
        );
        match (result, case.expected) {
            (Ok(rows), Ok(classes)) => {
                let kept: Vec<&str> = rows.iter().map(|row| row.contract.trading_class.as_str()).collect();
                assert_eq!(kept, classes, "{}", case.name);
            }
            (Err(e), Err(label)) => assert_eq!(error_label(&e), label, "{}", case.name),
            (got, want) => panic!("{}: got {got:?}, want {want:?}", case.name),
        }
    }
}

#[tokio::test]
async fn option_contracts_rejects_an_underlying_with_no_contract_id_before_sending() {
    let message_bus = Arc::new(MessageBusStub::with_responses_per_request(vec![]));
    let client = Client::stubbed(message_bus.clone(), server_versions::PROTOBUF_REST_MESSAGES_3);

    let err = client.option_contracts(option_contracts_query_without_id()).await.unwrap_err();

    assert!(matches!(err, crate::Error::InvalidArgument(_)), "got {err:?}");
    assert_eq!(request_message_count(&message_bus), 0);
}
