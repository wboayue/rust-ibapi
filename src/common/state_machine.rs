//! What the crate's state machines share: how they report an event a
//! transition table does not expect. Each machine and its table are listed in
//! `docs/state-machines.md`.

use std::fmt::Display;

/// The prefix of the warning every state machine logs for a gap: an event its
/// table does not expect in its current state. The warning names the machine,
/// the full state and the event, so it reads as a proposed table row.
pub(crate) const SPEC_GAP_PREFIX: &str = "spec gap";

/// Log a gap in `machine`'s table: `event` arrived in `state`.
pub(crate) fn warn_spec_gap(machine: &str, state: &dyn Display, event: &dyn Display) {
    let message = spec_gap_message(machine, state, event);
    #[cfg(test)]
    GAPS.with(|gaps| gaps.borrow_mut().push(message.clone()));
    log::warn!("{message}");
}

#[cfg(test)]
thread_local! {
    /// The gaps this thread logged, for the tables' tests.
    static GAPS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The gaps this thread logged since the last call.
#[cfg(test)]
pub(crate) fn take_gaps() -> Vec<String> {
    GAPS.with(|gaps| std::mem::take(&mut *gaps.borrow_mut()))
}

fn spec_gap_message(machine: &str, state: &dyn Display, event: &dyn Display) -> String {
    format!("{SPEC_GAP_PREFIX}: {machine}: state {state}, event {event}")
}

#[cfg(test)]
#[path = "state_machine_tests.rs"]
mod tests;
