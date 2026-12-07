//! "Skip Intro" / "Skip Credits" segments for a movie or episode (CAR-26).
//!
//! Computed on first playback, then cached in SQLite per file:
//! 1. titled chapters of the file (headers only, a few milliseconds),
//! 2. TheIntroDB for the kinds still missing, unless the admin turned online lookups off.
//!
//! Nothing is analysed or decoded: this stays cheap on a 1 GB ARM NAS.

use std::path::{Path, PathBuf};

use caramel_core::{
    CaramelResult, ChapterMark, MediaFile, MediaItem, MediaKind, MediaSegment, SegmentKind,
    SegmentSource, merge_segments, segments_from_chapters,
};
use caramel_db::{Database, SegmentsCacheRow};
use caramel_metadata::{IntroDbClient, IntroDbQuery};
use chrono::Utc;
use tracing::{debug, warn};

use crate::playback::preferred_playback_file;
use crate::state::AppState;

/// Presence of this file in the data directory turns TheIntroDB lookups off.
const ONLINE_OFF_FILENAME: &str = ".skip_times_offline";
/// Ask TheIntroDB again after this long when it had no intro for a title (the base grows).
const ONLINE_RECHECK_SECS: i64 = 14 * 24 * 3600;
/// Wait this long after a failed lookup (offline NAS, blocked network) before trying again.
const ONLINE_RETRY_AFTER_FAILURE_SECS: i64 = 3600;

/// Whether TheIntroDB lookups are allowed (on by default).
#[must_use]
pub fn online_lookup_enabled(data_dir: &Path) -> bool {
    !data_dir.join(ONLINE_OFF_FILENAME).exists()
}

/// Turns TheIntroDB lookups on or off.
///
/// # Errors
/// Returns an I/O error if the flag file cannot be written or removed.
pub fn set_online_lookup_enabled(data_dir: &Path, enabled: bool) -> CaramelResult<()> {
    let flag = data_dir.join(ONLINE_OFF_FILENAME);
    if enabled {
        if flag.exists() {
            std::fs::remove_file(flag)?;
        }
    } else {
        std::fs::create_dir_all(data_dir)?;
        std::fs::write(flag, b"TheIntroDB lookups disabled from Settings\n")?;
    }
    Ok(())
}

/// Segments for a movie or episode `item`, or an empty list for anything else.
///
/// # Errors
/// Only database errors are returned; probe and network failures just mean fewer segments.
pub async fn segments_for_item(
    state: &AppState,
    item: &MediaItem,
) -> CaramelResult<Vec<MediaSegment>> {
    segments_for_item_with(
        &state.db,
        item,
        online_lookup_enabled(&state.data_dir),
        &state.introdb_url,
    )
    .await
}

pub(crate) async fn segments_for_item_with(
    db: &Database,
    item: &MediaItem,
    online: bool,
    introdb_url: &str,
) -> CaramelResult<Vec<MediaSegment>> {
    if !matches!(item.kind, MediaKind::Movie | MediaKind::Episode) {
        return Ok(Vec::new());
    }
    let files = db.list_media_files_for_item(item.id).await?;
    let mut tracks = Vec::new();
    for f in &files {
        tracks.extend(db.list_media_tracks(f.id).await?);
    }
    let Some(file) = preferred_playback_file(&files, &tracks).cloned() else {
        return Ok(Vec::new());
    };
    let mtime = file.modified_at.timestamp();
    let now = Utc::now().timestamp();
    let duration_ms = file
        .duration_seconds
        .filter(|d| d.is_finite() && *d > 0.0)
        .map(|d| (d * 1000.0).round() as u64);

    let cached = db
        .get_media_segments_cache(file.id, mtime, file.size_bytes)
        .await?;
    let mut row = match cached {
        Some(row) => row,
        None => {
            let from_chapters = chapter_segments_of(&file, duration_ms).await;
            let row = SegmentsCacheRow {
                segments_json: serde_json::to_string(&from_chapters)
                    .unwrap_or_else(|_| "[]".into()),
                online_checked_at: None,
                online_failed_at: None,
            };
            db.put_media_segments_cache(file.id, mtime, file.size_bytes, &row)
                .await?;
            row
        }
    };
    let all: Vec<MediaSegment> = serde_json::from_str(&row.segments_json).unwrap_or_default();
    let (from_chapters, from_online): (Vec<MediaSegment>, Vec<MediaSegment>) = all
        .iter()
        .copied()
        .partition(|s| s.source == SegmentSource::Chapters);

    if !online {
        // Lookups turned off (possibly after some were made): only what the file itself says.
        return Ok(from_chapters);
    }
    let recently_failed = row
        .online_failed_at
        .is_some_and(|at| now - at < ONLINE_RETRY_AFTER_FAILURE_SECS);
    let needs_online = !recently_failed
        && match row.online_checked_at {
            None => true,
            Some(at) => {
                !all.iter().any(|s| s.kind == SegmentKind::Intro) && now - at > ONLINE_RECHECK_SECS
            }
        };
    if !needs_online {
        return Ok(all);
    }
    let Some(query) = introdb_query(db, item).await? else {
        return Ok(all);
    };

    let mut online_segments = from_online;
    match IntroDbClient::new(introdb_url) {
        Ok(client) => match client.fetch(query, duration_ms).await {
            Ok(found) => {
                online_segments = found;
                row.online_checked_at = Some(now);
                row.online_failed_at = None;
            }
            Err(err) => {
                debug!(media_id = %item.id, error = %err, "TheIntroDB lookup failed");
                row.online_failed_at = Some(now);
            }
        },
        Err(err) => {
            warn!(error = %err, "TheIntroDB client unavailable");
            row.online_failed_at = Some(now);
        }
    }
    let all = merge_segments(from_chapters, online_segments);
    row.segments_json = serde_json::to_string(&all).unwrap_or_else(|_| "[]".into());
    db.put_media_segments_cache(file.id, mtime, file.size_bytes, &row)
        .await?;
    Ok(all)
}

