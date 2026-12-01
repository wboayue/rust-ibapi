use super::*;
use crate::common::test_utils::helpers::CapturingSink;

#[test]
fn validate_frame_length_accepts_the_legal_range() {
    // Boundaries derived from the constants, not restated: a body holding only
    // the message id is the smallest legal frame, and the C#-matching cap is
    // inclusive (`EReader` rejects on `>` MaxMsgSize).
    for length in [MIN_FRAME_LENGTH, MIN_FRAME_LENGTH + 1, MAX_FRAME_LENGTH - 1, MAX_FRAME_LENGTH] {
        assert_eq!(validate_frame_length(length).unwrap(), length, "length {length} should be accepted");
    }
}

#[test]
fn validate_frame_length_rejects_out_of_range_lengths() {
    // Below: a body that cannot hold the message id. Above: the desync
    // signature — four garbage bytes read as a length, which unbounded sizes an
    // allocation of up to 4 GiB and then consumes every real message until it
    // is satisfied.
    for length in [0, MIN_FRAME_LENGTH - 1, MAX_FRAME_LENGTH + 1, u32::MAX as usize] {
        let err = validate_frame_length(length).expect_err("an out-of-range length must be rejected");
        assert!(
            matches!(err, Error::InvalidFrame(_)),
            "length {length} must raise InvalidFrame, got {err:?}"
        );
        assert!(err.is_connection_lost(), "a desynchronized stream must drive a reconnect");
    }
}

#[test]
fn report_unroutable_frame_raises_a_dropped_frame_for_an_unknown_kind() {
    // Message id 9999 maps to no IncomingMessages variant, which is what a
    // desynchronized read produces: garbage where the id should be.
    let message = ResponseMessage::from("9999\01\0");
    assert_eq!(message.message_type(), IncomingMessages::NotValid, "fixture must be unroutable");

    let sink = CapturingSink::default();
    report_unroutable_frame(&message, &sink);

    // Naming the id is the whole point: scattered ids mean the framing slipped,
    // one repeated id means IBKR added a message type. Without it the event
    // cannot tell those apart.
    assert_eq!(
        sink.events(),
        vec![NoticeEvent::DroppedFrame(DroppedFrame::UnknownType { message_id: Some(9999) })],
        "an unknown kind must be observable, not just logged"
    );
}

#[test]
fn report_unroutable_frame_stays_quiet_for_a_known_kind() {
    // A known type with no current subscriber is ordinary steady state — it
    // must not raise a desync notice, or the signal is worthless.
    let message = ResponseMessage::from("15\01\0DU1234567\0");
    assert_eq!(message.message_type(), IncomingMessages::ManagedAccounts);

    let sink = CapturingSink::default();
    report_unroutable_frame(&message, &sink);

    assert!(
        sink.events().is_empty(),
        "a known kind with no listener is routine and must raise no event"
    );
}

#[test]
fn fibonacci_backoff() {
    let mut backoff = FibonacciBackoff::new(10);

    assert_eq!(backoff.next_delay(), Duration::from_secs(1));
    assert_eq!(backoff.next_delay(), Duration::from_secs(2));
    assert_eq!(backoff.next_delay(), Duration::from_secs(3));
    assert_eq!(backoff.next_delay(), Duration::from_secs(5));
    assert_eq!(backoff.next_delay(), Duration::from_secs(8));
    assert_eq!(backoff.next_delay(), Duration::from_secs(10)); // capped at max
    assert_eq!(backoff.next_delay(), Duration::from_secs(10)); // stays at max
}

/// The raw Fibonacci sequence overflows u64 after ~93 steps, which can be
/// reached during a long outage with a large `max_reconnect_attempts`. The
/// internal steps must be clamped at `max` to avoid u64 overflow regardless of
/// the number of calls. Without that, this test will fail in debug builds with
/// `attempt to add with overflow` at call 93.
#[test]
fn fibonacci_backoff_never_overflows() {
    let mut backoff = FibonacciBackoff::new(30);
    for _ in 0..100 {
        assert!(backoff.next_delay() <= Duration::from_secs(30));
    }
    assert_eq!(backoff.next_delay(), Duration::from_secs(30));
}

/// A `max` above fib(93) lets the raw sum overflow before the clamp can
/// engage; `saturating_add` must cover that. Without it, call ~93 panics with
/// `attempt to add with overflow` in debug builds.
#[test]
fn fibonacci_backoff_never_overflows_with_huge_max() {
    let mut backoff = FibonacciBackoff::new(u64::MAX);
    for _ in 0..100 {
        backoff.next_delay();
    }
    assert_eq!(backoff.next_delay(), Duration::from_secs(u64::MAX));
}

/// `max: 0` means no delay, not a fixed 1s: `current` starts clamped at
/// `max`, so the delay must respect `max` from the first call.
#[test]
fn fibonacci_backoff_zero_max() {
    let mut backoff = FibonacciBackoff::new(0);
    assert_eq!(backoff.next_delay(), Duration::ZERO);
    assert_eq!(backoff.next_delay(), Duration::ZERO);
}

