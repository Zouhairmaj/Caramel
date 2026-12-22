//! Metadata resolution for Caramel Media Server:
//! - Local Kodi / Jellyfin / Plex `.nfo` XML parsing (always highest priority)
//! - Local sidecar artwork discovery (`poster.*`, `fanart.*`, `backdrop.*`, `<stem>-*`)
//! - Optional TMDB API v3 enrichment (100% `rustls`, zero OpenSSL, works cleanly offline)
//! - Pure-Rust local artwork cache (JPEG photographs, WebP logos) with atomic writes

pub mod cache;
pub mod genres;
pub mod introdb;
pub mod local;
pub mod logo_tone;
pub mod nfo;
pub mod subtitle_search;
pub mod tmdb;
pub mod trailer;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use caramel_core::{CaramelError, CaramelResult, PersonCredit};
use serde::{Deserialize, Serialize};
use tracing::warn;
use uuid::Uuid;

pub use cache::{
    ArtworkCache, ArtworkKind, BACKDROP_MAX_WIDTH, LOGO_MAX_WIDTH, POSTER_MAX_WIDTH, PreparedLogo,
    STILL_MAX_WIDTH, blurhash_of_image,
};
pub use introdb::{DEFAULT_INTRODB_BASE_URL, IntroDbClient, IntroDbQuery};
pub use local::{
    LocalArtwork, discover_episode_thumb, discover_episode_thumb_in_dir, discover_local_artwork,
    index_directory_files,
};
pub use nfo::{
    MetadataCredit, NfoKind, NfoMetadata, find_episode_nfo, find_movie_nfo, find_series_nfo,
    normalize_credits, parse_nfo_file, parse_nfo_str,
};
pub use subtitle_search::{
    DEFAULT_OPENSUBTITLES_BASE_URL, DEFAULT_SUBDL_BASE_URL, DEFAULT_SUBDL_DOWNLOAD_BASE_URL,
    DownloadedSubtitle, OpenSubtitlesClient, OpenSubtitlesSession, SubDlClient, SubtitleCandidate,
    SubtitleProvider, SubtitleQuery, SubtitleTarget, best_candidates, opensubtitles_hash,
};
pub use tmdb::{
    DEFAULT_TMDB_BASE_URL, DEFAULT_TMDB_IMAGE_BASE_URL, TMDB_BACKDROP_SIZE, TMDB_LOGO_SIZE,
    TMDB_POSTER_SIZE, TMDB_STILL_SIZE, TmdbClient, TmdbCollectionInfo, TmdbConfig, TmdbEpisode,
    TmdbMovieDetails, TmdbSearchMovie, TmdbSearchTv, TmdbTexts, TmdbTvDetails,
};
pub use trailer::TmdbTrailer;

/// Provenance of the fields in a [`ResolvedMetadata`] record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetadataSource {
    /// Populated exclusively from local `.nfo` and/or local artwork.
    LocalOnly,
    /// Populated exclusively from TMDB (no local `.nfo` present).
    TmdbOnly,
    /// Local `.nfo` took priority, with missing fields enriched by TMDB.
    Merged,
    /// Neither local `.nfo` nor TMDB provided metadata; fell back to scanner title/year.
    Fallback,
}

/// Saga / collection metadata attached to a resolved movie.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedCollection {
    pub tmdb_id: Option<i64>,
    pub name: String,
    pub overview: Option<String>,
    pub poster_path: Option<String>,
}

/// Final resolved metadata ready to be persisted into `caramel-db`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedMetadata {
    pub title: String,
    pub sort_title: String,
    pub original_title: Option<String>,
    /// Original language (ISO 639-1) from TMDB, `None` without a TMDB match.
    #[serde(default)]
    pub original_language: Option<String>,
    pub year: Option<i32>,
    /// Full release / first-air date, ISO `YYYY-MM-DD` (local `.nfo` first, then TMDB).
    pub release_date: Option<String>,
    pub season_number: Option<i32>,
    pub episode_number: Option<i32>,
    pub overview: Option<String>,
    pub tagline: Option<String>,
    pub runtime_seconds: Option<i64>,
    pub rating: Option<f64>,
    /// TMDB vote count behind `rating`. Set only when `rating` is TMDB's own score (a local
    /// `.nfo` rating wins and has no vote count), so the UI can name TMDB honestly.
    pub rating_votes: Option<i64>,
    pub tmdb_id: Option<i64>,
    pub imdb_id: Option<String>,
    /// Local cached poster path (`<cache_dir>/artwork/<media_id>_poster.jpg`).
    pub poster_path: Option<PathBuf>,
    /// Local cached backdrop path (`<cache_dir>/artwork/<media_id>_backdrop.jpg`).
    pub backdrop_path: Option<PathBuf>,
    /// Local cached transparent WebP title logo path (`<cache_dir>/artwork/<media_id>_logo_v2.webp`).
    pub logo_path: Option<PathBuf>,
    pub collection: Option<ResolvedCollection>,
    /// Genres under the names shared by movies and series (local `.nfo` first, then TMDB).
    pub genres: Vec<String>,
    /// Cast and crew credits, ALWAYS ordered with Director / Creator first, then Actors.
    pub credits: Vec<MetadataCredit>,
    /// Other titles of the film or series from TMDB (other countries and languages), for
    /// search (CAR-349). Empty without a TMDB answer.
    pub alt_titles: Vec<String>,
    pub source: MetadataSource,
}

