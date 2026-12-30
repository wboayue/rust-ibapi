//! TWS notices: the [`Notice`] type, its [`NoticeCategory`] classification,
//! [`ConnectivityStatus`], and the notice code constants and ranges.

use std::fmt::Display;

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use super::ResponseMessage;
use crate::orders::OrderStatusKind;

#[cfg(test)]
#[path = "notice_tests.rs"]
mod tests;

/// An error message from the TWS API.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Notice {
    /// Request or order ID that originated the notice.
    /// `None` for request-less notices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<i32>,
    /// Error code reported by TWS.
    pub code: i32,
    /// Human-readable error message text.
    pub message: String,
    /// When TWS raised the notice. `None` when the frame carries no time.
    pub error_time: Option<OffsetDateTime>,
    /// Advanced order-reject JSON payload, present on hard order-rejection
    /// notices. `None` when TWS sends it absent or empty; serde loads a stored
    /// `""` as `None` too.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "deserialize_non_empty")]
    pub advanced_order_reject_json: Option<String>,
}

/// `null`, a missing key and `""` all load as `None`, so stored JSON keeps the
/// decode path's "absent or empty is `None`" invariant.
pub(crate) fn deserialize_non_empty<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Option::<String>::deserialize(deserializer)?.filter(|value| !value.is_empty()))
}

/// Error code indicating an order was cancelled (confirmation, not an error).
pub const ORDER_CANCELLED_CODE: i32 = 202;

/// "OrderId 52 that needs to be cancelled is not found.": TWS does not know the order for this
/// client id ([`CancelReply::NotFound`]).
pub(crate) const CANCEL_NOT_FOUND_CODE: i32 = 10147;

/// "OrderId 1 that needs to be cancelled cannot be cancelled, state: Filled.": the order is in a
/// state TWS cancels nothing in ([`CancelReply::InState`]).
pub(crate) const CANCEL_REFUSED_STATE_CODE: i32 = 10148;

/// "Cancel attempted when order is not in a cancellable state.": inconclusive by itself
/// ([`CancelReply::Inconclusive`]).
pub(crate) const NOT_CANCELLABLE_CODE: i32 = 161;

/// Generic order-message code whose text determines whether TWS reports a warning or an error.
pub const ORDER_MESSAGE_CODE: i32 = 399;

/// "Pending to create N orders: 55, 57": after a 1100 (connectivity lost), the orders TWS has
/// not created. [`Notice::pending_order_ids`] reads the ids.
pub const ORDER_CREATION_PENDING_CODE: i32 = 1104;

/// "Positions info is not available yet.": sent with no request id in answer to a positions
/// request TWS can't serve (seen live after a 1100); TWS sends nothing more for that request.
/// A [`WARNING_CODE_RANGE`] code; a `positions()` subscription still waiting for its first
/// `PositionEnd` ends with it as `Err(Error::Notice)`.
pub const POSITIONS_UNAVAILABLE_CODE: i32 = 2151;

/// "Failed to request live updates (disconnected).": TWS ends a keep-up-to-date historical bar
/// request with it when the request's HMDS farm breaks, and never serves that request again
/// (`docs/wire-facts/market-data.md#keep-up-to-date-bars-after-an-internet-cut`).
///
/// A `subscribe_with_updates()` subscription ends with it as `Err(Error::Notice)`.
/// `Client::resubscribing` instead reopens the request once TWS reports the farm back and yields
/// [`Gap::LiveUpdatesLost`](crate::subscriptions::Gap::LiveUpdatesLost) before its first item.
///
/// # Examples
///
/// ```
/// use ibapi::Error;
/// use ibapi::notices::LIVE_UPDATES_DISCONNECTED_CODE;
///
/// fn farm_lost<T>(item: &Result<T, Error>) -> bool {
///     matches!(item, Err(Error::Notice(notice)) if notice.code == LIVE_UPDATES_DISCONNECTED_CODE)
/// }
/// # let _ = farm_lost::<()>;
/// ```
pub const LIVE_UPDATES_DISCONNECTED_CODE: i32 = 10182;

/// "Market depth data has been RESET". A [`DATA_ADVISORY_CODES`] entry; a
/// depth subscription yields it as [`MarketDepths::Reset`](crate::market_data::realtime::MarketDepths::Reset).
pub(crate) const MARKET_DEPTH_RESET_CODE: i32 = 317;

/// "Historical Market Data Service query message". Always a `Warning`, whatever the text. Every
/// form seen live reports on a request TWS goes on with: "HMDS server connection was successful"
/// before a historical request's bars (#1136), "no items retrieved" on an empty scan (#886), and
/// "N out of M items retrieved" before a bond scan's rows (`docs/wire-facts/scanner.md`).
pub(crate) const HMDS_QUERY_MESSAGE_CODE: i32 = 165;

/// "Order TIF was set to DAY based on order preset." TWS applied the preset's
/// time in force to an order that left it unset, such as an `exerciseOptions`
/// request, and goes on with the order, so it is a warning.
pub(crate) const ORDER_PRESET_TIF_CODE: i32 = 10349;

/// "Order held while securities are located." A short sale above the shares
/// TWS can borrow at once: TWS holds the order for a locate and goes on with it
/// (`Submitted` follows), so it is a warning. Live: TWS 223, 2026-11-30
/// (`docs/wire-facts/orders.md#short-sales-locate-hold-and-not-available-for-short-sale`).
pub(crate) const ORDER_HELD_FOR_LOCATE_CODE: i32 = 404;

/// "Max rate of messages per second has been exceeded". TWS sends one per breach and closes the
/// connection after the third; until then it answers the requests. The frame's id was the wire
/// type of the message that went over (contract details and market data type requests), not a
/// request or an order, and the client reads every code-100 id that way (live: 2026-12-10, paper;
/// `docs/wire-facts/protocol.md#code-100-counts-message-rate-breaches-and-the-third-closes-the-connection`).
/// [`Notice::message_rate_breach_count`] reads which breach a notice reports.
pub const MESSAGE_RATE_EXCEEDED_CODE: i32 = 100;

/// "No security definition has been found for the request".
pub(crate) const NO_SECURITY_DEFINITION_CODE: i32 = 200;

/// "Historical Market Data Service error message" (e.g. a disabled scanner
/// type, or no data for a historical query).
pub(crate) const HMDS_ERROR_CODE: i32 = 162;

/// "Error validating request" (e.g. an invalid account code).
pub(crate) const REQUEST_VALIDATION_CODE: i32 = 321;

/// "Requested market data is not subscribed": a market data, tick-by-tick,
/// realtime bars or market depth request without the exchange's data permission.
pub(crate) const MARKET_DATA_NOT_SUBSCRIBED_CODE: i32 = 354;

/// "Invalid Real-time Query": a realtime bars request without the exchange's
/// data permission, or with a `whatToShow` the contract has no data for
/// (`TRADES` on a forex pair).
pub(crate) const REALTIME_QUERY_INVALID_CODE: i32 = 420;

/// "Requested market data is not subscribed. Delayed market data is not
/// enabled." A market data request without the permission.
pub(crate) const MARKET_DATA_DELAYED_NOT_ENABLED_CODE: i32 = 10168;

