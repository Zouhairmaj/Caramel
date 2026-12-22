//! Subtitle files stored next to a video (`Movie.en.srt`, `Movie.fr.ass`, `Subs/English.srt`).
//!
//! The scanner lists them as subtitle tracks of the video, so the web player can show them
//! without remuxing. Matching rules, for a video `D/Movie.mp4`:
//!
//! - `D/Movie*.srt` (`Movie.srt`, `Movie.en.srt`, `Movie.eng.forced.srt`), and the same
//!   for `.vtt`, `.ass` and `.ssa`;
//! - every subtitle file in `D/` and in `D/Subs/` (or `Subtitles/`, `Sub/`) when `D` holds
//!   only this video, as release folders do;
//! - `D/Subs/Movie*.srt` and every file in `D/Subs/Movie/` (episode packs).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use caramel_core::{MediaTrack, TrackKind};
use uuid::Uuid;

/// Subtitle file extensions read by the web player.
const SUBTITLE_EXTENSIONS: &[&str] = &["srt", "vtt", "ass", "ssa"];

/// Folder names that hold a release's subtitle files.
const SUBTITLE_DIRS: &[&str] = &["subs", "subtitles", "sub", "subtitle"];

/// `stream_index` of the first external subtitle, after every stream of the container.
pub const EXTERNAL_SUBTITLE_STREAM_INDEX: i32 = 10_000;

/// Most subtitle files kept for one video. A real release ships a few dozen
/// at most; a folder holding thousands of them would otherwise turn into
/// thousands of rows and reads for a single title.
const MAX_SUBTITLES_PER_VIDEO: usize = 256;

/// Returns `true` for a subtitle file the scanner lists next to videos.
#[must_use]
pub fn is_subtitle_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| SUBTITLE_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
}

fn is_subtitle_dir(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| SUBTITLE_DIRS.contains(&n.to_ascii_lowercase().as_str()))
}

