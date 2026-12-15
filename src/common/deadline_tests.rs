use std::time::{Duration, Instant};

use super::*;

#[test]
fn deadline_after_is_none_past_the_clocks_range() {
    let before = Instant::now();
    let deadline: Instant = deadline_after(Duration::from_secs(60)).expect("a representable deadline");
    assert!(deadline >= before + Duration::from_secs(60));
    assert_eq!(deadline_after::<Instant>(Duration::MAX), None);
}

#[cfg(feature = "async")]
#[test]
fn deadline_after_on_the_tokio_clock() {
    assert!(deadline_after::<tokio::time::Instant>(Duration::from_secs(60)).is_some());
    assert_eq!(deadline_after::<tokio::time::Instant>(Duration::MAX), None);
}
