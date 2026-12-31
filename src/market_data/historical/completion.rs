//! [`BarCompletion`]: completed bars from a keep-up-to-date historical data stream.

use time::OffsetDateTime;

use super::{Bar, BarSize, BarTimestamp, HistoricalDataFrame};

#[cfg(test)]
#[path = "completion_tests.rs"]
mod tests;

/// A bar read from a keep-up-to-date stream, as [`BarCompletion`] classifies it.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, PartialEq)]
pub enum StreamedBar {
    /// The current value of a bar that is still forming. A later item revises it.
    Forming(Bar),
    /// A bar that has ended. [`BarCompletion`] hands out no later value for it.
    ///
    /// A later historical request can still differ: the last streamed update of a closing-auction
    /// bar matched the historical reply on open, high, low, close and volume but not on WAP
    /// (SAP at the Xetra close: 189.4236 streamed, 190.1 historical; live 2026-11-24).
    Completed(Bar),
}

/// Turns the items of a keep-up-to-date historical data stream into completed bars.
///
/// [`HistoricalDataBuilder::subscribe_with_updates`](super::HistoricalDataBuilder::subscribe_with_updates)
/// yields the forming bar again on every [`HistoricalDataFrame::Update`] and never marks one as
/// final. Feed each item to [`apply`](Self::apply): it returns each bar as
/// [`StreamedBar::Completed`] exactly once, oldest first, and every other value as
/// [`StreamedBar::Forming`].
///
/// TWS sends an update about every 5 seconds, just after each 5-second boundary of the wall
/// clock, carrying the bar that holds the 5 seconds just ended, changed or not. A bar completes
/// on whichever comes first:
///
/// - an update for it that arrives at or after its end (its start plus the bar size), read on
///   the local clock. This is TWS's last update for the bar, received under a second after the
///   bar ends (live: 2026-11-24).
/// - an update for a later bar. Daily and longer bars, whose end depends on the trading
///   session, complete only this way.
///
/// The initial batch's bars are complete except the last, which may still be forming: it is
/// [`Forming`](StreamedBar::Forming) until the first update, however old it is. A bar no update
/// follows, such as the last one before TWS stops sending, stays forming;
/// [`expire`](BarCompletion::expire) completes it once the local clock is past its end plus a
/// grace the caller chooses.
///
/// The bar that was open when the request was sent can miss its start: TWS builds it from what
/// follows the request, so its open, high and low can differ from a later historical request.
/// This was seen in 11 of 14 one-minute bars joined 8 seconds after they began, and in 4 of 28
/// joined later (live: 2026-12-31). The close was right each time. Request that bar again for its
/// exact values. A reopened request has the same first bar.
///
/// Bars of an hour or longer can be cut short by the session (a US stock's first hourly bar
/// runs 09:30 to 10:00), so start plus bar size can fall after the real end. That only completes
/// such a bar later, on the next bar's first update, never early; bars over an hour were not
/// probed live.
///
/// At a session break TWS sends nothing until the next session's first bar and never sends bars
/// for the break: a EUR.USD stream opened during the FX daily break got a batch ending with the
/// 21:59 UTC bar, then nothing until the first update for 22:15 at 22:15:06 (live: 2026-11-24).
/// Without [`expire`](BarCompletion::expire), the last bar before a break completes only when the
/// next session starts.
///
/// Bars with volume 0 are TWS's own: they come in historical replies too, and some carry a new
/// price. They are classified like any other bar.
///
/// [`apply`](Self::apply) and [`expire`](Self::expire) read the local clock when called, so
/// they hold only while that clock is within about a second of TWS's and updates are applied as
/// they arrive. [`apply_at`](Self::apply_at) and [`expire_at`](Self::expire_at) take the time
/// instead, for a consumer that applies updates late, replays recorded ones, or tests the rule.
/// A local clock ahead of TWS's by `d` seconds completes a bar on an update TWS sent up to `d`
/// seconds before the bar ended: with `d` of 5 seconds or more, that is the update before the
/// last one, and the last update, which can still change the bar, is then dropped as late. A
/// local clock behind TWS's by more than the last update's delay (0.3 to 2.6 s live) completes
/// the bar only on the next bar's first update, about 5 seconds later, with the right values.
///
/// Updates for a bar already completed are dropped. Reuse one `BarCompletion` across a
/// resubscription, such as [`Client::resubscribing`](crate::Client::resubscribing) makes after
/// a reconnect or a 10182: the new batch replaces the forming bar and replays the bars already
/// completed, which are not repeated. A bar from before the gap that the new batch doesn't
/// cover (a shorter duration) is dropped. While the stream is down, see
/// [`reset`](Self::reset).
///
/// # Examples
///
#[cfg_attr(
    feature = "sync",
    doc = r#"
