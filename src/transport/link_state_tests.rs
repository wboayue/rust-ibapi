//! The transition tables of [`LinkMachine::step`], in two parts that do not
//! depend on each other: the link table (TWS's link and the counters, by link
//! and event) and the farm table (a farm's status, by farm kind, its status
//! and a farm notice). Each test runs every reachable input through `step`,
//! and fails when an input has no row or more than one, or when the machine
//! after the step, or the spec gaps logged, differ from the row's outcome.
//! Which farm states and notices a kind has comes from `FARM_CODES`.

use std::time::{Duration, Instant};

use super::*;
use crate::common::test_utils::helpers::test_notice;
use crate::common::test_utils::spec_evidence;
use crate::messages::{ConnectivityStatus, DataFarmKind, FARM_CODES};

use ConnectivityStatus::{Broken, Connecting, Inactive, Ok};

const OUTAGE: &str = "protocol.md#internet-cut-restore-notices-and-which-streams-resume";
const FARM_NOTICES: &str = "protocol.md#data-farm-notices";
const RESTART: &str = "protocol.md#tws-restart-and-reconnect";
const OUTAGE_ENDS_IN_1101: &str = "ASSUMED: an outage that ends in 1101";
const CONNECT_DURING_OUTAGE: &str = "protocol.md#a-session-that-connects-during-an-internet-outage";
const RESTORED_WITHOUT_LOSS: &str = "ASSUMED: a 1101 or 1102 with no 1100 before it on the session";
const SOCKET_DROPS_IN_OUTAGE: &str = "ASSUMED: an outage that drops the API socket";
const HMDS_INACTIVE: &str = "ASSUMED: a broken HMDS farm that goes inactive (2107) instead of OK";
const FARM_SEQUENCES: &str = "ASSUMED: record every data-farm notice through outages and TWS restarts";
const PORT_RESET: &str = "ASSUMED: a 1300 during an outage or a TWS restart";
const REPORTED_THEN_2110: &str = "ASSUMED: a 2110 on a session whose link a notice already reported";

/// How long before the step the state was entered.
const BEFORE: Duration = Duration::from_secs(30);

// ---------------------------------------------------------------- link table

/// TWS's link before the step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum L {
    Up,
    Lost,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum On {
    Lost1100,
    DataLost1101,
    Restored1102,
    PortReset1300,
    ServerBroken2110,
    OtherNotice,
    FarmNotice,
    TransportUp,
    TransportLost,
}

/// The link after the step: as before, or set, `since` the step's time.
#[derive(Clone, Copy, Debug)]
enum To {
    Keep,
    Up,
    LostNow,
    UnknownNow,
}

/// The farms after the step.
#[derive(Clone, Copy, Debug)]
enum Farms {
    Keep,
    /// Every farm is forgotten.
    Clear,
    /// The farm table decides.
    Table,
}

/// A link row's outcome. `counts` add to `epoch`, `data_losses`,
/// `session`, and the restored-outage count. `reset_outages`
/// advances the socket generation and clears its count.
#[derive(Clone, Copy)]
struct Then {
    to: To,
    farms: Farms,
    counts: [u64; 4],
    reset_outages: bool,
    gap: bool,
}

const NOTHING: Then = Then {
    to: To::Keep,
    farms: Farms::Keep,
    counts: [0, 0, 0, 0],
    reset_outages: false,
    gap: false,
};

const NEW_SESSION: Then = Then {
    to: To::UnknownNow,
    farms: Farms::Clear,
    reset_outages: true,
    ..NOTHING
};

struct LinkRow {
    links: &'static [L],
    on: &'static [On],
    then: Then,
    evidence: &'static [&'static str],
}

const LINKS: &[L] = &[L::Up, L::Lost, L::Unknown];
const EVENTS: &[On] = &[
    On::Lost1100,
    On::DataLost1101,
    On::Restored1102,
    On::PortReset1300,
    On::ServerBroken2110,
    On::OtherNotice,
    On::FarmNotice,
    On::TransportUp,
    On::TransportLost,
];

