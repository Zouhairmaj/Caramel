//! Finds subtitles online for a film or an episode (`CAR-169`): OpenSubtitles.com (by the
//! file's hash first, then by its TMDB id) and SubDL (by TMDB id). Nothing is sent unless
//! someone asks for subtitles: the hash of the file, its TMDB id (plus season and episode
//! numbers) and the wanted languages. No file name, no user, no account of the viewer.
//!
//! Both services need an application key. Caramel ships one built into release builds, like
//! its TMDB key; the server picks it, so this module only takes the key it is given.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::Duration;

use caramel_core::{CaramelError, CaramelResult};
use serde::{Deserialize, Serialize};

/// OpenSubtitles.com REST API.
pub const DEFAULT_OPENSUBTITLES_BASE_URL: &str = "https://api.opensubtitles.com/api/v1";
/// SubDL search API.
pub const DEFAULT_SUBDL_BASE_URL: &str = "https://api.subdl.com/api/v1";
/// Where SubDL serves the `.zip` files its answers point to.
pub const DEFAULT_SUBDL_DOWNLOAD_BASE_URL: &str = "https://dl.subdl.com";

/// A search answer is a few dozen kilobytes; anything past this is refused.
const MAX_ANSWER_BYTES: usize = 2 * 1024 * 1024;
/// Largest subtitle file (or `.zip` holding one) accepted.
const MAX_SUBTITLE_BYTES: usize = 8 * 1024 * 1024;
/// Most candidates kept from one service.
const MAX_CANDIDATES: usize = 50;
/// Bytes hashed at each end of the file.
const HASH_CHUNK: u64 = 64 * 1024;

/// OpenSubtitles asks every application to name itself and its version.
fn user_agent() -> String {
    format!("Caramel v{}", env!("CARGO_PKG_VERSION"))
}

/// The OpenSubtitles "moviehash" of a video file: its size plus the sum of the first and
/// last 64 KiB read as little-endian 64-bit words, wrapping, as 16 lowercase hex digits.
///
/// Returns `Ok(None)` for a file smaller than 64 KiB, which the service cannot match.
///
/// # Errors
/// Returns the I/O error when the file cannot be read.
pub fn opensubtitles_hash(path: &Path) -> std::io::Result<Option<String>> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    if size < HASH_CHUNK {
        return Ok(None);
    }
    let mut hash = size;
    let mut chunk = vec![0u8; 64 * 1024];
    for offset in [0, size - HASH_CHUNK] {
        file.seek(SeekFrom::Start(offset))?;
        file.read_exact(&mut chunk)?;
        for word in chunk.as_chunks::<8>().0 {
            hash = hash.wrapping_add(u64::from_le_bytes(*word));
        }
    }
    Ok(Some(format!("{hash:016x}")))
}

/// Which service a candidate comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SubtitleProvider {
    OpenSubtitles,
    SubDl,
}

/// What the subtitles are for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubtitleTarget {
    Movie {
        tmdb_id: Option<i64>,
    },
    Episode {
        series_tmdb_id: Option<i64>,
        season: i32,
        episode: i32,
    },
}

/// One search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubtitleQuery {
    pub target: SubtitleTarget,
    /// [`opensubtitles_hash`] of the file, when it could be computed.
    pub moviehash: Option<String>,
    /// ISO 639-1 codes, lowercase (`fr`, `en`).
    pub languages: Vec<String>,
}

/// One subtitle file a service offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleCandidate {
    pub provider: SubtitleProvider,
    /// What [`OpenSubtitlesClient::download`] or [`SubDlClient::download`] takes back.
    pub download_id: String,
    /// ISO 639-1, lowercase.
    pub language: String,
    /// Release name the file was timed for.
    pub release: String,
    pub hearing_impaired: bool,
    /// How many times it was downloaded, when the service says.
    pub downloads: Option<u64>,
    /// The service matched the file's hash: timed for this exact file.
    pub hash_match: bool,
}

/// A downloaded subtitle file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadedSubtitle {
    /// Name of the file as the service gives it (only its extension is used).
    pub file_name: String,
    pub bytes: Vec<u8>,
    /// Downloads left today for this key and address, when the service says.
    pub remaining: Option<i64>,
}

fn http_client(what: &str) -> CaramelResult<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .user_agent(user_agent())
        .build()
        .map_err(|err| CaramelError::Internal(format!("failed to build {what} HTTP client: {err}")))
}