fn lower_stem(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

fn lower_name(path: &Path) -> String {
    path.file_name()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// Where a subtitle file sits relative to the folder of the videos it may belong to.
#[derive(Debug, Default)]
struct DirSubtitles {
    /// Files directly in the video folder.
    same_dir: Vec<PathBuf>,
    /// Files in `Subs/`.
    subs_dir: Vec<PathBuf>,
    /// Files in `Subs/<name>/`, keyed by the lowercased `<name>`.
    named_dirs: HashMap<String, Vec<PathBuf>>,
}

/// Subtitle files of a library, grouped by the folder of the videos they may belong to.
#[derive(Debug, Default)]
pub struct SubtitleIndex {
    dirs: HashMap<PathBuf, DirSubtitles>,
}

impl SubtitleIndex {
    /// Indexes `subtitles` (paths of subtitle files found by the library walk).
    #[must_use]
    pub fn new(subtitles: Vec<PathBuf>) -> Self {
        let mut dirs: HashMap<PathBuf, DirSubtitles> = HashMap::new();
        for path in subtitles {
            let Some(parent) = path.parent().map(Path::to_path_buf) else {
                continue;
            };
            let grandparent = parent.parent().map(Path::to_path_buf);
            let great = grandparent
                .as_deref()
                .and_then(Path::parent)
                .map(Path::to_path_buf);
            // A file is indexed under each folder it may belong to; the video side decides.
            if is_subtitle_dir(&parent)
                && let Some(gp) = &grandparent
            {
                dirs.entry(gp.clone())
                    .or_default()
                    .subs_dir
                    .push(path.clone());
            }
            if let (Some(gp), Some(great)) = (&grandparent, great)
                && is_subtitle_dir(gp)
            {
                dirs.entry(great)
                    .or_default()
                    .named_dirs
                    .entry(lower_name(&parent))
                    .or_default()
                    .push(path.clone());
            }
            dirs.entry(parent).or_default().same_dir.push(path);
        }
        Self { dirs }
    }

    /// Subtitle files that belong to `video`, sorted by path. `dir_video_stems` holds the
    /// lowercased stems of every video in the video's folder (this one included).
    ///
    /// When several stems prefix a subtitle name (`Movie` and `Movie.Part2`), only the
    /// longest one gets it.
    #[must_use]
    pub fn for_video(&self, video: &Path, dir_video_stems: &[String]) -> Vec<PathBuf> {
        let Some(dir) = video.parent() else {
            return Vec::new();
        };
        let Some(entry) = self.dirs.get(dir) else {
            return Vec::new();
        };
        let stem = lower_stem(video);
        let alone = dir_video_stems.len() <= 1;
        let prefixes = |name: &str, s: &str| {
            name.strip_prefix(s)
                .is_some_and(|rest| rest.starts_with('.'))
        };
        let belongs = |p: &PathBuf| {
            let name = lower_name(p);
            prefixes(&name, &stem)
                && !dir_video_stems
                    .iter()
                    .any(|other| other.len() > stem.len() && prefixes(&name, other))
        };

        let mut out: Vec<PathBuf> = entry
            .same_dir
            .iter()
            .chain(&entry.subs_dir)
            .filter(|p| alone || belongs(p))
            // Videos whose names differ only by case share a stem, and each would get its
            // own copy of every subtitle of the folder: no video keeps more than this.
            .take(MAX_SUBTITLES_PER_VIDEO)
            .cloned()
            .collect();
        if let Some(named) = entry.named_dirs.get(&stem) {
            out.extend(named.iter().take(MAX_SUBTITLES_PER_VIDEO).cloned());
        }
        out.sort();
        out.dedup();
        out.truncate(MAX_SUBTITLES_PER_VIDEO);
        out
    }
}

/// Lowercased file stem, as [`SubtitleIndex::for_video`] expects for `dir_video_stems`.
#[must_use]
pub fn video_stem_key(video: &Path) -> String {
    lower_stem(video)
}

/// Builds the subtitle tracks of `media_file_id` for `files` (from [`SubtitleIndex::for_video`]).
#[must_use]
pub fn external_subtitle_tracks(
    media_file_id: Uuid,
    video: &Path,
    files: &[PathBuf],
) -> Vec<MediaTrack> {
    let stem = lower_stem(video);
    files
        .iter()
        .zip(EXTERNAL_SUBTITLE_STREAM_INDEX..)
        .map(|(path, stream_index)| {
            let label = parse_subtitle_name(&stem, path);
            let codec = match path
                .extension()
                .and_then(|e| e.to_str())
                .map(str::to_ascii_lowercase)
                .as_deref()
            {
                Some("vtt") => "webvtt",
                Some("ass") => "ass",
                Some("ssa") => "ssa",
                _ => "srt",
            };
            MediaTrack {
                id: Uuid::new_v4(),
                media_file_id,
                stream_index,
                kind: TrackKind::Subtitle,
                codec: codec.to_owned(),
                language: label.language,
                title: label.title,
                is_default: label.is_default,
                is_forced: label.is_forced,
                width: None,
                height: None,
                hdr_format: None,
                dv_profile: None,
                channels: None,
                bitrate_bps: None,
                atmos: false,
                external_path: Some(path.to_string_lossy().into_owned()),
            }
        })
        .collect()
}

/// Language, title and flags read from a subtitle file name.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct SubtitleLabel {
    /// ISO 639-2/T code (`eng`, `fra`), `None` when the name does not say.
    pub language: Option<String>,
    pub title: Option<String>,
    pub is_forced: bool,
    pub is_default: bool,
}

/// `text` without its leading `prefix_lower` (compared lowercased, char by char, so a letter
/// whose lowercase form has another byte length does not shift the cut).
fn strip_prefix_ignoring_case<'a>(text: &'a str, prefix_lower: &str) -> Option<&'a str> {
    if prefix_lower.is_empty() {
        return None;
    }
    let mut consumed = 0usize;
    for (index, ch) in text.char_indices() {
        if consumed == prefix_lower.len() {
            return Some(&text[index..]);
        }
        let lower: String = ch.to_lowercase().collect();
        if !prefix_lower[consumed..].starts_with(&lower) {
            return None;
        }
        consumed += lower.len();
    }
    (consumed == prefix_lower.len()).then_some("")
}