impl ResolvedMetadata {
    /// Convert all resolved credits into persistence-ready [`PersonCredit`] rows
    /// for `caramel-db`, preserving Director / Creator-first ordering.
    #[must_use]
    pub fn to_person_credits(&self, media_item_id: Uuid) -> Vec<PersonCredit> {
        self.credits
            .iter()
            .cloned()
            .map(|c| c.into_person_credit(media_item_id))
            .collect()
    }
}

/// Episode stills downloaded at once on the first scan of a season (CAR-339). Measured with
/// a fake TMDB answering in 100 to 300 ms (release build): 20 stills took 4.7 s one by one,
/// 1.8 s three at a time, 1.5 s four at a time. Three keeps at most three decoded images in
/// memory on a small NAS.
const EPISODE_STILLS_AT_ONCE: usize = 3;

/// High-level metadata resolver combining local `.nfo` / artwork (priority #1),
/// optional TMDB enrichment, and local artwork caching.
#[derive(Debug, Clone)]
pub struct MetadataResolver {
    artwork_cache: ArtworkCache,
    tmdb: Option<TmdbClient>,
}

impl MetadataResolver {
    /// Create a resolver with an explicit cache directory and optional [`TmdbClient`].
    #[must_use]
    pub fn new(cache_dir: impl AsRef<Path>, tmdb: Option<TmdbClient>) -> Self {
        Self {
            artwork_cache: ArtworkCache::new(cache_dir),
            tmdb,
        }
    }

    /// Create a resolver that reads `TMDB_API_KEY` / `CARAMEL_TMDB_API_KEY` from the environment
    /// and operates cleanly offline when no key is set.
    pub fn from_env(cache_dir: impl AsRef<Path>) -> CaramelResult<Self> {
        let tmdb = TmdbClient::from_env()?;
        Ok(Self::new(cache_dir, tmdb))
    }

    /// Access the underlying [`ArtworkCache`].
    #[must_use]
    pub fn artwork_cache(&self) -> &ArtworkCache {
        &self.artwork_cache
    }

    /// Access the optional [`TmdbClient`].
    #[must_use]
    pub fn tmdb(&self) -> Option<&TmdbClient> {
        self.tmdb.as_ref()
    }

