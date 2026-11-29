//! The transition table of [`LinkMachine::step`]. Each row names the inputs it
//! covers; the test runs every reachable combination of TWS link, farm kind,
//! whether the farm is named, the farm's state, a second farm, the closed flag
//! and event through `step`, and fails when a combination has no row or more
//! than one, or when the whole machine after the step differs from the row's
//! outcome. Which farm states and notices a kind has comes from `FARM_CODES`.

use std::time::{Duration, Instant};

use super::*;
use crate::common::test_utils::helpers::test_notice;
use crate::common::test_utils::spec_evidence;
use crate::messages::FARM_CODES;

use ConnectivityStatus::{Broken, Connecting, Inactive, Ok};

/// TWS's link before the step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum L {
    Up,
    Lost,
    Unknown,
}

/// The kind of the farm the inputs hold, and that a farm notice reports on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    MarketData,
    Historical,
    SecDef,
}

/// The farm's state before the step. `InactiveAfterBreak` is a historical-data
/// farm that went inactive after reporting broken, with no OK since.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum F {
    None,
    Ok,
    Broken,
    Inactive,
    InactiveAfterBreak,
    Connecting,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum On {
    Lost1100,
    DataLost1101,
    Restored1102,
    PortReset1300,
    ServerBroken2110,
    OtherNotice,
    FarmOk,
    FarmBroken,
    FarmInactive,
    FarmConnecting,
    TransportUp,
    TransportLost,
    Closed,
}

/// The link after the step: as before, or set, `since` the step's time.
#[derive(Clone, Copy, Debug)]
enum To {
    Keep,
    Up,
    LostNow,
    UnknownNow,
}

/// The farm after the step.
#[derive(Clone, Copy, Debug)]
enum Farm {
    Keep,
    /// Takes the status the notice reports.
    Notice,
    /// Every farm is forgotten.
    Clear,
}

/// The farm's place among the historical-data farms down after a break.
#[derive(Clone, Copy, Debug)]
enum Down {
    Keep,
    Add,
    Remove,
    Clear,
}

/// What the step reports; `Farm` carries the notice's farm.
#[derive(Clone, Copy, Debug)]
enum Change {
    None,
    Lost,
    Restored { data_lost: bool },
    Farm,
    SessionStarted,
    SessionEnded,
    Closed,
    Gap,
}

/// A row's outcome. `counts` add to `epoch`, `data_losses`, `session` and
/// the historical-data breaks. `Closed` sets the closed flag.
#[derive(Clone, Copy)]
struct Then {
    to: To,
    farm: Farm,
    down: Down,
    counts: [u64; 4],
    change: Change,
}

const NOTHING: Then = Then {
    to: To::Keep,
    farm: Farm::Keep,
    down: Down::Keep,
    counts: [0, 0, 0, 0],
    change: Change::None,
};

const FARM_CHANGE: Then = Then {
    farm: Farm::Notice,
    change: Change::Farm,
    ..NOTHING
};

struct Row {
    links: &'static [L],
    kinds: &'static [Kind],
    farms: &'static [F],
    closed: &'static [bool],
    on: &'static [On],
    then: Then,
    evidence: &'static [&'static str],
}

const LINKS: &[L] = &[L::Up, L::Lost, L::Unknown];
const KINDS: &[Kind] = &[Kind::MarketData, Kind::Historical, Kind::SecDef];
const FARMS: &[F] = &[F::None, F::Ok, F::Broken, F::Inactive, F::InactiveAfterBreak, F::Connecting];
const CLOSED: &[bool] = &[false, true];
const EVENTS: &[On] = &[
    On::Lost1100,
    On::DataLost1101,
    On::Restored1102,
    On::PortReset1300,
    On::ServerBroken2110,
    On::OtherNotice,
    On::FarmOk,
    On::FarmBroken,
    On::FarmInactive,
    On::FarmConnecting,
    On::TransportUp,
    On::TransportLost,
    On::Closed,
];
const MARKET_SECDEF: &[Kind] = &[Kind::MarketData, Kind::SecDef];
const MARKET: &[Kind] = &[Kind::MarketData];
const HISTORICAL: &[Kind] = &[Kind::Historical];

