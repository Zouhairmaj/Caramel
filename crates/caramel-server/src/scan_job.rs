//! Background scan of every library, with progress the web app can poll (`CAR-150`).
//!
//! `POST /api/v1/libraries/scan` starts it and answers at once; `GET` returns the progress:
//! files found and read, the file being read, and per library its state. The first-run
//! onboarding uses it for its "Building your library" screen. Only one runs at a time.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex as StdMutex};

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use caramel_core::Library;
use caramel_scanner::{ScanProgress, count_video_files, scan_library_with_progress};
use chrono::{DateTime, Utc};
use serde::Serialize;
use tracing::{info, warn};
use uuid::Uuid;

use crate::auth::AdminUser;
use crate::error::ApiResult;
use crate::state::AppState;

/// Stop counting a folder's files past this many (the scan still reads them all).
const COUNT_LIMIT: usize = 500_000;
/// Time allowed to count one library before its scan.
const COUNT_TIME_LIMIT: std::time::Duration = std::time::Duration::from_secs(10);
/// Newest titles returned with the progress ("Found so far").
const RECENT_TITLES: u32 = 6;

/// Where one library is in the job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LibraryScanState {
    Pending,
    Scanning,
    /// Files read; posters, cast and artwork being fetched.
    Metadata,
    Done,
    Failed,
}

struct LibraryJob {
    library: Library,
    state: StdMutex<LibraryScanState>,
    /// Files counted before the scan, so the total is known early.
    expected_files: std::sync::atomic::AtomicUsize,
    progress: Arc<ScanProgress>,
    error: StdMutex<Option<String>>,
}

/// One run over all libraries.
pub struct ScanJob {
    started_at: DateTime<Utc>,
    finished_at: StdMutex<Option<DateTime<Utc>>>,
    libraries: Vec<LibraryJob>,
}

