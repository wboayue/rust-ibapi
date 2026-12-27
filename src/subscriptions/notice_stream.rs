//! Subscription for globally routed IB notices (`request_id == -1`).
//!
//! Per-subscription notices already arrive via [`Subscription::next`] as
//! [`SubscriptionItem::Notice`](super::SubscriptionItem::Notice). This module
//! handles the *unrouted* notices — connectivity codes (1100/1101/1102),
//! farm-status (2104/2105/2106/2107/2108), and any error/warning that lacks a
//! request owner. Code 100 (message rate exceeded) arrives here whatever id
//! its frame carries, since live that id was a message type. Each call to
//! `Client::notice_stream` returns a fresh, independent notice stream; late
//! subscribers do not see prior notices.
//!
//! The stream yields [`NoticeEvent`]: a TWS [`Notice`], or an event the client
//! itself observed — a [`Gap`] in the stream, or a [`DroppedFrame`].

use std::fmt::{self, Display};

use super::Gap;
use crate::messages::{IncomingMessages, Notice, ResponseMessage};
use crate::transport::common::NoticeSink;

/// One item from a [`NoticeStream`](crate::notices::NoticeStream).
///
/// TWS's own unrouted notices arrive as [`Notice`](Self::Notice). The other
/// variants are client-side events, which earlier releases sent as notices
/// with negative codes.
///
/// Exhaustive on purpose, like [`Gap`] and [`DroppedFrame`]: a new kind of
/// client event should break a `match` at compile time rather than fall into
/// a wildcard. [`Gap`] is shared with
/// [`SubscriptionItem::Gap`](super::SubscriptionItem::Gap), so a variant added
/// there for subscriptions reaches these matches too. Not `Serialize`;
/// serialize the inner [`Notice`] instead.
///
/// # Examples
///
/// ```
/// use ibapi::subscriptions::Gap;
/// use ibapi::notices::NoticeEvent;
///
/// // Called for each event from `client.notice_stream()`.
/// fn handle(event: NoticeEvent) {
///     match event {
///         NoticeEvent::Notice(notice) => println!("{notice}"),
///         NoticeEvent::Gap(Gap::Lagged { skipped }) => println!("missed {skipped} notices; re-derive connection state"),
///         NoticeEvent::Gap(Gap::Reconnected) => println!("new session; resubscribe"),
///         // `Gap` is non-exhaustive. `LiveUpdatesLost` comes only from `Client::resubscribing`.
///         NoticeEvent::Gap(_) => println!("gap; re-derive connection state"),
///         NoticeEvent::DroppedFrame(frame) => eprintln!("{frame}"),
///     }
/// }
/// # handle(Gap::Reconnected.into());
/// ```
#[derive(Debug, Clone, PartialEq)]
pub enum NoticeEvent {
    /// An unrouted notice from TWS: connectivity (1100/1101/1102), farm
    /// status, or an error or warning with no request owner.
    Notice(Notice),
    /// The stream is discontinuous.
    ///
    /// - [`Gap::Lagged`]: the consumer fell behind the async notice fan-out
    ///   and `skipped` notices were evicted. Any conclusion drawn from earlier
    ///   notices may rest on one that was dropped: losing a 1101 voids every
    ///   market-data request server-side, and losing a 1101/1102 after a
    ///   recorded 1100 leaves the link looking down forever. Re-derive
    ///   connection state rather than resume. The sync fan-out is unbounded
    ///   and never lags; it logs a warning at every 10,000 unread notices.
    /// - [`Gap::Reconnected`]: the transport reconnected its socket. The new
    ///   session's server-side state starts empty, so every request
    ///   subscription from the previous session is gone, and a recorded 1100
    ///   describes the old session only: TWS does not replay 1101/1102 to a
    ///   client that connects later. Resubscribe and reset connection state to
    ///   the fresh-connection baseline. Sent once the new session is live and
    ///   after the subscription channels are reset, so a handler may
    ///   resubscribe right away. The market data type set with
    ///   `switch_market_data_type` is re-sent before this event.
    Gap(Gap),
    /// A frame from TWS that the client read but could not deliver.
    DroppedFrame(DroppedFrame),
}

