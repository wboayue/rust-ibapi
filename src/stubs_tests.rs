use super::*;

use crate::common::test_utils::helpers::text_response;
use crate::messages::ResponseMessage;

fn sample_response_messages() -> Vec<ResponseMessage> {
    vec![text_response("1|9001|"), text_response("2|9002|")]
}

#[test]
fn default_creates_empty_stub() {
    let stub = MessageBusStub::default();
    assert!(stub.request_messages().is_empty());
    assert!(stub.ordered_responses.is_empty());
}

#[test]
fn with_ordered_responses_stores_messages() {
    let messages = sample_response_messages();
    let stub = MessageBusStub::with_ordered_responses(messages.clone());
    assert_eq!(stub.ordered_responses.len(), messages.len());
}

#[test]
fn with_connection_resets_replaces_the_leading_responses() {
    let stub = MessageBusStub::with_ordered_responses(sample_response_messages()).with_connection_resets(2);

    // A reset carries no responses at all — the socket dropped before any arrived.
    for attempt in 0..2 {
        let items = stub.routed_items_for_request();
        assert!(
            matches!(items.as_slice(), [RoutedItem::Error(Error::ConnectionReset)]),
            "attempt {attempt} should be a bare reset, got {items:?}"
        );
    }

    // Exhausted: the configured responses are served from here on.
    assert_eq!(stub.routed_items_for_request().len(), 2);
    assert_eq!(stub.routed_items_for_request().len(), 2);
}

#[test]
fn without_connection_resets_every_request_gets_the_responses() {
    let stub = MessageBusStub::with_ordered_responses(sample_response_messages());
    assert_eq!(stub.routed_items_for_request().len(), 2);
    assert_eq!(stub.routed_items_for_request().len(), 2);
}

#[test]
fn with_responses_per_request_answers_each_request_in_turn() {
    let stub = MessageBusStub::with_responses_per_request(vec![sample_response_messages(), vec![text_response("3|9003|")]]);

    assert_eq!(stub.routed_items_for_request().len(), 2);
    assert_eq!(stub.routed_items_for_request().len(), 1);
    assert!(stub.routed_items_for_request().is_empty(), "requests past the script get no responses");
}

#[test]
fn request_messages_returns_clone() {
    let stub = MessageBusStub::default();
    stub.request_messages.write().unwrap().push(b"hello".to_vec());

    let snapshot = stub.request_messages();
    assert_eq!(snapshot, vec![b"hello".to_vec()]);

    // Mutating the snapshot does not mutate the stub state.
    let mut snapshot = snapshot;
    snapshot.clear();
    assert_eq!(stub.request_messages(), vec![b"hello".to_vec()]);
}

#[cfg(feature = "sync")]
mod sync_tests {
    use super::*;
    use crate::transport::MessageBus;

    fn drain_subscription(sub: &crate::transport::InternalSubscription) -> Vec<ResponseMessage> {
        let mut out = Vec::new();
        while let Some(item) = sub.try_next() {
            match item {
                Ok(message) => out.push(message),
                Err(e) => panic!("unexpected error in stub stream: {e:?}"),
            }
        }
        out
    }

    #[test]
    fn send_request_captures_message_and_yields_responses() {
        let stub = MessageBusStub::with_ordered_responses(vec![text_response("1|9001|hi")]);
        let sub = MessageBus::send_request(&stub, RequestId::nth(42), b"req-bytes").expect("send_request");

        assert_eq!(stub.request_messages(), vec![b"req-bytes".to_vec()]);
        assert_eq!(sub.request_id, Some(RequestId::nth(42)));
        assert_eq!(drain_subscription(&sub).len(), 1);
    }

    #[test]
    fn send_order_request_captures_and_yields() {
        let stub = MessageBusStub::with_ordered_responses(vec![text_response("1|9001|")]);
        let sub = MessageBus::send_order_request(&stub, OrderId::from(7), b"order-bytes").expect("send_order_request");

        assert_eq!(stub.request_messages(), vec![b"order-bytes".to_vec()]);
        assert_eq!(sub.order_id, Some(OrderId::from(7)));
        assert_eq!(drain_subscription(&sub).len(), 1);
    }