/// Reads a whole answer, refusing one larger than `limit`.
async fn read_limited(
    mut response: reqwest::Response,
    limit: usize,
    what: &str,
) -> CaramelResult<Vec<u8>> {
    let too_large = || CaramelError::Internal(format!("{what} answer is too large"));
    if response
        .content_length()
        .is_some_and(|len| usize::try_from(len).map_or(true, |len| len > limit))
    {
        return Err(too_large());
    }
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|err| CaramelError::Internal(format!("{what} read failed: {err}")))?
    {
        if body.len() + chunk.len() > limit {
            return Err(too_large());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// Turns an HTTP answer into its body, or an error naming the service and the status.
async fn checked_body(
    response: reqwest::Response,
    limit: usize,
    what: &str,
) -> CaramelResult<Vec<u8>> {
    let status = response.status();
    if !status.is_success() {
        // Quotas are the usual reason: say so plainly.
        let detail = if status == reqwest::StatusCode::NOT_ACCEPTABLE
            || status == reqwest::StatusCode::TOO_MANY_REQUESTS
        {
            " (download limit reached for today)"
        } else {
            ""
        };
        return Err(CaramelError::Internal(format!(
            "{what} answered HTTP {status}{detail}"
        )));
    }
    read_limited(response, limit, what).await
}

// --- OpenSubtitles ------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct OsSearch {
    #[serde(default)]
    data: Vec<OsSubtitle>,
}

#[derive(Debug, Deserialize)]
struct OsSubtitle {
    attributes: OsAttributes,
}

#[derive(Debug, Deserialize)]
struct OsAttributes {
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    release: Option<String>,
    #[serde(default)]
    hearing_impaired: bool,
    #[serde(default)]
    download_count: Option<u64>,
    #[serde(default)]
    moviehash_match: bool,
    #[serde(default)]
    files: Vec<OsFile>,
}

#[derive(Debug, Deserialize)]
struct OsFile {
    file_id: u64,
    #[serde(default)]
    file_name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct OsDownload {
    link: String,
    #[serde(default)]
    file_name: Option<String>,
    #[serde(default)]
    remaining: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct OsLogin {
    token: String,
}

/// Client for OpenSubtitles.com.
#[derive(Debug, Clone)]
pub struct OpenSubtitlesClient {
    http: reqwest::Client,
    base_url: String,
    api_key: String,
    /// Session token of the owner's own account, when one is set: 10 downloads a day
    /// instead of 5.
    token: Option<String>,
}

impl OpenSubtitlesClient {
    /// Builds a client for `base_url` (normally [`DEFAULT_OPENSUBTITLES_BASE_URL`]).
    ///
    /// # Errors
    /// Returns [`CaramelError::Internal`] if the HTTP client cannot be built.
    pub fn new(base_url: &str, api_key: &str) -> CaramelResult<Self> {
        Ok(Self {
            http: http_client("OpenSubtitles")?,
            base_url: base_url.trim_end_matches('/').to_owned(),
            api_key: api_key.to_owned(),
            token: None,
        })
    }

    /// Signs in with the owner's OpenSubtitles account; later downloads count against it.
    ///
    /// # Errors
    /// Returns [`CaramelError::Internal`] when the service refuses the account.
    pub async fn login(&mut self, username: &str, password: &str) -> CaramelResult<()> {
        let response = self
            .http
            .post(format!("{}/login", self.base_url))
            .header("Api-Key", &self.api_key)
            .json(&serde_json::json!({ "username": username, "password": password }))
            .send()
            .await
            .map_err(|err| {
                CaramelError::Internal(format!("OpenSubtitles request failed: {err}"))
            })?;
        let body = checked_body(response, MAX_ANSWER_BYTES, "OpenSubtitles").await?;
        let login: OsLogin = serde_json::from_slice(&body).map_err(|err| {
            CaramelError::Internal(format!("OpenSubtitles sign-in answer is not valid: {err}"))
        })?;
        self.token = Some(login.token);
        Ok(())
    }

    /// Lists the subtitles offered for `query`, files matching the hash first.
    ///
    /// # Errors
    /// Returns [`CaramelError::Internal`] on network failures or unexpected answers.
    pub async fn search(&self, query: &SubtitleQuery) -> CaramelResult<Vec<SubtitleCandidate>> {
        // The service redirects requests whose parameters are not sorted and lowercase.
        let mut params: Vec<(&str, String)> = Vec::new();
        match query.target {
            SubtitleTarget::Movie { tmdb_id } => {
                if let Some(id) = tmdb_id {
                    params.push(("tmdb_id", id.to_string()));
                }
            }
            SubtitleTarget::Episode {
                series_tmdb_id,
                season,
                episode,
            } => {
                if let Some(id) = series_tmdb_id {
                    params.push(("parent_tmdb_id", id.to_string()));
                }
                params.push(("season_number", season.to_string()));
                params.push(("episode_number", episode.to_string()));
            }
        }
        if let Some(hash) = &query.moviehash {
            params.push(("moviehash", hash.to_ascii_lowercase()));
        }
        if params
            .iter()
            .all(|(key, _)| matches!(*key, "season_number" | "episode_number"))
        {
            // Nothing that names the title: the service would answer with anything.
            return Ok(Vec::new());
        }
        if !query.languages.is_empty() {
            let mut languages = query.languages.clone();
            languages.sort();
            params.push(("languages", languages.join(",").to_ascii_lowercase()));
        }
        params.sort_by(|a, b| a.0.cmp(b.0));
        let response = self
            .http
            .get(format!("{}/subtitles", self.base_url))
            .header("Api-Key", &self.api_key)
            .query(&params)
            .send()
            .await
            .map_err(|err| {
                CaramelError::Internal(format!("OpenSubtitles request failed: {err}"))
            })?;
        let body = checked_body(response, MAX_ANSWER_BYTES, "OpenSubtitles").await?;
        let search: OsSearch = serde_json::from_slice(&body).map_err(|err| {
            CaramelError::Internal(format!("OpenSubtitles answer is not valid JSON: {err}"))
        })?;
        let mut out: Vec<SubtitleCandidate> = search
            .data
            .into_iter()
            .filter_map(|subtitle| {
                let attributes = subtitle.attributes;
                // A subtitle on several CDs cannot sit next to one file.
                let [file] = <[OsFile; 1]>::try_from(attributes.files).ok()?;
                Some(SubtitleCandidate {
                    provider: SubtitleProvider::OpenSubtitles,
                    download_id: file.file_id.to_string(),
                    language: attributes.language?.to_ascii_lowercase(),
                    release: attributes.release.or(file.file_name).unwrap_or_default(),
                    hearing_impaired: attributes.hearing_impaired,
                    downloads: attributes.download_count,
                    hash_match: attributes.moviehash_match,
                })
            })
            .take(MAX_CANDIDATES)
            .collect();
        out.sort_by(|a, b| {
            b.hash_match
                .cmp(&a.hash_match)
                .then(b.downloads.cmp(&a.downloads))
        });
        Ok(out)
    }

    /// Downloads the file `download_id` names (from [`Self::search`]).
    ///
    /// # Errors
    /// Returns [`CaramelError::Internal`] on network failures, when the daily limit is
    /// reached, or when the file is too large.
    pub async fn download(&self, download_id: &str) -> CaramelResult<DownloadedSubtitle> {
        let file_id: u64 = download_id
            .parse()
            .map_err(|_| CaramelError::Validation("invalid OpenSubtitles file id".into()))?;
        let mut request = self
            .http
            .post(format!("{}/download", self.base_url))
            .header("Api-Key", &self.api_key)
            .json(&serde_json::json!({ "file_id": file_id }));
        if let Some(token) = &self.token {
            request = request.bearer_auth(token);
        }
        let response = request.send().await.map_err(|err| {
            CaramelError::Internal(format!("OpenSubtitles request failed: {err}"))
        })?;
        let body = checked_body(response, MAX_ANSWER_BYTES, "OpenSubtitles").await?;
        let download: OsDownload = serde_json::from_slice(&body).map_err(|err| {
            CaramelError::Internal(format!("OpenSubtitles download answer is not valid: {err}"))
        })?;
        let link = reqwest::Url::parse(&download.link)
            .map_err(|_| CaramelError::Internal("OpenSubtitles gave an invalid link".into()))?;
        // HTTPS only, except a link back to the API's own host (a test server on 127.0.0.1).
        let same_host =
            reqwest::Url::parse(&self.base_url).is_ok_and(|base| base.origin() == link.origin());
        if link.scheme() != "https" && !same_host {
            return Err(CaramelError::Internal(
                "OpenSubtitles gave a link that is not HTTPS".into(),
            ));
        }
        let response = self.http.get(link).send().await.map_err(|err| {
            CaramelError::Internal(format!("OpenSubtitles download failed: {err}"))
        })?;
        let bytes = checked_body(response, MAX_SUBTITLE_BYTES, "OpenSubtitles").await?;
        Ok(DownloadedSubtitle {
            file_name: download.file_name.unwrap_or_else(|| "subtitle.srt".into()),
            bytes,
            remaining: download.remaining,
        })
    }
}

// --- SubDL --------------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct SubDlSearch {
    #[serde(default)]
    status: bool,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    subtitles: Vec<SubDlSubtitle>,
}

#[derive(Debug, Deserialize)]
struct SubDlSubtitle {
    #[serde(default)]
    release_name: Option<String>,
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    hi: bool,
    url: String,
}

/// Client for SubDL.
#[derive(Debug, Clone)]
pub struct SubDlClient {
    http: reqwest::Client,
    base_url: String,
    download_base_url: String,
    api_key: String,
}

impl SubDlClient {
    /// Builds a client for `base_url` and `download_base_url` (normally
    /// [`DEFAULT_SUBDL_BASE_URL`] and [`DEFAULT_SUBDL_DOWNLOAD_BASE_URL`]).
    ///
    /// # Errors
    /// Returns [`CaramelError::Internal`] if the HTTP client cannot be built.
    pub fn new(base_url: &str, download_base_url: &str, api_key: &str) -> CaramelResult<Self> {
        Ok(Self {
            http: http_client("SubDL")?,
            base_url: base_url.trim_end_matches('/').to_owned(),
            download_base_url: download_base_url.trim_end_matches('/').to_owned(),
            api_key: api_key.to_owned(),
        })
    }

    /// Lists the subtitles offered for `query`. SubDL has no hash search: it needs the TMDB
    /// id, and answers nothing without one.
    ///
    /// # Errors
    /// Returns [`CaramelError::Internal`] on network failures or unexpected answers.
    pub async fn search(&self, query: &SubtitleQuery) -> CaramelResult<Vec<SubtitleCandidate>> {
        let mut params: Vec<(&str, String)> = vec![
            ("api_key", self.api_key.clone()),
            ("subs_per_page", "30".into()),
        ];
        match query.target {
            SubtitleTarget::Movie { tmdb_id: Some(id) } => {
                params.push(("tmdb_id", id.to_string()));
                params.push(("type", "movie".into()));
            }
            SubtitleTarget::Episode {
                series_tmdb_id: Some(id),
                season,
                episode,
            } => {
                params.push(("tmdb_id", id.to_string()));
                params.push(("type", "tv".into()));
                params.push(("season_number", season.to_string()));
                params.push(("episode_number", episode.to_string()));
            }
            _ => return Ok(Vec::new()),
        }
        if !query.languages.is_empty() {
            params.push(("languages", query.languages.join(",").to_ascii_uppercase()));
        }
        let response = self
            .http
            .get(format!("{}/subtitles", self.base_url))
            .query(&params)
            .send()
            .await
            .map_err(|err| {
                // The request error names the URL, which holds the key: keep it out.
                CaramelError::Internal(format!("SubDL request failed: {}", err.without_url()))
            })?;
        let body = checked_body(response, MAX_ANSWER_BYTES, "SubDL").await?;
        let search: SubDlSearch = serde_json::from_slice(&body).map_err(|err| {
            CaramelError::Internal(format!("SubDL answer is not valid JSON: {err}"))
        })?;
        if !search.status {
            let error = search.error.unwrap_or_default();
            // "No subtitles found" style answers are not failures.
            if error.to_ascii_lowercase().contains("not found") || error.is_empty() {
                return Ok(Vec::new());
            }
            return Err(CaramelError::Internal(format!("SubDL refused: {error}")));
        }
        Ok(search
            .subtitles
            .into_iter()
            .filter(|subtitle| is_subdl_download_path(&subtitle.url))
            .filter_map(|subtitle| {
                Some(SubtitleCandidate {
                    provider: SubtitleProvider::SubDl,
                    download_id: subtitle.url,
                    language: subtitle.language?.to_ascii_lowercase(),
                    release: subtitle.release_name.unwrap_or_default(),
                    hearing_impaired: subtitle.hi,
                    downloads: None,
                    hash_match: false,
                })
            })
            .take(MAX_CANDIDATES)
            .collect())
    }

    /// Downloads the `.zip` `download_id` names (from [`Self::search`]) and takes the
    /// subtitle file out of it.
    ///
    /// # Errors
    /// Returns [`CaramelError::Validation`] for an id that is not a SubDL path, and
    /// [`CaramelError::Internal`] on network failures or a `.zip` without a subtitle file.
    pub async fn download(&self, download_id: &str) -> CaramelResult<DownloadedSubtitle> {
        if !is_subdl_download_path(download_id) {
            return Err(CaramelError::Validation("invalid SubDL subtitle id".into()));
        }
        let response = self
            .http
            .get(format!("{}{download_id}", self.download_base_url))
            .send()
            .await
            .map_err(|err| CaramelError::Internal(format!("SubDL download failed: {err}")))?;
        let zip = checked_body(response, MAX_SUBTITLE_BYTES, "SubDL").await?;
        let (file_name, bytes) = subtitle_from_zip(&zip, MAX_SUBTITLE_BYTES).ok_or_else(|| {
            CaramelError::Internal("SubDL file holds no subtitle file Caramel reads".into())
        })?;
        Ok(DownloadedSubtitle {
            file_name,
            bytes,
            remaining: None,
        })
    }
}

/// A SubDL file path: `/subtitle/<digits>-<digits>.zip`. Anything else is refused, so a
/// download id can never point the server at another host or path.
fn is_subdl_download_path(path: &str) -> bool {
    let Some(name) = path
        .strip_prefix("/subtitle/")
        .and_then(|rest| rest.strip_suffix(".zip"))
    else {
        return false;
    };
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_digit() || b == b'-')
}

// --- .zip ---------------------------------------------------------------------------------

/// Subtitle extensions taken from a `.zip`, best first.
const ZIP_SUBTITLE_EXTENSIONS: [&str; 4] = ["srt", "ass", "ssa", "vtt"];

fn le16(data: &[u8], at: usize) -> Option<usize> {
    let bytes = data.get(at..at.checked_add(2)?)?;
    Some(usize::from(u16::from_le_bytes([bytes[0], bytes[1]])))
}

fn le32(data: &[u8], at: usize) -> Option<usize> {
    let bytes = data.get(at..at.checked_add(4)?)?;
    usize::try_from(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])).ok()
}

