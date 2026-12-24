//! Parallel incremental media library scanner.
//!
//! Walks a [`Library::root_path`] in parallel using [`jwalk`], skips unchanged files by
//! comparing `(size_bytes, modified_at)` against `caramel-db`, parses filenames and probes
//! container headers in parallel with [`rayon`] + [`caramel_probe::probe_file`], persists
//! `media_items`, `media_files`, and `media_tracks`, and prunes vanished files and orphaned items.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Instant, SystemTime};

use caramel_core::{
    CaramelError, CaramelResult, Library, MediaFile, MediaItem, MediaKind, MediaTrack,
};
use caramel_db::Database;
use caramel_probe::bluray::{NoTitle, is_disc_folder_name as is_disc_folder};
use caramel_probe::disc_image::{NoFilm, film_of_image, is_disc_image};
use caramel_probe::{ProbeResult, probe_file};
use chrono::{DateTime, SubsecRound, Utc};
use jwalk::WalkDir;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use tracing::{debug, warn};
use uuid::Uuid;

use crate::is_supported_video;
use crate::parser::{
    ParsedEpisode, ParsedMedia, ParsedMovie, compute_sort_title, parse_media_path,
};
use crate::sidecar::{SubtitleIndex, external_subtitle_tracks, is_subtitle_file, video_stem_key};

/// Summary returned after scanning a library.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScanReport {
    /// Total supported video files discovered on disk.
    pub scanned_files: usize,
    /// Number of newly indexed files added to the database.
    pub added: usize,
    /// Number of existing files re-probed and updated in the database.
    pub updated: usize,
    /// Number of unchanged files skipped without re-probing.
    pub skipped_unchanged: usize,
    /// Number of vanished files deleted from the database.
    pub removed: usize,
    /// Files missing from disk but kept in the database because the scan could not be sure
    /// they were really deleted: a folder that could not be read, or too many files gone at
    /// once (a disk or network share going away). See [`scan_library`].
    #[serde(default)]
    pub kept_missing: usize,
    /// Video files whose names could not be parsed (samples, trailers, garbage).
    pub unrecognized: Vec<PathBuf>,
    /// Non-fatal per-file probe or persistence errors encountered during the scan.
    pub errors: Vec<String>,
    /// Total wall-clock duration of the scan in milliseconds.
    pub duration_ms: u64,
}

/// Live counters of a running scan, read by the server to show progress (onboarding scan).
///
/// Every field only grows during one scan; reading them while the scan runs is cheap.
#[derive(Debug, Default)]
pub struct ScanProgress {
    /// Supported video files found on disk (known once the folder walk is done).
    pub total_files: AtomicUsize,
    /// Files looked at so far: unchanged, probed, unrecognized or failed.
    pub processed_files: AtomicUsize,
    /// Video files whose names could not be read as a movie or an episode.
    pub unrecognized_files: AtomicUsize,
    /// Files that could not be probed.
    pub failed_files: AtomicUsize,
    /// Name of the last file being read (file name only, never the full path).
    pub current_file: std::sync::Mutex<Option<String>>,
}

impl ScanProgress {
    fn set_current(&self, path: &Path) {
        if let Ok(mut current) = self.current_file.lock() {
            *current = path.file_name().map(|n| n.to_string_lossy().into_owned());
        }
    }

    /// File name currently being read, if any.
    #[must_use]
    pub fn current(&self) -> Option<String> {
        self.current_file.lock().ok().and_then(|c| c.clone())
    }
}

const SKIPPED_WALK_DIRS: &[&str] = &[
    "@eadir",
    "#recycle",
    ".recycle",
    "certificate",
    "lost+found",
    ".trashes",
    ".spotlight-v100",
    "extras",
    "extra",
    "featurettes",
    "behind the scenes",
    "deleted scenes",
    "interviews",
    "shorts",
    "bonus",
    "samples",
    "trailers",
];

#[derive(Debug)]
struct DiscoveredFile {
    path: PathBuf,
    path_str: String,
    size_bytes: i64,
    modified_at: DateTime<Utc>,
    /// When the file arrived in the library: its creation time on disk, else its last
    /// change, never later than now (see [`file_added_at`]).
    added_at: DateTime<Utc>,
    /// Subtitle files stored next to the video (see [`crate::sidecar`]).
    sidecars: Vec<PathBuf>,
}

#[derive(Debug)]
struct PendingProbe {
    file: DiscoveredFile,
    existing_file_id: Option<Uuid>,
    existing_created_at: Option<DateTime<Utc>>,
}

#[derive(Debug)]
struct ReadyProbe {
    file: DiscoveredFile,
    existing_file_id: Option<Uuid>,
    existing_created_at: Option<DateTime<Utc>>,
    parsed: ParsedMedia,
    probe: ProbeResult,
}

#[derive(Debug)]
enum ProbeOutcome {
    Ready(Box<ReadyProbe>),
    Unrecognized(PathBuf),
    /// The file, and what went wrong.
    Error(PathBuf, String),
}

/// Perform a parallel incremental scan of `library`, persisting new/modified media into `db`
/// and cleaning up vanished files and orphaned catalog entries.
pub async fn scan_library(db: &Database, library: &Library) -> CaramelResult<ScanReport> {
    scan_library_with_progress(db, library, None).await
}

