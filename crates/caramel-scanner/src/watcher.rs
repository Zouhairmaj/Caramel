//! Real-time filesystem watcher for automatic incremental library rescans.
//!
//! Wraps [`notify::RecommendedWatcher`] and debounces bursts of filesystem events per
//! library [`Uuid`], emitting coalesced library IDs on a `tokio::sync::mpsc::Receiver<Uuid>`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use caramel_core::{CaramelError, CaramelResult};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use tokio::sync::mpsc;
use tokio::time::Instant;
use tracing::{debug, warn};
use uuid::Uuid;

/// Default debounce window used to coalesce filesystem bursts before emitting a rescan trigger.
pub const DEFAULT_DEBOUNCE: Duration = Duration::from_millis(500);

/// Watches one or more media library root directories and emits debounced library IDs
/// whenever files are created, modified, renamed, or removed.
pub struct LibraryWatcher {
    watcher: RecommendedWatcher,
    roots: Arc<RwLock<Vec<(Uuid, PathBuf)>>>,
    _debounce_task: tokio::task::JoinHandle<()>,
}

impl LibraryWatcher {
    /// Create a new [`LibraryWatcher`] with the given debounce duration.
    ///
    /// Returns the watcher handle (keep it alive for as long as watching is desired) and a
    /// [`mpsc::Receiver<Uuid>`] that yields the ID of each library whose filesystem changed.
    ///
    /// Must be called from within a Tokio runtime.
    pub fn new(debounce: Duration) -> CaramelResult<(Self, mpsc::Receiver<Uuid>)> {
        let roots: Arc<RwLock<Vec<(Uuid, PathBuf)>>> = Arc::new(RwLock::new(Vec::new()));
        let (raw_tx, raw_rx) = mpsc::unbounded_channel::<Uuid>();
        let (out_tx, out_rx) = mpsc::channel::<Uuid>(64);

        let dirty = DirtyLibraries::default();
        let dirty_cb = dirty.clone();
        let roots_cb = Arc::clone(&roots);
        let watcher = notify::recommended_watcher(move |res: notify::Result<Event>| match res {
            Ok(event) => {
                if !is_relevant_event(&event.kind) {
                    return;
                }
                let Ok(guard) = roots_cb.read() else {
                    return;
                };
                for path in event.paths.iter().filter(|path| !is_own_file(path)) {
                    // One queued notification per library, however many events arrive
                    // before the debouncer takes it: the queue cannot grow with them.
                    if let Some(lib_id) = match_library_id(&guard, path)
                        && dirty_cb.mark(lib_id)
                    {
                        let _ = raw_tx.send(lib_id);
                    }
                }
            }
            Err(err) => {
                warn!(error = %err, "filesystem watcher reported an error");
            }
        })
        .map_err(|err| CaramelError::Internal(format!("failed to create fs watcher: {err}")))?;

        let debounce_task = tokio::spawn(run_debouncer(raw_rx, out_tx, debounce, dirty));

        Ok((
            Self {
                watcher,
                roots,
                _debounce_task: debounce_task,
            },
            out_rx,
        ))
    }

    /// Start watching a library's root directory recursively.
    pub fn watch_library(
        &mut self,
        library_id: Uuid,
        root_path: impl AsRef<Path>,
    ) -> CaramelResult<()> {
        let path = root_path.as_ref();
        let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());

        self.watcher
            .watch(&canonical, RecursiveMode::Recursive)
            .map_err(|err| {
                CaramelError::Internal(format!(
                    "failed to watch library path {}: {err}",
                    canonical.display()
                ))
            })?;

        if let Ok(mut guard) = self.roots.write() {
            guard.retain(|(id, _)| *id != library_id);
            guard.push((library_id, canonical.clone()));
            // Longest prefix first so nested libraries match the most specific root.
            guard.sort_by_key(|a| std::cmp::Reverse(a.1.as_os_str().len()));
        }

        debug!(%library_id, path = %canonical.display(), "watching library root");
        Ok(())
    }

    /// Stop watching a previously registered library.
    pub fn unwatch_library(&mut self, library_id: Uuid) -> CaramelResult<()> {
        let removed_path = if let Ok(mut guard) = self.roots.write() {
            guard
                .iter()
                .position(|(id, _)| *id == library_id)
                .map(|pos| guard.remove(pos).1)
        } else {
            None
        };

        if let Some(path) = removed_path {
            self.watcher.unwatch(&path).map_err(|err| {
                CaramelError::Internal(format!(
                    "failed to unwatch library path {}: {err}",
                    path.display()
                ))
            })?;
            debug!(%library_id, path = %path.display(), "unwatched library root");
        }

        Ok(())
    }
}

