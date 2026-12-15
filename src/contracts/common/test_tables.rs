//! Table-driven test data for contracts module tests

use crate::common::test_utils::helpers::{proto_error_response, proto_response, text_response, TEST_REQ_ID_FIRST};
use crate::contracts::{Contract, ContractDetails, ContractMonth, Currency, Exchange, OptionRight, OptionsQueryBuilder, SecurityType, Symbol};
use crate::messages::{IncomingMessages, OutgoingMessages, ResponseMessage};
use crate::testdata::builders::contracts::{
    contract_data, contract_data_end, market_rule, option_chain, smart_components, symbol_samples, symbol_samples_entry,
};
use crate::testdata::builders::market_data::tick_option_computation;
use crate::testdata::builders::ResponseProtoEncoder;

/// Test case for contract details tests
#[allow(clippy::type_complexity)]
pub struct ContractDetailsTestCase {
    pub name: &'static str,
    pub contract: Contract,
    pub ordered_responses: Vec<ResponseMessage>,
    pub expected_count: usize,
    pub validations: Box<dyn Fn(&[ContractDetails]) + Send + Sync>,
}

/// Test case for matching symbols tests
pub struct MatchingSymbolsTestCase {
    pub name: &'static str,
    pub pattern: &'static str,
    pub ordered_responses: Vec<ResponseMessage>,
    /// Each returned description's derivative types, in order; its length is the match count.
    pub expected_derivative_security_types: Vec<Vec<SecurityType>>,
}

/// Test case for market rule tests
pub struct MarketRuleTestCase {
    pub name: &'static str,
    pub market_rule_id: i32,
    pub ordered_responses: Vec<ResponseMessage>,
    pub expected_price_increments: usize,
}

/// Test case for smart components tests
pub struct SmartComponentsTestCase {
    pub name: &'static str,
    pub bbo_exchange: &'static str,
    pub ordered_responses: Vec<ResponseMessage>,
    pub expected_count: usize,
    pub expected_first: Option<(i32, &'static str, &'static str)>,
}

/// Test case for option calculation tests
pub struct OptionCalculationTestCase {
    pub name: &'static str,
    pub contract: Contract,
    pub volatility: Option<f64>,
    pub option_price: Option<f64>,
    pub underlying_price: f64,
    pub ordered_responses: Vec<ResponseMessage>,
    pub expected_price: f64,
    pub expected_delta: f64,
}

/// Test case for option chain tests
pub struct OptionChainTestCase {
    pub name: &'static str,
    pub symbol: &'static str,
    pub fut_fop_exchange: Option<&'static str>,
    pub security_type: SecurityType,
    pub contract_id: i32,
    pub ordered_responses: Vec<ResponseMessage>,
    pub expected_count: usize,
}

/// Test case for StreamDecoder tests
pub struct StreamDecoderTestCase {
    pub name: &'static str,
    pub message: ResponseMessage,
    pub expected_result: StreamDecoderResult,
}

