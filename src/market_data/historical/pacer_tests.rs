use std::time::{Duration, Instant};

use super::HistoricalPacer;

const WINDOW: Duration = Duration::from_secs(600);

/// Most of `sends` in any half-open `window`.
fn max_in_any_window(sends: &[Instant], window: Duration) -> usize {
    let mut sorted = sends.to_vec();
    sorted.sort();
    sorted
        .iter()
        .map(|&from| sorted.iter().filter(|&&at| at >= from && at < from + window).count())
        .max()
        .unwrap_or(0)
}

#[test]
fn up_to_the_limit_goes_out_at_once_then_waits_for_the_oldest() {
    let pacer = HistoricalPacer::new(3, WINDOW);
    let start = Instant::now();

    let waits: Vec<Duration> = (0..3).map(|_| pacer.reserve(start, 1)).collect();
    assert_eq!(waits, vec![Duration::ZERO; 3]);

    // The fourth takes the oldest's place one window later, the fifth the next one's.
    assert_eq!(pacer.reserve(start + Duration::from_secs(10), 1), WINDOW - Duration::from_secs(10));
    assert_eq!(pacer.reserve(start + Duration::from_secs(10), 1), WINDOW - Duration::from_secs(10));
}

#[test]
fn a_send_a_window_old_no_longer_counts() {
    let pacer = HistoricalPacer::new(2, WINDOW);
    let start = Instant::now();
    pacer.reserve(start, 1);
    pacer.reserve(start + Duration::from_secs(300), 1);

    assert_eq!(pacer.reserve(start + WINDOW, 1), Duration::ZERO);
    assert_eq!(pacer.reserved(start + WINDOW), 2);
}

#[test]
fn greedy_sends_never_exceed_the_limit_in_any_window() {
    let cases: &[(&str, u32, u64)] = &[("one at a time", 1, 30), ("IB default", 60, 300), ("uneven", 7, 45)];
    for &(name, requests, count) in cases {
        let pacer = HistoricalPacer::new(requests, WINDOW);
        let start = Instant::now();
        // Callers arrive every 3 s and each sends at its reserved time.
        let sends: Vec<Instant> = (0..count)
            .map(|i| {
                let now = start + Duration::from_secs(3 * i);
                now + pacer.reserve(now, 1)
            })
            .collect();

        assert_eq!(max_in_any_window(&sends, WINDOW), requests as usize, "{name}");
    }
}

#[test]
fn a_recorded_send_counts_against_the_next_reservation() {
    let pacer = HistoricalPacer::new(2, WINDOW);
    let start = Instant::now();
    pacer.reserve(start, 1);
    pacer.record(start + Duration::from_secs(10), 1);
    pacer.record(start + Duration::from_secs(20), 1);

    // Three sends in the window: the next waits until two of them are a window old.
    let now = start + Duration::from_secs(30);
    assert_eq!(pacer.reserve(now, 1), WINDOW + Duration::from_secs(10) - Duration::from_secs(30));
    assert_eq!(pacer.reserved(now), 4);
}

// A request of two slots waits for the second of them, and a later request sees both.
#[test]
fn a_request_of_two_slots_waits_until_both_are_free() {
    let start = Instant::now();
    // (requests, slots already taken at `start`, wait for a two-slot request, reserved after)
    let cases = [
        (3, 0, Duration::ZERO, 2),
        (3, 1, Duration::ZERO, 3),
        (3, 2, WINDOW, 4),
        (3, 3, WINDOW, 5),
        // More slots than the budget: the request takes the whole budget.
        (1, 0, Duration::ZERO, 1),
    ];
    for (requests, taken, wait, reserved) in cases {
        let pacer = HistoricalPacer::new(requests, WINDOW);
        pacer.reserve(start, taken);
        assert_eq!(pacer.reserve(start, 2), wait, "{requests} requests, {taken} taken");
        assert_eq!(pacer.reserved(start), reserved, "{requests} requests, {taken} taken");
    }

    // Both slots are counted from the send, a window after `start`: of two more requests at
    // that time, the budget of three has room for one.
    let pacer = HistoricalPacer::new(3, WINDOW);
    pacer.reserve(start, 2);
    assert_eq!(pacer.reserve(start, 2), WINDOW);
    assert_eq!(pacer.reserve(start + WINDOW, 1), Duration::ZERO);
    assert_eq!(pacer.reserve(start + WINDOW, 1), WINDOW);

    let pacer = HistoricalPacer::new(2, WINDOW);
    assert_eq!(pacer.reserve(start, 0), Duration::ZERO, "no slots, no wait");
    pacer.record(start, 2);
    assert_eq!(pacer.reserved(start), 2);
    assert_eq!(pacer.reserve(start, 1), WINDOW);
}

#[test]
fn clones_share_one_budget() {
    let pacer = HistoricalPacer::new(1, WINDOW);
    let other = pacer.clone();
    let start = Instant::now();

    assert_eq!(pacer.reserve(start, 1), Duration::ZERO);
    assert_eq!(other.reserve(start, 1), WINDOW);
}

#[test]
fn default_is_ibs_documented_limit() {
    let pacer = HistoricalPacer::default();
    let start = Instant::now();
    let waits: Vec<Duration> = (0..61).map(|_| pacer.reserve(start, 1)).collect();

    assert_eq!(pacer.requests(), 60);
    assert!(waits[..60].iter().all(Duration::is_zero));
    assert_eq!(waits[60], Duration::from_secs(600));
}

#[test]
fn reserve_within_refuses_a_slot_past_its_budget_and_reserves_nothing() {
    let pacer = HistoricalPacer::new(1, WINDOW);
    let start = Instant::now();
    // A slot at the deadline is refused: the request's own deadline check would refuse the send
    assert_eq!(pacer.reserve_within(start, 1, Duration::ZERO), None);
    assert_eq!(pacer.reserve_within(start, 1, Duration::from_secs(1)), Some(Duration::ZERO));

    // The next slot is a window away
    let cases = [("before the slot", WINDOW - Duration::from_secs(1)), ("at the slot", WINDOW)];
    for (label, budget) in cases {
        assert_eq!(pacer.reserve_within(start, 1, budget), None, "{label}");
    }
    assert_eq!(pacer.reserved(start), 1, "a refused reservation records nothing");

    assert_eq!(pacer.reserve_within(start, 1, WINDOW + Duration::from_secs(1)), Some(WINDOW));
    assert_eq!(pacer.reserved(start), 2);
}

// A request of two slots is timed by the later of them, and a refusal takes neither.
#[test]
fn reserve_within_times_a_request_of_two_slots_by_the_later_one() {
    let pacer = HistoricalPacer::new(3, WINDOW);
    let start = Instant::now();
    pacer.reserve(start, 2);
    // One slot is free now, the second a window away
    assert_eq!(pacer.reserve_within(start, 2, WINDOW), None);
    assert_eq!(pacer.reserved(start), 2, "a refused reservation takes neither slot");

    assert_eq!(pacer.reserve_within(start, 2, WINDOW + Duration::from_secs(1)), Some(WINDOW));
    assert_eq!(pacer.reserved(start), 4);
    assert_eq!(pacer.reserve_within(start, 0, Duration::ZERO), Some(Duration::ZERO), "no slots, no wait");
}
