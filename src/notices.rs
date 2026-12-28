//! TWS notices: errors, warnings and status messages TWS sends outside a
//! request's data.
//!
//! - [`Notice`] is one notice frame. [`Notice::category`] classifies it as a
//!   [`NoticeCategory`]; [`Notice::connectivity_status`], [`Notice::data_farm`],
//!   [`Notice::cancel_reply`], [`Notice::pending_order_ids`] and
//!   [`Notice::message_rate_breach_count`] read the typed facts some codes carry.
//! - A notice tied to a request arrives on that request's subscription as
//!   [`SubscriptionItem::Notice`](crate::subscriptions::SubscriptionItem::Notice),
//!   or as [`Error::Notice`](crate::Error::Notice) from a one-shot call.
//! - Notices with no request owner (connectivity, data-farm status) arrive on
//!   a [`NoticeStream`] from `Client::notice_stream`, as [`NoticeEvent`]s
//!   alongside client-side events ([`DroppedFrame`], a
//!   [`Gap`](crate::subscriptions::Gap)).
//! - [`LinkState`] is what the global notices and the transport have reported
//!   about TWS's link to IB and the data farms, from `Client::link_state`.
//! - [`RestoredOutages`] counts completed link outages on the current API
//!   socket, from `Client::restored_outages`.
//! - The code constants and ranges below are the codes the classification
//!   reads.
//!
//! This module is a facade: it re-exports types implemented in
//! `messages::notice` (`src/messages/notice.rs`: [`Notice`], classification,
//! codes), `subscriptions::notice_stream`
//! (`src/subscriptions/notice_stream.rs`: [`NoticeStream`], [`NoticeEvent`],
//! [`DroppedFrame`]) and `transport::link_state`
//! (`src/transport/link_state.rs`: [`LinkState`], [`TwsLink`], [`RestoredOutages`]).
//! Edit them there.
//!
//! `NoticeStream` is the async stream when the `async` feature is on (the
//! default), the blocking one otherwise. The blocking stream is also at
//! `client::blocking::NoticeStream`.
//!
//! # Examples
//!
//! ```
//! use ibapi::notices::{Notice, NoticeCategory};
//!
//! let notice = Notice {
//!     request_id: None,
//!     code: 1100,
//!     message: "Connectivity between IB and Trader Workstation has been lost.".into(),
//!     error_time: None,
//!     advanced_order_reject_json: None,
//! };
//! assert_eq!(notice.category(), NoticeCategory::SystemMessage);
//! ```

pub use crate::messages::{
    CancelReply, ConnectivityStatus, DataFarm, DataFarmKind, Notice, NoticeCategory, DATA_ADVISORY_CODES, LIVE_UPDATES_DISCONNECTED_CODE,
    MESSAGE_RATE_EXCEEDED_CODE, ORDER_CANCELLED_CODE, ORDER_CHANGE_REJECTION_CODES, ORDER_CREATION_PENDING_CODE, ORDER_MESSAGE_CODE,
    ORDER_REJECTION_CODES, ORDER_REJECTION_CODE_RANGE, POSITIONS_UNAVAILABLE_CODE, REQUEST_ERROR_CODES, SYSTEM_MESSAGE_CODES, WARNING_CODE_RANGE,
};
pub use crate::subscriptions::notice_stream::{DroppedFrame, NoticeEvent};
pub use crate::transport::link_state::{LinkState, RestoredOutages, TwsLink};

#[cfg(feature = "async")]
pub use crate::subscriptions::notice_stream::async_impl::NoticeStream;
#[cfg(all(feature = "sync", not(feature = "async")))]
pub use crate::subscriptions::notice_stream::sync_impl::NoticeStream;
#[cfg(feature = "sync")]
pub use crate::subscriptions::notice_stream::sync_impl::NoticeStreamIter;
