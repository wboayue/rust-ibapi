//! Deadlines from caller-supplied durations. A duration past the clock's range
//! (such as `Duration::MAX`) has no deadline: [`deadline_after`] returns
//! `None`, which every caller reads as "wait without a bound", as
//! `no_one_shot_timeout` does.

use std::time::Duration;

/// An instant type a deadline can be taken on: the std clock for the blocking
/// client, tokio's for the async one.
pub(crate) trait Clock: Copy {
    fn now() -> Self;
    fn plus(self, duration: Duration) -> Option<Self>;
}

impl Clock for std::time::Instant {
    fn now() -> Self {
        std::time::Instant::now()
    }

    fn plus(self, duration: Duration) -> Option<Self> {
        self.checked_add(duration)
    }
}

#[cfg(feature = "async")]
impl Clock for tokio::time::Instant {
    fn now() -> Self {
        tokio::time::Instant::now()
    }

    fn plus(self, duration: Duration) -> Option<Self> {
        self.checked_add(duration)
    }
}

/// `timeout` from now, or `None` when the clock can't represent it: no deadline.
pub(crate) fn deadline_after<I: Clock>(timeout: Duration) -> Option<I> {
    I::now().plus(timeout)
}

/// The earlier of two optional deadlines; `None` only when both are.
pub(crate) fn earliest<I: Ord>(a: Option<I>, b: Option<I>) -> Option<I> {
    a.into_iter().chain(b).min()
}

#[cfg(test)]
#[path = "deadline_tests.rs"]
mod tests;
