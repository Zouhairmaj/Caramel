//! Garde-fou « zéro N+1 » : compte les requêtes SQL que lance chaque route principale
//! (web et API Jellyfin) et échoue
//!
//! - si ce nombre grandit avec la taille de la bibliothèque (une requête par titre,
//!   par fichier ou par épisode : le N+1 classique) ;
//! - ou s'il dépasse le budget écrit à côté de la route.
//!
//! Comptage : `sqlx` publie chaque requête exécutée comme un événement `tracing` de cible
//! `sqlx::query` (niveau DEBUG par défaut). Ces événements partent du fil de travail de la
//! connexion SQLite, pas de la tâche de la requête HTTP : un abonné global les compte,
//! seulement pendant qu'une requête mesurée est en cours. La base en mémoire n'a qu'une
//! connexion et le test est seul dans ce binaire, donc rien d'autre ne s'y glisse.
//!
//! Chaque mesure part d'un serveur neuf : les caches mémoire du catalogue sont vides, on
//! mesure donc le pire cas (premier affichage après un changement).

use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use caramel_core::{
    CreditRole, HdrFormat, LibraryKind, MediaFile, MediaItem, MediaKind, MediaTrack, PersonCredit,
    TrackKind, User, UserRole, WatchProgress,
};
use caramel_db::Database;
use caramel_server::auth::issue_session_token;
use caramel_server::{AppState, build_router};
use chrono::Utc;
use http_body_util::BodyExt;
use tower::ServiceExt;
use tracing::field::{Field, Visit};
use tracing_subscriber::filter::Targets;
use tracing_subscriber::layer::{Context, Layer, SubscriberExt};
use uuid::Uuid;

const PASSWORD: &str = "admin-password-1";

/// Petite et grande bibliothèque : `n` films (chacun dans sa collection) et `n` séries de
/// `n` saisons à `n` épisodes. Tout ce qui se compte par titre, saison, épisode, fichier ou
/// collection grandit donc entre les deux ; les pistes, genres et noms du générique par
/// titre restent fixes.
const SMALL: usize = 2;
const LARGE: usize = 7;

// ---------------------------------------------------------------------------------------
// Compteur de requêtes SQL
// ---------------------------------------------------------------------------------------

static ARMED: AtomicBool = AtomicBool::new(false);
static SEEN: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Garde le résumé de chaque requête `sqlx` vue pendant une mesure.
struct SqlRecorder;

#[derive(Default)]
struct SqlText {
    summary: String,
    statement: String,
}

impl Visit for SqlText {
    fn record_str(&mut self, field: &Field, value: &str) {
        match field.name() {
            "summary" => value.clone_into(&mut self.summary),
            "db.statement" => value.clone_into(&mut self.statement),
            _ => {}
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if matches!(field.name(), "summary" | "db.statement") {
            self.record_str(field, &format!("{value:?}"));
        }
    }
}

impl<S: tracing::Subscriber> Layer<S> for SqlRecorder {
    fn on_event(&self, event: &tracing::Event<'_>, _ctx: Context<'_, S>) {
        if event.metadata().target() != "sqlx::query" || !ARMED.load(Ordering::SeqCst) {
            return;
        }
        let mut text = SqlText::default();
        event.record(&mut text);
        let full = if text.statement.trim().is_empty() {
            text.summary
        } else {
            text.statement
        };
        let one_line = full.split_whitespace().collect::<Vec<_>>().join(" ");
        SEEN.lock().unwrap().push(one_line);
    }
}

fn install_recorder() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        // Seule la cible `sqlx::query` est allumée : le reste du code ne paie rien.
        let only_sql = Targets::new().with_target("sqlx::query", tracing::Level::TRACE);
        let subscriber = tracing_subscriber::registry().with(SqlRecorder.with_filter(only_sql));
        tracing::subscriber::set_global_default(subscriber).expect("un seul abonné global");
    });
}

// ---------------------------------------------------------------------------------------
// Bibliothèque de test
// ---------------------------------------------------------------------------------------

fn top_level_kind(kind: MediaKind) -> bool {
    matches!(kind, MediaKind::Movie | MediaKind::Series)
}

