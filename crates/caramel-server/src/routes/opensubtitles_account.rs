//! The owner's own OpenSubtitles.com account (`CAR-169`), optional: OpenSubtitles lets a free
//! account download more subtitles a day than an address without one.
//!
//! The service gives a token that expires and has no way to renew it without the password,
//! so the username and password are kept in `<data_dir>/.opensubtitles_account`, readable by
//! Caramel's own system account only (0600), like the session secret. They are sent to
//! OpenSubtitles.com alone, and the API never gives the password back.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::State;
use caramel_core::{CaramelError, CaramelResult};
use caramel_metadata::{DownloadedSubtitle, OpenSubtitlesClient, OpenSubtitlesSession};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use tracing::warn;

use crate::auth::{AdminUser, write_secret_file};
use crate::error::{ApiError, ApiResult};
use crate::routes::online_subtitles::{plain_message, provider_failed};
use crate::state::AppState;

const ACCOUNT_FILENAME: &str = ".opensubtitles_account";
/// How long one sign-in is reused. A token the service forgot sooner is renewed when it
/// refuses it.
const SESSION_LIFETIME: Duration = Duration::from_secs(12 * 60 * 60);
/// Longest username or password accepted.
const MAX_FIELD_CHARS: usize = 256;

/// The account, as saved and as `PUT` receives it.
#[derive(Deserialize, Serialize)]
pub struct Account {
    username: String,
    password: String,
}

fn account_path(data_dir: &Path) -> PathBuf {
    data_dir.join(ACCOUNT_FILENAME)
}

/// Runs a short file operation off the async threads.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> CaramelResult<T> + Send + 'static,
) -> CaramelResult<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|err| CaramelError::Internal(format!("account file task panicked: {err}")))?
}

async fn load_account(data_dir: &Path) -> CaramelResult<Option<Account>> {
    let path = account_path(data_dir);
    blocking(move || {
        let raw = match std::fs::read(&path) {
            Ok(raw) => raw,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err.into()),
        };
        // The parser's own message could quote the file.
        serde_json::from_slice(&raw).map(Some).map_err(|_| {
            CaramelError::Config("the saved OpenSubtitles account cannot be read".into())
        })
    })
    .await
}

#[derive(Default)]
struct Signed {
    session: Option<(OpenSubtitlesSession, Instant)>,
    /// OpenSubtitles refused the saved account: not asked again until it changes, as the
    /// service requires.
    refused: bool,
}

/// The account's sign-in, kept in memory between downloads. Its lock is held while signing
/// in, so two downloads at once sign in only once.
#[derive(Default)]
pub struct AccountSession(Mutex<Signed>);

impl AccountSession {
    /// The current sign-in, or a new one. `None` without an account, or when signing in
    /// failed: the download then goes without it, within the limit of the address.
    async fn session(
        &self,
        data_dir: &Path,
        client: &OpenSubtitlesClient,
    ) -> Option<OpenSubtitlesSession> {
        let mut signed = self.0.lock().await;
        if signed.refused {
            return None;
        }
        if let Some((session, since)) = &signed.session
            && since.elapsed() < SESSION_LIFETIME
        {
            return Some(session.clone());
        }
        signed.session = None;
        let account = match load_account(data_dir).await {
            Ok(account) => account?,
            Err(err) => {
                warn!(error = %err, "OpenSubtitles account not used");
                return None;
            }
        };
        match client.login(&account.username, &account.password).await {
            Ok(session) => {
                signed.session = Some((session.clone(), Instant::now()));
                Some(session)
            }
            Err(err) => {
                warn!(error = %err, "could not sign in to OpenSubtitles");
                signed.refused = matches!(err, CaramelError::Auth(_));
                None
            }
        }
    }

    /// Downloads with the account when there is one. A token the service no longer takes is
    /// renewed once.
    pub(crate) async fn download(
        &self,
        data_dir: &Path,
        client: &OpenSubtitlesClient,
        download_id: &str,
    ) -> CaramelResult<DownloadedSubtitle> {
        let Some(session) = self.session(data_dir, client).await else {
            return client.download(download_id).await;
        };
        match client.with_session(&session).download(download_id).await {
            Err(CaramelError::Auth(_)) => {}
            answer => return answer,
        }
        {
            // Another download may have renewed it already: only the refused one is dropped.
            let mut signed = self.0.lock().await;
            if signed
                .session
                .as_ref()
                .is_some_and(|(held, _)| *held == session)
            {
                signed.session = None;
            }
        }
        match self.session(data_dir, client).await {
            Some(session) => client.with_session(&session).download(download_id).await,
            None => client.download(download_id).await,
        }
    }