```no_run
use ibapi::client::blocking::Client;
use ibapi::contracts::Contract;
use ibapi::market_data::historical::{BarCompletion, BarSize, StreamedBar, ToDuration, WhatToShow};
use ibapi::subscriptions::SubscriptionItem;

let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
let contract = Contract::forex("EUR", "USD").build();

let mut completion = BarCompletion::new(BarSize::Min);
let open = || {
    client
        .historical_data(&contract, BarSize::Min)
        .what_to_show(WhatToShow::MidPoint)
        .duration(1.days())
        .subscribe_with_updates()
};
for item in client.resubscribing(open) {
    match item.expect("stream failed") {
        SubscriptionItem::Data(update) => {
            for bar in completion.apply(update) {
                match bar {
                    StreamedBar::Completed(bar) => println!("completed {bar:?}"),
                    StreamedBar::Forming(bar) => println!("forming {}", bar.close),
                }
            }
        }
        // After a `Gap`, the reopened request's batch replaces the forming bar.
        _ => {}
    }
}
```
"#
)]
#[cfg_attr(
    feature = "async",
    doc = r#"
```no_run
use futures::StreamExt;
use ibapi::prelude::*;
use ibapi::market_data::historical::{BarCompletion, StreamedBar};

#[tokio::main]
async fn main() {
    let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    let contract = Contract::forex("EUR", "USD").build();

    let mut completion = BarCompletion::new(HistoricalBarSize::Min);
    let open = || {
        client
            .historical_data(&contract, HistoricalBarSize::Min)
            .what_to_show(HistoricalWhatToShow::MidPoint)
            .duration(1.days())
            .subscribe_with_updates()
    };
    let mut items = std::pin::pin!(client.resubscribing(open));
    while let Some(item) = items.next().await {
        match item.expect("stream failed") {
            SubscriptionItem::Data(update) => {
                for bar in completion.apply(update) {
                    match bar {
                        StreamedBar::Completed(bar) => println!("completed {bar:?}"),
                        StreamedBar::Forming(bar) => println!("forming {}", bar.close),
                    }
                }
            }
            // After a `Gap`, the reopened request's batch replaces the forming bar.
            _ => {}
        }
    }
}
```
"#
)]
#[derive(Clone, Debug)]
pub struct BarCompletion {
    span: Option<time::Duration>,
    forming: Option<Bar>,
    completed_through: Option<BarTimestamp>,
}

impl BarCompletion {
    /// A tracker for a stream of `bar_size` bars, the size the stream was requested with.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::market_data::historical::{BarCompletion, BarSize};
    ///
    /// let completion = BarCompletion::new(BarSize::Min5);
    /// # drop(completion);
    /// ```
    pub fn new(bar_size: BarSize) -> Self {
        Self {
            span: bar_size.length(),
            forming: None,
            completed_through: None,
        }
    }

