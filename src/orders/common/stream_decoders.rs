use crate::messages::{CancelReply, IncomingMessages, Notice, ResponseMessage, ORDER_CANCELLED_CODE};
use crate::orders::common::decoders;
use crate::orders::{CancelOrder, CompletedOrder, Executions, OrderStatus, OrderStatusKind, OrderUpdate, Orders, PlaceOrder};
use crate::subscriptions::{DecoderContext, StreamDecoder};
use crate::Error;

impl StreamDecoder<PlaceOrder> for PlaceOrder {
    const RESPONSE_MESSAGE_IDS: &'static [IncomingMessages] = &[
        IncomingMessages::OpenOrder,
        IncomingMessages::OrderStatus,
        IncomingMessages::ExecutionData,
        IncomingMessages::CommissionsAndFeesReport,
    ];

    fn decode(_context: &DecoderContext, message: &ResponseMessage) -> Result<PlaceOrder, Error> {
        match message.message_type() {
            IncomingMessages::OpenOrder => Ok(PlaceOrder::OpenOrder(decoders::decode_open_order(message)?)),
            IncomingMessages::OrderStatus => Ok(PlaceOrder::OrderStatus(decoders::decode_order_status(message)?)),
            IncomingMessages::ExecutionData => Ok(PlaceOrder::ExecutionData(decoders::decode_execution_data(message)?)),
            IncomingMessages::CommissionsAndFeesReport => {
                Ok(PlaceOrder::CommissionAndFeesReport(decoders::decode_commission_and_fees_report(message)?))
            }
            _ => Err(Error::unexpected_response(message)),
        }
    }
}

impl StreamDecoder<OrderUpdate> for OrderUpdate {
    const RESPONSE_MESSAGE_IDS: &'static [IncomingMessages] = &[
        IncomingMessages::OpenOrder,
        IncomingMessages::OrderBound,
        IncomingMessages::OrderStatus,
        IncomingMessages::ExecutionData,
        IncomingMessages::CommissionsAndFeesReport,
    ];

    fn decode(_context: &DecoderContext, message: &ResponseMessage) -> Result<OrderUpdate, Error> {
        match message.message_type() {
            IncomingMessages::OrderBound => Ok(OrderUpdate::OrderBound(decoders::decode_order_bound(message)?)),
            IncomingMessages::OpenOrder => Ok(OrderUpdate::OpenOrder(decoders::decode_open_order(message)?)),
            IncomingMessages::OrderStatus => Ok(OrderUpdate::OrderStatus(decoders::decode_order_status(message)?)),
            IncomingMessages::ExecutionData => Ok(OrderUpdate::ExecutionData(decoders::decode_execution_data(message)?)),
            IncomingMessages::CommissionsAndFeesReport => Ok(OrderUpdate::CommissionAndFeesReport(decoders::decode_commission_and_fees_report(
                message,
            )?)),
            _ => Err(Error::unexpected_response(message)),
        }
    }
}

impl StreamDecoder<OrderStatus> for OrderStatus {
    const RESPONSE_MESSAGE_IDS: &'static [IncomingMessages] = &[IncomingMessages::OrderStatus];

    fn decode(_context: &DecoderContext, message: &ResponseMessage) -> Result<OrderStatus, Error> {
        match message.message_type() {
            IncomingMessages::OrderStatus => decoders::decode_order_status(message),
            _ => Err(Error::unexpected_response(message)),
        }
    }
}

impl StreamDecoder<CancelOrder> for CancelOrder {
    const RESPONSE_MESSAGE_IDS: &'static [IncomingMessages] = &[IncomingMessages::OrderStatus];

    fn decode(_context: &DecoderContext, message: &ResponseMessage) -> Result<CancelOrder, Error> {
        match message.message_type() {
            IncomingMessages::OrderStatus => Ok(CancelOrder::OrderStatus(decoders::decode_order_status(message)?)),
            _ => Err(Error::unexpected_response(message)),
        }
    }

