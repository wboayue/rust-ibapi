//! Unit tests for the sync and async `NoticeStream` impls.

use crate::common::test_utils::helpers;
use crate::notices::{DroppedFrame, NoticeEvent};
use crate::subscriptions::Gap;

/// A TWS notice as the broadcaster carries it.
fn notice_event(code: i32, message: &str) -> NoticeEvent {
    helpers::test_notice(code, message).into()
}

fn code(event: NoticeEvent) -> i32 {
    event.expect_notice().code
}

#[test]
fn unknown_type_carries_the_id_or_its_absence() {
    assert_eq!(
        DroppedFrame::unknown_type(&crate::messages::ResponseMessage::from("9999\0")),
        DroppedFrame::UnknownType { message_id: Some(9999) }
    );
    // Unreachable off the wire (parse_raw_message always yields an id), but
    // the event must not invent one.
    assert_eq!(
        DroppedFrame::unknown_type(&crate::messages::ResponseMessage::default()),
        DroppedFrame::UnknownType { message_id: None }
    );
}

#[test]
fn display_forwards_to_the_payload() {
    let cases = [
        (notice_event(2104, "farm OK"), "[2104] farm OK"),
        (Gap::Reconnected.into(), "transport reconnected; new session"),
        (Gap::Lagged { skipped: 2 }.into(), "notice stream fell behind; 2 notices dropped"),
        (
            DroppedFrame::UnknownType { message_id: Some(999) }.into(),
            "dropped a frame with message id 999, which maps to no known type; the stream may be desynchronized",
        ),
        (
            DroppedFrame::UnknownType { message_id: None }.into(),
            "dropped a frame with no message id; the stream may be desynchronized",
        ),
        (
            DroppedFrame::UnexpectedInHandshake {
                kind: crate::messages::IncomingMessages::TickPrice,
            }
            .into(),
            "dropped an unsolicited handshake frame with no typed variant: TickPrice",
        ),
        (
            DroppedFrame::DecodeFailed {
                kind: crate::messages::IncomingMessages::OpenOrder,
                error: "bad".into(),
            }
            .into(),
            "dropped a handshake frame: decoder failed for OpenOrder: bad",
        ),
    ];
    for (event, expected) in cases {
        assert_eq!(event.to_string(), expected, "{event:?}");
    }
}

#[cfg(feature = "sync")]
mod sync_tests {
    use super::*;
    use crate::subscriptions::notice_stream::sync_impl::NoticeStream;
    use crossbeam::channel;
    use std::time::Duration;

    #[test]
    fn next_returns_pushed_notice() {
        let (sender, receiver) = channel::unbounded();
        let stream = NoticeStream::new(receiver);

        sender.send(notice_event(2104, "farm OK")).unwrap();
        let notice = stream.next().expect("pending notice not received").expect_notice();
        assert_eq!(notice.code, 2104);
        assert_eq!(notice.message, "farm OK");
    }

    #[test]
    fn try_next_is_non_blocking() {
        let (sender, receiver) = channel::unbounded();
        let stream = NoticeStream::new(receiver);

        assert!(stream.try_next().is_none(), "empty channel should yield None");

        sender.send(notice_event(1100, "lost")).unwrap();
        assert_eq!(code(stream.try_next().expect("notice")), 1100);
    }

    #[test]
    fn next_timeout_returns_none_when_idle() {
        let (_sender, receiver) = channel::unbounded::<NoticeEvent>();
        let stream = NoticeStream::new(receiver);

        let start = std::time::Instant::now();
        assert!(stream.next_timeout(Duration::from_millis(50)).is_none());
        assert!(start.elapsed() >= Duration::from_millis(45));
    }

    #[test]
    fn next_returns_none_when_sender_dropped() {
        let (sender, receiver) = channel::unbounded::<NoticeEvent>();
        let stream = NoticeStream::new(receiver);
        drop(sender);
        assert!(stream.next().is_none());
    }

    #[test]
    fn is_terminated_false_while_nothing_is_queued() {
        let (_sender, receiver) = channel::unbounded::<NoticeEvent>();
        let stream = NoticeStream::new(receiver);

        assert!(stream.try_next().is_none());
        assert!(!stream.is_terminated());
        assert!(stream.next_timeout(Duration::from_millis(10)).is_none());
        assert!(!stream.is_terminated());
    }

    #[test]
    fn is_terminated_true_once_a_read_finds_the_bus_shut_down() {
        for read in [
            (|s: &NoticeStream| s.try_next()) as fn(&NoticeStream) -> Option<NoticeEvent>,
            |s| s.next_timeout(Duration::from_millis(10)),
            |s| s.next(),
        ] {
            let (sender, receiver) = channel::unbounded::<NoticeEvent>();
            let stream = NoticeStream::new(receiver);
            assert!(!stream.is_terminated());

            sender.send(notice_event(2104, "farm OK")).unwrap();
            assert_eq!(code(read(&stream).expect("notice")), 2104);
            assert!(!stream.is_terminated(), "a delivered notice does not end the stream");

            drop(sender);
            assert!(read(&stream).is_none());
            assert!(stream.is_terminated());
            assert!(read(&stream).is_none());
        }
    }

