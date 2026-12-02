use super::*;
use crate::common::test_utils::wire_enum::{check_wire_enum_rejects_unknown, check_wire_enum_round_trip};

const LOGGING_LEVELS: [(LoggingLevel, &str); 5] = [
    (LoggingLevel::System, "system"),
    (LoggingLevel::Error, "error"),
    (LoggingLevel::Warning, "warning"),
    (LoggingLevel::Info, "info"),
    (LoggingLevel::Detail, "detail"),
];

#[test]
fn logging_level_round_trip() {
    check_wire_enum_round_trip(&LOGGING_LEVELS);
    // Matching is exact: a case variant or a new value is kept and sent back unchanged.
    check_wire_enum_round_trip(&[(LoggingLevel::Unknown("Error".into()), "Error")]);
    check_wire_enum_rejects_unknown::<LoggingLevel>(&[""]);
}

#[test]
fn logging_levels_covers_every_variant() {
    // No wildcard: a new variant fails to compile here until it joins the table.
    fn modeled_index(v: &LoggingLevel) -> Option<usize> {
        match v {
            LoggingLevel::System => Some(0),
            LoggingLevel::Error => Some(1),
            LoggingLevel::Warning => Some(2),
            LoggingLevel::Info => Some(3),
            LoggingLevel::Detail => Some(4),
            LoggingLevel::Unknown(_) => None,
        }
    }
    let mut seen = [false; 5];
    for (variant, _) in &LOGGING_LEVELS {
        seen[modeled_index(variant).expect("table holds only modeled variants")] = true;
    }
    assert!(seen.iter().all(|&s| s), "LOGGING_LEVELS is missing a variant");
}

const API_MESSAGE_ENCODINGS: [(ApiMessageEncoding, &str); 2] =
    [(ApiMessageEncoding::OsCodePage, "osCodePage"), (ApiMessageEncoding::Ascii7, "ascii7")];

#[test]
fn api_message_encoding_round_trip() {
    check_wire_enum_round_trip(&API_MESSAGE_ENCODINGS);
    // Matching is exact: a case variant or a new value is kept and sent back unchanged.
    check_wire_enum_round_trip(&[(ApiMessageEncoding::Unknown("ascii8".into()), "ascii8")]);
    check_wire_enum_rejects_unknown::<ApiMessageEncoding>(&[""]);
}

#[test]
fn api_message_encodings_covers_every_variant() {
    // No wildcard: a new variant fails to compile here until it joins the table.
    fn modeled_index(v: &ApiMessageEncoding) -> Option<usize> {
        match v {
            ApiMessageEncoding::OsCodePage => Some(0),
            ApiMessageEncoding::Ascii7 => Some(1),
            ApiMessageEncoding::Unknown(_) => None,
        }
    }
    let mut seen = [false; 2];
    for (variant, _) in &API_MESSAGE_ENCODINGS {
        seen[modeled_index(variant).expect("table holds only modeled variants")] = true;
    }
    assert!(seen.iter().all(|&s| s), "API_MESSAGE_ENCODINGS is missing a variant");
}

const TIME_ZONE_SOURCES: [(TimeZoneSource, &str); 3] = [
    (TimeZoneSource::Instrument, "instrument"),
    (TimeZoneSource::Operator, "operator"),
    (TimeZoneSource::Utc, "utc"),
];

#[test]
fn time_zone_source_round_trip() {
    check_wire_enum_round_trip(&TIME_ZONE_SOURCES);
    // Matching is exact: a case variant or a new value is kept and sent back unchanged.
    check_wire_enum_round_trip(&[(TimeZoneSource::Unknown("UTC".into()), "UTC")]);
    check_wire_enum_rejects_unknown::<TimeZoneSource>(&[""]);
}

#[test]
fn time_zone_sources_covers_every_variant() {
    // No wildcard: a new variant fails to compile here until it joins the table.
    fn modeled_index(v: &TimeZoneSource) -> Option<usize> {
        match v {
            TimeZoneSource::Instrument => Some(0),
            TimeZoneSource::Operator => Some(1),
            TimeZoneSource::Utc => Some(2),
            TimeZoneSource::Unknown(_) => None,
        }
    }
    let mut seen = [false; 3];
    for (variant, _) in &TIME_ZONE_SOURCES {
        seen[modeled_index(variant).expect("table holds only modeled variants")] = true;
    }
    assert!(seen.iter().all(|&s| s), "TIME_ZONE_SOURCES is missing a variant");
}

const AUTO_LOGOFF_TYPES: [(AutoLogoffType, &str); 2] = [(AutoLogoffType::Logoff, "logoff"), (AutoLogoffType::Restart, "restart")];