pub enum StreamDecoderResult {
    OptionComputation { price: f64, delta: f64 },
    OptionChain { exchange: String, underlying_conid: i32 },
    Error(&'static str),
}

/// Builds a cancel message from a request id, as `StreamDecoder::cancel_message` does.
pub type CancelFn = fn(Option<i32>) -> Result<Option<Vec<u8>>, crate::Error>;

/// Test case for cancel message generation
pub struct CancelMessageTestCase {
    pub name: &'static str,
    pub cancel: CancelFn,
    pub request_id: Option<i32>,
    pub expected_msg_id: Result<i32, &'static str>,
}

const STK_ORDER_TYPES: &str = "ACTIVETIM,AD,ADJUST,ALERT,ALGO,ALLOC,AON,AVGCOST,BASKET,BENCHPX,CASHQTY,COND,CONDORDER,DARKONLY,DARKPOLL,DAY,DEACT,DEACTDIS,DEACTEOD,DIS,DUR,GAT,GTC,GTD,GTT,HID,IBKRATS,ICE,IMB,IOC,LIT,LMT,LOC,MIDPX,MIT,MKT,MOC,MTL,NGCOMB,NODARK,NONALGO,OCA,OPG,OPGREROUT,PEGBENCH,PEGMID,POSTATS,POSTONLY,PREOPGRTH,PRICECHK,REL,REL2MID,RELPCTOFS,RPI,RTH,SCALE,SCALEODD,SCALERST,SIZECHK,SNAPMID,SNAPMKT,SNAPREL,STP,STPLMT,SWEEP,TRAIL,TRAILLIT,TRAILLMT,TRAILMIT,WHATIF";
const STK_VALID_EXCHANGES: &str =
    "SMART,AMEX,NYSE,CBOE,PHLX,ISE,CHX,ARCA,ISLAND,DRCTEDGE,BEX,BATS,EDGEA,CSFBALGO,JEFFALGO,BYX,IEX,EDGX,FOXRIVER,PEARL,NYSENAT,LTSE,MEMX,PSX";
const FUT_ORDER_TYPES: &str = "ACTIVETIM,AD,ADJUST,ALERT,ALGO,ALLOC,AON,AVGCOST,BASKET,BENCHPX,CASHQTY,COND,CONDORDER,DAY,DEACT,DEACTDIS,DEACTEOD,GAT,GTC,GTD,GTT,HID,ICE,IOC,LIT,LMT,LOC,MIT,MKT,MOC,MTL,NGCOMB,NONALGO,OCA,PEGBENCH,PEGMID,PEGSTK,POSTONLY,PREOPGRTH,REL,RPI,RTH,SCALE,SCALEODD,SCALERST,SNAPMID,SNAPMKT,SNAPREL,STP,STPLMT,TRAIL,TRAILLIT,TRAILLMT,TRAILMIT,WHATIF";
const AMEX_ORDER_TYPES: &str = "ACTIVETIM,AD,ADJUST,ALERT,ALLOC,AVGCOST,BASKET,BENCHPX,CASHQTY,COND,CONDORDER,DAY,DEACT,DEACTDIS,DEACTEOD,GAT,GTC,GTD,GTT,HID,IOC,LIT,LMT,MIT,MKT,MTL,NGCOMB,NONALGO,OCA,PEGBENCH,SCALE,SCALERST,SNAPMID,SNAPMKT,SNAPREL,STP,STPLMT,TRAIL,TRAILLIT,TRAILLMT,TRAILMIT,WHATIF";

/// Test cases for contract details
pub fn contract_details_test_cases() -> Vec<ContractDetailsTestCase> {
    vec![
        ContractDetailsTestCase {
            name: "stock contract details",
            contract: Contract {
                symbol: Symbol::from("TSLA"),
                security_type: Some(SecurityType::Stock),
                exchange: Exchange::from("SMART"),
                currency: Currency::from("USD"),
                ..Default::default()
            },
            ordered_responses: vec![
                proto_response(
                    IncomingMessages::ContractData,
                    contract_data()
                        .request_id(9001)
                        .contract_id(459200101)
                        .symbol("TSLA")
                        .security_type("STK")
                        .exchange("SMART")
                        .currency("USD")
                        .local_symbol("TSLA")
                        .trading_class("NMS")
                        .market_name("NMS")
                        .order_types(STK_ORDER_TYPES)
                        .valid_exchanges(STK_VALID_EXCHANGES)
                        .long_name("TESLA INC")
                        .primary_exchange("NASDAQ")
                        .industry("Consumer, Cyclical")
                        .category("Auto Manufacturers")
                        .subcategory("Auto-Cars/Light Trucks")
                        .time_zone_id("US/Eastern")
                        .stock_type("COMMON")
                        .encode_proto(),
                ),
                proto_response(IncomingMessages::ContractDataEnd, contract_data_end().request_id(9001).encode_proto()),
            ],
            expected_count: 1,
            validations: Box::new(|contracts| {
                assert_eq!(contracts[0].contract.symbol, Symbol::from("TSLA"));
                assert_eq!(contracts[0].contract.security_type, Some(SecurityType::Stock));
                assert_eq!(contracts[0].contract.currency, Currency::from("USD"));
                assert_eq!(contracts[0].contract.contract_id, 459200101);
                assert_eq!(contracts[0].long_name, "TESLA INC");
                assert_eq!(contracts[0].industry, "Consumer, Cyclical");
                assert_eq!(contracts[0].category, "Auto Manufacturers");
                assert_eq!(contracts[0].stock_type, "COMMON");
                assert_eq!(contracts[0].settlement_method, "");
                assert_eq!(contracts[0].min_size, Some(1.0));
                assert_eq!(contracts[0].size_increment, Some(1.0));
                assert_eq!(contracts[0].suggested_size_increment, Some(100.0));
            }),
        },
        ContractDetailsTestCase {
            name: "future contract details",
            contract: Contract {
                symbol: Symbol::from("ES"),
                security_type: Some(SecurityType::Future),
                exchange: Exchange::from("CME"),
                last_trade_date_or_contract_month: Some("202406".parse().unwrap()),
                currency: Currency::from("USD"),
                ..Default::default()
            },
            ordered_responses: vec![
                proto_response(
                    IncomingMessages::ContractData,
                    contract_data()
                        .request_id(9001)
                        .contract_id(551318584)
                        .symbol("ES")
                        .security_type("FUT")
                        .last_trade_date_or_contract_month("20240621")
                        .multiplier(Some(50.0))
                        .exchange("CME")
                        .currency("USD")
                        .local_symbol("ESM4")
                        .trading_class("CME")
                        .market_name("CME")
                        .order_types(FUT_ORDER_TYPES)
                        .valid_exchanges("CME")
                        .long_name("E-mini S&P 500")
                        .primary_exchange("CME")
                        .industry("Financial")
                        .category("Indices")
                        .subcategory("Broad Market Equity Index")
                        .time_zone_id("US/Central")
                        .settlement_method("Cash")
                        .encode_proto(),
                ),
                proto_response(IncomingMessages::ContractDataEnd, contract_data_end().request_id(9001).encode_proto()),
            ],
            expected_count: 1,
            validations: Box::new(|contracts| {
                assert_eq!(contracts[0].contract.symbol, Symbol::from("ES"));
                assert_eq!(contracts[0].contract.security_type, Some(SecurityType::Future));
                assert_eq!(contracts[0].contract.exchange, Exchange::from("CME"));
                assert_eq!(contracts[0].contract.contract_id, 551318584);
                assert_eq!(contracts[0].contract.multiplier, Some(50.0));
                assert_eq!(contracts[0].contract.last_trade_date_or_contract_month, Some("20240621".parse().unwrap()));
                assert_eq!(contracts[0].long_name, "E-mini S&P 500");
                assert_eq!(contracts[0].category, "Indices");
                assert_eq!(contracts[0].settlement_method, "Cash");
            }),
        },
        ContractDetailsTestCase {
            name: "bond contract details",
            contract: Contract {
                symbol: Symbol::from("TLT"),
                security_type: Some(SecurityType::Bond),
                exchange: Exchange::from("SMART"),
                currency: Currency::from("USD"),
                ..Default::default()
            },
            ordered_responses: vec![
                // TWS answers a bond query with BondContractData (msg 18), not ContractData.
                proto_response(
                    IncomingMessages::BondContractData,
                    contract_data()
                        .request_id(9001)
                        .contract_id(12345)
                        .symbol("TLT")
                        .security_type("BOND")
                        .last_trade_date_or_contract_month("20420815")
                        .exchange("SMART")
                        .currency("USD")
                        .local_symbol("TLT")
                        .trading_class("TLT")
                        .market_name("US Treasury Bond")
                        .order_types(STK_ORDER_TYPES)
                        .valid_exchanges("SMART,NYSE")
                        .long_name("US Treasury Bond")
                        .primary_exchange("SMART")
                        .industry("Government")
                        .time_zone_id("US/Eastern")
                        .encode_proto(),
                ),
                proto_response(IncomingMessages::ContractDataEnd, contract_data_end().request_id(9001).encode_proto()),
            ],
            expected_count: 1,
            validations: Box::new(|contracts| {
                assert_eq!(contracts[0].contract.symbol, Symbol::from("TLT"));
                assert_eq!(contracts[0].contract.security_type, Some(SecurityType::Bond));
                assert_eq!(contracts[0].contract.currency, Currency::from("USD"));
                assert_eq!(contracts[0].contract.contract_id, 12345);
                assert_eq!(contracts[0].long_name, "US Treasury Bond");
                assert_eq!(contracts[0].industry, "Government");
                assert_eq!(contracts[0].contract.last_trade_date_or_contract_month, Some("20420815".parse().unwrap()));
                assert_eq!(contracts[0].maturity, "20420815");
                assert_eq!(contracts[0].contract.exchange, Exchange::from("SMART"));
                assert_eq!(contracts[0].market_name, "US Treasury Bond");
            }),
        },
        ContractDetailsTestCase {
            // ICE Europe's zone name holds a `-` (Z 202612, paper TWS, server 223, 2026-11-23).
            name: "ice europe future with a hyphenated zone",
            contract: Contract {
                symbol: Symbol::from("Z"),
                security_type: Some(SecurityType::Future),
                exchange: Exchange::from("ICEEU"),
                last_trade_date_or_contract_month: Some("202612".parse().unwrap()),
                currency: Currency::from("GBP"),
                ..Default::default()
            },
            ordered_responses: vec![
                proto_response(
                    IncomingMessages::ContractData,
                    contract_data()
                        .request_id(9001)
                        .contract_id(841228424)
                        .symbol("Z")
                        .security_type("FUT")
                        .last_trade_date_or_contract_month("20261218 10:15:00 GB-Eire")
                        .multiplier(Some(1000.0))
                        .exchange("ICEEU")
                        .currency("GBP")
                        .local_symbol("ZZ6")
                        .time_zone_id("GB-Eire")
                        .encode_proto(),
                ),
                proto_response(IncomingMessages::ContractDataEnd, contract_data_end().request_id(9001).encode_proto()),
            ],
            expected_count: 1,
            validations: Box::new(|contracts| {
                assert_eq!(contracts[0].contract.last_trade_date_or_contract_month, Some("20261218".parse().unwrap()));
                assert_eq!(contracts[0].last_trade_time, Some(time::macros::time!(10:15)));
                assert_eq!(contracts[0].time_zone_id, "GB-Eire");
            }),
        },
        ContractDetailsTestCase {
            name: "stock contract details - multiple exchanges",
            contract: Contract {
                symbol: Symbol::from("AAPL"),
                security_type: Some(SecurityType::Stock),
                exchange: Exchange::from("SMART"),
                currency: Currency::from("USD"),
                ..Default::default()
            },
            ordered_responses: vec![
                proto_response(
                    IncomingMessages::ContractData,
                    contract_data()
                        .request_id(9001)
                        .contract_id(265598)
                        .symbol("AAPL")
                        .security_type("STK")
                        .exchange("SMART")
                        .currency("USD")
                        .local_symbol("AAPL")
                        .trading_class("NMS")
                        .market_name("NASDAQ")
                        .order_types(STK_ORDER_TYPES)
                        .valid_exchanges(STK_VALID_EXCHANGES)
                        .long_name("APPLE INC")
                        .primary_exchange("NASDAQ")
                        .industry("Computers")
                        .category("Computers")
                        .subcategory("Computers-Electronic")
                        .time_zone_id("US/Eastern")
                        .stock_type("COMMON")
                        .encode_proto(),
                ),
                proto_response(
                    IncomingMessages::ContractData,
                    contract_data()
                        .request_id(9001)
                        .contract_id(265598)
                        .symbol("AAPL")
                        .security_type("STK")
                        .exchange("NYSE")
                        .currency("USD")
                        .local_symbol("AAPL")
                        .trading_class("NMS")
                        .market_name("NYSE")
                        .order_types(STK_ORDER_TYPES)
                        .valid_exchanges("NYSE")
                        .long_name("APPLE INC")
                        .primary_exchange("NYSE")
                        .industry("Computers")
                        .category("Computers")
                        .subcategory("Computers-Electronic")
                        .time_zone_id("US/Eastern")
                        .stock_type("COMMON")
                        .encode_proto(),
                ),
                proto_response(IncomingMessages::ContractDataEnd, contract_data_end().request_id(9001).encode_proto()),
            ],
            expected_count: 2,
            validations: Box::new(|contracts| {
                assert_eq!(contracts.len(), 2);
                assert_eq!(contracts[0].contract.symbol, Symbol::from("AAPL"));
                assert_eq!(contracts[0].contract.security_type, Some(SecurityType::Stock));
                assert_eq!(contracts[0].contract.exchange, Exchange::from("SMART"));
                assert_eq!(contracts[0].contract.primary_exchange, Exchange::from("NASDAQ"));
                assert_eq!(contracts[1].contract.symbol, Symbol::from("AAPL"));
                assert_eq!(contracts[1].contract.security_type, Some(SecurityType::Stock));
                assert_eq!(contracts[1].contract.exchange, Exchange::from("NYSE"));
                assert_eq!(contracts[1].contract.primary_exchange, Exchange::from("NYSE"));
                assert_eq!(contracts[0].contract.contract_id, 265598);
                assert_eq!(contracts[1].contract.contract_id, 265598);
            }),
        },
        ContractDetailsTestCase {
            name: "TSLA contract details - multiple exchanges (sync_tests)",
            contract: Contract::stock("TSLA").build(),
            ordered_responses: vec![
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
                        .order_types(STK_ORDER_TYPES)
                        .valid_exchanges(STK_VALID_EXCHANGES)
                        .long_name("TESLA INC")
                        .primary_exchange("NASDAQ")
                        .industry("Consumer, Cyclical")
                        .category("Auto Manufacturers")
                        .subcategory("Auto-Cars/Light Trucks")
                        .time_zone_id("US/Eastern")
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
                        .order_types(AMEX_ORDER_TYPES)
                        .valid_exchanges(STK_VALID_EXCHANGES)
                        .long_name("TESLA INC")
                        .primary_exchange("NASDAQ")
                        .industry("Consumer, Cyclical")
                        .category("Auto Manufacturers")
                        .subcategory("Auto-Cars/Light Trucks")
                        .time_zone_id("US/Eastern")
                        .stock_type("COMMON")
                        .encode_proto(),
                ),
                proto_response(IncomingMessages::ContractDataEnd, contract_data_end().request_id(9001).encode_proto()),
            ],
            expected_count: 2,
            validations: Box::new(|contracts| {
                assert_eq!(contracts.len(), 2);
                assert_eq!(contracts[0].contract.exchange, Exchange::from("SMART"));
                assert_eq!(contracts[1].contract.exchange, Exchange::from("AMEX"));
                assert_eq!(contracts[0].contract.symbol, Symbol::from("TSLA"));
                assert_eq!(contracts[0].contract.security_type, Some(SecurityType::Stock));
                assert_eq!(contracts[0].contract.currency, Currency::from("USD"));
                assert_eq!(contracts[0].contract.contract_id, 76792991);
                assert_eq!(contracts[1].contract.contract_id, 76792991);
                assert_eq!(contracts[0].order_types.len(), 70);
                assert_eq!(contracts[0].order_types[0], "ACTIVETIM");
                assert_eq!(contracts[1].order_types.len(), 42);
            }),
        },
        ContractDetailsTestCase {
            name: "empty response",
            contract: Contract {
                symbol: Symbol::from("TSLA"),
                security_type: Some(SecurityType::Stock),
                exchange: Exchange::from("SMART"),
                currency: Currency::from("USD"),
                ..Default::default()
            },
            ordered_responses: vec![proto_response(
                IncomingMessages::ContractDataEnd,
                contract_data_end().request_id(TEST_REQ_ID_FIRST).encode_proto(),
            )],
            expected_count: 0,
            validations: Box::new(|_| {}),
        },
    ]
}