const OUTAGE: &str = "protocol.md#internet-outage-notices-and-timing";
const FARM_NOTICES: &str = "protocol.md#data-farm-notices";
const RESTART: &str = "protocol.md#tws-restart-and-reconnect";
const OUTAGE_ENDS_IN_1101: &str = "ASSUMED: an outage that ends in 1101";
const CONNECT_DURING_OUTAGE: &str = "protocol.md#a-session-that-connects-during-an-internet-outage";
const RESTORED_WITHOUT_LOSS: &str = "ASSUMED: a 1101 or 1102 with no 1100 before it on the session";
const SOCKET_DROPS_IN_OUTAGE: &str = "ASSUMED: an outage that drops the API socket";
const HMDS_INACTIVE: &str = "ASSUMED: 2107 on a historical-data farm that reported broken";
const FARM_SEQUENCES: &str = "ASSUMED: record every data-farm notice through outages and TWS restarts";
const PORT_RESET: &str = "ASSUMED: a 1300 during an outage or a TWS restart";
const REPORTED_THEN_2110: &str = "ASSUMED: a 2110 on a session whose link a notice already reported";

/// Whether `kind` has a farm notice reporting `status` (`FARM_CODES`).
fn has_code(kind: Kind, status: ConnectivityStatus) -> bool {
    FARM_CODES.iter().any(|&(_, k, st)| k == data_kind(kind) && st == status)
}

/// The farm notice code for `kind` and `status`.
fn code(kind: Kind, status: ConnectivityStatus) -> i32 {
    FARM_CODES
        .iter()
        .find(|&&(_, k, st)| k == data_kind(kind) && st == status)
        .map(|&(code, ..)| code)
        .expect("a reachable farm notice")
}

/// Which farm states each kind can be in, and which farm notices it has, from
/// its codes. A historical-data farm is tracked as down after a break when it
/// has gone inactive after reporting broken.
fn reachable(kind: Kind, farm: F, on: On) -> bool {
    let farm_ok = match farm {
        F::None => true,
        F::InactiveAfterBreak => kind == Kind::Historical && has_code(kind, Broken) && has_code(kind, Inactive),
        _ => status(farm).is_some_and(|status| has_code(kind, status)),
    };
    let on_ok = match on {
        On::FarmOk => has_code(kind, Ok),
        On::FarmBroken => has_code(kind, Broken),
        On::FarmInactive => has_code(kind, Inactive),
        On::FarmConnecting => has_code(kind, Connecting),
        _ => true,
    };
    farm_ok && on_ok
}

