use super::{AccountSummarySnapshot, AccountSummarySnapshots, AccountSummarySnapshotsResubscribing, SnapshotBuilder, Subscription};
use crate::accounts::common::test_tables::{OptionalFilters, OptionalModelCode};
use crate::accounts::types::{AccountGroup, AccountId, ModelCode};
use crate::accounts::{AccountSummaryTags, AccountUpdateMulti, LedgerOnly};
use crate::client::ids::RequestId;
use crate::common::test_utils::helpers::*;
use crate::contracts::ContractId;
use crate::messages::IncomingMessages;
use crate::subscriptions::common::{DecoderContext, RoutedItem};
use crate::subscriptions::Gap;
use crate::testdata::builders::accounts::{
    account_download_end, account_summary, account_summary_end, account_update_multi, account_update_multi_end, account_value,
    cancel_account_summary, cancel_account_updates, cancel_account_updates_multi, cancel_pnl, cancel_pnl_single, current_time,
    current_time_in_millis, fa_replace_request, fa_request, family_codes, managed_accounts, receive_fa, replace_fa_end, request_account_summary,
    request_account_updates, request_account_updates_multi, request_current_time, request_current_time_in_millis, request_family_codes,
    request_managed_accounts, request_pnl, request_pnl_single, set_server_log_level_request, soft_dollar_tiers, soft_dollar_tiers_request, user_info,
    user_info_request, verify_completed, verify_message_api, verify_message_request, verify_request,
};
use crate::testdata::builders::positions::{
    cancel_positions, cancel_positions_multi, position, position_end, position_multi, position_multi_end, request_positions, request_positions_multi,
};
use crate::testdata::builders::ResponseProtoEncoder;
use crate::transport::common::Lease;
use crate::transport::SubscriptionBuilder;
use crate::{client::blocking::Client, server_versions, stubs::MessageBusStub, Error};
use std::sync::Arc;
use std::time::Duration;

#[test]
fn pnl() {
    let (client, message_bus) = create_blocking_test_client();

    let account = AccountId(TEST_ACCOUNT.to_string());
    let model_code = Some(ModelCode(TEST_MODEL_CODE.to_string()));
    let _ = client
        .pnl(&account)
        .with_model_code(model_code.as_ref())
        .subscribe()
        .expect("request pnl failed");
    let _ = client.pnl(&account).subscribe().expect("request pnl failed");

    assert_eq!(request_message_count(&message_bus), 4);
    assert_request(&message_bus, 0, &request_pnl().request_id(TEST_REQ_ID_FIRST));
    assert_request(&message_bus, 1, &cancel_pnl().request_id(TEST_REQ_ID_FIRST));
    assert_request(&message_bus, 2, &request_pnl().request_id(TEST_REQ_ID_FIRST + 1).no_model_code());
    assert_request(&message_bus, 3, &cancel_pnl().request_id(TEST_REQ_ID_FIRST + 1));
}

#[test]
fn pnl_single() {
    let (client, message_bus) = create_blocking_test_client();

    let account = AccountId(TEST_ACCOUNT.to_string());
    let contract_id = ContractId(TEST_CONTRACT_ID);
    let model_code = Some(ModelCode(TEST_MODEL_CODE.to_string()));
    let _ = client
        .pnl_single(&account, contract_id)
        .with_model_code(model_code.as_ref())
        .subscribe()
        .expect("request pnl failed");
    let _ = client.pnl_single(&account, contract_id).subscribe().expect("request pnl failed");

    assert_eq!(request_message_count(&message_bus), 4);
    assert_request(&message_bus, 0, &request_pnl_single().request_id(TEST_REQ_ID_FIRST));
    assert_request(&message_bus, 1, &cancel_pnl_single().request_id(TEST_REQ_ID_FIRST));
    assert_request(&message_bus, 2, &request_pnl_single().request_id(TEST_REQ_ID_FIRST + 1).no_model_code());
    assert_request(&message_bus, 3, &cancel_pnl_single().request_id(TEST_REQ_ID_FIRST + 1));
}

#[test]
fn positions() {
    use crate::accounts::PositionUpdate;

    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![
        proto_response(IncomingMessages::Position, position().encode_proto()),
        proto_response(IncomingMessages::PositionEnd, position_end().encode_proto()),
    ]));
    let client = Client::stubbed(message_bus.clone(), server_versions::SIZE_RULES);

    let subscription = client.positions().expect("request positions failed");

    let first_update = subscription.next_data();
    assert!(
        matches!(first_update, Some(Ok(PositionUpdate::Position(_)))),
        "Expected PositionUpdate::Position, got {:?}",
        first_update
    );

    let second_update = subscription.next_data();
    assert!(
        matches!(second_update, Some(Ok(PositionUpdate::PositionEnd))),
        "Expected PositionUpdate::PositionEnd, got {:?}",
        second_update
    );

    drop(subscription); // Trigger cancellation

    assert_eq!(request_message_count(&message_bus), 2);
    assert_request(&message_bus, 0, &request_positions());
    assert_request(&message_bus, 1, &cancel_positions());
}

#[test]
fn positions_multi() {
    use crate::accounts::PositionUpdateMulti;

    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![
        proto_response(IncomingMessages::PositionMulti, position_multi().encode_proto()),
        proto_response(IncomingMessages::PositionMultiEnd, position_multi_end().encode_proto()),
    ]));

    let client = Client::stubbed(message_bus.clone(), server_versions::SIZE_RULES);

    let account = Some(AccountId(TEST_ACCOUNT.to_string()));
    let model_code = Some(ModelCode("TARGET2024".to_string()));

    let subscription = client
        .positions_multi()
        .with_filters(account.as_ref(), model_code.as_ref())
        .subscribe()
        .expect("request positions_multi failed");

    let first_update = subscription.next_data();
    assert!(
        matches!(first_update, Some(Ok(PositionUpdateMulti::Position(_)))),
        "Expected PositionUpdateMulti::Position"
    );

    let second_update = subscription.next_data();
    assert!(
        matches!(second_update, Some(Ok(PositionUpdateMulti::PositionEnd))),
        "Expected PositionUpdateMulti::PositionEnd"
    );

    drop(subscription); // Trigger cancellation

    assert_eq!(request_message_count(&message_bus), 2);
    assert_request(
        &message_bus,
        0,
        &request_positions_multi()
            .request_id(TEST_REQ_ID_FIRST)
            .account(TEST_ACCOUNT)
            .model_code("TARGET2024"),
    );
    assert_request(&message_bus, 1, &cancel_positions_multi().request_id(TEST_REQ_ID_FIRST));
}