/// "Requested market data requires additional subscription for API ... Delayed market data is
/// available." Ends the request at TWS whatever the market data type: nothing follows it, and
/// a cancel draws 300 (310 for depth). With a delayed type set, a contract TWS has delayed data
/// for draws 10167 instead
/// (`docs/wire-facts/market-data.md#market-data-type-and-permission-notices`).
pub(crate) const MARKET_DATA_SUBSCRIPTION_REQUIRED_CODE: i32 = 10089;

/// "Failed to request tick-by-tick data" (e.g. no market data permission).
pub(crate) const TICK_BY_TICK_FAILED_CODE: i32 = 10189;

/// "Max number of tick-by-tick requests has been reached.": a request on a sixth instrument
/// (`docs/wire-facts/market-data.md#tick-by-tick-requests-are-limited-to-five-instruments`).
pub(crate) const TICK_BY_TICK_LIMIT_CODE: i32 = 10190;

/// "Expected what to show is AGGTRADES, please use that instead of TRADES" (or the reverse
/// for non-crypto). On a historical bar request TWS goes on with the `whatToShow` it names
/// and sends that series (`docs/wire-facts/market-data.md#10299-whattoshow-substitution`).
pub(crate) const WHAT_TO_SHOW_SUBSTITUTED_CODE: i32 = 10299;

/// "No market data during competing live session". In internet outages of 6 minutes or more it
/// reached every market data stream, and TWS resumed the ticks on the same request once its farms
/// were back (`docs/wire-facts/protocol.md#internet-cut-restore-notices-and-which-streams-resume`).
/// From a live login competing with the paper account, TWS resumed them once the live session
/// logged out (`docs/wire-facts/protocol.md#10197-from-a-competing-live-session`).
pub(crate) const COMPETING_LIVE_SESSION_CODE: i32 = 10197;

/// Range of error codes that are considered warnings: the whole `21xx` band.
///
/// IB's published table stops at 2169, but the gateway keeps adding codes above
/// it (2176, the fractional-share size-rule warning; 2187, generic ticks
/// unavailable on delayed-data fallback), and a ceiling of 2169 turned each new
/// one into a hard error that failed in-flight one-shots and ended
/// subscriptions.
pub const WARNING_CODE_RANGE: std::ops::RangeInclusive<i32> = 2100..=2199;

/// Code 0 is a code-less frame: IB Gateway omits `error_code` on informational
/// notices (e.g. "Warning: Approaching max rate of 50 messages per second"),
/// and the absent field decodes to 0. An error frame that fails proto decode
/// falls back to the same default, so code 0 never carries a hard error.
///
/// Code 165 ([`HMDS_QUERY_MESSAGE_CODE`]) reports on a query TWS goes on with.
/// Code 10349 ([`ORDER_PRESET_TIF_CODE`]) and code 404 ([`ORDER_HELD_FOR_LOCATE_CODE`])
/// report an order TWS goes on with.
pub(crate) fn is_warning_message(code: i32, message: &str) -> bool {
    code == 0
        || code == ORDER_PRESET_TIF_CODE
        || code == ORDER_HELD_FOR_LOCATE_CODE
        || WARNING_CODE_RANGE.contains(&code)
        || (code == ORDER_MESSAGE_CODE && message.lines().any(|line| line.trim_start().starts_with("Warning:")))
        || code == HMDS_QUERY_MESSAGE_CODE
}

/// Classify a raw error frame into a disjoint [`NoticeCategory`].
///
/// The single owner of the precedence chain documented on [`NoticeCategory`];
/// [`Notice::category`] and [`is_informational_code`] both derive from it, so
/// routing and the public partition cannot disagree.
pub(crate) fn classify(code: i32, message: &str) -> NoticeCategory {
    if code == ORDER_CANCELLED_CODE {
        NoticeCategory::Cancellation
    } else if DATA_ADVISORY_CODES.contains(&code) {
        NoticeCategory::DataAdvisory
    } else if is_warning_message(code, message) {
        NoticeCategory::Warning
    } else if SYSTEM_MESSAGE_CODES.contains(&code) {
        NoticeCategory::SystemMessage
    } else if REQUEST_ERROR_CODES.contains(&code) {
        NoticeCategory::RequestError
    } else if ORDER_REJECTION_CODES.contains(&code) {
        NoticeCategory::OrderRejection
    } else if ORDER_CHANGE_REJECTION_CODES.contains(&code) {
        NoticeCategory::OrderChangeRejection
    } else if ORDER_REJECTION_CODE_RANGE.contains(&code) {
        NoticeCategory::OrderRejection
    } else {
        NoticeCategory::Error
    }
}

/// Check if an error code is informational: every [`NoticeCategory`] except
/// `RequestError`, `OrderRejection`, `OrderChangeRejection` and `Error`.
///
/// For these TWS proceeds with the request, the frame confirms an outcome the
/// caller asked for, or the frame reports a connection-wide state change
/// rather than a failed request — so they are routed as a `Notice` rather
/// than terminating the subscription as an `Error`, and, when request-less,
/// they do not fail the pending one-shots.
///
/// System messages never stand in for a per-request answer: after 1100 TWS
/// still answers or rejects each request itself, and after 1300 the socket is
/// dropped, so pending one-shots see `Error::ConnectionReset` from the
/// transport reset and retry. Note 202 and the system codes are deliberately
/// *not* in [`is_warning_message`]: `Notice::is_warning()` stays false for
/// them; only the routing disposition treats them like warnings.
pub(crate) fn is_informational_code(code: i32, message: &str) -> bool {
    // Exhaustive on purpose: a new `NoticeCategory` variant must decide its
    // routing disposition here, not inherit one from a wildcard.
    match classify(code, message) {
        NoticeCategory::Cancellation | NoticeCategory::DataAdvisory | NoticeCategory::Warning | NoticeCategory::SystemMessage => true,
        NoticeCategory::RequestError | NoticeCategory::OrderRejection | NoticeCategory::OrderChangeRejection | NoticeCategory::Error => false,
    }
}

/// Connectivity between IB and TWS has been lost.
pub(crate) const CONNECTIVITY_LOST_CODE: i32 = 1100;
/// Connectivity restored, but market data was lost; resubscription is required.
pub(crate) const CONNECTIVITY_RESTORED_DATA_LOST_CODE: i32 = 1101;
/// Connectivity restored with market data maintained (nothing lost).
pub(crate) const CONNECTIVITY_RESTORED_DATA_MAINTAINED_CODE: i32 = 1102;
/// Socket port was reset during an active connection; the connection is dropped.
pub(crate) const SOCKET_PORT_RESET_CODE: i32 = 1300;
/// TWS's link to its server is broken: sent instead of 1100 in the handshake of a
/// session that connects during an outage.
pub(crate) const SERVER_CONNECTIVITY_BROKEN_CODE: i32 = 2110;

/// System message codes: connectivity status, and the orders an outage leaves pending.
/// - 1100: Connectivity lost
/// - 1101: Connectivity restored, market data lost (resubscribe needed)
/// - 1102: Connectivity restored, market data maintained
/// - 1104: Orders TWS has not created yet, sent with 1100 ([`ORDER_CREATION_PENDING_CODE`])
/// - 1300: Socket port reset during active connection
///
/// A slice rather than an array so that adding a code is not a type change
/// for callers that bind the constant explicitly.
pub const SYSTEM_MESSAGE_CODES: &[i32] = &[
    CONNECTIVITY_LOST_CODE,
    CONNECTIVITY_RESTORED_DATA_LOST_CODE,
    CONNECTIVITY_RESTORED_DATA_MAINTAINED_CODE,
    ORDER_CREATION_PENDING_CODE,
    SOCKET_PORT_RESET_CODE,
];

