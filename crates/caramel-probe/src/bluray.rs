//! Blu-ray disc folders (`BDMV`, `CAR-179`): which stream file holds the film, and the
//! languages of its tracks.
//!
//! A disc folder holds the film cut into `.m2ts` clips (`BDMV/STREAM`) and playlists
//! (`BDMV/PLAYLIST/*.mpls`) that say which clips play in which order, with the language of
//! each track (a `.m2ts` file has none). The film is the longest playlist; Caramel plays its
//! longest clip, which is the whole film on most discs.
//!
//! The playlist format is the one `libbluray` reads (`src/libbluray/bdnav/mpls_parse.c`):
//! big-endian fields, times on a 45 kHz clock. Every read is bounded: at most
//! [`MAX_PLAYLISTS`] playlists of at most [`MAX_PLAYLIST_BYTES`] each.

use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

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
}

impl PlayItem {
    fn ticks(&self) -> u64 {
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
        let mut item = Bytes::at(data, start);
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
        let languages = stream_languages(&mut item).unwrap_or_default();
        items.push(PlayItem {
            clip,
            in_time,
            out_time,
            languages,
        });
        list = Bytes::at(data, start.checked_add(length)?);
    }
    Some(Playlist { items })
}

/// The STN table of a play item: the language of its video, audio and subtitle streams
/// taken from the clip itself, by PID.
fn stream_languages(item: &mut Bytes<'_>) -> Option<HashMap<u16, String>> {
    let length = usize::from(item.u16()?);
    let end = item.at.checked_add(length)?;
    let mut stn = Bytes::at(item.data.get(..end)?, item.at);
    stn.skip(2)?;
    let video = stn.u8()?;
    let audio = stn.u8()?;
    let pg = stn.u8()?;
    stn.skip(9)?; // IG, secondary audio and video, PiP PG counts, reserved
    let mut languages = HashMap::new();
    for _ in 0..(u16::from(video) + u16::from(audio) + u16::from(pg)) {
        let entry_len = usize::from(stn.u8()?);
        let entry_start = stn.at;
        let mut entry = Bytes::at(stn.data, entry_start);
        // Type 1: a stream of the clip itself; the others belong to sub-paths.
        let pid = (entry.u8()? == 1).then(|| entry.u16()).flatten();
        stn = Bytes::at(stn.data, entry_start.checked_add(entry_len)?);

        let attr_len = usize::from(stn.u8()?);
        let attr_start = stn.at;
        let mut attr = Bytes::at(stn.data, attr_start);
        let coding = attr.u8()?;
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
            languages.insert(pid, String::from_utf8_lossy(code).to_ascii_lowercase());
        }
        stn = Bytes::at(stn.data, attr_start.checked_add(attr_len)?);
    }
    Some(languages)
}

/// The child of `dir` whose name is `name`, whatever its case (discs copied from Windows or
/// by some rippers use lower case).
fn child(dir: &Path, name: &str) -> Option<PathBuf> {
    let exact = dir.join(name);
    if exact.exists() {
        return Some(exact);
    }
    fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case(name))
        })
}

fn read_bounded(path: &Path) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(MAX_PLAYLIST_BYTES)
        .read_to_end(&mut data)
        .ok()?;
    Some(data)
}

/// The playlists of a `BDMV` folder, by file name, sorted.
fn playlists(bdmv: &Path) -> Vec<(String, Playlist)> {
    let Some(dir) = child(bdmv, "PLAYLIST") else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("mpls"))
        })
        .take(MAX_PLAYLISTS)
        .collect();
    paths.sort();
    paths
        .into_iter()
        .filter_map(|p| {
            let name = p.file_name()?.to_string_lossy().into_owned();
            Some((name, parse_playlist(&read_bounded(&p)?)?))
        })
        .collect()
}

/// The film of a disc folder: the longest playlist (fewer items, then the first name, on a
/// tie), and the stream file of its longest clip.
#[derive(Debug, Clone)]
pub struct MainTitle {
    pub playlist: String,
    pub seconds: f64,
    /// Number of play items: more than one clip means the film is cut over several files.
    pub items: usize,
    pub clip_path: PathBuf,
    pub languages: HashMap<u16, String>,
}

/// Finds the film of the `BDMV` folder `bdmv`; `None` when it has no readable playlist or
/// the clip file is missing.
#[must_use]
pub fn main_title(bdmv: &Path) -> Option<MainTitle> {
    let (name, playlist) = playlists(bdmv).into_iter().reduce(|best, next| {
        let longer = next.1.ticks() > best.1.ticks()
            || (next.1.ticks() == best.1.ticks() && next.1.items.len() < best.1.items.len());
        if longer { next } else { best }
    })?;
    let clip = playlist.main_clip()?;
    let stream = child(bdmv, "STREAM")?;
    let clip_path = child(&stream, &format!("{}.m2ts", clip.clip))?;
    Some(MainTitle {
        seconds: playlist.seconds(),
        items: playlist.items.len(),
        languages: clip.languages.clone(),
        playlist: name,
        clip_path,
    })
}