const LINK_ROWS: &[LinkRow] = &[
    LinkRow {
        links: &[L::Up],
        on: &[On::Lost1100],
        then: Then { to: To::LostNow, ..NOTHING },
        evidence: &[OUTAGE],
    },
    LinkRow {
        links: &[L::Unknown],
        on: &[On::Lost1100],
        then: Then { to: To::LostNow, ..NOTHING },
        evidence: &[OUTAGE],
    },
    LinkRow {
        links: &[L::Lost],
        on: &[On::Lost1100],
        then: NOTHING,
        evidence: &[OUTAGE],
    },
    LinkRow {
        links: &[L::Lost],
        on: &[On::Restored1102],
        then: Then {
            to: To::Up,
            counts: [1, 0, 0, 1],
            ..NOTHING
        },
        evidence: &[OUTAGE],
    },
    LinkRow {
        links: &[L::Unknown],
        on: &[On::Restored1102],
        then: Then {
            to: To::Up,
            counts: [1, 0, 0, 0],
            ..NOTHING
        },
        evidence: &[RESTORED_WITHOUT_LOSS],
    },
    LinkRow {
        links: &[L::Up],
        on: &[On::Restored1102],
        then: Then {
            counts: [1, 0, 0, 0],
            gap: true,
            ..NOTHING
        },
        evidence: &[RESTORED_WITHOUT_LOSS],
    },
    LinkRow {
        links: &[L::Lost],
        on: &[On::DataLost1101],
        then: Then {
            to: To::Up,
            counts: [1, 1, 0, 1],
            ..NOTHING
        },
        evidence: &[OUTAGE, OUTAGE_ENDS_IN_1101],
    },
    LinkRow {
        links: &[L::Unknown],
        on: &[On::DataLost1101],
        then: Then {
            to: To::Up,
            counts: [1, 1, 0, 0],
            ..NOTHING
        },
        evidence: &[OUTAGE_ENDS_IN_1101, RESTORED_WITHOUT_LOSS],
    },
    LinkRow {
        links: &[L::Up],
        on: &[On::DataLost1101],
        then: Then {
            counts: [1, 1, 0, 0],
            gap: true,
            ..NOTHING
        },
        evidence: &[OUTAGE, OUTAGE_ENDS_IN_1101, RESTORED_WITHOUT_LOSS],
    },
    LinkRow {
        links: &[L::Unknown],
        on: &[On::ServerBroken2110],
        then: Then { to: To::LostNow, ..NOTHING },
        evidence: &[CONNECT_DURING_OUTAGE],
    },
    LinkRow {
        links: &[L::Lost],
        on: &[On::ServerBroken2110],
        then: NOTHING,
        evidence: &[REPORTED_THEN_2110],
    },
    LinkRow {
        links: &[L::Up],
        on: &[On::ServerBroken2110],
        then: Then {
            to: To::LostNow,
            gap: true,
            ..NOTHING
        },
        evidence: &[REPORTED_THEN_2110],
    },
    LinkRow {
        links: LINKS,
        on: &[On::PortReset1300],
        then: NOTHING,
        evidence: &[OUTAGE, PORT_RESET],
    },
    LinkRow {
        links: LINKS,
        on: &[On::OtherNotice],
        then: NOTHING,
        evidence: &["LIBRARY: the machine reads 1100, 1101, 1102, 2110 and the farm codes only"],
    },
    LinkRow {
        links: LINKS,
        on: &[On::FarmNotice],
        then: Then {
            farms: Farms::Table,
            ..NOTHING
        },
        evidence: &["LIBRARY: a farm notice changes only its farm's status; see the farm table"],
    },
    LinkRow {
        links: &[L::Up, L::Unknown],
        on: &[On::TransportLost],
        then: Then {
            counts: [0, 0, 1, 0],
            ..NEW_SESSION
        },
        evidence: &[RESTART],
    },
    LinkRow {
        links: &[L::Lost],
        on: &[On::TransportLost],
        then: Then {
            counts: [0, 0, 1, 0],
            ..NEW_SESSION
        },
        evidence: &[OUTAGE, SOCKET_DROPS_IN_OUTAGE],
    },
    LinkRow {
        links: &[L::Unknown],
        on: &[On::TransportUp],
        then: NEW_SESSION,
        evidence: &[RESTART],
    },
    LinkRow {
        links: &[L::Up, L::Lost],
        on: &[On::TransportUp],
        then: NEW_SESSION,
        evidence: &["LIBRARY: a connect or reconnect attempt failed in its handshake after TWS sent notices, and the next attempt opens a socket"],
    },
];

