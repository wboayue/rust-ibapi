use time::OffsetDateTime;

use crate::contracts::{Contract, SecurityType};
use crate::market_data::historical::{Duration, Schedule};
use crate::market_data::TradingHours;
use crate::Error;

#[cfg(test)]
#[path = "schedule_tests.rs"]
mod tests;

/// Builder for the historical-schedule API.
#[must_use = "HistoricalScheduleBuilder does nothing until you call .fetch()"]
pub struct HistoricalScheduleBuilder<'a, C> {
    client: &'a C,
    contract: &'a Contract,
    duration: Duration,
    ending: Option<OffsetDateTime>,
    trading_hours: TradingHours,
}

impl<'a, C> HistoricalScheduleBuilder<'a, C> {
    pub(crate) fn new(client: &'a C, contract: &'a Contract, duration: Duration) -> Self {
        Self {
            client,
            contract,
            duration,
            ending: None,
            trading_hours: TradingHours::Regular,
        }
    }

    /// Anchor the schedule to a specific end date (defaults to now). TWS rejects an end date for a
    /// [`ContinuousFuture`](SecurityType::ContinuousFuture) (error 10339, live: 2026-11-22), so
    /// for one [`fetch`](HistoricalScheduleBuilder::fetch) fails with [`Error::InvalidArgument`]
    /// and nothing is sent.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::historical::ToDuration;
    /// use time::macros::datetime;
    ///
    /// # fn example(client: &ibapi::Client) {
    /// let contract = Contract::stock("AAPL").build();
    /// // The sessions of the week before 2026-11-14.
    /// let request = client
    ///     .historical_schedule(&contract, 7.days())
    ///     .ending(datetime!(2026-11-14 0:00 UTC));
    /// # }
    /// ```
    pub fn ending(mut self, end_date: OffsetDateTime) -> Self {
        self.ending = Some(end_date);
        self
    }

    /// Reject what TWS is known to reject, before anything is sent. A non-positive duration is
    /// rejected by the encoder, shared with `historical_data`.
    fn validate(&self) -> Result<(), Error> {
        if self.ending.is_some() && self.contract.security_type == Some(SecurityType::ContinuousFuture) {
            return Err(Error::InvalidArgument(
                "historical_schedule: TWS rejects .ending() for a continuous future (error 10339)".to_owned(),
            ));
        }
        Ok(())
    }

    /// Override regular- vs extended-hours sessions (defaults to [`TradingHours::Regular`]).
    ///
    /// The flag selects the sessions IBKR returns: `Regular` asks for regular
    /// trading hours only, `Extended` for the full product session (for
    /// example, a futures product's 17:00–16:00 session). An extended futures
    /// session is keyed by its trade date, so the one dated Monday starts
    /// Sunday 17:00 (live: 2026-11-03, see
    /// `docs/wire-facts/market-data.md#historical-schedule-honors-userth`).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::historical::ToDuration;
    /// use ibapi::market_data::TradingHours;
    ///
    /// # fn example(client: &ibapi::Client) {
    /// let contract = Contract::futures("ES").next_quarter().build();
    /// // The full product session (17:00-16:00 for ES), not just regular hours.
    /// let request = client
    ///     .historical_schedule(&contract, 7.days())
    ///     .trading_hours(TradingHours::Extended);
    /// # }
    /// ```
    pub fn trading_hours(mut self, trading_hours: TradingHours) -> Self {
        self.trading_hours = trading_hours;
        self
    }
}

#[cfg(feature = "sync")]
impl<'a> HistoricalScheduleBuilder<'a, crate::client::sync::Client> {
    /// Submit the request and return the [`Schedule`].
    ///
    /// # Errors
    /// - [`Error::Validation`] with [`ValidationError::InvalidField`](crate::builder::ValidationError::InvalidField)
    ///   for a [`Duration`] that is not positive, and [`Error::InvalidArgument`] for
    ///   [`ending`](HistoricalScheduleBuilder::ending) on a continuous future; nothing is sent.
    /// - [`Error::Timeout`] if TWS hasn't answered within the client's one-shot bound; see [`one_shot_timeout`](crate::client::blocking::ClientBuilder::one_shot_timeout).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::Contract;
    /// use ibapi::market_data::historical::ToDuration;
    /// use ibapi::market_data::TradingHours;
    /// use time::macros::datetime;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let contract = Contract::stock("GM").build();
    ///
    /// // Ending at a specific date:
    /// let schedule = client
    ///     .historical_schedule(&contract, 30.days())
    ///     .ending(datetime!(2023-04-15 0:00 UTC))
    ///     .fetch()
    ///     .expect("historical schedule request failed");
    ///
    /// // Extended-hours sessions, ending now:
    /// let schedule = client
    ///     .historical_schedule(&contract, 30.days())
    ///     .trading_hours(TradingHours::Extended)
    ///     .fetch()
    ///     .expect("historical schedule request failed");
    ///
    /// for session in &schedule.sessions {
    ///     println!("{session:?}");
    /// }
    /// ```
    pub fn fetch(self) -> Result<Schedule, Error> {
        self.validate()?;
        crate::market_data::historical::sync::historical_schedule(self.client, self.contract, self.ending, self.duration, self.trading_hours)
    }
}

#[cfg(feature = "async")]
impl<'a> HistoricalScheduleBuilder<'a, crate::client::r#async::Client> {
    /// Submit the request and return the [`Schedule`].
    ///
    /// # Errors
    /// - [`Error::Validation`] with [`ValidationError::InvalidField`](crate::builder::ValidationError::InvalidField)
    ///   for a [`Duration`] that is not positive, and [`Error::InvalidArgument`] for
    ///   [`ending`](HistoricalScheduleBuilder::ending) on a continuous future; nothing is sent.
    /// - [`Error::Timeout`] if TWS hasn't answered within the client's one-shot bound; see [`one_shot_timeout`](crate::ClientBuilder::one_shot_timeout).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::prelude::*;
    /// use ibapi::market_data::TradingHours;
    /// use time::macros::datetime;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///     let contract = Contract::stock("GM").build();
    ///
    ///     // Ending at a specific date:
    ///     let schedule = client
    ///         .historical_schedule(&contract, 30.days())
    ///         .ending(datetime!(2023-04-15 0:00 UTC))
    ///         .fetch()
    ///         .await
    ///         .expect("historical schedule request failed");
    ///
    ///     // Extended-hours sessions, ending now:
    ///     let schedule = client
    ///         .historical_schedule(&contract, 30.days())
    ///         .trading_hours(TradingHours::Extended)
    ///         .fetch()
    ///         .await
    ///         .expect("historical schedule request failed");
    ///
    ///     for session in &schedule.sessions {
    ///         println!("{session:?}");
    ///     }
    /// }
    /// ```
    pub async fn fetch(self) -> Result<Schedule, Error> {
        self.validate()?;
        crate::market_data::historical::r#async::historical_schedule(self.client, self.contract, self.ending, self.duration, self.trading_hours).await
    }
}