const ROWS: &[Row] = &[
    Row {
        links: &[L::Up],
        kinds: KINDS,
        farms: FARMS,
        closed: CLOSED,
        on: &[On::Lost1100],
        then: Then {
            to: To::LostNow,
            change: Change::Lost,
            ..NOTHING
        },
        evidence: &[OUTAGE],
    },
    Row {
        links: &[L::Unknown],
        kinds: KINDS,
        farms: FARMS,
        closed: CLOSED,
        on: &[On::Lost1100],
        then: Then {
            to: To::LostNow,
            change: Change::Lost,
            ..NOTHING
        },
        evidence: &[OUTAGE, CONNECT_DURING_OUTAGE],
    },
    Row {
        links: &[L::Lost],
        kinds: KINDS,
        farms: FARMS,
        closed: CLOSED,
        on: &[On::Lost1100],
        then: NOTHING,
        evidence: &[OUTAGE],
    },
    Row {
        links: &[L::Lost],
        kinds: KINDS,
        farms: FARMS,
        closed: CLOSED,
        on: &[On::Restored1102],
        then: Then {
            to: To::Up,
            down: Down::Clear,
            counts: [1, 0, 0, 0],
            change: Change::Restored { data_lost: false },
            ..NOTHING
        },
        evidence: &[OUTAGE],
    },
    Row {
        links: &[L::Unknown],
        kinds: KINDS,
        farms: FARMS,
        closed: CLOSED,
        on: &[On::Restored1102],
        then: Then {
            to: To::Up,
            down: Down::Clear,
            counts: [1, 0, 0, 0],
            change: Change::Restored { data_lost: false },
            ..NOTHING
        },
        evidence: &[CONNECT_DURING_OUTAGE],
    },
    Row {
        links: &[L::Up],
        kinds: KINDS,
        farms: FARMS,
        closed: CLOSED,
        on: &[On::Restored1102],
        then: Then {
            down: Down::Clear,
            counts: [1, 0, 0, 0],
            change: Change::Gap,
            ..NOTHING
        },
        evidence: &[RESTORED_WITHOUT_LOSS],
    },
    Row {
        links: &[L::Lost],
        kinds: KINDS,
        farms: FARMS,
        closed: CLOSED,
        on: &[On::DataLost1101],
        then: Then {
            to: To::Up,
            down: Down::Clear,
            counts: [1, 1, 0, 0],
            change: Change::Restored { data_lost: true },
            ..NOTHING
        },
        evidence: &[OUTAGE, OUTAGE_ENDS_IN_1101],
    },
    Row {
        links: &[L::Unknown],
        kinds: KINDS,
        farms: FARMS,
        closed: CLOSED,
        on: &[On::DataLost1101],
        then: Then {
            to: To::Up,
            down: Down::Clear,
            counts: [1, 1, 0, 0],
            change: Change::Restored { data_lost: true },
            ..NOTHING
        },
        evidence: &[OUTAGE, CONNECT_DURING_OUTAGE, OUTAGE_ENDS_IN_1101],
    },
    Row {
        links: &[L::Up],
        kinds: KINDS,
        farms: FARMS,
        closed: CLOSED,
        on: &[On::DataLost1101],
        then: Then {
            down: Down::Clear,
            counts: [1, 1, 0, 0],
            change: Change::Gap,
            ..NOTHING
        },
        evidence: &[OUTAGE, OUTAGE_ENDS_IN_1101, RESTORED_WITHOUT_LOSS],
    },
    Row {
        links: &[L::Unknown],
        kinds: KINDS,
        farms: FARMS,
        closed: CLOSED,
        on: &[On::ServerBroken2110],
        then: Then {
            to: To::LostNow,
            change: Change::Lost,
            ..NOTHING
        },
        evidence: &[CONNECT_DURING_OUTAGE],
    },
    Row {
        links: &[L::Lost],
        kinds: KINDS,
        farms: FARMS,
        closed: CLOSED,
        on: &[On::ServerBroken2110],
        then: NOTHING,
        evidence: &[REPORTED_THEN_2110],
    },
    Row {
        links: &[L::Up],
        kinds: KINDS,
        farms: FARMS,
        closed: CLOSED,
        on: &[On::ServerBroken2110],
        then: Then {
            to: To::LostNow,
            change: Change::Gap,
            ..NOTHING
        },
        evidence: &[REPORTED_THEN_2110],
    },
    Row {
        links: LINKS,
        kinds: KINDS,
        farms: FARMS,
        closed: CLOSED,
        on: &[On::PortReset1300],
        then: NOTHING,
        evidence: &[OUTAGE, PORT_RESET],
    },
    Row {
        links: LINKS,
        kinds: KINDS,
        farms: FARMS,
        closed: CLOSED,
        on: &[On::OtherNotice],
        then: NOTHING,
        evidence: &["LIBRARY: the machine reads 1100, 1101, 1102, 2110 and the farm codes only"],
    },
    Row {
        links: &[L::Up, L::Unknown],
        kinds: KINDS,
        farms: FARMS,
        closed: CLOSED,
        on: &[On::TransportLost],
        then: Then {
            to: To::UnknownNow,
            farm: Farm::Clear,
            down: Down::Clear,
            counts: [0, 0, 1, 0],
            change: Change::SessionEnded,
        },
        evidence: &[RESTART],
    },
    Row {
        links: &[L::Lost],
        kinds: KINDS,
        farms: FARMS,
        closed: CLOSED,
        on: &[On::TransportLost],
        then: Then {
            to: To::UnknownNow,
            farm: Farm::Clear,
            down: Down::Clear,
            counts: [0, 0, 1, 0],
            change: Change::SessionEnded,
        },
        evidence: &[OUTAGE, SOCKET_DROPS_IN_OUTAGE],
    },
    Row {
        links: &[L::Unknown],
        kinds: KINDS,
        farms: FARMS,
        closed: CLOSED,
        on: &[On::TransportUp],
        then: Then {
            to: To::UnknownNow,
            farm: Farm::Clear,
            down: Down::Clear,
            counts: [0, 0, 0, 0],
            change: Change::SessionStarted,
        },
        evidence: &[RESTART],
    },
    Row {
        links: &[L::Up, L::Lost],
        kinds: KINDS,
        farms: FARMS,
        closed: CLOSED,
        on: &[On::TransportUp],
        then: Then {
            to: To::UnknownNow,
            farm: Farm::Clear,
            down: Down::Clear,
            counts: [0, 0, 0, 0],
            change: Change::SessionStarted,
        },
        evidence: &["LIBRARY: a connect or reconnect attempt failed in its handshake after TWS sent notices, and the next attempt opens a socket"],
    },
    Row {
        links: LINKS,
        kinds: KINDS,
        farms: FARMS,
        closed: &[false],
        on: &[On::Closed],
        then: Then {
            change: Change::Closed,
            ..NOTHING
        },
        evidence: &["LIBRARY: the client shut down"],
    },
    Row {
        links: LINKS,
        kinds: KINDS,
        farms: FARMS,
        closed: &[true],
        on: &[On::Closed],
        then: NOTHING,
        evidence: &["LIBRARY: the client shut down already"],
    },
    Row {
        links: LINKS,
        kinds: MARKET_SECDEF,
        farms: &[F::None],
        closed: CLOSED,
        on: &[On::FarmOk],
        then: FARM_CHANGE,
        evidence: &[FARM_NOTICES],
    },
    Row {
        links: LINKS,
        kinds: MARKET_SECDEF,
        farms: &[F::None],
        closed: CLOSED,
        on: &[On::FarmBroken],
        then: FARM_CHANGE,
        evidence: &[RESTART],
    },
    Row {
        links: LINKS,
        kinds: MARKET,
        farms: &[F::None],
        closed: CLOSED,
        on: &[On::FarmInactive],
        then: FARM_CHANGE,
        evidence: &[FARM_SEQUENCES],
    },
    Row {
        links: LINKS,
        kinds: MARKET,
        farms: &[F::None],
        closed: CLOSED,
        on: &[On::FarmConnecting],
        then: FARM_CHANGE,
        evidence: &[FARM_NOTICES],
    },
    Row {
        links: LINKS,
        kinds: MARKET_SECDEF,
        farms: &[F::Ok],
        closed: CLOSED,
        on: &[On::FarmBroken],
        then: FARM_CHANGE,
        evidence: &[OUTAGE],
    },
    Row {
        links: LINKS,
        kinds: MARKET,
        farms: &[F::Ok],
        closed: CLOSED,
        on: &[On::FarmInactive],
        then: FARM_CHANGE,
        evidence: &[FARM_NOTICES],
    },
    Row {
        links: LINKS,
        kinds: MARKET,
        farms: &[F::Ok],
        closed: CLOSED,
        on: &[On::FarmConnecting],
        then: FARM_CHANGE,
        evidence: &[FARM_SEQUENCES],
    },
    Row {
        links: LINKS,
        kinds: MARKET_SECDEF,
        farms: &[F::Broken],
        closed: CLOSED,
        on: &[On::FarmOk],
        then: FARM_CHANGE,
        evidence: &[FARM_NOTICES, OUTAGE],
    },
    Row {
        links: LINKS,
        kinds: MARKET,
        farms: &[F::Broken],
        closed: CLOSED,
        on: &[On::FarmInactive],
        then: FARM_CHANGE,
        evidence: &[OUTAGE],
    },
    Row {
        links: LINKS,
        kinds: MARKET,
        farms: &[F::Broken],
        closed: CLOSED,
        on: &[On::FarmConnecting],
        then: FARM_CHANGE,
        evidence: &[FARM_SEQUENCES],
    },
    Row {
        links: LINKS,
        kinds: MARKET,
        farms: &[F::Inactive],
        closed: CLOSED,
        on: &[On::FarmOk, On::FarmBroken, On::FarmConnecting],
        then: FARM_CHANGE,
        evidence: &[FARM_SEQUENCES],
    },
    Row {
        links: LINKS,
        kinds: MARKET,
        farms: &[F::Connecting],
        closed: CLOSED,
        on: &[On::FarmOk],
        then: FARM_CHANGE,
        evidence: &[FARM_NOTICES],
    },
    Row {
        links: LINKS,
        kinds: MARKET,
        farms: &[F::Connecting],
        closed: CLOSED,
        on: &[On::FarmBroken, On::FarmInactive],
        then: FARM_CHANGE,
        evidence: &[FARM_SEQUENCES],
    },
    Row {
        links: LINKS,
        kinds: MARKET,
        farms: &[F::Inactive],
        closed: CLOSED,
        on: &[On::FarmInactive],
        then: NOTHING,
        evidence: &[FARM_NOTICES],
    },
    Row {
        links: LINKS,
        kinds: MARKET_SECDEF,
        farms: &[F::Ok],
        closed: CLOSED,
        on: &[On::FarmOk],
        then: NOTHING,
        evidence: &[FARM_SEQUENCES],
    },
    Row {
        links: LINKS,
        kinds: MARKET_SECDEF,
        farms: &[F::Broken],
        closed: CLOSED,
        on: &[On::FarmBroken],
        then: NOTHING,
        evidence: &[FARM_SEQUENCES],
    },
    Row {
        links: LINKS,
        kinds: MARKET,
        farms: &[F::Connecting],
        closed: CLOSED,
        on: &[On::FarmConnecting],
        then: NOTHING,
        evidence: &[FARM_SEQUENCES],
    },
    Row {
        links: LINKS,
        kinds: HISTORICAL,
        farms: &[F::None],
        closed: CLOSED,
        on: &[On::FarmOk],
        then: FARM_CHANGE,
        evidence: &[FARM_NOTICES],
    },
    Row {
        links: LINKS,
        kinds: HISTORICAL,
        farms: &[F::None],
        closed: CLOSED,
        on: &[On::FarmBroken],
        then: Then {
            counts: [0, 0, 0, 1],
            ..FARM_CHANGE
        },
        evidence: &[FARM_SEQUENCES],
    },
    Row {
        links: LINKS,
        kinds: HISTORICAL,
        farms: &[F::Ok],
        closed: CLOSED,
        on: &[On::FarmBroken],
        then: Then {
            counts: [0, 0, 0, 1],
            ..FARM_CHANGE
        },
        evidence: &[OUTAGE],
    },
    Row {
        links: LINKS,
        kinds: HISTORICAL,
        farms: &[F::None, F::Ok],
        closed: CLOSED,
        on: &[On::FarmInactive],
        then: FARM_CHANGE,
        evidence: &[FARM_SEQUENCES],
    },
    Row {
        links: LINKS,
        kinds: HISTORICAL,
        farms: &[F::Ok],
        closed: CLOSED,
        on: &[On::FarmOk],
        then: NOTHING,
        evidence: &[FARM_SEQUENCES],
    },
    Row {
        links: LINKS,
        kinds: HISTORICAL,
        farms: &[F::Broken],
        closed: CLOSED,
        on: &[On::FarmOk],
        then: FARM_CHANGE,
        evidence: &[OUTAGE],
    },
    Row {
        links: LINKS,
        kinds: HISTORICAL,
        farms: &[F::Broken],
        closed: CLOSED,
        on: &[On::FarmBroken],
        then: NOTHING,
        evidence: &[FARM_SEQUENCES],
    },
    Row {
        links: LINKS,
        kinds: HISTORICAL,
        farms: &[F::Broken],
        closed: CLOSED,
        on: &[On::FarmInactive],
        then: Then {
            down: Down::Add,
            ..FARM_CHANGE
        },
        evidence: &[HMDS_INACTIVE],
    },
    Row {
        links: LINKS,
        kinds: HISTORICAL,
        farms: &[F::Inactive],
        closed: CLOSED,
        on: &[On::FarmBroken],
        then: Then {
            counts: [0, 0, 0, 1],
            ..FARM_CHANGE
        },
        evidence: &[FARM_SEQUENCES],
    },
    Row {
        links: LINKS,
        kinds: HISTORICAL,
        farms: &[F::Inactive],
        closed: CLOSED,
        on: &[On::FarmOk],
        then: FARM_CHANGE,
        evidence: &[FARM_SEQUENCES],
    },
    Row {
        links: LINKS,
        kinds: HISTORICAL,
        farms: &[F::Inactive],
        closed: CLOSED,
        on: &[On::FarmInactive],
        then: NOTHING,
        evidence: &[FARM_SEQUENCES],
    },
    Row {
        links: LINKS,
        kinds: HISTORICAL,
        farms: &[F::InactiveAfterBreak],
        closed: CLOSED,
        on: &[On::FarmBroken],
        then: Then {
            down: Down::Remove,
            counts: [0, 0, 0, 1],
            ..FARM_CHANGE
        },
        evidence: &[HMDS_INACTIVE],
    },
    Row {
        links: LINKS,
        kinds: HISTORICAL,
        farms: &[F::InactiveAfterBreak],
        closed: CLOSED,
        on: &[On::FarmOk],
        then: Then {
            down: Down::Remove,
            ..FARM_CHANGE
        },
        evidence: &[HMDS_INACTIVE],
    },
    Row {
        links: LINKS,
        kinds: HISTORICAL,
        farms: &[F::InactiveAfterBreak],
        closed: CLOSED,
        on: &[On::FarmInactive],
        then: NOTHING,
        evidence: &[HMDS_INACTIVE],
    },
];

