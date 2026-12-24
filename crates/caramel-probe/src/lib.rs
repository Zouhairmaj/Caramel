//! Native pure-Rust binary header parser for MKV / WebM (EBML), MP4 / M4V / MOV (ISOBMFF),
//! AVI (RIFF) and MPEG transport streams (`.ts`, Blu-ray `.m2ts`).
//!
//! Zero external process spawning, zero `unsafe` code, and seek-based payload skipping (`Cluster` /
//! `mdat`) so local header probing completes in sub-millisecond time even on multi-gigabyte remuxes.

mod avi;
pub mod bitstream;
pub mod bluray;
pub mod disc_film;
pub mod disc_image;
pub mod es;
pub mod latm;
pub mod mkv;
pub mod mp4;
pub mod pcm;
pub mod ts;
mod udf;

use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;

use caramel_core::{CaramelError, CaramelResult, HdrFormat, MkvCuePoint, TrackKind, TrackedReader};
use serde::{Deserialize, Serialize};

use crate::disc_film::MediaReader;

/// Recognized media container based on magic bytes or extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerFormat {
    Matroska,
    Mp4,
    /// MPEG transport stream: `.ts`, `.mts`, Blu-ray `.m2ts`.
    MpegTs,
    /// RIFF AVI: `.avi`, `.divx`.
    Avi,
    Unknown,
}

/// Quick container detection by file extension.
#[must_use]
pub fn detect_container_by_ext(path: &Path) -> ContainerFormat {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("mkv" | "webm") => ContainerFormat::Matroska,
        Some("mp4" | "m4v" | "mov") => ContainerFormat::Mp4,
        Some("ts" | "mts" | "m2ts") => ContainerFormat::MpegTs,
        Some("avi" | "divx") => ContainerFormat::Avi,
        _ => ContainerFormat::Unknown,
    }
}

/// Structured metadata extracted from a media container's binary headers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProbeResult {
    /// Canonical lowercase container name (`"mkv"`, `"webm"`, `"mp4"`, `"m4v"`, `"mov"`, `"ts"`,
    /// `"m2ts"`, `"avi"`).
    pub container: String,
    /// Total file or stream size in bytes.
    pub size_bytes: u64,
    /// Container duration in seconds, if present in headers.
    pub duration_seconds: Option<f64>,
    /// Overall container bitrate in bits per second, if computable.
    pub bitrate_bps: Option<i64>,
    /// Elementary streams in container order.
    pub tracks: Vec<ProbedTrack>,
    /// Seekable keyframe `Cues` extracted from MKV headers (empty for MP4 or MKV without `Cues`).
    #[serde(default)]
    pub cues: Vec<MkvCuePoint>,
    /// Chapters of the default edition, in time order (empty when the file has none).
    #[serde(default)]
    pub chapters: Vec<ProbedChapter>,
}

/// One chapter marker read from the container headers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbedChapter {
    /// Start time in milliseconds.
    pub start_ms: u64,
    /// End time in milliseconds: the stored end, else the next chapter's start, else the
    /// container duration. `None` only when none of those are known.
    pub end_ms: Option<u64>,
    /// Display title (first `ChapterDisplay` string), if any.
    pub title: Option<String>,
}

/// Fills missing chapter ends from the next chapter start, then from the container duration,
/// sorts by start time and drops chapters that would start after the end of the file.
pub(crate) fn finish_chapters(
    mut chapters: Vec<ProbedChapter>,
    duration_seconds: Option<f64>,
) -> Vec<ProbedChapter> {
    chapters.sort_by_key(|c| c.start_ms);
    let duration_ms = duration_seconds
        .filter(|d| d.is_finite() && *d > 0.0)
        .map(|d| (d * 1000.0).round() as u64);
    let starts: Vec<u64> = chapters.iter().map(|c| c.start_ms).collect();
    for (i, chapter) in chapters.iter_mut().enumerate() {
        if chapter.end_ms.is_none_or(|end| end <= chapter.start_ms) {
            chapter.end_ms = starts.get(i + 1).copied().or(duration_ms);
        }
        if let (Some(end), Some(total)) = (chapter.end_ms, duration_ms) {
            chapter.end_ms = Some(end.min(total));
        }
    }
    chapters.retain(|c| duration_ms.is_none_or(|total| c.start_ms < total));
    chapters
}

/// Elementary video, audio, or subtitle stream parsed from container headers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbedTrack {
    pub stream_index: i32,
    pub kind: TrackKind,
    pub codec: String,
    pub language: Option<String>,
    pub title: Option<String>,
    pub is_default: bool,
    pub is_forced: bool,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub hdr_format: Option<HdrFormat>,
    pub dv_profile: Option<i32>,
    pub channels: Option<i32>,
    pub bitrate_bps: Option<i64>,
    /// Dolby Atmos carried by this audio track (E-AC-3 JOC or TrueHD), read from its first
    /// frames. Always `false` for video and subtitle tracks.
    #[serde(default)]
    pub atmos: bool,
}

