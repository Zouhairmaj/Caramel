//! Optional TMDB API v3 HTTP client (100% rustls, zero OpenSSL).
//!
//! Supports configurable base URLs for deterministic offline/mocked testing,
//! respectful rate limiting, saga/collection extraction, and Director/Creator-first
//! credit ordering.

use std::sync::Arc;
use std::time::Duration;

use caramel_core::{CaramelError, CaramelResult, CreditRole};
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use tokio::time::{Instant, sleep};

use crate::nfo::{MetadataCredit, normalize_credits};

/// Official TMDB API v3 base URL.
pub const DEFAULT_TMDB_BASE_URL: &str = "https://api.themoviedb.org/3";

/// Official TMDB CDN base URL for posters and backdrops.
pub const DEFAULT_TMDB_IMAGE_BASE_URL: &str = "https://image.tmdb.org/t/p";

/// Default respectful spacing between consecutive TMDB HTTP requests.
pub const DEFAULT_MIN_REQUEST_INTERVAL: Duration = Duration::from_millis(50);

/// Default TMDB poster size requested before local WebP conversion.
pub const TMDB_POSTER_SIZE: &str = "w780";

/// Default TMDB backdrop size requested before local WebP conversion.
pub const TMDB_BACKDROP_SIZE: &str = "w1280";

/// Default TMDB title logo size requested before local transparent WebP conversion.
pub const TMDB_LOGO_SIZE: &str = "w500";

/// TMDB episode still size requested before local WebP conversion.
///
/// TMDB only serves stills at `w92`, `w185`, `w300` or `original`; `w300` is too soft for a
/// 320 px card on a Retina screen, so the original is fetched once and downscaled locally.
pub const TMDB_STILL_SIZE: &str = "original";

/// Configuration for [`TmdbClient`].
#[derive(Debug, Clone)]
pub struct TmdbConfig {
    pub api_key: String,
    pub base_url: String,
    pub image_base_url: String,
    pub language: String,
    pub min_request_interval: Duration,
    pub timeout: Duration,
    /// When this file exists, the client sends nothing more: the server's "TMDB off" flag,
    /// read before every request so a scan or backfill already running stops calling TMDB
    /// the moment the switch is turned off.
    pub off_switch: Option<std::path::PathBuf>,
}

impl TmdbConfig {
    /// Build a TMDB configuration with the official API v3 endpoints.
    #[must_use]
    pub fn new(api_key: impl Into<String>) -> Self {
        Self {
            api_key: api_key.into(),
            base_url: DEFAULT_TMDB_BASE_URL.to_owned(),
            image_base_url: DEFAULT_TMDB_IMAGE_BASE_URL.to_owned(),
            language: "en-US".to_owned(),
            min_request_interval: DEFAULT_MIN_REQUEST_INTERVAL,
            timeout: Duration::from_secs(15),
            off_switch: None,
        }
    }

    /// Stop sending requests as soon as `flag` exists (see [`Self::off_switch`]).
    #[must_use]
    pub fn with_off_switch(mut self, flag: impl Into<std::path::PathBuf>) -> Self {
        self.off_switch = Some(flag.into());
        self
    }

    /// Override the API base URL (e.g. for local mock servers in tests).
    #[must_use]
    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into().trim_end_matches('/').to_owned();
        self
    }

    /// Override the image CDN base URL (e.g. for local mock servers in tests).
    #[must_use]
    pub fn with_image_base_url(mut self, image_base_url: impl Into<String>) -> Self {
        self.image_base_url = image_base_url.into().trim_end_matches('/').to_owned();
        self
    }

    /// Override the TMDB response language (e.g. `"fr-FR"`).
    #[must_use]
    pub fn with_language(mut self, language: impl Into<String>) -> Self {
        self.language = language.into();
        self
    }

    /// Override the minimum spacing between requests.
    #[must_use]
    pub const fn with_min_request_interval(mut self, interval: Duration) -> Self {
        self.min_request_interval = interval;
        self
    }
}

/// Saga / collection metadata returned by TMDB (`belongs_to_collection`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TmdbCollectionInfo {
    pub id: i64,
    pub name: String,
    pub poster_path: Option<String>,
    pub backdrop_path: Option<String>,
}

/// Summary result returned from `/search/movie`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TmdbSearchMovie {
    pub id: i64,
    pub title: String,
    pub original_title: Option<String>,
    pub release_date: Option<String>,
    pub poster_path: Option<String>,
    pub backdrop_path: Option<String>,
}

/// Summary result returned from `/search/tv`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TmdbSearchTv {
    pub id: i64,
    pub name: String,
    pub original_name: Option<String>,
    pub first_air_date: Option<String>,
    pub poster_path: Option<String>,
    pub backdrop_path: Option<String>,
}

