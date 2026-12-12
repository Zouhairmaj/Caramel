//! App updates end to end (CAR-277): ask GitHub for the releases, then fetch the signed
//! checksum, the signature and the Mac zip, against a fake GitHub served over HTTPS on this
//! machine.
//!
//! The update code only accepts `https` addresses on GitHub's hosts. The test client goes
//! through a local proxy: every `CONNECT github.com:443` lands on the fake server, which
//! answers with a certificate signed by a test-only authority (`tests/fixtures/update-tls`)
//! that only this client trusts. Nothing leaves the machine.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair as _};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use caramel_server::updates::{
    self, Download, InstallStep, MAC_ZIP_SUFFIX, Release, Target, UpdateError,
};
use sha2::{Digest, Sha256};
use tempfile::TempDir;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::pki_types::pem::PemObject;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer};
use tokio_util::sync::CancellationToken;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/update-tls");

/// What the fake GitHub answers for one path (with its query string).
#[derive(Clone)]
enum Reply {
    /// Status and body, sent whole.
    Body(u16, Vec<u8>),
    /// A 200 announcing `len` bytes, sending the first `sent`, then nothing more.
    Stall { len: usize, sent: Vec<u8> },
}

/// A fake GitHub reached through a local HTTPS proxy.
struct FakeGithub {
    proxy_url: String,
    routes: Arc<Mutex<HashMap<String, Reply>>>,
    /// `host path` of every request served, in order.
    seen: Arc<Mutex<Vec<String>>>,
}

impl FakeGithub {
    async fn start() -> Self {
        let certs = CertificateDer::pem_file_iter(format!("{FIXTURES}/server.pem"))
            .expect("read server.pem")
            .collect::<Result<Vec<_>, _>>()
            .expect("parse server.pem");
        let key = PrivateKeyDer::from_pem_file(format!("{FIXTURES}/server.key"))
            .expect("read server.key");
        let config = ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(certs, key)
            .expect("server TLS config");
        let acceptor = TlsAcceptor::from(Arc::new(config));
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind proxy");
        let addr = listener.local_addr().expect("proxy address");
        let routes: Arc<Mutex<HashMap<String, Reply>>> = Arc::default();
        let seen: Arc<Mutex<Vec<String>>> = Arc::default();
        let (routes_task, seen_task) = (Arc::clone(&routes), Arc::clone(&seen));
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let acceptor = acceptor.clone();
                let routes = Arc::clone(&routes_task);
                let seen = Arc::clone(&seen_task);
                tokio::spawn(async move {
                    let _ = serve_tunnel(stream, acceptor, routes, seen).await;
                });
            }
        });
        Self {
            proxy_url: format!("http://{addr}"),
            routes,
            seen,
        }
    }

    fn route(&self, path: &str, reply: Reply) {
        self.routes
            .lock()
            .expect("routes lock")
            .insert(path.to_owned(), reply);
    }

    fn seen(&self) -> Vec<String> {
        self.seen.lock().expect("seen lock").clone()
    }

    /// A client like the app's, that reaches GitHub through the fake one.
    fn client(&self) -> reqwest::Client {
        let ca = std::fs::read(format!("{FIXTURES}/ca.pem")).expect("read ca.pem");
        reqwest::Client::builder()
            .proxy(reqwest::Proxy::all(&self.proxy_url).expect("proxy url"))
            .tls_certs_only([reqwest::Certificate::from_pem(&ca).expect("parse ca.pem")])
            .https_only(true)
            .build()
            .expect("test client")
    }
}

/// Read until the blank line that ends HTTP headers; `None` when the peer closed first.
async fn read_head<S: AsyncRead + Unpin>(stream: &mut S) -> std::io::Result<Option<String>> {
    let mut head = Vec::new();
    let mut byte = [0_u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if stream.read(&mut byte).await? == 0 {
            return Ok(None);
        }
        head.push(byte[0]);
    }
    Ok(Some(String::from_utf8_lossy(&head).into_owned()))
}

