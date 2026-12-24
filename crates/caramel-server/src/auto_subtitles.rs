//! Subtitles added on their own (`CAR-169`), off by default: when a new film or episode has
//! no subtitles in one of the owner's languages, Caramel looks for them on OpenSubtitles.com
//! and SubDL and saves the best one next to the video, like an admin would from the player.
//!
//! "New" means first seen after the option was turned on: a library that was already there
//! is left alone, since a free service gives 5 to 20 files a day.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::State;
use caramel_core::{CaramelError, CaramelResult, MediaKind, TrackKind, load_guard};
use caramel_db::AutoSubtitleLookup;
use caramel_metadata::{SubtitleCandidate, SubtitleProvider};
use caramel_scanner::sidecar::language_of_tag;
use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use tokio::sync::Notify;
use tracing::{info, warn};
use uuid::Uuid;

use crate::auth::{AdminUser, write_secret_file};
use crate::error::{ApiError, ApiResult};
use crate::metadata::was_enriched;
use crate::routes::online_subtitles::{
    DOWNLOAD_LIMIT, OnlineDownloadBody, OnlineProviders, ask_services, parse_languages, query_for,
    resolve_video, save_subtitle, series_of,
};
use crate::state::AppState;

const SETTINGS_FILENAME: &str = ".auto_subtitles";
/// Between two passes nothing asked for: a title is due again, or a daily limit is over.
const PASS_EVERY: Duration = Duration::from_secs(6 * 60 * 60);
/// How long a service that reached its daily limit is left alone, from its refusal.
const LIMIT_PAUSE: TimeDelta = TimeDelta::hours(6);
/// Between two searches: both services limit requests per second.
const BETWEEN_SEARCHES: Duration = Duration::from_millis(500);
/// Failed lookups after which a pass stops: the network or a disk is probably down.
const MAX_FAILURES: u32 = 3;

/// The owner's choice, as saved in the data folder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Settings {
    /// When it was turned on: only files Caramel first saw since then are looked at. `None`
    /// is off.
    since: Option<DateTime<Utc>>,
    /// Two-letter codes, in the owner's order. Kept while off.
    languages: Vec<String>,
}

fn settings_path(data_dir: &Path) -> PathBuf {
    data_dir.join(SETTINGS_FILENAME)
}

async fn load_settings(data_dir: &Path) -> CaramelResult<Settings> {
    match tokio::fs::read(settings_path(data_dir)).await {
        Ok(raw) => serde_json::from_slice(&raw).map_err(|err| {
            CaramelError::Config(format!(
                "the automatic subtitle settings cannot be read: {err}"
            ))
        }),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Settings::default()),
        Err(err) => Err(err.into()),
    }
}

async fn save_settings(data_dir: &Path, settings: &Settings) -> CaramelResult<()> {
    let path = settings_path(data_dir);
    let json = serde_json::to_vec(settings)
        .map_err(|err| CaramelError::Internal(format!("settings not saved: {err}")))?;
    tokio::task::spawn_blocking(move || write_secret_file(&path, &json))
        .await
        .map_err(|err| CaramelError::Internal(format!("settings task panicked: {err}")))?
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoSubtitlesResponse {
    /// The services this server has a key for: with none, nothing can be looked for.
    providers: OnlineProviders,
    enabled: bool,
    /// Two-letter codes; empty until the owner first turns it on.
    languages: Vec<String>,
}

fn response(state: &AppState, settings: Settings) -> Json<AutoSubtitlesResponse> {
    let services = &state.online_subtitles;
    Json(AutoSubtitlesResponse {
        providers: OnlineProviders {
            open_subtitles: services.opensubtitles_key.is_some(),
            sub_dl: services.subdl_key.is_some(),
        },
        enabled: settings.since.is_some(),
        languages: settings.languages,
    })
}

/// `GET /api/v1/settings/auto-subtitles` (admins)
pub async fn get_settings(
    State(state): State<AppState>,
    AdminUser(_): AdminUser,
) -> ApiResult<Json<AutoSubtitlesResponse>> {
    let settings = load_settings(&state.data_dir).await?;
    Ok(response(&state, settings))
}

#[derive(Debug, Deserialize)]
pub struct AutoSubtitlesBody {
    enabled: bool,
    languages: Vec<String>,
}

/// `PUT /api/v1/settings/auto-subtitles` (admins)
pub async fn put_settings(
    State(state): State<AppState>,
    AdminUser(_): AdminUser,
    Json(body): Json<AutoSubtitlesBody>,
) -> ApiResult<Json<AutoSubtitlesResponse>> {
    let languages = parse_languages(Some(&body.languages.join(",")))?;
    if body.enabled && languages.is_empty() {
        return Err(ApiError::bad_request("choose at least one language"));
    }
    // A file that cannot be read any more is replaced by the new choice.
    let since = load_settings(&state.data_dir)
        .await
        .unwrap_or_default()
        .since;
    let settings = Settings {
        // Turning it on again starts from now; changing the languages does not.
        since: body.enabled.then(|| since.unwrap_or_else(Utc::now)),
        languages,
    };
    save_settings(&state.data_dir, &settings).await?;
    request_run();
    Ok(response(&state, settings))
}

/// What one pass did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PassReport {
    /// Languages looked for, one per file and language.
    pub searched: usize,
    pub saved: usize,
}