#[test]
fn account_summary_works() {
    use crate::accounts::AccountSummaryResult;

    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![
        proto_response(IncomingMessages::AccountSummary, account_summary().encode_proto()),
        proto_response(IncomingMessages::AccountSummaryEnd, account_summary_end().encode_proto()),
    ]));
    let client = Client::stubbed(message_bus.clone(), server_versions::SIZE_RULES);

    let group = AccountGroup("All".to_string());
    let tags = &[AccountSummaryTags::ACCOUNT_TYPE];

    let subscription = client.account_summary(&group, tags).expect("request account_summary failed");

    let first_update = subscription.next_data();
    match first_update {
        Some(Ok(AccountSummaryResult::Summary(ref summary_data))) => {
            assert_eq!(summary_data.account, TEST_ACCOUNT);
            assert_eq!(summary_data.tag, AccountSummaryTags::ACCOUNT_TYPE);
            assert_eq!(summary_data.value, "FA");
        }
        _ => panic!("Expected AccountSummaries::Summary, got {first_update:?}"),
    }

    let second_update = subscription.next_data();
    assert!(
        matches!(second_update, Some(Ok(AccountSummaryResult::End))),
        "Expected AccountSummaries::End, got {:?}",
        second_update
    );

    drop(subscription); // Trigger cancellation

    assert_eq!(request_message_count(&message_bus), 2);
    assert_request(
        &message_bus,
        0,
        &request_account_summary()
            .request_id(TEST_REQ_ID_FIRST)
            .group("All")
            .tags([AccountSummaryTags::ACCOUNT_TYPE]),
    );
    assert_request(&message_bus, 1, &cancel_account_summary().request_id(TEST_REQ_ID_FIRST));
}

#[test]
fn managed_accounts_works() {
    let (client, message_bus) = create_blocking_test_client_with_ordered_proto_responses(vec![proto_response(
        IncomingMessages::ManagedAccounts,
        managed_accounts().accounts([TEST_ACCOUNT, TEST_ACCOUNT_2]).encode_proto(),
    )]);
    let accounts = client.managed_accounts().expect("request managed accounts failed for valid response");
    assert_eq!(accounts, &[TEST_ACCOUNT, TEST_ACCOUNT_2], "Valid accounts list mismatch");
    assert_request(&message_bus, 0, &request_managed_accounts());

    let (client_empty, _) = create_blocking_test_client_with_ordered_proto_responses(vec![proto_response(
        IncomingMessages::ManagedAccounts,
        managed_accounts().accounts(Vec::<String>::new()).encode_proto(),
    )]);
    let accounts_empty = client_empty
        .managed_accounts()
        .expect("request managed accounts failed for empty response");
    assert!(accounts_empty.is_empty(), "Empty accounts list should result in empty vec");

    let (client_no_msg, _) = create_blocking_test_client();
    let accounts_no_msg = client_no_msg.managed_accounts().expect("request managed accounts failed for no message");
    assert!(accounts_no_msg.is_empty(), "Accounts list should be empty when no message is received");
}

#[test]
fn managed_accounts_retry() {
    // Test that managed_accounts retries on connection reset.
    // Since our stub doesn't simulate actual connection resets, we exercise the happy path.
    let (client, message_bus) = create_blocking_test_client_with_ordered_proto_responses(vec![proto_response(
        IncomingMessages::ManagedAccounts,
        managed_accounts().accounts([TEST_ACCOUNT, TEST_ACCOUNT_2]).encode_proto(),
    )]);

    let accounts = client.managed_accounts().expect("managed_accounts failed");
    assert_eq!(accounts, &[TEST_ACCOUNT, TEST_ACCOUNT_2], "Accounts list mismatch");

    assert_eq!(request_message_count(&message_bus), 1);
    assert_request(&message_bus, 0, &request_managed_accounts());
}

#[test]
fn server_time() {
    use time::macros::datetime;

    let expected_datetime = datetime!(2023-03-15 14:20:00 UTC);
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![proto_response(
        IncomingMessages::CurrentTime,
        current_time().encode_proto(),
    )]));
    let client = Client::stubbed(message_bus.clone(), server_versions::SIZE_RULES);

    let result = client.server_time();
    assert!(result.is_ok(), "Expected Ok, got Err: {:?}", result.err());
    assert_eq!(result.unwrap(), expected_datetime, "DateTime mismatch");
    assert_eq!(request_message_count(&message_bus), 1);
    assert_request(&message_bus, 0, &request_current_time());

    let (client_no_resp, message_bus_no_resp) = create_blocking_test_client();
    let result_no_resp = client_no_resp.server_time();
    assert!(
        matches!(result_no_resp, Err(Error::UnexpectedEndOfStream)),
        "Expected UnexpectedEndOfStream, got {result_no_resp:?}"
    );
    assert_eq!(request_message_count(&message_bus_no_resp), 1);
    assert_request(&message_bus_no_resp, 0, &request_current_time());
}

#[test]
fn account_updates() {
    use crate::accounts::AccountUpdate;

    let account_name = AccountId(TEST_ACCOUNT.to_string());

    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![
        proto_response(IncomingMessages::AccountValue, account_value().encode_proto()),
        proto_response(IncomingMessages::AccountDownloadEnd, account_download_end().encode_proto()),
    ]));
    let client = Client::stubbed(message_bus.clone(), server_versions::SIZE_RULES);

    let subscription = client.account_updates(&account_name).expect("subscribe failed");

    let first_update = subscription.next_data();
    match first_update {
        Some(Ok(AccountUpdate::AccountValue(ref av))) => {
            assert_eq!(av.key, "CashBalance");
            assert_eq!(av.value, "1000.00");
            assert_eq!(av.currency, "USD");
        }
        other => panic!("First update was not AccountValue: {other:?}"),
    }

    let second_update = subscription.next_data();
    assert!(
        matches!(second_update, Some(Ok(AccountUpdate::End))),
        "Expected AccountUpdate::End, got {:?}",
        second_update
    );

    drop(subscription); // Trigger cancellation

    assert!(request_message_count(&message_bus) >= 2, "Expected subscribe and cancel messages");
    assert_request(&message_bus, 0, &request_account_updates().account(TEST_ACCOUNT));
    assert_request(&message_bus, 1, &cancel_account_updates());
}

