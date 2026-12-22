//! Blu-ray disc folders (`BDMV`, `CAR-179`): which stream file holds the film, and the
//! languages of its tracks.
//!
//! A disc folder holds the film cut into `.m2ts` clips (`BDMV/STREAM`) and playlists
//! (`BDMV/PLAYLIST/*.mpls`) that say which clips play in which order, with the language of
//! each track (a `.m2ts` file has none). The film is the longest playlist; Caramel plays its
//! longest clip, which is the whole film on most discs. A film cut over several clips (more
//! than a minute of it is outside the longest) is read as one file made of its clips (see
//! [`crate::disc_film`]). When they cannot be joined, the longest still plays alone if it holds
//! [`MIN_MAIN_CLIP_SHARE`] of the film; otherwise the disc is reported.
//!
//! The playlist format is the one `libbluray` reads (`src/libbluray/bdnav/mpls_parse.c`):
//! big-endian fields, times on a 45 kHz clock. Every read is bounded: at most
//! [`MAX_PLAYLISTS`] playlists of at most [`MAX_PLAYLIST_BYTES`] each.

use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::disc_film::{DiscFilm, MAX_LEFT_OUT, NotJoined};

/// Playlists read in one disc folder; real discs have a few dozen, some up to a thousand.
pub const MAX_PLAYLISTS: usize = 2_000;
/// Size of one playlist read; real ones are a few KiB.
pub const MAX_PLAYLIST_BYTES: u64 = 1024 * 1024;

/// Ticks per second of the playlist clock.
const CLOCK: u64 = 45_000;

/// One item of a playlist: a part of a clip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayItem {
    /// The clip's five-digit name (`00800` for `STREAM/00800.m2ts`).
    pub clip: String,
    /// Start and end in the clip, 45 kHz ticks.
    pub in_time: u32,
    pub out_time: u32,
    /// Language of the clip's streams, by PID (ISO 639-2, as on the disc).
    pub languages: HashMap<u16, String>,
    /// The clip's video and audio streams: PID, then coding type and format as on the disc.
    pub streams: Vec<(u16, [u8; 2])>,
    /// The clip's subtitle streams: PID and coding type.
    pub subtitles: Vec<(u16, u8)>,
}

impl PlayItem {
    pub(crate) fn ticks(&self) -> u64 {
        u64::from(self.out_time.saturating_sub(self.in_time))
    }
}

/// A parsed `.mpls` playlist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Playlist {
    pub items: Vec<PlayItem>,
}

impl Playlist {
    /// Total length in 45 kHz ticks.
    #[must_use]
    pub fn ticks(&self) -> u64 {
        self.items.iter().map(PlayItem::ticks).sum()
    }

    /// Total length in seconds.
    #[must_use]
    pub fn seconds(&self) -> f64 {
        self.ticks() as f64 / CLOCK as f64
    }

    /// The clip that plays longest in this playlist, with its languages.
    #[must_use]
    pub fn main_clip(&self) -> Option<&PlayItem> {
        let mut per_clip: HashMap<&str, u64> = HashMap::new();
        for item in &self.items {
            *per_clip.entry(item.clip.as_str()).or_default() += item.ticks();
        }
        // The first item of the longest clip, in playlist order on a tie.
        let longest = per_clip.values().copied().max()?;
        self.items
            .iter()
            .find(|i| per_clip[i.clip.as_str()] == longest)
    }
}