async fn serve_tunnel(
    mut stream: TcpStream,
    acceptor: TlsAcceptor,
    routes: Arc<Mutex<HashMap<String, Reply>>>,
    seen: Arc<Mutex<Vec<String>>>,
) -> std::io::Result<()> {
    let Some(connect) = read_head(&mut stream).await? else {
        return Ok(());
    };
    // `CONNECT github.com:443 HTTP/1.1`
    let target = connect.split_whitespace().nth(1).unwrap_or_default();
    let host = target.split(':').next().unwrap_or_default().to_owned();
    stream
        .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
        .await?;
    let mut tls = acceptor.accept(stream).await?;
    while let Some(request) = read_head(&mut tls).await? {
        let path = request
            .split_whitespace()
            .nth(1)
            .unwrap_or_default()
            .to_owned();
        seen.lock()
            .expect("seen lock")
            .push(format!("{host} {path}"));
        let reply = routes.lock().expect("routes lock").get(&path).cloned();
        match reply {
            Some(Reply::Body(status, body)) => write_reply(&mut tls, status, &body).await?,
            Some(Reply::Stall { len, sent }) => {
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n"
                );
                tls.write_all(head.as_bytes()).await?;
                tls.write_all(&sent).await?;
                tls.flush().await?;
                tokio::time::sleep(Duration::from_secs(30)).await;
                return Ok(());
            }
            None => write_reply(&mut tls, 404, b"Not Found").await?,
        }
    }
    Ok(())
}

async fn write_reply<S: AsyncWrite + Unpin>(
    stream: &mut S,
    status: u16,
    body: &[u8],
) -> std::io::Result<()> {
    let head = format!(
        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nContent-Type: application/octet-stream\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(body).await?;
    stream.flush().await
}

/// A fresh Ed25519 key, as `examples/sign_update.rs` makes them.
fn signing_key() -> (Ed25519KeyPair, [u8; 32]) {
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).expect("generate key");
    let pair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).expect("load key");
    let public: [u8; 32] = pair
        .public_key()
        .as_ref()
        .try_into()
        .expect("32-byte public key");
    (pair, public)
}

fn sign(pair: &Ed25519KeyPair, message: &[u8]) -> Vec<u8> {
    STANDARD.encode(pair.sign(message).as_ref()).into_bytes()
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

const VERSION: &str = "99.0.0";
const BASE: &str = "/Zouhairmaj/caramel/releases/download/v99.0.0";

fn zip_name() -> String {
    format!("Caramel-{VERSION}{MAC_ZIP_SUFFIX}")
}

fn mac_download() -> Download {
    let zip = zip_name();
    Download {
        zip_name: zip.clone(),
        zip_url: format!("https://github.com{BASE}/{zip}"),
        zip_size: 0,
        sha256_url: format!("https://github.com{BASE}/{zip}.sha256"),
        signature_url: format!("https://github.com{BASE}/{zip}.sha256.sig"),
    }
}

/// Serve a release whose zip is `zip`, with a `.sha256` naming `named` signed by `pair`.
fn serve_release(github: &FakeGithub, pair: &Ed25519KeyPair, zip: &[u8], named: &str) {
    let name = zip_name();
    let sums = format!("{}  {named}\n", sha256_hex(zip));
    github.route(&format!("{BASE}/{name}"), Reply::Body(200, zip.to_vec()));
    github.route(
        &format!("{BASE}/{name}.sha256"),
        Reply::Body(200, sums.clone().into_bytes()),
    );
    github.route(
        &format!("{BASE}/{name}.sha256.sig"),
        Reply::Body(200, sign(pair, sums.as_bytes())),
    );
}

fn files_in(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir).map_or_else(
        |_| Vec::new(),
        |entries| {
            entries
                .filter_map(Result::ok)
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        },
    )
}

