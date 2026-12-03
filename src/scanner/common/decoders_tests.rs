use super::*;
use crate::common::test_utils::helpers::assert_rejects_text_framing;
use crate::messages::IncomingMessages;

#[test]
fn decode_scanner_data_proto_works() {
    let proto_msg = crate::proto::ScannerData {
        req_id: Some(1),
        scanner_data_element: vec![
            crate::proto::ScannerDataElement {
                rank: Some(0),
                contract: Some(crate::proto::Contract {
                    con_id: Some(265598),
                    symbol: Some("AAPL".into()),
                    sec_type: Some("STK".into()),
                    ..Default::default()
                }),
                market_name: Some("NMS".into()),
                distance: None,
                benchmark: None,
                projection: None,
                combo_key: Some("".into()),
            },
            crate::proto::ScannerDataElement {
                rank: Some(1),
                contract: Some(crate::proto::Contract {
                    con_id: Some(76792991),
                    symbol: Some("TSLA".into()),
                    sec_type: Some("STK".into()),
                    ..Default::default()
                }),
                market_name: Some("NMS".into()),
                distance: None,
                benchmark: None,
                projection: None,
                combo_key: None,
            },
        ],
    };

    let results = decode_scanner_data_proto(proto_msg).unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].rank, 0);
    assert_eq!(results[0].contract.contract_id, 265598);
    assert_eq!(results[0].market_name.as_deref(), Some("NMS"));
    assert_eq!(results[0].combo_key, None);
    assert_eq!(results[1].rank, 1);
    assert_eq!(results[1].contract.contract_id, 76792991);
}

/// (case, `market_name` sent, `combo_key` sent, `market_name` decoded, `combo_key` decoded)
type OptionalFieldCase = (
    &'static str,
    Option<&'static str>,
    Option<&'static str>,
    Option<&'static str>,
    Option<&'static str>,
);

#[test]
fn decode_scanner_data_optional_fields() {
    let cases: &[OptionalFieldCase] = &[
        ("stock row", Some("NMS"), None, Some("NMS"), None),
        ("bond row, no market name", None, None, None, None),
        ("empty strings", Some(""), Some(""), None, None),
        ("combo key", Some("NMS"), Some("EFP"), Some("NMS"), Some("EFP")),
    ];
    for (case, market_name, combo_key, expected_market_name, expected_combo_key) in cases {
        let proto_msg = crate::proto::ScannerData {
            req_id: Some(1),
            scanner_data_element: vec![crate::proto::ScannerDataElement {
                rank: Some(3),
                contract: Some(crate::proto::Contract {
                    con_id: Some(265598),
                    ..Default::default()
                }),
                market_name: market_name.map(String::from),
                combo_key: combo_key.map(String::from),
                ..Default::default()
            }],
        };

        let results = decode_scanner_data_proto(proto_msg).unwrap();
        assert_eq!(results.len(), 1, "{case}");
        assert_eq!(results[0].rank, 3, "{case}");
        assert_eq!(results[0].contract.contract_id, 265598, "{case}");
        assert_eq!(results[0].market_name.as_deref(), *expected_market_name, "{case}");
        assert_eq!(results[0].combo_key.as_deref(), *expected_combo_key, "{case}");
    }
}

#[test]
fn decode_scanner_parameters_proto_works() {
    let xml = "<ScanParameterResponse><ScanTypeList /></ScanParameterResponse>";
    let proto_msg = crate::proto::ScannerParameters { xml: Some(xml.into()) };
    let result = decode_scanner_parameters_proto(proto_msg).unwrap();
    assert_eq!(result, xml);
}

#[test]
fn decode_scanner_parameters_proto_empty() {
    let proto_msg = crate::proto::ScannerParameters { xml: None };
    let result = decode_scanner_parameters_proto(proto_msg).unwrap();
    assert_eq!(result, "");
}

#[test]
fn decode_scanner_data_rejects_text_framing() {
    // Servers ≥ the connection floor always emit ScannerData in proto.
    // Text-framed arrival raises `UnexpectedWireFormat` — the message was
    // addressed to this decoder, so it is not skippable. See
    // docs/rules/wire/proto-only-decoding.md.
    assert_rejects_text_framing(
        IncomingMessages::ScannerData,
        "20\03\09000\01\00\0265598\0AAPL\0STK\0\00\0\0SMART\0USD\0AAPL\0NMS\0NMS\0\0\0\0\0",
        decode_scanner_data,
    );
}
