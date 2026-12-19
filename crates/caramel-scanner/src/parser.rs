//! Tolerant filename and path parser for Movies, TV Shows, and Anime.
//!
//! Designed to handle real-world NAS naming conventions (scene releases, Plex/Jellyfin
//! folder structures, multi-episode files, editions, multi-version tags, and anime
//! fansub releases) while cleanly rejecting samples, trailers, extras, and garbage
//! filenames as [`ParsedMedia::Unrecognized`] so no ghost items enter the catalog.

use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

/// Parsed metadata for a movie file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedMovie {
    pub title: String,
    pub sort_title: String,
    pub year: Option<i32>,
    pub edition: Option<String>,
    pub version_tag: Option<String>,
}

/// Parsed metadata for a TV show or anime episode file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedEpisode {
    pub show_title: String,
    pub sort_title: String,
    pub year: Option<i32>,
    pub season: u32,
    pub episodes: Vec<u32>,
    pub episode_title: Option<String>,
    pub version_tag: Option<String>,
}

/// Classification result of parsing a media file path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ParsedMedia {
    Movie(ParsedMovie),
    Episode(ParsedEpisode),
    Unrecognized,
}

// -----------------------------------------------------------------------------
// Compiled regular expressions
// -----------------------------------------------------------------------------

static RE_PLEX_EDITION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\{edition-([^}]+)\}").expect("valid regex"));

static RE_VERSION_TAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|[^a-z0-9])(2160p|4k|uhd|1080p|1080i|720p|576p|480p)(?:[^a-z0-9]|$)")
        .expect("valid regex")
});

static RE_SXXEXX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:^|[^a-z0-9])S(?P<season>\d{1,2})[._\s-]?E(?P<ep_start>\d{1,3})(?P<ep_rest>(?:[._\s-]?E\d{1,3}|-E?\d{1,3})*)(?:[^a-z0-9]|$)",
    )
    .expect("valid regex")
});

static RE_NXNN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:^|[^a-z0-9])(?P<season>\d{1,2})x(?P<ep_start>\d{2,3})(?P<ep_rest>(?:[-x]\d{2,3})*)(?:[^a-z0-9]|$)",
    )
    .expect("valid regex")
});

static RE_ANIME_EP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(?:\[[^\]]+\]\s*)+(?P<title>.+?)\s+-\s+(?P<ep>\d{1,3})(?:v\d+)?(?:\s*-\s*(?P<ep_end>\d{1,3})(?:v\d+)?)?(?:\s|$|\(|\[|\.)",
    )
    .expect("valid regex")
});

static RE_ANIME_SEASON_SUFFIX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\s+(?:S(?P<s1>\d{1,2})|Season\s*(?P<s2>\d{1,2}))\s*$").expect("valid regex")
});

static RE_SEASON_DIR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:season|saison|series|s)[._\s-]*(?P<num>\d{1,2})$").expect("valid regex")
});

static RE_LEADING_GROUP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:\[[^\]]+\]\s*)+").expect("valid regex"));

static RE_PAREN_YEAR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\(\[]\s*((?:19|20)\d{2})\s*[\)\]]").expect("valid regex"));

static RE_FOUR_DIGITS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(19|20)\d{2}").expect("valid regex"));

static RE_TECH_CUTOFF: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:^|[.\s_\-\(\[])(?:2160p|1080p|1080i|720p|576p|480p|4k|uhd|remux|bluray|blu-ray|bdrip|brrip|web-dl|webdl|webrip|web|hdtv|dvdrip|dvdremux|x264|x265|h\.?264|h\.?265|hevc|avc|av1|vp9|xvid|divx|10bit|8bit|hdr10\+?|hdr10plus|hdr|hlg|sdr|dovi|dv|dolby\.?vision|truehd|atmos|dts-hd|dts-x|dts|ddp|dd\+|dd5\.?1|eac3|ac3|aac|flac|lpcm|opus|proper|repack|hybrid|multi|vff|vfq|truefrench|french|vostfr|subfrench|internal|readnfo|complete|amzn|nf|dsnp|atvp|hmax)(?:$|[.\s_\-\)\]])",
    )
    .expect("valid regex")
});

static RE_BRACKET_BLOCK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[[^\]]*\]|\{[^}]*\}").expect("valid regex"));

static RE_PAREN_TECH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\([^)]*(?:2160p|1080p|720p|480p|4k|uhd|hevc|x264|x265|av1|hdr|dv|bluray|web-dl|webrip|remux|10bit|aac|flac|ac3|dts|truehd|atmos|multi|vostfr|french|english)[^)]*\)",
    )
    .expect("valid regex")
});

static RE_RELEASE_GROUP_SUFFIX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"-[A-Za-z0-9]{2,16}$").expect("valid regex"));

static RE_GARBAGE_PREFIX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:dsc|img|mov|vid|mvi|pxl|dji|gopro|whatsapp[\s._-]*video|screen[\s._-]*recording)[._\s-]?\d+")
        .expect("valid regex")
});

