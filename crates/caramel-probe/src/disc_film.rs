//! A Blu-ray film cut over several stream files, read as one file (`CAR-380`).
//!
//! Some discs cut the film into clips (seamless branching: the theatrical and the extended
//! versions share most of theirs) that a playlist plays one after the other. The path of such
//! a film in the library is its playlist (`BDMV/PLAYLIST/00800.mpls`), and [`MediaReader`]
//! opens it as one `.m2ts` file: the bytes of the clips, end to end.
//!
//! Each clip has its own clock, so the reader moves the times written in the packets (PCR, PTS
//! and DTS) of every clip to where the playlist plays it. The packets keep their size and
//! place: the bytes at an offset are the same wherever a read starts, and everything that
//! reads a `.m2ts` file (probe, HLS remux, subtitles, Direct Play by byte ranges) works as is.
//!
//! Whole clips only: a playlist that plays a part of a clip is refused.
//!
//! The clips may also be parts of a disc image (`CAR-106`, see [`crate::disc_image`]): the path
//! of the film is then the image's (`Film (2021).iso`), even when it is a single clip.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use crate::ProbedTrack;
use crate::bluray::{self, Disc, PlayItem, Playlist};
use crate::disc_image::{film_of_image, is_disc_image};
use crate::ts::{self, PTS_MASK, Program, ProgramTrack};
use crate::udf::{Extent, read_extents};
use caramel_core::TrackKind;

/// A `.m2ts` packet: four bytes of arrival time, then a transport stream packet.
const STRIDE: usize = 192;
const PREFIX: usize = 4;
/// Packets read at a time from a clip.
const BLOCK: usize = STRIDE * 341;
/// Most items of a playlist that are joined.
const MAX_ITEMS: usize = 1_000;
/// Clip information files are a few KiB, up to a few hundred with their seek points; what is
/// read here is near the start.
const MAX_CLIP_INFO_BYTES: u64 = 64 * 1024;

/// How much of a clip its item may leave out where another clip follows or comes before
/// (45 kHz ticks, a quarter of a second): those pictures are still in the file, on top of the
/// other clip's.
const JOIN_TOLERANCE: u32 = 45_000 / 4;
/// The same at the very start and end of the film (10 s), where they only play in addition.
const EDGE_TOLERANCE: u32 = 45_000 * 10;
/// The longest that items with other streams may play, before the film and after it, and be
/// left out: a studio logo or a warning, not a part of the film (one minute).
pub(crate) const MAX_LEFT_OUT: u64 = 45_000 * 60;
/// Most subtitle streams listed.
const MAX_SUBTITLES: usize = 64;

/// A stream file of a disc: the whole of a file, or parts of an image.
pub(crate) struct ClipFile {
    pub path: PathBuf,
    pub modified: Option<SystemTime>,
    pub extents: Vec<Extent>,
}

impl ClipFile {
    fn len(&self) -> u64 {
        self.extents.last().map_or(0, |e| e.start + e.len)
    }
}

/// One clip of a [`DiscFilm`].
#[derive(Debug, Clone, PartialEq, Eq)]
struct Clip {
    path: PathBuf,
    /// Where its bytes are in the file at `path`.
    extents: Vec<Extent>,
    /// Where its bytes start in the joined file, and how many it has (whole packets).
    start: u64,
    len: u64,
    /// Added to its times, modulo 2^33 (90 kHz).
    shift: u64,
}

/// The clips of a playlist, as one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscFilm {
    clips: Vec<Clip>,
    len: u64,
    modified: Option<SystemTime>,
    /// Language of its streams, by PID.
    languages: HashMap<u16, String>,
    /// Subtitle streams of all its clips: PID and coding type.
    subtitles: Vec<(u16, u8)>,
    /// See [`Self::incomplete`].
    incomplete: Option<NotJoined>,
}

/// Why a playlist cannot be read as one file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotJoined {
    /// A stream file or its clip information is missing or cannot be read.
    MissingClip,
    /// The clips do not hold the same picture and sound streams.
    OtherStreams,
    /// The playlist plays only a part of a clip.
    PartOfClip,
    /// The times of a clip are not known: its clip information is not one Caramel reads, or
    /// its clock restarts inside.
    UnknownTimes,
    /// More than `MAX_ITEMS` items.
    TooManyClips,
}