/// Data-advisory codes: frames that look like errors but reject nothing — the
/// request stands and data keeps flowing. Each one describes what will arrive
/// (a fallback, a partial entitlement, or a reset of what was already
/// delivered), so they are informational notices, not errors. Classifying them
/// as errors would terminate the subscription before its data arrives.
/// - 317: Market depth data has been RESET. Please empty deep book contents
///   before applying any new entries. A depth subscription yields it as
///   [`MarketDepths::Reset`](crate::market_data::realtime::MarketDepths::Reset).
/// - 2188: Up-to-the-second historical data requires additional subscription for the API.
/// - 10090: Part of requested market data is not subscribed. Subscription-independent ticks are still active.
/// - 10091: Part of requested market data requires additional subscription for API.
/// - 10167: Requested market data is not subscribed. Displaying delayed market data.
///
/// A slice rather than an array so that adding a code is not a type change
/// for callers that bind the constant explicitly.
pub const DATA_ADVISORY_CODES: &[i32] = &[MARKET_DEPTH_RESET_CODE, 2188, 10090, 10091, 10167];

/// Request-error codes inside [`ORDER_REJECTION_CODE_RANGE`]: a request other
/// than an order failed (market data, depth, historical data, scanner, session
/// setup). Classified [`NoticeCategory::RequestError`], ahead of the band.
///
/// Only codes that never answer an order are listed, except 354, which also
/// answers an order TWS holds for a precaution (live: 2026-12-29, paper TWS;
/// `docs/wire-facts/orders.md#orders-held-for-a-precaution-apipending-with-354-or-383`).
/// Codes that answer both orders and other requests stay [`NoticeCategory::OrderRejection`], so
/// [`Notice::is_order_rejection`] keeps matching them on order streams: 200 (no
/// security definition) and 320-323 (server error reading, validating or
/// processing a request; 320 answers an invalid attached order, #842).
/// - 300: Can't find EId with ticker Id (cancelling unknown market data).
/// - 301, 302: Invalid ticker action; error parsing stop ticker string.
/// - 309: Max number of market depth requests has been reached.
/// - 310: Can't find the subscribed market depth.
/// - 316: Market depth data has been HALTED. Please re-subscribe.
/// - 319: Invalid log level.
/// - 326: Client id already in use.
/// - 327: Only clientId 0 can set the auto bind TWS orders property.
/// - 330, 331: Managed accounts list needs an FA or STL account with managed accounts.
/// - 354: Not subscribed to requested market data.
/// - 357: Client version out of date.
/// - 365, 366: No scanner subscription / historical data query for the ticker id.
/// - 385, 386: Duplicate ticker id for scanner subscription / historical data query.
///
/// A slice rather than an array so that adding a code is not a type change
/// for callers that bind the constant explicitly.
pub const REQUEST_ERROR_CODES: &[i32] = &[300, 301, 302, 309, 310, 316, 319, 326, 327, 330, 331, 354, 357, 365, 366, 385, 386];

/// TWS refused the session: another connection holds this client id. Sent
/// once after `start_api`, then TWS closes the socket; the handshake turns it
/// into [`Error::ClientIdInUse`](crate::Error::ClientIdInUse).
pub(crate) const CLIENT_ID_IN_USE_CODE: i32 = 326;

/// "Paper trading disclaimer must first be accepted for API connection.": a
/// paper TWS is not taking API sessions yet. Sent during the handshake, then
/// TWS resets the socket; the handshake turns it into
/// [`Error::PaperDisclaimerNotAccepted`](crate::Error::PaperDisclaimerNotAccepted).
/// A restarting paper TWS sent it for under 15 s, and one waiting at its
/// disclaimer dialog on every attempt until a person accepted it
/// (`docs/wire-facts/protocol.md#tws-restart-and-reconnect`). A live account
/// never sends it.
pub(crate) const PAPER_DISCLAIMER_CODE: i32 = 10141;

/// Every data-farm status code, with the farm kind and connectivity state it
/// reports. The one source for [`ConnectivityStatus::from_code`] and
/// [`DataFarmKind::from_code`], so a code has a kind exactly when it has a
/// status. All inside [`WARNING_CODE_RANGE`].
pub(crate) const FARM_CODES: [(i32, DataFarmKind, ConnectivityStatus); 9] = [
    (2103, DataFarmKind::MarketData, ConnectivityStatus::Broken),
    (2104, DataFarmKind::MarketData, ConnectivityStatus::Ok),
    (2108, DataFarmKind::MarketData, ConnectivityStatus::Inactive),
    (2119, DataFarmKind::MarketData, ConnectivityStatus::Connecting),
    (2105, DataFarmKind::HistoricalData, ConnectivityStatus::Broken),
    (2106, DataFarmKind::HistoricalData, ConnectivityStatus::Ok),
    (2107, DataFarmKind::HistoricalData, ConnectivityStatus::Inactive),
    (2157, DataFarmKind::SecurityDefinition, ConnectivityStatus::Broken),
    (2158, DataFarmKind::SecurityDefinition, ConnectivityStatus::Ok),
];

/// Separator before the farm name in an inactive-farm notice (2107, 2108), which
/// ends "…available upon demand.usfarm" where the other farm notices use `:`.
/// Live 2026-11-14 (2108, Gateway 226); see `docs/wire-facts/protocol.md#data-farm-notices`.
const FARM_INACTIVE_NAME_SEPARATOR: &str = "upon demand.";

fn farm_entry(code: i32) -> Option<(DataFarmKind, ConnectivityStatus)> {
    FARM_CODES.iter().find(|(c, ..)| *c == code).map(|&(_, kind, status)| (kind, status))
}

/// The order-rejection band (200-399): order parameter validation, margin and
/// risk-check rejections.
///
/// [`Notice::category`] classifies a code in this band as
/// [`NoticeCategory::OrderRejection`] unless an earlier rule claims it; see
/// [`NoticeCategory`] for the precedence chain.
pub const ORDER_REJECTION_CODE_RANGE: std::ops::RangeInclusive<i32> = 200..=399;

/// Order rejections outside [`ORDER_REJECTION_CODE_RANGE`], each verified live: TWS created
/// no order, or assigned a perm id and discarded it. Classified
/// [`NoticeCategory::OrderRejection`].
///
/// Leave a code out until a live probe settles whether it rejects the order or only the
/// request: a code wrongly classified as an order rejection makes a consumer drop an order
/// that is still working. 161 stays [`NoticeCategory::Error`]: it answered a refused cancel,
/// and also a cancel that ended the order (`docs/wire-facts/orders.md#cancel-refusals`).
///
/// Evidence: 103, 110, 10244 and 10317 in
/// `docs/wire-facts/orders.md#order-rejections-outside-the-200-399-band`; 461 and 10311 in
/// `docs/wire-facts/orders.md#orders-tws-discards-461-and-10311`.
///
/// A slice rather than an array so that adding a code is not a type change
/// for callers that bind the constant explicitly.
pub const ORDER_REJECTION_CODES: &[i32] = &[103, 110, 10244, 10317, 461, 10311];

