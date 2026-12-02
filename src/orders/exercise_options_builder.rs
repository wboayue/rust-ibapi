//! Fluent builder for exercising or lapsing options (TWS `exerciseOptions`).
//!
//! Same shape as [`OptionChainBuilder`](crate::contracts::OptionChainBuilder): generic over
//! `'a` + client type, `mut self`-returning setters, per-feature terminal `impl` blocks.
//!
//! `exercise_options` took six positional arguments, two of them defaultable (`ovrd: bool`,
//! `manual_order_time: Option<_>`) and one a bare `bool`. See
//! [param budget](../../docs/rules/style/param-budget.md).

use time::OffsetDateTime;

use super::common::encoders;
use super::{ExerciseAction, PlaceOrder};
use crate::accounts::AccountId;
use crate::builder::{Missing, ValidationError};
use crate::contracts::Contract;
use crate::orders::OrderId;
use crate::Error;

/// Builder for an option exercise or lapse request. Start it with `client.exercise_options(&contract)`,
/// pick [`exercise`](Self::exercise) or [`lapse`](Self::lapse), and `submit` it.
///
/// `A` is [`Missing`] until [`exercise`](Self::exercise) or [`lapse`](Self::lapse) makes it an
/// [`ExerciseAction`]; `submit` exists only then. A later call replaces the earlier one.
#[must_use = "ExerciseOptionsBuilder does nothing until you call .submit()"]
pub struct ExerciseOptionsBuilder<'a, C, A = Missing> {
    client: &'a C,
    contract: &'a Contract,
    action: A,
    quantity: i32,
    fields: ExerciseFields,
}

/// Everything an [`ExerciseOptionsBuilder`] holds besides its client, contract and action.
#[derive(Default)]
struct ExerciseFields {
    account: Option<AccountId>,
    override_natural_action: bool,
    manual_order_time: Option<OffsetDateTime>,
    customer_account: Option<String>,
    professional_customer: bool,
}

impl<'a, C> ExerciseOptionsBuilder<'a, C> {
    pub(crate) fn new(client: &'a C, contract: &'a Contract) -> Self {
        Self {
            client,
            contract,
            action: Missing,
            quantity: 0,
            fields: ExerciseFields::default(),
        }
    }
}