#[test]
fn family_codes_works() {
    use crate::accounts::FamilyCode;

    // Scenario 1: Success with multiple codes
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![proto_response(
        IncomingMessages::FamilyCodes,
        family_codes().push("ACC1", "FC1").push("ACC2", "FC2").encode_proto(),
    )]));
    let client = Client::stubbed(message_bus.clone(), server_versions::SIZE_RULES);

    let result = client.family_codes();
    assert!(result.is_ok(), "Expected Ok, got Err: {:?}", result.err());
    let codes = result.unwrap();
    assert_eq!(codes.len(), 2, "Expected 2 family codes");
    assert_eq!(
        codes[0],
        FamilyCode {
            account_id: "ACC1".to_string(),
            family_code: "FC1".to_string()
        }
    );
    assert_eq!(
        codes[1],
        FamilyCode {
            account_id: "ACC2".to_string(),
            family_code: "FC2".to_string()
        }
    );
    assert_eq!(request_message_count(&message_bus), 1);
    assert_request(&message_bus, 0, &request_family_codes());

    // Scenario 2: No message received (returns empty vector)
    let (client_no_msg, message_bus_no_msg) = create_blocking_test_client();
    let result_no_msg = client_no_msg.family_codes();
    assert!(result_no_msg.is_ok(), "Expected Ok, got Err: {:?}", result_no_msg.err());
    assert!(result_no_msg.unwrap().is_empty(), "Expected empty vector");
    assert_eq!(request_message_count(&message_bus_no_msg), 1);
    assert_request(&message_bus_no_msg, 0, &request_family_codes());

    // Scenario 3: Empty family codes list
    let message_bus_empty = Arc::new(MessageBusStub::with_ordered_responses(vec![proto_response(
        IncomingMessages::FamilyCodes,
        family_codes().encode_proto(),
    )]));
    let client_empty = Client::stubbed(message_bus_empty.clone(), server_versions::SIZE_RULES);
    let result_empty = client_empty.family_codes();
    assert!(result_empty.is_ok(), "Expected Ok for empty list");
    assert!(result_empty.unwrap().is_empty(), "Expected empty vector");
    assert_eq!(request_message_count(&message_bus_empty), 1);
    assert_request(&message_bus_empty, 0, &request_family_codes());
}

#[test]
fn account_updates_multi() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![
        proto_response(
            IncomingMessages::AccountUpdateMulti,
            account_update_multi().key("CashBalance").value("94629.71").currency("USD").encode_proto(),
        ),
        proto_response(
            IncomingMessages::AccountUpdateMulti,
            account_update_multi().key("Currency").value("USD").currency("USD").encode_proto(),
        ),
        proto_response(
            IncomingMessages::AccountUpdateMulti,
            account_update_multi()
                .key("StockMarketValue")
                .value("0.00")
                .currency("BASE")
                .encode_proto(),
        ),
        proto_response(IncomingMessages::AccountUpdateMultiEnd, account_update_multi_end().encode_proto()),
    ]));

    let client = Client::stubbed(message_bus.clone(), server_versions::SIZE_RULES);

    let account = Some(AccountId(TEST_ACCOUNT.to_string()));
    let subscription = client
        .account_updates_multi(LedgerOnly::No)
        .with_filters(account.as_ref(), None)
        .subscribe()
        .expect("request account updates multi failed");

    let expected_keys = &["CashBalance", "Currency", "StockMarketValue"];

    for key in expected_keys {
        let update = subscription.next_data().unwrap().expect("expected Ok");
        match update {
            AccountUpdateMulti::AccountMultiValue(value) => {
                assert_eq!(value.key, *key);
            }
            AccountUpdateMulti::End => {
                panic!("value expected")
            }
        }
    }

    let end = subscription.next_data().unwrap().expect("expected Ok");
    assert_eq!(end, AccountUpdateMulti::End);

    subscription.cancel();

    assert_eq!(request_message_count(&message_bus), 2);
    assert_request(
        &message_bus,
        0,
        &request_account_updates_multi()
            .request_id(TEST_REQ_ID_FIRST)
            .account(TEST_ACCOUNT)
            .ledger_and_nlv(false),
    );
    assert_request(&message_bus, 1, &cancel_account_updates_multi().request_id(TEST_REQ_ID_FIRST));
}

// Additional comprehensive tests for sync module

#[test]
fn account_summary_comprehensive() {
    use super::common::test_tables::account_summary_tag_test_cases;
    use crate::accounts::AccountSummaryResult;

    let test_cases = account_summary_tag_test_cases();

    for test_case in test_cases {
        let group = AccountGroup(test_case.group.clone());

        if test_case.expect_responses {
            let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![
                proto_response(IncomingMessages::AccountSummary, account_summary().encode_proto()),
                proto_response(IncomingMessages::AccountSummaryEnd, account_summary_end().encode_proto()),
            ]));
            let client = Client::stubbed(message_bus.clone(), server_versions::SIZE_RULES);

            let subscription = client
                .account_summary(&group, &test_case.tags)
                .unwrap_or_else(|_| panic!("account_summary failed for {}", test_case.description));

            let first_update = subscription.next_data();
            assert!(
                matches!(first_update, Some(Ok(AccountSummaryResult::Summary(_)))),
                "Expected summary for {}",
                test_case.description
            );

            let second_update = subscription.next_data();
            assert!(
                matches!(second_update, Some(Ok(AccountSummaryResult::End))),
                "Expected end marker for {}",
                test_case.description
            );

            drop(subscription);

            assert!(
                request_message_count(&message_bus) >= 1,
                "Expected request messages for {}",
                test_case.description
            );
            assert_request(
                &message_bus,
                0,
                &request_account_summary()
                    .request_id(TEST_REQ_ID_FIRST)
                    .group(test_case.group.clone())
                    .tags(test_case.tags.clone()),
            );
        } else {
            // For tests that don't expect responses (like empty tags)
            let (client, _) = create_blocking_test_client();
            let result = client.account_summary(&group, &test_case.tags);

            if test_case.should_succeed {
                assert!(result.is_ok(), "Expected success for {}, got: {:?}", test_case.description, result.err());
            } else {
                assert!(result.is_err(), "Expected failure for {}", test_case.description);
            }
        }
    }
}