impl std::fmt::Display for NotJoined {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::MissingClip => "a stream file or its clip information is missing",
            Self::OtherStreams => "its stream files do not hold the same tracks",
            Self::PartOfClip => "it plays only a part of a stream file",
            Self::UnknownTimes => {
                "the clip information of a stream file cannot be used, or its clock restarts inside"
            }
            Self::TooManyClips => "it has too many parts",
        })
    }
}

impl DiscFilm {
    /// The film `playlist`, changed on `modified`, plays from `disc`.
    ///
    /// Items before and after the film with other streams than its longest clip (a studio logo,
    /// a warning) are left out when they last a minute at most and the rest holds
    /// [`bluray::MIN_MAIN_CLIP_SHARE`] of the playlist.
    ///
    /// # Errors
    /// [`NotJoined`] says what stops the clips from being read as one file.
    pub(crate) fn of(
        disc: &mut Disc<'_>,
        modified: Option<SystemTime>,
        playlist: &Playlist,
    ) -> Result<Self, NotJoined> {
        if playlist.items.len() > MAX_ITEMS {
            return Err(NotJoined::TooManyClips);
        }
        let main = playlist.main_clip().ok_or(NotJoined::MissingClip)?;
        let items = same_streams(&playlist.items, main)?;
        let kept: u64 = items.iter().map(PlayItem::ticks).sum();
        if (kept as f64) < playlist.ticks() as f64 * bluray::MIN_MAIN_CLIP_SHARE {
            return Err(NotJoined::OtherStreams);
        }
        let streams = disc.files_by_name("STREAM");
        let infos = disc.files_by_name("CLIPINF");

        let mut film = Self {
            clips: Vec::with_capacity(items.len()),
            len: 0,
            // Another order of the clips gives other bytes.
            modified,
            languages: main.languages.clone(),
            subtitles: Vec::new(),
            incomplete: None,
        };
        // Where the playlist is, on the clock of the first clip.
        let mut clock = items.first().map_or(0, |i| u64::from(i.in_time));
        for (n, item) in items.iter().enumerate() {
            for (pid, language) in &item.languages {
                film.languages
                    .entry(*pid)
                    .or_insert_with(|| language.clone());
            }
            for subtitle in &item.subtitles {
                if film.subtitles.len() < MAX_SUBTITLES
                    && film.subtitles.iter().all(|s| s.0 != subtitle.0)
                {
                    film.subtitles.push(*subtitle);
                }
            }
            let stream = streams
                .get(&format!("{}.m2ts", item.clip))
                .ok_or(NotJoined::MissingClip)?;
            // A clip alone (only logos around it) has nothing to be joined to.
            if items.len() > 1 {
                let info = infos
                    .get(&format!("{}.clpi", item.clip))
                    .and_then(|file| disc.read(file, MAX_CLIP_INFO_BYTES))
                    .ok_or(NotJoined::MissingClip)?;
                let (from, to) = clip_times(&info).ok_or(NotJoined::UnknownTimes)?;
                let allowed = |edge: bool| if edge { EDGE_TOLERANCE } else { JOIN_TOLERANCE };
                if item.in_time.saturating_sub(from) > allowed(n == 0)
                    || to.saturating_sub(item.out_time) > allowed(n + 1 == items.len())
                {
                    return Err(NotJoined::PartOfClip);
                }
            }
            let file = disc.clip(stream).ok_or(NotJoined::MissingClip)?;
            if file.len() < STRIDE as u64 {
                return Err(NotJoined::MissingClip);
            }
            let shift = (clock.wrapping_sub(u64::from(item.in_time)) << 1) & PTS_MASK;
            film.push(file, shift);
            clock += item.ticks();
        }
        Ok(film)
    }

    /// The film a single clip of an image is.
    pub(crate) fn alone(
        clip: ClipFile,
        languages: HashMap<u16, String>,
        incomplete: Option<NotJoined>,
    ) -> Self {
        let mut film = Self {
            clips: Vec::with_capacity(1),
            len: 0,
            modified: None,
            languages,
            subtitles: Vec::new(),
            incomplete,
        };
        film.push(clip, 0);
        film
    }

    fn push(&mut self, file: ClipFile, shift: u64) {
        // Whole packets.
        let len = file.len() / STRIDE as u64 * STRIDE as u64;
        self.modified = self.modified.max(file.modified);
        self.clips.push(Clip {
            path: file.path,
            extents: file.extents,
            start: self.len,
            len,
            shift,
        });
        self.len += len;
    }

