//! Resubscribe a stream across transport reconnects: the packaged form of the
//! `is_connection_lost` → `wait_connected` → resubscribe loop.
//!
//! Both clients offer `Client::resubscribing` and `Client::resubscribing_with_interruptions`.
//! Only types marked [`Resubscribable`] are accepted.

use crate::errors::Error;
use crate::messages::{Notice, LIVE_UPDATES_DISCONNECTED_CODE};
use crate::subscriptions::farm_recovery::{FarmRecovery, Recovery};
use crate::subscriptions::{Gap, StreamDecoder, SubscriptionItem};

/// An item from `Client::resubscribing_with_interruptions`.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum ResubscriptionItem<T> {
    /// Data, a notice, or a gap from the resubscribing stream.
    Item(SubscriptionItem<T>),
    /// TWS ended a live historical bar request with notice 10182.
    Interrupted {
        /// The notice sent by TWS for the ended request.
        notice: Notice,
        /// The ended request's socket generation on this client, using the
        /// same counter as [`LinkState::session`](crate::notices::LinkState::session).
        session: u64,
    },
}

impl<T> ResubscriptionItem<T> {
    pub(crate) fn into_item(self) -> Option<SubscriptionItem<T>> {
        match self {
            Self::Item(item) => Some(item),
            Self::Interrupted { .. } => None,
        }
    }
}

/// Stream item types that are safe to resubscribe after a reconnect.
///
/// Sealed. The accepted streams, and what each repeats after a resubscribe, are
/// listed on `Client::resubscribing`. Order types are excluded (a resubscribe
/// would place, cancel or exercise again), and so are requests that end on their
/// own (contract details, option chains). Historical bars are the exception:
/// `subscribe` shares [`HistoricalDataFrame`](crate::market_data::historical::HistoricalDataFrame)
/// with `subscribe_with_updates`, so a `subscribe` cut by a reconnect before
/// `End` is sent again from the start; the stream ends after `End`. Display
/// groups are left out: their
/// `DisplayGroupSubscription` wrapper isn't a `Subscription`.
#[allow(private_bounds)]
pub trait Resubscribable: StreamDecoder<Self> + Sized {}

macro_rules! resubscribable {
    ($($ty:ty),* $(,)?) => {
        $(impl Resubscribable for $ty {})*
    };
}

resubscribable!(
    crate::market_data::realtime::TickTypes,
    crate::market_data::realtime::Bar,
    crate::market_data::TickLast,
    crate::market_data::TickBidAsk,
    crate::market_data::TickMidpoint,
    crate::market_data::realtime::MarketDepths,
    crate::market_data::historical::HistoricalDataFrame,
    crate::accounts::AccountUpdate,
    crate::accounts::AccountUpdateMulti,
    crate::accounts::AccountSummaryResult,
    crate::accounts::PositionUpdate,
    crate::accounts::PositionUpdateMulti,
    crate::accounts::PnL,
    crate::accounts::PnLSingle,
    Vec<crate::scanner::ScannerData>,
    crate::news::NewsBulletin,
);

/// Where the loop is. Shared by the sync iterator and the async stream.
enum State<S, T> {
    /// Opening a subscription; `gap` is yielded before its first item when it
    /// replaces one the reconnect killed or TWS ended with 10182.
    Opening {
        gap: Option<Gap>,
    },
    /// Reading the subscription, with the link state it was opened in for a
    /// type TWS can end with 10182 ([`StreamDecoder::ENDED_BY_FARM_LOSS`]).
    Reading(Reading<S, T>),
    /// TWS ended the request with 10182: wait for the client's link state to
    /// report a recovery, looking again on each notice.
    Waiting(FarmRecovery),
    Done,
}

struct Reading<S, T> {
    subscription: S,
    watch: Option<FarmRecovery>,
    interruption_reported: bool,
    buffered: Option<SubscriptionItem<T>>,
}

/// Where `error` leaves a watched or unwatched stream: the link state to wait
/// on when TWS ended the request with 10182, or the error to yield.
enum Ended {
    FarmLost { notice: Notice, watch: FarmRecovery },
    Failed(Error),
}

fn ended(error: Error, watch: Option<FarmRecovery>) -> Ended {
    match (error, watch) {
        (Error::Notice(notice), Some(watch)) if notice.code == LIVE_UPDATES_DISCONNECTED_CODE => {
            log::warn!("{notice}: waiting for TWS to report the HMDS farm back before reopening the request");
            Ended::FarmLost { notice, watch }
        }
        (error, _) => Ended::Failed(error),
    }
}

/// The gap to yield before the reopened request's first item.
fn reopened(gap: Gap) -> Option<Gap> {
    log::info!("reopening a request TWS ended with 10182: {gap}");
    Some(gap)
}