#[test]
fn pnl_comprehensive() {
    use super::common::test_tables::pnl_parameter_test_cases;

    let test_cases = pnl_parameter_test_cases();
    let (client, message_bus) = create_blocking_test_client();
    let account = AccountId(TEST_ACCOUNT.to_string());
    let mut subscriptions = Vec::new();

    // Create all subscriptions
    for test_case in &test_cases {
        let model_code = test_case.model_code.as_ref().map(|s| ModelCode(s.clone()));
        let sub = client
            .pnl(&account)
            .with_model_code(model_code.as_ref())
            .subscribe()
            .unwrap_or_else(|_| panic!("PnL request failed for {}", test_case.description));
        subscriptions.push(sub);
    }

    // Drop subscriptions to trigger cancellation messages in sync mode
    drop(subscriptions);

    let count = request_message_count(&message_bus);
    assert_eq!(count, test_cases.len() * 2, "subscribe + cancel for each case");
}

#[test]
fn pnl_single_edge_cases() {
    use super::common::test_tables::contract_id_test_cases;

    let test_cases = contract_id_test_cases();
    let (client, message_bus) = create_blocking_test_client();
    let account = AccountId(TEST_ACCOUNT.to_string());
    let mut subscriptions = Vec::new();

    // Create all subscriptions
    for test_case in &test_cases {
        let sub = client
            .pnl_single(&account, test_case.contract_id)
            .subscribe()
            .unwrap_or_else(|_| panic!("PnL single failed for {}", test_case.description));
        subscriptions.push(sub);
    }

    // Drop all subscriptions to trigger cancellation
    drop(subscriptions);

    let count = request_message_count(&message_bus);
    assert_eq!(count, test_cases.len() * 2, "subscribe + cancel for each case");
}

#[test]
fn positions_multi_parameter_combinations() {
    use super::common::test_tables::positions_multi_parameter_test_cases;

    let test_cases = positions_multi_parameter_test_cases();
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![
        proto_response(IncomingMessages::PositionMulti, position_multi().encode_proto()),
        proto_response(IncomingMessages::PositionMultiEnd, position_multi_end().encode_proto()),
    ]));
    let client = Client::stubbed(message_bus.clone(), server_versions::SIZE_RULES);
    let mut subscriptions = Vec::new();

    // Create all subscriptions
    for test_case in &test_cases {
        let account = test_case.account.as_ref().map(|s| AccountId(s.clone()));
        let model_code = test_case.model_code.as_ref().map(|s| ModelCode(s.clone()));

        let sub = client
            .positions_multi()
            .with_filters(account.as_ref(), model_code.as_ref())
            .subscribe()
            .unwrap_or_else(|_| panic!("positions_multi failed for {}", test_case.description));
        subscriptions.push(sub);
    }

    // Drop subscriptions to trigger cancellation messages in sync mode
    drop(subscriptions);

    let count = request_message_count(&message_bus);
    assert_eq!(count, test_cases.len() * 2, "subscribe + cancel for each case");
}

#[test]
fn subscription_lifecycle() {
    use super::common::test_tables::{subscription_lifecycle_test_cases, SubscriptionType};

    let test_cases = subscription_lifecycle_test_cases();
    let (client, message_bus) = create_blocking_test_client();

    // Test each subscription type individually to avoid lifetime issues
    for test_case in &test_cases {
        match &test_case.subscription_type {
            SubscriptionType::PnL { account, model_code } => {
                let account_id = AccountId(account.clone());
                let model = model_code.as_ref().map(|s| ModelCode(s.clone()));
                let sub = client
                    .pnl(&account_id)
                    .with_model_code(model.as_ref())
                    .subscribe()
                    .unwrap_or_else(|_| panic!("PnL subscription failed for {}", test_case.description));
                drop(sub);
            }
            SubscriptionType::Positions => {
                let sub = client
                    .positions()
                    .unwrap_or_else(|_| panic!("Positions subscription failed for {}", test_case.description));
                drop(sub);
            }
            SubscriptionType::AccountSummary { group, tags } => {
                let group_id = AccountGroup(group.clone());
                let tag_refs: Vec<&str> = tags.iter().map(|s| s.as_str()).collect();
                let sub = client
                    .account_summary(&group_id, &tag_refs)
                    .unwrap_or_else(|_| panic!("Account Summary subscription failed for {}", test_case.description));
                drop(sub);
            }
            SubscriptionType::PositionsMulti { account, model_code } => {
                let account_id = account.as_ref().map(|s| AccountId(s.clone()));
                let model = model_code.as_ref().map(|s| ModelCode(s.clone()));
                let sub = client
                    .positions_multi()
                    .with_filters(account_id.as_ref(), model.as_ref())
                    .subscribe()
                    .unwrap_or_else(|_| panic!("Positions Multi subscription failed for {}", test_case.description));
                drop(sub);
            }
            SubscriptionType::PnLSingle {
                account,
                contract_id,
                model_code,
            } => {
                let account_id = AccountId(account.clone());
                let contract = ContractId(*contract_id);
                let model = model_code.as_ref().map(|s| ModelCode(s.clone()));
                let sub = client
                    .pnl_single(&account_id, contract)
                    .with_model_code(model.as_ref())
                    .subscribe()
                    .unwrap_or_else(|_| panic!("PnL Single subscription failed for {}", test_case.description));
                drop(sub);
            }
        }
    }

    let count = request_message_count(&message_bus);
    assert_eq!(count, test_cases.len() * 2, "subscribe + cancel for each case");
}

#[test]
fn account_updates_stream_handling() {
    use crate::accounts::AccountUpdate;

    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![
        proto_response(IncomingMessages::AccountValue, account_value().encode_proto()),
        proto_response(IncomingMessages::AccountValue, account_value().encode_proto()),
        proto_response(IncomingMessages::AccountValue, account_value().encode_proto()),
        proto_response(IncomingMessages::AccountDownloadEnd, account_download_end().encode_proto()),
    ]));
    let client = Client::stubbed(message_bus.clone(), server_versions::SIZE_RULES);

    let account = AccountId(TEST_ACCOUNT.to_string());
    let subscription = client.account_updates(&account).expect("account_updates failed");

    let mut update_count = 0;
    for update_result in subscription.iter_data() {
        match update_result.expect("subscription error") {
            AccountUpdate::AccountValue(_) => {
                update_count += 1;
            }
            AccountUpdate::End => {
                break;
            }
            _ => {} // Ignore other update types
        }
    }

    assert_eq!(update_count, 3, "Expected 3 account value updates");

    assert!(request_message_count(&message_bus) >= 1, "Expected at least subscribe message");
    assert_request(&message_bus, 0, &request_account_updates().account(TEST_ACCOUNT));
}