/// Reads the chapters of `file` (headers only) and keeps the titled skippable ones.
async fn chapter_segments_of(file: &MediaFile, duration_ms: Option<u64>) -> Vec<MediaSegment> {
    let path = PathBuf::from(&file.path);
    let probed = tokio::task::spawn_blocking(move || caramel_probe::probe_file(&path)).await;
    let Ok(Ok(probe)) = probed else {
        return Vec::new();
    };
    let marks: Vec<ChapterMark> = probe
        .chapters
        .into_iter()
        .map(|c| ChapterMark {
            start_ms: c.start_ms,
            end_ms: c.end_ms,
            title: c.title,
        })
        .collect();
    segments_from_chapters(&marks, duration_ms)
}

/// TheIntroDB query for `item`: its own TMDB id for a movie, the series' TMDB id plus season
/// and episode numbers for an episode.
async fn introdb_query(db: &Database, item: &MediaItem) -> CaramelResult<Option<IntroDbQuery>> {
    match item.kind {
        MediaKind::Movie => Ok(item.tmdb_id.map(|tmdb_id| IntroDbQuery::Movie { tmdb_id })),
        MediaKind::Episode => {
            let (Some(season), Some(episode)) = (item.season_number, item.episode_number) else {
                return Ok(None);
            };
            // Episode → Season → Series (a few libraries attach episodes to the series).
            let mut parent = item.parent_id;
            for _ in 0..2 {
                let Some(id) = parent else { break };
                let Some(p) = db.get_media_item(id).await? else {
                    break;
                };
                if p.kind == MediaKind::Series {
                    return Ok(p.tmdb_id.map(|series_tmdb_id| IntroDbQuery::Episode {
                        series_tmdb_id,
                        season,
                        episode,
                    }));
                }
                parent = p.parent_id;
            }
            Ok(None)
        }
        _ => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::routing::get;
    use caramel_core::LibraryKind;
    use std::process::Command;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use uuid::Uuid;

    /// 60 s MKV with an "Opening" chapter at 5-35 s (made with ffmpeg, test-only).
    fn mkv_with_opening_chapter(dir: &Path) -> PathBuf {
        let meta = dir.join("chapters.txt");
        std::fs::write(
            &meta,
            ";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=5000\ntitle=Cold open\n\
             [CHAPTER]\nTIMEBASE=1/1000\nSTART=5000\nEND=35000\ntitle=Opening\n\
             [CHAPTER]\nTIMEBASE=1/1000\nSTART=35000\nEND=60000\ntitle=Part 1\n",
        )
        .unwrap();
        let out = dir.join("movie.mkv");
        let status = Command::new("ffmpeg")
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=c=black:s=64x64:d=60:r=1",
            ])
            .arg("-i")
            .arg(&meta)
            .args([
                "-map_chapters",
                "1",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
            ])
            .arg(&out)
            .status()
            .expect("ffmpeg must be installed for this test");
        assert!(status.success());
        out
    }

    async fn fake_introdb(hits: Arc<AtomicUsize>) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = Router::new().route(
            "/v4/media",
            get(move || {
                hits.fetch_add(1, Ordering::SeqCst);
                async {
                    r#"{"type":"movie","intro":[{"start_ms":6000,"end_ms":36000}],"credits":[{"start_ms":50000,"end_ms":null}]}"#
                }
            }),
        );
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{addr}/v4")
    }

    #[tokio::test]
    async fn chapters_first_then_theintrodb_then_cache() {
        let dir = tempfile::tempdir().unwrap();
        let path = mkv_with_opening_chapter(dir.path());
        let db = Database::connect_in_memory().await.unwrap();
        let lib = db
            .create_library("Movies", LibraryKind::Movies, dir.path().to_str().unwrap())
            .await
            .unwrap();
        let now = Utc::now();
        let item = MediaItem {
            id: Uuid::new_v4(),
            library_id: lib.id,
            parent_id: None,
            kind: MediaKind::Movie,
            title: "Test".into(),
            sort_title: "test".into(),
            original_title: None,
            year: None,
            season_number: None,
            episode_number: None,
            overview: None,
            tagline: None,
            runtime_seconds: None,
            rating: None,
            tmdb_id: Some(27205),
            imdb_id: None,
            poster_path: None,
            backdrop_path: None,
            logo_path: None,
            release_date: None,
            added_at: now,
            updated_at: now,
        };
        db.upsert_media_item(&item).await.unwrap();
        let size = std::fs::metadata(&path).unwrap().len();
        db.upsert_media_file(&MediaFile {
            id: Uuid::new_v4(),
            media_item_id: item.id,
            path: path.to_string_lossy().into_owned(),
            size_bytes: i64::try_from(size).unwrap(),
            container: "mkv".into(),
            duration_seconds: Some(60.0),
            bitrate_bps: None,
            modified_at: now,
            created_at: now,
        })
        .await
        .unwrap();

        // Online off: only the file's own "Opening" chapter.
        let offline = segments_for_item_with(&db, &item, false, "http://127.0.0.1:9/v4")
            .await
            .unwrap();
        assert_eq!(offline.len(), 1);
        assert_eq!(
            (
                offline[0].kind,
                offline[0].start_ms,
                offline[0].end_ms,
                offline[0].source
            ),
            (SegmentKind::Intro, 5_000, 35_000, SegmentSource::Chapters)
        );

        // Online on: the chapter intro wins, TheIntroDB adds the end credits.
        let hits = Arc::new(AtomicUsize::new(0));
        let url = fake_introdb(hits.clone()).await;
        let all = segments_for_item_with(&db, &item, true, &url)
            .await
            .unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].source, SegmentSource::Chapters);
        assert_eq!(
            (all[1].kind, all[1].start_ms, all[1].end_ms, all[1].source),
            (
                SegmentKind::Credits,
                50_000,
                60_000,
                SegmentSource::TheIntroDb
            )
        );
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // Second play: served from the cache, no new request.
        let again = segments_for_item_with(&db, &item, true, &url)
            .await
            .unwrap();
        assert_eq!(again, all);
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // An unreachable TheIntroDB is not asked again on every play.
        let other = MediaItem {
            id: Uuid::new_v4(),
            ..item.clone()
        };
        db.upsert_media_item(&other).await.unwrap();
        let other_path = dir.path().join("other.mkv");
        std::fs::copy(&path, &other_path).unwrap();
        db.upsert_media_file(&MediaFile {
            id: Uuid::new_v4(),
            media_item_id: other.id,
            path: other_path.to_string_lossy().into_owned(),
            size_bytes: i64::try_from(size).unwrap(),
            container: "mkv".into(),
            duration_seconds: Some(60.0),
            bitrate_bps: None,
            modified_at: now,
            created_at: now,
        })
        .await
        .unwrap();
        let down = segments_for_item_with(&db, &other, true, "http://127.0.0.1:9/v4")
            .await
            .unwrap();
        assert_eq!(down, offline);
        let later = segments_for_item_with(&db, &other, true, &url)
            .await
            .unwrap();
        assert_eq!(later, offline, "no retry within the hour after a failure");
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // Turned off afterwards: the online part is hidden again.
        let off_again = segments_for_item_with(&db, &item, false, &url)
            .await
            .unwrap();
        assert_eq!(off_again, offline);
    }

    #[test]
    fn online_switch_roundtrips() {
        let dir = tempfile::tempdir().unwrap();
        assert!(online_lookup_enabled(dir.path()));
        set_online_lookup_enabled(dir.path(), false).unwrap();
        assert!(!online_lookup_enabled(dir.path()));
        set_online_lookup_enabled(dir.path(), true).unwrap();
        assert!(online_lookup_enabled(dir.path()));
    }
}
