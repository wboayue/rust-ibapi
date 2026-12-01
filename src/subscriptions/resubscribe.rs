//! Resubscribe a stream across transport reconnects: the packaged form of the
//! `is_connection_lost` → `wait_connected` → resubscribe loop.
//!
//! Entry points are `Client::resubscribing` (sync and async). Only types marked
//! [`Resubscribable`] are accepted, so the helper can't re-send a request that
//! places, cancels or exercises.

use crate::errors::Error;
use crate::messages::LIVE_UPDATES_DISCONNECTED_CODE;
use crate::subscriptions::farm_recovery::{FarmRecovery, Recovery};
use crate::subscriptions::{Gap, StreamDecoder, SubscriptionItem};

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
/// `W` is the client's notice stream.
enum State<S, W> {
    /// Opening a subscription; `gap` is yielded before its first item when it
    /// replaces one the reconnect killed or TWS ended with 10182.
    Opening {
        gap: Option<Gap>,
    },
    /// Reading the subscription, with the farm watch for a type TWS can end
    /// with 10182 ([`StreamDecoder::ENDED_BY_FARM_LOSS`]).
    Reading(S, Option<FarmWatch<W>>),
    /// TWS ended the request with 10182: wait for it to report a recovery.
    Waiting(FarmWatch<W>),
    Done,
}

/// The notices since the request was opened, and what they add up to.
/// Opened before the request is sent, so a farm notice dispatched before the
/// 10182 is read is not missed. Drained only between items: on the async
/// client a long quiet stretch can lag it, which reads as "reopen now" and is
/// harmless, since TWS holds a request sent before it recovers.
struct FarmWatch<W> {
    notices: W,
    recovery: FarmRecovery,
}

impl<W> FarmWatch<W> {
    fn new(notices: W) -> Self {
        Self {
            notices,
            recovery: FarmRecovery::default(),
        }
    }
}

/// Where `error` leaves a watched or unwatched stream: the watch to wait on
/// when TWS ended the request with 10182, or the error to yield.
enum Ended<W> {
    FarmLost(FarmWatch<W>),
    Failed(Error),
}

