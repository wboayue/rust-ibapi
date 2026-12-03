//! Fluent builder for `update_config` write requests.

use crate::config::common::encoders;
use crate::config::{ApiConfig, ConfigWarning, LockAndExit, MessageSetting, OrdersConfig};
use crate::proto;

/// Fluent builder for editing TWS/Gateway configuration.
///
/// Set only the groups you want to change; unset groups are left untouched by
/// the gateway. Terminate with [`submit`](Self::submit). Obtain one from
/// [`Client::update_config`](crate::Client::update_config).
#[must_use = "UpdateConfigBuilder does nothing until you call .submit()"]
pub struct UpdateConfigBuilder<'a, C> {
    pub(in crate::config::builder) client: &'a C,
    lock_and_exit: Option<LockAndExit>,
    messages: Vec<MessageSetting>,
    api: Option<ApiConfig>,
    orders: Option<OrdersConfig>,
    accepted_warnings: Vec<ConfigWarning>,
    reset_api_order_sequence: bool,
}

impl<'a, C> UpdateConfigBuilder<'a, C> {
    pub(in crate::config) fn new(client: &'a C) -> Self {
        Self {
            client,
            lock_and_exit: None,
            messages: Vec::new(),
            api: None,
            orders: None,
            accepted_warnings: Vec::new(),
            reset_api_order_sequence: false,
        }
    }

    /// Edit the API-level configuration (precautions and/or settings).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::config::{ApiConfig, ApiSettings};
    ///
    /// # fn example(client: &ibapi::Client) {
    /// // `.submit()` sends the edit.
    /// let request = client.update_config().api(ApiConfig {
    ///     settings: Some(ApiSettings {
    ///         read_only_api: Some(true),
    ///         ..Default::default()
    ///     }),
    ///     ..Default::default()
    /// });
    /// # }
    /// ```
    pub fn api(mut self, api: ApiConfig) -> Self {
        self.api = Some(api);
        self
    }

    /// Edit the order-handling configuration.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::config::{OrdersConfig, OrdersSmartRouting};
    ///
    /// # fn example(client: &ibapi::Client) {
    /// let request = client.update_config().orders(OrdersConfig {
    ///     smart_routing: Some(OrdersSmartRouting {
    ///         seek_price_improvement: Some(true),
    ///         ..Default::default()
    ///     }),
    /// });
    /// # }
    /// ```
    pub fn orders(mut self, orders: OrdersConfig) -> Self {
        self.orders = Some(orders);
        self
    }

    /// Edit the lock-and-exit (auto-logoff) settings.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::config::{AutoLogoffPeriod, AutoLogoffType, LockAndExit};
    ///
    /// # fn example(client: &ibapi::Client) {
    /// // Restart the gateway at 11:45 PM instead of logging off.
    /// let request = client.update_config().lock_and_exit(LockAndExit {
    ///     auto_logoff_time: Some("11:45".to_owned()),
    ///     auto_logoff_period: Some(AutoLogoffPeriod::Pm),
    ///     auto_logoff_type: Some(AutoLogoffType::Restart),
    /// });
    /// # }
    /// ```
    pub fn lock_and_exit(mut self, lock_and_exit: LockAndExit) -> Self {
        self.lock_and_exit = Some(lock_and_exit);
        self
    }

    /// Add a message-prompt edit. Call repeatedly to edit multiple prompts.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::config::{MessageAction, MessageSetting};
    ///
    /// # fn example(client: &ibapi::Client, id: i32) {
    /// // Answer the prompt with this `id` "yes" without showing it.
    /// let request = client.update_config().message(MessageSetting {
    ///     id: Some(id),
    ///     default_action: Some(MessageAction::Yes),
    ///     ..Default::default()
    /// });
    /// # }
    /// ```
    pub fn message(mut self, message: MessageSetting) -> Self {
        self.messages.push(message);
        self
    }

    /// Add several message-prompt edits at once (appends). Convenient for
    /// replaying a [`Config::messages`](crate::config::Config::messages) snapshot.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::config::Config;
    ///
    /// # fn example(client: &ibapi::Client, saved: Config) {
    /// // Restore the prompts from a saved `client.config()` snapshot.
    /// let request = client.update_config().messages(saved.messages);
    /// # }
    /// ```
    pub fn messages(mut self, messages: impl IntoIterator<Item = MessageSetting>) -> Self {
        self.messages.extend(messages);
        self
    }

    /// Acknowledge a warning from a prior [`UpdateConfigResponse`](crate::config::UpdateConfigResponse)
    /// so the gateway applies the edit on re-submission. Call once per warning.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::config::{OrdersConfig, UpdateConfigResponse};
    ///
    /// # fn example(client: &ibapi::Client, orders: OrdersConfig, response: UpdateConfigResponse) {
    /// // `response` came back from a first `.submit()` of `orders` with a warning.
    /// let mut request = client.update_config().orders(orders);
    /// for warning in response.warnings {
    ///     println!("accepting: {:?}", warning.title);
    ///     request = request.accept_warning(warning);
    /// }
    /// # }
    /// ```
    pub fn accept_warning(mut self, warning: ConfigWarning) -> Self {
        self.accepted_warnings.push(warning);
        self
    }

    /// Acknowledge several warnings at once (appends). Convenient for echoing a
    /// prior [`UpdateConfigResponse::warnings`](crate::config::UpdateConfigResponse)
    /// in one call before re-submitting.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::config::{OrdersConfig, UpdateConfigResponse};
    ///
    /// # fn example(client: &ibapi::Client, orders: OrdersConfig, response: UpdateConfigResponse) {
    /// // Re-submit `orders`, accepting every warning the first `.submit()` returned.
    /// let request = client.update_config().orders(orders).accept_warnings(response.warnings);
    /// # }
    /// ```
    pub fn accept_warnings(mut self, warnings: impl IntoIterator<Item = ConfigWarning>) -> Self {
        self.accepted_warnings.extend(warnings);
        self
    }

    /// Request that the gateway reset the API order-id sequence.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # fn example(client: &ibapi::Client) {
    /// // `.submit()` sends the reset.
    /// let request = client.update_config().reset_api_order_sequence();
    /// # }
    /// ```
    pub fn reset_api_order_sequence(mut self) -> Self {
        self.reset_api_order_sequence = true;
        self
    }

    /// Assemble the wire request from the accumulated edits.
    pub(in crate::config) fn to_proto(&self, request_id: i32) -> proto::UpdateConfigRequest {
        proto::UpdateConfigRequest {
            req_id: Some(request_id),
            lock_and_exit: self.lock_and_exit.as_ref().map(encoders::to_proto_lock_and_exit),
            messages: self.messages.iter().map(encoders::to_proto_message).collect(),
            api: self.api.as_ref().map(encoders::to_proto_api),
            orders: self.orders.as_ref().map(encoders::to_proto_orders),
            accepted_warnings: self.accepted_warnings.iter().map(encoders::to_proto_warning).collect(),
            reset_api_order_sequence: self.reset_api_order_sequence.then_some(true),
        }
    }
}
