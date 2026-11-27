use super::*;
use crate::accounts::common::test_tables::{OptionalFilters, OptionalModelCode};
use crate::accounts::types::ModelCode;
use crate::common::test_utils::helpers::*;
use crate::messages::IncomingMessages;
use crate::stubs::{MessageBusStub, TEST_BROADCAST_CAPACITY};
use crate::subscriptions::common::{DecoderContext, RoutedItem};
use crate::subscriptions::{Gap, SubscriptionItem};
use crate::testdata::builders::accounts::{
    account_download_end, account_summary, account_summary_end, account_update_multi, account_update_multi_end, account_value,
    cancel_account_summary, cancel_account_updates_multi, cancel_pnl, cancel_pnl_single, current_time, fa_replace_request, fa_request, family_codes,
    managed_accounts, receive_fa, replace_fa_end, request_account_summary, request_account_updates, request_account_updates_multi,
    request_current_time, request_family_codes, request_managed_accounts, request_pnl, request_pnl_single, set_server_log_level_request,
    soft_dollar_tiers, soft_dollar_tiers_request, user_info, user_info_request, verify_completed, verify_message_api, verify_message_request,
    verify_request,
};
use crate::testdata::builders::positions::{
    cancel_positions, cancel_positions_multi, position, position_end, position_multi, position_multi_end, request_positions, request_positions_multi,
};
use crate::testdata::builders::ResponseProtoEncoder;
use crate::transport::r#async::AsyncInternalSubscription;
use crate::{server_versions, Client};
use futures::StreamExt;
use std::sync::Arc;
use std::time::Duration;

#[tokio::test]
async fn positions() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![
        proto_response(IncomingMessages::Position, position().encode_proto()),
        proto_response(IncomingMessages::PositionEnd, position_end().encode_proto()),
    ]));
    let client = Client::stubbed(message_bus.clone(), server_versions::SIZE_RULES);

    let mut subscription = client.positions().await.expect("request positions failed");

    let first_update = subscription.next().await;
    assert!(
        matches!(first_update, Some(Ok(SubscriptionItem::Data(PositionUpdate::Position(_))))),
        "Expected PositionUpdate::Position, got {:?}",
        first_update
    );

    let second_update = subscription.next().await;
    assert!(
        matches!(second_update, Some(Ok(SubscriptionItem::Data(PositionUpdate::PositionEnd)))),
        "Expected PositionUpdate::PositionEnd, got {:?}",
        second_update
    );

    drop(subscription); // Trigger cancellation
    tokio::time::sleep(tokio::time::Duration::from_millis(50)).await;

    assert_eq!(request_message_count(&message_bus), 2);
    assert_request(&message_bus, 0, &request_positions());
    assert_request(&message_bus, 1, &cancel_positions());
}

#[tokio::test]
async fn positions_multi() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![
        proto_response(IncomingMessages::PositionMulti, position_multi().encode_proto()),
        proto_response(IncomingMessages::PositionMultiEnd, position_multi_end().encode_proto()),
    ]));
    let client = Client::stubbed(message_bus.clone(), server_versions::SIZE_RULES);

    let account = Some(AccountId(TEST_ACCOUNT.to_string()));
    let model_code = Some(ModelCode(TEST_MODEL_CODE.to_string()));

    let mut subscription = client
        .positions_multi()
        .with_filters(account.as_ref(), model_code.as_ref())
        .subscribe()
        .await
        .expect("request positions_multi failed");

    let first_update = subscription.next().await;
    assert!(
        matches!(first_update, Some(Ok(SubscriptionItem::Data(PositionUpdateMulti::Position(_))))),
        "Expected PositionUpdateMulti::Position"
    );

    let second_update = subscription.next().await;
    assert!(
        matches!(second_update, Some(Ok(SubscriptionItem::Data(PositionUpdateMulti::PositionEnd)))),
        "Expected PositionUpdateMulti::PositionEnd"
    );

    drop(subscription); // Trigger cancellation
    tokio::time::sleep(tokio::time::Duration::from_millis(50)).await;

    assert_eq!(request_message_count(&message_bus), 2);
    assert_request(
        &message_bus,
        0,
        &request_positions_multi()
            .request_id(TEST_REQ_ID_FIRST)
            .account(TEST_ACCOUNT)
            .model_code(TEST_MODEL_CODE),
    );
    assert_request(&message_bus, 1, &cancel_positions_multi().request_id(TEST_REQ_ID_FIRST));
}

#[tokio::test]
async fn account_summary_works() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![
        proto_response(IncomingMessages::AccountSummary, account_summary().encode_proto()),
        proto_response(IncomingMessages::AccountSummaryEnd, account_summary_end().encode_proto()),
    ]));
    let client = Client::stubbed(message_bus.clone(), server_versions::SIZE_RULES);

    let group = AccountGroup("All".to_string());
    let tags = &[AccountSummaryTags::ACCOUNT_TYPE];

    let mut subscription = client.account_summary(&group, tags).await.expect("request account_summary failed");

    let first_update = subscription.next().await;
    match first_update {
        Some(Ok(SubscriptionItem::Data(AccountSummaryResult::Summary(summary)))) => {
            assert_eq!(summary.account, TEST_ACCOUNT);
            assert_eq!(summary.tag, AccountSummaryTags::ACCOUNT_TYPE);
            assert_eq!(summary.value, "FA");
        }
        _ => panic!("Expected AccountSummaryResult::Summary, got {first_update:?}"),
    }

    let second_update = subscription.next().await;
    assert!(
        matches!(second_update, Some(Ok(SubscriptionItem::Data(AccountSummaryResult::End)))),
        "Expected AccountSummaryResult::End, got {:?}",
        second_update
    );

    drop(subscription); // Trigger cancellation
    tokio::time::sleep(tokio::time::Duration::from_millis(50)).await;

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