/// What a driver does next. The decisions are made once, by [`opened`],
/// [`read`], [`waited`] and [`notices_ended`]; the sync iterator and the
/// async stream only carry out the step and do the I/O it names.
/// [`State::Done`] ends the stream.
enum Step<S, T> {
    /// Go on in the state, yielding nothing.
    Continue(State<S, T>),
    /// Yield the item, then go on in the state.
    Yield(Result<ResubscriptionItem<T>, Error>, State<S, T>),
    /// Wait for the client to reconnect, then go on in the state; if it can't,
    /// yield its error and end.
    WaitConnected(State<S, T>),
}

/// The step after `open()` returned `result`, in [`State::Opening`] with `gap`.
fn opened<S, T>(result: Result<S, Error>, gap: Option<Gap>, watch: Option<FarmRecovery>) -> Step<S, T> {
    match result {
        Ok(subscription) => {
            let state = State::Reading(Reading {
                subscription,
                watch,
                interruption_reported: false,
                buffered: None,
            });
            match gap {
                Some(gap) => Step::Yield(Ok(ResubscriptionItem::Item(SubscriptionItem::Gap(gap))), state),
                None => Step::Continue(state),
            }
        }
        // Lost before the request went out: wait, then open again.
        Err(e) if e.is_connection_lost() => Step::WaitConnected(State::Opening { gap }),
        Err(e) => Step::Yield(Err(e), State::Done),
    }
}

/// The step after `subscription` returned `next`. `snapshot_ended` is whether
/// that item was a finished snapshot's last.
fn read<S, T>(
    next: Option<Result<SubscriptionItem<T>, Error>>,
    mut reading: Reading<S, T>,
    snapshot_ended: bool,
    session: u64,
    interruption: impl FnOnce(&S) -> Option<Notice>,
) -> Step<S, T> {
    match next {
        Some(Err(e)) if e.is_connection_lost() => {
            // Its request died with the old session; dropping it sends no cancel.
            drop(reading.subscription);
            Step::WaitConnected(State::Opening { gap: Some(Gap::Reconnected) })
        }
        // A finished snapshot sends nothing more and its channel stays open:
        // end here rather than block, and don't resend it after a later reconnect.
        Some(Ok(item)) => {
            // Check after reading so a 10182 routed while the read was pending
            // can precede the item that woke it.
            if let Some(notice) = reading
                .watch
                .as_ref()
                .filter(|_| !reading.interruption_reported)
                .and_then(|_| interruption(&reading.subscription))
            {
                reading.interruption_reported = true;
                reading.buffered = Some(item);
                return Step::Yield(Ok(ResubscriptionItem::Interrupted { notice, session }), State::Reading(reading));
            }
            let state = if snapshot_ended { State::Done } else { State::Reading(reading) };
            Step::Yield(Ok(ResubscriptionItem::Item(item)), state)
        }
        // Dropping the ended subscription still writes the cancel.
        Some(Err(e)) => match ended(e, reading.watch) {
            Ended::FarmLost { watch, .. } if reading.interruption_reported => Step::Continue(State::Waiting(watch)),
            Ended::FarmLost { notice, watch } => Step::Yield(Ok(ResubscriptionItem::Interrupted { notice, session }), State::Waiting(watch)),
            Ended::Failed(e) => Step::Yield(Err(e), State::Done),
        },
        None => Step::Continue(State::Done),
    }
}

/// The step in [`State::Waiting`] once the link state says `recovery`;
/// `None` to wait for another notice.
fn waited<S, T>(recovery: Recovery) -> Option<Step<S, T>> {
    match recovery {
        Recovery::Reopen { gap } => Some(Step::Continue(State::Opening { gap: reopened(gap) })),
        Recovery::Waiting => None,
    }
}

/// The step when the notice stream ended in [`State::Waiting`]: the client
/// shut down, or its reconnect gave up. `connected` is `wait_connected`'s result.
fn notices_ended<S, T>(connected: Result<(), Error>) -> Step<S, T> {
    Step::Yield(Err(connected.err().unwrap_or(Error::Shutdown)), State::Done)
}

#[cfg(feature = "sync")]
pub use sync_impl::Resubscribing;

#[cfg(feature = "sync")]
mod sync_impl {
    use super::*;
    use crate::client::sync::Client;
    use crate::subscriptions::sync::Subscription;