/// Test cases for matching symbols
pub fn matching_symbols_test_cases() -> Vec<MatchingSymbolsTestCase> {
    vec![
        MatchingSymbolsTestCase {
            name: "single match",
            pattern: "AAPL",
            ordered_responses: vec![proto_response(
                IncomingMessages::SymbolSamples,
                symbol_samples()
                    .request_id(9000)
                    .entry(symbol_samples_entry(12345, "AAPL").primary_exchange("NASDAQ").description("APPLE INC"))
                    .encode_proto(),
            )],
            expected_derivative_security_types: vec![vec![]],
        },
        MatchingSymbolsTestCase {
            name: "multiple matches",
            pattern: "AA",
            ordered_responses: vec![proto_response(
                IncomingMessages::SymbolSamples,
                symbol_samples()
                    .request_id(9000)
                    .entry(
                        symbol_samples_entry(67890, "AA")
                            .primary_exchange("SMART")
                            .description("ALCOA CORP")
                            .derivative_security_types(vec!["OPT".to_string()]),
                    )
                    .entry(symbol_samples_entry(12346, "AAPL").primary_exchange("SMART").description("APPLE INC"))
                    .encode_proto(),
            )],
            expected_derivative_security_types: vec![vec![SecurityType::Option], vec![]],
        },
    ]
}

