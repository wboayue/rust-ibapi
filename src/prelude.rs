//! A prelude module for convenient importing of commonly used types and traits.
//!
//! This module re-exports the most frequently used types from the ibapi crate
//! to simplify imports in user code. Instead of importing each type individually:
//!
//! ```rust
//! # #![allow(unused_imports)]
//! use ibapi::client::Client;
//! use ibapi::contracts::Contract;
//! use ibapi::orders::{Action, PlaceOrder};
//! use ibapi::market_data::historical::{BarSize, WhatToShow, ToDuration};
//! ```
//!
//! You can simply use:
//!
//! ```rust
//! # #![allow(unused_imports)]
//! use ibapi::prelude::*;
//! ```
//!
//! ## Type naming: `BarSize` and `WhatToShow`
//!
//! Both `market_data::historical` and `market_data::realtime` define their own
//! `WhatToShow` enum (different variant sets — realtime's is a subset of
//! historical's). Only `market_data::historical` has a `BarSize`; real-time
//! bars are always 5 seconds. Two canonical spellings depending on import
//! style:
//!
//! - **Prelude (flat) imports** — use the disambiguated names
//!   `HistoricalBarSize` / `HistoricalWhatToShow` / `RealtimeWhatToShow`.
//!   These are the canonical names for `use ibapi::prelude::*;` callers.
//! - **Module-qualified imports** — use the short names directly:
//!   `use ibapi::market_data::historical::{BarSize, WhatToShow};` or
//!   `use ibapi::market_data::realtime::WhatToShow;`. The module path
//!   provides the namespace; the short name is idiomatic Rust.
//!
//! Both spellings refer to the same type — the prelude entries are `pub use`
//! re-exports with `as` aliasing, not separate types.

// Core client
pub use crate::notices::{
    CancelReply, ConnectivityStatus, DataFarm, DataFarmKind, DroppedFrame, LinkState, Notice, NoticeCategory, NoticeEvent, NoticeStream, TwsLink,
};
pub use crate::Client;
pub use crate::ClientBuilder;
pub use crate::Error;

// Contract types
pub use crate::contracts::{
    BondIdentifier, ButterflyLegs, CollarLegs, ContractMonth, Currency, Cusip, Exchange, ExpirationDate, Expiry, IronCondorLegs, Isin, LegAction,
    OptionRight, Strike, Symbol, TradingSession,
};
pub use crate::contracts::{Contract, ContractDetailsBuilder, OptionChainBuilder, SecurityType};

// Market data types - historical
pub use crate::market_data::historical::{
    BarSize as HistoricalBarSize, HistoricalDataBuilder, HistoricalScheduleBuilder, HistoricalTicksBuilder, ToDuration,
    WhatToShow as HistoricalWhatToShow,
};

// Market data types - realtime
pub use crate::market_data::realtime::{
    GenericTick, MarketDataBuilder, MarketDepthBuilder, Quote, RealtimeBarsBuilder, TickByTickBuilder, TickTypes, WhatToShow as RealtimeWhatToShow,
};
pub use crate::market_data::{IgnoreSize, MarketDataType, SmartDepth, TradingHours};

// Order types
pub use crate::orders::{
    order_builder, Action, ApiOnly, AutoBind, CompletedOrder, ExecutionFilter, ExecutionFilterSide, ExecutionSide, OrderCancel, OrderLookup,
    OrderOutcome, OrderUpdate, Orders, PlaceOrder,
};

// Account types
pub use crate::accounts::{
    AccountGroup, AccountId, AccountSummaryResult, AccountSummaryTags, AccountUpdate, AccountUpdateMulti, FamilyCode, LedgerOnly, ModelCode, PnL,
    PnLSingle, PositionUpdate, PositionUpdateMulti,
};
pub use crate::contracts::ContractId;
pub use crate::orders::OrderId;

// Subscription types (canonical home: crate::subscriptions)
#[cfg(feature = "sync")]
pub use crate::subscriptions::SubscriptionItemIterExt;
#[cfg(feature = "async")]
pub use crate::subscriptions::SubscriptionItemStreamExt;
pub use crate::subscriptions::{CollectError, Drained, Gap, Subscription, SubscriptionItem};

// Async-specific imports
#[cfg(feature = "async")]
pub use futures::StreamExt;

#[cfg(test)]
#[path = "prelude_tests.rs"]
mod tests;