const FORCED_WORDS: &[&str] = &["forced", "force", "forcé", "forces", "forcés"];
const DEFAULT_WORDS: &[&str] = &["default"];
const SDH_WORDS: &[&str] = &["sdh", "cc", "hi"];

/// Reads `Movie.eng.forced.srt`, `English Forced.eng.srt`, `2_French.srt`…
#[must_use]
pub fn parse_subtitle_name(video_stem_lower: &str, path: &Path) -> SubtitleLabel {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let rest = strip_prefix_ignoring_case(&stem, video_stem_lower).unwrap_or(&stem);

    let mut label = SubtitleLabel::default();
    let mut title_parts: Vec<String> = Vec::new();
    for segment in rest.split('.').map(str::trim).filter(|s| !s.is_empty()) {
        let lower = segment.to_lowercase();
        if FORCED_WORDS.contains(&lower.as_str()) {
            label.is_forced = true;
        } else if DEFAULT_WORDS.contains(&lower.as_str()) {
            label.is_default = true;
        } else if let Some(code) = language_code(&lower).filter(|_| lower.len() <= 3) {
            label.language.get_or_insert_with(|| code.to_owned());
        } else {
            title_parts.push(segment.replace('_', " "));
        }
    }

    let title = title_parts.join(" ").trim().to_owned();
    // Words of the title can still name the language or flags ("English Forced").
    let mut informative = false;
    for word in title
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
    {
        let lower = word.to_lowercase();
        if FORCED_WORDS.contains(&lower.as_str()) {
            label.is_forced = true;
        } else if let Some(code) = language_code(&lower).filter(|_| lower.len() > 3) {
            label.language.get_or_insert_with(|| code.to_owned());
        } else if !SDH_WORDS.contains(&lower.as_str()) && lower.parse::<u32>().is_err() {
            informative = true;
        }
    }
    label.title = informative.then_some(title);
    label
}

/// ISO 639-2/T code of a language tag as tracks and subtitle services write it: `fr`, `fre`,
/// `fra` and `fr-FR` all give `fra`. `None` for a language Caramel does not know.
#[must_use]
pub fn language_of_tag(tag: &str) -> Option<&'static str> {
    let lower = tag.trim().to_lowercase();
    match lower.split(['-', '_']).next().unwrap_or_default() {
        // Left out of file names, where `hi` means "hearing impaired".
        "hi" => Some("hin"),
        "nb" | "nob" | "nn" | "nno" => Some("nor"),
        main => language_code(main),
    }
}

