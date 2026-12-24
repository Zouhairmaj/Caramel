//! Subtitles found online (`CAR-169`): an admin searches OpenSubtitles.com and SubDL for a
//! film or an episode, picks one, and Caramel saves it next to the video, where every player
//! (web and Jellyfin apps) finds it like any other subtitle file.
//!
//! What leaves the server, only when an admin asks (or turned on the automatic downloads,
//! `crate::auto_subtitles`): the file's OpenSubtitles hash, its TMDB
//! id (plus season and episode numbers) and the wanted languages, and the owner's
//! OpenSubtitles.com account when one was added. Nothing about the viewer.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path as AxumPath, Query, State};
use caramel_core::{CaramelError, CaramelResult, MediaFile, MediaItem, MediaKind, TrackKind};
use caramel_metadata::{
    DEFAULT_OPENSUBTITLES_BASE_URL, DEFAULT_SUBDL_BASE_URL, DEFAULT_SUBDL_DOWNLOAD_BASE_URL,
    OpenSubtitlesClient, SubDlClient, SubtitleCandidate, SubtitleProvider, SubtitleQuery,
    SubtitleTarget, best_candidates, opensubtitles_hash,
};
use caramel_scanner::sidecar::external_subtitle_tracks;
use caramel_streamer::resolve_safe_media_path;
use serde::{Deserialize, Serialize};
use tracing::warn;
use uuid::Uuid;

use crate::auth::AdminUser;
use crate::error::{ApiError, ApiResult};
use crate::playback::preferred_playback_file;
use crate::routes::opensubtitles_account::AccountSession;
use crate::state::AppState;

/// Caramel's own OpenSubtitles.com application key, built into release builds like the TMDB
/// key (`CARAMEL_OPENSUBTITLES_DEFAULT_KEY` at build time).
const BUILTIN_OPENSUBTITLES_KEY: Option<&str> = option_env!("CARAMEL_OPENSUBTITLES_DEFAULT_KEY");
/// Caramel's own SubDL key (`CARAMEL_SUBDL_DEFAULT_KEY` at build time).
const BUILTIN_SUBDL_KEY: Option<&str> = option_env!("CARAMEL_SUBDL_DEFAULT_KEY");

/// Error code of a service's spent daily quota, read by the web app.
pub(crate) const DOWNLOAD_LIMIT: &str = "download_limit";

/// Most languages one search may ask for.
const MAX_LANGUAGES: usize = 5;
/// Subtitle file extensions Caramel saves: those its scanner lists next to a video.
const SAVED_EXTENSIONS: [&str; 4] = ["srt", "vtt", "ass", "ssa"];
/// Names tried next to the video before giving up (`x.fr.opensubtitles.srt`, then `-2`…).
const MAX_NAME_ATTEMPTS: u32 = 20;

/// Where the two services are and which keys Caramel uses with them.
#[derive(Clone)]
pub struct OnlineSubtitleServices {
    pub opensubtitles_base_url: String,
    pub opensubtitles_key: Option<String>,
    pub subdl_base_url: String,
    pub subdl_download_base_url: String,
    pub subdl_key: Option<String>,
    /// The owner's OpenSubtitles.com account, once signed in.
    pub account: Arc<AccountSession>,
}

impl std::fmt::Debug for OnlineSubtitleServices {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OnlineSubtitleServices")
            .field("opensubtitles_base_url", &self.opensubtitles_base_url)
            .field(
                "opensubtitles_key",
                &self.opensubtitles_key.as_ref().map(|_| "<set>"),
            )
            .field("subdl_base_url", &self.subdl_base_url)
            .field("subdl_download_base_url", &self.subdl_download_base_url)
            .field("subdl_key", &self.subdl_key.as_ref().map(|_| "<set>"))
            .finish()
    }
}

fn key_from(env: &str, builtin: Option<&str>) -> Option<String> {
    // A build without the secret has an empty key built in: that is no key.
    let set = |key: &str| Some(key.trim().to_owned()).filter(|key| !key.is_empty());
    std::env::var(env)
        .ok()
        .and_then(|key| set(&key))
        .or_else(|| builtin.and_then(set))
}