impl ScanJob {
    fn is_running(&self) -> bool {
        self.finished_at
            .lock()
            .map(|f| f.is_none())
            .unwrap_or(false)
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryScanStatus {
    pub id: Uuid,
    pub name: String,
    pub path: String,
    pub state: LibraryScanState,
    pub total_files: usize,
    pub processed_files: usize,
    pub error: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentTitle {
    pub id: Uuid,
    pub title: String,
    pub poster_url: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanJobStatus {
    /// `idle` (never ran since start-up), `running` or `done`.
    pub state: &'static str,
    pub started_at: Option<DateTime<Utc>>,
    pub finished_at: Option<DateTime<Utc>>,
    pub total_files: usize,
    pub processed_files: usize,
    /// Files read as a movie or an episode.
    pub matched: usize,
    /// Files whose name could not be read, or that could not be opened.
    pub needs_attention: usize,
    /// Name of the file being read (no folder).
    pub current_file: Option<String>,
    pub libraries: Vec<LibraryScanStatus>,
    /// Newest movies and shows in the catalog, newest first.
    pub recent: Vec<RecentTitle>,
}

/// `POST /api/v1/libraries/scan` — scan every library in the background (admin).
///
/// 202 with the progress when a job starts; 200 with the running job's progress when one is
/// already running.
pub async fn start_scan_all(
    State(state): State<AppState>,
    AdminUser(_admin): AdminUser,
) -> ApiResult<(StatusCode, Json<ScanJobStatus>)> {
    let libraries = state.db.list_libraries().await?;
    let job = {
        let mut slot = state
            .scan_job
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(running) = slot.as_ref().filter(|j| j.is_running()) {
            Err(Arc::clone(running))
        } else {
            let job = Arc::new(ScanJob {
                started_at: Utc::now(),
                finished_at: StdMutex::new(None),
                libraries: libraries
                    .into_iter()
                    .map(|library| LibraryJob {
                        library,
                        state: StdMutex::new(LibraryScanState::Pending),
                        expected_files: Default::default(),
                        progress: Arc::new(ScanProgress::default()),
                        error: StdMutex::new(None),
                    })
                    .collect(),
            });
            *slot = Some(Arc::clone(&job));
            Ok(job)
        }
    };
    let job = match job {
        Ok(job) => job,
        Err(running) => {
            return Ok((
                StatusCode::OK,
                Json(status_of(&state, Some(&running)).await),
            ));
        }
    };

    tokio::spawn(run_job(state.clone(), Arc::clone(&job)));
    Ok((
        StatusCode::ACCEPTED,
        Json(status_of(&state, Some(&job)).await),
    ))
}

/// `GET /api/v1/libraries/scan` — progress of the running (or last) scan job (admin).
pub async fn scan_all_status(
    State(state): State<AppState>,
    AdminUser(_admin): AdminUser,
) -> Json<ScanJobStatus> {
    let job = state
        .scan_job
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    Json(status_of(&state, job.as_ref()).await)
}

/// Marks the job finished when dropped, so a panic inside the job cannot leave it
/// "running" forever (the next start would then never run).
struct FinishOnDrop(Arc<ScanJob>);

impl Drop for FinishOnDrop {
    fn drop(&mut self) {
        if let Ok(mut finished) = self.0.finished_at.lock()
            && finished.is_none()
        {
            *finished = Some(Utc::now());
        }
    }
}

async fn run_job(state: AppState, job: Arc<ScanJob>) {
    let _finish = FinishOnDrop(Arc::clone(&job));
    // Count first: the progress bar then has its total within seconds. Bounded in time:
    // the scan's own walk gives the exact total anyway.
    for lib in &job.libraries {
        let root = std::path::PathBuf::from(&lib.library.root_path);
        let counted = tokio::task::spawn_blocking(move || {
            let deadline = std::time::Instant::now() + COUNT_TIME_LIMIT;
            count_video_files(&root, COUNT_LIMIT, Some(deadline)).0
        })
        .await
        .unwrap_or(0);
        lib.expected_files.store(counted, Ordering::Relaxed);
    }

    for lib in &job.libraries {
        set_state(lib, LibraryScanState::Scanning);
        info!(library = %lib.library.name, "background scan started");
        match scan_library_with_progress(&state.db, &lib.library, Some(Arc::clone(&lib.progress)))
            .await
        {
            Ok(report) => {
                info!(
                    library = %lib.library.name,
                    added = report.added,
                    updated = report.updated,
                    removed = report.removed,
                    errors = report.errors.len(),
                    duration_ms = report.duration_ms,
                    "background scan complete"
                );
                set_state(lib, LibraryScanState::Metadata);
                crate::metadata::enrich_library_metadata(&state.db, &lib.library, &state.data_dir)
                    .await;
                set_state(lib, LibraryScanState::Done);
            }
            Err(err) => {
                warn!(library = %lib.library.name, error = %err, "background scan failed");
                if let Ok(mut slot) = lib.error.lock() {
                    *slot = Some(err.to_string());
                }
                set_state(lib, LibraryScanState::Failed);
            }
        }
    }
}

fn set_state(lib: &LibraryJob, state: LibraryScanState) {
    if let Ok(mut slot) = lib.state.lock() {
        *slot = state;
    }
}

async fn status_of(state: &AppState, job: Option<&Arc<ScanJob>>) -> ScanJobStatus {
    let recent = recent_titles(state).await;
    let Some(job) = job else {
        return ScanJobStatus {
            state: "idle",
            started_at: None,
            finished_at: None,
            total_files: 0,
            processed_files: 0,
            matched: 0,
            needs_attention: 0,
            current_file: None,
            libraries: Vec::new(),
            recent,
        };
    };

    let mut total = 0usize;
    let mut processed = 0usize;
    let mut attention = 0usize;
    let mut current_file = None;
    let libraries: Vec<LibraryScanStatus> = job
        .libraries
        .iter()
        .map(|lib| {
            let state = lib
                .state
                .lock()
                .map(|s| *s)
                .unwrap_or(LibraryScanState::Failed);
            let found = lib.progress.total_files.load(Ordering::Relaxed);
            let expected = lib.expected_files.load(Ordering::Relaxed);
            // Before the walk ends only the count is known; after it, the scan's own total.
            let lib_total = if matches!(state, LibraryScanState::Pending) || found == 0 {
                expected.max(found)
            } else {
                found
            };
            let lib_processed = match state {
                LibraryScanState::Metadata | LibraryScanState::Done => lib_total,
                _ => lib
                    .progress
                    .processed_files
                    .load(Ordering::Relaxed)
                    .min(lib_total),
            };
            total += lib_total;
            processed += lib_processed;
            attention += lib.progress.unrecognized_files.load(Ordering::Relaxed)
                + lib.progress.failed_files.load(Ordering::Relaxed);
            if state == LibraryScanState::Scanning {
                current_file = lib.progress.current();
            }
            LibraryScanStatus {
                id: lib.library.id,
                name: lib.library.name.clone(),
                path: lib.library.root_path.clone(),
                state,
                total_files: lib_total,
                processed_files: lib_processed,
                error: lib.error.lock().ok().and_then(|e| e.clone()),
            }
        })
        .collect();

    let finished_at = job.finished_at.lock().ok().and_then(|f| *f);
    ScanJobStatus {
        state: if finished_at.is_some() {
            "done"
        } else {
            "running"
        },
        started_at: Some(job.started_at),
        finished_at,
        total_files: total,
        processed_files: processed,
        matched: processed.saturating_sub(attention),
        needs_attention: attention,
        current_file,
        libraries,
        recent,
    }
}

async fn recent_titles(state: &AppState) -> Vec<RecentTitle> {
    let Ok(items) = state.db.list_recent_titles(RECENT_TITLES).await else {
        return Vec::new();
    };
    items
        .into_iter()
        .map(|i| RecentTitle {
            id: i.id,
            poster_url: i
                .poster_path
                .as_deref()
                .and_then(crate::metadata::normalize_artwork_url),
            title: i.title,
        })
        .collect()
}
