//! Chapters and preview thumbnails for the apps of the Jellyfin API (`CAR-71`, Kroma idea 2).
//!
//! * `Chapters` of an item's details come from the file's own chapter marks (headers only),
//!   kept in memory per file version.
//! * `Trickplay` describes Caramel's 10 s thumbnails (`routes::trickplay`) as Jellyfin tile
//!   sheets: 10 × 10 thumbnails of 320 px per JPEG, the layout Jellyfin itself uses. The
//!   sheets are put together from the thumbnails already on disk, so a set is only offered
//!   once every thumbnail of the film has been prepared. Opening the details of a film in an
//!   app starts that preparation in the background.
//!
//! Neither may slow the details down: a sleeping disk can take seconds to answer, so both are
//! given [`DETAILS_BUDGET`] and finish in the background otherwise (offered on the next visit).

use std::collections::{BTreeMap, HashMap};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use caramel_core::{MediaFile, MediaTrack};
use caramel_streamer::{DEFAULT_THUMBNAIL_WIDTH, TRICKPLAY_INTERVAL_SECS};
use image::{GenericImage, ImageEncoder, RgbImage};
use uuid::Uuid;

use super::auth::JellyfinUser;
use super::dto::{BaseItemDto, ChapterDto, TrickplayInfoDto, jf_id};
use super::items::{JfQuery, Params};
use super::parse_id;
use crate::error::{ApiError, ApiResult};
use crate::routes::trickplay::{
    APP_WARM_IDLE_TIMEOUT, SET_COMPLETE_MARKER, ThumbnailSource, file_and_tracks, resolve_source,
    set_dir, start_warmer_for,
};
use crate::state::AppState;

/// How long item details wait for chapters and thumbnails before answering without them.
const DETAILS_BUDGET: Duration = Duration::from_millis(400);
/// Thumbnails per row and rows per tile sheet (Jellyfin's default layout).
const TILE_COLUMNS: u32 = 10;
const TILE_ROWS: u32 = 10;
const THUMBS_PER_TILE: u64 = (TILE_COLUMNS * TILE_ROWS) as u64;
/// Files whose chapters are kept in memory; the map is emptied when it is full.
const CHAPTER_CACHE_CAPACITY: usize = 512;
const TILE_JPEG_QUALITY: u8 = 80;

/// A file version: its id, size in bytes and modification time (Unix seconds).
type FileVersion = (Uuid, i64, i64);

/// Chapters per file version, shared by every request.
#[derive(Debug, Default)]
pub struct ChapterCache {
    entries: std::sync::Mutex<HashMap<FileVersion, Arc<[ChapterDto]>>>,
}

impl ChapterCache {
    fn get(&self, key: &FileVersion) -> Option<Arc<[ChapterDto]>> {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(key)
            .cloned()
    }

    fn put(&self, key: FileVersion, chapters: Arc<[ChapterDto]>) {
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if entries.len() >= CHAPTER_CACHE_CAPACITY {
            entries.clear();
        }
        entries.insert(key, chapters);
    }
}

/// Fills `Chapters` and `Trickplay` of the details of a movie or an episode, from the file
/// of its first media source.
pub(crate) async fn fill_details(
    state: &AppState,
    files: &[MediaFile],
    tracks: &[MediaTrack],
    dto: &mut BaseItemDto,
) {
    let Some(source_id) = dto
        .media_sources
        .as_ref()
        .and_then(|s| s.first())
        .map(|s| s.id.clone())
    else {
        return;
    };
    let Some(file) = files.iter().find(|f| jf_id(f.id) == source_id).cloned() else {
        return;
    };
    let file_tracks: Vec<MediaTrack> = tracks
        .iter()
        .filter(|t| t.media_file_id == file.id)
        .cloned()
        .collect();

    let chapters = tokio::spawn(chapters_of(state.clone(), file.clone()));
    let trickplay = tokio::spawn(trickplay_of(state.clone(), file, file_tracks));
    let (chapters, trickplay) = tokio::join!(
        tokio::time::timeout(DETAILS_BUDGET, chapters),
        tokio::time::timeout(DETAILS_BUDGET, trickplay),
    );
    if let Ok(Ok(chapters)) = chapters {
        dto.chapters = chapters.to_vec();
    }
    if let Ok(Ok(Some(info))) = trickplay {
        let mut widths = BTreeMap::new();
        widths.insert(info.width.to_string(), info);
        let mut sets = BTreeMap::new();
        sets.insert(source_id, widths);
        dto.trickplay = Some(sets);
    }
}