/// For a stream file inside a disc folder (`…/BDMV/STREAM/00800.m2ts`), the languages its
/// playlists give to its streams, by PID; empty elsewhere.
#[must_use]
pub fn clip_languages(clip_path: &Path) -> HashMap<u16, String> {
    let Some(bdmv) = disc_folder_of(clip_path) else {
        return HashMap::new();
    };
    let Some(clip) = clip_path.file_stem().and_then(|s| s.to_str()) else {
        return HashMap::new();
    };
    // The longest playlist that plays the clip has the languages of the film.
    playlists(bdmv)
        .into_iter()
        .filter(|(_, p)| p.items.iter().any(|i| i.clip == clip))
        .max_by_key(|(_, p)| p.ticks())
        .and_then(|(_, p)| p.items.into_iter().find(|i| i.clip == clip))
        .map(|i| i.languages)
        .unwrap_or_default()
}

/// The `BDMV` folder of a stream file at `…/BDMV/STREAM/<clip>.m2ts`.
#[must_use]
pub fn disc_folder_of(clip_path: &Path) -> Option<&Path> {
    let stream = clip_path.parent()?;
    let bdmv = stream.parent()?;
    let named = |p: &Path, n: &str| {
        p.file_name()
            .and_then(|f| f.to_str())
            .is_some_and(|f| f.eq_ignore_ascii_case(n))
    };
    (named(stream, "STREAM") && named(bdmv, "BDMV")).then_some(bdmv)
}

/// One stream of a written play item: PID, coding type and language.
#[doc(hidden)]
pub type TestStream<'a> = (u16, u8, &'a str);

/// One written play item: clip, start, end and streams.
#[doc(hidden)]
pub type TestItem<'a> = (&'a str, u32, u32, &'a [TestStream<'a>]);

