//! Skippable parts of a video ("Skip Intro", "Skip Credits"): recap, intro, end credits and
//! preview of the next episode.
//!
//! Two sources, in order of trust:
//! 1. The file's own chapters, when their titles say what they are (`Intro`, `Opening`,
//!    `Générique de fin`, `End Credits`…). Read from the headers only, nothing is decoded.
//! 2. An online database of timestamps (TheIntroDB), only for the kinds the chapters did not
//!    give.

use serde::{Deserialize, Serialize};

/// Kind of skippable segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SegmentKind {
    Recap,
    Intro,
    Credits,
    Preview,
}

impl SegmentKind {
    /// Canonical lowercase name, used in the JSON API.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Recap => "recap",
            Self::Intro => "intro",
            Self::Credits => "credits",
            Self::Preview => "preview",
        }
    }

    /// Jellyfin `MediaSegmentType` name.
    #[must_use]
    pub const fn jellyfin_type(self) -> &'static str {
        match self {
            Self::Recap => "Recap",
            Self::Intro => "Intro",
            Self::Credits => "Outro",
            Self::Preview => "Preview",
        }
    }
}

/// Where a segment's timestamps come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SegmentSource {
    /// A titled chapter of the file itself.
    Chapters,
    /// The TheIntroDB online database.
    TheIntroDb,
}

/// One skippable segment, in milliseconds from the start of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaSegment {
    pub kind: SegmentKind,
    pub start_ms: u64,
    pub end_ms: u64,
    pub source: SegmentSource,
}

/// A chapter marker as read from the container (see `caramel-probe`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChapterMark {
    pub start_ms: u64,
    pub end_ms: Option<u64>,
    pub title: Option<String>,
}

/// Shortest segment worth a button: anything shorter is a marker, not a skippable part.
const MIN_SEGMENT_MS: u64 = 5_000;
/// Longest believable intro or recap.
const MAX_INTRO_MS: u64 = 5 * 60_000;
/// Longest believable "next episode" preview.
const MAX_PREVIEW_MS: u64 = 5 * 60_000;

/// Lowercases and strips French/Latin accents so titles compare simply.
fn fold(title: &str) -> String {
    title
        .chars()
        .map(|c| match c {
            'à' | 'â' | 'ä' | 'á' | 'À' | 'Â' | 'Ä' | 'Á' => 'a',
            'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => 'e',
            'î' | 'ï' | 'í' | 'Î' | 'Ï' | 'Í' => 'i',
            'ô' | 'ö' | 'ó' | 'Ô' | 'Ö' | 'Ó' => 'o',
            'ù' | 'û' | 'ü' | 'ú' | 'Ù' | 'Û' | 'Ü' | 'Ú' => 'u',
            'ç' | 'Ç' => 'c',
            '’' => '\'',
            other => other.to_ascii_lowercase(),
        })
        .collect()
}

/// What a chapter title says, before checking where the chapter sits in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TitleHint {
    Kind(SegmentKind),
    /// "Générique" / "Credits" alone: opening or closing depending on position.
    AmbiguousCredits,
}

fn classify_title(title: &str) -> Option<TitleHint> {
    let t = fold(title);
    let t = t.trim();
    let words: Vec<&str> = t
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let has = |needle: &str| t.contains(needle);
    let word = |w: &str| words.contains(&w);

    if has("recap") || has("previously") || has("precedemment") || has("episodes precedents") {
        return Some(TitleHint::Kind(SegmentKind::Recap));
    }
    if has("preview")
        || has("next episode")
        || has("next time")
        || has("prochain episode")
        || has("a suivre")
        || has("prochainement")
    {
        return Some(TitleHint::Kind(SegmentKind::Preview));
    }
    if has("end credit")
        || has("closing credit")
        || has("generique de fin")
        || has("credits de fin")
        || word("outro")
        || word("ending")
        || word("ed")
    {
        return Some(TitleHint::Kind(SegmentKind::Credits));
    }
    if word("intro")
        || has("introduction")
        || word("opening")
        || has("opening credit")
        || has("ouverture")
        || has("generique de debut")
        || has("generique d'ouverture")
        || has("title sequence")
        || has("main title")
        || has("theme song")
        || word("op")
    {
        return Some(TitleHint::Kind(SegmentKind::Intro));
    }
    if word("generique") || word("credits") || word("credit") {
        return Some(TitleHint::AmbiguousCredits);
    }
    None
}

