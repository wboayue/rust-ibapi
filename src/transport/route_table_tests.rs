use std::fmt::{Debug, Display};
use std::sync::mpsc::{channel, Receiver, Sender};

use super::*;
use crate::client::ids::{OrderId, RequestId};
use crate::transport::common::{poison_with, Lease};
use crate::Error;

/// A minimal route: an mpsc channel, a lease and a `closed` flag.
#[derive(Debug)]
struct TestRoute {
    sender: Sender<RoutedItem>,
    lease: LeaseRef,
    closed: bool,
    state: WriteState,
}

impl Registration for TestRoute {
    fn lease(&self) -> &LeaseRef {
        &self.lease
    }

    fn write_state(&self) -> WriteState {
        self.state
    }

    fn write_state_mut(&mut self) -> &mut WriteState {
        &mut self.state
    }

    fn closed(&self) -> bool {
        self.closed
    }

    fn deliver(&self, _id: &(impl Debug + Display), item: RoutedItem) {
        if !self.closed {
            let _ = self.sender.send(item);
        }
    }

    fn fail(&self, item: RoutedItem) {
        let _ = self.sender.send(item);
    }

    fn alias(&self) -> Self {
        Self {
            sender: self.sender.clone(),
            lease: self.lease.clone(),
            closed: false,
            state: WriteState::default(),
        }
    }
}

/// A route, its receiver, and the lease that keeps it live.
fn route() -> (TestRoute, Receiver<RoutedItem>, Lease) {
    let (sender, receiver) = channel();
    let lease = Lease::new();
    let route = TestRoute {
        sender,
        lease: lease.downgrade(),
        closed: false,
        state: WriteState::default(),
    };
    (route, receiver, lease)
}

fn items(receiver: &Receiver<RoutedItem>) -> Vec<RoutedItem> {
    receiver.try_iter().collect()
}

fn is_reset(item: &RoutedItem) -> bool {
    matches!(item, RoutedItem::Error(Error::ConnectionReset))
}

fn table<K: Hash + Eq + Debug + Display>() -> RouteTable<K, TestRoute> {
    RouteTable::new()
}

#[test]
fn fail_all_delivers_then_clears() {
    let routes = table();
    let (route, receiver, _lease) = route();
    routes.insert(RequestId::nth(1), route);

    routes.fail_all(|| Error::ConnectionReset.into());

    assert!(routes.is_empty());
    let items = items(&receiver);
    assert!(items.len() == 1 && is_reset(&items[0]), "{items:?}");
}

/// A closed bounded route's stream already ended; failing it again would put
/// a second terminal item behind the first.
#[test]
fn fail_all_skips_a_closed_route() {
    let routes = table();
    let (route, receiver, _lease) = route();
    routes.insert(RequestId::nth(1), TestRoute { closed: true, ..route });

    routes.fail_all(|| Error::ConnectionReset.into());

    assert!(items(&receiver).is_empty(), "closed route was failed again");
    assert!(routes.is_empty());
}

/// A subscription dropped before its cleanup signal is processed is still
/// registered at shutdown: failing it must not stop the others being failed.
#[test]
fn fail_all_skips_a_dropped_receiver_and_clears() {
    let routes = table();
    let (dropped, dropped_receiver, _dropped_lease) = route();
    let (live, live_receiver, _live_lease) = route();
    routes.insert(RequestId::nth(1), dropped);
    routes.insert(RequestId::nth(2), live);
    drop(dropped_receiver);

    routes.fail_all(|| Error::Shutdown.into());

    assert!(matches!(live_receiver.try_recv(), Ok(RoutedItem::Error(Error::Shutdown))));
    assert!(routes.is_empty());
}

#[test]
fn deliver_hands_the_item_back_when_unrouted() {
    let routes = table::<RequestId>();
    let item = routes.deliver(&RequestId::nth(1), RoutedItem::Error(Error::Cancelled));
    assert!(matches!(item, Err(RoutedItem::Error(Error::Cancelled))));
}

/// Two subscriptions under one key both receive each item; registering a
/// lease again replaces its route instead of adding a second.
#[test]
fn insert_keeps_other_leases_and_replaces_the_same_lease() {
    let routes = table();
    let (first, first_receiver, _first_lease) = route();
    let (second, second_receiver, second_lease) = route();
    let (again, again_receiver, _) = route();
    routes.insert(OrderId::from(7), first);
    routes.insert(OrderId::from(7), second);
    routes.insert(
        OrderId::from(7),
        TestRoute {
            lease: second_lease.downgrade(),
            ..again
        },
    );

    routes.deliver(&OrderId::from(7), RoutedItem::Error(Error::Cancelled)).unwrap();

    let counts = [items(&first_receiver).len(), items(&second_receiver).len(), items(&again_receiver).len()];
    assert_eq!(counts, [1, 0, 1]);
}

