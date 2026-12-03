use super::*;
use crate::common::test_utils::helpers::assert_rejects_text_framing;
use crate::messages::IncomingMessages;
use crate::news::BulletinType;
use time::macros::datetime;

#[test]
fn decode_news_bulletin_proto_works() {
    let proto_msg = crate::proto::NewsBulletin {
        news_msg_id: Some(42),
        news_msg_type: Some(1),
        news_message: Some("Market closed early".into()),
        originating_exch: Some("NYSE".into()),
    };

    let result = decode_news_bulletin_proto(proto_msg).unwrap();
    assert_eq!(result.message_id, 42);
    assert_eq!(result.message_type, BulletinType::Regular);
    assert_eq!(result.message, "Market closed early");
    assert_eq!(result.exchange, "NYSE");
}

/// TWS may omit the type; like the reference client (`EDecoder.cs`), it reads as code 0.
#[test]
fn decode_news_bulletin_omitted_type_is_unknown_zero() {
    let proto_msg = crate::proto::NewsBulletin {
        news_msg_id: Some(42),
        news_msg_type: None,
        news_message: Some("Market closed early".into()),
        originating_exch: Some("NYSE".into()),
    };

    let result = decode_news_bulletin_proto(proto_msg).unwrap();
    assert_eq!(result.message_type, BulletinType::Unknown(0));
}

#[test]
fn decode_news_article_proto_works() {
    let proto_msg = crate::proto::NewsArticle {
        req_id: Some(1),
        article_type: Some(0),
        article_text: Some("Full article text here".into()),
    };

    let result = decode_news_article_proto(proto_msg).unwrap();
    assert_eq!(result.article_type, ArticleType::Text);
    assert_eq!(result.article_text, "Full article text here");
}

#[test]
fn decode_news_article_proto_article_types() {
    let cases = [
        ("text", Some(0), ArticleType::Text),
        ("binary", Some(1), ArticleType::Binary),
        ("absent is code 0", None, ArticleType::Text),
        ("unmodeled code is kept, not an error", Some(2), ArticleType::Unknown(2)),
    ];
    for (label, article_type, expected) in cases {
        let body = decode_news_article_proto(crate::proto::NewsArticle {
            req_id: Some(1),
            article_type,
            article_text: Some("body".into()),
        })
        .unwrap_or_else(|e| panic!("{label}: {e:?}"));
        assert_eq!(body.article_type, expected, "{label}");
        assert_eq!(body.article_text, "body", "{label}: body passed through");
    }
}

#[test]
fn decode_historical_news_proto_works() {
    let proto_msg = crate::proto::HistoricalNews {
        req_id: Some(1),
        time: Some("2023-04-10 13:30:00.000".into()),
        provider_code: Some("BRFG".into()),
        article_id: Some("BRFG$12345".into()),
        headline: Some("Market Update".into()),
    };

    let result = decode_historical_news_proto(proto_msg).unwrap();
    assert_eq!(result.provider_code, "BRFG");
    assert_eq!(result.article_id, "BRFG$12345");
    assert_eq!(result.headline, "Market Update");
    assert_eq!(result.time, Some(datetime!(2023-04-10 13:30:00 UTC)));
}

/// Absent, empty or malformed `time` leaves the article undated instead of
/// failing it (an error would end the subscription) or dating it 1970-01-01.
#[test]
fn decode_historical_news_proto_unusable_time_is_none() {
    let cases = [
        ("absent", None),
        ("empty", Some("")),
        ("garbage", Some("abc")),
        ("compact date", Some("20230410 13:30:00")),
        ("date only", Some("2023-04-10")),
        ("no fraction", Some("2023-04-10 13:30:00")),
    ];
    for (label, time) in cases {
        let proto_msg = crate::proto::HistoricalNews {
            req_id: Some(1),
            time: time.map(String::from),
            headline: Some("Market Update".into()),
            ..Default::default()
        };

        let result = decode_historical_news_proto(proto_msg).unwrap_or_else(|e| panic!("{label}: {e}"));
        assert_eq!(result.time, None, "{label}");
        assert_eq!(result.headline, "Market Update", "{label}: article still delivered");
    }
}