/// The farm the link table's machine holds before the step.
fn usfarm(status: ConnectivityStatus) -> DataFarm {
    DataFarm {
        kind: DataFarmKind::MarketData,
        status,
        name: Some("usfarm".to_string()),
    }
}

/// A machine in `link`, entered [`BEFORE`] `then`, holding an OK usfarm, with
/// nonzero counters.
fn link_machine(link: L, then: Instant) -> LinkMachine {
    let mut machine = LinkMachine::new(then - BEFORE);
    machine.state.tws = match link {
        L::Up => TwsLink::Up,
        L::Lost => TwsLink::Lost { since: then - BEFORE },
        L::Unknown => TwsLink::Unknown { since: then - BEFORE },
    };
    machine.state.farms.push(usfarm(Ok));
    machine.state.epoch = 3;
    machine.state.data_losses = 1;
    machine.state.session = 2;
    machine.restored_outages = RestoredOutages { session: 4, count: 2 };
    machine
}

/// The notice for `on`, `None` for a transport event.
fn link_notice(on: On) -> Option<Notice> {
    Some(match on {
        On::Lost1100 => test_notice(1100, "Connectivity between IBKR and Trader Workstation has been lost."),
        On::DataLost1101 => test_notice(1101, "Connectivity between IBKR and Trader Workstation has been restored - data lost."),
        On::Restored1102 => test_notice(
            1102,
            "Connectivity between IBKR and Trader Workstation has been restored - data maintained. All data farms are connected: usfarm; ushmds.",
        ),
        On::PortReset1300 => test_notice(1300, "TWS socket port has been reset and this connection is being dropped."),
        On::ServerBroken2110 => test_notice(
            2110,
            "Connectivity between Trader Workstation and server is broken. It will be restored automatically.",
        ),
        On::OtherNotice => test_notice(2151, "Positions info is not available yet."),
        On::FarmNotice => test_notice(2103, "Market data farm connection is broken:usfarm"),
        On::TransportUp | On::TransportLost => return None,
    })
}

#[test]
fn every_link_input_is_one_row() {
    let then = Instant::now();
    take_gaps();
    for &link in LINKS {
        for &on in EVENTS {
            let rows: Vec<&LinkRow> = LINK_ROWS.iter().filter(|row| row.links.contains(&link) && row.on.contains(&on)).collect();
            assert_eq!(rows.len(), 1, "{link:?}, {on:?}: {} rows", rows.len());
            let t = rows[0].then;

            let mut actual = link_machine(link, then);
            let notice = link_notice(on);
            let event = match on {
                On::TransportUp => LinkEvent::TransportUp,
                On::TransportLost => LinkEvent::TransportLost {
                    session: actual.state.session + 1,
                },
                _ => LinkEvent::Notice(notice.as_ref().expect("a notice")),
            };
            actual.step(event, then);

            let mut expected = link_machine(link, then);
            let before = expected.state.tws;
            match t.to {
                To::Keep => {}
                To::Up => expected.state.tws = TwsLink::Up,
                To::LostNow => expected.state.tws = TwsLink::Lost { since: then },
                To::UnknownNow => expected.state.tws = TwsLink::Unknown { since: then },
            }
            expected.state.farms = match t.farms {
                Farms::Keep => vec![usfarm(Ok)],
                Farms::Clear => vec![],
                Farms::Table => vec![usfarm(Broken)],
            };
            let [epoch, data_losses, session, restored_outages] = t.counts;
            expected.state.epoch += epoch;
            expected.state.data_losses += data_losses;
            expected.state.session += session;
            if t.reset_outages {
                expected.restored_outages = RestoredOutages { session: 5, count: 0 };
            }
            expected.restored_outages.count += restored_outages;
            let gaps: Vec<String> = if t.gap {
                let notice = notice.expect("a gap on a notice");
                vec![format!(
                    "spec gap: link state: state {before:?}, event notice {} {:?}",
                    notice.code, notice.message
                )]
            } else {
                vec![]
            };
            assert_eq!((actual, take_gaps()), (expected, gaps), "{link:?}, {on:?}");
        }
    }
}

