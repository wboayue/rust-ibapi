use super::*;
use std::fmt::Display;

// The conversion set docs/rules/style/id-parameters.md requires of every id newtype.
fn integer_id<T: From<i32> + for<'a> From<&'a i32> + Into<i32> + Display>() {}
fn string_id<T: From<String> + for<'a> From<&'a String> + for<'a> From<&'a str> + Into<String> + Display>() {}

#[test]
fn id_newtypes_convert_both_ways() {
    integer_id::<OrderId>();
    integer_id::<ContractId>();
    string_id::<AccountId>();
    string_id::<ModelCode>();
    string_id::<AccountGroup>();
}

#[cfg(feature = "sync")]
#[test]
fn subscription_item_iter_ext_filters_notices() {
    let items: Vec<Result<SubscriptionItem<i32>, Error>> = vec![
        Ok(SubscriptionItem::Data(1)),
        Ok(SubscriptionItem::Notice(crate::common::test_utils::helpers::test_notice(2104, "farm OK"))),
        Ok(SubscriptionItem::Data(2)),
    ];
    let data: Vec<i32> = items.into_iter().filter_data().map(Result::unwrap).collect();
    assert_eq!(data, vec![1, 2]);
}

// Compiles only while the prelude names the builder.
#[allow(dead_code)]
fn contract_details_builder_in_prelude(builder: ContractDetailsBuilder<'_, Client>) -> i32 {
    builder.request_id()
}