/// [`scan_library`], updating `progress` as files are looked at.
pub async fn scan_library_with_progress(
    db: &Database,
    library: &Library,
    progress: Option<Arc<ScanProgress>>,
) -> CaramelResult<ScanReport> {
    // One scan per library at a time: the watcher, the tray and HTTP routes can all trigger
    // scans, and two overlapping scans could create the same item twice or prune an item the
    // other one has created but not yet attached its file to.
    let lock = library_scan_lock(library.id);
    let _guard = lock.lock().await;
    let _running = RunningScan::start();
    let started = Instant::now();
    let root = PathBuf::from(&library.root_path);

    if !root.exists() {
        return Err(CaramelError::NotFound(format!(
            "library root path does not exist: {}",
            root.display()
        )));
    }
    if !root.is_dir() {
        return Err(CaramelError::Validation(format!(
            "library root path is not a directory: {}",
            root.display()
        )));
    }
    if is_unmounted_volume(&root) {
        return Err(offline_error(&root, "the disk or share is not mounted"));
    }

    // 1. Load existing files for incremental diffing
    let existing_files_vec = db.list_library_files(library.id).await?;
    let existing_files: HashMap<String, MediaFile> = existing_files_vec
        .iter()
        .map(|f| (f.path.clone(), f.clone()))
        .collect();

    // 2. Walk directory tree in parallel via jwalk (off the Tokio async executor)
    let root_for_walk = root.clone();
    let Walk {
        files: discovered,
        errors: walk_errors,
        gaps: mut walk_gaps,
        mounts,
    } = tokio::task::spawn_blocking(move || walk_library_files(&root_for_walk))
        .await
        .map_err(|err| CaramelError::Internal(format!("scanner walk task panicked: {err}")))?;

    let mut unmounted_inside = Vec::new();
    for mount in missing_mounts(library.id, &mounts) {
        walk_gaps.add(Some(&mount));
        unmounted_inside.push(format!(
            "disk inside the library is not mounted, its files are kept: {}",
            mount.display()
        ));
    }

    // A share that goes away during the walk looks like an empty folder (CAR-199): every
    // title would be deleted, and with it what each account watched. Nothing is deleted
    // from a library whose folder is empty (nothing but hidden files) while titles were
    // indexed from it: an unmounted share leaves exactly that. A folder that still holds
    // something but no video (a downloads folder emptied of its films) goes through the
    // mass-vanish check below instead.
    if discovered.is_empty() && !existing_files.is_empty() && is_empty_dir(&root) {
        return Err(offline_error(
            &root,
            &format!(
                "no video file found, {} indexed files kept",
                existing_files.len()
            ),
        ));
    }

    if let Some(p) = &progress {
        p.total_files.store(discovered.len(), Ordering::Relaxed);
    }
    let mut report = ScanReport {
        scanned_files: discovered.len(),
        errors: walk_errors,
        ..ScanReport::default()
    };
    for msg in unmounted_inside {
        warn!(library_id = %library.id, error = %msg);
        report.errors.push(msg);
    }

    // Subtitle files next to the video can appear or vanish without the video changing.
    let mut external_subtitles = db.list_library_external_subtitle_paths(library.id).await?;

    // Every file's arrival date, applied to its title once the files are saved (step 6).
    let added_dates: Vec<(String, DateTime<Utc>)> = discovered
        .iter()
        .map(|f| (f.path_str.clone(), f.added_at))
        .collect();

    // 3. Diff discovered files against DB state
    let mut seen_paths: HashSet<String> = HashSet::with_capacity(discovered.len());
    let mut pending: Vec<PendingProbe> = Vec::new();

    for file in discovered {
        seen_paths.insert(file.path_str.clone());
        if let Some(existing) = existing_files.get(&file.path_str) {
            if existing.size_bytes == file.size_bytes && existing.modified_at == file.modified_at {
                report.skipped_unchanged += 1;
                if let Some(p) = &progress {
                    p.processed_files.fetch_add(1, Ordering::Relaxed);
                }
                let mut stored = external_subtitles.remove(&existing.id).unwrap_or_default();
                let mut found: Vec<String> = file
                    .sidecars
                    .iter()
                    .map(|p| p.to_string_lossy().into_owned())
                    .collect();
                // A file keeps its number when others come, so the numbers follow no order.
                stored.sort_unstable();
                found.sort_unstable();
                if stored != found {
                    debug!(path = %file.path.display(), "refreshing external subtitles");
                    let tracks = external_subtitle_tracks(existing.id, &file.path, &file.sidecars);
                    if let Err(err) = db
                        .replace_external_subtitle_tracks(existing.id, tracks)
                        .await
                    {
                        let msg = format!(
                            "failed to update subtitles of {}: {err}",
                            file.path.display()
                        );
                        warn!(error = %msg);
                        report.errors.push(msg);
                    }
                }
                continue;
            }
            pending.push(PendingProbe {
                file,
                existing_file_id: Some(existing.id),
                existing_created_at: Some(existing.created_at),
            });
        } else {
            pending.push(PendingProbe {
                file,
                existing_file_id: None,
                existing_created_at: None,
            });
        }
    }

    // 4. Parse filenames & probe headers, a batch of files at a time (skip when nothing
    //    changed), and 5. persist each batch before the next one is read.
    if !pending.is_empty() {
        // Files of one folder sit next to each other on a disk: read in path order, the
        // head of a mechanical drive moves less than in the order the walk found them.
        pending.sort_by(|a, b| a.file.path.cmp(&b.file.path));
        let pool = probe_pool();
        // Only load the CatalogIndex if something is persisted.
        let mut catalog: Option<CatalogIndex> = None;
        let mut pending = pending.into_iter();

        loop {
            let batch: Vec<PendingProbe> = pending.by_ref().take(PROBE_BATCH_FILES).collect();
            if batch.is_empty() {
                break;
            }
            // Memory guard (CAR-224): wait for room before reading the next batch, and read
            // it one file at a time while a film is being watched or memory is short.
            caramel_core::load_guard::wait_turn(caramel_core::load_guard::SCAN).await;
            let root_for_parse = root.clone();
            let progress_for_probe = progress.clone();
            let pool = if caramel_core::load_guard::go_slow() {
                None
            } else {
                pool.clone()
            };
            let outcomes: Vec<ProbeOutcome> = tokio::task::spawn_blocking(move || {
                let probe_one = |item: PendingProbe| {
                    let Some(p) = progress_for_probe.as_deref() else {
                        return process_candidate(&root_for_parse, item);
                    };
                    p.set_current(&item.file.path);
                    let outcome = process_candidate(&root_for_parse, item);
                    match &outcome {
                        ProbeOutcome::Unrecognized(_) => {
                            p.unrecognized_files.fetch_add(1, Ordering::Relaxed);
                        }
                        ProbeOutcome::Error(..) => {
                            p.failed_files.fetch_add(1, Ordering::Relaxed);
                        }
                        ProbeOutcome::Ready(_) => {}
                    }
                    p.processed_files.fetch_add(1, Ordering::Relaxed);
                    outcome
                };
                match pool {
                    Some(pool) => pool.install(|| batch.into_par_iter().map(probe_one).collect()),
                    None => batch.into_iter().map(probe_one).collect(),
                }
            })
            .await
            .map_err(|err| CaramelError::Internal(format!("scanner probe task panicked: {err}")))?;

            for outcome in outcomes {
                match outcome {
                    ProbeOutcome::Unrecognized(path) => {
                        debug!(path = %path.display(), "skipping unrecognized media file");
                        report.unrecognized.push(path);
                    }
                    ProbeOutcome::Error(path, msg) => {
                        walk_gaps.add_disc_of(&path);
                        warn!(error = %msg, "failed to probe media file");
                        report.errors.push(msg);
                    }
                    ProbeOutcome::Ready(ready) => {
                        let catalog_ref = match catalog.as_mut() {
                            Some(c) => c,
                            None => {
                                let loaded =
                                    CatalogIndex::load(db, library.id, &root, &existing_files_vec)
                                        .await?;
                                catalog.insert(loaded)
                            }
                        };
                        let ReadyProbe {
                            file,
                            existing_file_id,
                            existing_created_at,
                            parsed,
                            probe,
                        } = *ready;
                        let is_update = existing_file_id.is_some();
                        match persist_probed_file(
                            db,
                            catalog_ref,
                            library.id,
                            &file,
                            existing_file_id,
                            existing_created_at,
                            &parsed,
                            &probe,
                        )
                        .await
                        {
                            Ok(()) => {
                                if is_update {
                                    report.updated += 1;
                                } else {
                                    report.added += 1;
                                }
                            }
                            Err(err) => {
                                walk_gaps.add_disc_of(&file.path);
                                let msg =
                                    format!("failed to persist {}: {err}", file.path.display());
                                warn!(error = %msg);
                                report.errors.push(msg);
                            }
                        }
                    }
                }
            }
        }
    }

    // 6. Remove vanished files & prune orphaned media items. Probing can take minutes: the
    //    folder is checked again, a disk unplugged meanwhile deletes nothing (CAR-199).
    if !is_readable_dir(&root) || is_unmounted_volume(&root) {
        return Err(offline_error(&root, "the folder went away during the scan"));
    }
    let mut vanished: Vec<&String> = Vec::new();
    for old_path in existing_files.keys() {
        if seen_paths.contains(old_path) {
            continue;
        }
        if walk_gaps.covers(Path::new(old_path)) {
            // Its folder (or the file itself) could not be read: not proof it is gone.
            report.kept_missing += 1;
        } else {
            vanished.push(old_path);
        }
    }
    match mass_vanish_check(library.id, existing_files.len(), &vanished) {
        VanishVerdict::Delete => {
            for old_path in vanished {
                if db.delete_media_file_by_path(old_path).await? {
                    report.removed += 1;
                }
            }
        }
        VanishVerdict::Hold => {
            let msg = format!(
                "{} of {} files are missing at once: kept until a later scan finds the same \
                 files missing (a disk or share going away looks like this)",
                vanished.len(),
                existing_files.len()
            );
            warn!(library_id = %library.id, error = %msg);
            report.kept_missing += vanished.len();
            report.errors.push(msg);
        }
    }

    // Always prune: a re-probed file can move to another item and leave the old one empty,
    // even when no file vanished from disk.
    let pruned = db.delete_orphaned_media_items(library.id).await?;
    if pruned > 0 {
        debug!(library_id = %library.id, pruned, "pruned orphaned media items");
    }

    // A file moved or renamed (here, or into another library) keeps what each account did
    // with its title: watched, progress, collections (CAR-129). Cheap when nothing moved.
    match db.restore_moved_history(library.id).await {
        Ok(restored) if restored > 0 => {
            debug!(library_id = %library.id, restored, "kept history of moved files");
        }
        Ok(_) => {}
        Err(err) => {
            let msg = format!("failed to keep the history of moved files: {err}");
            warn!(error = %msg);
            report.errors.push(msg);
        }
    }

    // 7. Date titles by their files' arrival, not by the scan that found them. Also runs
    // for unchanged files, so a library scanned before this existed is fixed on its next
    // scan. Only rows whose date really changes are written.
    match db.sync_added_dates(library.id, &added_dates).await {
        Ok(changed) if changed > 0 => {
            debug!(library_id = %library.id, changed, "dated titles from their files");
        }
        Ok(_) => {}
        Err(err) => {
            let msg = format!("failed to date titles from their files: {err}");
            warn!(error = %msg);
            report.errors.push(msg);
        }
    }

    // Row counts moved: let SQLite refresh the statistics its query planner relies on.
    if (report.added > 0 || report.removed > 0 || pruned > 0)
        && let Err(err) = db.optimize().await
    {
        debug!(error = %err, "SQLite optimize after scan failed");
    }

    report.duration_ms = started.elapsed().as_millis() as u64;
    Ok(report)
}

