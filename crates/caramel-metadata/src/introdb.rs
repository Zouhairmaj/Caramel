//! Client for TheIntroDB (<https://theintrodb.org>), a free community database of intro,
//! recap, end-credits and preview timestamps. Reading needs no account and no key.
//!
//! Only the TMDB id (plus season / episode numbers for a TV episode) is sent: no file name,
//! no user, no IP-bound identifier beyond the HTTP request itself.

use std::time::Duration;

use caramel_core::{CaramelError, CaramelResult, MediaSegment, SegmentKind, SegmentSource};
use serde::Deserialize;

/// Public read API.
pub const DEFAULT_INTRODB_BASE_URL: &str = "https://api.theintrodb.org/v4";

/// A real answer is a few hundred bytes; anything past this is refused.
const MAX_BODY_BYTES: u64 = 256 * 1024;

/// What to look up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntroDbQuery {
    Movie {
        tmdb_id: i64,
    },
    Episode {
        series_tmdb_id: i64,
        season: i32,
        episode: i32,
    },
}

#[derive(Debug, Deserialize)]
struct RawSegment {
    start_ms: Option<u64>,
    end_ms: Option<u64>,
}

#[derive(Debug, Default, Deserialize)]
struct RawMedia {
    #[serde(default)]
    recap: Vec<RawSegment>,
    #[serde(default)]
    intro: Vec<RawSegment>,
    #[serde(default)]
    credits: Vec<RawSegment>,
    #[serde(default)]
    preview: Vec<RawSegment>,
}

/// HTTP client for TheIntroDB.
#[derive(Debug, Clone)]
pub struct IntroDbClient {
    http: reqwest::Client,
    base_url: String,
}

impl IntroDbClient {
    /// Builds a client for `base_url` (normally [`DEFAULT_INTRODB_BASE_URL`]).
    ///
    /// # Errors
    /// Returns [`CaramelError::Internal`] if the HTTP client cannot be built.
    pub fn new(base_url: &str) -> CaramelResult<Self> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(3))
            .user_agent("caramel-media-server/0.2")
            .build()
            .map_err(|err| {
                CaramelError::Internal(format!("failed to build TheIntroDB HTTP client: {err}"))
            })?;
        Ok(Self {
            http,
            base_url: base_url.trim_end_matches('/').to_owned(),
        })
    }

    /// Fetches the segments known for `query`. `duration_ms` closes segments that run to the
    /// end of the file (`end_ms: null`).
    ///
    /// Returns `Ok(vec![])` when the title or episode is unknown to the database.
    ///
    /// # Errors
    /// Returns [`CaramelError::Internal`] on network failures or unexpected answers, so the
    /// caller can try again later instead of caching "nothing".
    pub async fn fetch(
        &self,
        query: IntroDbQuery,
        duration_ms: Option<u64>,
    ) -> CaramelResult<Vec<MediaSegment>> {
        let mut params: Vec<(&str, String)> = Vec::with_capacity(3);
        match query {
            IntroDbQuery::Movie { tmdb_id } => params.push(("tmdb_id", tmdb_id.to_string())),
            IntroDbQuery::Episode {
                series_tmdb_id,
                season,
                episode,
            } => {
                params.push(("tmdb_id", series_tmdb_id.to_string()));
                params.push(("season", season.to_string()));
                params.push(("episode", episode.to_string()));
            }
        }
        let response = self
            .http
            .get(format!("{}/media", self.base_url))
            .query(&params)
            .send()
            .await
            .map_err(|err| CaramelError::Internal(format!("TheIntroDB request failed: {err}")))?;
        let status = response.status();
        if status == reqwest::StatusCode::NOT_FOUND {
            return Ok(Vec::new());
        }
        if !status.is_success() {
            return Err(CaramelError::Internal(format!(
                "TheIntroDB answered HTTP {status}"
            )));
        }
        if response
            .content_length()
            .is_some_and(|len| len > MAX_BODY_BYTES)
        {
            return Err(CaramelError::Internal(
                "TheIntroDB answer is too large".into(),
            ));
        }
        let mut body = Vec::new();
        let mut response = response;
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|err| CaramelError::Internal(format!("TheIntroDB read failed: {err}")))?
        {
            if body.len() + chunk.len() > MAX_BODY_BYTES as usize {
                return Err(CaramelError::Internal(
                    "TheIntroDB answer is too large".into(),
                ));
            }
            body.extend_from_slice(&chunk);
        }
        let raw: RawMedia = serde_json::from_slice(&body).map_err(|err| {
            CaramelError::Internal(format!("TheIntroDB answer is not valid JSON: {err}"))
        })?;
        Ok(convert(raw, duration_ms))
    }
}