/// Normalized movie details fetched from TMDB (`/movie/{id}?append_to_response=credits,external_ids,images,keywords,alternative_titles`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TmdbMovieDetails {
    pub tmdb_id: i64,
    pub imdb_id: Option<String>,
    pub title: String,
    pub original_title: Option<String>,
    /// Original language (ISO 639-1, `en`, `ko`), TMDB's `original_language`.
    #[serde(default)]
    pub original_language: Option<String>,
    pub year: Option<i32>,
    /// Full release / first-air date, ISO `YYYY-MM-DD`.
    pub release_date: Option<String>,
    pub overview: Option<String>,
    pub tagline: Option<String>,
    pub runtime_seconds: Option<i64>,
    pub rating: Option<f64>,
    /// How many TMDB members voted for `rating` (`vote_count`); `None` when unknown.
    #[serde(default)]
    pub rating_votes: Option<i64>,
    pub poster_path: Option<String>,
    pub backdrop_path: Option<String>,
    pub logo_path: Option<String>,
    /// Title logos worth trying, best first (same language rank as `logo_path`, at most
    /// [`MAX_LOGO_CANDIDATES`]); the resolver keeps the first one readable on a dark hero.
    #[serde(default)]
    pub logo_candidates: Vec<String>,
    pub collection: Option<TmdbCollectionInfo>,
    /// Genres under the names shared by movies and series (see [`crate::genres`]).
    pub genres: Vec<String>,
    pub credits: Vec<MetadataCredit>,
    /// Other titles in other countries and languages, for search (CAR-349).
    #[serde(default)]
    pub alt_titles: Vec<String>,
}

/// Normalized TV series details fetched from TMDB (`/tv/{id}?append_to_response=credits,external_ids,images,keywords,alternative_titles`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TmdbTvDetails {
    pub tmdb_id: i64,
    pub imdb_id: Option<String>,
    pub title: String,
    pub original_title: Option<String>,
    /// Original language (ISO 639-1, `en`, `ko`), TMDB's `original_language`.
    #[serde(default)]
    pub original_language: Option<String>,
    pub year: Option<i32>,
    /// Full release / first-air date, ISO `YYYY-MM-DD`.
    pub release_date: Option<String>,
    pub overview: Option<String>,
    pub tagline: Option<String>,
    pub runtime_seconds: Option<i64>,
    pub rating: Option<f64>,
    /// How many TMDB members voted for `rating` (`vote_count`); `None` when unknown.
    #[serde(default)]
    pub rating_votes: Option<i64>,
    pub poster_path: Option<String>,
    pub backdrop_path: Option<String>,
    pub logo_path: Option<String>,
    /// Title logos worth trying, best first (same language rank as `logo_path`, at most
    /// [`MAX_LOGO_CANDIDATES`]); the resolver keeps the first one readable on a dark hero.
    #[serde(default)]
    pub logo_candidates: Vec<String>,
    /// Genres under the names shared by movies and series (see [`crate::genres`]).
    pub genres: Vec<String>,
    pub credits: Vec<MetadataCredit>,
    /// Other titles in other countries and languages, for search (CAR-349).
    #[serde(default)]
    pub alt_titles: Vec<String>,
}

/// One episode of a TMDB season (`/tv/{id}/season/{n}`), reduced to what Caramel shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TmdbEpisode {
    pub episode_number: i32,
    pub name: Option<String>,
    /// Official episode image (`still_path`), when TMDB has one.
    pub still_path: Option<String>,
}

/// The texts of a movie or a show in one language: what changes when the language of the
/// metadata changes (`TmdbClient::get_texts`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TmdbTexts {
    pub title: String,
    pub overview: Option<String>,
    pub tagline: Option<String>,
    /// Original language (ISO 639-1), see [`TmdbMovieDetails::original_language`].
    pub original_language: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawTexts {
    title: Option<String>,
    name: Option<String>,
    overview: Option<String>,
    tagline: Option<String>,
    original_language: Option<String>,
}

/// TMDB's `original_language`, lower case; `None` when empty or `xx` ("no language").
fn original_language(raw: Option<String>) -> Option<String> {
    raw.map(|l| l.trim().to_ascii_lowercase())
        .filter(|l| !l.is_empty() && l != "xx")
}

/// Async TMDB API v3 client using `reqwest` with `rustls` (zero OpenSSL).
#[derive(Debug, Clone)]
pub struct TmdbClient {
    http: reqwest::Client,
    config: TmdbConfig,
    last_request: Arc<Mutex<Option<Instant>>>,
}

impl TmdbClient {
    /// Construct a new [`TmdbClient`] from [`TmdbConfig`].
    pub fn new(config: TmdbConfig) -> CaramelResult<Self> {
        if config.api_key.trim().is_empty() {
            return Err(CaramelError::Config(
                "TMDB API key cannot be empty".to_owned(),
            ));
        }

        let http = reqwest::Client::builder()
            .timeout(config.timeout)
            .user_agent("caramel-media-server/0.1")
            .build()
            .map_err(|err| {
                CaramelError::Internal(format!("failed to build TMDB HTTP client: {err}"))
            })?;

        Ok(Self {
            http,
            config,
            last_request: Arc::new(Mutex::new(None)),
        })
    }