#[tokio::test]
async fn pnl() {
    let (client, message_bus) = create_test_client();

    let account = AccountId(TEST_ACCOUNT.to_string());
    let model_code = Some(ModelCode(TEST_MODEL_CODE.to_string()));

    let subscription1 = client
        .pnl(&account)
        .with_model_code(model_code.as_ref())
        .subscribe()
        .await
        .expect("request pnl failed");
    drop(subscription1);
    tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;

    let subscription2 = client.pnl(&account).subscribe().await.expect("request pnl failed");
    drop(subscription2);
    tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;

    assert_eq!(request_message_count(&message_bus), 4);
    assert_request(&message_bus, 0, &request_pnl().request_id(TEST_REQ_ID_FIRST));
    assert_request(&message_bus, 1, &cancel_pnl().request_id(TEST_REQ_ID_FIRST));
    assert_request(&message_bus, 2, &request_pnl().request_id(TEST_REQ_ID_FIRST + 1).no_model_code());
    assert_request(&message_bus, 3, &cancel_pnl().request_id(TEST_REQ_ID_FIRST + 1));
}

#[tokio::test]
async fn pnl_single() {
    let (client, message_bus) = create_test_client();

    let account = AccountId(TEST_ACCOUNT.to_string());
    let contract_id = ContractId(TEST_CONTRACT_ID);
    let model_code = Some(ModelCode(TEST_MODEL_CODE.to_string()));

    let subscription1 = client
        .pnl_single(&account, contract_id)
        .with_model_code(model_code.as_ref())
        .subscribe()
        .await
        .expect("request pnl_single failed");
    drop(subscription1);
    tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;

    let subscription2 = client
        .pnl_single(&account, contract_id)
        .subscribe()
        .await
        .expect("request pnl_single failed");
    drop(subscription2);
    tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;

    assert_eq!(request_message_count(&message_bus), 4);
    assert_request(&message_bus, 0, &request_pnl_single().request_id(TEST_REQ_ID_FIRST));
    assert_request(&message_bus, 1, &cancel_pnl_single().request_id(TEST_REQ_ID_FIRST));
    assert_request(&message_bus, 2, &request_pnl_single().request_id(TEST_REQ_ID_FIRST + 1).no_model_code());
    assert_request(&message_bus, 3, &cancel_pnl_single().request_id(TEST_REQ_ID_FIRST + 1));
}

#[tokio::test]
async fn managed_accounts_works() {
    let (client, message_bus) = create_test_client_with_ordered_proto_responses(vec![proto_response(
        IncomingMessages::ManagedAccounts,
        managed_accounts().accounts([TEST_ACCOUNT, TEST_ACCOUNT_2]).encode_proto(),
    )]);

    let accounts = client.managed_accounts().await.expect("request managed accounts failed");
    assert_eq!(accounts, &[TEST_ACCOUNT, TEST_ACCOUNT_2], "Valid accounts list mismatch");

    assert_eq!(request_message_count(&message_bus), 1);
    assert_request(&message_bus, 0, &request_managed_accounts());
}

#[tokio::test]
async fn managed_accounts_retry() {
    let (client, message_bus) = create_test_client_with_ordered_proto_responses(vec![proto_response(
        IncomingMessages::ManagedAccounts,
        managed_accounts().accounts([TEST_ACCOUNT, TEST_ACCOUNT_2]).encode_proto(),
    )]);

    let accounts = client.managed_accounts().await.expect("managed_accounts failed");
    assert_eq!(accounts, &[TEST_ACCOUNT, TEST_ACCOUNT_2], "Accounts list mismatch");

    assert_eq!(request_message_count(&message_bus), 1);
    assert_request(&message_bus, 0, &request_managed_accounts());
}

#[tokio::test]
async fn server_time() {
    use time::macros::datetime;

    let expected_datetime = datetime!(2023-03-15 14:20:00 UTC);

    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![proto_response(
        IncomingMessages::CurrentTime,
        current_time().encode_proto(),
    )]));
    let client = Client::stubbed(message_bus.clone(), server_versions::SIZE_RULES);

    let result = client.server_time().await;
    assert!(result.is_ok(), "Expected Ok, got Err: {:?}", result.err());
    assert_eq!(result.unwrap(), expected_datetime, "DateTime mismatch");

    assert_eq!(request_message_count(&message_bus), 1);
    assert_request(&message_bus, 0, &request_current_time());
}

#[tokio::test]
async fn family_codes_works() {
    use crate::accounts::FamilyCode;

    // Scenario 1: Success with multiple codes
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![proto_response(
        IncomingMessages::FamilyCodes,
        family_codes().push("ACC1", "FC1").push("ACC2", "FC2").encode_proto(),
    )]));
    let client = Client::stubbed(message_bus.clone(), server_versions::SIZE_RULES);

    let result = client.family_codes().await;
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
    let (client_no_msg, message_bus_no_msg) = create_test_client();
    let result_no_msg = client_no_msg.family_codes().await;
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
    let result_empty = client_empty.family_codes().await;
    assert!(result_empty.is_ok(), "Expected Ok for empty list");
    assert!(result_empty.unwrap().is_empty(), "Expected empty vector");
    assert_eq!(request_message_count(&message_bus_empty), 1);
    assert_request(&message_bus_empty, 0, &request_family_codes());
}

#[tokio::test]
async fn account_updates() {
    use crate::accounts::AccountUpdate;

    let account_name = AccountId(TEST_ACCOUNT.to_string());

    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![
        proto_response(IncomingMessages::AccountValue, account_value().encode_proto()),
        proto_response(IncomingMessages::AccountDownloadEnd, account_download_end().encode_proto()),
    ]));
    let client = Client::stubbed(message_bus.clone(), server_versions::SIZE_RULES);

    let mut subscription = client.account_updates(&account_name).await.expect("subscribe failed");

    let first_update = subscription.next().await;
    match first_update {
        Some(Ok(SubscriptionItem::Data(AccountUpdate::AccountValue(av)))) => {
            assert_eq!(av.key, "CashBalance");
            assert_eq!(av.value, "1000.00");
            assert_eq!(av.currency, "USD");
        }
        other => panic!("First update was not AccountValue: {other:?}"),
    }

    let second_update = subscription.next().await;
    assert!(
        matches!(second_update, Some(Ok(SubscriptionItem::Data(AccountUpdate::End)))),
        "Expected AccountUpdate::End, got {:?}",
        second_update
    );

    drop(subscription); // Trigger cancellation
    tokio::time::sleep(tokio::time::Duration::from_millis(50)).await;

    assert!(request_message_count(&message_bus) >= 2, "Expected subscribe and cancel messages");
    assert_request(&message_bus, 0, &request_account_updates().account(TEST_ACCOUNT));
}

