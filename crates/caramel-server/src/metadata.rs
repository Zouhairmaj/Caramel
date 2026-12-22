//! Metadata enrichment integration (`caramel-metadata`) and TMDB API key persistence.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use caramel_core::{CaramelError, CaramelResult, Library, MediaItem, MediaKind};
use caramel_db::Database;
use caramel_metadata::{
    ArtworkKind, MetadataResolver, MetadataSource, PreparedLogo, ResolvedMetadata, TmdbClient,
    TmdbConfig, discover_episode_thumb_in_dir, discover_local_artwork, find_movie_nfo,
    find_series_nfo, index_directory_files, parse_nfo_file,
};
use chrono::{DateTime, Duration, Utc};
use tracing::{debug, info, warn};
use uuid::Uuid;

const TMDB_KEY_FILENAME: &str = ".tmdb_api_key";

/// How long to suppress repeat TMDB lookups for items that returned no match or missing fields.
const NEGATIVE_CACHE_TTL_HOURS: i64 = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum NegativeCacheKind {
    Metadata,
    ReleaseDate,
    EpisodeStill,
    Genres,
    RatingVotes,
}

type NegativeCacheMap = HashMap<(Uuid, NegativeCacheKind), DateTime<Utc>>;

fn negative_cache() -> &'static Mutex<NegativeCacheMap> {
    static CACHE: OnceLock<Mutex<NegativeCacheMap>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

fn is_negatively_cached(media_id: Uuid, kind: NegativeCacheKind) -> bool {
    let mut map = negative_cache()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let key = (media_id, kind);
    if let Some(&recorded_at) = map.get(&key) {
        if Utc::now() - recorded_at < Duration::hours(NEGATIVE_CACHE_TTL_HOURS) {
            return true;
        }
        map.remove(&key);
    }
    false
}

fn record_negative_cache(media_id: Uuid, kind: NegativeCacheKind) {
    let mut map = negative_cache()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    map.insert((media_id, kind), Utc::now());
}

/// Clear the in-memory metadata negative cache so previously unmatched items are retried
/// on the next enrichment pass (called automatically when TMDB settings change).
pub fn clear_metadata_negative_cache() {
    let mut map = negative_cache()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    map.clear();
}

/// TMDB key of the Caramel project, built into release binaries (like Jellyfin does) so that
/// posters and descriptions work with zero setup. Injected at compile time from the
/// `CARAMEL_TMDB_DEFAULT_KEY` secret of the release workflows; never committed to the repo.
/// Local and CI builds without that variable have no built-in key, as before.
const BUILTIN_TMDB_API_KEY: Option<&str> = option_env!("CARAMEL_TMDB_DEFAULT_KEY");

/// Where the TMDB key in use comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TmdbKeySource {
    /// The user's own key, saved in Settings (`<data_dir>/.tmdb_api_key`).
    Own,
    /// `CARAMEL_TMDB_API_KEY` / `TMDB_API_KEY` environment variable.
    Environment,
    /// The Caramel key built into this binary.
    BuiltIn,
    /// No key at all: local `.nfo` and artwork only.
    None,
    /// TMDB turned off (Settings or `CARAMEL_TMDB_DISABLED`): no key is used, not even the
    /// built-in one. Local `.nfo` and artwork only.
    Disabled,
}

/// Flag file in the data directory: TMDB was turned off in Settings.
pub(crate) const TMDB_DISABLED_FILENAME: &str = ".tmdb_disabled";

/// Environment variable that turns TMDB off from the very first launch (`1`, `true`, `yes`,
/// `on`), before anyone can reach Settings: for people who want no outgoing request at all.
pub const TMDB_DISABLED_ENV: &str = "CARAMEL_TMDB_DISABLED";

/// `true` when `CARAMEL_TMDB_DISABLED` turns TMDB off, whatever Settings say.
#[must_use]
pub fn tmdb_disabled_by_environment() -> bool {
    std::env::var(TMDB_DISABLED_ENV).is_ok_and(|raw| {
        matches!(
            raw.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        )
    })
}

/// `false` when TMDB is turned off (Settings or environment): Caramel then never contacts
/// TMDB, with any key, and uses only the `.nfo` files and pictures next to the films.
#[must_use]
pub fn tmdb_enabled(data_dir: &Path) -> bool {
    !tmdb_disabled_by_environment() && !data_dir.join(TMDB_DISABLED_FILENAME).exists()
}

/// Turn TMDB on or off from Settings (a flag file in the data directory). Has no effect on
/// `CARAMEL_TMDB_DISABLED`, which always wins.
pub fn set_tmdb_enabled(data_dir: &Path, enabled: bool) -> CaramelResult<()> {
    let flag = data_dir.join(TMDB_DISABLED_FILENAME);
    if enabled {
        if flag.exists() {
            fs::remove_file(&flag)?;
        }
    } else {
        fs::create_dir_all(data_dir)?;
        fs::write(&flag, b"TMDB turned off from Settings\n")?;
    }
    clear_metadata_negative_cache();
    Ok(())
}

/// File in the data directory holding the language of TMDB texts, when it is not English.
pub(crate) const METADATA_LANGUAGE_FILENAME: &str = ".tmdb_language";
/// Language of TMDB texts when nothing is chosen (and of everything fetched before).
pub const DEFAULT_METADATA_LANGUAGE: &str = "en-US";

/// Language Caramel asks TMDB for (titles, overviews, taglines, posters): `en-US` unless
/// another was chosen in Settings.
#[must_use]
pub fn metadata_language(data_dir: &Path) -> String {
    fs::read_to_string(data_dir.join(METADATA_LANGUAGE_FILENAME))
        .ok()
        .and_then(|raw| normalize_language(&raw))
        .unwrap_or_else(|| DEFAULT_METADATA_LANGUAGE.to_owned())
}

/// `fr`, `fr-fr`, `pt_BR`… as TMDB wants them (`fr`, `fr-FR`, `pt-BR`); `None` when it is
/// not a language tag.
#[must_use]
pub fn normalize_language(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let (lang, region) = match raw.split_once(['-', '_']) {
        Some((l, r)) => (l, Some(r)),
        None => (raw, None),
    };
    let ok_lang = (2..=3).contains(&lang.len()) && lang.bytes().all(|b| b.is_ascii_alphabetic());
    let ok_region =
        region.is_none_or(|r| r.len() == 2 && r.bytes().all(|b| b.is_ascii_alphabetic()));
    if !ok_lang || !ok_region {
        return None;
    }
    let lang = lang.to_ascii_lowercase();
    Some(match region {
        Some(r) => format!("{lang}-{}", r.to_ascii_uppercase()),
        None => lang,
    })
}

/// Choose the language of TMDB texts. Returns the stored value; `en-US` removes the file.
pub fn set_metadata_language(data_dir: &Path, raw: &str) -> CaramelResult<String> {
    let language = normalize_language(raw)
        .ok_or_else(|| CaramelError::Validation(format!("not a language code: {raw}")))?;
    let path = data_dir.join(METADATA_LANGUAGE_FILENAME);
    if language == DEFAULT_METADATA_LANGUAGE {
        if path.exists() {
            fs::remove_file(&path)?;
        }
    } else {
        fs::create_dir_all(data_dir)?;
        fs::write(&path, format!("{language}\n"))?;
    }
    clear_metadata_negative_cache();
    Ok(language)
}

/// The Caramel key built into this binary, if this build has one.
#[must_use]
pub fn builtin_tmdb_api_key() -> Option<&'static str> {
    BUILTIN_TMDB_API_KEY
        .map(str::trim)
        .filter(|key| !key.is_empty())
}

/// Find the TMDB key to use and where it comes from: the user's own key first
/// (`<data_dir>/.tmdb_api_key`), then the `CARAMEL_TMDB_API_KEY` / `TMDB_API_KEY` environment
/// variables, then the Caramel key built into the binary. None of them when TMDB is turned
/// off ([`tmdb_enabled`]): every TMDB caller goes through here.
#[must_use]
pub fn resolve_tmdb_api_key(data_dir: &Path) -> Option<(String, TmdbKeySource)> {
    if !tmdb_enabled(data_dir) {
        return None;
    }
    let key_path = data_dir.join(TMDB_KEY_FILENAME);
    if let Ok(raw) = fs::read_to_string(&key_path) {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return Some((trimmed.to_owned(), TmdbKeySource::Own));
        }
    }

    for env_var in ["CARAMEL_TMDB_API_KEY", "TMDB_API_KEY"] {
        if let Ok(raw) = std::env::var(env_var) {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                return Some((trimmed.to_owned(), TmdbKeySource::Environment));
            }
        }
    }

    builtin_tmdb_api_key().map(|key| (key.to_owned(), TmdbKeySource::BuiltIn))
}

/// Load the TMDB API key to use (see [`resolve_tmdb_api_key`] for the order).
#[must_use]
pub fn load_tmdb_api_key(data_dir: &Path) -> Option<String> {
    resolve_tmdb_api_key(data_dir).map(|(key, _)| key)
}

/// Where the TMDB key in use comes from ([`TmdbKeySource::None`] when there is none).
#[must_use]
pub fn tmdb_key_source(data_dir: &Path) -> TmdbKeySource {
    if !tmdb_enabled(data_dir) {
        return TmdbKeySource::Disabled;
    }
    resolve_tmdb_api_key(data_dir).map_or(TmdbKeySource::None, |(_, source)| source)
}

/// Returns `true` when a TMDB API key is available (own, environment or built-in).
#[must_use]
pub fn is_tmdb_configured(data_dir: &Path) -> bool {
    load_tmdb_api_key(data_dir).is_some()
}

/// Persist or clear the TMDB API key in `<data_dir>/.tmdb_api_key` with `0600` permissions on Unix.
///
/// Passing an empty or whitespace-only string removes any stored key file.
/// Returns `true` if a key is now in use (own, environment or built-in).
pub fn save_tmdb_api_key(data_dir: &Path, raw_key: &str) -> CaramelResult<bool> {
    let trimmed = raw_key.trim();
    let key_path = data_dir.join(TMDB_KEY_FILENAME);

    if trimmed.is_empty() {
        if key_path.exists() {
            fs::remove_file(&key_path)?;
        }
        clear_metadata_negative_cache();
        return Ok(is_tmdb_configured(data_dir));
    }

    fs::create_dir_all(data_dir)?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&key_path)?;
        file.write_all(trimmed.as_bytes())?;
        // Ensure pre-existing files also tighten to 0600.
        fs::set_permissions(&key_path, fs::Permissions::from_mode(0o600))?;
    }

    #[cfg(not(unix))]
    {
        let mut file = fs::File::create(&key_path)?;
        file.write_all(trimmed.as_bytes())?;
    }

    clear_metadata_negative_cache();
    Ok(true)
}

/// Construct a [`MetadataResolver`] backed by `<data_dir>/cache` and an optional [`TmdbClient`].
pub fn build_metadata_resolver(data_dir: &Path) -> CaramelResult<MetadataResolver> {
    let tmdb = match load_tmdb_api_key(data_dir) {
        // The flag is read before every request: work already running (scan, genre backfill)
        // stops calling TMDB as soon as Settings turns it off.
        Some(api_key) => Some(TmdbClient::new(
            tmdb_config(api_key, data_dir).with_language(metadata_language(data_dir)),
        )?),
        None => None,
    };

    Ok(MetadataResolver::new(data_dir.join("cache"), tmdb))
}

/// Settings of every TMDB client the server builds: the key, and the Settings switch that
/// is read again before each request.
pub(crate) fn tmdb_config(api_key: String, data_dir: &Path) -> TmdbConfig {
    let config = TmdbConfig::new(api_key).with_off_switch(data_dir.join(TMDB_DISABLED_FILENAME));
    #[cfg(test)]
    let config = match test_tmdb::base_urls() {
        Some((api, images)) => {
            let mut config = config.with_base_url(api).with_image_base_url(images);
            config.min_request_interval = std::time::Duration::ZERO;
            config
        }
        None => config,
    };
    config
}

/// Tests only: points the TMDB clients built on this thread at a fake TMDB. A
/// `#[tokio::test]` (current-thread runtime) runs its tasks on its own thread, so parallel
/// tests do not see each other's fake. A client built on another thread (`spawn_blocking`,
/// a multi-thread runtime) does not see it either: tests that set it must build their
/// clients on the test's own thread.
#[cfg(test)]
pub(crate) mod test_tmdb {
    use std::cell::RefCell;

    thread_local! {
        static BASE_URLS: RefCell<Option<(String, String)>> = const { RefCell::new(None) };
    }

