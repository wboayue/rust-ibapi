use super::*;
use crate::common::request_helpers::OneShot;
use crate::common::test_utils::helpers::{
    assert_request, assert_tws_error_message, proto_error_response, proto_response, request_message_count, text_response, TEST_REQ_ID_FIRST,
};
use crate::contracts::common::stream_decoders::OptionPriceRequest;
use crate::contracts::common::test_tables::*;
use crate::messages::IncomingMessages;
use crate::server_versions;
use crate::stubs::MessageBusStub;
use crate::subscriptions::{DecoderContext, StreamDecoder, SubscriptionItem};
use crate::testdata::builders::contracts::{
    calculate_implied_volatility_request, calculate_option_price_request, cancel_contract_data_request, contract_data, contract_data_end,
    contract_data_request, market_rule_request, matching_symbols_request, option_chain_request, smart_components_request,
};
use crate::testdata::builders::ResponseProtoEncoder;
use std::sync::Arc;

#[test]
fn contract_details() {
    for test_case in contract_details_test_cases() {
        let message_bus = Arc::new(MessageBusStub::with_ordered_responses(test_case.ordered_responses.clone()));

        let client = Client::stubbed(message_bus.clone(), server_versions::SIZE_RULES);
        let result = client.contract_details(&test_case.contract);

        assert_eq!(request_message_count(&message_bus), 1, "Test '{}' request count", test_case.name);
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

#[test]
fn matching_symbols() {
    for test_case in matching_symbols_test_cases() {
        let message_bus = Arc::new(MessageBusStub::with_ordered_responses(test_case.ordered_responses.clone()));

        let client = Client::stubbed(message_bus.clone(), server_versions::BOND_ISSUERID);
        let result = client.matching_symbols(test_case.pattern);

        assert_eq!(request_message_count(&message_bus), 1, "Test '{}' request count", test_case.name);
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

#[test]
fn market_rule() {
    for test_case in market_rule_test_cases() {
        let message_bus = Arc::new(MessageBusStub::with_ordered_responses(test_case.ordered_responses.clone()));

        let client = Client::stubbed(message_bus.clone(), server_versions::MARKET_RULES);
        let result = client.market_rule(test_case.market_rule_id);

        assert_eq!(request_message_count(&message_bus), 1, "Test '{}' request count", test_case.name);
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

#[test]
fn smart_components() {
    for test_case in smart_components_test_cases() {
        let message_bus = Arc::new(MessageBusStub::with_ordered_responses(test_case.ordered_responses.clone()));

        let client = Client::stubbed(message_bus.clone(), server_versions::REQ_SMART_COMPONENTS);
        let result = client.smart_components(test_case.bbo_exchange);

        assert_eq!(request_message_count(&message_bus), 1, "Test '{}' request count", test_case.name);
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

#[test]
fn option_calculations() {
    for test_case in option_calculation_test_cases() {
        let message_bus = Arc::new(MessageBusStub::with_ordered_responses(test_case.ordered_responses.clone()));

        let client = Client::stubbed(message_bus.clone(), server_versions::REQ_CALC_OPTION_PRICE);

        let result = if let Some(volatility) = test_case.volatility {
            let res = client.calculate_option_price(&test_case.contract, volatility, test_case.underlying_price);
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
            let res = client.calculate_implied_volatility(&test_case.contract, option_price, test_case.underlying_price);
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

        assert_eq!(request_message_count(&message_bus), 1, "Test '{}' request count", test_case.name);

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

#[test]
fn option_chain() {
    for test_case in option_chain_test_cases() {
        let message_bus = Arc::new(MessageBusStub::with_ordered_responses(test_case.ordered_responses.clone()));

        let client = Client::stubbed(message_bus.clone(), server_versions::SEC_DEF_OPT_PARAMS_REQ);
        let mut builder = client.option_chain(test_case.symbol, test_case.security_type.clone(), test_case.contract_id);
        if let Some(exchange) = test_case.exchange {
            builder = builder.exchange(exchange);
        }
        let result = builder.subscribe();

        assert_eq!(request_message_count(&message_bus), 1, "Test '{}' request count", test_case.name);
        assert_request(
            &message_bus,
            0,
            &option_chain_request()
                .request_id(TEST_REQ_ID_FIRST)
                .symbol(test_case.symbol)
                .exchange(test_case.exchange)
                .security_type(test_case.security_type.clone())
                .contract_id(test_case.contract_id),
        );

        assert!(result.is_ok(), "Test '{}' failed: {:?}", test_case.name, result.err());
        let subscription = result.unwrap();

        let chains: Vec<_> = subscription.into_iter().collect();
        assert_eq!(chains.len(), test_case.expected_count, "Test '{}' count mismatch", test_case.name);
    }
}

#[test]
fn stream_decoders() {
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

#[test]
fn cancel_messages() {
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

#[test]
fn client_methods() {
    for test_case in client_method_test_cases() {
        let message_bus = Arc::new(MessageBusStub::with_ordered_responses(test_case.ordered_responses.clone()));

        let client = Client::stubbed(
            message_bus.clone(),
            match &test_case.test_type {
                ClientMethodTest::CalculateOptionPrice { .. } => server_versions::REQ_CALC_OPTION_PRICE,
                ClientMethodTest::CalculateImpliedVolatility { .. } => server_versions::REQ_CALC_IMPLIED_VOLAT,
            },
        );

        let result = match &test_case.test_type {
            ClientMethodTest::CalculateOptionPrice {
                contract,
                volatility,
                underlying_price,
            } => {
                let res = client.calculate_option_price(contract, *volatility, *underlying_price);
                assert_request(
                    &message_bus,
                    0,
                    &calculate_option_price_request()
                        .request_id(TEST_REQ_ID_FIRST)
                        .contract(contract)
                        .volatility(*volatility)
                        .underlying_price(*underlying_price),
                );
                res
            }
            ClientMethodTest::CalculateImpliedVolatility {
                contract,
                option_price,
                underlying_price,
            } => {
                let res = client.calculate_implied_volatility(contract, *option_price, *underlying_price);
                assert_request(
                    &message_bus,
                    0,
                    &calculate_implied_volatility_request()
                        .request_id(TEST_REQ_ID_FIRST)
                        .contract(contract)
                        .option_price(*option_price)
                        .underlying_price(*underlying_price),
                );
                res
            }
        };

        assert!(result.is_ok(), "Test '{}' failed: {:?}", test_case.name, result.err());

        assert_eq!(request_message_count(&message_bus), 1, "Test '{}' request count", test_case.name);

        let computation = result.unwrap();
        match &test_case.expected_result {
            ClientMethodResult::OptionComputation {
                option_price,
                implied_volatility,
            } => {
                assert_eq!(computation.option_price, *option_price, "Test '{}' option price mismatch", test_case.name);
                assert_eq!(
                    computation.implied_volatility, *implied_volatility,
                    "Test '{}' implied volatility mismatch",
                    test_case.name
                );
            }
        }
    }
}

#[test]
fn contract_details_errors() {
    for test_case in contract_details_error_test_cases() {
        let message_bus = Arc::new(MessageBusStub::with_ordered_responses(test_case.ordered_responses.clone()));

        let client = Client::stubbed(message_bus.clone(), server_versions::SIZE_RULES);
        let result = client.contract_details(&test_case.contract);

        assert_eq!(request_message_count(&message_bus), 1, "Test '{}' request count", test_case.name);
        assert_request(
            &message_bus,
            0,
            &contract_data_request().request_id(TEST_REQ_ID_FIRST).contract(&test_case.contract),
        );

        if test_case.should_error {
            assert!(result.is_err(), "Test '{}' should have failed", test_case.name);
            if let Some(expected_error) = test_case.error_contains {
                let error_msg = result.unwrap_err().to_string();
                assert!(
                    error_msg.contains(expected_error),
                    "Test '{}' error should contain '{}', got '{}'",
                    test_case.name,
                    expected_error,
                    error_msg
                );
            }
        } else {
            assert!(result.is_ok(), "Test '{}' failed: {:?}", test_case.name, result.err());
            let contracts = result.unwrap();
            assert_eq!(contracts.len(), test_case.expected_count, "Test '{}' count mismatch", test_case.name);
        }
    }
}

#[test]
fn cancel_contract_details() {
    let message_bus = Arc::new(MessageBusStub::default());
    let client = Client::stubbed(message_bus.clone(), server_versions::CANCEL_CONTRACT_DATA);

    let result = client.cancel_contract_details(42);
    assert!(result.is_ok(), "cancel_contract_details failed: {:?}", result.err());

    assert_eq!(request_message_count(&message_bus), 1);
    assert_request(&message_bus, 0, &cancel_contract_data_request().request_id(42));
}

#[test]
fn matching_symbols_returns_server_error() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![proto_error_response(
        9000,
        321,
        "invalid pattern",
    )]));
    let client = Client::stubbed(message_bus, server_versions::BOND_ISSUERID);

    // The TWS error itself, not a generic UnexpectedResponse, and not the
    // `Ok(vec![])` the sync path returned before it handled `Some(Err(_))`.
    let Err(err) = client.matching_symbols("???") else {
        panic!("expected Err");
    };
    assert_tws_error_message(err, 321, "invalid pattern");
}

#[test]
fn matching_symbols_rejects_unexpected_message() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![text_response("10|9000|")]));
    let client = Client::stubbed(message_bus, server_versions::BOND_ISSUERID);

    let Err(err) = client.matching_symbols("AAPL") else {
        panic!("expected Err");
    };
    assert!(matches!(err, crate::Error::UnexpectedResponse(_)), "got {err:?}");
}

#[test]
fn matching_symbols_returns_empty_on_closed_stream() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![]));
    let client = Client::stubbed(message_bus, server_versions::BOND_ISSUERID);

    let symbols = client.matching_symbols("AAPL").expect("ok on empty stream");
    assert!(symbols.is_empty());
}

#[test]
fn market_rule_returns_eof_on_empty_stream() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![]));
    let client = Client::stubbed(message_bus, server_versions::MARKET_RULES);

    let err = client.market_rule(26).unwrap_err();
    assert!(matches!(err, crate::Error::UnexpectedEndOfStream), "got {err:?}");
}

#[test]
fn market_rule_skips_another_rule_ids_frame() {
    use crate::testdata::builders::contracts::market_rule;

    // A concurrent market_rule(239) was answered first; every live
    // market_rule receives that frame too.
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![
        proto_response(IncomingMessages::MarketRule, market_rule(239).increment(0.0, 0.05).encode_proto()),
        proto_response(IncomingMessages::MarketRule, market_rule(26).increment(0.0, 0.01).encode_proto()),
    ]));
    let client = Client::stubbed(message_bus.clone(), server_versions::MARKET_RULES);

    let rule = client.market_rule(26).expect("market_rule failed");
    assert_eq!(rule.market_rule_id, 26);
    assert_eq!(rule.price_increments.len(), 1);
    assert_eq!(rule.price_increments[0].increment, 0.01);
    assert_eq!(request_message_count(&message_bus), 1);
}