static RE_HEX_OR_DIGITS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(?:[0-9]{5,}|0[0-9]+|[0-9a-f]{8,})$").expect("valid regex"));

static RE_SAMPLE_OR_TRAILER_TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:^|[.\s_\-\[\(])(?:sample|trailer\d*|teaser\d*|ncop\d*|nced\d*|featurette\d*|rarbg|etrg)(?:$|[.\s_\-\]\)])",
    )
    .expect("valid regex")
});

static RE_PROOF_TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|[.\s_\-\[\(])proof(?:$|[.\s_\-\]\)])").expect("valid regex")
});

static EDITION_PATTERNS: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    vec![
        (
            Regex::new(r"(?i)(?:^|[.\s_\-\(\[])director'?s[.\s_-]+cut(?:$|[.\s_\-\)\]])")
                .expect("valid regex"),
            "Director's Cut",
        ),
        (
            Regex::new(
                r"(?i)(?:^|[.\s_\-\(\[])extended(?:[.\s_-]+(?:cut|edition))?(?:$|[.\s_\-\)\]])",
            )
            .expect("valid regex"),
            "Extended",
        ),
        (
            Regex::new(
                r"(?i)(?:^|[.\s_\-\(\[])imax(?:[.\s_-]+(?:enhanced|edition))?(?:$|[.\s_\-\)\]])",
            )
            .expect("valid regex"),
            "IMAX",
        ),
        (
            Regex::new(r"(?i)(?:^|[.\s_\-\(\[])final[.\s_-]+cut(?:$|[.\s_\-\)\]])")
                .expect("valid regex"),
            "Final Cut",
        ),
        (
            Regex::new(r"(?i)(?:^|[.\s_\-\(\[])ultimate[.\s_-]+(?:cut|edition)(?:$|[.\s_\-\)\]])")
                .expect("valid regex"),
            "Ultimate Edition",
        ),
        (
            Regex::new(r"(?i)(?:^|[.\s_\-\(\[])special[.\s_-]+edition(?:$|[.\s_\-\)\]])")
                .expect("valid regex"),
            "Special Edition",
        ),
        (
            Regex::new(r"(?i)(?:^|[.\s_\-\(\[])collector'?s[.\s_-]+edition(?:$|[.\s_\-\)\]])")
                .expect("valid regex"),
            "Collector's Edition",
        ),
        (
            Regex::new(
                r"(?i)(?:^|[.\s_\-\(\[])theatrical(?:[.\s_-]+(?:cut|edition))?(?:$|[.\s_\-\)\]])",
            )
            .expect("valid regex"),
            "Theatrical",
        ),
        (
            Regex::new(
                r"(?i)(?:^|[.\s_\-\(\[])unrated(?:[.\s_-]+(?:cut|edition))?(?:$|[.\s_\-\)\]])",
            )
            .expect("valid regex"),
            "Unrated",
        ),
        (
            Regex::new(r"(?i)(?:^|[.\s_\-\(\[])open[.\s_-]+matte(?:$|[.\s_\-\)\]])")
                .expect("valid regex"),
            "Open Matte",
        ),
        (
            Regex::new(r"(?i)(?:^|[.\s_\-\(\[])criterion(?:[.\s_-]+collection)?(?:$|[.\s_\-\)\]])")
                .expect("valid regex"),
            "Criterion",
        ),
        (
            Regex::new(r"(?i)(?:^|[.\s_\-\(\[])remastered(?:$|[.\s_\-\)\]])").expect("valid regex"),
            "Remastered",
        ),
    ]
});

const IGNORED_DIRS: &[&str] = &[
    "sample",
    "samples",
    "trailer",
    "trailers",
    "extras",
    "extra",
    "featurettes",
    "behind the scenes",
    "deleted scenes",
    "interviews",
    "shorts",
    "bonus",
    "proof",
    "bdmv",
    "certificate",
    "@eadir",
    ".recycle",
    "#recycle",
    "lost+found",
    ".trashes",
    ".spotlight-v100",
];

const EXACT_UNRECOGNIZED_STEMS: &[&str] = &[
    "sample",
    "trailer",
    "teaser",
    "preview",
    "promo",
    "bonus",
    "extras",
    "extra",
    "featurette",
    "proof",
    "menu",
    "video",
    "test",
    "clip",
    "untitled",
    "new video",
    "ncop",
    "nced",
];