/// Test cases for market rule
pub fn market_rule_test_cases() -> Vec<MarketRuleTestCase> {
    vec![
        MarketRuleTestCase {
            name: "standard market rule",
            market_rule_id: 26,
            ordered_responses: vec![proto_response(
                IncomingMessages::MarketRule,
                market_rule(26)
                    .increment(0.0, 0.01)
                    .increment(1.0, 0.01)
                    .increment(5.0, 0.01)
                    .increment(0.05, 0.05)
                    .encode_proto(),
            )],
            expected_price_increments: 4,
        },
        MarketRuleTestCase {
            name: "complex market rule",
            market_rule_id: 635,
            ordered_responses: vec![proto_response(
                IncomingMessages::MarketRule,
                market_rule(635)
                    .increment(0.0, 0.0001)
                    .increment(0.01, 0.001)
                    .increment(10.0, 0.01)
                    .encode_proto(),
            )],
            expected_price_increments: 3,
        },
        MarketRuleTestCase {
            name: "market rule with 6 increments",
            market_rule_id: 239,
            ordered_responses: vec![proto_response(
                IncomingMessages::MarketRule,
                market_rule(239)
                    .increment(0.0, 0.01)
                    .increment(0.5, 0.01)
                    .increment(1.0, 0.01)
                    .increment(3.0, 0.01)
                    .increment(10000000000.0, 0.05)
                    .increment(10000000000.0, 0.1)
                    .encode_proto(),
            )],
            expected_price_increments: 6,
        },
    ]
}