#[test]
fn calculate_option_price_returns_eof_on_empty_stream() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![]));
    let client = Client::stubbed(message_bus, server_versions::REQ_CALC_OPTION_PRICE);
    let contract = Contract::option("AAPL", ExpirationDate::new(2023, 12, 15).unwrap(), 150.0, OptionRight::Call);

    let err = client.calculate_option_price(&contract, 0.25, 155.0).unwrap_err();
    assert!(matches!(err, crate::Error::UnexpectedEndOfStream), "got {err:?}");
}

#[test]
fn calculate_implied_volatility_returns_eof_on_empty_stream() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![]));
    let client = Client::stubbed(message_bus, server_versions::REQ_CALC_IMPLIED_VOLAT);
    let contract = Contract::option("AAPL", ExpirationDate::new(2023, 12, 15).unwrap(), 150.0, OptionRight::Call);

    let err = client.calculate_implied_volatility(&contract, 8.5, 155.0).unwrap_err();
    assert!(matches!(err, crate::Error::UnexpectedEndOfStream), "got {err:?}");
}

// ---- contract_details_stream ----------------------------------------------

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

#[test]
fn contract_details_stream_request_id_known_before_send() {
    let (client, message_bus) = stream_client(
        vec![proto_response(
            IncomingMessages::ContractDataEnd,
            contract_data_end().request_id(TEST_REQ_ID_FIRST).encode_proto(),
        )],
        server_versions::CANCEL_CONTRACT_DATA,
    );
    let contract = Contract::stock("AAPL").build();

    let request = client.contract_details_stream(&contract);
    let request_id = request.request_id();
    assert_eq!(request_message_count(&message_bus), 0, "building the request sends nothing");

    let _subscription = request.subscribe().expect("subscribe failed");
    assert_eq!(request_message_count(&message_bus), 1);
    assert_request(&message_bus, 0, &contract_data_request().request_id(request_id).contract(&contract));
}