/// Compute a sortable title by stripping leading English articles (`The `, `A `, `An `).
#[must_use]
pub fn compute_sort_title(title: &str) -> String {
    let trimmed = title.trim();
    for prefix in ["the ", "a ", "an "] {
        if trimmed.len() > prefix.len()
            && trimmed
                .get(..prefix.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
        {
            let rest = trimmed[prefix.len()..].trim();
            if !rest.is_empty() {
                return rest.to_owned();
            }
        }
    }
    trimmed.to_owned()
}

/// Parse a standalone filename (without directory context).
#[must_use]
pub fn parse_filename(filename: &str) -> ParsedMedia {
    parse_media_path(Path::new(filename))
}

/// Parse a media file path (preferably relative to the library root) into a movie,
/// TV/anime episode, or [`ParsedMedia::Unrecognized`].
#[must_use]
pub fn parse_media_path(path: &Path) -> ParsedMedia {
    // The film of a Blu-ray disc copy (`Film (2026)/BDMV/STREAM/00055.m2ts`) is named by the
    // folder that holds `BDMV` (`CAR-179`).
    if let Some(bdmv) = caramel_probe::bluray::disc_folder_of(path) {
        let Some(disc) = bdmv.parent().filter(|d| !d.as_os_str().is_empty()) else {
            return ParsedMedia::Unrecognized;
        };
        let Some(name) = disc.file_name().and_then(|n| n.to_str()) else {
            return ParsedMedia::Unrecognized;
        };
        let named = disc.with_file_name(format!("{name}.m2ts"));
        return parse_media_path(&named);
    }
    // Reject files located inside excluded directories (samples, trailers, extras, NAS recycle).
    if let Some(parent) = path.parent() {
        for comp in parent.components() {
            if let Some(name) = comp.as_os_str().to_str() {
                let lower = name.trim().to_ascii_lowercase();
                if IGNORED_DIRS.contains(&lower.as_str()) {
                    return ParsedMedia::Unrecognized;
                }
            }
        }
    }

    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
        return ParsedMedia::Unrecognized;
    };
    let stem = stem.trim();
    if stem.is_empty() || is_unrecognized_stem(stem) {
        return ParsedMedia::Unrecognized;
    }

    let version_tag = extract_version_tag(stem);

    // 1. Standard SxxExx TV / Anime episodes
    if let Some(ep) = try_parse_sxxexx(path, stem, version_tag.clone()) {
        return ParsedMedia::Episode(ep);
    }

    // 2. NxNN TV episodes (e.g. 1x02, 01x02-03)
    if let Some(ep) = try_parse_nxnn(path, stem, version_tag.clone()) {
        return ParsedMedia::Episode(ep);
    }

    // 3. Anime fansub format: [Group] Title [S2] - 01[v2] (1080p) [HASH]
    if let Some(ep) = try_parse_anime(path, stem, version_tag.clone()) {
        return ParsedMedia::Episode(ep);
    }

    // 4. Movie fallback
    if let Some(movie) = try_parse_movie(path, stem, version_tag) {
        return ParsedMedia::Movie(movie);
    }

    ParsedMedia::Unrecognized
}

fn is_unrecognized_stem(stem: &str) -> bool {
    if RE_GARBAGE_PREFIX.is_match(stem) || RE_HEX_OR_DIGITS.is_match(stem) {
        return true;
    }

    let normalized = clean_separators(stem).to_ascii_lowercase();
    if normalized.is_empty() || EXACT_UNRECOGNIZED_STEMS.contains(&normalized.as_str()) {
        return true;
    }

    if RE_SAMPLE_OR_TRAILER_TOKEN.is_match(stem) {
        return true;
    }

    if RE_PROOF_TOKEN.is_match(stem) && !RE_SXXEXX.is_match(stem) && !RE_NXNN.is_match(stem) {
        return true;
    }

    // Must contain at least one ASCII letter or non-ASCII alphabetic character,
    // unless it's a known numeric movie title accompanied by a release year (e.g. "1917 (2019)", "300 (2006)").
    let has_alpha = stem.chars().any(char::is_alphabetic);
    !has_alpha && extract_year_from_str(stem).is_none()
}

fn extract_version_tag(text: &str) -> Option<String> {
    let caps = RE_VERSION_TAG.captures(text)?;
    let raw = caps.get(1)?.as_str().to_ascii_lowercase();
    let normalized = match raw.as_str() {
        "2160p" | "4k" | "uhd" => "4K",
        "1080p" | "1080i" => "1080p",
        "720p" => "720p",
        "576p" => "576p",
        "480p" => "480p",
        _ => return None,
    };
    Some(normalized.to_owned())
}

fn extract_edition(text: &str) -> (Option<String>, String) {
    if let Some(caps) = RE_PLEX_EDITION.captures(text) {
        let edition = clean_separators(caps.get(1).map_or("", |m| m.as_str()));
        let stripped = RE_PLEX_EDITION.replace_all(text, " ").into_owned();
        if !edition.is_empty() {
            return (Some(edition), stripped);
        }
    }

    for (re, canonical) in EDITION_PATTERNS.iter() {
        if let Some(m) = re.find(text) {
            let mut stripped = String::with_capacity(text.len());
            stripped.push_str(&text[..m.start()]);
            stripped.push(' ');
            stripped.push_str(&text[m.end()..]);
            return (Some((*canonical).to_owned()), stripped);
        }
    }

    (None, text.to_owned())
}

fn try_parse_sxxexx(path: &Path, stem: &str, version_tag: Option<String>) -> Option<ParsedEpisode> {
    let caps = RE_SXXEXX.captures(stem)?;
    let full = caps.get(0)?;
    let season: u32 = caps.name("season")?.as_str().parse().ok()?;
    let ep_start: u32 = caps.name("ep_start")?.as_str().parse().ok()?;
    let ep_rest = caps.name("ep_rest").map_or("", |m| m.as_str());
    let episodes = expand_episodes(ep_start, ep_rest);

    let before = &stem[..full.start()];
    let after = &stem[full.end()..];

    build_episode(path, before, after, season, episodes, version_tag)
}