/// Big-endian reader over a byte slice; every read past the end is `None`.
struct Bytes<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Bytes<'a> {
    fn at(data: &'a [u8], at: usize) -> Self {
        Self { data, at }
    }

    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(n)?;
        let slice = self.data.get(self.at..end)?;
        self.at = end;
        Some(slice)
    }

    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    fn u16(&mut self) -> Option<u16> {
        self.take(2).map(|b| u16::from_be_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Option<u32> {
        self.take(4)
            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn skip(&mut self, n: usize) -> Option<()> {
        self.take(n).map(|_| ())
    }
}

/// Parses a `.mpls` file; `None` when it is not one or is cut short.
#[must_use]
pub fn parse_playlist(data: &[u8]) -> Option<Playlist> {
    if data.get(..4)? != b"MPLS" {
        return None;
    }
    let mut header = Bytes::at(data, 8);
    let list_start = usize::try_from(header.u32()?).ok()?;
    let mut list = Bytes::at(data, list_start);
    let _length = list.u32()?;
    list.skip(2)?;
    let item_count = list.u16()?;
    let _sub_paths = list.u16()?;
    let mut items = Vec::with_capacity(usize::from(item_count).min(1024));
    for _ in 0..item_count {
        let length = usize::from(list.u16()?);
        let start = list.at;
        // Reads stay inside the length the item declares.
        let end = start.checked_add(length)?;
        let mut item = Bytes::at(data.get(..end)?, start);
        let clip = std::str::from_utf8(item.take(5)?).ok()?.to_owned();
        if !clip.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let _codec = item.take(4)?;
        let flags = item.u16()?;
        let multi_angle = flags & 0x0010 != 0;
        let _stc_id = item.u8()?;
        let in_time = item.u32()?;
        let out_time = item.u32()?;
        item.skip(8)?; // UO mask table
        item.skip(1)?; // random access flag
        item.skip(3)?; // still mode and time
        if multi_angle {
            let angles = item.u8()?;
            item.skip(1)?;
            for _ in 1..angles {
                item.skip(10)?;
            }
        }
        let table = stream_table(&mut item).unwrap_or_default();
        items.push(PlayItem {
            clip,
            in_time,
            out_time,
            languages: table.languages,
            streams: table.streams,
            subtitles: table.subtitles,
        });
        list = Bytes::at(data, end);
    }
    Some(Playlist { items })
}

/// What the STN table of a [`PlayItem`] says of its streams.
#[derive(Default)]
struct StreamTable {
    languages: HashMap<u16, String>,
    streams: Vec<(u16, [u8; 2])>,
    subtitles: Vec<(u16, u8)>,
}

/// The STN table of a play item: the language of its video, audio and subtitle streams
/// taken from the clip itself, by PID, and what its video and audio streams are.
fn stream_table(item: &mut Bytes<'_>) -> Option<StreamTable> {
    let length = usize::from(item.u16()?);
    let end = item.at.checked_add(length)?;
    let mut stn = Bytes::at(item.data.get(..end)?, item.at);
    stn.skip(2)?;
    let video = stn.u8()?;
    let audio = stn.u8()?;
    let pg = stn.u8()?;
    stn.skip(9)?; // IG, secondary audio and video, PiP PG counts, reserved
    let mut table = StreamTable::default();
    let played = u16::from(video) + u16::from(audio);
    for n in 0..played + u16::from(pg) {
        let entry_len = usize::from(stn.u8()?);
        let entry_start = stn.at;
        let mut entry = Bytes::at(stn.data, entry_start);
        // Type 1: a stream of the clip itself; the others belong to sub-paths.
        let pid = (entry.u8()? == 1).then(|| entry.u16()).flatten();
        stn = Bytes::at(stn.data, entry_start.checked_add(entry_len)?);

        let attr_len = usize::from(stn.u8()?);
        let attr_start = stn.at;
        let mut attr = Bytes::at(stn.data, attr_start);
        if n < played
            && let Some(pid) = pid
        {
            let kind = stn.data.get(attr_start..attr_start.checked_add(2)?)?;
            table.streams.push((pid, kind.try_into().ok()?));
        }
        let coding = attr.u8()?;
        if n >= played
            && let Some(pid) = pid
        {
            table.subtitles.push((pid, coding));
        }
        let language = match coding {
            // Audio: format and rate, then the language.
            0x03 | 0x04 | 0x80..=0x86 | 0xA1 | 0xA2 => {
                attr.skip(1)?;
                attr.take(3)
            }
            // Graphic subtitles and menus.
            0x90 | 0x91 => attr.take(3),
            // Text subtitles: character code, then the language.
            0x92 => {
                attr.skip(1)?;
                attr.take(3)
            }
            _ => None,
        };
        if let (Some(pid), Some(code)) = (pid, language)
            && code.iter().all(u8::is_ascii_alphabetic)
        {
            table
                .languages
                .insert(pid, String::from_utf8_lossy(code).to_ascii_lowercase());
        }
        stn = Bytes::at(stn.data, attr_start.checked_add(attr_len)?);
    }
    Some(table)
}

/// Whether `name` is the name of a disc folder (`BDMV`, whatever its case).
#[must_use]
pub fn is_disc_folder_name(name: &std::ffi::OsStr) -> bool {
    name.to_str()
        .is_some_and(|n| n.eq_ignore_ascii_case("BDMV"))
}

/// The child of `dir` whose name is `name`, whatever its case (discs copied from Windows or
/// by some rippers use lower case), under the name it has on disk: on a case-insensitive
/// disk (macOS, Windows) `dir.join(name)` would exist under the wrong case. A symbolic link
/// is never followed: it could point out of the library.
pub(crate) fn child(dir: &Path, name: &str) -> Option<PathBuf> {
    fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| !t.is_symlink()))
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case(name))
        })
}