impl OnlineSubtitleServices {
    /// The real services, with the key from the environment (`CARAMEL_OPENSUBTITLES_API_KEY`,
    /// `CARAMEL_SUBDL_API_KEY`) or else the one built into the binary.
    #[must_use]
    pub fn from_environment() -> Self {
        Self {
            opensubtitles_base_url: DEFAULT_OPENSUBTITLES_BASE_URL.to_owned(),
            opensubtitles_key: key_from("CARAMEL_OPENSUBTITLES_API_KEY", BUILTIN_OPENSUBTITLES_KEY),
            subdl_base_url: DEFAULT_SUBDL_BASE_URL.to_owned(),
            subdl_download_base_url: DEFAULT_SUBDL_DOWNLOAD_BASE_URL.to_owned(),
            subdl_key: key_from("CARAMEL_SUBDL_API_KEY", BUILTIN_SUBDL_KEY),
            account: Arc::default(),
        }
    }

    /// No key at all: nothing is ever asked online (tests).
    #[must_use]
    pub fn offline() -> Self {
        Self {
            opensubtitles_base_url: "http://127.0.0.1:9".to_owned(),
            opensubtitles_key: None,
            subdl_base_url: "http://127.0.0.1:9".to_owned(),
            subdl_download_base_url: "http://127.0.0.1:9".to_owned(),
            subdl_key: None,
            account: Arc::default(),
        }
    }

    pub(crate) fn opensubtitles(&self) -> ApiResult<Option<OpenSubtitlesClient>> {
        self.opensubtitles_key
            .as_deref()
            .map(|key| OpenSubtitlesClient::new(&self.opensubtitles_base_url, key))
            .transpose()
            .map_err(ApiError::from)
    }

    fn subdl(&self) -> ApiResult<Option<SubDlClient>> {
        self.subdl_key
            .as_deref()
            .map(|key| SubDlClient::new(&self.subdl_base_url, &self.subdl_download_base_url, key))
            .transpose()
            .map_err(ApiError::from)
    }
}

/// `xx` or `xx-yy` (OpenSubtitles writes Brazilian Portuguese `pt-br`), lowercase.
fn parse_language(raw: &str) -> Option<String> {
    let lang = raw.trim().to_ascii_lowercase();
    let (main, region) = lang
        .split_once('-')
        .map_or((lang.as_str(), None), |(m, r)| (m, Some(r)));
    let letters = |s: &str| s.len() == 2 && s.bytes().all(|b| b.is_ascii_lowercase());
    (letters(main) && region.is_none_or(letters)).then_some(lang)
}

pub(crate) fn parse_languages(raw: Option<&str>) -> ApiResult<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for part in raw
        .unwrap_or_default()
        .split(',')
        .filter(|p| !p.trim().is_empty())
    {
        let lang = parse_language(part)
            .ok_or_else(|| ApiError::bad_request("languages are two-letter codes such as fr,en"))?;
        if !out.contains(&lang) {
            out.push(lang);
        }
    }
    if out.len() > MAX_LANGUAGES {
        return Err(ApiError::bad_request("at most 5 languages per search"));
    }
    Ok(out)
}

/// The video a search is for: the file (by its id, or the best file of an item), its item,
/// and its path checked against its library folder.
pub(crate) async fn resolve_video(
    state: &AppState,
    id: Uuid,
) -> ApiResult<(MediaFile, MediaItem, PathBuf)> {
    let file = match state.db.get_media_file(id).await? {
        Some(file) => file,
        None => {
            let files = state.db.list_media_files_for_item(id).await?;
            let mut tracks = Vec::new();
            for file in &files {
                tracks.extend(state.db.list_media_tracks(file.id).await?);
            }
            preferred_playback_file(&files, &tracks)
                .cloned()
                .ok_or_else(|| ApiError::not_found("media file not found"))?
        }
    };
    let item = state
        .db
        .get_media_item(file.media_item_id)
        .await?
        .ok_or_else(|| ApiError::not_found("media item not found"))?;
    let library = state
        .db
        .get_library(item.library_id)
        .await?
        .ok_or_else(|| ApiError::not_found("library not found"))?;
    let path = resolve_safe_media_path(Path::new(&library.root_path), Path::new(&file.path))
        .map_err(|_| ApiError::not_found("media file not found"))?;
    Ok((file, item, path))
}