    /// Resolve metadata for a movie file:
    /// 1. Reads local `<stem>.nfo` or `movie.nfo` if present.
    /// 2. Discovers local sidecar poster / fanart / backdrop files.
    /// 3. If TMDB is configured, fetches movie details (by local `tmdb_id` or search) to fill
    ///    any fields missing from local `.nfo`. Local values ALWAYS win over TMDB.
    /// 4. Caches poster and backdrop as resized JPEG files under `<cache_dir>/artwork/`.
    pub async fn resolve_movie(
        &self,
        media_id: Uuid,
        media_path: &Path,
        fallback_title: &str,
        fallback_year: Option<i32>,
    ) -> CaramelResult<ResolvedMetadata> {
        let media_path_owned = media_path.to_path_buf();
        let (local_nfo, local_art) = tokio::task::spawn_blocking(move || {
            let local_nfo =
                find_movie_nfo(&media_path_owned).and_then(|path| match parse_nfo_file(&path) {
                    Ok(meta) => Some(meta),
                    Err(err) => {
                        warn!(path = %path.display(), error = %err, "failed to parse local movie NFO; ignoring");
                        None
                    }
                });
            let local_art = discover_local_artwork(&media_path_owned);
            (local_nfo, local_art)
        })
        .await
        .map_err(|err| CaramelError::Internal(format!("local movie metadata task panicked: {err}")))?;

        let search_title = local_nfo
            .as_ref()
            .and_then(|n| n.title.as_deref())
            .unwrap_or(fallback_title);
        let search_year = local_nfo.as_ref().and_then(|n| n.year).or(fallback_year);

        let tmdb_movie = self
            .fetch_tmdb_movie(
                local_nfo.as_ref().and_then(|n| n.tmdb_id),
                search_title,
                search_year,
            )
            .await;

        let source = match (&local_nfo, &tmdb_movie) {
            (Some(_), Some(_)) => MetadataSource::Merged,
            (Some(_), None) => MetadataSource::LocalOnly,
            (None, Some(_)) => MetadataSource::TmdbOnly,
            (None, None) => {
                if local_art.poster.is_some()
                    || local_art.backdrop.is_some()
                    || local_art.logo.is_some()
                {
                    MetadataSource::LocalOnly
                } else {
                    MetadataSource::Fallback
                }
            }
        };

        let title = local_nfo
            .as_ref()
            .and_then(|n| n.title.clone())
            .or_else(|| tmdb_movie.as_ref().map(|t| t.title.clone()))
            .unwrap_or_else(|| fallback_title.to_owned());

        let sort_title = local_nfo
            .as_ref()
            .and_then(|n| n.sort_title.clone())
            .unwrap_or_else(|| title.clone());

        let original_title = local_nfo
            .as_ref()
            .and_then(|n| n.original_title.clone())
            .or_else(|| tmdb_movie.as_ref().and_then(|t| t.original_title.clone()));

        let year = local_nfo
            .as_ref()
            .and_then(|n| n.year)
            .or_else(|| tmdb_movie.as_ref().and_then(|t| t.year))
            .or(fallback_year);

        let release_date = local_nfo
            .as_ref()
            .and_then(|n| n.release_date.clone())
            .or_else(|| tmdb_movie.as_ref().and_then(|t| t.release_date.clone()));

        let overview = local_nfo
            .as_ref()
            .and_then(|n| n.overview.clone())
            .or_else(|| tmdb_movie.as_ref().and_then(|t| t.overview.clone()));

        let tagline = local_nfo
            .as_ref()
            .and_then(|n| n.tagline.clone())
            .or_else(|| tmdb_movie.as_ref().and_then(|t| t.tagline.clone()));

        let runtime_seconds = local_nfo
            .as_ref()
            .and_then(|n| n.runtime_seconds)
            .or_else(|| tmdb_movie.as_ref().and_then(|t| t.runtime_seconds));

        let nfo_rating = local_nfo.as_ref().and_then(|n| n.rating);
        let rating = nfo_rating.or_else(|| tmdb_movie.as_ref().and_then(|t| t.rating));
        let rating_votes = if nfo_rating.is_some() {
            None
        } else {
            tmdb_movie
                .as_ref()
                .and_then(|t| t.rating.and(t.rating_votes))
        };

        let tmdb_id = local_nfo
            .as_ref()
            .and_then(|n| n.tmdb_id)
            .or_else(|| tmdb_movie.as_ref().map(|t| t.tmdb_id));

        let imdb_id = local_nfo
            .as_ref()
            .and_then(|n| n.imdb_id.clone())
            .or_else(|| tmdb_movie.as_ref().and_then(|t| t.imdb_id.clone()));

        let collection = resolve_collection(
            local_nfo.as_ref(),
            tmdb_movie.as_ref().and_then(|t| t.collection.as_ref()),
        );

        let credits = merge_credits(
            local_nfo.as_ref().map(|n| n.credits.as_slice()),
            tmdb_movie.as_ref().map(|t| t.credits.as_slice()),
        );

        let genres = merge_genres(
            local_nfo.as_ref().map(|n| n.genres.as_slice()),
            tmdb_movie.as_ref().map(|t| t.genres.as_slice()),
        );

        let poster_path = self
            .resolve_artwork_slot(
                media_id,
                ArtworkKind::Poster,
                local_art.poster.as_deref(),
                tmdb_movie.as_ref().and_then(|t| t.poster_path.as_deref()),
                TMDB_POSTER_SIZE,
            )
            .await;

        let backdrop_path = self
            .resolve_artwork_slot(
                media_id,
                ArtworkKind::Backdrop,
                local_art.backdrop.as_deref(),
                tmdb_movie.as_ref().and_then(|t| t.backdrop_path.as_deref()),
                TMDB_BACKDROP_SIZE,
            )
            .await;

        let logo_path = self
            .resolve_logo(
                media_id,
                local_art.logo.as_deref(),
                tmdb_movie
                    .as_ref()
                    .map(logo_candidates_of_movie)
                    .unwrap_or_default(),
            )
            .await;

        Ok(ResolvedMetadata {
            title,
            sort_title,
            original_title,
            original_language: tmdb_movie
                .as_ref()
                .and_then(|t| t.original_language.clone()),
            year,
            release_date,
            season_number: None,
            episode_number: None,
            overview,
            tagline,
            runtime_seconds,
            rating,
            rating_votes,
            tmdb_id,
            imdb_id,
            poster_path,
            backdrop_path,
            logo_path,
            collection,
            genres,
            credits,
            alt_titles: tmdb_movie
                .as_ref()
                .map(|t| t.alt_titles.clone())
                .unwrap_or_default(),
            source,
        })
    }