/// Probes a media file on disk by reading only its binary container headers.
///
/// # Errors
/// Returns [`CaramelError::Io`] if the file cannot be opened or read, or
/// [`CaramelError::Validation`] if the container is unsupported or malformed.
pub fn probe_file(path: &Path) -> CaramelResult<ProbeResult> {
    let file = MediaReader::open(path)?;
    let size_bytes = file.size()?;
    let film = match &file {
        MediaReader::Disc(disc) => Some(Arc::clone(disc.film())),
        MediaReader::File(_) => None,
    };
    let disc_languages = match &film {
        Some(film) => Some(film.languages().clone()),
        // A Blu-ray stream file has no languages: the disc's playlists hold them (`CAR-179`).
        None => bluray::disc_folder_of(path).map(|_| bluray::clip_languages(path)),
    };
    // The parsers ask their position before every element: counted in memory, not by a
    // system call each time (see `TrackedReader`).
    let mut reader = TrackedReader::new(file);
    if let Some(languages) = disc_languages {
        let mut program = ts::read_program(&mut reader, size_bytes)?;
        if let Some(film) = &film {
            film.add_later_subtitles(&mut program);
        }
        for item in &mut program.tracks {
            if item.track.language.is_none()
                && let Some(language) = languages.get(&item.pid)
            {
                item.track.language = Some(language.clone());
            }
        }
        return Ok(ts::result_of(program, size_bytes));
    }
    probe_reader_with_size(&mut reader, size_bytes)
}

/// Probes a seekable binary stream containing an MKV / WebM / MP4 / M4V / MOV, AVI or MPEG
/// transport stream (`.ts`, `.m2ts`) container.
///
/// # Errors
/// Returns [`CaramelError::Io`] on underlying read/seek failures or
/// [`CaramelError::Validation`] if the container is unsupported or malformed.
pub fn probe_reader<R: Read + Seek>(reader: &mut R) -> CaramelResult<ProbeResult> {
    let size_bytes = reader.seek(SeekFrom::End(0))?;
    reader.seek(SeekFrom::Start(0))?;
    probe_reader_with_size(reader, size_bytes)
}

/// Probes an in-memory byte slice containing an MKV / WebM / MP4 / M4V / MOV, AVI or MPEG
/// transport stream (`.ts`, `.m2ts`) container.
///
/// # Errors
/// Returns [`CaramelError::Validation`] if the container is unsupported or malformed.
pub fn probe_bytes(bytes: &[u8]) -> CaramelResult<ProbeResult> {
    let mut cursor = Cursor::new(bytes);
    probe_reader_with_size(&mut cursor, bytes.len() as u64)
}

fn probe_reader_with_size<R: Read + Seek>(
    reader: &mut R,
    size_bytes: u64,
) -> CaramelResult<ProbeResult> {
    if size_bytes < 8 {
        return Err(CaramelError::Validation(
            "media file is too small to contain a valid container header".into(),
        ));
    }

    let mut magic = [0u8; 8];
    reader.read_exact(&mut magic)?;
    reader.seek(SeekFrom::Start(0))?;

    // EBML header magic: 0x1A 0x45 0xDF 0xA3
    if magic[0..4] == [0x1A, 0x45, 0xDF, 0xA3] {
        return mkv::parse_mkv(reader, size_bytes);
    }

    // ISOBMFF top-level box type at bytes 4..8
    if matches!(
        &magic[4..8],
        b"ftyp" | b"moov" | b"mdat" | b"free" | b"skip" | b"wide" | b"pnot"
    ) {
        return mp4::parse_mp4(reader, size_bytes);
    }

    if magic.starts_with(b"RIFF") {
        let mut head = [0_u8; 12];
        let got = ts::read_full(reader, &mut head)?;
        if avi::detect(&head[..got]) {
            return avi::parse_avi(reader, size_bytes);
        }
    }

    // MPEG-TS: sync byte 0x47 every 188 bytes, or every 192 after a 4-byte timestamp.
    if magic[0] == 0x47 || magic[4] == 0x47 {
        let mut head = [0_u8; 3 * 192 + 4];
        let got = ts::read_full(reader, &mut head)?;
        reader.seek(SeekFrom::Start(0))?;
        if ts::detect(&head[..got]).is_some() {
            return ts::parse_ts(reader, size_bytes);
        }
    }

    Err(CaramelError::Validation(
        "unsupported or unrecognized media container magic bytes".into(),
    ))
}

/// Parses the 7-bit Dolby Vision profile from a `dvcC` / `dvvC` / `dvwC` configuration record.
pub(crate) fn parse_dv_profile(data: &[u8]) -> Option<i32> {
    if data.len() < 4 {
        return None;
    }
    Some(i32::from((data[2] >> 1) & 0x7F))
}

