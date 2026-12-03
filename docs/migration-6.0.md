# Migration Guide: 5.x to 6.0

This guide covers the breaking changes in `ibapi` 6.0, which is in development on `main`. The
sections are grouped by area. Each breaking change adds its section at the end of its area, and
its row to that area's table in [Contents](#contents) with its class, in the PR that makes it.
For 4.x → 5.0, see [`migration-5.0.md`](migration-5.0.md).

Planned changes are tracked on the
[6.0 milestone](https://github.com/wboayue/rust-ibapi/milestone/11).

## Contents

Each row's class says what code written for 5.6.0 sees:

- **compile**: code that used the changed API stops compiling, so the compiler finds every site.
- **compile + serde**: the same, and the only runtime difference is the serialized form (serde
  JSON, `utoipa` schema).
- **serde**: code compiles unchanged, and the only runtime difference is the serialized form.
- **runtime**: code compiles unchanged and behaves differently beyond serde; find the sites by hand.
- **mixed**: a compile break plus a behavior change beyond serde, named in the Audit column.
- **none**: changes an API new in 6.0, so no 5.x code breaks.

Two rules decide the serde part. A row counts it when the serialized form changes, not when the
type derives `Serialize`: the [`MarketDepth`](#marketdepth-and-marketdepthl2-operation-and-side-are-enums),
[`NewsBulletin`](#newsbulletinmessage_type-is-a-bulletintype) and
[`adjustable_trailing_unit`](#orderadjustable_trailing_unit-is-an-adjustabletrailingunit) changes
alter a field's type but serialize the same number. A change to an enum's wire form everywhere it
appears belongs to the section that made it ([wire enums](#wire-enums-serialize-in-their-wire-form),
and [`ShortSaleSlot::ThirdParty`](#shortsaleslotthirdparty-carries-the-designated-location) for
`ShortSaleSlot`), so the [`ComboLegOpenClose`](#combolegopenclose-and-marketdatatype-keep-unrecognized-codes)
and [`ComboLeg::short_sale_slot`](#combolegshort_sale_slot-and-orderdelta_neutral_short_sale_slot-are-shortsaleslot)
sections defer to those. The Audit note of a runtime or mixed row also names any serde part.

If you store or exchange JSON, start with
[Wire enums serialize in their wire form](#wire-enums-serialize-in-their-wire-form), then the serde
rows and notes.

**[Crate-wide and serde](#crate-wide-and-serde)**

| Change | Class | Audit |
|---|---|---|
| [`ibapi::protocol` is no longer public](#ibapiprotocol-is-no-longer-public) | compile |  |
| [`Missing` moves to `ibapi::builder`](#missing-moves-to-ibapibuilder) | compile |  |
| [Bool fields keep the protobuf `is_` prefix](#bool-fields-keep-the-protobuf-is_-prefix) | compile + serde | serde key `is_smart_depth` |
| [Ids go in as `impl Into<XId>` and come out raw](#ids-go-in-as-impl-intoxid-and-come-out-raw) | compile |  |
| [Wire enums serialize in their wire form](#wire-enums-serialize-in-their-wire-form) | serde | JSON and `utoipa` form of every wire enum; convert stored JSON |
| [`OutgoingMessages` is crate-private; `IncomingMessages` is `#[non_exhaustive]`](#outgoingmessages-is-crate-private-incomingmessages-is-non_exhaustive) | compile |  |
| [The hidden `sync` / `r#async` modules are crate-private](#the-hidden-sync--rasync-modules-are-crate-private) | compile |  |
| [Notice types move to `ibapi::notices`](#notice-types-move-to-ibapinotices) | compile |  |
| [`SYSTEM_MESSAGE_CODES` is a slice](#system_message_codes-is-a-slice) | compile |  |

**[Errors](#errors)**

| Change | Class | Audit |
|---|---|---|
| [`Error::Validation` replaces `Error::InvalidArgument` for bad input values](#errorvalidation-replaces-errorinvalidargument-for-bad-input-values) | mixed | bad values return `Error::Validation`; old `InvalidArgument` arms stop firing; `Display` |
| [Six `Error` variants are removed](#six-error-variants-are-removed) | compile |  |
| [`Error::Parse` and `Error::ServerVersion` have named fields; `HistoricalParseError` is removed](#errorparse-and-errorserverversion-have-named-fields-historicalparseerror-is-removed) | mixed | `Display` of `Error::Parse` and the `FromStr` errors |
| [`ValidationError` is `#[non_exhaustive]`](#validationerror-is-non_exhaustive) | compile |  |
| [`Error::ParseTime` is removed](#errorparsetime-is-removed) | compile |  |
| [`Error::AccountUpdatesInUse` holds `String`s](#erroraccountupdatesinuse-holds-strings) | compile |  |
| [`Error` display text is lowercase words, not variant names](#error-display-text-is-lowercase-words-not-variant-names) | runtime | `Error` `Display` text |
| [`Notice::advanced_order_reject_json` is `Option<String>`](#noticeadvanced_order_reject_json-is-optionstring) | compile + serde | `utoipa` schema: the field is nullable; JSON unchanged |

**[Client, connection and subscriptions](#client-connection-and-subscriptions)**

| Change | Class | Audit |
|---|---|---|
| [`cancel_and_drain` returns a failed cancel write as `Err`](#cancel_and_drain-returns-a-failed-cancel-write-as-err) | runtime | a failed cancel write is `Err` |
| [`Client::notice_stream()` returns `NoticeStream`, not `Result`](#clientnotice_stream-returns-noticestream-not-result) | compile |  |
| [A request refused while the client reconnects is `Error::Reconnecting`](#a-request-refused-while-the-client-reconnects-is-errorreconnecting) | runtime | `Error::Reconnecting`, not `ConnectionReset`, for an unsent request |
| [Stream gaps are `SubscriptionItem::Gap`, not negative-code notices](#stream-gaps-are-subscriptionitemgap-not-negative-code-notices) | mixed | wildcard arms get gaps; collecting readers return `Error::Gap` |
| [`notice_stream` yields `NoticeEvent`; the negative notice codes are removed](#notice_stream-yields-noticeevent-the-negative-notice-codes-are-removed) | compile |  |
| [Request-id one-shots time out by default: 30 s for a lookup, 30 minutes for a download](#request-id-one-shots-time-out-by-default-30-s-for-a-lookup-30-minutes-for-a-download) | runtime | request-id one-shots return `Error::Timeout` by default |
| [Error 10089 ends the subscription](#error-10089-ends-the-subscription) | runtime | 10089 ends the stream with `Err` |
| [`Gap` is `#[non_exhaustive]`](#gap-is-non_exhaustive) | none | `Gap` is new in 6.0 ([`SubscriptionItem::Gap`](#stream-gaps-are-subscriptionitemgap-not-negative-code-notices)), so no 5.x code breaks; earlier 6.0 code adds a `_` arm |
| [Config vocabulary fields are open enums](#config-vocabulary-fields-are-open-enums) | mixed | an empty value is no longer written back by `update_config`; serde: stored `""` loads as `None` |
| [`Subscription::cancel_and_drain` takes a `Duration`](#subscriptioncancel_and_drain-takes-a-duration) | compile |  |
| [`StartupMessage::Execution` is `StartupMessage::ExecutionData`](#startupmessageexecution-is-startupmessageexecutiondata) | compile |  |
| [`register_timezone_alias` returns `Result`](#register_timezone_alias-returns-result) | mixed | a call used as a statement is only an `unused_must_use` warning; an empty or unresolvable alias is `Err` and not stored |
| [`collect_for` and `collect_until` return a terminal error with the rows](#collect_for-and-collect_until-return-a-terminal-error-with-the-rows) | mixed | `.iter().count()`, `{:?}` and a generic `for` loop over the result see the `Result`, not the rows |

**[Contracts](#contracts)**

| Change | Class | Audit |
|---|---|---|
| [`ComboLegOpenClose` and `MarketDataType` keep unrecognized codes](#combolegopenclose-and-marketdatatype-keep-unrecognized-codes) | mixed | a leg's unmodeled code is sent back as received, not `3`; serde: wire code ([wire enums](#wire-enums-serialize-in-their-wire-form)) |
| [`Contract::spread` takes the combo symbol](#contractspread-takes-the-combo-symbol) | compile |  |
| [Fund enums keep unknown values; their fields are `Option`](#fund-enums-keep-unknown-values-their-fields-are-option) | compile + serde | serde: unset is `null`; 5.x `"None"` no longer loads |
| [`OptionBuilder::build()` returns `Result`](#optionbuilderbuild-returns-result) | compile |  |
| [`ContractDetails::market_rule_ids` is `Vec<i32>`](#contractdetailsmarket_rule_ids-is-veci32) | mixed | a non-integer id is `Error::Parse`; serde numbers |
| [`last_trade_date_or_contract_month` holds only the date](#last_trade_date_or_contract_month-holds-only-the-date) | runtime | date only, also when re-sent to TWS; serde value changes |
| [`Contract::last_trade_date_or_contract_month` is `Option<Expiry>`](#contractlast_trade_date_or_contract_month-is-optionexpiry) | mixed | string setter `build()` rejects bad text; serde `null` |
| [`ExpirationDate::new` and `ContractMonth::new` return `Result`](#expirationdatenew-and-contractmonthnew-return-result) | mixed | a bad `expires_on` date fails at `build()` |
| [`ContractDetails` gains the event-contract fields](#contractdetails-gains-the-event-contract-fields) | compile |  |
| [`OptionChain::expirations` is `Vec<Expiry>`](#optionchainexpirations-is-vecexpiry) | compile |  |
| [`ContractDetails::under_security_type` is `Option<SecurityType>`](#contractdetailsunder_security_type-is-optionsecuritytype) | compile + serde | serde: unset is `null` |
| [`ContractDescription::derivative_security_types` is `Vec<SecurityType>`](#contractdescriptionderivative_security_types-is-vecsecuritytype) | compile |  |
| [`SecurityType` gains `StructuredProduct` and `EventContract`](#securitytype-gains-structuredproduct-and-eventcontract) | mixed | `Unknown("IOPT")` / `Unknown("EC")` never match |
| [`Contract::security_type` is `Option<SecurityType>`; `SecurityType` has no `Default`](#contractsecurity_type-is-optionsecuritytype-securitytype-has-no-default) | mixed | an unset type no longer means `STK`; serde `null` |
| [`Contract::index` returns an `IndexBuilder` that requires the exchange; `index` and `option` take `impl Into<Symbol>`](#contractindex-returns-an-indexbuilder-that-requires-the-exchange-index-and-option-take-impl-intosymbol) | mixed | no exchange table; currency unset |
| [`contracts::MAX_BUFFER_LIMIT` is removed](#contractsmax_buffer_limit-is-removed) | compile |  |
| [`ContractDetails` and `TickRequestParameters` gain the precision fields](#contractdetails-and-tickrequestparameters-gain-the-precision-fields) | compile |  |
| [`cancel_contract_details` and `contracts::Leg` are removed](#cancel_contract_details-and-contractsleg-are-removed) | compile |  |
| [`ContractDetails` and `OptionComputation` field renames](#contractdetails-and-optioncomputation-field-renames) | compile + serde | serde keys renamed |
| [`ContractDetails::contract_month` and `real_expiration_date` are `Option<Expiry>`](#contractdetailscontract_month-and-real_expiration_date-are-optionexpiry) | compile + serde | serde: unset is `null` |
| [`Contract::strike` is `Option<f64>`](#contractstrike-is-optionf64) | compile + serde | serde: an unset strike is `null`, was `0.0` |
| [`ContractBuilder::stock` and its siblings are removed; `symbol`, `exchange` and `currency` take newtypes](#contractbuilderstock-and-its-siblings-are-removed-symbol-exchange-and-currency-take-newtypes) | compile |  |
| [`contract_details` returns a builder; `contract_details_stream` is removed](#contract_details-returns-a-builder-contract_details_stream-is-removed) | compile |  |
| [Contract builders drop the symbol type parameter](#contract-builders-drop-the-symbol-type-parameter) | compile |  |
| [`SecurityType::Other` is `SecurityType::Unknown`](#securitytypeother-is-securitytypeunknown) | compile |  |
| [`OptionChainBuilder::exchange` is `futures_option_chain`](#optionchainbuilderexchange-is-futures_option_chain) | mixed | `option_chain` with `SecurityType::Future` is `InvalidArgument`, not TWS's 321 |
| [`FuturesBuilder::front_month()` and `ContractMonth::front()` are removed](#futuresbuilderfront_month-and-contractmonthfront-are-removed) | compile |  |
| [`Contract::multiplier` is `Option<f64>`](#contractmultiplier-is-optionf64) | compile + serde | serde: a number or `null`, was a string; 5.x `""` and numeric strings load |
| [`ContractDetails::under_symbol` and `under_security_type` are `underlying_symbol` and `underlying_security_type`](#contractdetailsunder_symbol-and-under_security_type-are-underlying_symbol-and-underlying_security_type) | compile + serde | serde keys renamed |

**[Orders and executions](#orders-and-executions)**

| Change | Class | Audit |
|---|---|---|
| [`CommissionReport` is now `CommissionAndFeesReport`](#commissionreport-is-now-commissionandfeesreport) | compile |  |
| [Condition builders require a comparison before `build()`](#condition-builders-require-a-comparison-before-build) | compile |  |
| [`Order::fa_profile`, `basis_points` and `basis_points_type` are removed](#orderfa_profile-basis_points-and-basis_points_type-are-removed) | compile + serde | serde: the three `Order` keys are gone |
| [`Order::use_price_mgmt_algo` and `route_marketable_to_bbo` are `Option<bool>`](#orderuse_price_mgmt_algo-and-route_marketable_to_bbo-are-optionbool) | compile + serde | serde `null`; a stored `false` loads as `Some(false)` and sends `0` |
| [`exercise_options` yields `PlaceOrder`; `ExerciseOptions` is removed](#exercise_options-yields-placeorder-exerciseoptions-is-removed) | compile |  |
| [`cancel_order` takes only the order id](#cancel_order-takes-only-the-order-id) | compile |  |
| [`Order`'s order-type fields are `Option<OrderType>`, not `String`](#orders-order-type-fields-are-optionordertype-not-string) | mixed | serde; `is_delta_neutral()`; `MarketToLimit` sends its limit |
| [`AccuDistrBuilder::route_order_type` takes an `OrderType`](#accudistrbuilderroute_order_type-takes-an-ordertype) | compile |  |
| [`ExecutionFilter::specific_dates` is `Vec<time::Date>`](#executionfilterspecific_dates-is-vectimedate) | compile |  |
| [`Order::adjustable_trailing_unit` is an `AdjustableTrailingUnit`](#orderadjustable_trailing_unit-is-an-adjustabletrailingunit) | compile |  |
| [`ExecutionFilter::time` is `Option<time::OffsetDateTime>`](#executionfiltertime-is-optiontimeoffsetdatetime) | compile |  |
| [`completed_orders`, `auto_open_orders` and `news_bulletins` take an enum, not a `bool`](#completed_orders-auto_open_orders-and-news_bulletins-take-an-enum-not-a-bool) | compile |  |
| [`ComboLeg::short_sale_slot` and `Order::delta_neutral_short_sale_slot` are `ShortSaleSlot`](#combolegshort_sale_slot-and-orderdelta_neutral_short_sale_slot-are-shortsaleslot) | compile |  |
| [Order builders require a side, an order type and bracket legs at compile time](#order-builders-require-a-side-an-order-type-and-bracket-legs-at-compile-time) | compile |  |
| [`submit_oca_orders` takes the group; OCA and bracket submits check every order first and return `Error::OrdersPartiallySent` if a send fails partway](#submit_oca_orders-takes-the-group-oca-and-bracket-submits-check-every-order-first-and-return-errororderspartiallysent-if-a-send-fails-partway) | mixed | every order is checked first; `submit_all` returns `OrdersPartiallySent` |
| [Notice 1104 is a system message and reaches the orders it names; `OrderOutcome::PendingCreation`](#notice-1104-is-a-system-message-and-reaches-the-orders-it-names-orderoutcomependingcreation) | mixed | 1104 fails no request and reaches the orders it names |
| [The hedge's open/close is `Option<OrderOpenClose>`](#the-hedges-openclose-is-optionorderopenclose) | compile + serde | serde: unset is `null` |
| [Delta-neutral hedge fields move into `Order::delta_neutral`](#delta-neutral-hedge-fields-move-into-orderdelta_neutral) | compile + serde | serde: one `delta_neutral` key |
| [Order codes outside 200-399 move out of `NoticeCategory::Error`](#order-codes-outside-200-399-move-out-of-noticecategoryerror) | runtime | notice categories; which streams and waits end |
| [`OrderData::order_id` is removed; `completed_orders` returns `Subscription<CompletedOrder>`](#orderdataorder_id-is-removed-completed_orders-returns-subscriptioncompletedorder) | compile + serde | serde: no `order_id` key |
| [Order ids 0 and -1 are rejected before sending](#order-ids-0-and--1-are-rejected-before-sending) | runtime | order ids 0 and -1 fail locally |
| [`cancel_order` ends at the cancel's outcome](#cancel_order-ends-at-the-cancels-outcome) | runtime | the cancel subscription ends on its own |
| [404 "held for a locate" is a warning](#404-held-for-a-locate-is-a-warning) | runtime | 404 no longer ends `place_order` |
| [A cancel or modify no longer ends the order's earlier subscription](#a-cancel-or-modify-no-longer-ends-the-orders-earlier-subscription) | runtime | earlier order subscriptions stay live; where refusals land |
| [`executions()` replies no longer reach order subscriptions or `order_update_stream`](#executions-replies-no-longer-reach-order-subscriptions-or-order_update_stream) | runtime | `executions()` replies reach only `executions()` |
| [`TimeInForce` gains `Minutes`](#timeinforce-gains-minutes) | mixed | `Unknown("Minutes")` no longer matches |
| [`ShortSaleSlot::ThirdParty` carries the designated location](#shortsaleslotthirdparty-carries-the-designated-location) | mixed | a location with slot `None` / `Broker` is dropped; serde form |
| [An OCA group with `OcaType::None` is `Error::Validation`](#an-oca-group-with-ocatypenone-is-errorvalidation) | runtime | an OCA group with `OcaType::None` fails locally |
| [`Order::ref_futures_con_id` is `ref_futures_contract_id`](#orderref_futures_con_id-is-ref_futures_contract_id) | compile + serde | serde key renamed |
| [`Orders::OrderData` is `Orders::OpenOrder`](#ordersorderdata-is-ordersopenorder) | compile + serde | `utoipa` schema variant name |
| [`Execution` and `ExecutionFilter` account and order-ref fields are renamed](#execution-and-executionfilter-account-and-order-ref-fields-are-renamed) | compile + serde | `utoipa` schema field names |
| [`OrderBuilder` drops `build_order`, `good_till_time` and its public `new`; `Quantity` and `Price` are crate-private](#orderbuilder-drops-build_order-good_till_time-and-its-public-new-quantity-and-price-are-crate-private) | mixed | `good_till_date` also sets `TimeInForce::GoodTillDate` |
| [Manual order and cancel times are `OffsetDateTime`](#manual-order-and-cancel-times-are-offsetdatetime) | compile |  |
| [Execution filter and condition security types are `SecurityType`](#execution-filter-and-condition-security-types-are-securitytype) | compile + serde | serde: unset is `null` |
| [`midprice` and `relative` take no price cap; `price_cap(..)` sets it](#midprice-and-relative-take-no-price-cap-price_cap-sets-it) | compile |  |
| [`pegged_to_benchmark` takes the reference contract; `reference_contract` is removed](#pegged_to_benchmark-takes-the-reference-contract-reference_contract-is-removed) | compile |  |
| [`one_cancels_all` takes the OCA type before the orders](#one_cancels_all-takes-the-oca-type-before-the-orders) | compile |  |
| [`wait_for_fill` returns a failed order lookup](#wait_for_fill-returns-a-failed-order-lookup) | runtime | `wait_for_fill` returns lookup errors |
| [Order and time-condition times are `OffsetDateTime`](#order-and-time-condition-times-are-offsetdatetime) | compile |  |
| [`attach_adjustable_stop` takes the parent's order id](#attach_adjustable_stop-takes-the-parents-order-id) | compile |  |
| [`ExerciseOptionsBuilder::submit` is `place`](#exerciseoptionsbuildersubmit-is-place) | compile |  |

**[Market data](#market-data)**

| Change | Class | Audit |
|---|---|---|
| [`TickType::Unknown` carries the tick id](#ticktypeunknown-carries-the-tick-id) | mixed | `Display` of an unknown tick is `Unknown(<id>)` |
| [`MarketDepth` and `MarketDepthL2` `operation` and `side` are enums](#marketdepth-and-marketdepthl2-operation-and-side-are-enums) | compile |  |
| [`TickTypes` and `MarketDepths` gain `Reroute`](#ticktypes-and-marketdepths-gain-reroute) | mixed | wildcard arms drop the reroute; the stream ends after it; serde |
| [Tick-by-tick and historical ticks share `TickLast`, `TickBidAsk` and `TickMidpoint`](#tick-by-tick-and-historical-ticks-share-ticklast-tickbidask-and-tickmidpoint) | mixed | an absent historical size is `0.0`; serde keys; printed sizes |
| [Market data streams read on after 10197](#market-data-streams-read-on-after-10197) | runtime | market data streams read on after 10197 |
| [Generic tick ids are `GenericTick`, not strings](#generic-tick-ids-are-generictick-not-strings) | compile |  |
| [`Quote` reads `None` for a side with no quote](#quote-reads-none-for-a-side-with-no-quote) | runtime | `Quote` reads `None` for an empty side |
| [`Quote` equality includes tick attributes](#quote-equality-includes-tick-attributes) | runtime | `Quote` `==` compares tick attributes |
| [`tick_by_tick` takes only the contract; `.history(n)` sets the tick count](#tick_by_tick-takes-only-the-contract-historyn-sets-the-tick-count) | compile |  |
| [`DepthMarketDataDescription` fields are typed](#depthmarketdatadescription-fields-are-typed) | compile + serde | `utoipa` schema field name and types |
| [`tick_by_tick` yields the ticks `history(n)` replays](#tick_by_tick-yields-the-ticks-historyn-replays) | runtime | replayed ticks arrive before live ones |
| [`snapshot_once` is `fetch_snapshot`, which returns a rejection as an error](#snapshot_once-is-fetch_snapshot-which-returns-a-rejection-as-an-error) | compile |  |
| [`market_depth` takes its row count as `u16`](#market_depth-takes-its-row-count-as-u16) | mixed | `market_depth(&contract, 0)` fails locally with `Error::Validation`, not TWS error 321 |

**[Historical data](#historical-data)**

| Change | Class | Audit |
|---|---|---|
| [`historical_data(..).stream()` is `subscribe_with_updates()`, yielding `HistoricalDataFrame`](#historical_datastream-is-subscribe_with_updates-yielding-historicaldataframe) | compile + serde | serde form of the first frame |
| [`Bar::volume`, `wap` and `count` are `Option`](#barvolume-wap-and-count-are-option) | compile + serde | serde `null`; stored `-1` reads as `Some(-1)` |
| [`historical_data` and `Contract::spread` reject a missing or conflicting setting at compile time](#historical_data-and-contractspread-reject-a-missing-or-conflicting-setting-at-compile-time) | compile |  |
| [`historical_ticks` returns the ticks; `TickSubscription` is removed](#historical_ticks-returns-the-ticks-ticksubscription-is-removed) | mixed | notices skipped; resent after a reset; count checked locally |
| [`resubscribing` reopens historical bars that TWS ended with 10182; `Gap::LiveUpdatesLost`](#resubscribing-reopens-historical-bars-that-tws-ended-with-10182-gapliveupdateslost) | runtime | the stream reopens after 10182 instead of ending; `Gap` is new in 6.0, so its new variant breaks no 5.x code |
| [A reversed `between` range is `ValidationError::InvalidRange`](#a-reversed-between-range-is-validationerrorinvalidrange) | runtime | `InvalidRange`, not `InvalidArgument` |
| [`historical_schedules` is `historical_schedule`](#historical_schedules-is-historical_schedule) | compile |  |
| [`histogram_data` takes a `Duration` period before `trading_hours`](#histogram_data-takes-a-duration-period-before-trading_hours) | compile |  |

**[Accounts and portfolio](#accounts-and-portfolio)**

| Change | Class | Audit |
|---|---|---|
| [PnL figures are `Option<f64>`](#pnl-figures-are-optionf64) | compile + serde | serde: an unset figure is `null` |
| [`account_updates_multi` takes a `LedgerOnly`](#account_updates_multi-takes-a-ledgeronly) | compile |  |
| [`positions()` ends on notice 2151 before its `PositionEnd`](#positions-ends-on-notice-2151-before-its-positionend) | runtime | `positions()` ends with `Err(Notice)` on 2151 |
| [`request_fa` is `fa_config`; `subscribe_to_group_events` is `display_group_events`](#request_fa-is-fa_config-subscribe_to_group_events-is-display_group_events) | compile |  |
| [`PositionUpdate::End`, `PositionUpdateMulti::End` and `FamilyCode::account`](#positionupdateend-positionupdatemultiend-and-familycodeaccount) | compile + serde | serde key `account` |
| [Account newtypes live at `accounts::`; `account_summary` takes `impl Into<AccountGroup>`](#account-newtypes-live-at-accounts-account_summary-takes-impl-intoaccountgroup) | compile |  |
| [`AccountSummaryTags::REQ_T_EQUITY` and `REQ_T_MARGIN` are `REG_T_EQUITY` and `REG_T_MARGIN`](#accountsummarytagsreq_t_equity-and-req_t_margin-are-reg_t_equity-and-reg_t_margin) | compile |  |

**[News, scanner and WSH](#news-scanner-and-wsh)**

| Change | Class | Audit |
|---|---|---|
| [`ArticleType` keeps unrecognized codes](#articletype-keeps-unrecognized-codes) | mixed | `news_article` returns unknown article types instead of `Error::Parse` |
| [`NewsArticle::time` is `Option`](#newsarticletime-is-option) | mixed | news streams no longer end on a bad timestamp; serde `null` |
| [`NewsBulletin::message_type` is a `BulletinType`](#newsbulletinmessage_type-is-a-bulletintype) | compile |  |
| [`historical_news` takes `total_results: u16`](#historical_news-takes-total_results-u16) | compile |  |
| [`historical_news` returns a builder](#historical_news-returns-a-builder) | mixed | the time bound now applies, and TWS uses only one |
| [`NewsArticle` is `NewsHeadline`; `extra_data` is `Option<String>`](#newsarticle-is-newsheadline-extra_data-is-optionstring) | compile + serde | serde: `extra_data` is `null` where it was `""`; `utoipa` schema name and nullable `extra_data` |
| [`ScannerSubscription::new` takes the instrument and scan code; filters move into the struct](#scannersubscriptionnew-takes-the-instrument-and-scan-code-filters-move-into-the-struct) | mixed | blank instrument or scan code is a local `Error::Validation`; serde |
| [`ScannerSubscription::number_of_rows` is `Option<u16>`](#scannersubscriptionnumber_of_rows-is-optionu16) | mixed | `Some(0)` is a local `Error::Validation`; serde: stored `-1` and counts above `u16::MAX` load as `None`, other negatives fail |
| [`ScannerData` drops `contract_details`; `leg` is `combo_key`](#scannerdata-drops-contract_details-leg-is-combo_key) | compile + serde | serde: `contract`, `market_name` and `combo_key` keys; 5.x JSON no longer loads |
| [WSH `limit` takes `u16`; `AutoFill::is_specified` and `DisplayGroupUpdate::new` are removed](#wsh-limit-takes-u16-autofillis_specified-and-displaygroupupdatenew-are-removed) | compile |  |

## Crate-wide and serde

### `ibapi::protocol` is no longer public

The module held `Features`, `ProtocolFeature`, `check_version`, `is_supported` and
`include_if_supported`, so a caller could check a server version before making a request.
That check was never needed:

- **53 `Features` constants were deprecated in 5.1** because they sit at or below server
  version 213. The client refuses older servers at connect, so a check against any of them
  always passed. They're removed.
- **The three remaining gates (`CANCEL_CONTRACT_DATA`, `CONFIG`, `UPDATE_CONFIG`) are checked
  by the requests themselves.** A server too old for one returns
  `Error::ServerVersion { required, actual, feature }` from that call. `CANCEL_CONTRACT_DATA`
  has no call left ([`cancel_contract_details` removal](#cancel_contract_details-and-contractsleg-are-removed)): below it, dropping a `contract_details` or `historical_ticks`
  subscription sends no cancel.
- **`is_supported` and `include_if_supported` are removed.** Nothing in the crate called them.

```rust,ignore
// 5.x
use ibapi::protocol::{check_version, Features};
check_version(client.server_version(), Features::POSITIONS)?;    // always Ok
check_version(client.server_version(), Features::CONFIG)?;
let config = client.config()?;

// 6.0: drop the check; the request reports an old server itself
match client.config() {
    Ok(config) => { /* ... */ }
    Err(Error::ServerVersion { required, actual, feature }) => {
        eprintln!("{feature} needs server {required}, connected to {actual}");
    }
    Err(e) => return Err(e),
}
```

To branch on the version without making the request, compare `client.server_version()` with
the number from the error or the TWS API docs (`CONFIG` is 219).

### `Missing` moves to `ibapi::builder`

`Missing`, the marker a typestate builder carries for a required field it has not been given, was `ibapi::contracts::Missing`. The order condition builders use it too now ([condition builders](#condition-builders-require-a-comparison-before-build)), so it lives in a shared module, `ibapi::builder`. No other path is kept. `ValidationError` moves there too ([`Error::Validation`](#errorvalidation-replaces-errorinvalidargument-for-bad-input-values)).

```rust,ignore
// 5.x
use ibapi::contracts::Missing;

// 6.0
use ibapi::builder::Missing;
```

Only code that names a builder's type needs the import, such as `OptionBuilder<Missing, Missing>` in a signature.

### Bool fields keep the protobuf `is_` prefix

Public bool fields take their protobuf field's name. Three dropped its `is_` prefix and now keep it:

| 5.x | 6.0 |
|---|---|
| `Execution::liquidation: i32` | `Execution::is_liquidation: bool` |
| `Execution::pending_price_revision` | `Execution::is_price_revision_pending` |
| `MarketDepthL2::smart_depth` | `MarketDepthL2::is_smart_depth` |

`liquidation` also changes type. It was an `i32` that was only ever `0` or `1`, a holdover from the text wire format; TWS sends a bool. An absent value is `false`, as `0` was before.

```rust,ignore
// 5.x
if execution.liquidation != 0 || execution.pending_price_revision { /* ... */ }
if row.smart_depth { /* ... */ }

// 6.0
if execution.is_liquidation || execution.is_price_revision_pending { /* ... */ }
if row.is_smart_depth { /* ... */ }
```

The compiler finds every use. It does not catch the serialized form: `MarketDepthL2` derives `Serialize` / `Deserialize`, so its JSON key is now `is_smart_depth`, and rows written by 5.x no longer deserialize. `Execution` has no serde derive. The `utoipa` schemas rename all three properties, and `is_liquidation` becomes a boolean.

### Ids go in as `impl Into<XId>` and come out raw

These id parameters now accept both the raw value and the typed id:

| Method (sync and async) | 5.x | 6.0 |
|---|---|---|
| `option_chain`, `wsh_event_data_by_contract`, `historical_news` | `contract_id: i32` | `contract_id: impl Into<ContractId>` |
| `OrderBuilder::account`, `ExerciseOptionsBuilder::account` | `impl Into<String>` | `impl Into<AccountId>` |
| `pnl`, `pnl_single`, `account_updates` | `account: &AccountId` | `account: impl Into<AccountId>` |
| `pnl_single` | `contract_id: ContractId` | `contract_id: impl Into<ContractId>` |

The crate hands back raw ids (`managed_accounts()` returns `String`s, `Contract::contract_id` is an `i32`), yet `pnl*` and `account_updates` accepted only the typed ids, while the other inputs accepted only raw ones. Now either passes to all of them. `AccountId` gains `From<&String>` and `From<&AccountId>`. What goes on the wire is unchanged.

Integer literals, `i32`, `ContractId`, `&str`, `String`, `&String`, `AccountId` and `&AccountId` compile as before. Two kinds of argument stop compiling:

- **An argument whose type came from the parameter.** `.into()`, `.try_into()` or `.parse()` passed straight to an id parameter has no target type any more; name it.
- **A value that converts only into `String`.** `Cow<str>`, `Box<str>`, `char`, `&mut str`, a user type with only `Into<String>`, or a generic `impl Into<String>` forwarded to `account(..)`: convert to `String` first.

```rust,ignore
let account: String = client.managed_accounts()?.remove(0);
let field: &str = "265598";
let cow: Cow<str> = Cow::Borrowed("DU1234567");

// 5.x
let pnl = client.pnl(&AccountId(account.clone()), None)?;
let single = client.pnl_single(&AccountId(account.clone()), ContractId(contract.contract_id), None)?;
let chain = client.option_chain("AAPL", SecurityType::Stock, field.parse()?).subscribe()?;
let order = client.order(&contract).buy(100).market().account(cow);

// 6.0 (`pnl` and `pnl_single` are builders; see below)
let pnl = client.pnl(&account).subscribe()?;
let single = client.pnl_single(&account, contract.contract_id).subscribe()?;
let chain = client.option_chain("AAPL", SecurityType::Stock, field.parse::<i32>()?).subscribe()?; // was inferred from i32
let order = client.order(&contract).buy(100).market().account(cow.into_owned());     // Cow<str> isn't Into<AccountId>
```

The compiler reports every call that no longer compiles. Nothing changes at runtime.

#### Optional account and model filters are builder setters

`positions_multi`, `account_updates_multi`, `pnl` and `pnl_single` took `Option<&AccountId>` / `Option<&ModelCode>`. An `Option<impl Into<..>>` parameter would make a bare `None` need a type annotation, so each now returns a builder: the optional filters are setters taking `impl Into<AccountId>` / `impl Into<ModelCode>`, and `subscribe()` sends the request.

| Method (sync and async) | 5.x | 6.0 |
|---|---|---|
| `positions_multi` | `(account: Option<&AccountId>, model_code: Option<&ModelCode>)` | `()`, then `.account(..)`, `.model_code(..)`, `.subscribe()` |
| `account_updates_multi` | `(account: Option<&AccountId>, model_code: Option<&ModelCode>, ledger_only)` | `(ledger_only)`, then `.account(..)`, `.model_code(..)`, `.subscribe()` |
| `pnl` | `(account, model_code: Option<&ModelCode>)` | `(account)`, then `.model_code(..)`, `.subscribe()` |
| `pnl_single` | `(account, contract_id, model_code: Option<&ModelCode>)` | `(account, contract_id)`, then `.model_code(..)`, `.subscribe()` |

`LedgerOnly` stays a required argument with no default. The builders are `accounts::{PositionsMultiBuilder, AccountUpdatesMultiBuilder, PnLBuilder, PnLSingleBuilder}`; they are `#[must_use]`, so a call without `.subscribe()` warns. What goes on the wire is unchanged.

```rust,ignore
// 5.x
let positions = client.positions_multi(Some(&AccountId(account.clone())), None)?;
let updates = client.account_updates_multi(Some(&account_id), Some(&model), LedgerOnly::No)?;
let pnl = client.pnl(&account, None)?;
let single = client.pnl_single(&account, contract_id, Some(&model))?;

// 6.0
let positions = client.positions_multi().account(&account).subscribe()?;
let updates = client.account_updates_multi(LedgerOnly::No).account(&account_id).model_code(&model).subscribe()?;
let pnl = client.pnl(&account).subscribe()?;
let single = client.pnl_single(&account, contract_id).model_code(&model).subscribe()?;
```

Async callers move `.await` from the call to after `subscribe()`. A filter held in an `Option` becomes an `if let` around the setter.

#### Contract ids in contract builders

`ContractBuilder::contract_id` takes `impl Into<ContractId>` instead of `i32`; an `i32` still compiles. The `ButterflyLegs`, `IronCondorLegs` and `CollarLegs` fields are `i32` instead of `ContractId`: drop `.into()` and `ContractId(..)` when filling them from `Contract::contract_id`.

```rust,ignore
// 5.x
let legs = ButterflyLegs { lower: lower.contract_id.into(), middle: middle.contract_id.into(), upper: upper.contract_id.into() };

// 6.0
let legs = ButterflyLegs { lower: lower.contract_id, middle: middle.contract_id, upper: upper.contract_id };
```

#### Returned order ids are `i32`; `ContractId` moves to `contracts`

Ids the crate returns are raw, as `Order::order_id` and `Contract::contract_id` already were:

| Item (sync and async) | 5.x | 6.0 |
|---|---|---|
| `OrderBuilder::submit` | `Result<OrderId, Error>` | `Result<i32, Error>` |
| `submit_oca_orders` | `Result<Vec<OrderId>, Error>` | `Result<Vec<i32>, Error>` |
| `BracketOrderIds::{parent, take_profit, stop_loss}` | `OrderId` | `i32` |
| `BracketOrderIds::as_vec` | `Vec<OrderId>` | `Vec<i32>` |
| `BracketOrderIds::as_i32_vec` | `Vec<i32>` | removed; use `as_vec` |
| `AttachedOrderIds::parent` / `stop_loss` / `profit_taker` | `OrderId` / `Option<OrderId>` | `i32` / `Option<i32>` |
| `ContractId` path | `ibapi::accounts::types::ContractId` | `ibapi::contracts::ContractId` |

Passing a returned id back to an order method compiles as before, since those take `impl Into<OrderId>`. Drop `.0` and `.value()` on the returned ids, and `OrderId` annotations on variables holding them. `ibapi::prelude` exports `ContractId` and now also `OrderId`.

Each id newtype gains the missing conversions: `From<&i32>` on `OrderId` and `ContractId`, `From<ContractId> for i32`, `From<AccountId> for String`, and `From<&String>`, `From<&ModelCode>` and `From<ModelCode> for String` on `ModelCode`.

```rust,ignore
// 5.x
use ibapi::accounts::types::ContractId;
let ids = client.order(&contract).buy(100).bracket().entry_limit(50.0).take_profit(55.0).stop_loss(45.0).submit_all()?;
let parent: i32 = ids.parent.0;
let all: Vec<i32> = ids.as_i32_vec();
let id: OrderId = client.order(&contract).buy(100).market().submit()?;

// 6.0
use ibapi::contracts::ContractId;
let ids = client.order(&contract).buy(100).bracket().entry_limit(50.0).take_profit(55.0).stop_loss(45.0).submit_all()?;
let parent: i32 = ids.parent;
let all: Vec<i32> = ids.as_vec();
let id: i32 = client.order(&contract).buy(100).market().submit()?;
```

Serialized `BracketOrderIds` and `AttachedOrderIds` are unchanged: `OrderId` serialized as its inner integer.

### Wire enums serialize in their wire form

5.x serialized most wire enums by their Rust variant name (`"Buy"`), with an unrecognized value in
the tagged form (`{"Unknown":3}`). Every one of them now serializes as the value TWS sends: a
string code as a string, an integer code as a bare number, and an unrecognized value as itself,
untagged. Renaming a variant no longer moves the JSON. The `utoipa` schemas, which listed the
variant names, change to match: a closed enum's `string` or `integer` lists its codes as `enum`
(`Action`: `["BUY", "SELL", "SSHORT", "SLONG"]`); an open enum's accepts any value, since it keeps
codes it doesn't list. The schemas describe the serialized form, so a service that validates
against them rejects the 5.x names `BarSize` still parses. The two `WhatToShow` schemas are the
components `HistoricalWhatToShow` and `RealtimeWhatToShow`.

| Enum | 5.x | 6.0 |
|---|---|---|
| `Action`, `LegAction`, `ExecutionFilterSide` | `"Buy"`, `"SellShort"` | `"BUY"`, `"SSHORT"` |
| `ExecutionSide` | `"Bought"` | `"BOT"` |
| `OptionRight` | `"Call"` | `"C"` |
| `SecurityType` | `"Stock"`, `{"Other":"X"}` | `"STK"`, `"X"` |
| `SecurityIdType` | `"Cusip"`, `{"Unknown":"X"}` | `"CUSIP"`, `"X"` |
| `Rule80A`, `OrderOpenClose` | `"Individual"`, `"Open"` | `"I"`, `"O"` |
| `FundAssetType`, `FundDistributionPolicyIndicator` | `"MoneyMarket"`, `"IncomeFund"` | `"001"`, `"Y"` |
| `market_data::historical::WhatToShow` | `"BidAsk"` | `"BID_ASK"` |
| `FaDataType`, `ServerLogLevel` | `"Groups"`, `"Info"` | `1`, `4` |
| `OcaType`, `OrderOrigin`, `VolatilityType`, `ReferencePriceType`, `WhatIfType` | `"CancelWithBlock"`, `{"Unknown":7}` | `1`, `7` |
| `ComboLegOpenClose`, `ArticleType` | `"Open"`, `"Unknown"`, `"Text"` | `1`, `3`, `0` |
| `TriggerMethod` on its own | `"Last"` | `2` |
| `DepthOperation`, `DepthSide`, `BulletinType`, `AdjustableTrailingUnit` | number (as an `i32` field) | number, unchanged from 5.x |
| `BarSize` | `"Min5"` | `"5 mins"`; `"Min5"` still loads |

`OrderType`, `TimeInForce`, `OrderStatusKind` and `Expiry` already serialized this way
(`ShortSaleSlot` did until it took in the designated location, [`ShortSaleSlot::ThirdParty`](#shortsaleslotthirdparty-carries-the-designated-location)), and
`PriceCondition::trigger_method` was already a number. `TickType`, `MarketDataType`, `Liquidity` and `OptionExerciseType` gain `Serialize` / `Deserialize`, as the
wire code, and `market_data::realtime::WhatToShow` as the wire string (`"MIDPOINT"`). `BarSize`
also parses its wire text now (`"5 mins".parse()`), and still parses the variant name in any
case (`"MIN5"`), so its 5.x JSON loads.

The compiler catches none of this. JSON written by 5.x for the enums in the first twelve rows does
not round-trip: a closed enum (`Action`, `OptionRight`, `LegAction`, the execution sides,
historical `WhatToShow`, `FaDataType`, `ServerLogLevel`) rejects a variant name, and every integer-coded
enum rejects a name or a tagged object. An open string enum (`SecurityType`, `SecurityIdType`,
`Rule80A`, `OrderOpenClose`, the fund enums) does *not* reject one: it keeps the name as an
unrecognized code. A `Contract` stored by 5.x with `"security_type":"Stock"` loads as
`SecurityType::Unknown("Stock")`, and a request built from it sends `Stock` to TWS. Convert
stored JSON before loading it, by mapping each variant name to its code (`as_str()` lists the
codes for the string enums, `i32::from` for the integer ones).

### `OutgoingMessages` is crate-private; `IncomingMessages` is `#[non_exhaustive]`

`ibapi::OutgoingMessages`, the opcodes the client sends, is no longer public. No public method
takes one; requests are made through `Client` methods.

`ibapi::IncomingMessages` stays public, since `StartupMessage::message_type` returns it, but is
now `#[non_exhaustive]`. An id the client does not know already decodes as `NotValid`, but
supporting a new TWS message adds a variant, so the set grows across releases; with the attribute
that is no longer a breaking change. An exhaustive `match` on it outside the crate now needs a `_`
arm.

```rust,ignore
use ibapi::IncomingMessages;

// 6.0: a `_` arm is now required; 5.x compiled only while every variant was named
match message_type {
    IncomingMessages::NextValidId => on_next_valid_id(),
    IncomingMessages::ManagedAccounts => on_managed_accounts(),
    _ => {}
}
```

### The hidden `sync` / `r#async` modules are crate-private

`client::sync`, `client::r#async`, `subscriptions::sync`, `subscriptions::r#async`, and the
empty `market_data::realtime::{sync, r#async}` and `market_data::historical::{sync, r#async}`
were `#[doc(hidden)]` but public, a second path to public types. They are crate-private. Use the
canonical paths:

```rust,ignore
// 5.x
use ibapi::client::sync::Client;
use ibapi::subscriptions::sync::Subscription;
use ibapi::client::r#async::Client as AsyncClient;

// 6.0
use ibapi::client::blocking::{Client, Subscription};
use ibapi::Client as AsyncClient; // with the default `async` feature
```

### Notice types move to `ibapi::notices`

The notice family was split between the crate root and `ibapi::subscriptions`. It is now one
module, `ibapi::notices`, and the old paths are removed:

- from the crate root: `Notice`, `NoticeCategory`, `CancelReply`, `ConnectivityStatus`,
  `DataFarm`, `DataFarmKind`, and the code constants `DATA_ADVISORY_CODES`,
  `LIVE_UPDATES_DISCONNECTED_CODE`, `ORDER_CANCELLED_CODE`, `ORDER_CHANGE_REJECTION_CODES`,
  `ORDER_CREATION_PENDING_CODE`, `ORDER_MESSAGE_CODE`, `ORDER_REJECTION_CODES`,
  `ORDER_REJECTION_CODE_RANGE`, `POSITIONS_UNAVAILABLE_CODE`, `REQUEST_ERROR_CODES`,
  `SYSTEM_MESSAGE_CODES` and `WARNING_CODE_RANGE`
- from `ibapi::subscriptions`: `NoticeEvent`, `DroppedFrame`, `NoticeStream` and
  `NoticeStreamIter`

```rust,ignore
// 5.x
use ibapi::{ConnectivityStatus, Notice, NoticeCategory, ORDER_CANCELLED_CODE};
use ibapi::subscriptions::{Gap, NoticeEvent, NoticeStream};

// 6.0
use ibapi::notices::{ConnectivityStatus, Notice, NoticeCategory, NoticeEvent, NoticeStream, ORDER_CANCELLED_CODE};
use ibapi::subscriptions::Gap;
```

`Gap` stays in `ibapi::subscriptions`. `ibapi::prelude` still exports `Notice`,
`NoticeCategory`, `CancelReply`, `ConnectivityStatus`, `DataFarm`, `DataFarmKind`,
`NoticeEvent`, `DroppedFrame` and `NoticeStream`, so `use ibapi::prelude::*;` code is
unchanged. The blocking stream is still at `ibapi::client::blocking::NoticeStream`.

### `SYSTEM_MESSAGE_CODES` is a slice

`SYSTEM_MESSAGE_CODES` was an array, `[i32; 4]`, so its type changed with each code added to it
([1104](#notice-1104-is-a-system-message-and-reaches-the-orders-it-names-orderoutcomependingcreation)
would have made it `[i32; 5]`). It is now a `&[i32]`, like `DATA_ADVISORY_CODES`,
`REQUEST_ERROR_CODES` and the order code sets, and a code added later is not a type change. Its
path also changes in 6.0: see [Notice types move to `ibapi::notices`](#notice-types-move-to-ibapinotices).

```rust,ignore
// 5.x
use ibapi::SYSTEM_MESSAGE_CODES;
let codes: [i32; 4] = SYSTEM_MESSAGE_CODES;
for code in SYSTEM_MESSAGE_CODES { /* code: i32 */ }

// 6.0
use ibapi::notices::SYSTEM_MESSAGE_CODES;
let codes: &[i32] = SYSTEM_MESSAGE_CODES;
for &code in SYSTEM_MESSAGE_CODES { /* code: i32 */ }
```

`contains`, `iter`, `len` and indexing compile unchanged. Anything that took the array by value
stops compiling: a binding or parameter typed as the array, a destructuring pattern, and a `for`
loop or `into_iter` whose items were used as `i32`. The compiler finds each.

## Errors

### `Error::Validation` replaces `Error::InvalidArgument` for bad input values

A failure is now one of two shapes, by what the check rejects:

- **`Error::Validation(ValidationError)`**: a data value that fails a check on its value, such as a quantity, a price or strike, a date or date range, or a field on a caller-built `Order`. Match the variant.
- **`Error::InvalidArgument(String)`**: a wrong request shape or setting, such as a builder missing a required field (`ContractBuilder` without a symbol or option strike), `.ending()` on a continuous future, or a bad `ClientBuilder` setting. Fix the code; nothing to match. A spread without legs and conflicting `historical_data` settings no longer compile ([compile-time setting checks](#historical_data-and-contractspread-reject-a-missing-or-conflicting-setting-at-compile-time)), and the order builders track their required fields in their type ([order builder typestate](#order-builders-require-a-side-an-order-type-and-bracket-legs-at-compile-time)).

`ValidationError` moves from `ibapi::orders::builder` to `ibapi::builder`, beside `Missing` ([`Missing` moves to `ibapi::builder`](#missing-moves-to-ibapibuilder)). No other path is kept:

```rust,ignore
// 5.x
use ibapi::orders::builder::ValidationError;

// 6.0
use ibapi::builder::ValidationError;
```

It gains two variants: `InvalidField { field, value, reason }` and `InvalidDate { value, expected }`. Code that matches it exhaustively adds arms for them.

These now return `Error::Validation` where they returned `Error::InvalidArgument` with the message text:

- `OrderBuilder::submit` and `analyze`, the bracket and attached-order submits and `ExerciseOptionsBuilder::place`, with the `ValidationError` that `OrderBuilder::build` already returned: `InvalidQuantity`, `InvalidPrice`, `InvalidCombination`, `InvalidStopPrice`, `InvalidLimitPrice`, `InvalidBracketOrder` or `InvalidPercentage`.
- `place_order`, `submit_order`, `cancel_order_with` and `global_cancel_with` (sync and async), for an `ext_operator` TWS would reject: `InvalidField { field: "Order::ext_operator" | "OrderCancel::ext_operator", .. }`.
- Option `build()` and `ContractBuilder::build()` for a bad strike (`InvalidPrice`) or expiry (`InvalidDate`); see [`OptionBuilder::build()` returns `Result`](#optionbuilderbuild-returns-result), [`Option<Expiry>` expiry](#contractlast_trade_date_or_contract_month-is-optionexpiry) and [`ExpirationDate::new`](#expirationdatenew-and-contractmonthnew-return-result). `ContractBuilder::build()` rejected only a negative strike; it now also rejects NaN and infinite ones for an option, and zero unless a `contract_id` or `local_symbol` identifies the contract (a strike of 0 is unset and not sent; see [`Contract::strike` is `Option<f64>`](#contractstrike-is-optionf64)).

`?` on a `ValidationError` in a function returning `Result<_, ibapi::Error>` gives `Error::Validation`.

```rust,ignore
// 5.x
match client.order(&contract).buy(0).market().submit() {
    Ok(order_id) => println!("placed {order_id}"),
    Err(Error::InvalidArgument(msg)) if msg.starts_with("Invalid quantity") => fix_quantity(),
    Err(e) => return Err(e),
}

// 6.0
use ibapi::builder::ValidationError;

match client.order(&contract).buy(0).market().submit() {
    Ok(order_id) => println!("placed {order_id}"),
    Err(Error::Validation(ValidationError::InvalidQuantity(_))) => fix_quantity(),
    Err(e) => return Err(e),
}
```

Match `Error::Validation` and its `ValidationError` variant instead of `Error::InvalidArgument` and the message text.

The compiler does not catch any of this. `Error` is `#[non_exhaustive]`, so every match on it already has a wildcard arm: the old `Error::InvalidArgument` arm still compiles, no longer fires for these methods, and their failures fall through to the wildcard. The moved import and any exhaustive `match` on `ValidationError` are compile errors. The `Display` text changes from `InvalidArgument: Invalid quantity: 0` to `validation error: Invalid quantity: 0`, which matters to code that compares or parses it. `std::error::Error::source()` returns the `ValidationError`, where it returned `None`.

### Six `Error` variants are removed

The crate never returned five of these to a caller (see the table). `Poison` reached one only
after a panic poisoned a blocking-client lock.

| Variant | What it was |
|---|---|
| `Simple(String)` | A generic message. Only the crate's test transports built it. |
| `NotImplemented` | The default `cancel_message` for a stream type with no cancel. A subscription read it as "no cancel" and never passed it on. |
| `EndOfStream` | The signal a decoder returned for an end marker (`ContractDataEnd`). A subscription read it as "stream over" and ended with `None`, as it still does. |
| `Poison(String)` | Returned from the blocking client's socket and connection locks. The client now recovers the lock, as its other locks already did. |
| `ParseInt(ParseIntError)`, `FromUtf8(FromUtf8Error)` | `From` conversions that no crate code used. |

`Error` is `#[non_exhaustive]`, so a `match` already has a wildcard arm. Remove any arm naming one
of these variants. A caller that built `Error::Simple(..)` for its own failures, as
[`migration-5.0.md`](migration-5.0.md) §15 suggested for prost errors, should use its own error
type (or `Box<dyn std::error::Error>`): no crate API takes a caller's `ibapi::Error`. Code that
used `?` to turn a `ParseIntError`, `FromUtf8Error` or `PoisonError` into an `ibapi::Error` needs
its own conversion.

### `Error::Parse` and `Error::ServerVersion` have named fields; `HistoricalParseError` is removed

`Error::Parse(usize, String, String)` held a text-protocol field index, which every
protobuf-era site set to `0`, and a second slot that was the offending value at some sites and
the field name at others. A caller matching `Error::Parse(_, value, _)` couldn't tell which it
got. It is now:

```rust,ignore
Error::Parse {
    field: Option<&'static str>, // the protobuf field ("action"), when the decoder names it
    value: String,               // the text that failed; empty when the field was absent
    reason: String,              // what was wrong ("unknown Action", "missing")
}
```

`Error::ServerVersion(i32, i32, String)` is `Error::ServerVersion { required, actual, feature }`,
in the same order.

```rust,ignore
// 5.x
Err(Error::Parse(_, value, reason)) => { /* value might be a field name */ }
Err(Error::ServerVersion(required, actual, feature)) => { /* ... */ }

// 6.0
Err(Error::Parse { field, value, reason }) => { /* ... */ }
Err(Error::ServerVersion { required, actual, feature }) => { /* ... */ }
```

`market_data::historical::HistoricalParseError` and `Error::HistoricalParseError` are removed.
`FromStr` for `BarSize`, `Duration` and historical and realtime `WhatToShow` returns
`ibapi::builder::ValidationError::InvalidField { field, value, reason }`, with the type name
(`"Duration"`) in `field` and the input in `value`: the text is caller input, not a TWS reply.
Its `Display` reads `Invalid Duration "1 X": unit is not S, D, W, M or Y` (5.x: `Invalid
Duration input '1 X' Unsupported unit`) and `Invalid BarSize "bogus": expected wire text such as
"5 mins" or a variant name such as MIN5` (5.x: `Invalid BarSize input 'bogus'`). A
`?` on one of them in a function returning `ibapi::Error` still compiles, as `Error::Validation`.
Replace any match on `HistoricalParseError::BarSize(..)`, `Duration`, `WhatToShow` or
`ParseIntError` with `ValidationError::InvalidField { value, reason, .. }`. `ValidationError`
derives `PartialEq`, so `assert_eq!(s.parse::<BarSize>(), Ok(..))` still compiles.

The compiler finds every tuple pattern. It does not catch a changed `Display`, which a caller
that matches on the text would see:

| Error | 5.x | 6.0 |
|---|---|---|
| Unknown wire code in a reply | `parse error: 0 - XYZ - unknown Action` | `parse error: action "XYZ": unknown Action` |
| Missing required enum field | `parse error: 0 -  - missing action` | `parse error: action: missing` |
| Missing required submessage | `parse error: 0 - contract - missing in Position` | `parse error: contract: missing in Position` |
| `"XYZ".parse::<Action>()` | `parse error: 0 - XYZ - unknown Action` | `parse error: "XYZ": unknown Action` |

`ServerVersion`'s `Display` is unchanged.

### `ValidationError` is `#[non_exhaustive]`

`ibapi::builder::ValidationError` gains a variant for each new kind of input check, so it is
`#[non_exhaustive]` and later variants are not breaking changes. A `match` on it outside the
crate needs a wildcard arm:

```rust,ignore
// 5.x
match err {
    ValidationError::InvalidQuantity(q) => { /* ... */ }
    ValidationError::InvalidPrice(p) => { /* ... */ }
    // ...one arm per variant
}

// 6.0
match err {
    ValidationError::InvalidQuantity(q) => { /* ... */ }
    ValidationError::InvalidPrice(p) => { /* ... */ }
    other => eprintln!("rejected: {other}"),
}
```

### `Error::ParseTime` is removed

A date or time from TWS that fails to parse is `Error::Parse`, like every other unparseable value,
with the text in `value` and the `time` crate's message in `reason`. The crate returned
`ParseTime` only from the historical decoders (`historical_schedule` session times and the
`HistoricalDataEnd` range). `Error` no longer implements `From<time::error::Parse>`, so a `?` on
a `time` parse in code returning `ibapi::Error` needs a `map_err`.

```rust,ignore
// 5.x
Err(Error::ParseTime(e)) => log::warn!("bad timestamp: {e}"),

// 6.0
Err(Error::Parse { value, reason, .. }) => log::warn!("bad value {value:?}: {reason}"),
```

### `Error::AccountUpdatesInUse` holds `String`s

`Error::AccountUpdatesInUse { active, requested }` carries both accounts as `String` instead of
`AccountId`: ids go in typed and come out raw (`docs/rules/style/id-parameters.md`). The message
text is unchanged.

```rust,ignore
// 5.x
Err(Error::AccountUpdatesInUse { active, .. }) => client.account_updates(active.clone()),
if requested.0 == "DU1234567" { /* .. */ }
// 6.0
Err(Error::AccountUpdatesInUse { active, .. }) => client.account_updates(&active),
if requested == "DU1234567" { /* .. */ }
```

### `Error` display text is lowercase words, not variant names

Eleven `Error` variants displayed their own name, alone or as a prefix, while the rest
displayed a phrase. They now display a phrase too. Only the text changes: the variants, their
fields, `Debug` output and `source()` are the same.

| Variant | 5.x `Display` | 6.0 `Display` |
|---|---|---|
| `InvalidArgument(msg)` | `InvalidArgument: {msg}` | `invalid argument: {msg}` |
| `ConnectionFailed` | `ConnectionFailed` | `connection failed` |
| `ConnectionReset` | `ConnectionReset` | `connection reset` |
| `Reconnecting` | `Reconnecting` | `reconnecting` |
| `Cancelled` | `Cancelled` | `canceled` |
| `Shutdown` | `Shutdown` | `client shut down` |
| `UnexpectedResponse(msg)` | `UnexpectedResponse: {msg}` | `unexpected response: {msg}` |
| `UnexpectedWireFormat(msg)` | `UnexpectedWireFormat: {msg}` | `unexpected wire format: {msg}` |
| `UnexpectedEndOfStream` | `UnexpectedEndOfStream` | `unexpected end of stream` |
| `InvalidFrame(msg)` | `InvalidFrame: {msg}` | `invalid frame: {msg}` |
| `AlreadySubscribed` | `AlreadySubscribed` | `already subscribed` |

The compiler flags nothing. Code that compares or searches `to_string()` output for these
names, and log alerts keyed on them, stop matching. Match the variant instead:

```rust,ignore
// 5.x
if err.to_string() == "ConnectionReset" { /* ... */ }

// 6.0
if matches!(err, Error::ConnectionReset) { /* ... */ }
```

### `Notice::advanced_order_reject_json` is `Option<String>`

`Notice::advanced_order_reject_json` was a `String`, empty when the notice carried no JSON. It is
now `Option<String>`, `None` when TWS sends the field absent or empty, matching `error_time`.

```rust,ignore
// 5.x
if !notice.advanced_order_reject_json.is_empty() {
    log_reject(&notice.advanced_order_reject_json);
}
let notice = Notice { advanced_order_reject_json: String::new(), /* .. */ };

// 6.0
if let Some(json) = &notice.advanced_order_reject_json {
    log_reject(json);
}
let notice = Notice { advanced_order_reject_json: None, /* .. */ };
```

The serialized JSON is the same: the key is left out when there is no payload, as before.
Loading JSON, a missing key, `null` and `""` all give `None`. In the `utoipa` schema the field
is nullable.

## Client, connection and subscriptions

### `cancel_and_drain` returns a failed cancel write as `Err`

`Subscription::cancel_and_drain` (sync and async) logged a failed cancel write and went on draining, so the failure showed up later, if at all, as `Drained::Unconfirmed` or a connection reset. It now returns the write's error. The cancel is also written when the stream had already ended with an error on our side (a decode error, `Error::BufferLimitExceeded`), where 5.x left it to the drop and its log. A `Drained::Unconfirmed` arm that stood for "the write may have failed" now gets those cases as `Err`; treat the request id as possibly live there too.

In async, the timeout now bounds the write as well. A write still pending when it elapses gives `Drained::Unconfirmed` and finishes in its own task, where a failure is only logged. `cancel()` still returns `()`.

### `Client::notice_stream()` returns `NoticeStream`, not `Result`

`Client::notice_stream()` (async and blocking) returned `Result<NoticeStream, Error>`, but it never returned `Err`: subscribing to the notice stream cannot fail. It now returns the `NoticeStream` directly. `ClientBuilder::connect_with_notice_stream()` is unchanged.

```rust,ignore
// 5.x
let notices = client.notice_stream()?;
let notices = client.notice_stream().expect("notice subscription failed");

// 6.0
let notices = client.notice_stream();
```

Drop the `?`, `.expect(..)` or `match` on the result. The compiler reports each of them. No error path is lost, since none existed, and nothing changes at runtime.

### A request refused while the client reconnects is `Error::Reconnecting`

While the connection is down and the client reconnects, every request is refused before anything
is written. Before 6.0 that refusal was `Error::ConnectionReset`, the same error a write cut off by
the dropped connection returns, so a caller couldn't tell "not sent" from "may have been sent".
It is now the new `Error::Reconnecting`:

| Error | Means |
|---|---|
| `Error::Reconnecting` | refused before the write while the client reconnects; nothing reached TWS |
| `Error::ConnectionReset` | the connection dropped: a stream or one-shot open at the time, or a write it cut off, which may have reached TWS |

`is_connection_lost()` and `is_unsent()` both return `true` for `Reconnecting`, so code that
branches through `is_connection_lost()` (wait with `wait_connected`, then retry or resubscribe)
needs no change. A `match` on `Error::ConnectionReset` for a request call must also match
`Error::Reconnecting`:

```rust,ignore
// before
match client.submit_order(order_id, &contract, &order) {
    Err(Error::ConnectionReset) => { /* sent or not? query open orders */ }
    // ...
}

// 6.0
match client.submit_order(order_id, &contract, &order) {
    Err(Error::Reconnecting) => { /* not sent: wait_connected, then resend */ }
    Err(Error::ConnectionReset) => { /* may have been sent: query open orders */ }
    // ...
}
```

One-shot requests (`server_time`, `managed_accounts`, `historical_data`, ...) retry on either
error. A last attempt refused after an earlier attempt may have been written still returns
`ConnectionReset`, since the earlier one may have reached TWS. Streams that were open when the
connection dropped still end with `ConnectionReset`. `submit_oca_orders` and `submit_all` return
`Reconnecting` when their first send is refused, and otherwise list a refused order in
`OrdersPartiallySent::not_sent` ([OCA and bracket submits](#submit_oca_orders-takes-the-group-oca-and-bracket-submits-check-every-order-first-and-return-errororderspartiallysent-if-a-send-fails-partway)). Refusals after the reconnect gives up
(`ConnectionFailed`) or after a shutdown (`Shutdown`) are unchanged.

### Stream gaps are `SubscriptionItem::Gap`, not negative-code notices

In 5.x the client reported two of its own events on a subscription as a `SubscriptionItem::Notice`
with a negative code:

- the consumer fell behind its channel and frames were dropped (`SUBSCRIPTION_LAG_CODE`, -6,
  async only)
- `Client::resubscribing` reopened the stream after a reconnect (`TRANSPORT_RECONNECT_CODE`, -8)

These shared a type with TWS's notices and classified as `NoticeCategory::Error`, so an
`is_error()` arm took them for a TWS rejection. In 6.0 they are a new variant,
`SubscriptionItem::Gap(Gap)`, where `Gap` is `Lagged { skipped }` or `Reconnected`. A
`Notice` on a subscription now always comes from TWS (#1370).

```rust,ignore
// 5.x
match item {
    Ok(SubscriptionItem::Data(bar)) => process(bar),
    Ok(SubscriptionItem::Notice(n)) if n.code == TRANSPORT_RECONNECT_CODE => resync(),
    Ok(SubscriptionItem::Notice(n)) if n.code == SUBSCRIPTION_LAG_CODE => resync(),
    Ok(SubscriptionItem::Notice(n)) => log::info!("{n}"),
    Err(e) => return Err(e),
}

// 6.0
use ibapi::subscriptions::Gap; // also in the prelude
match item {
    Ok(SubscriptionItem::Data(bar)) => process(bar),
    Ok(SubscriptionItem::Gap(_)) => resync(), // Reconnected, Lagged, LiveUpdatesLost
    Ok(SubscriptionItem::Notice(n)) => log::info!("{n}"),
    Err(e) => return Err(e),
}
```

`SubscriptionItem` is not `#[non_exhaustive]`, so a match without a wildcard arm stops compiling
until it handles `Gap`. A match with a wildcard arm compiles and sends gaps there.

Readers that assemble a complete result (`collect_to_end_within`, `next_batch` and what is built
on them, such as `contract_details` and account-summary snapshots) returned
`Err(Error::Notice(n))` with `n.code == SUBSCRIPTION_LAG_CODE`. They now return
`Err(Error::Gap(gap))`:

```rust,ignore
// 5.x
Err(Error::Notice(n)) if n.code == SUBSCRIPTION_LAG_CODE => retry(),
// 6.0
Err(Error::Gap(_)) => retry(),
```

Data-only readers (`iter_data`, `next_data`, `filter_data`, `into_data`) drop a gap and log it
at `warn!`, as they dropped the lag and reconnect notices.

`SUBSCRIPTION_LAG_CODE` is removed. The notice stream's reconnect moved to a typed event too; see
[`NoticeEvent`](#notice_stream-yields-noticeevent-the-negative-notice-codes-are-removed).

### `notice_stream` yields `NoticeEvent`; the negative notice codes are removed

`NoticeStream` (`next`, `try_next`, `next_timeout`, `iter`, `stream`) and the stream from
`ClientBuilder::connect_with_notice_stream` now yield `NoticeEvent` instead of `Notice`. TWS's
notices arrive as `NoticeEvent::Notice`. The client's own events, which 5.x sent as notices with
negative codes, have their own variants (#1370):

| 5.x notice code | 6.0 event |
|---|---|
| `HANDSHAKE_UNKNOWN_FRAME_CODE` (-3) | `NoticeEvent::DroppedFrame(DroppedFrame::UnexpectedInHandshake { kind })` |
| `HANDSHAKE_DECODE_FAILURE_CODE` (-4) | `NoticeEvent::DroppedFrame(DroppedFrame::DecodeFailed { kind, error })` |
| `UNKNOWN_MESSAGE_TYPE_CODE` (-5) | `NoticeEvent::DroppedFrame(DroppedFrame::UnknownType { message_id })` |
| `NOTICE_STREAM_LAG_CODE` (-7, async) | `NoticeEvent::Gap(Gap::Lagged { skipped })` |
| `TRANSPORT_RECONNECT_CODE` (-8) | `NoticeEvent::Gap(Gap::Reconnected)` |

The constants are removed, along with `Notice::is_client_synthesized` and
`Notice::is_handshake_synthetic`: every `Notice` now comes from TWS. Delivery is unchanged:
the same conditions are reported at the same points. Each `DroppedFrame` is logged at `warn!`,
including a handshake `DecodeFailed`, which 5.x did not log. The message id in `UnknownType`,
which 5.x put in the notice text, is now a field.

`NoticeEvent` and `DroppedFrame` are not `Serialize`. To serialize the stream, serialize the
`Notice` inside `NoticeEvent::Notice`.

```rust,ignore
// 5.x
for notice in notices.iter() {
    match notice.code {
        TRANSPORT_RECONNECT_CODE => resubscribe(),
        c if c < 0 => log::warn!("client event: {notice}"),
        1101 | 1102 => resync(),
        _ => {}
    }
}

// 6.0
use ibapi::subscriptions::Gap;
use ibapi::notices::NoticeEvent;

for event in notices.iter() {
    match event {
        NoticeEvent::Gap(Gap::Reconnected) => resubscribe(),
        // 5.x sent this to the `c < 0` arm; resyncing is the safe handling (async only).
        NoticeEvent::Gap(Gap::Lagged { .. }) => resync(),
        // `Gap` is `#[non_exhaustive]`. `LiveUpdatesLost` comes only from
        // `Client::resubscribing`, never a notice stream.
        NoticeEvent::Gap(_) => resync(),
        NoticeEvent::DroppedFrame(frame) => log::warn!("client event: {frame}"),
        NoticeEvent::Notice(n) if matches!(n.code, 1101 | 1102) => resync(),
        NoticeEvent::Notice(_) => {}
    }
}
```

`NoticeEvent` and `DroppedFrame` are in `ibapi::subscriptions` and the prelude.

### Request-id one-shots time out by default: 30 s for a lookup, 30 minutes for a download

A one-shot request answered on its own request id now fails with `Error::Timeout` when the
client sets no `ClientBuilder::one_shot_timeout`. In 5.x it waited without a limit, so a request
TWS neither answered nor rejected never returned, and on the blocking client held its thread.
The default bound depends on what the request asks for, on both clients:

- **30 minutes**, historical downloads, which can take minutes: `historical_data(..).fetch()`, the `historical_ticks(..)` terminals (each page of
  `between` / `latest`), `head_timestamp`, `histogram_data`, `historical_schedule(..).fetch()`
  and `historical_news(..).page()`.
- **30 seconds**, lookups: `calculate_option_price`, `calculate_implied_volatility`,
  `matching_symbols`, `smart_components`, `soft_dollar_tiers`, `user_info`, `replace_fa`,
  `config`, `UpdateConfigBuilder::submit`, `display_groups`, `news_article`, `wsh_metadata` and
  `wsh_event_data_by_contract(..).fetch()`.

The 30-minute bound clears the slowest download probed (341 s); the 30-second lookup bound is a
choice, as the lookups weren't timed live. `one_shot_timeout` sets one bound for every kind, so
raising it for a long download also lengthens every lookup's wait.

The one-shots answered without a request id (`server_time`, `managed_accounts`, ...) keep their
30-second bound. `contract_details` is not a one-shot of this kind and still waits without a
limit (#1318).

The clock works as an explicit `one_shot_timeout` did in 5.x: it starts with the call, runs
across a reconnect and its resends, and a request TWS can cancel is cancelled when it runs out.
The new `ClientBuilder::no_one_shot_timeout()` restores the 5.x wait; between it and
`one_shot_timeout`, the last call applies.

```rust,ignore
use std::time::Duration;

// 5.x: no setting; request-id one-shots wait without a limit, the rest 30 s
let client = Client::builder().address("127.0.0.1:4002").client_id(100).connect()?;

// 6.0: the same call bounds downloads at 30 minutes, every other one-shot at 30 s
let client = Client::builder().address("127.0.0.1:4002").client_id(100).connect()?;

// 6.0: the 5.x behavior
let client = Client::builder().address("127.0.0.1:4002").client_id(100).no_one_shot_timeout().connect()?;

// 5.x and 6.0: one bound for every one-shot, unchanged
let client = Client::builder().address("127.0.0.1:4002").client_id(100).one_shot_timeout(Duration::from_secs(120)).connect()?;
```

The compiler catches none of this: no signature changes. A lookup unanswered after 30 s, or a
download after 30 minutes, now returns `Error::Timeout`. Live, the slowest download measured was
341 s, two months of 30-second bars on a continuous future, about a fifth of its default; a year
of 1-minute bars on a continuous future drew no bars and no error in an hour
([wire facts](wire-facts/market-data.md#large-historical-bar-requests-stock-in-seconds-a-continuous-future-year-unanswered-in-an-hour)).
A request TWS neither answers nor rejects, like that one, is what the bound ends. For a download
you expect to run longer, raise the bound with `one_shot_timeout`, which applies to every
one-shot, or remove it with `no_one_shot_timeout`. Code that already sets `one_shot_timeout`
sees no change.

### Error 10089 ends the subscription

5.x treated 10089 ("Requested market data requires additional subscription for API ... Delayed
market data is available") as a data advisory (#677): a `market_data`, `realtime_bars` or
`tick_by_tick` stream yielded it as `SubscriptionItem::Notice` and stayed open. In the probes
(paper account, off-hours) TWS sent nothing after it, whatever the market data type, so the
stream waited forever, and its drop sent a cancel TWS answered with 300 (`docs/wire-facts/market-data.md#market-data-type-and-permission-notices`).

It is now the stream's terminal error, `Err(Error::Notice)` with code 10089, and no cancel is
sent. `Notice::category()` returns `NoticeCategory::Error` for it, `is_informational()` is
`false`, and `DATA_ADVISORY_CODES` no longer lists it. Code that waited for delayed data after
10089 should instead set a delayed market data type (`switch_market_data_type`). For a contract
TWS has delayed data for (MSFT and IBM in the probe), it then sends 10167, which stays an
advisory, before the delayed ticks; for one it has none for (AAPL on the probing account), it
still sends 10089 and the stream ends.

`market_depth` ends on 10089 the same way; it used to stay open after the notice with no rows,
and its drop sent a cancel TWS answered with 310.

### `Gap` is `#[non_exhaustive]`

`subscriptions::Gap` is now `#[non_exhaustive]`. [`Gap::LiveUpdatesLost`](#resubscribing-reopens-historical-bars-that-tws-ended-with-10182-gapliveupdateslost) broke every
exhaustive `match` on `Gap`; the attribute lets a later cause be added without that break. Every
gap calls for the same handling, a resync, so handle the causes you report on and resync in a `_`
arm:

```rust,ignore
use ibapi::subscriptions::{Gap, SubscriptionItem};

// 5.x
match item? {
    SubscriptionItem::Gap(Gap::Reconnected) => reconcile()?,
    SubscriptionItem::Gap(Gap::Lagged { .. }) => resync_all()?,
    // ...
}

// 6.0
match item? {
    SubscriptionItem::Gap(Gap::Reconnected) => reconcile()?,
    SubscriptionItem::Gap(_) => resync_all()?, // Lagged, LiveUpdatesLost, and any later cause
    // ...
}
```

The same applies to `NoticeEvent::Gap` and `Error::Gap`.

### Config vocabulary fields are open enums

Six `config()` fields with a fixed vocabulary in the protobuf comments were `Option<String>`:

| Field | 6.0 type | Variants (wire text) |
|---|---|---|
| `ApiSettings::logging_level` | `Option<LoggingLevel>` | `System`, `Error`, `Warning`, `Info`, `Detail` (`system`, `error`, ...) |
| `ApiSettings::encode_api_messages` | `Option<ApiMessageEncoding>` | `OsCodePage` (`osCodePage`), `Ascii7` (`ascii7`) |
| `ApiSettings::send_instrument_timezone` | `Option<TimeZoneSource>` | `Instrument`, `Operator`, `Utc` (`instrument`, `operator`, `utc`) |
| `LockAndExit::auto_logoff_type` | `Option<AutoLogoffType>` | `Logoff`, `Restart` (`logoff`, `restart`) |
| `LockAndExit::auto_logoff_period` | `Option<AutoLogoffPeriod>` | `Am`, `Pm` (`AM`, `PM`) |
| `MessageSetting::default_action` | `Option<MessageAction>` | `Yes`, `No`, `Hidden` |

All are in `ibapi::config`. Each has an `Unknown(String)` variant: a value the crate doesn't
model is kept as received and written back unchanged by `update_config`. An empty value reads as
`None`, so it isn't written back; whether TWS treats an absent value and an empty one the same on
`update_config` was not probed. `LockAndExit::auto_logoff_time` stays `Option<String>` (`HH:MM`).

```rust,ignore
// 5.x
if settings.logging_level.as_deref() == Some("error") { /* ... */ }
let edit = LockAndExit { auto_logoff_type: Some("restart".into()), ..Default::default() };

// 6.0
use ibapi::config::{AutoLogoffType, LoggingLevel};

if settings.logging_level == Some(LoggingLevel::Error) { /* ... */ }
let edit = LockAndExit { auto_logoff_type: Some(AutoLogoffType::Restart), ..Default::default() };
let text = settings.logging_level.as_ref().map(LoggingLevel::as_str); // the 5.x text
```

The compiler finds every use. The JSON form is the wire text, as before; a stored `""` (5.x JSON
of an empty value) loads as `None`.

### `Subscription::cancel_and_drain` takes a `Duration`

`Subscription::cancel_and_drain` took a deadline: a `std::time::Instant` on the blocking client
and a `tokio::time::Instant` on the async one. It now takes `timeout: std::time::Duration` on
both, as `collect_until` and `collect_to_end_within` do. The outcomes are unchanged ([`cancel_and_drain` errors](#cancel_and_drain-returns-a-failed-cancel-write-as-err)).

```rust,ignore
use std::time::Duration;

// 5.x
let outcome = subscription.cancel_and_drain(Instant::now() + Duration::from_secs(10))?; // blocking, std::time::Instant
let outcome = subscription.cancel_and_drain(Instant::now() + Duration::from_secs(10)).await?; // async, tokio::time::Instant

// 6.0
let outcome = subscription.cancel_and_drain(Duration::from_secs(10))?; // blocking
let outcome = subscription.cancel_and_drain(Duration::from_secs(10)).await?; // async

// 6.0, one deadline shared by several calls
let deadline = Instant::now() + Duration::from_secs(10);
let outcome = first.cancel_and_drain(deadline.saturating_duration_since(Instant::now()))?;
let outcome = second.cancel_and_drain(deadline.saturating_duration_since(Instant::now()))?;
```

Drop `Instant::now() +` from the argument, and the `Instant` import if nothing else uses it. The
compiler finds every call: an `Instant` argument is a type mismatch. Code that passed one deadline
to several drains, or to a drain after other waits, passes the time left instead, as in the last
form (`tokio::time::Instant` has `saturating_duration_since` too); a deadline already past gives
a zero timeout, with the same outcome as a past deadline in 5.x.

The timeout runs from the call. In async that is the first poll of the returned future, so a
future built ahead of its `.await` no longer loses time before it is polled.

### `StartupMessage::Execution` is `StartupMessage::ExecutionData`

The execution variant of `StartupMessage` (passed to `ClientBuilder::startup_callback`) is renamed
to match `PlaceOrder::ExecutionData`, `OrderUpdate::ExecutionData` and `Executions::ExecutionData`.
It still carries an `ExecutionData`.

```rust,ignore
use ibapi::StartupMessage;

// 5.x
if let StartupMessage::Execution(data) = msg { /* data.execution, data.contract */ }

// 6.0
if let StartupMessage::ExecutionData(data) = msg { /* data.execution, data.contract */ }
```

The compiler finds every use of the old name. `StartupMessage` is `#[non_exhaustive]`, so a
`match` already has a `_` arm: an `Execution` arm that is deleted rather than renamed compiles,
and executions then fall to the `_` arm without a report. `StartupMessage` has no serde derive.

### `register_timezone_alias` returns `Result`

`register_timezone_alias(name, iana)` returned `()`. An empty or blank argument was dropped with
a log line, and a target the time zone database does not have (`"America/New_Yrok"`) was stored,
so the gateway name stayed unrecognized and `Error::UnsupportedTimeZone` told you to register the
alias you had just registered. It now returns `Result<(), Error>`: `Error::InvalidArgument` for an
empty or blank argument, or for a target that is not an IANA name, a backward link (`US/Eastern`)
or a Windows registry id, checked before anything is stored. A target is looked up as given, not
through other aliases, as before.

```rust,ignore
// 5.x
ibapi::register_timezone_alias("Some Standard Time", "America/New_York");

// 6.0
ibapi::register_timezone_alias("Some Standard Time", "America/New_York")?;
```

Add `?` or `.expect(..)`. A call used as a statement still compiles, with an `unused_must_use`
warning (an error under `-D warnings`, `#![deny(warnings)]` or `#![deny(unused_must_use)]`). A
call where `()` is expected (the tail of a function or closure that returns `()`, such as a
`for_each` closure) stops compiling. A valid alias registers and resolves as before. Only calls
with an empty argument or an unresolvable target change: such a call is refused where 5.x stored
it (or dropped it with a log line). In 5.x a call with an unresolvable target overwrote any
mapping that already resolved (a built-in such as `EST`, a zone name, an earlier alias for the
same name); that name now keeps resolving.

`IBAPI_TIMEZONE_ALIASES` entries get the same check: an entry with an empty side or an
unresolvable target is logged at warn level and skipped, as malformed entries were. 5.x stored an
entry with an unresolvable target.

### `collect_for` and `collect_until` return a terminal error with the rows

`Subscription::collect_for(timeout)` and `collect_until(timeout, stop)` (async and blocking)
returned a `Vec<T>`. When the stream ended with a terminal error, such as a TWS rejection, they
logged it at `warn!` and returned the rows read so far, so a refused request looked like an empty
or short result. They now return `Result<Vec<T>, CollectError<T>>`. `CollectError` (in
`ibapi::subscriptions` and the prelude) holds the `error` and the `rows` read before it:

| Outcome | 5.x | 6.0 |
|---|---|---|
| `timeout` passes | `rows` | `Ok(rows)` |
| Stream ends, end marker or snapshot end | `rows` | `Ok(rows)` |
| `stop` returns `true` | `rows` | `Ok(rows)` |
| Terminal error (a TWS rejection, `ConnectionReset`, a decode error, ...) | `rows`, error logged | `Err(CollectError { error, rows })` |
| Consumer fell behind, frames dropped (async) | `rows`, lag logged | `Err(CollectError { error: Error::Gap(..), rows })` |
| Transport reconnected (`order_update_stream` only) | collection went on | `Err(CollectError { error: Error::Gap(..), rows })` |

```rust,ignore
// 5.x
let ticks = subscription.collect_for(Duration::from_secs(5));

// 6.0, the rows whatever ended the collection
let ticks = match subscription.collect_for(Duration::from_secs(5)) {
    Ok(ticks) => ticks,
    Err(failed) => {
        log::warn!("{}", failed.error);
        failed.rows
    }
};

// 6.0, in a function returning ibapi::Error: the error, rows dropped
let ticks = subscription.collect_for(Duration::from_secs(5))?;
```

The async client is the same with `.await` after the call: `collect_for(t).await?`.

The compiler finds every call that uses the result as a `Vec` (`len`, indexing, a `for` loop
over its items as `T`, passing it on). It does not catch three forms that still compile:
`collect_for(t).iter().count()` counts the `Result` (1 on `Ok`, 0 on `Err`), not the rows;
printing the result with `{:?}` shows `Ok([..])` or `Err(..)`; a `for row in collect_for(t)`
whose body uses `row` only generically (`{:?}`) runs once with the whole `Vec`, or not at all on
`Err`, and draws the `for_loops_over_fallibles` warning. A call whose result is discarded draws
`unused_must_use`.

## Contracts

### `ComboLegOpenClose` and `MarketDataType` keep unrecognized codes

Both mapped any code they did not model to a unit `Unknown`, losing the value. `ComboLegOpenClose::Unknown` was itself wire code `3`, so a leg TWS reported with code `4` or higher was sent back as `3` when the contract was reused in an order. Both now take the shape the order enums already use (`Liquidity`, `OcaType`, ...):

- **`Unknown` carries the code: `Unknown(i32)`.** `From<i32>` keeps any code outside the table, and the new `From<T> for i32` returns it unchanged. `ComboLegOpenClose` code `3` (IB's "unknown" position) is now `Unknown(3)`. An absent `MarketDataType` decodes as `Unknown(0)`, as before.
- **The variants no longer have explicit discriminants**, so `value as i32` no longer compiles. Use `i32::from(value)`.
- **`switch_market_data_type(MarketDataType::Unknown(n))` sends `n`.** It always sent `0` before.
- **`ToField for ComboLegOpenClose` is removed**: a leftover from the text wire format with no remaining caller.
- **Serde:** both serialize as the wire code; see [wire enums](#wire-enums-serialize-in-their-wire-form).

```rust,ignore
// 5.x
let code = leg.open_close as i32;
if market_data_type == MarketDataType::Unknown { /* ... */ }

// 6.0
let code = i32::from(leg.open_close);
if let MarketDataType::Unknown(code) = market_data_type { /* ... */ }
```

### `Contract::spread` takes the combo symbol

TWS rejects a combo without a symbol with error 321. In 5.x the symbol was an optional
`.symbol(..)` setter, so a combo built without it compiled, built, and failed only when the order
was placed. The symbol is now the argument to `Contract::spread`:

- **`Contract::spread(symbol)` and `SpreadBuilder::new(symbol)`** take it up front.
- **`SpreadBuilder::symbol(..)` and `impl Default for SpreadBuilder` are removed.**
- **`build()` returns `ValidationError::InvalidField` for an empty symbol.** A spread with no
  legs has no `build()` ([compile-time setting checks](#historical_data-and-contractspread-reject-a-missing-or-conflicting-setting-at-compile-time)). `?` in a function returning `Result<_, Error>` converts the error
  to `Error::Validation`.

```rust,ignore
// 5.x
let spread = Contract::spread().symbol("AAPL").vertical(long_call, short_call).build()?;

// 6.0
let spread = Contract::spread("AAPL").vertical(long_call, short_call).build()?;
```

### Fund enums keep unknown values; their fields are `Option`

`FundAssetType` and `FundDistributionPolicyIndicator` read any value they didn't recognize as
`None`, so a new code from TWS looked the same as no value. Now:

- **The `None` variant is removed** from both enums, along with their `Default`.
  `ContractDetails::fund_asset_type` and `fund_distribution_policy_indicator` are `Option<T>`:
  `None` when TWS sends no value.
- **An unrecognized value is `Unknown(String)`**, carrying the raw wire string.
- **`From<&str>` is replaced by `FromStr`** (`"004".parse::<FundAssetType>()`), which rejects
  only an empty string. `as_str()` and `Display` return the wire value (`"004"`, `"Y"`).
- **Serde:** both serialize as the wire string, `Unknown` included ([wire enums](#wire-enums-serialize-in-their-wire-form)). An unset field is
  `null`, so JSON saved by 5.x with `"None"` for either field no longer deserializes.

```rust,ignore
// 5.x
if details.fund_asset_type == FundAssetType::Equity { /* ... */ }
if details.fund_asset_type == FundAssetType::None { /* no value */ }

// 6.0
if details.fund_asset_type == Some(FundAssetType::Equity) { /* ... */ }
if details.fund_asset_type.is_none() { /* no value */ }
```

### `OptionBuilder::build()` returns `Result`

`Contract::call(..)` / `Contract::put(..)` checked the strike in `strike()` and panicked on one that was not positive and finite (zero, negative, NaN or infinite). `strike()` now takes any `f64`, and `build()` checks it, returning `Result<Contract, ValidationError>`: `ValidationError::InvalidPrice(strike)` for a bad strike ([`Error::Validation`](#errorvalidation-replaces-errorinvalidargument-for-bad-input-values)). This is the shape of `SpreadBuilder::build()`. `?` in a function returning `Result<_, Error>` converts it to `Error::Validation`.

```rust,ignore
// 5.x
let option = Contract::call("AAPL").strike(150.0).expires_on(2024, 12, 20).build();

// 6.0
let option = Contract::call("AAPL").strike(150.0).expires_on(2024, 12, 20).build()?;
```

Every option `build()` call gains `?` (or handling of the error); the compiler finds each one where a `Contract` is expected.

After `strike()`, the builder's strike type parameter is `f64`, where it was the validated `Strike`. Code that names the type writes `OptionBuilder<f64, ExpirationDate>`. `Strike::new` returns `Result<Strike, ValidationError>` (`InvalidPrice`) instead of `Result<Strike, String>`; code that compared the error to its message text matches the variant instead.

### `ContractDetails::market_rule_ids` is `Vec<i32>`

`ContractDetails::market_rule_ids` held TWS's comma-separated market rule ids as strings, although `Client::market_rule` takes an `i32`, so each id had to be parsed first. It is now `Vec<i32>`. An absent or empty list is still empty. A `contract_details` reply whose list has an entry that is not an integer now fails with `Error::Parse`, where 5.x kept the text.

```rust,ignore
// 5.x
let rule_id: i32 = details.market_rule_ids.first().and_then(|id| id.parse().ok()).expect("no market rule ids");
let rule = client.market_rule(rule_id)?;

// 6.0
let rule_id = details.market_rule_id("SMART").expect("no market rule for SMART");
let rule = client.market_rule(rule_id)?;
```

Drop the `.parse()` and pass the id directly. The ids are one per entry of `valid_exchanges`, in the same order, and can differ by exchange, so `.first()` is the first valid exchange's rule, not necessarily the one you trade on. `ContractDetails::market_rule_id(exchange)`, new in 6.0, looks it up. The compiler finds every use that treats an id as a string. It does not catch two runtime differences: a non-integer id in a reply is now an `Error::Parse` from `contract_details`, and `ContractDetails` derives `Serialize` / `Deserialize`, so the ids now serialize as numbers and JSON written by 5.x, with string ids, no longer deserializes. The `utoipa` schema is an integer array.

### `last_trade_date_or_contract_month` holds only the date

`contract_details` decoded a future's or option's `last_trade_date_or_contract_month` as TWS sends it, with the last trade time and zone appended (`"20261218 08:30:00 US/Central"`). It now holds the date alone (`"20261218"`), the time goes to `ContractDetails::last_trade_time` (`"08:30:00"`), and the zone is dropped; `ContractDetails::time_zone_id` holds the product's zone. This is what IB's own clients do (`EDecoderUtils.SetLastTradeDate`). Bonds are unchanged.

```rust,ignore
// 5.x
let date = details.contract.last_trade_date_or_contract_month.split_whitespace().next().unwrap_or_default();

// 6.0
let date = &details.contract.last_trade_date_or_contract_month; // Option<Expiry>
let time = &details.last_trade_time;
let zone = &details.time_zone_id;
```

Code that split the field itself can drop that step. The field's type changes too ([`Option<Expiry>` expiry](#contractlast_trade_date_or_contract_month-is-optionexpiry)). For a typed date, `details.contract.last_trade_date` (`Option<time::Date>`) already carries the last trading day of a future or option.

### `Contract::last_trade_date_or_contract_month` is `Option<Expiry>`

The field was a `String` that held `YYYYMMDD` (last trading day) or `YYYYMM` (contract month), and a typo surfaced only as TWS error 200. It is now `Option<Expiry>`:

- `Expiry::Date(ExpirationDate)` and `Expiry::Month(ContractMonth)` for the two forms.
- `Expiry::Unknown(String)` for any other text TWS sends: a bond's `"20430504 16:00 Europe/London"`, or a shape not seen yet. It is sent back to TWS as received. Parsing never produces it; decoding and deserializing do, so a contract in a position or order stream never fails to decode over this field.
- `None` where the field was `""`: stocks, an open futures query.

`ExpirationDate`, `ContractMonth` and `Expiry` gain `FromStr` and `TryFrom<&str>`, which check that the text is a real date or month. Their error type is `ValidationError` (`InvalidDate { value, expected }`, with `value` the text); `?` turns it into `Error::Validation`. `Contract::option` takes an `ExpirationDate` instead of `&str`: it returns a `Contract`, not a `Result`, so it had no way to report a bad string.

```rust,ignore
// 5.x
let contract = Contract { last_trade_date_or_contract_month: "202612".into(), ..Default::default() };
let call = Contract::option("AAPL", "20261218", 150.0, OptionRight::Call);
if details.contract.last_trade_date_or_contract_month.is_empty() { /* none */ }
println!("{}", details.contract.last_trade_date_or_contract_month);

// 6.0
let contract = Contract { last_trade_date_or_contract_month: Some(ContractMonth::new(2026, 12)?.into()), ..Default::default() };
let call = Contract::option("AAPL", ExpirationDate::new(2026, 12, 18)?, 150.0, OptionRight::Call);
if details.contract.last_trade_date_or_contract_month.is_none() { /* none */ }
if let Some(expiry) = &details.contract.last_trade_date_or_contract_month {
    println!("{expiry}"); // Display is the wire text: "20261218"
}
match details.contract.last_trade_date_or_contract_month {
    Some(Expiry::Date(date)) => {}
    Some(Expiry::Month(month)) => {}
    Some(Expiry::Unknown(raw)) => {}
    None => {}
}
```

- `ContractBuilder::last_trade_date_or_contract_month("202612")` still takes a string. `build()` now rejects one that is neither form with `Error::Validation(ValidationError::InvalidDate { .. })`, including the zoned `"20261218 08:30:00 US/Central"` form TWS also accepts (send the date alone). `ContractBuilder::expiry(..)` takes a typed value.
- `""` passed to the string setter still means unset, as in 5.x.
- `Expiry` is not ordered: a month and a date don't compare. To sort or filter contracts by expiry, use `contract.last_trade_date` (`Option<time::Date>`), or compare `ExpirationDate` / `ContractMonth`, which are `Ord` and `Hash`.
- A contract sent as a month comes back from TWS as its last trading day: an order on ES `202612` is echoed as `20261218`. Match on the variant you get, not the one you sent.
- Serialized, the field is the wire string as before (`"20261218"`); an unset field is `null` instead of `""`. Deserializing still reads `""` as `None`, so 5.x JSON loads. Any other text loads as `Expiry::Unknown`, unchecked.
- `Expiry` is in the prelude. The compiler reports every site that reads or writes the field.

### `ExpirationDate::new` and `ContractMonth::new` return `Result`

Both built any value they were given: `ExpirationDate::new(2026, 13, 40)` was sent to TWS as
`20261340` and surfaced only as TWS error 200. They now return `Result<Self, ValidationError>`, with
`ValidationError::InvalidDate` unless the components form a real calendar date (`ExpirationDate`) or
month 1–12 (`ContractMonth`), with a year of at most 9999 ([`Error::Validation`](#errorvalidation-replaces-errorinvalidargument-for-bad-input-values)). `?` in a function returning
`Result<_, ibapi::Error>` converts it. `FromStr` and `TryFrom<&str>` already
checked text this way.

```rust,ignore
// 5.x
let date = ExpirationDate::new(2026, 12, 18);
let es = Contract::futures("ES").expires_in(ContractMonth::new(2026, 12)).build();

// 6.0
let date = ExpirationDate::new(2026, 12, 18)?;
let es = Contract::futures("ES").expires_in(ContractMonth::new(2026, 12)?).build();
```

`OptionBuilder::expires_on(year, month, day)` still chains: `build()`, which already returns
`Result` ([`OptionBuilder::build()` returns `Result`](#optionbuilderbuild-returns-result)), now also returns `ValidationError::InvalidDate { .. }` for a date that isn't real. The
compiler finds every `new` call; it does not find an `expires_on` date that used to pass and now
fails at `build()`. `ExpirationDate::next_friday()`, `third_friday_of_month()` and
`ContractMonth::next_quarter()` are unchanged; `ContractMonth::front()` is removed
([`FuturesBuilder::front_month()` and `ContractMonth::front()` are removed](#futuresbuilderfront_month-and-contractmonthfront-are-removed)).

### `ContractDetails` gains the event-contract fields

`ContractDetails` has three new `String` fields, `event_contract_topic`,
`event_contract_description` and `event_contract_question`, which TWS sends for ForecastEx event
contracts and leaves out for everything else (empty there). Code that reads fields, or builds a
`ContractDetails` with `..Default::default()`, is unaffected. Two forms stop compiling:

- A struct literal that names every field: add the three, or end it with
  `..Default::default()`.
- A destructuring pattern that names every field: add them, or end it with `..`.

Serialized `ContractDetails` JSON from 5.x still deserializes: the three fields default to
empty when absent.

### `OptionChain::expirations` is `Vec<Expiry>`

In live checks of stock, index and futures option chains, TWS sent every expiration as a
`YYYYMMDD` date. The field was `Vec<String>`, so finding the nearest expiration meant parsing or
comparing text. It is now `Vec<Expiry>`: each date is an `Expiry::Date(ExpirationDate)`, which
goes straight into `Contract::option`. A `YYYYMM` entry is an `Expiry::Month` and an empty one
is dropped. Any other text is kept as `Expiry::Unknown`, so a value TWS adds later never ends the
stream. `Expiry` itself has no order, so `expirations.sort()` no longer compiles: take the dates
with `Expiry::date`, which order chronologically.

```rust,ignore
// 5.x
let mut expirations = chain.expirations.clone();
expirations.sort();
let nearest: ExpirationDate = expirations[0].parse()?;

// 6.0
let nearest = chain
    .expirations
    .iter()
    .filter_map(Expiry::date)
    .min(); // None if no dates
let text: Vec<String> = chain.expirations.iter().map(ToString::to_string).collect(); // the 5.x strings
```

The compiler finds every use as a `String`.

### `ContractDetails::under_security_type` is `Option<SecurityType>`

TWS sends the underlying's security type as one of its codes, for example `STK` for a stock
option, `FUT` for a futures option and `IND` for a future on an index. It sends nothing when
the contract has no underlying (a stock or an index). The field was a `String`, empty when TWS
sent nothing. It is now `Option<SecurityType>`, `None` when TWS sends nothing; a code the crate
doesn't model is `SecurityType::Unknown`.

```rust,ignore
// 5.x
if details.under_security_type == "FUT" { /* futures option */ }

// 6.0
if details.underlying_security_type == Some(SecurityType::Future) { /* futures option */ }
let code = details.underlying_security_type.as_ref().map_or("", SecurityType::as_str); // the 5.x text
```

The field is also renamed `underlying_security_type` ([`underlying_` names](#contractdetailsunder_symbol-and-under_security_type-are-underlying_symbol-and-underlying_security_type)).

The compiler finds every use as a `String`. It doesn't catch the serialized form:
`ContractDetails` derives `Serialize` / `Deserialize`, and an unset field now serializes as
`null` where it was `""`. A set field is the wire code (`"STK"`, [wire enums](#wire-enums-serialize-in-their-wire-form)) as in 5.x.
5.x `ContractDetails` JSON no longer loads
([`underlying_` names](#contractdetailsunder_symbol-and-under_security_type-are-underlying_symbol-and-underlying_security_type)).

### `ContractDescription::derivative_security_types` is `Vec<SecurityType>`

`matching_symbols` lists the security types of the derivatives on each contract it finds. TWS
sends them as codes (`OPT`, `WAR`, `FUT`, `CFD`, ...), and the field was a `Vec<String>` of that
text. It is now `Vec<SecurityType>`. A code the crate doesn't model is `SecurityType::Unknown`, and
an empty entry is dropped.

```rust,ignore
// 5.x
if description.derivative_security_types.iter().any(|t| t == "OPT") { /* has options */ }
println!("{}", description.derivative_security_types.join(", "));

// 6.0
if description.derivative_security_types.contains(&SecurityType::Option) { /* has options */ }
let codes: Vec<&str> = description.derivative_security_types.iter().map(SecurityType::as_str).collect();
println!("{}", codes.join(", ")); // the 5.x text
```

The compiler finds every use as a `String`. `ContractDescription` doesn't derive `Serialize`,
so there is no serialized form to migrate.

### `SecurityType` gains `StructuredProduct` and `EventContract`

TWS uses `IOPT` for Dutch warrants and structured products and `EC` for event contracts; both
appear among the derivative types `matching_symbols` reports ([`derivative_security_types`](#contractdescriptionderivative_security_types-is-vecsecuritytype)). 5.x decoded them as
`SecurityType::Other("IOPT")` and `Other("EC")`. They are now `SecurityType::StructuredProduct`
and `SecurityType::EventContract`, and they encode back to the same codes.

The compiler finds an exhaustive `match` on `SecurityType` that lacks the new arms. A
comparison or match against `Other("IOPT")` or `Other("EC")` stops compiling, since the catch-all
is now `Unknown` ([`SecurityType::Unknown`](#securitytypeother-is-securitytypeunknown)); renamed to
`Unknown("IOPT")` or `Unknown("EC")`, it compiles and never matches. Serialized, `SecurityType`
is the wire code ([wire enums](#wire-enums-serialize-in-their-wire-form)), so a `Contract` with
one of these types writes `"IOPT"` or `"EC"` and reads back as the new variant.

### `Contract::security_type` is `Option<SecurityType>`; `SecurityType` has no `Default`

An unset security type had two spellings. A `Contract` built without one, by
`Contract::default()` or by a `ContractBuilder` with no `.security_type(..)`, held
`SecurityType::Stock`, the enum's `Default`, and sent `STK`. A contract TWS sent without a
`secType` decoded as `SecurityType::Other("")`. Both are now `None`, as for
`ContractDetails::underlying_security_type` ([`under_security_type`](#contractdetailsunder_security_type-is-optionsecuritytype)). `SecurityType` no longer implements `Default`.

```rust,ignore
// 5.x
if contract.security_type == SecurityType::Option { /* ... */ }
let contract = Contract { security_type: SecurityType::Future, ..Default::default() };
let code = contract.security_type.as_str();

// 6.0
if contract.security_type == Some(SecurityType::Option) { /* ... */ }
let contract = Contract { security_type: Some(SecurityType::Future), ..Default::default() };
let code = contract.security_type.as_ref().map_or("", SecurityType::as_str);
```

The typed entry points (`Contract::stock`, `Contract::call`, `Contract::futures`, ...) set the
type as before. The compiler finds every comparison and struct-literal field. It doesn't find
code that relied on the `Stock` default:

- A `ContractBuilder` chain without `.security_type(..)` that names the contract by symbol or
  local symbol now fails at `build()` with `Error::InvalidArgument`, since TWS would reject it
  with error 321 ("Please enter a valid security type"). Set the type, or use `Contract::stock`.
  A chain identified by `contract_id`, or by `security_id_type` plus `security_id`, still builds
  without a type and sends none: TWS resolves those contracts from the id (live, server 226).
- A struct literal that leaves `security_type` to `..Default::default()` now sends no `secType`.
  For a lookup by symbol, TWS answers with error 321 where 5.x found the stock.

`ContractBuilder::build` also accepts a contract identified only by `security_id_type` plus
`security_id`, which 5.x rejected for lacking a symbol.

`SecurityType::default()` and `unwrap_or_default()` on an `Option<SecurityType>` no longer
compile. Write `SecurityType::Stock` where that was the intent.

`Contract` derives `Serialize` / `Deserialize`. An unset field serializes as `null`. A set field
is the wire code (`"STK"`, [wire enums](#wire-enums-serialize-in-their-wire-form)) as in 5.x, so 5.x JSON with a code still deserializes; one with
`""` doesn't.

### `Contract::index` returns an `IndexBuilder` that requires the exchange; `index` and `option` take `impl Into<Symbol>`

`Contract::index(symbol)` returned a finished `Contract` with an exchange and currency picked
from the symbol: CBOE/USD for SPX, NDX, DJI and RUT, EUREX/EUR for DAX, LSE/GBP for FTSE, and
SMART/USD for any other symbol. Probed, only SPX and DAX resolved with those values; NDX, DJI,
RUT, FTSE and VIX drew error 200 ("No security definition has been found for the request")
([wire facts](wire-facts/contracts.md#index-exchanges-that-resolve)).

It now returns `IndexBuilder`, with no exchange table. `on_exchange(..)` is required before
`build()`, and `build()` returns `Contract`. `in_currency(..)` is optional and the currency is
unset by default. Probed with six indices on their exchanges, an unset currency gave the same
results as the index's own currency for `contract_details`, `historical_data`, `head_timestamp`,
`historical_ticks` and delayed `market_data`, and a different currency (SPX with EUR, DAX with
USD) drew 200 on each of them. `realtime_bars` and live market data are not settled: the paper
account had no permission for them, and both forms drew the same permission errors.

| 5.x | 6.0 |
|---|---|
| `Contract::index(symbol: &str) -> Contract` | `Contract::index(symbol: impl Into<Symbol>) -> IndexBuilder` |
| `Contract::option(symbol: &str, ..) -> Contract` | `Contract::option(symbol: impl Into<Symbol>, ..) -> Contract` |

```rust,ignore
// 5.x
let spx = Contract::index("SPX");  // CBOE, USD
let vix = Contract::index("VIX");  // SMART, USD: error 200 at TWS

// 6.0
let spx = Contract::index("SPX").on_exchange("CBOE").build();  // currency unset
let vix = Contract::index("VIX").on_exchange("CBOE").build();
let dax = Contract::index("DAX").on_exchange("EUREX").in_currency("EUR").build();
let spx = Contract::index("SPX").build();  // doesn't compile: no exchange
```

The compiler catches a call that uses the result as a `Contract` (E0308 or E0609) and a
`build()` without `on_exchange` (E0599). It does not catch:

- An exchange copied from the 5.x table. `on_exchange("CBOE")` for NDX, DJI or RUT still draws
  200; NDX is on NASDAQ and RUT on RUSSELL. DJI and FTSE resolve under other symbols: the Dow
  as INDU on CME (or DJX on CBOE), the FTSE 100 as Z on ICEEU (wire facts above).
- The currency. A built index has `currency` `""`, not `"USD"` / `"EUR"` / `"GBP"`; code that
  reads `contract.currency` from it sees the empty string. Call `in_currency(..)` to set it, or
  read the currency from `contract_details`.
- The requests. Without `in_currency(..)`, a request for the index goes out with no currency
  where 5.x sent one. For the requests probed the results matched (above). For `realtime_bars`
  and live market data that is not settled; `in_currency(..)` with the index's own currency
  sends what 5.x sent for SPX and DAX.

`Contract::option` with a `&str`, `String` or `&String` symbol compiles unchanged; it now also
takes a `Symbol`.

### `contracts::MAX_BUFFER_LIMIT` is removed

Deprecated since 5.1.0. Use `subscriptions::MAX_BUFFER_LIMIT`, the same value, which applies to
every builder with `buffer_limit`:

```rust,ignore
// 5.x
use ibapi::contracts::MAX_BUFFER_LIMIT;

// 6.0
use ibapi::subscriptions::MAX_BUFFER_LIMIT;
```

### `ContractDetails` and `TickRequestParameters` gain the precision fields

`ContractDetails` has three new `Option<f64>` fields, IBKR's `minAlgoSize`, `lastPricePrecision`
and `lastSizePrecision`, and `TickRequestParameters` the last two. TWS sent them, and the client
dropped them. As with [event-contract fields](#contractdetails-gains-the-event-contract-fields), code that reads fields, or builds either type with
`..Default::default()`, is unaffected. Two forms stop compiling:

- A struct literal that names every field: add the three, or end it with
  `..Default::default()`.
- A destructuring pattern that names every field: add them, or end it with `..`.

Serialized `ContractDetails` JSON from 5.x still deserializes: the three fields default to
`None` when absent. `TickRequestParameters` had no serde derive in 5.x, so it has no 5.x JSON
to migrate.

### `cancel_contract_details` and `contracts::Leg` are removed

`Client::cancel_contract_details(request_id)` (sync and async) was the only cancel on `Client`
that took a request id. Dropping a `contract_details(..).subscribe()` subscription before its end sends
the same cancel (server 215 and later; below that, TWS has no cancel for it and nothing is
sent), and `cancel_and_drain` sends it and waits for TWS to finish.
`ContractDetailsBuilder::request_id()` stays, like `OptionChainBuilder::request_id()`, for
logging or matching the id before the request is sent.

```rust,ignore
// 5.x
let request = client.contract_details_stream(&contract);
let request_id = request.request_id();
let subscription = request.subscribe()?;
// ...
client.cancel_contract_details(request_id)?;

// 6.0
let subscription = client.contract_details(&contract).subscribe()?;
// ...
drop(subscription); // or subscription.cancel_and_drain(..) to wait for TWS
```

`contracts::Leg`, `SpreadBuilder`'s internal leg record, is crate-private. It had no public
fields or constructor, so only code that named the type is affected; build legs with
`SpreadBuilder::add_leg`.

### `ContractDetails` and `OptionComputation` field renames

| 5.x | 6.0 |
|---|---|
| `ContractDetails::putable` | `ContractDetails::puttable` |
| `ContractDetails::under_contract_id` | `ContractDetails::underlying_contract_id` |
| `OptionComputation::field` | `OptionComputation::tick_type` |

`puttable` is the protobuf field's spelling ([Bool fields keep the protobuf `is_` prefix](#bool-fields-keep-the-protobuf-is_-prefix)). `underlying_contract_id` matches
`OptionChain::underlying_contract_id`, which holds the same id, and `tick_type` matches every
other market-data field holding a `TickType`. Types and values are unchanged.

```rust,ignore
// 5.x
if details.putable { /* ... */ }
let underlying = details.under_contract_id;
match computation.field { TickType::ModelOption => { /* ... */ } _ => {} }

// 6.0
if details.puttable { /* ... */ }
let underlying = details.underlying_contract_id;
match computation.tick_type { TickType::ModelOption => { /* ... */ } _ => {} }
```

The compiler finds every use. It does not catch the serialized form: `ContractDetails` derives
`Serialize` / `Deserialize`, so its JSON keys are now `puttable` and `underlying_contract_id`,
and JSON written by 5.x no longer deserializes. `OptionComputation` has no serde derive. Both
types' `utoipa` schemas rename the properties (`OptionComputation`'s `field` is `tick_type`).

### `ContractDetails::contract_month` and `real_expiration_date` are `Option<Expiry>`

Both were `String`, empty for a stock. They are `Option<Expiry>`, the type of
`Contract::last_trade_date_or_contract_month`: `contract_month` holds `Expiry::Month` (`YYYYMM`)
and `real_expiration_date` `Expiry::Date` (`YYYYMMDD`) on every derivative row checked live, and
both are `None` for a stock (`docs/wire-facts/contracts.md#contract-details-date-fields`). Text in
another form decodes as `Expiry::Unknown` rather than failing the response.

```rust,ignore
// 5.x
let month = details.contract_month.clone();                   // "202701"
let expires: Date = Date::parse(&details.real_expiration_date, format)?;

// 6.0
let month = details.contract_month.as_ref().and_then(Expiry::month);        // Option<ContractMonth>
let expires = details.real_expiration_date.as_ref().and_then(Expiry::date); // Option<ExpirationDate>
let text = details.contract_month.as_ref().map(ToString::to_string).unwrap_or_default(); // the 5.x text
```

`contract_month` is not always the expiry's month: CL `CLF7` has `contract_month` `202701` and
`real_expiration_date` `20261221`. The compiler finds every use. `ContractDetails` JSON keeps the
wire text, and 5.x JSON with `""` loads as `None`. An unset field now serializes as `null`
where it was `""`.

### `Contract::strike` is `Option<f64>`

The field was an `f64` with `0.0` for "no strike": the client left a `0.0` out of a request, and
read a contract TWS sent without a strike as `0.0`. It is now `Option<f64>`, `None` when unset
(a stock, a query for every strike), like `right` and `last_trade_date_or_contract_month`. TWS
sends `0.0` on a contract with no strike
([wire facts](wire-facts/contracts.md#strike-on-non-option-contracts)), so a `0.0` from TWS
decodes to `None`, as a missing strike does.

```rust,ignore
// 5.x
let call = Contract { strike: 150.0, ..contract };
let every_strike = Contract { strike: 0.0, ..contract };
if details.contract.strike == 0.0 { /* no strike */ }
println!("{}", details.contract.strike);

// 6.0
let call = Contract { strike: Some(150.0), ..contract };
let every_strike = Contract { strike: None, ..contract };
if details.contract.strike.is_none() { /* no strike */ }
if let Some(strike) = details.contract.strike {
    println!("{strike}");
}
```

`Contract::option(..)`, `Contract::call(..).strike(..)`, `Contract::put(..).strike(..)` and
`ContractBuilder::strike(..)` still take an `f64`, and a `0.0` there still means unset:
`Contract::option` and `ContractBuilder::build()` store it as `None`, and the request sends no
strike. The query for every strike of an expiry is unchanged, apart from the `.fetch()` that
[`contract_details` returns a builder](#contract_details-returns-a-builder-contract_details_stream-is-removed)
adds:

```rust,ignore
// 6.0
let calls = client.contract_details(&Contract::option("SPY", expiration, 0.0, OptionRight::Call)).fetch()?;
```

A struct literal or assignment with `strike: Some(0.0)` is sent the same way, as no strike: an
explicit strike of `0.0` matches no contract
([wire facts](wire-facts/contracts.md#an-explicit-strike-00-matches-no-contract)).

The compiler finds every read or write of the field as an `f64`; the wire is unchanged. A
serialized `Contract` writes `null` for an unset strike where it wrote `0.0`. Deserializing
reads `0.0`, `null` and a missing key as `None`, so 5.x JSON loads. The `utoipa` schema is a
nullable number.

### `ContractBuilder::stock` and its siblings are removed; `symbol`, `exchange` and `currency` take newtypes

`ContractBuilder::stock`, `option`, `futures`, `continuous_futures` and `crypto` took
`(symbol, exchange, currency)` as three arguments of one generic type, so
`ContractBuilder::stock("AAPL", "USD", "SMART")`, with exchange and currency swapped,
compiled. They are removed. Use the typed entry points, which name the exchange and currency in
`on_exchange(..)` and `in_currency(..)` and default both:

| 5.x | 6.0 | Defaults |
|---|---|---|
| `ContractBuilder::stock(sym, ex, cur)` | `Contract::stock(sym).on_exchange(ex).in_currency(cur)` | `SMART`, `USD` |
| `ContractBuilder::option(sym, ex, cur)` | `Contract::call(sym)` / `Contract::put(sym)`, then `.strike(..)`, `.expires_on(..)`, `.on_exchange(ex)`, `.in_currency(cur)` | `SMART`, `USD`, multiplier `100` |
| `ContractBuilder::futures(sym, ex, cur)` | `Contract::futures(sym).expires_in(month)` (or `.any_month()`), `.on_exchange(ex)`, `.in_currency(cur)` | `CME`, `USD` |
| `ContractBuilder::continuous_futures(sym, ex, cur)` | `Contract::continuous_futures(sym).on_exchange(ex).in_currency(cur)` | `CME`, `USD` |
| `ContractBuilder::crypto(sym, ex, cur)` | `Contract::crypto(sym).on_exchange(ex).in_currency(cur)` | `PAXOS`, `USD` |

```rust,ignore
// 5.x
let aapl = ContractBuilder::stock("AAPL", "SMART", "USD").build()?;
let call = ContractBuilder::option("AAPL", "SMART", "USD")
    .strike(150.0)
    .right(OptionRight::Call)
    .last_trade_date_or_contract_month("20261218")
    .build()?;
let es = ContractBuilder::futures("ES", "CME", "USD")
    .last_trade_date_or_contract_month("202612")
    .build()?;
let es_cont = ContractBuilder::continuous_futures("ES", "CME", "USD").build()?;
let btc = ContractBuilder::crypto("BTC", "PAXOS", "USD").build()?;

// 6.0
let aapl = Contract::stock("AAPL").build();
let call = Contract::call("AAPL").strike(150.0).expires_on(2026, 12, 18).build()?;
let es = Contract::futures("ES").expires_in(ContractMonth::new(2026, 12)?).build();
let es_cont = Contract::continuous_futures("ES").build();
let btc = Contract::crypto("BTC").build();
```

Each builds the same `Contract` as the 5.x line except for an option's multiplier, which is
`Some(100.0)` where the 5.x constructor left it empty unless `.multiplier(..)` set it (see
[`Contract::multiplier` is `Option<f64>`](#contractmultiplier-is-optionf64)). Set
`.multiplier(..)` on the option builder for another value.

At the call site, `build()` cannot fail for stocks, futures, continuous futures and crypto, so
drop the `?`. The option builder's `build()` returns `Result<Contract, ValidationError>`, which
`?` converts to `Error::Validation`.

For a setter the typed builders lack (`contract_id`, `description`, a `YYYYMMDD` futures
expiry, ...), spell out the chain the constructor ran:

```rust,ignore
let aapl = ContractBuilder::new()
    .symbol("AAPL")
    .security_type(SecurityType::Stock)
    .exchange("SMART")
    .currency("USD")
    .description("Apple Inc.")
    .build()?;
```

`ContractBuilder::symbol`, `exchange`, `primary_exchange` and `currency` take
`impl Into<Symbol>`, `impl Into<Exchange>` and `impl Into<Currency>` instead of
`impl Into<String>`, as the typed builders do. `&str`, `String` and `&String` still compile,
and the newtypes, owned or borrowed, now do too; another
`Into<String>` type, such as `Cow<str>`, needs `.into_owned()` or `.to_string()`. The wire is
unchanged.

### `contract_details` returns a builder; `contract_details_stream` is removed

Contract details had two entry points: `contract_details(&contract)` collected every row into a
`Vec`, and `contract_details_stream(&contract)` returned a `ContractDetailsBuilder` to stream
them. `contract_details` now returns the `ContractDetailsBuilder`, with `fetch()` for the
collected rows and `subscribe()` for the stream, the shape `option_chain`, `historical_data`
and `wsh_event_data_by_contract` already have. `contract_details_stream` is removed.

`fetch()` behaves as `contract_details` did: it sends once, waits for TWS's end marker with no
time bound, and returns the same rows and errors. `subscribe()`, `request_id()` and
`buffer_limit(..)` are unchanged.

```rust,ignore
// 5.x
let details = client.contract_details(&contract)?;
let subscription = client.contract_details_stream(&contract).subscribe()?;

// 6.0
let details = client.contract_details(&contract).fetch()?;
let subscription = client.contract_details(&contract).subscribe()?;
```

On the async client, add `.fetch().await` where `.await` was. The compiler finds every site: a
`Vec` method or `?` on the builder does not compile, and an unused builder warns through
`#[must_use]`.

### Contract builders drop the symbol type parameter

`StockBuilder`, `OptionBuilder`, `FuturesBuilder` and `ContinuousFuturesBuilder` had a type
parameter for the symbol, but every way to get one of them (`Contract::stock`, `call`, `put`,
`futures`, `continuous_futures` and the builders' own `new`, `call` and `put`) takes the symbol,
so it was always `Symbol`. The parameter is removed. The strike, expiry and month parameters
are unchanged.

| 5.x type after `Contract::..` | 6.0 type after `Contract::..` |
|---|---|
| `StockBuilder<Symbol>` | `StockBuilder` |
| `OptionBuilder<Symbol, Missing, Missing>` | `OptionBuilder<Missing, Missing>` |
| `FuturesBuilder<Symbol, Missing>` | `FuturesBuilder<Missing>` |
| `ContinuousFuturesBuilder<Symbol>` | `ContinuousFuturesBuilder` |

```rust,ignore
// 5.x
fn cboe_call(symbol: &str) -> OptionBuilder<Symbol, Missing, Missing> {
    Contract::call(symbol).on_exchange("CBOE")
}

// 6.0
fn cboe_call(symbol: &str) -> OptionBuilder<Missing, Missing> {
    Contract::call(symbol).on_exchange("CBOE")
}
```

Method chains compile unchanged and build the same `Contract`. A full type such as
`OptionBuilder<Symbol, Missing, Missing>` fails with a wrong-number-of-arguments error, and a
`Symbol` import used only for that argument becomes unused. A short form that relied on the
defaults, such as `OptionBuilder<Symbol>` or `FuturesBuilder<Symbol>`, still parses but reads
`Symbol` as the strike or month, and fails as a type mismatch where a builder is assigned,
returned or passed.

### `SecurityType::Other` is `SecurityType::Unknown`

`SecurityType` keeps a security type code the crate doesn't model in its catch-all variant. That
variant was `Other(String)`; it is now `Unknown(String)`, the name every other open wire enum
uses for it (`OrderType::Unknown`, `SecurityIdType::Unknown`, ...). It holds the same raw code
and is sent back to TWS unchanged.

```rust,ignore
// 5.x
if let SecurityType::Other(code) = &security_type { println!("unmodeled: {code}"); }
let security_type = SecurityType::Other("XYZ".into());

// 6.0
if let SecurityType::Unknown(code) = &security_type { println!("unmodeled: {code}"); }
let security_type = SecurityType::Unknown("XYZ".into());
```

The compiler finds every `SecurityType::Other`. A `match` with a wildcard arm and no `Other`
arm compiles unchanged and behaves as before. Serialized, the rename changes nothing:
`SecurityType` is its wire string ([wire enums](#wire-enums-serialize-in-their-wire-form)), so
`Unknown("XYZ")` writes `"XYZ"` (5.x wrote `{"Other":"XYZ"}`, covered there), and the `utoipa`
schema is a string. `Display` and `as_str()` are unchanged; only `Debug` output reads
`Unknown("XYZ")` where it read `Other("XYZ")`.

### `OptionChainBuilder::exchange` is `futures_option_chain`

The option-chain `exchange` setter is removed. It set TWS's `futFopExchange`, which a futures
underlying requires (TWS answers 321 "Missing exchange for security type FUT" without it) and a
stock underlying must leave unset (a named exchange, `SMART` included, returns no chain). A
futures chain now has its own entry point that takes the exchange, and `option_chain` never sends
one. The exchange takes the same types as before (`&str`, `String`, `&String`, `Exchange`,
`&Exchange`), and the request sent is the same.

```rust,ignore
// 5.x
let subscription = client.option_chain("ES", SecurityType::Future, es_contract_id).exchange("CME").subscribe()?;

// 6.0
let subscription = client.futures_option_chain("ES", es_contract_id, "CME").subscribe()?;
```

The compiler finds every `.exchange(..)` call. A stock underlying that called it got no chain;
drop the call.

`option_chain` with `SecurityType::Future` now returns `Error::InvalidArgument` from
`subscribe()` and `fetch()` themselves, with nothing sent. It used to send, `subscribe()`
returned `Ok`, and TWS's 321 "Missing exchange for security type FUT" arrived in the stream as an
`Error::Notice`. Move that handling to the `subscribe()` call, or switch to `futures_option_chain`.
An empty exchange there (`""`), which TWS rejects the same way, is `Error::Validation`. See
[wire facts](wire-facts/contracts.md#option-chain-futfopexchange-required-for-futures-empty-chain-for-stocks).

### `FuturesBuilder::front_month()` and `ContractMonth::front()` are removed

`FuturesBuilder::front_month()` and `ContractMonth::front()` picked a month from today's date:
the current month through the 15th, then the next. That month often has no live contract. ES
lists only March, June, September and December, so on about two days in three it named an
unlisted month (TWS error 200). CL's contracts expire the month before their contract month, so
on 2026-12-02 it named December, already expired (error 200). Both are removed.

```rust,ignore
// 5.x
let es = Contract::futures("ES").front_month().build();

// 6.0, a quarterly product: the next March, June, September or December
let es = Contract::futures("ES").next_quarter().build();

// 6.0, any product: the contract IB treats as the front month
let cl = client
    .front_month(&Contract::continuous_futures("CL").on_exchange("NYMEX").build())
    .await?
    .contract;
```

`next_quarter()` still picks from the date alone and doesn't check the month is listed.
`Client::front_month` follows IB's roll, which can be later than the earliest listing: on
2026-12-02 it returned GCG7 and ZNH7 while GCZ6 and ZNZ6 were still listed. To roll by your
own rule, list every month with `Contract::futures(..).any_month()` and `contract_details`.

### `Contract::multiplier` is `Option<f64>`

The field was a `String`, `""` when unset, over a request field TWS reads as a number. The client
parsed the text when it sent a request, and left text that did not parse (`"100x"`, `"1,000"`,
`" 50"`) out of the request without an error. It is now `Option<f64>`, `None` when unset, like
`strike`. A contract TWS sends without a multiplier (stocks, bonds, crypto, indexes) decodes to
`None`, as it decoded to `""`. Fractional values exist: MBT and MET use `0.1`
([wire facts](wire-facts/contracts.md#multiplier-is-fractional-mbt-and-met-use-01)).

`ContractBuilder::multiplier` takes `impl Into<f64>` instead of `impl Into<String>`, as the
option, futures and continuous futures builders already do. `ContractBuilder::build` returns
`ValidationError::InvalidField` for a multiplier that is not positive and finite, as
`OptionBuilder::build` does. `OptionChain::multiplier` stays a
`String` (TWS sends it as text); to copy it into a `Contract`, parse it:
`multiplier: chain.multiplier.parse().ok()`.

```rust,ignore
// 5.x
let fop = Contract { multiplier: "50".to_string(), ..contract };
let es = ContractBuilder::new().symbol("ES").multiplier("50");
if details.contract.multiplier.is_empty() { /* no multiplier */ }
if details.contract.multiplier == "100" { /* ... */ }
println!("{}", details.contract.multiplier);

// 6.0
let fop = Contract { multiplier: Some(50.0), ..contract };
let es = ContractBuilder::new().symbol("ES").multiplier(50);
if details.contract.multiplier.is_none() { /* no multiplier */ }
if details.contract.multiplier == Some(100.0) { /* ... */ }
if let Some(multiplier) = details.contract.multiplier {
    println!("{multiplier}");
}
```

The compiler finds every read or write of the field as a `String` and every
`ContractBuilder::multiplier` call with text; integer arguments (`.multiplier(50)`) compile. `Debug`
output of a `Contract` shows `Some(100.0)` where it showed `"100"`. The
wire is unchanged for anything that compiles: 5.x text that parsed was sent as the same number,
and `None` sends no multiplier, as `""` did.

A serialized `Contract`, and every type that holds one (positions, orders, executions), writes the
multiplier as a number, or `null` when unset, where it wrote a string (`"100"`, `""`).
Deserializing a human-readable format such as JSON also reads the 5.x string: `""` as `None` and
numeric text as the number, so 5.x JSON loads; text that is not a number fails to load. The
`utoipa` schema is a nullable number.

### `ContractDetails::under_symbol` and `under_security_type` are `underlying_symbol` and `underlying_security_type`

`ContractDetails::under_symbol` is `underlying_symbol` and `under_security_type` is
`underlying_security_type`, the prefix of `ContractDetails::underlying_contract_id`
([field renames](#contractdetails-and-optioncomputation-field-renames)) and
`OptionChain::underlying_contract_id`. Types and values are unchanged.

```rust,ignore
// 5.x
println!("{} {}", details.under_symbol, details.under_security_type);

// 6.0
println!("{} {:?}", details.underlying_symbol, details.underlying_security_type);
```

The compiler finds every use. It doesn't catch the serialized form: `ContractDetails` derives
`Serialize` / `Deserialize`, so its JSON keys are now `underlying_symbol` and
`underlying_security_type`, with no alias for the old ones, as for `underlying_contract_id`.
JSON written by 5.x already fails to load (it has no `underlying_contract_id`). The `utoipa`
schema renames both properties.

## Orders and executions

### `CommissionReport` is now `CommissionAndFeesReport`

IBKR renamed commissions to "commissions and fees" (C# `CommissionAndFeesReport`, proto
`CommissionAndFeesReport`), so the public names follow. The data and the wire are unchanged.
The renames also cover the what-if commission fields on `OrderState` and the message-type
variant.

| 5.x | 6.0 |
|---|---|
| `orders::CommissionReport` | `orders::CommissionAndFeesReport` |
| `CommissionReport::commission` | `CommissionAndFeesReport::commission_and_fees` |
| `PlaceOrder::CommissionReport(..)` | `PlaceOrder::CommissionAndFeesReport(..)` |
| `OrderUpdate::CommissionReport(..)` | `OrderUpdate::CommissionAndFeesReport(..)` |
| `Executions::CommissionReport(..)` | `Executions::CommissionAndFeesReport(..)` |
| `IncomingMessages::CommissionsReport` | `IncomingMessages::CommissionsAndFeesReport` |
| `OrderState::commission` | `OrderState::commission_and_fees` |
| `OrderState::minimum_commission` | `OrderState::min_commission_and_fees` |
| `OrderState::maximum_commission` | `OrderState::max_commission_and_fees` |
| `OrderState::commission_currency` | `OrderState::commission_and_fees_currency` |

```rust,ignore
// 5.x
Ok(OrderUpdate::CommissionReport(report)) => println!("{}", report.commission),
let cost = order_state.commission;

// 6.0
Ok(OrderUpdate::CommissionAndFeesReport(report)) => println!("{}", report.commission_and_fees),
let cost = order_state.commission_and_fees;
```

There's no deprecated `CommissionReport` alias. A type alias would keep only `use` lines
compiling, while every match arm and field read changes anyway. Pairing a report with its
execution by `execution_id` is unchanged.

### Condition builders require a comparison before `build()`

`PriceConditionBuilder`, `TimeConditionBuilder`, `MarginConditionBuilder`, `VolumeConditionBuilder` and `PercentChangeConditionBuilder` panicked in `build()` when neither `greater_than()` nor `less_than()` had been called. They are now typestate builders: `build()`, and the `From<..> for OrderCondition` conversion that `OrderBuilder::condition`, `and_condition` and `or_condition` use, exist only after a comparison. A missing comparison is a compile error rather than a panic.

Code that sets a comparison before building compiles unchanged, through the builders and through the helpers in `orders::builder` (`price()`, `time()`, `margin()`, `volume()`, `percent_change()`):

```rust,ignore
let condition = price(265598, "SMART").greater_than(150.0).build(); // 5.x and 6.0
let condition = price(265598, "SMART").build();                     // 5.x: panicked; 6.0: does not compile
```

Each builder now takes a type parameter for its threshold, `Missing` until a comparison sets it ([`Missing` moves to `ibapi::builder`](#missing-moves-to-ibapibuilder)): `PriceConditionBuilder<f64>`, `TimeConditionBuilder<String>`, `MarginConditionBuilder<i32>`, `VolumeConditionBuilder<i32>`, `PercentChangeConditionBuilder<f64>`. Code that names a builder's type after the comparison writes it with the parameter; the bare name means the state before one.

`greater_than()` and `less_than()` can be called once per builder. A second call, which used to replace the first, no longer compiles.

### `Order::fa_profile`, `basis_points` and `basis_points_type` are removed

All three are text-protocol fields: `faProfile` went out in the text `placeOrder` until IB desupported FA profiles at server 177, and `basisPoints` / `basisPointsType` came back in the text `openOrder` for EFP orders ("download only" in IB's client). IB's protobuf `Order` message, the only shape the crate has spoken since 3.0, has no field for any of them, so nothing has sent or read them since. They are removed. Deleting an assignment changes nothing TWS sees. For a Financial Advisor allocation, use `fa_group` and `fa_method`, which are transmitted.

```rust,ignore
// 5.x
let order = Order {
    fa_group: "Group1".to_owned(),
    fa_profile: "Profile1".to_owned(),    // no longer sent
    ..Order::default()
};

// 6.0
let order = Order {
    fa_group: "Group1".to_owned(),
    ..Order::default()
};
```

The compiler finds every use of the three fields. It does not catch the serialized form: a serialized `Order` no longer has the `fa_profile`, `basis_points` and `basis_points_type` keys. `Order` does not use `deny_unknown_fields`, so an `Order` serialized by 5.x still deserializes and the three keys are ignored.

### `Order::use_price_mgmt_algo` and `route_marketable_to_bbo` are `Option<bool>`

Both fields were `bool`. The order sent `true` as `1` and `false` as nothing, which leaves the TWS default in place, so a caller could not turn either feature off; an open order TWS reported with `0` (explicitly off) read as `false`, the same as unset. They are now `Option<bool>`: `None` sends nothing, `Some(false)` sends `0`, `Some(true)` sends `1`. An open order decodes absent / `0` / `1` the same way; TWS (server 226) sends both fields on every open order, so a read is `Some(false)` or `Some(true)`, and an order placed with `None` reads back `Some(false)` when the default is off.

```rust,ignore
// 5.x
order.use_price_mgmt_algo = true;
order.route_marketable_to_bbo = false; // could only mean "leave the TWS default"

// 6.0
order.use_price_mgmt_algo = Some(true);
order.route_marketable_to_bbo = None; // leave the TWS default
order.route_marketable_to_bbo = Some(false); // turn it off
```

Replace `true` with `Some(true)` and `false` with `None`, and use `Some(false)` where the feature must be off. The compiler finds every use of the two fields as `bool`.

The compiler does not catch two things. `route_marketable_to_bbo: Some(false)` is sent, so it needs server version 217 (`ADDITIONAL_ORDER_PARAMS_2`), as `Some(true)` always did; against an older server the order now fails with `Error::ServerVersion` where `false` used to pass. `Order` derives `Serialize` / `Deserialize`, and an unset field now serializes as `null`; JSON written by 5.x, which has `true` or `false`, still deserializes, as `Some(true)` or `Some(false)`, so a stored `false` that meant "leave the default" now sends `0`.

### `exercise_options` yields `PlaceOrder`; `ExerciseOptions` is removed

TWS reports an exercise as an order on the option, so an `exercise_options` subscription now yields `PlaceOrder`, the item type of `place_order`, and `ExerciseOptions` is gone. The subscription also yields the exercise's two executions (on the underlying and on the option) as `PlaceOrder::ExecutionData`, each with `Execution::option_exercise_type` set; they were dropped before. TWS sends no commission report for them.

```rust,ignore
// 5.x
match item {
    SubscriptionItem::Data(ExerciseOptions::OpenOrder(order)) => {}
    SubscriptionItem::Data(ExerciseOptions::OrderStatus(status)) => {}
    SubscriptionItem::Notice(notice) => {}
}

// 6.0
match item {
    SubscriptionItem::Data(PlaceOrder::OpenOrder(order)) => {}
    SubscriptionItem::Data(PlaceOrder::OrderStatus(status)) => {}
    SubscriptionItem::Data(PlaceOrder::ExecutionData(data)) => {
        // data.execution.option_exercise_type is Exercise, Lapse, ...
    }
    SubscriptionItem::Data(PlaceOrder::CommissionAndFeesReport(_)) => {}
    SubscriptionItem::Notice(notice) => {}
}
```

Rename `ExerciseOptions` to `PlaceOrder` and add the two arms; the compiler reports each site. `ExerciseOptions` derived `PartialEq` and serde; `PlaceOrder` does not, so code that compared or serialized the items compares or serializes the fields it needs instead. The subscription does not end on its own: stop reading after the execution on the option (the `ExecutionData` whose `contract.security_type` is the option's). An open order and a `Filled` status follow it and repeat the fill; the earlier `Filled` status is no end marker, since its `filled` counts the underlying's shares (100 for one contract).

### `cancel_order` takes only the order id

`Client::cancel_order(order_id, manual_order_cancel_time)` (async and blocking) took the manual cancel time as a `&str`. It now takes only the order id and sends an immediate cancel with default `OrderCancel` fields (no manual cancel time, operator ID or manual order indicator), as `cancel_order(id, "")` did. `cancel_order_with(order_id, &OrderCancel)`, new in 6.0, carries the time in `OrderCancel::manual_order_cancel_time`, beside the operator ID and manual order indicator. `global_cancel()` and `global_cancel_with(&OrderCancel)` are unchanged.

```rust,ignore
// 5.x
client.cancel_order(order_id, "")?;
client.cancel_order(order_id, "20260101-15:30:00")?;

// 6.0
use ibapi::orders::OrderCancel;
use time::macros::datetime;

client.cancel_order(order_id)?;
client.cancel_order_with(
    order_id,
    &OrderCancel {
        manual_order_cancel_time: Some(datetime!(2026-01-01 15:30 UTC)),
        ..OrderCancel::default()
    },
)?;
```

The compiler flags every call. `cancel_order(id)` sends the same request as 5.x's `cancel_order(id, "")`; nothing changes on the wire.

### `Order`'s order-type fields are `Option<OrderType>`, not `String`

| Field | 5.x | 6.0 |
|---|---|---|
| `Order::order_type` | `String` (`"LMT"`, `""` unset) | `Option<OrderType>` (`None` unset) |
| `Order::adjusted_order_type` | `String` (`"TRAIL"`, `""` unset) | `Option<OrderType>` |
| `Order::delta_neutral_order_type` | `String` (`"LMT"`, `""` unset) | `Option<OrderType>` |

`Order::order_type` held the TWS order-type code as a `String` while `OrderBuilder::order_type` took the builder's `OrderType` enum, so an order read back from `open_orders()` could only be compared to what was built by its code string; `adjusted_order_type` and `delta_neutral_order_type` held codes from the same set. All three are now `Option<orders::OrderType>` (also at `orders::builder::OrderType`), the enum the builder takes. `Display` and `as_str()` give the code, `s.parse::<OrderType>()` reads one, and a code this version does not list decodes as `OrderType::Unknown(raw)` and is sent back unchanged, so an order read from TWS round-trips. `None` is unset: `Order::default()` holds it, it is sent as no value, as the empty string was, and an absent or empty wire value decodes to it. TWS reports an unset `adjusted_order_type` or `delta_neutral_order_type` as the string `"None"` (see `docs/wire-facts/orders.md`); that decodes to `None` as well, so neither field is ever `Some(Unknown("None"))` on an order read from TWS. `attach_adjustable_stop` writes `Some(OrderType::Stop)`, `Some(OrderType::StopLimit)` or `Some(OrderType::TrailingStop)` where it wrote `"STP"`, `"STP LMT"` or `"TRAIL"`.

Five variants that shared a code with another are removed: `ComboLimit` and `ComboMarket` sent `LMT` / `MKT`, the same as `Limit` / `Market`; `MarketOnOpen`, `LimitOnOpen` and `AtAuction` sent `MKT`, `LMT` and `MTL` and set `TimeInForce::OnOpen` or `Auction`. `.order_type(..)` no longer sets a time in force; `market_on_open()`, `limit_on_open(price)` and `at_auction(price)` set the type and the time in force, as before.

```rust,ignore
let open_order: OrderData = /* from open_orders() */;
let stop: Order = /* from attach_adjustable_stop(..) */;

// 5.x
let order = Order { order_type: "LMT".to_string(), ..Default::default() };
let is_limit = open_order.order.order_type == "LMT";
let code: &str = open_order.order.order_type.as_str();
let adjusts_to_trail = stop.adjusted_order_type == "TRAIL";
let on_open = Order::builder().buy(100).limit(50.0).order_type(OrderType::LimitOnOpen).build()?;

// 6.0
let order = Order { order_type: Some(OrderType::Limit), ..Default::default() };     // Some(..) in literals
let is_limit = open_order.order.order_type == Some(OrderType::Limit);               // compare to Some(..)
let code: &str = open_order.order.order_type.as_ref().map_or("", OrderType::as_str); // as_str() is on OrderType, not Option
let adjusts_to_trail = stop.adjusted_order_type == Some(OrderType::TrailingStop);
let on_open = Order::builder().buy(100).limit_on_open(50.0).build()?;             // LimitOnOpen is removed
```

Wrap the variant in `Some(..)` in struct literals and comparisons (`OrderType::as_str` lists the codes), replace `ComboLimit` / `ComboMarket` with `Limit` / `Market`, and `.order_type(MarketOnOpen | LimitOnOpen | AtAuction)` with `market_on_open()`, `limit_on_open(..)` or `at_auction(..)`. A code the enum does not list is sent as `Some(OrderType::Unknown("SNAP MID".into()))` or `"SNAP MID".parse::<OrderType>()?`; `.order_type(OrderType::Unknown(..))` sends every price set earlier in the chain, unchecked, since the builder can't know which the code takes. The compiler finds every struct literal, assignment and comparison that uses a `String` or `&str` or a bare `OrderType`, every `.as_str()` or `.is_empty()` on the three fields, every use of the five removed variants, and every exhaustive `match` on `OrderType`, which needs an `Unknown(_)` arm. It does not catch the serialized forms. `Order` derives `Serialize` / `Deserialize`: an unset field now serializes as `null` where it was `""` (or `"None"` for an adjusted or delta-neutral type read from TWS); JSON written by 5.x still deserializes, with `""` and `"None"` read as `None`. `OrderType` on its own was the variant name (`"Limit"`) and is now the code (`"LMT"`), so `OrderType` JSON written by 5.x deserializes as `Unknown("Limit")` rather than failing, and the `utoipa` schema becomes a plain string where it listed the variant names; the three `Order` fields are nullable strings. An order type TWS reports that this version does not list no longer reads as a string to compare against; match `Some(OrderType::Unknown(code))` instead. `Order::is_delta_neutral()` is `delta_neutral_order_type.is_some()`; TWS reports an order without a hedge with the string `"None"` in that field, which 5.x kept, so it returned `true` for every order read from TWS and now returns `false`. One builder change is also runtime only: `MarketToLimit` now sends a limit price when one is set, so `.limit(p).order_type(OrderType::MarketToLimit)` sends `p` as the limit where 5.x dropped it (TWS accepts it on a day or GTC order and drops it there, echoing 0); `market_to_limit()` clears an earlier limit price and `at_auction(p)` sends `p` whatever time in force follows, both as in 5.x.

### `AccuDistrBuilder::route_order_type` takes an `OrderType`

The child-order type of an AccuDistr algo was a free-form string; it is now the `OrderType` that `Order::order_type` holds.

```rust
// 5.x
accu_distr().route_order_type("LMT")

// 6.0
use ibapi::orders::OrderType;
accu_distr().route_order_type(OrderType::Limit)
```

The wire value is unchanged (`OrderType::as_str` lists the codes). A code the enum does not list is `OrderType::Unknown("CODE".into())`. The compiler finds every call.

### `ExecutionFilter::specific_dates` is `Vec<time::Date>`

`specific_dates` was a `Vec<String>` of `yyyymmdd` text. An entry that did not parse as an
integer, such as `"2026-01-30"` or `"20260130 "`, was dropped without an error, so the filter
asked for fewer dates than the caller gave, and with none left the request had no date filter
(for an otherwise default filter, today only).
The field now holds `time::Date`s, so a malformed date can't be written.

```rust,ignore
// 5.x
let filter = ExecutionFilter { specific_dates: vec!["20260130".to_string()], ..Default::default() };

// 6.0
use time::macros::date;
let filter = ExecutionFilter { specific_dates: vec![date!(2026 - 01 - 30)], ..Default::default() };
```

The compiler finds every site that builds the list. A date read from text parses with
`time::Date::parse(text, time::macros::format_description!("[year][month][day]"))`. TWS reads
each date as the execution's day in UTC or in the operator's time zone (live tests did not
distinguish between the two), not in the instrument's; this is unchanged. IB's `ExecutionFilter.proto` asks for dates
within the past week; whether TWS returns executions for an older date is not known
([wire facts](wire-facts/orders.md#executions-last_n_days-and-specific_dates)).

### `Order::adjustable_trailing_unit` is an `AdjustableTrailingUnit`

`adjustable_trailing_unit` was an `i32` whose rustdoc, following IB's `Order` reference, gave
`0` for an amount and `1` for a percentage. TWS rejects `1` with error 201 and takes `100` for
a percentage ([wire facts](wire-facts/orders.md#adjustable_trailing_unit)). The field is now an
`orders::AdjustableTrailingUnit`: `Amount` (`0`, the default) or `Percent` (`100`), with `Unknown(i32)`
for a code this version does not model.

```rust,ignore
// 5.x
order.adjustable_trailing_unit = 100;

// 6.0
order.adjustable_trailing_unit = AdjustableTrailingUnit::Percent;
```

`attach_adjustable_stop` sets the field from its `TrailBy` as before. `i32::from(unit)` gives the
code. The compiler finds every assignment and comparison that uses an integer. Serialized, the
field is the wire code ([wire enums](#wire-enums-serialize-in-their-wire-form)), the number 5.x wrote, so `Order` JSON written by 5.x still
deserializes it.

### `ExecutionFilter::time` is `Option<time::OffsetDateTime>`

`time` was a `String` passed to TWS as written. TWS rejected every zone suffix tried except
`UTC` and `Europe/London`, including the instrument's own zone (the form IB's error text gives
as its example), with error 10314 and no fills. The zone-less form drew a deprecation
warning (2174). The field now holds an instant, and the client sends it in UTC as
`yyyymmdd hh:mm:ss UTC`, dropping sub-seconds. `None` sends no time filter, as an empty
string did.

```rust,ignore
// 5.x
let filter = ExecutionFilter { time: "20261115-15:52:00".to_string(), ..Default::default() };

// 6.0
use time::macros::datetime;
let filter = ExecutionFilter { time: Some(datetime!(2026-11-15 15:52 UTC)), ..Default::default() };
```

The compiler finds every site that sets the field. A dashed `yyyymmdd-hh:mm:ss` string was
UTC, so it parses with
`time::PrimitiveDateTime::parse(text, time::macros::format_description!("[year][month][day]-[hour]:[minute]:[second]"))?.assume_utc()`.
As before, `time` filters within the days the filter covers and never extends them
([wire facts](wire-facts/orders.md#executiontime-rendering)).

### `completed_orders`, `auto_open_orders` and `news_bulletins` take an enum, not a `bool`

The last three `bool` flags on `Client` methods are two-variant enums, as `LedgerOnly` ([`account_updates_multi` takes a `LedgerOnly`](#account_updates_multi-takes-a-ledgeronly)),
`SmartDepth` and `IgnoreSize` already are, so the call site says what the flag selects:

| Method (sync and async) | 5.x | 6.0 |
|---|---|---|
| `completed_orders` | `api_only: bool` | `api_only: orders::ApiOnly` |
| `auto_open_orders` | `auto_bind: bool` | `auto_bind: orders::AutoBind` |
| `news_bulletins` | `all_messages: bool` | `all_messages: news::AllMessages` |

`Yes` is the old `true` and `No` the old `false`. None of the three has a `Default`. `ApiOnly`
and `AutoBind` are in the prelude; `AllMessages` is imported from `ibapi::news`.

```rust,ignore
use ibapi::news::AllMessages;
use ibapi::orders::{ApiOnly, AutoBind};

// client: ibapi::client::blocking::Client (the async calls add `.await`)

// 5.x
let completed = client.completed_orders(true)?;
let orders = client.auto_open_orders(false)?;
let bulletins = client.news_bulletins(true)?;

// 6.0
let completed = client.completed_orders(ApiOnly::Yes)?;   // only orders placed through the API
let orders = client.auto_open_orders(AutoBind::No)?;      // new TWS orders are not bound to this client
let bulletins = client.news_bulletins(AllMessages::Yes)?; // all the existing bulletins for the current day
```

The compiler reports every call. Nothing changes on the wire or at runtime.

### `ComboLeg::short_sale_slot` and `Order::delta_neutral_short_sale_slot` are `ShortSaleSlot`

Both were `i32` codes (`1` clearing broker, `2` third party) beside `Order::short_sale_slot`,
which is an `orders::ShortSaleSlot`. All three now hold the enum. A code the crate doesn't
model is `ShortSaleSlot::Unknown { slot, designated_location }` ([`ShortSaleSlot::ThirdParty`](#shortsaleslotthirdparty-carries-the-designated-location)) and is sent back unchanged. `ShortSaleSlot::None`
(code `0`) is still sent as no value; neither field is an `Option`.

```rust,ignore
use ibapi::orders::ShortSaleSlot;

// leg: ibapi::contracts::ComboLeg, order: ibapi::orders::Order

// 5.x
leg.short_sale_slot = 2;
leg.designated_location = "XYZ".into();
if leg.short_sale_slot == 0 { /* no slot given */ }

// 6.0
leg.short_sale_slot = ShortSaleSlot::ThirdParty { designated_location: "XYZ".into() };
if leg.short_sale_slot == ShortSaleSlot::None { /* no slot given */ }
```

The hedge's slot moved again, into `DeltaNeutralHedge::short_sale` ([`Order::delta_neutral`](#delta-neutral-hedge-fields-move-into-orderdelta_neutral)), and the designated
location moved into `ShortSaleSlot::ThirdParty` ([`ShortSaleSlot::ThirdParty`](#shortsaleslotthirdparty-carries-the-designated-location)), which also gives the serialized form. The
compiler finds every assignment and comparison; `ComboLeg { .., ..Default::default() }`
literals compile unchanged.

### Order builders require a side, an order type and bracket legs at compile time

`OrderBuilder`, `BracketOrderBuilder` and `ExerciseOptionsBuilder` returned
`ValidationError::MissingRequiredField` at runtime for a missing side, order type, bracket leg or
exercise action. They are now typestate builders, and `MissingRequiredField` is removed:

| Builder | Required, tracked in the type | Terminals that need it |
|---|---|---|
| `OrderBuilder<T, S, O>` | side `S`: `buy` / `sell` / `sell_short` / `sell_long` make it `Action`; order type `O`: `market`, `limit`, ..., `order_type(..)` make it `OrderType` | `build`, `submit`, `analyze`, `preset_stop_loss`, `preset_profit_taker` need both; `bracket` needs the side and no order type |
| `BracketOrderBuilder<'a, C, E, P, L>` | entry `E` (`entry_limit` / `entry_market`), `take_profit` `P`, `stop_loss` `L` | `submit_all` |
| `ExerciseOptionsBuilder<'a, C, A>` | `exercise` / `lapse` make `A` an `ExerciseAction` | `place` |

Each parameter starts as `ibapi::builder::Missing`. Setters still come in any order
(`.limit(150.0).buy(100)` works), and a later order-type setter still replaces an earlier one.

```rust,ignore
let order = Order::builder().buy(100).limit(150.0).build()?; // 5.x and 6.0
let order = Order::builder().buy(100).build();               // 5.x: Err(MissingRequiredField("order_type")); 6.0: does not compile
client.order(&contract).buy(100).bracket().take_profit(160.0).stop_loss(145.0).submit_all(); // 5.x: Err; 6.0: does not compile
client.exercise_options(&contract).account("DU123").place(); // 5.x (.submit()): Err; 6.0: does not compile
```

`OrderBuilder::build()` returns `Result<Order, ibapi::Error>`, where it returned
`Result<Order, ValidationError>`. A bad quantity or price is still a `ValidationError`, now
wrapped in `Error::Validation`. A required input the type can't track is `Error::InvalidArgument`
with a message naming it:

- `.order_type(..)` with a type whose price or parameter no earlier setter wrote: the limit price
  for `Limit`, `StopLimit`, `LimitOnClose`, `LimitIfTouched` and `RelativeLimitCombo`; the stop
  price for `Stop`, `StopLimit` and `StopWithProtection`; the trail for `TrailingStop` and
  `TrailingStopLimit`; the trigger or offset for `MarketIfTouched`, `LimitIfTouched`, `Relative`,
  `PassiveRelative` and `PeggedToMarket`; the volatility for `Volatility`; the delta and starting
  price for `PeggedToStock`; the starting price and reference contract for `PeggedToBenchmark`.
  The named setters (`.limit(..)`, `.pegged_to_stock(..)`, ...) take these, so only
  `order_type(..)` reaches it.
- `time_in_force(TimeInForce::GoodTillDate)` without `good_till_date(..)`.

```rust,ignore
// 5.x
match Order::builder().buy(100).order_type(OrderType::Limit).build() {
    Err(ValidationError::MissingRequiredField(field)) => { /* ... */ }
    Err(ValidationError::InvalidPrice(price)) => { /* ... */ }
    // ...
}

// 6.0
match Order::builder().buy(100).order_type(OrderType::Limit).build() {
    Err(Error::InvalidArgument(message)) => { /* fix the code */ }
    Err(Error::Validation(ValidationError::InvalidPrice(price))) => { /* ... */ }
    // ...
}
```

The compiler finds every missing setter, every match on `MissingRequiredField`, and every
`build()` whose error is used as a `ValidationError`; `?` into `ibapi::Error` compiles unchanged.
From `submit()` / `analyze()`, the cases above were `Error::InvalidArgument` in 5.x and still are;
only `build()`'s error type changes, and the compiler finds that.

`bracket()` needs a side and no order type: the entry setter picks the type, so
`.limit(150.0).bracket()` no longer compiles, where 5.x let the entry replace it.

Code that names a builder's type writes the state: `OrderBuilder<Detached, Action, OrderType>` for
a builder ready to `build()`; the bare name `OrderBuilder<T>` means one with neither set.

### `submit_oca_orders` takes the group; OCA and bracket submits check every order first and return `Error::OrdersPartiallySent` if a send fails partway

`submit_oca_orders` (sync and async) takes the group name and OCA type and sets them on every
order:

| 5.x | 6.0 |
|---|---|
| `submit_oca_orders(orders)` | `submit_oca_orders(group: impl Into<String>, oca_type: OcaType, orders)` |

In 5.x the method only numbered the orders. One built without `.oca_group(..)` went out as an
independent order, with no error. Now a group already on an order is overwritten, and an empty
group or `OcaType::None` is `Error::Validation`, returned before any order id is allocated.
`OcaType::None` is left off the wire, and TWS echoes an order sent with no type as
`ReduceWithoutBlock` (`ocaType` 3), so pass the type you want.

```rust,ignore
// 5.x
let order1 = client.order(&aapl).buy(100).limit(50.0).oca_group("MyOCA", OcaType::CancelWithBlock).build()?;
let order2 = client.order(&msft).buy(100).limit(45.0).oca_group("MyOCA", OcaType::CancelWithBlock).build()?;
let ids = client.submit_oca_orders(vec![(aapl, order1), (msft, order2)])?;

// 6.0
let order1 = client.order(&aapl).buy(100).limit(50.0).build()?;
let order2 = client.order(&msft).buy(100).limit(45.0).build()?;
let ids = client.submit_oca_orders("MyOCA", OcaType::CancelWithBlock, vec![(aapl, order1), (msft, order2)])?;
```

`submit_oca_orders` and `BracketOrderBuilder::submit_all` now check and encode every order
before sending the first. In 5.x they sent one order at a time, so if a later order failed its
checks (an id at or above 1,500,000,000, an `ext_operator` TWS would reject), the earlier
orders were already live and the error didn't say so. For a bracket, that left the parent and
take-profit held at TWS. Those errors now send nothing and keep their types; `submit_all`'s
signature is unchanged.

Only a transport error can still stop partway. Both methods then return the new
`Error::OrdersPartiallySent { sent, not_sent, source }` instead of the bare transport error:
`sent` lists the orders that may be at TWS (the last one's write failed), `not_sent` the ones
never written, and `source` the transport error. A send refused while the client reconnects
wrote nothing ([`Error::Reconnecting`](#a-request-refused-while-the-client-reconnects-is-errorreconnecting)): its order is in `not_sent`, and when it is the first, the method returns
`Error::Reconnecting` itself. A `match` on `Error::ConnectionReset` or
`Error::Io` from these two methods must match the new variant instead;
`Error::is_connection_lost()` answers for `source`, so a check through it keeps working.

```rust,ignore
// 5.x
match result {
    Err(Error::ConnectionReset) => reconnect_and_check_open_orders(),
    // ...
}

// 6.0
match result {
    Err(Error::OrdersPartiallySent { sent, .. }) => {
        client.wait_connected()?;
        for id in sent {
            // TWS answers 10147 for one that never arrived; harmless.
            let _cancellation = client.cancel_order(id)?;
        }
    }
    // ...
}
```

Cancel by id rather than by listing: a bracket's parent and take-profit are held until the
stop-loss transmits, and TWS keeps held orders across a reconnect without listing them in
`open_orders`. On the async client, dropping the future between sends (a timeout or a `select!`
branch) also stops partway, and returns no error to carry the ids.

### Notice 1104 is a system message and reaches the orders it names; `OrderOutcome::PendingCreation`

After a 1100 (connectivity between TWS and IB lost) TWS sends 1104, "Pending to create 2
orders: 55, 57", with no request id. In 5.x it classified as `NoticeCategory::Error`, so it
failed every one-shot request in flight (`next_valid_order_id`, `managed_accounts`,
`server_time`, ...) with `Err(Error::Notice(..))`, and it reached only `notice_stream`. The
orders it names stayed at `ApiPending` on their `place_order` subscriptions with no sign of
the outage (#1322).

In 6.0:

- 1104 is in [`SYSTEM_MESSAGE_CODES`](#system_message_codes-is-a-slice), so `Notice::category()` is
  `NoticeCategory::SystemMessage`, `is_system_message()` is `true` and `is_error()` is `false`.
  It fails no request.
- The `place_order` subscription and `order_status_stream`s of each order it names yield it
  as `SubscriptionItem::Notice`, and `order_update_stream` yields it once. None of them ends.
  `Notice::pending_order_ids()` reads the ids.
- `wait_for_fill` returns the new `OrderOutcome::PendingCreation(notice)` for an order a 1104
  names, where 5.x waited out the timeout. An exhaustive `match` on `OrderOutcome` needs the
  arm:

  ```rust,ignore
  match client.wait_for_fill(order_id, timeout)? {
      // ... Filled, Ended, TimedOut, Rejected as before
      OrderOutcome::PendingCreation(notice) => {
          // after 1101/1102, look the order up before re-sending it
      }
  }
  ```

```rust,ignore
// 5.x: watch the notice stream and parse the text yourself
if notice.code == 1104 { /* ... */ }

// 6.0: on the order's own subscription
match item? {
    SubscriptionItem::Notice(n) if n.code == ORDER_CREATION_PENDING_CODE => {
        // TWS has not created this order. Once connectivity returns (1101/1102),
        // look it up in open_orders / completed_orders / executions before re-sending.
    }
    SubscriptionItem::Notice(n) => println!("notice: {n}"),
    SubscriptionItem::Data(event) => { /* ... */ }
}
```

Code that indexed `SYSTEM_MESSAGE_CODES` by position, or matched `is_system_message()` to
mean "connectivity changed", sees 1104 too. Check `notice.code` to tell them apart. A loop
that ends an order subscription on any `SubscriptionItem::Notice` now ends it on a 1104, while
the order may still be pending at TWS.

### The hedge's open/close is `Option<OrderOpenClose>`

5.x `Order::delta_neutral_open_close` was a `String` (`"O"`, `"C"`, or empty for unset) beside
`Order::open_close`, which is an `Option<orders::OrderOpenClose>`. Both now have that type; the
hedge's field is now `DeltaNeutralHedge::open_close` ([`Order::delta_neutral`](#delta-neutral-hedge-fields-move-into-orderdelta_neutral)). `None` is unset and is sent as no
value; a value the crate doesn't model is `OrderOpenClose::Unknown(raw)` and is sent back
unchanged.

```rust,ignore
use ibapi::orders::OrderOpenClose;

// order: ibapi::orders::Order; hedge: ibapi::orders::DeltaNeutralHedge

// 5.x
order.delta_neutral_open_close = "O".to_string();
if order.delta_neutral_open_close.is_empty() { /* unset */ }

// 6.0
hedge.open_close = Some(OrderOpenClose::Open);
if hedge.open_close.is_none() { /* unset */ }
let code = hedge.open_close.as_ref().map(OrderOpenClose::as_str); // where "O" / "C" is wanted
```

The compiler finds every assignment and comparison. It doesn't catch the serialized form:
`Order` derives `Serialize` / `Deserialize`, and an unset field now serializes as `null` where
it was `""`. A set field is the wire code (`"O"`, [wire enums](#wire-enums-serialize-in-their-wire-form)) as in 5.x. The key moved under
`delta_neutral` ([`Order::delta_neutral`](#delta-neutral-hedge-fields-move-into-orderdelta_neutral)); 5.x `Order` JSON as a whole already doesn't load ([wire enums](#wire-enums-serialize-in-their-wire-form), [`ShortSaleSlot::ThirdParty`](#shortsaleslotthirdparty-carries-the-designated-location)).

### Delta-neutral hedge fields move into `Order::delta_neutral`

The ten flat `delta_neutral_*` fields on `Order` are one `Option<orders::DeltaNeutralHedge>`.
`None` is no hedge. A hedge always has an order type, so `DeltaNeutralHedge::order_type` is an
`OrderType`, not an `Option`; the other fields keep their names without the prefix. TWS treats
the hedge order type the same way: without one, it drops the hedge fields it is sent
(`docs/wire-facts/orders.md`), and the C# client sends and reads every hedge field but the aux
price only under a hedge order type. 5.x could send fields that TWS ignored.

| 5.x `Order` field | 6.0 |
|---|---|
| `delta_neutral_order_type: Option<OrderType>` | `delta_neutral: Option<DeltaNeutralHedge>`; `None` for no hedge |
| `delta_neutral_aux_price`, `delta_neutral_con_id`, `delta_neutral_settling_firm`, `delta_neutral_clearing_account`, `delta_neutral_clearing_intent` | `aux_price`, `contract_id`, `settling_firm`, `clearing_account`, `clearing_intent` on `DeltaNeutralHedge`, same types |
| `delta_neutral_open_close: String` | `open_close: Option<OrderOpenClose>` on `DeltaNeutralHedge` ([hedge open/close](#the-hedges-openclose-is-optionorderopenclose)) |
| `delta_neutral_short_sale: bool`, `delta_neutral_short_sale_slot: ShortSaleSlot`, `delta_neutral_designated_location: String` | `short_sale: HedgeShortSale` on `DeltaNeutralHedge` |

`HedgeShortSale` holds only the combinations that mean something: `No`, `SlotUnset` (a short
sale with no slot), `Broker`, `ThirdParty { designated_location }`, and
`Unknown { slot, designated_location }` for a slot code this version doesn't model. A slot or
location set without `delta_neutral_short_sale` has no 6.0 form. TWS clears such a slot itself.

```rust,ignore
use ibapi::orders::{order_builder, Action, DeltaNeutralHedge, HedgeShortSale, OrderType, ShortSaleSlot, VolatilityType};

let mut order = order_builder::volatility(Action::Buy, 1.0, 20.0, VolatilityType::Annual);

// 5.x
order.delta_neutral_order_type = Some(OrderType::Market);
order.delta_neutral_con_id = 265598;
order.delta_neutral_short_sale = true;
order.delta_neutral_short_sale_slot = 2;
order.delta_neutral_designated_location = "XYZ".into();
if let Some(t) = &order.delta_neutral_order_type { /* hedged */ }

// 6.0
order.delta_neutral = Some(DeltaNeutralHedge {
    contract_id: 265598,
    short_sale: HedgeShortSale::ThirdParty { designated_location: "XYZ".into() },
    ..DeltaNeutralHedge::new(OrderType::Market)
});
if let Some(hedge) = &order.delta_neutral { /* hedged; hedge.order_type */ }
```

`Order::is_delta_neutral()` is unchanged and now returns `delta_neutral.is_some()`. Decoding an
order that TWS sent with hedge fields but no hedge order type gives `delta_neutral: None`; TWS
sends no such order (`docs/wire-facts/orders.md`).

The compiler finds every read, write and struct literal. It doesn't catch the serialized form:
`Order` derives `Serialize` / `Deserialize`, and the ten keys are now one `delta_neutral` key,
`null` or an object. Its `short_sale` is `"No"`, `"SlotUnset"`, `"Broker"`,
`{"ThirdParty":{"designated_location":"XYZ"}}` or `{"Unknown":{..}}`. 5.x `Order` JSON as a
whole already doesn't load ([wire enums](#wire-enums-serialize-in-their-wire-form), [`ShortSaleSlot::ThirdParty`](#shortsaleslotthirdparty-carries-the-designated-location)). `HedgeShortSale` is `ShortSaleSlot` ([`ShortSaleSlot::ThirdParty`](#shortsaleslotthirdparty-carries-the-designated-location)) plus `No`.

### Order codes outside 200-399 move out of `NoticeCategory::Error`

Thirteen order codes outside the order-rejection band no longer classify as `NoticeCategory::Error`.
Each was verified against a paper account (`docs/wire-facts/orders.md`):

| Codes | Category | Meaning |
| ----- | -------- | ------- |
| 103, 110, 461, 10244, 10311, 10317 | `OrderRejection` | TWS rejected a new order and created none |
| 104, 105, 10067, 10147, 10148, 10241, 10242 | `OrderChangeRejection` (new) | TWS refused a cancel or modify, and the request changed nothing |

The two sets are public as `ORDER_REJECTION_CODES` and `ORDER_CHANGE_REJECTION_CODES`. One more
order code outside the band, 404 (held for a locate), moves to `Warning`; see [404 "held for a locate" is a warning](#404-held-for-a-locate-is-a-warning).

`NoticeCategory` is `#[non_exhaustive]`, so a `match` compiles unchanged, but a
`NoticeCategory::Error` arm no longer sees these codes. `is_error()` is still true for all of
them; which subscription ends on them is in [`cancel_order` ends at the cancel's outcome](#cancel_order-ends-at-the-cancels-outcome) and [cancel or modify](#a-cancel-or-modify-no-longer-ends-the-orders-earlier-subscription). TWS sends 10242 with request id 0, so it
is reported against order id 0, not the modified order: `order_update_stream` sees it tagged as
order 0, the modified order's `place_order` subscription gets no reply, and only a subscription
for an order 0 the caller placed would receive it. A wildcard arm is where the seven
`OrderChangeRejection` codes now land.

Check code that drops an order on `is_order_rejection()`. On a modify of a working order, TWS also
answers with an `OrderRejection` code (201, 321), and the order goes on working with its earlier
terms. Treat the order as gone only when no status has been seen for it and the request was a new
order; for an order from an earlier connection, which has no status on this one, look it up
(`open_orders`, `completed_orders`) first. For an
`OrderChangeRejection`, the order keeps its state; read its statuses or `open_orders` to learn it.

A refused cancel or modify that arrives before any status for the order no longer starts an
`order_status_stream`, so `wait_for_fill` does not report it as `OrderOutcome::Rejected`.

Only an `OrderRejection` does (#1382). An error still classified as `NoticeCategory::Error`,
such as 161 (not cancellable), 100 (message rate) or 10363 (non-ASCII `ext_operator`), used to
end the stream and the wait as `Rejected` when it came before any status; it now reaches neither, and the wait ends on the order's status or at its timeout. The
`place_order` subscription still yields it as `Err(Error::Notice)`. Code that relied on the old
`Rejected` for such a code reads it from that subscription, or from `order_update_stream`.

An `OrderRejection` before any status no longer ends them either when the order id is below the
next valid id TWS gave the connection at its handshake (#1398). Such an order may have been placed
on an earlier connection, and the rejection may refuse a modify of it: a modify to size 0 from a
new connection drew 321 with no status while the order went on working (live 2026-11-30). The
stream yields it as `SubscriptionItem::Notice` and goes on; `wait_for_fill` looks the order up and
returns `OrderOutcome::Rejected` only when neither `open_orders` nor `completed_orders` lists it
(a lookup cut short leaves the wait to its timeout; a read error such as a lost connection
ends it, [`wait_for_fill` returns a failed order lookup](#wait_for_fill-returns-a-failed-order-lookup)).
The stream does not end on such a rejection, even when TWS never created the order: a reader of the stream alone calls `find_order`.
Code that matched `Err(Error::Notice)` on the stream for such an order matches the notice instead:

```rust,ignore
match item {
    Err(Error::Notice(notice)) => { /* rejected: TWS created no order */ }
    Ok(SubscriptionItem::Notice(notice)) if notice.is_order_rejection() => {
        // may be a refused modify of an older order: settle with find_order
    }
    _ => {}
}
```

### `OrderData::order_id` is removed; `completed_orders` returns `Subscription<CompletedOrder>`

`OrderData::order_id` duplicated `order.order_id`. For an open order both held the same id; for a
completed order it was always `-1`, because the `CompletedOrder` message has no top-level id and
3.0 kept `-1` from the text decoder. The field is gone, so there is one place to read the id.
`OpenOrder` still sends a top-level id: the decoder uses it for `order.order_id` when the order
itself leaves the id out.

A completed order is no longer an `OrderData`. `completed_orders` returns
`Subscription<CompletedOrder>`, and `StartupMessage::CompletedOrder` carries a `CompletedOrder`.
It has the same `contract`, `order` and `order_state` fields. `Orders`, which `open_orders`,
`all_open_orders` and `auto_open_orders` still return, no longer decodes completed records.

```rust,ignore
// 5.x
let id = data.order_id;          // -1 on a completed record
for row in client.completed_orders(ApiOnly::No)?.iter_data() {
    if let Orders::OrderData(data) = row? {
        println!("{} {}", data.order.perm_id, data.order_state.status);
    }
}

// 6.0
let id = data.order.order_id;
for completed in client.completed_orders(ApiOnly::No)?.iter_data() {
    let completed = completed?;
    println!("{} {}", completed.order.perm_id, completed.status().status);
}
```

The compiler flags every read of the removed field and every `Orders` pattern on a
`completed_orders` row. A function that took `Subscription<Orders>` or `Vec<Orders>` for both
open and completed replies needs a second signature for `CompletedOrder`. Serialized `OrderData`
has no `order_id` key; 5.x `OrderData` JSON already doesn't load, because `Order`'s doesn't
([wire enums](#wire-enums-serialize-in-their-wire-form), [`ShortSaleSlot::ThirdParty`](#shortsaleslotthirdparty-carries-the-designated-location)).

Order ids are per API client, so pair `order.order_id` with `order.client_id`: a second client can
see another client's order under a low id such as `1`. A completed record can carry
`order.order_id` `0` (cancelled orders listed with `order.client_id` `0`), so match a completed
record on `order.perm_id`.

To read a completed record's status and quantities, use `CompletedOrder::status()`.
A completed order's `order.total_quantity` is the quantity left unfilled, not the size ordered.

### Order ids 0 and -1 are rejected before sending

`place_order`, `submit_order` and `submit_orders` return
`Error::Validation(ValidationError::InvalidField { field: "OrderId", .. })` for order id 0 and
send nothing. In 5.x the send succeeded and TWS answered with notice 10149 "Invalid order id: 0"
on the order's stream, placing no order (live 2026-11-30).

Order id -1 is refused the same way, by those three (as the order's own, parent or preset
attached-order id) and by `cancel_order`, `cancel_order_with`, `order_status_stream`,
`wait_for_fill` and `find_order`. TWS sends its replies for order -1 under -1, its "no id" value on
error frames, so in 5.x they arrived on `notice_stream` as unbound notices and a
`cancel_order(-1)` subscription never got an answer. Other negative ids are still sent: TWS
creates delta-neutral hedge children under them (-2, -3, ...).

Ids from `next_order_id()` follow the next valid id TWS sends, which no capture has shown as 0 or
below, so the change reaches code that numbers orders itself.

```rust,ignore
// 5.x: Ok(()), then 10149 arrives as a notice
client.submit_order(0, &contract, &order)?;

// 6.0: the call fails, nothing is sent
assert!(matches!(client.submit_order(0, &contract, &order), Err(Error::Validation(_))));
```

### `cancel_order` ends at the cancel's outcome

The `cancel_order` and `cancel_order_with` subscriptions (sync and async) used to stay open until
dropped, so a loop over one had to break on its own. It now ends at the cancel's outcome: after
the 202 notice that follows a `Cancelled` status, or after a `Filled`, `ApiCancelled` or `Inactive`
status. 10147, 10148 and 161 still end it as an error. Any other TWS error on the order ID, such
as a refusal of a modify sent just before the cancel, arrives as a `SubscriptionItem::Notice`,
and the subscription reads on to the cancel's outcome.

A loop that broke only on notices never ended when a fill overtook the cancel: TWS then sends
`Filled` and, in 3 of 4 paper Gateway trials, no notice (live 2026-11-30). A loop that breaks on
the 202 or a terminal status works unchanged. Code that read later statuses from the cancel
subscription stops at the outcome; use `order_status_stream` or `order_update_stream` for those.

```rust,ignore
// 5.x: never ends after a Filled with no notice
for item in &client.cancel_order(order_id, "")? {
    if let Ok(SubscriptionItem::Notice(n)) = &item {
        if n.code == 202 { break; }
    }
}

// 6.0: ends on its own
for item in &client.cancel_order(order_id)? {
    println!("{item:?}");
}
```

### 404 "held for a locate" is a warning

Notice 404 "Order held while securities are located." was `NoticeCategory::Error`. It is now
`NoticeCategory::Warning`, so `Notice::is_warning()` is `true` for it, and the `place_order`
subscription yields it as `SubscriptionItem::Notice` and stays open instead of ending with
`Err(Error::Notice)`.

TWS sends 404 for a short sale above the shares it can borrow at once, holds the order for a
locate, and goes on with it: `Submitted` followed, the order stayed listed and working, and a
modify and a cancel were accepted (live 2026-11-30, paper TWS 223). The 5.x subscription ended on
the 404, so a caller lost the order's later frames on that subscription.

```rust,ignore
// 5.x: the stream ends on the hold
for item in &client.place_order(order_id, &contract, &order)? {
    if let Err(Error::Notice(n)) = &item {
        if n.code == 404 { /* the stream ends here, but the order is working */ }
    }
}

// 6.0: the hold is a notice; the order's statuses follow
for item in &client.place_order(order_id, &contract, &order)? {
    if let Ok(SubscriptionItem::Notice(n)) = &item {
        if n.code == 404 { println!("held for a locate"); }
    }
}
```

### A cancel or modify no longer ends the order's earlier subscription

5.x kept one subscription per order ID: `cancel_order`, or a modify through another
`place_order` with the same ID, replaced the earlier subscription's route: on the async client
that subscription ended at once, and on the blocking client it stopped receiving and its `next()`
blocked. Fills that arrived after the cancel went only to `order_update_stream`. Every
subscription on the ID now stays live and receives each of the order's frames once.

- **After `cancel_order`**: the `place_order` subscription yields the `Cancelled` status, the
  202 notice, and any fills and commission reports that follow. The `cancel_order` subscription
  yields the statuses and notice up to the cancel's outcome ([`cancel_order` ends at the cancel's outcome](#cancel_order-ends-at-the-cancels-outcome)). Code that read the outcome
  from the cancel because the `place_order` subscription ended can read the `Cancelled` status
  and the 202 from the `place_order` subscription. It does not end on its own: break on a
  terminal status, or use `order_status_stream` or `wait_for_fill`.
- **After a modify**: the earlier `place_order` subscription keeps yielding the order's events
  beside the new one. Drop the subscription you no longer read.
- **A refused modify or cancel**: TWS sends its error (105, 104, 10148, ...) on the order ID
  without identifying the request. The newest subscription on the ID ends with it as an `Err`,
  unless it is a `cancel_order` subscription, which ends only on 10147, 10148 and 161;
  every earlier one yields it as `SubscriptionItem::Notice` and keeps going, also after the newer
  subscription is dropped (`let _ = client.cancel_order(id)?;`). Code that read the refusal from
  the `place_order` subscription as an `Err` reads it as a notice there, or from the modify's or
  cancel's own subscription. A modify followed by a cancel sees its refusal only as a notice: the
  cancel's subscription is the newest and takes it as one.
- **Commission reports** reach every subscription that received the matching execution, an
  open `executions()` request included; before, only the subscription that received it last.
- **A modify sent with `submit_order`** opens no subscription. If the `place_order` subscription
  is the order's only one, it is the newest, and a refusal of that modify ends it with the error
  although the order is still working, as in 5.x. Send modifies with `place_order` to keep it.

```rust,ignore
let placed = client.place_order(order_id, &contract, &order)?;
let _ = client.cancel_order(order_id)?;

// 5.x: `placed` stopped receiving (async: it ended)
// 6.0: `placed` yields `Cancelled`, the 202 notice, and any fill that raced the cancel
for item in &placed {
    if let Ok(SubscriptionItem::Data(PlaceOrder::OrderStatus(status))) = &item {
        if status.status.is_terminal() { break; }
    }
}
```

### `executions()` replies no longer reach order subscriptions or `order_update_stream`

An `ExecutionData` frame that answers `executions()` carries that request's id; a live fill
carries -1. 5.x delivered a reply row for an order with an open `place_order` subscription to
that subscription instead of the request, so `executions()` came back without it, and copied
every commission report in a reply, other clients' included, to `order_update_stream`.

- **`executions()`**: receives every row and end marker of its reply, on both clients. A row
  that races a live fill can come without its commission report; that report reaches
  `order_update_stream` and `place_order`.
- **`order_update_stream` and `place_order`**: receive this client's live executions and the
  first commission report for each, once. Code that deduplicated the copies `executions()`
  replies added can drop that. On a master client, other clients' commission reports no longer
  reach `order_update_stream`, and 6.0 has no live feed of them: poll `executions()`, with an
  `ExecutionFilter` naming the client, for a snapshot.

### `TimeInForce` gains `Minutes`

IB uses the time in force `Minutes` for cryptocurrency limit orders on PAXOS: an unfilled order
is cancelled after 5 minutes. 5.x decoded it as `TimeInForce::Unknown("Minutes")`. It is now
`TimeInForce::Minutes`, set by `OrderBuilder::minutes()`, and it encodes back to `Minutes`.

The compiler finds an exhaustive `match` on `TimeInForce` that lacks the new arm. It doesn't catch
a comparison or match against `Unknown("Minutes")`: that code still compiles and no longer
matches. Serialized, `TimeInForce` is the wire string, so an `Order` with it writes `"Minutes"`
and reads back as the new variant.

### `ShortSaleSlot::ThirdParty` carries the designated location

`Order` and `ComboLeg` each had a `short_sale_slot` and a `designated_location: String`, and the
location means something only with slot `ThirdParty`. `designated_location` is removed from both;
the location lives in the variant, as in `HedgeShortSale` ([`Order::delta_neutral`](#delta-neutral-hedge-fields-move-into-orderdelta_neutral)).

| 5.x / earlier 6.0 | 6.0 |
|---|---|
| `ShortSaleSlot::ThirdParty` + `designated_location: "XYZ"` | `ShortSaleSlot::ThirdParty { designated_location: "XYZ".into() }` |
| `ShortSaleSlot::Unknown(code)` | `ShortSaleSlot::Unknown { slot: code, designated_location }` |
| `.short_sale_slot(ShortSaleSlot::ThirdParty).designated_location("XYZ")` | `.short_sale_slot(ShortSaleSlot::ThirdParty { designated_location: "XYZ".into() })` |
| `i32::from(slot)`, `ShortSaleSlot::from(code)` | match on the variant; no public conversion |

```rust,ignore
use ibapi::orders::ShortSaleSlot;

// 5.x
order.short_sale_slot = ShortSaleSlot::ThirdParty;
order.designated_location = "XYZ".into();
leg.designated_location = "XYZ".into();

// 6.0
order.short_sale_slot = ShortSaleSlot::ThirdParty { designated_location: "XYZ".into() };
leg.short_sale_slot = ShortSaleSlot::ThirdParty { designated_location: "XYZ".into() };
if let ShortSaleSlot::ThirdParty { designated_location } = &order.short_sale_slot { /* .. */ }
```

A location set with slot `None` or `Broker` has no 6.0 form. On decode, a location TWS sends with
either is dropped. In a live probe on a non-institutional paper account, TWS accepted a `Sell`
order with any slot and location and echoed both cleared, and rejected a `Sell` combo leg with
any slot but `None` with 321 ("Not an institutional account", inner code 346); it never echoed a location
(`docs/wire-facts/orders.md#short-sale-slot-and-designated-location`).

`ShortSaleSlot` is no longer `Copy`; clone it where a copy was taken. The compiler finds every
use of the removed fields, setter and conversions. It doesn't catch the serialized form: `Order`
and `ComboLeg` derive `Serialize` / `Deserialize`, and `short_sale_slot` is now the variant
(`"None"`, `"Broker"`, `{"ThirdParty":{"designated_location":"XYZ"}}`,
`{"Unknown":{"slot":7,"designated_location":""}}`) where it was the wire code ([`ShortSaleSlot`](#combolegshort_sale_slot-and-orderdelta_neutral_short_sale_slot-are-shortsaleslot), [wire enums](#wire-enums-serialize-in-their-wire-form)), and the
`designated_location` key is gone. JSON with a numeric `short_sale_slot`, including `ComboLeg` JSON
written by 5.x, no longer deserializes. The `utoipa` schema is the variant's, not an integer.

### An OCA group with `OcaType::None` is `Error::Validation`

`OcaType::None` is left off the wire, and TWS echoes an order sent with a named `oca_group` and
no type as `ReduceWithoutBlock` (`ocaType` 3), the same as an order sent with 3
(`docs/wire-facts/orders.md#oca-groups`). In 5.x such an order went out as type 3 without an
error.

`place_order`, `submit_order`, `submit_orders` and `OrderBuilder::submit` (sync and async) now
return `Error::Validation(ValidationError::InvalidField { field: "Order::oca_type", .. })` for an
order with a non-empty `oca_group` and a type whose wire code is 0 (`None` or `Unknown(0)`), with
nothing sent. `submit_oca_orders` already rejected it ([OCA and bracket submits](#submit_oca_orders-takes-the-group-oca-and-bracket-submits-check-every-order-first-and-return-errororderspartiallysent-if-a-send-fails-partway)). An order with no group passes
whatever its type, so an order taken from `open_orders` and sent back as a modify is unaffected.
`OrderBuilder::build()` returns the same error for `.oca_group(.., OcaType::None)`, so the builder's
`submit` and `analyze`, which already failed before sending, now fail at `build()`; `order_builder::one_cancels_all(..,
OcaType::None, ..)` still returns such orders, and the error comes when they are sent.

```rust,ignore
use ibapi::orders::OcaType;

// 5.x: sent; TWS echoes the group as ReduceWithoutBlock
// 6.0: Err(Error::Validation(InvalidField { field: "Order::oca_type", .. })) from build()
let order = client.order(&contract).buy(100).limit(50.0).oca_group("MyOCA", OcaType::None).build()?;
client.place_order(order_id, &contract, &order)?;

// 6.0: name the type you want
let order = client.order(&contract).buy(100).limit(50.0).oca_group("MyOCA", OcaType::ReduceWithoutBlock).build()?;
client.place_order(order_id, &contract, &order)?;
```

### `Order::ref_futures_con_id` is `ref_futures_contract_id`

Every other contract id in the crate is spelled `contract_id`, including the hedge's
`DeltaNeutralHedge::contract_id` ([`Order::delta_neutral`](#delta-neutral-hedge-fields-move-into-orderdelta_neutral)). `Order::ref_futures_con_id` is renamed to match; its type
(`Option<i32>`) and meaning are unchanged.

```rust,ignore
// 5.x
order.ref_futures_con_id = Some(495512563);

// 6.0
order.ref_futures_contract_id = Some(495512563);
```

`Order` derives `Serialize`/`Deserialize`, so the key is now `ref_futures_contract_id`; 5.x `Order`
JSON as a whole already doesn't load ([wire enums](#wire-enums-serialize-in-their-wire-form), [`ShortSaleSlot::ThirdParty`](#shortsaleslotthirdparty-carries-the-designated-location)).

### `Orders::OrderData` is `Orders::OpenOrder`

The open-order variant of `Orders` (from `open_orders`, `all_open_orders` and `auto_open_orders`)
is renamed to match `PlaceOrder::OpenOrder` and `OrderUpdate::OpenOrder`. It still carries an
`OrderData`.

```rust,ignore
use ibapi::orders::Orders;

// 5.x
if let Orders::OrderData(data) = row { /* data.order, data.contract */ }

// 6.0
if let Orders::OpenOrder(data) = row { /* data.order, data.contract */ }
```

`Orders` has no serde derive; the `utoipa` schema names the variant `OpenOrder`.

### `Execution` and `ExecutionFilter` account and order-ref fields are renamed

Fields now use the names the rest of the crate uses for the same values (`Order::account`,
`Order::order_ref`):

| 5.x | 6.0 |
|---|---|
| `Execution::account_number` | `Execution::account` |
| `Execution::order_reference` | `Execution::order_ref` |
| `ExecutionFilter::account_code` | `ExecutionFilter::account` |

Types and meaning are unchanged.

```rust,ignore
// 5.x
let filter = ExecutionFilter { account_code: "DU1234567".into(), ..Default::default() };
println!("{} {}", execution.account_number, execution.order_reference);

// 6.0
let filter = ExecutionFilter { account: "DU1234567".into(), ..Default::default() };
println!("{} {}", execution.account, execution.order_ref);
```

Neither type derives `Serialize` / `Deserialize`, so no serde keys move. The `utoipa` schema field names change to
`account` and `order_ref`.

### `OrderBuilder` drops `build_order`, `good_till_time` and its public `new`; `Quantity` and `Price` are crate-private

| 5.x / earlier 6.0 | 6.0 |
|---|---|
| `client.order(&contract)...build_order()` | `client.order(&contract)...build()`; `build_order` was an alias |
| `.good_till_time(time)` | `.good_till_date(time)`. `good_till_time` wrote the same field but left the time in force unchanged; `good_till_date` also sets `TimeInForce::GoodTillDate` |
| `OrderBuilder::new(&client, &contract)` | `client.order(&contract)`, or `Order::builder()` for an order with no client |
| `orders::builder::Quantity`, `orders::builder::Price` | removed from the public API; no public function took or returned them. Validate the `f64` yourself (`is_finite()`, `> 0.0` for a quantity); the builder's `build()` reports the same `ValidationError` |

```rust,ignore
// 5.x
let order = client.order(&contract).buy(100).limit(50.0).good_till_time("20261231 23:59:59 UTC").build_order()?;

// 6.0
let order = client.order(&contract).buy(100).limit(50.0).good_till_date(datetime!(2026-12-31 23:59:59 UTC)).build()?;
```

`good_till_time` left an earlier time in force in place; `good_till_date` replaces it with
`GoodTillDate`. To keep another time in force alongside the date, call `.time_in_force(..)` after
`.good_till_date(..)`.

### Manual order and cancel times are `OffsetDateTime`

`OrderBuilder::manual_order_time` and `order_builder::limit_order_with_manual_order_time` took the
time as text and sent it as written. The manual cancel time was a `&str` argument to
`cancel_order` in 5.x ([`cancel_order` takes only the order id](#cancel_order-takes-only-the-order-id)) and a `String` on `OrderCancel` earlier in 6.0.
`ExerciseOptionsBuilder::manual_order_time` already took an `OffsetDateTime`. All three now take
an `OffsetDateTime` and send it in UTC as `yyyymmdd hh:mm:ss UTC`, whatever the offset, with
sub-seconds dropped, the form `ExerciseOptionsBuilder` sends. TWS accepted this form on a placed
order and on a cancel, as it did IB's documented `yyyymmdd-hh:mm:ss` (live 2026-12-02, paper;
`docs/wire-facts/orders.md#manual-order-time-and-manual-cancel-time`); it rejects text in neither
form with 10300 (order) or 10301 (cancel). `manual_order_cancel_time` is
`Option<OffsetDateTime>`; `None` cancels immediately, as an empty string did.
`Order::manual_order_time` stays a `String`: it also holds what TWS sends back.

```rust,ignore
use time::macros::datetime;

// 5.x
let order = client.order(&contract).buy(100).limit(50.0).manual_order_time("20260103 10:00:00 US/Eastern").build()?;
let order = order_builder::limit_order_with_manual_order_time(Action::Buy, 100.0, 50.0, "20260103 10:00:00 US/Eastern");
let cancellation = client.cancel_order(order_id, "20260103-15:00:00")?;

// 6.0
let order = client.order(&contract).buy(100).limit(50.0).manual_order_time(datetime!(2026-01-03 10:00 -5)).build()?;
let order = order_builder::limit_order_with_manual_order_time(Action::Buy, 100.0, 50.0, datetime!(2026-01-03 10:00 -5));
let cancel = OrderCancel { manual_order_cancel_time: Some(datetime!(2026-01-03 15:00 UTC)), ..OrderCancel::default() };
let cancellation = client.cancel_order_with(order_id, &cancel)?;
```

The compiler flags every call and struct literal. `OrderCancel` is new in 6.0; its serialized
form holds the time in `time`'s serde form, not text.

### Execution filter and condition security types are `SecurityType`

`ExecutionFilter::security_type` and `ExecutionCondition::security_type` were `String`s. Both are
`Option<SecurityType>`, like `Contract::security_type` ([`Contract::security_type`](#contractsecurity_type-is-optionsecuritytype-securitytype-has-no-default)): `None` sends no security type, as
an empty string did. `ExecutionCondition::builder`, `ExecutionConditionBuilder::new` and
`orders::builder::execution` take a `SecurityType` between the symbol and the exchange, so the
three arguments can no longer be swapped silently.

```rust,ignore
use ibapi::contracts::SecurityType;

// 5.x
let condition = ExecutionCondition::builder("MSFT", "STK", "SMART").build();
let condition = execution("MSFT", "STK", "SMART");
let filter = ExecutionFilter { security_type: "STK".to_owned(), ..Default::default() };

// 6.0
let condition = ExecutionCondition::builder("MSFT", SecurityType::Stock, "SMART").build();
let condition = execution("MSFT", SecurityType::Stock, "SMART");
let filter = ExecutionFilter { security_type: Some(SecurityType::Stock), ..Default::default() };
```

A security type this crate doesn't model is `SecurityType::Unknown("..".into())`, sent as written.
A decoded execution condition reads its type into the enum; one TWS sends without a type is
`None`. Serialized, a set type is its wire string as before ([wire enums](#wire-enums-serialize-in-their-wire-form)) and an unset one is `null`.

### `midprice` and `relative` take no price cap; `price_cap(..)` sets it

`OrderBuilder::midprice(price_cap: Option<f64>)` and `relative(offset, price_cap: Option<f64>)`
made a caller without a cap pass a bare `None`. They are `midprice()` and `relative(offset)`;
add `.price_cap(cap)`, before or after them, to cap the price. `build()` returns
`Error::InvalidArgument` for a price cap on any other order type.

```rust,ignore
// 5.x
let order_id = client.order(&contract).buy(100).midprice(Some(151.0)).submit()?;
let order_id = client.order(&contract).buy(100).midprice(None).submit()?;
let order_id = client.order(&contract).buy(100).relative(0.05, Some(150.5)).submit()?;

// 6.0
let order_id = client.order(&contract).buy(100).midprice().price_cap(151.0).submit()?;
let order_id = client.order(&contract).buy(100).midprice().submit()?;
let order_id = client.order(&contract).buy(100).relative(0.05).price_cap(150.5).submit()?;
```

### `pegged_to_benchmark` takes the reference contract; `reference_contract` is removed

`OrderBuilder::pegged_to_benchmark(starting_price)` needed a separate
`.reference_contract(contract_id, exchange)`, and `build()` returned `Error::InvalidArgument`
without it. It is now `pegged_to_benchmark(starting_price, contract_id, exchange)`, and
`reference_contract` is removed. Only `.order_type(OrderType::PeggedToBenchmark)` can still
build such an order without a reference contract, and it returns `Error::InvalidArgument` as
for any input `order_type(..)` leaves unset ([order builder typestate](#order-builders-require-a-side-an-order-type-and-bracket-legs-at-compile-time)).

```rust,ignore
// 5.x
let order = Order::builder().buy(100).pegged_to_benchmark(50.0).reference_contract(12345, "ISLAND").build()?;

// 6.0
let order = Order::builder().buy(100).pegged_to_benchmark(50.0, 12345, "ISLAND").build()?;
```

### `one_cancels_all` takes the OCA type before the orders

`order_builder::one_cancels_all(group, orders, oca_type)` now takes `(group, oca_type, orders)`,
the order `submit_oca_orders(group, oca_type, orders)` uses.

```rust,ignore
// 5.x
let orders = order_builder::one_cancels_all("MyOCA", vec![first, second], OcaType::CancelWithBlock);

// 6.0
let orders = order_builder::one_cancels_all("MyOCA", OcaType::CancelWithBlock, vec![first, second]);
```

### `wait_for_fill` returns a failed order lookup

When `wait_for_fill` (sync and async) has no status for the order, it reads `open_orders` and
`completed_orders` to learn whether TWS knows it. 5.x ignored any error while reading those replies
and went on waiting for the order's status stream. 6.0 returns the error, unless it is `Error::Timeout`,
`Error::UnexpectedEndOfStream` or a TWS notice (`Error::Notice`): those still leave the wait to
its status stream and its timeout. A dropped connection during the lookup now ends the wait with
`Err(Error::ConnectionReset)` or another connection-lost error, and so does a reply that fails to
decode.

```rust,ignore
// 5.x and 6.0 compile alike. 6.0 adds an `Err` from the lookup.
match client.wait_for_fill(order_id, Duration::from_secs(30)) {
    Ok(outcome) => handle(outcome),
    Err(e) if e.is_connection_lost() => { /* wait_connected(), then look the order up */ }
    Err(e) => return Err(e),
}
```

The compiler catches none of this. An `Err` from `wait_for_fill` says nothing about the order:
code that treats one as a failed order should look the order up (`find_order`) instead.

### Order and time-condition times are `OffsetDateTime`

`OrderBuilder::good_till_date`, `OrderBuilder::good_after_time`, and
`TimeConditionBuilder::greater_than` / `less_than` (also reached through
`orders::builder::time()`) took text and sent it as written, so a zone name or a zone-less wall
clock reached TWS unconverted; TWS reads a zone-less time as US/Eastern for a US stock, not UTC.
They now take an `OffsetDateTime` and send it in UTC as `yyyymmdd hh:mm:ss UTC`, whatever the
offset, with sub-seconds dropped, the form `manual_order_time` sends ([manual order times](#manual-order-and-cancel-times-are-offsetdatetime)). TWS accepted this
form for all three fields (live 2026-12-02, paper;
`docs/wire-facts/orders.md#good_till_date-good_after_time-and-time-condition-formats`).

A GTD order good through a whole day, sent as a bare `yyyymmdd`, uses the new
`OrderBuilder::good_till_day(time::Date)`. TWS accepts a date alone for GTD only; TWS chooses
the day's end and its zone (not probed).

`Order::good_till_date`, `Order::good_after_time` and `TimeCondition::time` stay `String`: TWS
echoes them as zoned text (`20261203 14:00:00 US/Eastern`), which the crate doesn't resolve.

```rust,ignore
use time::macros::{date, datetime};

// 5.x / earlier 6.0
let order = client.order(&contract).buy(100).limit(50.0).good_till_date("20261203 14:00:00 US/Eastern").build()?;
let order = client.order(&contract).buy(100).limit(50.0).good_till_date("20261203").build()?;
let order = client.order(&contract).buy(100).limit(50.0).good_after_time("20261203 09:45:00 US/Eastern").build()?;
let condition = time().greater_than("20261203 14:30:00 US/Eastern").build();

// 6.0
let order = client.order(&contract).buy(100).limit(50.0).good_till_date(datetime!(2026-12-03 14:00 -5)).build()?;
let order = client.order(&contract).buy(100).limit(50.0).good_till_day(date!(2026 - 12 - 03)).build()?;
let order = client.order(&contract).buy(100).limit(50.0).good_after_time(datetime!(2026-12-03 09:45 -5)).build()?;
let condition = time().greater_than(datetime!(2026-12-03 14:30 -5)).build();
```

The compiler flags every call. A time built by hand on `Order` or `TimeCondition` is still sent
as written.

### `attach_adjustable_stop` takes the parent's order id

`order_builder::attach_adjustable_stop` took the stop's `parent_id` from `parent.order_id`.
`place_order` sends the id passed with the order, not that field, and an order from the fluent
builder leaves it `0`, so the stop could carry `parent_id` 0, the unset value, instead of its parent's id. The
parent's id is now the first argument, and `parent.order_id` is not read.

```rust,ignore
// 5.x
parent.order_id = parent_id;
let stop = attach_adjustable_stop(&parent, 29.0, adjustment);

// 6.0
let stop = attach_adjustable_stop(parent_id, &parent, 29.0, adjustment);
```

### `ExerciseOptionsBuilder::submit` is `place`

`ExerciseOptionsBuilder::submit` (async and blocking) returned the exercise's order event stream,
while `OrderBuilder::submit` returns an order id and no stream. It is renamed `place`, after
`place_order`, which returns the same `Subscription<PlaceOrder>`. The arguments do not change. It
returns `Subscription<PlaceOrder>`, where 5.x returned `Subscription<ExerciseOptions>`; see
[`exercise_options` yields `PlaceOrder`](#exercise_options-yields-placeorder-exerciseoptions-is-removed).

```rust,ignore
// 5.x
let subscription = client.exercise_options(&contract).exercise(1).submit()?;

// 6.0
let subscription = client.exercise_options(&contract).exercise(1).place()?;
```

The compiler flags every call; the rename changes nothing else.

## Market data

### `TickType::Unknown` carries the tick id

`TickType` mapped any tick id it did not model to a unit `Unknown`, so a tick IBKR added later lost
its id on every market data stream. It now takes the shape of the [`ComboLegOpenClose` and `MarketDataType`](#combolegopenclose-and-marketdatatype-keep-unrecognized-codes) enums:

- **`Unknown(i32)`** holds the id as received. Match `TickType::Unknown(_)`, or bind the id.
- **The variants no longer have explicit discriminants**, so `tick_type as i32` no longer compiles.
  Use `i32::from(tick_type)`; `TickType::from(i32)` is unchanged for modeled ids.
- **`From<&str>` is replaced by `TickType::from_name(&str) -> Option<TickType>`**, which returns
  `None` for a name it doesn't know instead of `Unknown`. `name()` is its inverse. Both use the
  TWS API field names (`"bidSize"`, `"bidPrice"`), not the `Display` text.
- **`Display` of an unknown tick is `Unknown(<id>)`**, for example `Unknown(500)`, where it was
  `Unknown`.
- **`TickType::default()` is `Unknown(-1)`**, the same value as before.

```rust,ignore
// 5.x
let id = tick.tick_type as i32;
let bid_size = TickType::from("bidSize");
if tick.tick_type == TickType::Unknown { /* ... */ }

// 6.0
let id = i32::from(tick.tick_type);
let bid_size = TickType::from_name("bidSize"); // Option<TickType>
if let TickType::Unknown(id) = tick.tick_type { /* ... */ }
```

### `MarketDepth` and `MarketDepthL2` `operation` and `side` are enums

`MarketDepth::operation`, `MarketDepth::side`, `MarketDepthL2::operation` and `MarketDepthL2::side` held the wire codes as `i32`: operation `0` insert, `1` update, `2` delete; side `0` ask, `1` bid. They are now `market_data::realtime::DepthOperation` (`Insert`, `Update`, `Delete`) and `market_data::realtime::DepthSide` (`Ask`, `Bid`), each with `Unknown(i32)` for a code this version does not model, which keeps the code as received. `DepthOperation::from(i32)`, `DepthSide::from(i32)` and `i32::from(..)` convert between the two.

```rust,ignore
// 5.x
if row.side == 1 {
    match row.operation {
        0 | 1 => bids[row.position as usize] = Some((row.price, row.size)),
        2 => bids[row.position as usize] = None,
        _ => {}
    }
}

// 6.0
use ibapi::market_data::realtime::{DepthOperation, DepthSide};

if row.side == DepthSide::Bid {
    match row.operation {
        DepthOperation::Insert | DepthOperation::Update => bids[row.position as usize] = Some((row.price, row.size)),
        DepthOperation::Delete => bids[row.position as usize] = None,
        DepthOperation::Unknown(_) => {}
    }
}
let code = i32::from(row.operation); // where the wire code is needed
```

Match on the variants, or call `i32::from(..)` where the wire code is needed. The compiler finds every comparison with an integer.

Serialized, `operation` and `side` are the wire code ([wire enums](#wire-enums-serialize-in-their-wire-form)), the number 5.x wrote, so `MarketDepth` and `MarketDepthL2` JSON written by 5.x still deserializes. The `utoipa` schemas are integers, as before.

### `TickTypes` and `MarketDepths` gain `Reroute`

TWS answers a market data or market depth request for a CFD with the underlying contract to request in its place. Those frames reached no subscription and were dropped with an info-level log. A `market_data` subscription now yields them as `TickTypes::Reroute(Reroute)` and a `market_depth` subscription as `MarketDepths::Reroute(Reroute)`, where `market_data::realtime::Reroute` carries the underlying's `contract_id` and `exchange`. It is the last item: TWS has already ended the CFD request, so the stream ends after it and drop writes no cancel. Stock CFDs are rerouted to the stock; index CFDs are not. `Quote::apply` ignores `TickTypes::Reroute`.

```rust,ignore
// 5.x
match depth? {
    MarketDepths::MarketDepth(row) => apply(&mut book, row),
    MarketDepths::MarketDepthL2(row) => apply_l2(&mut book, row),
    MarketDepths::Reset => book.clear(),
}

// 6.0
match depth? {
    MarketDepths::MarketDepth(row) => apply(&mut book, row),
    MarketDepths::MarketDepthL2(row) => apply_l2(&mut book, row),
    MarketDepths::Reset => book.clear(),
    MarketDepths::Reroute(reroute) => resubscribe(reroute.contract_id, &reroute.exchange),
}
```

Add a `Reroute` arm to exhaustive matches on `TickTypes` and `MarketDepths`; on it, request the named contract on the named exchange. The compiler finds every exhaustive match, since neither enum is `#[non_exhaustive]`. It does not catch a match with a wildcard arm (`_ => {}`): that compiles unchanged and drops the reroute as silently as 5.x did. `MarketDepths` derives `Serialize` / `Deserialize`, and the new variant serializes as `{"Reroute":{"contract_id":..,"exchange":".."}}`, which a 5.x reader does not deserialize.

### Tick-by-tick and historical ticks share `TickLast`, `TickBidAsk` and `TickMidpoint`

A tick-by-tick frame carries the same three TWS tick messages as a historical ticks reply, but
5.x decoded them into two unrelated families of structs. Both requests now yield one set of
types, defined in `market_data` and re-exported from `market_data::realtime` and
`market_data::historical`. Field names follow the proto's (`time`, `price_bid`, `size_bid`);
each struct's attribute field is `attributes`.

| 5.x | 6.0 |
|---|---|
| `realtime::Trade` | `TickLast` |
| `realtime::BidAsk` | `TickBidAsk` |
| `realtime::MidPoint` | `TickMidpoint` |
| `realtime::TradeAttribute`, `realtime::BidAskAttribute` | `TickAttributeLast`, `TickAttributeBidAsk` |
| `Trade::trade_attribute`, `BidAsk::bid_ask_attribute` | `attributes` |
| `BidAsk::bid_price`, `ask_price`, `bid_size`, `ask_size` | `price_bid`, `price_ask`, `size_bid`, `size_ask` |
| `MidPoint::mid_point` | `price` |
| historical `timestamp` | `time` |
| historical `tick_attribute_last`, `tick_attribute_bid_ask` | `attributes` |
| historical `TickLast::size`, `TickBidAsk::size_bid`, `size_ask` (`Option<f64>`) | `f64` |
| historical `TickMidpoint::size` | removed: TWS sends `0` on every historical midpoint tick and no size on a live one |
| `HistoricalTicksBuilder::trade()` | `last()` |

```rust,ignore
// 5.x
let mut volume = 0.0;
let trades = client.tick_by_tick(&contract, 0).last()?;
for trade in trades.iter_data() {
    let trade = trade?;
    volume += trade.size;
    let unreported = trade.trade_attribute.unreported;
}
let quotes = client.tick_by_tick(&contract, 0).bid_ask(IgnoreSize::No)?;
// quote.bid_price, quote.ask_size, quote.bid_ask_attribute
let history = client.historical_ticks(&contract, 100).ending(end).trade()?;
// tick.timestamp, tick.tick_attribute_last, tick.size.unwrap_or(0.0)

// 6.0
let mut volume = 0.0;
let trades = client.tick_by_tick(&contract).last()?;
for trade in trades.iter_data() {
    let trade = trade?;
    volume += trade.size;
    let unreported = trade.attributes.unreported;
}
let quotes = client.tick_by_tick(&contract).bid_ask(IgnoreSize::No)?;
// quote.price_bid, quote.size_ask, quote.attributes
let history = client.historical_ticks(&contract).ending(end).count(100).last()?;
// tick.time, tick.attributes, tick.size
```

(`client` is a connected `Client`, `contract` a `Contract`, `end` an `OffsetDateTime`.)

The compiler finds every use of a removed type, a renamed field or `trade()`, and every
historical size used as an `Option` or read from a midpoint. It does not catch three runtime changes:

- A historical trade or bid/ask size TWS did not send (or sent as the unset sentinel) reads as
  `0.0`, where 5.x gave `None`. TWS sent one on every tick probed, live and historical
  ([wire facts](wire-facts/market-data.md#tick-by-tick-sizes-and-ignoresize)).
- The types derive `Serialize` / `Deserialize`, and the keys change with the field names
  (`timestamp` -> `time`, `bid_price` -> `price_bid`, `trade_attribute` -> `attributes`,
  `mid_point` -> `price`), so JSON written by 5.x for them no longer deserializes. The `utoipa`
  schema names change to match.
- Code that only prints or serializes a historical size still compiles but changes output:
  `{:?}` gives `100.0` where it gave `Some(100.0)`, and a stored `null` size no longer
  deserializes.

### Market data streams read on after 10197

TWS sends error 10197 "No market data during competing live session" on market data streams in
internet outages of 6 minutes or more, and while the account is logged in from a live session.
In both cases it resumed the ticks on the same request once the farms were back or the live
session logged out (live 2026-11-25 and 2026-11-30, paper TWS 223; 2026-12-01, paper IB Gateway
226; `docs/wire-facts/protocol.md`, "Internet cut" and "10197 from a competing live session").
The 5.x
subscription ended with `Err(Error::Notice)` on it and cancelled a request TWS would have served
again.

A `market_data(..).subscribe()` stream now yields the 10197 as `SubscriptionItem::Notice` and
keeps reading. A snapshot still ends on it: none was probed.

```rust,ignore
// 5.x: the stream ends; resubscribe yourself
for item in &client.market_data(&contract).subscribe()? {
    if let Err(Error::Notice(n)) = &item {
        if n.code == 10197 { /* the stream ended here */ }
    }
}

// 6.0: a notice; ticks resume on the same subscription
for item in &client.market_data(&contract).subscribe()? {
    match item {
        Ok(SubscriptionItem::Notice(n)) if n.code == 10197 => mark_gap(),
        Ok(SubscriptionItem::Data(tick)) => process(tick),
        _ => {}
    }
}
```

### Generic tick ids are `GenericTick`, not strings

A generic tick id is a number, and `market_data(..)` took it as text: `generic_ticks(&[&str])`
and `add_generic_tick(impl AsRef<str>)` sent any string as written. Both now take
`market_data::realtime::GenericTick` (also in the prelude), and the named ids are constants on
that type.

| 5.x | 6.0 |
|---|---|
| `generic_ticks(ticks: &[&str])` | `generic_ticks(ticks)`, any iterator of `GenericTick`s or `u16` numbers |
| `add_generic_tick(tick: impl AsRef<str>)` | `add_generic_tick(tick: impl Into<GenericTick>)` |
| `generic_tick::RT_VOLUME` (`&str`, and the other constants of that module) | `GenericTick::RT_VOLUME` |
| `generic_tick::ETF_NAV_BID` (deprecated since 5.1.0) | removed, no replacement |
| `generic_tick::ETF_NAV_FROZEN_LAST` (deprecated since 5.1.0) | removed; for the frozen NAV last price (tick 97) use `GenericTick::ETF_FROZEN_NAV_LAST` |
| module `market_data::realtime::generic_tick` | removed |

```rust,ignore
// 5.x
use ibapi::market_data::realtime::generic_tick;

let ticks = client.market_data(&contract)
    .generic_ticks(&[generic_tick::RT_VOLUME, "236"])
    .add_generic_tick("258")
    .subscribe()?;

// 6.0
use ibapi::market_data::realtime::GenericTick;

let ticks = client.market_data(&contract)
    .generic_ticks([GenericTick::RT_VOLUME, GenericTick::SHORTABLE])
    .add_generic_tick(258) // a `u16` converts, for an id without a constant
    .subscribe()?;
```

(`client` is a connected `Client`, `contract` a `Contract`.)

The compiler reports every call that passes text and every use of a removed constant. Ids are
sent as before, so nothing changes on the wire for a numeric id. What it does not catch:

- A number that is not a generic tick id, or not one TWS accepts for the contract, still
  compiles; TWS answers it with error 321.

`market_data(..)` can no longer send the news tokens `mdoff` and `292:<provider>`, which share
the generic tick field; use `Client::contract_news` or `Client::broad_tape_news`.

### `Quote` reads `None` for a side with no quote

TWS reports a side with no quote as size `0` and a placeholder price: `-1` for options and
indices, `-1` times the price magnifier (`-100`) for a magnified contract, and `0` for combos.
The two come in one price tick or as a price tick and a separate size tick. `Quote::apply` stored
them, so `quote.bid` read `Some(-1.0)` although the field's `Option` says "no bid" with `None`.
When a bid, ask or last side's stored price is `0` or below and its size `0`, `Quote::apply` now
sets that side's price and size to `None`. A placeholder price whose size never arrives, as in
some snapshots, stays stored with the size `None`. Neither value alone identifies the
placeholder: a calendar spread's real bid can be `-71` (with a size), and EUR.USD sends real last
prices with size `0`, which are still stored as sent.

```rust,ignore
// 5.x
let bid = quote.bid.filter(|&price| price > 0.0 || quote.bid_size != Some(0.0));

// 6.0
let bid = quote.bid; // None while TWS reports no bid
```

The compiler catches none of this. Code that read the placeholder from `Quote` to detect an empty
side sees `None` instead. The `TickPrice` and `TickPriceSize` ticks still carry the placeholder;
`QuoteSide::new(tick.price, tick.size)` applies the same rule to a `TickPriceSize`.

### `Quote` equality includes tick attributes

`Quote` gains `bid_attributes` and `ask_attributes`, and its `PartialEq` compares them. Two
quotes with the same prices and sizes but different `can_auto_execute`, `past_limit` or
`pre_open` flags now compare unequal. Code that deduplicates or prints on change with `==` sees
more changes; compare the fields it needs instead:

```rust,ignore
let changed = (quote.bid, quote.ask) != (previous.bid, previous.ask);
```

The compiler catches none of this. `Quote` is `#[non_exhaustive]`, so the new fields break no
struct literal outside the crate.

### `tick_by_tick` takes only the contract; `.history(n)` sets the tick count

`tick_by_tick(&contract, number_of_ticks)` took `numberOfTicks`, the count of recent ticks TWS
sends before the live stream, as an unchecked `i32` in second position, though most callers pass
0. It now takes only the contract. `TickByTickBuilder::history(n: u16)` sets the count, and it
defaults to 0, the C# client's default.

The count is a `u16`, not a `usize` like `HistoricalTicksBuilder::count`: neither the C# client
nor a probe gives it an upper bound to validate against, and a `u16` converts losslessly to the
`i32` wire field, so no value can fail.

TWS sends those ticks in one historical-ticks frame before the first live tick. 5.x dropped
that frame; 6.0 yields its ticks ([replayed ticks](#tick_by_tick-yields-the-ticks-historyn-replays)).

```rust,ignore
// 5.x
let trades = client.tick_by_tick(&contract, 0).last()?;
let quotes = client.tick_by_tick(&contract, 10).bid_ask(IgnoreSize::No)?;

// 6.0
let trades = client.tick_by_tick(&contract).last()?;
let quotes = client.tick_by_tick(&contract).history(10).bid_ask(IgnoreSize::No)?;
```

The compiler finds every call. A count held in an `i32` needs a conversion
(`u16::try_from(n)`; `ibapi::Error` has no `From<TryFromIntError>`, so `?` on it needs a
function returning `Box<dyn Error>`, or a `map_err`); a negative count, which TWS had to
interpret, can no longer be sent.

### `DepthMarketDataDescription` fields are typed

`market_depth_exchanges` returns `DepthMarketDataDescription`s. Three of their fields change:

| 5.x | 6.0 |
|---|---|
| `exchange_name: String` | `exchange: String`, as on `Reroute` and `TickLast` |
| `security_type: String`, empty when TWS sent none | `security_type: Option<SecurityType>`, `None` when TWS sends none |
| `aggregated_group: Option<String>`, the number TWS sends as text | `aggregated_group: Option<i32>` |

```rust,ignore
// 5.x
for d in client.market_depth_exchanges()? {
    if d.security_type == "STK" && d.aggregated_group.as_deref() == Some("1") {
        println!("{}", d.exchange_name);
    }
}

// 6.0
use ibapi::contracts::SecurityType;

for d in client.market_depth_exchanges()? {
    if d.security_type == Some(SecurityType::Stock) && d.aggregated_group == Some(1) {
        println!("{}", d.exchange);
    }
    let code = d.security_type.as_ref().map_or("", SecurityType::as_str); // the 5.x text
}
```

A security type code the crate doesn't model is `SecurityType::Unknown`, as for
`ContractDetails::underlying_security_type` ([`under_security_type`](#contractdetailsunder_security_type-is-optionsecuritytype)). The compiler finds every use. It doesn't catch the
`utoipa` schema: its `exchange_name` property is now `exchange`, `security_type` is nullable,
and `aggregated_group` is an integer. `DepthMarketDataDescription` had no serde derive in 5.x.

### `tick_by_tick` yields the ticks `history(n)` replays

TWS answers `history(n)` (5.x: a non-zero second argument to `tick_by_tick`) with one
historical-ticks frame before the first live tick, and 5.x dropped that frame, so the count had
no visible effect. In 6.0 the subscription yields the replayed ticks first, as the same
`TickLast`, `TickBidAsk` or `TickMidpoint` items as the live ones, then the live ticks. The stream
goes on after the replay.

Nothing marks where the replay ends and the live ticks begin, and the compiler flags nothing: a
loop that read only live ticks now sees past ones first. To keep the 5.x behavior, drop
`.history(n)` (the default sends 0, and TWS replays nothing). To tell them apart, compare each
tick's `time` with the time of the request. That is a heuristic on the local clock, so allow
for skew between it and TWS's; and a replayed tick can share the second of the first live one.

```rust,ignore
// 5.x: the 10 past trades were dropped; this loop saw live trades only
let trades = client.tick_by_tick(&contract, 10).last()?;

// 6.0: the loop sees the replayed trades first, then live ones
let trades = client.tick_by_tick(&contract).history(10).last()?;

// 6.0, live trades only, as 5.x behaved
let trades = client.tick_by_tick(&contract).last()?;
```

TWS doesn't replay exactly `n` ticks. Live, `n` of 1 to 10 drew from 0 to 38 ticks, `n` of 50
to 1000 a few more than `n`, always whole seconds of ticks; once no replay came at all
(`docs/wire-facts/market-data.md#tick-by-tick-history-arrives-as-a-historical-ticks-frame`).

### `snapshot_once` is `fetch_snapshot`, which returns a rejection as an error

`MarketDataBuilder::snapshot_once(timeout)` collected with `collect_for`, which logged a terminal
error and returned what it had. A rejected snapshot came back as `Ok` with the ticks read before
the error: live, a snapshot of VOD on LSE without the market data permission drew 10090, then
354, and `snapshot_once` returned `Ok` with one tick. A snapshot that timed out came back as `Ok`
with partial ticks.

`fetch_snapshot(timeout)` (async and blocking) replaces it, and returns:

| Outcome | 5.x `snapshot_once` | 6.0 `fetch_snapshot` |
|---|---|---|
| Snapshot end | `Ok(ticks)` | `Ok(ticks)` |
| TWS rejects the request (354, 10089, ...) | `Ok(ticks so far)` | `Err(Error::Notice(..))` |
| `timeout` passes first | `Ok(ticks so far)` | `Err(Error::Timeout)` |
| Stream closed without the end | `Ok(ticks so far)` | `Err(Error::UnexpectedEndOfStream)` |

```rust,ignore
// 5.x
let ticks = client.market_data(&contract).snapshot_once(Duration::from_secs(5))?;

// 6.0
let ticks = client.market_data(&contract).fetch_snapshot(Duration::from_secs(15))?;
```

The rename is what makes this a compile break: each call site is flagged, so check what it does
with an empty or partial result, and its timeout. TWS ends a snapshot itself about 11 s after
the request at the latest, with the ticks it has. Live, stocks, ES and EUR.USD ended in 0.2 to
0.6 s, but an after-hours option took 11.5 to 11.7 s (paper IB Gateway 226, 2026-12-02), so a
5 s timeout that returned that option's partial ticks before now returns `Err(Error::Timeout)`.
Use more than 11 s. To keep partial ticks, subscribe with `.snapshot().subscribe()`
and call `collect_for(timeout)` on the subscription: it returns the ticks read within `timeout` as
`Ok`, and after a rejection the error with the ticks read before it
([`CollectError`](#collect_for-and-collect_until-return-a-terminal-error-with-the-rows)).

### `market_depth` takes its row count as `u16`

`market_depth(&contract, number_of_rows)` took the row count as an `i32` and sent it unchecked,
so a negative count compiled and went to TWS. It now takes a `u16`, as
[`TickByTickBuilder::history`](#tick_by_tick-takes-only-the-contract-historyn-sets-the-tick-count)
and the [WSH `limit` setters](#wsh-limit-takes-u16-autofillis_specified-and-displaygroupupdatenew-are-removed)
do. A count of 0, which TWS rejects with error 321, makes `subscribe()` return
`Error::Validation` without sending.

```rust,ignore
// 5.x
let depth = client.market_depth(&contract, rows).subscribe()?; // rows: i32

// 6.0
// `?` on try_from needs a fn returning Box<dyn Error> (ibapi::Error has no From<TryFromIntError>)
let depth = client.market_depth(&contract, u16::try_from(rows)?).subscribe()?;
```

At compile time: a non-negative integer literal compiles unchanged and sends the same value; an
`i32` variable needs a conversion, and a negative literal no longer compiles.

At runtime, which the compiler will not catch: in 5.x `market_depth(&contract, 0).subscribe()`
returned `Ok`, and the subscription's first item was `Err(Error::Notice)` with TWS error 321. It
now returns `Error::Validation` with `ValidationError::InvalidField` from `subscribe()`, and
nothing is sent. No upper bound is checked. TWS may send fewer rows than requested
([wire facts](wire-facts/market-data.md#market-depth-rows)).

## Historical data

### `historical_data(..).stream()` is `subscribe_with_updates()`, yielding `HistoricalDataFrame`

The keep-up-to-date terminal is renamed `subscribe_with_updates()`, beside `subscribe()`, and both yield one enum, `HistoricalDataFrame`. `HistoricalBarUpdate` is gone:

| 5.x `HistoricalBarUpdate` | 6.0 `HistoricalDataFrame` |
|---|---|
| `Historical(HistoricalData)` | `Bars(Vec<Bar>)` |
| `Update(Bar)` | `Update(Bar)` |
| `End { start, end }` | `End { start, end }` |

`Historical` held a `HistoricalData` whose `start` and `end` were always `OffsetDateTime::UNIX_EPOCH` placeholders: TWS sends the requested window in a separate frame, which the stream already yields as `End { start, end }`. `Bars` holds only the bars. `historical_data(..).fetch()` and `HistoricalData` are unchanged.

```rust,ignore
// 5.x
let subscription = client.historical_data(&contract, BarSize::Min).duration(1.days()).stream()?;
for update in subscription.iter_data() {
    match update? {
        HistoricalBarUpdate::Historical(data) => println!("{} bars", data.bars.len()),
        HistoricalBarUpdate::Update(bar) => println!("{bar:?}"),
        HistoricalBarUpdate::End { start, end } => println!("{start} - {end}"),
    }
}

// 6.0
let subscription = client.historical_data(&contract, BarSize::Min).duration(1.days()).subscribe_with_updates()?;
for update in subscription.iter_data() {
    match update? {
        HistoricalDataFrame::Bars(bars) => println!("{} bars", bars.len()),
        HistoricalDataFrame::Update(bar) => println!("{bar:?}"),
        HistoricalDataFrame::End { start, end } => println!("{start} - {end}"),
    }
}
```

Rename the terminal and the type, bind the `Vec<Bar>` in the `Bars` arm, and take the window from `End`. The compiler finds all of these. It does not catch the serialized form: `HistoricalDataFrame` derives `Serialize` / `Deserialize` as `HistoricalBarUpdate` did, and the first frame is now `{"Bars":[..]}` where it was `{"Historical":{start, end, bars}}`, so JSON written by 5.x does not deserialize. The `utoipa` schema is renamed and updated the same way.

`subscribe()`, new in 6.0, never yields `Update`, but a `match` on its frames needs an arm for it. To trim with `HistoricalData::trim_to`, build `HistoricalData { start, end, bars }` from the `Bars` and `End` frames, as the `historical_data_subscribe` examples do.

### `Bar::volume`, `wap` and `count` are `Option`

On both bar types, realtime (`market_data::realtime::Bar`) and historical
(`market_data::historical::Bar`), `volume` and `wap` are `Option<f64>` and `count` is
`Option<i32>`. Each is `None` on a bar type without trade data: MIDPOINT, BID, ASK, BID_ASK and
the like. A TRADES bar in which nothing traded is `Some(0.0)` / `Some(0)`.

5.x had a different "not applicable" per field. A realtime bar decoded the volume and WAP TWS
leaves out as `0.0`, the same as a quiet TRADES bar, and kept `count` as the `-1` TWS sends.
A historical bar kept the `-1` TWS sends for all three, so summing `volume` over MIDPOINT
bars gave a negative total.

The rule goes by value, not by `WhatToShow`: volume and count are `None` when TWS leaves them
out or sends `-1`, and WAP is `None` whenever volume is. ADJUSTED_LAST and AGGTRADES bars carry
real trade values. HISTORICAL_VOLATILITY and OPTION_IMPLIED_VOLATILITY bars come through as
volume `Some(1.0)` and count `Some(0)`, neither a traded quantity.

```rust,ignore
// 5.x
println!("volume {} vwap {:.2} trades {}", bar.volume, bar.wap, bar.count);
if bar.count != -1 { /* TRADES bar */ }

// 6.0
if let (Some(volume), Some(wap), Some(count)) = (bar.volume, bar.wap, bar.count) {
    println!("volume {volume} vwap {wap:.2} trades {count}");
}
if bar.count.is_some() { /* bar with trade data */ }
let volume = bar.volume.unwrap_or(0.0); // where a plain number is wanted
```

The compiler finds every use as `f64` or `i32`. It doesn't catch the serialized form: both
types derive `Serialize` / `Deserialize`, and an absent value now serializes as `null`; the
`utoipa` schemas mark the three fields nullable. JSON written by 5.x still deserializes, but a
stored `-1` reads back as `Some(-1.0)` / `Some(-1)`, not `None`, and a realtime bar's stored
`0` volume as `Some(0.0)`. Re-fetch, or map `-1` to `None` after loading, where the
distinction matters.

### `historical_data` and `Contract::spread` reject a missing or conflicting setting at compile time

Both builders returned `Error::InvalidArgument` from the terminal for a call that could never
succeed. They now carry a type parameter that records what has been set, and the terminal
exists only once the call is complete, so the compiler rejects these instead.

**`HistoricalDataBuilder<'a, C, D = Missing>`.** `D` is one of the states in
`market_data::historical::date_spec`:

| Calls | State | Terminals |
|---|---|---|
| none | `Missing` | none |
| `.ending(t)` | `EndingOnly` | none |
| `.duration(d)` | `DurationOnly` | `fetch`, `subscribe`, `subscribe_with_updates` |
| `.duration(d).ending(t)` or `.ending(t).duration(d)` | `DurationEnding` | `fetch`, `subscribe` |
| `.between(start, end)` | `Between` | `fetch`, `subscribe` |

These no longer compile, where each returned `Error::InvalidArgument`:

```rust,ignore
// no date range
client.historical_data(&contract, BarSize::Hour).fetch()?;
// `between` mixed with `duration` or `ending`
client.historical_data(&contract, BarSize::Hour).duration(7.days()).between(start, end).fetch()?;
// `subscribe_with_updates` after `ending` or `between`: TWS streams only a range ending now
client.historical_data(&contract, BarSize::Hour).duration(1.days()).ending(t).subscribe_with_updates()?;
```

A second call to `duration`, `ending` or `between` no longer replaces the first; it doesn't
compile either. Code that names the builder type, such as a helper that takes or returns one,
adds the state: retype it as `HistoricalDataBuilder<'a, Client, DurationOnly>`. Without it the
type is the `Missing` start state.

An optional end date can no longer be applied in place, since `.ending(t)` changes the type:
`if let Some(t) = end { builder = builder.ending(t); }` fails with E0308. Branch into a function
generic over `date_spec::DateSpec`, which every complete state implements:

```rust,ignore
// 5.x
let mut builder = client.historical_data(&contract, BarSize::Hour).duration(1.days());
if let Some(t) = end {
    builder = builder.ending(t);
}
let bars = builder.fetch()?;

// 6.0
fn fetch<D: DateSpec>(builder: HistoricalDataBuilder<'_, Client, D>) -> Result<HistoricalData, Error> {
    builder.fetch()
}
let builder = client.historical_data(&contract, BarSize::Hour).duration(1.days());
let bars = match end {
    Some(t) => fetch(builder.ending(t))?,
    None => fetch(builder)?,
};
```

The checks that depend on a runtime value still fail at runtime: `ending` on a continuous future
and `buffer_limit` with `fetch` return `Error::InvalidArgument`; `between` with `end <= start`,
and `between` on a continuous future starting at or after now, return
`ValidationError::InvalidRange` ([`InvalidRange`](#a-reversed-between-range-is-validationerrorinvalidrange)).

**`SpreadBuilder<L = Missing>`.** `build()` exists only on `SpreadBuilder<HasLegs>`, which
`add_leg(..).done()` and every preset (`vertical`, `straddle`, `iron_condor`, ...) return.
`build()` returns `Result<Contract, ValidationError>`, was `Result<Contract, Error>`. An empty
symbol ([`Contract::spread` takes the combo symbol](#contractspread-takes-the-combo-symbol) made the symbol required), the one check left, is a bad value rather than a caller
bug, so it is `ValidationError::InvalidField { field: "Contract::symbol", .. }`, not
`Error::InvalidArgument`:

```rust,ignore
// 5.x
let spread = Contract::spread().build(); // Err(Error::InvalidArgument(..)) at runtime

// 6.0
let spread = Contract::spread("AAPL").build(); // doesn't compile: no legs
match Contract::spread(symbol).vertical(long, short).build() {
    Err(ValidationError::InvalidField { field: "Contract::symbol", .. }) => { /* empty symbol */ }
    // ...
}
```

`?` in a function returning `ibapi::Error` still compiles, now giving `Error::Validation`. Retype
a helper `fn(SpreadBuilder) -> SpreadBuilder` that adds legs as
`fn(SpreadBuilder) -> SpreadBuilder<HasLegs>`.

Legs from a runtime list can no longer be folded into one binding, since the first leg changes the
type. Add the first leg, then fold the rest; an empty list is now the caller's to report:

```rust,ignore
// 5.x
let mut spread = Contract::spread(symbol);
for (id, action) in legs {
    spread = spread.add_leg(id, action).done();
}
let contract = spread.build()?; // Err(InvalidArgument) for no legs

// 6.0
let mut legs = legs.into_iter();
let Some((id, action)) = legs.next() else {
    return Err(/* no legs: the caller's error now */);
};
let spread = legs.fold(Contract::spread(symbol).add_leg(id, action).done(), |spread, (id, action)| {
    spread.add_leg(id, action).done()
});
let contract = spread.build()?;
```

### `historical_ticks` returns the ticks; `TickSubscription` is removed

A historical ticks reply is finite: TWS sends the ticks and marks the reply complete, in one
frame in every capture taken ([wire facts](wire-facts/market-data.md#historical-ticks-reply)).
The builder terminals now wait for the complete reply and return it, as
`historical_data(..).fetch()` does for bars, instead of handing back a `TickSubscription` to
iterate.

| Item (sync and async) | 5.x | 6.0 |
|---|---|---|
| `HistoricalTicksBuilder::last()` (5.x `trade()`, [shared tick types](#tick-by-tick-and-historical-ticks-share-ticklast-tickbidask-and-tickmidpoint)) | `TickSubscription<TickLast>` | `Vec<TickLast>` |
| `HistoricalTicksBuilder::mid_point()` | `TickSubscription<TickMidpoint>` | `Vec<TickMidpoint>` |
| `HistoricalTicksBuilder::bid_ask(..)` | `TickSubscription<TickBidAsk>` | `Vec<TickBidAsk>` |
| `TickSubscription`, `TickSubscriptionIter`, `TickSubscriptionOwnedIter`, `TickSubscriptionTryIter`, `TickSubscriptionTimeoutIter`, `TickDecoder` | public | removed |
| `Client::cancel_historical_ticks(request_id)` | public | removed |
| `Client::historical_ticks(contract, number_of_ticks)` | count required, `i32` | `historical_ticks(contract)`; `.count(n)` after the anchor, `usize`, default 1000 |
| `HistoricalTicksBuilder::starting` / `ending` | either, both or neither | exactly one, before any terminal |

```rust,ignore
// client: ibapi::client::blocking::Client (the async terminals add `.await`), contract: Contract,
// end: OffsetDateTime

// 5.x
let ticks = client.historical_ticks(&contract, 100).ending(end).trade()?;
for tick in ticks.iter_data() {
    let tick = tick?; // a TWS rejection or a dropped connection surfaced here
    println!("{tick:?}");
}

// 6.0
let ticks = client.historical_ticks(&contract).ending(end).count(100).last()?; // ... and surfaces here now
for tick in &ticks {
    println!("{tick:?}");
}
```

The compiler finds every use of the removed types and every loop that treated the result as a
subscription. What it does not show:

- **Errors move to the terminal.** A TWS rejection (`Error::Notice`), a connection that closes
  before the reply is complete (`Error::UnexpectedEndOfStream`) and a `one_shot_timeout`
  (`Error::Timeout`) are returned by `last()` / `mid_point()` / `bid_ask(..)`. A reply that
  stops part-way is an error, never a shorter `Vec`.
- **Notices are not delivered.** The informational notices TWS sends with the reply (2188) are
  skipped, as `fetch()` skips them; they were `SubscriptionItem::Notice` items before.
- **The request is resent after a connection reset**, as the crate's other one-shots are.
- **The count follows the anchor.** `historical_ticks` takes only the contract. `.count(n)`
  comes after `starting` or `ending`, takes a `usize` like `latest(limit, end)`, and defaults to 1000, the most TWS serves. A count outside
  1 to 1000 now fails the terminal with `Error::Validation` and nothing is sent, where TWS
  rejected it before (321 for 0, 10187 above 1000). The new paging
  entry points, `between(start, end)` and `latest(limit, end)`, take no count: they page in
  1000-tick requests.
- **Exactly one anchor.** TWS rejects a request with neither a start nor an end (10187), and
  given both it ignores the end and answers from the start (live: 2026-11-28). The terminals now
  exist only after `starting` or `ending`, which can't both be called, so the compiler flags
  both mistakes.
- **There is no handle to cancel.** The blocking terminal returns when the reply is complete
  and cannot be cancelled from another thread; a `one_shot_timeout` bounds it and cancels the
  request at TWS. Dropping the async terminal's future before the reply is complete cancels
  the request at TWS. The cancel is written from server 215, the version
  `cancel_historical_ticks` required. That is why `cancel_historical_ticks` and
  `TickSubscription::request_id()` are gone.

### `resubscribing` reopens historical bars that TWS ended with 10182; `Gap::LiveUpdatesLost`

During an internet outage the API connection stays up, so `Client::resubscribing` saw no
reconnect. TWS ends a historical bar request with live updates (`subscribe_with_updates`) with
error 10182 "Failed to request live updates (disconnected)." when the request's HMDS farm breaks,
and never serves that request again (live 2026-11-30, paper TWS 223). The 5.x stream ended with
`Err(Error::Notice)` on it.

The 6.0 stream logs the 10182, waits until TWS reports a recovery (the 1102, or each HMDS farm it
reported broken back), opens the request again, and yields `SubscriptionItem::Gap(Gap::LiveUpdatesLost)`
before the new request's first item. The new `Bars` hold the outage's bars and overlap the ones
already received: replace your bars, don't append. The wait has no time limit; drop the async
stream, or disconnect the client, to stop it.

`Gap` gains the `LiveUpdatesLost` variant. A `match` on `Gap` without a wildcard arm needs one
for it, including one over `NoticeEvent::Gap`, which never carries it: the notice stream shares
the `Gap` type.

```rust,ignore
// 5.x: the stream ends on the farm loss
for item in client.resubscribing(open) {
    if let Err(Error::Notice(n)) = &item {
        if n.code == 10182 { /* open the request again yourself, once the farm is back */ }
    }
}

// 6.0: a gap, then the reopened request's bars
for item in client.resubscribing(open) {
    match item {
        Ok(SubscriptionItem::Gap(Gap::LiveUpdatesLost)) => bars.clear(), // the next Bars replace them
        Ok(SubscriptionItem::Data(frame)) => process(frame),
        _ => {}
    }
}
```

### A reversed `between` range is `ValidationError::InvalidRange`

`historical_data(..).between(start, end)` and `historical_ticks(..).between(start, end)` with
`end <= start`, and `historical_data(..).between(start, end)` on a continuous future with `start`
at or after now, returned `Error::InvalidArgument` with a message. They now return
`Error::Validation(ValidationError::InvalidRange { start, end, reason })`, with the range as
passed. A range computed at runtime, such as a backfill resuming from its last tick, can be
matched without parsing the message.

```rust,ignore
// 5.x
match client.historical_data(&contract, BarSize::Hour).between(start, end).fetch() {
    Err(Error::InvalidArgument(msg)) if msg.contains("end > start") => skip(),
    other => handle(other),
}

// 6.0
use ibapi::builder::ValidationError;

match client.historical_data(&contract, BarSize::Hour).between(start, end).fetch() {
    Err(Error::Validation(ValidationError::InvalidRange { .. })) => skip(),
    other => handle(other),
}
```

For `historical_ticks`, the error is the `error` field of the `TicksBetweenError`.

The compiler does not catch this: an arm matching `Error::InvalidArgument` for these checks still
compiles and no longer matches. Search for `InvalidArgument` near `between` calls. `.ending()` on
a continuous future and `buffer_limit` with `fetch` still return `Error::InvalidArgument`.

### `historical_schedules` is `historical_schedule`

The method returns one `Schedule`, so its name is singular now. Only the name changed; the
builder, its `ending(..)` and its `fetch()` are as before. The examples are renamed to match:
`historical_schedule`, `historical_schedule_ending_now` and `async_historical_schedule`.

```rust,ignore
// 5.x
let schedule = client.historical_schedules(&contract, 30.days()).fetch()?;

// 6.0
let schedule = client.historical_schedule(&contract, 30.days()).fetch()?;
```

The compiler finds every call.

### `histogram_data` takes a `Duration` period before `trading_hours`

`Client::histogram_data` (async and blocking) took `(contract, trading_hours, period: BarSize)`.
TWS's period is how far back the histogram reaches, and it takes any count of seconds through
years, but a `BarSize` could only send one day, one week or one month, and allowed meaningless
values such as `Sec5`. It now takes `(contract, period: Duration, trading_hours)`, the
`historical::Duration` that `historical_data` uses, with `trading_hours` last as in
`head_timestamp`.

```rust,ignore
use ibapi::market_data::historical::ToDuration; // for 1.weeks(), 3.days()

// 5.x
client.histogram_data(&contract, TradingHours::Regular, BarSize::Week)?;

// 6.0
client.histogram_data(&contract, 1.weeks(), TradingHours::Regular)?; // or Duration::WEEK
client.histogram_data(&contract, 3.days(), TradingHours::Regular)?;
```

`BarSize::Day`, `Week` and `Month` become `Duration::DAY`, `WEEK` and `MONTH`. A zero or negative
count returns `Error::Validation` without sending; TWS rejects it with 321.

## Accounts and portfolio

### PnL figures are `Option<f64>`

`PnLSingle::daily_pnl`, `unrealized_pnl`, `realized_pnl` and `value`, and `PnL::daily_pnl`, were `f64`. A figure TWS left out of the frame decoded as `0.0`, indistinguishable from a real zero. TWS leaves out `unrealized_pnl` for a flat position, for one. They are now `Option<f64>`, `None` for a figure TWS left out, as `PnL::unrealized_pnl` and `realized_pnl` already were.

```rust,ignore
// 5.x
println!("daily {:.2}", pnl.daily_pnl);

// 6.0
if let Some(daily) = pnl.daily_pnl {
    println!("daily {daily:.2}");
}
let daily = pnl.daily_pnl.unwrap_or(0.0); // where the old numeric reading is wanted
```

Handle `None`, or call `unwrap_or(0.0)` where the old reading of an unset figure as `0.0` is wanted. The compiler finds every use of the five fields as `f64`.

The compiler does not catch the serialized form. `PnL` and `PnLSingle` derive `Serialize` / `Deserialize`, and an unset figure now serializes as `null`, where it was a number; the `utoipa` schemas mark the five fields nullable. JSON written by 5.x still deserializes, but an unset figure stored as `0` reads back as `Some(0.0)`, not `None`.

### `account_updates_multi` takes a `LedgerOnly`

`Client::account_updates_multi` (async and blocking) takes `ledger_only: accounts::LedgerOnly`, TWS's `ledgerAndNLV` flag for the account-updates-by-model request. `LedgerOnly::Yes` delivers only the per-currency ledger keys (`CashBalance`, `NetLiquidationByCurrency`, ...), TWS's light-weight request; `LedgerOnly::No` delivers those plus the account-level keys (`NetLiquidation`, `BuyingPower`, `AvailableFunds`, ...). The ledger keys carry a `$LEDGER-` prefix (`$LEDGER-CashBalance`) only when the TWS/Gateway API setting "Prepend '$LEDGER-' prefix to per-currency account values" is on. 5.x always sent `Yes`, so the account-level keys could not be requested.

```rust,ignore
use ibapi::accounts::LedgerOnly;

// 5.x
let updates = client.account_updates_multi(Some(&account), None)?;

// 6.0: `LedgerOnly::Yes` keeps the 5.x request
let updates = client.account_updates_multi(LedgerOnly::Yes).account(&account).subscribe()?;
// or ask for the account-level keys as well
let updates = client.account_updates_multi(LedgerOnly::No).account(&account).subscribe()?;
```

Add the argument. The compiler finds every call that lacks it. It does not choose the value for you, and `LedgerOnly` has no default: pass `Yes` to receive what 5.x received, or `No` to receive the account-level keys as well, as verified against a live gateway (`docs/wire-facts/accounts.md`). The method also returns a builder now; see [optional account and model filters](#optional-account-and-model-filters-are-builder-setters).

### `positions()` ends on notice 2151 before its `PositionEnd`

During an internet outage (after a 1100) TWS answers a new positions request with 2151,
"Positions info is not available yet.", with no request id. After that it sends nothing more
for the request, even after connectivity returns. In 5.x the 2151 reached only `notice_stream`,
and the `positions()` subscription waited for a `PositionEnd` that never came (#1323).

In 6.0 a positions subscription that has not yet received its `PositionEnd` ends with
`Err(Error::Notice(notice))`, where `notice.code == POSITIONS_UNAVAILABLE_CODE`. A subscription
that already has its `PositionEnd` is a live stream that TWS resumes after the outage. It yields
the 2151 as `SubscriptionItem::Notice` and stays open. `notice_stream` still gets the 2151.

```rust,ignore
// 5.x: during an outage this loop never reached PositionEnd or an error
// 6.0: it gets Err(Notice(2151)) instead
for update in subscription.iter_data() {
    match update {
        Ok(PositionUpdate::Position(position)) => println!("{position:?}"),
        Ok(PositionUpdate::End) => break,
        Err(Error::Notice(n)) if n.code == POSITIONS_UNAVAILABLE_CODE => {
            // TWS will not answer this request. Request positions again after the 1102
            // (expected to be answered; unverified on this client after a 2151).
            break;
        }
        Err(e) => return Err(e),
    }
}
```

A loop that treated every `Err` from `positions()` as a lost connection now also sees the 2151.
Check `notice.code` to tell them apart.

### `request_fa` is `fa_config`; `subscribe_to_group_events` is `display_group_events`

These were the only `request_*` / `subscribe_*` methods on `Client`; the getters around them are
named for what they return (`display_groups`, `family_codes`, …). Both are renamed (async and
blocking) with no deprecated alias. Arguments and return types are unchanged.
`display_group_events` pairs with `display_groups()`.

```rust,ignore
// 5.x
let cfg = client.request_fa(FaDataType::Groups)?;
let group = client.subscribe_to_group_events(1)?;

// 6.0
let cfg = client.fa_config(FaDataType::Groups)?;
let group = client.display_group_events(1)?;
```

The examples are renamed to match: `fa_config` / `async_fa_config`.

### `PositionUpdate::End`, `PositionUpdateMulti::End` and `FamilyCode::account`

`PositionUpdate::PositionEnd` and `PositionUpdateMulti::PositionEnd` are `End`, as in
`AccountUpdate`, `AccountUpdateMulti`, `AccountSummaryResult` and `HistoricalDataFrame`.
`FamilyCode::account_id` is `account`, as in `Position`, `PositionMulti` and the other account
structs.

```rust,ignore
// 5.x
PositionUpdate::PositionEnd => break,
println!("{}", family_code.account_id);

// 6.0
PositionUpdate::End => break,
println!("{}", family_code.account);
```

The compiler finds every use. It doesn't catch the serialized form: `FamilyCode` derives
`Serialize` / `Deserialize`, and its key is now `account`, so JSON written by 5.x with
`account_id` no longer deserializes.

### Account newtypes live at `accounts::`; `account_summary` takes `impl Into<AccountGroup>`

`accounts::types` is crate-private. `AccountId`, `ModelCode` and `AccountGroup` are re-exported
at `ibapi::accounts`, as `ContractId` is at `ibapi::contracts`, and stay in the prelude.

```rust,ignore
// 5.x
use ibapi::accounts::types::{AccountGroup, AccountId, ModelCode};
// 6.0
use ibapi::accounts::{AccountGroup, AccountId, ModelCode};
```

`account_summary` and `account_summary_snapshots` (async and blocking) take
`group: impl Into<AccountGroup>` instead of `&AccountGroup`, like the id parameters ([id parameters](#ids-go-in-as-impl-intoxid-and-come-out-raw)).
`AccountGroup` gains `From<&String>` and `From<&AccountGroup>`, so `&str`, `String`, `&String`,
`AccountGroup` and `&AccountGroup` all compile. Like `AccountId`, it also converts into `String`,
derefs to `str` and implements `Hash`. An argument that took its type from the
parameter (`&name.into()`) no longer does.

```rust,ignore
// 5.x
let summary = client.account_summary(&AccountGroup("All".to_string()), AccountSummaryTags::ALL)?;
// 6.0
let summary = client.account_summary("All", AccountSummaryTags::ALL)?;
```

### `AccountSummaryTags::REQ_T_EQUITY` and `REQ_T_MARGIN` are `REG_T_EQUITY` and `REG_T_MARGIN`

The two constants send `"RegTEquity"` and `"RegTMargin"` (Regulation T), which their names
misspelled as `REQ_T`. They are renamed with no alias; the values are unchanged.
`AccountSummaryTags` is an empty enum instead of an empty struct, so the other constants keep
their paths but `AccountSummaryTags {}` no longer constructs a value.

```rust,ignore
// 5.x
let tags = &[AccountSummaryTags::REQ_T_EQUITY, AccountSummaryTags::REQ_T_MARGIN];
// 6.0
let tags = &[AccountSummaryTags::REG_T_EQUITY, AccountSummaryTags::REG_T_MARGIN];
let summary = client.account_summary("All", tags)?;
```

The compiler finds every use. Nothing changes on the wire, and `AccountSummaryTags::ALL` holds
the same 30 tags: every constant except `LEDGER`, with `LEDGER_ALL` in its place.

## News, scanner and WSH

### `ArticleType` keeps unrecognized codes

In 5.x, `From<i32> for ArticleType` read any code it did not model as `Text`. `news_article`
did not use it; since 5.4.0 it has returned `Error::Parse` for such a code and dropped the
article. `ArticleType` now takes the shape of the other integer-coded enums ([unrecognized codes](#combolegopenclose-and-marketdatatype-keep-unrecognized-codes)):

- **A new `Unknown(i32)` variant.** `news_article` returns the article with
  `ArticleType::Unknown(code)` and the body passed through unchanged; it no longer fails.
  `From<i32>` returns `Unknown(code)` outside `0` (`Text`) and `1` (`Binary`). The new
  `From<ArticleType> for i32` returns the code unchanged.
- **The variants no longer have explicit discriminants**, so `value as i32` no longer compiles.
  Use `i32::from(value)`.
- An exhaustive `match` needs an arm for `Unknown`. `ArticleType` is now also `Copy` and `Eq`.

```rust,ignore
// 6.0
match article.article_type {
    ArticleType::Text => { /* HTML or plain text */ }
    ArticleType::Binary => { /* Base64; decode it */ }
    ArticleType::Unknown(code) => { /* a type this version doesn't model */ }
}
```

### `NewsArticle::time` is `Option`

An article with no time, or one the client couldn't parse, arrived dated 1970-01-01, which
looked like a real date to code that sorts or filters by time. A tick news timestamp out of
range instead ended the `contract_news` or `broad_tape_news` subscription with `Error::Parse`.
Now:

- **`NewsArticle::time` is `Option<OffsetDateTime>`**, `None` in all of those cases. The
  subscription carries on, and unparseable text or an out-of-range timestamp is logged with
  `log::warn!` and the raw value.
- **Serde:** an unset time serializes as `null`.

```rust,ignore
// 5.x
println!("{}", article.time);
articles.sort_by_key(|a| a.time);

// 6.0
match article.time {
    Some(time) => println!("{time}"),
    None => println!("time unknown"),
}
articles.sort_by_key(|a| a.time); // None sorts first
```

A later change renames the type `NewsHeadline` ([`NewsArticle` is `NewsHeadline`](#newsarticle-is-newsheadline-extra_data-is-optionstring)).

### `NewsBulletin::message_type` is a `BulletinType`

`NewsBulletin::message_type` held the bulletin's wire code as an `i32`: `1` regular bulletin, `2` exchange no longer available for trading, `3` exchange available for trading. It is now a `news::BulletinType` with a variant for each of those codes and `Unknown(i32)` for a code this version does not model, which keeps the code as received. `BulletinType::from(i32)` and `i32::from(BulletinType)` convert between the two.

```rust,ignore
// 5.x
match bulletin.message_type {
    2 => mark_closed(&bulletin.exchange),
    3 => mark_open(&bulletin.exchange),
    _ => {}
}

// 6.0
use ibapi::news::BulletinType;

match bulletin.message_type {
    BulletinType::ExchangeUnavailable => mark_closed(&bulletin.exchange),
    BulletinType::ExchangeAvailable => mark_open(&bulletin.exchange),
    BulletinType::Regular | BulletinType::Unknown(_) => {}
}
let code = i32::from(bulletin.message_type); // where the wire code is needed
```

Match on the variants, or call `i32::from(..)` where the wire code is needed. The compiler finds every comparison with an integer.

Serialized, `message_type` is the wire code ([wire enums](#wire-enums-serialize-in-their-wire-form)), the number 5.x wrote, so `NewsBulletin` JSON written by 5.x still deserializes. The `utoipa` schema is an integer, as before.

### `historical_news` takes `total_results: u16`

`Client::historical_news` (async and blocking) took `total_results: u8`, which capped a request at 255 headlines. IB documents the maximum as 300. The parameter is now `u16`.

```rust,ignore
// 5.x
let total_results: u8 = 255;
let headlines = client.historical_news(contract_id, &["BRFG"], start, end, total_results)?;

// 6.0 (with the builder from the next section)
let total_results: u16 = 300;
let headlines = client.historical_news(contract_id, &["BRFG"]).since(start).limit(total_results).subscribe()?;
```

Integer literals and untyped bindings compile unchanged. Where the argument is a typed `u8`, the compiler reports it; convert with `.into()` or declare it `u16`. The compiler does not check the range: the crate sends any `u16` as given. TWS returns at most 300 headlines for a larger value, without a notice, and rejects 0 with error 321 ([wire facts](wire-facts/news.md#historical-news-total_results-range)).

A later change, [`historical_news` returns a builder](#historical_news-returns-a-builder), replaces the signature with a builder; `total_results` is now `.limit(n)`.

### `historical_news` returns a builder

`Client::historical_news` (async and blocking) took `start_time`, `end_time` and
`total_results` and returned the headline stream. It now takes `contract_id` and
`provider_codes` and returns a `HistoricalNewsBuilder`:

- `.before(time)`: headlines strictly before `time`.
- `.since(time)`: headlines at or after `time`.
- `.limit(n)`: at most `n` headlines, 1 – 300; default 300.
- `.subscribe()`: the stream `historical_news` returned.
- `.page()`: a `HistoricalNewsPage`, the headlines plus TWS's `has_more` flag.

```rust,ignore
// 5.x
let headlines = client.historical_news(contract_id, &["BRFG"], start, end, 10)?;

// 6.0
let headlines = client.historical_news(contract_id, &["BRFG"]).since(start).limit(10).subscribe()?;
```

**Results change.** The 5.x range had no effect: the times were sent in a format TWS ignores
without a notice, so every request returned the newest headlines. TWS also uses only one bound per
request: given both, it reads the start time as the newest bound and ignores the end time
([wire facts](wire-facts/news.md#historical-news-range-and-has_more)). So pick the bound that
matches the intent. For "what happened since `start`", use `.since(start)`. For "the latest
headlines before `end`", use `.before(end)`.
A 5.x call whose range was not the latest headlines returned the wrong ones; the same call with a
bound now returns what it asked for.

The compiler reports every call. Nothing it can check depends on which bound you choose.

### `NewsArticle` is `NewsHeadline`; `extra_data` is `Option<String>`

The items of `contract_news`, `broad_tape_news` and `historical_news` are headlines: a time,
provider, article id and headline. The article itself comes from `news_article` as
`NewsArticleBody`, and IB's own `NewsArticle` message is that body. Three changes:

- **`news::NewsArticle` is `news::NewsHeadline`.** The field names are the same, and the method
  names do not change.
- **`extra_data` is `Option<String>`.** `historical_news` headlines always had it empty, since
  TWS's historical news message has no such field; it is now `None` for them, and for a
  `contract_news` or `broad_tape_news` headline when TWS sends it absent or empty.
- **`HistoricalNewsPage::articles` is `headlines`.** `HistoricalNewsPage` is new in 6.0, so no
  5.x code uses it.

```rust,ignore
// 5.x
use ibapi::news::NewsArticle;

fn show(article: &NewsArticle) {
    if !article.extra_data.is_empty() {
        println!("{}", article.extra_data);
    }
}

// 6.0
use ibapi::news::NewsHeadline;

fn show(headline: &NewsHeadline) {
    if let Some(extra_data) = &headline.extra_data {
        println!("{extra_data}");
    }
}
```

The compiler reports each use of the type name and each `String` use of `extra_data`. What it
does not catch:

- **Serialized:** `extra_data` is `null` where 5.x wrote `""`. JSON written by 5.x still loads:
  `""`, `null` and a missing key all give `None`.
- **Debug output:** a `{:?}` of `extra_data` compiles and prints `Some("...")` or `None`.
- **In the `utoipa` schema** the type's name is `NewsHeadline`, and `extra_data` is nullable.

### `ScannerSubscription::new` takes the instrument and scan code; filters move into the struct

TWS rejects a scan that has no instrument or no scan code (error 162,
[wire facts](wire-facts/scanner.md#scanner-required-fields-and-maturity-filters)), and
`ScannerSubscription::default()` was such a scan. The two are now required by the constructor,
and the other fields that did not match what TWS reads are retyped.

| 5.x | 6.0 |
|---|---|
| `ScannerSubscription::default()`, `..Default::default()` | `ScannerSubscription::new(instrument, scan_code)`; no `Default` |
| `instrument: Option<String>`, `scan_code: Option<String>` | `String` |
| `above_volume: Option<i32>`, `average_option_volume_above: Option<i32>` | `Option<i64>` |
| `maturity_date_above: Option<String>`, `maturity_date_below: Option<String>` | `Option<time::Date>` |
| `scanner_subscription(&subscription, &filter)` (sync and async) | `scanner_subscription(&subscription)`, with the tag-values in `subscription.filter_options` |

```rust,ignore
// 5.x
let subscription = ScannerSubscription {
    instrument: Some("BOND".to_string()),
    location_code: Some("BOND.US".to_string()),
    scan_code: Some("NEAR_MATURITY_DATE".to_string()),
    maturity_date_above: Some("20300101".to_string()),
    ..Default::default()
};
let filter = vec![TagValue { tag: "couponRateAbove".to_string(), value: "2".to_string() }];
let rows = client.scanner_subscription(&subscription, &filter)?;

// 6.0
let subscription = ScannerSubscription {
    location_code: Some("BOND.US".to_string()),
    maturity_date_above: Some(date!(2030 - 01 - 01)), // time::macros::date
    filter_options: vec![TagValue { tag: "couponRateAbove".to_string(), value: "2".to_string() }],
    ..ScannerSubscription::new("BOND", "NEAR_MATURITY_DATE")
};
let rows = client.scanner_subscription(&subscription)?;
```

(`client` is a connected `Client`.)

The compiler reports each of these: a `Default` use, an `Option` for the instrument or scan
code, a maturity date given as text, and the second argument. An integer literal for a volume
compiles unchanged; an `i32` variable needs `i64::from(..)`. What it does not catch:

- A maturity date is sent as `YYYYMMDD`, the one form TWS applied. In 5.x any text was sent as
  written, and TWS answered another form with error 162 "Invalid Maturity Date Filter".
- An empty or blank `instrument` or `scan_code` compiles, and `scanner_subscription` now
  returns `Error::Validation` (`ValidationError::InvalidField`) for it instead of sending a scan
  TWS answers with 162.
- `ScannerSubscription` derives `Serialize` / `Deserialize`. JSON written by 5.x still
  deserializes unless `instrument` or `scan_code` is `null`, or a maturity date is in a form other
  than `YYYYMMDD`: dates serialize as `"20300101"`, as before, but are now parsed.
  `filter_options` is a new key, empty when missing.
- `location_code` stays optional: TWS accepts a scan without one.

### `ScannerSubscription::number_of_rows` is `Option<u16>`

`number_of_rows` was an `i32` with two meanings of "not set": `-1`, the default, was sent to
TWS, and `i32::MAX` was left off the wire. Both get TWS's maximum of 50 rows
([wire facts](wire-facts/scanner.md#scanner-row-count)), so the field is now `None` for that.
A count is a `u16`, like the other row and count parameters (`market_depth`,
`TickByTickBuilder::history`, the WSH `limit` setters), so a negative count no longer compiles:
TWS answers counts below -1 with error 162, and `-1`, its "unset", is `None`.

| 5.x | 6.0 |
|---|---|
| `number_of_rows: i32`, default `-1` | `number_of_rows: Option<u16>`, `ScannerSubscription::new` sets `None` |
| `number_of_rows: 10` | `number_of_rows: Some(10)` |
| `number_of_rows: -1` or `i32::MAX` | `number_of_rows: None` |
| `number_of_rows: n` (`n: i32`) | `number_of_rows: Some(u16::try_from(n)?)` (in a fn returning `Box<dyn Error>`) |

```rust,ignore
// 5.x
let subscription = ScannerSubscription { number_of_rows: 10, ..Default::default() };

// 6.0
let subscription = ScannerSubscription {
    number_of_rows: Some(10),
    ..ScannerSubscription::new("STK", "MOST_ACTIVE")
};
```

The compiler reports a bare integer. What it does not catch:

- `scanner_subscription` returns `Error::Validation` (`ValidationError::InvalidField`) for
  `Some(0)`, without sending. TWS answers 0 with error 162 "Invalid response size limit".
- JSON written by 5.x has `"number_of_rows": -1` by default. It deserializes as `None`, so a
  stored scan still gets TWS's maximum; so does a stored count above `u16::MAX` (TWS returns 50
  rows for a count above 50; probed up to 2147483646). Another negative count fails to deserialize.

### `ScannerData` drops `contract_details`; `leg` is `combo_key`

A scanner row carries a rank, a contract, a market name and a combo key. `ScannerData` held the
contract and market name inside a `ContractDetails` whose other fields (`long_name`, `industry`,
`category`, `min_tick`, ...) were never filled, so they read as empty or zero. It now holds what
the row carries:

| 5.x | 6.0 |
|---|---|
| `contract_details: ContractDetails` | `contract: Contract` |
| `contract_details.market_name: String` | `market_name: Option<String>` |
| `leg: String` | `combo_key: Option<String>` |

`market_name` is `None` when TWS leaves it out, as it did in every probed bond and index scan row
([wire facts](wire-facts/scanner.md#row-fields-bond-and-index-rows-carry-no-market_name)), and
`combo_key` is `None` for a row without one; both are `None` for an empty string too. For the
rest of a contract's details, call `contract_details` with the row's contract.

```rust,ignore
// 5.x
println!("{} {}", row.contract_details.contract.symbol, row.contract_details.market_name);
if !row.leg.is_empty() { println!("combo: {}", row.leg); }

// 6.0
println!("{} {}", row.contract.symbol, row.market_name.as_deref().unwrap_or(""));
if let Some(combo_key) = &row.combo_key { println!("combo: {combo_key}"); }
```

The compiler reports every read of `contract_details` or `leg` and every struct literal that
names them. What it does not catch: the serialized form. A row serializes `contract`,
`market_name` and `combo_key` keys, an unset value as `null`, in place of the nested
`contract_details` object and `leg`; JSON written by 5.x no longer deserializes. The `utoipa`
schema changes the same way: a `contract` object and nullable `market_name` and `combo_key`
strings in place of `contract_details` and `leg`.

### WSH `limit` takes `u16`; `AutoFill::is_specified` and `DisplayGroupUpdate::new` are removed

`WshEventDataBuilder::limit` and `WshEventFilterBuilder::limit` take `u16` instead of `i32`, as
`HistoricalNewsBuilder::limit` does, so a negative limit no longer compiles; it was sent to TWS
unchecked. An `i32` variable needs a conversion; a non-negative literal compiles as before.

```rust,ignore
// 5.x
client.wsh_event_data_by_filter(filter).limit(n)        // n: i32
// 6.0
client.wsh_event_data_by_filter(filter).limit(u16::try_from(n)?) // in a fn returning Box<dyn Error>
```

`AutoFill::is_specified()` is removed; nothing in the crate called it. Test the three fields
directly: `fill.competitors || fill.portfolio || fill.watchlist`. `DisplayGroupUpdate::new` is
removed; construct it with the public field, `DisplayGroupUpdate { contract_info }`.
