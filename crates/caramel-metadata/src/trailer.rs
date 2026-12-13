//! Trailer of a film or a series, picked among the videos TMDB lists for it (CAR-312).
//!
//! TMDB stores no video itself: each entry points to a YouTube (or Vimeo) video by its key.
//! Caramel keeps only YouTube trailers and teasers, in the metadata language first, then in
//! English, so the web app can play the best one in a small window.

use serde::{Deserialize, Serialize};

/// A trailer the web app can play: a YouTube video id and its title.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TmdbTrailer {
    /// YouTube video id (`watch?v=<key>`), checked to hold only YouTube id characters.
    pub youtube_key: String,
    /// Title TMDB gives the video, e.g. "Official Trailer".
    pub name: String,
    /// Two-letter language of the video (`fr`, `en`…), when TMDB knows it.
    pub language: Option<String>,
}

/// One entry of TMDB's `/movie/{id}/videos` or `/tv/{id}/videos` answer.
#[derive(Debug, Clone, Default, Deserialize)]
pub(crate) struct RawVideo {
    #[serde(default)]
    pub(crate) key: String,
    #[serde(default)]
    pub(crate) site: String,
    #[serde(default, rename = "type")]
    pub(crate) kind: String,
    #[serde(default)]
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) official: bool,
    pub(crate) iso_639_1: Option<String>,
    pub(crate) size: Option<i64>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct RawVideos {
    #[serde(default)]
    pub(crate) results: Vec<RawVideo>,
}

/// A YouTube video id: 11 characters today, letters, digits, `-` and `_` only. Anything else
/// is refused so the key can go into a URL as it is.
fn is_youtube_key(key: &str) -> bool {
    (6..=32).contains(&key.len())
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The trailer to show for `language` (`fr-FR`, `en`…), or `None` when TMDB lists no
/// YouTube trailer or teaser.
///
/// Order: the metadata language, then English, then a video with no language (TMDB is asked
/// for these three only); a trailer before a teaser;
/// an official video before a fan upload; the sharper one; and TMDB's own order last.
pub(crate) fn pick_trailer(videos: Vec<RawVideo>, language: &str) -> Option<TmdbTrailer> {
    let wanted = language
        .split(['-', '_'])
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or("en")
        .to_ascii_lowercase();
    let language_rank = |video: &RawVideo| match video.iso_639_1.as_deref() {
        Some(lang) if lang.eq_ignore_ascii_case(&wanted) => 0,
        Some(lang) if lang.eq_ignore_ascii_case("en") => 1,
        _ => 2,
    };
    let kind_rank = |video: &RawVideo| {
        if video.kind.eq_ignore_ascii_case("Trailer") {
            0
        } else {
            1
        }
    };

    videos
        .into_iter()
        .filter(|v| v.site.eq_ignore_ascii_case("YouTube") && is_youtube_key(&v.key))
        .filter(|v| v.kind.eq_ignore_ascii_case("Trailer") || v.kind.eq_ignore_ascii_case("Teaser"))
        .enumerate()
        .min_by_key(|(index, v)| {
            (
                language_rank(v),
                kind_rank(v),
                !v.official,
                std::cmp::Reverse(v.size.unwrap_or(0)),
                *index,
            )
        })
        .map(|(_, v)| TmdbTrailer {
            youtube_key: v.key,
            name: v.name.trim().to_owned(),
            language: v
                .iso_639_1
                .filter(|l| !l.trim().is_empty())
                .map(|l| l.to_ascii_lowercase()),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn video(key: &str, kind: &str, lang: &str, official: bool, size: i64) -> RawVideo {
        RawVideo {
            key: key.to_owned(),
            site: "YouTube".to_owned(),
            kind: kind.to_owned(),
            name: format!("{kind} {key}"),
            official,
            iso_639_1: Some(lang.to_owned()),
            size: Some(size),
        }
    }

    #[test]
    fn no_video_means_no_trailer() {
        assert_eq!(pick_trailer(Vec::new(), "en-US"), None);
    }

    #[test]
    fn the_trailer_in_the_metadata_language_comes_first() {
        let videos = vec![
            video("enTrailer01", "Trailer", "en", true, 1080),
            video("frTrailer01", "Trailer", "fr", true, 1080),
        ];
        let picked = pick_trailer(videos, "fr-FR").expect("a trailer");
        assert_eq!(picked.youtube_key, "frTrailer01");
        assert_eq!(picked.language.as_deref(), Some("fr"));
    }

    #[test]
    fn english_is_the_fallback_before_other_languages() {
        let videos = vec![
            video("deTrailer01", "Trailer", "de", true, 1080),
            video("enTrailer01", "Trailer", "en", true, 1080),
        ];
        assert_eq!(
            pick_trailer(videos, "fr-FR").map(|t| t.youtube_key),
            Some("enTrailer01".to_owned())
        );
    }

    #[test]
    fn a_trailer_beats_a_teaser_and_an_official_one_beats_a_fan_upload() {
        let videos = vec![
            video("teaser00001", "Teaser", "en", true, 2160),
            video("fanTrailer1", "Trailer", "en", false, 2160),
            video("offTrailer1", "Trailer", "en", true, 720),
        ];
        assert_eq!(
            pick_trailer(videos, "en-US").map(|t| t.youtube_key),
            Some("offTrailer1".to_owned())
        );
    }

    #[test]
    fn a_teaser_is_used_when_there_is_no_trailer() {
        let videos = vec![
            video("clip0000001", "Clip", "en", true, 1080),
            video("teaser00001", "Teaser", "en", true, 1080),
        ];
        assert_eq!(
            pick_trailer(videos, "en").map(|t| t.youtube_key),
            Some("teaser00001".to_owned())
        );
    }

    #[test]
    fn featurettes_clips_and_other_sites_are_ignored() {
        let mut vimeo = video("123456789", "Trailer", "en", true, 1080);
        vimeo.site = "Vimeo".to_owned();
        let videos = vec![
            vimeo,
            video("clip0000001", "Clip", "en", true, 1080),
            video("feat0000001", "Featurette", "en", true, 1080),
        ];
        assert_eq!(pick_trailer(videos, "en"), None);
    }

    #[test]
    fn a_key_that_is_not_a_youtube_id_is_refused() {
        let videos = vec![
            video("abc\"><script>", "Trailer", "en", true, 1080),
            video("a/../b?x=1", "Trailer", "en", true, 1080),
            video("", "Trailer", "en", true, 1080),
        ];
        assert_eq!(pick_trailer(videos, "en"), None);
    }

    #[test]
    fn ties_keep_tmdb_order() {
        let videos = vec![
            video("firstOne001", "Trailer", "en", true, 1080),
            video("secondOne01", "Trailer", "en", true, 1080),
        ];
        assert_eq!(
            pick_trailer(videos, "en").map(|t| t.youtube_key),
            Some("firstOne001".to_owned())
        );
    }
}
