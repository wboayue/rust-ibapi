//! Common message routing logic for sync and async implementations

use log::warn;

use crate::client::ids::{OrderId, WireId};
use crate::errors::Error;
use crate::messages::{
    is_informational_code, routes_by_request_id, IncomingMessages, Notice, ResponseMessage, MESSAGE_RATE_EXCEEDED_CODE, POSITIONS_UNAVAILABLE_CODE,
};

use super::RoutedItem;

/// Represents how a message should be routed
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum RoutingDecision {
    /// Route by request ID
    ByRequestId(i32),
    /// Route by order ID
    ByOrderId(i32),
    /// Route by message type to shared channel
    ByMessageType(IncomingMessages),
    /// Special handling for error messages
    Error(DecodedError),
    /// Shutdown signal
    Shutdown,
}

/// Decoded contents of an Error wire message (type 4), populated regardless of
/// wire format. Carries both warnings ([`crate::messages::WARNING_CODE_RANGE`])
/// and hard errors.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DecodedError {
    pub request_id: i32,
    pub error_code: i32,
    pub error_message: String,
    /// Milliseconds since Unix epoch; `None` for old-format text messages without an error_time field.
    pub error_time: Option<i64>,
    /// `None` when the frame omits it or sends it empty.
    pub advanced_order_reject_json: Option<String>,
}

impl Default for DecodedError {
    fn default() -> Self {
        Self {
            request_id: UNSPECIFIED_REQUEST_ID,
            error_code: 0,
            error_message: String::new(),
            error_time: None,
            advanced_order_reject_json: None,
        }
    }
}

/// Decode the protobuf Error envelope. Defaults match the text-path accessors:
/// missing id → `UNSPECIFIED_REQUEST_ID`, missing error_code → 0,
/// missing `error_msg` → empty, missing or empty `advanced_order_reject_json` →
/// `None`, missing error_time → `None`.
///
/// A [`MESSAGE_RATE_EXCEEDED_CODE`] frame's id was, live, the wire type of the message
/// that went over the rate (209 for a contract details request), not a request
/// or an order, so it decodes as `UNSPECIFIED_REQUEST_ID`. Every consumer of
/// the decoded frame - routing, the order-update copy, `Notice::request_id`,
/// handshake notices - then reads it as request-less.
pub(crate) fn decode_error_envelope(raw_bytes: &[u8]) -> Option<DecodedError> {
    let envelope: crate::proto::ErrorMessage = prost::Message::decode(raw_bytes).ok()?;
    let error_code = envelope.error_code.unwrap_or(0);
    let request_id = match envelope.id {
        Some(id) if error_code != MESSAGE_RATE_EXCEEDED_CODE => id,
        _ => UNSPECIFIED_REQUEST_ID,
    };
    Some(DecodedError {
        request_id,
        error_code,
        error_message: envelope.error_msg.unwrap_or_default(),
        error_time: envelope.error_time,
        advanced_order_reject_json: envelope.advanced_order_reject_json.filter(|json| !json.is_empty()),
    })
}

fn is_order_message(message_type: IncomingMessages) -> bool {
    matches!(
        message_type,
        IncomingMessages::OrderStatus
            | IncomingMessages::OrderBound
            | IncomingMessages::OpenOrder
            | IncomingMessages::OpenOrderEnd
            | IncomingMessages::CompletedOrder
            | IncomingMessages::CompletedOrdersEnd
            | IncomingMessages::ExecutionData
            | IncomingMessages::ExecutionDataEnd
            | IncomingMessages::CommissionsAndFeesReport
    )
}

/// Determine how to route an incoming message
pub(crate) fn determine_routing(message: &ResponseMessage) -> RoutingDecision {
    let message_type = message.message_type();

    if message_type == IncomingMessages::Shutdown {
        return RoutingDecision::Shutdown;
    }

    if message_type == IncomingMessages::Error {
        let raw_bytes = message.raw_bytes();
        let decoded = raw_bytes.and_then(decode_error_envelope).unwrap_or_else(|| {
            if let Some(bytes) = raw_bytes {
                warn!(
                    "error frame did not decode as an ErrorMessage proto ({} bytes); routing it with default fields",
                    bytes.len()
                );
            }
            DecodedError::default()
        });
        return RoutingDecision::Error(decoded);
    }

    // ResponseMessage::{order_id, request_id} are proto-aware, so the same
    // dispatch handles text and protobuf wire formats.
    if is_order_message(message_type) {
        return RoutingDecision::ByOrderId(message.order_id().unwrap_or(-1));
    }
    if let Some(request_id) = message.request_id() {
        return RoutingDecision::ByRequestId(request_id);
    }
    RoutingDecision::ByMessageType(message_type)
}

