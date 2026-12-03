use std::time::Instant;

use super::*;
use crate::common::test_utils::helpers::test_notice;
use crate::messages::Notice;
use crate::transport::link_state::{LinkEvent, LinkMachine};

/// What reaches the client's link state, and when the request was opened.
enum Event {
    Notice(Notice),
    /// The transport dropped.
    ConnectionLost,
    /// The request was opened. A case without one opens before its first event.
    Opened,
}

fn notice(code: i32, message: &str) -> Event {
    Event::Notice(test_notice(code, message))
}

fn hmds_broken(farm: &str) -> Event {
    notice(2105, &format!("HMDS data farm connection is broken:{farm}"))
}

fn hmds_ok(farm: &str) -> Event {
    notice(2106, &format!("HMDS data farm connection is OK:{farm}"))
}

fn hmds_inactive(farm: &str) -> Event {
    notice(
        2107,
        &format!("HMDS data farm connection is inactive but should be available upon demand.{farm}"),
    )
}

fn lost() -> Event {
    notice(1100, "Connectivity between IB and TWS has been lost.")
}

fn restored() -> Event {
    notice(1102, "Connectivity restored - data maintained.")
}

struct Case {
    name: &'static str,
    events: Vec<Event>,
    expected: Recovery,
    /// Why TWS answers a reopen then, or would not answer one yet.
    evidence: &'static [&'static str],
}

const WAITING: Recovery = Recovery::Waiting;
const REOPEN: Recovery = Recovery::Reopen { gap: Gap::LiveUpdatesLost };

fn cases() -> Vec<Case> {
    vec![
        Case {
            name: "farm broke, nothing since",
            events: vec![hmds_broken("cashhmds")],
            expected: WAITING,
            evidence: &["market-data.md#historical-requests-sent-during-an-internet-cut-are-held"],
        },
        Case {
            name: "farm broke and came back",
            events: vec![hmds_broken("cashhmds"), hmds_ok("cashhmds")],
            expected: REOPEN,
            evidence: &[
                "market-data.md#historical-requests-sent-during-an-internet-cut-are-held",
                "market-data.md#keep-up-to-date-bars-after-an-internet-cut",
            ],
        },
        Case {
            name: "10182 with no HMDS farm broken in the link state",
            events: vec![],
            expected: REOPEN,
            evidence: &[
                "market-data.md#keep-up-to-date-bars-after-an-internet-cut",
                "market-data.md#historical-requests-sent-during-an-internet-cut-are-held",
            ],
        },
        Case {
            name: "one of two broken farms back",
            events: vec![hmds_broken("cashhmds"), hmds_broken("ushmds"), hmds_ok("ushmds")],
            expected: WAITING,
            evidence: &["LIBRARY: the request's farm can't be known, so every broken HMDS farm is waited for"],
        },
        Case {
            name: "both broken farms back",
            events: vec![hmds_broken("cashhmds"), hmds_broken("ushmds"), hmds_ok("ushmds"), hmds_ok("cashhmds")],
            expected: REOPEN,
            evidence: &["market-data.md#keep-up-to-date-bars-after-an-internet-cut"],
        },
        Case {
            name: "broken farm went inactive (available on demand)",
            events: vec![hmds_broken("cashhmds"), hmds_inactive("cashhmds")],
            expected: REOPEN,
            evidence: &["ASSUMED: A broken HMDS farm that goes inactive (2107) instead of OK"],
        },
        Case {
            name: "1102 while a farm is still broken (TWS holds the new request until it returns)",
            events: vec![hmds_broken("cashhmds"), lost(), restored()],
            expected: REOPEN,
            evidence: &[
                "market-data.md#historical-requests-sent-during-an-internet-cut-are-held",
                "protocol.md#internet-cut-restore-notices-and-which-streams-resume",
            ],
        },
        Case {
            name: "1101",
            events: vec![hmds_broken("cashhmds"), lost(), notice(1101, "Connectivity restored - data lost.")],
            expected: REOPEN,
            evidence: &["ASSUMED: Keep-up-to-date bars ended by 10182, then a 1101"],
        },
        Case {
            name: "an 1102 before the request was opened is not a recovery",
            events: vec![lost(), restored(), Event::Opened, hmds_broken("cashhmds")],
            expected: WAITING,
            evidence: &["LIBRARY: only a restore after the request was opened counts"],
        },
        Case {
            name: "an earlier recovery does not cover a later break",
            events: vec![hmds_broken("euhmds"), hmds_ok("euhmds"), hmds_broken("cashhmds")],
            expected: WAITING,
            evidence: &["LIBRARY: a farm's OK counts only for the farm it names"],
        },
        Case {
            name: "an 1102 after the open counts, even before the break (TWS holds the early reopen)",
            events: vec![lost(), restored(), hmds_broken("cashhmds")],
            expected: REOPEN,
            evidence: &["market-data.md#historical-requests-sent-during-an-internet-cut-are-held"],
        },
        Case {
            name: "a farm broken before the open is not waited for (TWS holds the early reopen)",
            events: vec![hmds_broken("euhmds"), Event::Opened, hmds_broken("cashhmds"), hmds_ok("cashhmds")],
            expected: REOPEN,
            evidence: &[
                "protocol.md#internet-cut-restore-notices-and-which-streams-resume",
                "market-data.md#historical-requests-sent-during-an-internet-cut-are-held",
            ],
        },
        Case {
            name: "a farm broken before the open, and the request's farm still broken",
            events: vec![hmds_broken("euhmds"), Event::Opened, hmds_broken("cashhmds")],
            expected: WAITING,
            evidence: &["market-data.md#historical-requests-sent-during-an-internet-cut-are-held"],
        },
        Case {
            name: "the link lost is not a recovery",
            events: vec![hmds_broken("cashhmds"), lost()],
            expected: WAITING,
            evidence: &["protocol.md#internet-cut-restore-notices-and-which-streams-resume"],
        },
        Case {
            name: "a market data farm's OK is not an HMDS recovery",
            events: vec![hmds_broken("cashhmds"), notice(2104, "Market data farm connection is OK:cashfarm")],
            expected: WAITING,
            evidence: &[
                "protocol.md#data-farm-notices",
                "market-data.md#keep-up-to-date-bars-after-an-internet-cut",
            ],
        },
        Case {
            name: "connection lost: reopen with a gap",
            events: vec![hmds_broken("cashhmds"), Event::ConnectionLost],
            expected: Recovery::Reopen { gap: Gap::Reconnected },
            evidence: &["LIBRARY: the request died with the old session"],
        },
    ]
}

