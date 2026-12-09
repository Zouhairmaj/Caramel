//! The in-memory answers of the catalog (light card lists of the web app, shared lists of
//! the Jellyfin API) must never differ from what the database holds: same content as the
//! uncached answers, and every write shows at the very next request.

use std::io::Read as _;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use caramel_core::{
    CreditRole, LibraryKind, MediaItem, MediaKind, PersonCredit, UserRole, WatchProgress,
};
use caramel_db::Database;
use caramel_server::{AppState, build_router};
use chrono::Utc;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;

const PASSWORD: &str = "admin-password-1";
const CARDS: &str = "/api/v1/media?limit=2000&fields=card";

fn item(library: Uuid, parent: Option<Uuid>, kind: MediaKind, title: &str, n: i32) -> MediaItem {
    let now = Utc::now();
    MediaItem {
        id: Uuid::new_v4(),
        library_id: library,
        parent_id: parent,
        kind,
        title: title.to_owned(),
        sort_title: title.to_lowercase(),
        original_title: None,
        year: Some(2020),
        season_number: matches!(kind, MediaKind::Season | MediaKind::Episode).then_some(1),
        episode_number: (kind == MediaKind::Episode).then_some(n),
        overview: Some(format!("About {title}.")),
        tagline: None,
        runtime_seconds: Some(3_000),
        rating: Some(7.5),
        rating_votes: None,
        tmdb_id: None,
        imdb_id: None,
        poster_path: None,
        backdrop_path: None,
        logo_path: None,
        release_date: None,
        added_at: now,
        updated_at: now,
    }
}

struct Fixture {
    app: Router,
    db: Database,
    films: Uuid,
    movie: Uuid,
    series: Uuid,
    episodes: [Uuid; 2],
    admin: String,
    member: String,
    member_id: Uuid,
}

async fn fixture() -> Fixture {
    let db = Database::connect_in_memory().await.expect("in-memory DB");
    db.create_user("zouhair", "Zouhair", PASSWORD, UserRole::Admin)
        .await
        .expect("admin");
    let member = db
        .create_user("maman", "Maman", PASSWORD, UserRole::Member)
        .await
        .expect("member");
    let films = db
        .create_library("Films", LibraryKind::Movies, "/nonexistent/films")
        .await
        .expect("library")
        .id;
    let shows = db
        .create_library("Séries", LibraryKind::Shows, "/nonexistent/series")
        .await
        .expect("library")
        .id;
    let movie = item(films, None, MediaKind::Movie, "Dune", 0);
    let other = item(films, None, MediaKind::Movie, "Arrival", 0);
    let series = item(shows, None, MediaKind::Series, "Severance", 0);
    let season = item(shows, Some(series.id), MediaKind::Season, "Season 1", 0);
    let ep1 = item(shows, Some(season.id), MediaKind::Episode, "Good News", 1);
    let ep2 = item(shows, Some(season.id), MediaKind::Episode, "Half Loop", 2);
    for it in [&movie, &other, &series, &season, &ep1, &ep2] {
        db.upsert_media_item(it).await.expect("item");
    }
    for (id, genres) in [
        (movie.id, vec!["Science Fiction", "Adventure"]),
        (other.id, vec!["Science Fiction", "Drama"]),
        (series.id, vec!["Drama"]),
    ] {
        let genres: Vec<String> = genres.into_iter().map(str::to_owned).collect();
        db.replace_media_genres(id, &genres).await.expect("genres");
    }
    let credit = |name: &str, role, order| PersonCredit {
        id: Uuid::new_v4(),
        media_item_id: movie.id,
        person_name: name.to_owned(),
        role,
        character_name: (role == CreditRole::Actor).then(|| "Paul".to_owned()),
        profile_path: None,
        display_order: order,
    };
    db.replace_media_credits(
        movie.id,
        &[
            credit("Denis Villeneuve", CreditRole::Director, 0),
            credit("Timothée Chalamet", CreditRole::Actor, 1),
        ],
    )
    .await
    .expect("credits");
    let app = build_router(AppState::for_tests(db.clone()));
    let admin = token(&app, "zouhair").await;
    let member_token = token(&app, "maman").await;
    Fixture {
        app,
        db,
        films,
        movie: movie.id,
        series: series.id,
        episodes: [ep1.id, ep2.id],
        admin,
        member: member_token,
        member_id: member.id,
    }
}