fn try_parse_nxnn(path: &Path, stem: &str, version_tag: Option<String>) -> Option<ParsedEpisode> {
    let caps = RE_NXNN.captures(stem)?;
    let full = caps.get(0)?;
    let season: u32 = caps.name("season")?.as_str().parse().ok()?;
    let ep_start: u32 = caps.name("ep_start")?.as_str().parse().ok()?;
    let ep_rest = caps.name("ep_rest").map_or("", |m| m.as_str());
    let episodes = expand_episodes(ep_start, ep_rest);

    let before = &stem[..full.start()];
    let after = &stem[full.end()..];

    build_episode(path, before, after, season, episodes, version_tag)
}

fn try_parse_anime(path: &Path, stem: &str, version_tag: Option<String>) -> Option<ParsedEpisode> {
    let caps = RE_ANIME_EP.captures(stem)?;
    let raw_title = caps.name("title")?.as_str().trim();
    let ep_start: u32 = caps.name("ep")?.as_str().parse().ok()?;
    let mut episodes = vec![ep_start];
    if let Some(end_m) = caps.name("ep_end")
        && let Ok(ep_end) = end_m.as_str().parse::<u32>()
        && ep_end > ep_start
        && ep_end - ep_start <= 20
    {
        for e in (ep_start + 1)..=ep_end {
            episodes.push(e);
        }
    }

    let (title_without_season, explicit_season) = extract_anime_season_suffix(raw_title);
    let (show_title, year) = extract_title_and_year(&title_without_season);
    if show_title.is_empty() {
        return None;
    }

    let season = explicit_season
        .or_else(|| infer_season_from_parents(path))
        .unwrap_or(1);
    let year = year.or_else(|| infer_show_from_parents(path).and_then(|(_, y)| y));

    let sort_title = compute_sort_title(&show_title);
    Some(ParsedEpisode {
        show_title,
        sort_title,
        year,
        season,
        episodes,
        episode_title: None,
        version_tag,
    })
}

fn extract_anime_season_suffix(raw: &str) -> (String, Option<u32>) {
    if let Some(caps) = RE_ANIME_SEASON_SUFFIX.captures(raw) {
        let num_str = caps
            .name("s1")
            .or_else(|| caps.name("s2"))
            .map(|m| m.as_str());
        if let Some(num) = num_str.and_then(|s| s.parse::<u32>().ok()) {
            let trimmed = RE_ANIME_SEASON_SUFFIX.replace(raw, "").trim().to_owned();
            if !trimmed.is_empty() {
                return (trimmed, Some(num));
            }
        }
    }
    (raw.to_owned(), None)
}

fn build_episode(
    path: &Path,
    before: &str,
    after: &str,
    season: u32,
    episodes: Vec<u32>,
    version_tag: Option<String>,
) -> Option<ParsedEpisode> {
    let before_clean = RE_LEADING_GROUP.replace(before.trim(), "").into_owned();
    let (mut show_title, mut year) = extract_title_and_year(&before_clean);

    if show_title.is_empty() {
        if let Some((parent_title, parent_year)) = infer_show_from_parents(path) {
            show_title = parent_title;
            if year.is_none() {
                year = parent_year;
            }
        } else {
            return None;
        }
    } else if year.is_none() {
        year = infer_show_from_parents(path).and_then(|(_, y)| y);
    }

    let episode_title = extract_episode_title(after);
    let sort_title = compute_sort_title(&show_title);

    Some(ParsedEpisode {
        show_title,
        sort_title,
        year,
        season,
        episodes,
        episode_title,
        version_tag,
    })
}

fn expand_episodes(start: u32, rest: &str) -> Vec<u32> {
    let mut eps = vec![start];
    if rest.is_empty() {
        return eps;
    }

    let mut chars = rest.chars().peekable();
    while let Some(&ch) = chars.peek() {
        let is_range = ch == '-';
        if ch == '-'
            || ch == 'E'
            || ch == 'e'
            || ch == 'x'
            || ch == 'X'
            || ch == '.'
            || ch == '_'
            || ch == ' '
        {
            chars.next();
            if is_range && matches!(chars.peek(), Some('E' | 'e')) {
                chars.next();
            }
            let mut digits = String::new();
            while let Some(&d) = chars.peek() {
                if d.is_ascii_digit() {
                    digits.push(d);
                    chars.next();
                } else {
                    break;
                }
            }
            if let Ok(num) = digits.parse::<u32>() {
                if is_range {
                    let prev = *eps.last().unwrap_or(&start);
                    if num > prev && num - prev <= 20 {
                        for e in (prev + 1)..=num {
                            eps.push(e);
                        }
                    } else if !eps.contains(&num) {
                        eps.push(num);
                    }
                } else if !eps.contains(&num) {
                    eps.push(num);
                }
            }
        } else {
            chars.next();
        }
    }
    eps
}