/// Turns titled chapters into skippable segments.
///
/// Only chapters whose title names a known part are used, and only where that part is
/// believable (an intro in the first half and at most 5 min long, credits in the second half…).
/// Adjacent chapters of the same kind are merged. At most one segment per kind.
#[must_use]
pub fn segments_from_chapters(
    chapters: &[ChapterMark],
    duration_ms: Option<u64>,
) -> Vec<MediaSegment> {
    let total = duration_ms
        .filter(|d| *d > 0)
        .or_else(|| chapters.iter().filter_map(|c| c.end_ms).max())
        .unwrap_or(0);
    if total == 0 {
        return Vec::new();
    }

    let mut found: Vec<MediaSegment> = Vec::new();
    for chapter in chapters {
        let Some(hint) = chapter.title.as_deref().and_then(classify_title) else {
            continue;
        };
        let start = chapter.start_ms;
        let end = chapter.end_ms.unwrap_or(total).min(total);
        if end <= start {
            continue;
        }
        let in_first_half = start < total / 2;
        let kind = match hint {
            TitleHint::Kind(kind) => kind,
            TitleHint::AmbiguousCredits if in_first_half => SegmentKind::Intro,
            TitleHint::AmbiguousCredits => SegmentKind::Credits,
        };
        let candidate = MediaSegment {
            kind,
            start_ms: start,
            end_ms: end,
            source: SegmentSource::Chapters,
        };
        // Merge with the previous segment of the same kind when they touch.
        if let Some(prev) = found
            .iter_mut()
            .rev()
            .find(|s| s.kind == kind && s.end_ms.abs_diff(start) <= 1_000)
        {
            prev.end_ms = prev.end_ms.max(end);
            continue;
        }
        found.push(candidate);
    }

    let mut out: Vec<MediaSegment> = Vec::new();
    for seg in found {
        if !is_believable(&seg, total) {
            continue;
        }
        match out.iter_mut().find(|s| s.kind == seg.kind) {
            // Keep the first recap / intro and the last credits / preview.
            Some(existing) if matches!(seg.kind, SegmentKind::Credits | SegmentKind::Preview) => {
                *existing = seg;
            }
            Some(_) => {}
            None => out.push(seg),
        }
    }
    out.sort_by_key(|s| s.start_ms);
    out
}

fn is_believable(seg: &MediaSegment, total: u64) -> bool {
    let len = seg.end_ms.saturating_sub(seg.start_ms);
    if len < MIN_SEGMENT_MS {
        return false;
    }
    match seg.kind {
        SegmentKind::Recap | SegmentKind::Intro => len <= MAX_INTRO_MS && seg.start_ms < total / 2,
        SegmentKind::Credits => seg.start_ms >= total / 2,
        SegmentKind::Preview => len <= MAX_PREVIEW_MS && seg.start_ms >= total / 2,
    }
}