    /// Construct a [`TmdbClient`] from environment variables (`TMDB_API_KEY` or `CARAMEL_TMDB_API_KEY`),
    /// returning `Ok(None)` when no key is configured so Caramel works cleanly offline.
    pub fn from_env() -> CaramelResult<Option<Self>> {
        let key = std::env::var("TMDB_API_KEY")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .or_else(|| {
                std::env::var("CARAMEL_TMDB_API_KEY")
                    .ok()
                    .filter(|v| !v.trim().is_empty())
            });

        match key {
            Some(api_key) => Ok(Some(Self::new(TmdbConfig::new(api_key))?)),
            None => Ok(None),
        }
    }

    /// Language of the answers (`en-US`, `fr-FR`…).
    #[must_use]
    pub fn language(&self) -> &str {
        &self.config.language
    }

    /// `true` when answers are asked in English: no English fallback is needed.
    fn speaks_english(&self) -> bool {
        language_prefix(&self.config.language).eq_ignore_ascii_case("en")
    }

    /// Title, overview and tagline of a movie (`tv = false`) or a show (`tv = true`) in
    /// `language`: one light request, without credits or images.
    async fn texts_in(&self, tmdb_id: i64, tv: bool, language: &str) -> CaramelResult<TmdbTexts> {
        let kind = if tv { "tv" } else { "movie" };
        let url = format!("{}/{kind}/{tmdb_id}", self.config.base_url);
        let params = vec![
            ("api_key", self.config.api_key.clone()),
            ("language", language.to_owned()),
        ];
        let raw: RawTexts = self.get_json(&url, &params).await?;
        Ok(TmdbTexts {
            title: raw.title.or(raw.name).unwrap_or_default(),
            overview: raw.overview.filter(|s| !s.trim().is_empty()),
            tagline: raw.tagline.filter(|s| !s.trim().is_empty()),
            original_language: original_language(raw.original_language),
        })
    }

    /// Original language of a movie or series (`CAR-313`), for titles enriched before it was
    /// stored: one request, nothing else read.
    pub async fn get_original_language(
        &self,
        tmdb_id: i64,
        tv: bool,
    ) -> CaramelResult<Option<String>> {
        Ok(self
            .texts_in(tmdb_id, tv, &self.config.language)
            .await?
            .original_language)
    }

    /// Title, overview and tagline in the configured language. TMDB leaves the overview
    /// empty when nobody translated it: it is then taken in English (one more request), so
    /// a title never loses its summary by changing language.
    pub async fn get_texts(&self, tmdb_id: i64, tv: bool) -> CaramelResult<TmdbTexts> {
        let mut texts = self.texts_in(tmdb_id, tv, &self.config.language).await?;
        if texts.overview.is_none() && !self.speaks_english() {
            let english = self.texts_in(tmdb_id, tv, ENGLISH_FALLBACK).await?;
            texts.overview = english.overview;
            texts.tagline = texts.tagline.or(english.tagline);
        }
        Ok(texts)
    }

    /// English overview and tagline when `overview` is missing in another language.
    async fn english_fallback(
        &self,
        tmdb_id: i64,
        tv: bool,
        overview: &mut Option<String>,
        tagline: &mut Option<String>,
    ) {
        if overview.is_some() || self.speaks_english() {
            return;
        }
        // Best effort: details already fetched are worth more than the missing summary.
        if let Ok(english) = self.texts_in(tmdb_id, tv, ENGLISH_FALLBACK).await {
            *overview = english.overview;
            if tagline.is_none() {
                *tagline = english.tagline;
            }
        }
    }

    /// Other titles of a movie (`tv = false`) or a show (`tv = true`) in other countries
    /// and languages (`/movie/{id}/alternative_titles` or `/tv/{id}/alternative_titles`): one
    /// light request, for search.
    pub async fn get_alt_titles(&self, tmdb_id: i64, tv: bool) -> CaramelResult<Vec<String>> {
        let kind = if tv { "tv" } else { "movie" };
        let url = format!(
            "{}/{kind}/{tmdb_id}/alternative_titles",
            self.config.base_url
        );
        let params = vec![("api_key", self.config.api_key.clone())];
        let raw: RawAltTitles = self.get_json(&url, &params).await?;
        Ok(raw.into_titles())
    }

    /// The trailer of a movie (`tv = false`) or a show (`tv = true`) to play in the web app:
    /// a YouTube trailer or teaser in the configured language, else in English (CAR-312).
    /// `Ok(None)` when TMDB lists none.
    pub async fn get_trailer(
        &self,
        tmdb_id: i64,
        tv: bool,
    ) -> CaramelResult<Option<crate::trailer::TmdbTrailer>> {
        let kind = if tv { "tv" } else { "movie" };
        let url = format!("{}/{kind}/{tmdb_id}/videos", self.config.base_url);
        let params = vec![
            ("api_key", self.config.api_key.clone()),
            ("language", self.config.language.clone()),
            // Same rule as images: the configured language, English, and untagged videos.
            (
                "include_video_language",
                include_image_language(&self.config.language),
            ),
        ];
        let raw: crate::trailer::RawVideos = self.get_json(&url, &params).await?;
        Ok(crate::trailer::pick_trailer(
            raw.results,
            &self.config.language,
        ))
    }

