use super::*;
use crate::subscriptions::DecoderContext;

fn account(name: &str) -> AccountId {
    AccountId(name.to_string())
}

#[test]
fn account_updates_slot_follows_the_account_data_count() {
    let mut counts = SharedCounts::default();
    assert!(counts.check_account_updates(Some(&account("DU1"))).is_ok(), "empty slot refused");

    let first = counts.subscribe(OutgoingMessages::RequestAccountData, Some(&account("DU1")), None);
    let second = counts.subscribe(OutgoingMessages::RequestAccountData, Some(&account("DU1")), None);
    assert!(counts.check_account_updates(Some(&account("DU1"))).is_ok(), "same account refused");
    assert!(matches!(
        counts.check_account_updates(Some(&account("DU2"))),
        Err(Error::AccountUpdatesInUse { .. })
    ));

    // Another type's last subscription ending leaves the slot alone.
    let positions = counts.subscribe(OutgoingMessages::RequestPositions, None, None);
    assert!(counts.unsubscribe(positions));
    assert_eq!(counts.account_updates(), Some(&account("DU1")));

    assert!(!counts.unsubscribe(first));
    assert_eq!(counts.account_updates(), Some(&account("DU1")));
    assert!(counts.unsubscribe(second));
    assert_eq!(counts.account_updates(), None);
    assert!(counts.check_account_updates(Some(&account("DU2"))).is_ok());
}

#[test]
fn reset_frees_the_account_updates_slot() {
    let mut counts = SharedCounts::default();
    let stale = counts.subscribe(OutgoingMessages::RequestAccountData, Some(&account("DU1")), None);
    counts.reset();
    assert_eq!(counts.account_updates(), None);

    counts.subscribe(OutgoingMessages::RequestAccountData, Some(&account("DU2")), None);
    assert!(!counts.unsubscribe(stale), "stale ticket released the new session");
    assert_eq!(counts.account_updates(), Some(&account("DU2")));
}

// ---- BufferBound::for_stream -----------------------------------------------

#[test]
fn for_stream_validates_the_limit_and_takes_the_end_from_the_decoder() {
    use crate::contracts::{ContractDetails, OptionChain};
    use crate::market_data::historical::HistoricalDataFrame;
    use crate::messages::IncomingMessages;

    assert!(BufferBound::for_stream::<ContractDetails>(None, DecoderContext::default())
        .unwrap()
        .is_none());
    for limit in [0, MAX_BUFFER_LIMIT + 1] {
        assert!(
            matches!(
                BufferBound::for_stream::<ContractDetails>(Some(limit), DecoderContext::default()),
                Err(Error::InvalidArgument(_))
            ),
            "limit {limit} must be rejected"
        );
    }
    for limit in [1, MAX_BUFFER_LIMIT] {
        let bound = BufferBound::for_stream::<ContractDetails>(Some(limit), DecoderContext::default())
            .unwrap()
            .unwrap();
        assert_eq!(bound.limit, limit);
        assert_eq!(bound.end, &[IncomingMessages::ContractDataEnd]);
    }
    let bound = BufferBound::for_stream::<OptionChain>(Some(8), DecoderContext::default())
        .unwrap()
        .unwrap();
    assert_eq!(bound.end, &[IncomingMessages::SecurityDefinitionOptionParameterEnd]);
    // `HistoricalDataEnd` is a data item on this stream, not an end marker.
    let bound = BufferBound::for_stream::<HistoricalDataFrame>(Some(8), DecoderContext::default())
        .unwrap()
        .unwrap();
    assert!(bound.end.is_empty());
}

// ---- BoundState::admit -----------------------------------------------------

fn response(kind: crate::messages::IncomingMessages) -> RoutedItem {
    RoutedItem::Response(ResponseMessage::from(&format!("{}\0", kind as i32)))
}

#[test]
fn admit_without_an_end_marker_closes_only_on_error_or_overflow() {
    use crate::messages::IncomingMessages::{HistoricalData, HistoricalDataEnd};

    let state = BoundState::new(BufferBound {
        limit: 2,
        end: &[],
        continues: |_, _| false,
        context: DecoderContext::default(),
    });
    assert_eq!(state.admit(&response(HistoricalData), 0), Admit::Deliver);
    assert_eq!(state.admit(&response(HistoricalDataEnd), 1), Admit::Deliver);
    assert!(!state.closed(), "no response is terminal without an end marker");
    assert_eq!(state.admit(&response(HistoricalData), 2), Admit::Overflow);
    assert_eq!(state.admit(&response(HistoricalData), 0), Admit::Discard);

    let state = BoundState::new(BufferBound {
        limit: 2,
        end: &[],
        continues: |_, _| false,
        context: DecoderContext::default(),
    });
    assert_eq!(state.admit(&Error::ConnectionReset.into(), 0), Admit::Deliver);
    assert!(state.closed(), "an error is terminal");
}

