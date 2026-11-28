use std::time::Duration;

use super::*;
use crate::common::test_utils::helpers::test_notice;
use crate::messages::Notice;

const USHMDS_BROKEN: (i32, &str) = (2105, "HMDS data farm connection is broken:ushmds");
const CASHHMDS_BROKEN: (i32, &str) = (2105, "HMDS data farm connection is broken:cashhmds");
const USHMDS_OK: (i32, &str) = (2106, "HMDS data farm connection is OK:ushmds");
const CASHHMDS_OK: (i32, &str) = (2106, "HMDS data farm connection is OK:cashhmds");
const USHMDS_INACTIVE: (i32, &str) = (2107, "HMDS data farm connection is inactive but should be available upon demand.ushmds");
const JFARM_BROKEN: (i32, &str) = (2103, "Market data farm connection is broken:jfarm");
const RESTORED: (i32, &str) = (
    1102,
    "Connectivity between IBKR and Trader Workstation has been restored - data maintained. All data farms are connected: cashhmds; ushmds.",
);

struct Case {
    name: &'static str,
    /// Notices before the mark.
    before: &'static [(i32, &'static str)],
    /// Notices after it.
    after: &'static [(i32, &'static str)],
    expected: Option<FarmRecovery>,
}

/// Notice sequences from the outage runs, and how a wait begun between them ends.
const CASES: &[Case] = &[
    Case {
        name: "no farm broken: waits, only the deadline ends it",
        before: &[],
        after: &[],
        expected: None,
    },
    Case {
        name: "both HMDS farms broken: waits",
        before: &[USHMDS_BROKEN, CASHHMDS_BROKEN],
        after: &[],
        expected: None,
    },
    Case {
        name: "one of two HMDS farms back: still waits",
        before: &[USHMDS_BROKEN, CASHHMDS_BROKEN],
        after: &[USHMDS_OK],
        expected: None,
    },
    Case {
        name: "both HMDS farms back: recovered",
        before: &[USHMDS_BROKEN, CASHHMDS_BROKEN],
        after: &[USHMDS_OK, CASHHMDS_OK],
        expected: Some(FarmRecovery::Recovered),
    },
    Case {
        name: "OK before the mark: nothing down, waits",
        before: &[USHMDS_BROKEN, USHMDS_OK],
        after: &[],
        expected: None,
    },
    Case {
        name: "an inactive HMDS farm is not broken, but not confirmed back",
        before: &[USHMDS_BROKEN],
        after: &[USHMDS_INACTIVE],
        expected: Some(FarmRecovery::Unconfirmed),
    },
    Case {
        name: "inactive, then OK: recovered",
        before: &[USHMDS_BROKEN],
        after: &[USHMDS_INACTIVE, USHMDS_OK],
        expected: Some(FarmRecovery::Recovered),
    },
    Case {
        name: "an OK from another farm does not confirm an inactive one",
        before: &[USHMDS_BROKEN, CASHHMDS_BROKEN],
        after: &[USHMDS_INACTIVE, CASHHMDS_OK],
        expected: Some(FarmRecovery::Unconfirmed),
    },
    Case {
        name: "broken again after inactive: waits",
        before: &[USHMDS_BROKEN, USHMDS_INACTIVE, USHMDS_BROKEN],
        after: &[],
        expected: None,
    },
    Case {
        name: "1102 confirms an inactive farm",
        before: &[USHMDS_BROKEN, USHMDS_INACTIVE],
        after: &[RESTORED],
        expected: Some(FarmRecovery::Recovered),
    },
    Case {
        name: "1102 before the mark clears an inactive farm: nothing down, waits",
        before: &[USHMDS_BROKEN, USHMDS_INACTIVE, RESTORED],
        after: &[],
        expected: None,
    },
    Case {
        name: "a broken market data farm is ignored: nothing down, waits",
        before: &[JFARM_BROKEN],
        after: &[],
        expected: None,
    },
    Case {
        name: "nothing down at the mark, then a break and its OK: recovered",
        before: &[],
        after: &[USHMDS_BROKEN, USHMDS_OK],
        expected: Some(FarmRecovery::Recovered),
    },
    Case {
        name: "nothing down at the mark, then a break and inactive: unconfirmed",
        before: &[],
        after: &[USHMDS_BROKEN, USHMDS_INACTIVE],
        expected: Some(FarmRecovery::Unconfirmed),
    },
    Case {
        name: "1102 ends the wait though no OK came",
        before: &[USHMDS_BROKEN],
        after: &[RESTORED],
        expected: Some(FarmRecovery::Recovered),
    },
    Case {
        name: "1102 before the mark does not",
        before: &[USHMDS_BROKEN, RESTORED],
        after: &[],
        expected: None,
    },
];

