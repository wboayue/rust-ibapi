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

// Export guards: compile-only. Each fails to build when the prelude or module stops
// exporting the name it uses.

#[cfg(feature = "sync")]
#[allow(dead_code)]
fn prelude_exports_subscription_item_iter_ext(
    items: std::vec::IntoIter<Result<SubscriptionItem<i32>, Error>>,
) -> impl Iterator<Item = Result<i32, Error>> {
    items.filter_data()
}

#[allow(dead_code)]
fn prelude_exports_contract_details_builder(builder: ContractDetailsBuilder<'_, Client>) -> i32 {
    builder.request_id()
}

#[allow(dead_code)]
fn realtime_exports_quote_side(side: crate::market_data::realtime::QuoteSide) -> f64 {
    side.price
}