fn is_relevant_event(kind: &EventKind) -> bool {
    matches!(
        kind,
        EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_) | EventKind::Any
    )
}

/// Whether `path` is the empty file Caramel makes for a moment to learn if it can write in a
/// folder: seeing it as a change would start a scan.
fn is_own_file(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with(".caramel-") && name.ends_with(".part"))
}

fn match_library_id(roots: &[(Uuid, PathBuf)], path: &Path) -> Option<Uuid> {
    for (lib_id, root) in roots {
        if path.starts_with(root) {
            return Some(*lib_id);
        }
    }
    None
}

/// The libraries with a notification waiting in the watcher's queue.
#[derive(Clone, Default)]
struct DirtyLibraries(Arc<Mutex<HashSet<Uuid>>>);

impl DirtyLibraries {
    /// Marks `lib_id`; `true` when it was not marked yet, so its notification must be queued.
    fn mark(&self, lib_id: Uuid) -> bool {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(lib_id)
    }

    /// The debouncer took the notification of `lib_id`: the next event queues a new one.
    fn taken(&self, lib_id: Uuid) {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&lib_id);
    }
}

async fn run_debouncer(
    mut raw_rx: mpsc::UnboundedReceiver<Uuid>,
    out_tx: mpsc::Sender<Uuid>,
    debounce: Duration,
    dirty: DirtyLibraries,
) {
    let mut pending: HashMap<Uuid, Instant> = HashMap::new();

    loop {
        if pending.is_empty() {
            match raw_rx.recv().await {
                Some(lib_id) => {
                    dirty.taken(lib_id);
                    pending.insert(lib_id, Instant::now() + debounce);
                }
                None => break,
            }
        } else {
            let next_deadline = *pending.values().min().expect("pending map is non-empty");

            tokio::select! {
                maybe_id = raw_rx.recv() => {
                    match maybe_id {
                        Some(lib_id) => {
                            dirty.taken(lib_id);
                            pending.insert(lib_id, Instant::now() + debounce);
                        }
                        None => {
                            // Flush any remaining pending notifications before shutting down.
                            for (lib_id, _) in pending.drain() {
                                let _ = out_tx.send(lib_id).await;
                            }
                            break;
                        }
                    }
                }
                () = tokio::time::sleep_until(next_deadline) => {
                    let now = Instant::now();
                    let ready: Vec<Uuid> = pending
                        .iter()
                        .filter_map(|(&id, &deadline)| (deadline <= now).then_some(id))
                        .collect();

                    for lib_id in ready {
                        pending.remove(&lib_id);
                        if out_tx.send(lib_id).await.is_err() {
                            return;
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod dirty_tests {
    use super::*;

    #[test]
    fn a_library_has_one_queued_notification_until_the_debouncer_takes_it() {
        let dirty = DirtyLibraries::default();
        let (film, series) = (Uuid::new_v4(), Uuid::new_v4());
        assert!(dirty.mark(film));
        // A burst of events on the same library queues nothing more.
        assert!((0..10_000).all(|_| !dirty.mark(film)));
        assert!(dirty.mark(series));

        dirty.taken(film);
        assert!(dirty.mark(film));
        assert!(!dirty.mark(series));
    }

    #[test]
    fn caramel_s_own_write_check_is_not_a_change() {
        assert!(is_own_file(Path::new("/films/.caramel-0a1b2c.part")));
        for path in ["/films/.caramel-0a1b2c.mkv", "/films/Film.part", "/films"] {
            assert!(!is_own_file(Path::new(path)), "{path}");
        }
    }

    #[tokio::test]
    async fn the_debouncer_still_emits_each_changed_library_once() {
        let dirty = DirtyLibraries::default();
        let (raw_tx, raw_rx) = mpsc::unbounded_channel();
        let (out_tx, mut out_rx) = mpsc::channel(4);
        let task = tokio::spawn(run_debouncer(
            raw_rx,
            out_tx,
            Duration::from_millis(10),
            dirty.clone(),
        ));
        let film = Uuid::new_v4();
        for _ in 0..3 {
            if dirty.mark(film) {
                raw_tx.send(film).unwrap();
            }
        }
        assert_eq!(out_rx.recv().await, Some(film));
        // Taken by the debouncer: a later change is queued and emitted again.
        assert!(dirty.mark(film));
        raw_tx.send(film).unwrap();
        assert_eq!(out_rx.recv().await, Some(film));
        drop(raw_tx);
        task.await.unwrap();
    }
}
