//! Resubscribe a stream across transport reconnects: the packaged form of the
//! `is_connection_lost` → `wait_connected` → resubscribe loop. Also reopens a
//! keep-up-to-date bar request that 10182 ended once the historical-data farms
//! are back.
//!
//! Entry points are `Client::resubscribing` (sync and async). Only types marked
//! [`Resubscribable`] are accepted, so the helper can't re-send a request that
//! places, cancels or exercises.
//!
//! The loop is one pure [`step`]: every decision is a transition there, and the
//! sync iterator and the async stream only carry out its [`Action`]s and report
//! what they saw as the next [`Event`]. The transitions, each with its evidence,
//! are the table in `resubscribe_tests.rs`, mirrored in `docs/state-machines.md`.
//! Two choices stay with the drivers, because each is about which of several
//! things a driver observes first, and a transition only sees the one it reports:
//!
//! - While reading, a farm confirmation is reported before an item that is
//!   already queued. The sync driver checks the farm watch before each read; the
//!   async one selects with `biased`.
//! - [`Read::new`] sorts what a subscription returned into an event: a lost
//!   connection, a 10182, another error, an item or the end.

use std::time::Duration;

use crate::common::state_machine::warn_spec_gap;
use crate::errors::Error;
use crate::messages::{Notice, NoticeCategory, SUBSCRIPTION_DISCONNECTED_CODE};
use crate::subscriptions::{Gap, StreamDecoder, SubscriptionItem};
use crate::transport::farm_watch::{FarmMark, FarmRecovery};

/// Notices from TWS a resubscribed stream yields that the wire facts
/// describe (the stream code table in `resubscribe_tests.rs` gives each its
/// evidence). A routine notice ([`routine`]) is yielded without a gap too; any
/// other is yielded, and logged as a spec gap.
const STREAM_NOTICES: &[i32] = &[165, 2151, 10089, 10167, 10197, 10299];

/// Errors from TWS that the wire facts show ending a stream's request. Any
/// other ends the stream too, and is logged as a spec gap.
const STREAM_ERRORS: &[i32] = &[162, 200, 321, 354, 420, 2151, 10092, 10168, 10189, 10314];

/// The longest wait for the historical-data farms after a 10182 before
/// reopening anyway, in case TWS never reports the farm back. A policy, not a
/// fact: the stream shows nothing while it waits, so the wait is bounded. A
/// reopen sent before the farms return is not lost: one sent with HMDS down
/// was answered 0.24 s after the 1102 (2026-11-27), but in another run one
/// sent at this limit got no answer until it was reopened at the farm's OK,
/// which is why such a reopen is reopened once more when TWS confirms the
/// farms back before its first bar. Live, the farm came back 2 s to 19 min
/// 41 s after the 10182.
const FARM_RECOVERY_LIMIT: Duration = Duration::from_secs(15 * 60);

/// The wait after a 10182 that arrives with no historical-data farm reported
/// down. Nothing then says when the farm is back, and a TWS that answered
/// every reopen with 10182 would otherwise get a new request at once, over
/// and over. Not seen live: every 10182 in the outage runs followed a 2105
/// for its HMDS farm.
const FARM_REOPEN_MINIMUM: Duration = Duration::from_secs(30);