#[test]
fn server_time_millis() {
    use time::macros::datetime;

    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![proto_response(
        IncomingMessages::CurrentTimeInMillis,
        current_time_in_millis().millis(1_678_890_000_123).encode_proto(),
    )]));
    let client = Client::stubbed(message_bus.clone(), server_versions::CURRENT_TIME_IN_MILLIS);

    let result = client.server_time_millis().expect("server_time_millis failed");
    assert_eq!(result, datetime!(2023-03-15 14:20:00.123 UTC));
    assert_eq!(request_message_count(&message_bus), 1);
    assert_request(&message_bus, 0, &request_current_time_in_millis());
}

#[test]
fn server_time_millis_no_response() {
    let (client, message_bus) = create_blocking_test_client_with_version(server_versions::CURRENT_TIME_IN_MILLIS);

    let result = client.server_time_millis();
    assert!(
        matches!(result, Err(Error::UnexpectedEndOfStream)),
        "expected UnexpectedEndOfStream, got {result:?}"
    );
    assert_eq!(request_message_count(&message_bus), 1);
    assert_request(&message_bus, 0, &request_current_time_in_millis());
}

#[test]
fn soft_dollar_tiers_works() {
    let (client, message_bus) = create_blocking_test_client_with_ordered_proto_responses(vec![proto_response(
        IncomingMessages::SoftDollarTier,
        soft_dollar_tiers()
            .request_id(TEST_REQ_ID_FIRST)
            .tier("Tier1", "value1", "Tier 1")
            .tier("Tier2", "value2", "Tier 2")
            .encode_proto(),
    )]);

    let tiers = client.soft_dollar_tiers().expect("soft_dollar_tiers failed");
    assert_eq!(tiers.len(), 2);
    assert_eq!(tiers[0].name, "Tier1");
    assert_eq!(tiers[0].value, "value1");
    assert_eq!(tiers[0].display_name, "Tier 1");
    assert_eq!(request_message_count(&message_bus), 1);
    assert_request(&message_bus, 0, &soft_dollar_tiers_request().request_id(TEST_REQ_ID_FIRST));
}

#[test]
fn user_info_works() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![proto_response(
        IncomingMessages::UserInfo,
        user_info().request_id(TEST_REQ_ID_FIRST).white_branding_id("brand-xyz").encode_proto(),
    )]));
    let client = Client::stubbed(message_bus.clone(), server_versions::USER_INFO);

    let info = client.user_info().expect("user_info failed");
    assert_eq!(info.white_branding_id, "brand-xyz");
    assert_eq!(request_message_count(&message_bus), 1);
    assert_request(&message_bus, 0, &user_info_request().request_id(TEST_REQ_ID_FIRST));
}

#[test]
fn request_fa() {
    use crate::accounts::FaDataType;

    let (client, message_bus) = create_blocking_test_client_with_ordered_proto_responses(vec![proto_response(
        IncomingMessages::ReceiveFA,
        receive_fa().fa_data_type(1).xml("<groups/>").encode_proto(),
    )]);

    let cfg = client.request_fa(FaDataType::Groups).expect("request_fa failed");
    assert_eq!(cfg.fa_data_type, FaDataType::Groups);
    assert_eq!(cfg.xml, "<groups/>");
    assert_eq!(request_message_count(&message_bus), 1);
    assert_request(&message_bus, 0, &fa_request().fa_data_type(FaDataType::Groups as i32));
}

#[test]
fn request_fa_skips_another_datasets_frame() {
    use crate::accounts::FaDataType;

    // A concurrent request_fa(AccountAliases) was answered first; every
    // live request_fa receives that frame too.
    let (client, message_bus) = create_blocking_test_client_with_ordered_proto_responses(vec![
        proto_response(
            IncomingMessages::ReceiveFA,
            receive_fa()
                .fa_data_type(FaDataType::AccountAliases as i32)
                .xml("<aliases/>")
                .encode_proto(),
        ),
        proto_response(
            IncomingMessages::ReceiveFA,
            receive_fa().fa_data_type(FaDataType::Groups as i32).xml("<groups/>").encode_proto(),
        ),
    ]);

    let cfg = client.request_fa(FaDataType::Groups).expect("request_fa failed");
    assert_eq!(cfg.fa_data_type, FaDataType::Groups);
    assert_eq!(cfg.xml, "<groups/>");
    assert_eq!(request_message_count(&message_bus), 1);
}

#[test]
fn replace_fa() {
    use crate::accounts::FaDataType;

    let (client, message_bus) = create_blocking_test_client_with_ordered_proto_responses(vec![proto_response(
        IncomingMessages::ReplaceFAEnd,
        replace_fa_end().request_id(TEST_REQ_ID_FIRST).text("ok").encode_proto(),
    )]);

    let result = client.replace_fa(FaDataType::AccountAliases, "<aliases/>").expect("replace_fa failed");
    assert_eq!(result.text, "ok");
    assert_eq!(request_message_count(&message_bus), 1);
    assert_request(
        &message_bus,
        0,
        &fa_replace_request()
            .request_id(TEST_REQ_ID_FIRST)
            .fa_data_type(FaDataType::AccountAliases as i32)
            .xml("<aliases/>"),
    );
}

#[test]
fn set_server_log_level() {
    use crate::accounts::ServerLogLevel;

    let (client, message_bus) = create_blocking_test_client();
    client.set_server_log_level(ServerLogLevel::Detail).expect("set_server_log_level failed");
    assert_eq!(request_message_count(&message_bus), 1);
    assert_request(&message_bus, 0, &set_server_log_level_request().log_level(ServerLogLevel::Detail as i32));
}

#[test]
fn verify_request_works() {
    let (client, message_bus) = create_blocking_test_client_with_ordered_proto_responses(vec![proto_response(
        IncomingMessages::VerifyMessageApi,
        verify_message_api().api_data("challenge-payload").encode_proto(),
    )]);

    let challenge = client.verify_request("MyApp", "1.0").expect("verify_request failed");
    assert_eq!(challenge.api_data, "challenge-payload");
    assert_eq!(request_message_count(&message_bus), 1);
    assert_request(&message_bus, 0, &verify_request().api_name("MyApp").api_version("1.0"));
}

#[test]
fn verify_message() {
    let (client, message_bus) = create_blocking_test_client_with_ordered_proto_responses(vec![proto_response(
        IncomingMessages::VerifyCompleted,
        verify_completed().successful(true).error_text("").encode_proto(),
    )]);

    let result = client.verify_message("signed").expect("verify_message failed");
    assert!(result.is_successful);
    assert_eq!(result.error_text, "");
    assert_eq!(request_message_count(&message_bus), 1);
    assert_request(&message_bus, 0, &verify_message_request().api_data("signed"));
}

