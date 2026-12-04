use super::*;
use crate::client::ids::RequestId;
use crate::subscriptions::DecoderContext;
use crate::transport::common::Lease;
use crate::transport::BufferBound;

fn items(receiver: &mut broadcast::Receiver<RoutedItem>) -> Vec<RoutedItem> {
    std::iter::from_fn(|| receiver.try_recv().ok()).collect()
}

fn is_reset(item: &RoutedItem) -> bool {
    matches!(item, RoutedItem::Error(Error::ConnectionReset))
}

/// A closed bounded route's stream already ended; failing it again would put
/// a second terminal item behind the first.
#[test]
fn fail_all_skips_a_closed_bounded_route() {
    let routes = SenderHash::new();
    let (sender, mut receiver) = broadcast::channel(4);
    let bound = BufferBound {
        limit: 1,
        end: &[IncomingMessages::ContractDataEnd],
        continues: |_, _| false,
        context: DecoderContext::default(),
    };
    let lease = Lease::new();
    let route = Route::bounded(sender, lease.downgrade(), bound, Arc::new(AtomicUsize::new(0)));
    routes.insert(RequestId::nth(1), route);
    // An error is terminal: it closes the route.
    routes.deliver(&RequestId::nth(1), RoutedItem::Error(Error::Cancelled)).unwrap();

    routes.fail_all(|| Error::ConnectionReset.into());

    assert!(!items(&mut receiver).iter().any(is_reset), "closed route was failed again");
}

async fn subscribe(channels: &SharedChannels, request: OutgoingMessages) -> broadcast::Receiver<RoutedItem> {
    channels
        .subscribe(request, None, &AtomicBool::new(false), &LinkWatch::default(), || async { Ok(()) })
        .await
        .unwrap()
        .receiver
}

#[tokio::test]
async fn fail_one_shot_channels_spares_streaming_channels() {
    let channels = SharedChannels::new(|_| 8);
    let mut current_time = subscribe(&channels, OutgoingMessages::RequestCurrentTime).await;
    let mut positions = subscribe(&channels, OutgoingMessages::RequestPositions).await;

    channels.fail_one_shot_channels(|| Error::ConnectionReset.into());

    assert_eq!(items(&mut current_time).len(), 1);
    assert!(items(&mut positions).is_empty(), "streaming channel failed");
}

/// A subscription made while a reset runs is refused with `Error::Reconnecting` before its
/// request is written, and nothing is counted for it.
#[tokio::test]
async fn subscribe_during_a_reset_is_refused_unsent() {
    let channels = SharedChannels::new(|_| 8);
    channels.retire_session();
    let written = AtomicBool::new(false);
    let refused = channels
        .subscribe(
            OutgoingMessages::RequestPositions,
            None,
            &AtomicBool::new(false),
            &LinkWatch::default(),
            || {
                written.store(true, Ordering::Relaxed);
                async { Ok(()) }
            },
        )
        .await;

    assert!(matches!(refused, Err(Error::Reconnecting)));
    assert!(!written.load(Ordering::Relaxed), "the request was written");
    assert_eq!(channels.unanswered(IncomingMessages::PositionEnd), 0);
}

#[tokio::test]
async fn subscribe_counts_only_a_written_request() {
    let channels = SharedChannels::new(|_| 8);
    let failed = channels
        .subscribe(
            OutgoingMessages::RequestPositions,
            None,
            &AtomicBool::new(false),
            &LinkWatch::default(),
            || async { Err(Error::ConnectionReset) },
        )
        .await;
    assert!(matches!(failed, Err(Error::ConnectionReset)));
    assert_eq!(channels.live(OutgoingMessages::RequestPositions).await, 0);

    subscribe(&channels, OutgoingMessages::RequestPositions).await;
    assert_eq!(channels.live(OutgoingMessages::RequestPositions).await, 1);
}

#[tokio::test]
async fn close_fails_then_ends_every_channel() {
    let channels = SharedChannels::new(|_| 8);
    let mut positions = subscribe(&channels, OutgoingMessages::RequestPositions).await;

    channels.close(|| Error::Shutdown.into());

    assert!(matches!(positions.try_recv(), Ok(RoutedItem::Error(Error::Shutdown))));
    assert!(matches!(positions.try_recv(), Err(broadcast::error::TryRecvError::Closed)));
    let refused = channels
        .subscribe(
            OutgoingMessages::RequestPositions,
            None,
            &AtomicBool::new(false),
            &LinkWatch::default(),
            || async { Ok(()) },
        )
        .await;
    assert!(matches!(refused, Err(Error::InvalidArgument(_))));
}

/// Each shared channel takes its request type's capacity, allocated on the
/// first subscription; sends before then are no-ops.
#[tokio::test]
async fn shared_channels_take_per_type_capacity_lazily() {
    let channels = SharedChannels::new(|request| if request == OutgoingMessages::RequestCompletedOrders { 4 } else { 1 });
    channels.notify_all(|| Error::Cancelled.into());

    let mut completed = subscribe(&channels, OutgoingMessages::RequestCompletedOrders).await;
    let mut positions = subscribe(&channels, OutgoingMessages::RequestPositions).await;
    for _ in 0..2 {
        channels.notify_all(|| Error::Cancelled.into());
    }

    assert_eq!(items(&mut completed).len(), 2, "capacity-4 channel lost an item");
    assert!(matches!(positions.try_recv(), Err(broadcast::error::TryRecvError::Lagged(1))));
}

/// A caller's future dropped while its request write is pending (a `timeout`
/// around `open_orders()` with the writer busy) withdraws the count, so later
/// requests do not pass over a reply that will never come.
#[tokio::test]
async fn subscribe_dropped_during_its_write_withdraws_the_count() {
    let channels = SharedChannels::new(|_| 16);

    let started = AtomicBool::new(false);
    let link = LinkWatch::default();
    let pending = channels.subscribe(OutgoingMessages::RequestOpenOrders, None, &started, &link, || {
        std::future::pending::<Result<(), Error>>()
    });
    let timed_out = tokio::time::timeout(std::time::Duration::from_millis(10), pending).await.is_err();

    assert!(timed_out, "the write never completes");
    assert_eq!(channels.unanswered(IncomingMessages::OpenOrderEnd), 0);
}