/// Files probed, then persisted, before the next ones are read. A first scan of a big
/// library used to keep the probe result of every file in memory until the last one was
/// read, and nothing showed in the app before that.
const PROBE_BATCH_FILES: usize = 64;

/// How many files are probed at once: `CARAMEL_SCAN_PROBE_THREADS`, or half the cores
/// (between 1 and 4). A probe reads a few places of a file: more readers than that only
/// make the head of a mechanical drive jump between files, and a scan must leave cores
/// to whoever is watching a film.
fn probe_threads() -> usize {
    std::env::var("CARAMEL_SCAN_PROBE_THREADS")
        .ok()
        .and_then(|raw| raw.trim().parse::<usize>().ok())
        .filter(|n| *n > 0)
        .map_or_else(
            || {
                let cores = std::thread::available_parallelism().map_or(2, usize::from);
                (cores / 2).clamp(1, 4)
            },
            |n| n.min(32),
        )
}

/// The scanner's own small thread pool, apart from rayon's global one (as wide as the
/// machine, and shared with the video conversions). `None` when its threads cannot be
/// started right now (a NAS short of memory): the scan then probes one file at a time,
/// and the next scan tries again.
fn probe_pool() -> Option<Arc<rayon::ThreadPool>> {
    static POOL: OnceLock<Arc<rayon::ThreadPool>> = OnceLock::new();
    if let Some(pool) = POOL.get() {
        return Some(Arc::clone(pool));
    }
    let built = rayon::ThreadPoolBuilder::new()
        .num_threads(probe_threads())
        .thread_name(|i| format!("caramel-probe-{i}"))
        .build()
        .map_err(|err| warn!(error = %err, "scanner probe threads did not start"))
        .ok()?;
    Some(Arc::clone(POOL.get_or_init(|| Arc::new(built))))
}