/// The series of an episode.
pub(crate) async fn series_of(
    state: &AppState,
    episode: &MediaItem,
) -> CaramelResult<Option<MediaItem>> {
    // Episode → Season → Series (a few libraries attach episodes to the series).
    let mut parent = episode.parent_id;
    for _ in 0..2 {
        let Some(id) = parent else { break };
        let Some(item) = state.db.get_media_item(id).await? else {
            break;
        };
        if item.kind == MediaKind::Series {
            return Ok(Some(item));
        }
        parent = item.parent_id;
    }
    Ok(None)
}

/// What to look for: the TMDB id of a film, or of its series plus season and episode.
async fn target_of(state: &AppState, item: &MediaItem) -> ApiResult<SubtitleTarget> {
    match item.kind {
        MediaKind::Episode => {
            let (Some(season), Some(episode)) = (item.season_number, item.episode_number) else {
                return Err(ApiError::bad_request(
                    "this episode has no season or episode number",
                ));
            };
            let series = series_of(state, item).await?;
            Ok(SubtitleTarget::Episode {
                series_tmdb_id: series.and_then(|series| series.tmdb_id),
                season,
                episode,
            })
        }
        _ => Ok(SubtitleTarget::Movie {
            tmdb_id: item.tmdb_id,
        }),
    }
}

