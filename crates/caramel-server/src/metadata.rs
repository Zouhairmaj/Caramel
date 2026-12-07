//! Metadata enrichment integration (`caramel-metadata`) and TMDB API key persistence.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use caramel_core::{CaramelResult, Library, MediaItem, MediaKind};
use caramel_db::Database;
use caramel_metadata::{
    ArtworkKind, MetadataResolver, MetadataSource, ResolvedMetadata, TmdbClient, TmdbConfig,
    discover_episode_thumb, find_movie_nfo, find_series_nfo, parse_nfo_file,
};
use chrono::Utc;
use tracing::{info, warn};

const TMDB_KEY_FILENAME: &str = ".tmdb_api_key";

/// Load the configured TMDB API key, preferring `<data_dir>/.tmdb_api_key` and falling back
/// to `CARAMEL_TMDB_API_KEY` or `TMDB_API_KEY` environment variables.
#[must_use]
pub fn load_tmdb_api_key(data_dir: &Path) -> Option<String> {
    let key_path = data_dir.join(TMDB_KEY_FILENAME);
    if let Ok(raw) = fs::read_to_string(&key_path) {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_owned());
        }
    }

    for env_var in ["CARAMEL_TMDB_API_KEY", "TMDB_API_KEY"] {
        if let Ok(raw) = std::env::var(env_var) {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }
    }

    None
}

/// Returns `true` when a TMDB API key is configured (on disk or via environment).
#[must_use]
pub fn is_tmdb_configured(data_dir: &Path) -> bool {
    load_tmdb_api_key(data_dir).is_some()
}

/// Persist or clear the TMDB API key in `<data_dir>/.tmdb_api_key` with `0600` permissions on Unix.
///
/// Passing an empty or whitespace-only string removes any stored key file.
/// Returns `true` if a key is now persisted on disk (or configured via environment).
pub fn save_tmdb_api_key(data_dir: &Path, raw_key: &str) -> CaramelResult<bool> {
    let trimmed = raw_key.trim();
    let key_path = data_dir.join(TMDB_KEY_FILENAME);

    if trimmed.is_empty() {
        if key_path.exists() {
            fs::remove_file(&key_path)?;
        }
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

    Ok(true)
}

/// Construct a [`MetadataResolver`] backed by `<data_dir>/cache` and an optional [`TmdbClient`].
pub fn build_metadata_resolver(data_dir: &Path) -> CaramelResult<MetadataResolver> {
    let tmdb = match load_tmdb_api_key(data_dir) {
        Some(api_key) => Some(TmdbClient::new(TmdbConfig::new(api_key))?),
        None => None,
    };

    Ok(MetadataResolver::new(data_dir.join("cache"), tmdb))
}

/// Convert a cached artwork file path (`<cache_dir>/artwork/<filename>.webp`) into its public API URL.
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
    Some(format!("{PERSON_PHOTO_PREFIX}{stem}_{ext}.webp"))
}

/// Public URL of a credit's photo, or `None` when it has no usable TMDB `profile_path`.
#[must_use]
pub fn person_photo_url(profile_path: Option<&str>) -> Option<String> {
    person_photo_filename(profile_path?).map(|f| format!("/api/v1/artwork/{f}"))
}

/// Inverse of [`person_photo_filename`]: the TMDB image path to download for a cached
/// person photo filename (`person_abc123_jpg.webp` → `/abc123.jpg`).
#[must_use]
pub fn person_photo_tmdb_path(filename: &str) -> Option<String> {
    let inner = filename
        .strip_prefix(PERSON_PHOTO_PREFIX)?
        .strip_suffix(".webp")?;
    let (stem, ext) = inner.rsplit_once('_')?;
    let path = format!("/{stem}.{ext}");
    // Round-trip check so only names we generate are accepted.
    (person_photo_filename(&path).as_deref() == Some(filename)).then_some(path)
}