/// A refused cancel or modify, each verified live: the request changed nothing. Classified
/// [`NoticeCategory::OrderChangeRejection`]. Every code answered an order request with no
/// change of status; all but 10242 carried the order id.
///
/// Evidence: 104, 105, 10067, 10241 and 10242 in
/// `docs/wire-facts/orders.md#refused-modifies-leave-the-order-working`; 10147 and 10148 in
/// `docs/wire-facts/orders.md#cancel-refusals`.
///
/// A slice rather than an array so that adding a code is not a type change
/// for callers that bind the constant explicitly.
pub const ORDER_CHANGE_REJECTION_CODES: &[i32] = &[104, 105, 10067, 10241, 10242, CANCEL_NOT_FOUND_CODE, CANCEL_REFUSED_STATE_CODE];

/// Log a subscription that fell behind its broadcast channel and had
/// `skipped` frames evicted. The subscription yields
/// [`Gap::Lagged`](crate::subscriptions::Gap::Lagged) in their place. The
/// single owner of the non-order lag wording.
#[cfg(feature = "async")]
pub(crate) fn log_subscription_lag(skipped: u64) {
    log::warn!("subscription fell behind; {skipped} frames dropped (consumer lagged broadcast channel)");
}

/// [`log_subscription_lag`] for an order-class channel, where a gap means
/// lost order state: logged as an error, and the message says to resync.
/// The single owner of the order lag wording.
#[cfg(feature = "async")]
pub(crate) fn log_order_lag(skipped: u64) {
    log::error!("order stream fell behind; {skipped} frames dropped — order state unknown, resync with open_orders() / executions()");
}

/// Typed classification of a [`Notice`] by TWS error-code range.
///
/// Returned by [`Notice::category`]. Forms a disjoint partition over all
/// possible notices; when classifications overlap on the wire, the classifier
/// resolves overlap by **precedence**:
///
/// 1. [`Cancellation`](Self::Cancellation) — exact code 202.
/// 2. [`DataAdvisory`](Self::DataAdvisory) — [`DATA_ADVISORY_CODES`]. Ahead of
///    the ranges: 317 is inside [`ORDER_REJECTION_CODE_RANGE`] and 2188 inside
///    [`WARNING_CODE_RANGE`].
/// 3. [`Warning`](Self::Warning) — [`WARNING_CODE_RANGE`], code 399 with a `Warning:`
///    line, code 10349 (order TIF set from the order preset), code 404 (order held
///    for a locate), or code 0 (a frame whose `error_code` field was absent on the
///    wire).
/// 4. [`SystemMessage`](Self::SystemMessage) — [`SYSTEM_MESSAGE_CODES`]: 1100, 1101, 1102,
///    1104, 1300.
/// 5. [`RequestError`](Self::RequestError) — [`REQUEST_ERROR_CODES`]. Ahead of
///    [`ORDER_REJECTION_CODE_RANGE`], which they sit inside.
/// 6. Order codes outside the band, each verified live:
///    [`OrderRejection`](Self::OrderRejection) for [`ORDER_REJECTION_CODES`],
///    [`OrderChangeRejection`](Self::OrderChangeRejection) for
///    [`ORDER_CHANGE_REJECTION_CODES`].
/// 7. [`OrderRejection`](Self::OrderRejection) — [`ORDER_REJECTION_CODE_RANGE`],
///    excluding the cases above.
/// 8. [`Error`](Self::Error) — everything else.
///
/// Each `Notice::is_*` category predicate ([`Notice::is_cancellation`],
/// [`Notice::is_warning`], ...) is `category() == X` for its variant `X`, so the
/// predicates are disjoint too.
///
/// Marked `#[non_exhaustive]` so IBKR can introduce new code ranges without a
/// breaking release.
///
/// # Examples
///
/// ```no_run
/// use ibapi::notices::{Notice, NoticeCategory};
/// # let notice: Notice = unimplemented!();
/// match notice.category() {
///     NoticeCategory::OrderRejection => eprintln!("rejected: {}", notice),
///     NoticeCategory::RequestError   => eprintln!("failed: {}",   notice),
///     NoticeCategory::Warning        => eprintln!("warn: {}",     notice),
///     NoticeCategory::Error          => eprintln!("error: {}",    notice),
///     _ => {}
/// }
/// ```
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticeCategory {
    /// Order cancellation confirmation (exact code 202).
    Cancellation,
    /// Informational warning ([`WARNING_CODE_RANGE`], code 399 with a `Warning:`
    /// line, code 165 "Historical Market Data Service query message", code 10349 "Order
    /// TIF was set to DAY based on order preset", code 404 "Order held while securities
    /// are located", or code 0 — a code-less frame).
    Warning,
    /// Connectivity / system status (codes 1100, 1101, 1102, 1104, 1300).
    SystemMessage,
    /// TWS rejected an order request ([`ORDER_REJECTION_CODE_RANGE`] excluding the
    /// cases above it in the precedence chain, and [`ORDER_REJECTION_CODES`]).
    ///
    /// For a new order, TWS created no order. For a modify of a working order, TWS
    /// rejected the modification only: the order goes on working with its previous
    /// terms and status (live: 201 for an off-tick price and for
    /// margin, 321 for a zero size; `docs/wire-facts/orders.md#refused-modifies-leave-the-order-working`).
    /// TWS does not say which request on the order id it answers. The newest subscription
    /// on the id ends with it as an error, unless it is a `cancel_order` subscription;
    /// earlier ones, and a newer `cancel_order` one, receive it as a notice and keep
    /// going (see `Client::place_order`). Check for a status already seen for the order
    /// before treating it as gone.
    OrderRejection,
    /// TWS refused a cancel or modify of an order id, and the request changed nothing
    /// ([`ORDER_CHANGE_REJECTION_CODES`]). The order keeps the state it had: still
    /// working (105, 10067, 10241, 10242), finished (104, 10148), or unknown to TWS
    /// (10147: never created, or finished some time before, as on paper TWS
    /// server 228). Its statuses, `open_orders`, or `completed_orders` tell
    /// which.
    ///
    /// 10242 arrives with request id 0, so it is reported against order id 0, not the
    /// modified order, whose `place_order` subscription gets no reply
    /// (`docs/wire-facts/orders.md#refused-modifies-leave-the-order-working`). 161 is
    /// not in this category: one live cancel drew it after it ended the order.
    OrderChangeRejection,
    /// A request other than an order failed ([`REQUEST_ERROR_CODES`]): market
    /// data, depth, historical data, scanner, session setup. Terminal.
    RequestError,
    /// Data advisory ([`DATA_ADVISORY_CODES`]): the request is not rejected and
    /// data follows — a fallback, a partial entitlement, or a depth-book reset.
    /// Informational.
    DataAdvisory,
    /// Any other error code.
    Error,
}