    /// Search TMDB for the best-matching movie by title and optional release year.
    pub async fn search_movie(
        &self,
        title: &str,
        year: Option<i32>,
    ) -> CaramelResult<Option<TmdbSearchMovie>> {
        let url = format!("{}/search/movie", self.config.base_url);
        let mut params = vec![
            ("api_key", self.config.api_key.clone()),
            ("language", self.config.language.clone()),
            ("query", title.to_owned()),
        ];
        if let Some(y) = year {
            params.push(("year", y.to_string()));
        }

        let response: TmdbSearchResponse<TmdbSearchMovie> = self.get_json(&url, &params).await?;
        Ok(response.results.into_iter().next())
    }

    /// Fetch full movie details including credits, external IDs, images (logos), and collection/saga info.
    pub async fn get_movie(&self, tmdb_id: i64) -> CaramelResult<TmdbMovieDetails> {
        let url = format!("{}/movie/{tmdb_id}", self.config.base_url);
        let params = vec![
            ("api_key", self.config.api_key.clone()),
            ("language", self.config.language.clone()),
            (
                "append_to_response",
                "credits,external_ids,images,keywords,alternative_titles".to_owned(),
            ),
            (
                "include_image_language",
                include_image_language(&self.config.language),
            ),
        ];

        let raw: RawTmdbMovie = self.get_json(&url, &params).await?;

        let mut credits = Vec::new();
        if let Some(raw_credits) = raw.credits {
            for (idx, crew) in raw_credits.crew.into_iter().enumerate() {
                if crew.job.eq_ignore_ascii_case("Director") {
                    credits.push(MetadataCredit {
                        person_name: crew.name,
                        role: CreditRole::Director,
                        character_name: None,
                        profile_path: crew.profile_path,
                        display_order: i32::try_from(idx).unwrap_or(i32::MAX),
                    });
                }
            }
            for (idx, cast) in raw_credits.cast.into_iter().enumerate() {
                credits.push(MetadataCredit {
                    person_name: cast.name,
                    role: CreditRole::Actor,
                    character_name: cast.character.filter(|c| !c.trim().is_empty()),
                    profile_path: cast.profile_path,
                    display_order: cast
                        .order
                        .unwrap_or_else(|| i32::try_from(idx).unwrap_or(i32::MAX)),
                });
            }
        }

        let imdb_id = raw.imdb_id.filter(|s| !s.trim().is_empty()).or_else(|| {
            raw.external_ids
                .and_then(|ext| ext.imdb_id)
                .filter(|s| !s.trim().is_empty())
        });

        let logo_candidates = rank_logos(raw.images.as_ref(), &self.config.language);
        let mut overview = raw.overview.filter(|s| !s.trim().is_empty());
        let mut tagline = raw.tagline.filter(|s| !s.trim().is_empty());
        self.english_fallback(raw.id, false, &mut overview, &mut tagline)
            .await;
        Ok(TmdbMovieDetails {
            tmdb_id: raw.id,
            imdb_id,
            title: raw.title,
            original_title: raw.original_title.filter(|s| !s.trim().is_empty()),
            original_language: original_language(raw.original_language),
            year: raw.release_date.as_deref().and_then(parse_iso_year),
            release_date: raw.release_date.as_deref().and_then(crate::parse_iso_date),
            overview,
            tagline,
            runtime_seconds: raw.runtime.filter(|&m| m > 0).map(|m| m * 60),
            rating: raw.vote_average.filter(|&r| r > 0.0),
            rating_votes: raw.vote_count.filter(|&n| n > 0),
            poster_path: raw.poster_path.filter(|s| !s.trim().is_empty()),
            backdrop_path: raw.backdrop_path.filter(|s| !s.trim().is_empty()),
            logo_path: logo_candidates.first().cloned(),
            logo_candidates,
            collection: raw.belongs_to_collection,
            genres: genres_from_raw(raw.genres, raw.keywords.map(|k| k.keywords)),
            credits: normalize_credits(credits),
            alt_titles: raw
                .alternative_titles
                .map(RawAltTitles::into_titles)
                .unwrap_or_default(),
        })
    }

    /// Search TMDB for the best-matching TV series by title and optional first-air year.
    pub async fn search_tv(
        &self,
        title: &str,
        year: Option<i32>,
    ) -> CaramelResult<Option<TmdbSearchTv>> {
        let url = format!("{}/search/tv", self.config.base_url);
        let mut params = vec![
            ("api_key", self.config.api_key.clone()),
            ("language", self.config.language.clone()),
            ("query", title.to_owned()),
        ];
        if let Some(y) = year {
            params.push(("first_air_date_year", y.to_string()));
        }

        let response: TmdbSearchResponse<TmdbSearchTv> = self.get_json(&url, &params).await?;
        Ok(response.results.into_iter().next())
    }