    /// Resolve metadata for a TV series directory:
    /// 1. Reads local `tvshow.nfo` if present.
    /// 2. Discovers local sidecar poster / fanart / backdrop files inside `series_dir`.
    /// 3. If TMDB is configured, fetches TV details (`created_by` → [`CreditRole::Creator`](caramel_core::CreditRole::Creator) first)
    ///    to enrich missing fields while keeping local `.nfo` values authoritative.
    /// 4. Caches poster and backdrop as resized JPEG files under `<cache_dir>/artwork/`.
    pub async fn resolve_series(
        &self,
        media_id: Uuid,
        series_dir: &Path,
        fallback_title: &str,
        fallback_year: Option<i32>,
    ) -> CaramelResult<ResolvedMetadata> {
        let series_dir_owned = series_dir.to_path_buf();
        let (local_nfo, local_art) = tokio::task::spawn_blocking(move || {
            let local_nfo =
                find_series_nfo(&series_dir_owned).and_then(|path| match parse_nfo_file(&path) {
                    Ok(meta) => Some(meta),
                    Err(err) => {
                        warn!(path = %path.display(), error = %err, "failed to parse local tvshow.nfo; ignoring");
                        None
                    }
                });
            let local_art = discover_local_artwork(&series_dir_owned);
            (local_nfo, local_art)
        })
        .await
        .map_err(|err| CaramelError::Internal(format!("local series metadata task panicked: {err}")))?;

        let search_title = local_nfo
            .as_ref()
            .and_then(|n| n.title.as_deref())
            .unwrap_or(fallback_title);
        let search_year = local_nfo.as_ref().and_then(|n| n.year).or(fallback_year);

        let tmdb_tv = self
            .fetch_tmdb_tv(
                local_nfo.as_ref().and_then(|n| n.tmdb_id),
                search_title,
                search_year,
            )
            .await;

        let source = match (&local_nfo, &tmdb_tv) {
            (Some(_), Some(_)) => MetadataSource::Merged,
            (Some(_), None) => MetadataSource::LocalOnly,
            (None, Some(_)) => MetadataSource::TmdbOnly,
            (None, None) => {
                if local_art.poster.is_some()
                    || local_art.backdrop.is_some()
                    || local_art.logo.is_some()
                {
                    MetadataSource::LocalOnly
                } else {
                    MetadataSource::Fallback
                }
            }
        };

        let title = local_nfo
            .as_ref()
            .and_then(|n| n.title.clone())
            .or_else(|| tmdb_tv.as_ref().map(|t| t.title.clone()))
            .unwrap_or_else(|| fallback_title.to_owned());

        let sort_title = local_nfo
            .as_ref()
            .and_then(|n| n.sort_title.clone())
            .unwrap_or_else(|| title.clone());

        let original_title = local_nfo
            .as_ref()
            .and_then(|n| n.original_title.clone())
            .or_else(|| tmdb_tv.as_ref().and_then(|t| t.original_title.clone()));

        let year = local_nfo
            .as_ref()
            .and_then(|n| n.year)
            .or_else(|| tmdb_tv.as_ref().and_then(|t| t.year))
            .or(fallback_year);

        let release_date = local_nfo
            .as_ref()
            .and_then(|n| n.release_date.clone())
            .or_else(|| tmdb_tv.as_ref().and_then(|t| t.release_date.clone()));

        let overview = local_nfo
            .as_ref()
            .and_then(|n| n.overview.clone())
            .or_else(|| tmdb_tv.as_ref().and_then(|t| t.overview.clone()));

        let tagline = local_nfo
            .as_ref()
            .and_then(|n| n.tagline.clone())
            .or_else(|| tmdb_tv.as_ref().and_then(|t| t.tagline.clone()));

        let runtime_seconds = local_nfo
            .as_ref()
            .and_then(|n| n.runtime_seconds)
            .or_else(|| tmdb_tv.as_ref().and_then(|t| t.runtime_seconds));

        let nfo_rating = local_nfo.as_ref().and_then(|n| n.rating);
        let rating = nfo_rating.or_else(|| tmdb_tv.as_ref().and_then(|t| t.rating));
        let rating_votes = if nfo_rating.is_some() {
            None
        } else {
            tmdb_tv.as_ref().and_then(|t| t.rating.and(t.rating_votes))
        };

        let tmdb_id = local_nfo
            .as_ref()
            .and_then(|n| n.tmdb_id)
            .or_else(|| tmdb_tv.as_ref().map(|t| t.tmdb_id));

        let imdb_id = local_nfo
            .as_ref()
            .and_then(|n| n.imdb_id.clone())
            .or_else(|| tmdb_tv.as_ref().and_then(|t| t.imdb_id.clone()));

        let credits = merge_credits(
            local_nfo.as_ref().map(|n| n.credits.as_slice()),
            tmdb_tv.as_ref().map(|t| t.credits.as_slice()),
        );

        let genres = merge_genres(
            local_nfo.as_ref().map(|n| n.genres.as_slice()),
            tmdb_tv.as_ref().map(|t| t.genres.as_slice()),
        );

        let poster_path = self
            .resolve_artwork_slot(
                media_id,
                ArtworkKind::Poster,
                local_art.poster.as_deref(),
                tmdb_tv.as_ref().and_then(|t| t.poster_path.as_deref()),
                TMDB_POSTER_SIZE,
            )
            .await;

        let backdrop_path = self
            .resolve_artwork_slot(
                media_id,
                ArtworkKind::Backdrop,
                local_art.backdrop.as_deref(),
                tmdb_tv.as_ref().and_then(|t| t.backdrop_path.as_deref()),
                TMDB_BACKDROP_SIZE,
            )
            .await;

        let logo_path = self
            .resolve_logo(
                media_id,
                local_art.logo.as_deref(),
                tmdb_tv
                    .as_ref()
                    .map(logo_candidates_of_tv)
                    .unwrap_or_default(),
            )
            .await;

        Ok(ResolvedMetadata {
            title,
            sort_title,
            original_title,
            original_language: tmdb_tv.as_ref().and_then(|t| t.original_language.clone()),
            year,
            release_date,
            season_number: None,
            episode_number: None,
            overview,
            tagline,
            runtime_seconds,
            rating,
            rating_votes,
            tmdb_id,
            imdb_id,
            poster_path,
            backdrop_path,
            logo_path,
            collection: None,
            genres,
            credits,
            alt_titles: tmdb_tv
                .as_ref()
                .map(|t| t.alt_titles.clone())
                .unwrap_or_default(),
            source,
        })
    }

