//! What people type in the search box, and what they expect to find (CAR-348).

use chrono::Utc;
use uuid::Uuid;

use caramel_core::{LibraryKind, MediaItem, MediaKind};
use caramel_db::Database;

fn movie(library_id: Uuid, title: &str, year: i32, overview: &str) -> MediaItem {
    let now = Utc::now();
    MediaItem {
        id: Uuid::new_v4(),
        library_id,
        parent_id: None,
        kind: MediaKind::Movie,
        title: title.to_owned(),
        sort_title: title.to_lowercase(),
        original_title: None,
        year: Some(year),
        season_number: None,
        episode_number: None,
        overview: Some(overview.to_owned()),
        tagline: None,
        runtime_seconds: Some(7200),
        rating: None,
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

const FILMS: &[MediaKind] = &[MediaKind::Movie, MediaKind::Series];

async fn catalog(titles: &[(&str, i32, &str)]) -> (Database, Vec<MediaItem>) {
    let db = Database::connect_in_memory().await.expect("in-memory db");
    let lib = db
        .create_library("Cinema", LibraryKind::Movies, "/media/cinema")
        .await
        .expect("create library");
    let mut items = Vec::new();
    for (title, year, overview) in titles {
        let item = movie(lib.id, title, *year, overview);
        db.upsert_media_item(&item).await.expect("insert");
        items.push(item);
    }
    (db, items)
}

async fn titles_for(db: &Database, query: &str) -> Vec<String> {
    db.search_media_fts_filtered(query, FILMS, None, 0, Some(20))
        .await
        .expect("search")
        .into_iter()
        .map(|item| item.title)
        .collect()
}

#[tokio::test]
async fn a_word_in_the_title_ranks_before_the_same_word_in_a_summary() {
    let (db, _) = catalog(&[
        ("Sand Planet", 2010, "Dune after dune, dune sea."),
        (
            "Dune",
            2021,
            "Paul Atreides, a brilliant and gifted young man born into a great destiny beyond his understanding, must travel to the most dangerous planet in the universe.",
        ),
    ])
    .await;

    assert_eq!(titles_for(&db, "dune").await, ["Dune", "Sand Planet"]);
}

#[tokio::test]
async fn a_typo_still_finds_the_title() {
    let (db, _) = catalog(&[
        ("Dune", 2021, "Desert epic."),
        ("Interstellar", 2014, "A team travels through a wormhole."),
        ("Amélie", 2001, "A shy waitress in Paris."),
    ])
    .await;

    assert_eq!(titles_for(&db, "dnue").await, ["Dune"]);
    assert_eq!(titles_for(&db, "interstelar").await, ["Interstellar"]);
    assert_eq!(titles_for(&db, "intersetl").await, ["Interstellar"]);
    assert_eq!(titles_for(&db, "amelei").await, ["Amélie"]);
    assert!(titles_for(&db, "qxzvw").await.is_empty());
    assert_eq!(
        db.count_media_fts_filtered("dnue", FILMS, None)
            .await
            .expect("count"),
        1
    );
}

#[tokio::test]
async fn numbers_roman_numerals_and_ampersands_are_the_same() {
    let (db, _) = catalog(&[
        ("Rocky II", 1979, "Boxing."),
        ("Fast & Furious", 2009, "Cars."),
        ("Pirates and Kings", 1999, "Ships."),
    ])
    .await;

    assert_eq!(titles_for(&db, "rocky 2").await, ["Rocky II"]);
    assert_eq!(
        titles_for(&db, "fast and furious").await,
        ["Fast & Furious"]
    );
    assert_eq!(
        titles_for(&db, "pirates & kings").await,
        ["Pirates and Kings"]
    );
}

#[tokio::test]
async fn a_word_typed_without_its_hyphen_finds_the_title() {
    let (db, _) = catalog(&[("Spider-Man: Across the Spider-Verse", 2023, "Miles.")]).await;

    assert_eq!(
        titles_for(&db, "spiderman").await,
        ["Spider-Man: Across the Spider-Verse"]
    );
}

#[tokio::test]
async fn a_year_picks_the_right_version() {
    let (db, _) = catalog(&[
        ("Dune", 1984, "Lynch."),
        ("Dune", 2021, "Villeneuve."),
        ("2001: A Space Odyssey", 1968, "Kubrick."),
        ("Blade Runner 2049", 2017, "Replicants."),
    ])
    .await;

    let found = db
        .search_media_fts_filtered("dune 2021", FILMS, None, 0, Some(20))
        .await
        .expect("search");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].year, Some(2021));
    assert_eq!(titles_for(&db, "2001").await, ["2001: A Space Odyssey"]);
    assert_eq!(
        titles_for(&db, "blade runner 2049").await,
        ["Blade Runner 2049"]
    );
}