#[test]
fn contract_details_stream_unsent_builder_sends_nothing() {
    let (client, message_bus) = stream_client(vec![], server_versions::CANCEL_CONTRACT_DATA);
    let contract = Contract::stock("AAPL").build();

    let first = client.contract_details_stream(&contract).request_id();
    let second = client.contract_details_stream(&contract).request_id();

    assert!(second > first, "a dropped builder skips its id");
    assert_eq!(request_message_count(&message_bus), 0);
}

#[test]
fn contract_details_stream_yields_rows_then_ends_without_cancel() {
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

    let subscription = client.contract_details_stream(&contract).subscribe().unwrap();
    let mut ids = Vec::new();
    while let Some(item) = subscription.next() {
        match item.expect("row") {
            SubscriptionItem::Data(details) => ids.push(details.contract.contract_id),
            SubscriptionItem::Notice(notice) => panic!("unexpected notice {notice:?}"),
            SubscriptionItem::Gap(gap) => panic!("unexpected gap {gap:?}"),
        }
    }
    assert_eq!(ids, vec![1, 2]);

    drop(subscription);
    assert_eq!(request_message_count(&message_bus), 1, "no cancel after ContractDataEnd");
}

#[test]
fn contract_details_stream_early_drop_cancels() {
    let (client, message_bus) = stream_client(vec![detail_row(1), detail_row(2), detail_row(3)], server_versions::CANCEL_CONTRACT_DATA);
    let contract = Contract::stock("AAPL").build();

    let subscription = client.contract_details_stream(&contract).subscribe().unwrap();
    let request_id = subscription.request_id().expect("request id");
    assert!(matches!(subscription.next(), Some(Ok(SubscriptionItem::Data(_)))));
    drop(subscription);

    assert_eq!(request_message_count(&message_bus), 2);
    assert_request(&message_bus, 1, &cancel_contract_data_request().request_id(request_id));
}

