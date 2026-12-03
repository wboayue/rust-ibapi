//! Encoders for Wall Street Horizon messages

use time::Date;

use crate::messages::OutgoingMessages;
use crate::wsh::AutoFill;
use crate::Error;

pub(in crate::wsh) fn encode_request_wsh_metadata(request_id: i32) -> Result<Vec<u8>, Error> {
    crate::proto::encoders::encode_cancel_by_id!(request_id, WshMetaDataRequest, OutgoingMessages::RequestWshMetaData)
}

pub(in crate::wsh) fn encode_cancel_wsh_metadata(request_id: i32) -> Result<Vec<u8>, Error> {
    crate::proto::encoders::encode_cancel_by_id!(request_id, CancelWshMetaData, OutgoingMessages::CancelWshMetaData)
}

/// What a WSH event-data request asks about: one contract, or a JSON filter. TWS takes exactly
/// one of the two in the same request message.
#[derive(Clone, Copy, Debug)]
pub(in crate::wsh) enum EventTarget<'a> {
    Contract(i32),
    Filter(&'a str),
}

pub(in crate::wsh) fn encode_request_wsh_event_data(
    request_id: i32,
    target: EventTarget<'_>,
    start_date: Option<Date>,
    end_date: Option<Date>,
    limit: Option<u16>,
    auto_fill: Option<AutoFill>,
) -> Result<Vec<u8>, Error> {
    use crate::messages::encode_protobuf_message;
    use prost::Message;
    let format = time::macros::format_description!("[year][month][day]");
    let (contract_id, filter) = match target {
        EventTarget::Contract(contract_id) => (Some(contract_id), None),
        EventTarget::Filter(filter) => (None, Some(filter.to_owned())),
    };
    let request = crate::proto::WshEventDataRequest {
        req_id: Some(request_id),
        con_id: contract_id,
        filter,
        fill_watchlist: auto_fill.as_ref().map(|af| af.watchlist),
        fill_portfolio: auto_fill.as_ref().map(|af| af.portfolio),
        fill_competitors: auto_fill.as_ref().map(|af| af.competitors),
        start_date: start_date.and_then(|d| d.format(format).ok()),
        end_date: end_date.and_then(|d| d.format(format).ok()),
        total_limit: limit.map(i32::from),
    };
    Ok(encode_protobuf_message(
        OutgoingMessages::RequestWshEventData as i32,
        &request.encode_to_vec(),
    ))
}

pub(in crate::wsh) fn encode_cancel_wsh_event_data(request_id: i32) -> Result<Vec<u8>, Error> {
    crate::proto::encoders::encode_cancel_by_id!(request_id, CancelWshEventData, OutgoingMessages::CancelWshEventData)
}

// Encoder body assertions live in the migrated sync/async tests via
// `assert_request<B>(builder)`.
