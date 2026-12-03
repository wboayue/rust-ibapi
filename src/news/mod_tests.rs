use super::*;
use crate::common::test_utils::wire_enum::check_wire_code_round_trip;

#[test]
fn message_type_round_trips_every_wire_code() {
    check_wire_code_round_trip(
        &[
            (BulletinType::Regular, 1),
            (BulletinType::ExchangeUnavailable, 2),
            (BulletinType::ExchangeAvailable, 3),
            (BulletinType::Unknown(0), 0),
            (BulletinType::Unknown(4), 4),
            (BulletinType::Unknown(-1), -1),
        ],
        BulletinType::Unknown,
    );
}

#[test]
fn article_type_round_trips_every_wire_code() {
    check_wire_code_round_trip(
        &[
            (ArticleType::Text, 0),
            (ArticleType::Binary, 1),
            (ArticleType::Unknown(2), 2),
            (ArticleType::Unknown(-1), -1),
        ],
        ArticleType::Unknown,
    );
}

#[test]
fn news_headline_extra_data_serde() {
    let base = NewsHeadline {
        time: None,
        provider_code: "BRFG".into(),
        article_id: "BRFG$1".into(),
        headline: "h".into(),
        extra_data: None,
    };
    // (case, field value, serialized JSON); loading the JSON gives the headline back
    let rows: [(&str, Option<&str>, &str); 2] = [
        (
            "none is null",
            None,
            r#"{"time":null,"provider_code":"BRFG","article_id":"BRFG$1","headline":"h","extra_data":null}"#,
        ),
        (
            "some is a string",
            Some("A:800015:L:en"),
            r#"{"time":null,"provider_code":"BRFG","article_id":"BRFG$1","headline":"h","extra_data":"A:800015:L:en"}"#,
        ),
    ];
    for (case, value, json) in rows {
        let headline = NewsHeadline {
            extra_data: value.map(String::from),
            ..base.clone()
        };
        assert_eq!(serde_json::to_string(&headline).unwrap(), json, "{case}");
        assert_eq!(serde_json::from_str::<NewsHeadline>(json).unwrap(), headline, "{case}");
    }

    // 5.x wrote `""` for a headline with no extra data
    let loads: [(&str, &str); 3] = [
        (
            "missing key",
            r#"{"time":null,"provider_code":"BRFG","article_id":"BRFG$1","headline":"h"}"#,
        ),
        (
            "null",
            r#"{"time":null,"provider_code":"BRFG","article_id":"BRFG$1","headline":"h","extra_data":null}"#,
        ),
        (
            "empty string",
            r#"{"time":null,"provider_code":"BRFG","article_id":"BRFG$1","headline":"h","extra_data":""}"#,
        ),
    ];
    for (case, json) in loads {
        let headline: NewsHeadline = serde_json::from_str(json).unwrap();
        assert_eq!(headline.extra_data, None, "{case}");
    }
}