    /// Applies one stream item and returns the bars it completes, oldest first, then the bar it
    /// leaves forming, if any. [`End`](HistoricalDataFrame::End) and an empty batch return
    /// nothing and leave the forming bar as it was.
    ///
    /// A batch's last bar is returned as [`Forming`](StreamedBar::Forming) however old it is:
    /// a batch can be built before the bar's final update. The next update completes it, or
    /// [`expire`](Self::expire) does when none comes.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::market_data::historical::{Bar, BarCompletion, BarSize, BarTimestamp, HistoricalDataFrame, StreamedBar};
    /// use time::macros::datetime;
    ///
    /// let bar = |at| Bar { date: BarTimestamp::DateTime(at), ..Bar::default() };
    /// let mut completion = BarCompletion::new(BarSize::Min);
    ///
    /// // The batch's last bar may still be forming.
    /// let batch = vec![bar(datetime!(2026-04-14 9:30 UTC)), bar(datetime!(2026-04-14 9:31 UTC))];
    /// let items = completion.apply(HistoricalDataFrame::Bars(batch));
    /// assert_eq!(items[0], StreamedBar::Completed(bar(datetime!(2026-04-14 9:30 UTC))));
    /// assert_eq!(items[1], StreamedBar::Forming(bar(datetime!(2026-04-14 9:31 UTC))));
    ///
    /// // An update received after the bar's end completes it.
    /// let items = completion.apply(HistoricalDataFrame::Update(bar(datetime!(2026-04-14 9:31 UTC))));
    /// assert_eq!(items, vec![StreamedBar::Completed(bar(datetime!(2026-04-14 9:31 UTC)))]);
    /// ```
    pub fn apply(&mut self, update: HistoricalDataFrame) -> Vec<StreamedBar> {
        self.apply_at(update, OffsetDateTime::now_utc())
    }

    /// [`apply`](Self::apply) with the time `update` was received in place of the local clock
    /// when it is applied.
    ///
    /// For a consumer that applies updates after a delay, or replays recorded ones: `apply` reads
    /// the clock when it is called, so an update applied 5 seconds late can complete its bar on a
    /// value TWS still revises. Pass the time each update arrived, from the same clock rules as
    /// for `apply`.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::market_data::historical::{Bar, BarCompletion, BarSize, BarTimestamp, HistoricalDataFrame, StreamedBar};
    /// use time::macros::datetime;
    ///
    /// let bar = |close| Bar { date: BarTimestamp::DateTime(datetime!(2026-04-14 9:31 UTC)), close, ..Bar::default() };
    /// let mut completion = BarCompletion::new(BarSize::Min);
    /// completion.apply_at(HistoricalDataFrame::Bars(vec![bar(1.0)]), datetime!(2026-04-14 9:31:20 UTC));
    ///
    /// // Received at 9:31:55, before the bar's end: still forming, whenever it is replayed.
    /// let items = completion.apply_at(HistoricalDataFrame::Update(bar(2.0)), datetime!(2026-04-14 9:31:55 UTC));
    /// assert_eq!(items, vec![StreamedBar::Forming(bar(2.0))]);
    /// ```
    pub fn apply_at(&mut self, update: HistoricalDataFrame, received_at: OffsetDateTime) -> Vec<StreamedBar> {
        let mut items = Vec::new();
        match update {
            HistoricalDataFrame::Bars(bars) if bars.is_empty() => {}
            HistoricalDataFrame::Bars(bars) => {
                self.forming = None;
                let mut bars = bars.into_iter();
                let last = bars.next_back();
                for bar in bars {
                    self.complete(bar, &mut items);
                }
                if let Some(bar) = last.filter(|bar| self.is_new(bar)) {
                    self.forming = Some(bar);
                    items.push(StreamedBar::Forming(bar));
                }
            }
            HistoricalDataFrame::Update(bar) => {
                if !self.is_new(&bar) {
                    return items;
                }
                // TWS sent no update older than the one before it in 700+ (live: 2026-11-24). If
                // one came, the forming bar would be dropped below, not completed.
                if let Some(forming) = self.forming.take_if(|forming| forming.date < bar.date) {
                    self.complete(forming, &mut items);
                }
                if self.has_ended(&bar, received_at) {
                    self.forming = None;
                    self.complete(bar, &mut items);
                } else {
                    self.forming = Some(bar);
                    items.push(StreamedBar::Forming(bar));
                }
            }
            HistoricalDataFrame::End { .. } => {}
        }
        items
    }

