//! Typestate for the anchor of a
//! [`HistoricalTicksBuilder`](super::HistoricalTicksBuilder).
//!
//! A historical ticks request takes exactly one of a start and an end. TWS rejects one with
//! neither (error 10187), and given both it ignores the end and answers from the start (live:
//! 2026-11-29). The builder's third type parameter records which was given: the
//! single-request terminals and [`count`](super::HistoricalTicksBuilder::count) exist only
//! once it is anchored, and the paging entry points only before. So a request with no anchor
//! or with both, or a count on a paged request, fails to compile:
//!
//! | State | Reached by | Methods |
//! |---|---|---|
//! | [`Missing`] | `historical_ticks(..)` | `starting`, `ending`, `between`, `latest`, `trading_hours` |
//! | [`Starting`] | `.starting(t)` | `count`, `trading_hours`, `last`, `mid_point`, `bid_ask` |
//! | [`Ending`] | `.ending(t)` | `count`, `trading_hours`, `last`, `mid_point`, `bid_ask` |
//!
//! The builder starts at [`Missing`], the crate's shared typestate start marker. The other
//! states are nameable, for a function that takes or returns a builder, but only the builder
//! constructs them. A function that accepts an anchored builder is generic over
//! [`TickAnchor`].

use time::OffsetDateTime;

#[cfg(doc)]
use crate::builder::Missing;

/// Anchored at a start: TWS returns ticks from it forward.
#[derive(Debug, Clone, Copy)]
pub struct Starting(pub(super) OffsetDateTime);

/// Anchored at an end: TWS returns ticks before it.
#[derive(Debug, Clone, Copy)]
pub struct Ending(pub(super) OffsetDateTime);

/// An anchored request: [`Starting`] or [`Ending`].
///
/// Sealed; bounds the builder's [`count`](super::HistoricalTicksBuilder::count) and terminals.
pub trait TickAnchor: sealed::Sealed {}

impl TickAnchor for Starting {}
impl TickAnchor for Ending {}

mod sealed {
    use super::*;

    pub trait Sealed {
        /// The request's `(start, end)`: exactly one is set.
        fn bounds(&self) -> (Option<OffsetDateTime>, Option<OffsetDateTime>);
    }

    impl Sealed for Starting {
        fn bounds(&self) -> (Option<OffsetDateTime>, Option<OffsetDateTime>) {
            (Some(self.0), None)
        }
    }

    impl Sealed for Ending {
        fn bounds(&self) -> (Option<OffsetDateTime>, Option<OffsetDateTime>) {
            (None, Some(self.0))
        }
    }
}