/// A frame the client read from TWS but could not deliver, carried by
/// [`NoticeEvent::DroppedFrame`]. Each is also logged at `warn!`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DroppedFrame {
    /// The frame's message id maps to no [`IncomingMessages`] kind, so nothing
    /// can route it. `message_id` is `None` when the frame carried no
    /// parsable id.
    ///
    /// This is how a framing desynchronization shows: the length prefix is
    /// positional, so once a read starts at the wrong offset every later
    /// message id is garbage, usually unrecognized (this event) but sometimes
    /// colliding with a real kind and decoding into plausible wrong values.
    /// A burst of *scattered* ids on a healthy connection means the framing
    /// slipped; one id that repeats is more likely a message type IBKR added.
    ///
    /// Raised both in steady-state routing and during the handshake, the
    /// window a reconnect runs through.
    UnknownType {
        /// The frame's 4-byte message id.
        message_id: Option<i32>,
    },
    /// An unsolicited handshake frame of a recognized kind that has no typed
    /// `StartupMessage` variant.
    UnexpectedInHandshake {
        /// The frame's message kind.
        kind: IncomingMessages,
    },
    /// A typed handshake decoder failed (`OpenOrder`, `OrderStatus`, the
    /// account-update kinds, `ExecutionData`, `CommissionsAndFeesReport`,
    /// `CompletedOrder`). Separate from
    /// [`UnexpectedInHandshake`](Self::UnexpectedInHandshake) so TWS schema
    /// drift can be told apart from a decoder bug.
    DecodeFailed {
        /// The frame's message kind.
        kind: IncomingMessages,
        /// The decoder's error message.
        error: String,
    },
}

impl DroppedFrame {
    /// The [`UnknownType`](Self::UnknownType) frame for `message`.
    pub(crate) fn unknown_type(message: &ResponseMessage) -> Self {
        Self::UnknownType {
            message_id: message.message_id(),
        }
    }

    /// Log this frame at `warn!` and deliver it to `sink`. The single place a
    /// dropped frame is reported, so none reaches the stream unlogged.
    pub(crate) fn report(self, sink: &dyn NoticeSink) {
        log::warn!("{self}");
        sink.deliver(self.into());
    }
}

#[cfg(test)]
impl NoticeEvent {
    /// The notice this event carries; panics on any other event.
    pub(crate) fn expect_notice(self) -> Notice {
        match self {
            Self::Notice(notice) => notice,
            other => panic!("expected a notice, got {other}"),
        }
    }
}

impl Display for DroppedFrame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownType { message_id: Some(id) } => {
                write!(
                    f,
                    "dropped a frame with message id {id}, which maps to no known type; the stream may be desynchronized"
                )
            }
            Self::UnknownType { message_id: None } => {
                write!(f, "dropped a frame with no message id; the stream may be desynchronized")
            }
            Self::UnexpectedInHandshake { kind } => write!(f, "dropped an unsolicited handshake frame with no typed variant: {kind:?}"),
            Self::DecodeFailed { kind, error } => write!(f, "dropped a handshake frame: decoder failed for {kind:?}: {error}"),
        }
    }
}

impl Display for NoticeEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Notice(notice) => notice.fmt(f),
            // The evicted items here are notices, not the frames `Gap`'s own
            // text names.
            Self::Gap(Gap::Lagged { skipped }) => write!(f, "notice stream fell behind; {skipped} notices dropped"),
            Self::Gap(gap) => gap.fmt(f),
            Self::DroppedFrame(frame) => frame.fmt(f),
        }
    }
}

impl From<Notice> for NoticeEvent {
    fn from(notice: Notice) -> Self {
        Self::Notice(notice)
    }
}