#[tokio::test]
async fn account_updates_multi() {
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
    let mut subscription = client
        .account_updates_multi(LedgerOnly::Yes)
        .with_filters(account.as_ref(), None)
        .subscribe()
        .await
        .expect("request account_updates_multi failed");

    let expected_keys = &["CashBalance", "Currency", "StockMarketValue"];

    for key in expected_keys {
        let Some(Ok(SubscriptionItem::Data(update))) = subscription.next().await else {
            panic!("expected Data");
        };
        match update {
            AccountUpdateMulti::AccountMultiValue(value) => {
                assert_eq!(value.key, *key);
            }
            AccountUpdateMulti::End => {
                panic!("value expected")
            }
        }
    }

    let Some(Ok(SubscriptionItem::Data(end))) = subscription.next().await else {
        panic!("expected Data");
    };
    assert_eq!(end, AccountUpdateMulti::End);

    subscription.cancel().await;

    assert_eq!(request_message_count(&message_bus), 2);
    assert_request(
        &message_bus,
        0,
        &request_account_updates_multi()
            .request_id(TEST_REQ_ID_FIRST)
            .account(TEST_ACCOUNT)
            .ledger_and_nlv(true),
    );
    assert_request(&message_bus, 1, &cancel_account_updates_multi().request_id(TEST_REQ_ID_FIRST));
}

// Additional comprehensive tests

#[tokio::test]
async fn concurrent_subscriptions() {
    let (client, message_bus) = create_test_client();

    let account1 = AccountId("ACCOUNT1".to_string());
    let account2 = AccountId("ACCOUNT2".to_string());

    let sub1_future = client.pnl(&account1).subscribe();
    let sub2_future = client.pnl(&account2).subscribe();
    let sub3_future = client.positions();

    let (sub1, sub2, sub3) = tokio::join!(sub1_future, sub2_future, sub3_future);

    assert!(sub1.is_ok(), "First PnL subscription should succeed");
    assert!(sub2.is_ok(), "Second PnL subscription should succeed");
    assert!(sub3.is_ok(), "Positions subscription should succeed");

    drop(sub1.unwrap());
    drop(sub2.unwrap());
    drop(sub3.unwrap());

    tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;

    assert!(
        request_message_count(&message_bus) >= 6,
        "Expected at least 6 messages (3 subscribe + 3 cancel)"
    );
}

#[tokio::test]
async fn account_summary_multiple_tags() {
    use super::common::test_tables::account_summary_tag_test_cases;

    let test_cases = account_summary_tag_test_cases();

    for test_case in test_cases {
        let group = AccountGroup(test_case.group.clone());

        if test_case.expect_responses {
            let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![
                proto_response(IncomingMessages::AccountSummary, account_summary().encode_proto()),
                proto_response(IncomingMessages::AccountSummaryEnd, account_summary_end().encode_proto()),
            ]));
            let client = Client::stubbed(message_bus.clone(), server_versions::SIZE_RULES);

            let mut subscription = client
                .account_summary(&group, &test_case.tags)
                .await
                .unwrap_or_else(|_| panic!("account_summary failed for {}", test_case.description));

            let first_update = subscription.next().await;
            assert!(
                matches!(first_update, Some(Ok(SubscriptionItem::Data(AccountSummaryResult::Summary(_))))),
                "Expected summary for {}",
                test_case.description
            );

            let second_update = subscription.next().await;
            assert!(
                matches!(second_update, Some(Ok(SubscriptionItem::Data(AccountSummaryResult::End)))),
                "Expected end marker for {}",
                test_case.description
            );

            drop(subscription);
            tokio::time::sleep(tokio::time::Duration::from_millis(50)).await;

            if test_case.expected_tag_encoding.is_some() {
                assert!(
                    request_message_count(&message_bus) > 0,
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
            }
        } else {
            let (client, _) = create_test_client();

            let result = client.account_summary(&group, &test_case.tags).await;
            assert!(result.is_ok(), "account_summary should succeed for {}", test_case.description);
        }
    }
}

#[tokio::test]
async fn pnl_comprehensive() {
    use super::common::test_tables::pnl_parameter_test_cases;

    let test_cases = pnl_parameter_test_cases();
    let (client, message_bus) = create_test_client();
    let account = AccountId(TEST_ACCOUNT.to_string());
    let mut subscriptions = Vec::new();

    // Create all subscriptions
    for test_case in &test_cases {
        let model_code = test_case.model_code.as_ref().map(|s| ModelCode(s.clone()));
        let sub = client
            .pnl(&account)
            .with_model_code(model_code.as_ref())
            .subscribe()
            .await
            .unwrap_or_else(|_| panic!("PnL request failed for {}", test_case.description));
        subscriptions.push(sub);
    }

    // Drop subscriptions to trigger cancellation messages
    drop(subscriptions);
    tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;

    let count = request_message_count(&message_bus);
    assert_eq!(count, test_cases.len() * 2, "subscribe + cancel for each case");
}

#[tokio::test]
async fn pnl_single_edge_cases() {
    use super::common::test_tables::contract_id_test_cases;

    let test_cases = contract_id_test_cases();
    let (client, message_bus) = create_test_client();
    let account = AccountId(TEST_ACCOUNT.to_string());
    let mut subscriptions = Vec::new();

    // Create all subscriptions
    for test_case in &test_cases {
        let sub = client
            .pnl_single(&account, test_case.contract_id)
            .subscribe()
            .await
            .unwrap_or_else(|_| panic!("PnL single failed for {}", test_case.description));
        subscriptions.push(sub);
    }

    // Drop all subscriptions to trigger cancellation
    drop(subscriptions);
    tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;

    let count = request_message_count(&message_bus);
    assert_eq!(count, test_cases.len() * 2, "subscribe + cancel for each case");
}