#[test]
fn auto_logoff_type_round_trip() {
    check_wire_enum_round_trip(&AUTO_LOGOFF_TYPES);
    // Matching is exact: a case variant or a new value is kept and sent back unchanged.
    check_wire_enum_round_trip(&[(AutoLogoffType::Unknown("shutdown".into()), "shutdown")]);
    check_wire_enum_rejects_unknown::<AutoLogoffType>(&[""]);
}

#[test]
fn auto_logoff_types_covers_every_variant() {
    // No wildcard: a new variant fails to compile here until it joins the table.
    fn modeled_index(v: &AutoLogoffType) -> Option<usize> {
        match v {
            AutoLogoffType::Logoff => Some(0),
            AutoLogoffType::Restart => Some(1),
            AutoLogoffType::Unknown(_) => None,
        }
    }
    let mut seen = [false; 2];
    for (variant, _) in &AUTO_LOGOFF_TYPES {
        seen[modeled_index(variant).expect("table holds only modeled variants")] = true;
    }
    assert!(seen.iter().all(|&s| s), "AUTO_LOGOFF_TYPES is missing a variant");
}

const AUTO_LOGOFF_PERIODS: [(AutoLogoffPeriod, &str); 2] = [(AutoLogoffPeriod::Am, "AM"), (AutoLogoffPeriod::Pm, "PM")];

#[test]
fn auto_logoff_period_round_trip() {
    check_wire_enum_round_trip(&AUTO_LOGOFF_PERIODS);
    // Matching is exact: a case variant or a new value is kept and sent back unchanged.
    check_wire_enum_round_trip(&[(AutoLogoffPeriod::Unknown("pm".into()), "pm")]);
    check_wire_enum_rejects_unknown::<AutoLogoffPeriod>(&[""]);
}

#[test]
fn auto_logoff_periods_covers_every_variant() {
    // No wildcard: a new variant fails to compile here until it joins the table.
    fn modeled_index(v: &AutoLogoffPeriod) -> Option<usize> {
        match v {
            AutoLogoffPeriod::Am => Some(0),
            AutoLogoffPeriod::Pm => Some(1),
            AutoLogoffPeriod::Unknown(_) => None,
        }
    }
    let mut seen = [false; 2];
    for (variant, _) in &AUTO_LOGOFF_PERIODS {
        seen[modeled_index(variant).expect("table holds only modeled variants")] = true;
    }
    assert!(seen.iter().all(|&s| s), "AUTO_LOGOFF_PERIODS is missing a variant");
}

const MESSAGE_ACTIONS: [(MessageAction, &str); 3] = [(MessageAction::Yes, "Yes"), (MessageAction::No, "No"), (MessageAction::Hidden, "Hidden")];

#[test]
fn message_action_round_trip() {
    check_wire_enum_round_trip(&MESSAGE_ACTIONS);
    // Matching is exact: a case variant or a new value is kept and sent back unchanged.
    check_wire_enum_round_trip(&[(MessageAction::Unknown("Ask".into()), "Ask")]);
    check_wire_enum_rejects_unknown::<MessageAction>(&[""]);
}

#[test]
fn message_actions_covers_every_variant() {
    // No wildcard: a new variant fails to compile here until it joins the table.
    fn modeled_index(v: &MessageAction) -> Option<usize> {
        match v {
            MessageAction::Yes => Some(0),
            MessageAction::No => Some(1),
            MessageAction::Hidden => Some(2),
            MessageAction::Unknown(_) => None,
        }
    }
    let mut seen = [false; 3];
    for (variant, _) in &MESSAGE_ACTIONS {
        seen[modeled_index(variant).expect("table holds only modeled variants")] = true;
    }
    assert!(seen.iter().all(|&s| s), "MESSAGE_ACTIONS is missing a variant");
}

#[test]
fn config_enum_fields_load_empty_and_absent_as_none() {
    let settings: ApiSettings = serde_json::from_value(serde_json::json!({
        "logging_level": "",
        "encode_api_messages": "ascii7",
        "send_instrument_timezone": null,
        "trusted_ips": [],
    }))
    .unwrap();
    assert_eq!(settings.logging_level, None);
    assert_eq!(settings.encode_api_messages, Some(ApiMessageEncoding::Ascii7));
    assert_eq!(settings.send_instrument_timezone, None);

    let lock_and_exit: LockAndExit = serde_json::from_value(serde_json::json!({ "auto_logoff_type": "", "auto_logoff_period": "PM" })).unwrap();
    assert_eq!(lock_and_exit.auto_logoff_type, None);
    assert_eq!(lock_and_exit.auto_logoff_period, Some(AutoLogoffPeriod::Pm));

    let message: MessageSetting = serde_json::from_value(serde_json::json!({ "default_action": "Ask" })).unwrap();
    assert_eq!(message.default_action, Some(MessageAction::Unknown("Ask".into())));
    let message: MessageSetting = serde_json::from_value(serde_json::json!({ "default_action": "" })).unwrap();
    assert_eq!(message.default_action, None);
}