    /// The film at `path`: a playlist file, or a disc image.
    fn open(path: &Path) -> io::Result<Arc<Self>> {
        if is_disc_image(path) {
            return Ok(film_of_image(path)?);
        }
        let not_a_film = |why: String| io::Error::new(io::ErrorKind::InvalidData, why);
        let bdmv = bluray::disc_folder_of(path)
            .ok_or_else(|| not_a_film("the playlist is not in a disc folder".into()))?;
        let mut data = Vec::new();
        File::open(path)?
            .take(bluray::MAX_PLAYLIST_BYTES)
            .read_to_end(&mut data)?;
        let playlist = bluray::parse_playlist(&data)
            .ok_or_else(|| not_a_film("the playlist cannot be read".into()))?;
        let modified = fs::metadata(path).and_then(|m| m.modified()).ok();
        match Self::of(&mut Disc::Folder(bdmv), modified, &playlist) {
            Ok(film) => Ok(Arc::new(film)),
            Err(why @ NotJoined::MissingClip) => {
                Err(io::Error::new(io::ErrorKind::NotFound, why.to_string()))
            }
            Err(why) => Err(not_a_film(why.to_string())),
        }
    }

    /// Size of the joined file.
    #[must_use]
    pub const fn size(&self) -> u64 {
        self.len
    }

    /// When the last of its stream files or its playlist changed.
    #[must_use]
    pub const fn modified(&self) -> Option<SystemTime> {
        self.modified
    }

    /// Language of its streams, by PID.
    #[must_use]
    pub const fn languages(&self) -> &HashMap<u16, String> {
        &self.languages
    }

    /// Adds to `program`, read at the start of the film, the subtitles that only later clips
    /// hold: the table of the first clip does not name them.
    pub fn add_later_subtitles(&self, program: &mut Program) {
        for (pid, coding) in &self.subtitles {
            if program.tracks.iter().any(|t| t.pid == *pid) {
                continue;
            }
            let Some((TrackKind::Subtitle, codec)) = ts::codec_of(*coding, &[], true) else {
                continue;
            };
            let stream_index = i32::try_from(program.tracks.len()).unwrap_or(i32::MAX);
            program.tracks.push(ProgramTrack {
                track: ProbedTrack {
                    stream_index,
                    kind: TrackKind::Subtitle,
                    codec: codec.to_owned(),
                    language: self.languages.get(pid).cloned(),
                    title: None,
                    is_default: false,
                    is_forced: false,
                    width: None,
                    height: None,
                    hdr_format: None,
                    dv_profile: None,
                    channels: None,
                    bitrate_bps: None,
                    atmos: false,
                },
                pid: *pid,
                head: Vec::new(),
                pages: None,
            });
        }
    }

    /// Number of clips joined.
    #[must_use]
    pub const fn clip_count(&self) -> usize {
        self.clips.len()
    }

    /// Set when a part of the film is in other clips, which cannot be joined to this one (see
    /// [`bluray::MainTitle::incomplete`]).
    #[must_use]
    pub const fn incomplete(&self) -> Option<NotJoined> {
        self.incomplete
    }

    /// Number of parts its files are in.
    pub(crate) fn extent_count(&self) -> usize {
        self.clips.iter().map(|c| c.extents.len()).sum()
    }

    /// The clip that holds the byte at `pos`.
    fn clip_at(&self, pos: u64) -> usize {
        let after = self.clips.partition_point(|c| c.start <= pos);
        after.saturating_sub(1)
    }

    /// Where the unit of `unit` bytes that holds `pos` starts; units start with each clip.
    pub(crate) fn unit_start(&self, pos: u64, unit: u64) -> u64 {
        let start = self.clips.get(self.clip_at(pos)).map_or(0, |c| c.start);
        pos - (pos - start) % unit
    }

    /// The first clip's stream file.
    #[must_use]
    pub fn first_clip(&self) -> Option<&Path> {
        self.clips.first().map(|c| c.path.as_path())
    }
}