/// A wait that should still be blocked is given this long.
const BLOCKED: Duration = Duration::from_millis(50);

fn feed(observe: impl Fn(&Notice), notices: &[(i32, &str)]) {
    for (code, message) in notices {
        observe(&test_notice(*code, *message));
    }
}

#[cfg(feature = "sync")]
mod sync_tests {
    use std::time::Instant;

    use super::*;
    use crate::transport::farm_watch::sync_impl::FarmWatch;

    #[test]
    fn wait_ends_per_notice_sequence() {
        for case in CASES {
            let watch = FarmWatch::default();
            feed(|n| watch.observe(n), case.before);
            let mark = watch.mark();
            feed(|n| watch.observe(n), case.after);

            let recovery = watch.wait(mark, Instant::now() + BLOCKED);
            assert_eq!(recovery, case.expected.unwrap_or(FarmRecovery::TimedOut), "{}", case.name);
        }
    }

    #[test]
    fn notice_wakes_a_blocked_waiter() {
        let watch = FarmWatch::default();
        feed(|n| watch.observe(n), &[USHMDS_BROKEN]);
        let mark = watch.mark();
        std::thread::scope(|scope| {
            let waiter = scope.spawn(|| watch.wait(mark, Instant::now() + Duration::from_secs(10)));
            std::thread::sleep(BLOCKED);
            assert!(!waiter.is_finished(), "returned while the farm was broken");
            feed(|n| watch.observe(n), &[USHMDS_OK]);
            assert_eq!(waiter.join().unwrap(), FarmRecovery::Recovered);
        });
    }

    #[test]
    fn reset_and_close_end_the_session() {
        for end in [FarmWatch::reset as fn(&FarmWatch), FarmWatch::close] {
            let watch = FarmWatch::default();
            feed(|n| watch.observe(n), &[USHMDS_BROKEN]);
            let mark = watch.mark();
            std::thread::scope(|scope| {
                let waiter = scope.spawn(|| watch.wait(mark, Instant::now() + Duration::from_secs(10)));
                std::thread::sleep(BLOCKED);
                end(&watch);
                assert_eq!(waiter.join().unwrap(), FarmRecovery::SessionEnded);
            });
        }
    }

    /// A request sent before the farms were confirmed back is not confirmed by
    /// the end of its session, although the end clears the broken farm.
    #[test]
    fn session_end_confirms_nothing() {
        for end in [FarmWatch::reset as fn(&FarmWatch), FarmWatch::close] {
            let watch = FarmWatch::default();
            feed(|n| watch.observe(n), &[USHMDS_BROKEN]);
            let mark = watch.mark();
            end(&watch);
            assert!(!watch.confirmed(mark));
        }
    }

    /// The new session starts with no farm broken.
    #[test]
    fn reset_clears_broken_farms() {
        let watch = FarmWatch::default();
        feed(|n| watch.observe(n), &[USHMDS_BROKEN]);
        watch.reset();
        let mark = watch.mark();
        assert!(!mark.farm_down());
        assert_eq!(watch.wait(mark, Instant::now()), FarmRecovery::TimedOut);
    }