/// How one lookup ended.
enum Lookup {
    Saved,
    /// Nothing offered, or nothing that could be saved.
    NotFound,
    /// The only services with something to give have reached their daily limit.
    LimitReached,
    /// No service answered, or the folder cannot be written in.
    Failed(String),
}

/// The time during a pass: one can last hours, held while films play or memory is short.
#[derive(Debug, Clone, Copy)]
struct PassClock {
    /// The time the pass was given, and when that was.
    now: DateTime<Utc>,
    started: Instant,
}

impl PassClock {
    fn now(self) -> DateTime<Utc> {
        self.now + self.started.elapsed()
    }
}

/// The background work, with what it remembers between two passes.
#[derive(Debug, Default)]
pub struct AutoSubtitles {
    /// Services that reached their daily limit, and when they may be asked again.
    paused: Vec<(SubtitleProvider, DateTime<Utc>)>,
}

impl AutoSubtitles {
    /// Looks at every file added since the option was turned on, and saves the subtitles it
    /// lacks. Does nothing while the option is off or without a key.
    ///
    /// # Errors
    /// Returns a database error, or one for settings that cannot be read.
    pub async fn run_pass(
        &mut self,
        state: &AppState,
        now: DateTime<Utc>,
    ) -> CaramelResult<PassReport> {
        let clock = PassClock {
            now,
            started: Instant::now(),
        };
        let mut report = PassReport::default();
        self.paused.retain(|(_, until)| *until > now);
        let Some(since) = load_settings(&state.data_dir).await?.since else {
            return Ok(report);
        };
        let mut failures = 0;
        for file_id in state.db.list_playable_files_added_since(since).await? {
            // Read again for each file: the owner may have turned it off meanwhile.
            let settings = load_settings(&state.data_dir).await?;
            if settings.since.is_none() || !self.can_ask(state) {
                break;
            }
            let missing = missing_languages(state, file_id, &settings.languages, now).await?;
            // The end of the enrichment asks for another pass.
            if missing.is_empty() || !has_its_details(state, file_id).await? {
                continue;
            }
            for language in missing {
                if !self.can_ask(state) {
                    break;
                }
                if report.searched > 0 {
                    tokio::time::sleep(BETWEEN_SEARCHES).await;
                }
                load_guard::wait_turn(load_guard::METADATA).await;
                report.searched += 1;
                let outcome = self
                    .look_up(state, file_id, &language, clock)
                    .await
                    .unwrap_or_else(|err| Lookup::Failed(err.message));
                let saved = matches!(outcome, Lookup::Saved);
                match outcome {
                    Lookup::Saved => report.saved += 1,
                    Lookup::NotFound => {}
                    // Asked again once the limit is over.
                    Lookup::LimitReached => continue,
                    // Removed from the library meanwhile.
                    Lookup::Failed(_) if state.db.get_media_file(file_id).await?.is_none() => {
                        break;
                    }
                    Lookup::Failed(message) => {
                        warn!(file = %file_id, language, error = %message, "automatic subtitles");
                        failures += 1;
                    }
                }
                // A service at its daily limit was not asked: the title is not given up.
                let counted = saved || !self.is_waiting(state);
                state
                    .db
                    .note_auto_subtitle_lookup(file_id, &language, now, saved, counted)
                    .await?;
                if failures >= MAX_FAILURES {
                    return Ok(report);
                }
            }
        }
        Ok(report)
    }

    fn pause(&mut self, provider: SubtitleProvider, now: DateTime<Utc>) {
        info!(?provider, "daily limit reached, automatic subtitles wait");
        self.paused.push((provider, now + LIMIT_PAUSE));
    }

    fn is_paused(&self, provider: SubtitleProvider) -> bool {
        self.paused.iter().any(|(paused, _)| *paused == provider)
    }