/// Chapters of `file`, read from its headers once per file version.
async fn chapters_of(state: AppState, file: MediaFile) -> Arc<[ChapterDto]> {
    let key = (file.id, file.size_bytes, file.modified_at.timestamp());
    if let Some(hit) = state.jellyfin_chapters.get(&key) {
        return hit;
    }
    let path = PathBuf::from(&file.path);
    let probed = tokio::task::spawn_blocking(move || caramel_probe::probe_file(&path)).await;
    let chapters: Arc<[ChapterDto]> = match probed {
        Ok(Ok(probe)) => chapters_from_marks(
            probe
                .chapters
                .into_iter()
                .map(|c| (c.start_ms, c.title))
                .collect(),
        )
        .into(),
        // Unreadable now (disk gone, file moved): not remembered, tried again next time.
        _ => return Arc::from(Vec::new()),
    };
    state.jellyfin_chapters.put(key, Arc::clone(&chapters));
    chapters
}

/// Jellyfin chapters from `(start in ms, title)` marks. A file whose only mark starts at 0
/// has no real chapters, and Jellyfin clients would show one useless entry.
fn chapters_from_marks(marks: Vec<(u64, Option<String>)>) -> Vec<ChapterDto> {
    if marks.len() < 2 {
        return Vec::new();
    }
    marks
        .into_iter()
        .map(|(start_ms, title)| {
            let name = title.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
            ChapterDto::new(start_ms, name)
        })
        .collect()
}

/// The thumbnail set of `file` when it is finished; otherwise starts preparing it and
/// returns `None`.
async fn trickplay_of(
    state: AppState,
    file: MediaFile,
    tracks: Vec<MediaTrack>,
) -> Option<TrickplayInfoDto> {
    let source = resolve_source(&state, &file, &tracks).await.ok()?;
    let count = thumbnail_count(file.duration_seconds)?;
    let dir = set_dir(&state.data_dir, &source, DEFAULT_THUMBNAIL_WIDTH);
    if !tokio::fs::try_exists(dir.join(SET_COMPLETE_MARKER))
        .await
        .unwrap_or(false)
    {
        start_warmer_for(
            &state,
            &source,
            file.duration_seconds,
            APP_WARM_IDLE_TIMEOUT,
        );
        return None;
    }
    tokio::task::spawn_blocking(move || set_info(&dir, count))
        .await
        .ok()
        .flatten()
}

/// Thumbnails of a film: one per 10 s slot, the last slot included.
fn thumbnail_count(duration_seconds: Option<f64>) -> Option<u64> {
    let duration = duration_seconds.filter(|d| d.is_finite() && *d > 0.0)?;
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "duration is finite and positive; whole seconds of a film fit in u64"
    )]
    let secs = duration as u64;
    Some(secs / TRICKPLAY_INTERVAL_SECS + 1)
}

/// Size of the thumbnails of a finished set (read from the first one found) and the rest of
/// Jellyfin's description.
fn set_info(dir: &Path, count: u64) -> Option<TrickplayInfoDto> {
    let (first, bytes) = (0..count.min(THUMBS_PER_TILE)).find_map(|slot| {
        let path = dir.join(format!("{slot}.jpg"));
        let len = std::fs::metadata(&path).ok()?.len();
        Some((path, len))
    })?;
    let (width, height) = image::image_dimensions(&first).ok()?;
    let interval_ms = TRICKPLAY_INTERVAL_SECS * 1000;
    // A full sheet of thumbnails this size, played over its 100 × 10 s.
    let bandwidth = bytes * THUMBS_PER_TILE * 8 / (THUMBS_PER_TILE * TRICKPLAY_INTERVAL_SECS);
    Some(TrickplayInfoDto {
        width: i32::try_from(width).ok()?,
        height: i32::try_from(height).ok()?,
        tile_width: TILE_COLUMNS as i32,
        tile_height: TILE_ROWS as i32,
        thumbnail_count: i32::try_from(count).ok()?,
        interval: i32::try_from(interval_ms).ok()?,
        bandwidth: i32::try_from(bandwidth).unwrap_or(i32::MAX),
    })
}