    #[test]
    fn iter_yields_buffered_notices_in_order() {
        let (sender, receiver) = channel::unbounded();
        let stream = NoticeStream::new(receiver);

        sender.send(notice_event(2104, "a")).unwrap();
        sender.send(notice_event(2107, "b")).unwrap();
        drop(sender);

        let codes: Vec<i32> = stream.iter().map(code).collect();
        assert_eq!(codes, vec![2104, 2107]);
    }
}

#[cfg(feature = "async")]
mod async_tests {
    use super::*;
    use crate::subscriptions::notice_stream::async_impl::NoticeStream;
    use futures::StreamExt;
    use tokio::sync::broadcast;

    #[tokio::test]
    async fn next_returns_pushed_notice() {
        let (sender, receiver) = broadcast::channel(8);
        let mut stream = NoticeStream::new(receiver);

        sender.send(notice_event(2104, "farm OK")).unwrap();
        assert_eq!(code(stream.next().await.expect("pending notice not received")), 2104);
    }

    #[tokio::test]
    async fn next_returns_none_when_sender_dropped() {
        let (sender, receiver) = broadcast::channel::<NoticeEvent>(8);
        let mut stream = NoticeStream::new(receiver);
        drop(sender);
        assert!(stream.next().await.is_none());
    }

    #[tokio::test]
    async fn fan_out_to_two_subscribers() {
        let (sender, _) = broadcast::channel(8);
        let mut a = NoticeStream::new(sender.subscribe());
        let mut b = NoticeStream::new(sender.subscribe());

        sender.send(notice_event(1100, "lost")).unwrap();

        assert_eq!(code(a.next().await.unwrap()), 1100);
        assert_eq!(code(b.next().await.unwrap()), 1100);
    }

    #[tokio::test]
    async fn lag_delivers_gap_then_retained_notices() {
        let (sender, receiver) = broadcast::channel(2);
        let mut stream = NoticeStream::new(receiver);

        // Overflow the channel; the two oldest notices are evicted.
        for code in 1..=4 {
            sender.send(notice_event(code, "")).unwrap();
        }

        // The lag surfaces in-band: a gap naming the dropped count...
        assert_eq!(stream.next().await, Some(NoticeEvent::Gap(Gap::Lagged { skipped: 2 })));

        // ...and the retained notices follow, in order, with nothing else skipped.
        for expected in [3, 4] {
            assert_eq!(code(stream.next().await.expect("retained notice")), expected);
        }
    }

    #[tokio::test]
    async fn stream_adapter_collects() {
        let (sender, receiver) = broadcast::channel(8);
        let mut s = NoticeStream::new(receiver);

        for code in [2104, 2107, 1102] {
            sender.send(notice_event(code, "")).unwrap();
        }
        drop(sender);

        let collected: Vec<i32> = s.stream().map(code).collect().await;
        assert_eq!(collected, vec![2104, 2107, 1102]);
    }

    #[tokio::test]
    async fn implements_stream() {
        let (sender, receiver) = broadcast::channel(8);
        let stream = NoticeStream::new(receiver);

        for code in [2104, 2107] {
            sender.send(notice_event(code, "")).unwrap();
        }
        drop(sender);

        let collected: Vec<i32> = stream.map(code).collect().await;
        assert_eq!(collected, vec![2104, 2107]);
    }

    #[tokio::test]
    async fn try_next_returns_queued_then_none() {
        let (sender, receiver) = broadcast::channel(8);
        let mut stream = NoticeStream::new(receiver);

        assert!(stream.try_next().is_none());
        sender.send(notice_event(2104, "")).unwrap();
        assert_eq!(code(stream.try_next().expect("queued notice")), 2104);
        assert!(stream.try_next().is_none());
        assert!(!stream.is_terminated(), "nothing queued is not the end");
    }

    #[tokio::test]
    async fn try_next_reports_lag_as_gap() {
        let (sender, receiver) = broadcast::channel(1);
        let mut stream = NoticeStream::new(receiver);

        for code in 1..=2 {
            sender.send(notice_event(code, "")).unwrap();
        }
        assert_eq!(stream.try_next(), Some(NoticeEvent::Gap(Gap::Lagged { skipped: 1 })));
        assert_eq!(code(stream.try_next().expect("retained notice")), 2);
    }

    #[tokio::test]
    async fn is_terminated_once_a_read_finds_the_bus_shut_down() {
        let (sender, receiver) = broadcast::channel(8);
        let mut stream = NoticeStream::new(receiver);
        sender.send(notice_event(2104, "")).unwrap();
        drop(sender);

        assert!(!stream.is_terminated());
        assert_eq!(code(stream.try_next().expect("queued notice")), 2104);
        assert!(!stream.is_terminated(), "a queued notice is read before the close");
        assert!(stream.try_next().is_none());
        assert!(stream.is_terminated());
        assert!(stream.next().await.is_none());
    }

    #[tokio::test]
    async fn fused_notice_stream_works_in_select() {
        use futures::stream::FusedStream;

        let (sender, receiver) = broadcast::channel(8);
        let mut stream = NoticeStream::new(receiver);
        sender.send(notice_event(2104, "")).unwrap();
        drop(sender);

        let mut codes = Vec::new();
        loop {
            futures::select! {
                event = stream.select_next_some() => codes.push(code(event)),
                complete => break,
            }
        }
        assert_eq!(codes, vec![2104]);
        assert!(FusedStream::is_terminated(&stream));
    }
}
