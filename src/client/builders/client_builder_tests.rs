//! Unit tests for `ClientBuilder` — exercise the validation paths without a
//! gateway. Live-handshake assertions live in `integration/{sync,async}/tests/connection.rs`.

use crate::errors::Error;
use crate::market_data::historical::HistoricalPacer;
use crate::transport::common::MAX_RECONNECT_ATTEMPTS;
use crate::transport::rate_limiter::RateLimiter;

use super::BuilderState;
use crate::common::request_helpers::OneShotTimeout;

fn assert_invalid_argument(err: Option<Error>, expected_substr: &str) {
    let err = err.expect("expected failure");
    assert!(
        matches!(&err, Error::InvalidArgument(m) if m.contains(expected_substr)),
        "expected InvalidArgument containing {expected_substr:?}, got {err:?}"
    );
}

#[test]
fn validate_passes_reconnect_limit_through() {
    let base = || BuilderState {
        address: Some("127.0.0.1:4002".into()),
        client_id: Some(100),
        ..Default::default()
    };

    let config = base().validate().expect("validate");
    assert_eq!(config.connection.max_reconnect_attempts, Some(MAX_RECONNECT_ATTEMPTS));

    let mut limited = base();
    limited.max_reconnect_attempts = Some(50);
    assert_eq!(limited.validate().expect("validate").connection.max_reconnect_attempts, Some(50));

    let mut unlimited = base();
    unlimited.max_reconnect_attempts = None;
    assert_eq!(unlimited.validate().expect("validate").connection.max_reconnect_attempts, None);
}

fn connectable() -> BuilderState {
    BuilderState {
        address: Some("127.0.0.1:4002".into()),
        client_id: Some(100),
        ..Default::default()
    }
}

#[test]
fn validate_passes_rate_limiter_through() {
    assert!(
        connectable().validate().expect("validate").rate_limiter.is_none(),
        "limiter on by default"
    );

    // The config carries the caller's limiter, not a copy with its own budget.
    let limiter = RateLimiter::per_second(10);
    let mut state = connectable();
    state.rate_limiter = Some(limiter.clone());
    let passed = state.validate().expect("validate").rate_limiter.expect("limiter dropped");
    passed.reserve(std::time::Instant::now(), false);
    assert_eq!(limiter.reserved_until(), passed.reserved_until());
}

#[test]
fn validate_rejects_zero_rate_limit() {
    let mut state = connectable();
    state.rate_limiter = Some(RateLimiter::per_second(0));
    assert_invalid_argument(state.validate().err(), "rate_limiter");
}

#[test]
fn validate_passes_historical_pacer_through() {
    assert!(connectable().validate().expect("validate").historical_pacer.is_none());

    // The config carries the caller's pacer, not a copy with its own budget.
    let pacer = HistoricalPacer::new(1, std::time::Duration::from_secs(600));
    let mut state = connectable();
    state.historical_pacer = Some(pacer.clone());
    let passed = state.validate().expect("validate").historical_pacer.expect("pacer dropped");
    let now = std::time::Instant::now();
    passed.reserve(now, 1);
    assert_eq!(pacer.reserved(now), 1);
}

#[test]
fn validate_rejects_historical_pacer_out_of_range() {
    let day = std::time::Duration::from_secs(24 * 60 * 60);
    let cases = [
        ("no requests", 0, std::time::Duration::from_secs(600)),
        ("zero window", 60, std::time::Duration::ZERO),
        ("window over a day", 60, day + std::time::Duration::from_secs(1)),
    ];
    for (name, requests, window) in cases {
        let mut state = connectable();
        state.historical_pacer = Some(HistoricalPacer::new(requests, window));
        let err = state.validate().err();
        assert!(
            matches!(&err, Some(Error::InvalidArgument(m)) if m.contains("historical_pacer")),
            "{name}: {err:?}"
        );
    }

    let mut state = connectable();
    state.historical_pacer = Some(HistoricalPacer::new(60, day));
    assert!(state.validate().is_ok(), "a day is accepted");
}

#[test]
fn validate_passes_one_shot_timeout_through() {
    assert_eq!(connectable().validate().expect("validate").one_shot_timeout, OneShotTimeout::Unset);

    let mut state = connectable();
    state.one_shot_timeout = OneShotTimeout::Fixed(std::time::Duration::from_secs(60));
    assert_eq!(
        state.validate().expect("validate").one_shot_timeout,
        OneShotTimeout::Fixed(std::time::Duration::from_secs(60))
    );

    let mut state = connectable();
    state.one_shot_timeout = OneShotTimeout::Unbounded;
    assert_eq!(state.validate().expect("validate").one_shot_timeout, OneShotTimeout::Unbounded);
}