/// A route stays superseded once a later route under its key is removed: an
/// error frame reaches it as a notice, and a lone route still gets the error.
#[test]
fn superseded_route_gets_errors_as_notices_after_the_newer_route_goes() {
    let routes = table();
    let (first, first_receiver, _first_lease) = route();
    let (second, _second_receiver, second_lease) = route();
    let (lone, lone_receiver, _lone_lease) = route();
    routes.insert(OrderId::from(7), first);
    routes.insert(OrderId::from(7), second);
    routes.mark_written(&OrderId::from(7), &second_lease.downgrade());
    routes.remove_if_same(OrderId::from(7), &second_lease.downgrade());
    routes.insert(OrderId::from(8), lone);
    let refusal = || RoutedItem::Error(Error::Notice(crate::Notice::synthesized(10148, "can not be cancelled".into())));

    routes.deliver(&OrderId::from(7), refusal()).unwrap();
    routes.deliver(&OrderId::from(8), refusal()).unwrap();

    let first_items = items(&first_receiver);
    let lone_items = items(&lone_receiver);
    assert!(
        matches!(first_items.as_slice(), [RoutedItem::Notice(n)] if n.code == 10148),
        "{first_items:?}"
    );
    assert!(
        matches!(lone_items.as_slice(), [RoutedItem::Error(Error::Notice(n))] if n.code == 10148),
        "{lone_items:?}"
    );
}

/// `mark_written` marks only the routes registered before the given
/// lease: a route registered after it, whose request is still being written,
/// keeps getting errors once the given route goes.
#[test]
fn mark_written_spares_routes_registered_after_the_lease() {
    let routes = table();
    let (first, first_receiver, _first_lease) = route();
    let (second, _second_receiver, second_lease) = route();
    let (third, third_receiver, _third_lease) = route();
    routes.insert(OrderId::from(7), first);
    routes.insert(OrderId::from(7), second);
    routes.insert(OrderId::from(7), third);
    routes.mark_written(&OrderId::from(7), &second_lease.downgrade());
    routes.remove_if_same(OrderId::from(7), &second_lease.downgrade());
    let refusal = RoutedItem::Error(Error::Notice(crate::Notice::synthesized(105, "does not match".into())));

    routes.deliver(&OrderId::from(7), refusal).unwrap();

    let first_items = items(&first_receiver);
    let third_items = items(&third_receiver);
    assert!(
        matches!(first_items.as_slice(), [RoutedItem::Notice(n)] if n.code == 105),
        "{first_items:?}"
    );
    assert!(
        matches!(third_items.as_slice(), [RoutedItem::Error(Error::Notice(n))] if n.code == 105),
        "{third_items:?}"
    );
}

/// Removing one subscription's route leaves the others under the key.
#[test]
fn remove_if_same_keeps_the_other_routes_under_the_key() {
    let routes = table();
    let (first, _first_receiver, first_lease) = route();
    let (second, second_receiver, _second_lease) = route();
    routes.insert(OrderId::from(7), first);
    routes.insert(OrderId::from(7), second);

    assert!(routes.remove_if_same(OrderId::from(7), &first_lease.downgrade()));
    routes.deliver(&OrderId::from(7), RoutedItem::Error(Error::Cancelled)).unwrap();

    assert_eq!(items(&second_receiver).len(), 1);
    assert_eq!(routes.len(), 1);
}

#[test]
fn remove_if_same_spares_a_replacement() {
    let routes = table();
    let (stale, _stale_receiver, stale_lease) = route();
    routes.insert(RequestId::nth(1), stale);
    let (replacement, _receiver, _lease) = route();
    routes.insert(RequestId::nth(1), replacement);

    assert!(routes.remove_if_same(RequestId::nth(1), &stale_lease.downgrade()));

    assert!(routes.contains(&RequestId::nth(1)));
}

