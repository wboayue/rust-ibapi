use std::time::Duration;

use ibapi::accounts::AccountId;
use ibapi::accounts::AccountSummaryResult;
use ibapi::accounts::LedgerOnly;
use ibapi::client::blocking::Client;
use ibapi::contracts::Contract;
use ibapi::orders::{Action, Order, OrderStatusKind, OrderType, PlaceOrder};
use ibapi::subscriptions::SubscriptionItem;
use ibapi_integration_sync::connect;
use ibapi_test::{require_market_open, ClientId};
use serial_test::serial;

fn connect_and_get_account() -> (Client, AccountId, ClientId) {
    let client_id = ClientId::get();
    let client = connect(&client_id);

    let accounts = client.managed_accounts().expect("managed_accounts failed");
    assert!(!accounts.is_empty());
    let account = AccountId::from(accounts[0].as_str());
    (client, account, client_id)
}

#[test]
fn server_time_millis_returns_recent_time() {
    let client_id = ClientId::get();
    let client = connect(&client_id);

    let time = client.server_time_millis().expect("server_time_millis failed");
    let now = time::OffsetDateTime::now_utc();

    assert!((now - time).whole_seconds().abs() < 60, "server time should be within 60s of local time");
}

#[test]
fn managed_accounts_returns_list() {
    let client_id = ClientId::get();
    let client = connect(&client_id);

    let accounts = client.managed_accounts().expect("managed_accounts failed");
    assert!(!accounts.is_empty());
    // The handshake's list is the same wire list, kept from connect.
    assert_eq!(client.handshake_managed_accounts(), accounts);
}

#[test]
fn family_codes_succeeds() {
    let client_id = ClientId::get();
    let client = connect(&client_id);

    let _codes = client.family_codes().expect("family_codes failed");
}

#[test]
#[serial(account)]
fn positions_receives_data() {
    let (client, _account, _client_id) = connect_and_get_account();

    let subscription = client.positions().expect("positions failed");

    // Consume with timeout - positions may be empty on paper account
    let _item = subscription.next_timeout(Duration::from_secs(5));
}

#[test]
#[serial(account)]
fn positions_multi_receives_data() {
    let (client, account, _client_id) = connect_and_get_account();

    let subscription = client.positions_multi().account(&account).subscribe().expect("positions_multi failed");

    let _item = subscription.next_timeout(Duration::from_secs(5));
}

#[test]
#[serial(account)]
fn pnl_receives_updates() {
    let (client, account, _client_id) = connect_and_get_account();

    let subscription = client.pnl(&account).subscribe().expect("pnl failed");

    let item = subscription.next_timeout(Duration::from_secs(10));
    assert!(item.is_some(), "expected at least one PnL update");
}

#[test]
#[serial(account)]
fn account_summary_all_tags() {
    let (client, _account, _client_id) = connect_and_get_account();

    let subscription = client
        .account_summary("All", &["NetLiquidation", "TotalCashValue"])
        .expect("account_summary failed");

    let item = subscription.next_timeout(Duration::from_secs(10));
    assert!(item.is_some(), "expected at least one account summary value");
}

#[test]
#[serial(account)]
fn account_summary_specific_tag() {
    let (client, _account, _client_id) = connect_and_get_account();

    let subscription = client.account_summary("All", &["NetLiquidation"]).expect("account_summary failed");

    let item = subscription.next_timeout(Duration::from_secs(10));
    assert!(item.is_some(), "expected NetLiquidation value");
}

/// A connection gets two account summaries at a time. IB Gateway ignored the protobuf cancel, so
/// the third request drew 322 even after the first two were cancelled (#1609).
#[test]
#[serial(account)]
fn account_summary_cancel_frees_its_slot() {
    let (client, _account, _client_id) = connect_and_get_account();

    for read in 1..=3 {
        let subscription = client.account_summary("All", &["NetLiquidation"]).expect("account_summary failed");
        loop {
            match subscription.next_timeout(Duration::from_secs(10)) {
                Some(Ok(SubscriptionItem::Data(AccountSummaryResult::End))) => break,
                Some(Ok(SubscriptionItem::Notice(notice))) => panic!("read {read}: notice {notice:?}"),
                Some(Ok(_)) => {}
                other => panic!("read {read}: expected the end marker, got {other:?}"),
            }
        }
        subscription.cancel();
    }
}