/// Connectivity sub-state of a data-farm notice within [`WARNING_CODE_RANGE`].
///
/// Returned by [`Notice::connectivity_status`] (and [`ConnectivityStatus::from_code`]
/// for a raw code) for the data-farm status codes; `None` for every other notice.
/// Lets reconnect/health logic tell "farm came back online" from "farm went
/// inactive" without re-parsing codes. Additive to [`NoticeCategory`], which still
/// classifies all of [`WARNING_CODE_RANGE`] as [`NoticeCategory::Warning`]
/// (bar the advisory 2188).
///
/// The code→state vocabulary follows IB's published Message Codes table:
///
/// | State | Codes | Wire meaning |
/// |---|---|---|
/// | [`Ok`](Self::Ok) | 2104, 2106, 2158 | …data farm connection is OK |
/// | [`Broken`](Self::Broken) | 2103, 2105, 2157 | …data farm connection is broken |
/// | [`Inactive`](Self::Inactive) | 2107, 2108 | …connection is inactive but should be available upon demand |
/// | [`Connecting`](Self::Connecting) | 2119 | …data farm is connecting |
///
/// The variant set is closed: an unrecognized code classifies as `None`
/// (via [`ConnectivityStatus::from_code`]), not a new variant — so callers can
/// match exhaustively and handle unknowns through the `Option`.
///
/// # Examples
///
/// ```no_run
/// use ibapi::notices::{Notice, ConnectivityStatus};
/// # let notice: Notice = unimplemented!();
/// match notice.connectivity_status() {
///     Some(ConnectivityStatus::Ok)         => {/* farm healthy */}
///     Some(ConnectivityStatus::Broken)     => {/* link down */}
///     Some(ConnectivityStatus::Inactive)   => {/* dormant, available on demand */}
///     Some(ConnectivityStatus::Connecting) => {/* reconnecting */}
///     None => {/* not a data-farm notice */}
/// }
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ConnectivityStatus {
    /// Data-farm connection is OK.
    Ok,
    /// Data-farm connection is broken.
    Broken,
    /// Connection inactive but available upon demand.
    Inactive,
    /// Connection is in the process of connecting.
    Connecting,
}

impl ConnectivityStatus {
    /// Classify a raw TWS error code into a data-farm connectivity sub-state.
    ///
    /// Returns `Some(..)` for the data-farm status codes inside
    /// [`WARNING_CODE_RANGE`]; `None` for every other code. Use this when you
    /// hold a raw code; use [`Notice::connectivity_status`] when you hold a
    /// [`Notice`].
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::notices::ConnectivityStatus;
    /// assert_eq!(ConnectivityStatus::from_code(2104), Some(ConnectivityStatus::Ok));
    /// assert_eq!(ConnectivityStatus::from_code(2105), Some(ConnectivityStatus::Broken));
    /// assert_eq!(ConnectivityStatus::from_code(500), None);
    /// ```
    pub fn from_code(code: i32) -> Option<ConnectivityStatus> {
        farm_entry(code).map(|(_, status)| status)
    }
}

/// Which data farm a data-farm notice is about, by its code.
///
/// | Kind | Codes | Wire text |
/// |---|---|---|
/// | [`MarketData`](Self::MarketData) | 2103, 2104, 2108, 2119 | Market data farm … |
/// | [`HistoricalData`](Self::HistoricalData) | 2105, 2106, 2107 | HMDS data farm … |
/// | [`SecurityDefinition`](Self::SecurityDefinition) | 2157, 2158 | Sec-def data farm … |
///
/// The codes are those of [`ConnectivityStatus`], so a notice has a kind exactly
/// when it has a status.
///
/// The variant set is closed: an unrecognized code classifies as `None` (via
/// [`DataFarmKind::from_code`]), not a new variant, so callers can match
/// exhaustively and handle unknowns through the `Option`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DataFarmKind {
    /// Live market data (`usfarm`, `usopt`, `cashfarm`, ...).
    MarketData,
    /// Historical market data, IB's HMDS (`ushmds`, ...).
    HistoricalData,
    /// Security definitions: contract details and option chains (`secdefnj`, ...).
    SecurityDefinition,
}

impl DataFarmKind {
    /// The farm kind a data-farm status code reports on; `None` for every other code.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::notices::DataFarmKind;
    /// assert_eq!(DataFarmKind::from_code(2104), Some(DataFarmKind::MarketData));
    /// assert_eq!(DataFarmKind::from_code(2105), Some(DataFarmKind::HistoricalData));
    /// assert_eq!(DataFarmKind::from_code(500), None);
    /// ```
    pub fn from_code(code: i32) -> Option<DataFarmKind> {
        farm_entry(code).map(|(kind, _)| kind)
    }
}

/// The data farm a notice reports on and its state, from [`Notice::data_farm`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DataFarm {
    /// The farm's kind, from the notice code.
    pub kind: DataFarmKind,
    /// The farm's connectivity state, from the notice code; the same value as
    /// [`Notice::connectivity_status`].
    pub status: ConnectivityStatus,
    /// The farm's name, parsed from the message text: `usfarm` in
    /// "Market data farm connection is OK:usfarm" or in "…available upon
    /// demand.usfarm" (the inactive shape, 2107 and 2108). `None` when the
    /// message names none. Best-effort: TWS carries the name only in free text.
    pub name: Option<String>,
}