pub(crate) fn read_bounded(path: &Path, limit: u64) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(limit)
        .read_to_end(&mut data)
        .ok()?;
    Some(data)
}

/// Whether a clip plays three times or more in `playlist`: menus that loop, and the fake
/// playlists some discs add to hide the film. `libbluray` drops these too
/// (`TITLES_FILTER_DUP_CLIP`).
fn repeats_a_clip(playlist: &Playlist) -> bool {
    let mut plays: HashMap<&str, u32> = HashMap::new();
    playlist.items.iter().any(|item| {
        let n = plays.entry(item.clip.as_str()).or_default();
        *n += 1;
        *n >= 3
    })
}

/// The share of the film its longest clip must hold for Caramel to play that clip alone when
/// the others cannot be joined to it. Below it, the disc is refused.
pub const MIN_MAIN_CLIP_SHARE: f64 = 0.9;

/// The film of a disc folder: its longest playlist, and the file to play.
#[derive(Debug, Clone)]
pub struct MainTitle {
    /// File name of the playlist (`00800.mpls`).
    pub playlist: String,
    /// Length of the playlist.
    pub seconds: f64,
    /// The stream file of its longest clip, or the playlist itself when the film is cut over
    /// several ([`Self::joined`]).
    pub path: PathBuf,
    pub joined: Option<DiscFilm>,
    /// Set when the longest clip plays alone although more than a minute of the playlist is in
    /// others: why they cannot be joined.
    pub incomplete: Option<NotJoined>,
    /// Language of the clip's streams, by PID.
    pub languages: HashMap<u16, String>,
}

/// Why a disc folder gives no film.
#[derive(Debug, Clone, PartialEq)]
pub enum NoTitle {
    /// No playlist could be read, or the film's stream file is missing.
    Unreadable,
    /// The film is cut over several stream files (its longest clip holds only `share` of it),
    /// which cannot be read as one.
    Split {
        playlist: String,
        clips: usize,
        share: f64,
        why: NotJoined,
    },
}