#[test]
fn lease_is_live_while_any_holder_is() {
    let lease = Lease::new();
    let lease_ref = lease.downgrade();
    let clone = lease.clone();

    drop(lease);
    assert!(lease_ref.is_live(), "a clone still holds the lease");

    drop(clone);
    assert!(!lease_ref.is_live(), "no holder left");
}

#[test]
fn lease_ref_identifies_its_lease() {
    let lease = Lease::new();
    let other = Lease::new();

    assert!(lease.downgrade().is(&lease.downgrade()));
    assert!(lease.downgrade().is(&lease.clone().downgrade()), "clones share identity");
    assert!(!lease.downgrade().is(&other.downgrade()));

    // Identity outlives the lease: a stale signal still matches its own
    // dead registration, and only that one.
    let lease_ref = lease.downgrade();
    drop(lease);
    assert!(lease_ref.is(&lease_ref.clone()));
    assert!(!lease_ref.is(&other.downgrade()));
}

#[test]
fn lock_recovers_from_a_poisoned_mutex() {
    let mutex = Mutex::new(1);
    poison_with(|| mutex.lock().unwrap());
    assert!(mutex.is_poisoned());

    *lock(&mutex) += 1;
    assert_eq!(*lock(&mutex), 2);
}

#[test]
fn read_and_write_lock_recover_from_a_poisoned_rwlock() {
    let rwlock = RwLock::new(1);
    poison_with(|| rwlock.write().unwrap());
    assert!(rwlock.is_poisoned());

    *write_lock(&rwlock) += 1;
    assert_eq!(*read_lock(&rwlock), 2);
}

/// Each state's verdict for the send gate (`check`) and for streams that may
/// open mid-reconnect (`check_ended`): only terminal states refuse the latter,
/// and each terminal state names why the session ended (#1052).
#[test]
fn session_state_verdicts() {
    let cases = [
        (SessionState::Connected, None, None),
        (SessionState::Disconnected, Some("Reconnecting"), None),
        (SessionState::ShutDown, Some("Shutdown"), Some("Shutdown")),
        (SessionState::Failed, Some("ConnectionFailed"), Some("ConnectionFailed")),
    ];
    for (state, check, check_ended) in cases {
        assert_eq!(state.check().err().map(|e| e.to_string()).as_deref(), check, "{state:?} check");
        assert_eq!(
            state.check_ended().err().map(|e| e.to_string()).as_deref(),
            check_ended,
            "{state:?} check_ended"
        );
        assert_eq!(state.is_terminal(), check_ended.is_some(), "{state:?} is_terminal");
    }
}

/// A route's `(unwritten, superseded)`.
type Flags = (bool, bool);

/// Each route is `(unwritten, superseded)`, oldest first.
#[test]
fn error_target_is_the_newest_written_route_not_superseded() {
    const W: Flags = (false, false); // written
    const U: Flags = (true, false); // unwritten
    const S: Flags = (false, true); // written, superseded
    let cases: &[(&str, &[Flags], Option<usize>)] = &[
        ("no routes", &[], None),
        ("lone written route", &[W], Some(0)),
        ("lone route still being written", &[U], Some(0)),
        ("placement, then a written modify", &[S, W], Some(1)),
        ("placement, modify still being written", &[W, U], Some(0)),
        ("written modify dropped, placement superseded", &[S], None),
        ("superseded placement, new modify being written", &[S, U], Some(1)),
        ("placement, written cancel, modify being written", &[S, W, U], Some(1)),
    ];
    for (label, routes, expected) in cases {
        assert_eq!(error_target(routes, |route| *route), *expected, "{label}");
    }
}

#[test]
fn live_executions_pass_only_the_first_report() {
    let live = LiveExecutions::default();
    assert!(!live.take("exec-1"), "never seen live");

    live.insert("exec-1");
    live.insert("exec-1");
    assert!(live.take("exec-1"), "first report");
    assert!(!live.take("exec-1"), "a reply's copy");

    live.insert("exec-2");
    live.clear();
    assert!(!live.take("exec-2"), "cleared by a reset");
}

#[test]
fn live_executions_evict_the_oldest_past_capacity() {
    let live = LiveExecutions::default();
    for n in 0..=LIVE_EXECUTIONS_CAPACITY {
        live.insert(&format!("exec-{n}"));
    }
    assert_eq!(live.len(), LIVE_EXECUTIONS_CAPACITY);
    assert!(!live.take("exec-0"), "oldest evicted");
    assert!(live.take(&format!("exec-{LIVE_EXECUTIONS_CAPACITY}")), "newest kept");

    // Taken ids linger in arrival order; eviction skips them.
    for n in 1..=LIVE_EXECUTIONS_CAPACITY {
        live.take(&format!("exec-{n}"));
    }
    for n in 0..LIVE_EXECUTIONS_CAPACITY {
        live.insert(&format!("next-{n}"));
    }
    assert_eq!(live.len(), LIVE_EXECUTIONS_CAPACITY);
    assert!(live.take("next-0"), "nothing evicted below capacity");
}