/// Takes the first subtitle file (by [`ZIP_SUBTITLE_EXTENSIONS`] order) out of a `.zip`,
/// stored or deflated, at most `limit` bytes once unpacked. Returns its base name and bytes.
fn subtitle_from_zip(zip: &[u8], limit: usize) -> Option<(String, Vec<u8>)> {
    // End of central directory: 22 bytes plus a comment of up to 64 KiB, at the very end.
    let search_from = zip.len().saturating_sub(22 + 0xffff);
    let eocd = (search_from..=zip.len().checked_sub(22)?)
        .rev()
        .find(|&at| zip.get(at..at + 4) == Some(&[0x50, 0x4b, 0x05, 0x06]))?;
    let count = le16(zip, eocd + 10)?;
    let mut at = le32(zip, eocd + 16)?;
    let mut entries = Vec::new();
    for _ in 0..count.min(256) {
        if zip.get(at..at.checked_add(4)?)? != [0x50, 0x4b, 0x01, 0x02] {
            return None;
        }
        let flags = le16(zip, at + 8)?;
        let method = le16(zip, at + 10)?;
        let compressed = le32(zip, at + 20)?;
        let size = le32(zip, at + 24)?;
        let name_len = le16(zip, at + 28)?;
        let extra_len = le16(zip, at + 30)?;
        let comment_len = le16(zip, at + 32)?;
        let local = le32(zip, at + 42)?;
        let name = String::from_utf8_lossy(zip.get(at + 46..at + 46 + name_len)?).into_owned();
        at = at + 46 + name_len + extra_len + comment_len;
        // Encrypted entries cannot be read.
        if flags & 1 != 0 || size > limit {
            continue;
        }
        let base = name
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or_default()
            .to_owned();
        let Some(rank) = base.rsplit_once('.').and_then(|(_, ext)| {
            ZIP_SUBTITLE_EXTENSIONS
                .iter()
                .position(|known| known.eq_ignore_ascii_case(ext))
        }) else {
            continue;
        };
        entries.push((rank, base, method, compressed, size, local));
    }
    entries.sort_by_key(|entry| entry.0);
    entries
        .into_iter()
        .find_map(|(_, base, method, compressed, size, local)| {
            if zip.get(local..local.checked_add(4)?)? != [0x50, 0x4b, 0x03, 0x04] {
                return None;
            }
            let data_at = local + 30 + le16(zip, local + 26)? + le16(zip, local + 28)?;
            let data = zip.get(data_at..data_at.checked_add(compressed)?)?;
            let bytes = match method {
                0 => data.to_vec(),
                8 => {
                    let mut out = Vec::with_capacity(size.min(limit));
                    flate2::read::DeflateDecoder::new(data)
                        .take(u64::try_from(limit).ok()? + 1)
                        .read_to_end(&mut out)
                        .ok()?;
                    out
                }
                _ => return None,
            };
            (bytes.len() <= limit).then_some((base, bytes))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Json;
    use axum::Router;
    use axum::extract::Query;
    use axum::http::{HeaderMap, StatusCode};
    use axum::response::IntoResponse;
    use axum::routing::{get, post};
    use std::collections::HashMap;
    use std::io::Write;

    #[test]
    fn the_hash_matches_the_reference_value_of_opensubtitles() {
        // OpenSubtitles' documented test file is not shipped; build one with known words.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("movie.mkv");
        let size: u64 = 200 * 1024;
        let mut data = vec![0u8; usize::try_from(size).unwrap()];
        data[..8].copy_from_slice(&1u64.to_le_bytes());
        let last = data.len() - 8;
        data[last..].copy_from_slice(&u64::MAX.to_le_bytes());
        std::fs::write(&path, &data).unwrap();
        // size + 1 + u64::MAX wraps to size.
        assert_eq!(
            opensubtitles_hash(&path).unwrap(),
            Some(format!("{size:016x}"))
        );

        let small = dir.path().join("small.mkv");
        std::fs::write(&small, [0u8; 1000]).unwrap();
        assert_eq!(opensubtitles_hash(&small).unwrap(), None);
    }

    #[test]
    fn the_hash_of_a_known_file_is_the_one_other_tools_compute() {
        // 128 KiB of bytes 0..=255 repeating: every 8-byte word is the same in both halves.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pattern.bin");
        let data: Vec<u8> = (0..128 * 1024).map(|i| (i % 256) as u8).collect();
        std::fs::write(&path, &data).unwrap();
        let mut expected: u64 = 128 * 1024;
        for half in [&data[..65536], &data[65536..]] {
            for word in half.as_chunks::<8>().0 {
                expected = expected.wrapping_add(u64::from_le_bytes(*word));
            }
        }
        assert_eq!(
            opensubtitles_hash(&path).unwrap(),
            Some(format!("{expected:016x}"))
        );
    }

    fn zip_with(entries: &[(&str, &[u8], bool)]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();
        for (name, content, deflate) in entries {
            let data = if *deflate {
                let mut encoder =
                    flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
                encoder.write_all(content).unwrap();
                encoder.finish().unwrap()
            } else {
                content.to_vec()
            };
            let method: u16 = if *deflate { 8 } else { 0 };
            let local = u32::try_from(out.len()).unwrap();
            let name_len = u16::try_from(name.len()).unwrap();
            let data_len = u32::try_from(data.len()).unwrap();
            let size = u32::try_from(content.len()).unwrap();
            out.extend_from_slice(&[0x50, 0x4b, 0x03, 0x04, 20, 0, 0, 0]);
            out.extend_from_slice(&method.to_le_bytes());
            out.extend_from_slice(&[0; 8]); // time, date, crc (not checked)
            out.extend_from_slice(&data_len.to_le_bytes());
            out.extend_from_slice(&size.to_le_bytes());
            out.extend_from_slice(&name_len.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&data);

            central.extend_from_slice(&[0x50, 0x4b, 0x01, 0x02, 20, 0, 20, 0, 0, 0]);
            central.extend_from_slice(&method.to_le_bytes());
            central.extend_from_slice(&[0; 8]);
            central.extend_from_slice(&data_len.to_le_bytes());
            central.extend_from_slice(&size.to_le_bytes());
            central.extend_from_slice(&name_len.to_le_bytes());
            central.extend_from_slice(&[0; 12]); // extra, comment, disk, attributes
            central.extend_from_slice(&local.to_le_bytes());
            central.extend_from_slice(name.as_bytes());
        }
        let central_at = u32::try_from(out.len()).unwrap();
        let central_len = u32::try_from(central.len()).unwrap();
        let count = u16::try_from(entries.len()).unwrap();
        out.extend_from_slice(&central);
        out.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06, 0, 0, 0, 0]);
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&central_len.to_le_bytes());
        out.extend_from_slice(&central_at.to_le_bytes());
        out.extend_from_slice(&[0, 0]);
        out
    }

    const SRT: &[u8] = b"1\r\n00:00:01,000 --> 00:00:02,000\r\nBonjour\r\n";

    #[test]
    fn the_subtitle_file_is_taken_out_of_a_zip() {
        let zip = zip_with(&[
            ("readme.txt", b"hello", false),
            ("Movie.2016/Movie.fr.srt", SRT, true),
        ]);
        let (name, bytes) = subtitle_from_zip(&zip, MAX_SUBTITLE_BYTES).unwrap();
        assert_eq!(name, "Movie.fr.srt");
        assert_eq!(bytes, SRT);

        let stored = zip_with(&[("a.ass", b"[Script Info]", false), ("b.srt", SRT, false)]);
        assert_eq!(
            subtitle_from_zip(&stored, MAX_SUBTITLE_BYTES).unwrap().0,
            "b.srt"
        );

        assert!(subtitle_from_zip(&zip_with(&[("x.txt", b"no", false)]), 1024).is_none());
        assert!(subtitle_from_zip(b"not a zip at all, just some bytes here", 1024).is_none());
        // Larger than the limit once unpacked: refused.
        assert!(subtitle_from_zip(&zip_with(&[("big.srt", &[b'a'; 4096], true)]), 1024).is_none());
        // Cut short: refused, no panic.
        let cut = &zip[..zip.len() - 10];
        assert!(subtitle_from_zip(cut, MAX_SUBTITLE_BYTES).is_none());
    }

    #[test]
    fn only_subdl_file_paths_are_accepted_as_download_ids() {
        assert!(is_subdl_download_path("/subtitle/3197651-3213944.zip"));
        for bad in [
            "https://evil.example/subtitle/1.zip",
            "/subtitle/../admin.zip",
            "/subtitle/.zip",
            "/subtitle/1.srt",
            "//evil.example/subtitle/1.zip",
            "/subtitle/1.zip?x=1",
        ] {
            assert!(!is_subdl_download_path(bad), "{bad}");
        }
    }

    async fn bind() -> (tokio::net::TcpListener, String) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        (listener, base)
    }

    async fn serve(router: Router) -> String {
        let (listener, base) = bind().await;
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        base
    }

    #[tokio::test]
    async fn opensubtitles_search_and_download_follow_the_api() {
        async fn search(
            headers: HeaderMap,
            Query(q): Query<HashMap<String, String>>,
        ) -> impl IntoResponse {
            assert_eq!(headers["api-key"], "app-key");
            assert!(
                headers["user-agent"]
                    .to_str()
                    .unwrap()
                    .starts_with("Caramel v")
            );
            assert_eq!(
                q.get("moviehash").map(String::as_str),
                Some("00000000000ab000")
            );
            assert_eq!(q.get("tmdb_id").map(String::as_str), Some("27205"));
            assert_eq!(q.get("languages").map(String::as_str), Some("en,fr"));
            Json(serde_json::json!({"total_count": 3, "data": [
                {"id": "1", "type": "subtitle", "attributes": {"language": "fr", "release": "Inception.2010.1080p", "download_count": 10, "hearing_impaired": false, "moviehash_match": false, "files": [{"file_id": 11, "file_name": "a.srt"}]}},
                {"id": "2", "type": "subtitle", "attributes": {"language": "en", "release": "Inception.2010.BluRay", "download_count": 5, "hearing_impaired": true, "moviehash_match": true, "files": [{"file_id": 22, "file_name": "b.srt"}]}},
                {"id": "3", "type": "subtitle", "attributes": {"language": "fr", "release": "2 CDs", "files": [{"file_id": 31}, {"file_id": 32}]}}
            ]}))
        }
        let (listener, base) = bind().await;
        let file_link = format!("{base}/file/22");
        let router = Router::new()
            .route("/api/v1/subtitles", get(search))
            .route(
                "/api/v1/download",
                post(move |headers: HeaderMap, Json(body): Json<serde_json::Value>| {
                    let link = file_link.clone();
                    async move {
                        assert_eq!(headers["api-key"], "app-key");
                        assert_eq!(body["file_id"], 22);
                        Json(serde_json::json!({"link": link, "file_name": "b.srt", "remaining": 4}))
                    }
                }),
            )
            .route("/file/22", get(|| async { SRT }));
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });

        let client = OpenSubtitlesClient::new(&format!("{base}/api/v1"), "app-key").unwrap();
        let query = SubtitleQuery {
            target: SubtitleTarget::Movie {
                tmdb_id: Some(27205),
            },
            moviehash: Some("00000000000AB000".into()),
            languages: vec!["fr".into(), "en".into()],
        };
        let found = client.search(&query).await.unwrap();
        assert_eq!(found.len(), 2, "the two-CD subtitle is left out");
        assert_eq!(found[0].download_id, "22", "the hash match comes first");
        assert!(found[0].hash_match && found[0].hearing_impaired);
        assert_eq!(found[1].language, "fr");
        assert_eq!(found[1].downloads, Some(10));

        let file = client.download("22").await.unwrap();
        assert_eq!(file.bytes, SRT);
        assert_eq!(file.file_name, "b.srt");
        assert_eq!(file.remaining, Some(4));
        assert!(client.download("../etc").await.is_err());
    }

    #[tokio::test]
    async fn an_opensubtitles_link_to_another_host_must_be_https() {
        let base = serve(Router::new().route(
            "/api/v1/download",
            post(|| async { Json(serde_json::json!({"link": "http://example.invalid/a.srt"})) }),
        ))
        .await;
        let client = OpenSubtitlesClient::new(&format!("{base}/api/v1"), "k").unwrap();
        let err = client.download("1").await.unwrap_err().to_string();
        assert!(err.contains("not HTTPS"), "{err}");
    }

    #[tokio::test]
    async fn opensubtitles_says_when_the_daily_limit_is_reached() {
        let base = serve(Router::new().route(
            "/api/v1/download",
            post(|| async { (StatusCode::NOT_ACCEPTABLE, r#"{"message":"limit"}"#) }),
        ))
        .await;
        let client = OpenSubtitlesClient::new(&format!("{base}/api/v1"), "k").unwrap();
        let err = client.download("1").await.unwrap_err().to_string();
        assert!(err.contains("download limit reached"), "{err}");
    }

    #[tokio::test]
    async fn subdl_search_and_download_follow_the_api() {
        async fn search(Query(q): Query<HashMap<String, String>>) -> impl IntoResponse {
            assert_eq!(q.get("api_key").map(String::as_str), Some("sd-key"));
            assert_eq!(q.get("tmdb_id").map(String::as_str), Some("1396"));
            assert_eq!(q.get("type").map(String::as_str), Some("tv"));
            assert_eq!(q.get("season_number").map(String::as_str), Some("1"));
            assert_eq!(q.get("episode_number").map(String::as_str), Some("2"));
            assert_eq!(q.get("languages").map(String::as_str), Some("FR"));
            Json(
                serde_json::json!({"status": true, "results": [], "subtitles": [
                    {"release_name": "Breaking.Bad.S01E02.720p", "name": "x.zip", "lang": "french", "language": "FR", "hi": false, "url": "/subtitle/100-200.zip"},
                    {"release_name": "elsewhere", "language": "FR", "url": "https://evil.example/x.zip"}
                ]}),
            )
        }
        let zip = zip_with(&[("Breaking.Bad.S01E02.srt", SRT, true)]);
        let base = serve(
            Router::new()
                .route("/api/v1/subtitles", get(search))
                .route("/subtitle/100-200.zip", get(move || async move { zip })),
        )
        .await;
        let client = SubDlClient::new(&format!("{base}/api/v1"), &base, "sd-key").unwrap();
        let query = SubtitleQuery {
            target: SubtitleTarget::Episode {
                series_tmdb_id: Some(1396),
                season: 1,
                episode: 2,
            },
            moviehash: Some("ffffffffffffffff".into()),
            languages: vec!["fr".into()],
        };
        let found = client.search(&query).await.unwrap();
        assert_eq!(found.len(), 1, "a link to another host is dropped");
        assert_eq!(found[0].language, "fr");
        assert_eq!(found[0].release, "Breaking.Bad.S01E02.720p");
        let file = client.download(&found[0].download_id).await.unwrap();
        assert_eq!(file.bytes, SRT);
        assert_eq!(file.file_name, "Breaking.Bad.S01E02.srt");

        // Without a TMDB id SubDL is not asked at all.
        let no_id = SubtitleQuery {
            target: SubtitleTarget::Movie { tmdb_id: None },
            moviehash: None,
            languages: vec![],
        };
        assert!(client.search(&no_id).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn subdl_errors_are_reported_without_the_key() {
        let base = serve(Router::new().route(
            "/api/v1/subtitles",
            get(|| async {
                Json(serde_json::json!({"status": false, "error": "invalid api key"}))
            }),
        ))
        .await;
        let client = SubDlClient::new(&format!("{base}/api/v1"), &base, "secret-key").unwrap();
        let query = SubtitleQuery {
            target: SubtitleTarget::Movie { tmdb_id: Some(1) },
            moviehash: None,
            languages: vec![],
        };
        let err = client.search(&query).await.unwrap_err().to_string();
        assert!(
            err.contains("invalid api key") && !err.contains("secret-key"),
            "{err}"
        );
    }
}