    /// Resolve the image of each episode of one season.
    ///
    /// `episodes` lists `(episode media id, episode number, episode file)`. A local
    /// `<episode>-thumb.*` always wins; otherwise the official TMDB still of that episode is
    /// used (one TMDB request for the whole season, and only if some episode needs it).
    /// Episodes with neither are left out, so callers keep showing the series image for them.
    pub async fn resolve_episode_stills(
        &self,
        series_tmdb_id: Option<i64>,
        season_number: i32,
        episodes: &[(Uuid, i32, PathBuf)],
    ) -> Vec<(Uuid, PathBuf)> {
        let cache = self.artwork_cache.clone();
        let episodes_owned = episodes.to_vec();
        let (mut resolved, missing) = match tokio::task::spawn_blocking(move || {
            let mut dir_cache: HashMap<PathBuf, HashMap<String, PathBuf>> = HashMap::new();
            let mut resolved = Vec::with_capacity(episodes_owned.len());
            let mut missing = Vec::new();

            for (media_id, episode_number, file) in episodes_owned {
                let local = file
                    .parent()
                    .and_then(|parent| {
                        let entries = dir_cache
                            .entry(parent.to_path_buf())
                            .or_insert_with(|| index_directory_files(parent));
                        discover_episode_thumb_in_dir(entries, &file)
                    })
                    .and_then(|src| {
                        cache
                            .cache_from_file(media_id, ArtworkKind::Still, &src)
                            .map_err(|err| {
                                warn!(path = %src.display(), error = %err, "failed to convert local episode thumbnail");
                            })
                            .ok()
                    });
                match local {
                    Some(path) => resolved.push((media_id, path)),
                    None => missing.push((media_id, episode_number)),
                }
            }
            (resolved, missing)
        })
        .await
        {
            Ok(res) => res,
            Err(err) => {
                warn!(error = %err, "local episode thumbnail task panicked");
                return Vec::new();
            }
        };

        let (Some(client), Some(tv_id)) = (self.tmdb.as_ref(), series_tmdb_id) else {
            return resolved;
        };
        if missing.is_empty() {
            return resolved;
        }

        let season = match client.get_tv_season(tv_id, season_number).await {
            Ok(eps) => eps,
            Err(err) => {
                warn!(tmdb_id = tv_id, season_number, error = %err, "TMDB season fetch failed; keeping the series image for its episodes");
                return resolved;
            }
        };

        // A few stills at a time (CAR-339): each one waits on the network, then on its
        // conversion. The TMDB client still spaces the start of two calls by its pause.
        let mut wanted = missing
            .into_iter()
            .filter_map(|(media_id, episode_number)| {
                season
                    .iter()
                    .find(|ep| ep.episode_number == episode_number)
                    .and_then(|ep| ep.still_path.clone())
                    .map(|still| (media_id, still))
            });
        let mut running = tokio::task::JoinSet::new();
        loop {
            while running.len() < EPISODE_STILLS_AT_ONCE {
                let Some((media_id, still)) = wanted.next() else {
                    break;
                };
                let resolver = self.clone();
                running.spawn(async move {
                    resolver
                        .resolve_artwork_slot(
                            media_id,
                            ArtworkKind::Still,
                            None,
                            Some(&still),
                            TMDB_STILL_SIZE,
                        )
                        .await
                        .map(|path| (media_id, path))
                });
            }
            let Some(done) = running.join_next().await else {
                break;
            };
            match done {
                Ok(Some(found)) => resolved.push(found),
                Ok(None) => {}
                Err(err) => warn!(error = %err, "episode still task failed"),
            }
        }

        resolved
    }