    /// Completes the forming bar if the local clock has passed its end plus `grace`; `None`
    /// otherwise.
    ///
    /// For a bar that no later update completes. Live, TWS sent the batch and then no update
    /// at all for contracts without real-time permission (ES futures, DAX and ESTX50 indices)
    /// and for AAPL and NVDA overnight, so [`apply`](Self::apply) left the batch's last bar
    /// forming for good: for ES at 11:23 UTC, the 21:59 UTC bar of the day before
    /// (2026-11-24, server 223). The same holds at a session break: after a batch ending with
    /// the 21:59 UTC EUR.USD bar, TWS sent nothing until the next session's first bar at 22:15.
    /// At the SEHK close TWS did send the last bar's final update, 1.2 s after the bar ended, so
    /// [`apply`](Self::apply) completed it without `expire` (live: 2026-11-25).
    ///
    /// The bar is completed with the last values received, which are final only if TWS sent
    /// its last update for the bar. TWS sent that update 0.3 to 2.6 s after a 1-minute bar ended,
    /// so a `grace` below about 3 s can complete a bar before its final values arrive. An update
    /// for the bar after `expire` completed it is dropped, so no bar is completed twice. Daily
    /// and longer bars have no end to expire at ([`forming_end`](Self::forming_end) is `None`).
    ///
    /// During an outage the forming bar holds only the updates before it, and the batch that
    /// follows the reopen is dropped for a bar `expire` already completed. Call
    /// [`reset`](Self::reset) when the outage starts so `expire` hands out nothing from before
    /// it.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::market_data::historical::{Bar, BarCompletion, BarSize, BarTimestamp, HistoricalDataFrame};
    /// use time::macros::datetime;
    ///
    /// let mut completion = BarCompletion::new(BarSize::Min);
    /// let bar = Bar { date: BarTimestamp::DateTime(datetime!(2026-04-14 9:31 UTC)), ..Bar::default() };
    /// completion.apply(HistoricalDataFrame::Bars(vec![bar]));
    ///
    /// // Long after 9:32, with no update since the batch, the forming bar completes.
    /// assert_eq!(completion.expire(time::Duration::seconds(10)), Some(bar));
    /// assert_eq!(completion.expire(time::Duration::seconds(10)), None);
    /// ```
    pub fn expire(&mut self, grace: time::Duration) -> Option<Bar> {
        self.expire_at(grace, OffsetDateTime::now_utc())
    }

    /// [`expire`](Self::expire) at `now` in place of the local clock, for a consumer that
    /// replays recorded updates or drives the tracker from its own clock.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::market_data::historical::{Bar, BarCompletion, BarSize, BarTimestamp, HistoricalDataFrame};
    /// use time::macros::datetime;
    /// use time::Duration;
    ///
    /// let mut completion = BarCompletion::new(BarSize::Min);
    /// let bar = Bar { date: BarTimestamp::DateTime(datetime!(2026-04-14 9:31 UTC)), ..Bar::default() };
    /// completion.apply_at(HistoricalDataFrame::Bars(vec![bar]), datetime!(2026-04-14 9:31:20 UTC));
    ///
    /// // The bar ends at 9:32; with a 10 s grace it expires at 9:32:10.
    /// assert_eq!(completion.expire_at(Duration::seconds(10), datetime!(2026-04-14 9:32:09 UTC)), None);
    /// assert_eq!(completion.expire_at(Duration::seconds(10), datetime!(2026-04-14 9:32:10 UTC)), Some(bar));
    /// ```
    pub fn expire_at(&mut self, grace: time::Duration, now: OffsetDateTime) -> Option<Bar> {
        if self.forming_end().is_none_or(|end| now < end + grace) {
            return None;
        }
        let bar = self.forming.take()?;
        self.completed_through = Some(bar.date);
        Some(bar)
    }

