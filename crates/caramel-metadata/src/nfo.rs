//! Kodi / Jellyfin / Plex XML `.nfo` metadata parser.
//!
//! Local `.nfo` files ALWAYS take priority over remote TMDB metadata.
//! Credits parsed from `.nfo` files are always normalized so that
//! [`CreditRole::Director`] and [`CreditRole::Creator`] appear before
//! [`CreditRole::Actor`], regardless of XML element order.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use caramel_core::{CaramelError, CaramelResult, CreditRole, PersonCredit};
use quick_xml::events::Event;
use quick_xml::{Reader, XmlVersion};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Root kind of a Kodi / Jellyfin / Plex `.nfo` document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NfoKind {
    Movie,
    TvShow,
    Episode,
}

/// Credit entry extracted from local `.nfo` or TMDB metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetadataCredit {
    pub person_name: String,
    pub role: CreditRole,
    pub character_name: Option<String>,
    pub profile_path: Option<String>,
    pub display_order: i32,
}

impl MetadataCredit {
    /// Convert this metadata credit into a persistence-ready [`PersonCredit`].
    #[must_use]
    pub fn into_person_credit(self, media_item_id: Uuid) -> PersonCredit {
        PersonCredit {
            id: Uuid::new_v4(),
            media_item_id,
            person_name: self.person_name,
            role: self.role,
            character_name: self.character_name,
            profile_path: self.profile_path,
            display_order: self.display_order,
        }
    }
}

/// Normalize credits so that:
/// 1. [`CreditRole::Director`] and [`CreditRole::Creator`] ALWAYS precede [`CreditRole::Actor`].
/// 2. Relative ordering within each role is preserved via `display_order`.
/// 3. Empty names and case-insensitive duplicates per `(role, person_name)` are removed.
/// 4. Sequential `display_order` values (`0, 1, 2, ...`) are assigned.
#[must_use]
pub fn normalize_credits(credits: Vec<MetadataCredit>) -> Vec<MetadataCredit> {
    let mut indexed: Vec<(usize, MetadataCredit)> = credits
        .into_iter()
        .filter_map(|mut c| {
            let trimmed = c.person_name.trim().to_owned();
            if trimmed.is_empty() {
                return None;
            }
            c.person_name = trimmed;
            c.character_name = c
                .character_name
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty());
            c.profile_path = c
                .profile_path
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty());
            Some(c)
        })
        .enumerate()
        .collect();

    indexed.sort_by(|(idx_a, a), (idx_b, b)| {
        a.role
            .cmp(&b.role)
            .then_with(|| a.display_order.cmp(&b.display_order))
            .then_with(|| idx_a.cmp(idx_b))
    });

    let mut seen: HashSet<(CreditRole, String)> = HashSet::new();
    let mut result = Vec::with_capacity(indexed.len());

    for (_, mut credit) in indexed {
        let key = (credit.role, credit.person_name.to_lowercase());
        if seen.insert(key) {
            credit.display_order = i32::try_from(result.len()).unwrap_or(i32::MAX);
            result.push(credit);
        }
    }

    result
}

/// Metadata extracted from a local `.nfo` XML file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NfoMetadata {
    pub kind: Option<NfoKind>,
    pub title: Option<String>,
    pub original_title: Option<String>,
    pub sort_title: Option<String>,
    pub year: Option<i32>,
    /// Full release date from `<premiered>` / `<releasedate>` / `<aired>`, ISO `YYYY-MM-DD`.
    pub release_date: Option<String>,
    pub season_number: Option<i32>,
    pub episode_number: Option<i32>,
    pub overview: Option<String>,
    pub tagline: Option<String>,
    pub runtime_seconds: Option<i64>,
    pub rating: Option<f64>,
    pub tmdb_id: Option<i64>,
    pub imdb_id: Option<String>,
    pub collection_name: Option<String>,
    pub collection_overview: Option<String>,
    /// `<genre>` entries under the names shared by movies and series (see [`crate::genres`]).
    pub genres: Vec<String>,
    pub credits: Vec<MetadataCredit>,
}

