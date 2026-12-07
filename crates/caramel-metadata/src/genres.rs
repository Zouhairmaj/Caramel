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
//!
//! When the TMDB keywords of the title are known, a combined genre keeps only the half its
//! keywords back (see [`genres_from_tmdb_with_keywords`]): The Rings of Power is Fantasy,
//! not Science Fiction. A few themes read from the keywords (Samurai, Superheroes…) are
//! added after the genres, so they show up as categories next to them.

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
/// Without keywords, a combined series genre gives both halves.
#[must_use]
pub fn genres_from_tmdb(raw: impl IntoIterator<Item = (i64, String)>) -> Vec<String> {
    genres_from_tmdb_with_keywords::<&str>(raw, &[])
}

/// Like [`genres_from_tmdb`], using the TMDB keywords of the title (English names, TMDB
/// does not translate them):
///
/// - `Sci-Fi & Fantasy` keeps the half with more keyword signals (superheroes count as
///   Science Fiction, like TMDB files the superhero movies); both on a tie.
/// - `Action & Adventure` drops a half only when the other one has signals and it has none.
/// - `War & Politics` gives `War` only when a keyword speaks of war (the Cold War does not).
/// - Themes found in the keywords ([`THEMES`]) are added after the genres.
///
/// With no keyword at all, the result is the same as [`genres_from_tmdb`] without themes.
#[must_use]
pub fn genres_from_tmdb_with_keywords<S: AsRef<str>>(
    raw: impl IntoIterator<Item = (i64, String)>,
    keywords: &[S],
) -> Vec<String> {
    let keywords: Vec<String> = keywords
        .iter()
        .map(|k| k.as_ref().trim().to_lowercase())
        .filter(|k| !k.is_empty())
        .collect();
    let mut names = Vec::new();
    for (id, name) in raw {
        let known: Vec<&str> = if keywords.is_empty() {
            tmdb_genre_names(id).to_vec()
        } else {
            match id {
                10765 => split_sci_fi_fantasy(&keywords),
                10759 => split_action_adventure(&keywords),
                10768 => {
                    if signals(&keywords, &WAR) > 0 {
                        vec!["War"]
                    } else {
                        Vec::new()
                    }
                }
                _ => tmdb_genre_names(id).to_vec(),
            }
        };
        if known.is_empty() && tmdb_genre_names(id).is_empty() {
            names.extend(canonical_genre_names(&name));
        } else {
            names.extend(known.iter().map(|g| (*g).to_owned()));
        }
    }
    for theme in THEMES {
        if signals(&keywords, &theme.signals) > 0 {
            names.push(theme.name.to_owned());
        }
    }
    dedup_genres(names)
}

/// Keyword signals of one genre or theme. A keyword matches when one of `contains` starts
/// a word of it (`witch` matches `witch hunt`, not `switch`), or when it holds one of `words`
/// as a whole word (`war` matches `civil war`, not `star wars` or `warrior`). A keyword
/// holding one of `except` never counts (`custody battle` is not a battle).
struct Signals {
    contains: &'static [&'static str],
    words: &'static [&'static str],
    /// Keywords that never count, even when they match.
    except: &'static [&'static str],
}

/// A category read from the TMDB keywords, shown next to the genres.
pub struct Theme {
    /// Stored and shown name (English, like the genres).
    pub name: &'static str,
    signals: Signals,
}

const FANTASY: Signals = Signals {
    contains: &[
        "fantasy",
        "magic",
        "dragon",
        "sword and sorcery",
        "wizard",
        "witch",
        "elves",
        "dwarf",
        "troll",
        "sorcer",
        "fairy tale",
        "mytholog",
        "vampire",
        "werewolf",
        "demon",
        "supernatural",
        "curse",
        "prophecy",
        "medieval",
        "isekai",
        "reincarnat",
    ],
    words: &["elf", "god", "gods", "ghost", "ghosts"],
    except: &[
        "demonstrat",
        "ghost writer",
        "ghostwriter",
        "ghost town",
        "playing god",
        "god complex",
    ],
};

