use super::*;
use crate::testdata::builders::config::config_response;
use crate::testdata::builders::ResponseProtoEncoder;

#[test]
fn decode_config_proto_populated() {
    let p = config_response()
        .read_only_api(true)
        .socket_port(4002)
        .trusted_ip("127.0.0.1")
        .bypass_bond_warning(true)
        .seek_price_improvement(true)
        .auto_logoff_time("23:59")
        .message(1, "Order Warning", false)
        .to_proto();

    let config = decode_config_proto(p).unwrap();

    let api = config.api.expect("api present");
    let settings = api.settings.expect("settings present");
    assert_eq!(settings.read_only_api, Some(true));
    assert_eq!(settings.socket_port, Some(4002));
    assert_eq!(settings.trusted_ips, vec!["127.0.0.1".to_string()]);
    assert_eq!(api.precautions.expect("precautions present").bypass_bond_warning, Some(true));

    let orders = config.orders.expect("orders present");
    assert_eq!(orders.smart_routing.expect("smart routing present").seek_price_improvement, Some(true));

    assert_eq!(
        config.lock_and_exit.expect("lock_and_exit present").auto_logoff_time,
        Some("23:59".to_string())
    );

    assert_eq!(config.messages.len(), 1);
    assert_eq!(config.messages[0].id, Some(1));
    assert_eq!(config.messages[0].title, Some("Order Warning".to_string()));
    assert_eq!(config.messages[0].enabled, Some(false));
}

#[test]
fn decode_config_proto_empty() {
    let config = decode_config_proto(proto::ConfigResponse::default()).unwrap();

    assert_eq!(config, Config::default());
    assert!(config.api.is_none());
    assert!(config.orders.is_none());
    assert!(config.lock_and_exit.is_none());
    assert!(config.messages.is_empty());
}

#[test]
fn decode_update_config_proto_populated() {
    let p = crate::testdata::builders::config::update_config_response()
        .status("warning")
        .message("please confirm")
        .changed_field("socketPort")
        .error("bad value")
        .warning(131, "Confirm Mandatory Cap Price")
        .to_proto();
    let response = decode_update_config_proto(p).unwrap();
    assert_eq!(response.status.as_deref(), Some("warning"));
    assert_eq!(response.message.as_deref(), Some("please confirm"));
    assert_eq!(response.changed_fields, vec!["socketPort".to_string()]);
    assert_eq!(response.errors, vec!["bad value".to_string()]);
    assert_eq!(response.warnings.len(), 1);
    assert_eq!(response.warnings[0].message_id, Some(131));
    assert_eq!(response.warnings[0].title.as_deref(), Some("Confirm Mandatory Cap Price"));
}

/// The config is written back with `update_config`, so re-encoding must give the same text.
/// Live values from a `config()` read (docs/wire-facts/protocol.md): `PM`, `restart`, `error`,
/// `ascii7`, `instrument`, `Hidden`. Synthetic: an empty and an unmodeled (`Ask`)
/// `default_action`.
#[test]
fn decode_config_proto_types_vocabulary_fields_and_reencodes_them() {
    use crate::config::common::encoders::{to_proto_api, to_proto_lock_and_exit, to_proto_message};
    use crate::config::{ApiMessageEncoding, AutoLogoffPeriod, AutoLogoffType, LoggingLevel, MessageAction, TimeZoneSource};

    let lock_and_exit = proto::LockAndExitConfig {
        auto_logoff_time: Some("10:00".into()),
        auto_logoff_period: Some("PM".into()),
        auto_logoff_type: Some("restart".into()),
    };
    let settings = proto::ApiSettingsConfig {
        logging_level: Some("error".into()),
        encode_api_messages: Some("ascii7".into()),
        send_instrument_timezone: Some("instrument".into()),
        ..Default::default()
    };
    let api = proto::ApiConfig {
        settings: Some(settings),
        ..Default::default()
    };
    let message = |id, action: &str| proto::MessageConfig {
        id: Some(id),
        default_action: Some(action.into()),
        ..Default::default()
    };
    let messages = vec![message(1, "Hidden"), message(2, ""), message(3, "Ask")];
    let config = decode_config_proto(proto::ConfigResponse {
        lock_and_exit: Some(lock_and_exit.clone()),
        api: Some(api.clone()),
        messages: messages.clone(),
        ..Default::default()
    })
    .unwrap();

    let decoded_lock_and_exit = config.lock_and_exit.as_ref().unwrap();
    assert_eq!(decoded_lock_and_exit.auto_logoff_period, Some(AutoLogoffPeriod::Pm));
    assert_eq!(decoded_lock_and_exit.auto_logoff_type, Some(AutoLogoffType::Restart));
    let decoded_settings = config.api.as_ref().unwrap().settings.as_ref().unwrap();
    assert_eq!(decoded_settings.logging_level, Some(LoggingLevel::Error));
    assert_eq!(decoded_settings.encode_api_messages, Some(ApiMessageEncoding::Ascii7));
    assert_eq!(decoded_settings.send_instrument_timezone, Some(TimeZoneSource::Instrument));
    assert_eq!(config.messages[0].default_action, Some(MessageAction::Hidden));
    assert_eq!(config.messages[1].default_action, None, "empty is unset");
    assert_eq!(config.messages[2].default_action, Some(MessageAction::Unknown("Ask".into())));

    assert_eq!(to_proto_lock_and_exit(decoded_lock_and_exit), lock_and_exit);
    assert_eq!(to_proto_api(config.api.as_ref().unwrap()), api);
    assert_eq!(to_proto_message(&config.messages[0]), messages[0]);
    assert_eq!(to_proto_message(&config.messages[1]).default_action, None, "empty is not written back");
    assert_eq!(to_proto_message(&config.messages[2]), messages[2]);
}
