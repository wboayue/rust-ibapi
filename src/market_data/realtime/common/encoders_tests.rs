use super::*;
use crate::common::test_utils::helpers::assert_proto_msg_id;

#[test]
fn encode_request_market_data_type_round_trip() {
    let bytes = encode_request_market_data_type(MarketDataType::Delayed).unwrap();
    assert_proto_msg_id(&bytes, OutgoingMessages::RequestMarketDataType);

    use prost::Message;
    let req = crate::proto::MarketDataTypeRequest::decode(&bytes[4..]).unwrap();
    assert_eq!(req.market_data_type, Some(3));
}

#[test]
fn encode_request_market_depth_widens_row_count() {
    use prost::Message;
    let contract = Contract::stock("AAPL").build();
    for number_of_rows in [1u16, 5, u16::MAX] {
        let bytes = encode_request_market_depth(9000, &contract, number_of_rows, true).unwrap();
        assert_proto_msg_id(&bytes, OutgoingMessages::RequestMarketDepth);

        let req = crate::proto::MarketDepthRequest::decode(&bytes[4..]).unwrap();
        assert_eq!(req.req_id, Some(9000));
        assert_eq!(req.num_rows, Some(i32::from(number_of_rows)), "{number_of_rows}");
        assert_eq!(req.is_smart_depth, Some(true));
    }
}