/// Strict single-segment `.webp` filename validator for `/api/v1/artwork/{filename}`.
#[must_use]
pub fn is_valid_artwork_filename(filename: &str) -> bool {
    if filename.len() <= 5 || !filename.ends_with(".webp") {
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
fn redact_secrets(text: &str) -> String {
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

/// Run `caramel-metadata` enrichment over all movies and series in `library`.
///
/// Local `.nfo` and sidecar artwork always take priority over TMDB; artwork is cached as WebP
/// under `<data_dir>/cache/artwork/`. Items that already have resolved metadata are skipped so
/// repeat scans stay fast. Errors on individual items are logged and skipped so a single
/// malformed `.nfo` or corrupt image never breaks a library scan.
pub async fn enrich_library_metadata(db: &Database, library: &Library, data_dir: &Path) {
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
    for item in items {
        if has_existing_metadata(&item, tmdb_configured) {
            skipped_count += 1;
            // Items enriched before release dates were stored get theirs on the next scan.
            if item.release_date.is_none()
                && backfill_release_date(db, &resolver, library, item).await
            {
                dated_count += 1;
            }
            continue;
        }

        let resolved = match item.kind {
            MediaKind::Movie => resolve_movie_item(db, &resolver, &item).await,
            MediaKind::Series => resolve_series_item(db, &resolver, library, &item).await,
            MediaKind::Season | MediaKind::Episode => continue,
        };

        let Some(meta) = resolved else {
            continue;
        };

        if matches!(meta.source, MetadataSource::Fallback)
            && meta.poster_path.is_none()
            && meta.backdrop_path.is_none()
            && meta.logo_path.is_none()
            && meta.credits.is_empty()
            && meta.collection.is_none()
        {
            continue;
        }

        if let Err(err) = persist_resolved_metadata(db, item, meta).await {
            warn!(library = %library.name, error = %err, "failed to persist resolved metadata");
        } else {
            enriched_count += 1;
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

    if enriched_count > 0 || skipped_count > 0 || stills_count > 0 {
        info!(
            library = %library.name,
            enriched = enriched_count,
            skipped = skipped_count,
            release_dates_added = dated_count,
            episode_images = stills_count,
            "metadata enrichment complete"
        );
    }
}

/// Fill the missing full release date of an already-enriched movie or series, without
/// re-running the whole resolution (no artwork or credits work). Local `.nfo` wins, then
/// TMDB by the stored `tmdb_id`. Returns `true` when a date was saved.
async fn backfill_release_date(
    db: &Database,
    resolver: &MetadataResolver,
    library: &Library,
    mut item: MediaItem,
) -> bool {
    let nfo_path = match item.kind {
        MediaKind::Movie => db
            .list_media_files_for_item(item.id)
            .await
            .ok()
            .and_then(|files| {
                files
                    .first()
                    .and_then(|f| find_movie_nfo(Path::new(&f.path)))
            }),
        MediaKind::Series => locate_series_dir(db, library, &item)
            .await
            .and_then(|dir| find_series_nfo(&dir)),
        MediaKind::Season | MediaKind::Episode => return false,
    };
    let mut date = nfo_path
        .and_then(|p| parse_nfo_file(&p).ok())
        .and_then(|nfo| nfo.release_date);

    if date.is_none()
        && let (Some(client), Some(tmdb_id)) = (resolver.tmdb(), item.tmdb_id)
    {
        date = match item.kind {
            MediaKind::Movie => client.get_movie(tmdb_id).await.map(|d| d.release_date),
            _ => client.get_tv(tmdb_id).await.map(|d| d.release_date),
        }
        .unwrap_or_else(|err| {
            warn!(
                media_id = %item.id,
                tmdb_id,
                error = %redact_secrets(&err.to_string()),
                "TMDB release date lookup failed"
            );
            None
        });
    }

    let Some(date) = date else {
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

/// Give each episode of `series` its own image (local `<episode>-thumb.*`, else the TMDB
/// still). Only episodes without an image are looked at, so repeat scans stay cheap.
/// Returns how many episodes received an image.
async fn enrich_episode_stills(
    db: &Database,
    resolver: &MetadataResolver,
    series: &MediaItem,
) -> usize {
    let Ok(seasons) = db.list_child_media_items(series.id).await else {
        return 0;
    };

    let mut updated = 0usize;
    for season in seasons {
        let Ok(episodes) = db.list_child_media_items(season.id).await else {
            continue;
        };
        let mut pending: Vec<MediaItem> = Vec::new();
        for ep in episodes {
            if ep.kind != MediaKind::Episode {
                continue;
            }
            if ep.backdrop_path.is_none() || has_newer_local_thumb(db, resolver, &ep).await {
                pending.push(ep);
            }
        }
        if pending.is_empty() {
            continue;
        }

        let mut wanted = Vec::with_capacity(pending.len());
        for ep in &pending {
            let (Some(number), Ok(files)) =
                (ep.episode_number, db.list_media_files_for_item(ep.id).await)
            else {
                continue;
            };
            if let Some(file) = files.first() {
                wanted.push((ep.id, number, PathBuf::from(&file.path)));
            }
        }
        if wanted.is_empty() {
            continue;
        }

        let season_number = season
            .season_number
            .or_else(|| pending.first().and_then(|ep| ep.season_number))
            .unwrap_or(1);
        let stills = resolver
            .resolve_episode_stills(series.tmdb_id, season_number, &wanted)
            .await;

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

/// `true` when a local `<episode>-thumb.*` is newer than the episode's cached image, so a
/// thumbnail added after a TMDB still was fetched still wins (local always has priority).
async fn has_newer_local_thumb(db: &Database, resolver: &MetadataResolver, ep: &MediaItem) -> bool {
    let Ok(files) = db.list_media_files_for_item(ep.id).await else {
        return false;
    };
    let Some(thumb) = files
        .first()
        .and_then(|f| discover_episode_thumb(Path::new(&f.path)))
    else {
        return false;
    };
    let cached = resolver
        .artwork_cache()
        .artwork_path(ep.id, ArtworkKind::Still);
    let modified = |p: &Path| fs::metadata(p).and_then(|m| m.modified()).ok();
    match (modified(&thumb), modified(&cached)) {
        (Some(local), Some(cached)) => local > cached,
        _ => true,
    }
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
                            if candidate.is_dir() {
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
    if fallback.is_dir() {
        Some(fallback)
    } else {
        None
    }
}

async fn persist_resolved_metadata(
    db: &Database,
    mut item: MediaItem,
    resolved: ResolvedMetadata,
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

    if !resolved.credits.is_empty() {
        let credits = resolved.to_person_credits(item.id);
        db.replace_media_credits(item.id, &credits).await?;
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
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn person_photo_names_round_trip() {
        let name = person_photo_filename("/kU3B75TyRiCgE270EyZnHjfivoq.jpg").unwrap();
        assert_eq!(name, "person_kU3B75TyRiCgE270EyZnHjfivoq_jpg.webp");
        assert!(is_valid_artwork_filename(&name));
        assert_eq!(
            person_photo_tmdb_path(&name).as_deref(),
            Some("/kU3B75TyRiCgE270EyZnHjfivoq.jpg")
        );
        assert_eq!(
            person_photo_filename("https://image.tmdb.org/t/p/original/abc123.png").as_deref(),
            Some("person_abc123_png.webp")
        );
        assert_eq!(
            person_photo_url(Some("/abc123.jpg")).as_deref(),
            Some("/api/v1/artwork/person_abc123_jpg.webp")
        );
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
            "person_abc_gif.webp",
            "person__jpg.webp",
            "person_a-b_jpg.webp",
            "dune_poster.webp",
            "person_abc_jpg.png",
        ] {
            assert!(
                person_photo_tmdb_path(name).is_none(),
                "{name:?} should be rejected"
            );
        }
        assert!(person_photo_url(None).is_none());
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
}