#[derive(Debug, Deserialize)]
pub struct OnlineSearchParams {
    /// Comma-separated two-letter codes (`fr,en`); empty for every language.
    languages: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OnlineProviders {
    pub(crate) open_subtitles: bool,
    pub(crate) sub_dl: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OnlineSearchResponse {
    /// Files matching the video's hash first, then the most downloaded.
    pub(crate) candidates: Vec<SubtitleCandidate>,
    /// Which services this server can ask (a build without keys asks none).
    providers: OnlineProviders,
    /// The services that failed; the others still answer.
    pub(crate) errors: Vec<OnlineSearchError>,
}

#[derive(Debug, Serialize)]
pub struct OnlineSearchError {
    pub(crate) provider: SubtitleProvider,
    /// What went wrong, in plain words.
    pub(crate) message: String,
    /// The service's quota is spent, for the automatic subtitles.
    #[serde(skip)]
    pub(crate) limited: bool,
}

/// `GET /api/v1/media/{id}/online-subtitles?languages=fr,en` (admins)
pub async fn search_online_subtitles(
    State(state): State<AppState>,
    AdminUser(_): AdminUser,
    AxumPath(id): AxumPath<Uuid>,
    Query(params): Query<OnlineSearchParams>,
) -> ApiResult<Json<OnlineSearchResponse>> {
    let languages = parse_languages(params.languages.as_deref())?;
    let (_, item, path) = resolve_video(&state, id).await?;
    let query = query_for(&state, &item, path, languages).await?;
    Ok(Json(ask_services(&state, &query, |_| true).await?))
}

/// The search for one video: its ids, its hash and the wanted languages.
pub(crate) async fn query_for(
    state: &AppState,
    item: &MediaItem,
    path: PathBuf,
    languages: Vec<String>,
) -> ApiResult<SubtitleQuery> {
    let target = target_of(state, item).await?;
    let moviehash = tokio::task::spawn_blocking(move || {
        // The hash of a disc image or a playlist is not the film's.
        if caramel_probe::disc_film::is_disc_film(&path) {
            return Ok(None);
        }
        opensubtitles_hash(&path)
    })
    .await
    .map_err(|err| ApiError::internal(format!("hash task panicked: {err}")))?
    .unwrap_or_else(|err| {
        warn!(error = %err, "could not hash the video for OpenSubtitles");
        None
    });
    Ok(SubtitleQuery {
        target,
        moviehash,
        languages,
    })
}

/// Asks the services this server has a key for and `allowed` lets through, together.
pub(crate) async fn ask_services(
    state: &AppState,
    query: &SubtitleQuery,
    allowed: impl Fn(SubtitleProvider) -> bool,
) -> ApiResult<OnlineSearchResponse> {
    let services = &state.online_subtitles;
    let opensubtitles = services
        .opensubtitles()?
        .filter(|_| allowed(SubtitleProvider::OpenSubtitles));
    let subdl = services
        .subdl()?
        .filter(|_| allowed(SubtitleProvider::SubDl));
    let providers = OnlineProviders {
        open_subtitles: opensubtitles.is_some(),
        sub_dl: subdl.is_some(),
    };
    let (os, sd) = tokio::join!(
        async {
            match &opensubtitles {
                Some(client) => Some(client.search(query).await),
                None => None,
            }
        },
        async {
            match &subdl {
                Some(client) => Some(client.search(query).await),
                None => None,
            }
        }
    );
    let mut candidates = Vec::new();
    let mut errors = Vec::new();
    for (provider, answer) in [
        (SubtitleProvider::OpenSubtitles, os),
        (SubtitleProvider::SubDl, sd),
    ] {
        match answer {
            Some(Ok(found)) => candidates.extend(found),
            Some(Err(err)) => {
                warn!(?provider, error = %err, "online subtitle search failed");
                errors.push(OnlineSearchError {
                    provider,
                    limited: matches!(err, CaramelError::LimitReached(_)),
                    message: plain_message(err),
                });
            }
            None => {}
        }
    }
    // Hash matches first (OpenSubtitles only), then the most downloaded; SubDL gives no count.
    Ok(OnlineSearchResponse {
        candidates: best_candidates(candidates),
        providers,
        errors,
    })
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnlineDownloadBody {
    pub(crate) provider: SubtitleProvider,
    pub(crate) download_id: String,
    /// Two-letter code of the candidate's language: it names the saved file.
    pub(crate) language: String,
    #[serde(default)]
    pub(crate) hearing_impaired: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OnlineDownloadResponse {
    /// The new subtitle track, as the player lists it.
    track_id: Uuid,
    /// Name of the file saved next to the video.
    pub(crate) file_name: String,
    /// Downloads left today, when the service says.
    remaining: Option<i64>,
}

/// The extension a downloaded file is saved with, from its name, or `srt` when its text
/// looks like SubRip. `None` for anything the players do not read.
fn saved_extension(file_name: &str, bytes: &[u8]) -> Option<&'static str> {
    let ext = Path::new(file_name)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    if let Some(known) = SAVED_EXTENSIONS
        .iter()
        .find(|known| ext.as_deref() == Some(**known))
    {
        return Some(known);
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]);
    head.contains(" --> ").then_some("srt")
}

/// `<stem>.<lang>[.sdh].<provider>[-N].<ext>` next to the video, `N` = `attempt + 1` from the
/// second attempt on.
fn saved_path(
    video: &Path,
    language: &str,
    hearing_impaired: bool,
    provider: SubtitleProvider,
    ext: &str,
    attempt: u32,
) -> ApiResult<PathBuf> {
    let stem = video
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or_else(|| ApiError::internal("the video file name is not valid text"))?;
    let provider = match provider {
        SubtitleProvider::OpenSubtitles => "opensubtitles",
        SubtitleProvider::SubDl => "subdl",
    };
    // `.hi` in a file name means "hearing impaired": Hindi takes its three-letter code.
    let language = if language == "hi" { "hin" } else { language };
    let sdh = if hearing_impaired { ".sdh" } else { "" };
    let count = if attempt == 0 {
        String::new()
    } else {
        format!("-{}", attempt + 1)
    };
    let name = format!("{stem}.{language}{sdh}.{provider}{count}.{ext}");
    Ok(video.with_file_name(name))
}

/// Writes `bytes` under the first name of `candidates` that is free, and returns it. The
/// file is written whole to a temporary name first, then linked in place: a player never
/// reads half a file, and a file already there (the owner's or an earlier download) is never
/// replaced. A disk without hard links (exFAT, FAT, some network shares) gets
/// [`write_create_new`] instead.
fn write_new_file(candidates: &[PathBuf], bytes: &[u8]) -> std::io::Result<PathBuf> {
    let first = candidates
        .first()
        .ok_or_else(|| std::io::Error::other("no file name to try"))?;
    let tmp = first.with_extension(format!("{}.part", Uuid::new_v4().simple()));
    std::fs::write(&tmp, bytes)?;
    let mut result = Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "every subtitle name next to the video is taken",
    ));
    for path in candidates {
        match std::fs::hard_link(&tmp, path) {
            Ok(()) => {
                result = Ok(path.clone());
                break;
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(_) => {
                let _ = std::fs::remove_file(&tmp);
                return write_create_new(candidates, bytes);
            }
        }
    }
    let _ = std::fs::remove_file(&tmp);
    result
}

/// Writes `bytes` to the first name of `candidates` that does not exist yet (`create_new`),
/// for disks without hard links: never replaces a file, but a player could see the file
/// before it is whole. A file left half written by an error is removed.
fn write_create_new(candidates: &[PathBuf], bytes: &[u8]) -> std::io::Result<PathBuf> {
    use std::io::Write as _;
    for path in candidates {
        let mut file = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
        {
            Ok(file) => file,
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        };
        return match file.write_all(bytes).and_then(|()| file.sync_all()) {
            Ok(()) => Ok(path.clone()),
            Err(err) => {
                drop(file);
                let _ = std::fs::remove_file(path);
                Err(err)
            }
        };
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "every subtitle name next to the video is taken",
    ))
}