#[test]
fn restore_on_new_socket_requires_a_loss_on_that_socket() {
    let now = Instant::now();
    let mut machine = LinkMachine::new(now);
    let lost = link_notice(On::Lost1100).unwrap();
    let restored = link_notice(On::Restored1102).unwrap();
    let broken = link_notice(On::ServerBroken2110).unwrap();
    machine.step(LinkEvent::Notice(&lost), now);
    machine.step(LinkEvent::Notice(&restored), now);
    machine.step(LinkEvent::Notice(&lost), now);
    assert_eq!(machine.restored_outages, RestoredOutages { session: 0, count: 1 });

    machine.step(LinkEvent::TransportLost { session: 1 }, now);
    assert_eq!(machine.restored_outages, RestoredOutages { session: 1, count: 0 });

    machine.step(LinkEvent::TransportUp, now);
    machine.step(LinkEvent::Notice(&restored), now);
    assert_eq!(machine.restored_outages, RestoredOutages { session: 2, count: 0 });

    machine.step(LinkEvent::TransportUp, now);
    machine.step(LinkEvent::Notice(&broken), now);
    machine.step(LinkEvent::Notice(&restored), now);
    assert_eq!(machine.restored_outages, RestoredOutages { session: 3, count: 1 });
    assert_eq!(machine.state.session, 1);
}

#[test]
fn restored_outages_distinguish_which_socket_saw_the_loss() {
    let lost = link_notice(On::Lost1100).unwrap();
    let restored = link_notice(On::Restored1102).unwrap();
    let [(old_state, old_outages), (new_state, new_outages)] = [true, false].map(|loss_on_old_socket| {
        let watch = LinkWatch::default();
        watch.transport_up();
        let before = watch.restored_outages();
        if loss_on_old_socket {
            watch.observe(&lost);
        }
        watch.observe(&restored);
        watch.transport_lost(1);
        watch.transport_up();
        if !loss_on_old_socket {
            watch.observe(&lost);
        }
        watch.observe(&restored);
        let after = watch.restored_outages();

        assert_eq!(before, RestoredOutages { session: 1, count: 0 });
        (watch.state(), after)
    });
    assert_eq!(old_state, new_state);
    assert_eq!(
        (new_state.tws, new_state.epoch, new_state.data_losses, new_state.session),
        (TwsLink::Up, 2, 0, 1)
    );
    assert_eq!(old_outages, RestoredOutages { session: 3, count: 0 });
    assert_eq!(new_outages, RestoredOutages { session: 3, count: 1 });
}

// ---------------------------------------------------------------- farm table

/// The kind of the farm a farm notice reports on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    MarketData,
    Historical,
    SecDef,
}

/// The farm's status before the step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum F {
    None,
    Ok,
    Broken,
    Inactive,
    Connecting,
}

/// What the farm notice reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Notified {
    Ok,
    Broken,
    Inactive,
    Connecting,
}

/// A farm row's outcome.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FarmThen {
    /// The farm takes the notice's status.
    Takes,
    /// The farm already has it.
    Keeps,
}

struct FarmRow {
    kinds: &'static [Kind],
    before: &'static [F],
    on: &'static [Notified],
    then: FarmThen,
    evidence: &'static [&'static str],
}

const KINDS: &[Kind] = &[Kind::MarketData, Kind::Historical, Kind::SecDef];
const FARMS: &[F] = &[F::None, F::Ok, F::Broken, F::Inactive, F::Connecting];
const NOTIFIED: &[Notified] = &[Notified::Ok, Notified::Broken, Notified::Inactive, Notified::Connecting];
const MARKET_SECDEF: &[Kind] = &[Kind::MarketData, Kind::SecDef];
const MARKET: &[Kind] = &[Kind::MarketData];
const HISTORICAL: &[Kind] = &[Kind::Historical];