/// Number of library scans running now, whatever started them (menu bar, web page, API,
/// folder watcher, start-up). Watch it to show that Caramel is scanning.
#[must_use]
pub fn running_scans() -> tokio::sync::watch::Receiver<usize> {
    running_scans_sender().subscribe()
}

fn running_scans_sender() -> &'static tokio::sync::watch::Sender<usize> {
    static RUNNING: OnceLock<tokio::sync::watch::Sender<usize>> = OnceLock::new();
    RUNNING.get_or_init(|| tokio::sync::watch::Sender::new(0))
}

/// Counts one scan in [`running_scans`] while it lives, also if the scan fails or panics.
struct RunningScan;

impl RunningScan {
    fn start() -> Self {
        running_scans_sender().send_modify(|n| *n += 1);
        Self
    }
}

impl Drop for RunningScan {
    fn drop(&mut self) {
        running_scans_sender().send_modify(|n| *n = n.saturating_sub(1));
    }
}

/// Return the per-library async mutex shared by [`scan_library`] and metadata enrichment.
///
/// Holding this lock prevents concurrent scans and metadata enrichment runs on the same
/// library from overwriting each other's `media_items` fields.
#[must_use]
pub fn library_scan_lock(library_id: Uuid) -> Arc<tokio::sync::Mutex<()>> {
    static LOCKS: OnceLock<std::sync::Mutex<HashMap<Uuid, Arc<tokio::sync::Mutex<()>>>>> =
        OnceLock::new();
    let mut locks = LOCKS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    Arc::clone(locks.entry(library_id).or_default())
}

/// Below this many missing files, a scan deletes them at once whatever the share of the
/// library they are: deleting a few films by hand must not wait for a second scan.
const MASS_VANISH_MIN_FILES: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VanishVerdict {
    Delete,
    Hold,
}

/// Whether the files missing from disk can be deleted from the database now.
///
/// More than half of a library gone at once (and at least [`MASS_VANISH_MIN_FILES`]) is far
/// more often a disk, NAS share or network that went away than a real deletion (CAR-199):
/// the files are held back, and deleted only when a later scan finds exactly the same files
/// missing. Held sets are kept in memory: after a restart the next scan only holds again.
fn mass_vanish_check(library_id: Uuid, indexed: usize, vanished: &[&String]) -> VanishVerdict {
    static HELD: OnceLock<std::sync::Mutex<HashMap<Uuid, u64>>> = OnceLock::new();
    let mut held = HELD
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);

    let massive = vanished.len() >= MASS_VANISH_MIN_FILES && vanished.len() * 2 > indexed;
    if !massive {
        held.remove(&library_id);
        return VanishVerdict::Delete;
    }
    let fingerprint = {
        use std::hash::{Hash, Hasher};
        let mut sorted: Vec<&String> = vanished.to_vec();
        sorted.sort_unstable();
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        sorted.hash(&mut hasher);
        hasher.finish()
    };
    if held.get(&library_id) == Some(&fingerprint) {
        held.remove(&library_id);
        VanishVerdict::Delete
    } else {
        held.insert(library_id, fingerprint);
        VanishVerdict::Hold
    }
}

/// The error of a library whose folder is offline: nothing of it is deleted.
fn offline_error(root: &Path, why: &str) -> CaramelError {
    CaramelError::NotFound(format!(
        "library folder offline, nothing deleted: {} ({why}). Plug the disk or share back \
         in and scan again; to forget these titles, remove the library",
        root.display()
    ))
}

/// The folder lists no entry but hidden ones (`.DS_Store`, `.localized`), or cannot be listed.
fn is_empty_dir(root: &Path) -> bool {
    match std::fs::read_dir(root) {
        Ok(entries) => !entries
            .flatten()
            .any(|e| !e.file_name().to_string_lossy().starts_with('.')),
        Err(_) => true,
    }
}

/// The folder exists and its entries can be listed right now.
fn is_readable_dir(root: &Path) -> bool {
    std::fs::read_dir(root).is_ok()
}

/// macOS: a library under `/Volumes/<name>` whose `<name>` folder is left behind but no
/// longer a mount point (same device as `/Volumes`): the disk or share was unplugged.
/// A symlink there (the startup disk, `Macintosh HD`) is never taken for one.
#[cfg(target_os = "macos")]
fn is_unmounted_volume(root: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let volumes = Path::new("/Volumes");
    let Ok(rest) = root.strip_prefix(volumes) else {
        return false;
    };
    let Some(name) = rest.components().next() else {
        return false;
    };
    let mount = volumes.join(name);
    let (Ok(mount_meta), Ok(volumes_meta)) = (
        std::fs::symlink_metadata(&mount),
        std::fs::metadata(volumes),
    ) else {
        return false;
    };
    mount_meta.is_dir() && mount_meta.dev() == volumes_meta.dev()
}

#[cfg(not(target_os = "macos"))]
fn is_unmounted_volume(_root: &Path) -> bool {
    false
}

/// What a walk of the library folder found.
struct Walk {
    files: Vec<DiscoveredFile>,
    errors: Vec<String>,
    gaps: WalkGaps,
    /// Folders inside the library that are another disk's mount point.
    mounts: Vec<PathBuf>,
}