    /// Blocking iterator returned by
    /// [`Client::resubscribing`](crate::client::blocking::Client::resubscribing).
    #[must_use = "iterators are lazy and do nothing unless consumed"]
    pub struct Resubscribing<'a, T: Resubscribable, F> {
        client: &'a Client,
        open: F,
        state: State<Subscription<T>, T>,
    }

    impl<'a, T: Resubscribable, F> Resubscribing<'a, T, F> {
        pub(crate) fn new(client: &'a Client, open: F) -> Self {
            Self {
                client,
                open,
                state: State::Opening { gap: None },
            }
        }
    }

    impl<T, F> Iterator for Resubscribing<'_, T, F>
    where
        T: Resubscribable,
        F: FnMut() -> Result<Subscription<T>, Error>,
    {
        type Item = Result<SubscriptionItem<T>, Error>;

        fn next(&mut self) -> Option<Self::Item> {
            std::iter::from_fn(|| self.next_event()).find_map(|event| event.map(ResubscriptionItem::into_item).transpose())
        }
    }

    impl<T, F> Resubscribing<'_, T, F>
    where
        T: Resubscribable,
        F: FnMut() -> Result<Subscription<T>, Error>,
    {
        pub(crate) fn next_event(&mut self) -> Option<Result<ResubscriptionItem<T>, Error>> {
            loop {
                // Done unless the step puts a state back.
                let step = match std::mem::replace(&mut self.state, State::Done) {
                    State::Done => return None,
                    State::Opening { gap } => {
                        let watch = T::ENDED_BY_FARM_LOSS.then(|| FarmRecovery::opened(&self.client.link_state()));
                        opened((self.open)(), gap, watch)
                    }
                    State::Reading(mut reading) => {
                        let next = match reading.buffered.take() {
                            Some(item) => Some(Ok(item)),
                            None => reading.subscription.next(),
                        };
                        let snapshot_ended = reading.subscription.snapshot_ended();
                        let session = reading.subscription.session();
                        read(next, reading, snapshot_ended, session, Subscription::interruption)
                    }
                    State::Waiting(recovery) => {
                        // Opened before the first look, so a notice after it wakes the wait.
                        let notices = self.client.notice_stream();
                        loop {
                            if let Some(step) = waited(recovery.recovery(&self.client.link_state())) {
                                break step;
                            }
                            if notices.next().is_none() {
                                break notices_ended(self.client.wait_connected());
                            }
                        }
                    }
                };
                match step {
                    Step::Continue(state) => self.state = state,
                    Step::Yield(item, state) => {
                        self.state = state;
                        return Some(item);
                    }
                    Step::WaitConnected(state) => match self.client.wait_connected() {
                        Ok(()) => self.state = state,
                        Err(e) => return Some(Err(e)),
                    },
                }
            }
        }
    }
}

#[cfg(feature = "async")]
pub(crate) use async_impl::resubscribing_with_interruptions;

#[cfg(feature = "async")]
mod async_impl {
    use std::future::Future;

    use futures::{Stream, StreamExt};

    use super::*;
    use crate::client::r#async::Client;
    use crate::subscriptions::r#async::Subscription;

    /// The stream behind the async resubscribing methods.
    pub(crate) fn resubscribing_with_interruptions<'a, T, F, Fut>(
        client: &'a Client,
        open: F,
    ) -> impl Stream<Item = Result<ResubscriptionItem<T>, Error>> + 'a
    where
        T: Resubscribable + Send + 'static,
        F: FnMut() -> Fut + 'a,
        Fut: Future<Output = Result<Subscription<T>, Error>> + 'a,
    {
        let start: State<Subscription<T>, T> = State::Opening { gap: None };
        futures::stream::unfold((start, open), move |(mut state, mut open)| async move {
            loop {
                let step = match state {
                    State::Done => return None,
                    State::Opening { gap } => {
                        let watch = T::ENDED_BY_FARM_LOSS.then(|| FarmRecovery::opened(&client.link_state()));
                        opened(open().await, gap, watch)
                    }
                    State::Reading(mut reading) => {
                        let next = match reading.buffered.take() {
                            Some(item) => Some(Ok(item)),
                            None => reading.subscription.next().await,
                        };
                        let snapshot_ended = reading.subscription.snapshot_ended();
                        let session = reading.subscription.session();
                        read(next, reading, snapshot_ended, session, Subscription::interruption)
                    }
                    State::Waiting(recovery) => {
                        // Opened before the first look, so a notice after it wakes the wait;
                        // a lag yields `Gap::Lagged`, which wakes it too.
                        let mut notices = client.notice_stream();
                        loop {
                            if let Some(step) = waited(recovery.recovery(&client.link_state())) {
                                break step;
                            }
                            if notices.next().await.is_none() {
                                break notices_ended(client.wait_connected().await);
                            }
                        }
                    }
                };
                state = match step {
                    Step::Continue(state) => state,
                    Step::Yield(item, state) => return Some((item, (state, open))),
                    Step::WaitConnected(state) => match client.wait_connected().await {
                        Ok(()) => state,
                        Err(e) => return Some((Err(e), (State::Done, open))),
                    },
                };
            }
        })
    }
}

#[cfg(test)]
#[path = "resubscribe_tests.rs"]
mod tests;