fn summary_frame(tag: &str, value: &str, currency: &str) -> RoutedItem {
    RoutedItem::Response(proto_response(
        IncomingMessages::AccountSummary,
        account_summary().tag(tag).value(value).currency(currency).encode_proto(),
    ))
}

fn end_frame() -> RoutedItem {
    RoutedItem::Response(proto_response(IncomingMessages::AccountSummaryEnd, account_summary_end().encode_proto()))
}

fn snapshots_over_channel(quiet: Duration) -> (AccountSummarySnapshots, crossbeam::channel::Sender<RoutedItem>) {
    let (sender, receiver) = crossbeam::channel::unbounded::<RoutedItem>();
    let (signaler, _signaler_rx) = crossbeam::channel::unbounded();
    let internal = SubscriptionBuilder::new()
        .receiver(receiver)
        .signaler(signaler)
        .lease(Lease::new())
        .request_id(RequestId::nth(1))
        .build();
    let subscription = Subscription::new(Arc::new(MessageBusStub::default()), internal, DecoderContext::default());

    let snapshots = AccountSummarySnapshots {
        subscription,
        builder: SnapshotBuilder::default(),
        quiet,
    };

    (snapshots, sender)
}

fn values(snapshot: &AccountSummarySnapshot) -> Vec<(&str, &str, &str)> {
    snapshot
        .iter()
        .map(|row| (row.tag.as_str(), row.currency.as_str(), row.value.as_str()))
        .collect()
}

#[test]
fn account_summary_snapshots_emit_at_end_then_after_quiet_period() {
    let (mut snapshots, tx) = snapshots_over_channel(Duration::from_millis(50));

    tx.send(summary_frame("NetLiquidation", "100.0", "USD")).unwrap();
    tx.send(summary_frame("BuyingPower", "400.0", "USD")).unwrap();
    tx.send(end_frame()).unwrap();
    let initial = snapshots.next().unwrap().unwrap();

    tx.send(summary_frame("NetLiquidation", "101.5", "USD")).unwrap();
    let refreshed = snapshots.next().unwrap().unwrap();

    assert_eq!(
        values(&initial),
        vec![("BuyingPower", "USD", "400.0"), ("NetLiquidation", "USD", "100.0")]
    );
    assert_eq!(
        values(&refreshed),
        vec![("BuyingPower", "USD", "400.0"), ("NetLiquidation", "USD", "101.5")]
    );
}

#[test]
fn account_summary_snapshots_end_when_subscription_closes() {
    let (mut snapshots, tx) = snapshots_over_channel(Duration::from_millis(50));

    tx.send(summary_frame("NetLiquidation", "100.0", "USD")).unwrap();
    drop(tx);
    let last = snapshots.next().unwrap().unwrap();
    let after = snapshots.next();

    assert_eq!(values(&last), vec![("NetLiquidation", "USD", "100.0")]);
    assert!(after.is_none());
}

#[test]
fn account_summary_snapshots_wait_for_end_on_slow_initial_rows_and_skip_end_without_changes() {
    let (mut snapshots, tx) = snapshots_over_channel(Duration::from_millis(50));

    tx.send(summary_frame("NetLiquidation", "100.0", "USD")).unwrap();
    let sender = {
        let tx = tx.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            tx.send(summary_frame("BuyingPower", "400.0", "USD")).unwrap();
            tx.send(end_frame()).unwrap();
        })
    };
    let first = snapshots.next().unwrap().unwrap();
    sender.join().unwrap();

    tx.send(end_frame()).unwrap();
    tx.send(summary_frame("NetLiquidation", "101.0", "USD")).unwrap();
    let second = snapshots.next().unwrap().unwrap();

    assert_eq!(values(&first), vec![("BuyingPower", "USD", "400.0"), ("NetLiquidation", "USD", "100.0")]);
    assert_eq!(values(&second), vec![("BuyingPower", "USD", "400.0"), ("NetLiquidation", "USD", "101.0")]);
}

#[test]
fn client_account_summary_snapshots_sends_request_and_yields_snapshot_at_end() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![
        proto_response(
            IncomingMessages::AccountSummary,
            account_summary().tag("NetLiquidation").value("100.0").currency("USD").encode_proto(),
        ),
        proto_response(IncomingMessages::AccountSummaryEnd, account_summary_end().encode_proto()),
    ]));
    let client = Client::stubbed(message_bus.clone(), server_versions::SIZE_RULES);
    let group = AccountGroup("All".to_string());
    let tags = &[AccountSummaryTags::NET_LIQUIDATION];

    let mut snapshots = client
        .account_summary_snapshots(&group, tags, Duration::from_secs(1))
        .expect("request account_summary_snapshots failed");
    let snapshot = snapshots.next().unwrap().unwrap();
    drop(snapshots);

    assert_eq!(values(&snapshot), vec![("NetLiquidation", "USD", "100.0")]);
    assert_eq!(request_message_count(&message_bus), 2);
    assert_request(
        &message_bus,
        0,
        &request_account_summary()
            .request_id(TEST_REQ_ID_FIRST)
            .group("All")
            .tags([AccountSummaryTags::NET_LIQUIDATION]),
    );
    assert_request(&message_bus, 1, &cancel_account_summary().request_id(TEST_REQ_ID_FIRST));
}

#[test]
fn account_summary_snapshots_cancel_sends_cancel_and_ends() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![
        proto_response(
            IncomingMessages::AccountSummary,
            account_summary().tag("NetLiquidation").value("100.0").currency("USD").encode_proto(),
        ),
        proto_response(IncomingMessages::AccountSummaryEnd, account_summary_end().encode_proto()),
    ]));
    let client = Client::stubbed(message_bus.clone(), server_versions::SIZE_RULES);
    let group = AccountGroup("All".to_string());

    let mut snapshots = client
        .account_summary_snapshots(&group, &[AccountSummaryTags::NET_LIQUIDATION], Duration::from_secs(1))
        .expect("request account_summary_snapshots failed");
    snapshots.next().unwrap().unwrap();
    snapshots.cancel();

    assert!(snapshots.next().is_none(), "iteration ends after cancel");
    assert_eq!(request_message_count(&message_bus), 2);
    assert_request(&message_bus, 1, &cancel_account_summary().request_id(TEST_REQ_ID_FIRST));
}