/// Disks seen mounted inside each library by earlier scans of this run. One that is no
/// longer a mount point (an empty folder left behind) or gone is a gap: its files are kept.
/// In memory only: after a restart, a disk already unplugged is not known.
fn missing_mounts(library_id: Uuid, mounted_now: &[PathBuf]) -> Vec<PathBuf> {
    static KNOWN: OnceLock<std::sync::Mutex<HashMap<Uuid, HashSet<PathBuf>>>> = OnceLock::new();
    let mut known = KNOWN
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let entry = known.entry(library_id).or_default();
    let missing: Vec<PathBuf> = entry
        .iter()
        .filter(|m| !mounted_now.contains(m))
        .cloned()
        .collect();
    entry.extend(mounted_now.iter().cloned());
    missing
}

/// Parts of the library the walk could not read: a file missing from the walk under one of
/// them may still be on disk, so it is not deleted.
#[derive(Debug, Default)]
struct WalkGaps {
    /// An error without a path: nothing missing can be trusted.
    everything: bool,
    paths: Vec<PathBuf>,
}

impl WalkGaps {
    fn add(&mut self, path: Option<&Path>) {
        match path {
            Some(p) => self.paths.push(p.to_path_buf()),
            None => self.everything = true,
        }
    }

    /// The film of a disc folder can move from one of its files to another (its longest stream
    /// file, then its playlist). When the new one could not be added, the old one is kept:
    /// deleting it would take the title and its watch history with it (`CAR-389`).
    fn add_disc_of(&mut self, path: &Path) {
        if let Some(bdmv) = caramel_probe::bluray::disc_folder_of(path) {
            self.add(Some(bdmv));
        }
    }

    fn covers(&self, path: &Path) -> bool {
        self.everything || self.paths.iter().any(|gap| path.starts_with(gap))
    }
}

/// Whether the library folder itself is a `BDMV` folder: the film's name is the folder
/// above it, out of the library, so nothing in it is added.
fn root_is_disc_folder(root: &Path) -> bool {
    root.file_name().is_some_and(is_disc_folder)
}

/// The folder walk the scanner uses: hidden folders, NAS system folders and extras skipped.
/// A `BDMV` folder is yielded but not walked: its film is read from its playlists.
fn library_walker(root: &Path) -> WalkDir {
    WalkDir::new(root).skip_hidden(true).process_read_dir(
        |_depth, _path, _read_dir_state, children| {
            children.retain(|entry_res| match entry_res {
                Ok(entry) if entry.file_type.is_dir() => {
                    let name = entry.file_name.to_string_lossy().to_ascii_lowercase();
                    !SKIPPED_WALK_DIRS.contains(&name.as_str())
                }
                _ => true,
            });
            for entry in children.iter_mut().flatten() {
                if entry.file_type.is_dir() && is_disc_folder(&entry.file_name) {
                    entry.read_children = None;
                }
            }
        },
    )
}

/// Count the video files a scan of `root` would look at, stopping at `limit` files or at
/// `deadline`.
///
/// Returns the count and whether it stopped early. Blocking: call it from `spawn_blocking`.
/// Reads folder entries only (no file is opened), so every disc image counts, film or not.
#[must_use]
pub fn count_video_files(root: &Path, limit: usize, deadline: Option<Instant>) -> (usize, bool) {
    let mut count = 0usize;
    if root_is_disc_folder(root) {
        return (0, false);
    }
    for entry in library_walker(root).into_iter().flatten() {
        if deadline.is_some_and(|d| Instant::now() >= d) {
            return (count, true);
        }
        let disc = entry.file_type.is_dir() && entry.depth > 0 && is_disc_folder(&entry.file_name);
        let video = |path: &Path| is_supported_video(path) || is_disc_image(path);
        if disc || (entry.file_type.is_file() && video(&entry.path())) {
            count += 1;
            if count >= limit {
                return (count, true);
            }
        }
    }
    (count, false)
}