async fn token(app: &Router, username: &str) -> String {
    token_with(app, username, PASSWORD).await
}

async fn token_with(app: &Router, username: &str, password: &str) -> String {
    let request = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({ "username": username, "password": password }).to_string(),
        ))
        .unwrap();
    let res = app.clone().oneshot(request).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    body["token"].as_str().unwrap().to_owned()
}

/// One request; the body is unpacked when the server answered with gzip.
async fn call(
    app: &Router,
    method: Method,
    uri: &str,
    token: &str,
    extra: &[(header::HeaderName, &str)],
    body: Option<Value>,
) -> (StatusCode, HeaderMap, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"));
    for (name, value) in extra {
        builder = builder.header(name, *value);
    }
    let request = match body {
        Some(body) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    };
    let res = app.clone().oneshot(request).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let gzipped = headers
        .get(header::CONTENT_ENCODING)
        .is_some_and(|v| v == "gzip");
    let plain = if gzipped {
        let mut out = Vec::new();
        flate2::read::GzDecoder::new(&bytes[..])
            .read_to_end(&mut out)
            .expect("valid gzip");
        out
    } else {
        bytes.to_vec()
    };
    let json = serde_json::from_slice(&plain).unwrap_or(Value::Null);
    (status, headers, json)
}

async fn get(app: &Router, uri: &str, token: &str) -> Value {
    let (status, _, body) = call(app, Method::GET, uri, token, &[], None).await;
    assert_eq!(status, StatusCode::OK, "GET {uri}: {body}");
    body
}

fn etag(headers: &HeaderMap) -> String {
    headers
        .get(header::ETAG)
        .expect("the card list carries an ETag")
        .to_str()
        .unwrap()
        .to_owned()
}

/// A full summary with the parts a card leaves out emptied the same way.
fn as_card(mut full: Value) -> Value {
    // Who made the title stays (the search suggestions name them), the actors go.
    let makers: Vec<Value> = full["cast"]
        .as_array()
        .expect("a cast")
        .iter()
        .filter(|person| person["isDirectorOrCreator"] == json!(true))
        .cloned()
        .collect();
    full["cast"] = Value::Array(makers);
    full["audioTracks"] = json!([]);
    full["subtitleTracks"] = json!([]);
    full["synopsis"] = json!("");
    full["overview"] = Value::Null;
    full
}

#[tokio::test]
async fn a_card_names_who_made_the_title_but_not_its_actors() {
    let fx = fixture().await;
    let cards = get(&fx.app, CARDS, &fx.member).await;
    let dune = cards
        .as_array()
        .expect("a list")
        .iter()
        .find(|card| card["id"] == json!(fx.movie.to_string()))
        .expect("the movie");
    let names: Vec<&str> = dune["cast"]
        .as_array()
        .expect("a cast")
        .iter()
        .filter_map(|person| person["name"].as_str())
        .collect();
    assert_eq!(names, ["Denis Villeneuve"]);
}

/// The card list must be the full list minus what a card leaves out, for this account.
async fn assert_cards_match_full(fx: &Fixture, token: &str) -> Value {
    for kind in ["", "&kind=movie", "&kind=series"] {
        let full = get(&fx.app, &format!("/api/v1/media?limit=2000{kind}"), token).await;
        let cards = get(&fx.app, &format!("{CARDS}{kind}"), token).await;
        let expected: Vec<Value> = full
            .as_array()
            .expect("a list")
            .iter()
            .cloned()
            .map(as_card)
            .collect();
        assert_eq!(cards, Value::Array(expected), "card list{kind}");
    }
    get(&fx.app, CARDS, token).await
}

fn by_id(list: &Value, id: Uuid) -> &Value {
    list.as_array()
        .unwrap()
        .iter()
        .find(|v| v["id"] == json!(id.to_string()))
        .unwrap_or_else(|| panic!("{id} is not in the list"))
}

#[tokio::test]
async fn card_list_is_the_full_list_without_the_heavy_parts() {
    let fx = fixture().await;
    let cards = assert_cards_match_full(&fx, &fx.admin).await;
    assert_eq!(
        cards.as_array().map(Vec::len),
        Some(3),
        "2 movies, 1 series"
    );
    let dune = by_id(&cards, fx.movie);
    assert_eq!(dune["title"], "Dune");
    assert_eq!(dune["genres"], json!(["Science Fiction", "Adventure"]));
    assert_eq!(by_id(&cards, fx.series)["episodeCount"], 2);
}