const BEFORE: Duration = Duration::from_secs(30);

fn name(kind: Kind) -> &'static str {
    match kind {
        Kind::MarketData => "usfarm",
        Kind::Historical => "ushmds",
        Kind::SecDef => "secdefnj",
    }
}

fn data_kind(kind: Kind) -> DataFarmKind {
    match kind {
        Kind::MarketData => DataFarmKind::MarketData,
        Kind::Historical => DataFarmKind::HistoricalData,
        Kind::SecDef => DataFarmKind::SecurityDefinition,
    }
}

fn status(farm: F) -> Option<ConnectivityStatus> {
    match farm {
        F::None => None,
        F::Ok => Some(Ok),
        F::Broken => Some(Broken),
        F::Inactive | F::InactiveAfterBreak => Some(Inactive),
        F::Connecting => Some(Connecting),
    }
}

/// The notice for `on`, about `kind`'s farm, named or not.
fn notice(kind: Kind, named: bool, on: On) -> Option<Notice> {
    let farm_name = if named { name(kind) } else { "" };
    let farm = |status: ConnectivityStatus| {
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
        test_notice(code(kind, status), format!("{label} farm {text}{farm_name}"))
    };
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
        On::FarmOk => farm(Ok),
        On::FarmBroken => farm(Broken),
        On::FarmInactive => farm(Inactive),
        On::FarmConnecting => farm(Connecting),
        On::TransportUp | On::TransportLost | On::Closed => return None,
    })
}

