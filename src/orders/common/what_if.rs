//! The answer to a what-if order, for the sync and async `analyze`.

use std::time::{Duration, Instant};

use crate::orders::OrderState;
use crate::Error;

/// Assembles the answer to a what-if order from the open-order frames TWS replies with.
///
/// Live, server 223, outside regular trading hours: when TWS has a precautionary warning for
/// the order (a US stock limit order), it answers with two frames. The first carries only the status, a commission of
/// `0` and `warning_text`; the margins and commission follow in a second frame without the
/// warning. When the account cannot carry the order, the frame with margins has
/// `suggested_size` set and no commission, and a 201 rejection follows it. Gateway 226 during
/// regular trading hours answered every order seen with one frame carrying the margins.
#[derive(Debug, Default)]
pub(crate) struct WhatIfReply {
    /// The last warning-only frame, the answer if nothing follows it.
    warning: Option<OrderState>,
}

impl WhatIfReply {
    /// The answer, once `state` carries it; `None` to keep reading. The answer keeps the
    /// warning of an earlier warning-only frame.
    pub(crate) fn observe(&mut self, mut state: OrderState) -> Option<OrderState> {
        // The live warning-only frame carried no margin fields at all.
        if state.initial_margin_before.is_none() && !state.warning_text.is_empty() {
            self.warning = Some(state);
            return None;
        }
        if state.suggested_size.is_some() {
            return None;
        }
        if state.warning_text.is_empty() {
            if let Some(warning) = self.warning.take() {
                state.warning_text = warning.warning_text;
            }
        }
        Some(state)
    }

    /// The answer when the deadline passes with no frame carrying it: a warning-only frame, if
    /// one came, as `analyze` returned before it waited for the margins; otherwise
    /// [`Error::Timeout`]. An over-margin frame is no answer: its 201 never came.
    pub(crate) fn at_deadline(self) -> Result<OrderState, Error> {
        self.warning.ok_or(Error::Timeout)
    }
}

pub(crate) fn reply_deadline(start: Instant, wait: Duration) -> Option<Instant> {
    start.checked_add(wait)
}

#[cfg(test)]
#[path = "what_if_tests.rs"]
mod tests;
