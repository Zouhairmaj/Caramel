//! BlurHashes of the cached posters, backdrops and episode images (`CAR-343`).
//!
//! The Jellyfin apps (Findroid, Wholphin, Streamyfin, Jellyfin for Android TV…) draw a
//! blurred preview of a picture while it loads when the server sends its BlurHash in
//! `ImageBlurHashes`. Caramel computes one hash per picture in the background, keeps them
//! in the database (`artwork_blurhashes`) and in memory, and answers from memory: building
//! a list of items reads no file and asks SQLite nothing more.
//!
//! The pass runs once at start-up and again after each metadata enrichment, when the
//! artwork cache may have new pictures. A picture is hashed again only when its file
//! changed (modification time), and its hash is forgotten when the file is gone.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::UNIX_EPOCH;

use caramel_db::{ArtworkBlurHash, Database};
use caramel_metadata::cache::{MAX_ARTWORK_FILE_BYTES, read_file_capped};
use tokio::sync::Notify;
use tracing::{debug, info, warn};

/// Suffixes of the cached pictures that get a hash: posters, backdrops and episode images,
/// as JPEG (or the lossless WebP of older versions). Logos are transparent drawings that
/// the apps show over a picture: they get none, like in Jellyfin's own lists.
const HASHED_SUFFIXES: [&str; 6] = [
    "_poster.jpg",
    "_backdrop.jpg",
    "_still.jpg",
    "_poster.webp",
    "_backdrop.webp",
    "_still.webp",
];

/// Whether a file of the artwork cache is a picture that gets a BlurHash.
#[must_use]
pub fn is_hashed_file(name: &str) -> bool {
    crate::metadata::is_valid_artwork_filename(name)
        && HASHED_SUFFIXES
            .iter()
            .any(|suffix| name.len() > suffix.len() && name.ends_with(suffix))
}

#[derive(Debug, Clone)]
struct Entry {
    modified_ms: i64,
    hash: Box<str>,
}

/// What one pass over the artwork cache did.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RefreshReport {
    /// Pictures hashed (new or changed files).
    pub computed: usize,
    /// Hashes forgotten because their file is gone.
    pub removed: usize,
    /// Pictures that could not be read or decoded.
    pub failed: usize,
}

/// BlurHash of each cached picture, by file name (`<media_id>_poster.jpg`…).
#[derive(Debug, Default)]
pub struct BlurHashes {
    by_file: RwLock<HashMap<Box<str>, Entry>>,
    /// One pass at a time.
    pass: tokio::sync::Mutex<()>,
}

impl BlurHashes {
    /// The BlurHash of a cached picture, when it was computed.
    #[must_use]
    pub fn get(&self, file: &str) -> Option<String> {
        let map = self.by_file.read().ok()?;
        map.get(file).map(|entry| entry.hash.to_string())
    }