fn tws(link: L, then: Instant) -> TwsLink {
    match link {
        L::Up => TwsLink::Up,
        L::Lost => TwsLink::Lost { since: then - BEFORE },
        L::Unknown => TwsLink::Unknown { since: then - BEFORE },
    }
}

/// A second farm of the same kind, reported broken before the subject farm.
fn second(kind: Kind) -> DataFarm {
    DataFarm {
        kind: data_kind(kind),
        status: Broken,
        name: Some(format!("second-{}", name(kind))),
    }
}

/// The inputs of one combination.
#[derive(Clone, Copy, Debug)]
struct Input {
    link: L,
    kind: Kind,
    named: bool,
    farm: F,
    second: bool,
    closed: bool,
    on: On,
}

impl Input {
    fn name(&self) -> Option<String> {
        self.named.then(|| name(self.kind).to_string())
    }

    fn machine(&self, then: Instant) -> LinkMachine {
        let mut machine = LinkMachine::new(then - BEFORE);
        machine.state.tws = tws(self.link, then);
        if self.second {
            machine.state.farms.push(second(self.kind));
        }
        machine.state.farms.extend(status(self.farm).map(|status| DataFarm {
            kind: data_kind(self.kind),
            status,
            name: self.name(),
        }));
        if self.farm == F::InactiveAfterBreak {
            machine.unconfirmed.push(self.name());
        }
        machine.closed = self.closed;
        machine
    }
}