/// `true` when a subscription keyed by `request_id` can receive `message_type`.
///
/// Two ways in, matching the arm order of [`determine_routing`]: order-scoped
/// types arrive over the order-id channel, and everything else needs a
/// `text_request_id_field` entry.
///
/// `Error` is not one of them, and used to be exempted here so that decoders
/// declaring it would not trip the guard — const declares, guard exempts,
/// circular. [`determine_routing`] classifies `Error` before the allow-list is
/// consulted, so it reaches a subscription as `RoutedItem::Error`/`Notice` and
/// never as a `Response` to decode. The declarations were removed instead; see
/// `test_no_decoder_declares_dispatcher_intercepted_types`.
fn routable_to_request_id_subscription(message_type: IncomingMessages) -> bool {
    is_order_message(message_type) || routes_by_request_id(message_type)
}

/// The first type in `message_types` that a `request_id`-keyed subscription
/// declares but could never receive; `None` when all of them reach it.
///
/// Guards a failure that is otherwise silent end to end: with no
/// `text_request_id_field` entry [`determine_routing`] falls through to
/// `ByMessageType`, the message goes to a shared channel nobody subscribed to,
/// and the subscription simply never yields that variant. `MessageBusStub`
/// tests inject below the dispatcher, so they stay green. See
/// `docs/rules/wire/proto-aware-accessors.md`.
pub(crate) fn first_unroutable_by_request_id(message_types: &[IncomingMessages]) -> Option<IncomingMessages> {
    message_types.iter().copied().find(|&kind| !routable_to_request_id_subscription(kind))
}

/// Routing strategy for order-related messages.
/// Describes which channel keys to try and in what order.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum OrderRoutingStrategy {
    /// Deliver only to the order-update stream, never a client-scoped raw order channel.
    OrderUpdateOnly,
    /// This client's live execution, which carries request id -1: the order
    /// route and the order update stream, aliased under its execution id for
    /// the commission report.
    ExecutionData,
    /// The end of an `executions` reply. Its only id is the request's.
    ExecutionDataEnd,
    /// Deliver to the order_id channel and to the shared channels. The wire
    /// can't tell an open-orders snapshot reply from a live update, so both
    /// consumers get every frame: an open-orders request sees orders with a
    /// live `place_order` subscription, and that subscription misses nothing
    /// (#1033).
    OrderAndShared,
    /// A commission report: by execution id, the only id it carries.
    ByExecutionId,
    /// Route to shared channel only.
    SharedOnly,
    /// Route by order_id only.
    ByOrderId,
    /// An execution in an `executions` reply (its request id names the
    /// request), or another client's execution: that request only, recording
    /// its execution id so the commission report follows. A reply is a
    /// snapshot, so it reaches neither an order route nor the order update
    /// stream; this client's live execution reached both when it happened.
    ByRequestId,
    /// Deliver nowhere.
    Ignore,
}

impl OrderRoutingStrategy {
    /// Whether this client's frame is copied to the order update stream
    /// before its route. An `executions` reply row and end marker never are,
    /// and a commission report only when it is the first for a live fill, a
    /// decision its arm makes. Exhaustive, so a new strategy decides too.
    /// The async dispatcher reads it; the blocking one decides per arm.
    #[cfg(feature = "async")]
    pub(crate) fn copies_to_update_stream(&self) -> bool {
        match self {
            Self::OrderUpdateOnly | Self::ExecutionData | Self::OrderAndShared | Self::SharedOnly | Self::ByOrderId | Self::Ignore => true,
            Self::ExecutionDataEnd | Self::ByExecutionId | Self::ByRequestId => false,
        }
    }
}

/// Whether `message` reports another client's order: its client id is set
/// and is not `client_id`. A frame without one is taken as this client's.
pub(crate) fn is_foreign(message: &ResponseMessage, client_id: i32) -> bool {
    message.client_id().is_some_and(|id| id != client_id)
}

/// The order id of another client's open order, which TWS raises this
/// client's next valid order id past (`docs/wire-facts/orders.md`), or `None`
/// for any other frame. Only `OpenOrder`: a completed order raises nothing.
/// `foreign` is [`is_foreign`]'s answer for `message`.
pub(crate) fn listed_foreign_order(message: &ResponseMessage, foreign: bool) -> Option<i32> {
    if foreign && message.message_type() == IncomingMessages::OpenOrder {
        message.order_id()
    } else {
        None
    }
}

/// Determine the routing strategy for an order-related message type.
///
/// `foreign` marks a frame for another client's order (its client id is not
/// this connection's, e.g. from `all_open_orders`). Order ids are unique per
/// client only, so such a frame skips the order routes and this client's
/// streams: it can only answer a request (#1021). `requested` marks a frame
/// whose request id is in the request range: an `ExecutionData` frame with
/// one answers an `executions` request, while a live one carries -1.
pub(crate) fn order_routing_strategy(message_type: IncomingMessages, foreign: bool, requested: bool) -> OrderRoutingStrategy {
    match message_type {
        IncomingMessages::OrderBound if foreign => OrderRoutingStrategy::Ignore,
        IncomingMessages::ExecutionData if foreign || requested => OrderRoutingStrategy::ByRequestId,
        IncomingMessages::OpenOrder | IncomingMessages::OrderStatus if foreign => OrderRoutingStrategy::SharedOnly,
        IncomingMessages::OrderBound => OrderRoutingStrategy::OrderUpdateOnly,
        IncomingMessages::ExecutionData => OrderRoutingStrategy::ExecutionData,
        IncomingMessages::ExecutionDataEnd => OrderRoutingStrategy::ExecutionDataEnd,
        IncomingMessages::OpenOrder | IncomingMessages::OrderStatus => OrderRoutingStrategy::OrderAndShared,
        IncomingMessages::CommissionsAndFeesReport => OrderRoutingStrategy::ByExecutionId,
        IncomingMessages::CompletedOrder | IncomingMessages::OpenOrderEnd | IncomingMessages::CompletedOrdersEnd => OrderRoutingStrategy::SharedOnly,
        _ => OrderRoutingStrategy::ByOrderId,
    }
}