    /// `api` replaces `https://api.themoviedb.org/3`, `images` `https://image.tmdb.org/t/p`.
    pub(crate) fn set(api: String, images: String) {
        BASE_URLS.with(|cell| *cell.borrow_mut() = Some((api, images)));
    }

    pub(super) fn base_urls() -> Option<(String, String)> {
        BASE_URLS.with(|cell| cell.borrow().clone())
    }
}

/// Convert a cached artwork file path (`<cache_dir>/artwork/<filename>`) into its public API URL.
#[must_use]
pub fn artwork_path_to_url(path: &Path) -> Option<String> {
    let filename = path.file_name()?.to_str()?;
    if is_valid_artwork_filename(filename) {
        Some(format!("/api/v1/artwork/{filename}"))
    } else {
        None
    }
}

/// Normalize a persisted `poster_path` / `backdrop_path` column value into a public `/api/v1/artwork/<file>` URL.
#[must_use]
pub fn normalize_artwork_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(filename) = trimmed.strip_prefix("/api/v1/artwork/") {
        return is_valid_artwork_filename(filename).then(|| trimmed.to_owned());
    }
    artwork_path_to_url(Path::new(trimmed))
}

/// Prefix of cached person photo files inside `<data_dir>/cache/artwork/`.
const PERSON_PHOTO_PREFIX: &str = "person_";

/// Map a credit's stored `profile_path` to the cached artwork filename of its photo.
///
/// Accepts a TMDB image path (`/abc123.jpg`) or a full TMDB CDN URL (as found in `.nfo`
/// `<thumb>` tags, e.g. `https://image.tmdb.org/t/p/original/abc123.jpg`). Anything else
/// (local files, other hosts) yields `None`, so the UI keeps the initials avatar.
#[must_use]
pub fn person_photo_filename(profile_path: &str) -> Option<String> {
    let trimmed = profile_path.trim();
    let tmdb_path = if let Some(rest) = trimmed
        .strip_prefix("https://image.tmdb.org/t/p/")
        .or_else(|| trimmed.strip_prefix("http://image.tmdb.org/t/p/"))
    {
        // `<size>/<file>`: keep only the file.
        let (_size, file) = rest.split_once('/')?;
        file
    } else {
        trimmed.strip_prefix('/')?
    };
    let (stem, ext) = tmdb_path.rsplit_once('.')?;
    // TMDB paths are case-sensitive and always lowercase-extension; keep them exact.
    if stem.is_empty()
        || stem.len() > 64
        || !stem.bytes().all(|b| b.is_ascii_alphanumeric())
        || !matches!(ext, "jpg" | "jpeg" | "png")
    {
        return None;
    }
    Some(format!("{PERSON_PHOTO_PREFIX}{stem}_{ext}.jpg"))
}

/// Public URL of a credit's photo, or `None` when it has no usable TMDB `profile_path`.
#[must_use]
pub fn person_photo_url(profile_path: Option<&str>) -> Option<String> {
    person_photo_filename(profile_path?).map(|f| format!("/api/v1/artwork/{f}"))
}

/// Inverse of [`person_photo_filename`]: the TMDB image path to download for a cached
/// person photo filename (`person_abc123_jpg.jpg` → `/abc123.jpg`).
#[must_use]
pub fn person_photo_tmdb_path(filename: &str) -> Option<String> {
    let inner = filename
        .strip_prefix(PERSON_PHOTO_PREFIX)?
        .strip_suffix(".jpg")?;
    let (stem, ext) = inner.rsplit_once('_')?;
    let path = format!("/{stem}.{ext}");
    // Round-trip check so only names we generate are accepted.
    (person_photo_filename(&path).as_deref() == Some(filename)).then_some(path)
}

/// The photo of the same person cached before photos became JPEG
/// (`person_abc123_jpg.jpg` → `person_abc123_jpg.webp`), for a valid person photo filename.
#[must_use]
pub fn legacy_person_photo_filename(filename: &str) -> Option<String> {
    person_photo_tmdb_path(filename)?;
    Some(format!("{}.webp", filename.strip_suffix(".jpg")?))
}

/// `Content-Type` of a cached artwork file, from its name: photographs are JPEG, title logos
/// (and photographs cached by an older version, until they are converted) are WebP.
#[must_use]
pub fn artwork_content_type(filename: &str) -> &'static str {
    if filename.ends_with(".jpg") {
        "image/jpeg"
    } else {
        "image/webp"
    }
}

/// A cached artwork filename without its extension (`abc_poster.jpg` → `abc_poster`).
#[must_use]
pub fn artwork_stem(filename: &str) -> &str {
    filename
        .strip_suffix(".jpg")
        .or_else(|| filename.strip_suffix(".webp"))
        .unwrap_or(filename)
}