    /// An OK after the farm went inactive confirms it and wakes the signal;
    /// an OK from a farm never broken records that farm, which wakes the
    /// signal, but confirms nothing.
    #[test]
    fn confirmed_after_inactive_farm_reports_ok() {
        let watch = FarmWatch::default();
        feed(|n| watch.observe(n), &[USHMDS_BROKEN, USHMDS_INACTIVE]);
        let mark = watch.mark();
        let signal = watch.signal();

        feed(|n| watch.observe(n), &[CASHHMDS_OK]);
        let after_other_ok = (watch.confirmed(mark), signal.receiver().try_recv().is_ok());
        feed(|n| watch.observe(n), &[USHMDS_OK]);
        let after_ok = (watch.confirmed(mark), signal.receiver().try_recv().is_ok());

        assert_eq!(after_other_ok, (false, true));
        assert_eq!(after_ok, (true, true));
    }
}

#[cfg(feature = "async")]
mod async_tests {
    use tokio::time::Instant;

    use super::*;
    use crate::transport::farm_watch::async_impl::FarmWatch;

    #[tokio::test]
    async fn wait_ends_per_notice_sequence() {
        for case in CASES {
            let watch = FarmWatch::default();
            feed(|n| watch.observe(n), case.before);
            let mark = watch.mark();
            feed(|n| watch.observe(n), case.after);

            let recovery = watch.wait(mark, Instant::now() + BLOCKED).await;
            assert_eq!(recovery, case.expected.unwrap_or(FarmRecovery::TimedOut), "{}", case.name);
        }
    }

    #[tokio::test]
    async fn notice_wakes_a_blocked_waiter() {
        let watch = FarmWatch::default();
        feed(|n| watch.observe(n), &[USHMDS_BROKEN]);
        let mark = watch.mark();
        let waiter = watch.wait(mark, Instant::now() + Duration::from_secs(10));
        tokio::pin!(waiter);
        assert!(
            tokio::time::timeout(BLOCKED, &mut waiter).await.is_err(),
            "returned while the farm was broken"
        );
        feed(|n| watch.observe(n), &[USHMDS_OK]);
        assert_eq!(waiter.await, FarmRecovery::Recovered);
    }

    #[tokio::test]
    async fn reset_and_close_end_the_session() {
        for end in [FarmWatch::reset as fn(&FarmWatch), FarmWatch::close] {
            let watch = FarmWatch::default();
            feed(|n| watch.observe(n), &[USHMDS_BROKEN]);
            let mark = watch.mark();
            let waiter = watch.wait(mark, Instant::now() + Duration::from_secs(10));
            tokio::pin!(waiter);
            assert!(tokio::time::timeout(BLOCKED, &mut waiter).await.is_err());
            end(&watch);
            assert_eq!(waiter.await, FarmRecovery::SessionEnded);
        }
    }

    /// A request sent before the farms were confirmed back is not confirmed by
    /// the end of its session, although the end clears the broken farm.
    #[tokio::test]
    async fn session_end_confirms_nothing() {
        for end in [FarmWatch::reset as fn(&FarmWatch), FarmWatch::close] {
            let watch = FarmWatch::default();
            feed(|n| watch.observe(n), &[USHMDS_BROKEN]);
            let confirmed = watch.confirmed(watch.mark());
            tokio::pin!(confirmed);
            end(&watch);
            assert!(
                tokio::time::timeout(BLOCKED, &mut confirmed).await.is_err(),
                "resolved on the session end"
            );
        }
    }

    #[tokio::test]
    async fn reset_clears_broken_farms() {
        let watch = FarmWatch::default();
        feed(|n| watch.observe(n), &[USHMDS_BROKEN]);
        watch.reset();
        let mark = watch.mark();
        assert!(!mark.farm_down());
        assert_eq!(watch.wait(mark, Instant::now()).await, FarmRecovery::TimedOut);
    }