    /// Fetch full TV series details including `created_by` (mapped to [`CreditRole::Creator`] first!),
    /// images (logos), and cast/crew credits.
    pub async fn get_tv(&self, tmdb_id: i64) -> CaramelResult<TmdbTvDetails> {
        let url = format!("{}/tv/{tmdb_id}", self.config.base_url);
        let params = vec![
            ("api_key", self.config.api_key.clone()),
            ("language", self.config.language.clone()),
            (
                "append_to_response",
                "credits,external_ids,images,keywords,alternative_titles".to_owned(),
            ),
            (
                "include_image_language",
                include_image_language(&self.config.language),
            ),
        ];

        let raw: RawTmdbTv = self.get_json(&url, &params).await?;

        let mut credits = Vec::new();
        for (idx, creator) in raw.created_by.into_iter().enumerate() {
            credits.push(MetadataCredit {
                person_name: creator.name,
                role: CreditRole::Creator,
                character_name: None,
                profile_path: creator.profile_path,
                display_order: i32::try_from(idx).unwrap_or(i32::MAX),
            });
        }

        if let Some(raw_credits) = raw.credits {
            for (idx, crew) in raw_credits.crew.into_iter().enumerate() {
                if crew.job.eq_ignore_ascii_case("Director") {
                    credits.push(MetadataCredit {
                        person_name: crew.name,
                        role: CreditRole::Director,
                        character_name: None,
                        profile_path: crew.profile_path,
                        display_order: i32::try_from(idx).unwrap_or(i32::MAX),
                    });
                }
            }
            for (idx, cast) in raw_credits.cast.into_iter().enumerate() {
                credits.push(MetadataCredit {
                    person_name: cast.name,
                    role: CreditRole::Actor,
                    character_name: cast.character.filter(|c| !c.trim().is_empty()),
                    profile_path: cast.profile_path,
                    display_order: cast
                        .order
                        .unwrap_or_else(|| i32::try_from(idx).unwrap_or(i32::MAX)),
                });
            }
        }

        let runtime_seconds = raw
            .episode_run_time
            .into_iter()
            .find(|&m| m > 0)
            .map(|m| m * 60);

        let imdb_id = raw
            .external_ids
            .and_then(|ext| ext.imdb_id)
            .filter(|s| !s.trim().is_empty());

        let logo_candidates = rank_logos(raw.images.as_ref(), &self.config.language);
        let mut overview = raw.overview.filter(|s| !s.trim().is_empty());
        let mut tagline = raw.tagline.filter(|s| !s.trim().is_empty());
        self.english_fallback(raw.id, true, &mut overview, &mut tagline)
            .await;
        Ok(TmdbTvDetails {
            tmdb_id: raw.id,
            imdb_id,
            title: raw.name,
            original_title: raw.original_name.filter(|s| !s.trim().is_empty()),
            original_language: original_language(raw.original_language),
            year: raw.first_air_date.as_deref().and_then(parse_iso_year),
            release_date: raw
                .first_air_date
                .as_deref()
                .and_then(crate::parse_iso_date),
            overview,
            tagline,
            runtime_seconds,
            rating: raw.vote_average.filter(|&r| r > 0.0),
            rating_votes: raw.vote_count.filter(|&n| n > 0),
            poster_path: raw.poster_path.filter(|s| !s.trim().is_empty()),
            backdrop_path: raw.backdrop_path.filter(|s| !s.trim().is_empty()),
            logo_path: logo_candidates.first().cloned(),
            logo_candidates,
            genres: genres_from_raw(raw.genres, raw.keywords.map(|k| k.results)),
            credits: normalize_credits(credits),
            alt_titles: raw
                .alternative_titles
                .map(RawAltTitles::into_titles)
                .unwrap_or_default(),
        })
    }

    /// Fetch the episodes of one season (`/tv/{tv_id}/season/{season_number}`), mainly for
    /// their official image (`still_path`).
    pub async fn get_tv_season(
        &self,
        tv_id: i64,
        season_number: i32,
    ) -> CaramelResult<Vec<TmdbEpisode>> {
        let url = format!("{}/tv/{tv_id}/season/{season_number}", self.config.base_url);
        let params = vec![
            ("api_key", self.config.api_key.clone()),
            ("language", self.config.language.clone()),
        ];

        let raw: RawTmdbSeason = self.get_json(&url, &params).await?;
        Ok(raw
            .episodes
            .into_iter()
            .map(|ep| TmdbEpisode {
                episode_number: ep.episode_number,
                name: ep.name.filter(|s| !s.trim().is_empty()),
                still_path: ep.still_path.filter(|s| !s.trim().is_empty()),
            })
            .collect())
    }

    /// Download an artwork image from TMDB CDN (e.g. `image_path = "/abc.jpg"`, `size = "w780"`).
    pub async fn download_image(&self, image_path: &str, size: &str) -> CaramelResult<Vec<u8>> {
        self.pace_request().await;
        self.ensure_on()?;

        let normalized_path = if image_path.starts_with('/') {
            image_path.to_owned()
        } else {
            format!("/{image_path}")
        };
        let url = format!("{}/{size}{normalized_path}", self.config.image_base_url);

        let resp = self.http.get(&url).send().await.map_err(|err| {
            CaramelError::Internal(format!("TMDB image download failed: {}", err.without_url()))
        })?;

        let status = resp.status();
        if status == StatusCode::NOT_FOUND {
            return Err(CaramelError::NotFound(format!(
                "TMDB artwork not found at {normalized_path}"
            )));
        }
        if !status.is_success() {
            return Err(CaramelError::Internal(format!(
                "TMDB image download returned HTTP {status}"
            )));
        }

        let bytes = resp.bytes().await.map_err(|err| {
            CaramelError::Internal(format!(
                "failed to read TMDB image bytes: {}",
                err.without_url()
            ))
        })?;
        Ok(bytes.to_vec())
    }