#[test]
#[serial(account)]
fn account_updates_receives_data() {
    let (client, account, _client_id) = connect_and_get_account();

    let subscription = client.account_updates(&account).expect("account_updates failed");

    let item = subscription.next_timeout(Duration::from_secs(10));
    assert!(item.is_some(), "expected at least one account update");
}

#[test]
#[serial(account)]
fn account_updates_multi() {
    let (client, account, _client_id) = connect_and_get_account();

    let subscription = client
        .account_updates_multi(LedgerOnly::Yes)
        .account(&account)
        .subscribe()
        .expect("account_updates_multi failed");

    let _item = subscription.next_timeout(Duration::from_secs(10));
}

#[test]
#[serial(account)]
fn pnl_single_receives_updates() {
    require_market_open();
    let (client, account, _client_id) = connect_and_get_account();

    // Resolve AAPL contract_id
    let contract = Contract::stock("AAPL").build();
    let details = client.contract_details(&contract).fetch().expect("contract_details failed");
    let con_id = details[0].contract.contract_id;

    // Buy 1 share to create a position
    let buy = Order {
        action: Action::Buy,
        total_quantity: 1.0,
        order_type: Some(OrderType::Market),
        ..Default::default()
    };
    let order_id = client.next_order_id();
    let sub = client.place_order(order_id, &contract, &buy).expect("buy failed");
    loop {
        match sub.next_timeout(Duration::from_secs(5)) {
            Some(Ok(SubscriptionItem::Data(PlaceOrder::OrderStatus(status)))) if status.status == OrderStatusKind::Filled => break,
            Some(_) => continue,
            None => panic!("buy order did not fill within 5s"),
        }
    }

    // Test pnl_single
    let pnl_sub = client.pnl_single(&account, con_id).subscribe().expect("pnl_single failed");
    let item = pnl_sub.next_timeout(Duration::from_secs(10));
    assert!(item.is_some(), "expected at least one PnL single update");

    // Clean up - sell the share
    let sell = Order {
        action: Action::Sell,
        total_quantity: 1.0,
        order_type: Some(OrderType::Market),
        ..Default::default()
    };
    let sell_id = client.next_order_id();
    let _ = client.place_order(sell_id, &contract, &sell);
}

#[test]
fn soft_dollar_tiers_succeeds() {
    let client_id = ClientId::get();
    let client = connect(&client_id);

    let _tiers = client.soft_dollar_tiers().expect("soft_dollar_tiers failed");
}

#[test]
fn user_info_succeeds() {
    let client_id = ClientId::get();
    let client = connect(&client_id);

    let _info = client.user_info().expect("user_info failed");
}

#[test]
fn set_server_log_level_succeeds() {
    use ibapi::accounts::ServerLogLevel;

    let client_id = ClientId::get();
    let client = connect(&client_id);

    client.set_server_log_level(ServerLogLevel::Detail).expect("set_server_log_level failed");
}

/// Requires an FA (Financial Advisor) account; paper trading accounts return
/// an error code 321 "Server error when validating an API client request".
#[test]
#[ignore]
fn fa_config_groups() {
    use ibapi::accounts::FaDataType;

    let client_id = ClientId::get();
    let client = connect(&client_id);

    let cfg = client.fa_config(FaDataType::Groups).expect("fa_config failed");
    assert_eq!(cfg.fa_data_type, FaDataType::Groups);
}

/// Requires an FA account AND mutates server-side state — only run against a
/// dedicated FA test account where the existing groups XML has been backed up.
#[test]
#[ignore]
fn replace_fa_round_trip() {
    use ibapi::accounts::FaDataType;

    let client_id = ClientId::get();
    let client = connect(&client_id);

    let original = client.fa_config(FaDataType::Groups).expect("fa_config failed");

    let result = client.replace_fa(FaDataType::Groups, &original.xml).expect("replace_fa failed");
    assert!(!result.text.is_empty());
}

/// Requires IB Linking extension authentication to be configured on the
/// account. Without it, TWS rejects verify_request.
///
/// `verify_message` is called with the raw challenge bytes (no RSA signing
/// step) — the call exercises the second-half wire path but will not produce
/// a successful verification on a real IB Linking setup.
#[test]
#[ignore]
fn verify_handshake() {
    let client_id = ClientId::get();
    let client = connect(&client_id);

    let challenge = client.verify_request("rust-ibapi-test", "1.0").expect("verify_request failed");

    let _result = client.verify_message(&challenge.api_data).expect("verify_message failed");
}