#[test]
fn validate_rejects_zero_one_shot_timeout() {
    let mut state = connectable();
    state.one_shot_timeout = OneShotTimeout::Fixed(std::time::Duration::ZERO);
    assert_invalid_argument(state.validate().err(), "one_shot_timeout");
}

#[cfg(feature = "sync")]
mod sync_tests {
    use super::super::sync_impl::ClientBuilder;
    use super::assert_invalid_argument;
    use crate::common::request_helpers::OneShotTimeout;

    #[test]
    fn connect_without_address_returns_invalid_argument() {
        let result = ClientBuilder::default().client_id(100).connect();
        assert_invalid_argument(result.err(), "address");
    }

    #[test]
    fn connect_without_client_id_returns_invalid_argument() {
        let result = ClientBuilder::default().address("127.0.0.1:4002").connect();
        assert_invalid_argument(result.err(), "client_id");
    }

    #[test]
    fn connect_with_address_and_connector_returns_invalid_argument() {
        let result = ClientBuilder::default()
            .address("127.0.0.1:4002")
            .connector(|| std::net::TcpStream::connect("127.0.0.1:4002"))
            .client_id(100)
            .connect();
        assert_invalid_argument(result.err(), "not both");
    }

    #[test]
    fn connector_stands_in_for_address() {
        let builder = ClientBuilder::default()
            .connector(|| std::net::TcpStream::connect("127.0.0.1:4002"))
            .client_id(100);
        let config = builder.state.validate().expect("validate");
        assert!(matches!(
            config.connection.endpoint,
            crate::connection::common::Endpoint::BlockingStream(_)
        ));
    }

    #[test]
    fn reconnect_limit_configurators_set_state() {
        assert_eq!(
            ClientBuilder::default().state.max_reconnect_attempts,
            Some(crate::transport::common::MAX_RECONNECT_ATTEMPTS)
        );
        assert_eq!(ClientBuilder::default().max_reconnect_attempts(50).state.max_reconnect_attempts, Some(50));
        assert_eq!(ClientBuilder::default().reconnect_forever().state.max_reconnect_attempts, None);
    }

    #[test]
    fn tcp_no_delay_defaults_on() {
        assert!(ClientBuilder::default().state.tcp_no_delay);
        assert!(!ClientBuilder::default().tcp_no_delay(false).state.tcp_no_delay);
    }

    #[test]
    fn rate_limiter_configurator_sets_state() {
        assert!(ClientBuilder::default().state.rate_limiter.is_none());
        let builder = ClientBuilder::default().rate_limiter(crate::RateLimiter::per_second(7));
        assert_eq!(builder.state.rate_limiter.map(|l| l.messages_per_second()), Some(7));
    }

    #[test]
    fn historical_pacer_configurator_sets_state() {
        assert!(ClientBuilder::default().state.historical_pacer.is_none());
        let pacer = crate::market_data::historical::HistoricalPacer::new(7, std::time::Duration::from_secs(60));
        let builder = ClientBuilder::default().historical_pacer(pacer);
        assert_eq!(builder.state.historical_pacer.map(|p| p.requests()), Some(7));
    }

    #[test]
    fn one_shot_timeout_configurators_set_state() {
        let five = std::time::Duration::from_secs(5);
        assert_eq!(ClientBuilder::default().state.one_shot_timeout, OneShotTimeout::Unset);
        assert_eq!(
            ClientBuilder::default().one_shot_timeout(five).state.one_shot_timeout,
            OneShotTimeout::Fixed(five)
        );
        assert_eq!(
            ClientBuilder::default().no_one_shot_timeout().state.one_shot_timeout,
            OneShotTimeout::Unbounded
        );
        // The last call applies.
        assert_eq!(
            ClientBuilder::default()
                .one_shot_timeout(five)
                .no_one_shot_timeout()
                .state
                .one_shot_timeout,
            OneShotTimeout::Unbounded
        );
        assert_eq!(
            ClientBuilder::default()
                .no_one_shot_timeout()
                .one_shot_timeout(five)
                .state
                .one_shot_timeout,
            OneShotTimeout::Fixed(five)
        );
    }
}