    /// Most popular movies released in `year` (`/discover/movie`, adult titles excluded), one
    /// page of up to 20 results, in TMDB popularity order.
    pub async fn discover_popular_movies(
        &self,
        year: i32,
        page: u32,
    ) -> CaramelResult<Vec<TmdbSearchMovie>> {
        let url = format!("{}/discover/movie", self.config.base_url);
        let params = vec![
            ("api_key", self.config.api_key.clone()),
            ("language", self.config.language.clone()),
            ("primary_release_year", year.to_string()),
            ("sort_by", "popularity.desc".to_owned()),
            ("include_adult", "false".to_owned()),
            ("include_video", "false".to_owned()),
            ("page", page.max(1).to_string()),
        ];
        let response: TmdbSearchResponse<TmdbSearchMovie> = self.get_json(&url, &params).await?;
        Ok(response.results)
    }

    /// Best-rated poster of a movie (`tv = false`) or show (`tv = true`) whose language is
    /// `language` (e.g. `en`): an official poster with the title written on it. `None` when the
    /// title has no poster in that language.
    pub async fn best_poster_in_language(
        &self,
        tmdb_id: i64,
        tv: bool,
        language: &str,
    ) -> CaramelResult<Option<String>> {
        let kind = if tv { "tv" } else { "movie" };
        let url = format!("{}/{kind}/{tmdb_id}/images", self.config.base_url);
        let params = vec![
            ("api_key", self.config.api_key.clone()),
            ("include_image_language", language.to_owned()),
        ];
        let images: RawPosterImages = self.get_json(&url, &params).await?;
        Ok(pick_best_poster(&images.posters, language))
    }

    /// Refuses to send once the off switch exists.
    fn ensure_on(&self) -> CaramelResult<()> {
        if self
            .config
            .off_switch
            .as_deref()
            .is_some_and(std::path::Path::exists)
        {
            return Err(CaramelError::Validation("TMDB is turned off".into()));
        }
        Ok(())
    }

    async fn get_json<T: serde::de::DeserializeOwned>(
        &self,
        url: &str,
        params: &[(&str, String)],
    ) -> CaramelResult<T> {
        let mut attempt = 0u8;
        loop {
            self.pace_request().await;
            // After the wait, not before: the switch may have been turned off meanwhile.
            self.ensure_on()?;

            let resp = self
                .http
                .get(url)
                .query(params)
                .send()
                .await
                .map_err(|err| {
                    CaramelError::Internal(format!("TMDB request failed: {}", err.without_url()))
                })?;

            let status = resp.status();
            if status == StatusCode::TOO_MANY_REQUESTS && attempt < 2 {
                let retry_after_secs = resp
                    .headers()
                    .get(reqwest::header::RETRY_AFTER)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(1)
                    .min(5);
                attempt += 1;
                sleep(Duration::from_secs(retry_after_secs)).await;
                continue;
            }

            if status == StatusCode::NOT_FOUND {
                return Err(CaramelError::NotFound(format!(
                    "TMDB resource not found: {url}"
                )));
            }
            if status == StatusCode::UNAUTHORIZED {
                return Err(CaramelError::Auth(
                    "TMDB API rejected the configured API key (401 Unauthorized)".to_owned(),
                ));
            }
            if !status.is_success() {
                return Err(CaramelError::Internal(format!(
                    "TMDB API returned HTTP {status} for {url}"
                )));
            }

            return resp.json::<T>().await.map_err(|err| {
                CaramelError::Internal(format!(
                    "failed to decode TMDB JSON response: {}",
                    err.without_url()
                ))
            });
        }
    }

    async fn pace_request(&self) {
        if self.config.min_request_interval.is_zero() {
            return;
        }
        let mut guard = self.last_request.lock().await;
        if let Some(prev) = *guard {
            let wait = self
                .config
                .min_request_interval
                .saturating_sub(prev.elapsed());
            if !wait.is_zero() {
                sleep(wait).await;
            }
        }
        *guard = Some(Instant::now());
    }
}

fn parse_iso_year(date: &str) -> Option<i32> {
    if date.len() >= 4 {
        date[..4]
            .parse::<i32>()
            .ok()
            .filter(|y| (1880..=2200).contains(y))
    } else {
        None
    }
}

/// Language of the fallback when a text is not translated.
const ENGLISH_FALLBACK: &str = "en-US";

fn language_prefix(language: &str) -> &str {
    language
        .split(['-', '_'])
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or("en")
}

fn include_image_language(language: &str) -> String {
    let prefix = language_prefix(language);
    if prefix.eq_ignore_ascii_case("en") {
        "en,null".to_owned()
    } else {
        format!("{prefix},en,null")
    }
}

