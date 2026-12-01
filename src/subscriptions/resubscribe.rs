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

/// What to do with an `open()` result.
enum Opened<S> {
    Subscribed(S),
    /// Connection lost before the request went out: wait, then open again.
    Lost,
    Failed(Error),
}

impl<S> From<Result<S, Error>> for Opened<S> {
    fn from(result: Result<S, Error>) -> Self {
        match result {
            Ok(subscription) => Opened::Subscribed(subscription),
            Err(e) if e.is_connection_lost() => Opened::Lost,
            Err(e) => Opened::Failed(e),
        }
    }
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
                // Done unless an arm puts a live state back.
                match std::mem::replace(&mut self.state, State::Done) {
                    State::Done => return None,
                    State::Opening { gap } => {
                        let watch = T::ENDED_BY_FARM_LOSS.then(|| FarmWatch::new(self.client.notice_stream()));
                        match Opened::from((self.open)()) {
                            Opened::Subscribed(subscription) => {
                                self.state = State::Reading(subscription, watch);
                                if let Some(gap) = gap {
                                    return Some(Ok(SubscriptionItem::Gap(gap)));
                                }
                            }
                            Opened::Lost => {
                                if let Err(e) = self.client.wait_connected() {
                                    return Some(Err(e));
                                }
                                self.state = State::Opening { gap };
                            }
                            Opened::Failed(e) => return Some(Err(e)),
                        }
                    }
                    State::Reading(subscription, mut watch) => {
                        if let Some(watch) = &mut watch {
                            watch.catch_up();
                        }
                        match subscription.next() {
                            Some(Err(e)) if e.is_connection_lost() => {
                                // Its request died with the old session; dropping it sends no cancel.
                                drop(subscription);
                                if let Err(e) = self.client.wait_connected() {
                                    return Some(Err(e));
                                }
                                self.state = State::Opening { gap: Some(Gap::Reconnected) };
                            }
                            Some(Ok(item)) => {
                                // A finished snapshot sends nothing more, and its
                                // channel stays open: end here rather than wait,
                                // and resend it after a later reconnect.
                                if !subscription.snapshot_ended() {
                                    self.state = State::Reading(subscription, watch);
                                }
                                return Some(Ok(item));
                            }
                            // Dropping the ended subscription still writes the cancel, which TWS leaves unanswered.
                            Some(Err(e)) => match ended(e, watch) {
                                Ended::FarmLost(watch) => self.state = State::Waiting(watch),
                                Ended::Failed(e) => return Some(Err(e)),
                            },
                            None => return None,
                        }
                    }
                    State::Waiting(mut watch) => {
                        watch.catch_up();
                        loop {
                            match watch.recovery.recovery() {
                                Recovery::Reopen { gap } => {
                                    self.state = State::Opening { gap: reopened(gap) };
                                    break;
                                }
                                Recovery::Waiting => match watch.notices.next() {
                                    Some(event) => watch.recovery.observe(&event),
                                    // The client shut down, or its reconnect gave up.
                                    None => return Some(Err(self.client.wait_connected().err().unwrap_or(Error::Shutdown))),
                                },
                            }
                        }
                    }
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
                match state {
                    State::Done => return None,
                    State::Opening { gap } => {
                        let watch = T::ENDED_BY_FARM_LOSS.then(|| FarmWatch::new(client.notice_stream()));
                        match Opened::from(open().await) {
                            Opened::Subscribed(subscription) => {
                                state = State::Reading(subscription, watch);
                                if let Some(gap) = gap {
                                    return Some((Ok(SubscriptionItem::Gap(gap)), (state, open)));
                                }
                            }
                            Opened::Lost => {
                                if let Err(e) = client.wait_connected().await {
                                    return Some((Err(e), (State::Done, open)));
                                }
                                // `state` is still `Opening { gap }`: the match only copied `gap`.
                            }
                            Opened::Failed(e) => return Some((Err(e), (State::Done, open))),
                        }
                    }
                    State::Reading(mut subscription, mut watch) => {
                        if let Some(watch) = &mut watch {
                            watch.catch_up();
                        }
                        match subscription.next().await {
                            Some(Err(e)) if e.is_connection_lost() => {
                                // Its request died with the old session; dropping it sends no cancel.
                                drop(subscription);
                                if let Err(e) = client.wait_connected().await {
                                    return Some((Err(e), (State::Done, open)));
                                }
                                state = State::Opening { gap: Some(Gap::Reconnected) };
                            }
                            Some(Ok(item)) => {
                                // As in the sync iterator: a finished snapshot ends the stream.
                                let next = if subscription.snapshot_ended() {
                                    State::Done
                                } else {
                                    State::Reading(subscription, watch)
                                };
                                return Some((Ok(item), (next, open)));
                            }
                            // Dropping the ended subscription still writes the cancel, which TWS leaves unanswered.
                            Some(Err(e)) => match ended(e, watch) {
                                Ended::FarmLost(watch) => state = State::Waiting(watch),
                                Ended::Failed(e) => return Some((Err(e), (State::Done, open))),
                            },
                            None => return None,
                        }
                    }
                    State::Waiting(mut watch) => {
                        watch.catch_up();
                        state = loop {
                            match watch.recovery.recovery() {
                                Recovery::Reopen { gap } => break State::Opening { gap: reopened(gap) },
                                Recovery::Waiting => match watch.notices.next().await {
                                    Some(event) => watch.recovery.observe(&event),
                                    // The client shut down, or its reconnect gave up.
                                    None => {
                                        let error = client.wait_connected().await.err().unwrap_or(Error::Shutdown);
                                        return Some((Err(error), (State::Done, open)));
                                    }
                                },
                            }
                        };
                    }
                }
            }
        })
    }
}

#[cfg(test)]
#[path = "resubscribe_tests.rs"]
mod tests;