#[tokio::test]
async fn check_offers_the_newer_mac_release_from_github() {
    let github = FakeGithub::start().await;
    let zip = zip_name();
    let asset = |name: &str| {
        serde_json::json!({
            "name": name,
            "browser_download_url": format!("https://github.com{BASE}/{name}"),
            "size": 1234,
        })
    };
    let releases = serde_json::json!([
        {
            "tag_name": "v99.0.0",
            "prerelease": false,
            "draft": false,
            "html_url": "https://github.com/Zouhairmaj/caramel/releases/tag/v99.0.0",
            "assets": [asset(&zip), asset(&format!("{zip}.sha256")), asset(&format!("{zip}.sha256.sig"))],
        },
        // Older than the version that runs: never offered.
        { "tag_name": "v0.0.1", "html_url": "https://github.com/x", "assets": [] },
    ]);
    github.route(
        "/repos/Zouhairmaj/caramel/releases?per_page=30",
        Reply::Body(200, releases.to_string().into_bytes()),
    );

    let found = updates::check(&github.client(), Target::MacApp, false)
        .await
        .expect("check succeeds")
        .expect("an update is offered");

    assert_eq!(found.version, VERSION);
    assert_eq!(
        found.notes_url,
        "https://github.com/Zouhairmaj/caramel/releases/tag/v99.0.0"
    );
    let download = found.download.expect("the Mac zip can be installed");
    assert_eq!(download.zip_name, zip);
    assert_eq!(download.zip_size, 1234);
    // caramel.video answered 404 (no route), so GitHub was asked directly.
    assert_eq!(
        seen_without_daily(&github),
        [
            format!("caramel.video {}", proxy_path(Target::MacApp)),
            "api.github.com /repos/Zouhairmaj/caramel/releases?per_page=30".to_owned(),
        ]
    );

    // The next step takes exactly what the check found: the signed zip is downloaded.
    let (pair, public) = signing_key();
    serve_release(&github, &pair, b"the new app", &zip);
    let dir = TempDir::new().expect("temp dir");
    let path = updates::download(
        &github.client(),
        &download,
        &public,
        dir.path(),
        &CancellationToken::new(),
        |_| {},
    )
    .await
    .expect("download of the release the check found");
    assert_eq!(std::fs::read(path).expect("read zip"), b"the new app");
}

/// Path of the releases list on caramel.video for this test build, without `?daily=1`.
fn proxy_path(target: Target) -> String {
    let url = updates::proxy_url(target, env!("CARGO_PKG_VERSION"));
    url.trim_start_matches("https://caramel.video").to_owned()
}

/// Serve `reply` on caramel.video's path, with and without `?daily=1`: tests run in
/// parallel and share the "already counted today" state.
fn route_proxy(github: &FakeGithub, target: Target, reply: &Reply) {
    let path = proxy_path(target);
    github.route(&format!("{path}?daily=1"), reply.clone());
    github.route(&path, reply.clone());
}

/// Requests seen, with the `?daily=1` flag dropped (it depends on other tests).
fn seen_without_daily(github: &FakeGithub) -> Vec<String> {
    github
        .seen()
        .into_iter()
        .map(|line| line.replace("?daily=1", ""))
        .collect()
}

#[tokio::test]
async fn check_asks_caramel_video_first_and_stops_there_when_it_answers() {
    let github = FakeGithub::start().await;
    let releases = serde_json::json!([{
        "tag_name": "v99.0.0",
        "html_url": "https://github.com/Zouhairmaj/caramel/releases/tag/v99.0.0",
        "assets": [],
    }]);
    route_proxy(
        &github,
        Target::Notify,
        &Reply::Body(200, releases.to_string().into_bytes()),
    );

    let found = updates::check(&github.client(), Target::Notify, false)
        .await
        .expect("check succeeds")
        .expect("an update is offered");

    assert_eq!(found.version, VERSION);
    assert_eq!(
        seen_without_daily(&github),
        [format!("caramel.video {}", proxy_path(Target::Notify))]
    );
    // When this check took the daily flag and the site answered, the flag stays taken: the
    // next check no longer says `daily=1`. (Tests run in parallel: another one may hold the
    // flag, and a check only gives back a flag it took itself, so this cannot race.)
    if github.seen().iter().any(|line| line.ends_with("?daily=1")) {
        assert!(!updates::first_check_today());
    }
}