const fn takes(kinds: &'static [Kind], before: &'static [F], on: &'static [Notified], evidence: &'static [&'static str]) -> FarmRow {
    FarmRow {
        kinds,
        before,
        on,
        then: FarmThen::Takes,
        evidence,
    }
}

const fn keeps(kinds: &'static [Kind], before: &'static [F], on: &'static [Notified], evidence: &'static [&'static str]) -> FarmRow {
    FarmRow {
        kinds,
        before,
        on,
        then: FarmThen::Keeps,
        evidence,
    }
}

const FARM_ROWS: &[FarmRow] = &[
    takes(MARKET_SECDEF, &[F::None], &[Notified::Ok], &[FARM_NOTICES]),
    takes(MARKET_SECDEF, &[F::None], &[Notified::Broken], &[RESTART]),
    takes(MARKET, &[F::None], &[Notified::Inactive], &[FARM_SEQUENCES]),
    takes(MARKET, &[F::None], &[Notified::Connecting], &[FARM_NOTICES]),
    takes(MARKET_SECDEF, &[F::Ok], &[Notified::Broken], &[OUTAGE]),
    takes(MARKET, &[F::Ok], &[Notified::Inactive], &[FARM_NOTICES]),
    takes(MARKET, &[F::Ok], &[Notified::Connecting], &[FARM_SEQUENCES]),
    takes(MARKET_SECDEF, &[F::Broken], &[Notified::Ok], &[FARM_NOTICES, OUTAGE]),
    takes(MARKET, &[F::Broken], &[Notified::Inactive], &[OUTAGE]),
    takes(MARKET, &[F::Broken], &[Notified::Connecting], &[FARM_SEQUENCES]),
    takes(
        MARKET,
        &[F::Inactive],
        &[Notified::Ok, Notified::Broken, Notified::Connecting],
        &[FARM_SEQUENCES],
    ),
    takes(MARKET, &[F::Connecting], &[Notified::Ok], &[FARM_NOTICES]),
    takes(MARKET, &[F::Connecting], &[Notified::Broken, Notified::Inactive], &[FARM_SEQUENCES]),
    keeps(MARKET, &[F::Inactive], &[Notified::Inactive], &[FARM_NOTICES]),
    keeps(MARKET_SECDEF, &[F::Ok], &[Notified::Ok], &[FARM_SEQUENCES]),
    keeps(MARKET_SECDEF, &[F::Broken], &[Notified::Broken], &[FARM_SEQUENCES]),
    keeps(MARKET, &[F::Connecting], &[Notified::Connecting], &[FARM_SEQUENCES]),
    takes(HISTORICAL, &[F::None], &[Notified::Ok], &[FARM_NOTICES]),
    takes(HISTORICAL, &[F::None], &[Notified::Broken], &[FARM_SEQUENCES]),
    takes(HISTORICAL, &[F::Ok], &[Notified::Broken], &[OUTAGE]),
    takes(HISTORICAL, &[F::None, F::Ok], &[Notified::Inactive], &[FARM_SEQUENCES]),
    keeps(HISTORICAL, &[F::Ok], &[Notified::Ok], &[FARM_SEQUENCES]),
    takes(HISTORICAL, &[F::Broken], &[Notified::Ok], &[OUTAGE]),
    keeps(HISTORICAL, &[F::Broken], &[Notified::Broken], &[FARM_SEQUENCES]),
    takes(HISTORICAL, &[F::Broken], &[Notified::Inactive], &[HMDS_INACTIVE]),
    takes(HISTORICAL, &[F::Inactive], &[Notified::Broken], &[FARM_SEQUENCES]),
    takes(HISTORICAL, &[F::Inactive], &[Notified::Ok], &[FARM_SEQUENCES]),
    keeps(HISTORICAL, &[F::Inactive], &[Notified::Inactive], &[FARM_SEQUENCES]),
];

fn data_kind(kind: Kind) -> DataFarmKind {
    match kind {
        Kind::MarketData => DataFarmKind::MarketData,
        Kind::Historical => DataFarmKind::HistoricalData,
        Kind::SecDef => DataFarmKind::SecurityDefinition,
    }
}

fn farm_name(kind: Kind) -> &'static str {
    match kind {
        Kind::MarketData => "usfarm",
        Kind::Historical => "ushmds",
        Kind::SecDef => "secdefnj",
    }
}

fn status(farm: F) -> Option<ConnectivityStatus> {
    match farm {
        F::None => None,
        F::Ok => Some(Ok),
        F::Broken => Some(Broken),
        F::Inactive => Some(Inactive),
        F::Connecting => Some(Connecting),
    }
}

fn notified(on: Notified) -> ConnectivityStatus {
    match on {
        Notified::Ok => Ok,
        Notified::Broken => Broken,
        Notified::Inactive => Inactive,
        Notified::Connecting => Connecting,
    }
}

/// The farm notice code for `kind` and `status`, if `kind` has one (`FARM_CODES`).
fn code(kind: Kind, status: ConnectivityStatus) -> Option<i32> {
    FARM_CODES
        .iter()
        .find(|&&(_, k, st)| k == data_kind(kind) && st == status)
        .map(|&(code, ..)| code)
}

/// The farm notice reporting `status` for `kind`'s farm, named `name`.
fn farm_notice(kind: Kind, status: ConnectivityStatus, name: &str) -> Notice {
    let label = match kind {
        Kind::MarketData => "Market data",
        Kind::Historical => "HMDS data",
        Kind::SecDef => "Sec-def data",
    };
    let text = match status {
        Ok => "connection is OK:",
        Broken => "connection is broken:",
        Inactive => "connection is inactive but should be available upon demand.",
        Connecting => "is connecting:",
    };
    test_notice(code(kind, status).expect("a farm code"), format!("{label} farm {text}{name}"))
}

fn farm(kind: Kind, status: ConnectivityStatus, name: &str) -> DataFarm {
    DataFarm {
        kind: data_kind(kind),
        status,
        name: Some(name.to_string()),
    }
}

/// Every reachable (kind, farm before, notice): the states and notices a kind
/// has notice codes for.
fn farm_inputs() -> Vec<(Kind, F, Notified)> {
    let mut inputs = Vec::new();
    for &kind in KINDS {
        for &before in FARMS {
            for &on in NOTIFIED {
                if status(before).is_none_or(|status| code(kind, status).is_some()) && code(kind, notified(on)).is_some() {
                    inputs.push((kind, before, on));
                }
            }
        }
    }
    inputs
}

/// The farm a notice reports on is found by kind and name: another farm of the
/// same kind, listed first, keeps its status.
#[test]
fn every_farm_input_is_one_row() {
    let then = Instant::now();
    let inputs = farm_inputs();
    for &(kind, before, on) in &inputs {
        let rows: Vec<&FarmRow> = FARM_ROWS
            .iter()
            .filter(|row| row.kinds.contains(&kind) && row.before.contains(&before) && row.on.contains(&on))
            .collect();
        assert_eq!(rows.len(), 1, "{kind:?}, {before:?}, {on:?}: {} rows", rows.len());

        let name = farm_name(kind);
        let other = farm(kind, Broken, "other");
        let mut machine = LinkMachine::new(then - BEFORE);
        machine.state.farms.push(other.clone());
        machine.state.farms.extend(status(before).map(|status| farm(kind, status, name)));
        let mut expected = machine.clone();
        machine.step(LinkEvent::Notice(&farm_notice(kind, notified(on), name)), then);

        // The Then column says whether the status changes.
        assert_eq!(
            rows[0].then == FarmThen::Keeps,
            status(before) == Some(notified(on)),
            "{kind:?}, {before:?}, {on:?}: the row's Then"
        );
        expected.state.farms = vec![other, farm(kind, notified(on), name)];
        assert_eq!(machine, expected, "{kind:?}, {before:?}, {on:?}");
    }
    // Market data: 5 states and 4 notices; historical data: 4 and 3; sec-def: 3 and 2.
    assert_eq!(inputs.len(), 5 * 4 + 4 * 3 + 3 * 2, "reachable inputs");
}

/// A farm notice with no farm name reports on the unnamed farm of its kind.
#[test]
fn an_unnamed_farm_is_its_own_entry() {
    let then = Instant::now();
    let mut machine = LinkMachine::new(then);
    for notice in [
        test_notice(2104, "Market data farm connection is OK:usfarm"),
        test_notice(2103, "Market data farm connection is broken:"),
        test_notice(2104, "Market data farm connection is OK:"),
    ] {
        machine.step(LinkEvent::Notice(&notice), then);
    }
    let unnamed = |status| DataFarm {
        kind: DataFarmKind::MarketData,
        status,
        name: None,
    };
    assert_eq!(machine.state.farms, vec![usfarm(Ok), unnamed(Ok)]);
}

// ---------------------------------------------------------------- docs

#[test]
fn rows_cite_evidence() {
    for row in LINK_ROWS {
        spec_evidence::check(&link_outcome(row.then), row.evidence);
    }
    for row in FARM_ROWS {
        spec_evidence::check(farm_outcome(row.then), row.evidence);
    }
}

/// `items` by `name`, or `any` when they are every value of `all`.
fn names<T: Copy>(items: &[T], all: &[T], name: impl Fn(T) -> &'static str) -> String {
    if items.len() == all.len() {
        return "any".to_string();
    }
    items.iter().map(|&item| name(item)).collect::<Vec<_>>().join(", ")
}

fn link_name(link: L) -> &'static str {
    match link {
        L::Up => "Up",
        L::Lost => "Lost",
        L::Unknown => "Unknown",
    }
}