    #[test]
    fn send_message_captures_only() {
        let stub = MessageBusStub::default();
        MessageBus::send_message(&stub, b"fire-and-forget").expect("send_message");
        assert_eq!(stub.request_messages(), vec![b"fire-and-forget".to_vec()]);
    }

    #[test]
    fn send_shared_request_sets_message_type() {
        let stub = MessageBusStub::with_ordered_responses(vec![text_response("1|9001|")]);
        let sub = MessageBus::send_shared_request(&stub, OutgoingMessages::RequestMarketData, b"shared-bytes").expect("send_shared_request");

        assert_eq!(stub.request_messages(), vec![b"shared-bytes".to_vec()]);
        assert_eq!(sub.request_id, None);
        assert_eq!(sub.shared.map(|t| t.message_type), Some(OutgoingMessages::RequestMarketData));
        assert_eq!(drain_subscription(&sub).len(), 1);
    }

    #[test]
    fn cancel_shared_subscription_captures_packet() {
        let stub = MessageBusStub::default();
        let ticket = SharedTicket {
            message_type: OutgoingMessages::RequestMarketData,
            generation: 0,
            reply: None,
        };
        MessageBus::cancel_shared_subscription(&stub, ticket, Some(b"cancel-shared")).expect("cancel_shared_subscription");
        assert_eq!(stub.request_messages(), vec![b"cancel-shared".to_vec()]);
    }

    #[test]
    fn create_order_update_subscription_then_already_subscribed() {
        let stub = MessageBusStub::with_ordered_responses(vec![text_response("1|9001|")]);
        let _sub = MessageBus::create_order_update_subscription(&stub).expect("first subscribe");

        match MessageBus::create_order_update_subscription(&stub) {
            Err(Error::AlreadySubscribed) => {}
            other => panic!("expected AlreadySubscribed, got {other:?}"),
        }
    }

    #[test]
    fn notice_subscribe_returns_closed_stream() {
        let stub = MessageBusStub::default();
        let stream = MessageBus::notice_subscribe(&stub);
        // Sender end is dropped immediately, so the receiver is at end-of-stream.
        assert!(stream.next().is_none());
    }

    #[test]
    fn ensure_shutdown_is_noop_and_is_connected_returns_true() {
        let stub = MessageBusStub::default();
        MessageBus::ensure_shutdown(&stub);
        assert!(MessageBus::is_connected(&stub));
    }
}

#[cfg(feature = "async")]
mod async_tests {
    use super::*;
    use crate::transport::AsyncMessageBus;

    // The stub drops the broadcast sender before returning from each `send_*`
    // call, so once preloaded messages drain, `next()` returns `None` cleanly —
    // no timeout needed.
    async fn drain_async(sub: &mut crate::transport::AsyncInternalSubscription) -> Vec<ResponseMessage> {
        let mut out = Vec::new();
        while let Some(result) = sub.next().await {
            match result {
                Ok(message) => out.push(message),
                Err(e) => panic!("unexpected error in stub stream: {e:?}"),
            }
        }
        out
    }

    #[tokio::test]
    async fn send_request_captures_and_yields() {
        let stub = MessageBusStub::with_ordered_responses(vec![text_response("1|9001|")]);
        let mut sub = AsyncMessageBus::send_request(&stub, RequestId::nth(1), b"req".to_vec())
            .await
            .expect("send_request");

        assert_eq!(stub.request_messages(), vec![b"req".to_vec()]);
        assert_eq!(drain_async(&mut sub).await.len(), 1);
    }

    #[tokio::test]
    async fn send_order_request_captures_and_yields() {
        let stub = MessageBusStub::with_ordered_responses(vec![text_response("1|9001|")]);
        let mut sub = AsyncMessageBus::send_order_request(&stub, OrderId::from(2), b"order".to_vec())
            .await
            .expect("send_order_request");

        assert_eq!(stub.request_messages(), vec![b"order".to_vec()]);
        assert_eq!(drain_async(&mut sub).await.len(), 1);
    }