/// What a notice says about a cancel of an order, from [`Notice::cancel_reply`].
///
/// One notice cannot always say what became of the order. Combine it with the
/// order's status updates (`order_status_stream`, or the `cancel_order`
/// subscription, which delivers both): a Cancelled status is what ends an
/// order. Each reply arrives with the order id as its request id, and a reply to
/// one cancel can reach the subscription of another cancel of the same order.
/// `discarded` and the 10148 state are read from TWS's English text; a TWS set
/// to another language was not probed. The variants cite headings of
/// `docs/wire-facts/orders.md` (`orders.md#…`); `docs/state-machines.md` lists
/// them with their evidence.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CancelReply {
    /// 202 "Order Canceled - reason:...": TWS reports the order cancelled, with
    /// a Cancelled status in the same millisecond. It says nothing of who asked
    /// for it. `discarded` is set when the reason says TWS discarded the order
    /// rather than cancel it at the exchange: a held order (`transmit` false),
    /// or one TWS discarded (461, 10311, a VOL order). A working order's cancel
    /// draws an empty reason (`orders.md#held-orders-listings-cancel-sequence-other-clients-release`,
    /// `orders.md#161-after-a-discard-and-a-cancel-while-one-is-in-flight`,
    /// `orders.md#orders-tws-discards-461-and-10311`).
    Cancelled {
        /// The reason names a discard.
        discarded: bool,
    },
    /// 10147 "OrderId 52 that needs to be cancelled is not found.": TWS does
    /// not know the order for this client id. On TWS it answered ids never
    /// sent, orders rejected at entry (110, 10244), orders TWS never created
    /// during an outage, a held order that a TWS restart lost, and an
    /// order another client id placed: held, filled, or still working, in which
    /// case it went on working.
    ///
    /// The order may have existed. On TWS server 228 a finished order drew
    /// 10148 at first and 10147 later: the answer changed between 8 s and 15 s
    /// after a `Cancelled`, and between 20 s and 48 s after a fill, on the same
    /// connection or a new one. A contributor saw 10147 on paper Gateway. Read
    /// the order lists before treating the order as never created. A listed
    /// order was created; an unlisted one may still be a held order (`transmit`
    /// false), which no list shows (`orders.md#cancel-refusals`,
    /// `orders.md#orders-tws-names-in-1104`,
    /// `orders.md#cancel-from-a-new-connection-of-an-order-finished-on-an-earlier-one`).
    NotFound,
    /// 10148 "OrderId 1 that needs to be cancelled cannot be cancelled, state:
    /// Filled.": the order is in a state TWS cancels nothing in, and keeps it.
    /// `state` is the state the text names: `Filled` or `Cancelled` for an
    /// order that finished seconds before, also from a new connection on TWS
    /// (later it can draw 10147), and `PendingCancel` for an order with a
    /// cancel in flight, which a second cancel 1 ms after the first drew, or
    /// with an earlier cancel TWS left unanswered, which can later go back to
    /// working (`orders.md#cancel-refusals`,
    /// `orders.md#161-after-a-discard-and-a-cancel-while-one-is-in-flight`,
    /// `orders.md#ext_operator-and-manual_order_indicator-on-orders-and-cancels`).
    /// `None` when the text names no state.
    InState {
        /// The order's state, from the message text.
        state: Option<OrderStatusKind>,
    },
    /// 161 "Cancel attempted when order is not in a cancellable state.":
    /// inconclusive by itself. The rule: when a Cancelled status and a 202 came
    /// before it on the same order, in the same millisecond, the cancel ended
    /// the order (a held order's discard); otherwise the order did not change,
    /// as for a global cancel of a PendingCancel order. A working order's cancel
    /// draws Cancelled and 202 and no 161
    /// (`orders.md#held-orders-listings-cancel-sequence-other-clients-release`,
    /// `orders.md#161-after-a-discard-and-a-cancel-while-one-is-in-flight`,
    /// `orders.md#ext_operator-and-manual_order_indicator-on-orders-and-cancels`).
    /// The `cancel_order` subscription ends on the 202, so it never yields that
    /// trailing 161; `order_update_stream` does.
    ///
    /// A handler that keeps only the last notice gets this wrong: it takes the
    /// Cancelled status, then the 161 that follows in the same millisecond, and
    /// loses the cancel. Let a Cancelled status or a 202 decide, and a 161 never
    /// undo them:
    ///
    /// ```
    /// use ibapi::orders::OrderStatusKind;
    /// use ibapi::notices::CancelReply;
    ///
    /// #[derive(Debug, PartialEq)]
    /// enum Order { Working, Ended }
    ///
    /// fn on_reply(order: Order, reply: CancelReply) -> Order {
    ///     match reply {
    ///         CancelReply::Cancelled { .. } => Order::Ended,
    ///         // A finished order: the cancel changed nothing, but the order is over.
    ///         CancelReply::InState { state: Some(OrderStatusKind::Filled | OrderStatusKind::Cancelled) } => Order::Ended,
    ///         // A 161 never undoes a Cancelled; alone it leaves the order as it was.
    ///         _ => order,
    ///     }
    /// }
    ///
    /// // A held order's cancel: 202, then 161 in the same millisecond.
    /// let order = on_reply(Order::Working, CancelReply::Cancelled { discarded: true });
    /// assert_eq!(on_reply(order, CancelReply::Inconclusive), Order::Ended);
    /// // A 161 alone leaves the order as it was.
    /// assert_eq!(on_reply(Order::Working, CancelReply::Inconclusive), Order::Working);
    /// ```
    Inconclusive,
}

impl From<&ResponseMessage> for Notice {
    /// Build a Notice from a protobuf Error frame; at floor 213 every Error
    /// payload arrives proto-encoded. Returns `Notice::from(DecodedError::default())`
    /// (empty / code 0) if the proto bytes are absent or undecodable.
    fn from(message: &ResponseMessage) -> Notice {
        let payload = message
            .raw_bytes()
            .and_then(crate::transport::routing::decode_error_envelope)
            .unwrap_or_default();
        Notice::from(payload)
    }
}

impl Notice {
    /// Returns `true` if this is error 162 with the text "HMDS query returned no data": a
    /// historical data request that matched no data.
    ///
    /// Error 162 also carries rejections, such as a pacing violation or "invalid step", and only
    /// the message distinguishes between them. `false` for a 162 means some other 162 text, not
    /// that the request has data.
    ///
    /// A request returns this notice as [`Error::Notice`](crate::Error::Notice). A
    /// `between(..).fetch()` that splits its range counts it as an empty page instead, unless
    /// every request draws one.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::notices::Notice;
    ///
    /// let notice = Notice {
    ///     request_id: Some(7),
    ///     code: 162,
    ///     message: "Historical Market Data Service error message:HMDS query returned no data: ESZ7@CME Trades".into(),
    ///     error_time: None,
    ///     advanced_order_reject_json: None,
    /// };
    /// assert!(notice.is_hmds_no_data());
    /// ```
    pub fn is_hmds_no_data(&self) -> bool {
        const NO_DATA_PREFIX: &str = "Historical Market Data Service error message:HMDS query returned no data: ";
        self.code == HMDS_ERROR_CODE && self.message.starts_with(NO_DATA_PREFIX)
    }

    /// Returns `true` if this is error 162 with the text "Historical data request pacing
    /// violation": TWS refused a historical data request under its pacing rules.
    ///
    /// TWS sends the same text for each pacing rule that drew a refusal: a request identical to a
    /// recent one, more than 60 requests for 1-second bars in ten minutes, and a burst of requests
    /// for one contract and `whatToShow`
    /// (`docs/wire-facts/market-data.md#one-second-bar-requests-are-refused-under-three-pacing-rules`).
    /// Error 162 also carries other rejections and the no-data reply, and only the message
    /// distinguishes between them. `false` for a 162 means some other 162 text, not that TWS
    /// served the request.
    ///
    /// A request returns this notice as [`Error::Notice`](crate::Error::Notice); a split
    /// `between(..).fetch()` returns it inside
    /// [`Error::BarsBetween`](crate::Error::BarsBetween) when a request after the first draws it.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::notices::Notice;
    ///
    /// let notice = Notice {
    ///     request_id: Some(7),
    ///     code: 162,
    ///     message: "Historical Market Data Service error message:Historical data request pacing violation".into(),
    ///     error_time: None,
    ///     advanced_order_reject_json: None,
    /// };
    /// assert!(notice.is_pacing_violation());
    /// ```
    pub fn is_pacing_violation(&self) -> bool {
        const PACING_VIOLATION: &str = "Historical Market Data Service error message:Historical data request pacing violation";
        self.code == HMDS_ERROR_CODE && self.message == PACING_VIOLATION
    }

    /// A request-less notice with no wire timestamp and no
    /// advanced-order-reject JSON, for tests.
    #[cfg(test)]
    pub(crate) fn synthesized(code: i32, message: String) -> Notice {
        Notice {
            request_id: None,
            code,
            message,
            error_time: None,
            advanced_order_reject_json: None,
        }
    }

    /// Returns `true` if this notice indicates an order was cancelled (code 202).
    ///
    /// Code 202 is sent by TWS to confirm an order cancellation. This is an
    /// informational message, not an error.
    pub fn is_cancellation(&self) -> bool {
        self.category() == NoticeCategory::Cancellation
    }

    /// Returns `true` if this is a warning message.
    ///
    /// Warnings are [`WARNING_CODE_RANGE`], code 399 with a `Warning:` line, code
    /// 10349 (order TIF set from the order preset), code 404 (order held for a
    /// locate), and code 0 — a frame whose `error_code` field was absent on the
    /// wire, which IB Gateway sends for informational notices. Same as
    /// `category() == NoticeCategory::Warning`.
    pub fn is_warning(&self) -> bool {
        self.category() == NoticeCategory::Warning
    }