fn event_name(on: On) -> &'static str {
    match on {
        On::Lost1100 => "1100 (link lost)",
        On::DataLost1101 => "1101 (restored, data lost)",
        On::Restored1102 => "1102 (restored, data kept)",
        On::PortReset1300 => "1300",
        On::ServerBroken2110 => "2110",
        On::OtherNotice => "any other notice",
        On::FarmNotice => "a farm notice",
        On::TransportUp => "socket opened",
        On::TransportLost => "connection lost",
    }
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::MarketData => "market data",
        Kind::Historical => "historical data",
        Kind::SecDef => "sec-def",
    }
}

fn before_name(farm: F) -> &'static str {
    match farm {
        F::None => "not reported",
        F::Ok => "OK",
        F::Broken => "broken",
        F::Inactive => "inactive",
        F::Connecting => "connecting",
    }
}

fn notified_name(on: Notified) -> &'static str {
    match on {
        Notified::Ok => "farm OK",
        Notified::Broken => "farm broken",
        Notified::Inactive => "farm inactive",
        Notified::Connecting => "farm connecting",
    }
}

/// A link row's outcome, from the data the test compares.
fn link_outcome(then: Then) -> String {
    let mut parts = Vec::new();
    match then.to {
        To::Keep => {}
        To::Up => parts.push("`tws` Up".to_string()),
        To::LostNow => parts.push("`tws` Lost since now".to_string()),
        To::UnknownNow => parts.push("`tws` Unknown since now".to_string()),
    }
    match then.farms {
        Farms::Keep => {}
        Farms::Clear => parts.push("every farm forgotten".to_string()),
        Farms::Table => parts.push("the farm table applies".to_string()),
    }
    for (count, label) in then
        .counts
        .iter()
        .zip(["`epoch`", "`data_losses`", "`session`", "`RestoredOutages::count`"])
    {
        if *count > 0 {
            parts.push(format!("{label} + {count}"));
        }
    }
    if then.reset_outages {
        parts.push("`RestoredOutages::session` + 1".to_string());
        parts.push("`RestoredOutages::count` reset".to_string());
    }
    if then.gap {
        parts.push("logs a spec gap".to_string());
    }
    if parts.is_empty() {
        parts.push("nothing changes".to_string());
    }
    parts.join("; ")
}