    async fn fetch_tmdb_movie(
        &self,
        known_tmdb_id: Option<i64>,
        title: &str,
        year: Option<i32>,
    ) -> Option<TmdbMovieDetails> {
        let client = self.tmdb.as_ref()?;
        let tmdb_id = match known_tmdb_id {
            Some(id) => id,
            None => match client.search_movie(title, year).await {
                Ok(Some(hit)) => hit.id,
                Ok(None) => return None,
                Err(err) => {
                    warn!(title, error = %err, "TMDB movie search failed; falling back to local metadata");
                    return None;
                }
            },
        };

        match client.get_movie(tmdb_id).await {
            Ok(details) => Some(details),
            Err(err) => {
                warn!(tmdb_id, error = %err, "TMDB movie details fetch failed; falling back to local metadata");
                None
            }
        }
    }

    async fn fetch_tmdb_tv(
        &self,
        known_tmdb_id: Option<i64>,
        title: &str,
        year: Option<i32>,
    ) -> Option<TmdbTvDetails> {
        let client = self.tmdb.as_ref()?;
        let tmdb_id = match known_tmdb_id {
            Some(id) => id,
            None => match client.search_tv(title, year).await {
                Ok(Some(hit)) => hit.id,
                Ok(None) => return None,
                Err(err) => {
                    warn!(title, error = %err, "TMDB TV search failed; falling back to local metadata");
                    return None;
                }
            },
        };

        match client.get_tv(tmdb_id).await {
            Ok(details) => Some(details),
            Err(err) => {
                warn!(tmdb_id, error = %err, "TMDB TV details fetch failed; falling back to local metadata");
                None
            }
        }
    }

    /// Re-pick the title logo of an item cached before logos were made readable.
    ///
    /// A local sidecar logo is re-cached first (whitened if dark and single-coloured), with
    /// no network; when there is none, or it cannot be read, the item's TMDB logos are tried.
    /// Returns `None` when neither source gives a logo; the caller then fixes the old file.
    pub async fn refresh_logo(
        &self,
        media_id: Uuid,
        local_logo: Option<&Path>,
        tmdb_id: Option<i64>,
        is_movie: bool,
    ) -> Option<PathBuf> {
        if local_logo.is_some()
            && let Some(path) = self.resolve_logo(media_id, local_logo, Vec::new()).await
        {
            return Some(path);
        }
        let (Some(client), Some(id)) = (self.tmdb.as_ref(), tmdb_id) else {
            return None;
        };
        let fetched = if is_movie {
            client
                .get_movie(id)
                .await
                .map(|d| logo_candidates_of_movie(&d))
        } else {
            client.get_tv(id).await.map(|d| logo_candidates_of_tv(&d))
        };
        let candidates = fetched.unwrap_or_else(|err| {
            warn!(%media_id, tmdb_id = id, error = %err, "TMDB logo lookup failed");
            Vec::new()
        });
        self.resolve_logo(media_id, None, candidates).await
    }