fn is_supported_raster_logo(path: &str) -> bool {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    !lower.ends_with(".svg")
}

/// At most this many TMDB logos are downloaded when looking for a readable one.
pub const MAX_LOGO_CANDIDATES: usize = 4;

/// Rank the transparent title logos from TMDB `images.logos`, best first:
/// the configured language, then English (`en`), then language-neutral (`null`),
/// skipping `.svg` files (raster PNG/WebP only) and breaking ties by `vote_average` / `vote_count`.
///
/// Only logos in the same language rank as the best one are kept (a dark French logo is
/// not swapped for an English one), capped at [`MAX_LOGO_CANDIDATES`].
fn rank_logos(images: Option<&RawImages>, language: &str) -> Vec<String> {
    let Some(images) = images else {
        return Vec::new();
    };
    let preferred = language_prefix(language);
    let rank = |iso: Option<&str>| -> u8 {
        match iso {
            Some(code) if code.eq_ignore_ascii_case(preferred) => 3,
            Some(code) if code.eq_ignore_ascii_case("en") => 2,
            None | Some("") => 1,
            _ => 0,
        }
    };

    let mut logos: Vec<&RawImageEntry> = images
        .logos
        .iter()
        .filter(|img| is_supported_raster_logo(&img.file_path))
        .collect();
    logos.sort_by(|a, b| {
        rank(b.iso_639_1.as_deref())
            .cmp(&rank(a.iso_639_1.as_deref()))
            .then_with(|| {
                b.vote_average
                    .unwrap_or(0.0)
                    .total_cmp(&a.vote_average.unwrap_or(0.0))
            })
            .then_with(|| b.vote_count.unwrap_or(0).cmp(&a.vote_count.unwrap_or(0)))
    });

    let Some(best_rank) = logos.first().map(|img| rank(img.iso_639_1.as_deref())) else {
        return Vec::new();
    };
    logos
        .into_iter()
        .take_while(|img| rank(img.iso_639_1.as_deref()) == best_rank)
        .take(MAX_LOGO_CANDIDATES)
        .map(|img| img.file_path.trim().to_owned())
        .collect()
}

#[derive(Debug, Deserialize)]
struct TmdbSearchResponse<T> {
    #[serde(default = "Vec::new")]
    results: Vec<T>,
}