impl From<Gap> for NoticeEvent {
    fn from(gap: Gap) -> Self {
        Self::Gap(gap)
    }
}

impl From<DroppedFrame> for NoticeEvent {
    fn from(frame: DroppedFrame) -> Self {
        Self::DroppedFrame(frame)
    }
}

#[cfg(feature = "sync")]
pub mod sync_impl {
    //! Sync `NoticeStream` backed by a crossbeam channel.

    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use crossbeam::channel::{Receiver, RecvTimeoutError, TryRecvError};

    use super::NoticeEvent;

    /// A handle for receiving globally routed notices on the sync transport.
    ///
    /// Each `NoticeStream` owns one slot in the dispatcher's broadcaster; dropping
    /// the stream releases that slot at the next broadcast (lazy prune).
    #[must_use = "NoticeStream must be polled (.next() / .iter()) to receive notices; dropping it releases the dispatcher slot"]
    pub struct NoticeStream {
        receiver: Receiver<NoticeEvent>,
        ended: AtomicBool,
    }

    impl NoticeStream {
        pub(crate) fn new(receiver: Receiver<NoticeEvent>) -> Self {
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

        /// Block until the next event arrives, returning `None` when the bus shuts down.
        ///
        /// # Examples
        ///
        /// ```no_run
        /// use ibapi::client::blocking::Client;
        /// use ibapi::notices::NoticeEvent;
        ///
        /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
        /// let stream = client.notice_stream();
        /// while let Some(event) = stream.next() {
        ///     match event {
        ///         NoticeEvent::Notice(notice) => println!("notice: {notice}"),
        ///         NoticeEvent::Gap(gap) => println!("gap: {gap}"),
        ///         NoticeEvent::DroppedFrame(frame) => eprintln!("dropped: {frame}"),
        ///     }
        /// }
        /// println!("connection shut down");
        /// ```
        pub fn next(&self) -> Option<NoticeEvent> {
            let notice = self.receiver.recv().ok();
            if notice.is_none() {
                self.ended.store(true, Ordering::Relaxed);
            }
            notice
        }

        /// Return the next event if one is queued right now. `None` means
        /// either that nothing is queued or that the bus has shut down;
        /// [`is_terminated`](Self::is_terminated) distinguishes between the
        /// two.
        ///
        /// # Examples
        ///
        /// ```no_run
        /// use ibapi::client::blocking::Client;
        /// use ibapi::notices::NoticeEvent;
        ///
        /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
        /// let stream = client.notice_stream();
        /// loop {
        ///     match stream.try_next() {
        ///         Some(NoticeEvent::Notice(notice)) => println!("notice: {notice}"),
        ///         Some(NoticeEvent::Gap(gap)) => println!("gap: {gap}"),
        ///         Some(NoticeEvent::DroppedFrame(frame)) => eprintln!("dropped: {frame}"),
        ///         None if stream.is_terminated() => break,
        ///         None => std::thread::sleep(std::time::Duration::from_millis(100)), // other work
        ///     }
        /// }
        /// ```
        pub fn try_next(&self) -> Option<NoticeEvent> {
            match self.receiver.try_recv() {
                Ok(notice) => Some(notice),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => {
                    self.ended.store(true, Ordering::Relaxed);
                    None
                }
            }
        }

        /// Wait up to `timeout` for the next event. `None` means either that
        /// `timeout` passed or that the bus has shut down;
        /// [`is_terminated`](Self::is_terminated) distinguishes between the
        /// two.
        ///
        /// # Examples
        ///
        /// ```no_run
        /// use ibapi::client::blocking::Client;
        /// use ibapi::notices::NoticeEvent;
        /// use std::time::Duration;
        ///
        /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
        /// let stream = client.notice_stream();
        /// loop {
        ///     match stream.next_timeout(Duration::from_secs(5)) {
        ///         Some(NoticeEvent::Notice(notice)) => println!("notice: {notice}"),
        ///         Some(NoticeEvent::Gap(gap)) => println!("gap: {gap}"),
        ///         Some(NoticeEvent::DroppedFrame(frame)) => eprintln!("dropped: {frame}"),
        ///         None if stream.is_terminated() => break,
        ///         None => println!("quiet for 5s"),
        ///     }
        /// }
        /// ```
        pub fn next_timeout(&self, timeout: Duration) -> Option<NoticeEvent> {
            match self.receiver.recv_timeout(timeout) {
                Ok(notice) => Some(notice),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => {
                    self.ended.store(true, Ordering::Relaxed);
                    None
                }
            }
        }

        /// Blocking iterator over events. Ends when the bus shuts down.
        ///
        /// # Examples
        ///
        /// ```no_run
        /// use ibapi::client::blocking::Client;
        /// use ibapi::notices::NoticeEvent;
        ///
        /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
        /// let stream = client.notice_stream();
        /// for event in stream.iter() {
        ///     match event {
        ///         NoticeEvent::Notice(notice) => println!("notice: {notice}"),
        ///         NoticeEvent::Gap(gap) => println!("gap: {gap}"),
        ///         NoticeEvent::DroppedFrame(frame) => eprintln!("dropped: {frame}"),
        ///     }
        /// }
        /// ```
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
        type Item = NoticeEvent;

        fn next(&mut self) -> Option<Self::Item> {
            self.stream.next()
        }
    }
}

#[cfg(feature = "async")]
pub mod async_impl {
    //! Async `NoticeStream` backed by a `tokio::sync::broadcast` receiver.