#[tokio::test]
async fn check_from_caramel_video_never_opens_a_page_outside_github() {
    let github = FakeGithub::start().await;
    let releases = serde_json::json!([{
        "tag_name": "v99.0.0",
        "html_url": "https://caramel.video/elsewhere",
        "assets": [],
    }]);
    route_proxy(
        &github,
        Target::Notify,
        &Reply::Body(200, releases.to_string().into_bytes()),
    );

    let found = updates::check(&github.client(), Target::Notify, false)
        .await
        .expect("check succeeds")
        .expect("an update is offered");

    // The site's page address is replaced by GitHub's releases page.
    assert_eq!(found.notes_url, updates::RELEASES_PAGE);
    assert_eq!(found.download, None);
}

#[tokio::test]
async fn check_reports_a_github_error_status() {
    let github = FakeGithub::start().await;
    github.route(
        "/repos/Zouhairmaj/caramel/releases?per_page=30",
        Reply::Body(503, b"busy".to_vec()),
    );

    let err = updates::check(&github.client(), Target::MacApp, true)
        .await
        .expect_err("a 503 is an error");

    assert!(matches!(err, UpdateError::Status(503)), "{err:?}");
    assert_eq!(err.to_string(), "GitHub answered 503");
}

#[tokio::test]
async fn check_finds_nothing_when_only_a_draft_is_newer() {
    let github = FakeGithub::start().await;
    let releases: Vec<serde_json::Value> = vec![serde_json::json!({
        "tag_name": "v99.0.0",
        "draft": true,
        "html_url": "https://github.com/x",
    })];
    github.route(
        "/repos/Zouhairmaj/caramel/releases?per_page=30",
        Reply::Body(200, serde_json::to_vec(&releases).expect("json")),
    );

    let found = updates::check(&github.client(), Target::Notify, true)
        .await
        .expect("check succeeds");

    assert_eq!(found, None);
    // The JSON shape the check reads is the one `Release` parses.
    let parsed: Vec<Release> =
        serde_json::from_value(serde_json::Value::Array(releases)).expect("release JSON parses");
    assert!(parsed[0].draft);
}

#[tokio::test]
async fn download_keeps_a_zip_whose_hash_is_signed_by_caramel() {
    let github = FakeGithub::start().await;
    let (pair, public) = signing_key();
    // Big enough to arrive in several chunks, so the bar moves more than once.
    let zip: Vec<u8> = (0..300_000_u32).map(|i| (i % 251) as u8).collect();
    serve_release(&github, &pair, &zip, &zip_name());
    let dir = TempDir::new().expect("temp dir");
    let mut steps = Vec::new();

    let path = updates::download(
        &github.client(),
        &mac_download(),
        &public,
        dir.path(),
        &CancellationToken::new(),
        |step| steps.push(step),
    )
    .await
    .expect("signed download is kept");

    assert_eq!(path, dir.path().join(zip_name()));
    assert_eq!(std::fs::read(&path).expect("read zip"), zip);
    assert_eq!(steps.first(), Some(&InstallStep::Preparing));
    assert_eq!(steps.last(), Some(&InstallStep::Verifying));
    let total = zip.len() as u64;
    assert!(steps.contains(&InstallStep::Downloading { done: 0, total }));
    assert!(steps.contains(&InstallStep::Downloading { done: total, total }));
    // The signed checksum is read before a single byte of the zip.
    let seen = github.seen();
    let name = zip_name();
    assert_eq!(
        seen,
        [
            format!("github.com {BASE}/{name}.sha256"),
            format!("github.com {BASE}/{name}.sha256.sig"),
            format!("github.com {BASE}/{name}"),
        ]
    );
}

#[tokio::test]
async fn download_refuses_a_checksum_signed_by_another_key() {
    let github = FakeGithub::start().await;
    let (pair, _) = signing_key();
    let (_, caramel_public) = signing_key();
    serve_release(&github, &pair, b"zip bytes", &zip_name());
    let dir = TempDir::new().expect("temp dir");

    let err = updates::download(
        &github.client(),
        &mac_download(),
        &caramel_public,
        dir.path(),
        &CancellationToken::new(),
        |_| {},
    )
    .await
    .expect_err("foreign signature is refused");

    assert!(matches!(err, UpdateError::Signature), "{err:?}");
    assert_eq!(
        err.to_string(),
        "Download not signed by Caramel, nothing was changed"
    );
    assert!(files_in(dir.path()).is_empty(), "nothing written");
    // The zip itself is never fetched.
    assert!(!github.seen().iter().any(|s| s.ends_with(MAC_ZIP_SUFFIX)));
}