fn resubscribing_bus(stub: MessageBusStub) -> (Client, Arc<MessageBusStub>) {
    let message_bus = Arc::new(stub.keeping_channels_open());
    (Client::stubbed(message_bus.clone(), server_versions::SIZE_RULES), message_bus)
}

fn net_liquidation_dump() -> MessageBusStub {
    MessageBusStub::with_ordered_responses(vec![
        proto_response(
            IncomingMessages::AccountSummary,
            account_summary().tag("NetLiquidation").value("100.0").currency("USD").encode_proto(),
        ),
        proto_response(IncomingMessages::AccountSummaryEnd, account_summary_end().encode_proto()),
    ])
}

/// The transport's reset of every open subscription when the socket drops.
fn drop_connection(message_bus: &MessageBusStub) {
    message_bus.start_new_session();
    message_bus.send_to_open_subscriptions(RoutedItem::Error(Error::ConnectionReset));
}

#[test]
fn account_summary_data_lost_replaces_the_request_but_maintained_keeps_it() {
    let (client, message_bus) = resubscribing_bus(net_liquidation_dump());
    let group = AccountGroup("All".to_string());
    let tags = &[AccountSummaryTags::NET_LIQUIDATION, AccountSummaryTags::BUYING_POWER];
    let mut snapshots = client
        .account_summary_snapshots_resubscribing(&group, tags, Duration::from_millis(1))
        .unwrap();
    let initial = snapshots.next().unwrap().unwrap();
    let farms = client.message_bus.farm_watch();
    farms.observe(&test_notice(1102, "account data maintained"));
    message_bus.send_to_open_subscriptions(summary_frame("BuyingPower", "400.0", "USD"));
    let maintained = snapshots.next().unwrap().unwrap();
    assert_eq!(request_message_count(&message_bus), 1);

    message_bus.send_to_open_subscriptions(summary_frame("BuyingPower", "900.0", "USD"));
    farms.observe(&test_notice(1101, "account data lost"));
    let gap = snapshots.next();
    assert!(matches!(gap, Some(Err(Error::Notice(notice))) if notice.code == 1101));
    let fresh = snapshots.next().unwrap().unwrap();
    snapshots.cancel();

    assert_eq!(values(&initial), [("NetLiquidation", "USD", "100.0")]);
    assert_eq!(values(&maintained), [("BuyingPower", "USD", "400.0"), ("NetLiquidation", "USD", "100.0")]);
    assert_eq!(values(&fresh), [("NetLiquidation", "USD", "100.0")]);
    assert_eq!(request_message_count(&message_bus), 4);
    assert_request(&message_bus, 1, &cancel_account_summary().request_id(TEST_REQ_ID_FIRST));
    assert_request(
        &message_bus,
        2,
        &request_account_summary()
            .request_id(TEST_REQ_ID_FIRST + 1)
            .group("All")
            .tags(tags.iter().copied()),
    );
    assert_request(&message_bus, 3, &cancel_account_summary().request_id(TEST_REQ_ID_FIRST + 1));
}

#[test]
fn account_summary_snapshots_resubscribing_starts_a_fresh_snapshot_after_reconnect() {
    let (client, message_bus) = resubscribing_bus(net_liquidation_dump());
    let group = AccountGroup("All".to_string());
    let tags = &[AccountSummaryTags::NET_LIQUIDATION, AccountSummaryTags::BUYING_POWER];

    let mut snapshots = client
        .account_summary_snapshots_resubscribing(&group, tags, Duration::from_millis(50))
        .expect("request account_summary_snapshots_resubscribing failed");
    let initial = snapshots.next().unwrap().unwrap();
    message_bus.send_to_open_subscriptions(summary_frame("BuyingPower", "400.0", "USD"));
    let pushed = snapshots.next().unwrap().unwrap();
    drop_connection(&message_bus);
    let gap = snapshots.next().unwrap();
    let fresh = snapshots.next().unwrap().unwrap();
    drop(snapshots);

    assert_eq!(values(&initial), vec![("NetLiquidation", "USD", "100.0")]);
    assert_eq!(values(&pushed), vec![("BuyingPower", "USD", "400.0"), ("NetLiquidation", "USD", "100.0")]);
    assert!(
        matches!(&gap, Err(Error::Gap(Gap::Reconnected))),
        "expected the reconnect notice, got {gap:?}"
    );
    assert_eq!(values(&fresh), vec![("NetLiquidation", "USD", "100.0")]);
    let request = |id| {
        request_account_summary()
            .request_id(id)
            .group("All")
            .tags([AccountSummaryTags::NET_LIQUIDATION, AccountSummaryTags::BUYING_POWER])
    };
    assert_eq!(request_message_count(&message_bus), 3);
    assert_request(&message_bus, 0, &request(TEST_REQ_ID_FIRST));
    assert_request(&message_bus, 1, &request(TEST_REQ_ID_FIRST + 1));
    assert_request(&message_bus, 2, &cancel_account_summary().request_id(TEST_REQ_ID_FIRST + 1));
}

/// Opened from an `Arc<Client>`, the iterator owns its client handle: it moves into a spawned
/// thread after the first snapshot and resubscribes there.
#[test]
fn account_summary_snapshots_resubscribing_from_arc_runs_in_a_spawned_thread() {
    let (client, message_bus) = resubscribing_bus(net_liquidation_dump());
    let client = Arc::new(client);
    let group = AccountGroup("All".to_string());

    let mut snapshots = AccountSummarySnapshotsResubscribing::subscribe(
        Arc::clone(&client),
        &group,
        &[AccountSummaryTags::NET_LIQUIDATION],
        Duration::from_millis(50),
    )
    .expect("request account_summary_snapshots_resubscribing failed");
    let initial = snapshots.next().unwrap().unwrap();
    let thread = std::thread::spawn(move || {
        let gap = snapshots.next().unwrap();
        let fresh = snapshots.next().unwrap().unwrap();
        (gap, fresh)
    });
    drop_connection(&message_bus);
    let (gap, fresh) = thread.join().expect("thread panicked");

    assert_eq!(values(&initial), vec![("NetLiquidation", "USD", "100.0")]);
    assert!(
        matches!(&gap, Err(Error::Gap(Gap::Reconnected))),
        "expected the reconnect notice, got {gap:?}"
    );
    assert_eq!(values(&fresh), vec![("NetLiquidation", "USD", "100.0")]);
    let request = |id| {
        request_account_summary()
            .request_id(id)
            .group("All")
            .tags([AccountSummaryTags::NET_LIQUIDATION])
    };
    assert_request(&message_bus, 0, &request(TEST_REQ_ID_FIRST));
    assert_request(&message_bus, 1, &request(TEST_REQ_ID_FIRST + 1));
}