#[test]
fn contract_details_stream_early_drop_on_old_server_sends_no_cancel() {
    let (client, message_bus) = stream_client(vec![detail_row(1), detail_row(2)], server_versions::CANCEL_CONTRACT_DATA - 1);
    let contract = Contract::stock("AAPL").build();

    let subscription = client.contract_details_stream(&contract).subscribe().unwrap();
    assert!(matches!(subscription.next(), Some(Ok(SubscriptionItem::Data(_)))));
    drop(subscription);

    assert_eq!(request_message_count(&message_bus), 1, "no native cancel below server 215");
}

#[test]
fn contract_details_stream_surfaces_no_definition_error() {
    let (client, _message_bus) = stream_client(
        vec![proto_error_response(TEST_REQ_ID_FIRST, 200, "No security definition found")],
        server_versions::CANCEL_CONTRACT_DATA,
    );
    let contract = Contract::stock("INVALID").build();

    let subscription = client.contract_details_stream(&contract).subscribe().unwrap();
    let err = subscription.next().expect("an item").unwrap_err();
    assert_tws_error_message(err, 200, "No security definition found");
    assert!(subscription.next().is_none());
}

#[test]
fn contract_details_writes_no_cancel_after_end() {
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

    let details = client.contract_details(&Contract::stock("AAPL").build()).unwrap();

    assert_eq!(details.len(), 1);
    assert_eq!(request_message_count(&message_bus), 1, "only the request");
}

#[test]
fn contract_details_cancels_after_tws_error() {
    // Like any subscription dropped after an error, the collector writes the
    // native cancel; main's send_raw path wrote nothing.
    let (client, message_bus) = stream_client(
        vec![proto_error_response(TEST_REQ_ID_FIRST, 200, "No security definition found")],
        server_versions::CANCEL_CONTRACT_DATA,
    );

    let err = client.contract_details(&Contract::stock("INVALID").build()).unwrap_err();

    assert_tws_error_message(err, 200, "No security definition found");
    assert_eq!(request_message_count(&message_bus), 2);
    assert_request(&message_bus, 1, &cancel_contract_data_request().request_id(TEST_REQ_ID_FIRST));
}