/// Strict single-segment `.jpg` / `.webp` filename validator for `/api/v1/artwork/{filename}`.
#[must_use]
pub fn is_valid_artwork_filename(filename: &str) -> bool {
    let has_stem = |ext: &str| {
        filename
            .strip_suffix(ext)
            .is_some_and(|stem| !stem.is_empty())
    };
    if !has_stem(".webp") && !has_stem(".jpg") {
        return false;
    }
    if filename.contains('/') || filename.contains('\\') || filename.contains("..") {
        return false;
    }
    filename
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// Redact any `api_key=...` query parameters from error messages before logging so TMDB keys never leak.
#[must_use]
pub(crate) fn redact_secrets(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(idx) = rest.to_ascii_lowercase().find("api_key=") {
        let value_start = idx + "api_key=".len();
        out.push_str(&rest[..value_start]);
        out.push_str("[REDACTED]");
        let after = &rest[value_start..];
        let value_end = after
            .find(['&', ' ', '\t', '\r', '\n', '"', '\'', ')', ']'])
            .unwrap_or(after.len());
        rest = &after[value_end..];
    }
    out.push_str(rest);
    out
}

/// Returns `true` when `item` already carries resolved metadata, allowing incremental
/// library scans to skip unchanged items without redundant disk or TMDB lookups.
///
/// When TMDB is configured, items that only have local artwork (no `overview`, `tmdb_id`,
/// or `imdb_id` yet) are still eligible for TMDB enrichment.
#[must_use]
fn has_existing_metadata(item: &MediaItem, tmdb_configured: bool) -> bool {
    let has_textual_or_external =
        item.overview.is_some() || item.tmdb_id.is_some() || item.imdb_id.is_some();
    if tmdb_configured {
        has_textual_or_external
    } else {
        has_textual_or_external
            || item.poster_path.is_some()
            || item.backdrop_path.is_some()
            || item.logo_path.is_some()
    }
}

/// Whether the enrichment has been over `item`: it has its details, or nothing was found
/// for it lately.
pub(crate) fn was_enriched(item: &MediaItem, data_dir: &Path) -> bool {
    has_existing_metadata(item, is_tmdb_configured(data_dir))
        || is_negatively_cached(item.id, NegativeCacheKind::Metadata)
}

/// Run `caramel-metadata` enrichment over all movies and series in `library`.
///
/// Local `.nfo` and sidecar artwork always take priority over TMDB; artwork is cached as WebP
/// under `<data_dir>/cache/artwork/`. Items that already have resolved metadata are skipped so
/// repeat scans stay fast. Errors on individual items are logged and skipped so a single
/// malformed `.nfo` or corrupt image never breaks a library scan.
pub async fn enrich_library_metadata(db: &Database, library: &Library, data_dir: &Path) {
    // Share the per-library scan lock with `caramel_scanner::scan_library` so a concurrent
    // scan cannot overwrite TMDB metadata (or vice versa) with a stale `MediaItem` snapshot.
    let lock = caramel_scanner::library_scan_lock(library.id);
    let _guard = lock.lock().await;

    let tmdb_configured = is_tmdb_configured(data_dir);
    let resolver = match build_metadata_resolver(data_dir) {
        Ok(r) => r,
        Err(err) => {
            warn!(
                library = %library.name,
                error = %redact_secrets(&err.to_string()),
                "failed to initialize MetadataResolver; skipping enrichment"
            );
            return;
        }
    };

    let items = match db.list_library_top_level_items(library.id).await {
        Ok(list) => list,
        Err(err) => {
            warn!(library = %library.name, error = %err, "failed to list library items for metadata enrichment");
            return;
        }
    };

    let mut enriched_count = 0usize;
    let mut skipped_count = 0usize;
    let mut dated_count = 0usize;
    let mut voted_count = 0usize;
    // Turned off by the first TMDB failure of the release-date backfill, so a TMDB outage
    // costs one timeout per scan instead of one per undated title.
    let mut tmdb_reachable = true;
    for item in items {
        if has_existing_metadata(&item, tmdb_configured) {
            skipped_count += 1;
            // Items enriched before release dates were stored get theirs on the next scan.
            if item.release_date.is_none()
                && !is_negatively_cached(item.id, NegativeCacheKind::ReleaseDate)
                && backfill_release_date(db, &resolver, library, item.clone(), &mut tmdb_reachable)
                    .await
            {
                dated_count += 1;
            }
            // Items enriched before vote counts were stored get theirs on the next scan, so
            // the hero can say « 8.2 on TMDB · 29.7K votes ».
            if needs_rating_votes(&item)
                && backfill_rating_votes(db, &resolver, library, &item, &mut tmdb_reachable).await
            {
                voted_count += 1;
            }
            continue;
        }

        if is_negatively_cached(item.id, NegativeCacheKind::Metadata) {
            skipped_count += 1;
            continue;
        }

        if matches!(item.kind, MediaKind::Season | MediaKind::Episode) {
            continue;
        }
        // Memory guard (CAR-224): posters, backdrops and logos are decoded here.
        caramel_core::load_guard::wait_turn(caramel_core::load_guard::METADATA).await;

        let item_id = item.id;
        let resolved = match item.kind {
            MediaKind::Movie => resolve_movie_item(db, &resolver, &item).await,
            MediaKind::Series => resolve_series_item(db, &resolver, library, &item).await,
            MediaKind::Season | MediaKind::Episode => continue,
        };

        let Some(meta) = resolved else {
            record_negative_cache(item_id, NegativeCacheKind::Metadata);
            continue;
        };

        if matches!(meta.source, MetadataSource::Fallback)
            && meta.poster_path.is_none()
            && meta.backdrop_path.is_none()
            && meta.logo_path.is_none()
            && meta.credits.is_empty()
            && meta.collection.is_none()
        {
            record_negative_cache(item_id, NegativeCacheKind::Metadata);
            continue;
        }

        let still_missing_tmdb = tmdb_configured
            && meta.tmdb_id.is_none()
            && meta.overview.is_none()
            && meta.imdb_id.is_none();

        let language = resolver.tmdb().map(|c| c.language().to_owned());
        if let Err(err) = persist_resolved_metadata(db, item, meta, language.as_deref()).await {
            warn!(library = %library.name, error = %err, "failed to persist resolved metadata");
        } else {
            enriched_count += 1;
            if still_missing_tmdb {
                record_negative_cache(item_id, NegativeCacheKind::Metadata);
            }
        }
    }

    // Episode images: a second pass over every series, including those skipped above,
    // so libraries enriched before episode images existed get them on their next scan.
    let mut stills_count = 0usize;
    if let Ok(items) = db.list_library_top_level_items(library.id).await {
        for series in items.iter().filter(|i| i.kind == MediaKind::Series) {
            stills_count += enrich_episode_stills(db, &resolver, series).await;
        }
    }

    // Texts in the chosen language: titles fetched in another one get theirs again.
    let translated_count = if tmdb_configured {
        translate_titles(db, &resolver, library).await
    } else {
        0
    };

    // Original languages: titles enriched before they were stored get theirs here (CAR-313).
    let languages_count = if tmdb_configured {
        backfill_original_languages(db, &resolver, library).await
    } else {
        0
    };

    // Other titles: titles enriched before they were stored get theirs here (CAR-349).
    let alt_titled_count = if tmdb_configured {
        backfill_alt_titles(db, &resolver, library).await
    } else {
        0
    };

    // Genres: titles enriched before genres were stored get theirs here.
    let genres_count = backfill_missing_genres(db, &resolver, library).await.added;

    // Title logos cached before they were made readable on the dark hero: once per title.
    let logos_count = upgrade_legacy_logos(db, &resolver, library).await;

    // Posters, backdrops and episode images cached as lossless WebP: rewritten as JPEG, once.
    let photos_count = upgrade_legacy_photos(db, &resolver, library).await;

    // New or rewritten pictures get their blurred preview for the Jellyfin apps (CAR-343).
    crate::blurhash::request_refresh();
    // New files without subtitles may get some, when the owner turned that on (CAR-169).
    crate::auto_subtitles::request_run();

    if enriched_count > 0
        || skipped_count > 0
        || stills_count > 0
        || genres_count > 0
        || logos_count > 0
        || photos_count > 0
        || translated_count > 0
        || languages_count > 0
        || alt_titled_count > 0
    {
        info!(
            library = %library.name,
            enriched = enriched_count,
            skipped = skipped_count,
            release_dates_added = dated_count,
            rating_votes_added = voted_count,
            episode_images = stills_count,
            genres_added = genres_count,
            logos_upgraded = logos_count,
            photos_converted = photos_count,
            texts_translated = translated_count,
            original_languages_added = languages_count,
            other_titles_added = alt_titled_count,
            "metadata enrichment complete"
        );
    }
}

/// Fetches again, in the server's language, the title, overview and tagline of every movie
/// and series of `library` whose texts are in another language. What a `.nfo` next to the
/// title says is kept; an overview TMDB has not translated stays as it was (in English).
/// Pictures are not fetched again. Stops at the first TMDB failure (tried again next scan).
/// Returns how many titles were translated.
async fn translate_titles(db: &Database, resolver: &MetadataResolver, library: &Library) -> usize {
    let Some(client) = resolver.tmdb() else {
        return 0;
    };
    let language = client.language().to_owned();
    let ids = match db
        .list_titles_in_other_language(library.id, &language)
        .await
    {
        Ok(ids) => ids,
        Err(err) => {
            warn!(library = %library.name, error = %err, "failed to list titles to translate");
            return 0;
        }
    };
    let mut translated = 0usize;
    for id in ids {
        let Ok(Some(item)) = db.get_media_item(id).await else {
            continue;
        };
        let Some(tmdb_id) = item.tmdb_id else {
            continue;
        };
        let tv = item.kind == MediaKind::Series;
        let texts = match client.get_texts(tmdb_id, tv).await {
            Ok(texts) => texts,
            Err(err) => {
                warn!(
                    media_id = %item.id,
                    tmdb_id,
                    error = %redact_secrets(&err.to_string()),
                    "TMDB texts lookup failed; the other titles are translated next scan"
                );
                break;
            }
        };
        let nfo = local_nfo(db, library, &item).await;
        let keep_title = nfo.as_ref().is_some_and(|n| n.title.is_some());
        let keep_overview = nfo.as_ref().is_some_and(|n| n.overview.is_some());
        let keep_tagline = nfo.as_ref().is_some_and(|n| n.tagline.is_some());
        let title = Some(texts.title.trim())
            .filter(|t| !t.is_empty() && !keep_title)
            .map(str::to_owned);
        // Like a first enrichment: the sort title is the title, unless the `.nfo` gives one.
        let keep_sort_title = nfo.as_ref().is_some_and(|n| n.sort_title.is_some());
        let sort_title = title.clone().filter(|_| !keep_sort_title);
        let overview = texts.overview.filter(|_| !keep_overview);
        let tagline = texts.tagline.filter(|_| !keep_tagline);
        match db
            .set_title_texts(
                item.id,
                title.as_deref(),
                sort_title.as_deref(),
                overview.as_deref(),
                tagline.as_deref(),
                &language,
            )
            .await
        {
            Ok(()) => translated += 1,
            Err(err) => warn!(media_id = %item.id, error = %err, "failed to save translated texts"),
        }
    }
    translated
}

/// Stores the original language of every movie and series of `library` matched on TMDB before
/// it was kept (`CAR-313`): one TMDB request per title, once. A title TMDB gives no language
/// for, or no longer knows (404), is stored as `""` so it is not asked again. Stops at the first
/// other TMDB failure (tried again next scan). Returns how many titles got one.
async fn backfill_original_languages(
    db: &Database,
    resolver: &MetadataResolver,
    library: &Library,
) -> usize {
    let Some(client) = resolver.tmdb() else {
        return 0;
    };
    let ids = match db.list_titles_without_original_language(library.id).await {
        Ok(ids) => ids,
        Err(err) => {
            warn!(library = %library.name, error = %err, "failed to list titles without an original language");
            return 0;
        }
    };
    let mut added = 0usize;
    for id in ids {
        let Ok(Some(item)) = db.get_media_item(id).await else {
            continue;
        };
        let Some(tmdb_id) = item.tmdb_id else {
            continue;
        };
        let language = match client
            .get_original_language(tmdb_id, item.kind == MediaKind::Series)
            .await
        {
            Ok(language) => language,
            // The title is gone from TMDB: an answer, with no language (like `backfill_genres`).
            Err(CaramelError::NotFound(_)) => None,
            Err(err) => {
                warn!(
                    media_id = %item.id,
                    tmdb_id,
                    error = %redact_secrets(&err.to_string()),
                    "TMDB original language lookup failed; the other titles are looked up next scan"
                );
                break;
            }
        };
        match db
            .set_original_language(item.id, Some(language.as_deref().unwrap_or("")))
            .await
        {
            Ok(()) => added += usize::from(language.is_some()),
            Err(err) => {
                warn!(media_id = %item.id, error = %err, "failed to save the original language")
            }
        }
    }
    added
}

/// The other titles TMDB gives for `item`, without its own title and original title.
fn other_titles(item: &MediaItem, titles: &[String]) -> Vec<String> {
    let own: Vec<String> = [Some(item.title.as_str()), item.original_title.as_deref()]
        .into_iter()
        .flatten()
        .map(str::to_lowercase)
        .collect();
    titles
        .iter()
        .filter(|t| !own.contains(&t.trim().to_lowercase()))
        .cloned()
        .collect()
}

/// Asks TMDB once for the other titles of every movie and series of `library` matched
/// before they were stored (one light request each), for search. A title TMDB no longer has
/// gets none; any other TMDB failure stops the pass (tried again next scan). Returns how
/// many titles were looked up.
async fn backfill_alt_titles(
    db: &Database,
    resolver: &MetadataResolver,
    library: &Library,
) -> usize {
    let Some(client) = resolver.tmdb() else {
        return 0;
    };
    let ids = match db.list_titles_without_alt_titles(library.id).await {
        Ok(ids) => ids,
        Err(err) => {
            warn!(library = %library.name, error = %err, "failed to list titles without other titles");
            return 0;
        }
    };
    let mut done = 0usize;
    for id in ids {
        let Ok(Some(item)) = db.get_media_item(id).await else {
            continue;
        };
        let Some(tmdb_id) = item.tmdb_id else {
            continue;
        };
        let titles = match client
            .get_alt_titles(tmdb_id, item.kind == MediaKind::Series)
            .await
        {
            Ok(titles) => titles,
            // Gone from TMDB: an answer for good, not a failure to retry.
            Err(CaramelError::NotFound(_)) => Vec::new(),
            Err(err) => {
                warn!(
                    media_id = %item.id,
                    tmdb_id,
                    error = %redact_secrets(&err.to_string()),
                    "TMDB other titles lookup failed; the other titles are looked up next scan"
                );
                break;
            }
        };
        match db
            .set_alt_titles(item.id, &other_titles(&item, &titles))
            .await
        {
            Ok(()) => done += 1,
            Err(err) => warn!(media_id = %item.id, error = %err, "failed to save other titles"),
        }
    }
    done
}

/// The `.nfo` of a movie (next to its first file) or a series (in its folder), if any.
async fn local_nfo(
    db: &Database,
    library: &Library,
    item: &MediaItem,
) -> Option<caramel_metadata::NfoMetadata> {
    let (is_movie, target) = match item.kind {
        MediaKind::Movie => (
            true,
            PathBuf::from(
                &db.list_media_files_for_item(item.id)
                    .await
                    .ok()?
                    .first()?
                    .path,
            ),
        ),
        MediaKind::Series => (false, locate_series_dir(db, library, item).await?),
        MediaKind::Season | MediaKind::Episode => return None,
    };
    tokio::task::spawn_blocking(move || {
        let nfo_path = if is_movie {
            find_movie_nfo(&target)
        } else {
            find_series_nfo(&target)
        };
        nfo_path.and_then(|p| parse_nfo_file(&p).ok())
    })
    .await
    .ok()
    .flatten()
}

/// The cached file name behind a stored poster / backdrop path, when it is a photograph
/// cached as lossless WebP by a version older than the JPEG cache.
fn legacy_photo_filename(raw: Option<&str>) -> Option<String> {
    let url = normalize_artwork_url(raw?)?;
    let filename = url.strip_prefix("/api/v1/artwork/")?;
    filename.ends_with(".webp").then(|| filename.to_owned())
}

/// The legacy WebP file name a JPEG photograph may have left behind
/// (`/api/v1/artwork/abc_poster.jpg` → `abc_poster.webp`).
fn leftover_legacy_photo(raw: Option<&str>) -> Option<String> {
    let url = normalize_artwork_url(raw?)?;
    let stem = url.strip_prefix("/api/v1/artwork/")?.strip_suffix(".jpg")?;
    Some(format!("{stem}.webp"))
}

/// Rewrite every poster, backdrop and episode image of the library that is still cached as
/// lossless WebP into a JPEG (5 to 6 times lighter), and point its title to the new file.
/// Nothing is downloaded. The old address keeps working until the new one is saved, and a
/// pass cut short is picked up by the next one. Returns how many images were rewritten.
async fn upgrade_legacy_photos(
    db: &Database,
    resolver: &MetadataResolver,
    library: &Library,
) -> usize {
    let Ok(items) = db.list_library_media_items(library.id).await else {
        return 0;
    };
    let cache = resolver.artwork_cache().clone();
    let mut upgraded = 0usize;
    for mut item in items {
        let legacy = [
            legacy_photo_filename(item.poster_path.as_deref()),
            legacy_photo_filename(item.backdrop_path.as_deref()),
        ];
        if legacy.iter().all(Option::is_none) {
            // Already JPEG. A title whose images were fetched again since may have left its
            // old WebP files behind: nothing points to them any more.
            for path in [item.poster_path.as_deref(), item.backdrop_path.as_deref()] {
                if let Some(leftover) = leftover_legacy_photo(path) {
                    let _ = tokio::fs::remove_file(cache.artwork_dir().join(leftover)).await;
                }
            }
            continue;
        }
        // Memory guard (CAR-224): each image is decoded and encoded again.
        caramel_core::load_guard::wait_turn(caramel_core::load_guard::METADATA).await;
        let mut converted = [None, None];
        for (slot, old_name) in legacy.iter().enumerate() {
            let Some(old_name) = old_name else { continue };
            let worker = cache.clone();
            let name = old_name.clone();
            match tokio::task::spawn_blocking(move || worker.convert_legacy_photo(&name)).await {
                Ok(Ok(new_name)) => converted[slot] = Some(new_name),
                Ok(Err(err)) => {
                    // A missing or unreadable file: the title keeps its address.
                    debug!(media_id = %item.id, file = %old_name, error = %err, "cached artwork not converted to JPEG");
                }
                Err(err) => {
                    warn!(media_id = %item.id, error = %err, "artwork conversion task panicked");
                }
            }
        }
        if converted.iter().all(Option::is_none) {
            continue;
        }
        let [poster, backdrop] = &converted;
        if let Some(name) = poster {
            item.poster_path = Some(format!("/api/v1/artwork/{name}"));
        }
        if let Some(name) = backdrop {
            item.backdrop_path = Some(format!("/api/v1/artwork/{name}"));
        }
        item.updated_at = Utc::now();
        if let Err(err) = db.upsert_media_item(&item).await {
            warn!(media_id = %item.id, error = %err, "failed to save the converted artwork");
            continue;
        }
        for (old_name, new_name) in legacy.iter().zip(&converted) {
            if let (Some(old_name), Some(_)) = (old_name, new_name) {
                // Removed only once no title of this library can still point to it: the
                // address saved above is the new one. Another title sharing the file finds
                // the JPEG already written and moves to it without the legacy file.
                let _ = tokio::fs::remove_file(cache.artwork_dir().join(old_name)).await;
                upgraded += 1;
            }
        }
    }
    upgraded
}

/// File name suffix of title logos cached before they were checked for legibility
/// (now `<id>_logo_v2.webp`, see [`ArtworkKind::Logo`]).
const LEGACY_LOGO_SUFFIX: &str = "_logo.webp";

/// The cached file name of a legacy title logo, from a stored `logo_path`.
fn legacy_logo_filename(raw: &str) -> Option<String> {
    let url = normalize_artwork_url(raw)?;
    let filename = url.strip_prefix("/api/v1/artwork/")?;
    filename
        .ends_with(LEGACY_LOGO_SUFFIX)
        .then(|| filename.to_owned())
}

/// Move every title logo cached under the legacy name to the new one, making it readable
/// on the way: a logo that already reads well is just renamed (no decode-encode, no network);
/// a dark one is replaced by a lighter TMDB logo when there is one, or painted white when
/// it is single-coloured. Each title goes through this once; returns how many were moved.
async fn upgrade_legacy_logos(
    db: &Database,
    resolver: &MetadataResolver,
    library: &Library,
) -> usize {
    let Ok(items) = db.list_library_top_level_items(library.id).await else {
        return 0;
    };
    let artwork_dir = resolver.artwork_cache().artwork_dir().to_path_buf();
    let mut upgraded = 0usize;
    for mut item in items {
        let Some(filename) = item.logo_path.as_deref().and_then(legacy_logo_filename) else {
            continue;
        };
        let old_path = artwork_dir.join(&filename);
        // Memory guard (CAR-224): the logo may be decoded and re-encoded.
        caramel_core::load_guard::wait_turn(caramel_core::load_guard::METADATA).await;
        let Some(new_path) = upgrade_legacy_logo(db, resolver, library, &item, &old_path).await
        else {
            continue;
        };
        let Some(url) = artwork_path_to_url(&new_path) else {
            continue;
        };
        item.logo_path = Some(url);
        item.updated_at = Utc::now();
        if let Err(err) = db.upsert_media_item(&item).await {
            warn!(media_id = %item.id, error = %err, "failed to save the upgraded title logo");
            continue;
        }
        if old_path != new_path {
            let _ = tokio::fs::remove_file(&old_path).await;
        }
        upgraded += 1;
    }
    upgraded
}

async fn upgrade_legacy_logo(
    db: &Database,
    resolver: &MetadataResolver,
    library: &Library,
    item: &MediaItem,
    old_path: &Path,
) -> Option<PathBuf> {
    let cache = resolver.artwork_cache().clone();
    let new_path = cache.artwork_path(item.id, ArtworkKind::Logo);

    // An earlier pass already wrote the new file but was cut short before saving it: just
    // point to it, without asking TMDB again (the caller then removes the legacy file).
    if tokio::fs::try_exists(&new_path).await.unwrap_or(false) {
        return Some(new_path);
    }

    let read_path = old_path.to_path_buf();
    let old_logo = tokio::task::spawn_blocking(move || {
        std::fs::read(&read_path)
            .ok()
            .and_then(|bytes| PreparedLogo::decode(&bytes).ok())
    })
    .await
    .ok()
    .flatten();

    if let Some(logo) = &old_logo
        && !logo.is_dark()
    {
        // Copied, not renamed: the legacy file stays valid until the new URL is saved.
        return match tokio::fs::copy(old_path, &new_path).await {
            Ok(_) => Some(new_path),
            Err(err) => {
                warn!(media_id = %item.id, error = %err, "failed to copy the cached title logo");
                None
            }
        };
    }

    // Dark (or unreadable) logo: look for a better one, local sidecar first.
    let is_movie = item.kind == MediaKind::Movie;
    let media_path = if is_movie {
        db.list_media_files_for_item(item.id)
            .await
            .ok()
            .and_then(|files| files.first().map(|f| PathBuf::from(&f.path)))
    } else {
        locate_series_dir(db, library, item).await
    };
    let local_logo = match media_path {
        Some(path) => tokio::task::spawn_blocking(move || discover_local_artwork(&path).logo)
            .await
            .ok()
            .flatten(),
        None => None,
    };
    if let Some(path) = resolver
        .refresh_logo(item.id, local_logo.as_deref(), item.tmdb_id, is_movie)
        .await
    {
        return Some(path);
    }

    // Nothing better found: keep the old logo, whitened if it is single-coloured.
    let logo = old_logo?;
    let media_id = item.id;
    match tokio::task::spawn_blocking(move || cache.cache_logo(media_id, logo)).await {
        Ok(Ok(path)) => Some(path),
        Ok(Err(err)) => {
            warn!(%media_id, error = %err, "failed to re-cache the title logo");
            None
        }
        Err(err) => {
            warn!(%media_id, error = %err, "title logo re-cache task panicked");
            None
        }
    }
}

/// Give their genres to the titles of every library that were enriched before genres were
/// stored, without a library scan: one TMDB lookup per title, once. Meant to run in the
/// background when the server starts and when the TMDB key changes.
///
/// It does not take the library scan lock, so a scan never waits for it: a title found
/// without genre is only marked as looked up (genres saved meanwhile by a scan are kept).
/// Only one run at a time: a second call waits for the first to end.
pub async fn backfill_genres_for_all_libraries(db: &Database, data_dir: &Path) {
    let _run = genre_backfill_lock().lock().await;
    run_genre_backfill(db, data_dir).await;
}

/// After a TMDB key change: ask again for the titles left without genre, then run the
/// backfill. Waits for a running backfill first, so a run started with the old key cannot
/// mark those titles again behind this one.
pub async fn restart_genre_backfill_after_key_change(db: &Database, data_dir: &Path) {
    let _run = genre_backfill_lock().lock().await;
    if let Err(err) = db.reset_genre_sync_for_items_without_genres().await {
        warn!(error = %err, "failed to reset the genre lookup markers");
    }
    run_genre_backfill(db, data_dir).await;
}

/// After the language of the metadata changed in Settings: the texts of every library, in
/// the new language, one library at a time under its scan lock. A run that comes while
/// another is going waits for it, then finds only what is left.
pub async fn translate_all_libraries(db: &Database, data_dir: &Path) {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    let _run = LOCK
        .get_or_init(|| tokio::sync::Mutex::new(()))
        .lock()
        .await;
    if !is_tmdb_configured(data_dir) {
        return;
    }
    let resolver = match build_metadata_resolver(data_dir) {
        Ok(r) => r,
        Err(err) => {
            warn!(error = %redact_secrets(&err.to_string()), "failed to initialize MetadataResolver; skipping the translation");
            return;
        }
    };
    let libraries = match db.list_libraries().await {
        Ok(list) => list,
        Err(err) => {
            warn!(error = %err, "failed to list libraries for the translation");
            return;
        }
    };
    for library in libraries {
        let lock = caramel_scanner::library_scan_lock(library.id);
        let _guard = lock.lock().await;
        let translated = translate_titles(db, &resolver, &library).await;
        if translated > 0 {
            info!(library = %library.name, translated, "metadata texts translated");
        }
    }
}

/// At start-up: the other titles of every library matched before they were stored
/// (CAR-349), one library at a time under its scan lock. Nothing to do once each title
/// has been looked up.
pub async fn backfill_alt_titles_for_all_libraries(db: &Database, data_dir: &Path) {
    if !is_tmdb_configured(data_dir) {
        return;
    }
    let resolver = match build_metadata_resolver(data_dir) {
        Ok(r) => r,
        Err(err) => {
            warn!(error = %redact_secrets(&err.to_string()), "failed to initialize MetadataResolver; skipping the other titles");
            return;
        }
    };
    let libraries = match db.list_libraries().await {
        Ok(list) => list,
        Err(err) => {
            warn!(error = %err, "failed to list libraries for the other titles");
            return;
        }
    };
    for library in libraries {
        let lock = caramel_scanner::library_scan_lock(library.id);
        let _guard = lock.lock().await;
        let added = backfill_alt_titles(db, &resolver, &library).await;
        if added > 0 {
            info!(library = %library.name, other_titles_added = added, "other titles looked up");
        }
    }
}

/// Serialises the genre backfills of the whole server (not the library scan lock).
fn genre_backfill_lock() -> &'static tokio::sync::Mutex<()> {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

async fn run_genre_backfill(db: &Database, data_dir: &Path) {
    let libraries = match db.list_libraries().await {
        Ok(list) => list,
        Err(err) => {
            warn!(error = %err, "failed to list libraries for the genre backfill");
            return;
        }
    };
    let mut resolver = None;
    for library in libraries {
        match db.count_library_items_without_genre_sync(library.id).await {
            Ok(0) => continue,
            Ok(_) => {}
            Err(err) => {
                warn!(library = %library.name, error = %err, "failed to count titles without genres");
                continue;
            }
        }
        if resolver.is_none() {
            match build_metadata_resolver(data_dir) {
                Ok(r) => resolver = Some(r),
                Err(err) => {
                    warn!(
                        error = %redact_secrets(&err.to_string()),
                        "failed to initialize MetadataResolver; skipping the genre backfill"
                    );
                    return;
                }
            }
        }
        let Some(resolver) = resolver.as_ref() else {
            return;
        };
        let run = backfill_missing_genres(db, resolver, &library).await;
        if run.added > 0 {
            info!(library = %library.name, genres_added = run.added, "genre backfill complete");
        }
        if run.tmdb_unavailable || !tmdb_enabled(data_dir) {
            // TMDB is down, refuses the key or was just turned off: the other libraries
            // would fail the same way.
            return;
        }
    }
}

/// Result of [`backfill_missing_genres`] for one library.
struct GenreBackfillRun {
    /// Titles that got at least one genre.
    added: usize,
    /// The run stopped early because TMDB kept failing or refused the key.
    tmdb_unavailable: bool,
}

/// What [`backfill_genres`] did for one title.
enum GenreLookup {
    /// At least one genre was saved.
    Saved,
    /// Looked up for good, the title has no genre.
    NoGenre,
    /// TMDB refused the API key.
    TmdbRefused,
    /// TMDB could not be reached or answered with an error; retried later.
    TmdbFailed,
    /// Nothing to do, or the result could not be saved.
    Skipped,
}

/// TMDB failures in a row after which a genre backfill gives up until the next start or scan.
const GENRE_BACKFILL_MAX_TMDB_FAILURES: usize = 3;

/// Look up the genres of every movie and series of `library` that never had them looked up.
/// Stops at once when TMDB refuses the key, and after a few failures in a row, so an
/// offline server does not wait on a timeout for every title.
async fn backfill_missing_genres(
    db: &Database,
    resolver: &MetadataResolver,
    library: &Library,
) -> GenreBackfillRun {
    let mut run = GenreBackfillRun {
        added: 0,
        tmdb_unavailable: false,
    };
    let items = match db.list_library_items_without_genre_sync(library.id).await {
        Ok(list) => list,
        Err(err) => {
            warn!(library = %library.name, error = %err, "failed to list titles without genres");
            return run;
        }
    };
    let mut failures_in_a_row = 0usize;
    for item in items {
        if is_negatively_cached(item.id, NegativeCacheKind::Genres) {
            continue;
        }
        match backfill_genres(db, resolver, library, &item).await {
            GenreLookup::Saved => {
                run.added += 1;
                failures_in_a_row = 0;
            }
            GenreLookup::NoGenre | GenreLookup::Skipped => failures_in_a_row = 0,
            GenreLookup::TmdbRefused => {
                run.tmdb_unavailable = true;
            }
            GenreLookup::TmdbFailed => {
                failures_in_a_row += 1;
                run.tmdb_unavailable = failures_in_a_row >= GENRE_BACKFILL_MAX_TMDB_FAILURES;
            }
        }
        if run.tmdb_unavailable {
            warn!(
                library = %library.name,
                "TMDB is unavailable; the genre lookup stops and resumes at the next start or scan"
            );
            break;
        }
    }
    run
}

/// Fill the genres of an already-enriched movie or series, without re-running the whole
/// resolution. Local `.nfo` wins, then TMDB by the stored `tmdb_id`.
///
/// The lookup is remembered for good once it gave an answer, even "no genre": that covers a
/// title with no `tmdb_id` and a server with no TMDB key, which TMDB can never answer (the
/// marker of the titles left without genre is reset when the TMDB key changes). Only a TMDB
/// failure leaves the title to be retried later.
async fn backfill_genres(
    db: &Database,
    resolver: &MetadataResolver,
    library: &Library,
    item: &MediaItem,
) -> GenreLookup {
    let local_target = match item.kind {
        MediaKind::Movie => db
            .list_media_files_for_item(item.id)
            .await
            .ok()
            .and_then(|files| files.first().map(|f| (true, PathBuf::from(&f.path)))),
        MediaKind::Series => locate_series_dir(db, library, item)
            .await
            .map(|dir| (false, dir)),
        MediaKind::Season | MediaKind::Episode => return GenreLookup::Skipped,
    };

    let mut genres = if let Some((is_movie, target_path)) = local_target {
        tokio::task::spawn_blocking(move || {
            let nfo_path = if is_movie {
                find_movie_nfo(&target_path)
            } else {
                find_series_nfo(&target_path)
            };
            nfo_path
                .and_then(|p| parse_nfo_file(&p).ok())
                .map(|nfo| nfo.genres)
                .unwrap_or_default()
        })
        .await
        .unwrap_or_default()
    } else {
        Vec::new()
    };

    if genres.is_empty()
        && let (Some(client), Some(tmdb_id)) = (resolver.tmdb(), item.tmdb_id)
    {
        let fetched = match item.kind {
            MediaKind::Movie => client.get_movie(tmdb_id).await.map(|d| d.genres),
            _ => client.get_tv(tmdb_id).await.map(|d| d.genres),
        };
        match fetched {
            Ok(list) => genres = list,
            // The title is gone from TMDB: an answer, with no genre.
            Err(CaramelError::NotFound(_)) => {}
            Err(err) => {
                warn!(
                    media_id = %item.id,
                    tmdb_id,
                    error = %redact_secrets(&err.to_string()),
                    "TMDB genre lookup failed"
                );
                if matches!(err, CaramelError::Auth(_)) {
                    return GenreLookup::TmdbRefused;
                }
                record_negative_cache(item.id, NegativeCacheKind::Genres);
                return GenreLookup::TmdbFailed;
            }
        }
    }

    let saved = if genres.is_empty() {
        db.mark_genres_looked_up(item.id).await
    } else {
        db.replace_media_genres(item.id, &genres).await
    };
    match saved {
        Ok(()) if genres.is_empty() => GenreLookup::NoGenre,
        Ok(()) => GenreLookup::Saved,
        Err(err) => {
            warn!(media_id = %item.id, error = %err, "failed to save genres");
            GenreLookup::Skipped
        }
    }
}

/// Fill the missing full release date of an already-enriched movie or series, without
/// re-running the whole resolution (no artwork or credits work). Local `.nfo` wins, then
/// TMDB by the stored `tmdb_id`. Returns `true` when a date was saved.
///
/// When every source answered without a date, the item is negatively cached. A TMDB
/// failure caches nothing (the item is retried on a later scan) and turns off
/// `tmdb_reachable`, so the rest of this scan does not wait on TMDB again.
async fn backfill_release_date(
    db: &Database,
    resolver: &MetadataResolver,
    library: &Library,
    mut item: MediaItem,
    tmdb_reachable: &mut bool,
) -> bool {
    let local_target = match item.kind {
        MediaKind::Movie => db
            .list_media_files_for_item(item.id)
            .await
            .ok()
            .and_then(|files| files.first().map(|f| (true, PathBuf::from(&f.path)))),
        MediaKind::Series => locate_series_dir(db, library, &item)
            .await
            .map(|dir| (false, dir)),
        MediaKind::Season | MediaKind::Episode => return false,
    };

    let mut date = if let Some((is_movie, target_path)) = local_target {
        tokio::task::spawn_blocking(move || {
            let nfo_path = if is_movie {
                find_movie_nfo(&target_path)
            } else {
                find_series_nfo(&target_path)
            };
            nfo_path
                .and_then(|p| parse_nfo_file(&p).ok())
                .and_then(|nfo| nfo.release_date)
        })
        .await
        .ok()
        .flatten()
    } else {
        None
    };

    if date.is_none()
        && let (Some(client), Some(tmdb_id)) = (resolver.tmdb(), item.tmdb_id)
    {
        if !*tmdb_reachable {
            // TMDB already failed this scan: keep the item for a later scan.
            return false;
        }
        let lookup = match item.kind {
            MediaKind::Movie => client.get_movie(tmdb_id).await.map(|d| d.release_date),
            _ => client.get_tv(tmdb_id).await.map(|d| d.release_date),
        };
        match tmdb_date_answer(lookup) {
            Ok(found) => date = found,
            Err(err) => {
                *tmdb_reachable = false;
                warn!(
                    media_id = %item.id,
                    tmdb_id,
                    error = %redact_secrets(&err.to_string()),
                    "TMDB release date lookup failed; skipping the rest of the backfill this scan"
                );
                return false;
            }
        }
    }

    let Some(date) = date else {
        record_negative_cache(item.id, NegativeCacheKind::ReleaseDate);
        return false;
    };
    item.release_date = Some(date);
    item.updated_at = Utc::now();
    match db.upsert_media_item(&item).await {
        Ok(()) => true,
        Err(err) => {
            warn!(media_id = %item.id, error = %err, "failed to save release date");
            false
        }
    }
}

/// A TMDB-matched movie or series whose score was stored before vote counts existed.
fn needs_rating_votes(item: &MediaItem) -> bool {
    matches!(item.kind, MediaKind::Movie | MediaKind::Series)
        && item.tmdb_id.is_some()
        && item.rating.is_some()
        && item.rating_votes.is_none()
        && !is_negatively_cached(item.id, NegativeCacheKind::RatingVotes)
}

/// Fetch the TMDB vote count of an already-enriched title, with TMDB's score so both stay
/// in step. A local `.nfo` score wins and gets no TMDB vote count (it is not TMDB's score).
/// Returns `true` when a vote count was saved. Same TMDB failure rule as
/// [`backfill_release_date`].
async fn backfill_rating_votes(
    db: &Database,
    resolver: &MetadataResolver,
    library: &Library,
    item: &MediaItem,
    tmdb_reachable: &mut bool,
) -> bool {
    let Some(tmdb_id) = item.tmdb_id else {
        return false;
    };
    let local_target = match item.kind {
        MediaKind::Movie => db
            .list_media_files_for_item(item.id)
            .await
            .ok()
            .and_then(|files| files.first().map(|f| (true, PathBuf::from(&f.path)))),
        MediaKind::Series => locate_series_dir(db, library, item)
            .await
            .map(|dir| (false, dir)),
        MediaKind::Season | MediaKind::Episode => return false,
    };
    let nfo_rating = if let Some((is_movie, target_path)) = local_target {
        tokio::task::spawn_blocking(move || {
            let nfo_path = if is_movie {
                find_movie_nfo(&target_path)
            } else {
                find_series_nfo(&target_path)
            };
            nfo_path
                .and_then(|p| parse_nfo_file(&p).ok())
                .and_then(|nfo| nfo.rating)
        })
        .await
        .ok()
        .flatten()
    } else {
        None
    };
    if nfo_rating.is_some() {
        record_negative_cache(item.id, NegativeCacheKind::RatingVotes);
        return false;
    }
    let Some(client) = resolver.tmdb() else {
        return false;
    };
    if !*tmdb_reachable {
        return false;
    }
    let lookup = match item.kind {
        MediaKind::Movie => client
            .get_movie(tmdb_id)
            .await
            .map(|d| d.rating.zip(d.rating_votes)),
        _ => client
            .get_tv(tmdb_id)
            .await
            .map(|d| d.rating.zip(d.rating_votes)),
    };
    let Some((rating, votes)) = (match tmdb_date_answer(lookup.map(Some)) {
        Ok(found) => found.flatten(),
        Err(err) => {
            *tmdb_reachable = false;
            warn!(
                media_id = %item.id,
                tmdb_id,
                error = %redact_secrets(&err.to_string()),
                "TMDB vote count lookup failed; skipping the rest of the backfill this scan"
            );
            return false;
        }
    }) else {
        record_negative_cache(item.id, NegativeCacheKind::RatingVotes);
        return false;
    };
    match db.set_tmdb_rating(item.id, rating, votes).await {
        Ok(()) => true,
        Err(err) => {
            warn!(media_id = %item.id, error = %err, "failed to save vote count");
            false
        }
    }
}

/// At startup: fetch the TMDB vote count of every title enriched before vote counts were
/// stored, so an update shows « on TMDB · N votes » without waiting for the next scan.
/// Stops at the first TMDB failure; the next scan or start picks up the rest.
pub async fn backfill_rating_votes_for_all_libraries(db: &Database, data_dir: &Path) {
    if !tmdb_enabled(data_dir) || !is_tmdb_configured(data_dir) {
        return;
    }
    let Ok(libraries) = db.list_libraries().await else {
        return;
    };
    let mut resolver = None;
    let mut tmdb_reachable = true;
    let mut added = 0usize;
    for library in libraries {
        let items = match db.list_library_top_level_items(library.id).await {
            Ok(list) => list,
            Err(err) => {
                warn!(library = %library.name, error = %err, "failed to list titles for the vote count backfill");
                continue;
            }
        };
        for item in items.iter().filter(|i| needs_rating_votes(i)) {
            if resolver.is_none() {
                match build_metadata_resolver(data_dir) {
                    Ok(r) => resolver = Some(r),
                    Err(err) => {
                        warn!(
                            error = %redact_secrets(&err.to_string()),
                            "failed to initialize MetadataResolver; skipping the vote count backfill"
                        );
                        return;
                    }
                }
            }
            let Some(resolver) = resolver.as_ref() else {
                return;
            };
            if backfill_rating_votes(db, resolver, &library, item, &mut tmdb_reachable).await {
                added += 1;
            }
            if !tmdb_reachable {
                break;
            }
        }
        if !tmdb_reachable {
            break;
        }
    }
    if added > 0 {
        info!(rating_votes_added = added, "vote count backfill complete");
    }
}

/// Sort a TMDB release-date lookup into an answer (`Ok`, possibly without a date) or a
/// failure that means TMDB is unreachable for now (`Err`). A 404 (title removed from TMDB,
/// wrong id) is an answer without a date: it must not stop the backfill of later titles.
fn tmdb_date_answer<T>(lookup: CaramelResult<Option<T>>) -> CaramelResult<Option<T>> {
    match lookup {
        Err(CaramelError::NotFound(_)) => Ok(None),
        other => other,
    }
}

/// Give each episode of `series` its own image (local `<episode>-thumb.*`, else the TMDB
/// still). Indexes each season directory once off the Tokio async executor and skips
/// negatively-cached episodes without local thumbnails so repeat scans stay O(E).
/// Returns how many episodes received an image.
async fn enrich_episode_stills(
    db: &Database,
    resolver: &MetadataResolver,
    series: &MediaItem,
) -> usize {
    struct EpisodeCandidate {
        item: MediaItem,
        file_path: PathBuf,
    }

    let Ok(seasons) = db.list_child_media_items(series.id).await else {
        return 0;
    };

    let tmdb_configured = resolver.tmdb().is_some();
    let mut updated = 0usize;
    for season in seasons {
        let Ok(episodes) = db.list_child_media_items(season.id).await else {
            continue;
        };

        let mut candidates = Vec::new();
        for ep in episodes {
            if ep.kind != MediaKind::Episode {
                continue;
            }
            let Ok(files) = db.list_media_files_for_item(ep.id).await else {
                continue;
            };
            if let Some(file) = files.first() {
                candidates.push(EpisodeCandidate {
                    item: ep,
                    file_path: PathBuf::from(&file.path),
                });
            }
        }
        if candidates.is_empty() {
            continue;
        }

        // Index each distinct season directory ONCE in a blocking worker and check
        // whether each episode has a local `<episode>-thumb.*` (or a newer one than cached).
        let check_inputs: Vec<(Uuid, PathBuf, bool)> = candidates
            .iter()
            .map(|c| {
                (
                    c.item.id,
                    c.file_path.clone(),
                    c.item.backdrop_path.is_some(),
                )
            })
            .collect();
        let artwork_cache = resolver.artwork_cache().clone();
        let local_flags: Vec<(bool, bool)> = match tokio::task::spawn_blocking(move || {
            let mut dir_cache: HashMap<PathBuf, HashMap<String, PathBuf>> = HashMap::new();
            check_inputs
                .into_iter()
                .map(|(ep_id, file_path, has_backdrop)| {
                    let thumb = file_path.parent().and_then(|parent| {
                        let entries = dir_cache
                            .entry(parent.to_path_buf())
                            .or_insert_with(|| index_directory_files(parent));
                        discover_episode_thumb_in_dir(entries, &file_path)
                    });
                    let Some(thumb) = thumb else {
                        return (false, false);
                    };
                    if !has_backdrop {
                        return (true, true);
                    }
                    let cached = artwork_cache.artwork_path(ep_id, ArtworkKind::Still);
                    let modified = |p: &Path| fs::metadata(p).and_then(|m| m.modified()).ok();
                    let is_newer = match (modified(&thumb), modified(&cached)) {
                        (Some(local), Some(cached)) => local > cached,
                        _ => true,
                    };
                    (true, is_newer)
                })
                .collect()
        })
        .await
        {
            Ok(flags) => flags,
            Err(err) => {
                warn!(series = %series.title, error = %err, "episode thumbnail check task panicked");
                continue;
            }
        };

        let mut pending: Vec<MediaItem> = Vec::new();
        let mut wanted: Vec<(Uuid, i32, PathBuf)> = Vec::new();
        for (candidate, (has_local_thumb, local_needs_update)) in
            candidates.into_iter().zip(local_flags)
        {
            let needs_resolve = if candidate.item.backdrop_path.is_some() {
                local_needs_update
            } else if has_local_thumb {
                true
            } else {
                tmdb_configured
                    && series.tmdb_id.is_some()
                    && !is_negatively_cached(candidate.item.id, NegativeCacheKind::EpisodeStill)
            };
            if !needs_resolve {
                continue;
            }
            let Some(number) = candidate.item.episode_number else {
                continue;
            };
            wanted.push((candidate.item.id, number, candidate.file_path));
            pending.push(candidate.item);
        }
        if wanted.is_empty() {
            continue;
        }

        // Memory guard (CAR-224): a season of episode images is downloaded and decoded here.
        caramel_core::load_guard::wait_turn(caramel_core::load_guard::METADATA).await;
        let season_number = season
            .season_number
            .or_else(|| pending.first().and_then(|ep| ep.season_number))
            .unwrap_or(1);
        let stills = resolver
            .resolve_episode_stills(series.tmdb_id, season_number, &wanted)
            .await;

        let resolved_ids: HashSet<Uuid> = stills.iter().map(|(id, _)| *id).collect();
        for (media_id, _, _) in &wanted {
            if !resolved_ids.contains(media_id) {
                record_negative_cache(*media_id, NegativeCacheKind::EpisodeStill);
            }
        }

        for (media_id, path) in stills {
            let Some(url) = artwork_path_to_url(&path) else {
                continue;
            };
            let Some(mut ep) = pending.iter().find(|ep| ep.id == media_id).cloned() else {
                continue;
            };
            ep.backdrop_path = Some(url);
            ep.updated_at = Utc::now();
            match db.upsert_media_item(&ep).await {
                Ok(()) => updated += 1,
                Err(err) => {
                    warn!(media_id = %ep.id, error = %err, "failed to save episode image");
                }
            }
        }
    }
    updated
}

async fn resolve_movie_item(
    db: &Database,
    resolver: &MetadataResolver,
    item: &MediaItem,
) -> Option<ResolvedMetadata> {
    let files = match db.list_media_files_for_item(item.id).await {
        Ok(f) => f,
        Err(err) => {
            warn!(media_id = %item.id, error = %err, "failed to load media files for metadata");
            return None;
        }
    };
    let primary_file = files.first()?;

    match resolver
        .resolve_movie(
            item.id,
            Path::new(&primary_file.path),
            &item.title,
            item.year,
        )
        .await
    {
        Ok(meta) => Some(meta),
        Err(err) => {
            warn!(
                media_id = %item.id,
                title = %item.title,
                error = %redact_secrets(&err.to_string()),
                "movie metadata resolution failed"
            );
            None
        }
    }
}

async fn resolve_series_item(
    db: &Database,
    resolver: &MetadataResolver,
    library: &Library,
    item: &MediaItem,
) -> Option<ResolvedMetadata> {
    let series_dir = locate_series_dir(db, library, item).await?;

    match resolver
        .resolve_series(item.id, &series_dir, &item.title, item.year)
        .await
    {
        Ok(meta) => Some(meta),
        Err(err) => {
            warn!(
                media_id = %item.id,
                title = %item.title,
                error = %redact_secrets(&err.to_string()),
                "series metadata resolution failed"
            );
            None
        }
    }
}

async fn locate_series_dir(
    db: &Database,
    library: &Library,
    series: &MediaItem,
) -> Option<PathBuf> {
    let root = Path::new(&library.root_path);

    if let Ok(seasons) = db.list_child_media_items(series.id).await {
        for season in seasons {
            if let Ok(episodes) = db.list_child_media_items(season.id).await {
                for ep in episodes {
                    if let Ok(files) = db.list_media_files_for_item(ep.id).await
                        && let Some(first) = files.first()
                    {
                        let file_path = Path::new(&first.path);
                        if let Ok(rel) = file_path.strip_prefix(root)
                            && let Some(first_comp) = rel.components().next()
                        {
                            let candidate = root.join(first_comp.as_os_str());
                            if tokio::fs::metadata(&candidate)
                                .await
                                .is_ok_and(|m| m.is_dir())
                            {
                                return Some(candidate);
                            }
                        }
                        if let Some(parent) = file_path.parent() {
                            return Some(parent.to_path_buf());
                        }
                    }
                }
            }
        }
    }

    let fallback = root.join(&series.title);
    if tokio::fs::metadata(&fallback)
        .await
        .is_ok_and(|m| m.is_dir())
    {
        Some(fallback)
    } else {
        None
    }
}

async fn persist_resolved_metadata(
    db: &Database,
    mut item: MediaItem,
    resolved: ResolvedMetadata,
    language: Option<&str>,
) -> CaramelResult<()> {
    item.title = resolved.title.clone();
    item.sort_title = resolved.sort_title.clone();
    if resolved.original_title.is_some() {
        item.original_title = resolved.original_title.clone();
    }
    if resolved.year.is_some() {
        item.year = resolved.year;
    }
    if resolved.release_date.is_some() {
        item.release_date = resolved.release_date.clone();
    }
    if resolved.overview.is_some() {
        item.overview = resolved.overview.clone();
    }
    if resolved.tagline.is_some() {
        item.tagline = resolved.tagline.clone();
    }
    if resolved.runtime_seconds.is_some() {
        item.runtime_seconds = resolved.runtime_seconds;
    }
    if resolved.rating.is_some() {
        item.rating = resolved.rating;
        // Votes follow the rating they belong to: a `.nfo` rating clears a stale TMDB count.
        item.rating_votes = resolved.rating_votes;
    }
    if resolved.tmdb_id.is_some() {
        item.tmdb_id = resolved.tmdb_id;
    }
    if resolved.imdb_id.is_some() {
        item.imdb_id = resolved.imdb_id.clone();
    }
    if let Some(poster_url) = resolved
        .poster_path
        .as_deref()
        .and_then(artwork_path_to_url)
    {
        item.poster_path = Some(poster_url);
    }
    if let Some(backdrop_url) = resolved
        .backdrop_path
        .as_deref()
        .and_then(artwork_path_to_url)
    {
        item.backdrop_path = Some(backdrop_url);
    }
    if let Some(logo_url) = resolved.logo_path.as_deref().and_then(artwork_path_to_url) {
        item.logo_path = Some(logo_url);
    }
    item.updated_at = Utc::now();

    db.upsert_media_item(&item).await?;
    // Not worth losing the cast and the collection below: the backfill tries it again.
    if let Some(language) = resolved.original_language.as_deref()
        && let Err(err) = db.set_original_language(item.id, Some(language)).await
    {
        warn!(media_id = %item.id, error = %err, "failed to save the original language");
    }

    // A re-enriched title gets a `_logo_v2` file: its pre-v2 logo is now unused.
    if let Some(logo) = resolved.logo_path.as_deref()
        && let Some(dir) = logo.parent()
    {
        let _ = tokio::fs::remove_file(dir.join(format!("{}_logo.webp", item.id))).await;
    }

    // Genres are final once TMDB has answered; a local-only title is looked up again later
    // (see `backfill_genres`), for instance after a TMDB key is added.
    let tmdb_answered = matches!(
        resolved.source,
        MetadataSource::TmdbOnly | MetadataSource::Merged
    );
    if tmdb_answered && let Some(language) = language {
        db.set_metadata_language(item.id, language).await?;
    }
    if !resolved.genres.is_empty() || tmdb_answered {
        db.replace_media_genres(item.id, &resolved.genres).await?;
    } else {
        // The title may just have got its TMDB id from a local `.nfo`: ask again.
        db.clear_genre_sync_if_no_genres(item.id).await?;
    }

    if !resolved.credits.is_empty() {
        let credits = resolved.to_person_credits(item.id);
        db.replace_media_credits(item.id, &credits).await?;
    }

    // Other titles for search (CAR-349): only TMDB knows them.
    if tmdb_answered {
        let others = other_titles(&item, &resolved.alt_titles);
        db.set_alt_titles(item.id, &others).await?;
    }

    if let Some(col) = resolved.collection {
        let collection = db
            .upsert_collection(
                &col.name,
                col.overview.as_deref(),
                col.poster_path.as_deref(),
            )
            .await?;
        db.add_item_to_collection(collection.id, item.id, 0).await?;
    }

    Ok(())
}

#[cfg(test)]
#[path = "metadata_tmdb_tests.rs"]
mod tmdb_flow_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tmdb_404_is_an_answer_without_date_but_other_errors_mean_unreachable() {
        let not_found: CaramelResult<Option<String>> =
            Err(CaramelError::NotFound("tmdb 404".into()));
        assert!(matches!(tmdb_date_answer(not_found), Ok(None)));

        let found: CaramelResult<Option<String>> = Ok(Some("2010-09-25".into()));
        assert_eq!(
            tmdb_date_answer(found).unwrap().as_deref(),
            Some("2010-09-25")
        );

        let network: CaramelResult<Option<String>> = Err(CaramelError::Internal(
            "TMDB request failed: timeout".into(),
        ));
        assert!(tmdb_date_answer(network).is_err());
    }
    use uuid::Uuid;

    #[test]
    fn person_photo_names_round_trip() {
        let name = person_photo_filename("/kU3B75TyRiCgE270EyZnHjfivoq.jpg").unwrap();
        assert_eq!(name, "person_kU3B75TyRiCgE270EyZnHjfivoq_jpg.jpg");
        assert!(is_valid_artwork_filename(&name));
        assert_eq!(
            person_photo_tmdb_path(&name).as_deref(),
            Some("/kU3B75TyRiCgE270EyZnHjfivoq.jpg")
        );
        assert_eq!(
            person_photo_filename("https://image.tmdb.org/t/p/original/abc123.png").as_deref(),
            Some("person_abc123_png.jpg")
        );
        assert_eq!(
            person_photo_url(Some("/abc123.jpg")).as_deref(),
            Some("/api/v1/artwork/person_abc123_jpg.jpg")
        );
        // The same photo as an older version cached it, to convert instead of downloading.
        assert_eq!(
            legacy_person_photo_filename("person_abc123_jpg.jpg").as_deref(),
            Some("person_abc123_jpg.webp")
        );
        assert!(legacy_person_photo_filename("abc_poster.jpg").is_none());
    }

    #[test]
    fn person_photo_rejects_foreign_or_unsafe_paths() {
        for raw in [
            "",
            "/",
            "/../etc/passwd.jpg",
            "/a/b.jpg",
            "/abc.gif",
            "/abc-def.jpg",
            "/abc.JPG",
            "https://example.com/t/p/w185/abc.jpg",
            "/home/me/actor.jpg",
            "actor.jpg",
        ] {
            assert!(
                person_photo_filename(raw).is_none(),
                "{raw:?} should be rejected"
            );
        }
        for name in [
            "person_abc_gif.jpg",
            "person__jpg.jpg",
            "person_a-b_jpg.jpg",
            "dune_poster.jpg",
            "person_abc_jpg.png",
            "person_abc_jpg.webp",
        ] {
            assert!(
                person_photo_tmdb_path(name).is_none(),
                "{name:?} should be rejected"
            );
        }
        assert!(person_photo_url(None).is_none());
    }

    #[test]
    fn own_tmdb_key_wins_over_every_other_source() {
        let tmp = tempfile::TempDir::new().expect("tmp");
        assert!(save_tmdb_api_key(tmp.path(), "  my-own-key  ").expect("save"));
        assert_eq!(
            resolve_tmdb_api_key(tmp.path()),
            Some(("my-own-key".to_owned(), TmdbKeySource::Own))
        );
        assert_eq!(tmdb_key_source(tmp.path()), TmdbKeySource::Own);
    }

    #[test]
    fn clearing_own_tmdb_key_falls_back_to_environment_or_built_in_key() {
        let tmp = tempfile::TempDir::new().expect("tmp");
        save_tmdb_api_key(tmp.path(), "my-own-key").expect("save");
        let still_configured = save_tmdb_api_key(tmp.path(), "").expect("clear");

        let env_key = ["CARAMEL_TMDB_API_KEY", "TMDB_API_KEY"]
            .iter()
            .find_map(|var| std::env::var(var).ok().filter(|v| !v.trim().is_empty()));
        let expected = if env_key.is_some() {
            TmdbKeySource::Environment
        } else if builtin_tmdb_api_key().is_some() {
            TmdbKeySource::BuiltIn
        } else {
            TmdbKeySource::None
        };
        assert_eq!(tmdb_key_source(tmp.path()), expected);
        assert_eq!(still_configured, expected != TmdbKeySource::None);
    }

    #[test]
    fn turning_tmdb_off_hides_every_key_until_turned_back_on() {
        let tmp = tempfile::tempdir().unwrap();
        save_tmdb_api_key(tmp.path(), "own-key").unwrap();
        assert!(tmdb_enabled(tmp.path()));

        set_tmdb_enabled(tmp.path(), false).unwrap();
        assert!(!tmdb_enabled(tmp.path()));
        assert_eq!(resolve_tmdb_api_key(tmp.path()), None);
        assert!(!is_tmdb_configured(tmp.path()));
        assert_eq!(tmdb_key_source(tmp.path()), TmdbKeySource::Disabled);
        // No client at all: nothing can reach TMDB, built-in key included.
        assert!(
            build_metadata_resolver(tmp.path())
                .unwrap()
                .tmdb()
                .is_none()
        );

        // The key the person saved is kept for when they turn TMDB back on.
        set_tmdb_enabled(tmp.path(), true).unwrap();
        assert_eq!(
            resolve_tmdb_api_key(tmp.path()),
            Some(("own-key".to_owned(), TmdbKeySource::Own))
        );
    }

    #[test]
    fn redacts_tmdb_api_key_from_error_urls() {
        let raw = "error sending request for url (https://api.themoviedb.org/3/search/movie?api_key=super_secret_123&query=Dune)";
        let redacted = redact_secrets(raw);
        assert!(!redacted.contains("super_secret_123"));
        assert!(redacted.contains("api_key=[REDACTED]&query=Dune"));
    }

    #[test]
    fn has_existing_metadata_allows_tmdb_enrichment_for_artwork_only_items() {
        let now = Utc::now();
        let artwork_only = MediaItem {
            id: Uuid::new_v4(),
            library_id: Uuid::new_v4(),
            parent_id: None,
            kind: MediaKind::Movie,
            title: "Dune".to_owned(),
            sort_title: "Dune".to_owned(),
            original_title: None,
            year: Some(2021),
            season_number: None,
            episode_number: None,
            overview: None,
            tagline: None,
            runtime_seconds: None,
            rating: None,
            rating_votes: None,
            tmdb_id: None,
            imdb_id: None,
            poster_path: Some("/api/v1/artwork/abc_poster.webp".to_owned()),
            backdrop_path: None,
            logo_path: None,
            release_date: None,
            added_at: now,
            updated_at: now,
        };
        assert!(has_existing_metadata(&artwork_only, false));
        assert!(!has_existing_metadata(&artwork_only, true));
    }

    #[test]
    fn only_tmdb_matched_titles_with_a_score_and_no_votes_need_a_vote_count() {
        let now = Utc::now();
        let base = MediaItem {
            id: Uuid::new_v4(),
            library_id: Uuid::new_v4(),
            parent_id: None,
            kind: MediaKind::Series,
            title: "Spider-Noir".to_owned(),
            sort_title: "Spider-Noir".to_owned(),
            original_title: None,
            year: Some(2026),
            season_number: None,
            episode_number: None,
            overview: None,
            tagline: None,
            runtime_seconds: None,
            rating: Some(8.267),
            rating_votes: None,
            tmdb_id: Some(1),
            imdb_id: None,
            poster_path: None,
            backdrop_path: None,
            logo_path: None,
            release_date: None,
            added_at: now,
            updated_at: now,
        };
        assert!(needs_rating_votes(&base));
        assert!(!needs_rating_votes(&MediaItem {
            rating_votes: Some(120),
            ..base.clone()
        }));
        assert!(!needs_rating_votes(&MediaItem {
            rating: None,
            ..base.clone()
        }));
        assert!(!needs_rating_votes(&MediaItem {
            tmdb_id: None,
            ..base.clone()
        }));
        assert!(!needs_rating_votes(&MediaItem {
            kind: MediaKind::Episode,
            ..base.clone()
        }));
        // A local .nfo score was already checked: not asked again until the cache expires.
        record_negative_cache(base.id, NegativeCacheKind::RatingVotes);
        assert!(!needs_rating_votes(&base));
    }

    #[test]
    fn negative_cache_tracks_kinds_and_clears_on_tmdb_key_change() {
        let id = Uuid::new_v4();
        assert!(!is_negatively_cached(id, NegativeCacheKind::Metadata));
        assert!(!is_negatively_cached(id, NegativeCacheKind::ReleaseDate));
        assert!(!is_negatively_cached(id, NegativeCacheKind::EpisodeStill));

        record_negative_cache(id, NegativeCacheKind::Metadata);
        assert!(is_negatively_cached(id, NegativeCacheKind::Metadata));
        assert!(!is_negatively_cached(id, NegativeCacheKind::ReleaseDate));

        record_negative_cache(id, NegativeCacheKind::EpisodeStill);
        assert!(is_negatively_cached(id, NegativeCacheKind::EpisodeStill));

        clear_metadata_negative_cache();
        assert!(!is_negatively_cached(id, NegativeCacheKind::Metadata));
        assert!(!is_negatively_cached(id, NegativeCacheKind::EpisodeStill));
    }

    /// Write a 200×60 transparent logo with a block of `ink` as WebP at `path`.
    fn write_logo_webp(path: &Path, ink: [u8; 4]) {
        let mut img = image::RgbaImage::from_pixel(200, 60, image::Rgba([0, 0, 0, 0]));
        for y in 15..45 {
            for x in 40..160 {
                img.put_pixel(x, y, image::Rgba(ink));
            }
        }
        img.save_with_format(path, image::ImageFormat::WebP)
            .expect("write logo");
    }

    fn centre_pixel(path: &Path) -> [u8; 4] {
        let img = image::open(path).expect("decode logo").to_rgba8();
        img.get_pixel(100, 30).0
    }

    #[test]
    fn legacy_logo_names_are_recognised() {
        let id = Uuid::new_v4();
        assert_eq!(
            legacy_logo_filename(&format!("/api/v1/artwork/{id}_logo.webp")),
            Some(format!("{id}_logo.webp"))
        );
        assert!(legacy_logo_filename(&format!("/api/v1/artwork/{id}_logo_v2.webp")).is_none());
        assert!(legacy_logo_filename(&format!("/api/v1/artwork/{id}_poster.webp")).is_none());
        assert!(legacy_logo_filename("/api/v1/artwork/../x_logo.webp").is_none());
    }

    #[tokio::test]
    async fn legacy_logos_are_renamed_or_whitened_once() {
        let tmp = tempfile::TempDir::new().expect("tmp");
        let db = Database::connect_in_memory().await.expect("db");
        let library = db
            .create_library(
                "Films",
                caramel_core::LibraryKind::Movies,
                tmp.path().to_str().expect("utf-8 path"),
            )
            .await
            .expect("library");
        let resolver = MetadataResolver::new(tmp.path().join("cache"), None);
        let artwork_dir = resolver.artwork_cache().artwork_dir().to_path_buf();
        fs::create_dir_all(&artwork_dir).expect("artwork dir");

        let now = Utc::now();
        let movie = |title: &str| MediaItem {
            id: Uuid::new_v4(),
            library_id: library.id,
            parent_id: None,
            kind: MediaKind::Movie,
            title: title.to_owned(),
            sort_title: title.to_owned(),
            original_title: None,
            year: Some(2007),
            season_number: None,
            episode_number: None,
            overview: None,
            tagline: None,
            runtime_seconds: None,
            rating: None,
            rating_votes: None,
            tmdb_id: None,
            imdb_id: None,
            poster_path: None,
            backdrop_path: None,
            logo_path: None,
            release_date: None,
            added_at: now,
            updated_at: now,
        };
        let mut black = movie("Caramel");
        let mut gold = movie("Dune");
        for (item, ink) in [
            (&mut black, [5, 5, 5, 255]),
            (&mut gold, [230, 180, 40, 255]),
        ] {
            let name = format!("{}_logo.webp", item.id);
            write_logo_webp(&artwork_dir.join(&name), ink);
            item.logo_path = Some(format!("/api/v1/artwork/{name}"));
            db.upsert_media_item(item).await.expect("save item");
        }

        assert_eq!(upgrade_legacy_logos(&db, &resolver, &library).await, 2);

        for (item, expected) in [(&black, [255, 255, 255, 255]), (&gold, [230, 180, 40, 255])] {
            let saved = db
                .get_media_item(item.id)
                .await
                .expect("load")
                .expect("item");
            let url = saved.logo_path.expect("logo kept");
            assert_eq!(url, format!("/api/v1/artwork/{}_logo_v2.webp", item.id));
            let new_file = artwork_dir.join(format!("{}_logo_v2.webp", item.id));
            assert_eq!(centre_pixel(&new_file), expected);
            assert!(!artwork_dir.join(format!("{}_logo.webp", item.id)).exists());
            assert!(saved.updated_at > now);
        }

        // Already upgraded: nothing left to do on the next scan.
        assert_eq!(upgrade_legacy_logos(&db, &resolver, &library).await, 0);

        // New file written but the database still names the old one (interrupted pass):
        // the item is pointed at the new file, its logo is not lost.
        let mut stale = db
            .get_media_item(black.id)
            .await
            .expect("load")
            .expect("item");
        stale.logo_path = Some(format!("/api/v1/artwork/{}_logo.webp", black.id));
        db.upsert_media_item(&stale).await.expect("save");
        assert_eq!(upgrade_legacy_logos(&db, &resolver, &library).await, 1);
        let saved = db
            .get_media_item(black.id)
            .await
            .expect("load")
            .expect("item");
        assert_eq!(
            saved.logo_path.as_deref(),
            Some(format!("/api/v1/artwork/{}_logo_v2.webp", black.id).as_str())
        );
    }

    #[tokio::test]
    async fn photographs_cached_as_webp_become_jpeg_once() {
        let tmp = tempfile::TempDir::new().expect("tmp");
        let db = Database::connect_in_memory().await.expect("db");
        let library = db
            .create_library(
                "Films",
                caramel_core::LibraryKind::Movies,
                tmp.path().to_str().expect("utf-8 path"),
            )
            .await
            .expect("library");
        let resolver = MetadataResolver::new(tmp.path().join("cache"), None);
        let artwork_dir = resolver.artwork_cache().artwork_dir().to_path_buf();
        fs::create_dir_all(&artwork_dir).expect("artwork dir");

        // Like a photograph (soft shapes, a little grain), as an older version cached it:
        // lossless WebP.
        let write_webp = |name: &str, width: u32, height: u32| {
            let picture = image::RgbImage::from_fn(width, height, |x, y| {
                let grain = (x.wrapping_mul(2_654_435_761) ^ y.wrapping_mul(40_503)) >> 29;
                let shade = |v: u32| (v + grain).min(255) as u8;
                image::Rgb([shade(x / 3), shade(y / 3), shade((x + y) / 5)])
            });
            let mut out = std::io::Cursor::new(Vec::new());
            image::DynamicImage::ImageRgb8(picture)
                .write_to(&mut out, image::ImageFormat::WebP)
                .expect("encode");
            fs::write(artwork_dir.join(name), out.into_inner()).expect("write");
        };
        let now = Utc::now();
        let movie = |title: &str| MediaItem {
            id: Uuid::new_v4(),
            library_id: library.id,
            parent_id: None,
            kind: MediaKind::Movie,
            title: title.to_owned(),
            sort_title: title.to_owned(),
            original_title: None,
            year: Some(2007),
            season_number: None,
            episode_number: None,
            overview: None,
            tagline: None,
            runtime_seconds: None,
            rating: None,
            rating_votes: None,
            tmdb_id: None,
            imdb_id: None,
            poster_path: None,
            backdrop_path: None,
            logo_path: None,
            release_date: None,
            added_at: now,
            updated_at: now,
        };
        let url = |name: &str| format!("/api/v1/artwork/{name}");

        // An old title: poster, backdrop and logo all cached as WebP.
        let mut old = movie("Caramel");
        let (poster, backdrop, logo) = (
            format!("{}_poster.webp", old.id),
            format!("{}_backdrop.webp", old.id),
            format!("{}_logo_v2.webp", old.id),
        );
        write_webp(&poster, 300, 450);
        write_webp(&backdrop, 640, 360);
        write_webp(&logo, 200, 80);
        old.poster_path = Some(url(&poster));
        old.backdrop_path = Some(url(&backdrop));
        old.logo_path = Some(url(&logo));
        db.upsert_media_item(&old).await.expect("save");
        // A title whose poster file was lost: left as it is, the others still convert.
        let mut lost = movie("Lost");
        lost.poster_path = Some(url(&format!("{}_poster.webp", lost.id)));
        db.upsert_media_item(&lost).await.expect("save");
        // A title already in the new format, with the WebP it replaced still on disk.
        let mut fresh = movie("Fresh");
        let leftover = format!("{}_poster.webp", fresh.id);
        write_webp(&leftover, 60, 90);
        fs::write(
            artwork_dir.join(format!("{}_poster.jpg", fresh.id)),
            b"jpeg",
        )
        .expect("write");
        fresh.poster_path = Some(url(&format!("{}_poster.jpg", fresh.id)));
        db.upsert_media_item(&fresh).await.expect("save");

        let webp_size = fs::metadata(artwork_dir.join(&poster))
            .expect("poster")
            .len();
        assert_eq!(upgrade_legacy_photos(&db, &resolver, &library).await, 2);

        let saved = db
            .get_media_item(old.id)
            .await
            .expect("load")
            .expect("item");
        let new_poster = format!("{}_poster.jpg", old.id);
        let new_backdrop = format!("{}_backdrop.jpg", old.id);
        assert_eq!(saved.poster_path, Some(url(&new_poster)));
        assert_eq!(saved.backdrop_path, Some(url(&new_backdrop)));
        assert_eq!(saved.logo_path, Some(url(&logo)), "a logo stays WebP");
        assert!(saved.updated_at > now, "apps are told the image changed");
        assert!(artwork_dir.join(&logo).is_file());
        assert!(!artwork_dir.join(&poster).exists());
        assert!(!artwork_dir.join(&backdrop).exists());
        // Same picture size, a real JPEG, and lighter.
        let bytes = fs::read(artwork_dir.join(&new_poster)).expect("new poster");
        assert_eq!(bytes[..3], [0xFF, 0xD8, 0xFF]);
        let decoded = image::load_from_memory(&bytes).expect("decodes");
        assert_eq!((decoded.width(), decoded.height()), (300, 450));
        assert!((bytes.len() as u64) < webp_size);

        let saved = db
            .get_media_item(lost.id)
            .await
            .expect("load")
            .expect("item");
        assert_eq!(saved.poster_path, lost.poster_path);
        assert!(
            !artwork_dir.join(&leftover).exists(),
            "leftover WebP removed"
        );
        assert!(
            artwork_dir
                .join(format!("{}_poster.jpg", fresh.id))
                .is_file()
        );

        // Nothing left to do on the next scan.
        assert_eq!(upgrade_legacy_photos(&db, &resolver, &library).await, 0);

        // JPEG written but the database still names the WebP (pass cut short): the title is
        // pointed at the JPEG, which is not encoded again.
        let mut stale = db
            .get_media_item(old.id)
            .await
            .expect("load")
            .expect("item");
        stale.poster_path = Some(url(&poster));
        db.upsert_media_item(&stale).await.expect("save");
        assert_eq!(upgrade_legacy_photos(&db, &resolver, &library).await, 1);
        let saved = db
            .get_media_item(old.id)
            .await
            .expect("load")
            .expect("item");
        assert_eq!(saved.poster_path, Some(url(&new_poster)));
        assert_eq!(
            fs::read(artwork_dir.join(&new_poster)).expect("poster"),
            bytes
        );
    }

    #[test]
    fn artwork_names_and_types() {
        for name in ["abc_poster.jpg", "abc_logo_v2.webp", "person_abc_jpg.jpg"] {
            assert!(is_valid_artwork_filename(name), "{name}");
        }
        for name in [
            ".jpg",
            ".webp",
            "a.png",
            "../a.jpg",
            "a/b.jpg",
            "a\\b.jpg",
            "a.jpg.tmp",
        ] {
            assert!(!is_valid_artwork_filename(name), "{name}");
        }
        assert_eq!(artwork_content_type("abc_poster.jpg"), "image/jpeg");
        assert_eq!(artwork_content_type("abc_logo_v2.webp"), "image/webp");
        assert_eq!(artwork_stem("abc_poster.jpg"), "abc_poster");
        assert_eq!(artwork_stem("abc_poster.webp"), "abc_poster");
    }

    #[test]
    fn language_codes_are_normalised_or_refused() {
        assert_eq!(normalize_language(" fr-fr ").as_deref(), Some("fr-FR"));
        assert_eq!(normalize_language("pt_br").as_deref(), Some("pt-BR"));
        assert_eq!(normalize_language("DE").as_deref(), Some("de"));
        assert_eq!(normalize_language("").as_deref(), None);
        assert_eq!(normalize_language("fr-FRA").as_deref(), None);
        assert_eq!(normalize_language("../x").as_deref(), None);

        let tmp = tempfile::TempDir::new().expect("tmp");
        assert_eq!(metadata_language(tmp.path()), "en-US");
        assert_eq!(set_metadata_language(tmp.path(), "fr-fr").unwrap(), "fr-FR");
        assert_eq!(metadata_language(tmp.path()), "fr-FR");
        assert!(set_metadata_language(tmp.path(), "nope!").is_err());
        assert_eq!(set_metadata_language(tmp.path(), "en-US").unwrap(), "en-US");
        assert!(!tmp.path().join(METADATA_LANGUAGE_FILENAME).exists());
    }

    /// TMDB stand-in answering `/3/movie/{id}` in French or English; counts the calls.
    async fn mock_tmdb_texts() -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        use axum::extract::{Path as AxumPath, Query};
        use std::sync::atomic::{AtomicUsize, Ordering};
        let calls = std::sync::Arc::new(AtomicUsize::new(0));
        let counter = std::sync::Arc::clone(&calls);
        let app = axum::Router::new().route(
            "/3/movie/{id}",
            axum::routing::get(
                move |AxumPath(id): AxumPath<i64>, Query(q): Query<HashMap<String, String>>| {
                    let counter = std::sync::Arc::clone(&counter);
                    async move {
                        counter.fetch_add(1, Ordering::SeqCst);
                        let fr = q.get("language").is_some_and(|l| l == "fr-FR");
                        let body = match (id, fr) {
                            (1, true) => serde_json::json!({"title": "Le Voyage", "overview": "Un voyage.", "tagline": ""}),
                            (1, false) => serde_json::json!({"title": "The Trip", "overview": "A trip."}),
                            // Not translated: TMDB sends an empty overview in French.
                            (2, true) => serde_json::json!({"title": "La Nuit", "overview": ""}),
                            _ => serde_json::json!({"title": "The Night", "overview": "A night.", "tagline": "Dark."}),
                        };
                        axum::Json(body)
                    }
                },
            ),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            axum::serve(listener, app).await.expect("serve");
        });
        (format!("http://{addr}/3"), calls)
    }

    #[tokio::test]
    async fn other_titles_are_looked_up_once_and_found_by_search() {
        use axum::extract::Path as AxumPath;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let calls = std::sync::Arc::new(AtomicUsize::new(0));
        let counter = std::sync::Arc::clone(&calls);
        let app = axum::Router::new().route(
            "/3/movie/{id}/alternative_titles",
            axum::routing::get(move |AxumPath(id): AxumPath<i64>| {
                let counter = std::sync::Arc::clone(&counter);
                async move {
                    counter.fetch_add(1, Ordering::SeqCst);
                    // A title removed from TMDB: 404, answered for good.
                    if id == 99 {
                        return Err(axum::http::StatusCode::NOT_FOUND);
                    }
                    Ok(axum::Json(serde_json::json!({
                        "id": 1,
                        "titles": [
                            {"iso_3166_1": "US", "title": "Spirited Away", "type": ""},
                            {"iso_3166_1": "FR", "title": "Le Voyage de Chihiro", "type": ""},
                            {"iso_3166_1": "GB", "title": " ", "type": ""}
                        ]
                    })))
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            axum::serve(listener, app).await.expect("serve");
        });

        let tmp = tempfile::TempDir::new().expect("tmp");
        let db = Database::connect_in_memory().await.expect("db");
        let library = db
            .create_library(
                "Films",
                caramel_core::LibraryKind::Movies,
                tmp.path().to_str().expect("utf-8 path"),
            )
            .await
            .expect("library");
        let client = TmdbClient::new(
            TmdbConfig::new("k")
                .with_base_url(format!("http://{addr}/3"))
                .with_min_request_interval(std::time::Duration::ZERO),
        )
        .expect("client");
        let resolver = MetadataResolver::new(tmp.path().join("cache"), Some(client));
        let now = Utc::now();
        let film = MediaItem {
            id: Uuid::new_v4(),
            library_id: library.id,
            parent_id: None,
            kind: MediaKind::Movie,
            title: "Le Voyage de Chihiro".to_owned(),
            sort_title: "Le Voyage de Chihiro".to_owned(),
            original_title: None,
            year: None,
            season_number: None,
            episode_number: None,
            overview: None,
            tagline: None,
            runtime_seconds: None,
            rating: None,
            rating_votes: None,
            tmdb_id: Some(1),
            imdb_id: None,
            poster_path: None,
            backdrop_path: None,
            logo_path: None,
            release_date: None,
            added_at: now,
            updated_at: now,
        };
        db.upsert_media_item(&film).await.expect("film");
        let removed = MediaItem {
            id: Uuid::new_v4(),
            title: "Removed".to_owned(),
            sort_title: "Removed".to_owned(),
            tmdb_id: Some(99),
            ..film.clone()
        };
        db.upsert_media_item(&removed).await.expect("removed film");

        // The 404 does not stop the pass: both titles are answered.
        assert_eq!(backfill_alt_titles(&db, &resolver, &library).await, 2);
        let found = db
            .search_media_fts("spirited away", 10)
            .await
            .expect("search");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, film.id);
        // Looked up once: the next scan asks nothing.
        assert_eq!(backfill_alt_titles(&db, &resolver, &library).await, 0);
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn titles_are_translated_once_and_keep_english_when_untranslated() {
        use std::sync::atomic::Ordering;
        let (base, calls) = mock_tmdb_texts().await;
        let tmp = tempfile::TempDir::new().expect("tmp");
        let db = Database::connect_in_memory().await.expect("db");
        let library = db
            .create_library(
                "Films",
                caramel_core::LibraryKind::Movies,
                tmp.path().to_str().expect("utf-8 path"),
            )
            .await
            .expect("library");
        let client = TmdbClient::new(
            TmdbConfig::new("k")
                .with_base_url(base)
                .with_language("fr-FR")
                .with_min_request_interval(std::time::Duration::ZERO),
        )
        .expect("client");
        let resolver = MetadataResolver::new(tmp.path().join("cache"), Some(client));

        let now = Utc::now();
        let movie = |title: &str, tmdb_id: Option<i64>| MediaItem {
            id: Uuid::new_v4(),
            library_id: library.id,
            parent_id: None,
            kind: MediaKind::Movie,
            title: title.to_owned(),
            sort_title: title.to_owned(),
            original_title: None,
            year: None,
            season_number: None,
            episode_number: None,
            overview: Some(format!("{title} in English.")),
            tagline: None,
            runtime_seconds: None,
            rating: None,
            rating_votes: None,
            tmdb_id,
            imdb_id: None,
            poster_path: None,
            backdrop_path: None,
            logo_path: None,
            release_date: None,
            added_at: now,
            updated_at: now,
        };
        let trip = movie("The Trip", Some(1));
        let night = movie("The Night", Some(2));
        let local = movie("Home Video", None);
        for item in [&trip, &night, &local] {
            db.upsert_media_item(item).await.expect("save");
        }

        assert_eq!(translate_titles(&db, &resolver, &library).await, 2);
        let load = |id| {
            let db = db.clone();
            async move { db.get_media_item(id).await.unwrap().unwrap() }
        };
        let trip_after = load(trip.id).await;
        assert_eq!(trip_after.title, "Le Voyage");
        assert_eq!(trip_after.sort_title, "Le Voyage");
        assert_eq!(trip_after.overview.as_deref(), Some("Un voyage."));
        let night_after = load(night.id).await;
        assert_eq!(night_after.title, "La Nuit");
        // Untranslated overview: TMDB's English one.
        assert_eq!(night_after.overview.as_deref(), Some("A night."));
        assert_eq!(night_after.tagline.as_deref(), Some("Dark."));
        // Not on TMDB: untouched.
        assert_eq!(load(local.id).await.title, "Home Video");
        // 1 call for the first, 2 for the second (French, then English).
        assert_eq!(calls.load(Ordering::SeqCst), 3);

        // Already in French: nothing asked again.
        assert_eq!(translate_titles(&db, &resolver, &library).await, 0);
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }
}