#[test]
fn account_summary_snapshots_resubscribing_ends_when_the_reconnect_gives_up() {
    let (client, message_bus) = resubscribing_bus(net_liquidation_dump().with_failed_reconnect());
    let group = AccountGroup("All".to_string());

    let mut snapshots = client
        .account_summary_snapshots_resubscribing(&group, &[AccountSummaryTags::NET_LIQUIDATION], Duration::from_millis(50))
        .expect("request account_summary_snapshots_resubscribing failed");
    snapshots.next().unwrap().unwrap();
    drop_connection(&message_bus);
    let failed = snapshots.next();
    let after = snapshots.next();

    assert!(matches!(failed, Some(Err(Error::ConnectionFailed))), "got {failed:?}");
    assert!(after.is_none(), "got {after:?}");
    assert_eq!(request_message_count(&message_bus), 1);
}

#[test]
fn account_summary_snapshots_resubscribing_retries_failed_reopen_send() {
    let (client, message_bus) = resubscribing_bus(net_liquidation_dump());
    let group = AccountGroup("All".to_string());
    let tags = &[AccountSummaryTags::NET_LIQUIDATION];
    let mut snapshots = client
        .account_summary_snapshots_resubscribing(&group, tags, Duration::from_millis(50))
        .unwrap();
    snapshots.next().unwrap().unwrap();

    message_bus.fail_next_request_send();
    drop_connection(&message_bus);
    let gap = snapshots.next();
    let fresh = snapshots.next().unwrap().unwrap();

    assert!(matches!(&gap, Some(Err(Error::Gap(Gap::Reconnected)))), "got {gap:?}");
    assert_eq!(values(&fresh), vec![("NetLiquidation", "USD", "100.0")]);
    assert_eq!(request_message_count(&message_bus), 3);
    for index in 0..3 {
        let request = request_account_summary()
            .request_id(TEST_REQ_ID_FIRST + index as i32)
            .group("All")
            .tags(*tags);
        assert_request(&message_bus, index, &request);
    }
}

/// The reopen sent after the reconnect goes at once. Each one lost to another reset is
/// retried after the transport reconnect's next delay: 1 s, then 2 s, then 3 s.
#[test]
fn account_summary_snapshots_resubscribing_backs_off_between_repeated_reopen_failures() {
    let (client, message_bus) = resubscribing_bus(net_liquidation_dump());
    let group = AccountGroup("All".to_string());
    let tags = &[AccountSummaryTags::NET_LIQUIDATION];
    let mut snapshots = client
        .account_summary_snapshots_resubscribing(&group, tags, Duration::from_millis(50))
        .unwrap();
    snapshots.next().unwrap().unwrap();

    message_bus.fail_next_request_sends(3);
    drop_connection(&message_bus);
    let gap = snapshots.next();
    let fresh = snapshots.next().unwrap().unwrap();

    assert!(matches!(&gap, Some(Err(Error::Gap(Gap::Reconnected)))), "got {gap:?}");
    assert_eq!(values(&fresh), vec![("NetLiquidation", "USD", "100.0")]);
    assert_eq!(message_bus.sleeps(), [1, 2, 3].map(Duration::from_secs));
    assert_eq!(request_message_count(&message_bus), 5);
}

/// A client shutdown ends the backoff wait: the stream yields `Error::Shutdown` and ends
/// without sending another reopen.
#[test]
fn account_summary_snapshots_resubscribing_shutdown_ends_the_backoff() {
    let (client, message_bus) = resubscribing_bus(net_liquidation_dump());
    let group = AccountGroup("All".to_string());
    let tags = &[AccountSummaryTags::NET_LIQUIDATION];
    let mut snapshots = client
        .account_summary_snapshots_resubscribing(&group, tags, Duration::from_millis(50))
        .unwrap();
    snapshots.next().unwrap().unwrap();

    message_bus.fail_next_request_send();
    crate::transport::MessageBus::ensure_shutdown(message_bus.as_ref());
    drop_connection(&message_bus);
    let ended = snapshots.next();
    let after = snapshots.next();

    assert!(matches!(ended, Some(Err(Error::Shutdown))), "got {ended:?}");
    assert!(after.is_none(), "got {after:?}");
    assert_eq!(message_bus.sleeps(), [Duration::from_secs(1)]);
    assert_eq!(request_message_count(&message_bus), 2);
}

#[test]
fn account_summary_snapshots_resubscribing_cancel_sends_cancel_and_ends() {
    // Not kept open: the stub would hold the channel open after the cancel, where the real bus closes it.
    let message_bus = Arc::new(net_liquidation_dump());
    let client = Client::stubbed(message_bus.clone(), server_versions::SIZE_RULES);
    let group = AccountGroup("All".to_string());

    let mut snapshots = client
        .account_summary_snapshots_resubscribing(&group, &[AccountSummaryTags::NET_LIQUIDATION], Duration::from_millis(50))
        .expect("request account_summary_snapshots_resubscribing failed");
    snapshots.next().unwrap().unwrap();
    snapshots.cancel();
    let after = snapshots.next();

    assert!(after.is_none(), "got {after:?}");
    assert_eq!(request_message_count(&message_bus), 2);
    assert_request(&message_bus, 1, &cancel_account_summary().request_id(TEST_REQ_ID_FIRST));
}

/// A positions request answered only by a request-less 2151 (#1323): the
/// `iter_data()` loop ends with `Err(Error::Notice)` instead of waiting forever.
#[test]
fn positions_unavailable_ends_iter_data() {
    use crate::common::test_utils::helpers::error_envelope;
    use crate::messages::POSITIONS_UNAVAILABLE_CODE;
    use prost::Message;

    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![proto_response(
        IncomingMessages::Error,
        error_envelope(Some(-1), Some(POSITIONS_UNAVAILABLE_CODE), "Positions info is not available yet.").encode_to_vec(),
    )]));
    let client = Client::stubbed(message_bus, server_versions::PROTOBUF_REST_MESSAGES_3);

    let subscription = client.positions().expect("request positions failed");
    let items: Vec<_> = subscription.iter_data().collect();
    match items.as_slice() {
        [Err(crate::Error::Notice(notice))] => assert_eq!(notice.code, POSITIONS_UNAVAILABLE_CODE),
        other => panic!("expected one Err(Notice(2151)), got {other:?}"),
    }
}