/// Classifies video HDR format from Dolby Vision profile and ISO/IEC 23091-4 color transfer.
pub(crate) fn classify_hdr(
    dv_profile: Option<i32>,
    transfer_characteristics: Option<u64>,
    _colour_primaries: Option<u64>,
) -> HdrFormat {
    if dv_profile.is_some() {
        return HdrFormat::DolbyVision;
    }
    match transfer_characteristics {
        Some(16) => HdrFormat::Hdr10, // SMPTE ST 2084 (PQ)
        Some(18) => HdrFormat::Hlg,   // ARIB STD-B67 (HLG)
        _ => HdrFormat::Sdr,
    }
}

/// Computes overall container bitrate in bits/sec from byte size and duration.
pub(crate) fn compute_bitrate_bps(size_bytes: u64, duration_seconds: Option<f64>) -> Option<i64> {
    let duration = duration_seconds?;
    if !duration.is_finite() || duration <= 0.0 || size_bytes == 0 {
        return None;
    }
    let bps = ((size_bytes as f64) * 8.0 / duration).round();
    if bps.is_finite() && bps > 0.0 && bps <= i64::MAX as f64 {
        Some(bps as i64)
    } else {
        None
    }
}

/// Normalizes a container language tag, stripping NUL/whitespace and treating `"und"` as `None`.
pub(crate) fn normalize_language(raw: &str) -> Option<String> {
    let trimmed = raw.trim_matches(|c: char| c == '\0' || c.is_ascii_whitespace());
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower == "und" { None } else { Some(lower) }
}

/// Normalizes an optional human-readable track title.
pub(crate) fn normalize_title(raw: &str) -> Option<String> {
    let trimmed = raw.trim_matches(|c: char| c == '\0' || c.is_ascii_whitespace());
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// Test helpers shared by the MKV and MP4 parser tests.
#[cfg(test)]
pub(crate) mod test_io {
    use std::io::{Read, Seek, SeekFrom};

    /// Counts what a parser really reads (CAR-212, CAR-259): a deterministic check that a
    /// large payload is skipped with a seek, where a wall-clock bound failed at random on
    /// busy CI machines.
    pub(crate) struct CountingReader<R> {
        inner: R,
        pub(crate) bytes_read: u64,
    }

    impl<R> CountingReader<R> {
        pub(crate) fn new(inner: R) -> Self {
            Self {
                inner,
                bytes_read: 0,
            }
        }
    }

    impl<R: Read> Read for CountingReader<R> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = self.inner.read(buf)?;
            self.bytes_read += n as u64;
            Ok(n)
        }
    }

    impl<R: Seek> Seek for CountingReader<R> {
        fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
            self.inner.seek(pos)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_mkv_and_mp4() {
        assert_eq!(
            detect_container_by_ext(Path::new("Dune.2024.4K.REMUX.mkv")),
            ContainerFormat::Matroska
        );
        assert_eq!(
            detect_container_by_ext(Path::new("Interstellar.mp4")),
            ContainerFormat::Mp4
        );
        assert_eq!(
            detect_container_by_ext(Path::new("clip.mov")),
            ContainerFormat::Mp4
        );
        assert_eq!(
            detect_container_by_ext(Path::new("clip.m4v")),
            ContainerFormat::Mp4
        );
        assert_eq!(
            detect_container_by_ext(Path::new("clip.webm")),
            ContainerFormat::Matroska
        );
        assert_eq!(
            detect_container_by_ext(Path::new("00001.M2TS")),
            ContainerFormat::MpegTs
        );
        assert_eq!(
            detect_container_by_ext(Path::new("Film.2003.AVI")),
            ContainerFormat::Avi
        );
        assert_eq!(
            detect_container_by_ext(Path::new("notes.txt")),
            ContainerFormat::Unknown
        );
    }

    #[test]
    fn rejects_empty_and_unknown_inputs() {
        assert!(probe_bytes(&[]).is_err());
        assert!(probe_bytes(b"short").is_err());
        assert!(probe_bytes(b"not a media container at all").is_err());
    }

    #[test]
    fn classifies_hdr_and_dv_profiles() {
        // DV profile 8: byte 2 = (8 << 1) = 0x10
        assert_eq!(parse_dv_profile(&[1, 0, 0x10, 0x06]), Some(8));
        // DV profile 5: byte 2 = (5 << 1) = 0x0A
        assert_eq!(parse_dv_profile(&[1, 0, 0x0A, 0x06]), Some(5));
        // DV profile 7: byte 2 = (7 << 1) | 1 = 0x0F
        assert_eq!(parse_dv_profile(&[1, 0, 0x0F, 0x06]), Some(7));
        assert_eq!(parse_dv_profile(&[1, 0]), None);

        assert_eq!(
            classify_hdr(Some(8), Some(16), Some(9)),
            HdrFormat::DolbyVision
        );
        assert_eq!(classify_hdr(None, Some(16), Some(9)), HdrFormat::Hdr10);
        assert_eq!(classify_hdr(None, Some(18), Some(9)), HdrFormat::Hlg);
        assert_eq!(classify_hdr(None, Some(1), Some(1)), HdrFormat::Sdr);
        assert_eq!(classify_hdr(None, None, None), HdrFormat::Sdr);
    }
}
