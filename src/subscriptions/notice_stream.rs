//! Subscription for globally routed IB notices (`request_id == -1`).
//!
//! Per-subscription notices already arrive via [`Subscription::next`] as
//! [`SubscriptionItem::Notice`](super::SubscriptionItem::Notice). This module
//! handles the *unrouted* notices — connectivity codes (1100/1101/1102),
//! farm-status (2104/2105/2106/2107/2108), and any error/warning that lacks a
//! request owner. Each call to `Client::notice_stream` returns a fresh,
//! independent notice stream; late subscribers do not see prior notices.

#[cfg(feature = "sync")]
pub mod sync_impl {
    //! Sync `NoticeStream` backed by a crossbeam channel.

    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use crossbeam::channel::{Receiver, RecvTimeoutError, TryRecvError};

    use crate::messages::Notice;

    /// A handle for receiving globally routed notices on the sync transport.
    ///
    /// Each `NoticeStream` owns one slot in the dispatcher's broadcaster; dropping
    /// the stream releases that slot at the next broadcast (lazy prune).
    #[must_use = "NoticeStream must be polled (.next() / .iter()) to receive notices; dropping it releases the dispatcher slot"]
    pub struct NoticeStream {
        receiver: Receiver<Notice>,
        ended: AtomicBool,
    }

    impl NoticeStream {
        pub(crate) fn new(receiver: Receiver<Notice>) -> Self {
            Self {
                receiver,
                ended: AtomicBool::new(false),
            }
        }

        /// Whether the bus has shut down, which also happens when the automatic
        /// reconnect gives up. Set once a `next`, `try_next` or `next_timeout`
        /// call has found the channel closed; from then on they return `None`.
        /// Distinguishes between the `None` that [`try_next`](Self::try_next) and
        /// [`next_timeout`](Self::next_timeout) return then and the one they
        /// return while nothing is queued.
        pub fn is_terminated(&self) -> bool {
            self.ended.load(Ordering::Relaxed)
        }

        /// Block until the next notice arrives, returning `None` when the bus shuts down.
        pub fn next(&self) -> Option<Notice> {
            let notice = self.receiver.recv().ok();
            if notice.is_none() {
                self.ended.store(true, Ordering::Relaxed);
            }
            notice
        }

        /// Return the next notice if one is queued right now. `None` means
        /// either that nothing is queued or that the bus has shut down;
        /// [`is_terminated`](Self::is_terminated) distinguishes between the
        /// two.
        pub fn try_next(&self) -> Option<Notice> {
            match self.receiver.try_recv() {
                Ok(notice) => Some(notice),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => {
                    self.ended.store(true, Ordering::Relaxed);
                    None
                }
            }
        }

        /// Wait up to `timeout` for the next notice. `None` means either that
        /// `timeout` passed or that the bus has shut down;
        /// [`is_terminated`](Self::is_terminated) distinguishes between the
        /// two.
        pub fn next_timeout(&self, timeout: Duration) -> Option<Notice> {
            match self.receiver.recv_timeout(timeout) {
                Ok(notice) => Some(notice),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => {
                    self.ended.store(true, Ordering::Relaxed);
                    None
                }
            }
        }

        /// Blocking iterator over notices. Ends when the bus shuts down.
        pub fn iter(&self) -> NoticeStreamIter<'_> {
            NoticeStreamIter { stream: self }
        }
    }

    /// Blocking iterator yielded by [`NoticeStream::iter`].
    #[must_use = "iterators are lazy and do nothing unless consumed"]
    pub struct NoticeStreamIter<'a> {
        stream: &'a NoticeStream,
    }

    impl Iterator for NoticeStreamIter<'_> {
        type Item = Notice;

        fn next(&mut self) -> Option<Self::Item> {
            self.stream.next()
        }
    }
}

#[cfg(feature = "async")]
pub mod async_impl {
    //! Async `NoticeStream` backed by a `tokio::sync::broadcast` receiver.

    use futures::stream::{unfold, Stream};
    use tokio::sync::broadcast::{self, error::RecvError};

    use crate::messages::{notice_stream_lag_notice, Notice};

    /// A handle for receiving globally routed notices on the async transport.
    ///
    /// If the channel lags (broadcaster wraps around because a subscriber didn't
    /// keep up), a [`NOTICE_STREAM_LAG_CODE`](crate::NOTICE_STREAM_LAG_CODE)
    /// notice naming the dropped count is delivered in place of the missed
    /// notices — the same treatment data subscriptions get from
    /// [`Gap::Lagged`](crate::subscriptions::Gap::Lagged) — so a stateful consumer can resynchronize
    /// instead of resuming on silently-stale conclusions. The fan-out keeps
    /// the default capacity regardless of `ClientBuilder::channel_capacity`.
    #[must_use = "NoticeStream must be polled (.next().await / .stream()) to receive notices; dropping it releases the dispatcher slot"]
    pub struct NoticeStream {
        receiver: broadcast::Receiver<Notice>,
    }

    impl NoticeStream {
        pub(crate) fn new(receiver: broadcast::Receiver<Notice>) -> Self {
            Self { receiver }
        }

        /// Wait for the next notice. Returns `None` when the bus shuts down.
        pub async fn next(&mut self) -> Option<Notice> {
            match self.receiver.recv().await {
                Ok(notice) => Some(notice),
                Err(RecvError::Closed) => None,
                Err(RecvError::Lagged(skipped)) => Some(notice_stream_lag_notice(skipped)),
            }
        }

        /// `Stream` adapter for combinator-style consumption (`.take`, `.filter`, ...).
        pub fn stream(&mut self) -> impl Stream<Item = Notice> + Unpin + '_ {
            Box::pin(unfold(self, |s| async move { s.next().await.map(|n| (n, s)) }))
        }
    }
}

#[cfg(test)]
#[path = "notice_stream_tests.rs"]
mod tests;