    /// Cache the title logo: a local sidecar wins; otherwise the first TMDB candidate that
    /// reads well on a dark background, or failing that the best-ranked one. Dark single-colour
    /// logos are painted white when cached (see [`logo_tone`]), so this runs once per scan,
    /// never per request.
    async fn resolve_logo(
        &self,
        media_id: Uuid,
        local_path: Option<&Path>,
        candidates: Vec<String>,
    ) -> Option<PathBuf> {
        if let Some(src) = local_path {
            let cache = self.artwork_cache.clone();
            let src_owned = src.to_path_buf();
            let cached = tokio::task::spawn_blocking(move || {
                let bytes = cache::read_file_capped(&src_owned, cache::MAX_ARTWORK_FILE_BYTES)?;
                let logo = PreparedLogo::decode(&bytes)?;
                cache.cache_logo(media_id, logo)
            })
            .await;
            match cached {
                Ok(Ok(path)) => return Some(path),
                Ok(Err(err)) => {
                    warn!(path = %src.display(), error = %err, "failed to cache local title logo");
                }
                Err(err) => {
                    warn!(path = %src.display(), error = %err, "local title logo task panicked");
                }
            }
        }

        let client = self.tmdb.as_ref()?;
        let mut fallback: Option<PreparedLogo> = None;
        let mut chosen: Option<PreparedLogo> = None;
        for remote_path in &candidates {
            let bytes = match client.download_image(remote_path, TMDB_LOGO_SIZE).await {
                Ok(bytes) => bytes,
                Err(err) => {
                    warn!(remote_path, error = %err, "failed to download TMDB title logo");
                    continue;
                }
            };
            let logo = match tokio::task::spawn_blocking(move || PreparedLogo::decode(&bytes)).await
            {
                Ok(Ok(logo)) => logo,
                Ok(Err(err)) => {
                    warn!(remote_path, error = %err, "failed to decode TMDB title logo");
                    continue;
                }
                Err(err) => {
                    warn!(remote_path, error = %err, "TMDB title logo task panicked");
                    continue;
                }
            };
            if !logo.is_dark() {
                chosen = Some(logo);
                break;
            }
            fallback.get_or_insert(logo);
        }

        let logo = chosen.or(fallback)?;
        let cache = self.artwork_cache.clone();
        match tokio::task::spawn_blocking(move || cache.cache_logo(media_id, logo)).await {
            Ok(Ok(path)) => Some(path),
            Ok(Err(err)) => {
                warn!(%media_id, error = %err, "failed to cache TMDB title logo");
                None
            }
            Err(err) => {
                warn!(%media_id, error = %err, "TMDB title logo cache task panicked");
                None
            }
        }
    }

    async fn resolve_artwork_slot(
        &self,
        media_id: Uuid,
        kind: ArtworkKind,
        local_path: Option<&Path>,
        tmdb_image_path: Option<&str>,
        tmdb_size: &str,
    ) -> Option<PathBuf> {
        // Local sidecar artwork ALWAYS takes priority over TMDB.
        if let Some(src) = local_path {
            let cache = self.artwork_cache.clone();
            let src_owned = src.to_path_buf();
            match tokio::task::spawn_blocking(move || {
                cache.cache_from_file(media_id, kind, &src_owned)
            })
            .await
            {
                Ok(Ok(cached)) => return Some(cached),
                Ok(Err(err)) => {
                    warn!(
                        path = %src.display(),
                        error = %err,
                        "failed to convert local artwork"
                    );
                }
                Err(err) => {
                    warn!(
                        path = %src.display(),
                        error = %err,
                        "local artwork conversion task panicked"
                    );
                }
            }
        }

        let (Some(client), Some(remote_path)) = (self.tmdb.as_ref(), tmdb_image_path) else {
            return None;
        };

        match client.download_image(remote_path, tmdb_size).await {
            Ok(bytes) => {
                let cache = self.artwork_cache.clone();
                match tokio::task::spawn_blocking(move || {
                    cache.cache_from_bytes(media_id, kind, &bytes)
                })
                .await
                {
                    Ok(Ok(cached)) => Some(cached),
                    Ok(Err(err)) => {
                        warn!(
                            remote_path,
                            error = %err,
                            "failed to convert downloaded TMDB artwork"
                        );
                        None
                    }
                    Err(err) => {
                        warn!(
                            remote_path,
                            error = %err,
                            "TMDB artwork conversion task panicked"
                        );
                        None
                    }
                }
            }
            Err(err) => {
                warn!(remote_path, error = %err, "failed to download TMDB artwork");
                None
            }
        }
    }
}