#[tokio::test]
async fn positions_multi_parameter_combinations() {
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
            .await
            .unwrap_or_else(|_| panic!("positions_multi failed for {}", test_case.description));
        subscriptions.push(sub);
    }

    // Drop subscriptions to trigger cancellation messages
    drop(subscriptions);
    tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;

    let count = request_message_count(&message_bus);
    assert_eq!(count, test_cases.len() * 2, "subscribe + cancel for each case");
}

#[tokio::test]
async fn subscription_lifecycle() {
    use super::common::test_tables::{subscription_lifecycle_test_cases, SubscriptionType};

    let test_cases = subscription_lifecycle_test_cases();
    let (client, message_bus) = create_test_client();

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
                    .await
                    .unwrap_or_else(|_| panic!("PnL subscription failed for {}", test_case.description));
                drop(sub);
            }
            SubscriptionType::Positions => {
                let sub = client
                    .positions()
                    .await
                    .unwrap_or_else(|_| panic!("Positions subscription failed for {}", test_case.description));
                drop(sub);
            }
            SubscriptionType::AccountSummary { group, tags } => {
                let group_id = AccountGroup(group.clone());
                let tag_refs: Vec<&str> = tags.iter().map(|s| s.as_str()).collect();
                let sub = client
                    .account_summary(&group_id, &tag_refs)
                    .await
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
                    .await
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
                    .await
                    .unwrap_or_else(|_| panic!("PnL Single subscription failed for {}", test_case.description));
                drop(sub);
            }
        }
    }

    tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;

    let count = request_message_count(&message_bus);
    assert_eq!(count, test_cases.len() * 2, "subscribe + cancel for each case");
}

#[tokio::test]
async fn soft_dollar_tiers_works() {
    let (client, message_bus) = create_test_client_with_ordered_proto_responses(vec![proto_response(
        IncomingMessages::SoftDollarTier,
        soft_dollar_tiers()
            .request_id(TEST_REQ_ID_FIRST)
            .tier("Tier1", "value1", "Tier 1")
            .tier("Tier2", "value2", "Tier 2")
            .encode_proto(),
    )]);

    let tiers = client.soft_dollar_tiers().await.expect("soft_dollar_tiers failed");
    assert_eq!(tiers.len(), 2);
    assert_eq!(tiers[0].name, "Tier1");
    assert_eq!(tiers[0].display_name, "Tier 1");
    assert_eq!(request_message_count(&message_bus), 1);
    assert_request(&message_bus, 0, &soft_dollar_tiers_request().request_id(TEST_REQ_ID_FIRST));
}

#[tokio::test]
async fn user_info_works() {
    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![proto_response(
        IncomingMessages::UserInfo,
        user_info().request_id(TEST_REQ_ID_FIRST).white_branding_id("brand-xyz").encode_proto(),
    )]));
    let client = Client::stubbed(message_bus.clone(), server_versions::USER_INFO);

    let info = client.user_info().await.expect("user_info failed");
    assert_eq!(info.white_branding_id, "brand-xyz");
    assert_eq!(request_message_count(&message_bus), 1);
    assert_request(&message_bus, 0, &user_info_request().request_id(TEST_REQ_ID_FIRST));
}

#[tokio::test]
async fn request_fa() {
    use crate::accounts::FaDataType;

    let (client, message_bus) = create_test_client_with_ordered_proto_responses(vec![proto_response(
        IncomingMessages::ReceiveFA,
        receive_fa().fa_data_type(1).xml("<groups/>").encode_proto(),
    )]);

    let cfg = client.request_fa(FaDataType::Groups).await.expect("request_fa failed");
    assert_eq!(cfg.fa_data_type, FaDataType::Groups);
    assert_eq!(cfg.xml, "<groups/>");
    assert_eq!(request_message_count(&message_bus), 1);
    assert_request(&message_bus, 0, &fa_request().fa_data_type(FaDataType::Groups as i32));
}