    /// Returns `true` if this is a system/connectivity message (codes 1100-1102, 1104, 1300).
    ///
    /// System messages indicate connectivity status changes:
    /// - 1100: Connectivity between IB and TWS lost
    /// - 1101: Connectivity restored, market data lost (resubscribe needed)
    /// - 1102: Connectivity restored, market data maintained
    /// - 1104: Orders TWS has not created yet, sent with 1100; see [`Notice::pending_order_ids`]
    /// - 1300: Socket port reset during active connection
    pub fn is_system_message(&self) -> bool {
        self.category() == NoticeCategory::SystemMessage
    }

    /// Returns `true` if this is a data advisory ([`DATA_ADVISORY_CODES`]).
    ///
    /// Data advisories reject nothing: the request stands and data follows —
    /// a fallback, a partial entitlement, or a depth-book reset. The
    /// subscription stays open and the notice is informational, not an error.
    /// This does not guarantee that every requested field will arrive.
    pub fn is_data_advisory(&self) -> bool {
        self.category() == NoticeCategory::DataAdvisory
    }

    /// Returns `true` if this is an informational notice (not an error).
    ///
    /// Informational notices include cancellation confirmations, warnings,
    /// system/connectivity messages, and data advisories.
    pub fn is_informational(&self) -> bool {
        is_informational_code(self.code, &self.message)
    }

    /// Returns `true` if this is an error requiring attention.
    ///
    /// Returns `false` for informational messages like cancellation confirmations,
    /// warnings, and system messages.
    pub fn is_error(&self) -> bool {
        !self.is_informational()
    }

    /// Returns `true` if this notice is an order rejection
    /// ([`NoticeCategory::OrderRejection`]).
    ///
    /// On a modify of a working order, it rejects the modification only and the
    /// order goes on working; see [`NoticeCategory::OrderRejection`].
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::notices::Notice;
    /// # let notice: Notice = unimplemented!();
    /// if notice.is_order_rejection() {
    ///     eprintln!("rejection: {}", notice);
    /// }
    /// ```
    pub fn is_order_rejection(&self) -> bool {
        self.category() == NoticeCategory::OrderRejection
    }

    /// Returns `true` if TWS refused a cancel or modify of an order and the
    /// request changed nothing ([`NoticeCategory::OrderChangeRejection`]).
    ///
    /// The order keeps whatever state it had, which may be working, finished, or
    /// never created; do not treat it as ended on this notice alone.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::notices::Notice;
    ///
    /// let notice = Notice {
    ///     request_id: Some(7),
    ///     code: 10148,
    ///     message: "OrderId 7 that needs to be cancelled cannot be cancelled, state: Filled.".into(),
    ///     error_time: None,
    ///     advanced_order_reject_json: None,
    /// };
    /// assert!(notice.is_order_change_rejection());
    /// assert!(!notice.is_order_rejection());
    /// ```
    pub fn is_order_change_rejection(&self) -> bool {
        self.category() == NoticeCategory::OrderChangeRejection
    }

    /// Returns `true` if a request other than an order failed
    /// ([`REQUEST_ERROR_CODES`], [`NoticeCategory::RequestError`]).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::notices::Notice;
    /// # let notice: Notice = unimplemented!();
    /// if notice.is_request_error() {
    ///     eprintln!("request failed: {}", notice);
    /// }
    /// ```
    pub fn is_request_error(&self) -> bool {
        self.category() == NoticeCategory::RequestError
    }

    /// Classify this notice into a disjoint [`NoticeCategory`].
    ///
    /// See [`NoticeCategory`] for the precedence chain.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::notices::{Notice, NoticeCategory};
    /// # let notice: Notice = unimplemented!();
    /// let kind = match notice.category() {
    ///     NoticeCategory::Cancellation
    ///     | NoticeCategory::Warning
    ///     | NoticeCategory::DataAdvisory
    ///     | NoticeCategory::SystemMessage => "informational",
    ///     NoticeCategory::RequestError
    ///     | NoticeCategory::OrderRejection
    ///     | NoticeCategory::OrderChangeRejection
    ///     | NoticeCategory::Error => "error",
    ///     _ => "unknown",
    /// };
    /// # let _ = kind;
    /// ```
    pub fn category(&self) -> NoticeCategory {
        classify(self.code, &self.message)
    }

    /// Classify the data-farm connectivity sub-state of this notice.
    ///
    /// Returns `Some(..)` for the data-farm status codes inside
    /// [`WARNING_CODE_RANGE`]; `None` for every other notice. Additive to
    /// [`Notice::category`], which still classifies the farm codes as
    /// [`NoticeCategory::Warning`]. Thin wrapper over
    /// [`ConnectivityStatus::from_code`].
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::notices::{Notice, ConnectivityStatus};
    /// # let notice: Notice = unimplemented!();
    /// if notice.connectivity_status() == Some(ConnectivityStatus::Broken) {
    ///     eprintln!("data farm down: {notice}");
    /// }
    /// ```
    pub fn connectivity_status(&self) -> Option<ConnectivityStatus> {
        ConnectivityStatus::from_code(self.code)
    }

    /// The data farm this notice reports on: its kind, connectivity state and
    /// name, so a caller can track each farm separately; `None` for a notice that
    /// is not about a data farm.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::notices::{ConnectivityStatus, DataFarm, DataFarmKind, Notice};
    /// # let notice: Notice = unimplemented!();
    /// if let Some(DataFarm { kind: DataFarmKind::MarketData, status: ConnectivityStatus::Ok, name }) = notice.data_farm() {
    ///     println!("market data farm {name:?} is back");
    /// }
    /// ```
    pub fn data_farm(&self) -> Option<DataFarm> {
        let (kind, status) = farm_entry(self.code)?;
        let name = self
            .message
            .rsplit_once(':')
            .or_else(|| self.message.rsplit_once(FARM_INACTIVE_NAME_SEPARATOR))
            .map(|(_, name)| name.trim())
            .filter(|name| !name.is_empty())
            .map(str::to_owned);
        Some(DataFarm { kind, status, name })
    }

    /// Returns the order ids a 1104 notice names, as in "Pending to create 2 orders: 55, 57".
    /// Returns `None` for another notice, an empty list, or an invalid entry.
    ///
    /// TWS sends 1104 with request id -1 alongside a 1100 (connectivity lost), and again as
    /// the list grows. In paper probes, TWS later created a named order, rejected it
    /// (200 on its own id), or never created it (live: 2026-11-26 to 2026-12-29;
    /// `docs/wire-facts/orders.md#orders-tws-names-in-1104`).
    ///
    /// After connectivity returns, reconcile each named order with open orders, completed
    /// orders, executions, and order status updates before deciding whether it is safe to retry.
    ///
    /// Besides the notice stream, the client delivers a request-less 1104 to the `place_order`
    /// subscription and `order_status_stream`s of each order it names, and once to
    /// `order_update_stream`, as a
    /// [`SubscriptionItem::Notice`](crate::subscriptions::SubscriptionItem) that ends none of
    /// them; `wait_for_fill` returns
    /// [`OrderOutcome::PendingCreation`](crate::orders::OrderOutcome::PendingCreation). It is a [`NoticeCategory::SystemMessage`], so it does not fail requests in
    /// flight.
    ///
    /// The ids come from the message text, which TWS writes in English on the paper account
    /// probed. A TWS set to another language was not probed; a message this method cannot read
    /// gives `None`.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::notices::{Notice, ORDER_CREATION_PENDING_CODE};
    ///
    /// let notice = Notice {
    ///     request_id: None,
    ///     code: ORDER_CREATION_PENDING_CODE,
    ///     message: "Pending to create 2 orders: 55, 57".into(),
    ///     error_time: None,
    ///     advanced_order_reject_json: None,
    /// };
    /// assert_eq!(notice.pending_order_ids(), Some(vec![55, 57]));
    /// ```
    pub fn pending_order_ids(&self) -> Option<Vec<i32>> {
        if self.code != ORDER_CREATION_PENDING_CODE {
            return None;
        }
        let (_, ids) = self.message.rsplit_once(':')?;
        let ids = ids.trim();
        ids.strip_suffix(',').unwrap_or(ids).split(',').map(|id| id.trim().parse().ok()).collect()
    }