/// The machine and change `row` says follow from the inputs.
fn expected(row: &Row, input: Input, then: Instant) -> (LinkMachine, Option<LinkChange>) {
    let mut expected = input.machine(then);
    let event_notice = notice(input.kind, input.named, input.on);
    let event_farm = event_notice.as_ref().and_then(Notice::data_farm);
    let t = row.then;
    match t.to {
        To::Keep => {}
        To::Up => expected.state.tws = TwsLink::Up,
        To::LostNow => expected.state.tws = TwsLink::Lost { since: then },
        To::UnknownNow => expected.state.tws = TwsLink::Unknown { since: then },
    }
    match t.farm {
        Farm::Keep => {}
        Farm::Notice => {
            let event_farm = event_farm.clone().expect("a farm row on a farm notice");
            match expected
                .state
                .farms
                .iter_mut()
                .find(|known| known.kind == event_farm.kind && known.name == event_farm.name)
            {
                Some(known) => known.status = event_farm.status,
                None => expected.state.farms.push(event_farm),
            }
        }
        Farm::Clear => expected.state.farms.clear(),
    }
    match t.down {
        Down::Keep => {}
        Down::Add => expected.unconfirmed.push(input.name()),
        Down::Remove => expected.unconfirmed.retain(|known| *known != input.name()),
        Down::Clear => expected.unconfirmed.clear(),
    }
    let [epoch, data_losses, session, breaks] = t.counts;
    expected.state.epoch += epoch;
    expected.state.data_losses += data_losses;
    expected.state.session += session;
    expected.hmds_breaks += breaks;
    if input.on == On::Closed {
        expected.closed = true;
    }
    let change = match t.change {
        Change::None => None,
        Change::Lost => Some(LinkChange::Lost),
        Change::Restored { data_lost } => Some(LinkChange::Restored { data_lost }),
        Change::Farm => Some(LinkChange::Farm(event_farm.expect("a farm change on a farm notice"))),
        Change::SessionStarted => Some(LinkChange::SessionStarted),
        Change::SessionEnded => Some(LinkChange::SessionEnded),
        Change::Closed => Some(LinkChange::Closed),
        Change::Gap => Some(LinkChange::Gap(event_notice.expect("a gap on a notice").code)),
    };
    (expected, change)
}