fn item(library: Uuid, parent: Option<Uuid>, kind: MediaKind, title: &str, n: i32) -> MediaItem {
    // Saisons et épisodes ajoutés la veille : « ajoutés récemment » de /api/v1/home garde
    // les 24 derniers ajouts de tout genre avant d'écarter les épisodes, et serait vide.
    let now = if top_level_kind(kind) {
        Utc::now()
    } else {
        Utc::now() - chrono::Duration::days(1)
    };
    // Affiche et fond pour les films et séries : le hero et « découvrir » les exigent.
    let top_level = top_level_kind(kind);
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
        rating_votes: Some(1_000),
        tmdb_id: None,
        imdb_id: None,
        poster_path: top_level.then(|| format!("{title}_poster.webp")),
        backdrop_path: top_level.then(|| format!("{title}_backdrop.webp")),
        logo_path: None,
        release_date: None,
        added_at: now,
        updated_at: now,
    }
}

fn track(file_id: Uuid, index: i32, kind: TrackKind, codec: &str) -> MediaTrack {
    MediaTrack {
        id: Uuid::new_v4(),
        media_file_id: file_id,
        stream_index: index,
        kind,
        codec: codec.to_owned(),
        language: Some("fre".to_owned()),
        title: None,
        is_default: true,
        is_forced: false,
        width: (kind == TrackKind::Video).then_some(3840),
        height: (kind == TrackKind::Video).then_some(2160),
        hdr_format: (kind == TrackKind::Video).then_some(HdrFormat::Hdr10),
        dv_profile: None,
        channels: (kind == TrackKind::Audio).then_some(6),
        bitrate_bps: None,
        atmos: false,
        external_path: None,
    }
}

/// Un fichier et ses 3 pistes. Le chemin n'existe pas : aucune route mesurée ne lit le disque.
async fn add_file(db: &Database, item: &MediaItem) {
    let file = MediaFile {
        id: Uuid::new_v4(),
        media_item_id: item.id,
        path: format!("/nonexistent/{}.mkv", item.id),
        size_bytes: 4096,
        container: "mkv".to_owned(),
        duration_seconds: Some(3_000.0),
        bitrate_bps: Some(20_000_000),
        modified_at: Utc::now(),
        created_at: Utc::now(),
    };
    db.upsert_media_file(&file).await.expect("fichier");
    db.replace_media_tracks(
        file.id,
        &[
            track(file.id, 0, TrackKind::Video, "hevc"),
            track(file.id, 1, TrackKind::Audio, "eac3"),
            track(file.id, 2, TrackKind::Subtitle, "srt"),
        ],
    )
    .await
    .expect("pistes");
}

async fn add_details(db: &Database, item: &MediaItem) {
    let genres = vec!["Drama".to_owned(), "Science Fiction".to_owned()];
    db.replace_media_genres(item.id, &genres)
        .await
        .expect("genres");
    let credit = |name: &str, role, order| PersonCredit {
        id: Uuid::new_v4(),
        media_item_id: item.id,
        person_name: format!("{name} {}", item.title),
        role,
        character_name: (role == CreditRole::Actor).then(|| "Rôle".to_owned()),
        profile_path: None,
        display_order: order,
    };
    db.replace_media_credits(
        item.id,
        &[
            credit("Réalisateur", CreditRole::Director, 0),
            credit("Acteur", CreditRole::Actor, 1),
            credit("Actrice", CreditRole::Actor, 2),
        ],
    )
    .await
    .expect("générique");
}

async fn progress(db: &Database, user: Uuid, item: Uuid, completed: bool) {
    db.upsert_watch_progress(&WatchProgress {
        user_id: user,
        media_item_id: item,
        position_seconds: if completed { 3_000 } else { 900 },
        duration_seconds: 3_000,
        completed,
        last_watched_at: Utc::now(),
    })
    .await
    .expect("progression");
}

/// La bibliothèque d'une taille donnée, construite une fois : chaque mesure lui met
/// devant un serveur neuf (caches vides).
struct Library {
    db: Database,
    admin: User,
    movie: Uuid,
    series: Uuid,
    season: Uuid,
}

/// Ce qu'une route a besoin de connaître pour former son adresse.
struct Fixture {
    jf_user: String,
    movie: Uuid,
    series: Uuid,
    season: Uuid,
}

