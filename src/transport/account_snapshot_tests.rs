use super::*;
use crate::common::test_utils::helpers::proto_response;
use crate::testdata::builders::accounts::{account_download_end, account_update_time, account_value, portfolio_value};
use crate::testdata::builders::ResponseProtoEncoder;

fn value(key: &str, value: &str) -> ResponseMessage {
    proto_response(IncomingMessages::AccountValue, account_value().key(key).value(value).encode_proto())
}

fn position(con_id: i32) -> ResponseMessage {
    proto_response(IncomingMessages::PortfolioValue, portfolio_value().contract_id(con_id).encode_proto())
}

/// The raw frames of `messages`, to compare them.
fn raw(messages: &[ResponseMessage]) -> Vec<Option<&[u8]>> {
    messages.iter().map(ResponseMessage::raw_bytes).collect()
}

fn record(snapshot: &mut AccountSnapshot, message: &ResponseMessage) {
    snapshot.record(message.message_type(), message);
}

/// Each item keeps its latest frame, in the order the items first arrived;
/// the latest update time follows, and the end marker comes last once it has
/// arrived.
#[test]
fn seed_holds_the_latest_frame_per_item_then_the_end() {
    let mut snapshot = AccountSnapshot::default();
    snapshot.start();
    let (cash, liquidation, end) = (
        value("CashBalance", "100"),
        value("NetLiquidation", "200"),
        proto_response(IncomingMessages::AccountDownloadEnd, account_download_end().encode_proto()),
    );
    let time = proto_response(IncomingMessages::AccountUpdateTime, account_update_time().encode_proto());
    for frame in [&cash, &position(1), &liquidation, &time] {
        record(&mut snapshot, frame);
    }
    assert_eq!(
        raw(&snapshot.seed()),
        raw(&[cash, position(1), liquidation.clone(), time.clone()]),
        "no end before the dump ends"
    );

    record(&mut snapshot, &end);
    let newer_cash = value("CashBalance", "150");
    for frame in [&newer_cash, &position(2), &time] {
        record(&mut snapshot, frame);
    }
    assert_eq!(
        raw(&snapshot.seed()),
        raw(&[newer_cash, position(1), liquidation, position(2), time, end])
    );
}

/// Nothing is recorded while no stream is live, and stopping forgets the
/// stream.
#[test]
fn records_only_while_a_stream_is_live() {
    let mut snapshot = AccountSnapshot::default();
    record(&mut snapshot, &value("CashBalance", "100"));
    assert!(snapshot.seed().is_empty(), "recorded with no live stream");

    snapshot.start();
    record(&mut snapshot, &value("CashBalance", "100"));
    snapshot.stop();
    record(&mut snapshot, &value("CashBalance", "200"));
    assert!(snapshot.seed().is_empty(), "stop kept the stream");

    snapshot.start();
    assert!(snapshot.seed().is_empty(), "a new stream started from an old one");
}