/// Every reachable combination of inputs.
fn inputs() -> Vec<Input> {
    let mut inputs = Vec::new();
    for &link in LINKS {
        for &kind in KINDS {
            for named in [true, false] {
                for &farm in FARMS {
                    for second in [false, true] {
                        for &closed in CLOSED {
                            for &on in EVENTS {
                                if reachable(kind, farm, on) {
                                    inputs.push(Input {
                                        link,
                                        kind,
                                        named,
                                        farm,
                                        second,
                                        closed,
                                        on,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    inputs
}

#[test]
fn every_reachable_input_is_one_row() {
    let then = Instant::now();
    let inputs = inputs();
    for input in &inputs {
        let rows: Vec<&Row> = ROWS
            .iter()
            .filter(|row| {
                row.links.contains(&input.link)
                    && row.kinds.contains(&input.kind)
                    && row.farms.contains(&input.farm)
                    && row.closed.contains(&input.closed)
                    && row.on.contains(&input.on)
            })
            .collect();
        assert_eq!(rows.len(), 1, "{input:?}: {} rows", rows.len());

        let mut actual = input.machine(then);
        let event_notice = notice(input.kind, input.named, input.on);
        let event = match input.on {
            On::TransportUp => LinkEvent::TransportUp,
            On::TransportLost => LinkEvent::TransportLost,
            On::Closed => LinkEvent::Closed,
            _ => LinkEvent::Notice(event_notice.as_ref().expect("a notice")),
        };
        let change = actual.step(event, then);
        assert_eq!((actual, change), expected(rows[0], *input, then), "{input:?}");
    }
    // Market data: 5 farm states and 13 events; historical data: 5 and 12;
    // sec-def: 3 and 11; each with a named or unnamed farm, a second farm or
    // not, closed or not, and 3 links.
    assert_eq!(inputs.len(), 3 * 2 * 2 * 2 * (5 * 13 + 5 * 12 + 3 * 11), "reachable inputs");
}

#[test]
fn rows_cite_evidence() {
    for row in ROWS {
        spec_evidence::check(&outcome(row.then), row.evidence);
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

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::MarketData => "market data",
        Kind::Historical => "historical data",
        Kind::SecDef => "sec-def",
    }
}

fn farm_name(farm: F) -> &'static str {
    match farm {
        F::None => "not reported",
        F::Ok => "OK",
        F::Broken => "broken",
        F::Inactive => "inactive",
        F::InactiveAfterBreak => "inactive after broken",
        F::Connecting => "connecting",
    }
}

fn closed_name(closed: bool) -> &'static str {
    if closed {
        "yes"
    } else {
        "no"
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
        On::FarmOk => "farm OK",
        On::FarmBroken => "farm broken",
        On::FarmInactive => "farm inactive",
        On::FarmConnecting => "farm connecting",
        On::TransportUp => "socket opened",
        On::TransportLost => "connection lost",
        On::Closed => "client closed",
    }
}

/// A row's outcome, from the data the test compares.
fn outcome(then: Then) -> String {
    let mut parts = Vec::new();
    match then.to {
        To::Keep => {}
        To::Up => parts.push("`tws` Up".to_string()),
        To::LostNow => parts.push("`tws` Lost since now".to_string()),
        To::UnknownNow => parts.push("`tws` Unknown since now".to_string()),
    }
    match then.farm {
        Farm::Keep => {}
        Farm::Notice => parts.push("the farm takes the notice's status".to_string()),
        Farm::Clear => parts.push("every farm forgotten".to_string()),
    }
    match then.down {
        Down::Keep => {}
        Down::Add => parts.push("the farm is inactive after broken".to_string()),
        Down::Remove => parts.push("no longer inactive after broken".to_string()),
        Down::Clear => parts.push("no farm inactive after broken".to_string()),
    }
    for (count, label) in then.counts.iter().zip(["`epoch`", "`data_losses`", "`session`", "historical breaks"]) {
        if *count > 0 {
            parts.push(format!("{label} + {count}"));
        }
    }
    match then.change {
        Change::None => parts.push("nothing changes".to_string()),
        Change::Gap => parts.push("logs a spec gap".to_string()),
        Change::Closed => parts.push("the client is closed".to_string()),
        Change::Lost | Change::Restored { .. } | Change::Farm | Change::SessionStarted | Change::SessionEnded => {}
    }
    parts.join("; ")
}

fn render() -> String {
    let mut table =
        String::from("| Link | Farm kind | Farm before | Client closed | Event | Then | Evidence |\n| --- | --- | --- | --- | --- | --- | --- |\n");
    for row in ROWS {
        table += &format!(
            "| {} | {} | {} | {} | {} | {} | {} |\n",
            names(row.links, LINKS, link_name),
            names(row.kinds, KINDS, kind_name),
            names(row.farms, FARMS, farm_name),
            names(row.closed, CLOSED, closed_name),
            names(row.on, EVENTS, event_name),
            outcome(row.then),
            spec_evidence::cell(row.evidence)
        );
    }
    table
}

#[test]
fn docs_mirror_the_table() {
    spec_evidence::assert_mirrored("link state", &render());
}