    /// Whether a service with a key is still under its daily limit.
    fn can_ask(&self, state: &AppState) -> bool {
        services_with_a_key(state).any(|provider| !self.is_paused(provider))
    }

    /// Whether a service with a key has reached its daily limit.
    fn is_waiting(&self, state: &AppState) -> bool {
        services_with_a_key(state).any(|provider| self.is_paused(provider))
    }

    /// Searches one language for one file, then saves the best subtitle: at most one try
    /// per service, since each may count against the daily limit.
    async fn look_up(
        &mut self,
        state: &AppState,
        file_id: Uuid,
        language: &str,
        clock: PassClock,
    ) -> ApiResult<Lookup> {
        let (file, item, video) = resolve_video(state, file_id).await?;
        let query = query_for(state, &item, video.clone(), vec![language.to_owned()]).await?;
        let found = ask_services(state, &query, |provider| !self.is_paused(provider)).await?;
        let picks = picks(found.candidates, language);
        // A search counts against a quota too, shared by every Caramel server for SubDL.
        let (limited, failed): (Vec<_>, Vec<_>) =
            found.errors.into_iter().partition(|error| error.limited);
        for error in limited {
            self.pause(error.provider, clock.now());
        }
        if picks.is_empty() {
            return Ok(match failed.into_iter().next() {
                Some(error) => Lookup::Failed(error.message),
                None if !self.can_ask(state) => Lookup::LimitReached,
                None => Lookup::NotFound,
            });
        }
        let mut limited = false;
        let mut failed = None;
        for pick in picks {
            let provider = pick.provider;
            match save_subtitle(state, &file, &video, &pick).await {
                Ok(saved) => {
                    info!(file = saved.file_name, "subtitles added automatically");
                    return Ok(Lookup::Saved);
                }
                Err(err) if err.code == DOWNLOAD_LIMIT => {
                    self.pause(provider, clock.now());
                    limited = true;
                }
                Err(err) => failed = Some(err.message),
            }
        }
        Ok(match failed {
            Some(message) => Lookup::Failed(message),
            None if limited => Lookup::LimitReached,
            None => Lookup::NotFound,
        })
    }
}

fn services_with_a_key(state: &AppState) -> impl Iterator<Item = SubtitleProvider> {
    let services = &state.online_subtitles;
    let opensubtitles = services.opensubtitles_key.is_some();
    let subdl = services.subdl_key.is_some();
    [
        opensubtitles.then_some(SubtitleProvider::OpenSubtitles),
        subdl.then_some(SubtitleProvider::SubDl),
    ]
    .into_iter()
    .flatten()
}

/// Whether the enrichment has been over the film or series of `file_id`: before, its TMDB id
/// is missing and a lookup would be wasted. `false` for a file no longer in the library.
async fn has_its_details(state: &AppState, file_id: Uuid) -> CaramelResult<bool> {
    let Some(file) = state.db.get_media_file(file_id).await? else {
        return Ok(false);
    };
    let Some(item) = state.db.get_media_item(file.media_item_id).await? else {
        return Ok(false);
    };
    let top = if item.kind == MediaKind::Episode {
        series_of(state, &item).await?
    } else {
        Some(item)
    };
    // An episode without a series is never enriched: nothing to wait for.
    Ok(top.is_none_or(|item| was_enriched(&item, &state.data_dir)))
}

/// The wanted languages `file_id` has no subtitles in, inside the video or next to it, and
/// that are due for a lookup. Forced subtitles do not count: they translate a few lines.
async fn missing_languages(
    state: &AppState,
    file_id: Uuid,
    wanted: &[String],
    now: DateTime<Utc>,
) -> CaramelResult<Vec<String>> {
    let tracks = state.db.list_media_tracks(file_id).await?;
    let lookups = state.db.auto_subtitle_lookups(file_id).await?;
    Ok(wanted
        .iter()
        .filter(|language| {
            !tracks.iter().any(|track| {
                track.kind == TrackKind::Subtitle
                    && !track.is_forced
                    && track
                        .language
                        .as_deref()
                        .is_some_and(|tag| same_language(tag, language))
            })
        })
        .filter(|language| lookups.get(*language).is_none_or(|last| is_due(last, now)))
        .cloned()
        .collect())
}

/// Whether two tags name one language: `fre`, `fra` and `fr` do, `pt-br` and `pt` too.
fn same_language(a: &str, b: &str) -> bool {
    match (language_of_tag(a), language_of_tag(b)) {
        (Some(a), Some(b)) => a == b,
        _ => a.eq_ignore_ascii_case(b),
    }
}