/// Adds the online segments for the kinds the chapters did not give, sorted by start time.
#[must_use]
pub fn merge_segments(chapters: Vec<MediaSegment>, online: Vec<MediaSegment>) -> Vec<MediaSegment> {
    let mut out = chapters;
    for seg in online {
        if !out.iter().any(|s| s.kind == seg.kind) {
            out.push(seg);
        }
    }
    out.sort_by_key(|s| s.start_ms);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ch(start_s: u64, end_s: u64, title: &str) -> ChapterMark {
        ChapterMark {
            start_ms: start_s * 1000,
            end_ms: Some(end_s * 1000),
            title: Some(title.to_owned()),
        }
    }

    #[test]
    fn finds_intro_and_credits_from_english_and_french_titles() {
        let chapters = [
            ch(0, 60, "Previously on"),
            ch(60, 150, "Opening"),
            ch(150, 2400, "Episode"),
            ch(2400, 2580, "Générique de fin"),
            ch(2580, 2640, "Prochain épisode"),
        ];
        let segs = segments_from_chapters(&chapters, Some(2_640_000));
        let kinds: Vec<_> = segs
            .iter()
            .map(|s| (s.kind, s.start_ms, s.end_ms))
            .collect();
        assert_eq!(
            kinds,
            vec![
                (SegmentKind::Recap, 0, 60_000),
                (SegmentKind::Intro, 60_000, 150_000),
                (SegmentKind::Credits, 2_400_000, 2_580_000),
                (SegmentKind::Preview, 2_580_000, 2_640_000),
            ]
        );
        assert!(segs.iter().all(|s| s.source == SegmentSource::Chapters));
    }

    #[test]
    fn bare_generique_depends_on_position() {
        let chapters = [
            ch(0, 40, "Générique"),
            ch(40, 3000, "Chapitre 1"),
            ch(3000, 3300, "Générique"),
        ];
        let segs = segments_from_chapters(&chapters, Some(3_300_000));
        assert_eq!(segs[0].kind, SegmentKind::Intro);
        assert_eq!(segs[1].kind, SegmentKind::Credits);
    }

    #[test]
    fn ignores_plain_numbered_chapters_and_unbelievable_ones() {
        let chapters = [
            ch(0, 600, "Chapter 1"),
            ch(600, 1300, "Intro"),    // 11 min: too long for an intro
            ch(1300, 1302, "Credits"), // 2 s: a marker
            ch(1302, 7000, "Chapter 3"),
        ];
        assert!(segments_from_chapters(&chapters, Some(7_000_000)).is_empty());
    }

    #[test]
    fn words_inside_other_words_do_not_match() {
        assert_eq!(classify_title("Operation Overlord"), None);
        assert_eq!(classify_title("The Wedding"), None);
        assert_eq!(classify_title("Bedtime"), None);
        assert_eq!(
            classify_title("OP"),
            Some(TitleHint::Kind(SegmentKind::Intro))
        );
        assert_eq!(
            classify_title("ED"),
            Some(TitleHint::Kind(SegmentKind::Credits))
        );
    }

    #[test]
    fn merges_adjacent_chapters_and_fills_missing_end() {
        let chapters = [
            ch(10, 50, "Opening part 1"),
            ch(50, 95, "Opening part 2"),
            ch(95, 1500, "Story"),
            ChapterMark {
                start_ms: 1_500_000,
                end_ms: None,
                title: Some("End Credits".into()),
            },
        ];
        let segs = segments_from_chapters(&chapters, Some(1_620_000));
        assert_eq!((segs[0].start_ms, segs[0].end_ms), (10_000, 95_000));
        assert_eq!((segs[1].start_ms, segs[1].end_ms), (1_500_000, 1_620_000));
    }

    #[test]
    fn online_only_fills_missing_kinds() {
        let chapters = vec![MediaSegment {
            kind: SegmentKind::Intro,
            start_ms: 1000,
            end_ms: 60_000,
            source: SegmentSource::Chapters,
        }];
        let online = vec![
            MediaSegment {
                kind: SegmentKind::Intro,
                start_ms: 2000,
                end_ms: 61_000,
                source: SegmentSource::TheIntroDb,
            },
            MediaSegment {
                kind: SegmentKind::Credits,
                start_ms: 3_000_000,
                end_ms: 3_100_000,
                source: SegmentSource::TheIntroDb,
            },
        ];
        let merged = merge_segments(chapters, online);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].source, SegmentSource::Chapters);
        assert_eq!(merged[1].kind, SegmentKind::Credits);
    }
}