impl<'a, C, A> ExerciseOptionsBuilder<'a, C, A> {
    /// Exercise `quantity` contracts.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # #[cfg(feature = "async")]
    /// # async fn run(client: &ibapi::Client, contract: &ibapi::contracts::Contract) -> Result<(), ibapi::Error> {
    /// use ibapi::prelude::*;
    ///
    /// let mut events = client.exercise_options(contract).exercise(1).submit().await?.filter_data();
    /// if let Some(event) = events.next().await {
    ///     println!("first exercise event: {:?}", event?);
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub fn exercise(self, quantity: i32) -> ExerciseOptionsBuilder<'a, C, ExerciseAction> {
        self.with_action(ExerciseAction::Exercise, quantity)
    }

    /// Let `quantity` contracts lapse.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # #[cfg(feature = "async")]
    /// # async fn run(client: &ibapi::Client, contract: &ibapi::contracts::Contract) -> Result<(), ibapi::Error> {
    /// use ibapi::prelude::*;
    ///
    /// let mut events = client.exercise_options(contract).lapse(1).submit().await?.filter_data();
    /// if let Some(event) = events.next().await {
    ///     println!("first exercise event: {:?}", event?);
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub fn lapse(self, quantity: i32) -> ExerciseOptionsBuilder<'a, C, ExerciseAction> {
        self.with_action(ExerciseAction::Lapse, quantity)
    }

    fn with_action(self, action: ExerciseAction, quantity: i32) -> ExerciseOptionsBuilder<'a, C, ExerciseAction> {
        ExerciseOptionsBuilder {
            client: self.client,
            contract: self.contract,
            action,
            quantity,
            fields: self.fields,
        }
    }

    /// Account holding the options. If unset, no account is sent; on a single-account login TWS
    /// then uses the logged-in account.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # #[cfg(feature = "async")]
    /// # async fn run(client: &ibapi::Client, contract: &ibapi::contracts::Contract) -> Result<(), ibapi::Error> {
    /// use ibapi::prelude::*;
    ///
    /// let mut events = client.exercise_options(contract).exercise(1).account("DU1234567").submit().await?.filter_data();
    /// if let Some(event) = events.next().await {
    ///     println!("first exercise event: {:?}", event?);
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub fn account(mut self, account: impl Into<AccountId>) -> Self {
        self.fields.account = Some(account.into());
        self
    }

    /// Override the system's natural action. For example, exercise an option that is out of the
    /// money, which by its natural action would not be exercised.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # #[cfg(feature = "async")]
    /// # async fn run(client: &ibapi::Client, contract: &ibapi::contracts::Contract) -> Result<(), ibapi::Error> {
    /// use ibapi::prelude::*;
    ///
    /// // Exercise even though the option is out of the money.
    /// let mut events = client.exercise_options(contract).exercise(1).override_natural_action().submit().await?.filter_data();
    /// if let Some(event) = events.next().await {
    ///     println!("first exercise event: {:?}", event?);
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub fn override_natural_action(mut self) -> Self {
        self.fields.override_natural_action = true;
        self
    }

    /// Time at which the options should be exercised. Defaults to now. Requires TWS API 10.26 or
    /// higher. Sent in UTC as `yyyymmdd hh:mm:ss UTC`, the form TWS accepted for an order's and
    /// a cancel's manual time; not probed on an exercise request.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # #[cfg(feature = "async")]
    /// # async fn run(client: &ibapi::Client, contract: &ibapi::contracts::Contract) -> Result<(), ibapi::Error> {
    /// use ibapi::prelude::*;
    ///
    /// let mut events = client.exercise_options(contract).exercise(1).manual_order_time(time::OffsetDateTime::now_utc()).submit().await?.filter_data();
    /// if let Some(event) = events.next().await {
    ///     println!("first exercise event: {:?}", event?);
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub fn manual_order_time(mut self, time: OffsetDateTime) -> Self {
        self.fields.manual_order_time = Some(time);
        self
    }

    /// Customer account to send with the request: the `customerAccount` parameter of IBKR's
    /// `exerciseOptions`. If unset or empty, none is sent. TWS rejects the exercise with error 145
    /// unless the account's configuration allows a customer account, even when the value is the
    /// account itself (live: 2026-11-15, a plain paper account).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # #[cfg(feature = "async")]
    /// # async fn run(client: &ibapi::Client, contract: &ibapi::contracts::Contract) -> Result<(), ibapi::Error> {
    /// use ibapi::prelude::*;
    ///
    /// let mut events = client.exercise_options(contract).exercise(1).customer_account("CUST001").submit().await?.filter_data();
    /// if let Some(event) = events.next().await {
    ///     println!("first exercise event: {:?}", event?);
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub fn customer_account(mut self, customer_account: impl Into<String>) -> Self {
        self.fields.customer_account = Some(customer_account.into());
        self
    }

    /// Flag the request as from a professional customer: the `professionalCustomer` parameter of
    /// IBKR's `exerciseOptions`. Off by default. TWS rejects the exercise with error 145 unless the
    /// account's configuration allows the flag (live: 2026-11-15, a plain paper account).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # #[cfg(feature = "async")]
    /// # async fn run(client: &ibapi::Client, contract: &ibapi::contracts::Contract) -> Result<(), ibapi::Error> {
    /// use ibapi::prelude::*;
    ///
    /// let mut events = client.exercise_options(contract).exercise(1).professional_customer().submit().await?.filter_data();
    /// if let Some(event) = events.next().await {
    ///     println!("first exercise event: {:?}", event?);
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub fn professional_customer(mut self) -> Self {
        self.fields.professional_customer = true;
        self
    }
}

impl<C> ExerciseOptionsBuilder<'_, C, ExerciseAction> {
    /// Validate the request and encode it under the next order id. Validation runs first, so a
    /// rejected request doesn't use up an order id.
    fn encode(&self, next_order_id: impl FnOnce() -> i32) -> Result<(OrderId, Vec<u8>), Error> {
        let (action, quantity) = (self.action, self.quantity);
        if quantity <= 0 {
            return Err(ValidationError::InvalidQuantity(f64::from(quantity)).into());
        }

        let order_id = OrderId::from(next_order_id()).checked()?;
        let request = encoders::encode_exercise_options(
            order_id.value(),
            self.contract,
            action,
            quantity,
            self.fields.account.as_deref().unwrap_or_default(),
            self.fields.override_natural_action,
            self.fields.manual_order_time,
            self.fields.customer_account.as_deref().unwrap_or_default(),
            self.fields.professional_customer,
        )?;
        Ok((order_id, request))
    }
}