/// Test cases for smart components
pub fn smart_components_test_cases() -> Vec<SmartComponentsTestCase> {
    vec![
        SmartComponentsTestCase {
            name: "empty",
            bbo_exchange: "a0",
            ordered_responses: vec![proto_response(IncomingMessages::SmartComponents, smart_components().encode_proto())],
            expected_count: 0,
            expected_first: None,
        },
        SmartComponentsTestCase {
            name: "single component",
            bbo_exchange: "a6",
            ordered_responses: vec![proto_response(
                IncomingMessages::SmartComponents,
                smart_components().component(1, "NASDAQ", "Q").encode_proto(),
            )],
            expected_count: 1,
            expected_first: Some((1, "NASDAQ", "Q")),
        },
        SmartComponentsTestCase {
            name: "multi component",
            bbo_exchange: "a9",
            ordered_responses: vec![proto_response(
                IncomingMessages::SmartComponents,
                smart_components()
                    .component(1, "NYSE", "N")
                    .component(2, "NASDAQ", "Q")
                    .component(3, "ARCA", "P")
                    .encode_proto(),
            )],
            expected_count: 3,
            expected_first: Some((1, "NYSE", "N")),
        },
    ]
}

/// Test cases for option calculations.
pub fn option_calculation_test_cases() -> Vec<OptionCalculationTestCase> {
    vec![
        OptionCalculationTestCase {
            name: "calculate option price",
            contract: Contract {
                symbol: Symbol::from("AAPL"),
                security_type: Some(SecurityType::Option),
                last_trade_date_or_contract_month: Some("20231215".parse().unwrap()),
                strike: Some(150.0),
                right: Some(OptionRight::Call),
                exchange: Exchange::from("SMART"),
                currency: Currency::from("USD"),
                multiplier: Some(100.0),
                ..Default::default()
            },
            volatility: Some(0.3),
            option_price: None,
            underlying_price: 145.0,
            ordered_responses: vec![proto_response(
                IncomingMessages::TickOptionComputation,
                tick_option_computation()
                    .request_id(9000)
                    .tick_type(13)
                    .implied_volatility(0.3)
                    .delta(0.42)
                    .option_price(7.85)
                    .present_value_dividend(-0.03)
                    .gamma(0.65)
                    .vega(-0.002)
                    .theta(0.98)
                    .underlying_price(6.87)
                    .encode_proto(),
            )],
            expected_price: 7.85,
            expected_delta: 0.42,
        },
        OptionCalculationTestCase {
            name: "calculate implied volatility",
            contract: Contract {
                symbol: Symbol::from("AAPL"),
                security_type: Some(SecurityType::Option),
                last_trade_date_or_contract_month: Some("20231215".parse().unwrap()),
                strike: Some(150.0),
                right: Some(OptionRight::Call),
                exchange: Exchange::from("SMART"),
                currency: Currency::from("USD"),
                multiplier: Some(100.0),
                ..Default::default()
            },
            volatility: None,
            option_price: Some(5.0),
            underlying_price: 145.0,
            ordered_responses: vec![proto_response(
                IncomingMessages::TickOptionComputation,
                tick_option_computation()
                    .request_id(9000)
                    .tick_type(13)
                    .implied_volatility(0.25)
                    .delta(0.32)
                    .option_price(5.0)
                    .present_value_dividend(-0.02)
                    .gamma(0.45)
                    .vega(-0.001)
                    .theta(0.25)
                    .underlying_price(4.55)
                    .encode_proto(),
            )],
            expected_price: 5.0,
            expected_delta: 0.32,
        },
    ]
}

/// Test cases for option chain
pub fn option_chain_test_cases() -> Vec<OptionChainTestCase> {
    vec![
        OptionChainTestCase {
            name: "stock option chain",
            symbol: "AAPL",
            fut_fop_exchange: None,
            security_type: SecurityType::Stock,
            contract_id: 265598,
            ordered_responses: vec![
                proto_response(
                    IncomingMessages::SecurityDefinitionOptionParameter,
                    option_chain()
                        .request_id(9000)
                        .exchange("SMART")
                        .underlying_contract_id(265598)
                        .trading_class("GOOG")
                        .multiplier("100")
                        .expirations(
                            [
                                "20230120", "20230217", "20230317", "20230421", "20230519", "20230616", "20230721", "20230818", "20231215",
                                "20240119", "20240621", "20250117",
                            ]
                            .iter()
                            .map(|s| s.to_string())
                            .collect(),
                        )
                        .strikes(vec![
                            50.0, 55.0, 60.0, 65.0, 70.0, 75.0, 80.0, 85.0, 90.0, 95.0, 100.0, 105.0, 110.0, 115.0, 120.0, 125.0, 130.0, 135.0,
                            140.0, 145.0, 150.0, 155.0, 160.0, 165.0, 170.0, 175.0, 180.0, 185.0, 190.0, 195.0, 200.0,
                        ])
                        .encode_proto(),
                ),
                text_response("76|9000|"),
            ],
            expected_count: 1,
        },
        OptionChainTestCase {
            // Sent through `futures_option_chain`, the only path that sets `fut_fop_exchange`.
            name: "futures option chain on one exchange",
            symbol: "ES",
            fut_fop_exchange: Some("CME"),
            security_type: SecurityType::Future,
            contract_id: 495512563,
            ordered_responses: vec![
                proto_response(
                    IncomingMessages::SecurityDefinitionOptionParameter,
                    option_chain()
                        .request_id(9000)
                        .exchange("CME")
                        .underlying_contract_id(495512563)
                        .trading_class("ES")
                        .multiplier("50")
                        .expirations(vec!["20260320".to_string()])
                        .strikes(vec![5000.0, 5100.0])
                        .encode_proto(),
                ),
                text_response("76|9000|"),
            ],
            expected_count: 1,
        },
    ]
}