/// `n` films (fichier, pistes, genres, générique, une collection chacun, à moitié vus) et
/// `n` séries de `n` saisons à `n` épisodes (épisodes avec fichiers ; en saison 1, le
/// premier vu, le second entamé).
async fn library(n: usize) -> Library {
    let db = Database::connect_in_memory()
        .await
        .expect("base en mémoire");
    let admin = db
        .create_user("zouhair", "Zouhair", PASSWORD, UserRole::Admin)
        .await
        .expect("admin");
    let films = db
        .create_library("Films", LibraryKind::Movies, "/nonexistent/films")
        .await
        .expect("bibliothèque films")
        .id;
    let shows = db
        .create_library("Séries", LibraryKind::Shows, "/nonexistent/series")
        .await
        .expect("bibliothèque séries")
        .id;
    let mut first_movie = None;
    for i in 0..n {
        let movie = item(films, None, MediaKind::Movie, &format!("Film {i}"), 0);
        db.upsert_media_item(&movie).await.expect("film");
        add_file(&db, &movie).await;
        add_details(&db, &movie).await;
        let collection = db
            .upsert_collection(&format!("Saga {i}"), None, None)
            .await
            .expect("collection");
        db.add_item_to_collection(collection.id, movie.id, 0)
            .await
            .expect("dans la collection");
        progress(&db, admin.id, movie.id, i % 2 == 0).await;
        first_movie.get_or_insert(movie.id);
    }

    let mut first_series = None;
    let mut first_season = None;
    for i in 0..n {
        let series = item(shows, None, MediaKind::Series, &format!("Série {i}"), 0);
        db.upsert_media_item(&series).await.expect("série");
        add_details(&db, &series).await;
        first_series.get_or_insert(series.id);
        for s in 1..=i32::try_from(n).unwrap() {
            let mut season = item(shows, Some(series.id), MediaKind::Season, "Saison", 0);
            season.season_number = Some(s);
            db.upsert_media_item(&season).await.expect("saison");
            first_season.get_or_insert(season.id);
            for e in 1..=n {
                let e = i32::try_from(e).unwrap();
                let mut episode = item(
                    shows,
                    Some(season.id),
                    MediaKind::Episode,
                    &format!("É{e}"),
                    e,
                );
                episode.season_number = Some(s);
                db.upsert_media_item(&episode).await.expect("épisode");
                add_file(&db, &episode).await;
                if s == 1 && e <= 2 {
                    progress(&db, admin.id, episode.id, e == 1).await;
                }
            }
        }
    }

    Library {
        db,
        admin,
        movie: first_movie.expect("au moins un film"),
        series: first_series.expect("au moins une série"),
        season: first_season.expect("au moins une saison"),
    }
}

// ---------------------------------------------------------------------------------------
// Routes mesurées
// ---------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum Api {
    Web,
    Jellyfin,
}

struct Route {
    name: &'static str,
    api: Api,
    /// Nombre maximal de requêtes SQL au premier appel (caches vides) : le nombre mesuré
    /// le 10/12/2026, plus 2 de marge. Une route qui en demande plus doit le justifier ici.
    budget: usize,
    uri: fn(&Fixture) -> String,
}

fn jf(id: Uuid) -> String {
    id.simple().to_string()
}

#[rustfmt::skip]
fn routes() -> Vec<Route> {
    vec![
        Route { name: "web accueil", api: Api::Web, budget: 22,
            uri: |_| "/api/v1/home".into() },
        Route { name: "web accueil, hero", api: Api::Web, budget: 21,
            uri: |_| "/api/v1/home/featured".into() },
        Route { name: "web accueil, découvrir", api: Api::Web, budget: 15,
            uri: |_| "/api/v1/home/discover".into() },
        Route { name: "web liste (cartes)", api: Api::Web, budget: 14,
            uri: |_| "/api/v1/media?limit=2000&fields=card".into() },
        Route { name: "web liste (complète)", api: Api::Web, budget: 13,
            uri: |_| "/api/v1/media?limit=2000".into() },
        Route { name: "web fiche film", api: Api::Web, budget: 9,
            uri: |f| format!("/api/v1/media/{}", f.movie) },
        Route { name: "web fiche série", api: Api::Web, budget: 13,
            uri: |f| format!("/api/v1/media/{}", f.series) },
        Route { name: "web titres liés", api: Api::Web, budget: 14,
            uri: |f| format!("/api/v1/media/{}/related", f.movie) },
        Route { name: "web recherche", api: Api::Web, budget: 13,
            uri: |_| "/api/v1/search?q=a".into() },
        Route { name: "web collections", api: Api::Web, budget: 3,
            uri: |_| "/api/v1/collections".into() },
        Route { name: "jellyfin vues", api: Api::Jellyfin, budget: 4,
            uri: |f| format!("/Users/{}/Views", f.jf_user) },
        Route { name: "jellyfin films", api: Api::Jellyfin, budget: 8,
            uri: |f| format!("/Users/{}/Items?IncludeItemTypes=Movie&Recursive=true&Fields=Overview,Genres,People,MediaSources,MediaStreams", f.jf_user) },
        Route { name: "jellyfin séries", api: Api::Jellyfin, budget: 7,
            uri: |f| format!("/Users/{}/Items?IncludeItemTypes=Series&Recursive=true&Fields=Overview,Genres,People", f.jf_user) },
        Route { name: "jellyfin derniers ajouts", api: Api::Jellyfin, budget: 7,
            uri: |f| format!("/Users/{}/Items/Latest?Limit=50", f.jf_user) },
        Route { name: "jellyfin reprendre", api: Api::Jellyfin, budget: 8,
            uri: |f| format!("/Users/{}/Items/Resume", f.jf_user) },
        Route { name: "jellyfin fiche film", api: Api::Jellyfin, budget: 9,
            uri: |f| format!("/Users/{}/Items/{}", f.jf_user, jf(f.movie)) },
        Route { name: "jellyfin fiche série", api: Api::Jellyfin, budget: 8,
            uri: |f| format!("/Users/{}/Items/{}", f.jf_user, jf(f.series)) },
        Route { name: "jellyfin saisons", api: Api::Jellyfin, budget: 6,
            uri: |f| format!("/Shows/{}/Seasons?UserId={}", jf(f.series), f.jf_user) },
        Route { name: "jellyfin épisodes", api: Api::Jellyfin, budget: 8,
            uri: |f| format!("/Shows/{}/Episodes?UserId={}&SeasonId={}&Fields=MediaSources", jf(f.series), f.jf_user, jf(f.season)) },
        Route { name: "jellyfin à suivre", api: Api::Jellyfin, budget: 5,
            uri: |f| format!("/Shows/NextUp?UserId={}&Limit=50", f.jf_user) },
    ]
}