fn farm_outcome(then: FarmThen) -> &'static str {
    match then {
        FarmThen::Takes => "the farm takes the notice's status",
        FarmThen::Keeps => "nothing changes",
    }
}

fn render_links() -> String {
    let mut table = String::from("| Link | Event | Then | Evidence |\n| --- | --- | --- | --- |\n");
    for row in LINK_ROWS {
        table += &format!(
            "| {} | {} | {} | {} |\n",
            names(row.links, LINKS, link_name),
            names(row.on, EVENTS, event_name),
            link_outcome(row.then),
            spec_evidence::cell(row.evidence)
        );
    }
    table
}

fn render_farms() -> String {
    let mut table = String::from("| Farm kind | Farm before | Notice | Then | Evidence |\n| --- | --- | --- | --- | --- |\n");
    for row in FARM_ROWS {
        table += &format!(
            "| {} | {} | {} | {} | {} |\n",
            names(row.kinds, KINDS, kind_name),
            names(row.before, FARMS, before_name),
            names(row.on, NOTIFIED, notified_name),
            farm_outcome(row.then),
            spec_evidence::cell(row.evidence)
        );
    }
    table
}

#[test]
fn docs_mirror_the_tables() {
    spec_evidence::assert_mirrored("link state", &render_links());
    spec_evidence::assert_mirrored("data farm", &render_farms());
}