#[test]
fn decode_historical_news_end_proto_works() {
    for (has_more, expected) in [(Some(true), true), (Some(false), false), (None, false)] {
        let proto_msg = crate::proto::HistoricalNewsEnd { req_id: Some(1), has_more };
        assert_eq!(decode_historical_news_end_proto(proto_msg), expected, "{has_more:?}");
    }
}

#[test]
fn decode_news_providers_proto_works() {
    let proto_msg = crate::proto::NewsProviders {
        news_providers: vec![
            crate::proto::NewsProvider {
                provider_code: Some("BRFG".into()),
                provider_name: Some("Briefing.com".into()),
            },
            crate::proto::NewsProvider {
                provider_code: Some("DJ-N".into()),
                provider_name: Some("Dow Jones News".into()),
            },
        ],
    };
    let result = decode_news_providers_proto(proto_msg).unwrap();
    assert_eq!(result.len(), 2);
    assert_eq!(result[0].code, "BRFG");
    assert_eq!(result[0].name, "Briefing.com");
    assert_eq!(result[1].code, "DJ-N");
    assert_eq!(result[1].name, "Dow Jones News");
}

#[test]
fn decode_news_providers_proto_empty() {
    let proto_msg = crate::proto::NewsProviders { news_providers: vec![] };
    let result = decode_news_providers_proto(proto_msg).unwrap();
    assert!(result.is_empty());
}

#[test]
fn decode_news_bulletin_rejects_text_framing() {
    assert_rejects_text_framing(IncomingMessages::NewsBulletins, "14\01\01\02\0msg\0NYSE\0", decode_news_bulletin);
}

#[test]
fn decode_historical_news_rejects_text_framing() {
    assert_rejects_text_framing(
        IncomingMessages::HistoricalNews,
        "86\09000\02024-12-23 19:45:00.0\0DJ-N\0a\0h\0",
        decode_historical_news,
    );
}

#[test]
fn decode_tick_news_proto_works() {
    let proto_msg = crate::proto::TickNews {
        req_id: Some(9000),
        timestamp: Some(1_672_531_200_000),
        provider_code: Some("BZ".into()),
        article_id: Some("BZ$123".into()),
        headline: Some("Breaking news headline".into()),
        extra_data: Some("TSLA:123".into()),
    };

    let result = decode_tick_news_proto(proto_msg).unwrap();
    assert_eq!(result.provider_code, "BZ");
    assert_eq!(result.article_id, "BZ$123");
    assert_eq!(result.headline, "Breaking news headline");
    assert_eq!(result.extra_data.as_deref(), Some("TSLA:123"));
    assert_eq!(result.time, Some(datetime!(2023-01-01 00:00:00 UTC)));
}

/// Absent or empty `extra_data` is `None`, as for every historical headline.
#[test]
fn decode_tick_news_proto_absent_or_empty_extra_data_is_none() {
    for (label, extra_data) in [("absent", None), ("empty", Some(String::new()))] {
        let proto_msg = crate::proto::TickNews {
            headline: Some("Breaking news headline".into()),
            extra_data,
            ..Default::default()
        };

        let result = decode_tick_news_proto(proto_msg).unwrap_or_else(|e| panic!("{label}: {e}"));
        assert_eq!(result.extra_data, None, "{label}");
    }
}

/// Absent or out-of-range `timestamp` leaves the article undated instead of
/// failing it (an error would end the subscription) or dating it 1970-01-01.
#[test]
fn decode_tick_news_proto_unusable_timestamp_is_none() {
    for (label, timestamp) in [("absent", None), ("out of range", Some(i64::MAX))] {
        let proto_msg = crate::proto::TickNews {
            timestamp,
            headline: Some("Breaking news headline".into()),
            ..Default::default()
        };

        let result = decode_tick_news_proto(proto_msg).unwrap_or_else(|e| panic!("{label}: {e}"));
        assert_eq!(result.time, None, "{label}");
        assert_eq!(result.headline, "Breaking news headline", "{label}: article still delivered");
    }
}

#[test]
fn decode_tick_news_rejects_text_framing() {
    assert_rejects_text_framing(
        IncomingMessages::TickNews,
        "84\09000\01672531200\0BZ\0BZ$123\0Breaking\0extra\0",
        decode_tick_news,
    );
}