    /// How many pictures have a hash in memory.
    #[must_use]
    pub fn len(&self) -> usize {
        self.by_file.read().map_or(0, |map| map.len())
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Read the hashes saved by earlier runs.
    pub async fn load(&self, db: &Database) {
        match db.list_artwork_blurhashes().await {
            Ok(rows) => {
                if let Ok(mut map) = self.by_file.write() {
                    map.clear();
                    map.extend(rows.into_iter().map(|row| {
                        (
                            row.file.into_boxed_str(),
                            Entry {
                                modified_ms: row.modified_ms,
                                hash: row.blurhash.into_boxed_str(),
                            },
                        )
                    }));
                }
            }
            Err(err) => warn!(error = %err, "failed to read the saved BlurHashes"),
        }
    }

    /// Hash every new or changed picture of `artwork_dir` and forget the hashes of the
    /// pictures that are gone.
    pub async fn refresh(&self, db: &Database, artwork_dir: &Path) -> RefreshReport {
        let _pass = self.pass.lock().await;
        let mut report = RefreshReport::default();
        let dir = artwork_dir.to_path_buf();
        let files = match tokio::task::spawn_blocking(move || list_pictures(&dir)).await {
            Ok(Ok(files)) => files,
            Ok(Err(err)) => {
                // No artwork cache yet (nothing enriched): nothing to hash.
                debug!(error = %err, "artwork cache not listed for BlurHashes");
                return report;
            }
            Err(err) => {
                warn!(error = %err, "listing the artwork cache panicked");
                return report;
            }
        };

        let gone: Vec<Box<str>> = self.by_file.read().map_or_else(
            |_| Vec::new(),
            |map| {
                map.keys()
                    .filter(|name| {
                        let name: &str = name;
                        !files.contains_key(name)
                    })
                    .cloned()
                    .collect()
            },
        );
        for name in gone {
            if let Err(err) = db.delete_artwork_blurhash(&name).await {
                warn!(file = %name, error = %err, "failed to forget a BlurHash");
                continue;
            }
            if let Ok(mut map) = self.by_file.write() {
                map.remove(&name);
            }
            report.removed += 1;
        }

        for (name, modified_ms) in files {
            let up_to_date = self.by_file.read().is_ok_and(|map| {
                map.get(name.as_str())
                    .is_some_and(|entry| entry.modified_ms == modified_ms)
            });
            if up_to_date {
                continue;
            }
            // Memory guard (CAR-224): each picture is decoded.
            caramel_core::load_guard::wait_turn(caramel_core::load_guard::METADATA).await;
            let path = artwork_dir.join(&name);
            let hashed = tokio::task::spawn_blocking(move || hash_file(&path)).await;
            let hash = match hashed {
                Ok(Ok(hash)) => hash,
                Ok(Err(err)) => {
                    debug!(file = %name, error = %err, "no BlurHash for this picture");
                    report.failed += 1;
                    continue;
                }
                Err(err) => {
                    warn!(file = %name, error = %err, "BlurHash task panicked");
                    report.failed += 1;
                    continue;
                }
            };
            let row = ArtworkBlurHash {
                file: name,
                modified_ms,
                blurhash: hash,
            };
            if let Err(err) = db.save_artwork_blurhash(&row).await {
                warn!(file = %row.file, error = %err, "failed to save a BlurHash");
                continue;
            }
            if let Ok(mut map) = self.by_file.write() {
                map.insert(
                    row.file.into_boxed_str(),
                    Entry {
                        modified_ms,
                        hash: row.blurhash.into_boxed_str(),
                    },
                );
            }
            report.computed += 1;
        }
        report
    }
}

/// Pictures of the artwork cache that get a hash, with their modification time.
fn list_pictures(dir: &Path) -> std::io::Result<HashMap<String, i64>> {
    let mut files = HashMap::new();
    for entry in std::fs::read_dir(dir)? {
        let Ok(entry) = entry else { continue };
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !is_hashed_file(&name) {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        files.insert(name, modified_ms(&meta));
    }
    Ok(files)
}

fn modified_ms(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}

fn hash_file(path: &Path) -> caramel_core::CaramelResult<String> {
    let bytes = read_file_capped(path, MAX_ARTWORK_FILE_BYTES)?;
    caramel_metadata::blurhash_of_image(&bytes)
}

/// Wakes the background pass. A wake sent while a pass runs is kept for the next one.
fn wake() -> &'static Notify {
    static WAKE: OnceLock<Notify> = OnceLock::new();
    WAKE.get_or_init(Notify::new)
}

/// Ask for a pass over the artwork cache (after an enrichment wrote new pictures).
pub fn request_refresh() {
    wake().notify_one();
}

/// Load the saved hashes, then run a pass now and after each [`request_refresh`], for as
/// long as the server runs.
pub fn spawn(hashes: Arc<BlurHashes>, db: Database, artwork_dir: PathBuf) {
    tokio::spawn(async move {
        hashes.load(&db).await;
        loop {
            let report = hashes.refresh(&db, &artwork_dir).await;
            if report != RefreshReport::default() {
                info!(
                    computed = report.computed,
                    removed = report.removed,
                    failed = report.failed,
                    total = hashes.len(),
                    "BlurHashes of the cached pictures updated"
                );
            }
            wake().notified().await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, ImageFormat, RgbImage};

    fn write_jpeg(path: &Path, rgb: [u8; 3]) {
        let img = DynamicImage::ImageRgb8(RgbImage::from_pixel(60, 90, image::Rgb(rgb)));
        img.save_with_format(path, ImageFormat::Jpeg)
            .expect("write jpeg");
    }

    #[test]
    fn only_posters_backdrops_and_episode_images_get_a_hash() {
        for name in [
            "0b8f_poster.jpg",
            "0b8f_backdrop.jpg",
            "0b8f_still.jpg",
            "0b8f_poster.webp",
        ] {
            assert!(is_hashed_file(name), "{name}");
        }
        for name in [
            "0b8f_logo_v2.webp",
            "person_123.jpg",
            "_poster.jpg",
            "0b8f_poster.jpg.tmp",
            "../x_poster.jpg",
        ] {
            assert!(!is_hashed_file(name), "{name}");
        }
    }

    #[tokio::test]
    async fn a_pass_hashes_new_pictures_skips_unchanged_ones_and_forgets_removed_ones() {
        let db = Database::connect_in_memory().await.expect("db");
        let dir = tempfile::tempdir().expect("tempdir");
        write_jpeg(&dir.path().join("a_poster.jpg"), [200, 40, 20]);
        write_jpeg(&dir.path().join("b_backdrop.jpg"), [20, 40, 200]);
        std::fs::write(dir.path().join("c_still.jpg"), b"not a picture").expect("write");
        std::fs::write(dir.path().join("a_logo_v2.webp"), b"logo").expect("write");

        let hashes = BlurHashes::default();
        let first = hashes.refresh(&db, dir.path()).await;
        assert_eq!(
            first,
            RefreshReport {
                computed: 2,
                removed: 0,
                failed: 1
            }
        );
        let poster = hashes.get("a_poster.jpg").expect("poster hash");
        assert!(
            poster.starts_with('T'),
            "portrait: 3 by 4 waves, got {poster}"
        );
        assert!(hashes.get("a_logo_v2.webp").is_none());

        // Nothing changed: nothing hashed again (the broken file is tried again, still broken).
        let second = hashes.refresh(&db, dir.path()).await;
        assert_eq!(second.computed, 0);

        // Saved: a new run finds the hashes without computing them.
        let reloaded = BlurHashes::default();
        reloaded.load(&db).await;
        assert_eq!(reloaded.get("a_poster.jpg"), Some(poster));
        assert_eq!(reloaded.len(), 2);

        std::fs::remove_file(dir.path().join("b_backdrop.jpg")).expect("remove");
        let third = hashes.refresh(&db, dir.path()).await;
        assert_eq!(third.removed, 1);
        assert!(hashes.get("b_backdrop.jpg").is_none());
        assert_eq!(db.list_artwork_blurhashes().await.expect("list").len(), 1);
    }

    #[tokio::test]
    async fn a_picture_written_again_gets_a_new_hash() {
        let db = Database::connect_in_memory().await.expect("db");
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("a_poster.jpg");
        write_jpeg(&path, [200, 40, 20]);
        let hashes = BlurHashes::default();
        hashes.refresh(&db, dir.path()).await;
        let red = hashes.get("a_poster.jpg").expect("hash");

        write_jpeg(&path, [20, 40, 200]);
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        std::fs::File::options()
            .write(true)
            .open(&path)
            .and_then(|f| f.set_modified(later))
            .expect("touch");
        let report = hashes.refresh(&db, dir.path()).await;
        assert_eq!(report.computed, 1);
        assert_ne!(hashes.get("a_poster.jpg").expect("hash"), red);
    }

    #[tokio::test]
    async fn no_artwork_cache_yet_is_not_an_error() {
        let db = Database::connect_in_memory().await.expect("db");
        let dir = tempfile::tempdir().expect("tempdir");
        let report = BlurHashes::default()
            .refresh(&db, &dir.path().join("artwork"))
            .await;
        assert_eq!(report, RefreshReport::default());
    }
}