fn walk_library_files(root: &Path) -> Walk {
    let mut files = Vec::new();
    let mut subtitles = Vec::new();
    let mut errors = Vec::new();
    let mut gaps = WalkGaps::default();
    // Device of each folder walked, to find disks mounted inside the library.
    let mut dir_devices: HashMap<PathBuf, u64> = HashMap::new();
    let mut mounts: Vec<PathBuf> = Vec::new();

    if root_is_disc_folder(root) {
        gaps.add(Some(root));
        let msg = format!(
            "{} is the BDMV folder of a Blu-ray disc: add the folder above it to the library",
            root.display()
        );
        warn!(error = %msg, "library folder skipped");
        errors.push(msg);
        return Walk {
            files,
            errors,
            gaps,
            mounts,
        };
    }

    let walker = library_walker(root);

    for entry_res in walker {
        let entry = match entry_res {
            Ok(e) => e,
            Err(err) => {
                gaps.add(err.path());
                errors.push(format!("walk error: {err}"));
                continue;
            }
        };

        // jwalk yields a folder it could not list as `Ok`, with the error on the side: a
        // share dropping mid-walk, a permission, an I/O error. Its files are then missing
        // from the walk without being gone.
        if let Some(err) = entry.read_children.as_ref().and_then(|rc| rc.error()) {
            let dir = entry.path();
            gaps.add(Some(err.path().unwrap_or(&dir)));
            errors.push(format!("walk error: {err}"));
            continue;
        }

        if entry.file_type.is_dir() && entry.depth > 0 && is_disc_folder(&entry.file_name) {
            // A Blu-ray disc copy: one film, the stream file of its main playlist. When none
            // can be read, what was found under it before is kept.
            let bdmv = entry.path();
            match caramel_probe::bluray::main_title(&bdmv) {
                Ok(title) => match std::fs::metadata(&title.path) {
                    Ok(meta) => {
                        let mut file = discovered(title.path, &meta);
                        if let Some(why) = title.incomplete {
                            warn!(
                                disc = %bdmv.display(),
                                playlist = title.playlist,
                                reason = %why,
                                "a part of this Blu-ray film is in other stream files, which \
                                 cannot be joined: only the longest plays"
                            );
                        }
                        // A film cut over several stream files: theirs, not the playlist's.
                        if let Some(film) = title.joined {
                            file.size_bytes = i64::try_from(film.size()).unwrap_or(i64::MAX);
                            if let Some(modified) = film.modified() {
                                file.modified_at = system_time_to_utc_micros(modified);
                            }
                        }
                        files.push(file);
                    }
                    Err(err) => {
                        gaps.add(Some(&bdmv));
                        errors.push(format!("metadata error for {}: {err}", bdmv.display()));
                    }
                },
                Err(why @ NoTitle::Split { .. }) => {
                    // Playing the longest clip would show a part of the film (`CAR-380`).
                    gaps.add(Some(&bdmv));
                    let msg = format!("{} not added: {why}", bdmv.display());
                    warn!(error = %msg, "Blu-ray disc skipped");
                    errors.push(msg);
                }
                Err(NoTitle::Unreadable) => gaps.add(Some(&bdmv)),
            }
            continue;
        }
        if entry.file_type.is_dir() {
            if let Some(dev) = device_of(&entry.path()) {
                let parent_dev = dir_devices.get(entry.parent_path()).copied();
                if entry.depth > 0 && parent_dev.is_some_and(|p| p != dev) {
                    mounts.push(entry.path());
                }
                dir_devices.insert(entry.path(), dev);
            }
            continue;
        }
        if !entry.file_type.is_file() {
            continue;
        }

        let path = entry.path();
        if is_subtitle_file(&path) {
            subtitles.push(path);
            continue;
        }
        let image = is_disc_image(&path);
        if !image && !is_supported_video(&path) {
            continue;
        }

        let meta = match entry.metadata() {
            Ok(m) => m,
            Err(err) => {
                gaps.add(Some(&path));
                errors.push(format!("metadata error for {}: {err}", path.display()));
                continue;
            }
        };

        if image {
            files.extend(film_in_image(path, &meta, &mut errors, &mut gaps));
        } else {
            files.push(discovered(path, &meta));
        }
    }

    if !subtitles.is_empty() {
        let index = SubtitleIndex::new(subtitles);
        let mut stems_per_dir: HashMap<PathBuf, Vec<String>> = HashMap::new();
        for file in &files {
            if let Some(dir) = file.path.parent() {
                stems_per_dir
                    .entry(dir.to_path_buf())
                    .or_default()
                    .push(video_stem_key(&file.path));
            }
        }
        for file in &mut files {
            let stems = file
                .path
                .parent()
                .and_then(|d| stems_per_dir.get(d))
                .map_or(&[][..], Vec::as_slice);
            file.sidecars = index.for_video(&file.path, stems);
        }
    }

    Walk {
        files,
        errors,
        gaps,
        mounts,
    }
}

/// The film of a disc image (`CAR-106`): a title whose file is the image. An image that is no
/// film disc is ignored; one that Caramel cannot play is reported. Either way, a title already
/// read from that path is kept: the image may be half copied, or on a failing disk.
fn film_in_image(
    path: PathBuf,
    meta: &std::fs::Metadata,
    errors: &mut Vec<String>,
    gaps: &mut WalkGaps,
) -> Option<DiscoveredFile> {
    match film_of_image(&path) {
        Ok(film) => {
            if let Some(why) = film.incomplete() {
                warn!(
                    image = %path.display(),
                    reason = %why,
                    "a part of this Blu-ray film is in other stream files, which cannot be \
                     joined: only the longest plays"
                );
            }
            let mut file = discovered(path, meta);
            // The film's, as when it is played, not the image's.
            file.size_bytes = i64::try_from(film.size()).unwrap_or(i64::MAX);
            Some(file)
        }
        Err(why) => {
            gaps.add(Some(&path));
            if why == NoFilm::NotADisc {
                debug!(image = %path.display(), "not a film disc, ignored");
            } else {
                let msg = format!("{} not added: {why}", path.display());
                warn!(error = %msg, "disc image skipped");
                errors.push(msg);
            }
            None
        }
    }
}

fn discovered(path: PathBuf, meta: &std::fs::Metadata) -> DiscoveredFile {
    let size_bytes = i64::try_from(meta.len()).unwrap_or(i64::MAX);
    let modified_at = meta
        .modified()
        .map(system_time_to_utc_micros)
        .unwrap_or_else(|_| Utc::now().trunc_subsecs(6));
    let added_at = file_added_at(meta, Utc::now().trunc_subsecs(6));
    let path_str = path.to_string_lossy().into_owned();
    DiscoveredFile {
        path,
        path_str,
        size_bytes,
        modified_at,
        added_at,
        sidecars: Vec::new(),
    }
}

/// The device a folder lives on (`st_dev`), to tell a mount point from a plain folder.
#[cfg(unix)]
fn device_of(path: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).ok().map(|m| m.dev())
}

#[cfg(not(unix))]
fn device_of(_path: &Path) -> Option<u64> {
    None
}

/// The date a file was added to the library, as Jellyfin dates it (`DateCreated`, from the
/// file's creation time by default): the creation (birth) time on disk, else the last change
/// when the file system does not keep one. A date in the future (wrong clock on the machine
/// that copied the file) is clamped to `now`. A date before [`EARLIEST_ADDED_AT`] (1970 from
/// an archive, an upload date kept by a downloader) says nothing about when the file arrived:
/// `now` is returned, which never moves a stored date (dates only move back, see
/// `Database::sync_added_dates`).
fn file_added_at(meta: &std::fs::Metadata, now: DateTime<Utc>) -> DateTime<Utc> {
    let plausible = |at: SystemTime| {
        let at = system_time_to_utc_micros(at);
        (at.timestamp() >= EARLIEST_ADDED_AT).then_some(at)
    };
    meta.created()
        .ok()
        .and_then(plausible)
        .or_else(|| meta.modified().ok().and_then(plausible))
        .map_or(now, |at| at.min(now))
}

/// 1 January 2000, UTC: no file of a media library arrived on its server before that.
const EARLIEST_ADDED_AT: i64 = 946_684_800;

fn system_time_to_utc_micros(st: SystemTime) -> DateTime<Utc> {
    DateTime::<Utc>::from(st).trunc_subsecs(6)
}