/// `GET /Videos/{itemId}/Trickplay/{width}/{index}.jpg` (tile sheet) and
/// `GET /Videos/{itemId}/Trickplay/{width}/tiles.m3u8` (HLS image playlist).
pub async fn trickplay_file(
    State(state): State<AppState>,
    JellyfinUser(_user): JellyfinUser,
    AxumPath((id, width, name)): AxumPath<(String, String, String)>,
    Query(params): Params,
) -> ApiResult<Response> {
    let query = JfQuery::from_pairs(params);
    let id = match query.get("mediasourceid").filter(|s| !s.is_empty()) {
        Some(source) => parse_id(source)?,
        None => parse_id(&id)?,
    };
    let width: i32 = width
        .parse()
        .map_err(|_| ApiError::not_found("no thumbnails at this width"))?;
    let (file, tracks) = file_and_tracks(&state, id).await?;
    let source = resolve_source(&state, &file, &tracks).await?;
    let count = thumbnail_count(file.duration_seconds)
        .ok_or_else(|| ApiError::not_found("no thumbnails for this file"))?;
    let dir = set_dir(&state.data_dir, &source, DEFAULT_THUMBNAIL_WIDTH);
    if !tokio::fs::try_exists(dir.join(SET_COMPLETE_MARKER))
        .await
        .unwrap_or(false)
    {
        start_warmer_for(
            &state,
            &source,
            file.duration_seconds,
            APP_WARM_IDLE_TIMEOUT,
        );
        return Err(ApiError::not_found("thumbnails are not ready yet"));
    }

    // The width in the URL is the one `Trickplay` announced: the real size of the
    // thumbnails, smaller than 320 px for a smaller video (like Jellyfin).
    let info = {
        let dir = dir.clone();
        tokio::task::spawn_blocking(move || set_info(&dir, count))
            .await
            .ok()
            .flatten()
    }
    .filter(|info| info.width == width)
    .ok_or_else(|| ApiError::not_found("no thumbnails at this width"))?;

    if name == "tiles.m3u8" {
        let token = query.get("api_key").or_else(|| query.get("apikey"));
        let body = tiles_playlist(&info, &jf_id(file.id), token);
        return Ok((
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/vnd.apple.mpegurl")],
            body,
        )
            .into_response());
    }

    let index: u64 = name
        .strip_suffix(".jpg")
        .and_then(|n| n.parse().ok())
        .ok_or_else(|| ApiError::not_found("unknown trickplay file"))?;
    if index.saturating_mul(THUMBS_PER_TILE) >= count {
        return Err(ApiError::not_found("tile index past the end of the film"));
    }
    let bytes = tile_sheet(&state, &source, &dir, index, count).await?;
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "image/jpeg"),
            (header::CACHE_CONTROL, "private, max-age=86400"),
        ],
        bytes,
    )
        .into_response())
}

/// Tile sheet `index`, made once from the thumbnails on disk and kept next to them.
async fn tile_sheet(
    state: &AppState,
    source: &ThumbnailSource,
    dir: &Path,
    index: u64,
    count: u64,
) -> ApiResult<Vec<u8>> {
    let cached = dir.join(format!("tile_{index}.jpg"));
    if let Ok(bytes) = tokio::fs::read(&cached).await {
        return Ok(bytes);
    }
    // Same single permit as thumbnail decodes: a 1 GB NAS never builds two sheets at once.
    let permit = Arc::clone(&state.trickplay_permits)
        .acquire_owned()
        .await
        .map_err(|_| ApiError::internal("trickplay semaphore closed"))?;
    let dir = dir.to_path_buf();
    let file_id = source.file_id;
    let bytes = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let bytes = build_tile_sheet(&dir, index, count)?;
        let tmp = dir.join(format!("tile_{index}.{}.tmp", Uuid::new_v4().simple()));
        if std::fs::write(&tmp, &bytes).is_ok() && std::fs::rename(&tmp, &cached).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        Some(bytes)
    })
    .await
    .ok()
    .flatten();
    bytes.ok_or_else(|| {
        tracing::debug!(%file_id, index, "trickplay tile sheet could not be made");
        ApiError::not_found("tile sheet could not be made")
    })
}