    /// Checks `account` with the service, then saves it. Nothing changes when it is refused.
    async fn connect(
        &self,
        data_dir: &Path,
        client: &OpenSubtitlesClient,
        account: &Account,
    ) -> CaramelResult<()> {
        let mut signed = self.0.lock().await;
        let session = client.login(&account.username, &account.password).await?;
        let path = account_path(data_dir);
        let json = serde_json::to_vec(account)
            .map_err(|err| CaramelError::Internal(format!("account not saved: {err}")))?;
        blocking(move || write_secret_file(&path, &json)).await?;
        *signed = Signed {
            session: Some((session, Instant::now())),
            refused: false,
        };
        Ok(())
    }

    /// The saved username, whether OpenSubtitles refused the account, and the downloads a day
    /// it allows once signed in. Read under one lock: never one account's name with
    /// another's status.
    async fn status(&self, data_dir: &Path) -> CaramelResult<(Option<String>, bool, Option<i64>)> {
        let signed = self.0.lock().await;
        let username = load_account(data_dir)
            .await?
            .map(|account| account.username);
        let allowed = signed
            .session
            .as_ref()
            .and_then(|(session, _)| session.allowed_downloads);
        Ok((username, signed.refused, allowed))
    }

    async fn disconnect(&self, data_dir: &Path) -> CaramelResult<()> {
        let mut signed = self.0.lock().await;
        let path = account_path(data_dir);
        blocking(move || {
            // The `.tmp` is what a save cut short by a crash leaves behind.
            for file in [path.with_extension("tmp"), path] {
                match std::fs::remove_file(&file) {
                    Err(err) if err.kind() != ErrorKind::NotFound => return Err(err.into()),
                    _ => {}
                }
            }
            Ok(())
        })
        .await?;
        *signed = Signed::default();
        Ok(())
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountResponse {
    /// `false`: this build has no OpenSubtitles key, so an account changes nothing.
    available: bool,
    /// The saved account; never its password.
    username: Option<String>,
    /// OpenSubtitles refused the saved account since Caramel started: its password changed,
    /// for example. Downloads go without it.
    refused: bool,
    /// Downloads the account may make a day, once signed in and when the service says.
    allowed_downloads: Option<i64>,
}

async fn account_response(state: &AppState) -> ApiResult<Json<AccountResponse>> {
    let services = &state.online_subtitles;
    let (username, refused, allowed_downloads) = services.account.status(&state.data_dir).await?;
    Ok(Json(AccountResponse {
        available: services.opensubtitles_key.is_some(),
        username,
        refused,
        allowed_downloads,
    }))
}

/// `GET /api/v1/settings/opensubtitles-account` (admins)
pub async fn get_account(
    State(state): State<AppState>,
    AdminUser(_): AdminUser,
) -> ApiResult<Json<AccountResponse>> {
    account_response(&state).await
}

/// `PUT /api/v1/settings/opensubtitles-account` (admins): signs in, then keeps the account.
/// A refused one answers `400 account_refused` and changes nothing.
pub async fn put_account(
    State(state): State<AppState>,
    AdminUser(_): AdminUser,
    Json(mut account): Json<Account>,
) -> ApiResult<Json<AccountResponse>> {
    account.username = account.username.trim().to_owned();
    for field in [&account.username, &account.password] {
        if field.is_empty() || field.chars().count() > MAX_FIELD_CHARS {
            return Err(ApiError::bad_request(
                "a username and a password of at most 256 characters are needed",
            ));
        }
    }
    let services = &state.online_subtitles;
    let client = services
        .opensubtitles()?
        .ok_or_else(|| provider_failed("OpenSubtitles is not set up"))?;
    services
        .account
        .connect(&state.data_dir, &client, &account)
        .await
        .map_err(|err| match err {
            // Not 401: the web app would take it for the end of the admin's own session.
            CaramelError::Auth(message) => ApiError {
                status: axum::http::StatusCode::BAD_REQUEST,
                code: "account_refused",
                message,
            },
            CaramelError::Io(err) => {
                ApiError::internal(format!("failed to save the OpenSubtitles account: {err}"))
            }
            other => provider_failed(plain_message(other)),
        })?;
    account_response(&state).await
}

/// `DELETE /api/v1/settings/opensubtitles-account` (admins): forgets the account.
pub async fn delete_account(
    State(state): State<AppState>,
    AdminUser(_): AdminUser,
) -> ApiResult<Json<AccountResponse>> {
    state
        .online_subtitles
        .account
        .disconnect(&state.data_dir)
        .await?;
    account_response(&state).await
}