#[tokio::test]
async fn request_fa_skips_another_datasets_frame() {
    use crate::accounts::FaDataType;

    // A concurrent request_fa(AccountAliases) was answered first; every
    // live request_fa receives that frame too.
    let (client, message_bus) = create_test_client_with_ordered_proto_responses(vec![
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

    let cfg = client.request_fa(FaDataType::Groups).await.expect("request_fa failed");
    assert_eq!(cfg.fa_data_type, FaDataType::Groups);
    assert_eq!(cfg.xml, "<groups/>");
    assert_eq!(request_message_count(&message_bus), 1);
}

#[tokio::test]
async fn replace_fa() {
    use crate::accounts::FaDataType;

    let (client, message_bus) = create_test_client_with_ordered_proto_responses(vec![proto_response(
        IncomingMessages::ReplaceFAEnd,
        replace_fa_end().request_id(TEST_REQ_ID_FIRST).text("ok").encode_proto(),
    )]);

    let result = client
        .replace_fa(FaDataType::AccountAliases, "<aliases/>")
        .await
        .expect("replace_fa failed");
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

#[tokio::test]
async fn set_server_log_level() {
    use crate::accounts::ServerLogLevel;

    let (client, message_bus) = create_test_client();
    client
        .set_server_log_level(ServerLogLevel::Detail)
        .await
        .expect("set_server_log_level failed");
    assert_eq!(request_message_count(&message_bus), 1);
    assert_request(&message_bus, 0, &set_server_log_level_request().log_level(ServerLogLevel::Detail as i32));
}

#[tokio::test]
async fn verify_request_works() {
    let (client, message_bus) = create_test_client_with_ordered_proto_responses(vec![proto_response(
        IncomingMessages::VerifyMessageApi,
        verify_message_api().api_data("challenge-payload").encode_proto(),
    )]);

    let challenge = client.verify_request("MyApp", "1.0").await.expect("verify_request failed");
    assert_eq!(challenge.api_data, "challenge-payload");
    assert_eq!(request_message_count(&message_bus), 1);
    assert_request(&message_bus, 0, &verify_request().api_name("MyApp").api_version("1.0"));
}

#[tokio::test]
async fn verify_message() {
    let (client, message_bus) = create_test_client_with_ordered_proto_responses(vec![proto_response(
        IncomingMessages::VerifyCompleted,
        verify_completed().successful(true).error_text("").encode_proto(),
    )]);

    let result = client.verify_message("signed").await.expect("verify_message failed");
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

fn snapshots_over_open_channel(quiet: Duration) -> (AccountSummarySnapshots, tokio::sync::broadcast::Sender<RoutedItem>) {
    let message_bus = Arc::new(MessageBusStub::default());
    let (tx, rx) = tokio::sync::broadcast::channel::<RoutedItem>(16);
    let subscription = Subscription::new_from_internal(
        AsyncInternalSubscription::new(rx),
        message_bus,
        Some(TEST_REQ_ID_FIRST),
        None,
        DecoderContext::default(),
    );

    let snapshots = AccountSummarySnapshots {
        subscription,
        builder: SnapshotBuilder::default(),
        quiet,
    };

    (snapshots, tx)
}

fn values(snapshot: &AccountSummarySnapshot) -> Vec<(&str, &str, &str)> {
    snapshot
        .iter()
        .map(|row| (row.tag.as_str(), row.currency.as_str(), row.value.as_str()))
        .collect()
}

#[tokio::test]
async fn account_summary_snapshots_emit_at_end_then_after_quiet_period() {
    let (mut snapshots, tx) = snapshots_over_open_channel(Duration::from_millis(50));

    tx.send(summary_frame("NetLiquidation", "100.0", "USD")).unwrap();
    tx.send(summary_frame("BuyingPower", "400.0", "USD")).unwrap();
    tx.send(end_frame()).unwrap();
    let initial = snapshots.next().await.unwrap().unwrap();

    tx.send(summary_frame("NetLiquidation", "101.5", "USD")).unwrap();
    let refreshed = snapshots.next().await.unwrap().unwrap();
    let still_open = tokio::time::timeout(Duration::from_millis(300), snapshots.next()).await;

    assert_eq!(
        values(&initial),
        vec![("BuyingPower", "USD", "400.0"), ("NetLiquidation", "USD", "100.0")]
    );
    assert_eq!(
        values(&refreshed),
        vec![("BuyingPower", "USD", "400.0"), ("NetLiquidation", "USD", "101.5")]
    );
    assert!(still_open.is_err());
}

#[tokio::test]
async fn account_summary_snapshots_wait_for_end_on_slow_initial_rows_and_skip_end_without_changes() {
    let (mut snapshots, tx) = snapshots_over_open_channel(Duration::from_millis(50));

    tx.send(summary_frame("NetLiquidation", "100.0", "USD")).unwrap();
    let before_end = tokio::time::timeout(Duration::from_millis(150), snapshots.next()).await;
    tx.send(summary_frame("BuyingPower", "400.0", "USD")).unwrap();
    tx.send(end_frame()).unwrap();
    let first = snapshots.next().await.unwrap().unwrap();

    tx.send(end_frame()).unwrap();
    tx.send(summary_frame("NetLiquidation", "100.0", "USD")).unwrap();
    let repeated = tokio::time::timeout(Duration::from_millis(300), snapshots.next()).await;

    assert!(before_end.is_err(), "no snapshot before the initial End");
    assert_eq!(values(&first), vec![("BuyingPower", "USD", "400.0"), ("NetLiquidation", "USD", "100.0")]);
    assert!(repeated.is_err());
}

#[tokio::test]
async fn account_summary_snapshots_return_pending_rows_when_subscription_ends() {
    let (mut snapshots, tx) = snapshots_over_open_channel(Duration::from_secs(60));

    tx.send(summary_frame("NetLiquidation", "100.0", "USD")).unwrap();
    drop(tx);
    let last = snapshots.next().await.unwrap().unwrap();
    let after = snapshots.next().await;

    assert_eq!(values(&last), vec![("NetLiquidation", "USD", "100.0")]);
    assert!(after.is_none());
}

#[tokio::test]
async fn client_account_summary_snapshots_sends_request_and_yields_snapshot_at_end() {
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
        .await
        .expect("request account_summary_snapshots failed");
    let snapshot = snapshots.next().await.unwrap().unwrap();
    drop(snapshots);
    tokio::time::sleep(Duration::from_millis(50)).await;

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

#[tokio::test]
async fn account_summary_snapshots_cancel_sends_cancel_and_ends() {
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
        .await
        .expect("request account_summary_snapshots failed");
    snapshots.next().await.unwrap().unwrap();
    snapshots.cancel().await;

    assert!(matches!(snapshots.next().await, Some(Err(Error::Cancelled))));
    assert!(snapshots.next().await.is_none());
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

#[tokio::test(start_paused = true)]
async fn account_summary_data_lost_reopen_survives_dropped_next() {
    let (client, message_bus) = resubscribing_bus(net_liquidation_dump());
    let group = AccountGroup("All".to_string());
    let tags = &[AccountSummaryTags::NET_LIQUIDATION, AccountSummaryTags::BUYING_POWER];
    let mut snapshots = client
        .account_summary_snapshots_resubscribing(&group, tags, Duration::from_millis(50))
        .await
        .unwrap();
    let initial = snapshots.next().await.unwrap().unwrap();
    let farms = client.message_bus.farm_watch();
    farms.observe(&test_notice(1102, "account data maintained"));
    message_bus.send_to_open_subscriptions(summary_frame("BuyingPower", "400.0", "USD"));
    let maintained = snapshots.next().await.unwrap().unwrap();
    assert_eq!(request_message_count(&message_bus), 1);

    message_bus.send_to_open_subscriptions(summary_frame("BuyingPower", "900.0", "USD"));
    let (accepted, flush) = message_bus.stall_next_request_send();
    farms.observe(&test_notice(1101, "account data lost"));
    tokio::select! {
        accepted = accepted => accepted.unwrap(),
        item = snapshots.next() => panic!("replacement should be flushing, got {item:?}"),
    }
    assert_eq!(request_message_count(&message_bus), 3);
    assert_request(&message_bus, 1, &cancel_account_summary().request_id(TEST_REQ_ID_FIRST));
    assert_request(
        &message_bus,
        2,
        &request_account_summary()
            .request_id(TEST_REQ_ID_FIRST + 1)
            .group("All")
            .tags(tags.iter().copied()),
    );
    flush.send(()).unwrap();
    let gap = snapshots.next().await;
    let fresh = snapshots.next().await.unwrap().unwrap();
    snapshots.cancel().await;

    assert_eq!(values(&initial), [("NetLiquidation", "USD", "100.0")]);
    assert_eq!(values(&maintained), [("BuyingPower", "USD", "400.0"), ("NetLiquidation", "USD", "100.0")]);
    assert!(matches!(gap, Some(Err(Error::Notice(notice))) if notice.code == 1101));
    assert_eq!(values(&fresh), [("NetLiquidation", "USD", "100.0")]);
    assert_eq!(request_message_count(&message_bus), 4);
    assert_request(&message_bus, 3, &cancel_account_summary().request_id(TEST_REQ_ID_FIRST + 1));
}

#[tokio::test]
async fn account_summary_snapshots_resubscribing_starts_a_fresh_snapshot_after_reconnect() {
    let (client, message_bus) = resubscribing_bus(net_liquidation_dump());
    let group = AccountGroup("All".to_string());
    let tags = &[AccountSummaryTags::NET_LIQUIDATION, AccountSummaryTags::BUYING_POWER];

    let mut snapshots = client
        .account_summary_snapshots_resubscribing(&group, tags, Duration::from_millis(50))
        .await
        .expect("request account_summary_snapshots_resubscribing failed");
    let initial = snapshots.next().await.unwrap().unwrap();
    message_bus.send_to_open_subscriptions(summary_frame("BuyingPower", "400.0", "USD"));
    let pushed = snapshots.next().await.unwrap().unwrap();
    drop_connection(&message_bus);
    let gap = snapshots.next().await.unwrap();
    let fresh = snapshots.next().await.unwrap().unwrap();
    drop(snapshots);
    tokio::time::sleep(Duration::from_millis(50)).await;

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

/// Opened from an `Arc<Client>`, the stream owns its client handle: it moves into a spawned task
/// after the first snapshot and resubscribes there.
#[tokio::test]
async fn account_summary_snapshots_resubscribing_from_arc_runs_in_a_spawned_task() {
    let (client, message_bus) = resubscribing_bus(net_liquidation_dump());
    let client = Arc::new(client);
    let group = AccountGroup("All".to_string());

    let mut snapshots = AccountSummarySnapshotsResubscribing::subscribe(
        Arc::clone(&client),
        &group,
        &[AccountSummaryTags::NET_LIQUIDATION],
        Duration::from_millis(50),
    )
    .await
    .expect("request account_summary_snapshots_resubscribing failed");
    let initial = snapshots.next().await.unwrap().unwrap();
    let task = tokio::spawn(async move {
        let gap = snapshots.next().await.unwrap();
        let fresh = snapshots.next().await.unwrap().unwrap();
        (gap, fresh)
    });
    drop_connection(&message_bus);
    let (gap, fresh) = task.await.expect("task panicked");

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

#[tokio::test]
async fn account_summary_snapshots_resubscribing_ends_when_the_reconnect_gives_up() {
    let (client, message_bus) = resubscribing_bus(net_liquidation_dump().with_failed_reconnect());
    let group = AccountGroup("All".to_string());

    let mut snapshots = client
        .account_summary_snapshots_resubscribing(&group, &[AccountSummaryTags::NET_LIQUIDATION], Duration::from_millis(50))
        .await
        .expect("request account_summary_snapshots_resubscribing failed");
    snapshots.next().await.unwrap().unwrap();
    drop_connection(&message_bus);
    let failed = snapshots.next().await;
    let after = snapshots.next().await;

    assert!(matches!(failed, Some(Err(Error::ConnectionFailed))), "got {failed:?}");
    assert!(after.is_none(), "got {after:?}");
    assert_eq!(request_message_count(&message_bus), 1);
}

#[tokio::test]
async fn account_summary_snapshots_resubscribing_cancel_sends_cancel_and_ends() {
    // Not kept open: the stub would hold the channel open after the cancel, where the real bus closes it.
    let message_bus = Arc::new(net_liquidation_dump());
    let client = Client::stubbed(message_bus.clone(), server_versions::SIZE_RULES);
    let group = AccountGroup("All".to_string());

    let mut snapshots = client
        .account_summary_snapshots_resubscribing(&group, &[AccountSummaryTags::NET_LIQUIDATION], Duration::from_millis(50))
        .await
        .expect("request account_summary_snapshots_resubscribing failed");
    snapshots.next().await.unwrap().unwrap();
    snapshots.cancel().await;
    let cancelled = snapshots.next().await;
    let after = snapshots.next().await;

    assert!(matches!(cancelled, Some(Err(Error::Cancelled))), "got {cancelled:?}");
    assert!(after.is_none(), "got {after:?}");
    assert_eq!(request_message_count(&message_bus), 2);
    assert_request(&message_bus, 1, &cancel_account_summary().request_id(TEST_REQ_ID_FIRST));
}

/// A `next()` dropped while it waits for the reconnect (a `timeout` around it) loses nothing:
/// the next call resumes the wait and yields the gap.
#[tokio::test]
async fn account_summary_snapshots_resubscribing_resumes_after_a_dropped_next() {
    let (client, message_bus) = resubscribing_bus(net_liquidation_dump().with_reconnect_delay(Duration::from_millis(200)));
    let group = AccountGroup("All".to_string());

    let mut snapshots = client
        .account_summary_snapshots_resubscribing(&group, &[AccountSummaryTags::NET_LIQUIDATION], Duration::from_millis(50))
        .await
        .expect("request account_summary_snapshots_resubscribing failed");
    snapshots.next().await.unwrap().unwrap();
    drop_connection(&message_bus);
    let timed_out = tokio::time::timeout(Duration::from_millis(20), snapshots.next()).await.is_err();
    let gap = snapshots.next().await.unwrap();
    let fresh = snapshots.next().await.unwrap().unwrap();

    assert!(timed_out, "the first next() still waits for the reconnect");
    assert!(
        matches!(&gap, Err(Error::Gap(Gap::Reconnected))),
        "expected the reconnect notice, got {gap:?}"
    );
    assert_eq!(values(&fresh), vec![("NetLiquidation", "USD", "100.0")]);
}

#[tokio::test(start_paused = true)]
async fn account_summary_snapshots_resubscribing_cancel_while_reconnecting_ends() {
    let (client, message_bus) = resubscribing_bus(net_liquidation_dump().with_reconnect_delay(Duration::from_secs(1)));
    let group = AccountGroup("All".to_string());
    let mut snapshots = client
        .account_summary_snapshots_resubscribing(&group, &[AccountSummaryTags::NET_LIQUIDATION], Duration::from_millis(50))
        .await
        .unwrap();
    snapshots.next().await.unwrap().unwrap();

    drop_connection(&message_bus);
    tokio::time::timeout(Duration::from_millis(20), snapshots.next()).await.unwrap_err();
    snapshots.cancel().await;
    let cancelled = snapshots.next().await;
    let after = snapshots.next().await;

    assert!(matches!(cancelled, Some(Err(Error::Cancelled))), "got {cancelled:?}");
    assert!(after.is_none(), "got {after:?}");
    assert_eq!(request_message_count(&message_bus), 1);
}

#[tokio::test(start_paused = true)]
async fn account_summary_snapshots_resubscribing_cancel_after_a_reopen_write() {
    let (client, message_bus) = resubscribing_bus(net_liquidation_dump());
    let group = AccountGroup("All".to_string());
    let mut snapshots = client
        .account_summary_snapshots_resubscribing(&group, &[AccountSummaryTags::NET_LIQUIDATION], Duration::from_millis(50))
        .await
        .unwrap();
    snapshots.next().await.unwrap().unwrap();

    let (accepted, flush) = message_bus.stall_next_request_send();
    drop_connection(&message_bus);
    tokio::select! {
        accepted = accepted => accepted.unwrap(),
        item = snapshots.next() => panic!("reopen should be flushing, got {item:?}"),
    }
    snapshots.cancel().await;
    snapshots.cancel().await;
    let cancelled = snapshots.next().await;
    let after = snapshots.next().await;
    let pending = request_message_count(&message_bus);
    flush.send(()).expect("the reopen must retain the pending flush");
    wait_for_async("reopen cancel", || request_message_count(&message_bus) >= 3).await;
    drop(snapshots);
    tokio::task::yield_now().await;

    assert!(matches!(cancelled, Some(Err(Error::Cancelled))), "got {cancelled:?}");
    assert!(after.is_none(), "got {after:?}");
    assert_eq!(pending, 2);
    assert_eq!(request_message_count(&message_bus), 3);
    assert_request(&message_bus, 2, &cancel_account_summary().request_id(TEST_REQ_ID_FIRST + 1));
}

#[tokio::test(start_paused = true)]
async fn account_summary_snapshots_resubscribing_resumes_an_in_flight_reopen() {
    let (client, message_bus) = resubscribing_bus(net_liquidation_dump());
    let group = AccountGroup("All".to_string());
    let mut snapshots = client
        .account_summary_snapshots_resubscribing(&group, &[AccountSummaryTags::NET_LIQUIDATION], Duration::from_millis(50))
        .await
        .unwrap();
    snapshots.next().await.unwrap().unwrap();

    let (accepted, flush) = message_bus.stall_next_request_send();
    drop_connection(&message_bus);
    tokio::select! {
        accepted = accepted => accepted.unwrap(),
        item = snapshots.next() => panic!("reopen should be flushing, got {item:?}"),
    }
    flush.send(()).expect("the reopen must retain the pending flush");
    let gap = snapshots.next().await;
    let fresh = snapshots.next().await.unwrap().unwrap();

    assert!(matches!(&gap, Some(Err(Error::Gap(Gap::Reconnected)))), "got {gap:?}");
    assert_eq!(values(&fresh), vec![("NetLiquidation", "USD", "100.0")]);
    assert_eq!(request_message_count(&message_bus), 2);
}

#[tokio::test]
async fn account_summary_snapshots_resubscribing_drop_before_reopen_task_runs_sends_nothing() {
    let (client, message_bus) = resubscribing_bus(net_liquidation_dump());
    let group = AccountGroup("All".to_string());
    let mut snapshots = client
        .account_summary_snapshots_resubscribing(&group, &[AccountSummaryTags::NET_LIQUIDATION], Duration::from_millis(50))
        .await
        .unwrap();
    snapshots.next().await.unwrap().unwrap();

    drop_connection(&message_bus);
    let mut next = Box::pin(snapshots.next());
    assert!(futures::poll!(next.as_mut()).is_pending());
    drop(next);
    drop(snapshots);
    tokio::task::yield_now().await;

    assert_eq!(request_message_count(&message_bus), 1);
}

#[tokio::test(start_paused = true)]
async fn account_summary_snapshots_resubscribing_lag_ends_without_stale_snapshot() {
    let (client, message_bus) = resubscribing_bus(net_liquidation_dump());
    let group = AccountGroup("All".to_string());
    let mut snapshots = client
        .account_summary_snapshots_resubscribing(
            &group,
            &[AccountSummaryTags::NET_LIQUIDATION, AccountSummaryTags::BUYING_POWER],
            Duration::from_millis(50),
        )
        .await
        .unwrap();
    let initial = snapshots.next().await.unwrap().unwrap();

    message_bus.send_to_open_subscriptions(summary_frame("NetLiquidation", "200.0", "USD"));
    for _ in 0..TEST_BROADCAST_CAPACITY {
        message_bus.send_to_open_subscriptions(summary_frame("BuyingPower", "400.0", "USD"));
    }
    let lag = snapshots.next().await;
    let after = snapshots.next().await;

    assert_eq!(values(&initial), vec![("NetLiquidation", "USD", "100.0")]);
    assert!(matches!(&lag, Some(Err(Error::Gap(Gap::Lagged { skipped: 1 })))), "got {lag:?}");
    assert!(after.is_none(), "got {after:?}");
}

#[tokio::test(start_paused = true)]
async fn account_summary_snapshots_resubscribing_retries_failed_reopen_send() {
    let (client, message_bus) = resubscribing_bus(net_liquidation_dump());
    let group = AccountGroup("All".to_string());
    let tags = &[AccountSummaryTags::NET_LIQUIDATION];
    let mut snapshots = client
        .account_summary_snapshots_resubscribing(&group, tags, Duration::from_millis(50))
        .await
        .unwrap();
    snapshots.next().await.unwrap().unwrap();

    message_bus.fail_next_request_send();
    drop_connection(&message_bus);
    let gap = snapshots.next().await;
    let fresh = snapshots.next().await.unwrap().unwrap();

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
#[tokio::test]
async fn account_summary_snapshots_resubscribing_backs_off_between_repeated_reopen_failures() {
    let (client, message_bus) = resubscribing_bus(net_liquidation_dump());
    let group = AccountGroup("All".to_string());
    let tags = &[AccountSummaryTags::NET_LIQUIDATION];
    let mut snapshots = client
        .account_summary_snapshots_resubscribing(&group, tags, Duration::from_millis(50))
        .await
        .unwrap();
    snapshots.next().await.unwrap().unwrap();

    message_bus.fail_next_request_sends(3);
    drop_connection(&message_bus);
    let gap = snapshots.next().await;
    let fresh = snapshots.next().await.unwrap().unwrap();

    assert!(matches!(&gap, Some(Err(Error::Gap(Gap::Reconnected)))), "got {gap:?}");
    assert_eq!(values(&fresh), vec![("NetLiquidation", "USD", "100.0")]);
    assert_eq!(message_bus.sleeps(), [1, 2, 3].map(Duration::from_secs));
    assert_eq!(request_message_count(&message_bus), 5);
}

/// A client shutdown ends the backoff wait in the reopen task: the stream yields
/// `Error::Shutdown` and ends without sending another reopen.
#[tokio::test]
async fn account_summary_snapshots_resubscribing_shutdown_ends_the_backoff() {
    let (client, message_bus) = resubscribing_bus(net_liquidation_dump());
    let group = AccountGroup("All".to_string());
    let tags = &[AccountSummaryTags::NET_LIQUIDATION];
    let mut snapshots = client
        .account_summary_snapshots_resubscribing(&group, tags, Duration::from_millis(50))
        .await
        .unwrap();
    snapshots.next().await.unwrap().unwrap();

    message_bus.fail_next_request_send();
    crate::transport::AsyncMessageBus::request_shutdown_sync(message_bus.as_ref());
    drop_connection(&message_bus);
    let ended = snapshots.next().await;
    let after = snapshots.next().await;

    assert!(matches!(ended, Some(Err(Error::Shutdown))), "got {ended:?}");
    assert!(after.is_none(), "got {after:?}");
    assert_eq!(message_bus.sleeps(), [Duration::from_secs(1)]);
    assert_eq!(request_message_count(&message_bus), 2);
}

/// A reopened stream that loses its connection yields another gap and a fresh snapshot.
#[tokio::test]
async fn account_summary_snapshots_resubscribing_reopens_again_after_a_reopen_is_reset() {
    let (client, message_bus) = resubscribing_bus(net_liquidation_dump());
    let group = AccountGroup("All".to_string());

    let mut snapshots = client
        .account_summary_snapshots_resubscribing(&group, &[AccountSummaryTags::NET_LIQUIDATION], Duration::from_millis(50))
        .await
        .expect("request account_summary_snapshots_resubscribing failed");
    snapshots.next().await.unwrap().unwrap();
    drop_connection(&message_bus);
    let first_gap = snapshots.next().await.unwrap();
    let first_reopen = snapshots.next().await.unwrap().unwrap();
    drop_connection(&message_bus);
    let second_gap = snapshots.next().await.unwrap();
    let fresh = snapshots.next().await.unwrap().unwrap();

    for gap in [&first_gap, &second_gap] {
        assert!(
            matches!(gap, Err(Error::Gap(Gap::Reconnected))),
            "expected the reconnect notice, got {gap:?}"
        );
    }
    assert_eq!(values(&first_reopen), vec![("NetLiquidation", "USD", "100.0")]);
    assert_eq!(values(&fresh), vec![("NetLiquidation", "USD", "100.0")]);
    assert_eq!(
        request_message_count(&message_bus),
        3,
        "the first, the reopen lost to a reset, the reopen after it"
    );
}

/// A positions request answered only by a request-less 2151 (#1323): the
/// `filter_data()` loop ends with `Err(Error::Notice)` instead of waiting forever.
#[tokio::test]
async fn positions_unavailable_ends_filter_data() {
    use crate::messages::POSITIONS_UNAVAILABLE_CODE;
    use crate::subscriptions::SubscriptionItemStreamExt;
    use prost::Message;

    let message_bus = Arc::new(MessageBusStub::with_ordered_responses(vec![proto_response(
        IncomingMessages::Error,
        error_envelope(Some(-1), Some(POSITIONS_UNAVAILABLE_CODE), "Positions info is not available yet.").encode_to_vec(),
    )]));
    let client = Client::stubbed(message_bus, server_versions::PROTOBUF_REST_MESSAGES_3);

    let items: Vec<_> = client.positions().await.expect("request positions failed").filter_data().collect().await;
    match items.as_slice() {
        [Err(crate::Error::Notice(notice))] => assert_eq!(notice.code, POSITIONS_UNAVAILABLE_CODE),
        other => panic!("expected one Err(Notice(2151)), got {other:?}"),
    }
}