    /// Resolves once the inactive farm reports OK, not on another farm's OK.
    #[tokio::test]
    async fn confirmed_after_inactive_farm_reports_ok() {
        let watch = FarmWatch::default();
        feed(|n| watch.observe(n), &[USHMDS_BROKEN, USHMDS_INACTIVE]);
        let confirmed = watch.confirmed(watch.mark());
        tokio::pin!(confirmed);

        feed(|n| watch.observe(n), &[CASHHMDS_OK]);
        let after_other_ok = tokio::time::timeout(BLOCKED, &mut confirmed).await.is_err();
        feed(|n| watch.observe(n), &[USHMDS_OK]);

        assert!(after_other_ok, "resolved on an OK from a farm never broken");
        assert!(tokio::time::timeout(BLOCKED, confirmed).await.is_ok(), "did not resolve on the OK");
    }

    /// A waiter dropped mid-wait leaves no receiver behind.
    #[tokio::test]
    async fn dropped_waiter_leaves_nothing() {
        let watch = FarmWatch::default();
        feed(|n| watch.observe(n), &[USHMDS_BROKEN]);
        let mut waiter = Box::pin(watch.wait(watch.mark(), Instant::now() + Duration::from_secs(10)));
        assert!(tokio::time::timeout(BLOCKED, &mut waiter).await.is_err());
        assert_eq!(watch.waiters(), 1);
        drop(waiter);
        assert_eq!(watch.waiters(), 0);
    }
}

/// The farm wait's rules as tables: what the link state at a mark and now
/// says to a resubscribing stream. Every reachable combination runs through
/// `confirmed` and `recovery`, and each must be one row of each table, whose
/// answer is compared.
mod wait_tables {
    use std::time::Instant;

    use super::super::{FarmRecovery, LinkMachine};
    use crate::common::test_utils::spec_evidence;
    use crate::messages::{ConnectivityStatus, DataFarm, DataFarmKind};
    use crate::transport::link_state::LinkEvent;

