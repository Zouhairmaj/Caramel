//! Refuses writes that another website sends through the visitor's browser (CSRF).
//!
//! The session cookie is `SameSite=Lax`: a page on a *different site* cannot attach it to a
//! `POST`. Two cases remain. A page on the *same site* but another origin (another service
//! of the same machine, on another port) can, with a plain HTML form. And a cross-site form
//! reaches the endpoints that need no session at all (sign-out).
//!
//! A forged write is told apart without any server setting or token, so nothing changes
//! behind a reverse proxy that rewrites `Host`:
//!
//! 1. `Sec-Fetch-Site` (sent by browsers to HTTPS and localhost servers) says where the
//!    request comes from: only `same-origin` and `none` (typed address, bookmark) pass.
//! 2. Without it, a request with no `Origin` is not a browser write (apps, scripts): passes.
//! 3. An `Origin` that names this server (`Host`, or `X-Forwarded-Host` behind a proxy) with
//!    the scheme it is served on (`http`, or `X-Forwarded-Proto` behind a proxy) passes.
//! 4. Otherwise the write must be `Content-Type: application/json`, which Caramel's web app
//!    always sends and an HTML form cannot. A script on another origin can, but the browser
//!    then withholds the cookie (CORS without credentials).

use axum::extract::Request;
use axum::http::header::{CONTENT_TYPE, COOKIE, HOST, ORIGIN};
use axum::http::{HeaderMap, Method};
use axum::middleware::Next;
use axum::response::Response;

use crate::error::ApiError;

/// Axum middleware for the native API: `403` on a forged browser write (see module docs).
pub async fn reject_forged_browser_writes(
    request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let is_write = !matches!(
        *request.method(),
        Method::GET | Method::HEAD | Method::OPTIONS
    );
    if is_write && is_forged_browser_write(request.headers()) {
        return Err(ApiError::forbidden(
            "This request comes from another website and was refused.",
        ));
    }
    Ok(next.run(request).await)
}

/// Axum middleware for the Jellyfin-compatible API: a forged browser write (see module docs)
/// loses its cookies, so it cannot act as the person signed in to the web app.
///
/// Unlike the native API, the request itself is let through. Jellyfin apps and web clients
/// hosted on another origin sign in with a token in a header or in the query, never with the
/// cookie, and some of their writes need no sign-in at all (asking for a Quick Connect code).
pub async fn drop_cookies_on_forged_browser_writes(mut request: Request, next: Next) -> Response {
    let is_write = !matches!(
        *request.method(),
        Method::GET | Method::HEAD | Method::OPTIONS
    );
    if is_write
        && request.headers().contains_key(COOKIE)
        && is_forged_browser_write(request.headers())
    {
        request.headers_mut().remove(COOKIE);
    }
    next.run(request).await
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
}

fn is_forged_browser_write(headers: &HeaderMap) -> bool {
    if let Some(site) = header(headers, "sec-fetch-site") {
        return !(site.eq_ignore_ascii_case("same-origin") || site.eq_ignore_ascii_case("none"));
    }
    let Some(origin) = headers.get(ORIGIN) else {
        return false;
    };
    // Caramel itself listens on plain HTTP; only a proxy in front of it can make the page
    // HTTPS, and says so. A page on `https://host` is another origin than `http://host`.
    let served_scheme = header(headers, "x-forwarded-proto")
        .and_then(|v| v.split(',').next())
        .map_or("http", str::trim);
    let origin_authority = origin
        .to_str()
        .ok()
        .and_then(|o| o.split_once("://"))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case(served_scheme))
        .map(|(_, rest)| rest.trim_end_matches('/'));
    let names_this_server = |name: Option<&str>| matches!((name, origin_authority), (Some(n), Some(o)) if n.eq_ignore_ascii_case(o));
    if names_this_server(header(headers, HOST.as_str()))
        || names_this_server(header(headers, "x-forwarded-host"))
    {
        return false;
    }
    !header(headers, CONTENT_TYPE.as_str()).is_some_and(|ct| {
        ct.get(..16)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("application/json"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::{HeaderName, HeaderValue};

    fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.insert(
                HeaderName::from_bytes(name.as_bytes()).unwrap(),
                HeaderValue::from_str(value).unwrap(),
            );
        }
        map
    }

    #[test]
    fn apps_and_scripts_without_origin_pass() {
        assert!(!is_forged_browser_write(&headers(&[(
            "host",
            "nas.lan:8096"
        )])));
    }

    #[test]
    fn the_web_app_passes_directly_and_behind_a_proxy() {
        // Same origin, plain HTTP on the home network (no Sec-Fetch-Site there).
        assert!(!is_forged_browser_write(&headers(&[
            ("host", "192.168.1.20:8096"),
            ("origin", "http://192.168.1.20:8096"),
        ])));
        // HTTPS proxy that rewrites Host: the browser vouches for the origin.
        assert!(!is_forged_browser_write(&headers(&[
            ("host", "127.0.0.1:8096"),
            ("origin", "https://caramel.example.com"),
            ("sec-fetch-site", "same-origin"),
        ])));
        // HTTPS proxy and a browser without Sec-Fetch-Site: the proxy names the scheme.
        assert!(!is_forged_browser_write(&headers(&[
            ("host", "caramel.example.com"),
            ("origin", "https://caramel.example.com"),
            ("x-forwarded-proto", "https"),
        ])));
        // Plain-HTTP proxy that rewrites Host: forwarded name, or the app's JSON content type.
        assert!(!is_forged_browser_write(&headers(&[
            ("host", "127.0.0.1:8096"),
            ("origin", "http://nas.lan"),
            ("x-forwarded-host", "nas.lan"),
        ])));
        assert!(!is_forged_browser_write(&headers(&[
            ("host", "127.0.0.1:8096"),
            ("origin", "http://nas.lan"),
            ("content-type", "application/json"),
        ])));
    }

    #[test]
    fn a_form_from_another_origin_is_refused() {
        // Another service of the same machine (same site, other port): the cookie would follow.
        assert!(is_forged_browser_write(&headers(&[
            ("host", "nas.lan:8096"),
            ("origin", "http://nas.lan:5000"),
            ("content-type", "application/x-www-form-urlencoded"),
        ])));
        // A bodyless form has no content type at all.
        assert!(is_forged_browser_write(&headers(&[
            ("host", "nas.lan:8096"),
            ("origin", "https://evil.example"),
        ])));
        // Same host and port over HTTPS while Caramel is served over plain HTTP: another origin.
        assert!(is_forged_browser_write(&headers(&[
            ("host", "nas.lan"),
            ("origin", "https://nas.lan"),
        ])));
        // The browser says so itself, whatever the rest claims.
        for site in ["cross-site", "same-site"] {
            assert!(is_forged_browser_write(&headers(&[
                ("host", "caramel.example.com"),
                ("origin", "https://caramel.example.com"),
                ("content-type", "application/json"),
                ("sec-fetch-site", site),
            ])));
        }
    }
}