/// Test cases for StreamDecoder implementations
pub fn stream_decoder_test_cases() -> Vec<StreamDecoderTestCase> {
    vec![
        StreamDecoderTestCase {
            name: "valid option computation",
            message: proto_response(
                IncomingMessages::TickOptionComputation,
                tick_option_computation()
                    .request_id(9000)
                    .tick_type(13)
                    .implied_volatility(0.3)
                    .delta(0.35)
                    .option_price(5.25)
                    .present_value_dividend(-0.025)
                    .gamma(0.55)
                    .vega(-0.0015)
                    .theta(0.3)
                    .underlying_price(4.75)
                    .encode_proto(),
            ),
            expected_result: StreamDecoderResult::OptionComputation { price: 5.25, delta: 0.35 },
        },
        StreamDecoderTestCase {
            name: "valid option chain",
            message: proto_response(
                IncomingMessages::SecurityDefinitionOptionParameter,
                option_chain()
                    .request_id(9000)
                    .exchange("SMART")
                    .underlying_contract_id(265598)
                    .trading_class("AAPL")
                    .multiplier("100")
                    .expirations(vec!["20230120".to_string(), "20230217".to_string()])
                    .strikes(vec![50.0, 55.0, 60.0])
                    .encode_proto(),
            ),
            expected_result: StreamDecoderResult::OptionChain {
                exchange: "SMART".to_string(),
                underlying_conid: 265598,
            },
        },
        StreamDecoderTestCase {
            name: "unexpected message type",
            message: text_response("1|9000|unexpected|"),
            expected_result: StreamDecoderResult::Error("UnexpectedResponse"),
        },
    ]
}

/// Test cases for cancel message generation: the option one-shots' cancels,
/// as `OneShot` builds them when dropped before the answer.
pub fn cancel_message_test_cases() -> Vec<CancelMessageTestCase> {
    use crate::common::request_helpers::OneShot;
    use crate::contracts::common::stream_decoders::{ImpliedVolatilityRequest, OptionPriceRequest};
    use crate::subscriptions::StreamDecoder;

    vec![
        CancelMessageTestCase {
            name: "cancel implied volatility calculation",
            cancel: |id| OneShot::<ImpliedVolatilityRequest>::cancel_message(0, id, None),
            request_id: Some(9000),
            expected_msg_id: Ok(OutgoingMessages::CancelImpliedVolatility as i32 + 200),
        },
        CancelMessageTestCase {
            name: "cancel option price calculation",
            cancel: |id| OneShot::<OptionPriceRequest>::cancel_message(0, id, None),
            request_id: Some(9001),
            expected_msg_id: Ok(OutgoingMessages::CancelOptionPrice as i32 + 200),
        },
        CancelMessageTestCase {
            name: "cancel option computation without request id",
            cancel: |id| OneShot::<OptionPriceRequest>::cancel_message(0, id, None),
            request_id: None,
            expected_msg_id: Err("Request ID required to cancel one-shot request"),
        },
    ]
}

#[cfg(feature = "sync")]
/// Test case for client method tests (tests that use the Client convenience methods).
pub struct ClientMethodTestCase {
    pub name: &'static str,
    pub test_type: ClientMethodTest,
    pub ordered_responses: Vec<ResponseMessage>,
    #[allow(dead_code)]
    pub expected_result: ClientMethodResult,
}

#[cfg(feature = "sync")]
pub enum ClientMethodTest {
    CalculateOptionPrice {
        contract: Contract,
        volatility: f64,
        underlying_price: f64,
    },
    CalculateImpliedVolatility {
        contract: Contract,
        option_price: f64,
        underlying_price: f64,
    },
}

#[cfg(feature = "sync")]
pub enum ClientMethodResult {
    OptionComputation {
        option_price: Option<f64>,
        implied_volatility: Option<f64>,
    },
}

#[cfg(feature = "sync")]
/// Test cases for client method tests
pub fn client_method_test_cases() -> Vec<ClientMethodTestCase> {
    vec![
        ClientMethodTestCase {
            name: "calculate option price",
            test_type: ClientMethodTest::CalculateOptionPrice {
                contract: Contract::option(
                    "AAPL",
                    crate::contracts::ExpirationDate::new(2023, 12, 15).unwrap(),
                    150.0,
                    OptionRight::Call,
                ),
                volatility: 0.25,
                underlying_price: 155.0,
            },
            ordered_responses: vec![proto_response(
                IncomingMessages::TickOptionComputation,
                tick_option_computation()
                    .request_id(9000)
                    .tick_type(13)
                    .implied_volatility(0.25)
                    .delta(0.42)
                    .option_price(85.5)
                    .present_value_dividend(-0.03)
                    .gamma(0.65)
                    .vega(-0.002)
                    .theta(0.98)
                    .underlying_price(6.87)
                    .encode_proto(),
            )],
            expected_result: ClientMethodResult::OptionComputation {
                option_price: Some(85.5),
                implied_volatility: Some(0.25),
            },
        },
        ClientMethodTestCase {
            name: "calculate implied volatility",
            test_type: ClientMethodTest::CalculateImpliedVolatility {
                contract: Contract::option(
                    "AAPL",
                    crate::contracts::ExpirationDate::new(2023, 12, 15).unwrap(),
                    150.0,
                    OptionRight::Call,
                ),
                option_price: 8.5,
                underlying_price: 155.0,
            },
            ordered_responses: vec![proto_response(
                IncomingMessages::TickOptionComputation,
                tick_option_computation()
                    .request_id(9000)
                    .tick_type(13)
                    .implied_volatility(0.45)
                    .delta(0.32)
                    .option_price(8.5)
                    .present_value_dividend(-0.02)
                    .gamma(0.45)
                    .vega(-0.001)
                    .theta(0.25)
                    .underlying_price(4.55)
                    .encode_proto(),
            )],
            expected_result: ClientMethodResult::OptionComputation {
                implied_volatility: Some(0.45),
                option_price: Some(8.5),
            },
        },
    ]
}