/// Aliases of one subscription sit under several keys; removing its lease
/// clears them all and leaves other leases' routes.
#[test]
fn remove_all_same_counts_every_key() {
    let routes = table();
    let (route_a, _receiver_a, lease) = route();
    let route_b = route_a.alias();
    let (other, _other_receiver, _other_lease) = route();
    routes.insert("exec-1".to_string(), route_a);
    routes.insert("exec-2".to_string(), route_b);
    routes.insert("exec-2".to_string(), other);

    assert_eq!(routes.remove_all_same(&lease.downgrade()), 2);

    assert!(!routes.contains(&"exec-1".to_string()));
    assert!(routes.contains(&"exec-2".to_string()));
}

#[test]
fn deliver_aliased_aliases_the_route() {
    let routes = table();
    let aliases = table::<String>();
    let (route, receiver, lease) = route();
    routes.insert(RequestId::nth(1), route);
    let alias = "exec-1".to_string();

    routes
        .deliver_aliased(&RequestId::nth(1), RoutedItem::Error(Error::Cancelled), Some(&alias), &aliases)
        .unwrap();
    aliases.deliver(&alias, Error::ConnectionReset.into()).unwrap();

    let items = items(&receiver);
    assert!(items.len() == 2 && is_reset(&items[1]), "{items:?}");
    assert!(
        aliases.newest(&alias, |route| route.lease.is(&lease.downgrade())).unwrap(),
        "alias holds another lease"
    );
}

#[test]
fn deliver_aliased_without_alias_registers_none() {
    let routes = table();
    let aliases = table::<String>();
    let (route, receiver, _lease) = route();
    routes.insert(RequestId::nth(1), route);

    routes
        .deliver_aliased(&RequestId::nth(1), RoutedItem::Error(Error::Cancelled), None, &aliases)
        .unwrap();

    assert_eq!(items(&receiver).len(), 1);
    assert!(aliases.is_empty());
}

#[test]
fn deliver_aliased_hands_the_item_back_when_unrouted() {
    let routes = table::<RequestId>();
    let aliases = table::<String>();

    let item = routes.deliver_aliased(
        &RequestId::nth(1),
        RoutedItem::Error(Error::Cancelled),
        Some(&"exec-1".to_string()),
        &aliases,
    );

    assert!(matches!(item, Err(RoutedItem::Error(Error::Cancelled))));
    assert!(aliases.is_empty(), "unrouted item was aliased");
}

#[test]
fn release_spares_a_live_route() {
    let routes = table();
    let (route, _receiver, lease) = route();
    let lease_ref = lease.downgrade();
    let clone = lease.clone();
    routes.insert(RequestId::nth(1), route);

    drop(lease);
    assert!(!routes.release(RequestId::nth(1), &lease_ref));
    assert!(routes.contains(&RequestId::nth(1)), "route removed while a clone holds the lease");

    drop(clone);
    assert!(routes.release(RequestId::nth(1), &lease_ref));
    assert!(!routes.contains(&RequestId::nth(1)), "dead route kept");
}

/// A stale signal finds a dead replacement under its key: not its own, so the
/// replacement's signal is left to remove it.
#[test]
fn release_spares_another_leases_route() {
    let routes = table();
    let (_, _, stale) = route();
    let (replacement, _receiver, lease) = route();
    routes.insert(RequestId::nth(1), replacement);
    drop(lease);

    routes.release(RequestId::nth(1), &stale.downgrade());

    assert!(routes.contains(&RequestId::nth(1)));
}

#[test]
fn prune_dead_drops_only_dead_routes() {
    let routes = table();
    let (live, _receiver, _lease) = route();
    let (dead, _receiver, _) = route();
    routes.insert("live".to_string(), live);
    routes.insert("dead".to_string(), dead);

    routes.prune_dead();

    assert!(routes.contains(&"live".to_string()));
    assert!(!routes.contains(&"dead".to_string()));
}

/// A panic under the route lock must not take every later route and
/// teardown down with it.
#[test]
fn recovers_from_a_poisoned_lock() {
    let routes = table();
    let (route, receiver, _lease) = route();
    routes.insert(RequestId::nth(1), route);
    poison_with(|| routes.routes.write().unwrap());
    assert!(routes.routes.is_poisoned());

    routes.deliver(&RequestId::nth(1), RoutedItem::Error(Error::Cancelled)).unwrap();
    routes.clear();

    assert_eq!(items(&receiver).len(), 1);
    assert_eq!(routes.len(), 0);
}

/// A route's write state: unwritten, superseded.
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
        let state = |&(unwritten, superseded): &Flags| WriteState { unwritten, superseded };
        assert_eq!(error_target(routes, state), *expected, "{label}");
    }
}
