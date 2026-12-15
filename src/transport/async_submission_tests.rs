//! Registration ownership across an async submission's write: what a caller
//! that abandons `send_request` / `send_request_capped` /
//! `send_order_request` mid-write leaves behind.

use super::tests::{bound, drain_cleanup_signals};
use super::*;
use std::sync::Mutex;
use std::task::Poll;
use std::time::Duration;
use time::macros::datetime;

use crate::client::ids::{OrderId, RequestId};
use crate::common::test_utils::helpers::{binary_proto, TEST_REQ_ID_FIRST};
use crate::contracts::Contract;
use crate::market_data::historical::{BarSize, HistoricalData, ToDuration};
use crate::messages::encode_raw_length;
use crate::server_versions;
use crate::testdata::builders::{
    market_data::{historical_data_end_response, historical_data_response},
    ResponseProtoEncoder,
};

#[derive(Clone, Copy, Debug, Default)]
enum WriteMode {
    #[default]
    Succeed,
    /// Writes a prefix of the frame, then waits for the test to release it.
    Pending,
}

/// A stream whose writes can be held pending after a partial frame, the way a
/// socket write blocks on a full send buffer. Reads come from the inner
/// `MemoryStream`.
#[derive(Clone, Debug, Default)]
struct SubmissionStream {
    inner: MemoryStream,
    mode: Arc<Mutex<WriteMode>>,
    attempts: Arc<Mutex<Vec<Vec<u8>>>>,
    write_ready: Arc<tokio::sync::Notify>,
}

#[async_trait]
impl AsyncIo for SubmissionStream {
    async fn read_message(&self) -> Result<Vec<u8>, Error> {
        self.inner.read_message().await
    }

    async fn write_all(&self, bytes: &[u8]) -> Result<(), Error> {
        self.attempts.lock().unwrap().push(bytes.to_vec());
        let mode = *self.mode.lock().unwrap();
        match mode {
            WriteMode::Succeed => self.inner.write_all(bytes).await,
            WriteMode::Pending => {
                self.inner.write_all(&bytes[..2]).await?;
                self.write_ready.notified().await;
                self.inner.write_all(&bytes[2..]).await
            }
        }
    }

    async fn close(&self) {
        self.inner.close().await;
    }
}

#[async_trait]
impl AsyncReconnect for SubmissionStream {
    async fn reconnect(&self) -> Result<(), Error> {
        self.inner.reconnect().await
    }

    async fn sleep(&self, duration: Duration, shutdown: &ShutdownSignal) {
        self.inner.sleep(duration, shutdown).await;
    }
}

impl AsyncStream for SubmissionStream {}

const ID: i32 = 42;

fn packet() -> Vec<u8> {
    b"submission".to_vec()
}

#[derive(Clone, Copy, Debug)]
enum Registration {
    Request,
    BoundedRequest,
    Order,
}

const KINDS: [Registration; 3] = [Registration::Request, Registration::BoundedRequest, Registration::Order];

impl Registration {
    /// The sender registered under `ID`, if any.
    async fn registered(self, bus: &AsyncTcpMessageBus<SubmissionStream>) -> Option<broadcast::Sender<RoutedItem>> {
        match self {
            Self::Request | Self::BoundedRequest => bus.requests.sender(&RequestId::nth(ID)),
            Self::Order => bus.orders.sender(&OrderId::from(ID)),
        }
    }

    async fn submit(self, bus: &AsyncTcpMessageBus<SubmissionStream>) -> Result<AsyncInternalSubscription, Error> {
        match self {
            Self::Request => bus.send_request(RequestId::nth(ID), packet()).await,
            Self::BoundedRequest => bus.send_request_capped(RequestId::nth(ID), packet(), Some(bound(8))).await,
            Self::Order => bus.send_order_request(OrderId::from(ID), packet()).await,
        }
    }
}

fn make_bus(mode: WriteMode) -> (SubmissionStream, Arc<AsyncTcpMessageBus<SubmissionStream>>) {
    let stream = SubmissionStream::default();
    *stream.mode.lock().unwrap() = mode;
    let connection = AsyncConnection::stubbed(stream.clone(), 28);
    (stream, Arc::new(AsyncTcpMessageBus::new(connection)))
}

/// A caller that drops the submission while its write is pending (a timeout,
/// a losing `select!` branch) leaves no registration behind.
#[tokio::test]
async fn dropping_a_pending_write_releases_its_registration() {
    for kind in KINDS {
        let (stream, bus) = make_bus(WriteMode::Pending);
        let mut submitting = Box::pin(kind.submit(&bus));
        assert!(futures::poll!(submitting.as_mut()).is_pending());
        assert!(kind.registered(&bus).await.is_some(), "{kind:?}: registered before the write");
        assert_eq!(
            stream.inner.captured(),
            encode_raw_length(&packet())[..2].to_vec(),
            "{kind:?}: write in progress"
        );

        drop(submitting);
        *stream.mode.lock().unwrap() = WriteMode::Succeed;
        drain_cleanup_signals(&bus).await;

        assert!(
            kind.registered(&bus).await.is_none(),
            "{kind:?}: an abandoned write leaked its registration"
        );
    }
}