    use std::pin::Pin;
    use std::task::{Context, Poll};

    use futures::stream::{FusedStream, Stream};
    use futures::FutureExt;
    use tokio::sync::broadcast;
    use tokio_stream::wrappers::errors::BroadcastStreamRecvError;
    use tokio_stream::wrappers::BroadcastStream;

    use super::NoticeEvent;
    use crate::subscriptions::Gap;

    /// A handle for receiving globally routed notices on the async transport.
    ///
    /// Implements [`Stream`], so the `StreamExt` combinators (`.take`,
    /// `.filter`, ...) apply directly, and [`FusedStream`], so it works in
    /// `futures::select!` without `.fuse()`.
    ///
    /// If the consumer falls behind the fan-out, the evicted notices are
    /// replaced by one [`Gap::Lagged`] naming the dropped count, so a stateful
    /// consumer can resynchronize instead of resuming on stale conclusions.
    /// The fan-out keeps the default capacity regardless of
    /// `ClientBuilder::channel_capacity`.
    #[must_use = "NoticeStream must be polled (.next().await / .stream()) to receive notices; dropping it releases the dispatcher slot"]
    pub struct NoticeStream {
        events: BroadcastStream<NoticeEvent>,
        ended: bool,
    }

    impl NoticeStream {
        pub(crate) fn new(receiver: broadcast::Receiver<NoticeEvent>) -> Self {
            Self {
                events: BroadcastStream::new(receiver),
                ended: false,
            }
        }

        /// Whether the bus has shut down, which also happens when the automatic
        /// reconnect gives up. Set once a read has found the channel closed;
        /// from then on reads return `None`. Distinguishes between the `None`
        /// that [`try_next`](Self::try_next) returns then and the one it
        /// returns while nothing is queued.
        ///
        /// # Examples
        ///
        /// ```no_run
        /// use ibapi::Client;
        ///
        /// #[tokio::main]
        /// async fn main() {
        ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
        ///     let mut notices = client.notice_stream();
        ///
        ///     while let Some(event) = notices.try_next() {
        ///         println!("{event}");
        ///     }
        ///     if notices.is_terminated() {
        ///         println!("client shut down");
        ///     }
        /// }
        /// ```
        pub fn is_terminated(&self) -> bool {
            self.ended
        }