const SCIENCE_FICTION: Signals = Signals {
    contains: &[
        "science fiction",
        "sci-fi",
        "space",
        "extraterrestrial",
        "robot",
        "artificial intelligence",
        "cyborg",
        "dystopi",
        "post-apocalyp",
        "time travel",
        "future",
        "cyberpunk",
        "planet",
        "galaxy",
        "spaceship",
        "starship",
        "spacecraft",
        "clone",
        "virtual reality",
        "mutant",
        "mutation",
        "parallel universe",
        "multiverse",
        "astronaut",
        "cosmonaut",
        "genetic engineering",
        "kaiju",
        "godzilla",
        "nuclear war",
    ],
    words: &["alien", "aliens", "android", "androids"],
    except: &[
        "personal space",
        "safe space",
        "parking space",
        "office space",
    ],
};

const SUPERHERO: Signals = Signals {
    contains: &[
        "superhero",
        "super power",
        "superpower",
        "superhuman",
        "marvel cinematic universe",
        "dc universe",
        "dc extended universe",
    ],
    words: &[],
    except: &[],
};

const ACTION: Signals = Signals {
    contains: &[
        "fight",
        "battle",
        "martial arts",
        "shootout",
        "chase",
        "combat",
        "explosion",
        "swordsman",
        "samurai",
        "assassin",
        "gunfight",
        "heist",
        "hand to hand",
        "kung fu",
        "duel",
        "action hero",
    ],
    words: &[],
    except: &[
        "custody battle",
        "legal battle",
        "court battle",
        "battle of the sexes",
        "fight for custody",
    ],
};

const ADVENTURE: Signals = Signals {
    contains: &[
        "journey",
        "expedition",
        "treasure",
        "explor",
        "voyage",
        "adventure",
        "odyssey",
        "pirate",
        "survival",
        "road trip",
        "jungle",
        "lost world",
    ],
    words: &["quest", "quests"],
    except: &[],
};

const WAR: Signals = Signals {
    contains: &[
        "battle", "soldier", "army", "military", "invasion", "siege", "warrior",
    ],
    words: &["war", "wartime"],
    except: &[
        "cold war",
        "war on drugs",
        "drug war",
        "gang war",
        "turf war",
        "price war",
        "class war",
        "custody battle",
        "legal battle",
        "court battle",
        "home invasion",
        "battle of the sexes",
    ],
};

/// Themes read from the keywords, in the order they are added after the genres.
pub const THEMES: [Theme; 6] = [
    Theme {
        name: "Samurai",
        signals: Signals {
            contains: &[
                "samurai",
                "jidaigeki",
                "ronin",
                "edo period",
                "sengoku",
                "bakumatsu",
            ],
            words: &[],
            except: &[],
        },
    },
    Theme {
        name: "Superheroes",
        signals: SUPERHERO,
    },
    Theme {
        name: "True Story",
        signals: Signals {
            contains: &[
                "based on true story",
                "based on a true story",
                "biography",
                "true crime",
            ],
            words: &["biopic"],
            except: &[],
        },
    },
    Theme {
        name: "Space",
        signals: Signals {
            contains: &[
                "outer space",
                "astronaut",
                "cosmonaut",
                "space race",
                "spacecraft",
                "spaceship",
                "space travel",
                "space exploration",
                "space station",
                "space mission",
                "space program",
                "space opera",
                "alien planet",
            ],
            words: &[],
            except: &[],
        },
    },
    Theme {
        name: "Dystopia",
        signals: Signals {
            contains: &["post-apocalyp", "dystopi"],
            words: &[],
            except: &[],
        },
    },
    Theme {
        name: "Anime",
        signals: Signals {
            contains: &[],
            words: &["anime"],
            except: &[],
        },
    },
];