#[tokio::test]
async fn one_or_two_letters_only_look_at_titles() {
    let (db, _) = catalog(&[
        ("Casablanca", 1942, "During the war, in Morocco."),
        ("Dune", 2021, "Desert epic."),
    ])
    .await;

    assert_eq!(titles_for(&db, "du").await, ["Dune"]);
}

#[tokio::test]
async fn later_pages_of_a_corrected_search_are_served() {
    let (db, _) = catalog(&[("Dune", 1984, "Lynch."), ("Dune", 2021, "Villeneuve.")]).await;

    let second = db
        .search_media_fts_filtered("dnue", FILMS, None, 1, Some(1))
        .await
        .expect("search");
    assert_eq!(second.len(), 1);
    assert_eq!(second[0].title, "Dune");
}

// --- CAR-349: names, genres and other titles -------------------------------------------

fn credit(
    media_item_id: Uuid,
    name: &str,
    role: caramel_core::CreditRole,
) -> caramel_core::PersonCredit {
    caramel_core::PersonCredit {
        id: Uuid::new_v4(),
        media_item_id,
        person_name: name.to_owned(),
        role,
        character_name: None,
        profile_path: None,
        display_order: 0,
    }
}

#[tokio::test]
async fn actors_directors_and_genres_find_their_titles() {
    let (db, items) = catalog(&[
        ("Cast Away", 2000, "A man is stranded on an island."),
        ("Arrival", 2016, "Linguist meets aliens."),
        ("Heat", 1995, "Cops and robbers."),
    ])
    .await;
    db.replace_media_credits(
        items[0].id,
        &[
            credit(
                items[0].id,
                "Robert Zemeckis",
                caramel_core::CreditRole::Director,
            ),
            credit(items[0].id, "Tom Hanks", caramel_core::CreditRole::Actor),
        ],
    )
    .await
    .expect("credits");
    db.replace_media_credits(
        items[1].id,
        &[credit(
            items[1].id,
            "Denis Villeneuve",
            caramel_core::CreditRole::Director,
        )],
    )
    .await
    .expect("credits");
    db.replace_media_genres(
        items[1].id,
        &["Science Fiction".to_owned(), "Drama".to_owned()],
    )
    .await
    .expect("genres");

    assert_eq!(titles_for(&db, "tom hanks").await, ["Cast Away"]);
    assert_eq!(titles_for(&db, "villeneuve").await, ["Arrival"]);
    assert_eq!(titles_for(&db, "science fiction").await, ["Arrival"]);
    // A typo in a name is corrected like a typo in a title.
    assert_eq!(titles_for(&db, "zemekis").await, ["Cast Away"]);

    // Replacing the credits replaces what search finds.
    db.replace_media_credits(items[0].id, &[])
        .await
        .expect("credits");
    assert!(titles_for(&db, "tom hanks").await.is_empty());
}

