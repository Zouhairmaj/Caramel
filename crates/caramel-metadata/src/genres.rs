//! Genre names shared by movies and series.
//!
//! TMDB keeps two genre lists: one for movies, one for series. Caramel shows a single list,
//! so the three combined series genres are split into their movie equivalents:
//!
//! - `Action & Adventure` → `Action` + `Adventure`
//! - `Sci-Fi & Fantasy` → `Science Fiction` + `Fantasy`
//! - `War & Politics` → `War`
//!
//! Series genres with no movie equivalent (`Kids`, `News`, `Reality`, `Soap`, `Talk`) stay
//! as they are. TMDB genres are recognised by id, so the stored name is the same English
//! name whatever language the TMDB answers are requested in.

/// Canonical English names of a TMDB genre id (movie and series lists).
///
/// A combined series genre gives two names. An unknown id gives nothing: the caller then
/// falls back to the name TMDB sent.
#[must_use]
pub fn tmdb_genre_names(id: i64) -> &'static [&'static str] {
    match id {
        28 => &["Action"],
        12 => &["Adventure"],
        16 => &["Animation"],
        35 => &["Comedy"],
        80 => &["Crime"],
        99 => &["Documentary"],
        18 => &["Drama"],
        10751 => &["Family"],
        14 => &["Fantasy"],
        36 => &["History"],
        27 => &["Horror"],
        10402 => &["Music"],
        9648 => &["Mystery"],
        10749 => &["Romance"],
        878 => &["Science Fiction"],
        10770 => &["TV Movie"],
        53 => &["Thriller"],
        10752 => &["War"],
        37 => &["Western"],
        10759 => &["Action", "Adventure"],
        10762 => &["Kids"],
        10763 => &["News"],
        10764 => &["Reality"],
        10765 => &["Science Fiction", "Fantasy"],
        10766 => &["Soap"],
        10767 => &["Talk"],
        10768 => &["War"],
        _ => &[],
    }
}

/// Canonical names of a genre written as free text (a local `.nfo`, or a TMDB genre whose id
/// Caramel does not know). The combined series genres and the usual `Sci-Fi` spelling are
/// mapped like their TMDB ids; anything else is kept as written.
#[must_use]
pub fn canonical_genre_names(raw: &str) -> Vec<String> {
    let name = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return Vec::new();
    }
    let mapped: &[&str] = match name.to_lowercase().as_str() {
        "action & adventure" | "action and adventure" => &["Action", "Adventure"],
        "sci-fi & fantasy" | "sci-fi and fantasy" | "science fiction & fantasy" => {
            &["Science Fiction", "Fantasy"]
        }
        "war & politics" | "war and politics" => &["War"],
        "sci-fi" | "scifi" | "sci fi" | "science-fiction" | "science fiction" => {
            &["Science Fiction"]
        }
        _ => &[],
    };
    if mapped.is_empty() {
        vec![name]
    } else {
        mapped.iter().map(|g| (*g).to_owned()).collect()
    }
}

/// Canonical, de-duplicated genre list from TMDB `(id, name)` pairs, in TMDB order.
#[must_use]
pub fn genres_from_tmdb(raw: impl IntoIterator<Item = (i64, String)>) -> Vec<String> {
    let mut names = Vec::new();
    for (id, name) in raw {
        let known = tmdb_genre_names(id);
        if known.is_empty() {
            names.extend(canonical_genre_names(&name));
        } else {
            names.extend(known.iter().map(|g| (*g).to_owned()));
        }
    }
    dedup_genres(names)
}

/// Canonical, de-duplicated genre list from free-text names (a local `.nfo`).
/// A single `<genre>` holding several names separated by `/`, `,` or `|` is split.
#[must_use]
pub fn genres_from_names<S: AsRef<str>>(raw: impl IntoIterator<Item = S>) -> Vec<String> {
    let mut names = Vec::new();
    for entry in raw {
        for part in entry.as_ref().split(['/', ',', '|', ';']) {
            names.extend(canonical_genre_names(part));
        }
    }
    dedup_genres(names)
}

/// Drop repeated names (case-insensitive), keeping the first spelling and the order.
fn dedup_genres(names: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    names
        .into_iter()
        .filter(|name| seen.insert(name.to_lowercase()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmdb(pairs: &[(i64, &str)]) -> Vec<String> {
        genres_from_tmdb(pairs.iter().map(|(id, name)| (*id, (*name).to_owned())))
    }

    #[test]
    fn series_combined_genres_are_split_into_movie_genres() {
        assert_eq!(
            tmdb(&[(10759, "Action & Adventure"), (10765, "Sci-Fi & Fantasy")]),
            ["Action", "Adventure", "Science Fiction", "Fantasy"]
        );
        assert_eq!(
            tmdb(&[(10768, "War & Politics"), (18, "Drama")]),
            ["War", "Drama"]
        );
    }

    #[test]
    fn series_only_genres_are_kept() {
        assert_eq!(
            tmdb(&[
                (10762, "Kids"),
                (10763, "News"),
                (10764, "Reality"),
                (10766, "Soap"),
                (10767, "Talk")
            ]),
            ["Kids", "News", "Reality", "Soap", "Talk"]
        );
    }

    #[test]
    fn names_do_not_depend_on_the_tmdb_language() {
        // French answers: ids decide, not the translated names.
        assert_eq!(
            tmdb(&[
                (878, "Science-Fiction"),
                (35, "Comédie"),
                (10765, "Science-Fiction & Fantastique")
            ]),
            ["Science Fiction", "Comedy", "Fantasy"]
        );
    }

    #[test]
    fn unknown_tmdb_id_falls_back_to_its_name() {
        assert_eq!(tmdb(&[(424242, "  Anime ")]), ["Anime"]);
        assert_eq!(
            tmdb(&[(424242, "Action & Adventure")]),
            ["Action", "Adventure"]
        );
    }

    #[test]
    fn duplicates_are_removed_case_insensitively() {
        assert_eq!(
            tmdb(&[(28, "Action"), (10759, "Action & Adventure")]),
            ["Action", "Adventure"]
        );
        assert_eq!(genres_from_names(["drama", "Drama", "DRAMA"]), ["drama"]);
    }

    #[test]
    fn nfo_names_are_split_and_normalized() {
        assert_eq!(
            genres_from_names([
                "Sci-Fi / Thriller",
                "War & Politics",
                " ",
                "Action,Adventure"
            ]),
            ["Science Fiction", "Thriller", "War", "Action", "Adventure"]
        );
    }
}
