use super::*;
use crate::common::test_utils::helpers::test_notice;

fn notice(code: i32, message: &str) -> NoticeEvent {
    NoticeEvent::Notice(test_notice(code, message))
}

fn hmds_broken(farm: &str) -> NoticeEvent {
    notice(2105, &format!("HMDS data farm connection is broken:{farm}"))
}

fn hmds_ok(farm: &str) -> NoticeEvent {
    notice(2106, &format!("HMDS data farm connection is OK:{farm}"))
}

fn hmds_inactive(farm: &str) -> NoticeEvent {
    notice(
        2107,
        &format!("HMDS data farm connection is inactive but should be available upon demand.{farm}"),
    )
}

struct Case {
    name: &'static str,
    events: Vec<NoticeEvent>,
    expected: Recovery,
    /// Why TWS answers a reopen then, or would not answer one yet.
    evidence: &'static [&'static str],
}

const WAITING: Recovery = Recovery::Waiting;
const REOPEN: Recovery = Recovery::Reopen { gap: Gap::LiveUpdatesLost };

fn cases() -> Vec<Case> {
    vec![
        Case {
            name: "nothing seen",
            events: vec![],
            expected: WAITING,
            evidence: &["market-data.md#historical-requests-sent-during-an-internet-cut-are-held"],
        },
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
            events: vec![hmds_broken("cashhmds"), notice(1102, "Connectivity restored - data maintained.")],
            expected: REOPEN,
            evidence: &[
                "market-data.md#historical-requests-sent-during-an-internet-cut-are-held",
                "protocol.md#internet-cut-restore-notices-and-which-streams-resume",
            ],
        },
        Case {
            name: "1101",
            events: vec![hmds_broken("cashhmds"), notice(1101, "Connectivity restored - data lost.")],
            expected: REOPEN,
            evidence: &["ASSUMED: Keep-up-to-date bars ended by 10182, then a 1101"],
        },
        Case {
            name: "an earlier recovery does not cover a later break",
            events: vec![hmds_broken("euhmds"), hmds_ok("euhmds"), hmds_broken("cashhmds")],
            expected: WAITING,
            evidence: &["LIBRARY: only a recovery after the last break counts"],
        },
        Case {
            name: "an earlier recovery does not survive a later 1100",
            events: vec![hmds_ok("euhmds"), notice(1100, "Connectivity between IB and TWS has been lost.")],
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
            name: "notices dropped: the recovery may have been one of them",
            events: vec![hmds_broken("cashhmds"), NoticeEvent::Gap(Gap::Lagged { skipped: 3 })],
            expected: REOPEN,
            evidence: &["market-data.md#historical-requests-sent-during-an-internet-cut-are-held"],
        },
        Case {
            name: "reconnected: reopen with a gap",
            events: vec![hmds_broken("cashhmds"), NoticeEvent::Gap(Gap::Reconnected)],
            expected: Recovery::Reopen { gap: Gap::Reconnected },
            evidence: &["LIBRARY: the request died with the old session"],
        },
    ]
}

#[test]
fn recovery_waits_for_tws_to_report_one() {
    for case in cases() {
        let mut recovery = FarmRecovery::default();
        for event in &case.events {
            recovery.observe(event);
        }
        assert_eq!(recovery.recovery(), case.expected, "{}", case.name);
    }
}

#[test]
fn rows_cite_evidence() {
    use crate::common::test_utils::spec_evidence;

    for case in cases() {
        spec_evidence::check(case.name, case.evidence);
    }
}

fn shown(event: &NoticeEvent) -> String {
    match event {
        NoticeEvent::Notice(notice) => match notice.data_farm().and_then(|farm| farm.name) {
            Some(farm) => format!("{} {farm}", notice.code),
            None => notice.code.to_string(),
        },
        NoticeEvent::Gap(gap) => format!("`Gap::{gap:?}`"),
        NoticeEvent::DroppedFrame(_) => "dropped frame".to_string(),
    }
}

#[test]
fn docs_mirror_the_farm_recovery_table() {
    use crate::common::test_utils::spec_evidence;

    let mut table = String::from("| Case | Notices since the request was opened | Next | Evidence |\n| --- | --- | --- | --- |\n");
    for case in cases() {
        let notices = if case.events.is_empty() {
            "none".to_string()
        } else {
            case.events.iter().map(shown).collect::<Vec<_>>().join(", ")
        };
        let next = match case.expected {
            Recovery::Waiting => "wait".to_string(),
            Recovery::Reopen { gap } => format!("reopen behind `Gap::{gap:?}`"),
        };
        table += &format!("| {} | {notices} | {next} | {} |\n", case.name, spec_evidence::cell(case.evidence));
    }
    spec_evidence::assert_mirrored("farm recovery", &table);
}