#[cfg(feature = "sync")]
/// Test case for contract details error handling
pub struct ContractDetailsErrorTestCase {
    pub name: &'static str,
    pub contract: Contract,
    pub ordered_responses: Vec<ResponseMessage>,
    pub should_error: bool,
    pub error_contains: Option<&'static str>,
    pub expected_count: usize,
}

#[cfg(feature = "sync")]
/// Test cases for contract details error handling
pub fn contract_details_error_test_cases() -> Vec<ContractDetailsErrorTestCase> {
    vec![
        ContractDetailsErrorTestCase {
            name: "error message from server",
            contract: Contract::stock("INVALID").build(),
            ordered_responses: vec![proto_error_response(9000, 200, "Invalid contract")],
            should_error: true,
            error_contains: Some("Invalid contract"),
            expected_count: 0,
        },
        ContractDetailsErrorTestCase {
            name: "empty response (no contracts found)",
            contract: Contract::stock("NOEXIST").build(),
            ordered_responses: vec![proto_response(
                IncomingMessages::ContractDataEnd,
                contract_data_end().request_id(TEST_REQ_ID_FIRST).encode_proto(),
            )],
            should_error: false,
            error_contains: None,
            expected_count: 0,
        },
        ContractDetailsErrorTestCase {
            // Skipped as undeclared by the subscription; the stub then closes.
            name: "undeclared message type skipped",
            contract: Contract::stock("AAPL").build(),
            ordered_responses: vec![text_response("79|9000|0|")],
            should_error: true,
            error_contains: Some("unexpected end of stream"),
            expected_count: 0,
        },
        ContractDetailsErrorTestCase {
            name: "stream closed without ContractDataEnd",
            contract: Contract::stock("AAPL").build(),
            ordered_responses: vec![],
            should_error: true,
            error_contains: Some("unexpected end of stream"),
            expected_count: 0,
        },
    ]
}

/// `Client::front_month` case: the answer to each of the two `contract_details` requests, how
/// many requests go out, and the result (the `FUT`'s contract id, or the error's label).
pub struct FrontMonthCase {
    pub name: &'static str,
    pub responses: Vec<Vec<ResponseMessage>>,
    pub requests: usize,
    pub expected: Result<i32, &'static str>,
}

pub const FRONT_MONTH_ID: i32 = 304037396;
pub const BY_ID_REQ: i32 = TEST_REQ_ID_FIRST + 1;

/// The continuous future `front_month` cases query.
pub fn front_month_query() -> Contract {
    Contract::continuous_futures("CL").on_exchange("NYMEX").build()
}

/// The by-id query the second request carries.
pub fn front_month_by_id() -> Contract {
    Contract {
        contract_id: FRONT_MONTH_ID,
        exchange: Exchange::from("NYMEX"),
        ..Default::default()
    }
}

fn cl_row(request_id: i32, security_type: &str) -> ResponseMessage {
    proto_response(
        IncomingMessages::ContractData,
        contract_data()
            .request_id(request_id)
            .contract_id(FRONT_MONTH_ID)
            .symbol("CL")
            .security_type(security_type)
            .exchange("NYMEX")
            .local_symbol("CLF7")
            .encode_proto(),
    )
}

fn end(request_id: i32) -> ResponseMessage {
    proto_response(
        IncomingMessages::ContractDataEnd,
        contract_data_end().request_id(request_id).encode_proto(),
    )
}

pub fn front_month_cases() -> Vec<FrontMonthCase> {
    let contfut = || cl_row(TEST_REQ_ID_FIRST, "CONTFUT");
    let fut = || vec![cl_row(BY_ID_REQ, "FUT"), end(BY_ID_REQ)];
    vec![
        FrontMonthCase {
            name: "continuous future row, then the FUT by id",
            responses: vec![vec![contfut(), end(TEST_REQ_ID_FIRST)], fut()],
            requests: 2,
            expected: Ok(FRONT_MONTH_ID),
        },
        FrontMonthCase {
            name: "TWS lists no such continuous future",
            responses: vec![vec![proto_error_response(
                TEST_REQ_ID_FIRST,
                200,
                "No security definition has been found for the request",
            )]],
            requests: 1,
            expected: Err("notice 200"),
        },
        FrontMonthCase {
            name: "no row for the continuous future",
            responses: vec![vec![end(TEST_REQ_ID_FIRST)]],
            requests: 1,
            expected: Err("unexpected response"),
        },
        FrontMonthCase {
            name: "two rows for the continuous future",
            responses: vec![vec![contfut(), contfut(), end(TEST_REQ_ID_FIRST)]],
            requests: 1,
            expected: Err("unexpected response"),
        },
        FrontMonthCase {
            name: "TWS rejects the contract id lookup",
            responses: vec![
                vec![contfut(), end(TEST_REQ_ID_FIRST)],
                vec![proto_error_response(
                    BY_ID_REQ,
                    200,
                    "No security definition has been found for the request",
                )],
            ],
            requests: 2,
            expected: Err("notice 200"),
        },
        FrontMonthCase {
            name: "two rows for the contract id",
            responses: vec![
                vec![contfut(), end(TEST_REQ_ID_FIRST)],
                vec![cl_row(BY_ID_REQ, "FUT"), cl_row(BY_ID_REQ, "FUT"), end(BY_ID_REQ)],
            ],
            requests: 2,
            expected: Err("unexpected response"),
        },
        FrontMonthCase {
            name: "no row for the contract id",
            responses: vec![vec![contfut(), end(TEST_REQ_ID_FIRST)], vec![end(BY_ID_REQ)]],
            requests: 2,
            expected: Err("unexpected response"),
        },
    ]
}