    /// A historical-data farm's state: not down, reporting broken, or down
    /// after going inactive when broken.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Down {
        Clear,
        Broken,
        InactiveAfterBreak,
    }

    /// What restored the link after the mark.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Restored {
        No,
        By1102,
        By1101,
    }

    /// Whether the session ended after the mark.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Ended {
        No,
        TransportLost,
        Closed,
    }

    #[derive(Clone, Copy, Debug)]
    struct Input {
        at_mark: Down,
        broke_since: bool,
        now: Down,
        restored: Restored,
        ended: Ended,
    }

    const DOWNS: &[Down] = &[Down::Clear, Down::Broken, Down::InactiveAfterBreak];
    const RESTOREDS: &[Restored] = &[Restored::No, Restored::By1102, Restored::By1101];
    const ENDEDS: &[Ended] = &[Ended::No, Ended::TransportLost, Ended::Closed];
    const BOOLS: &[bool] = &[false, true];
    const DOWN_SINCE_MARK: &[Down] = &[Down::Broken, Down::InactiveAfterBreak];

    const OUTAGE: &str = "protocol.md#internet-outage-notices-and-timing";
    const OUTAGE_STREAMS: &str = "market-data.md#streams-across-an-internet-outage";
    const RESTART: &str = "protocol.md#tws-restart-and-reconnect";
    const HMDS_INACTIVE_AFTER_BREAK: &str = "ASSUMED: 2107 on a historical-data farm that reported broken";
    const NO_FARM_DOWN_AT_10182: &str = "ASSUMED: a 10182 with no historical-data farm reported down";
    const RESTORED_WHILE_BROKEN: &str = "ASSUMED: a 1101 or 1102 while a historical-data farm still reports broken";

    /// Every reachable input: a farm reports broken now only if it did at the
    /// mark or broke since, and is down after a break only if it was down at the
    /// mark or broke since. A transport loss forgets every farm, so after one
    /// the farm is not down.
    fn inputs() -> Vec<Input> {
        let mut inputs = Vec::new();
        for &at_mark in DOWNS {
            for &broke_since in BOOLS {
                for &now in DOWNS {
                    for &restored in RESTOREDS {
                        for &ended in ENDEDS {
                            let reachable = match now {
                                Down::Clear => true,
                                Down::Broken => at_mark == Down::Broken || broke_since,
                                Down::InactiveAfterBreak => at_mark != Down::Clear || broke_since,
                            } && (ended != Ended::TransportLost || now == Down::Clear);
                            if reachable {
                                inputs.push(Input {
                                    at_mark,
                                    broke_since,
                                    now,
                                    restored,
                                    ended,
                                });
                            }
                        }
                    }
                }
            }
        }
        inputs
    }

    fn with_farm(machine: &mut LinkMachine, down: Down) {
        machine.state.farms.retain(|farm| farm.kind != DataFarmKind::HistoricalData);
        machine.unconfirmed.clear();
        let status = match down {
            Down::Clear => ConnectivityStatus::Ok,
            Down::Broken => ConnectivityStatus::Broken,
            Down::InactiveAfterBreak => ConnectivityStatus::Inactive,
        };
        machine.state.farms.push(DataFarm {
            kind: DataFarmKind::HistoricalData,
            status,
            name: Some("ushmds".to_string()),
        });
        if down == Down::InactiveAfterBreak {
            machine.unconfirmed.push(Some("ushmds".to_string()));
        }
    }

    /// The machine at the mark, and the mark, and the machine now.
    fn machines(input: Input) -> (super::super::FarmMark, LinkMachine) {
        let mut machine = LinkMachine::new(Instant::now());
        with_farm(&mut machine, input.at_mark);
        let mark = machine.mark();
        with_farm(&mut machine, input.now);
        machine.hmds_breaks += u64::from(input.broke_since);
        if input.restored != Restored::No {
            machine.state.epoch += 1;
        }
        if input.restored == Restored::By1101 {
            machine.state.data_losses += 1;
        }
        match input.ended {
            Ended::No => {}
            Ended::TransportLost => {
                machine.step(LinkEvent::TransportLost, Instant::now());
            }
            Ended::Closed => {
                machine.step(LinkEvent::Closed, Instant::now());
            }
        }
        (mark, machine)
    }

    /// A row of one table: the inputs it covers, its answer and evidence.
    struct Row<A: 'static> {
        at_mark: &'static [Down],
        broke_since: &'static [bool],
        now: &'static [Down],
        restored: &'static [Restored],
        ended: &'static [Ended],
        answer: A,
        evidence: &'static [&'static str],
    }

    impl<A> Row<A> {
        fn covers(&self, input: &Input) -> bool {
            self.at_mark.contains(&input.at_mark)
                && self.broke_since.contains(&input.broke_since)
                && self.now.contains(&input.now)
                && self.restored.contains(&input.restored)
                && self.ended.contains(&input.ended)
        }
    }

    /// Whether TWS confirmed the historical-data farms back (`confirmed`):
    /// what wakes an unconfirmed read, and what ends a farm wait as Recovered.
    const CONFIRMED: &[Row<bool>] = &[
        Row {
            at_mark: DOWNS,
            broke_since: BOOLS,
            now: DOWNS,
            restored: RESTOREDS,
            ended: &[Ended::TransportLost],
            answer: false,
            evidence: &[RESTART],
        },
        Row {
            at_mark: DOWNS,
            broke_since: BOOLS,
            now: DOWNS,
            restored: RESTOREDS,
            ended: &[Ended::Closed],
            answer: false,
            evidence: &["LIBRARY: the client shut down; its requests are gone"],
        },
        Row {
            at_mark: DOWNS,
            broke_since: BOOLS,
            now: DOWNS,
            restored: &[Restored::By1102, Restored::By1101],
            ended: &[Ended::No],
            answer: true,
            evidence: &[OUTAGE, RESTORED_WHILE_BROKEN],
        },
        Row {
            at_mark: DOWN_SINCE_MARK,
            broke_since: BOOLS,
            now: &[Down::Clear],
            restored: &[Restored::No],
            ended: &[Ended::No],
            answer: true,
            evidence: &[OUTAGE_STREAMS],
        },
        Row {
            at_mark: &[Down::Clear],
            broke_since: &[true],
            now: &[Down::Clear],
            restored: &[Restored::No],
            ended: &[Ended::No],
            answer: true,
            evidence: &[OUTAGE_STREAMS],
        },
        Row {
            at_mark: &[Down::Clear],
            broke_since: &[false],
            now: &[Down::Clear],
            restored: &[Restored::No],
            ended: &[Ended::No],
            answer: false,
            evidence: &[NO_FARM_DOWN_AT_10182],
        },
        Row {
            at_mark: DOWNS,
            broke_since: BOOLS,
            now: &[Down::Broken],
            restored: &[Restored::No],
            ended: &[Ended::No],
            answer: false,
            evidence: &[OUTAGE_STREAMS],
        },
        Row {
            at_mark: DOWNS,
            broke_since: BOOLS,
            now: &[Down::InactiveAfterBreak],
            restored: &[Restored::No],
            ended: &[Ended::No],
            answer: false,
            evidence: &[HMDS_INACTIVE_AFTER_BREAK],
        },
    ];

    /// How a farm wait ends (`recovery`); `None` keeps waiting until its
    /// deadline. The session ending comes first, then a confirmation.
    const RECOVERY: &[Row<Option<FarmRecovery>>] = &[
        Row {
            at_mark: DOWNS,
            broke_since: BOOLS,
            now: DOWNS,
            restored: RESTOREDS,
            ended: &[Ended::TransportLost],
            answer: Some(FarmRecovery::SessionEnded),
            evidence: &[RESTART],
        },
        Row {
            at_mark: DOWNS,
            broke_since: BOOLS,
            now: DOWNS,
            restored: RESTOREDS,
            ended: &[Ended::Closed],
            answer: Some(FarmRecovery::SessionEnded),
            evidence: &["LIBRARY: the client shut down"],
        },
        Row {
            at_mark: DOWNS,
            broke_since: BOOLS,
            now: DOWNS,
            restored: &[Restored::By1102, Restored::By1101],
            ended: &[Ended::No],
            answer: Some(FarmRecovery::Recovered),
            evidence: &[OUTAGE, RESTORED_WHILE_BROKEN],
        },
        Row {
            at_mark: DOWN_SINCE_MARK,
            broke_since: BOOLS,
            now: &[Down::Clear],
            restored: &[Restored::No],
            ended: &[Ended::No],
            answer: Some(FarmRecovery::Recovered),
            evidence: &[OUTAGE_STREAMS],
        },
        Row {
            at_mark: &[Down::Clear],
            broke_since: &[true],
            now: &[Down::Clear],
            restored: &[Restored::No],
            ended: &[Ended::No],
            answer: Some(FarmRecovery::Recovered),
            evidence: &[OUTAGE_STREAMS],
        },
        Row {
            at_mark: DOWNS,
            broke_since: BOOLS,
            now: &[Down::InactiveAfterBreak],
            restored: &[Restored::No],
            ended: &[Ended::No],
            answer: Some(FarmRecovery::Unconfirmed),
            evidence: &[HMDS_INACTIVE_AFTER_BREAK],
        },
        Row {
            at_mark: DOWNS,
            broke_since: BOOLS,
            now: &[Down::Broken],
            restored: &[Restored::No],
            ended: &[Ended::No],
            answer: None,
            evidence: &[OUTAGE_STREAMS],
        },
        Row {
            at_mark: &[Down::Clear],
            broke_since: &[false],
            now: &[Down::Clear],
            restored: &[Restored::No],
            ended: &[Ended::No],
            answer: None,
            evidence: &[NO_FARM_DOWN_AT_10182],
        },
    ];

    fn row<'a, A>(table: &'a [Row<A>], input: &Input, name: &str) -> &'a Row<A> {
        let rows: Vec<&Row<A>> = table.iter().filter(|row| row.covers(input)).collect();
        assert_eq!(rows.len(), 1, "{name}: {input:?}: {} rows", rows.len());
        rows[0]
    }

    #[test]
    fn every_reachable_input_is_one_row_of_each_table() {
        let inputs = inputs();
        for input in &inputs {
            let (mark, machine) = machines(*input);
            assert_eq!(machine.confirmed(mark), row(CONFIRMED, input, "confirmed").answer, "{input:?}");
            assert_eq!(machine.recovery(mark), row(RECOVERY, input, "recovery").answer, "{input:?}");
        }
        // 3 x 2 x 3 farm states, less the unreachable 3 (broken now from
        // clear or down-after-break with no break since, and down-after-break
        // from clear with none), times 3 restorations: 45 with the session
        // going on, 45 after a close, and after a transport loss only the 6
        // with the farm not down now, so 18.
        assert_eq!(inputs.len(), 45 + 45 + 6 * 3, "reachable inputs");
    }

    #[test]
    fn rows_cite_evidence() {
        for (name, evidence) in CONFIRMED
            .iter()
            .map(|row| ("confirmed", row.evidence))
            .chain(RECOVERY.iter().map(|row| ("recovery", row.evidence)))
        {
            spec_evidence::check(name, evidence);
        }
    }

    /// `items` by `name`, or `any` when they are every value of `all`.
    fn names<T: Copy>(items: &[T], all: &[T], name: impl Fn(T) -> &'static str) -> String {
        if items.len() == all.len() {
            return "any".to_string();
        }
        items.iter().map(|&item| name(item)).collect::<Vec<_>>().join(", ")
    }

    fn down_name(down: Down) -> &'static str {
        match down {
            Down::Clear => "not down",
            Down::Broken => "broken",
            Down::InactiveAfterBreak => "inactive after broken",
        }
    }

    fn yes_no(answer: bool) -> &'static str {
        if answer {
            "yes"
        } else {
            "no"
        }
    }

    fn restored_name(restored: Restored) -> &'static str {
        match restored {
            Restored::No => "no",
            Restored::By1102 => "1102",
            Restored::By1101 => "1101",
        }
    }

    fn ended_name(ended: Ended) -> &'static str {
        match ended {
            Ended::No => "no",
            Ended::TransportLost => "connection lost",
            Ended::Closed => "client closed",
        }
    }

    fn render<A>(title: &str, table: &[Row<A>], answer: impl Fn(&A) -> &'static str) -> String {
        let mut out = format!(
            "| Historical farm at the mark | Broke since | Now | Restored since | Session ended | {title} | Evidence |\n| --- | --- | --- | --- | --- | --- | --- |\n"
        );
        for row in table {
            out += &format!(
                "| {} | {} | {} | {} | {} | {} | {} |\n",
                names(row.at_mark, DOWNS, down_name),
                names(row.broke_since, BOOLS, yes_no),
                names(row.now, DOWNS, down_name),
                names(row.restored, RESTOREDS, restored_name),
                names(row.ended, ENDEDS, ended_name),
                answer(&row.answer),
                spec_evidence::cell(row.evidence)
            );
        }
        out
    }

    #[test]
    fn docs_mirror_the_tables() {
        spec_evidence::assert_mirrored("confirmed", &render("Confirmed", CONFIRMED, |answer| yes_no(*answer)));
        let ends = |answer: &Option<FarmRecovery>| match answer {
            Some(FarmRecovery::Recovered) => "confirmed",
            Some(FarmRecovery::Unconfirmed) => "farm inactive",
            Some(FarmRecovery::SessionEnded) => "session ended",
            Some(FarmRecovery::TimedOut) => "timed out",
            None => "keeps waiting until its deadline",
        };
        spec_evidence::assert_mirrored("farm wait", &render("Farm wait ends", RECOVERY, ends));
    }
}