#[tokio::test]
async fn download_refuses_a_signed_checksum_for_another_version() {
    // An old signed zip re-attached to a newer tag: the signed line names the old file.
    let github = FakeGithub::start().await;
    let (pair, public) = signing_key();
    serve_release(
        &github,
        &pair,
        b"old zip",
        &format!("Caramel-0.1.0{MAC_ZIP_SUFFIX}"),
    );
    let dir = TempDir::new().expect("temp dir");

    let err = updates::download(
        &github.client(),
        &mac_download(),
        &public,
        dir.path(),
        &CancellationToken::new(),
        |_| {},
    )
    .await
    .expect_err("checksum for another file is refused");

    assert!(matches!(err, UpdateError::Checksum), "{err:?}");
    assert!(files_in(dir.path()).is_empty(), "nothing written");
}

#[tokio::test]
async fn download_deletes_a_zip_that_does_not_match_the_signed_hash() {
    let github = FakeGithub::start().await;
    let (pair, public) = signing_key();
    serve_release(&github, &pair, b"the real zip", &zip_name());
    // Same signed checksum, other bytes on the wire.
    github.route(
        &format!("{BASE}/{}", zip_name()),
        Reply::Body(200, b"a damaged zip".to_vec()),
    );
    let dir = TempDir::new().expect("temp dir");

    let err = updates::download(
        &github.client(),
        &mac_download(),
        &public,
        dir.path(),
        &CancellationToken::new(),
        |_| {},
    )
    .await
    .expect_err("damaged zip is refused");

    assert!(matches!(err, UpdateError::Checksum), "{err:?}");
    assert_eq!(err.to_string(), "Download damaged, nothing was changed");
    assert!(files_in(dir.path()).is_empty(), "partial zip deleted");
}

#[tokio::test]
async fn download_reports_a_missing_zip_and_leaves_no_file() {
    let github = FakeGithub::start().await;
    let (pair, public) = signing_key();
    serve_release(&github, &pair, b"zip", &zip_name());
    github.route(
        &format!("{BASE}/{}", zip_name()),
        Reply::Body(404, b"gone".to_vec()),
    );
    let dir = TempDir::new().expect("temp dir");

    let err = updates::download(
        &github.client(),
        &mac_download(),
        &public,
        dir.path(),
        &CancellationToken::new(),
        |_| {},
    )
    .await
    .expect_err("404 is an error");

    assert!(matches!(err, UpdateError::Status(404)), "{err:?}");
    assert!(files_in(dir.path()).is_empty(), "empty zip deleted");
}

#[tokio::test]
async fn download_refuses_a_checksum_file_that_is_too_big() {
    let github = FakeGithub::start().await;
    let (_, public) = signing_key();
    github.route(
        &format!("{BASE}/{}.sha256", zip_name()),
        Reply::Body(200, vec![b'a'; 10_000]),
    );
    let dir = TempDir::new().expect("temp dir");

    let err = updates::download(
        &github.client(),
        &mac_download(),
        &public,
        dir.path(),
        &CancellationToken::new(),
        |_| {},
    )
    .await
    .expect_err("oversized checksum file is refused");

    assert!(matches!(err, UpdateError::Checksum), "{err:?}");
}

#[tokio::test]
async fn download_refuses_addresses_outside_github_without_a_request() {
    let github = FakeGithub::start().await;
    let (_, public) = signing_key();
    let dir = TempDir::new().expect("temp dir");
    let mut outside = mac_download();
    outside.zip_url = format!("https://example.com/{}", zip_name());
    let mut outside_sums = mac_download();
    outside_sums.sha256_url = "https://example.com/sums.sha256".to_owned();
    let mut bad_name = mac_download();
    bad_name.zip_name = "../Caramel.zip".to_owned();

    for dl in [outside, outside_sums, bad_name] {
        let err = updates::download(
            &github.client(),
            &dl,
            &public,
            dir.path(),
            &CancellationToken::new(),
            |_| {},
        )
        .await
        .expect_err("unsafe download is refused");
        assert!(matches!(err, UpdateError::Url), "{dl:?}: {err:?}");
    }
    assert!(github.seen().is_empty(), "no request sent");
    assert!(files_in(dir.path()).is_empty());
}