/// `POST /api/v1/media/{id}/online-subtitles` (admins): downloads one candidate of
/// [`search_online_subtitles`] and saves it next to the video.
pub async fn download_online_subtitle(
    State(state): State<AppState>,
    AdminUser(_): AdminUser,
    AxumPath(id): AxumPath<Uuid>,
    Json(body): Json<OnlineDownloadBody>,
) -> ApiResult<Json<OnlineDownloadResponse>> {
    let (file, _, video) = resolve_video(&state, id).await?;
    Ok(Json(save_subtitle(&state, &file, &video, &body).await?))
}

/// Downloads `pick`, saves it next to `video` and lists it among the subtitles of `file`.
pub(crate) async fn save_subtitle(
    state: &AppState,
    file: &MediaFile,
    video: &Path,
    pick: &OnlineDownloadBody,
) -> ApiResult<OnlineDownloadResponse> {
    let language = parse_language(&pick.language)
        .ok_or_else(|| ApiError::bad_request("language is a two-letter code such as fr"))?;
    // Before asking the service, which counts every download.
    check_folder_is_writable(video).await?;
    let services = &state.online_subtitles;
    let downloaded = match pick.provider {
        SubtitleProvider::OpenSubtitles => {
            let client = services
                .opensubtitles()?
                .ok_or_else(|| provider_failed("OpenSubtitles is not set up"))?;
            services
                .account
                .download(&state.data_dir, &client, &pick.download_id)
                .await
        }
        SubtitleProvider::SubDl => {
            let client = services
                .subdl()?
                .ok_or_else(|| provider_failed("SubDL is not set up"))?;
            client.download(&pick.download_id).await
        }
    }
    .map_err(|err| match err {
        CaramelError::Validation(msg) => ApiError::bad_request(msg),
        // The service's daily quota: the web app says so and offers the other service.
        CaramelError::LimitReached(msg) => ApiError {
            status: axum::http::StatusCode::TOO_MANY_REQUESTS,
            code: DOWNLOAD_LIMIT,
            message: msg,
        },
        // Not 503: the web app reads 502-504 as "Caramel itself is down".
        other => provider_failed(plain_message(other)),
    })?;
    let ext =
        saved_extension(&downloaded.file_name, &downloaded.bytes).ok_or_else(|| ApiError {
            status: axum::http::StatusCode::UNSUPPORTED_MEDIA_TYPE,
            code: "unsupported_subtitle",
            message: "the downloaded file is not a subtitle format Caramel reads".into(),
        })?;
    let names = (0..MAX_NAME_ATTEMPTS)
        .map(|attempt| {
            saved_path(
                video,
                &language,
                pick.hearing_impaired,
                pick.provider,
                ext,
                attempt,
            )
        })
        .collect::<ApiResult<Vec<_>>>()?;

    let bytes = downloaded.bytes;
    let target = tokio::task::spawn_blocking(move || write_new_file(&names, &bytes))
        .await
        .map_err(|err| ApiError::internal(format!("write task panicked: {err}")))?
        .map_err(|err| {
            if err.kind() == std::io::ErrorKind::AlreadyExists {
                ApiError::conflict("too many downloaded subtitles in this language already")
            } else {
                write_error(&err)
            }
        })?;

    // The video's subtitle files: those already known and still there, plus the new one.
    let target_str = target.to_string_lossy().into_owned();
    let mut files: Vec<PathBuf> = state
        .db
        .list_media_tracks(file.id)
        .await?
        .into_iter()
        .filter(|t| t.kind == TrackKind::Subtitle)
        .filter_map(|t| t.external_path)
        .map(PathBuf::from)
        .filter(|p| p.is_file() && !same_file(p, &target))
        .collect();
    files.push(target.clone());
    let tracks = external_subtitle_tracks(file.id, Path::new(&file.path), &files);
    let tracks = state
        .db
        .replace_external_subtitle_tracks(file.id, tracks)
        .await?;
    let track_id = tracks
        .iter()
        .find(|t| t.external_path.as_deref() == Some(target_str.as_str()))
        .map(|t| t.id)
        .ok_or_else(|| ApiError::internal("the saved subtitle has no track"))?;
    Ok(OnlineDownloadResponse {
        track_id,
        file_name: target
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        remaining: downloaded.remaining,
    })
}