/// Discover the `.nfo` file associated with a movie file.
///
/// Checks `<video_stem>.nfo` first, then `movie.nfo` in the same directory.
#[must_use]
pub fn find_movie_nfo(media_path: &Path) -> Option<PathBuf> {
    let dir = media_path.parent()?;
    if let Some(stem) = media_path.file_stem().and_then(|s| s.to_str()) {
        let specific = dir.join(format!("{stem}.nfo"));
        if specific.is_file() {
            return Some(specific);
        }
    }
    let generic = dir.join("movie.nfo");
    if generic.is_file() {
        return Some(generic);
    }
    None
}

/// Discover the `tvshow.nfo` file inside a TV series directory.
#[must_use]
pub fn find_series_nfo(series_dir: &Path) -> Option<PathBuf> {
    let candidate = series_dir.join("tvshow.nfo");
    if candidate.is_file() {
        Some(candidate)
    } else {
        None
    }
}

/// Discover the `.nfo` file associated with an episode video file (`<episode_stem>.nfo`).
#[must_use]
pub fn find_episode_nfo(episode_path: &Path) -> Option<PathBuf> {
    let dir = episode_path.parent()?;
    let stem = episode_path.file_stem()?.to_str()?;
    let candidate = dir.join(format!("{stem}.nfo"));
    if candidate.is_file() {
        Some(candidate)
    } else {
        None
    }
}

/// Largest `.nfo` read into memory. Real ones are a few kilobytes, long cast lists included.
const MAX_NFO_FILE_BYTES: u64 = 4 * 1024 * 1024;

/// Read and parse a local `.nfo` file from disk.
pub fn parse_nfo_file(path: &Path) -> CaramelResult<NfoMetadata> {
    let content = crate::cache::read_file_capped(path, MAX_NFO_FILE_BYTES)
        .and_then(|bytes| {
            String::from_utf8(bytes)
                .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))
        })
        .map_err(|err| {
            CaramelError::Io(std::io::Error::new(
                err.kind(),
                format!("failed to read NFO file {}: {err}", path.display()),
            ))
        })?;
    parse_nfo_str(&content)
}

#[derive(Default)]
struct PendingActor {
    name: Option<String>,
    role: Option<String>,
    order: Option<i32>,
    thumb: Option<String>,
}