#[tokio::test]
async fn cancelling_a_download_deletes_the_partial_zip() {
    let github = FakeGithub::start().await;
    let (pair, public) = signing_key();
    serve_release(&github, &pair, b"zip", &zip_name());
    github.route(
        &format!("{BASE}/{}", zip_name()),
        Reply::Stall {
            len: 1_000_000,
            sent: vec![7; 50_000],
        },
    );
    let dir = TempDir::new().expect("temp dir");
    let cancel = CancellationToken::new();
    let client = github.client();
    let dl = mac_download();
    let dir_path = dir.path().to_path_buf();
    let token = cancel.clone();
    let (started_tx, started_rx) = tokio::sync::oneshot::channel();
    let mut started_tx = Some(started_tx);
    let task = tokio::spawn(async move {
        updates::download(&client, &dl, &public, &dir_path, &token, move |step| {
            if matches!(step, InstallStep::Downloading { done, .. } if done > 0)
                && let Some(tx) = started_tx.take()
            {
                let _ = tx.send(());
            }
        })
        .await
    });

    tokio::time::timeout(Duration::from_secs(10), started_rx)
        .await
        .expect("bytes arrive")
        .expect("download started");
    assert_eq!(files_in(dir.path()), [zip_name()], "partial zip on disk");
    cancel.cancel();
    let result = tokio::time::timeout(Duration::from_secs(10), task)
        .await
        .expect("cancel is quick")
        .expect("task joins");

    assert!(matches!(result, Err(UpdateError::Cancelled)), "{result:?}");
    assert!(files_in(dir.path()).is_empty(), "partial zip deleted");
}

#[test]
fn swap_puts_the_new_app_in_place_and_keeps_the_old_one_aside() {
    let root = TempDir::new().expect("temp dir");
    let bundle = root.path().join("Caramel.app");
    let stage_dir = root.path().join(".caramel-update");
    let new_app = stage_dir.join("Caramel.app");
    std::fs::create_dir_all(bundle.join("Contents")).expect("old app");
    std::fs::write(bundle.join("Contents/version"), "old").expect("old marker");
    std::fs::create_dir_all(new_app.join("Contents")).expect("new app");
    std::fs::write(new_app.join("Contents/version"), "new").expect("new marker");

    updates::swap(&bundle, &new_app, &stage_dir).expect("swap");

    assert_eq!(
        std::fs::read_to_string(bundle.join("Contents/version")).expect("read"),
        "new"
    );
    assert_eq!(
        std::fs::read_to_string(stage_dir.join("Caramel-old.app/Contents/version")).expect("read"),
        "old"
    );
}

#[test]
fn swap_restores_the_old_app_when_the_new_one_cannot_move() {
    let root = TempDir::new().expect("temp dir");
    let bundle = root.path().join("Caramel.app");
    let stage_dir = root.path().join(".caramel-update");
    std::fs::create_dir_all(bundle.join("Contents")).expect("old app");
    std::fs::create_dir_all(&stage_dir).expect("stage dir");
    let missing = stage_dir.join("Caramel.app");

    let err = updates::swap(&bundle, &missing, &stage_dir).expect_err("nothing to move");

    assert!(matches!(err, UpdateError::Install(_)), "{err:?}");
    assert!(bundle.join("Contents").is_dir(), "old app back in place");
    assert!(!stage_dir.join("Caramel-old.app").exists());
}

#[test]
fn swap_reports_a_bundle_it_cannot_move() {
    let root = TempDir::new().expect("temp dir");
    let stage_dir = root.path().join(".caramel-update");
    std::fs::create_dir_all(&stage_dir).expect("stage dir");

    let err = updates::swap(
        &root.path().join("Missing.app"),
        &stage_dir.join("Caramel.app"),
        &stage_dir,
    )
    .expect_err("no bundle");

    assert!(matches!(err, UpdateError::NotWritable(_)), "{err:?}");
}