/// Finds the film of the `BDMV` folder `bdmv`.
///
/// The film is the longest playlist, as `libbluray` and FFmpeg pick it: playlists are read
/// by file name, at most [`MAX_PLAYLISTS`], those that play a clip three times or more are
/// left out, and on a tie the one with fewer items, then the first name, wins. Only the best
/// playlist so far is kept in memory.
///
/// # Errors
/// [`NoTitle::Split`] when the film is cut over several stream files that cannot be joined,
/// [`NoTitle::Unreadable`] when nothing can be played.
pub fn main_title(bdmv: &Path) -> Result<MainTitle, NoTitle> {
    let dir = child(bdmv, "PLAYLIST").ok_or(NoTitle::Unreadable)?;
    let entries = fs::read_dir(dir).map_err(|_| NoTitle::Unreadable)?;
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("mpls"))
        })
        .collect();
    paths.sort();
    paths.truncate(MAX_PLAYLISTS);

    let mut best: Option<(PathBuf, Playlist)> = None;
    for path in paths {
        let Some(playlist) =
            read_bounded(&path, MAX_PLAYLIST_BYTES).and_then(|d| parse_playlist(&d))
        else {
            continue;
        };
        if playlist.items.is_empty() || repeats_a_clip(&playlist) {
            continue;
        }
        let better = best.as_ref().is_none_or(|(_, b)| {
            playlist.ticks() > b.ticks()
                || (playlist.ticks() == b.ticks() && playlist.items.len() < b.items.len())
        });
        if better {
            best = Some((path, playlist));
        }
    }
    let (path, playlist) = best.ok_or(NoTitle::Unreadable)?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let clip = playlist.main_clip().ok_or(NoTitle::Unreadable)?;
    let clip_ticks: u64 = playlist
        .items
        .iter()
        .filter(|i| i.clip == clip.clip)
        .map(PlayItem::ticks)
        .sum();
    let share = if playlist.ticks() == 0 {
        1.0
    } else {
        clip_ticks as f64 / playlist.ticks() as f64
    };
    let mut incomplete = None;
    if share < MIN_MAIN_CLIP_SHARE || playlist.ticks() - clip_ticks > MAX_LEFT_OUT {
        incomplete = match DiscFilm::of(bdmv, &path, &playlist) {
            // Only logos on both sides of the clip.
            Ok(film) if film.clip_count() == 1 => None,
            Ok(film) => {
                return Ok(MainTitle {
                    seconds: playlist.seconds(),
                    languages: film.languages().clone(),
                    playlist: name,
                    path,
                    joined: Some(film),
                    incomplete: None,
                });
            }
            Err(why) => Some(why),
        };
    }
    if share < MIN_MAIN_CLIP_SHARE
        && let Some(why) = incomplete
    {
        let mut clips: Vec<&str> = playlist.items.iter().map(|i| i.clip.as_str()).collect();
        clips.sort_unstable();
        clips.dedup();
        return Err(NoTitle::Split {
            playlist: name,
            clips: clips.len(),
            share,
            why,
        });
    }
    let stream = child(bdmv, "STREAM").ok_or(NoTitle::Unreadable)?;
    let path = child(&stream, &format!("{}.m2ts", clip.clip)).ok_or(NoTitle::Unreadable)?;
    Ok(MainTitle {
        seconds: playlist.seconds(),
        languages: clip.languages.clone(),
        playlist: name,
        path,
        joined: None,
        incomplete,
    })
}

/// For a stream file inside a disc folder (`…/BDMV/STREAM/00800.m2ts`), the languages the
/// disc gives to its streams, by PID, when it is the film's clip; empty otherwise.
#[must_use]
pub fn clip_languages(clip_path: &Path) -> HashMap<u16, String> {
    let Some(bdmv) = disc_folder_of(clip_path) else {
        return HashMap::new();
    };
    match main_title(bdmv) {
        Ok(title)
            if title.path.file_name().map(|n| n.to_ascii_lowercase())
                == clip_path.file_name().map(|n| n.to_ascii_lowercase()) =>
        {
            title.languages
        }
        _ => HashMap::new(),
    }
}

/// The `BDMV` folder of a stream file at `…/BDMV/STREAM/<clip>.m2ts`, or of a playlist at
/// `…/BDMV/PLAYLIST/<name>.mpls`.
#[must_use]
pub fn disc_folder_of(path: &Path) -> Option<&Path> {
    let folder = path.parent()?;
    let bdmv = folder.parent()?;
    let name = folder.file_name()?.to_str()?;
    let playlist = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("mpls"));
    let expected = if playlist { "PLAYLIST" } else { "STREAM" };
    (name.eq_ignore_ascii_case(expected) && bdmv.file_name().is_some_and(is_disc_folder_name))
        .then_some(bdmv)
}