/// Lance la route sur un serveur neuf et rend les requêtes SQL qu'elle a faites.
async fn measure(route: &Route, lib: &Library) -> Vec<String> {
    let state = AppState::for_tests(lib.db.clone());
    // Jeton signé directement : une connexion par mot de passe coûte une seconde en debug.
    let token = issue_session_token(&state, &lib.admin)
        .await
        .expect("jeton de session");
    let app = build_router(state);
    let fx = Fixture {
        jf_user: jf(lib.admin.id),
        movie: lib.movie,
        series: lib.series,
        season: lib.season,
    };
    let uri = (route.uri)(&fx);
    let builder = Request::builder().method(Method::GET).uri(&uri);
    let builder = match route.api {
        Api::Web => builder.header(header::AUTHORIZATION, format!("Bearer {token}")),
        Api::Jellyfin => builder.header(
            "X-Emby-Authorization",
            format!(r#"MediaBrowser Client="Infuse", Device="Apple TV", DeviceId="abc", Version="8.0", Token="{token}""#),
        ),
    };
    let request = builder.body(Body::empty()).unwrap();

    SEEN.lock().unwrap().clear();
    ARMED.store(true, Ordering::SeqCst);
    let res = app.oneshot(request).await.unwrap();
    let status = res.status();
    let _ = res.into_body().collect().await.unwrap();
    ARMED.store(false, Ordering::SeqCst);
    assert_eq!(status, StatusCode::OK, "{} : GET {uri}", route.name);
    std::mem::take(&mut *SEEN.lock().unwrap())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn main_routes_keep_a_fixed_number_of_sql_queries() {
    install_recorder();
    let mut report = String::new();
    let mut failures = Vec::new();
    let small_library = library(SMALL).await;
    let large_library = library(LARGE).await;
    for route in routes() {
        let small = measure(&route, &small_library).await;
        let large = measure(&route, &large_library).await;
        let _ = writeln!(
            report,
            "{:<28} {:>3} requêtes ({SMALL} titres) {:>3} requêtes ({LARGE} titres), budget {}",
            route.name,
            small.len(),
            large.len(),
            route.budget
        );
        if large.len() > small.len() {
            let mut detail = format!(
                "{} : N+1, {} requêtes avec {SMALL} titres mais {} avec {LARGE}. Requêtes (grande bibliothèque) :",
                route.name,
                small.len(),
                large.len()
            );
            for sql in &large {
                let _ = write!(detail, "\n    {sql}");
            }
            failures.push(detail);
        } else if large.len() > route.budget {
            let mut detail = format!(
                "{} : {} requêtes, budget {}. Requêtes :",
                route.name,
                large.len(),
                route.budget
            );
            for sql in &large {
                let _ = write!(detail, "\n    {sql}");
            }
            failures.push(detail);
        }
    }
    println!("{report}");
    assert!(
        failures.is_empty(),
        "Requêtes SQL en trop :\n{report}\n{}",
        failures.join("\n\n")
    );
}