#[cfg(feature = "sync")]
impl ExerciseOptionsBuilder<'_, crate::client::sync::Client, ExerciseAction> {
    /// Send the request and return a subscription yielding its order status, open order and
    /// execution updates.
    ///
    /// TWS reports an exercise as an order on the option, so the items are [`PlaceOrder`]s.
    /// Exercising a call (live, paper TWS, server 223) yields an open order, an execution on
    /// the underlying, a `Filled` status, an execution on the option, then one more open order
    /// and `Filled` status. Both executions have
    /// [`Execution::option_exercise_type`](super::Execution::option_exercise_type) set; no
    /// commission report arrives for them. Lapses, puts and futures options are unverified.
    ///
    /// The subscription does not end on its own; stop reading once the option's execution
    /// arrives. The two frames after it repeat the fill, and the first `Filled` status is no
    /// end marker: its `filled` counts the underlying's shares (100 for one contract).
    ///
    /// Note: a TWS setting decides whether an exercise request must be finalized before it is sent.
    ///
    /// # Errors
    /// [`Error::Validation`] if the quantity is not positive; [`Error::OrderIdInRequestRange`] if the client's
    /// next order id has reached 1,500,000,000 (reserved for request ids).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::client::blocking::Client;
    /// use ibapi::contracts::{Contract, ExpirationDate, OptionRight};
    /// use ibapi::orders::PlaceOrder;
    ///
    /// let client = Client::connect("127.0.0.1:4002", 100).expect("connection failed");
    /// let contract = Contract::option("AAPL", ExpirationDate::new(2025, 12, 19).expect("valid date"), 150.0, OptionRight::Call);
    /// let subscription = client
    ///     .exercise_options(&contract)
    ///     .exercise(1)
    ///     .account("DU000001")
    ///     .submit()
    ///     .expect("exercise_options failed");
    ///
    /// for event in subscription.iter_data() {
    ///     match event {
    ///         // The execution on the option itself is the exercise's last.
    ///         Ok(PlaceOrder::ExecutionData(data)) if data.contract.security_type == contract.security_type => {
    ///             println!("exercised: {:?}", data.execution);
    ///             break;
    ///         }
    ///         Ok(item) => println!("exercise event: {item:?}"),
    ///         Err(e) => { eprintln!("exercise err: {e:?}"); break; }
    ///     }
    /// }
    /// ```
    pub fn submit(self) -> Result<crate::subscriptions::sync::Subscription<PlaceOrder>, Error> {
        let (order_id, request) = self.encode(|| self.client.next_order_id())?;
        let subscription = self.client.send_order(order_id, request)?;

        Ok(crate::subscriptions::sync::Subscription::new(
            std::sync::Arc::clone(&self.client.message_bus),
            subscription,
            self.client.decoder_context(),
        ))
    }
}

#[cfg(feature = "async")]
impl ExerciseOptionsBuilder<'_, crate::client::r#async::Client, ExerciseAction> {
    /// Send the request and return a subscription yielding its order status, open order and
    /// execution updates.
    ///
    /// TWS reports an exercise as an order on the option, so the items are [`PlaceOrder`]s.
    /// Exercising a call (live, paper TWS, server 223) yields an open order, an execution on
    /// the underlying, a `Filled` status, an execution on the option, then one more open order
    /// and `Filled` status. Both executions have
    /// [`Execution::option_exercise_type`](super::Execution::option_exercise_type) set; no
    /// commission report arrives for them. Lapses, puts and futures options are unverified.
    ///
    /// The subscription does not end on its own; stop reading once the option's execution
    /// arrives. The two frames after it repeat the fill, and the first `Filled` status is no
    /// end marker: its `filled` counts the underlying's shares (100 for one contract).
    ///
    /// Note: a TWS setting decides whether an exercise request must be finalized before it is sent.
    ///
    /// # Errors
    /// [`Error::Validation`] if the quantity is not positive; [`Error::OrderIdInRequestRange`] if the client's
    /// next order id has reached 1,500,000,000 (reserved for request ids).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::prelude::*;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///     let contract = Contract::option("AAPL", ExpirationDate::new(2025, 12, 19).expect("valid date"), 150.0, OptionRight::Call);
    ///     let subscription = client
    ///         .exercise_options(&contract)
    ///         .exercise(1)
    ///         .account("DU000001")
    ///         .submit()
    ///         .await
    ///         .expect("exercise_options failed");
    ///
    ///     let mut events = subscription.filter_data();
    ///     while let Some(event) = events.next().await {
    ///         match event {
    ///             // The execution on the option itself is the exercise's last.
    ///             Ok(PlaceOrder::ExecutionData(data)) if data.contract.security_type == contract.security_type => {
    ///                 println!("exercised: {:?}", data.execution);
    ///                 break;
    ///             }
    ///             Ok(item) => println!("exercise event: {item:?}"),
    ///             Err(e) => { eprintln!("exercise err: {e:?}"); break; }
    ///         }
    ///     }
    /// }
    /// ```
    ///
    /// `submit` needs [`exercise`](ExerciseOptionsBuilder::exercise) or
    /// [`lapse`](ExerciseOptionsBuilder::lapse) first:
    ///
    /// ```compile_fail,E0599
    /// # async fn run(client: &ibapi::Client, contract: &ibapi::contracts::Contract) {
    /// let subscription = client.exercise_options(contract).account("DU000001").submit();
    /// # }
    /// ```
    pub async fn submit(self) -> Result<crate::subscriptions::r#async::Subscription<PlaceOrder>, Error> {
        let (order_id, request) = self.encode(|| self.client.next_order_id())?;
        let internal_subscription = self.client.send_order(order_id, request).await?;

        Ok(crate::subscriptions::Subscription::new_from_internal_simple(
            internal_subscription,
            self.client.message_bus.clone(),
            self.client.decoder_context(),
        ))
    }
}

#[cfg(test)]
#[path = "exercise_options_builder_tests.rs"]
mod tests;