#[test]
fn stage_removes_its_folder_when_unpacking_fails() {
    let root = TempDir::new().expect("temp dir");
    let bundle = root.path().join("Caramel.app");
    std::fs::create_dir_all(&bundle).expect("installed app");
    let zip = root.path().join("broken.zip");
    std::fs::write(&zip, b"not a zip").expect("write zip");
    // A stage folder left by an earlier attempt is replaced, not reused.
    std::fs::create_dir_all(root.path().join(".caramel-update/leftover")).expect("leftover");

    // macOS: `ditto` refuses the file; elsewhere `ditto` does not exist (the checks of the
    // unpacked app are tested on macOS below). Either way the install stops and the stage
    // folder is gone.
    let err = updates::stage(&zip, &bundle, VERSION).expect_err("broken zip");

    assert!(matches!(err, UpdateError::Install(_)), "{err:?}");
    assert!(!root.path().join(".caramel-update").exists());
    assert!(bundle.is_dir(), "installed app untouched");
}

/// A zip of `dir` (its name kept at the top), made the way the release workflow does.
#[cfg(target_os = "macos")]
fn zip_of(dir: &Path, zip: &Path) {
    let status = std::process::Command::new("/usr/bin/ditto")
        .args(["-c", "-k", "--keepParent"])
        .arg(dir)
        .arg(zip)
        .status()
        .expect("run ditto");
    assert!(status.success(), "ditto could not zip {}", dir.display());
}

/// A minimal `Caramel.app` with this bundle id and short version.
#[cfg(target_os = "macos")]
fn fake_app(root: &Path, bundle_id: &str, short_version: &str) -> std::path::PathBuf {
    let app = root.join("Caramel.app");
    std::fs::create_dir_all(app.join("Contents/MacOS")).expect("app folders");
    std::fs::write(app.join("Contents/MacOS/caramel"), b"#!/bin/sh\n").expect("binary");
    std::fs::write(
        app.join("Contents/Info.plist"),
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>{bundle_id}</string>
<key>CFBundleShortVersionString</key><string>{short_version}</string>
</dict></plist>
"#
        ),
    )
    .expect("Info.plist");
    app
}

/// Runs `stage` on `zip` next to an installed app and returns its error.
#[cfg(target_os = "macos")]
fn stage_error(zip: &Path, version: &str) -> String {
    let install = TempDir::new().expect("install dir");
    let bundle = install.path().join("Caramel.app");
    std::fs::create_dir_all(&bundle).expect("installed app");
    let err = updates::stage(zip, &bundle, version).expect_err("stage refuses");
    assert!(matches!(err, UpdateError::Install(_)), "{err:?}");
    assert!(
        !install.path().join(".caramel-update").exists(),
        "cleaned up"
    );
    assert!(bundle.is_dir(), "installed app untouched");
    err.to_string()
}

#[cfg(target_os = "macos")]
#[test]
fn stage_refuses_an_archive_without_caramel_app() {
    let src = TempDir::new().expect("source dir");
    let other = src.path().join("Other.app");
    std::fs::create_dir_all(other.join("Contents/MacOS")).expect("folders");
    std::fs::write(other.join("Contents/MacOS/other"), b"x").expect("file");
    let zip = src.path().join("update.zip");
    zip_of(&other, &zip);

    assert_eq!(
        stage_error(&zip, VERSION),
        "The download has no Caramel.app"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn stage_refuses_an_app_of_another_version() {
    let src = TempDir::new().expect("source dir");
    let app = fake_app(src.path(), updates::BUNDLE_ID, "1.0.0");
    let zip = src.path().join("update.zip");
    zip_of(&app, &zip);

    assert_eq!(
        stage_error(&zip, VERSION),
        format!("The download is version 1.0.0, not {VERSION}")
    );
}

#[cfg(target_os = "macos")]
#[test]
fn stage_refuses_an_app_that_is_not_caramel() {
    let src = TempDir::new().expect("source dir");
    let app = fake_app(src.path(), "com.example.other", VERSION);
    let zip = src.path().join("update.zip");
    zip_of(&app, &zip);

    assert_eq!(
        stage_error(&zip, VERSION),
        "Unexpected app com.example.other"
    );
}