/// TMDB logos to try for a movie, best first (falls back to the single `logo_path`).
fn logo_candidates_of_movie(details: &TmdbMovieDetails) -> Vec<String> {
    logo_candidates(&details.logo_candidates, details.logo_path.as_deref())
}

/// TMDB logos to try for a series, best first (falls back to the single `logo_path`).
fn logo_candidates_of_tv(details: &TmdbTvDetails) -> Vec<String> {
    logo_candidates(&details.logo_candidates, details.logo_path.as_deref())
}

fn logo_candidates(candidates: &[String], best: Option<&str>) -> Vec<String> {
    if candidates.is_empty() {
        best.map(|p| vec![p.to_owned()]).unwrap_or_default()
    } else {
        candidates.to_vec()
    }
}

fn resolve_collection(
    local_nfo: Option<&NfoMetadata>,
    tmdb_collection: Option<&TmdbCollectionInfo>,
) -> Option<ResolvedCollection> {
    if let Some(local_name) = local_nfo.and_then(|n| n.collection_name.clone()) {
        return Some(ResolvedCollection {
            tmdb_id: tmdb_collection.map(|c| c.id),
            name: local_name,
            overview: local_nfo.and_then(|n| n.collection_overview.clone()),
            poster_path: tmdb_collection.and_then(|c| c.poster_path.clone()),
        });
    }

    tmdb_collection.map(|c| ResolvedCollection {
        tmdb_id: Some(c.id),
        name: c.name.clone(),
        overview: None,
        poster_path: c.poster_path.clone(),
    })
}

/// Genres of a title: the local `.nfo` list when it has one, else the TMDB list.
#[must_use]
pub fn merge_genres(local: Option<&[String]>, tmdb: Option<&[String]>) -> Vec<String> {
    local
        .filter(|genres| !genres.is_empty())
        .or(tmdb)
        .map(<[String]>::to_vec)
        .unwrap_or_default()
}

fn merge_credits(
    local_credits: Option<&[MetadataCredit]>,
    tmdb_credits: Option<&[MetadataCredit]>,
) -> Vec<MetadataCredit> {
    if let Some(local) = local_credits
        && !local.is_empty()
    {
        return normalize_credits(local.to_vec());
    }
    if let Some(remote) = tmdb_credits
        && !remote.is_empty()
    {
        return normalize_credits(remote.to_vec());
    }
    Vec::new()
}

/// Normalize a release date (`YYYY-MM-DD`, optionally followed by a time such as
/// `T00:00:00Z` or ` 00:00:00`) to ISO `YYYY-MM-DD`.
///
/// Returns `None` for partial dates (`2021`, `2021-10`), out-of-range years and impossible
/// days, so only real calendar dates reach the database.
#[must_use]
pub fn parse_iso_date(raw: &str) -> Option<String> {
    let s = raw.trim();
    let date = s.get(..10)?;
    if s.len() > 10 && !matches!(s.as_bytes()[10], b'T' | b' ') {
        return None;
    }
    let b = date.as_bytes();
    if b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let num = |r: std::ops::Range<usize>| -> Option<u32> {
        let part = date.get(r)?;
        if part.bytes().all(|c| c.is_ascii_digit()) {
            part.parse().ok()
        } else {
            None
        }
    };
    let (year, month, day) = (num(0..4)?, num(5..7)?, num(8..10)?);
    if !(1800..=2200).contains(&year) || !(1..=12).contains(&month) {
        return None;
    }
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days_in_month = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    (1..=days_in_month).contains(&day).then(|| date.to_owned())
}

#[cfg(test)]
mod release_date_tests {
    use super::parse_iso_date;

    #[test]
    fn keeps_full_dates_and_strips_time() {
        assert_eq!(parse_iso_date("2024-02-27").as_deref(), Some("2024-02-27"));
        assert_eq!(
            parse_iso_date(" 2021-10-22T00:00:00Z ").as_deref(),
            Some("2021-10-22")
        );
        assert_eq!(
            parse_iso_date("2000-02-29 00:00:00").as_deref(),
            Some("2000-02-29")
        );
    }

    #[test]
    fn rejects_partial_or_impossible_dates() {
        for raw in [
            "",
            "2021",
            "2021-10",
            "2021-13-01",
            "2023-02-29",
            "1900-02-29",
            "21-10-2021",
            "2021/10/22",
            "2021-10-22x",
            "1799-12-31",
        ] {
            assert_eq!(parse_iso_date(raw), None, "{raw}");
        }
    }
}
