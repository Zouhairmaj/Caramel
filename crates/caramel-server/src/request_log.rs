//! One log line per HTTP request: method, path, status, duration and client.
//!
//! The query string is never logged: Jellyfin clients may pass their session token
//! as `?api_key=…`. Requests that end in 404 (unknown routes) are logged too, so the
//! log shows exactly what a client such as Infuse asks for.

use std::net::SocketAddr;
use std::time::Instant;

use axum::extract::{ConnectInfo, Request};
use axum::http::HeaderMap;
use axum::http::header::{AUTHORIZATION, USER_AGENT};
use axum::middleware::Next;
use axum::response::Response;

/// Longest client description kept in a log line.
const MAX_CLIENT_LEN: usize = 120;

/// Longest request path kept in a log line.
const MAX_PATH_LEN: usize = 512;

/// Axum middleware that logs every request once its response headers are ready.
///
/// `duration_ms` is the time until the response headers are sent; for a video stream
/// it does not include the time spent sending the body.
pub async fn log_request(request: Request, next: Next) -> Response {
    let start = Instant::now();
    let method = request.method().clone();
    let path = truncate(request.uri().path(), MAX_PATH_LEN);
    let client = describe_client(request.headers());
    let ip = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|info| info.0.ip().to_string())
        .unwrap_or_else(|| "-".to_owned());

    // A client that closes the connection before the answer is ready drops this future:
    // without this guard such a request left no trace at all in the log.
    let mut aborted = AbortedRequest {
        armed: true,
        start,
        method: method.to_string(),
        path: path.clone(),
        ip: ip.clone(),
        client: client.clone(),
    };
    let response = next.run(request).await;
    aborted.armed = false;

    let status = response.status().as_u16();
    let duration_ms = start.elapsed().as_millis();
    if response.status().is_server_error() {
        tracing::error!(%method, %path, status, duration_ms, %ip, %client, "request");
    } else {
        tracing::info!(%method, %path, status, duration_ms, %ip, %client, "request");
    }
    response
}

/// Logs a request whose client went away before the response headers were ready.
struct AbortedRequest {
    armed: bool,
    start: Instant,
    method: String,
    path: String,
    ip: String,
    client: String,
}

impl Drop for AbortedRequest {
    fn drop(&mut self) {
        if self.armed {
            let duration_ms = self.start.elapsed().as_millis();
            tracing::info!(
                method = %self.method,
                path = %self.path,
                duration_ms,
                ip = %self.ip,
                client = %self.client,
                "request aborted by client"
            );
        }
    }
}

/// `Client/Version (Device)` from a Jellyfin `MediaBrowser` authorization header,
/// else the `User-Agent`, else `-`.
#[must_use]
pub fn describe_client(headers: &HeaderMap) -> String {
    let from_auth = ["x-emby-authorization", AUTHORIZATION.as_str()]
        .iter()
        .filter_map(|name| headers.get(*name).and_then(|v| v.to_str().ok()))
        .find_map(parse_mediabrowser_client);

    let raw = from_auth
        .or_else(|| {
            headers
                .get(USER_AGENT)
                .and_then(|v| v.to_str().ok())
                .map(str::trim)
                .filter(|ua| !ua.is_empty())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "-".to_owned());

    truncate(&raw, MAX_CLIENT_LEN)
}

/// Parse `MediaBrowser Client="Infuse", Device="Apple TV", Version="8.0", Token="…"`
/// into `Infuse/8.0 (Apple TV)`. The token is never returned.
fn parse_mediabrowser_client(value: &str) -> Option<String> {
    let (scheme, params) = value.trim().split_once(char::is_whitespace)?;
    if !scheme.eq_ignore_ascii_case("mediabrowser") && !scheme.eq_ignore_ascii_case("emby") {
        return None;
    }
    let pairs = split_unquoted_commas(params);
    let field = |wanted: &str| {
        pairs.iter().find_map(|pair| {
            let (key, raw) = pair.split_once('=')?;
            if !key.trim().eq_ignore_ascii_case(wanted) {
                return None;
            }
            let v = raw.trim().trim_matches('"').trim();
            (!v.is_empty()).then(|| v.to_owned())
        })
    };

    let client = field("client")?;
    let mut out = client;
    if let Some(version) = field("version") {
        out.push('/');
        out.push_str(&version);
    }
    if let Some(device) = field("device") {
        out.push_str(" (");
        out.push_str(&device);
        out.push(')');
    }
    Some(out)
}

/// Split `a="x, y", b="z"` at the commas that are outside double quotes.
fn split_unquoted_commas(params: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut in_quotes = false;
    let mut start = 0;
    for (i, c) in params.char_indices() {
        match c {
            '"' => in_quotes = !in_quotes,
            ',' if !in_quotes => {
                parts.push(&params[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&params[start..]);
    parts
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_owned();
    }
    let mut out: String = s.chars().take(max).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    #[test]
    fn jellyfin_header_gives_client_version_device_without_token() {
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-emby-authorization",
            HeaderValue::from_static(
                r#"MediaBrowser Client="Infuse", Device="Apple TV", DeviceId="abc", Version="8.0", Token="secret.sig""#,
            ),
        );
        headers.insert(USER_AGENT, HeaderValue::from_static("Infuse-Direct/8.0"));
        let client = describe_client(&headers);
        assert_eq!(client, "Infuse/8.0 (Apple TV)");
        assert!(!client.contains("secret"));
    }

    #[test]
    fn commas_inside_quotes_are_kept() {
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-emby-authorization",
            HeaderValue::from_static(
                r#"MediaBrowser Client="Infuse", Device="Living room, TV", Token="a,b""#,
            ),
        );
        assert_eq!(describe_client(&headers), "Infuse (Living room, TV)");
    }

    #[test]
    fn authorization_header_also_works() {
        let mut headers = HeaderMap::new();
        headers.insert(
            AUTHORIZATION,
            HeaderValue::from_static(r#"MediaBrowser Client="Swiftfin""#),
        );
        assert_eq!(describe_client(&headers), "Swiftfin");
    }

    #[test]
    fn falls_back_to_user_agent_then_dash() {
        let mut headers = HeaderMap::new();
        headers.insert(AUTHORIZATION, HeaderValue::from_static("Bearer abc"));
        assert_eq!(describe_client(&headers), "-");
        headers.insert(USER_AGENT, HeaderValue::from_static("Mozilla/5.0"));
        assert_eq!(describe_client(&headers), "Mozilla/5.0");
    }

    #[test]
    fn long_user_agent_is_truncated() {
        let mut headers = HeaderMap::new();
        let long = "a".repeat(300);
        headers.insert(USER_AGENT, HeaderValue::from_str(&long).expect("header"));
        assert_eq!(
            describe_client(&headers).chars().count(),
            MAX_CLIENT_LEN + 1
        );
    }
}