/// How long to wait for the historical-data farms after a 10182 marked at
/// `mark`: up to `limit` for a farm that is down, the shorter
/// [`FARM_REOPEN_MINIMUM`] when none is.
fn farm_wait(mark: FarmMark, limit: Duration) -> Duration {
    if mark.farm_down() {
        limit
    } else {
        FARM_REOPEN_MINIMUM.min(limit)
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
#[derive(Debug)]
enum State<S> {
    /// Opening the first or a replacement subscription: next, after the
    /// connection is back if it was lost, or after the replaced request's
    /// cancel is written.
    Opening(Reopen),
    /// Holding `S` between items. Its request went out after `FarmMark`. While
    /// the flag is set, no bar has arrived on a request sent before TWS
    /// confirmed the farms back, and a confirmation since reopens it.
    Reading(S, FarmMark, bool),
    /// `S` is with the driver, which is reading it; the fields are those of
    /// [`State::Reading`].
    Awaiting(FarmMark, bool),
    /// A 10182 ended the request: waiting for the historical-data farms from the mark.
    Waiting(FarmMark),
    Done,
}

impl<S> State<S> {
    fn after_item<T>(subscription: S, mark: FarmMark, unconfirmed: bool, item: &SubscriptionItem<T>, snapshot_ended: bool) -> Self {
        if snapshot_ended {
            Self::Done
        } else {
            Self::Reading(subscription, mark, unconfirmed && !matches!(item, SubscriptionItem::Data(_)))
        }
    }

    /// The state for a gap warning, without the subscription.
    fn shown(&self) -> String {
        match self {
            Self::Opening(reopen) => format!("Opening({reopen:?})"),
            Self::Reading(_, mark, unconfirmed) => format!("Reading({mark:?}, unconfirmed: {unconfirmed})"),
            Self::Awaiting(mark, unconfirmed) => format!("Awaiting({mark:?}, unconfirmed: {unconfirmed})"),
            Self::Waiting(mark) => format!("Waiting({mark:?})"),
            Self::Done => "Done".to_string(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reopen {
    Normal,
    Transport,
    BeforeFarmConfirmation,
}

impl From<FarmRecovery> for Reopen {
    fn from(recovery: FarmRecovery) -> Self {
        match recovery {
            FarmRecovery::Recovered => Self::Normal,
            FarmRecovery::Unconfirmed | FarmRecovery::TimedOut => Self::BeforeFarmConfirmation,
            FarmRecovery::SessionEnded => Self::Transport,
        }
    }
}

#[derive(Debug)]
enum Read<T> {
    /// An item, and whether it ended the request as a snapshot.
    Item(SubscriptionItem<T>, bool),
    Reconnect,
    /// A 10182 ended the request. The farm wait starts from the mark the
    /// subscription took when the 10182 was routed, else from `now`.
    WaitForFarm {
        notice: Notice,
        at_disconnect: Option<FarmMark>,
        now: FarmMark,
    },
    Failed(Error),
    End,
}

impl<T> Read<T> {
    /// Sort what a subscription's `next` returned into a read. `now` runs only
    /// for a 10182.
    fn new(
        next: Option<Result<SubscriptionItem<T>, Error>>,
        snapshot_ended: bool,
        at_disconnect: Option<FarmMark>,
        now: impl FnOnce() -> FarmMark,
    ) -> Self {
        match next {
            Some(Ok(item)) => Self::Item(item, snapshot_ended),
            Some(Err(error)) if error.is_connection_lost() => Self::Reconnect,
            Some(Err(Error::Notice(notice))) if notice.code == SUBSCRIPTION_DISCONNECTED_CODE => Self::WaitForFarm {
                notice,
                at_disconnect,
                now: now(),
            },
            Some(Err(error)) => Self::Failed(error),
            None => Self::End,
        }
    }

    /// Whether the wire facts or the crate's classification describe what was
    /// read. A notice from TWS must be in [`STREAM_NOTICES`] or [`routine`], an
    /// error from TWS in [`STREAM_ERRORS`]; the library's own gaps and errors
    /// are its to describe.
    fn listed(&self) -> bool {
        match self {
            Self::Item(SubscriptionItem::Notice(notice), _) => STREAM_NOTICES.contains(&notice.code) || routine(notice),
            Self::Failed(Error::Notice(notice)) => STREAM_ERRORS.contains(&notice.code),
            _ => true,
        }
    }

    fn shown(&self) -> String {
        match self {
            Self::Item(SubscriptionItem::Data(_), ended) => format!("Item(Data, snapshot ended: {ended})"),
            Self::Item(SubscriptionItem::Notice(notice), ended) => {
                format!("Item(Notice {} {:?}, snapshot ended: {ended})", notice.code, notice.message)
            }
            Self::Item(SubscriptionItem::Gap(gap), ended) => format!("Item(Gap {gap:?}, snapshot ended: {ended})"),
            Self::Reconnect => "Reconnect".to_string(),
            Self::WaitForFarm { notice, .. } => format!("WaitForFarm(notice {})", notice.code),
            Self::Failed(Error::Notice(notice)) => format!("Failed(notice {} {:?})", notice.code, notice.message),
            Self::Failed(error) => format!("Failed({error})"),
            Self::End => "End".to_string(),
        }
    }
}

/// Whether `notice` is routine: the crate classifies it as a warning or a data
/// advisory ([`Notice::category`]), a notice after which TWS goes on with the
/// request, so a stream that reads one needs no wire fact for it.
fn routine(notice: &Notice) -> bool {
    matches!(notice.category(), NoticeCategory::Warning | NoticeCategory::DataAdvisory)
}

/// What to do with an `open()` result.
#[derive(Debug)]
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

/// What a driver saw while carrying out the last [`Action`].
#[derive(Debug)]
enum Event<S, T> {
    /// The caller asked for the next item.
    Polled,
    /// `open()` returned; the mark was taken before its request went out, so
    /// a confirmation while it did counts.
    Opened(Opened<S>, FarmMark),
    /// The subscription returned, and is handed back.
    Read(S, Read<T>),
    /// The farm watch woke the read first; the subscription is handed back,
    /// and the flag says whether TWS confirmed the farms back.
    Woken(S, bool),
    /// The cancel is written.
    Cancelled,
    /// The wait for the historical-data farms ended.
    FarmWaited(FarmRecovery),
    /// `wait_connected` returned.
    Connected(Result<(), Error>),
}

impl<S, T> Event<S, T> {
    /// The event for a gap warning, without the subscription.
    fn shown(&self) -> String {
        match self {
            Self::Polled => "Polled".to_string(),
            Self::Opened(Opened::Subscribed(_), mark) => format!("Opened(Subscribed, {mark:?})"),
            Self::Opened(Opened::Lost, mark) => format!("Opened(Lost, {mark:?})"),
            Self::Opened(Opened::Failed(error), mark) => format!("Opened(Failed({error}), {mark:?})"),
            Self::Read(_, read) => format!("Read({})", read.shown()),
            Self::Woken(_, confirmed) => format!("Woken(confirmed: {confirmed})"),
            Self::Cancelled => "Cancelled".to_string(),
            Self::FarmWaited(recovery) => format!("FarmWaited({recovery:?})"),
            Self::Connected(Ok(())) => "Connected(Ok)".to_string(),
            Self::Connected(Err(error)) => format!("Connected(Err({error}))"),
        }
    }
}

/// What a driver does next.
#[derive(Debug)]
enum Action<S, T> {
    /// Take the farm mark, then call `open()`.
    Open,
    /// Read the subscription, woken early, when `confirmation` is set, by TWS
    /// confirming the farms back since `mark`.
    Read {
        subscription: S,
        mark: FarmMark,
        confirmation: bool,
    },
    /// Cancel `S`'s request, then report [`Event::Cancelled`].
    Cancel(S),
    WaitConnected,
    /// Wait for the historical-data farms from the mark, for at most the duration.
    WaitFarm(FarmMark, Duration),
    Yield(Result<SubscriptionItem<T>, Error>),
    End,
}

/// The resubscribe loop's transitions, for both drivers. An event the loop
/// does not expect in `state` logs a spec gap and changes nothing: the loop
/// goes on as if polled. While the driver holds the subscription it cannot
/// go on, and ends.
fn step<S, T>(state: State<S>, event: Event<S, T>, farm_recovery_limit: Duration) -> (State<S>, Action<S, T>) {
    match (state, event) {
        (State::Opening(reopen), Event::Polled) => (State::Opening(reopen), Action::Open),
        (State::Reading(subscription, mark, unconfirmed), Event::Polled) => read(subscription, mark, unconfirmed),
        (State::Waiting(mark), Event::Polled) => (State::Waiting(mark), Action::WaitFarm(mark, farm_wait(mark, farm_recovery_limit))),
        (State::Done, Event::Polled) => (State::Done, Action::End),
        (State::Opening(reopen), Event::Opened(Opened::Subscribed(subscription), mark)) => {
            let unconfirmed = reopen == Reopen::BeforeFarmConfirmation;
            if reopen == Reopen::Transport {
                (
                    State::Reading(subscription, mark, unconfirmed),
                    Action::Yield(Ok(SubscriptionItem::Gap(Gap::Reconnected))),
                )
            } else {
                read(subscription, mark, unconfirmed)
            }
        }
        (State::Opening(reopen), Event::Opened(Opened::Lost, _)) => (State::Opening(reopen), Action::WaitConnected),
        (State::Opening(reopen), Event::Connected(Ok(()))) => (State::Opening(reopen), Action::Open),
        (State::Opening(_), Event::Opened(Opened::Failed(e), _) | Event::Connected(Err(e))) => (State::Done, Action::Yield(Err(e))),
        (State::Opening(Reopen::Normal), Event::Cancelled) => (State::Opening(Reopen::Normal), Action::Open),
        (State::Awaiting(_, true), Event::Woken(subscription, true)) => (State::Opening(Reopen::Normal), Action::Cancel(subscription)),
        (State::Awaiting(mark, unconfirmed), Event::Woken(subscription, false)) => read(subscription, mark, unconfirmed),
        (State::Awaiting(mark, false), Event::Woken(subscription, true)) => {
            // A confirmation the read did not watch for: read on.
            let event = Event::<(), T>::Woken((), true);
            warn_spec_gap("resubscribe", &State::<()>::Awaiting(mark, false).shown(), &event.shown());
            read(subscription, mark, false)
        }
        (State::Awaiting(mark, unconfirmed), Event::Read(subscription, read)) => {
            if !read.listed() {
                warn_spec_gap(
                    "resubscribe",
                    &State::<()>::Awaiting(mark, unconfirmed).shown(),
                    &format!("Read({})", read.shown()),
                );
            }
            awaiting_read(subscription, mark, unconfirmed, read)
        }
        (State::Waiting(_), Event::FarmWaited(recovery)) => match Reopen::from(recovery) {
            Reopen::Transport => (State::Opening(Reopen::Transport), Action::WaitConnected),
            reopen => (State::Opening(reopen), Action::Open),
        },
        (state, event) => {
            warn_spec_gap("resubscribe", &state.shown(), &event.shown());
            match state {
                // The driver holds the subscription, so the loop cannot go on.
                State::Awaiting(..) => (State::Done, Action::End),
                state => step(state, Event::Polled, farm_recovery_limit),
            }
        }
    }
}

/// What a read in [`State::Awaiting`] leads to.
fn awaiting_read<S, T>(subscription: S, mark: FarmMark, unconfirmed: bool, read: Read<T>) -> (State<S>, Action<S, T>) {
    match read {
        Read::Item(item, ended) => (State::after_item(subscription, mark, unconfirmed, &item, ended), Action::Yield(Ok(item))),
        Read::Reconnect => {
            // Its request died with the old session; dropping it sends no cancel.
            drop(subscription);
            (State::Opening(Reopen::Transport), Action::WaitConnected)
        }
        Read::WaitForFarm { notice, at_disconnect, now } => (
            State::Waiting(at_disconnect.unwrap_or(now)),
            Action::Yield(Ok(SubscriptionItem::Notice(notice))),
        ),
        Read::Failed(e) => (State::Done, Action::Yield(Err(e))),
        Read::End => (State::Done, Action::End),
    }
}

/// Lend `subscription` to the driver to read, watching for a farm
/// confirmation while the request is unconfirmed.
fn read<S, T>(subscription: S, mark: FarmMark, unconfirmed: bool) -> (State<S>, Action<S, T>) {
    (
        State::Awaiting(mark, unconfirmed),
        Action::Read {
            subscription,
            mark,
            confirmation: unconfirmed,
        },
    )
}

#[cfg(feature = "sync")]
pub use sync_impl::Resubscribing;

#[cfg(feature = "sync")]
mod sync_impl {
    use std::time::Instant;

    use super::*;
    use crate::client::sync::Client;
    use crate::subscriptions::sync::Subscription;
    use crate::transport::farm_watch::sync_impl::FarmSignal;

    /// Blocking iterator returned by
    /// [`Client::resubscribing`](crate::client::blocking::Client::resubscribing).
    #[must_use = "iterators are lazy and do nothing unless consumed"]
    pub struct Resubscribing<'a, T: Resubscribable, F> {
        client: &'a Client,
        open: F,
        state: State<Subscription<T>>,
        /// Wakes a read blocked on the subscription when the farm state changes.
        farm_changed: FarmSignal,
        farm_recovery_limit: Duration,
    }

    impl<'a, T: Resubscribable, F> Resubscribing<'a, T, F> {
        pub(crate) fn new(client: &'a Client, open: F) -> Self {
            Self::within(client, open, FARM_RECOVERY_LIMIT)
        }

        /// [`new`](Self::new) with `farm_recovery_limit` in place of [`FARM_RECOVERY_LIMIT`].
        pub(super) fn within(client: &'a Client, open: F, farm_recovery_limit: Duration) -> Self {
            Self {
                client,
                open,
                state: State::Opening(Reopen::Normal),
                farm_changed: client.message_bus.farm_watch().signal(),
                farm_recovery_limit,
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
            let farms = self.client.message_bus.farm_watch();
            let mut event = Event::Polled;
            loop {
                let state = std::mem::replace(&mut self.state, State::Done);
                let (state, action) = step(state, event, self.farm_recovery_limit);
                self.state = state;
                event = match action {
                    Action::Yield(item) => return Some(item),
                    Action::End => return None,
                    Action::Open => {
                        let mark = farms.mark();
                        Event::Opened(Opened::from((self.open)()), mark)
                    }
                    Action::Read {
                        subscription,
                        mark,
                        confirmation,
                    } => {
                        let confirmed = || confirmation && farms.confirmed(mark);
                        if confirmed() {
                            Event::Woken(subscription, true)
                        } else if let Some(next) = subscription.next_unless(self.farm_changed.receiver()) {
                            let read = Read::new(next, subscription.snapshot_ended(), subscription.farm_disconnect_mark(), || farms.mark());
                            Event::Read(subscription, read)
                        } else {
                            let woken = confirmed();
                            Event::Woken(subscription, woken)
                        }
                    }
                    Action::Cancel(subscription) => {
                        // Written on this thread, so before the reopen's request.
                        subscription.cancel();
                        Event::Cancelled
                    }
                    Action::WaitConnected => Event::Connected(self.client.wait_connected()),
                    Action::WaitFarm(mark, wait) => Event::FarmWaited(farms.wait(mark, Instant::now() + wait)),
                };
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
    use crate::subscriptions::r#async::Subscription;

    /// The stream behind the async `Client::resubscribing`.
    pub(crate) fn resubscribing<'a, T, F, Fut>(client: &'a Client, open: F) -> impl Stream<Item = Result<SubscriptionItem<T>, Error>> + 'a
    where
        T: Resubscribable + Send + 'static,
        F: FnMut() -> Fut + 'a,
        Fut: Future<Output = Result<Subscription<T>, Error>> + 'a,
    {
        resubscribing_within(client, open, FARM_RECOVERY_LIMIT)
    }

    /// [`resubscribing`] with `farm_recovery_limit` in place of [`FARM_RECOVERY_LIMIT`].
    pub(super) fn resubscribing_within<'a, T, F, Fut>(
        client: &'a Client,
        open: F,
        farm_recovery_limit: Duration,
    ) -> impl Stream<Item = Result<SubscriptionItem<T>, Error>> + 'a
    where
        T: Resubscribable + Send + 'static,
        F: FnMut() -> Fut + 'a,
        Fut: Future<Output = Result<Subscription<T>, Error>> + 'a,
    {
        let farms = client.message_bus.farm_watch();
        futures::stream::unfold((State::Opening(Reopen::Normal), open), move |(mut state, mut open)| async move {
            let mut event: Event<Subscription<T>, T> = Event::Polled;
            loop {
                let action;
                (state, action) = step(state, event, farm_recovery_limit);
                event = match action {
                    Action::Yield(item) => return Some((item, (state, open))),
                    Action::End => return None,
                    Action::Open => {
                        let mark = farms.mark();
                        Event::Opened(Opened::from(open().await), mark)
                    }
                    Action::Read {
                        mut subscription,
                        mark,
                        confirmation,
                    } => {
                        let next = tokio::select! {
                            // A confirmation first, before an item already queued.
                            biased;
                            () = farms.confirmed(mark), if confirmation => None,
                            item = subscription.next() => Some(item),
                        };
                        match next {
                            Some(next) => {
                                let read = Read::new(next, subscription.snapshot_ended(), subscription.farm_disconnect_mark(), || farms.mark());
                                Event::Read(subscription, read)
                            }
                            None => Event::Woken(subscription, true),
                        }
                    }
                    Action::Cancel(subscription) => {
                        // Awaited: a dropped subscription's cancel is spawned, and
                        // could reach TWS after the reopen's request.
                        subscription.cancel().await;
                        Event::Cancelled
                    }
                    Action::WaitConnected => Event::Connected(client.wait_connected().await),
                    Action::WaitFarm(mark, wait) => Event::FarmWaited(farms.wait(mark, tokio::time::Instant::now() + wait).await),
                };
            }
        })
    }
}

#[cfg(test)]
#[path = "resubscribe_tests.rs"]
mod tests;