/// Feed `events` to a fresh link machine; the recovery the state at the end says.
fn run(events: &[Event]) -> Recovery {
    let now = Instant::now();
    let mut machine = LinkMachine::new(now);
    let mut sessions = 0;
    // A case without `Opened` opens before its first event.
    let mut opened = FarmRecovery::opened(&machine.state);
    for event in events {
        match event {
            Event::Notice(notice) => machine.step(LinkEvent::Notice(notice), now),
            Event::ConnectionLost => {
                sessions += 1;
                machine.step(LinkEvent::TransportLost { session: sessions }, now);
            }
            Event::Opened => opened = FarmRecovery::opened(&machine.state),
        }
    }
    opened.recovery(&machine.state)
}

#[test]
fn recovery_waits_for_tws_to_report_one() {
    for case in cases() {
        assert_eq!(run(&case.events), case.expected, "{}", case.name);
    }
}

#[test]
fn rows_cite_evidence() {
    use crate::common::test_utils::spec_evidence;

    for case in cases() {
        spec_evidence::check(case.name, case.evidence);
    }
}

fn shown(event: &Event) -> String {
    match event {
        Event::Notice(notice) => match notice.data_farm().and_then(|farm| farm.name) {
            Some(farm) => format!("{} {farm}", notice.code),
            None => notice.code.to_string(),
        },
        Event::ConnectionLost => "connection lost".to_string(),
        Event::Opened => "request opened".to_string(),
    }
}

#[test]
fn docs_mirror_the_farm_recovery_table() {
    use crate::common::test_utils::spec_evidence;

    let mut table =
        String::from("| Case | Link events (the request opened before the first, unless listed) | Next | Evidence |\n| --- | --- | --- | --- |\n");
    for case in cases() {
        let events = if case.events.is_empty() {
            "none".to_string()
        } else {
            case.events.iter().map(shown).collect::<Vec<_>>().join(", ")
        };
        let next = match case.expected {
            Recovery::Waiting => "wait".to_string(),
            Recovery::Reopen { gap } => format!("reopen behind `Gap::{gap:?}`"),
        };
        table += &format!("| {} | {events} | {next} | {} |\n", case.name, spec_evidence::cell(case.evidence));
    }
    spec_evidence::assert_mirrored("farm recovery", &table);
}