/// How many of `keywords` (lower case) match `signals`.
fn signals(keywords: &[String], signals: &Signals) -> usize {
    keywords
        .iter()
        .filter(|k| !signals.except.iter().any(|e| k.contains(e)))
        .filter(|k| {
            signals.contains.iter().any(|s| starts_a_word(k, s))
                || k.split(|c: char| !c.is_alphanumeric())
                    .any(|w| signals.words.contains(&w))
        })
        .count()
}

/// Whether `pattern` appears in `text` at the start of a word.
fn starts_a_word(text: &str, pattern: &str) -> bool {
    text.match_indices(pattern).any(|(at, _)| {
        text[..at]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric())
    })
}

/// A half wins alone when the other has no signal, or when it has at least three times as
/// many (The Witcher: 3 fantasy, 1 « mutant »). Closer counts keep both (Stranger Things).
fn split_sci_fi_fantasy(keywords: &[String]) -> Vec<&'static str> {
    let fantasy = signals(keywords, &FANTASY);
    let science = signals(keywords, &SCIENCE_FICTION) + signals(keywords, &SUPERHERO);
    let clearly = |winner: usize, loser: usize| winner > 0 && winner >= 3 * loser;
    if clearly(fantasy, science) {
        vec!["Fantasy"]
    } else if clearly(science, fantasy) {
        vec!["Science Fiction"]
    } else {
        vec!["Science Fiction", "Fantasy"]
    }
}

