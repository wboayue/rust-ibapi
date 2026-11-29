//! Asynchronous implementation of configuration retrieval.

use crate::{
    common::request_helpers::{self, expect_proto},
    protocol::{check_version, Features},
    Client, Error,
};

use super::builder::UpdateConfigBuilder;
use super::{common::decoders, encoders, Config};

impl Client {
    /// Reads the TWS/Gateway configuration (API, precautions, orders, and
    /// lock-and-exit settings) the gateway is currently running with.
    ///
    /// This is a read-only snapshot; fields the gateway does not report are
    /// left as `None`.
    ///
    /// # Errors
    /// [`Error::Timeout`] if TWS sends no answer within 30 minutes, or within [`one_shot_timeout`](crate::ClientBuilder::one_shot_timeout) when set; not after [`no_one_shot_timeout`](crate::ClientBuilder::no_one_shot_timeout).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::prelude::*;
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///     let config = client.config().await.expect("request config failed");
    ///     println!("{config:?}");
    /// }
    /// ```
    pub async fn config(&self) -> Result<Config, Error> {
        check_version(self.server_version(), Features::CONFIG)?;

        request_helpers::one_shot_by_request_id(self, encoders::encode_request_config, expect_proto(decoders::decode_config_proto)).await
    }

    /// Begins a fluent [`UpdateConfigBuilder`] to edit the TWS/Gateway
    /// configuration. Set only the groups you want to change and terminate with
    /// [`submit`](UpdateConfigBuilder::submit).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ibapi::prelude::*;
    /// use ibapi::config::{OrdersConfig, OrdersSmartRouting};
    ///
    /// #[tokio::main]
    /// async fn main() {
    ///     let client = Client::connect("127.0.0.1:4002", 100).await.expect("connection failed");
    ///
    ///     let response = client
    ///         .update_config()
    ///         .orders(OrdersConfig {
    ///             smart_routing: Some(OrdersSmartRouting {
    ///                 seek_price_improvement: Some(true),
    ///                 ..Default::default()
    ///             }),
    ///         })
    ///         .submit()
    ///         .await
    ///         .expect("update config failed");
    ///     println!("{response:?}");
    /// }
    /// ```
    pub fn update_config(&self) -> UpdateConfigBuilder<'_, Client> {
        UpdateConfigBuilder::new(self)
    }
}

#[cfg(test)]
#[path = "async_tests.rs"]
mod tests;