#[cfg(test)]
#[path = "../tests/support/bluray_disc.rs"]
mod disc;

#[cfg(test)]
mod tests {
    use super::disc::{CLOCK, Item, Stream, playlist, write_disc};
    use super::*;

    const ENG_FRA: &[Stream<'_>] = &[
        (0x1011, 0x24, ""),
        (0x1100, 0x83, "eng"),
        (0x1101, 0x81, "fra"),
        (0x1200, 0x90, "fra"),
    ];

    #[test]
    fn a_playlist_gives_its_items_and_the_languages_of_its_streams() {
        let data = playlist(&[("00800", 0, CLOCK * 60, ENG_FRA)]);
        let parsed = parse_playlist(&data).unwrap();
        assert_eq!(parsed.items.len(), 1);
        assert!((parsed.seconds() - 60.0).abs() < 1e-9);
        let item = &parsed.items[0];
        assert_eq!(item.clip, "00800");
        assert_eq!(item.languages.get(&0x1100).map(String::as_str), Some("eng"));
        assert_eq!(item.languages.get(&0x1101).map(String::as_str), Some("fra"));
        assert_eq!(item.languages.get(&0x1200).map(String::as_str), Some("fra"));
        assert_eq!(item.languages.get(&0x1011), None);
    }

    #[test]
    fn a_cut_or_foreign_file_is_no_playlist() {
        let data = playlist(&[("00800", 0, CLOCK, ENG_FRA)]);
        for len in 0..data.len() {
            // Never a panic; a cut file gives no playlist or one with what it holds.
            let _ = parse_playlist(&data[..len]);
        }
        assert!(parse_playlist(b"HDMV0200....").is_none());
        let mut bad = data;
        bad[52] = b'x'; // in the clip name
        assert!(parse_playlist(&bad).is_none());
    }

    #[test]
    fn the_main_clip_is_the_one_that_plays_longest() {
        let data = playlist(&[
            ("00001", 0, CLOCK * 10, &[]),
            ("00002", 0, CLOCK * 50, &[]),
            ("00001", 0, CLOCK * 20, &[]),
        ]);
        assert_eq!(
            parse_playlist(&data).unwrap().main_clip().unwrap().clip,
            "00002"
        );
    }

