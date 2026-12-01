//! The registry of request-id, order-id and execution-id routes, shared by
//! the sync and async buses. Each bus supplies its route type, which owns
//! the channel and the capped send ([`Registration`]); the table owns
//! everything keyed: several routes per key, which one takes an error,
//! aliases, removal and teardown.

use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::fmt::{Debug, Display};
use std::hash::Hash;
use std::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};

use log::debug;

use crate::subscriptions::common::RoutedItem;
use crate::transport::common::{read_lock, write_lock, LeaseRef};

/// Where a route's request stands, for picking the route an error frame on
/// its key answers.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WriteState {
    /// Its request is not written yet, so no error frame on the key can answer
    /// it: errors go to the newest written route instead. Cleared by
    /// [`RouteTable::mark_written`].
    pub(crate) unwritten: bool,
    /// Another route was registered under this route's key after it and its
    /// request was written, so an error frame on the key may answer that later
    /// request: it reaches this route as
    /// [`RoutedItem::for_earlier_subscription`], also once the later route is
    /// gone. Only order ids hold several routes, so only their routes get it.
    pub(crate) superseded: bool,
}

/// A bus's registration under a key, its route: a channel to one
/// subscription, and its lease.
pub(crate) trait Registration: Sized {
    /// The subscription's lease: which subscription this is, and whether it lives.
    fn lease(&self) -> &LeaseRef;
    fn write_state(&self) -> WriteState;
    fn write_state_mut(&mut self) -> &mut WriteState;
    /// A bounded route whose stream already ended.
    fn closed(&self) -> bool;
    /// Send `item`, subject to a bounded route's cap. Never blocks. `id` is
    /// for logging only.
    fn deliver(&self, id: &(impl Debug + Display), item: RoutedItem);
    /// Send `item` past any cap; a failed send is ignored (the subscription
    /// is gone and has nobody to tell).
    fn fail(&self, item: RoutedItem);
    /// An unbounded route sharing this one's channel and lease.
    fn alias(&self) -> Self;

    /// This route, waiting for its request to be written; see
    /// [`RouteTable::mark_written`].
    fn unwritten(mut self) -> Self {
        self.write_state_mut().unwritten = true;
        self
    }
}

/// Routes keyed by request id, order id, or execution id. A key can hold
/// several routes: every subscription opened on one order id (`place_order`,
/// a modify, `cancel_order`) receives that order's frames.
#[derive(Debug)]
pub(crate) struct RouteTable<K, R> {
    routes: RwLock<HashMap<K, Vec<R>>>,
}

impl<K: Hash + Eq + Debug + Display, R: Registration> RouteTable<K, R> {
    pub(crate) fn new() -> Self {
        Self {
            routes: RwLock::new(HashMap::new()),
        }
    }