#[tokio::test]
async fn a_title_ranks_before_a_name() {
    let (db, items) = catalog(&[
        ("Some Film", 2000, "Story."),
        ("Hanks", 2010, "A documentary."),
    ])
    .await;
    db.replace_media_credits(
        items[0].id,
        &[credit(
            items[0].id,
            "Tom Hanks",
            caramel_core::CreditRole::Actor,
        )],
    )
    .await
    .expect("credits");

    assert_eq!(titles_for(&db, "hanks").await, ["Hanks", "Some Film"]);
}

#[tokio::test]
async fn other_titles_of_a_film_find_it() {
    let (db, items) = catalog(&[("Le Voyage de Chihiro", 2001, "Une fille.")]).await;
    db.set_alt_titles(
        items[0].id,
        &["Spirited Away".to_owned(), "千と千尋の神隠し".to_owned()],
    )
    .await
    .expect("alt titles");

    assert_eq!(
        titles_for(&db, "spirited away").await,
        ["Le Voyage de Chihiro"]
    );
    assert_eq!(titles_for(&db, "spirted").await, ["Le Voyage de Chihiro"]);
    // Updating the film's own texts keeps its other titles in the index.
    let mut item = items[0].clone();
    item.overview = Some("Une jeune fille dans le monde des esprits.".to_owned());
    db.upsert_media_item(&item).await.expect("update");
    assert_eq!(titles_for(&db, "spirited").await, ["Le Voyage de Chihiro"]);
    assert!(
        db.list_titles_without_alt_titles(item.library_id)
            .await
            .expect("list")
            .is_empty()
    );
}

// --- CAR-370: a typo with no close title finds nothing -------------------------------

/// A few films of the test NAS, with the other titles TMDB gives them: "Due mine vaganti"
/// is the Italian title of Rush Hour, "Duel at Ichijoji Temple" the English one of Samurai II.
async fn test_nas_catalog() -> Database {
    let (db, items) = catalog(&[
        ("Rush Hour", 1998, "Two cops team up in Los Angeles."),
        ("Samurai II", 1955, "Musashi faces a rival swordsman."),
        ("Akira", 1988, "A biker gang in Neo-Tokyo."),
        ("Ran", 1985, "An ageing warlord divides his kingdom."),
    ])
    .await;
    db.set_alt_titles(items[0].id, &["Rush Hour - Due mine vaganti".to_owned()])
        .await
        .expect("alt titles");
    db.set_alt_titles(
        items[1].id,
        &["Samurai II: Duel at Ichijoji Temple".to_owned()],
    )
    .await
    .expect("alt titles");
    db.replace_media_credits(
        items[0].id,
        &[credit(
            items[0].id,
            "Jackie Chan",
            caramel_core::CreditRole::Actor,
        )],
    )
    .await
    .expect("credits");
    db.replace_media_credits(
        items[3].id,
        &[credit(
            items[3].id,
            "Akira Kurosawa",
            caramel_core::CreditRole::Director,
        )],
    )
    .await
    .expect("credits");
    db
}

#[tokio::test]
async fn a_typo_far_from_every_title_finds_nothing() {
    let db = test_nas_catalog().await;

    // "dnue" is one letter from "due", but a three-letter word is too short to be sure of,
    // and "due" must not then stand for "duel".
    assert!(titles_for(&db, "dnue").await.is_empty());
    assert_eq!(
        db.count_media_fts_filtered("dnue", FILMS, None)
            .await
            .expect("count"),
        0
    );
}

#[tokio::test]
async fn close_typos_still_find_the_test_nas_titles() {
    let db = test_nas_catalog().await;

    assert_eq!(titles_for(&db, "rush hor").await, ["Rush Hour"]);
    assert_eq!(titles_for(&db, "rushhour").await, ["Rush Hour"]);
    assert_eq!(titles_for(&db, "akria").await[0], "Akira");
    assert_eq!(titles_for(&db, "kurosawa").await, ["Ran"]);
    assert_eq!(titles_for(&db, "jackie chan").await, ["Rush Hour"]);
}