    /// A terminal status other than `Cancelled` is the cancel's last frame: a
    /// fill that overtook the cancel (`Filled`, then often no notice), an order
    /// TWS never acknowledged (`ApiCancelled`, no 202), or one TWS rejected
    /// while the cancel was pending (`Inactive`, no `Cancelled` or 202). Live:
    /// `docs/wire-facts/orders.md#a-fill-overtakes-a-cancel`. Not probed: a
    /// cancel of an order already resting `Inactive`.
    fn ends_request(&self) -> bool {
        let CancelOrder::OrderStatus(status) = self;
        status.status.is_terminal() && status.status != OrderStatusKind::Cancelled
    }

    /// The 202 that follows a `Cancelled` status within a millisecond ends the
    /// cancel, so its reason (a discard) still reaches the caller. Live:
    /// `docs/wire-facts/orders.md#202-follows-its-own-connections-cancelled`.
    fn notice_ends_request(notice: &Notice) -> bool {
        notice.code == ORDER_CANCELLED_CODE
    }

    /// Only a cancel's own refusals end it: the replies [`Notice::cancel_reply`]
    /// reads as `NotFound` (10147), `InState` (10148) or `Inconclusive` (161),
    /// the errors a cancel has drawn live (`docs/wire-facts/orders.md#cancel-refusals`).
    /// Any other error on the order id is taken to answer another request on
    /// it, such as a modify refused with 201 or 388 just before the cancel was
    /// sent, while the cancel goes on to `Cancelled` and 202; it arrives as a
    /// notice. 10363, a non-ASCII `ext_operator`, also refuses a cancel, but
    /// the client rejects that value before sending.
    fn error_continues_request(notice: &Notice, _context: &DecoderContext) -> bool {
        !matches!(
            notice.cancel_reply(),
            Some(CancelReply::NotFound | CancelReply::InState { .. } | CancelReply::Inconclusive)
        )
    }
}

impl StreamDecoder<Orders> for Orders {
    const RESPONSE_MESSAGE_IDS: &'static [IncomingMessages] =
        &[IncomingMessages::OpenOrder, IncomingMessages::OrderStatus, IncomingMessages::OpenOrderEnd];
    const END_MESSAGES: &'static [IncomingMessages] = &[IncomingMessages::OpenOrderEnd];

    fn decode(_context: &DecoderContext, message: &ResponseMessage) -> Result<Orders, Error> {
        match message.message_type() {
            IncomingMessages::OpenOrder => Ok(Orders::OrderData(decoders::decode_open_order(message)?)),
            IncomingMessages::OrderStatus => Ok(Orders::OrderStatus(decoders::decode_order_status(message)?)),
            _ => Err(Error::unexpected_response(message)),
        }
    }
}

impl StreamDecoder<CompletedOrder> for CompletedOrder {
    const RESPONSE_MESSAGE_IDS: &'static [IncomingMessages] = &[IncomingMessages::CompletedOrder, IncomingMessages::CompletedOrdersEnd];
    const END_MESSAGES: &'static [IncomingMessages] = &[IncomingMessages::CompletedOrdersEnd];

    fn decode(_context: &DecoderContext, message: &ResponseMessage) -> Result<CompletedOrder, Error> {
        match message.message_type() {
            IncomingMessages::CompletedOrder => decoders::decode_completed_order(message),
            _ => Err(Error::unexpected_response(message)),
        }
    }
}

impl StreamDecoder<Executions> for Executions {
    const RESPONSE_MESSAGE_IDS: &'static [IncomingMessages] = &[
        IncomingMessages::ExecutionData,
        IncomingMessages::CommissionsAndFeesReport,
        IncomingMessages::ExecutionDataEnd,
    ];
    const END_MESSAGES: &'static [IncomingMessages] = &[IncomingMessages::ExecutionDataEnd];

    fn decode(_context: &DecoderContext, message: &ResponseMessage) -> Result<Executions, Error> {
        match message.message_type() {
            IncomingMessages::ExecutionData => Ok(Executions::ExecutionData(decoders::decode_execution_data(message)?)),
            IncomingMessages::CommissionsAndFeesReport => {
                Ok(Executions::CommissionAndFeesReport(decoders::decode_commission_and_fees_report(message)?))
            }
            _ => Err(Error::unexpected_response(message)),
        }
    }
}

#[cfg(test)]
#[path = "stream_decoders_tests.rs"]
mod tests;