/// Parse Kodi / Jellyfin / Plex XML `.nfo` content.
pub fn parse_nfo_str(xml: &str) -> CaramelResult<NfoMetadata> {
    let trimmed = xml.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return Err(CaramelError::Validation("empty NFO document".to_owned()));
    }

    let mut reader = Reader::from_str(trimmed);
    // Text is not trimmed piece by piece: that would glue the words around an entity
    // (`Sci-Fi &amp; Fantasy` → `Sci-Fi&Fantasy`). Each value is trimmed once, when its tag ends.
    reader.config_mut().trim_text(false);

    let mut meta = NfoMetadata::default();
    let mut plot: Option<String> = None;
    let mut outline: Option<String> = None;
    let mut fallback_year: Option<i32> = None;
    let mut nested_rating: Option<f64> = None;
    let mut nested_rating_is_default = false;
    let mut current_rating_is_default = false;

    let mut path_stack: Vec<String> = Vec::new();
    let mut current_uniqueid_type: Option<String> = None;
    let mut current_actor: Option<PendingActor> = None;
    let mut credits: Vec<MetadataCredit> = Vec::new();
    let mut genres: Vec<String> = Vec::new();
    let mut director_seq: i32 = 0;
    let mut creator_seq: i32 = 0;
    let mut actor_seq: i32 = 0;
    let mut text_buf = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(ref e)) => {
                let tag = e.name().as_ref().to_lowercase();
                if path_stack.is_empty() {
                    meta.kind = match tag.as_str() {
                        "movie" => Some(NfoKind::Movie),
                        "tvshow" => Some(NfoKind::TvShow),
                        "episodedetails" => Some(NfoKind::Episode),
                        _ => None,
                    };
                }

                if tag == "uniqueid" {
                    current_uniqueid_type = extract_attr(e, "type").map(|v| v.to_lowercase());
                } else if tag == "actor" {
                    current_actor = Some(PendingActor::default());
                } else if tag == "rating" && path_stack.last().is_some_and(|p| p == "ratings") {
                    current_rating_is_default =
                        extract_attr(e, "default").is_some_and(|v| v.eq_ignore_ascii_case("true"));
                }

                path_stack.push(tag);
                text_buf.clear();
            }
            Ok(Event::Empty(ref e)) => {
                let tag = e.name().as_ref().to_lowercase();
                if path_stack.is_empty() {
                    meta.kind = match tag.as_str() {
                        "movie" => Some(NfoKind::Movie),
                        "tvshow" => Some(NfoKind::TvShow),
                        "episodedetails" => Some(NfoKind::Episode),
                        _ => None,
                    };
                }
            }
            Ok(Event::Text(e)) => {
                let decoded = e.xml_content(XmlVersion::default());
                text_buf.push_str(&decoded);
            }
            Ok(Event::GeneralRef(e)) => {
                if let Ok(Some(ch)) = e.resolve_char_ref() {
                    text_buf.push(ch);
                } else if let Some(resolved) = quick_xml::escape::resolve_xml_entity(e.as_ref()) {
                    text_buf.push_str(resolved);
                }
            }
            Ok(Event::CData(e)) => {
                text_buf.push_str(e.as_ref());
            }
            Ok(Event::End(ref e)) => {
                let closing = e.name().as_ref().to_lowercase();
                let value = text_buf.trim().to_owned();
                let parent = if path_stack.len() >= 2 {
                    Some(path_stack[path_stack.len() - 2].as_str())
                } else {
                    None
                };

                if !value.is_empty() {
                    match (parent, closing.as_str()) {
                        (Some("actor"), "name") => {
                            if let Some(actor) = current_actor.as_mut() {
                                actor.name = Some(value);
                            }
                        }
                        (Some("actor"), "role") => {
                            if let Some(actor) = current_actor.as_mut() {
                                actor.role = Some(value);
                            }
                        }
                        (Some("actor"), "order") => {
                            if let Some(actor) = current_actor.as_mut() {
                                actor.order = value.parse::<i32>().ok();
                            }
                        }
                        (Some("actor"), "thumb") => {
                            if let Some(actor) = current_actor.as_mut() {
                                actor.thumb = Some(value);
                            }
                        }
                        (Some(root), "genre") if is_root_tag(root) => genres.push(value),
                        (Some("set"), "name") => {
                            if meta.collection_name.is_none() {
                                meta.collection_name = Some(value);
                            }
                        }
                        (Some("set"), "overview") => {
                            if meta.collection_overview.is_none() {
                                meta.collection_overview = Some(value);
                            }
                        }
                        (Some("rating"), "value") => {
                            if let Ok(parsed) = value.parse::<f64>()
                                && (nested_rating.is_none() || current_rating_is_default)
                                && !nested_rating_is_default
                            {
                                nested_rating = Some(parsed);
                                if current_rating_is_default {
                                    nested_rating_is_default = true;
                                }
                            }
                        }
                        (Some(root), tag) if is_root_tag(root) => match tag {
                            "title" => set_if_none(&mut meta.title, value),
                            "originaltitle" => set_if_none(&mut meta.original_title, value),
                            "sorttitle" => set_if_none(&mut meta.sort_title, value),
                            "year" => {
                                if meta.year.is_none() {
                                    meta.year = parse_year(&value);
                                }
                            }
                            "premiered" | "aired" | "releasedate" => {
                                if fallback_year.is_none() {
                                    fallback_year = parse_year(&value);
                                }
                                if meta.release_date.is_none() {
                                    meta.release_date = crate::parse_iso_date(&value);
                                }
                            }
                            "season" => {
                                if meta.season_number.is_none() {
                                    meta.season_number = value.parse::<i32>().ok();
                                }
                            }
                            "episode" => {
                                if meta.episode_number.is_none() {
                                    meta.episode_number = value.parse::<i32>().ok();
                                }
                            }
                            "plot" => set_if_none(&mut plot, value),
                            "outline" => set_if_none(&mut outline, value),
                            "tagline" => set_if_none(&mut meta.tagline, value),
                            "runtime" => {
                                if meta.runtime_seconds.is_none() {
                                    meta.runtime_seconds = parse_runtime_seconds(&value);
                                }
                            }
                            "rating" => {
                                if meta.rating.is_none() {
                                    meta.rating = value.parse::<f64>().ok();
                                }
                            }
                            "tmdbid" => {
                                if meta.tmdb_id.is_none() {
                                    meta.tmdb_id = value.parse::<i64>().ok();
                                }
                            }
                            "imdbid" => set_if_none(&mut meta.imdb_id, value),
                            "id" => {
                                if value.starts_with("tt") && meta.imdb_id.is_none() {
                                    meta.imdb_id = Some(value);
                                }
                            }
                            "uniqueid" => match current_uniqueid_type.as_deref() {
                                Some("tmdb") => {
                                    if meta.tmdb_id.is_none() {
                                        meta.tmdb_id = value.parse::<i64>().ok();
                                    }
                                }
                                Some("imdb") => set_if_none(&mut meta.imdb_id, value),
                                _ => {}
                            },
                            "set" | "collection" => {
                                set_if_none(&mut meta.collection_name, value);
                            }
                            "director" => {
                                for name in split_credit_names(&value) {
                                    credits.push(MetadataCredit {
                                        person_name: name,
                                        role: CreditRole::Director,
                                        character_name: None,
                                        profile_path: None,
                                        display_order: director_seq,
                                    });
                                    director_seq += 1;
                                }
                            }
                            "creator" => {
                                for name in split_credit_names(&value) {
                                    credits.push(MetadataCredit {
                                        person_name: name,
                                        role: CreditRole::Creator,
                                        character_name: None,
                                        profile_path: None,
                                        display_order: creator_seq,
                                    });
                                    creator_seq += 1;
                                }
                            }
                            _ => {}
                        },
                        _ => {}
                    }
                }

                if closing == "actor"
                    && let Some(actor) = current_actor.take()
                    && let Some(name) = actor.name
                {
                    let order = actor.order.unwrap_or(actor_seq);
                    actor_seq += 1;
                    credits.push(MetadataCredit {
                        person_name: name,
                        role: CreditRole::Actor,
                        character_name: actor.role,
                        profile_path: actor.thumb,
                        display_order: order,
                    });
                }

                if closing == "uniqueid" {
                    current_uniqueid_type = None;
                }
                if closing == "rating" {
                    current_rating_is_default = false;
                }

                path_stack.pop();
                text_buf.clear();
            }
            Ok(Event::Eof) => break,
            Err(err) => {
                return Err(CaramelError::Validation(format!(
                    "malformed NFO XML at position {}: {err}",
                    reader.error_position()
                )));
            }
            _ => {}
        }
    }

    if meta.year.is_none() {
        meta.year = fallback_year;
    }
    if meta.overview.is_none() {
        meta.overview = plot.or(outline);
    }
    if meta.rating.is_none() {
        meta.rating = nested_rating;
    }
    meta.credits = normalize_credits(credits);
    meta.genres = crate::genres::genres_from_names(genres);

    Ok(meta)
}

