//! Jellyfin client authentication: token extraction from every format Jellyfin clients send.
//!
//! The token itself is a regular Caramel HMAC session token (see [`crate::auth`]), so a
//! Jellyfin client and the web UI share the same accounts and sessions.

use axum::extract::FromRequestParts;
use axum::http::HeaderMap;
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use caramel_core::User;

use crate::auth::{extract_token_from_headers, resolve_session_user};
use crate::error::ApiError;
use crate::state::AppState;

/// Query parameter names Jellyfin clients use to pass the access token.
const TOKEN_QUERY_KEYS: [&str; 3] = ["api_key", "apikey", "x-emby-token"];

/// Parse the `Token` field of a `MediaBrowser`/`Emby` authorization header value:
/// `MediaBrowser Client="Infuse", Device="Apple TV", DeviceId="…", Version="…", Token="…"`.
#[must_use]
pub fn parse_mediabrowser_token(value: &str) -> Option<String> {
    let trimmed = value.trim();
    let (scheme, params) = trimmed.split_once(char::is_whitespace)?;
    if !scheme.eq_ignore_ascii_case("mediabrowser") && !scheme.eq_ignore_ascii_case("emby") {
        return None;
    }
    params.split(',').find_map(|pair| {
        let (key, raw) = pair.split_once('=')?;
        if !key.trim().eq_ignore_ascii_case("token") {
            return None;
        }
        let token = raw.trim().trim_matches('"').trim();
        (!token.is_empty()).then(|| token.to_owned())
    })
}

/// Extract a session token from any location a Jellyfin (or Caramel web) client may use.
#[must_use]
pub fn extract_jellyfin_token(headers: &HeaderMap, query: Option<&str>) -> Option<String> {
    for name in ["x-emby-token", "x-mediabrowser-token"] {
        if let Some(token) = headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|t| !t.is_empty())
        {
            return Some(token.to_owned());
        }
    }

    for name in [AUTHORIZATION.as_str(), "x-emby-authorization"] {
        if let Some(token) = headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .and_then(parse_mediabrowser_token)
        {
            return Some(token);
        }
    }

    if let Some(query) = query {
        for pair in query.split('&') {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            if TOKEN_QUERY_KEYS.iter().any(|k| key.eq_ignore_ascii_case(k)) && !value.is_empty() {
                return Some(percent_decode(value));
            }
        }
    }

    extract_token_from_headers(headers)
}

/// Minimal `%XX` / `+` decoder for token query values (tokens are URL-safe base64 anyway).
pub(crate) fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
                if let Some(value) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                    out.push(value);
                    i += 3;
                    continue;
                }
                out.push(b'%');
            }
            b'+' => out.push(b' '),
            other => out.push(other),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Axum extractor requiring a signed-in user, authenticated the Jellyfin way.
#[derive(Debug, Clone)]
pub struct JellyfinUser(pub User);

impl FromRequestParts<AppState> for JellyfinUser {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let token = extract_jellyfin_token(&parts.headers, parts.uri.query())
            .ok_or_else(|| ApiError::unauthorized("authentication required"))?;
        Ok(Self(resolve_session_user(state, &token).await?))
    }
}

/// [`JellyfinUser`], with the session epoch the request was authenticated at: for handlers
/// that sign something derived from the session (stream tickets).
#[derive(Debug, Clone)]
pub struct JellyfinSession {
    pub user: User,
    pub epoch: i64,
}

impl FromRequestParts<AppState> for JellyfinSession {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let token = extract_jellyfin_token(&parts.headers, parts.uri.query())
            .ok_or_else(|| ApiError::unauthorized("authentication required"))?;
        let (user, epoch) = crate::auth::resolve_session(state, &token).await?;
        Ok(Self { user, epoch })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn parses_mediabrowser_header() {
        let value = r#"MediaBrowser Client="Infuse", Device="Apple TV", DeviceId="abc", Version="8.0", Token="tok.sig""#;
        assert_eq!(parse_mediabrowser_token(value).as_deref(), Some("tok.sig"));
        assert_eq!(
            parse_mediabrowser_token(r#"Emby UserId="x", Token=abc"#).as_deref(),
            Some("abc")
        );
        assert_eq!(
            parse_mediabrowser_token(r#"MediaBrowser Client="Swiftfin""#),
            None
        );
        assert_eq!(parse_mediabrowser_token("Bearer abc"), None);
    }

    #[test]
    fn extracts_token_from_all_locations() {
        let mut headers = HeaderMap::new();
        headers.insert("X-Emby-Token", HeaderValue::from_static("from-header"));
        assert_eq!(
            extract_jellyfin_token(&headers, None).as_deref(),
            Some("from-header")
        );

        let mut headers = HeaderMap::new();
        headers.insert(
            "X-Emby-Authorization",
            HeaderValue::from_static(r#"MediaBrowser Client="Kodi", Token="from-emby-auth""#),
        );
        assert_eq!(
            extract_jellyfin_token(&headers, None).as_deref(),
            Some("from-emby-auth")
        );

        let headers = HeaderMap::new();
        assert_eq!(
            extract_jellyfin_token(&headers, Some("Static=true&api_key=from%2Dquery")).as_deref(),
            Some("from-query")
        );
        assert_eq!(
            extract_jellyfin_token(&headers, Some("ApiKey=k2")).as_deref(),
            Some("k2")
        );
        assert_eq!(extract_jellyfin_token(&headers, Some("Static=true")), None);

        let mut headers = HeaderMap::new();
        headers.insert(AUTHORIZATION, HeaderValue::from_static("Bearer web-token"));
        assert_eq!(
            extract_jellyfin_token(&headers, None).as_deref(),
            Some("web-token")
        );
    }
}
