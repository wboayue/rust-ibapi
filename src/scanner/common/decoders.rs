use crate::messages::ResponseMessage;
use crate::Error;

use super::super::ScannerData;

// Both ScannerParameters and ScannerData gate at `PROTOBUF_SCAN_DATA` (210),
// at or below the connection floor (`require_protobuf_support`), so the server
// always emits proto framing for these messages — text-framed arrival is
// rejected via `ResponseMessage::require_proto`, which raises
// `Error::UnexpectedWireFormat` (docs/rules/wire/proto-only-decoding.md).

pub(crate) fn decode_scanner_parameters_proto(p: crate::proto::ScannerParameters) -> Result<String, Error> {
    Ok(p.xml.unwrap_or_default())
}

pub(in crate::scanner) fn decode_scanner_data(message: &ResponseMessage) -> Result<Vec<ScannerData>, Error> {
    decode_scanner_data_proto(message.proto()?)
}

pub(crate) fn decode_scanner_data_proto(p: crate::proto::ScannerData) -> Result<Vec<ScannerData>, Error> {
    let mut results = Vec::with_capacity(p.scanner_data_element.len());
    for elem in p.scanner_data_element {
        // A row without a contract has nothing to identify it; the C# client skips it too.
        let Some(contract) = elem.contract.as_ref() else {
            log::debug!("scanner row {:?} has no contract; skipped", elem.rank);
            continue;
        };
        let contract = crate::proto::decoders::decode_contract(contract)?;
        results.push(ScannerData {
            rank: elem.rank.unwrap_or_default(),
            contract,
            market_name: elem.market_name.filter(|s| !s.is_empty()),
            combo_key: elem.combo_key.filter(|s| !s.is_empty()),
        });
    }

    Ok(results)
}

#[cfg(test)]
#[path = "decoders_tests.rs"]
mod tests;