/// Fails when Caramel cannot write next to `video` (a read-only share or volume): only a
/// real write tells, so an empty file is made and removed (the library watcher ignores its
/// name).
async fn check_folder_is_writable(video: &Path) -> ApiResult<()> {
    let probe = video.with_file_name(format!(".caramel-{}.part", Uuid::new_v4().simple()));
    tokio::task::spawn_blocking(move || {
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&probe)?;
        std::fs::remove_file(&probe)
    })
    .await
    .map_err(|err| ApiError::internal(format!("write task panicked: {err}")))?
    .map_err(|err| write_error(&err))
}

fn write_error(err: &std::io::Error) -> ApiError {
    if matches!(
        err.kind(),
        std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ReadOnlyFilesystem
    ) {
        ApiError::conflict("Caramel cannot write in the film's folder")
    } else {
        ApiError::internal(format!("failed to save the subtitle file: {err}"))
    }
}

/// A subtitle service that could not give the file (424 Failed Dependency): Caramel itself
/// is fine, which a 503 would not say to the web app.
pub(crate) fn provider_failed(message: impl Into<String>) -> ApiError {
    ApiError {
        status: axum::http::StatusCode::FAILED_DEPENDENCY,
        code: "provider_failed",
        message: message.into(),
    }
}

/// What a service's error says, without Caramel's own "internal error:" in front.
pub(crate) fn plain_message(err: CaramelError) -> String {
    match err {
        CaramelError::Internal(msg)
        | CaramelError::Auth(msg)
        | CaramelError::LimitReached(msg)
        | CaramelError::Validation(msg) => msg,
        other => other.to_string(),
    }
}