/// The label a `front_month` or `option_contracts` case expects for `error`.
pub fn error_label(error: &crate::Error) -> String {
    match error {
        crate::Error::Notice(notice) => format!("notice {}", notice.code),
        crate::Error::UnexpectedResponse(_) => "unexpected response".into(),
        other => format!("{other:?}"),
    }
}

/// `Client::option_contracts` case: the query, TWS's answer to the one `contract_details`
/// request, and the result (the trading classes of the rows kept, or the error's label).
pub struct OptionContractsCase {
    pub name: &'static str,
    pub query: OptionsQueryBuilder,
    pub responses: Vec<ResponseMessage>,
    pub expected: Result<Vec<&'static str>, &'static str>,
}

const ESZ6_ID: i32 = 515416632;
const ESH7_ID: i32 = 649180684;

fn es_underlying(contract_id: i32) -> Contract {
    Contract {
        contract_id,
        symbol: Symbol::from("ES"),
        security_type: Some(SecurityType::Future),
        exchange: Exchange::from("CME"),
        currency: Currency::from("USD"),
        ..Default::default()
    }
}

/// ES December 2026 puts on ESZ6.
fn es_puts_query() -> OptionsQueryBuilder {
    Contract::options_on(&es_underlying(ESZ6_ID))
        .expect("a future")
        .expiring_in(ContractMonth::new(2026, 12).unwrap())
        .puts()
}

/// An ES options query with no contract id on the future.
pub fn option_contracts_query_without_id() -> OptionsQueryBuilder {
    Contract::options_on(&es_underlying(0)).expect("a future")
}

fn es_put(trading_class: &str, under_contract_id: i32) -> ResponseMessage {
    option_row("ES", "FOP", "CME", trading_class, under_contract_id)
}

fn option_row(symbol: &str, security_type: &str, exchange: &str, trading_class: &str, under_contract_id: i32) -> ResponseMessage {
    proto_response(
        IncomingMessages::ContractData,
        contract_data()
            .request_id(TEST_REQ_ID_FIRST)
            .symbol(symbol)
            .security_type(security_type)
            .exchange(exchange)
            .currency("USD")
            .trading_class(trading_class)
            .under_contract_id(under_contract_id)
            .encode_proto(),
    )
}

pub fn option_contracts_cases() -> Vec<OptionContractsCase> {
    // ES December 2026 (live 2026-12-03, server 226): the month's options are on ESZ6 and ESH7.
    vec![
        OptionContractsCase {
            name: "keeps the options on the future",
            query: es_puts_query(),
            responses: vec![
                es_put("ES", ESZ6_ID),
                es_put("EW3", ESH7_ID),
                es_put("EW4", ESZ6_ID),
                end(TEST_REQ_ID_FIRST),
            ],
            expected: Ok(vec!["ES", "EW4"]),
        },
        OptionContractsCase {
            name: "options on other futures only",
            query: es_puts_query(),
            responses: vec![es_put("EW3", ESH7_ID), end(TEST_REQ_ID_FIRST)],
            expected: Ok(vec![]),
        },
        OptionContractsCase {
            name: "TWS lists nothing",
            query: es_puts_query(),
            responses: vec![proto_error_response(
                TEST_REQ_ID_FIRST,
                200,
                "No security definition has been found for the request",
            )],
            expected: Err("notice 200"),
        },
        OptionContractsCase {
            // An OPT reply is not filtered, so a row without `underConId` is kept.
            name: "stock options are returned whole",
            query: Contract::options_on(&Contract::stock("AAPL").build()).expect("a stock"),
            responses: vec![
                option_row("AAPL", "OPT", "SMART", "AAPL", 265598),
                option_row("AAPL", "OPT", "SMART", "AAPL", 0),
                end(TEST_REQ_ID_FIRST),
            ],
            expected: Ok(vec!["AAPL", "AAPL"]),
        },
    ]
}

/// BAG contracts TWS answers with 321 for contract details (live 2026-12-03, server 226): no legs,
/// a stock combo and a futures calendar.
pub fn bag_contract_cases() -> Vec<(&'static str, Contract)> {
    let mut no_legs = Contract::stock("AAPL").build();
    no_legs.security_type = Some(SecurityType::Spread);
    let stock_combo = Contract::spread("AAPL").vertical(265598, 272093).build().expect("stock combo");
    let mut calendar = Contract::spread("ES").long_calendar(515416632, 649180684).build().expect("calendar");
    calendar.exchange = Exchange::from("CME");
    vec![("no legs", no_legs), ("stock combo", stock_combo), ("futures calendar", calendar)]
}