/// ISO 639-2/T code for a language code or English/French/native language name.
fn language_code(word: &str) -> Option<&'static str> {
    const LANGUAGES: &[(&str, &[&str])] = &[
        ("eng", &["en", "eng", "english", "anglais"]),
        (
            "fra",
            &["fr", "fre", "fra", "french", "français", "francais"],
        ),
        (
            "spa",
            &["es", "spa", "spanish", "español", "espanol", "espagnol"],
        ),
        (
            "deu",
            &["de", "ger", "deu", "german", "deutsch", "allemand"],
        ),
        ("ita", &["it", "ita", "italian", "italiano", "italien"]),
        (
            "por",
            &["pt", "por", "portuguese", "português", "portugais"],
        ),
        ("nld", &["nl", "dut", "nld", "dutch", "nederlands"]),
        ("ara", &["ar", "ara", "arabic", "arabe"]),
        ("jpn", &["ja", "jpn", "japanese", "japonais"]),
        ("zho", &["zh", "chi", "zho", "chinese", "chinois"]),
        ("kor", &["ko", "kor", "korean", "coréen"]),
        ("rus", &["ru", "rus", "russian", "russe"]),
        ("pol", &["pl", "pol", "polish", "polonais"]),
        ("tur", &["tr", "tur", "turkish", "turc"]),
        ("swe", &["sv", "swe", "swedish", "suédois"]),
        ("dan", &["da", "dan", "danish", "danois"]),
        ("nor", &["no", "nor", "norwegian", "norvégien"]),
        ("fin", &["fi", "fin", "finnish", "finnois"]),
        ("ell", &["el", "gre", "ell", "greek", "grec"]),
        ("heb", &["he", "heb", "hebrew", "hébreu"]),
        ("hin", &["hin", "hindi"]),
        ("fas", &["fa", "per", "fas", "persian", "farsi", "persan"]),
        ("vie", &["vi", "vie", "vietnamese", "vietnamien"]),
        ("ind", &["id", "ind", "indonesian", "indonésien"]),
        ("ron", &["ro", "rum", "ron", "romanian", "roumain"]),
        ("ces", &["cs", "cze", "ces", "czech", "tchèque"]),
        ("hun", &["hu", "hun", "hungarian", "hongrois"]),
        ("ukr", &["uk", "ukr", "ukrainian", "ukrainien"]),
        ("tha", &["th", "tha", "thai", "thaï"]),
    ];
    LANGUAGES
        .iter()
        .find(|(_, names)| names.contains(&word))
        .map(|(code, _)| *code)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    #[test]
    fn a_language_is_the_same_however_it_is_written() {
        for tag in ["fr", "fre", "fra", "FR", "fr-FR", "fr_CA"] {
            assert_eq!(language_of_tag(tag), Some("fra"), "{tag}");
        }
        assert_eq!(language_of_tag("hi"), Some("hin"));
        assert_eq!(language_of_tag("nob"), Some("nor"));
        assert_eq!(language_of_tag("fa"), Some("fas"));
        assert_eq!(language_of_tag("und"), None);
        assert_eq!(language_of_tag(""), None);
    }

    #[test]
    fn matches_release_folder_and_subs_dir() {
        let dir = "/lib/One Piece Film Gold (2016) [YTS.MX]";
        let video = p(&format!("{dir}/One.Piece.Film.Gold.2016.mp4"));
        let index = SubtitleIndex::new(vec![
            p(&format!("{dir}/One.Piece.Film.Gold.2016.srt")),
            p(&format!("{dir}/Subs/English Forced.eng.srt")),
            p(&format!(
                "{dir}/Subs/English Forced for English Dub.eng.srt"
            )),
            p("/lib/Other/Other.srt"),
        ]);
        let found = index.for_video(&video, &[video_stem_key(&video)]);
        assert_eq!(
            found,
            vec![
                p(&format!("{dir}/One.Piece.Film.Gold.2016.srt")),
                p(&format!(
                    "{dir}/Subs/English Forced for English Dub.eng.srt"
                )),
                p(&format!("{dir}/Subs/English Forced.eng.srt")),
            ]
        );
    }

    #[test]
    fn a_folder_full_of_subtitles_gives_a_bounded_list() {
        let video = p("/lib/Film/Film.mkv");
        let subtitles = (0..MAX_SUBTITLES_PER_VIDEO * 4)
            .map(|n| p(&format!("/lib/Film/Subs/{n:05}.srt")))
            .collect();
        let index = SubtitleIndex::new(subtitles);
        let found = index.for_video(&video, &[video_stem_key(&video)]);
        assert_eq!(found.len(), MAX_SUBTITLES_PER_VIDEO);
    }

    #[test]
    fn only_name_matches_when_folder_has_several_videos() {
        let index = SubtitleIndex::new(vec![
            p("/tv/S01/Show.S01E01.en.srt"),
            p("/tv/S01/Show.S01E02.en.srt"),
            p("/tv/S01/Subs/Show.S01E02/2_English.srt"),
            p("/tv/S01/Subs/random.srt"),
            p("/tv/S01/Show.S01E010.srt"),
        ]);
        let stems = vec!["show.s01e01".to_owned(), "show.s01e02".to_owned()];
        assert_eq!(
            index.for_video(Path::new("/tv/S01/Show.S01E01.mkv"), &stems),
            vec![p("/tv/S01/Show.S01E01.en.srt")]
        );
        assert_eq!(
            index.for_video(Path::new("/tv/S01/Show.S01E02.mkv"), &stems),
            vec![
                p("/tv/S01/Show.S01E02.en.srt"),
                p("/tv/S01/Subs/Show.S01E02/2_English.srt"),
            ]
        );
    }

    #[test]
    fn longest_video_name_wins_and_case_folding_keeps_the_cut() {
        let index = SubtitleIndex::new(vec![p("/m/Movie.Part2.en.srt"), p("/m/Movie.fr.srt")]);
        let stems = vec!["movie".to_owned(), "movie.part2".to_owned()];
        assert_eq!(
            index.for_video(Path::new("/m/Movie.mkv"), &stems),
            vec![p("/m/Movie.fr.srt")]
        );
        assert_eq!(
            index.for_video(Path::new("/m/Movie.Part2.mkv"), &stems),
            vec![p("/m/Movie.Part2.en.srt")]
        );
        // `İ` lowercases to two chars (3 bytes instead of 2).
        let stem = "İstanbul".to_lowercase();
        let label = parse_subtitle_name(&stem, Path::new("İstanbul.fr.forced.srt"));
        assert_eq!(label.language.as_deref(), Some("fra"));
        assert!(label.is_forced);
    }

    #[test]
    fn reads_language_title_and_flags_from_names() {
        let stem = "movie.2016";
        let label = |name: &str| parse_subtitle_name(stem, Path::new(name));
        assert_eq!(
            label("Movie.2016.fr.forced.srt"),
            SubtitleLabel {
                language: Some("fra".into()),
                title: None,
                is_forced: true,
                is_default: false,
            }
        );
        assert_eq!(
            label("English Forced.eng.srt"),
            SubtitleLabel {
                language: Some("eng".into()),
                title: None,
                is_forced: true,
                is_default: false,
            }
        );
        assert_eq!(
            label("English Forced for English Dub.eng.srt"),
            SubtitleLabel {
                language: Some("eng".into()),
                title: Some("English Forced for English Dub".into()),
                is_forced: true,
                is_default: false,
            }
        );
        assert_eq!(label("2_French.srt").language.as_deref(), Some("fra"));
        assert_eq!(label("2_French.srt").title, None);
        assert_eq!(label("Movie.2016.srt"), SubtitleLabel::default());
        assert!(label("Movie.2016.en.sdh.default.vtt").is_default);
    }

    #[test]
    fn builds_tracks_after_container_streams() {
        let file_id = Uuid::new_v4();
        let tracks = external_subtitle_tracks(
            file_id,
            Path::new("/m/Movie.mkv"),
            &[
                p("/m/Movie.en.srt"),
                p("/m/Movie.fr.vtt"),
                p("/m/Movie.ja.ass"),
                p("/m/Movie.de.SSA"),
            ],
        );
        assert_eq!(tracks.len(), 4);
        assert_eq!(tracks[2].codec, "ass");
        assert_eq!(tracks[2].language.as_deref(), Some("jpn"));
        assert_eq!(tracks[3].codec, "ssa");
        assert!(is_subtitle_file(Path::new("/m/Movie.ja.ass")));
        assert!(is_subtitle_file(Path::new("/m/Movie.SSA")));
        assert!(!is_subtitle_file(Path::new("/m/Movie.idx")));
        assert_eq!(tracks[0].stream_index, EXTERNAL_SUBTITLE_STREAM_INDEX);
        assert_eq!(tracks[0].codec, "srt");
        assert_eq!(tracks[1].codec, "webvtt");
        assert_eq!(tracks[1].language.as_deref(), Some("fra"));
        assert_eq!(tracks[1].external_path.as_deref(), Some("/m/Movie.fr.vtt"));
        assert!(tracks.iter().all(|t| t.media_file_id == file_id));
    }
}