/// The items of the film: `items` without those at both ends whose streams are not the ones of
/// `main`. An item in the middle with other streams is refused, and so are items at an end that
/// last more than [`MAX_LEFT_OUT`]: they may be a part of the film.
fn same_streams<'a>(items: &'a [PlayItem], main: &PlayItem) -> Result<&'a [PlayItem], NotJoined> {
    let same = |i: &PlayItem| i.streams == main.streams;
    let first = items.iter().position(same).ok_or(NotJoined::MissingClip)?;
    let last = items.iter().rposition(same).ok_or(NotJoined::MissingClip)?;
    let film = &items[first..=last];
    let short =
        |left_out: &[PlayItem]| left_out.iter().map(PlayItem::ticks).sum::<u64>() <= MAX_LEFT_OUT;
    if film.iter().all(same) && short(&items[..first]) && short(&items[last + 1..]) {
        Ok(film)
    } else {
        Err(NotJoined::OtherStreams)
    }
}

/// First and last time of a clip, from its `.clpi` file (`libbluray`: `clpi_parse.c`,
/// `_parse_sequence`). `None` when it cannot be read, or when the clip's clock restarts inside.
fn clip_times(info: &[u8]) -> Option<(u32, u32)> {
    let u32_at = |at: usize| {
        let bytes = info.get(at..at.checked_add(4)?)?;
        Some(u32::from_be_bytes(bytes.try_into().ok()?))
    };
    if info.get(..4)? != b"HDMV" {
        return None;
    }
    let sequence = usize::try_from(u32_at(8)?).ok()?;
    // Length (4), reserved, number of ATC sequences; then for each: first packet (4), number
    // of STC sequences, offset; then for each: PCR PID (2), first packet (4), start, end.
    let at = |offset: usize| sequence.checked_add(offset);
    let one = |offset: usize| info.get(at(offset)?).filter(|n| **n == 1);
    one(5)?;
    one(10)?;
    Some((u32_at(at(18)?)?, u32_at(at(22)?)?))
}

/// Reads a [`DiscFilm`].
#[derive(Debug)]
pub struct DiscReader {
    film: Arc<DiscFilm>,
    pos: u64,
    /// The clip open now.
    open: Option<(usize, File)>,
    /// Rewritten packets, and where they start in the joined file.
    block: Vec<u8>,
    block_start: u64,
}

impl DiscReader {
    #[must_use]
    pub const fn new(film: Arc<DiscFilm>) -> Self {
        Self {
            film,
            pos: 0,
            open: None,
            block: Vec::new(),
            block_start: 0,
        }
    }

    /// The film read.
    #[must_use]
    pub const fn film(&self) -> &Arc<DiscFilm> {
        &self.film
    }

    /// Reads the block of packets that holds `self.pos`.
    fn fill(&mut self) -> io::Result<()> {
        self.block.clear();
        let index = self.film.clip_at(self.pos);
        let clip = &self.film.clips[index];
        let inside = self.pos - clip.start;
        let from = inside - inside % BLOCK as u64;
        let want = (clip.len - from).min(BLOCK as u64);

        let mut file = match self.open.take() {
            Some((open, file)) if open == index => file,
            _ => File::open(&clip.path)?,
        };
        read_extents(&mut file, &clip.extents, from, want, &mut self.block)?;
        if self.block.len() as u64 != want {
            self.block.clear();
            // Shorter than when the film was opened: what follows would not be at its place.
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "a stream file of the disc changed while it was read",
            ));
        }
        for packet in self.block.as_chunks_mut::<STRIDE>().0 {
            move_times(&mut packet[PREFIX..], clip.shift);
        }
        self.block_start = clip.start + from;
        self.open = Some((index, file));
        Ok(())
    }
}

impl Read for DiscReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() || self.pos >= self.film.len {
            return Ok(0);
        }
        let held = self.block_start..self.block_start + self.block.len() as u64;
        if !held.contains(&self.pos) {
            self.fill()?;
        }
        let at = usize::try_from(self.pos - self.block_start).map_err(io::Error::other)?;
        let rest = &self.block[at..];
        let n = rest.len().min(buf.len());
        buf[..n].copy_from_slice(&rest[..n]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for DiscReader {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let pos = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::End(by) => self.film.len.checked_add_signed(by),
            SeekFrom::Current(by) => self.pos.checked_add_signed(by),
        };
        self.pos = pos.ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        Ok(self.pos)
    }
}