#[tokio::test]
async fn card_list_shows_each_account_its_own_watch_state_at_once() {
    let fx = fixture().await;
    // Both accounts load the list first, so the answers below would be stale ones if a
    // write did not reach them.
    assert_cards_match_full(&fx, &fx.admin).await;
    assert_cards_match_full(&fx, &fx.member).await;

    let (status, _, _) = call(
        &fx.app,
        Method::PUT,
        &format!("/api/v1/media/{}/progress", fx.movie),
        &fx.member,
        &[],
        Some(json!({ "progressSeconds": 1200, "durationSeconds": 3000 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let mine = assert_cards_match_full(&fx, &fx.member).await;
    assert_eq!(by_id(&mine, fx.movie)["progressSeconds"], 1200);
    let theirs = assert_cards_match_full(&fx, &fx.admin).await;
    assert!(by_id(&theirs, fx.movie).get("progressSeconds").is_none());

    // A series is watched once every episode is.
    assert_eq!(by_id(&mine, fx.series)["watched"], false);
    for (episode, all_watched) in [(fx.episodes[0], false), (fx.episodes[1], true)] {
        fx.db
            .upsert_watch_progress(&WatchProgress {
                user_id: fx.member_id,
                media_item_id: episode,
                position_seconds: 3000,
                duration_seconds: 3000,
                completed: true,
                last_watched_at: Utc::now(),
            })
            .await
            .expect("progress");
        let mine = assert_cards_match_full(&fx, &fx.member).await;
        assert_eq!(by_id(&mine, fx.series)["watched"], all_watched);
    }
    let theirs = assert_cards_match_full(&fx, &fx.admin).await;
    assert_eq!(by_id(&theirs, fx.series)["watched"], false);
}

#[tokio::test]
async fn card_list_follows_the_catalog_at_once() {
    let fx = fixture().await;
    assert_cards_match_full(&fx, &fx.admin).await;

    // A scan adds a film, renames another and tags it.
    let added = item(fx.films, None, MediaKind::Movie, "Blade Runner", 0);
    fx.db.upsert_media_item(&added).await.expect("new film");
    let cards = assert_cards_match_full(&fx, &fx.admin).await;
    assert_eq!(by_id(&cards, added.id)["title"], "Blade Runner");

    let mut renamed = fx.db.get_media_item(fx.movie).await.unwrap().unwrap();
    renamed.title = "Dune: Part One".to_owned();
    fx.db.upsert_media_item(&renamed).await.expect("rename");
    fx.db
        .replace_media_genres(fx.movie, &["Epic".to_owned()])
        .await
        .expect("genres");
    let cards = assert_cards_match_full(&fx, &fx.admin).await;
    assert_eq!(by_id(&cards, fx.movie)["title"], "Dune: Part One");
    assert_eq!(by_id(&cards, fx.movie)["genres"], json!(["Epic"]));

    // A library that goes away takes its titles out of the list.
    assert!(
        fx.db
            .delete_library(fx.films)
            .await
            .expect("delete library")
    );
    let cards = assert_cards_match_full(&fx, &fx.admin).await;
    assert_eq!(
        cards.as_array().map(Vec::len),
        Some(1),
        "only the series is left"
    );
}

#[tokio::test]
async fn card_list_answers_not_modified_until_something_changes() {
    let fx = fixture().await;
    let (status, headers, first) = call(&fx.app, Method::GET, CARDS, &fx.admin, &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        headers.get(header::CONTENT_ENCODING).is_none(),
        "gzip was not asked"
    );
    let tag = etag(&headers);
    assert_eq!(
        headers.get(header::CACHE_CONTROL).unwrap(),
        "private, no-cache"
    );

    // Same list, compressed, for a browser.
    let gzip = [(header::ACCEPT_ENCODING, "gzip, deflate, br")];
    let (status, headers, zipped) = call(&fx.app, Method::GET, CARDS, &fx.admin, &gzip, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers.get(header::CONTENT_ENCODING).unwrap(), "gzip");
    assert_eq!(zipped, first);
    assert_eq!(etag(&headers), tag);

    // The browser already has it: nothing is sent again.
    let known = [(header::IF_NONE_MATCH, tag.as_str())];
    let (status, headers, body) = call(&fx.app, Method::GET, CARDS, &fx.admin, &known, None).await;
    assert_eq!(status, StatusCode::NOT_MODIFIED);
    assert_eq!(body, Value::Null);
    assert_eq!(etag(&headers), tag);

    // Another account never matches it, even with nothing watched on either side.
    let (status, headers, _) = call(&fx.app, Method::GET, CARDS, &fx.member, &known, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_ne!(etag(&headers), tag);

    // Watching something, then a catalog change: each one ends the 304s.
    fx.db
        .upsert_watch_progress(&WatchProgress {
            user_id: fx.member_id,
            media_item_id: fx.movie,
            position_seconds: 60,
            duration_seconds: 3000,
            completed: false,
            last_watched_at: Utc::now(),
        })
        .await
        .expect("progress");
    let (status, headers, _) = call(&fx.app, Method::GET, CARDS, &fx.admin, &known, None).await;
    assert_eq!(status, StatusCode::OK);
    let after_watch = etag(&headers);
    assert_ne!(after_watch, tag);

    let added = item(fx.films, None, MediaKind::Movie, "Tenet", 0);
    fx.db.upsert_media_item(&added).await.expect("new film");
    let known = [(header::IF_NONE_MATCH, after_watch.as_str())];
    let (status, _, body) = call(&fx.app, Method::GET, CARDS, &fx.admin, &known, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body.as_array().map(Vec::len), Some(4));
}

#[tokio::test]
async fn related_titles_share_the_most_genres() {
    let fx = fixture().await;
    let uri = format!("/api/v1/media/{}/related", fx.movie);
    let related = get(&fx.app, &uri, &fx.admin).await;
    let titles: Vec<&str> = related
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["title"].as_str().unwrap())
        .collect();
    // Arrival shares "Science Fiction" with Dune; Severance shares nothing and comes after.
    assert_eq!(titles, ["Arrival", "Severance"]);
    assert_eq!(related[0]["cast"], json!([]), "cards, not full summaries");

    let one = get(&fx.app, &format!("{uri}?limit=1"), &fx.admin).await;
    assert_eq!(one.as_array().map(Vec::len), Some(1));

    let unknown = format!("/api/v1/media/{}/related", Uuid::new_v4());
    let (status, _, _) = call(&fx.app, Method::GET, &unknown, &fx.admin, &[], None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

async fn jellyfin_token(app: &Router, username: &str) -> String {
    let request = Request::builder()
        .method(Method::POST)
        .uri("/Users/AuthenticateByName")
        .header(header::CONTENT_TYPE, "application/json")
        .header(
            "X-Emby-Authorization",
            r#"MediaBrowser Client="Infuse", Device="Apple TV", DeviceId="tv1", Version="8.0""#,
        )
        .body(Body::from(
            json!({ "Username": username, "Pw": PASSWORD }).to_string(),
        ))
        .unwrap();
    let res = app.clone().oneshot(request).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    body["AccessToken"].as_str().unwrap().to_owned()
}

async fn jellyfin(app: &Router, uri: &str, token: &str) -> Value {
    let request = Request::builder()
        .uri(uri)
        .header("X-Emby-Token", token)
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(request).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK, "GET {uri}");
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap()
}

fn names(result: &Value) -> Vec<String> {
    let items = result.get("Items").unwrap_or(result);
    items
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["Name"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn jellyfin_lists_follow_the_catalog_and_each_account_at_once() {
    let fx = fixture().await;
    let tv = jellyfin_token(&fx.app, "maman").await;
    let other_tv = jellyfin_token(&fx.app, "zouhair").await;
    let series = fx.series.simple();
    let movies = "/Items?Recursive=true&IncludeItemTypes=Movie&SortBy=SortName";
    let in_films = format!("/Items?ParentId={}&SortBy=SortName", fx.films.simple());
    let episodes = format!("/Shows/{series}/Episodes");

    // First answers: they fill the shared lists.
    assert_eq!(
        names(&jellyfin(&fx.app, movies, &tv).await),
        ["Arrival", "Dune"]
    );
    assert_eq!(
        names(&jellyfin(&fx.app, &in_films, &tv).await),
        ["Arrival", "Dune"]
    );
    assert_eq!(
        names(&jellyfin(&fx.app, &episodes, &tv).await),
        ["Good News", "Half Loop"]
    );
    let sci_fi = "/Items?Recursive=true&IncludeItemTypes=Movie&Genres=Drama";
    assert_eq!(names(&jellyfin(&fx.app, sci_fi, &tv).await), ["Arrival"]);
    let latest = jellyfin(&fx.app, "/Items/Latest?Limit=10", &tv).await;
    assert_eq!(latest.as_array().map(Vec::len), Some(3));

    // A scan adds a film and an episode, and moves a genre: all visible at once.
    let added = item(fx.films, None, MediaKind::Movie, "Blade Runner", 0);
    fx.db.upsert_media_item(&added).await.expect("new film");
    let season = fx
        .db
        .get_media_item(fx.episodes[0])
        .await
        .unwrap()
        .unwrap()
        .parent_id
        .unwrap();
    let shows = fx
        .db
        .get_media_item(fx.series)
        .await
        .unwrap()
        .unwrap()
        .library_id;
    let ep3 = item(shows, Some(season), MediaKind::Episode, "In Perpetuity", 3);
    fx.db.upsert_media_item(&ep3).await.expect("new episode");
    fx.db
        .replace_media_genres(fx.movie, &["Drama".to_owned()])
        .await
        .expect("genres");
    assert_eq!(
        names(&jellyfin(&fx.app, movies, &tv).await),
        ["Arrival", "Blade Runner", "Dune"]
    );
    assert_eq!(
        names(&jellyfin(&fx.app, &in_films, &tv).await),
        ["Arrival", "Blade Runner", "Dune"]
    );
    assert_eq!(
        names(&jellyfin(&fx.app, &episodes, &tv).await),
        ["Good News", "Half Loop", "In Perpetuity"]
    );
    assert_eq!(
        names(&jellyfin(&fx.app, sci_fi, &tv).await),
        ["Arrival", "Dune"]
    );
    let latest = jellyfin(&fx.app, "/Items/Latest?Limit=10", &tv).await;
    assert_eq!(latest.as_array().map(Vec::len), Some(4));

    // Watch state stays per account on top of the shared lists.
    fx.db
        .upsert_watch_progress(&WatchProgress {
            user_id: fx.member_id,
            media_item_id: fx.episodes[0],
            position_seconds: 3000,
            duration_seconds: 3000,
            completed: true,
            last_watched_at: Utc::now(),
        })
        .await
        .expect("progress");
    let mine = jellyfin(&fx.app, &episodes, &tv).await;
    assert_eq!(mine["Items"][0]["UserData"]["Played"], true);
    let theirs = jellyfin(&fx.app, &episodes, &other_tv).await;
    assert_eq!(theirs["Items"][0]["UserData"]["Played"], false);
    let show = jellyfin(&fx.app, &format!("/Items/{series}"), &tv).await;
    assert_eq!(show["UserData"]["UnplayedItemCount"], 2);
}

#[tokio::test]
async fn a_remembered_session_ends_with_the_account() {
    let fx = fixture().await;
    // Used once: the server now remembers who this token is.
    get(&fx.app, "/api/v1/auth/me", &fx.member).await;

    let (status, _, _) = call(
        &fx.app,
        Method::PUT,
        &format!("/api/v1/users/{}/password", fx.member_id),
        &fx.admin,
        &[],
        Some(json!({ "password": "a-brand-new-password" })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _, _) = call(
        &fx.app,
        Method::GET,
        "/api/v1/auth/me",
        &fx.member,
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "the old password's session"
    );

    // Signed in again with the new password and remembered again: deleting the account
    // ends that session at once too.
    let again = token_with(&fx.app, "maman", "a-brand-new-password").await;
    get(&fx.app, "/api/v1/auth/me", &again).await;
    let (status, _, _) = call(
        &fx.app,
        Method::DELETE,
        &format!("/api/v1/users/{}", fx.member_id),
        &fx.admin,
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _, _) = call(&fx.app, Method::GET, "/api/v1/auth/me", &again, &[], None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "the deleted account");
}