/// Whether to look again: not after a success, and less and less often otherwise. New
/// releases often get their subtitles a few days later.
fn is_due(last: &AutoSubtitleLookup, now: DateTime<Utc>) -> bool {
    let days = match last.lookups {
        _ if last.saved => return false,
        0 | 1 => 1,
        2 => 3,
        3 => 7,
        _ => return false,
    };
    now >= last.last_lookup_at + TimeDelta::days(days)
}

/// The best candidate of each service, best first: made for this exact file, then without
/// the sound descriptions for the hard of hearing, then the most downloaded.
fn picks(mut candidates: Vec<SubtitleCandidate>, language: &str) -> Vec<OnlineDownloadBody> {
    candidates.retain(|c| !c.foreign_parts_only && same_language(&c.language, language));
    // Stable: the search already sorted them by downloads.
    candidates.sort_by_key(|c| (!c.hash_match, c.hearing_impaired));
    let mut out: Vec<OnlineDownloadBody> = Vec::new();
    for candidate in candidates {
        if out.iter().all(|pick| pick.provider != candidate.provider) {
            out.push(OnlineDownloadBody {
                provider: candidate.provider,
                download_id: candidate.download_id,
                language: language.to_owned(),
                hearing_impaired: candidate.hearing_impaired,
            });
        }
    }
    out
}

/// Wakes the background work. A wake sent while a pass runs is kept for the next one.
fn wake() -> &'static Notify {
    static WAKE: OnceLock<Notify> = OnceLock::new();
    WAKE.get_or_init(Notify::new)
}

/// Asks for a pass: new files were just read and matched, or the settings changed.
pub fn request_run() {
    wake().notify_one();
}

/// Runs a pass now, after each [`request_run`] and every few hours (a daily limit is over, a
/// title is due again), for as long as the server runs.
pub fn spawn(state: AppState) {
    tokio::spawn(async move {
        let mut job = AutoSubtitles::default();
        loop {
            match job.run_pass(&state, Utc::now()).await {
                Ok(report) if report.searched > 0 => info!(
                    searched = report.searched,
                    saved = report.saved,
                    "automatic subtitles pass done"
                ),
                Ok(_) => {}
                Err(err) => warn!(error = %err, "automatic subtitles pass failed"),
            }
            // Woken or not, the same pass runs.
            let _ = tokio::time::timeout(PASS_EVERY, wake().notified()).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(provider: SubtitleProvider, id: &str) -> SubtitleCandidate {
        SubtitleCandidate {
            provider,
            download_id: id.to_owned(),
            language: "fr".to_owned(),
            release: String::new(),
            hearing_impaired: false,
            foreign_parts_only: false,
            downloads: None,
            hash_match: false,
        }
    }

    #[test]
    fn one_candidate_per_service_the_most_fitting_first() {
        use SubtitleProvider::{OpenSubtitles, SubDl};
        let found = vec![
            SubtitleCandidate {
                foreign_parts_only: true,
                hash_match: true,
                ..candidate(OpenSubtitles, "forced")
            },
            SubtitleCandidate {
                language: "en".to_owned(),
                hash_match: true,
                ..candidate(OpenSubtitles, "english")
            },
            SubtitleCandidate {
                hearing_impaired: true,
                ..candidate(SubDl, "sdh")
            },
            candidate(SubDl, "plain"),
            candidate(OpenSubtitles, "popular"),
            SubtitleCandidate {
                hash_match: true,
                ..candidate(OpenSubtitles, "exact")
            },
        ];
        let ids: Vec<_> = picks(found, "fr")
            .into_iter()
            .map(|pick| pick.download_id)
            .collect();
        assert_eq!(ids, ["exact", "plain"]);
    }

    #[test]
    fn a_title_without_subtitles_is_asked_less_and_less_often() {
        let now = Utc::now();
        let after = |lookups: u32, days: i64, saved: bool| {
            let last = AutoSubtitleLookup {
                lookups,
                last_lookup_at: now - TimeDelta::days(days),
                saved,
            };
            is_due(&last, now)
        };
        assert!(!after(1, 0, false));
        assert!(after(1, 1, false));
        assert!(!after(2, 2, false));
        assert!(after(2, 3, false));
        assert!(after(3, 7, false));
        assert!(!after(4, 365, false), "given up after four");
        assert!(!after(1, 365, true), "saved once is enough");
    }

    #[test]
    fn languages_match_however_they_are_written() {
        assert!(same_language("fre", "fr"));
        assert!(same_language("por", "pt-br"));
        assert!(same_language("hin", "hi"));
        assert!(same_language("xx", "XX"));
        assert!(!same_language("und", "fr"));
        assert!(!same_language("eng", "fr"));
    }
}