/// Adds `shift` to the PCR, PTS and DTS of a transport stream packet.
fn move_times(packet: &mut [u8], shift: u64) {
    if shift == 0 || packet.first() != Some(&0x47) || packet[1] & 0x80 != 0 {
        return;
    }
    let (starts_unit, control) = (packet[1] & 0x40 != 0, packet[3] >> 4 & 3);
    let mut payload = 4;
    if control & 2 != 0 {
        let len = usize::from(packet[4]);
        payload = 5 + len;
        // The PCR: 33 bits at 90 kHz, then 6 reserved bits and 9 at 27 MHz.
        if len >= 7 && packet[5] & 0x10 != 0 {
            let pcr = &mut packet[6..11];
            let base = pcr[..4]
                .iter()
                .fold(0, |n, b| n << 8 | u64::from(*b))
                .wrapping_shl(1)
                | u64::from(pcr[4] >> 7);
            let moved = base.wrapping_add(shift) & PTS_MASK;
            pcr[..4].copy_from_slice(&((moved >> 1) as u32).to_be_bytes());
            pcr[4] = pcr[4] & 0x7F | ((moved & 1) as u8) << 7;
        }
    }
    if !starts_unit || control & 1 == 0 {
        return;
    }
    let Some(pes) = packet.get_mut(payload..) else {
        return;
    };
    if pes.get(..3) != Some(&[0, 0, 1])
        // Streams without the optional PES header.
        || matches!(pes.get(3), Some(0xBC | 0xBE | 0xBF | 0xF0 | 0xF1 | 0xF2 | 0xF8 | 0xFF))
    {
        return;
    }
    let Some(&[flags, header_len]) = pes.get(7..9) else {
        return;
    };
    for (flag, at) in [(0x80, 9), (0x40, 14)] {
        if flags & flag != 0
            && usize::from(header_len) >= at - 4
            && let Some(time) = pes.get_mut(at..at + 5)
        {
            move_pes_time(time, shift);
        }
    }
}

/// A PTS or DTS: 33 bits in three groups, each followed by a marker bit.
fn move_pes_time(time: &mut [u8], shift: u64) {
    let old = u64::from(time[0] >> 1 & 7) << 30
        | u64::from(time[1]) << 22
        | u64::from(time[2] >> 1) << 15
        | u64::from(time[3]) << 7
        | u64::from(time[4] >> 1);
    let new = old.wrapping_add(shift) & PTS_MASK;
    time[0] = time[0] & 0xF1 | ((new >> 30) as u8) << 1;
    time[1] = (new >> 22) as u8;
    time[2] = ((new >> 15) as u8) << 1 | 1;
    time[3] = (new >> 7) as u8;
    time[4] = ((new & 0x7F) as u8) << 1 | 1;
}

/// Whether `path` is the path of a film read by a [`DiscReader`]: the playlist of a disc folder
/// (a film cut over several clips), or a disc image.
#[must_use]
pub fn is_disc_film(path: &Path) -> bool {
    is_disc_image(path)
        || path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("mpls"))
            && bluray::disc_folder_of(path).is_some()
}

/// A media file of the library, whether it is one file, a film cut over several or a film in a
/// disc image.
#[derive(Debug)]
pub enum MediaReader {
    File(File),
    Disc(DiscReader),
}

impl MediaReader {
    /// Opens the media file at `path`.
    ///
    /// # Errors
    /// Fails when the file, or a stream file of the disc, cannot be opened.
    pub fn open(path: &Path) -> io::Result<Self> {
        if is_disc_film(path) {
            DiscFilm::open(path).map(|film| Self::Disc(DiscReader::new(film)))
        } else {
            File::open(path).map(Self::File)
        }
    }

    /// Size in bytes.
    ///
    /// # Errors
    /// Fails when the file's metadata cannot be read.
    pub fn size(&self) -> io::Result<u64> {
        match self {
            Self::File(file) => Ok(file.metadata()?.len()),
            Self::Disc(disc) => Ok(disc.film.len),
        }
    }
}

impl Read for MediaReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::File(file) => file.read(buf),
            Self::Disc(disc) => disc.read(buf),
        }
    }
}

impl Seek for MediaReader {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        match self {
            Self::File(file) => file.seek(to),
            Self::Disc(disc) => disc.seek(to),
        }
    }
}

/// Size and date of the media file at `path`; those of its stream files for a film cut over
/// several, the size of the film and the date of the image for a disc image.
///
/// # Errors
/// Fails when the file, or a stream file of the disc, cannot be read.
pub fn media_stat(path: &Path) -> io::Result<(u64, Option<SystemTime>)> {
    if is_disc_film(path) {
        let film = DiscFilm::open(path)?;
        Ok((film.len, film.modified))
    } else {
        let meta = fs::metadata(path)?;
        Ok((meta.len(), meta.modified().ok()))
    }
}