fn split_action_adventure(keywords: &[String]) -> Vec<&'static str> {
    let action = signals(keywords, &ACTION) + signals(keywords, &SUPERHERO);
    let adventure = signals(keywords, &ADVENTURE);
    match (action > 0, adventure > 0) {
        (true, false) => vec!["Action"],
        (false, true) => vec!["Adventure"],
        _ => vec!["Action", "Adventure"],
    }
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

    fn with_keywords(pairs: &[(i64, &str)], keywords: &[&str]) -> Vec<String> {
        genres_from_tmdb_with_keywords(
            pairs.iter().map(|(id, name)| (*id, (*name).to_owned())),
            keywords,
        )
    }

    // Keywords below are copied from TMDB (7/12/2026).

    #[test]
    fn fantasy_series_leave_science_fiction() {
        // The Lord of the Rings: The Rings of Power (84773).
        assert_eq!(
            with_keywords(
                &[(10759, "Action & Adventure"), (10765, "Sci-Fi & Fantasy")],
                &[
                    "elves",
                    "dwarf",
                    "based on novel or book",
                    "magic",
                    "prequel",
                    "troll",
                    "battle",
                    "political intrigue",
                    "fantasy world",
                    "high fantasy",
                    "sword and sorcery",
                    "adventure",
                    "epic"
                ]
            ),
            ["Action", "Adventure", "Fantasy"]
        );
        // House of the Dragon (94997).
        assert_eq!(
            with_keywords(
                &[
                    (10765, "Sci-Fi & Fantasy"),
                    (18, "Drama"),
                    (10759, "Action & Adventure")
                ],
                &[
                    "based on novel or book",
                    "kingdom",
                    "prequel",
                    "dysfunctional family",
                    "knight",
                    "dragon",
                    "king",
                    "fantasy world",
                    "dark fantasy",
                    "epic battle",
                    "power struggle",
                    "grimdark"
                ]
            ),
            ["Fantasy", "Drama", "Action"]
        );
    }

    #[test]
    fn science_fiction_and_superhero_series_leave_fantasy() {
        // Star City: the Cold War is not a war genre.
        assert_eq!(
            with_keywords(
                &[
                    (18, "Drama"),
                    (10765, "Sci-Fi & Fantasy"),
                    (10768, "War & Politics")
                ],
                &[
                    "moon landing",
                    "astronaut",
                    "space race",
                    "cold war",
                    "cosmonaut",
                    "soviet union"
                ]
            ),
            ["Drama", "Science Fiction", "Space"]
        );
        // The Boys (76479): superheroes count as Science Fiction and Action.
        assert_eq!(
            with_keywords(
                &[(10765, "Sci-Fi & Fantasy"), (10759, "Action & Adventure")],
                &[
                    "corruption",
                    "satire",
                    "superhero",
                    "based on comic",
                    "super power",
                    "anti hero"
                ]
            ),
            ["Science Fiction", "Action", "Superheroes"]
        );
    }

    #[test]
    fn no_signal_keeps_both_halves_and_war_needs_a_war_keyword() {
        assert_eq!(
            with_keywords(
                &[(10765, "Sci-Fi & Fantasy"), (10759, "Action & Adventure")],
                &["office", "memory"]
            ),
            ["Science Fiction", "Fantasy", "Action", "Adventure"]
        );
        // Shōgun: a civil war.
        assert_eq!(
            with_keywords(
                &[(18, "Drama"), (10768, "War & Politics")],
                &["japan", "civil war", "samurai", "jidaigeki"]
            ),
            ["Drama", "War", "Samurai"]
        );
        assert_eq!(
            with_keywords(&[(10768, "War & Politics")], &["star wars", "award"]),
            Vec::<String>::new()
        );
    }

    #[test]
    fn everyday_keywords_are_not_signals() {
        // "switch", "controller", "demonstration", "personal space", "question"…
        assert_eq!(
            with_keywords(
                &[(10765, "Sci-Fi & Fantasy"), (10759, "Action & Adventure")],
                &[
                    "body switch",
                    "air traffic controller",
                    "demonstration",
                    "personal space",
                    "question",
                    "purchase",
                    "firefighter",
                    "custody battle",
                    "ghost writer"
                ]
            ),
            ["Science Fiction", "Fantasy", "Action", "Adventure"]
        );
        // A crime series: the war on drugs is not a war.
        assert_eq!(
            with_keywords(
                &[(80, "Crime"), (10768, "War & Politics")],
                &["drug cartel", "war on drugs", "gang war", "home invasion"]
            ),
            ["Crime"]
        );
    }

    #[test]
    fn close_counts_keep_both_halves() {
        // Stranger Things (66732): 2 fantasy signals, 1 science fiction.
        assert_eq!(
            with_keywords(
                &[(10765, "Sci-Fi & Fantasy")],
                &[
                    "supernatural",
                    "supernatural horror",
                    "parallel universe",
                    "small town"
                ]
            ),
            ["Science Fiction", "Fantasy"]
        );
        // The Witcher (71912): 3 fantasy signals against "mutant".
        assert_eq!(
            with_keywords(
                &[(10765, "Sci-Fi & Fantasy")],
                &["magic", "fantasy world", "dark fantasy", "mutant"]
            ),
            ["Fantasy"]
        );
    }

    #[test]
    fn themes_follow_the_genres_and_movie_genres_stay() {
        // Akira (149).
        assert_eq!(
            with_keywords(
                &[(16, "Animation"), (878, "Science Fiction"), (28, "Action")],
                &[
                    "megacity",
                    "dystopia",
                    "cyberpunk",
                    "based on manga",
                    "anime"
                ]
            ),
            [
                "Animation",
                "Science Fiction",
                "Action",
                "Dystopia",
                "Anime"
            ]
        );
        // "based on manga" alone is not anime (live-action adaptations).
        assert_eq!(
            with_keywords(&[(28, "Action")], &["based on manga", "swordsman"]),
            ["Action"]
        );
    }

    #[test]
    fn without_keywords_nothing_changes() {
        let none: [&str; 0] = [];
        assert_eq!(
            with_keywords(
                &[(10765, "Sci-Fi & Fantasy"), (10768, "War & Politics")],
                &none
            ),
            ["Science Fiction", "Fantasy", "War"]
        );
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