fn process_candidate(root: &Path, candidate: PendingProbe) -> ProbeOutcome {
    let rel_path = candidate
        .file
        .path
        .strip_prefix(root)
        .unwrap_or(&candidate.file.path);

    let parsed = parse_media_path(rel_path);
    if matches!(parsed, ParsedMedia::Unrecognized) {
        return ProbeOutcome::Unrecognized(candidate.file.path);
    }

    match probe_file(&candidate.file.path) {
        Ok(probe) => ProbeOutcome::Ready(Box::new(ReadyProbe {
            file: candidate.file,
            existing_file_id: candidate.existing_file_id,
            existing_created_at: candidate.existing_created_at,
            parsed,
            probe,
        })),
        Err(err) => {
            let msg = format!("probe failed for {}: {err}", candidate.file.path.display());
            ProbeOutcome::Error(candidate.file.path, msg)
        }
    }
}

/// In-memory lookup index of existing items in a library to avoid duplicate Movies/Series/Seasons/Episodes.
///
/// Movies and series are indexed both by their current title and by the title parsed from the
/// files already attached to them. Metadata enrichment replaces the parsed title with TMDB's
/// (`Avatar Fire And Ash` becomes `Avatar: Fire and Ash`), so a lookup by current title alone
/// misses on the next re-probe and creates a duplicate item.
struct CatalogIndex {
    movies: HashMap<(String, Option<i32>), Uuid>,
    movie_items: HashMap<Uuid, MediaItem>,
    series: HashMap<String, Uuid>,
    seasons: HashMap<(Uuid, i32), MediaItem>,
    episodes: HashMap<(Uuid, i32), MediaItem>,
}

impl CatalogIndex {
    async fn load(
        db: &Database,
        library_id: Uuid,
        root: &Path,
        files: &[MediaFile],
    ) -> CaramelResult<Self> {
        let items = db.list_library_media_items(library_id).await?;
        let mut idx = Self {
            movies: HashMap::new(),
            movie_items: HashMap::new(),
            series: HashMap::new(),
            seasons: HashMap::new(),
            episodes: HashMap::new(),
        };
        let mut parents: HashMap<Uuid, (MediaKind, Option<Uuid>)> = HashMap::new();

        for item in items {
            parents.insert(item.id, (item.kind, item.parent_id));
            match item.kind {
                MediaKind::Movie => {
                    idx.movies
                        .insert((item.title.to_lowercase(), item.year), item.id);
                    idx.movie_items.insert(item.id, item);
                }
                MediaKind::Series => {
                    idx.series.insert(item.title.to_lowercase(), item.id);
                }
                MediaKind::Season => {
                    if let (Some(parent_id), Some(season_num)) =
                        (item.parent_id, item.season_number)
                    {
                        idx.seasons.insert((parent_id, season_num), item);
                    }
                }
                MediaKind::Episode => {
                    if let (Some(parent_id), Some(ep_num)) = (item.parent_id, item.episode_number) {
                        idx.episodes.insert((parent_id, ep_num), item);
                    }
                }
            }
        }

        // Alias keys from the filenames already in the library, so a renamed item still matches.
        // They override title keys: a file-backed item must win over an empty leftover that
        // happens to carry the parsed title, or the file would move onto the leftover.
        for file in files {
            let path = Path::new(&file.path);
            let rel = path.strip_prefix(root).unwrap_or(path);
            match parse_media_path(rel) {
                ParsedMedia::Movie(movie) => {
                    if idx.movie_items.contains_key(&file.media_item_id) {
                        idx.movies
                            .insert((movie.title.to_lowercase(), movie.year), file.media_item_id);
                    }
                }
                ParsedMedia::Episode(ep) => {
                    let series_id = parents
                        .get(&file.media_item_id)
                        .and_then(|(_, season)| *season)
                        .and_then(|season| parents.get(&season))
                        .and_then(|(_, series)| *series)
                        .filter(|series| {
                            matches!(parents.get(series), Some((MediaKind::Series, _)))
                        });
                    if let Some(series_id) = series_id {
                        idx.series.insert(ep.show_title.to_lowercase(), series_id);
                    }
                }
                ParsedMedia::Unrecognized => {}
            }
        }

        Ok(idx)
    }