#[derive(Debug, Deserialize)]
struct RawExternalIds {
    imdb_id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawCastMember {
    name: String,
    character: Option<String>,
    profile_path: Option<String>,
    order: Option<i32>,
}

#[derive(Debug, Deserialize)]
struct RawCrewMember {
    name: String,
    job: String,
    profile_path: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawCredits {
    #[serde(default)]
    cast: Vec<RawCastMember>,
    #[serde(default)]
    crew: Vec<RawCrewMember>,
}

#[derive(Debug, Deserialize)]
struct RawCreator {
    name: String,
    profile_path: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawImageEntry {
    file_path: String,
    iso_639_1: Option<String>,
    vote_average: Option<f64>,
    vote_count: Option<i64>,
}

/// Highest-rated poster in `language` (TMDB's own "best" order: vote average, then votes).
fn pick_best_poster(posters: &[RawImageEntry], language: &str) -> Option<String> {
    // `rev`: on a tie `max_by` keeps the last one, so TMDB's own first pick wins.
    posters
        .iter()
        .rev()
        .filter(|p| {
            p.iso_639_1
                .as_deref()
                .is_some_and(|l| l.eq_ignore_ascii_case(language))
                && !p.file_path.trim().is_empty()
        })
        .max_by(|a, b| {
            let score =
                |p: &RawImageEntry| (p.vote_average.unwrap_or(0.0), p.vote_count.unwrap_or(0));
            let (sa, ca) = score(a);
            let (sb, cb) = score(b);
            sa.total_cmp(&sb).then(ca.cmp(&cb))
        })
        .map(|p| p.file_path.clone())
}

#[derive(Debug, Deserialize)]
struct RawPosterImages {
    #[serde(default)]
    posters: Vec<RawImageEntry>,
}

#[derive(Debug, Deserialize)]
struct RawImages {
    #[serde(default)]
    logos: Vec<RawImageEntry>,
}

#[derive(Debug, Deserialize)]
struct RawGenre {
    id: i64,
    #[serde(default)]
    name: String,
}

/// TMDB keyword (`append_to_response=keywords`). Names are English in every language.
#[derive(Debug, Deserialize)]
struct RawKeyword {
    #[serde(default)]
    name: String,
}

/// Movie keywords: `{"keywords": [...]}`.
#[derive(Debug, Deserialize)]
struct RawMovieKeywords {
    #[serde(default)]
    keywords: Vec<RawKeyword>,
}

/// Series keywords: `{"results": [...]}`.
#[derive(Debug, Deserialize)]
struct RawTvKeywords {
    #[serde(default)]
    results: Vec<RawKeyword>,
}

fn genres_from_raw(raw: Vec<RawGenre>, keywords: Option<Vec<RawKeyword>>) -> Vec<String> {
    let keywords: Vec<String> = keywords
        .unwrap_or_default()
        .into_iter()
        .map(|k| k.name)
        .collect();
    crate::genres::genres_from_tmdb_with_keywords(
        raw.into_iter().map(|g| (g.id, g.name)),
        &keywords,
    )
}

#[derive(Debug, Deserialize)]
struct RawTmdbMovie {
    id: i64,
    title: String,
    original_title: Option<String>,
    original_language: Option<String>,
    release_date: Option<String>,
    overview: Option<String>,
    tagline: Option<String>,
    runtime: Option<i64>,
    vote_average: Option<f64>,
    vote_count: Option<i64>,
    imdb_id: Option<String>,
    poster_path: Option<String>,
    backdrop_path: Option<String>,
    belongs_to_collection: Option<TmdbCollectionInfo>,
    #[serde(default)]
    genres: Vec<RawGenre>,
    credits: Option<RawCredits>,
    external_ids: Option<RawExternalIds>,
    images: Option<RawImages>,
    keywords: Option<RawMovieKeywords>,
    alternative_titles: Option<RawAltTitles>,
}

#[derive(Debug, Deserialize)]
struct RawTmdbTv {
    id: i64,
    name: String,
    original_name: Option<String>,
    original_language: Option<String>,
    first_air_date: Option<String>,
    overview: Option<String>,
    tagline: Option<String>,
    #[serde(default)]
    episode_run_time: Vec<i64>,
    vote_average: Option<f64>,
    vote_count: Option<i64>,
    poster_path: Option<String>,
    backdrop_path: Option<String>,
    #[serde(default)]
    created_by: Vec<RawCreator>,
    #[serde(default)]
    genres: Vec<RawGenre>,
    credits: Option<RawCredits>,
    external_ids: Option<RawExternalIds>,
    images: Option<RawImages>,
    keywords: Option<RawTvKeywords>,
    alternative_titles: Option<RawAltTitles>,
}

/// Other titles: `{"titles": [...]}` for a movie, `{"results": [...]}` for a series.
#[derive(Debug, Default, Deserialize)]
struct RawAltTitles {
    #[serde(default)]
    titles: Vec<RawAltTitle>,
    #[serde(default)]
    results: Vec<RawAltTitle>,
}

#[derive(Debug, Deserialize)]
struct RawAltTitle {
    title: Option<String>,
}

impl RawAltTitles {
    fn into_titles(self) -> Vec<String> {
        self.titles
            .into_iter()
            .chain(self.results)
            .filter_map(|t| t.title)
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty())
            .collect()
    }
}

#[derive(Debug, Deserialize)]
struct RawTmdbEpisode {
    episode_number: i32,
    name: Option<String>,
    still_path: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawTmdbSeason {
    #[serde(default)]
    episodes: Vec<RawTmdbEpisode>,
}

#[cfg(test)]
mod poster_tests {
    use super::*;

    fn entry(path: &str, lang: Option<&str>, avg: f64, count: i64) -> RawImageEntry {
        RawImageEntry {
            file_path: path.to_owned(),
            iso_639_1: lang.map(str::to_owned),
            vote_average: Some(avg),
            vote_count: Some(count),
        }
    }

    #[test]
    fn best_poster_is_the_top_rated_one_in_the_language() {
        let posters = vec![
            entry("/textless.jpg", None, 9.0, 50),
            entry("/fr.jpg", Some("fr"), 8.0, 20),
            entry("/en-low.jpg", Some("en"), 5.2, 4),
            entry("/en-best.jpg", Some("en"), 5.6, 2),
            entry("/en-tie.jpg", Some("en"), 5.6, 1),
        ];
        assert_eq!(
            pick_best_poster(&posters, "en").as_deref(),
            Some("/en-best.jpg")
        );
    }

    #[test]
    fn ties_keep_tmdb_order_and_no_language_gives_none() {
        let posters = vec![
            entry("/a.jpg", Some("en"), 0.0, 0),
            entry("/b.jpg", Some("en"), 0.0, 0),
        ];
        assert_eq!(pick_best_poster(&posters, "en").as_deref(), Some("/a.jpg"));
        assert_eq!(
            pick_best_poster(&[entry("/x.jpg", None, 9.0, 9)], "en"),
            None
        );
    }
}

#[cfg(test)]
mod alt_title_tests {
    use super::*;

    #[test]
    fn other_titles_are_read_for_movies_and_series() {
        let movie: RawAltTitles = serde_json::from_value(serde_json::json!({
            "id": 129,
            "titles": [{"iso_3166_1": "US", "title": "Spirited Away", "type": ""}, {"title": "  "}]
        }))
        .expect("movie");
        assert_eq!(movie.into_titles(), ["Spirited Away"]);
        let series: RawAltTitles = serde_json::from_value(serde_json::json!({
            "id": 1396,
            "results": [{"iso_3166_1": "FR", "title": "Breaking Bad : Le Chimiste", "type": ""}]
        }))
        .expect("series");
        assert_eq!(series.into_titles(), ["Breaking Bad : Le Chimiste"]);
    }
}