fn ended<W>(error: Error, watch: Option<FarmWatch<W>>) -> Ended<W> {
    match (error, watch) {
        (Error::Notice(notice), Some(watch)) if notice.code == LIVE_UPDATES_DISCONNECTED_CODE => {
            log::warn!("{notice}: waiting for TWS to report the HMDS farm back before reopening the request");
            Ended::FarmLost(watch)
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
/// [`read`] and [`waited`]; the sync iterator and the async stream only carry
/// out the step and do the I/O it names.
enum Step<S, W, T> {
    /// Go on in the state, yielding nothing.
    Continue(State<S, W>),
    /// Yield the item, then go on in the state.
    Yield(Result<SubscriptionItem<T>, Error>, State<S, W>),
    /// Wait for the client to reconnect, then go on in the state; if it can't,
    /// yield its error and end.
    WaitConnected(State<S, W>),
    /// End the stream.
    End,
}

/// The step after `open()` returned `result`, in [`State::Opening`] with `gap`.
fn opened<S, W, T>(result: Result<S, Error>, gap: Option<Gap>, watch: Option<FarmWatch<W>>) -> Step<S, W, T> {
    match result {
        Ok(subscription) => {
            let state = State::Reading(subscription, watch);
            match gap {
                Some(gap) => Step::Yield(Ok(SubscriptionItem::Gap(gap)), state),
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
fn read<S, W, T>(
    next: Option<Result<SubscriptionItem<T>, Error>>,
    subscription: S,
    watch: Option<FarmWatch<W>>,
    snapshot_ended: bool,
) -> Step<S, W, T> {
    match next {
        Some(Err(e)) if e.is_connection_lost() => {
            // Its request died with the old session; dropping it sends no cancel.
            drop(subscription);
            Step::WaitConnected(State::Opening { gap: Some(Gap::Reconnected) })
        }
        // A finished snapshot ends the stream: a reconnect after it must not
        // send the snapshot again.
        Some(Ok(item)) if snapshot_ended => Step::Yield(Ok(item), State::Done),
        Some(Ok(item)) => Step::Yield(Ok(item), State::Reading(subscription, watch)),
        // Dropping the ended subscription still writes the cancel, which TWS leaves unanswered.
        Some(Err(e)) => match ended(e, watch) {
            Ended::FarmLost(watch) => Step::Continue(State::Waiting(watch)),
            Ended::Failed(e) => Step::Yield(Err(e), State::Done),
        },
        None => Step::End,
    }
}

/// The step in [`State::Waiting`] once the notices read so far say
/// `recovery`; `None` to read another notice.
fn waited<S, W, T>(recovery: Recovery) -> Option<Step<S, W, T>> {
    match recovery {
        Recovery::Reopen { gap } => Some(Step::Continue(State::Opening { gap: reopened(gap) })),
        Recovery::Waiting => None,
    }
}

/// The step when the notice stream ended in [`State::Waiting`]: the client
/// shut down, or its reconnect gave up. `connected` is `wait_connected`'s result.
fn notices_ended<S, W, T>(connected: Result<(), Error>) -> Step<S, W, T> {
    Step::Yield(Err(connected.err().unwrap_or(Error::Shutdown)), State::Done)
}

#[cfg(feature = "sync")]
pub use sync_impl::Resubscribing;

#[cfg(feature = "sync")]
mod sync_impl {
    use super::*;
    use crate::client::sync::Client;
    use crate::subscriptions::notice_stream::sync_impl::NoticeStream;
    use crate::subscriptions::sync::Subscription;

    impl FarmWatch<NoticeStream> {
        /// Observe every notice already queued.
        fn catch_up(&mut self) {
            while let Some(event) = self.notices.try_next() {
                self.recovery.observe(&event);
            }
        }
    }

    /// Blocking iterator returned by
    /// [`Client::resubscribing`](crate::client::blocking::Client::resubscribing).
    #[must_use = "iterators are lazy and do nothing unless consumed"]
    pub struct Resubscribing<'a, T: Resubscribable, F> {
        client: &'a Client,
        open: F,
        state: State<Subscription<T>, NoticeStream>,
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
            loop {
                // Done unless the step puts a state back.
                let step = match std::mem::replace(&mut self.state, State::Done) {
                    State::Done => return None,
                    State::Opening { gap } => {
                        let watch = T::ENDED_BY_FARM_LOSS.then(|| FarmWatch::new(self.client.notice_stream()));
                        opened((self.open)(), gap, watch)
                    }
                    State::Reading(subscription, mut watch) => {
                        if let Some(watch) = &mut watch {
                            watch.catch_up();
                        }
                        let next = subscription.next();
                        let snapshot_ended = subscription.snapshot_ended();
                        read(next, subscription, watch, snapshot_ended)
                    }
                    State::Waiting(mut watch) => {
                        watch.catch_up();
                        loop {
                            if let Some(step) = waited(watch.recovery.recovery()) {
                                break step;
                            }
                            match watch.notices.next() {
                                Some(event) => watch.recovery.observe(&event),
                                None => break notices_ended(self.client.wait_connected()),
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
                    Step::End => return None,
                }
            }
        }
    }
}

#[cfg(feature = "async")]
pub(crate) use async_impl::resubscribing;

#[cfg(feature = "async")]
mod async_impl {
    use std::future::Future;

    use futures::{Stream, StreamExt};

    use super::*;
    use crate::client::r#async::Client;
    use crate::subscriptions::notice_stream::async_impl::NoticeStream;
    use crate::subscriptions::r#async::Subscription;

    impl FarmWatch<NoticeStream> {
        /// Observe every notice already queued.
        fn catch_up(&mut self) {
            while let Some(event) = self.notices.try_next() {
                self.recovery.observe(&event);
            }
        }
    }

    /// The stream behind the async `Client::resubscribing`.
    pub(crate) fn resubscribing<'a, T, F, Fut>(client: &'a Client, open: F) -> impl Stream<Item = Result<SubscriptionItem<T>, Error>> + 'a
    where
        T: Resubscribable + Send + 'static,
        F: FnMut() -> Fut + 'a,
        Fut: Future<Output = Result<Subscription<T>, Error>> + 'a,
    {
        let start: State<Subscription<T>, NoticeStream> = State::Opening { gap: None };
        futures::stream::unfold((start, open), move |(mut state, mut open)| async move {
            loop {
                let step = match state {
                    State::Done => return None,
                    State::Opening { gap } => {
                        let watch = T::ENDED_BY_FARM_LOSS.then(|| FarmWatch::new(client.notice_stream()));
                        opened(open().await, gap, watch)
                    }
                    State::Reading(mut subscription, mut watch) => {
                        if let Some(watch) = &mut watch {
                            watch.catch_up();
                        }
                        let next = subscription.next().await;
                        let snapshot_ended = subscription.snapshot_ended();
                        read(next, subscription, watch, snapshot_ended)
                    }
                    State::Waiting(mut watch) => {
                        watch.catch_up();
                        loop {
                            if let Some(step) = waited(watch.recovery.recovery()) {
                                break step;
                            }
                            match watch.notices.next().await {
                                Some(event) => watch.recovery.observe(&event),
                                None => break notices_ended(client.wait_connected().await),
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
                    Step::End => return None,
                };
            }
        })
    }
}

#[cfg(test)]
#[path = "resubscribe_tests.rs"]
mod tests;