/// Lays thumbnails `index * 100 ..` of `dir` out on a 10 × 10 grid, row by row. A
/// thumbnail that could not be decoded repeats the one before it; the grid of the last
/// sheet is padded with black, like Jellyfin's.
fn build_tile_sheet(dir: &Path, index: u64, count: u64) -> Option<Vec<u8>> {
    let first_slot = index * THUMBS_PER_TILE;
    let end = (first_slot + THUMBS_PER_TILE).min(count);
    let read = |slot: u64| image::open(dir.join(format!("{slot}.jpg"))).ok();

    let mut previous = (0..first_slot)
        .rev()
        .take(THUMBS_PER_TILE as usize)
        .find_map(|slot| read(slot).map(|i| i.to_rgb8()));
    let mut thumbs = Vec::with_capacity(usize::try_from(end - first_slot).ok()?);
    for slot in first_slot..end {
        if let Some(img) = read(slot) {
            previous = Some(img.to_rgb8());
        }
        thumbs.push(previous.clone());
    }
    // Before the first readable thumbnail of the sheet: use the first one after it.
    let first_found = thumbs.iter().flatten().next().cloned()?;
    let (w, h) = first_found.dimensions();

    let mut sheet = RgbImage::new(w * TILE_COLUMNS, h * TILE_ROWS);
    for (i, thumb) in thumbs.into_iter().enumerate() {
        let thumb = thumb.unwrap_or_else(|| first_found.clone());
        let i = u32::try_from(i).ok()?;
        let (x, y) = ((i % TILE_COLUMNS) * w, (i / TILE_COLUMNS) * h);
        if thumb.dimensions() == (w, h) {
            sheet.copy_from(&thumb, x, y).ok()?;
        } else {
            let resized =
                image::imageops::resize(&thumb, w, h, image::imageops::FilterType::Triangle);
            sheet.copy_from(&resized, x, y).ok()?;
        }
    }
    let mut out = Cursor::new(Vec::new());
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, TILE_JPEG_QUALITY)
        .write_image(
            sheet.as_raw(),
            sheet.width(),
            sheet.height(),
            image::ExtendedColorType::Rgb8,
        )
        .ok()?;
    Some(out.into_inner())
}

/// HLS image playlist of the tile sheets, as Jellyfin writes it (`#EXT-X-IMAGES-ONLY`).
fn tiles_playlist(info: &TrickplayInfoDto, source_id: &str, token: Option<&str>) -> String {
    use std::fmt::Write as _;
    let per_tile = info.tile_width * info.tile_height;
    let count = info.thumbnail_count;
    let tiles = (count + per_tile - 1) / per_tile;
    let thumb_secs = f64::from(info.interval) / 1000.0;
    let mut out = String::with_capacity(128 + 160 * usize::try_from(tiles).unwrap_or(0));
    let _ = writeln!(out, "#EXTM3U");
    let _ = writeln!(out, "#EXT-X-TARGETDURATION:{tiles}");
    let _ = writeln!(out, "#EXT-X-VERSION:7");
    let _ = writeln!(out, "#EXT-X-MEDIA-SEQUENCE:1");
    let _ = writeln!(out, "#EXT-X-PLAYLIST-TYPE:VOD");
    let _ = writeln!(out, "#EXT-X-IMAGES-ONLY");
    for i in 0..tiles {
        let in_tile = if i == tiles - 1 {
            count - i * per_tile
        } else {
            per_tile
        };
        let _ = writeln!(
            out,
            "#EXTINF:{},",
            fmt_secs(thumb_secs * f64::from(in_tile))
        );
        let _ = writeln!(
            out,
            "#EXT-X-TILES:RESOLUTION={}x{},LAYOUT={}x{},DURATION={}",
            info.width,
            info.height,
            info.tile_width,
            info.tile_height,
            fmt_secs(thumb_secs)
        );
        let _ = writeln!(
            out,
            "{i}.jpg?MediaSourceId={source_id}&ApiKey={}",
            token.unwrap_or_default()
        );
    }
    let _ = writeln!(out, "#EXT-X-ENDLIST");
    out
}