fn convert(raw: RawMedia, duration_ms: Option<u64>) -> Vec<MediaSegment> {
    let mut out = Vec::new();
    for (kind, list) in [
        (SegmentKind::Recap, raw.recap),
        (SegmentKind::Intro, raw.intro),
        (SegmentKind::Credits, raw.credits),
        (SegmentKind::Preview, raw.preview),
    ] {
        // The database may hold several versions; the first one is the consensus.
        let Some(first) = list.into_iter().next() else {
            continue;
        };
        let start_ms = first.start_ms.unwrap_or(0);
        let Some(end_ms) = first.end_ms.or(duration_ms) else {
            continue;
        };
        let end_ms = duration_ms.map_or(end_ms, |d| end_ms.min(d));
        if end_ms <= start_ms {
            continue;
        }
        out.push(MediaSegment {
            kind,
            start_ms,
            end_ms,
            source: SegmentSource::TheIntroDb,
        });
    }
    out.sort_by_key(|s| s.start_ms);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::extract::Query;
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    use axum::routing::get;
    use std::collections::HashMap;

    // Answers copied from the live API on 7 Dec 2026 (Breaking Bad S01E01, Inception).
    const EPISODE_JSON: &str = r#"{"tvdb_id":81189,"type":"tv","season":1,"episode":1,"intro":[{"start_ms":228626,"end_ms":246506}],"credits":[{"start_ms":3432904,"end_ms":null}]}"#;
    const MOVIE_JSON: &str = r#"{"tvdb_id":113,"type":"movie","intro":[{"start_ms":null,"end_ms":38000}],"credits":[{"start_ms":8455447,"end_ms":null}]}"#;

    async fn fake(Query(q): Query<HashMap<String, String>>) -> impl IntoResponse {
        match (
            q.get("tmdb_id").map(String::as_str),
            q.get("season").map(String::as_str),
        ) {
            (Some("1396"), Some("1")) => (StatusCode::OK, EPISODE_JSON).into_response(),
            (Some("27205"), None) => (StatusCode::OK, MOVIE_JSON).into_response(),
            (Some("1396"), Some(_)) => (
                StatusCode::NOT_FOUND,
                r#"{"error":"media not found for provided season/episode","code":"episode_not_found"}"#,
            )
                .into_response(),
            _ => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        }
    }

    async fn serve() -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, Router::new().route("/v4/media", get(fake)))
                .await
                .unwrap();
        });
        format!("http://{addr}/v4")
    }

    #[tokio::test]
    async fn reads_episode_movie_and_unknown_answers() {
        let client = IntroDbClient::new(&serve().await).unwrap();

        let ep = client
            .fetch(
                IntroDbQuery::Episode {
                    series_tmdb_id: 1396,
                    season: 1,
                    episode: 1,
                },
                Some(3_480_000),
            )
            .await
            .unwrap();
        assert_eq!(ep.len(), 2);
        assert_eq!(
            (ep[0].kind, ep[0].start_ms, ep[0].end_ms),
            (SegmentKind::Intro, 228_626, 246_506)
        );
        assert_eq!(
            (ep[1].kind, ep[1].end_ms),
            (SegmentKind::Credits, 3_480_000)
        );
        assert!(ep.iter().all(|s| s.source == SegmentSource::TheIntroDb));

        let movie = client
            .fetch(IntroDbQuery::Movie { tmdb_id: 27205 }, Some(8_880_000))
            .await
            .unwrap();
        assert_eq!((movie[0].start_ms, movie[0].end_ms), (0, 38_000));

        let unknown = client
            .fetch(
                IntroDbQuery::Episode {
                    series_tmdb_id: 1396,
                    season: 9,
                    episode: 1,
                },
                None,
            )
            .await
            .unwrap();
        assert!(unknown.is_empty());

        assert!(
            client
                .fetch(IntroDbQuery::Movie { tmdb_id: 1 }, None)
                .await
                .is_err()
        );
    }

    #[test]
    fn open_ended_segment_without_duration_is_dropped() {
        let raw: RawMedia = serde_json::from_str(EPISODE_JSON).unwrap();
        let segs = convert(raw, None);
        assert_eq!(segs.len(), 1);
        assert_eq!(segs[0].kind, SegmentKind::Intro);
    }
}
