//! Title logos too dark for Caramel's dark hero: pick a lighter TMDB logo, else paint it white.

use std::io::Cursor;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::Router;
use axum::extract::{Path as AxumPath, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::get;
use caramel_metadata::{MetadataResolver, TmdbClient, TmdbConfig};
use image::{ImageFormat, Rgba, RgbaImage};
use serde_json::json;
use tempfile::TempDir;
use tokio::net::TcpListener;
use uuid::Uuid;

/// 200×60 transparent logo with a 120×30 block of `ink`.
fn logo_png(ink: [u8; 4]) -> Vec<u8> {
    let mut img = RgbaImage::from_pixel(200, 60, Rgba([0, 0, 0, 0]));
    for y in 15..45 {
        for x in 40..160 {
            img.put_pixel(x, y, Rgba(ink));
        }
    }
    let mut buf = Cursor::new(Vec::new());
    img.write_to(&mut buf, ImageFormat::Png)
        .expect("encode PNG");
    buf.into_inner()
}

fn movie(id: i64, logos: &[&str]) -> serde_json::Value {
    let logos: Vec<_> = logos
        .iter()
        .enumerate()
        .map(|(i, path)| {
            json!({ "file_path": path, "iso_639_1": "en", "vote_average": 9.0 - i as f64, "vote_count": 5 })
        })
        .collect();
    json!({
        "id": id,
        "title": "Caramel",
        "release_date": "2007-09-28",
        "images": { "logos": logos }
    })
}

async fn start_mock() -> (String, Arc<AtomicUsize>) {
    let hits = Arc::new(AtomicUsize::new(0));
    let app = Router::new()
        .route(
            "/3/movie/{id}",
            get(|AxumPath(id): AxumPath<i64>| async move {
                match id {
                    1 => axum::Json(movie(1, &["/black.png", "/white.png", "/gold.png"]))
                        .into_response(),
                    2 => axum::Json(movie(2, &["/black.png"])).into_response(),
                    3 => axum::Json(movie(3, &["/black.png", "/blacktoo.png"])).into_response(),
                    _ => StatusCode::NOT_FOUND.into_response(),
                }
            }),
        )
        .route(
            "/t/p/{size}/{file}",
            get(
                |State(hits): State<Arc<AtomicUsize>>,
                 AxumPath((_size, file)): AxumPath<(String, String)>| async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    let ink = match file.as_str() {
                        "white.png" => [250, 250, 250, 255],
                        "gold.png" => [230, 180, 40, 255],
                        _ => [5, 5, 5, 255],
                    };
                    (StatusCode::OK, logo_png(ink)).into_response()
                },
            ),
        )
        .with_state(Arc::clone(&hits));
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move { axum::serve(listener, app).await.expect("serve") });
    (format!("http://{addr}"), hits)
}

fn resolver(base: &str, cache: &std::path::Path) -> MetadataResolver {
    let client = TmdbClient::new(
        TmdbConfig::new("test-key")
            .with_base_url(format!("{base}/3"))
            .with_image_base_url(format!("{base}/t/p"))
            .with_min_request_interval(Duration::ZERO),
    )
    .expect("client");
    MetadataResolver::new(cache, Some(client))
}

/// Colour of the logo's centre pixel in the cached WebP.
fn centre_pixel(path: &std::path::Path) -> [u8; 4] {
    let img = image::open(path).expect("decode cached logo").to_rgba8();
    img.get_pixel(img.width() / 2, img.height() / 2).0
}

#[tokio::test]
async fn skips_a_black_logo_for_the_next_readable_one() {
    let (base, hits) = start_mock().await;
    let dir = TempDir::new().expect("tmp");
    let r = resolver(&base, dir.path());

    let logo = r
        .refresh_logo(Uuid::new_v4(), None, Some(1), true)
        .await
        .expect("logo cached");
    assert!(logo.to_string_lossy().ends_with("_logo_v2.webp"));
    let [red, green, blue, alpha] = centre_pixel(&logo);
    assert!(red > 240 && green > 240 && blue > 240 && alpha == 255);
    // Black then white: the gold one is never downloaded.
    assert_eq!(hits.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn whitens_the_only_logo_when_it_is_black() {
    let (base, _) = start_mock().await;
    let dir = TempDir::new().expect("tmp");
    let r = resolver(&base, dir.path());

    let logo = r
        .refresh_logo(Uuid::new_v4(), None, Some(2), true)
        .await
        .expect("logo cached");
    assert_eq!(centre_pixel(&logo), [255, 255, 255, 255]);
    let img = image::open(&logo).expect("decode").to_rgba8();
    assert_eq!(
        img.get_pixel(0, 0).0[3],
        0,
        "transparent corners stay transparent"
    );
}

#[tokio::test]
async fn all_black_candidates_keep_the_best_ranked_one_whitened() {
    let (base, hits) = start_mock().await;
    let dir = TempDir::new().expect("tmp");
    let r = resolver(&base, dir.path());

    let logo = r
        .refresh_logo(Uuid::new_v4(), None, Some(3), true)
        .await
        .expect("logo cached");
    assert_eq!(centre_pixel(&logo), [255, 255, 255, 255]);
    assert_eq!(hits.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn a_local_logo_wins_and_is_whitened_without_asking_tmdb() {
    let (base, hits) = start_mock().await;
    let dir = TempDir::new().expect("tmp");
    let local = dir.path().join("clearlogo.png");
    std::fs::write(&local, logo_png([10, 10, 10, 255])).expect("write local logo");
    let r = resolver(&base, &dir.path().join("cache"));

    let logo = r
        .refresh_logo(Uuid::new_v4(), Some(&local), Some(1), true)
        .await
        .expect("logo cached");
    assert_eq!(centre_pixel(&logo), [255, 255, 255, 255]);
    assert_eq!(hits.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn an_unreadable_local_logo_falls_back_to_tmdb() {
    let (base, hits) = start_mock().await;
    let dir = TempDir::new().expect("tmp");
    let local = dir.path().join("clearlogo.png");
    std::fs::write(&local, b"not an image").expect("write broken logo");
    let r = resolver(&base, &dir.path().join("cache"));

    let logo = r
        .refresh_logo(Uuid::new_v4(), Some(&local), Some(1), true)
        .await
        .expect("TMDB logo cached");
    assert_eq!(centre_pixel(&logo)[..3], [250, 250, 250]);
    assert_eq!(hits.load(Ordering::SeqCst), 2);
}