/// Seconds with at most three decimals and no trailing zeros (.NET `0.###`).
fn fmt_secs(secs: f64) -> String {
    let s = format!("{secs:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    s.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_single_chapter_at_zero_is_not_a_chapter_list() {
        assert!(chapters_from_marks(vec![(0, Some("Chapter 1".into()))]).is_empty());
        let chapters = chapters_from_marks(vec![
            (0, Some(" Opening ".into())),
            (90_500, None),
            (600_000, Some(String::new())),
        ]);
        assert_eq!(chapters.len(), 3);
        assert_eq!(chapters[0].name.as_deref(), Some("Opening"));
        assert_eq!(chapters[1].start_position_ticks, 905_000_000);
        assert_eq!(chapters[2].name, None);
    }

    #[test]
    fn counts_one_thumbnail_per_slot_including_the_last() {
        assert_eq!(thumbnail_count(Some(7200.0)), Some(721));
        assert_eq!(thumbnail_count(Some(9.5)), Some(1));
        assert_eq!(thumbnail_count(None), None);
        assert_eq!(thumbnail_count(Some(f64::NAN)), None);
    }

    fn write_thumb(dir: &Path, slot: u64, shade: u8) {
        let img = RgbImage::from_pixel(32, 18, image::Rgb([shade, shade, shade]));
        img.save(dir.join(format!("{slot}.jpg"))).unwrap();
    }

    #[test]
    fn sheet_is_a_full_grid_and_fills_gaps_with_the_previous_thumbnail() {
        let dir = tempfile::tempdir().unwrap();
        for slot in [0u64, 1, 3] {
            write_thumb(dir.path(), slot, u8::try_from(slot * 60).unwrap());
        }
        let bytes = build_tile_sheet(dir.path(), 0, 4).unwrap();
        let sheet = image::load_from_memory(&bytes).unwrap().to_rgb8();
        assert_eq!(sheet.dimensions(), (320, 180));
        let shade = |i: u32| sheet.get_pixel((i % 10) * 32 + 16, (i / 10) * 18 + 9)[0];
        assert!(shade(1).abs_diff(60) < 8);
        // Slot 2 is missing: slot 1 is repeated.
        assert!(shade(2).abs_diff(60) < 8);
        assert!(shade(3).abs_diff(180) < 8);
        // Past the end of the film: black.
        assert!(shade(4) < 8);

        let info = set_info(dir.path(), 4).unwrap();
        assert_eq!((info.width, info.height), (32, 18));
        assert_eq!((info.tile_width, info.tile_height), (10, 10));
        assert_eq!((info.thumbnail_count, info.interval), (4, 10_000));
    }

    #[test]
    fn second_sheet_starts_at_slot_one_hundred() {
        let dir = tempfile::tempdir().unwrap();
        write_thumb(dir.path(), 99, 200);
        write_thumb(dir.path(), 101, 100);
        let bytes = build_tile_sheet(dir.path(), 1, 102).unwrap();
        let sheet = image::load_from_memory(&bytes).unwrap().to_rgb8();
        // Slot 100 is missing: the last thumbnail of the sheet before stands in.
        assert!(sheet.get_pixel(16, 9)[0].abs_diff(200) < 8);
        assert!(sheet.get_pixel(48, 9)[0].abs_diff(100) < 8);
    }

    #[test]
    fn playlist_matches_jellyfin_layout() {
        let info = TrickplayInfoDto {
            width: 320,
            height: 134,
            tile_width: 10,
            tile_height: 10,
            thumbnail_count: 150,
            interval: 10_000,
            bandwidth: 1,
        };
        let text = tiles_playlist(&info, "abc", Some("tok"));
        assert!(text.starts_with("#EXTM3U\n#EXT-X-TARGETDURATION:2\n"));
        assert!(text.contains("#EXTINF:1000,\n#EXT-X-TILES:RESOLUTION=320x134,LAYOUT=10x10,DURATION=10\n0.jpg?MediaSourceId=abc&ApiKey=tok\n"));
        assert!(text.contains("#EXTINF:500,\n"));
        assert!(text.ends_with("1.jpg?MediaSourceId=abc&ApiKey=tok\n#EXT-X-ENDLIST\n"));
    }
}