/// An error the decoder continues after (10299 on historical bars) is queued like data:
/// the route stays open, and past the cap it overflows. Any other error still closes it.
#[test]
fn admit_keeps_the_route_open_after_an_error_the_decoder_continues() {
    use crate::market_data::historical::HistoricalDataFrame;
    use crate::messages::IncomingMessages::HistoricalData;
    use crate::messages::Notice;

    let error = |code| RoutedItem::Error(Error::Notice(Notice::synthesized(code, String::new())));
    let bound = || {
        BufferBound::for_stream::<HistoricalDataFrame>(Some(2), DecoderContext::default())
            .unwrap()
            .unwrap()
    };

    let state = BoundState::new(bound());
    assert_eq!(state.admit(&error(10299), 0), Admit::Deliver);
    assert!(!state.closed(), "10299 does not end a historical request");
    assert_eq!(state.admit(&response(HistoricalData), 1), Admit::Deliver);
    assert_eq!(state.admit(&error(162), 2), Admit::Deliver);
    assert!(state.closed(), "162 does");

    let state = BoundState::new(bound());
    assert_eq!(
        state.admit(&error(10299), 2),
        Admit::Overflow,
        "a continuing error counts against the cap"
    );
}

#[test]
fn admit_closes_on_any_of_several_end_markers() {
    use crate::messages::IncomingMessages::{CompletedOrdersEnd, OpenOrder, OpenOrderEnd};

    for end in [OpenOrderEnd, CompletedOrdersEnd] {
        let state = BoundState::new(BufferBound {
            limit: 1,
            end: &[OpenOrderEnd, CompletedOrdersEnd],
            continues: |_, _| false,
            context: DecoderContext::default(),
        });
        assert_eq!(state.admit(&response(OpenOrder), 0), Admit::Deliver);
        // At the cap, an end marker still gets through.
        assert_eq!(state.admit(&response(end), 1), Admit::Deliver);
        assert!(state.closed(), "{end:?} is terminal");
    }
}

/// Requests sharing an end marker share one count, an end marker with
/// nothing outstanding (the `OpenOrderEnd` TWS sends at connect) is ignored,
/// a skip passes over every frame up to and including its last end marker,
/// and a refusal retires one reply per request still waiting, at least one.
#[test]
fn unanswered_replies_count_by_end_marker() {
    use crate::messages::IncomingMessages as M;
    let mut unanswered = UnansweredReplies::default();

    unanswered.answered(M::OpenOrderEnd);
    assert!(!unanswered.add(OutgoingMessages::RequestOpenOrders).skips(M::OpenOrder));
    assert!(
        !unanswered.add(OutgoingMessages::RequestCurrentTime).skips(M::CurrentTime),
        "one-shots never skip"
    );

    let mut all = unanswered.add(OutgoingMessages::RequestAllOpenOrders);
    let mut completed = unanswered.add(OutgoingMessages::RequestCompletedOrders);
    assert_eq!(unanswered.pending(M::OpenOrderEnd), 2);
    assert!(!completed.skips(M::CompletedOrder), "another end marker's requests counted");

    for frame in [M::OpenOrder, M::OrderStatus, M::OpenOrderEnd] {
        assert!(all.skips(frame), "{frame:?} of the earlier reply delivered");
    }
    assert!(!all.skips(M::OpenOrder), "own reply skipped");

    unanswered.answered(M::OpenOrderEnd);
    unanswered.answered(M::OpenOrderEnd);
    unanswered.answered(M::OpenOrderEnd);
    assert_eq!(unanswered.pending(M::OpenOrderEnd), 0);

    unanswered.add(OutgoingMessages::RequestPositions);
    unanswered.withdraw(OutgoingMessages::RequestPositions);
    assert_eq!(unanswered.pending(M::PositionEnd), 0, "a withdrawn request still counted");

    let written = |unanswered: &mut UnansweredReplies| {
        let skip = unanswered.add(OutgoingMessages::RequestPositions);
        unanswered.written(OutgoingMessages::RequestPositions, skip.reply);
        skip
    };
    written(&mut unanswered);
    written(&mut unanswered);
    unanswered.refused(OutgoingMessages::RequestPositions);
    assert_eq!(unanswered.pending(M::PositionEnd), 0, "a refusal kept the reply of a request it ended");

    written(&mut unanswered);
    let being_written = unanswered.add(OutgoingMessages::RequestPositions);
    unanswered.refused(OutgoingMessages::RequestPositions);
    assert_eq!(unanswered.pending(M::PositionEnd), 1, "a refusal retired a request still being written");
    assert_eq!(unanswered.written(OutgoingMessages::RequestPositions, being_written.reply), Some(0));
    unanswered.answered(M::PositionEnd);

    let abandoned = written(&mut unanswered);
    written(&mut unanswered);
    unanswered.abandon(SharedTicket {
        message_type: OutgoingMessages::RequestPositions,
        generation: 0,
        reply: abandoned.reply,
    });
    unanswered.refused(OutgoingMessages::RequestPositions);
    assert_eq!(unanswered.pending(M::PositionEnd), 1, "a refusal retires one reply per waiting request");
    unanswered.refused(OutgoingMessages::RequestPositions);
    assert_eq!(unanswered.pending(M::PositionEnd), 0, "a refusal with no waiting request kept a count");
    unanswered.refused(OutgoingMessages::RequestPositions);
    assert_eq!(unanswered.pending(M::PositionEnd), 0);
    unanswered.add(OutgoingMessages::RequestAccountData);
    assert_eq!(unanswered.pending(M::AccountDownloadEnd), 0, "account updates are not counted");

    unanswered.add(OutgoingMessages::RequestOpenOrders);
    unanswered.clear();
    assert_eq!(unanswered.pending(M::OpenOrderEnd), 0, "clear kept a count");
}