    #[tokio::test]
    async fn send_shared_request_captures_and_yields() {
        let stub = MessageBusStub::with_ordered_responses(vec![text_response("1|9001|")]);
        let mut sub = AsyncMessageBus::send_shared_request(&stub, OutgoingMessages::RequestMarketData, b"shared".to_vec())
            .await
            .expect("send_shared_request");

        assert_eq!(stub.request_messages(), vec![b"shared".to_vec()]);
        assert_eq!(drain_async(&mut sub).await.len(), 1);
    }

    #[tokio::test]
    async fn send_message_captures_only() {
        let stub = MessageBusStub::default();
        AsyncMessageBus::send_message(&stub, b"async-fire".to_vec()).await.expect("send_message");
        assert_eq!(stub.request_messages(), vec![b"async-fire".to_vec()]);
    }

    #[tokio::test]
    async fn create_order_update_subscription_then_already_subscribed_and_cleanup() {
        let stub = MessageBusStub::default();
        let stub_id = &stub as *const _ as usize;

        let sub = AsyncMessageBus::create_order_update_subscription(&stub).await.expect("first subscribe");
        assert!(super::ORDER_UPDATE_SUBSCRIPTION_TRACKER.lock().unwrap().contains(&stub_id));

        match AsyncMessageBus::create_order_update_subscription(&stub).await {
            Err(Error::AlreadySubscribed) => {}
            Err(e) => panic!("expected AlreadySubscribed, got error {e:?}"),
            Ok(_) => panic!("expected AlreadySubscribed, got Ok"),
        }

        // Drop sends CleanupSignal::OrderUpdateStream; yield until the spawned
        // task receives it and clears the tracker entry. Bounded with a short
        // timeout so a regression hangs the test rather than the suite.
        drop(sub);
        tokio::time::timeout(std::time::Duration::from_millis(500), async {
            while super::ORDER_UPDATE_SUBSCRIPTION_TRACKER.lock().unwrap().contains(&stub_id) {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("cleanup task did not clear tracker within 500ms");

        let _again = AsyncMessageBus::create_order_update_subscription(&stub)
            .await
            .expect("re-subscribe after cleanup");
    }

    #[tokio::test]
    async fn notice_subscribe_returns_closed_stream() {
        let stub = MessageBusStub::default();
        let mut stream = AsyncMessageBus::notice_subscribe(&stub);
        assert!(stream.next().await.is_none());
    }

    #[tokio::test]
    async fn ensure_shutdown_request_shutdown_sync_and_is_connected() {
        let stub = MessageBusStub::default();
        AsyncMessageBus::ensure_shutdown(&stub).await;
        AsyncMessageBus::request_shutdown_sync(&stub);
        assert!(AsyncMessageBus::is_connected(&stub));
    }
}

// `routed_items` is what keeps fixture-side behaviour equal to wire-side: the
// stub used to hand every fixture over as `RoutedItem::Response`, including the
// two types the dispatcher intercepts before routing (#735).
#[test]
fn routed_items_classifies_dispatcher_intercepted_types() {
    use crate::common::test_utils::helpers::{proto_error_response, proto_response};
    use crate::messages::IncomingMessages;

    let stub = MessageBusStub::with_ordered_responses(vec![
        proto_response(IncomingMessages::TickPrice, vec![]),
        // Request-scoped hard error -> the owning subscription's Err.
        proto_error_response(9000, 201, "rejected"),
        // WARNING_CODE_RANGE -> a non-terminal Notice.
        proto_error_response(9000, 2104, "market data farm ok"),
        crate::messages::ResponseMessage::from("-2\0"),
    ]);

    let items = stub.routed_items();
    assert!(matches!(items[0], RoutedItem::Response(_)), "got {:?}", items[0]);
    assert!(
        matches!(&items[1], RoutedItem::Error(Error::Notice(n)) if n.code == 201),
        "got {:?}",
        items[1]
    );
    assert!(matches!(&items[2], RoutedItem::Notice(n) if n.code == 2104), "got {:?}", items[2]);
    assert!(matches!(items[3], RoutedItem::Error(Error::Shutdown)), "got {:?}", items[3]);
}