/// The abandoned submission's cleanup signal can run after a new submission
/// has registered under the same id; it must leave that registration alone.
#[tokio::test]
async fn abandoned_write_cleanup_preserves_a_newer_registration() {
    for kind in KINDS {
        let (stream, bus) = make_bus(WriteMode::Pending);
        // Stall the cleanup task, so the abandoned submission's signal cannot
        // run until the replacement is live.
        let cleanup_gate = bus.cleanup_gate.lock().await;

        let mut submitting = Box::pin(kind.submit(&bus));
        assert!(futures::poll!(submitting.as_mut()).is_pending());
        drop(submitting);
        *stream.mode.lock().unwrap() = WriteMode::Succeed;
        let mut replacement = kind.submit(&bus).await.unwrap();
        drop(cleanup_gate);
        drain_cleanup_signals(&bus).await;

        let sender = kind
            .registered(&bus)
            .await
            .unwrap_or_else(|| panic!("{kind:?}: the stale cleanup removed the replacement"));
        sender.send(RoutedItem::Error(Error::Cancelled)).unwrap();
        assert!(matches!(replacement.try_next_routed(), Some(RoutedItem::Error(Error::Cancelled))));
    }
}

/// A completed write hands the registration to the returned subscription: it
/// stays while the subscription lives and goes when it is dropped.
#[tokio::test]
async fn a_completed_write_hands_cleanup_to_the_subscription() {
    for kind in KINDS {
        let (stream, bus) = make_bus(WriteMode::Succeed);
        let subscription = kind.submit(&bus).await.unwrap();
        assert_eq!(stream.inner.captured(), encode_raw_length(&packet()), "{kind:?}: whole frame written");

        drain_cleanup_signals(&bus).await;
        assert!(kind.registered(&bus).await.is_some(), "{kind:?}: live registration removed");

        drop(subscription);
        drain_cleanup_signals(&bus).await;
        assert!(kind.registered(&bus).await.is_none(), "{kind:?}: dropped subscription leaked");
    }
}

// Here rather than with the historical tests: it needs this file's gated-writer `SubmissionStream`.
#[tokio::test(start_paused = true)]
async fn historical_fetch_reports_only_a_completed_write_before_the_reply() {
    for fail in [false, true] {
        let (stream, bus) = make_bus(WriteMode::Pending);
        let client = crate::Client::stubbed(bus.clone(), server_versions::PROTOBUF_HISTORICAL_DATA);
        let contract = Contract::stock("AAPL").build();
        let sent = Mutex::new(Vec::new());
        let mut fetch = std::pin::pin!(client
            .historical_data(&contract, BarSize::Sec5)
            .duration(300.seconds())
            .on_sent(|id| sent.lock().unwrap().push(id))
            .fetch());

        assert!(futures::poll!(&mut fetch).is_pending());
        assert!(sent.lock().unwrap().is_empty());
        let attempts = stream.attempts.lock().unwrap().clone();
        assert_eq!(attempts.len(), 1);
        assert_eq!(stream.inner.captured(), attempts[0][..2]);

        if fail {
            stream.inner.close().await;
        }
        stream.write_ready.notify_one();
        if fail {
            assert!(matches!(futures::poll!(&mut fetch), Poll::Ready(Err(Error::Shutdown))));
            assert_eq!(stream.inner.captured(), attempts[0][..2]);
            assert!(sent.lock().unwrap().is_empty());
            continue;
        }

        assert!(futures::poll!(&mut fetch).is_pending());
        assert_eq!(stream.inner.captured(), attempts[0]);
        assert_eq!(*sent.lock().unwrap(), [TEST_REQ_ID_FIRST]);

        for frame in [
            binary_proto(IncomingMessages::HistoricalData as i32, &historical_data_response().to_proto()),
            binary_proto(IncomingMessages::HistoricalDataEnd as i32, &historical_data_end_response().to_proto()),
        ] {
            stream.inner.push_inbound(frame);
            bus.read_and_route_message().await.unwrap();
        }
        let Poll::Ready(result) = futures::poll!(&mut fetch) else {
            panic!("fetch still pending after both reply frames were routed");
        };
        assert_eq!(
            result.unwrap(),
            HistoricalData {
                start: datetime!(2023-03-15 09:30 UTC),
                end: datetime!(2023-03-15 10:30 UTC),
                bars: Vec::new(),
            }
        );
        assert_eq!(*sent.lock().unwrap(), [TEST_REQ_ID_FIRST]);
    }
}