    fn one(clip: &'static str, seconds: u32) -> Vec<Item<'static>> {
        vec![(clip, 0, CLOCK * seconds, ENG_FRA)]
    }

    #[test]
    fn the_film_of_a_disc_is_its_longest_playlist() {
        let dir = tempfile::tempdir().unwrap();
        let bdmv = write_disc(
            dir.path(),
            &[
                ("00000.mpls", &one("00010", 30)),
                ("00800.mpls", &one("00055", 5400)),
                ("00001.mpls", &one("00012", 120)),
            ],
            &[],
        );
        fs::write(bdmv.join("PLAYLIST").join("broken.mpls"), b"MPLS0200").unwrap();
        let title = main_title(&bdmv).unwrap();
        assert_eq!(title.playlist, "00800.mpls");
        assert_eq!(title.path, bdmv.join("STREAM").join("00055.m2ts"));
        assert!((title.seconds - 5400.0).abs() < 1e-9);
        assert_eq!(
            title.languages.get(&0x1101).map(String::as_str),
            Some("fra")
        );
        let languages = clip_languages(&title.path);
        assert_eq!(languages.get(&0x1100).map(String::as_str), Some("eng"));
        // Another clip of the disc, or a file outside a disc, has no languages.
        assert!(clip_languages(&bdmv.join("STREAM").join("00010.m2ts")).is_empty());
        assert!(clip_languages(&dir.path().join("film.m2ts")).is_empty());
    }

    #[test]
    fn a_playlist_that_plays_a_clip_three_times_is_no_film() {
        let dir = tempfile::tempdir().unwrap();
        let film = ("00055", 0, CLOCK * 5400, ENG_FRA);
        let decoy = [film, film, film];
        let twice = [
            ("00001", 0, CLOCK * 4000, &[][..]),
            ("00001", 0, CLOCK * 4000, &[]),
        ];
        let bdmv = write_disc(
            dir.path(),
            &[
                ("00100.mpls", &decoy),
                ("00800.mpls", &[film]),
                ("00900.mpls", &twice),
            ],
            &[],
        );
        // Twice is allowed (libbluray too): the 8000 s playlist wins over the 5400 s one.
        let title = main_title(&bdmv).unwrap();
        assert_eq!(title.playlist, "00900.mpls");
        assert_eq!(title.path, bdmv.join("STREAM").join("00001.m2ts"));
        fs::remove_file(bdmv.join("PLAYLIST").join("00900.mpls")).unwrap();
        assert_eq!(main_title(&bdmv).unwrap().playlist, "00800.mpls");
    }

    #[test]
    fn a_film_cut_over_several_clips_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let parts = [
            ("00011", 0, CLOCK * 2000, ENG_FRA),
            ("00012", 0, CLOCK * 2000, ENG_FRA),
            ("00013", 0, CLOCK * 2000, ENG_FRA),
        ];
        // A short extra clip (a studio logo) still plays the main clip alone.
        let logo = [
            ("00001", 0, CLOCK * 20, ENG_FRA),
            ("00055", 0, CLOCK * 5400, ENG_FRA),
        ];
        let bdmv = write_disc(dir.path(), &[("00800.mpls", &logo)], &[]);
        let title = main_title(&bdmv).unwrap();
        assert_eq!(title.path, bdmv.join("STREAM").join("00055.m2ts"));

        fs::write(bdmv.join("PLAYLIST").join("00900.mpls"), playlist(&parts)).unwrap();
        let Err(NoTitle::Split {
            playlist,
            clips,
            share,
            why,
        }) = main_title(&bdmv)
        else {
            panic!("a split film is reported");
        };
        assert_eq!((playlist.as_str(), clips), ("00900.mpls", 3));
        assert_eq!(why, NotJoined::MissingClip);
        assert!((share - 1.0 / 3.0).abs() < 1e-9);
    }

    #[test]
    fn a_disc_whose_film_clip_is_missing_has_no_film() {
        let dir = tempfile::tempdir().unwrap();
        let bdmv = write_disc(dir.path(), &[("00800.mpls", &one("00055", 1))], &[]);
        fs::remove_file(bdmv.join("STREAM").join("00055.m2ts")).unwrap();
        assert_eq!(main_title(&bdmv).unwrap_err(), NoTitle::Unreadable);
        assert_eq!(
            main_title(&dir.path().join("nothing")).unwrap_err(),
            NoTitle::Unreadable
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_stream_folder_is_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let bdmv = write_disc(dir.path(), &[("00800.mpls", &one("00055", 1))], &[]);
        fs::rename(bdmv.join("STREAM"), outside.path().join("STREAM")).unwrap();
        std::os::unix::fs::symlink(outside.path().join("STREAM"), bdmv.join("STREAM")).unwrap();
        assert_eq!(main_title(&bdmv).unwrap_err(), NoTitle::Unreadable);
    }

    #[test]
    fn lower_case_folders_are_read_too() {
        let dir = tempfile::tempdir().unwrap();
        let bdmv = dir.path().join("bdmv");
        fs::create_dir_all(bdmv.join("playlist")).unwrap();
        fs::create_dir_all(bdmv.join("stream")).unwrap();
        fs::write(
            bdmv.join("playlist").join("00800.MPLS"),
            playlist(&one("00055", 1)),
        )
        .unwrap();
        fs::write(bdmv.join("stream").join("00055.M2TS"), b"").unwrap();
        let title = main_title(&bdmv).unwrap();
        assert_eq!(title.path, bdmv.join("stream").join("00055.M2TS"));
        assert_eq!(disc_folder_of(&title.path), Some(bdmv.as_path()));
    }
}