    async fn resolve_movie(
        &mut self,
        db: &Database,
        library_id: Uuid,
        parsed: &ParsedMovie,
        runtime_seconds: Option<i64>,
    ) -> CaramelResult<Uuid> {
        let key = (parsed.title.to_lowercase(), parsed.year);
        let now = Utc::now().trunc_subsecs(6);

        if let Some(existing) = self
            .movies
            .get(&key)
            .and_then(|id| self.movie_items.get_mut(id))
        {
            if runtime_seconds.is_some() && existing.runtime_seconds != runtime_seconds {
                existing.runtime_seconds = runtime_seconds;
                existing.updated_at = now;
                db.upsert_media_item(existing).await?;
            }
            return Ok(existing.id);
        }

        let item = MediaItem {
            id: Uuid::new_v4(),
            library_id,
            parent_id: None,
            kind: MediaKind::Movie,
            title: parsed.title.clone(),
            sort_title: parsed.sort_title.clone(),
            original_title: None,
            year: parsed.year,
            season_number: None,
            episode_number: None,
            overview: None,
            tagline: None,
            runtime_seconds,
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
        db.upsert_media_item(&item).await?;
        let id = item.id;
        self.movies.insert(key, id);
        self.movie_items.insert(id, item);
        Ok(id)
    }

    async fn resolve_episode(
        &mut self,
        db: &Database,
        library_id: Uuid,
        parsed: &ParsedEpisode,
        runtime_seconds: Option<i64>,
    ) -> CaramelResult<Uuid> {
        let now = Utc::now().trunc_subsecs(6);

        // 1. Ensure Series exists
        let series_key = parsed.show_title.to_lowercase();
        let series_id = if let Some(existing) = self.series.get(&series_key) {
            *existing
        } else {
            let series = MediaItem {
                id: Uuid::new_v4(),
                library_id,
                parent_id: None,
                kind: MediaKind::Series,
                title: parsed.show_title.clone(),
                sort_title: parsed.sort_title.clone(),
                original_title: None,
                year: parsed.year,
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
            db.upsert_media_item(&series).await?;
            let id = series.id;
            self.series.insert(series_key, id);
            id
        };

        // 2. Ensure Season exists
        let season_num = i32::try_from(parsed.season).unwrap_or(0);
        let season_key = (series_id, season_num);
        let season_id = if let Some(existing) = self.seasons.get(&season_key) {
            existing.id
        } else {
            let season_title = if season_num == 0 {
                "Specials".to_owned()
            } else {
                format!("Season {season_num}")
            };
            let season = MediaItem {
                id: Uuid::new_v4(),
                library_id,
                parent_id: Some(series_id),
                kind: MediaKind::Season,
                title: season_title,
                sort_title: format!("Season {season_num:02}"),
                original_title: None,
                year: parsed.year,
                season_number: Some(season_num),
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
            db.upsert_media_item(&season).await?;
            let id = season.id;
            self.seasons.insert(season_key, season);
            id
        };

        // 3. Ensure Episode exists
        let primary_ep = parsed.episodes.first().copied().unwrap_or(1);
        let ep_num = i32::try_from(primary_ep).unwrap_or(1);
        let ep_key = (season_id, ep_num);

        if let Some(existing) = self.episodes.get_mut(&ep_key) {
            if runtime_seconds.is_some() && existing.runtime_seconds != runtime_seconds {
                existing.runtime_seconds = runtime_seconds;
                existing.updated_at = now;
                db.upsert_media_item(existing).await?;
            }
            return Ok(existing.id);
        }

        let ep_title = parsed.episode_title.clone().unwrap_or_else(|| {
            if parsed.episodes.len() > 1 {
                let first = parsed.episodes[0];
                let last = parsed.episodes[parsed.episodes.len() - 1];
                format!("Episodes {first}-{last}")
            } else {
                format!("Episode {ep_num}")
            }
        });

        let episode = MediaItem {
            id: Uuid::new_v4(),
            library_id,
            parent_id: Some(season_id),
            kind: MediaKind::Episode,
            title: ep_title.clone(),
            sort_title: compute_sort_title(&ep_title),
            original_title: None,
            year: parsed.year,
            season_number: Some(season_num),
            episode_number: Some(ep_num),
            overview: None,
            tagline: None,
            runtime_seconds,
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
        db.upsert_media_item(&episode).await?;
        let id = episode.id;
        self.episodes.insert(ep_key, episode);
        Ok(id)
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "one probed file and its context, persisted in a single transaction"
)]
async fn persist_probed_file(
    db: &Database,
    catalog: &mut CatalogIndex,
    library_id: Uuid,
    file: &DiscoveredFile,
    existing_file_id: Option<Uuid>,
    existing_created_at: Option<DateTime<Utc>>,
    parsed: &ParsedMedia,
    probe: &ProbeResult,
) -> CaramelResult<()> {
    let runtime_seconds = probe
        .duration_seconds
        .filter(|d| d.is_finite() && *d > 0.0)
        .map(|d| d.round() as i64);

    let media_item_id = match parsed {
        ParsedMedia::Movie(movie) => {
            catalog
                .resolve_movie(db, library_id, movie, runtime_seconds)
                .await?
        }
        ParsedMedia::Episode(ep) => {
            catalog
                .resolve_episode(db, library_id, ep, runtime_seconds)
                .await?
        }
        ParsedMedia::Unrecognized => return Ok(()),
    };

    let now = Utc::now().trunc_subsecs(6);
    let media_file_id = existing_file_id.unwrap_or_else(Uuid::new_v4);
    let media_file = MediaFile {
        id: media_file_id,
        media_item_id,
        path: file.path_str.clone(),
        size_bytes: file.size_bytes,
        container: probe.container.clone(),
        duration_seconds: probe.duration_seconds,
        bitrate_bps: probe.bitrate_bps,
        modified_at: file.modified_at,
        created_at: existing_created_at.unwrap_or(now),
    };

    db.upsert_media_file(&media_file).await?;

    let tracks: Vec<MediaTrack> = probe
        .tracks
        .iter()
        .map(|t| MediaTrack {
            id: Uuid::new_v4(),
            media_file_id,
            stream_index: t.stream_index,
            kind: t.kind,
            codec: t.codec.clone(),
            language: t.language.clone(),
            title: t.title.clone(),
            is_default: t.is_default,
            is_forced: t.is_forced,
            width: t.width,
            height: t.height,
            hdr_format: t.hdr_format,
            dv_profile: t.dv_profile,
            channels: t.channels,
            bitrate_bps: t.bitrate_bps,
            atmos: t.atmos,
            external_path: None,
        })
        .chain(external_subtitle_tracks(
            media_file_id,
            &file.path,
            &file.sidecars,
        ))
        .collect();

    db.replace_media_tracks(media_file_id, &tracks).await?;
    db.upsert_media_seek_index(
        media_file_id,
        file.modified_at.timestamp(),
        file.size_bytes,
        &probe.cues,
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod car199_tests {
    use super::*;

    #[test]
    fn a_disk_seen_mounted_then_gone_is_a_gap() {
        let lib = Uuid::new_v4();
        let disk = PathBuf::from("/lib/disk1");
        assert!(missing_mounts(lib, std::slice::from_ref(&disk)).is_empty());
        assert_eq!(missing_mounts(lib, &[]), vec![disk.clone()]);
        // Still remembered: every scan while it is away keeps its files.
        assert_eq!(missing_mounts(lib, &[]), vec![disk.clone()]);
        assert!(missing_mounts(lib, &[disk]).is_empty());
    }

    #[test]
    fn gaps_cover_whole_path_components_only() {
        let mut gaps = WalkGaps::default();
        gaps.add(Some(Path::new("/lib/Film")));
        assert!(gaps.covers(Path::new("/lib/Film/a.mkv")));
        assert!(!gaps.covers(Path::new("/lib/Film 2/a.mkv")));
        gaps.add(None);
        assert!(gaps.covers(Path::new("/elsewhere.mkv")));
    }
}