/// TWS has left contract-details requests unanswered with no error: the
/// client's one_shot_timeout ends the wait and cancels the request at TWS.
#[test]
fn contract_details_times_out_at_the_one_shot_timeout() {
    let cancel_version = server_versions::CANCEL_CONTRACT_DATA;
    for (version, count) in [(cancel_version - 1, 1), (cancel_version, 2)] {
        let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![]).keeping_channels_open());
        let client = Client::stubbed(message_bus.clone(), version).with_one_shot_timeout(std::time::Duration::from_millis(50));

        let error = client.contract_details(&Contract::stock("AAPL").build()).unwrap_err();

        assert!(matches!(error, Error::Timeout), "server {version}: got {error:?}");
        assert_eq!(request_message_count(&message_bus), count, "server {version}");
        if version == cancel_version {
            assert_request(&message_bus, 1, &cancel_contract_data_request().request_id(TEST_REQ_ID_FIRST));
        }
    }
}

#[test]
fn contract_details_within_the_one_shot_timeout_returns_every_row() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![
        detail_row(1),
        detail_row(2),
        proto_response(
            IncomingMessages::ContractDataEnd,
            contract_data_end().request_id(TEST_REQ_ID_FIRST).encode_proto(),
        ),
    ]));
    let client = Client::stubbed(message_bus.clone(), server_versions::CANCEL_CONTRACT_DATA).with_one_shot_timeout(std::time::Duration::from_secs(5));

    let details = client.contract_details(&Contract::stock("AAPL").build()).unwrap();

    let ids: Vec<i32> = details.iter().map(|d| d.contract.contract_id).collect();
    assert_eq!(ids, vec![1, 2]);
    assert_eq!(request_message_count(&message_bus), 1, "no cancel after ContractDataEnd");
}

// ---- buffer_limit ----------------------------------------------------------

#[test]
fn contract_details_stream_buffer_limit_reaches_the_bus() {
    let (client, message_bus) = stream_client(
        vec![proto_response(
            IncomingMessages::ContractDataEnd,
            contract_data_end().request_id(TEST_REQ_ID_FIRST).encode_proto(),
        )],
        server_versions::CANCEL_CONTRACT_DATA,
    );
    let contract = Contract::stock("AAPL").build();

    let _bounded = client.contract_details_stream(&contract).buffer_limit(64).subscribe().unwrap();
    let _unbounded = client.contract_details_stream(&contract).subscribe().unwrap();

    assert_eq!(
        *message_bus.buffer_limits.read().unwrap(),
        vec![64],
        "only the bounded request carries a limit"
    );
    assert_eq!(request_message_count(&message_bus), 2);
}

// ---- option_chain request id + buffer_limit --------------------------------

#[test]
fn option_chain_request_id_known_before_send() {
    let (client, message_bus) = stream_client(vec![], server_versions::SEC_DEF_OPT_PARAMS_REQ);

    let request = client.option_chain("AAPL", SecurityType::Stock, 265598);
    let request_id = request.request_id();
    assert_eq!(request_message_count(&message_bus), 0, "building the request sends nothing");

    let _subscription = request.subscribe().expect("subscribe failed");
    assert_eq!(request_message_count(&message_bus), 1);
    assert_request(
        &message_bus,
        0,
        &option_chain_request()
            .request_id(request_id)
            .symbol("AAPL")
            .exchange(None)
            .security_type(SecurityType::Stock)
            .contract_id(265598),
    );
}

#[test]
fn option_chain_buffer_limit_reaches_the_bus() {
    let (client, message_bus) = stream_client(vec![], server_versions::SEC_DEF_OPT_PARAMS_REQ);

    let _bounded = client
        .option_chain("AAPL", SecurityType::Stock, 265598)
        .buffer_limit(8)
        .subscribe()
        .unwrap();
    let _unbounded = client.option_chain("AAPL", SecurityType::Stock, 265598).subscribe().unwrap();
    let rejected = client.option_chain("AAPL", SecurityType::Stock, 265598).buffer_limit(0).subscribe();

    assert!(matches!(rejected, Err(crate::Error::InvalidArgument(_))));
    assert_eq!(
        *message_bus.buffer_limits.read().unwrap(),
        vec![8],
        "only the bounded request carries a limit"
    );
    assert_eq!(request_message_count(&message_bus), 2, "the rejected request sends nothing");
}