fn extract_episode_title(after: &str) -> Option<String> {
    let stripped = RE_BRACKET_BLOCK.replace_all(after, " ");
    let stripped = RE_PAREN_TECH.replace_all(&stripped, " ");
    let cut = match RE_TECH_CUTOFF.find(&stripped) {
        Some(m) => &stripped[..m.start()],
        None => &stripped,
    };
    let cut = RE_RELEASE_GROUP_SUFFIX.replace(cut.trim(), "");
    let cleaned = clean_separators(&cut);
    if cleaned.is_empty() || !cleaned.chars().any(char::is_alphanumeric) {
        None
    } else {
        Some(cleaned)
    }
}

fn try_parse_movie(path: &Path, stem: &str, version_tag: Option<String>) -> Option<ParsedMovie> {
    let without_group = RE_LEADING_GROUP.replace(stem, "").into_owned();
    let (edition, without_edition) = extract_edition(&without_group);

    let (mut title, mut year) = extract_movie_title_and_year(&without_edition);
    if year.is_none()
        && let Some(parent_name) = path
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
    {
        year = extract_year_from_str(parent_name);
    }

    // Re-clean in case an edition or trailing punctuation remained
    title = clean_separators(&title);
    if title.is_empty() || !title.chars().any(char::is_alphanumeric) {
        return None;
    }

    // Reject if the cleaned movie title is itself a single generic noise word
    let lower = title.to_ascii_lowercase();
    if EXACT_UNRECOGNIZED_STEMS.contains(&lower.as_str()) {
        return None;
    }

    let sort_title = compute_sort_title(&title);
    Some(ParsedMovie {
        title,
        sort_title,
        year,
        edition,
        version_tag,
    })
}

fn extract_movie_title_and_year(raw: &str) -> (String, Option<i32>) {
    // 1. Prefer explicit parenthesized/bracketed year: "Title (2024)"
    let paren_matches: Vec<_> = RE_PAREN_YEAR.captures_iter(raw).collect();
    if let Some(last) = paren_matches.last() {
        let full = last.get(0).expect("group 0");
        let year: Option<i32> = last.get(1).and_then(|m| m.as_str().parse().ok());
        let before = &raw[..full.start()];
        let cleaned = clean_movie_title_fragment(before);
        if !cleaned.is_empty() {
            return (cleaned, year);
        }
    }

    // 2. Cut at the first technical release tag (2160p, REMUX, BluRay, WEB-DL, etc.)
    let pre_tech = match RE_TECH_CUTOFF.find(raw) {
        Some(m) => &raw[..m.start()],
        None => raw,
    };

    // 3. Look for a standalone year in `pre_tech` that is preceded by at least one title token
    let standalone_matches = find_standalone_years(pre_tech);
    if let Some(&(year_start, year)) = standalone_matches.last() {
        let before = &pre_tech[..year_start];
        let cleaned = clean_movie_title_fragment(before);
        if !cleaned.is_empty() {
            return (cleaned, Some(year));
        }
    }

    // 4. No year found: clean the pre-tech title fragment
    let without_group = RE_RELEASE_GROUP_SUFFIX.replace(pre_tech.trim(), "");
    (clean_movie_title_fragment(&without_group), None)
}

fn clean_movie_title_fragment(fragment: &str) -> String {
    let no_brackets = RE_BRACKET_BLOCK.replace_all(fragment, " ");
    let no_tech_parens = RE_PAREN_TECH.replace_all(&no_brackets, " ");
    let cut = match RE_TECH_CUTOFF.find(&no_tech_parens) {
        Some(m) => &no_tech_parens[..m.start()],
        None => &no_tech_parens,
    };
    clean_separators(cut)
}

fn extract_title_and_year(raw: &str) -> (String, Option<i32>) {
    let paren_matches: Vec<_> = RE_PAREN_YEAR.captures_iter(raw).collect();
    if let Some(last) = paren_matches.last() {
        let full = last.get(0).expect("group 0");
        let year: Option<i32> = last.get(1).and_then(|m| m.as_str().parse().ok());
        let before = clean_separators(&raw[..full.start()]);
        if !before.is_empty() {
            return (before, year);
        }
    }

    let standalone = find_standalone_years(raw);
    if let Some(&(year_start, year)) = standalone.last() {
        let before = clean_separators(&raw[..year_start]);
        if !before.is_empty() {
            return (before, Some(year));
        }
    }

    (clean_separators(raw), None)
}

fn find_standalone_years(s: &str) -> Vec<(usize, i32)> {
    let mut results = Vec::new();
    for m in RE_FOUR_DIGITS.find_iter(s) {
        let before_ok = s[..m.start()]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric());
        let after_ok = s[m.end()..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_alphanumeric());
        if before_ok
            && after_ok
            && let Ok(year) = m.as_str().parse::<i32>()
        {
            results.push((m.start(), year));
        }
    }
    results
}

