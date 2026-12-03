//! News data retrieval and management functionality.
//!
//! This module provides access to news articles, bulletins, and news providers
//! through the Interactive Brokers API. It supports real-time news feeds,
//! historical news queries, and news article retrieval.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

// Common implementation modules
mod builder;
mod common;

pub use builder::HistoricalNewsBuilder;

// Feature-specific implementations
#[cfg(feature = "sync")]
mod sync;

#[cfg(feature = "async")]
mod r#async;

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;

// Public types - always available regardless of feature flags

/// News provider information including code and name.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct NewsProvider {
    /// The provider code identifier.
    pub code: String,
    /// The provider's display name.
    pub name: String,
}

/// IB News Bulletin
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct NewsBulletin {
    /// The unique identifier of the news bulletin.
    pub message_id: i32,
    /// The bulletin's type.
    pub message_type: BulletinType,
    /// The text of the news bulletin.
    pub message: String,
    /// The exchange from which this news bulletin originated.
    pub exchange: String,
}

/// Which bulletins [`news_bulletins`](crate::Client::news_bulletins) delivers.
///
/// Sent as TWS's `allMessages` flag: `Yes` is `true`.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AllMessages {
    /// All the existing bulletins for the current day.
    Yes,
    /// Only new bulletins.
    No,
}

/// The type of a [`NewsBulletin`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BulletinType {
    /// Regular news bulletin. Wire code `1`.
    Regular,
    /// Exchange no longer available for trading. Wire code `2`.
    ExchangeUnavailable,
    /// Exchange available for trading. Wire code `3`.
    ExchangeAvailable,
    /// Bulletin type code not modeled by this version of the API. `Unknown(0)` when TWS omits the field.
    Unknown(i32),
}

impl_wire_code!(BulletinType {
    Regular = 1,
    ExchangeUnavailable = 2,
    ExchangeAvailable = 3,
});

/// A news headline, from [`contract_news`](crate::Client::contract_news),
/// [`broad_tape_news`](crate::Client::broad_tape_news) or
/// [`historical_news`](crate::Client::historical_news). The article body comes from
/// [`news_article`](crate::Client::news_article) as a [`NewsArticleBody`].
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct NewsHeadline {
    /// The article's published time, in UTC. `None` when TWS sends no time, or one this
    /// client can't parse (logged as a warning).
    pub time: Option<OffsetDateTime>,
    /// The provider code for the news article.
    pub provider_code: String,
    /// Identifier used to track the particular article.
    pub article_id: String,
    /// Headline of the provided news article.
    pub headline: String,
    /// Any additional data TWS sends about the article, on `contract_news` and
    /// `broad_tape_news` headlines. `None` for every `historical_news` headline, whose message
    /// has no such field, and when TWS sends it absent or empty; serde loads a stored `""` as
    /// `None` too.
    #[serde(default, deserialize_with = "crate::messages::deserialize_non_empty")]
    pub extra_data: Option<String>,
}

/// One page of historical news headlines, returned by
/// [`HistoricalNewsBuilder::page`].
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, Default)]
pub struct HistoricalNewsPage {
    /// The headlines, at most [`limit`](HistoricalNewsBuilder::limit) of them.
    pub headlines: Vec<NewsHeadline>,
    /// TWS's flag that more headlines are available than it returned. `false` when TWS
    /// omits the field.
    pub has_more: bool,
}

/// One frame of a `reqHistoricalNews` reply, read by
/// [`HistoricalNewsBuilder::page`]: headlines, then `End`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum HistoricalNewsFrame {
    /// One headline.
    Headline(NewsHeadline),
    /// `historicalNewsEnd`: the page is complete.
    End {
        /// TWS's flag that more headlines are available than it returned.
        has_more: bool,
    },
}

/// The type of a news article's body: text, binary, or a code this version doesn't model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ArticleType {
    /// Plain text or HTML. Wire code `0`. Also the value when TWS omits the field.
    #[default]
    Text,
    /// Binary data, such as a PDF, Base64-encoded in `article_text`. Wire code `1`.
    Binary,
    /// Article type code not modeled by this version of the API. `article_text` is passed
    /// through as TWS sent it.
    Unknown(i32),
}

impl_wire_code!(ArticleType {
    Text = 0,
    Binary = 1,
});

/// News article body containing the full article content.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, Default)]
pub struct NewsArticleBody {
    /// The type of the body: text, binary, or [`ArticleType::Unknown`].
    pub article_type: ArticleType,
    /// The body of article (if [ArticleType::Binary], the binary data is encoded using the Base64 scheme)
    pub article_text: String,
}