/// Whether two paths name the same file, links and `..` resolved.
fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_release_secret_that_is_not_set_is_no_key() {
        const UNSET: &str = "CARAMEL_TEST_NO_SUCH_SUBTITLE_KEY";
        // GitHub gives an empty text for a secret that does not exist.
        assert_eq!(key_from(UNSET, Some("")), None);
        assert_eq!(key_from(UNSET, Some(" \n")), None);
        assert_eq!(key_from(UNSET, None), None);
        // Pasted with its end of line.
        assert_eq!(key_from(UNSET, Some("abc\n")).as_deref(), Some("abc"));
    }

    #[test]
    fn languages_are_two_letter_codes() {
        assert_eq!(
            parse_languages(Some("fr, EN,fr")).unwrap(),
            vec!["fr", "en"]
        );
        assert_eq!(parse_languages(Some("pt-BR")).unwrap(), vec!["pt-br"]);
        assert!(parse_languages(None).unwrap().is_empty());
        for bad in ["fra", "f", "../x", "fr-", "fr,en,de,es,it,pt"] {
            assert!(parse_languages(Some(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn saved_files_sit_next_to_the_video_and_name_their_source() {
        let video = Path::new("/films/Inception (2010)/Inception.mkv");
        assert_eq!(
            saved_path(
                video,
                "fr",
                false,
                SubtitleProvider::OpenSubtitles,
                "srt",
                0
            )
            .unwrap(),
            Path::new("/films/Inception (2010)/Inception.fr.opensubtitles.srt")
        );
        assert_eq!(
            saved_path(video, "en", true, SubtitleProvider::SubDl, "vtt", 1).unwrap(),
            Path::new("/films/Inception (2010)/Inception.en.sdh.subdl-2.vtt")
        );
        // `.hi.` would read as "hearing impaired" at the next scan.
        assert_eq!(
            saved_path(video, "hi", false, SubtitleProvider::SubDl, "srt", 0).unwrap(),
            Path::new("/films/Inception (2010)/Inception.hin.subdl.srt")
        );
    }

    #[test]
    fn a_file_already_there_is_never_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let names: Vec<PathBuf> = ["a.srt", "a-2.srt"]
            .iter()
            .map(|n| dir.path().join(n))
            .collect();
        std::fs::write(&names[0], b"owner").unwrap();
        let saved = write_new_file(&names, b"new").unwrap();
        assert_eq!(saved, names[1]);
        assert_eq!(std::fs::read(&names[0]).unwrap(), b"owner");
        assert_eq!(std::fs::read(&names[1]).unwrap(), b"new");
        let err = write_new_file(&names, b"third").unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
        // No temporary file is left behind.
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[test]
    fn without_hard_links_a_file_already_there_is_never_replaced_either() {
        let dir = tempfile::tempdir().unwrap();
        let names: Vec<PathBuf> = ["a.srt", "a-2.srt"]
            .iter()
            .map(|n| dir.path().join(n))
            .collect();
        std::fs::write(&names[0], b"owner").unwrap();
        assert_eq!(write_create_new(&names, b"new").unwrap(), names[1]);
        assert_eq!(std::fs::read(&names[0]).unwrap(), b"owner");
        assert_eq!(std::fs::read(&names[1]).unwrap(), b"new");
        let err = write_create_new(&names, b"third").unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
    }

    #[test]
    fn only_formats_the_players_read_are_saved() {
        assert_eq!(saved_extension("x.SRT", b""), Some("srt"));
        assert_eq!(saved_extension("x.vtt", b""), Some("vtt"));
        assert_eq!(saved_extension("x.ass", b"[Script Info]"), Some("ass"));
        assert_eq!(saved_extension("x.SSA", b"[Script Info]"), Some("ssa"));
        assert_eq!(
            saved_extension("x.txt", b"1\n00:00:01,000 --> 00:00:02,000\nHi\n"),
            Some("srt")
        );
        assert_eq!(saved_extension("x.sub", b"{1}{2}MicroDVD"), None);
    }
}