#[cfg(feature = "async")]
mod async_tests {
    use super::super::async_impl::ClientBuilder;
    use super::assert_invalid_argument;
    use crate::common::request_helpers::OneShotTimeout;
    use crate::connection::common::Endpoint;

    #[tokio::test]
    async fn connect_without_address_returns_invalid_argument() {
        let result = ClientBuilder::default().client_id(100).connect().await;
        assert_invalid_argument(result.err(), "address");
    }

    #[tokio::test]
    async fn connect_without_client_id_returns_invalid_argument() {
        let result = ClientBuilder::default().address("127.0.0.1:4002").connect().await;
        assert_invalid_argument(result.err(), "client_id");
    }

    #[tokio::test]
    async fn connect_with_address_and_connector_returns_invalid_argument() {
        let result = ClientBuilder::default()
            .address("127.0.0.1:4002")
            .connector(|| tokio::net::TcpStream::connect("127.0.0.1:4002"))
            .client_id(100)
            .connect()
            .await;
        assert_invalid_argument(result.err(), "not both");
    }

    #[test]
    fn connector_stands_in_for_address() {
        let builder = ClientBuilder::default()
            .connector(|| tokio::net::TcpStream::connect("127.0.0.1:4002"))
            .client_id(100);
        let config = builder.state.validate().expect("validate");
        assert!(matches!(config.connection.endpoint, Endpoint::Stream(_)));
    }

    #[tokio::test]
    async fn connect_with_zero_channel_capacity_returns_invalid_argument() {
        // tokio's broadcast::channel(0) panics; the builder must reject it
        // at the validation seam instead.
        let result = ClientBuilder::default()
            .address("127.0.0.1:4002")
            .client_id(100)
            .channel_capacity(0)
            .connect()
            .await;
        assert_invalid_argument(result.err(), "channel_capacity");
    }

    #[test]
    fn reconnect_limit_configurators_set_state() {
        assert_eq!(
            ClientBuilder::default().state.max_reconnect_attempts,
            Some(crate::transport::common::MAX_RECONNECT_ATTEMPTS)
        );
        assert_eq!(ClientBuilder::default().max_reconnect_attempts(50).state.max_reconnect_attempts, Some(50));
        assert_eq!(ClientBuilder::default().reconnect_forever().state.max_reconnect_attempts, None);
    }

    #[test]
    fn tcp_no_delay_defaults_on() {
        assert!(ClientBuilder::default().state.tcp_no_delay);
        assert!(!ClientBuilder::default().tcp_no_delay(false).state.tcp_no_delay);
    }

    #[test]
    fn rate_limiter_configurator_sets_state() {
        assert!(ClientBuilder::default().state.rate_limiter.is_none());
        let builder = ClientBuilder::default().rate_limiter(crate::RateLimiter::per_second(7));
        assert_eq!(builder.state.rate_limiter.map(|l| l.messages_per_second()), Some(7));
    }

    #[test]
    fn historical_pacer_configurator_sets_state() {
        assert!(ClientBuilder::default().state.historical_pacer.is_none());
        let pacer = crate::market_data::historical::HistoricalPacer::new(7, std::time::Duration::from_secs(60));
        let builder = ClientBuilder::default().historical_pacer(pacer);
        assert_eq!(builder.state.historical_pacer.map(|p| p.requests()), Some(7));
    }

    #[test]
    fn one_shot_timeout_configurators_set_state() {
        let five = std::time::Duration::from_secs(5);
        assert_eq!(ClientBuilder::default().state.one_shot_timeout, OneShotTimeout::Unset);
        assert_eq!(
            ClientBuilder::default().one_shot_timeout(five).state.one_shot_timeout,
            OneShotTimeout::Fixed(five)
        );
        assert_eq!(
            ClientBuilder::default().no_one_shot_timeout().state.one_shot_timeout,
            OneShotTimeout::Unbounded
        );
        // The last call applies.
        assert_eq!(
            ClientBuilder::default()
                .one_shot_timeout(five)
                .no_one_shot_timeout()
                .state
                .one_shot_timeout,
            OneShotTimeout::Unbounded
        );
        assert_eq!(
            ClientBuilder::default()
                .no_one_shot_timeout()
                .one_shot_timeout(five)
                .state
                .one_shot_timeout,
            OneShotTimeout::Fixed(five)
        );
    }
}