/// Writes a playlist in the layout [`parse_playlist`] reads (tests and fixtures).
#[doc(hidden)]
#[must_use]
pub fn write_playlist(items: &[TestItem<'_>]) -> Vec<u8> {
    let mut list = Vec::new();
    list.extend_from_slice(&[0, 0]);
    list.extend_from_slice(&u16::try_from(items.len()).unwrap_or(u16::MAX).to_be_bytes());
    list.extend_from_slice(&[0, 0]);
    for (clip, in_time, out_time, streams) in items {
        let mut item = Vec::new();
        item.extend_from_slice(clip.as_bytes());
        item.extend_from_slice(b"M2TS");
        item.extend_from_slice(&[0, 1, 0]);
        item.extend_from_slice(&in_time.to_be_bytes());
        item.extend_from_slice(&out_time.to_be_bytes());
        item.extend_from_slice(&[0; 12]);
        let count = |kind: &dyn Fn(u8) -> bool| {
            u8::try_from(streams.iter().filter(|s| kind(s.1)).count()).unwrap_or(u8::MAX)
        };
        let is_video = |c: u8| matches!(c, 0x02 | 0x1B | 0x24 | 0xEA);
        let is_pg = |c: u8| matches!(c, 0x90 | 0x92);
        let mut stn = vec![
            0,
            0,
            count(&is_video),
            count(&|c| !is_video(c) && !is_pg(c)),
            count(&is_pg),
        ];
        stn.extend_from_slice(&[0; 9]);
        let mut ordered: Vec<&(u16, u8, &str)> = streams.iter().collect();
        ordered.sort_by_key(|s| {
            if is_video(s.1) {
                0
            } else if is_pg(s.1) {
                2
            } else {
                1
            }
        });
        for (pid, coding, language) in ordered {
            stn.extend_from_slice(&[9, 1]);
            stn.extend_from_slice(&pid.to_be_bytes());
            stn.extend_from_slice(&[0; 6]);
            let mut attr = vec![*coding];
            if is_video(*coding) {
                attr.push(0x61);
            } else if *coding == 0x90 {
                attr.extend_from_slice(language.as_bytes());
            } else {
                attr.push(0x31);
                attr.extend_from_slice(language.as_bytes());
            }
            stn.push(u8::try_from(attr.len()).unwrap_or(u8::MAX));
            stn.extend(attr);
        }
        item.extend_from_slice(&u16::try_from(stn.len()).unwrap_or(u16::MAX).to_be_bytes());
        item.extend(stn);
        list.extend_from_slice(&u16::try_from(item.len()).unwrap_or(u16::MAX).to_be_bytes());
        list.extend(item);
    }
    let mut out = b"MPLS0200".to_vec();
    out.extend_from_slice(&40_u32.to_be_bytes());
    out.extend_from_slice(&0_u32.to_be_bytes());
    out.extend_from_slice(&0_u32.to_be_bytes());
    out.resize(40, 0);
    out.extend_from_slice(&u32::try_from(list.len()).unwrap_or(u32::MAX).to_be_bytes());
    out.extend(list);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENG_FRA: &[(u16, u8, &str)] = &[
        (0x1011, 0x24, ""),
        (0x1100, 0x83, "eng"),
        (0x1101, 0x81, "fra"),
        (0x1200, 0x90, "fra"),
    ];

    #[test]
    fn a_playlist_gives_its_items_and_the_languages_of_its_streams() {
        let data = write_playlist(&[("00800", 0, 45_000 * 60, ENG_FRA)]);
        let playlist = parse_playlist(&data).unwrap();
        assert_eq!(playlist.items.len(), 1);
        assert!((playlist.seconds() - 60.0).abs() < 1e-9);
        let item = &playlist.items[0];
        assert_eq!(item.clip, "00800");
        assert_eq!(item.languages.get(&0x1100).map(String::as_str), Some("eng"));
        assert_eq!(item.languages.get(&0x1101).map(String::as_str), Some("fra"));
        assert_eq!(item.languages.get(&0x1200).map(String::as_str), Some("fra"));
        assert_eq!(item.languages.get(&0x1011), None);
    }

    #[test]
    fn a_cut_or_foreign_file_is_no_playlist() {
        let data = write_playlist(&[("00800", 0, 45_000, ENG_FRA)]);
        for len in 0..data.len() {
            // Never a panic; a cut file gives no playlist or one with what it holds.
            let _ = parse_playlist(&data[..len]);
        }
        assert!(parse_playlist(b"HDMV0200....").is_none());
        let mut bad = data;
        bad[52] = b'x';
        assert!(parse_playlist(&bad).is_none());
    }

    #[test]
    fn the_main_clip_is_the_one_that_plays_longest() {
        let data = write_playlist(&[
            ("00001", 0, 45_000 * 10, &[]),
            ("00002", 0, 45_000 * 50, &[]),
            ("00001", 0, 45_000 * 20, &[]),
        ]);
        let playlist = parse_playlist(&data).unwrap();
        assert_eq!(playlist.main_clip().unwrap().clip, "00002");
    }

    fn disc(root: &Path, playlists: &[(&str, Vec<u8>)], clips: &[&str]) -> PathBuf {
        let bdmv = root.join("BDMV");
        fs::create_dir_all(bdmv.join("PLAYLIST")).unwrap();
        fs::create_dir_all(bdmv.join("STREAM")).unwrap();
        for (name, data) in playlists {
            fs::write(bdmv.join("PLAYLIST").join(name), data).unwrap();
        }
        for clip in clips {
            fs::write(bdmv.join("STREAM").join(format!("{clip}.m2ts")), b"").unwrap();
        }
        bdmv
    }

    #[test]
    fn the_film_of_a_disc_is_its_longest_playlist() {
        let dir = tempfile::tempdir().unwrap();
        let bdmv = disc(
            dir.path(),
            &[
                (
                    "00000.mpls",
                    write_playlist(&[("00010", 0, 45_000 * 30, &[])]),
                ),
                (
                    "00800.mpls",
                    write_playlist(&[("00055", 0, 45_000 * 5400, ENG_FRA)]),
                ),
                (
                    "00001.mpls",
                    write_playlist(&[("00012", 0, 45_000 * 120, &[])]),
                ),
                ("broken.mpls", b"MPLS0200".to_vec()),
            ],
            &["00010", "00012", "00055"],
        );
        let title = main_title(&bdmv).unwrap();
        assert_eq!(title.playlist, "00800.mpls");
        assert_eq!(title.clip_path, bdmv.join("STREAM").join("00055.m2ts"));
        assert!((title.seconds - 5400.0).abs() < 1e-9);
        assert_eq!(
            title.languages.get(&0x1101).map(String::as_str),
            Some("fra")
        );
        assert_eq!(
            clip_languages(&title.clip_path)
                .get(&0x1100)
                .map(String::as_str),
            Some("eng")
        );
        // A clip that no playlist plays, or a file outside a disc, has no languages.
        assert!(clip_languages(&bdmv.join("STREAM").join("00010x.m2ts")).is_empty());
        assert!(clip_languages(&dir.path().join("film.m2ts")).is_empty());
    }

    #[test]
    fn a_disc_whose_film_clip_is_missing_has_no_film() {
        let dir = tempfile::tempdir().unwrap();
        let bdmv = disc(
            dir.path(),
            &[("00800.mpls", write_playlist(&[("00055", 0, 45_000, &[])]))],
            &[],
        );
        assert!(main_title(&bdmv).is_none());
        assert!(main_title(&dir.path().join("nothing")).is_none());
    }

    #[test]
    fn lower_case_folders_are_read_too() {
        let dir = tempfile::tempdir().unwrap();
        let bdmv = dir.path().join("bdmv");
        fs::create_dir_all(bdmv.join("playlist")).unwrap();
        fs::create_dir_all(bdmv.join("stream")).unwrap();
        fs::write(
            bdmv.join("playlist").join("00800.MPLS"),
            write_playlist(&[("00055", 0, 45_000, &[])]),
        )
        .unwrap();
        fs::write(bdmv.join("stream").join("00055.M2TS"), b"").unwrap();
        let title = main_title(&bdmv).unwrap();
        assert_eq!(title.clip_path, bdmv.join("stream").join("00055.M2TS"));
        assert_eq!(disc_folder_of(&title.clip_path), Some(bdmv.as_path()));
    }
}