        /// Wait for the next event. Returns `None` when the bus shuts down.
        ///
        /// # Examples
        ///
        /// ```no_run
        /// use ibapi::Client;
        /// use ibapi::notices::NoticeEvent;
        ///
        /// #[tokio::main]
        /// async fn main() {
        ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
        ///     let mut stream = client.notice_stream();
        ///     while let Some(event) = stream.next().await {
        ///         match event {
        ///             NoticeEvent::Notice(notice) => println!("notice: {notice}"),
        ///             NoticeEvent::Gap(gap) => println!("gap: {gap}"),
        ///             NoticeEvent::DroppedFrame(frame) => eprintln!("dropped: {frame}"),
        ///         }
        ///     }
        ///     println!("connection shut down");
        /// }
        /// ```
        pub async fn next(&mut self) -> Option<NoticeEvent> {
            futures::StreamExt::next(self).await
        }

        /// Return the next event if one is queued right now. `None` means
        /// either that nothing is queued or that the bus has shut down;
        /// [`is_terminated`](Self::is_terminated) distinguishes between the
        /// two.
        ///
        /// # Examples
        ///
        /// ```no_run
        /// use ibapi::Client;
        ///
        /// #[tokio::main]
        /// async fn main() {
        ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
        ///     let mut notices = client.notice_stream();
        ///
        ///     // Drain what has arrived, without waiting for more.
        ///     while let Some(event) = notices.try_next() {
        ///         println!("{event}");
        ///     }
        /// }
        /// ```
        pub fn try_next(&mut self) -> Option<NoticeEvent> {
            // One poll with a no-op waker. No wakeup is lost: a `Pending` poll leaves
            // the receive future parked inside `BroadcastStream`, and the next real
            // poll re-registers that future with its own waker before waiting.
            self.next().now_or_never().flatten()
        }

        /// `Stream` adapter for combinator-style consumption (`.take`, `.filter`, ...).
        /// Equivalent to `&mut notices`, since `NoticeStream` is itself a [`Stream`];
        /// kept for compatibility.
        ///
        /// # Examples
        ///
        /// ```no_run
        /// use futures::StreamExt;
        /// use ibapi::Client;
        /// use ibapi::notices::NoticeEvent;
        ///
        /// #[tokio::main]
        /// async fn main() {
        ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
        ///     let mut notices = client.notice_stream();
        ///     // The first five TWS notices, skipping gaps and dropped frames.
        ///     let mut first = notices
        ///         .stream()
        ///         .filter_map(|event| {
        ///             std::future::ready(match event {
        ///                 NoticeEvent::Notice(notice) => Some(notice),
        ///                 NoticeEvent::Gap(_) | NoticeEvent::DroppedFrame(_) => None,
        ///             })
        ///         })
        ///         .take(5);
        ///     while let Some(notice) = first.next().await {
        ///         println!("{notice}");
        ///     }
        /// }
        /// ```
        pub fn stream(&mut self) -> impl Stream<Item = NoticeEvent> + Unpin + '_ {
            self
        }
    }

    impl FusedStream for NoticeStream {
        fn is_terminated(&self) -> bool {
            NoticeStream::is_terminated(self)
        }
    }

    impl Stream for NoticeStream {
        type Item = NoticeEvent;

        fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<NoticeEvent>> {
            let this = self.get_mut();
            if this.ended {
                return Poll::Ready(None);
            }
            match Pin::new(&mut this.events).poll_next(cx) {
                Poll::Ready(Some(Ok(event))) => Poll::Ready(Some(event)),
                Poll::Ready(Some(Err(BroadcastStreamRecvError::Lagged(skipped)))) => {
                    log::warn!("notice stream fell behind; {skipped} notices dropped (consumer lagged the notice fan-out)");
                    Poll::Ready(Some(NoticeEvent::Gap(Gap::Lagged { skipped })))
                }
                Poll::Ready(None) => {
                    this.ended = true;
                    Poll::Ready(None)
                }
                Poll::Pending => Poll::Pending,
            }
        }
    }
}

#[cfg(test)]
#[path = "notice_stream_tests.rs"]
mod tests;