/// An `AccountValue` frame of `key` = `value`, as TWS sends it.
pub(super) fn account_value_frame(key: &str, value: &str) -> Vec<u8> {
    use crate::testdata::builders::accounts::account_value;
    use crate::testdata::builders::ResponseProtoEncoder;
    let proto = account_value().key(key).value(value).to_proto();
    crate::common::test_utils::helpers::binary_proto(crate::messages::IncomingMessages::AccountValue as i32, &proto)
}

/// The `AccountDownloadEnd` frame that ends the initial dump.
pub(super) fn account_download_end_frame() -> Vec<u8> {
    use crate::testdata::builders::accounts::account_download_end;
    use crate::testdata::builders::ResponseProtoEncoder;
    let proto = account_download_end().to_proto();
    crate::common::test_utils::helpers::binary_proto(crate::messages::IncomingMessages::AccountDownloadEnd as i32, &proto)
}

/// A `PortfolioValue` frame for the contract `con_id`, as TWS sends it.
pub(super) fn portfolio_value_frame(con_id: i32) -> Vec<u8> {
    use crate::testdata::builders::accounts::portfolio_value;
    use crate::testdata::builders::ResponseProtoEncoder;
    let proto = portfolio_value().contract_id(con_id).to_proto();
    crate::common::test_utils::helpers::binary_proto(crate::messages::IncomingMessages::PortfolioValue as i32, &proto)
}

/// An `OpenOrder` frame for `order_id`, then the `OpenOrderEnd` that ends its reply.
pub(super) fn open_orders_reply(order_id: i32) -> [Vec<u8>; 2] {
    use crate::common::test_utils::helpers::binary_proto;
    use crate::messages::IncomingMessages as M;
    use crate::testdata::builders::orders::{open_order, open_order_end};
    use crate::testdata::builders::ResponseProtoEncoder;
    [
        binary_proto(M::OpenOrder as i32, &open_order().order_id(order_id).to_proto()),
        binary_proto(M::OpenOrderEnd as i32, &open_order_end().to_proto()),
    ]
}

/// `key=value` for an account value, `position <con_id>` for a position,
/// `End` for the end marker.
pub(super) fn account_update_label(update: &crate::accounts::AccountUpdate) -> String {
    use crate::accounts::AccountUpdate;
    match update {
        AccountUpdate::AccountValue(value) => format!("{}={}", value.key, value.value),
        AccountUpdate::PortfolioValue(position) => format!("position {}", position.contract.contract_id),
        AccountUpdate::End => "End".to_string(),
        other => panic!("unexpected account update {other:?}"),
    }
}

#[test]
fn refuse_while_tws_lost_refuses_only_listings_while_lost() {
    use crate::transport::link_state::TwsLink;
    let now = std::time::Instant::now();
    let lost = TwsLink::Lost { since: now };
    let cases = [
        ("open orders, lost", OutgoingMessages::RequestOpenOrders, lost, true),
        ("all open orders, lost", OutgoingMessages::RequestAllOpenOrders, lost, true),
        ("open orders, up", OutgoingMessages::RequestOpenOrders, TwsLink::Up, false),
        (
            "open orders, unknown",
            OutgoingMessages::RequestOpenOrders,
            TwsLink::Unknown { since: now },
            false,
        ),
        ("positions, lost (2151 retires it)", OutgoingMessages::RequestPositions, lost, false),
        (
            "completed orders, lost (answered empty)",
            OutgoingMessages::RequestCompletedOrders,
            lost,
            false,
        ),
        ("account data, lost", OutgoingMessages::RequestAccountData, lost, false),
    ];
    for (name, request, tws, refused) in cases {
        let result = refuse_while_tws_lost(request, tws);
        assert_eq!(matches!(result, Err(Error::TwsLinkLost)), refused, "{name}");
        assert_eq!(result.is_ok(), !refused, "{name}");
    }
}