    /// Drops the forming bar and returns it, or `None` when no bar is forming. The bars completed
    /// so far stay completed, so a resubscription's batch does not hand them out again.
    ///
    /// For the start of an outage: notice 2105 (HMDS farm broken) on
    /// [`notice_stream`](crate::Client::notice_stream), a 10182 on the request, or a lost link
    /// in [`link_state`](crate::Client::link_state). The 10182 carries the request's id, so it
    /// is not on `notice_stream`: the subscription yields it as
    /// [`Error::Notice`](crate::Error::Notice), and `Client::resubscribing_with_interruptions`
    /// as [`ResubscriptionItem::Interrupted`](crate::subscriptions::ResubscriptionItem::Interrupted).
    /// `Client::resubscribing` yields neither: reset on the 2105.
    ///
    /// The forming bar then holds only the updates before the outage, and
    /// [`expire`](Self::expire) would complete it with those values; after a reset, the
    /// reopened request's batch sends the bar again with its full values. Not needed at a
    /// [`Gap`](crate::subscriptions::Gap) itself, which arrives after the outage, just before
    /// that batch.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::market_data::historical::{Bar, BarCompletion, BarSize, BarTimestamp, HistoricalDataFrame};
    /// use time::macros::datetime;
    ///
    /// let mut completion = BarCompletion::new(BarSize::Min);
    /// let bar = Bar { date: BarTimestamp::DateTime(datetime!(2026-04-14 9:31 UTC)), ..Bar::default() };
    /// completion.apply(HistoricalDataFrame::Bars(vec![bar]));
    ///
    /// assert_eq!(completion.reset(), Some(bar));
    /// assert_eq!(completion.forming_end(), None);
    /// ```
    pub fn reset(&mut self) -> Option<Bar> {
        self.forming.take()
    }

    /// The end of the forming bar, its start plus the bar size; `None` when no bar is forming or
    /// for daily and longer bars, whose end follows the trading session.
    ///
    /// The time to call [`expire`](Self::expire) is this end plus the grace passed to it.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::market_data::historical::{Bar, BarCompletion, BarSize, BarTimestamp, HistoricalDataFrame};
    /// use time::macros::datetime;
    ///
    /// let mut completion = BarCompletion::new(BarSize::Min);
    /// assert_eq!(completion.forming_end(), None);
    ///
    /// let bar = Bar { date: BarTimestamp::DateTime(datetime!(2026-04-14 9:31 UTC)), ..Bar::default() };
    /// completion.apply(HistoricalDataFrame::Bars(vec![bar]));
    /// assert_eq!(completion.forming_end(), Some(datetime!(2026-04-14 9:32 UTC)));
    /// ```
    pub fn forming_end(&self) -> Option<OffsetDateTime> {
        self.end(&self.forming?)
    }

    fn is_new(&self, bar: &Bar) -> bool {
        self.completed_through.is_none_or(|through| bar.date > through)
    }

    fn complete(&mut self, bar: Bar, items: &mut Vec<StreamedBar>) {
        if self.is_new(&bar) {
            self.completed_through = Some(bar.date);
            items.push(StreamedBar::Completed(bar));
        }
    }

    fn has_ended(&self, bar: &Bar, now: OffsetDateTime) -> bool {
        self.end(bar).is_some_and(|end| now >= end)
    }

    fn end(&self, bar: &Bar) -> Option<OffsetDateTime> {
        match (bar.date, self.span) {
            (BarTimestamp::DateTime(start), Some(span)) => Some(start + span),
            _ => None,
        }
    }
}
