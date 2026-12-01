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
}

const WAITING: Recovery = Recovery::Waiting;
const REOPEN: Recovery = Recovery::Reopen { gap: Gap::LiveUpdatesLost };

#[test]
fn recovery_waits_for_tws_to_report_one() {
    let cases = [
        Case {
            name: "nothing seen",
            events: vec![],
            expected: WAITING,
        },
        Case {
            name: "farm broke, nothing since",
            events: vec![hmds_broken("cashhmds")],
            expected: WAITING,
        },
        Case {
            name: "farm broke and came back",
            events: vec![hmds_broken("cashhmds"), hmds_ok("cashhmds")],
            expected: REOPEN,
        },
        Case {
            name: "one of two broken farms back",
            events: vec![hmds_broken("cashhmds"), hmds_broken("ushmds"), hmds_ok("ushmds")],
            expected: WAITING,
        },
        Case {
            name: "both broken farms back",
            events: vec![hmds_broken("cashhmds"), hmds_broken("ushmds"), hmds_ok("ushmds"), hmds_ok("cashhmds")],
            expected: REOPEN,
        },
        Case {
            name: "broken farm went inactive (available on demand)",
            events: vec![hmds_broken("cashhmds"), hmds_inactive("cashhmds")],
            expected: REOPEN,
        },
        Case {
            name: "1102 while a farm is still broken (TWS holds the new request until it returns)",
            events: vec![hmds_broken("cashhmds"), notice(1102, "Connectivity restored - data maintained.")],
            expected: REOPEN,
        },
        Case {
            name: "1101",
            events: vec![hmds_broken("cashhmds"), notice(1101, "Connectivity restored - data lost.")],
            expected: REOPEN,
        },
        Case {
            name: "an earlier recovery does not cover a later break",
            events: vec![hmds_broken("euhmds"), hmds_ok("euhmds"), hmds_broken("cashhmds")],
            expected: WAITING,
        },
        Case {
            name: "an earlier recovery does not survive a later 1100",
            events: vec![hmds_ok("euhmds"), notice(1100, "Connectivity between IB and TWS has been lost.")],
            expected: WAITING,
        },
        Case {
            name: "a market data farm's OK is not an HMDS recovery",
            events: vec![hmds_broken("cashhmds"), notice(2104, "Market data farm connection is OK:cashfarm")],
            expected: WAITING,
        },
        Case {
            name: "notices dropped: the recovery may have been one of them",
            events: vec![hmds_broken("cashhmds"), NoticeEvent::Gap(Gap::Lagged { skipped: 3 })],
            expected: REOPEN,
        },
        Case {
            name: "reconnected: reopen with a gap",
            events: vec![hmds_broken("cashhmds"), NoticeEvent::Gap(Gap::Reconnected)],
            expected: Recovery::Reopen { gap: Gap::Reconnected },
        },
    ];
    for case in cases {
        let mut recovery = FarmRecovery::default();
        for event in &case.events {
            recovery.observe(event);
        }
        assert_eq!(recovery.recovery(), case.expected, "{}", case.name);
    }
}