    /// The number TWS puts at the end of an error 100 ("Max rate of messages per second has been
    /// exceeded"): its count of the times this connection has gone over the message rate.
    /// `None` for every other notice.
    ///
    /// TWS closes the connection about half a second after the notice numbered 3. Up to then
    /// it goes on answering requests, so 1 and 2 are a warning to slow down. The count did not
    /// fall back in five minutes, and a new connection starts again at 1 (live: 2026-12-10,
    /// paper;
    /// `docs/wire-facts/protocol.md#code-100-counts-message-rate-breaches-and-the-third-closes-the-connection`).
    /// TWS sends these only when the gateway is set to reject messages above the rate.
    ///
    /// The number comes from the message text, which TWS writes in English on the paper
    /// account probed. A TWS set to another language was not probed; a message this method
    /// cannot read gives `None`.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::notices::{Notice, MESSAGE_RATE_EXCEEDED_CODE};
    ///
    /// let notice = Notice {
    ///     request_id: None,
    ///     code: MESSAGE_RATE_EXCEEDED_CODE,
    ///     message: "Max rate of messages per second has been exceeded:max=50 rec=109 (2)".into(),
    ///     error_time: None,
    ///     advanced_order_reject_json: None,
    /// };
    /// assert_eq!(notice.message_rate_breach_count(), Some(2));
    /// ```
    pub fn message_rate_breach_count(&self) -> Option<u32> {
        if self.code != MESSAGE_RATE_EXCEEDED_CODE {
            return None;
        }
        let (_, count) = self.message.trim_end().rsplit_once('(')?;
        count.strip_suffix(')')?.parse().ok()
    }

    /// What this notice says about a cancel of an order: 202 (cancelled), 10147
    /// (not found), 10148 (in a state it cannot be cancelled in, which the text
    /// names) or 161 (inconclusive by itself); `None` for every other notice. A
    /// 10363 on a cancel request is not a reply here: the client rejects a
    /// non-ASCII `ext_operator`, the one field seen to draw it, before sending. See [`CancelReply`] for
    /// what each says and what to combine it with.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::orders::OrderStatusKind;
    /// use ibapi::notices::{CancelReply, Notice};
    ///
    /// let notice = Notice {
    ///     request_id: Some(7),
    ///     code: 10148,
    ///     message: "OrderId 7 that needs to be cancelled cannot be cancelled, state: Filled.".into(),
    ///     error_time: None,
    ///     advanced_order_reject_json: None,
    /// };
    /// match notice.cancel_reply() {
    ///     Some(CancelReply::InState { state: Some(OrderStatusKind::Filled) }) => println!("order 7 is filled"),
    ///     Some(CancelReply::Inconclusive) => println!("wait for a Cancelled status, or read the order lists"),
    ///     Some(reply) => println!("{reply:?}"),
    ///     None => println!("not about a cancel"),
    /// }
    /// ```
    pub fn cancel_reply(&self) -> Option<CancelReply> {
        match self.code {
            ORDER_CANCELLED_CODE => Some(CancelReply::Cancelled {
                discarded: self
                    .message
                    .split_once("reason:")
                    .is_some_and(|(_, reason)| reason.to_lowercase().contains("discarded")),
            }),
            CANCEL_NOT_FOUND_CODE => Some(CancelReply::NotFound),
            CANCEL_REFUSED_STATE_CODE => {
                let state = self
                    .message
                    .split_once("state:")
                    .and_then(|(_, rest)| rest.split_whitespace().next())
                    .map(|state| state.trim_end_matches(['.', ',']))
                    .filter(|state| !state.is_empty())
                    .and_then(|state| state.parse().ok());
                Some(CancelReply::InState { state })
            }
            NOT_CANCELLABLE_CODE => Some(CancelReply::Inconclusive),
            _ => None,
        }
    }

    /// Log severity for this notice, derived from [`Notice::category`] so that
    /// every code in a category logs alike regardless of which numeric band it
    /// sits in.
    ///
    /// Informational categories log at `warn` (the caller may want to act:
    /// a fallback engaged, a book must be cleared), with three exceptions at
    /// `info`: the cancellation confirmation, data-farm notices that need no
    /// action, and 165 (an HMDS query report). A farm that is
    /// OK, `Inactive` ("…available upon demand") or `Connecting` is routine on
    /// nearly every connect; only `Broken` warns.
    /// System connectivity codes are graded by how much they matter: 1102
    /// (restored, data maintained) → info; 1101 (restored, data lost —
    /// resubscribe required) → warn; 1100 (connectivity lost) and 1300 (socket
    /// reset) → error. Request errors, order rejections, refused order changes and
    /// errors log at `error`.
    fn log_level(&self) -> log::Level {
        use log::Level;
        match self.category() {
            NoticeCategory::Cancellation => Level::Info,
            NoticeCategory::Warning
                if matches!(
                    self.connectivity_status(),
                    Some(ConnectivityStatus::Ok | ConnectivityStatus::Inactive | ConnectivityStatus::Connecting)
                ) =>
            {
                Level::Info
            }
            NoticeCategory::Warning if self.code == HMDS_QUERY_MESSAGE_CODE => Level::Info,
            NoticeCategory::Warning | NoticeCategory::DataAdvisory => Level::Warn,
            NoticeCategory::SystemMessage => match self.code {
                CONNECTIVITY_RESTORED_DATA_MAINTAINED_CODE => Level::Info,
                CONNECTIVITY_RESTORED_DATA_LOST_CODE => Level::Warn,
                _ => Level::Error,
            },
            NoticeCategory::RequestError | NoticeCategory::OrderRejection | NoticeCategory::OrderChangeRejection | NoticeCategory::Error => {
                Level::Error
            }
        }
    }

    /// Log this notice at [`Notice::log_level`].
    pub(crate) fn log(&self) {
        log::log!(self.log_level(), "{self}");
    }
}

impl Display for Notice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {}", self.code, self.message)
    }
}

impl From<crate::transport::routing::DecodedError> for Notice {
    /// Build a Notice from a dispatcher-decoded error payload, moving the
    /// `error_message` and `advanced_order_reject_json` strings and converting
    /// `error_time` (millis-since-epoch) to `OffsetDateTime`.
    fn from(payload: crate::transport::routing::DecodedError) -> Notice {
        let error_time = payload
            .error_time
            .and_then(|millis| OffsetDateTime::from_unix_timestamp_nanos(millis as i128 * 1_000_000).ok());
        Notice {
            request_id: (payload.request_id != crate::transport::routing::UNSPECIFIED_REQUEST_ID).then_some(payload.request_id),
            code: payload.error_code,
            message: payload.error_message,
            error_time,
            advanced_order_reject_json: payload.advanced_order_reject_json,
        }
    }
}