    fn read(&self) -> RwLockReadGuard<'_, HashMap<K, Vec<R>>> {
        read_lock(&self.routes)
    }

    fn write(&self) -> RwLockWriteGuard<'_, HashMap<K, Vec<R>>> {
        write_lock(&self.routes)
    }

    /// Registers `route` under `id` beside the routes already there. A route
    /// with the same lease is replaced, so one subscription never holds two
    /// routes under a key and never receives a frame twice.
    pub(crate) fn insert(&self, id: K, route: R) {
        let mut routes = self.write();
        let registered = routes.entry(id).or_default();
        registered.retain(|other| !other.lease().is(route.lease()));
        registered.push(route);
    }

    /// Record that the request of `id`'s route holding `lease` is written: it
    /// becomes the error target on `id`, and the routes registered before it
    /// are superseded for good. Until then, errors on `id` go to the newest
    /// written route, since none can answer a request not yet sent. A request
    /// whose write fails is never marked, so the earlier routes stay as they were.
    pub(crate) fn mark_written(&self, id: &K, lease: &LeaseRef) {
        let mut routes = self.write();
        let Some(registered) = routes.get_mut(id) else {
            return;
        };
        let Some(position) = registered.iter().position(|route| route.lease().is(lease)) else {
            return;
        };
        registered[position].write_state_mut().unwritten = false;
        for route in &mut registered[..position] {
            route.write_state_mut().superseded = true;
        }
    }

    /// Deliver `item` to each of `id`'s routes; hands it back when nothing is
    /// registered under `id`.
    pub(crate) fn deliver(&self, id: &K, item: RoutedItem) -> Result<(), RoutedItem> {
        self.deliver_then(id, item, |_| {})
    }

    /// Deliver `item` to each of `id`'s routes, then alias each under `alias`
    /// in `aliases` while still holding `id`'s read lock, so a concurrent
    /// cleanup either removes the registration first (no alias is stored) or
    /// prunes the alias after it. Lock order: `self` (read), then `aliases`
    /// (write); nothing takes them the other way round. Hands the item back
    /// when nothing is registered under `id`.
    pub(crate) fn deliver_aliased<A: Hash + Eq + Clone + Debug + Display>(
        &self,
        id: &K,
        item: RoutedItem,
        alias: Option<&A>,
        aliases: &RouteTable<A, R>,
    ) -> Result<(), RoutedItem> {
        self.deliver_then(id, item, |route| {
            if let Some(alias) = alias {
                aliases.insert(alias.clone(), route.alias());
            }
        })
    }

    /// Deliver `item` to each of `id`'s routes and run `then` on each, all
    /// under the read lock. The target route ([`error_target`]) receives
    /// `item` as is; every other route receives
    /// [`RoutedItem::for_earlier_subscription`].
    fn deliver_then(&self, id: &K, item: RoutedItem, then: impl Fn(&R)) -> Result<(), RoutedItem> {
        let routes = self.read();
        let Some(registered) = routes.get(id).filter(|registered| !registered.is_empty()) else {
            return Err(item);
        };
        let target = error_target(registered, |route| route.write_state());
        for (index, route) in registered.iter().enumerate() {
            let item = if Some(index) == target {
                item.clone()
            } else {
                item.for_earlier_subscription()
            };
            route.deliver(id, item);
            then(route);
        }
        Ok(())
    }

    /// Whether a route is registered under `id`.
    #[cfg_attr(not(feature = "sync"), allow(dead_code))]
    pub(crate) fn contains(&self, id: &K) -> bool {
        self.read().contains_key(id)
    }

    /// The number of keys with a route.
    #[cfg_attr(not(feature = "sync"), allow(dead_code))]
    pub(crate) fn len(&self) -> usize {
        self.read().len()
    }

    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.read().is_empty()
    }

    /// Run `f` on the newest of `id`'s routes while holding the read lock, so
    /// no removal can land between the lookup and `f`.
    #[cfg(test)]
    pub(crate) fn newest<T>(&self, id: &K, f: impl FnOnce(&R) -> T) -> Option<T> {
        self.read().get(id).and_then(|routes| routes.last()).map(f)
    }

    /// Remove `id`'s routes that match `pred`, and `id` once none is left;
    /// returns whether any was removed.
    fn remove_if(&self, id: K, pred: impl Fn(&R) -> bool) -> bool {
        let mut routes = self.write();
        let Entry::Occupied(mut registered) = routes.entry(id) else {
            return false;
        };
        let before = registered.get().len();
        registered.get_mut().retain(|route| !pred(route));
        let removed = registered.get().len() < before;
        if registered.get().is_empty() {
            registered.remove();
        }
        removed
    }

    /// Remove every route that fails `keep`, and each key left with none;
    /// returns how many were removed.
    fn retain_routes(&self, keep: impl Fn(&R) -> bool) -> usize {
        let mut routes = self.write();
        let mut removed = 0;
        routes.retain(|_, registered| {
            let before = registered.len();
            registered.retain(&keep);
            removed += before - registered.len();
            !registered.is_empty()
        });
        removed
    }

    /// Remove `id`'s route that holds `lease`, so another registration under
    /// the same id survives; returns whether one was removed.
    pub(crate) fn remove_if_same(&self, id: K, lease: &LeaseRef) -> bool {
        self.remove_if(id, |route| route.lease().is(lease))
    }

    /// Remove `id`'s route that holds `lease`, only if that lease is
    /// dead — every subscription and clone holding it is gone. A stale drop
    /// signal that finds a replacement under the same key, or a clone's drop
    /// while others live, is a no-op; the last holder's signal performs the
    /// removal. A dropping subscription releases its lease before signalling,
    /// so its own signal always sees it dead. Returns whether one was removed.
    #[cfg_attr(not(feature = "async"), allow(dead_code))]
    pub(crate) fn release(&self, id: K, lease: &LeaseRef) -> bool {
        self.remove_if(id, |route| route.lease().is(lease) && !route.lease().is_live())
    }

    /// Remove every route holding `lease`; returns how many were removed.
    #[cfg_attr(not(feature = "sync"), allow(dead_code))]
    pub(crate) fn remove_all_same(&self, lease: &LeaseRef) -> usize {
        self.retain_routes(|route| !route.lease().is(lease))
    }

    /// Drop every route whose lease is dead, so a dropped subscription's
    /// sender (and anything buffered in it) is released. Same liveness rule
    /// as [`release`](Self::release).
    #[cfg_attr(not(feature = "async"), allow(dead_code))]
    pub(crate) fn prune_dead(&self) {
        if self.read().is_empty() {
            return;
        }
        let pruned = self.retain_routes(|route| route.lease().is_live());
        debug!("pruned {pruned} dead routes");
    }

    /// Send `item()` to every route, then clear them all, under one write lock
    /// so a route registered meanwhile can't be cleared unnotified. A closed
    /// bounded route is skipped: its stream already ended.
    pub(crate) fn fail_all(&self, item: impl Fn() -> RoutedItem) {
        let mut routes = self.write();
        for route in routes.values().flatten().filter(|route| !route.closed()) {
            route.fail(item());
        }
        routes.clear();
    }

    /// Clear every route without notifying. For aliases, whose owners are
    /// failed through their own table.
    pub(crate) fn clear(&self) {
        self.write().clear();
    }
}

/// The route on one key that takes a TWS error on it as an error; every other
/// route gets it as a notice ([`RoutedItem::for_earlier_subscription`]).
///
/// The newest route whose request is written and that no later written
/// request superseded: TWS names the order id, not the request, and a request
/// not yet sent cannot be the one it answers. With none, the newest route,
/// unless superseded: the only route, still being written, takes it as before.
fn error_target<R>(routes: &[R], state: impl Fn(&R) -> WriteState) -> Option<usize> {
    routes
        .iter()
        .rposition(|route| state(route) == WriteState::default())
        .or_else(|| routes.len().checked_sub(1).filter(|&newest| !state(&routes[newest]).superseded))
}

#[cfg(test)]
#[path = "route_table_tests.rs"]
mod tests;