pub(crate) use crate::client::ids::UNSPECIFIED_REQUEST_ID;

/// Notice to copy onto the order-update stream for an error frame, or `None`
/// when the frame is not order-bound: request-less frames and frames whose id
/// is in the request range carry nothing an order consumer should see. Decided
/// by the id's range alone ([`WireId::classify`]), so whether a request
/// happens to be registered under the number cannot change the answer.
/// A request-less 1104 that names orders is copied by its own disposition
/// ([`ErrorDisposition::NoticeAndOrders`]).
pub(crate) fn order_update_notice(payload: &DecodedError) -> Option<Notice> {
    matches!(WireId::classify(payload.request_id), Some(WireId::Order(_))).then(|| Notice::from(payload.clone()))
}

/// The orders a request-less 1104 names ([`Notice::pending_order_ids`]), keeping
/// only order-range ids. Empty for any other notice, or a 1104 whose text
/// does not parse.
fn pending_orders(notice: &Notice) -> Vec<OrderId> {
    let ids = notice.pending_order_ids().unwrap_or_default();
    ids.into_iter()
        .filter_map(|id| match WireId::classify(id) {
            Some(WireId::Order(order_id)) => Some(order_id),
            _ => None,
        })
        .collect()
}

/// The outcome of classifying an inbound error frame.
///
/// The *policy* (which arm applies) is centralised here; each transport
/// provides only the runtime-specific delivery in its `route_error_message`.
#[derive(Debug)]
pub(crate) enum ErrorDisposition {
    /// Log + `NoticeStream` only (request-less warning).
    NoticeOnly(Notice),
    /// `NoticeStream` + fail-fast fan-out to in-flight one-shot shared
    /// requests (request-less hard error).
    NoticeAndFailOneShots(Notice, Error),
    /// Request-less 1104, "Pending to create N orders: …": `NoticeStream`,
    /// one copy to the order-update stream, and a copy to each named order's
    /// subscription and status streams. TWS has neither created nor refused
    /// those orders, so every copy is a `Notice`.
    NoticeAndOrders(Notice, Vec<OrderId>),
    /// Request-less 2151, "Positions info is not available yet.": `NoticeStream`
    /// and a copy to every `positions` subscription. Each subscription decides
    /// (`StreamDecoder::notice_fails_initial_batch`): one still waiting for its
    /// `PositionEnd` ends, a live one yields the `Notice`.
    NoticeAndPositions(Notice),
    /// Deliver `RoutedItem` to the request or order subscription the id names.
    Route(WireId, RoutedItem),
}

/// Classify an inbound error frame into the action each transport must take.
///
/// Extracts the common policy so that `sync::route_error_message` and
/// `async::route_error_message` are thin runtime-specific delivery shells.
pub(crate) fn classify_error(payload: DecodedError) -> ErrorDisposition {
    // Code 100 is about the connection, and its id was cleared on decode
    // (`decode_error_envelope`). It fails no one-shot: TWS goes on answering
    // the requests until the third frame closes the connection.
    if payload.error_code == MESSAGE_RATE_EXCEEDED_CODE {
        return ErrorDisposition::NoticeOnly(Notice::from(payload));
    }

    // Informational frames (the same rule as `Notice::is_informational`) are
    // delivered as a `Notice`: they neither terminate the subscription nor,
    // when request-less, fail the pending one-shots. Code 0 - a code-less
    // frame, or the fallback for an undecodable one - is informational.
    let is_informational = is_informational_code(payload.error_code, &payload.error_message);

    match WireId::classify(payload.request_id) {
        None => {
            let notice = Notice::from(payload.clone());
            if is_informational {
                if notice.code == POSITIONS_UNAVAILABLE_CODE {
                    return ErrorDisposition::NoticeAndPositions(notice);
                }
                let orders = pending_orders(&notice);
                if orders.is_empty() {
                    ErrorDisposition::NoticeOnly(notice)
                } else {
                    ErrorDisposition::NoticeAndOrders(notice, orders)
                }
            } else {
                ErrorDisposition::NoticeAndFailOneShots(notice, Error::from(payload))
            }
        }
        Some(id) => {
            let item = if is_informational {
                RoutedItem::Notice(Notice::from(payload))
            } else {
                RoutedItem::Error(Error::from(payload))
            };
            ErrorDisposition::Route(id, item)
        }
    }
}

#[cfg(test)]
#[path = "routing_tests.rs"]
mod tests;