fn is_root_tag(tag: &str) -> bool {
    matches!(tag, "movie" | "tvshow" | "episodedetails")
}

fn set_if_none(slot: &mut Option<String>, value: String) {
    if slot.is_none() {
        *slot = Some(value);
    }
}

fn extract_attr(e: &quick_xml::events::BytesStart<'_>, key: &str) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|attr| attr.key.as_ref().eq_ignore_ascii_case(key))
        .and_then(|attr| attr.normalized_value(XmlVersion::default()).ok())
        .map(|v| v.into_owned())
}

fn parse_year(raw: &str) -> Option<i32> {
    let trimmed = raw.trim();
    if trimmed.len() >= 4 {
        trimmed[..4]
            .parse::<i32>()
            .ok()
            .filter(|y| (1880..=2200).contains(y))
    } else {
        None
    }
}

fn parse_runtime_seconds(raw: &str) -> Option<i64> {
    let digits: String = raw
        .trim()
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    let minutes = digits.parse::<i64>().ok()?;
    if minutes > 0 {
        Some(minutes * 60)
    } else {
        None
    }
}

fn split_credit_names(raw: &str) -> Vec<String> {
    raw.split([',', '/'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

#[cfg(test)]
mod file_limit_tests {
    use super::*;

    #[test]
    fn an_oversized_nfo_file_is_refused_without_being_parsed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("movie.nfo");
        let padding = " ".repeat(MAX_NFO_FILE_BYTES as usize);
        std::fs::write(&path, format!("<movie><title>Big</title></movie>{padding}"))
            .expect("write");
        assert!(parse_nfo_file(&path).is_err());

        std::fs::write(&path, "<movie><title>Small</title></movie>").expect("write");
        assert_eq!(
            parse_nfo_file(&path).expect("small nfo").title.as_deref(),
            Some("Small")
        );
    }
}