fn extract_year_from_str(s: &str) -> Option<i32> {
    RE_PAREN_YEAR
        .captures_iter(s)
        .last()
        .and_then(|c| c.get(1))
        .and_then(|m| m.as_str().parse().ok())
        .or_else(|| find_standalone_years(s).last().map(|&(_, y)| y))
}

fn infer_season_from_parents(path: &Path) -> Option<u32> {
    let parent_name = path.parent()?.file_name()?.to_str()?;
    let caps = RE_SEASON_DIR.captures(parent_name.trim())?;
    caps.name("num")?.as_str().parse().ok()
}

fn infer_show_from_parents(path: &Path) -> Option<(String, Option<i32>)> {
    let parent = path.parent()?;
    let parent_name = parent.file_name()?.to_str()?.trim();

    let candidate_dir =
        if RE_SEASON_DIR.is_match(parent_name) || parent_name.eq_ignore_ascii_case("specials") {
            parent.parent()?.file_name()?.to_str()?.trim()
        } else {
            parent_name
        };

    if candidate_dir.is_empty() {
        return None;
    }

    let (title, year) = extract_title_and_year(candidate_dir);
    if title.is_empty() {
        None
    } else {
        Some((title, year))
    }
}

fn clean_separators(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_space = true;
    for ch in raw.chars() {
        let mapped = match ch {
            '.' | '_' => ' ',
            _ => ch,
        };
        if mapped.is_whitespace() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(mapped);
            prev_space = false;
        }
    }

    out.trim()
        .trim_matches(|c: char| {
            matches!(
                c,
                '-' | '–' | '—' | '(' | ')' | '[' | ']' | '{' | '}' | ':' | ','
            )
        })
        .trim()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_movie(
        input: &str,
        title: &str,
        sort_title: &str,
        year: Option<i32>,
        edition: Option<&str>,
        version_tag: Option<&str>,
    ) {
        let parsed = parse_media_path(Path::new(input));
        assert_eq!(
            parsed,
            ParsedMedia::Movie(ParsedMovie {
                title: title.to_owned(),
                sort_title: sort_title.to_owned(),
                year,
                edition: edition.map(str::to_owned),
                version_tag: version_tag.map(str::to_owned),
            }),
            "failed for input: {input}"
        );
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "test helper: one argument per expected field reads best at the call site"
    )]
    fn assert_episode(
        input: &str,
        show_title: &str,
        sort_title: &str,
        year: Option<i32>,
        season: u32,
        episodes: &[u32],
        episode_title: Option<&str>,
        version_tag: Option<&str>,
    ) {
        let parsed = parse_media_path(Path::new(input));
        assert_eq!(
            parsed,
            ParsedMedia::Episode(ParsedEpisode {
                show_title: show_title.to_owned(),
                sort_title: sort_title.to_owned(),
                year,
                season,
                episodes: episodes.to_vec(),
                episode_title: episode_title.map(str::to_owned),
                version_tag: version_tag.map(str::to_owned),
            }),
            "failed for input: {input}"
        );
    }

    fn assert_unrecognized(input: &str) {
        let parsed = parse_media_path(Path::new(input));
        assert_eq!(
            parsed,
            ParsedMedia::Unrecognized,
            "expected Unrecognized for input: {input}"
        );
    }

    // --- Movies (1-12) ---

    #[test]
    fn movie_clean_title_with_year() {
        assert_movie(
            "Inception (2010).mkv",
            "Inception",
            "Inception",
            Some(2010),
            None,
            None,
        );
    }

    #[test]
    fn movie_scene_4k_remux_dv_atmos() {
        assert_movie(
            "Dune.Part.Two.2024.2160p.REMUX.DV.HDR10.TrueHD.Atmos.mkv",
            "Dune Part Two",
            "Dune Part Two",
            Some(2024),
            None,
            Some("4K"),
        );
    }

    #[test]
    fn movie_leading_the_article_sort_title() {
        assert_movie(
            "The.Dark.Knight.2008.1080p.BluRay.x264-GROUP.mkv",
            "The Dark Knight",
            "Dark Knight",
            Some(2008),
            None,
            Some("1080p"),
        );
    }

    #[test]
    fn movie_leading_a_article_sort_title() {
        assert_movie(
            "A Quiet Place (2018) 2160p UHD.mp4",
            "A Quiet Place",
            "Quiet Place",
            Some(2018),
            None,
            Some("4K"),
        );
    }

    #[test]
    fn movie_leading_an_article_sort_title() {
        assert_movie(
            "An American Werewolf in London (1981).mkv",
            "An American Werewolf in London",
            "American Werewolf in London",
            Some(1981),
            None,
            None,
        );
    }

    #[test]
    fn movie_directors_cut_edition() {
        assert_movie(
            "Kingdom.of.Heaven.2005.Director's.Cut.1080p.BluRay.mkv",
            "Kingdom of Heaven",
            "Kingdom of Heaven",
            Some(2005),
            Some("Director's Cut"),
            Some("1080p"),
        );
    }

    #[test]
    fn movie_plex_edition_syntax() {
        assert_movie(
            "Blade Runner (1982) {edition-Final Cut} 4K.mkv",
            "Blade Runner",
            "Blade Runner",
            Some(1982),
            Some("Final Cut"),
            Some("4K"),
        );
    }

    #[test]
    fn movie_extended_edition() {
        assert_movie(
            "The Lord of the Rings The Fellowship of the Ring (2001) Extended 2160p.mkv",
            "The Lord of the Rings The Fellowship of the Ring",
            "Lord of the Rings The Fellowship of the Ring",
            Some(2001),
            Some("Extended"),
            Some("4K"),
        );
    }

    #[test]
    fn movie_imax_edition() {
        assert_movie(
            "Interstellar.2014.IMAX.2160p.UHD.BluRay.REMUX.mkv",
            "Interstellar",
            "Interstellar",
            Some(2014),
            Some("IMAX"),
            Some("4K"),
        );
    }

    #[test]
    fn movie_title_containing_year_number() {
        assert_movie(
            "Blade.Runner.2049.2017.2160p.REMUX.HEVC.mkv",
            "Blade Runner 2049",
            "Blade Runner 2049",
            Some(2017),
            None,
            Some("4K"),
        );
    }

    #[test]
    fn movie_purely_numeric_title_with_year() {
        assert_movie(
            "1917 (2019) 1080p.mkv",
            "1917",
            "1917",
            Some(2019),
            None,
            Some("1080p"),
        );
    }

    #[test]
    fn movie_year_from_parent_folder() {
        assert_movie(
            "Oppenheimer (2023)/Oppenheimer.720p.WEB-DL.mkv",
            "Oppenheimer",
            "Oppenheimer",
            Some(2023),
            None,
            Some("720p"),
        );
    }

    // --- TV Shows & Multi-episode (13-22) ---

    #[test]
    fn tv_standard_sxxexx_with_episode_title() {
        assert_episode(
            "Severance.S01E02.Half.Loop.1080p.ATVP.WEB-DL.mkv",
            "Severance",
            "Severance",
            None,
            1,
            &[2],
            Some("Half Loop"),
            Some("1080p"),
        );
    }

    #[test]
    fn tv_nested_season_dir_multi_episode_concat() {
        assert_episode(
            "The Bear (2022)/Season 01/S01E02E03.mkv",
            "The Bear",
            "Bear",
            Some(2022),
            1,
            &[2, 3],
            None,
            None,
        );
    }

    #[test]
    fn tv_multi_episode_dash_range() {
        assert_episode(
            "Breaking.Bad.S05E14-E16.1080p.BluRay.mkv",
            "Breaking Bad",
            "Breaking Bad",
            None,
            5,
            &[14, 15, 16],
            None,
            Some("1080p"),
        );
    }

    #[test]
    fn tv_multi_episode_short_dash() {
        assert_episode(
            "Lost.S01E01-02.Pilot.720p.mkv",
            "Lost",
            "Lost",
            None,
            1,
            &[1, 2],
            Some("Pilot"),
            Some("720p"),
        );
    }

    #[test]
    fn tv_nxnn_format() {
        assert_episode(
            "The Office 1x02 Diversity Day.mkv",
            "The Office",
            "Office",
            None,
            1,
            &[2],
            Some("Diversity Day"),
            None,
        );
    }

    #[test]
    fn tv_nxnn_multi_episode() {
        assert_episode(
            "Friends.02x12-13.The.One.After.the.Superbowl.1080p.mkv",
            "Friends",
            "Friends",
            None,
            2,
            &[12, 13],
            Some("The One After the Superbowl"),
            Some("1080p"),
        );
    }

    #[test]
    fn tv_show_with_year_in_filename() {
        assert_episode(
            "Doctor.Who.2005.S01E01.Rose.1080p.BluRay.mkv",
            "Doctor Who",
            "Doctor Who",
            Some(2005),
            1,
            &[1],
            Some("Rose"),
            Some("1080p"),
        );
    }

    #[test]
    fn tv_lowercase_sxxexx_in_french_saison_dir() {
        assert_episode(
            "Andor (2022)/Saison 02/s02e04.2160p.DSNP.WEB-DL.mkv",
            "Andor",
            "Andor",
            Some(2022),
            2,
            &[4],
            None,
            Some("4K"),
        );
    }

    #[test]
    fn tv_4k_multi_version_tag() {
        assert_episode(
            "The.Last.of.Us.S01E01.2160p.HMAX.WEB-DL.DV.HDR10.mkv",
            "The Last of Us",
            "Last of Us",
            None,
            1,
            &[1],
            None,
            Some("4K"),
        );
    }

    #[test]
    fn tv_specials_season_zero() {
        assert_episode(
            "Sherlock (2010)/Specials/S00E01.The.Abominable.Bride.1080p.mkv",
            "Sherlock",
            "Sherlock",
            Some(2010),
            0,
            &[1],
            Some("The Abominable Bride"),
            Some("1080p"),
        );
    }

    // --- Anime (23-27) ---

    #[test]
    fn anime_subsplease_standard() {
        assert_episode(
            "[SubsPlease] Frieren - 01 (1080p) [A1B2C3D4].mkv",
            "Frieren",
            "Frieren",
            None,
            1,
            &[1],
            None,
            Some("1080p"),
        );
    }

    #[test]
    fn anime_season_2_v2_revision() {
        assert_episode(
            "[Group] Title S2 - 12v2.mkv",
            "Title",
            "Title",
            None,
            2,
            &[12],
            None,
            None,
        );
    }

    #[test]
    fn anime_erai_raws_season_word() {
        assert_episode(
            "[Erai-raws] Jujutsu Kaisen Season 2 - 05 [1080p][Multiple Subtitle].mkv",
            "Jujutsu Kaisen",
            "Jujutsu Kaisen",
            None,
            2,
            &[5],
            None,
            Some("1080p"),
        );
    }

    #[test]
    fn anime_with_sxxexx_and_group_prefix() {
        assert_episode(
            "[Judas] Attack on Titan - S04E01 [1080p].mkv",
            "Attack on Titan",
            "Attack on Titan",
            None,
            4,
            &[1],
            None,
            Some("1080p"),
        );
    }

    #[test]
    fn anime_season_inferred_from_parent_dir() {
        assert_episode(
            "Vinland Saga/Season 02/[SubsPlease] Vinland Saga - 07 (720p) [9F8E7D6C].mkv",
            "Vinland Saga",
            "Vinland Saga",
            None,
            2,
            &[7],
            None,
            Some("720p"),
        );
    }

    // --- Unrecognized / Sample / Trailer / Garbage (28-36) ---

    #[test]
    fn unrecognized_sample_file() {
        assert_unrecognized("sample.mkv");
    }

    #[test]
    fn unrecognized_movie_sample_suffix() {
        assert_unrecognized("Dune.Part.Two.2024.2160p.REMUX-sample.mkv");
    }

    #[test]
    fn unrecognized_trailer_file() {
        assert_unrecognized("trailer.mp4");
    }

    #[test]
    fn unrecognized_movie_trailer() {
        assert_unrecognized("Oppenheimer.2023.Official.Trailer.1080p.mp4");
    }

    #[test]
    fn unrecognized_inside_extras_dir() {
        assert_unrecognized("Inception (2010)/Extras/Making Of.mkv");
    }

    #[test]
    fn unrecognized_inside_synology_eadir() {
        assert_unrecognized("Movies/@eaDir/Inception (2010).mkv");
    }

    #[test]
    fn unrecognized_anime_creditless_op() {
        assert_unrecognized("[SubsPlease] Frieren - NCOP01 (1080p).mkv");
    }

    #[test]
    fn unrecognized_garbage_hash_and_digits() {
        assert_unrecognized("a1b2c3d4e5f67890.mkv");
        assert_unrecognized("00001.m2ts");
        assert_unrecognized("12345678.mkv");
        assert_unrecognized("DSC_0042.mp4");
        assert_unrecognized("---.mkv");
    }

    #[test]
    fn sort_title_edge_cases() {
        assert_eq!(compute_sort_title("The Matrix"), "Matrix");
        assert_eq!(compute_sort_title("A Clockwork Orange"), "Clockwork Orange");
        assert_eq!(compute_sort_title("An Education"), "Education");
        assert_eq!(compute_sort_title("The"), "The");
        assert_eq!(
            compute_sort_title("There Will Be Blood"),
            "There Will Be Blood"
        );
    }

    #[test]
    fn episode_with_proof_in_title_is_recognized() {
        assert_episode(
            "Silicon Valley (2014) - S01E07 - Proof of Concept (1080p BluRay x265 Silence).mkv",
            "Silicon Valley",
            "Silicon Valley",
            Some(2014),
            1,
            &[7],
            Some("Proof of Concept"),
            Some("1080p"),
        );

        // Proof directory, sample files, and trailers with SxxExx must still be rejected.
        assert_unrecognized("Silicon Valley/Proof/Silicon.Valley.S01E07.proof.mkv");
        assert_unrecognized("Silicon Valley/Sample/Silicon.Valley.S01E07.sample.mkv");
        assert_unrecognized("Silicon.Valley.S01E07.sample.mkv");
        assert_unrecognized("Show.S01E01.Trailer.1080p.mkv");
    }

    #[test]
    fn a_blu_ray_disc_copy_is_named_by_its_folder() {
        assert_movie(
            "Films/Project Hail Mary (2026)/BDMV/STREAM/00055.m2ts",
            "Project Hail Mary",
            "Project Hail Mary",
            Some(2026),
            None,
            None,
        );
        assert_movie(
            "The Matrix (1999)/bdmv/stream/00800.M2TS",
            "The Matrix",
            "Matrix",
            Some(1999),
            None,
            None,
        );
        // A disc copied straight into the library folder has no name to read.
        assert_unrecognized("BDMV/STREAM/00055.m2ts");
        // Other files of a disc folder are still left out.
        assert_unrecognized("The Matrix (1999)/BDMV/BACKUP/STREAM/00800.m2ts");
    }
}
