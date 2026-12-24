//! Pure-Rust ISO-BMFF (`.mp4` / `.m4v` / `.mov`) sample-table reader for on-the-fly remuxing.
//!
//! Reads `moov` once (sample tables `stts`/`ctts`/`stss`/`stsc`/`stsz`/`stco`/`co64`, edit
//! lists, codec configuration boxes) for the primary video and audio tracks, then serves
//! frames for any time window by seeking straight to their byte offsets. The frames are
//! returned as [`MkvFrame`]s and the tracks as [`MkvTrack`]s, so the HLS session, the fMP4
//! writer and the Opus audio conversion work unchanged on MP4 sources.
//!
//! Fragmented MP4 (`moof`) and encrypted tracks are not supported: they keep Direct Play.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use caramel_core::{CaramelError, CaramelResult, TrackKind, TrackedReader};
use caramel_probe::pcm::{PcmEncoding, PcmFormat};

use crate::remux::mkv_reader::{
    CueEntry, MAX_SPARSE_READ_BYTES, MkvCodec, MkvFrame, MkvTrack, charge_window_frame,
};

/// Largest `moov` box read into memory (sample tables of a long film are a few MB).
const MAX_MOOV_BYTES: u64 = 256 * 1024 * 1024;
/// Upper bound on samples per track (about 12 h of 48 kHz E-AC-3 or 120 fps video).
const MAX_SAMPLES_PER_TRACK: usize = 6_000_000;
/// Most samples all the tracks of one file may declare together.
const MAX_SAMPLES_PER_FILE: usize = 2 * MAX_SAMPLES_PER_TRACK;

/// Moments of sound put together in one [`Sample`] of an uncompressed track, whose own samples
/// are a single moment each (48,000 a second).
const PCM_BLOCK_FRAMES: u32 = 4096;

/// One media sample, in decode order.
#[derive(Debug, Clone, Copy)]
struct Sample {
    offset: u64,
    size: u32,
    /// Decode timestamp in media timescale ticks.
    dts: u64,
    /// Composition offset (`ctts`) in ticks.
    cto: i32,
    sync: bool,
}

#[derive(Debug, Clone)]
struct TrackSamples {
    track_number: u64,
    kind: TrackKind,
    timescale: u32,
    /// Ticks to subtract from `dts + cto` (edit list `media_time`).
    media_time: i64,
    /// Nanoseconds added before the first sample (leading empty edit).
    delay_ns: u64,
    /// Lossless sound that is always decoded (ALAC, PCM): its place is kept to the sample.
    lossless_sound: bool,
    samples: Vec<Sample>,
}

impl TrackSamples {
    /// Nanoseconds of `ticks`, below 0 for what an edit list cuts from the start.
    fn ticks_to_signed_ns(&self, ticks: i64) -> i128 {
        let scaled = i128::from(ticks) * 1_000_000_000;
        let timescale = i128::from(self.timescale.max(1));
        let ns = if self.lossless_sound {
            // Rounded up: turned back into samples (rounded down), it gives the same one.
            -(-scaled).div_euclid(timescale)
        } else {
            scaled / timescale
        };
        ns + i128::from(self.delay_ns)
    }

    fn ticks_to_ns(&self, ticks: i64) -> u64 {
        u64::try_from(self.ticks_to_signed_ns(ticks).max(0)).unwrap_or(u64::MAX)
    }

    fn pts_ticks(&self, s: &Sample) -> i64 {
        i64::try_from(s.dts)
            .unwrap_or(i64::MAX)
            .saturating_add(i64::from(s.cto))
            .saturating_sub(self.media_time)
    }

    fn pts_ns(&self, s: &Sample) -> u64 {
        self.ticks_to_ns(self.pts_ticks(s))
    }

    fn pts_ms(&self, s: &Sample) -> u64 {
        self.pts_ns(s) / 1_000_000
    }

    fn duration_ns(&self, i: usize) -> Option<u64> {
        let next = self.samples.get(i + 1)?;
        let delta = next.dts.saturating_sub(self.samples[i].dts);
        Some(
            u64::try_from(i128::from(delta) * 1_000_000_000 / i128::from(self.timescale.max(1)))
                .unwrap_or(0),
        )
    }
}

/// Indexed metadata for an MP4 file: its primary tracks and their sample tables.
#[derive(Debug, Clone)]
pub struct Mp4Index {
    pub file_size: u64,
    pub duration_ms: u64,
    /// The primary video track and every audio track (`track_number` is the MP4 `track_ID`).
    pub tracks: Vec<MkvTrack>,
    /// The stream index the scanner gave each of `tracks` (same order), which the players send
    /// back to pick an audio track: the scanner counts every `trak` it lists, subtitles
    /// included, so it is not the place in `tracks`.
    stream_indices: Vec<u32>,
    /// Video keyframes (or regular audio points without video), in presentation order.
    pub cues: Vec<CueEntry>,
    samples: Vec<TrackSamples>,
}

impl Mp4Index {
    /// Parses an MP4 file's `moov` from disk.
    pub fn open(path: &Path) -> CaramelResult<Self> {
        let file = File::open(path)?;
        let size = file.metadata()?.len();
        let mut reader = TrackedReader::with_capacity(64 * 1024, file);
        Self::parse(&mut reader, size)
    }

    /// Parses an MP4 stream's `moov`.
    pub fn parse<R: Read + Seek>(reader: &mut R, file_size: u64) -> CaramelResult<Self> {
        let moov = read_moov(reader, file_size)?;
        let mut movie_timescale = 1000u32;
        let mut movie_duration = 0u64;
        let mut parsed: Vec<(MkvTrack, TrackSamples)> = Vec::new();
        let mut parsed_indices: Vec<u32> = Vec::new();
        let mut listed_traks = 0u32;
        let mut fragmented = false;

        for (kind, body) in iter_boxes(&moov) {
            match &kind {
                b"mvhd" => {
                    if let Some((ts, dur)) = parse_mvhd(body) {
                        movie_timescale = ts.max(1);
                        movie_duration = dur;
                    }
                }
                b"mvex" => fragmented = true,
                b"trak" => {
                    let stream_index = listed_traks;
                    if scanner_lists_trak(body) {
                        listed_traks = listed_traks.saturating_add(1);
                    }
                    if let Some(t) = parse_trak(body, movie_timescale)? {
                        parsed.push(t);
                        parsed_indices.push(stream_index);
                    }
                    // A few bytes of `trak` can declare millions of samples, and a file
                    // any number of tracks: what they declare together is bounded too.
                    let declared: usize = parsed.iter().map(|(_, s)| s.samples.len()).sum();
                    if declared > MAX_SAMPLES_PER_FILE {
                        return Err(CaramelError::Validation(format!(
                            "MP4 tracks declare more than {MAX_SAMPLES_PER_FILE} samples"
                        )));
                    }
                }
                _ => {}
            }
        }

        // Keep the first fMP4-compatible video track (or the first one), and every audio track
        // with samples: a player may ask for any of them.
        let pick = |kind: TrackKind| {
            parsed
                .iter()
                .position(|(t, s)| {
                    t.kind == kind && t.codec.is_fmp4_compatible() && !s.samples.is_empty()
                })
                .or_else(|| {
                    parsed
                        .iter()
                        .position(|(t, s)| t.kind == kind && !s.samples.is_empty())
                })
        };
        let mut chosen = Vec::new();
        if let Some(i) = pick(TrackKind::Video) {
            chosen.push(i);
        }
        chosen.extend(
            parsed
                .iter()
                .enumerate()
                .filter(|(_, (t, s))| t.kind == TrackKind::Audio && !s.samples.is_empty())
                .map(|(i, _)| i),
        );
        if chosen.is_empty() {
            return Err(CaramelError::Validation(if fragmented {
                "fragmented MP4 is not supported by the HLS remuxer".into()
            } else {
                "MP4 contains no playable video or audio samples".into()
            }));
        }

        let mut tracks = Vec::new();
        let mut samples = Vec::new();
        let mut stream_indices = Vec::new();
        for (i, ((t, s), index)) in parsed.into_iter().zip(parsed_indices).enumerate() {
            if chosen.contains(&i) {
                tracks.push(t);
                samples.push(s);
                stream_indices.push(index);
            }
        }

        let mut duration_ms = movie_duration * 1000 / u64::from(movie_timescale);
        for s in &samples {
            if let Some(last) = s.samples.last() {
                let end = s.pts_ms(last)
                    + s.duration_ns(s.samples.len().saturating_sub(2))
                        .unwrap_or(0)
                        / 1_000_000;
                duration_ms = duration_ms.max(end);
            }
        }

        let cues = build_cues(&samples);
        Ok(Self {
            file_size,
            duration_ms,
            tracks,
            stream_indices,
            cues,
            samples,
        })
    }

    /// The track the scanner listed with `stream_index`, if this index kept it.
    pub fn track_by_stream_index(&self, stream_index: u32) -> Option<&MkvTrack> {
        let at = self
            .stream_indices
            .iter()
            .position(|&i| i == stream_index)?;
        self.tracks.get(at)
    }

    /// Returns the primary fMP4-compatible video track, if any.
    pub fn primary_video_track(&self) -> Option<&MkvTrack> {
        self.tracks
            .iter()
            .find(|t| t.kind == TrackKind::Video && t.codec.is_fmp4_compatible())
    }

    /// Returns the primary fMP4-compatible audio track, if any.
    pub fn primary_audio_track(&self) -> Option<&MkvTrack> {
        self.primary_audio_track_with_dts(false)
    }

    /// Returns the primary fMP4-compatible audio track, optionally allowing DTS Core (`dtsc`).
    pub fn primary_audio_track_with_dts(&self, dts_core_passthrough: bool) -> Option<&MkvTrack> {
        self.primary_audio_track_with_options(dts_core_passthrough, false)
    }

    /// Returns the primary audio track eligible for HLS remuxing, optionally allowing DTS Core
    /// (`dtsc`) passthrough or any pure-Rust Night Mode decodable audio codec.
    pub fn primary_audio_track_with_options(
        &self,
        dts_core_passthrough: bool,
        night_mode: bool,
    ) -> Option<&MkvTrack> {
        // The first track copied as it is, as when only that one was kept; then the first
        // one these options can play.
        self.tracks
            .iter()
            .find(|t| t.kind == TrackKind::Audio && t.codec.is_fmp4_compatible())
            .or_else(|| {
                self.tracks.iter().find(|t| {
                    t.kind == TrackKind::Audio
                        && (t.codec.is_fmp4_compatible_with_dts(dts_core_passthrough)
                            || (night_mode && t.codec.is_night_mode_decodable()))
                })
            })
            // No audio it copies (DTS, MP3, Opus… only): convert it.
            .or_else(|| {
                self.tracks
                    .iter()
                    .find(|t| t.kind == TrackKind::Audio && t.codec.needs_opus_conversion())
            })
    }

    /// Reads the frames of `track_numbers` for `[start_ms, end_ms)`.
    ///
    /// Same cut rules as the MKV reader: video in decode order from the first keyframe at or
    /// after `start_ms` up to (not including) the first keyframe at or after `end_ms`; other
    /// tracks by presentation time. Frames come back grouped by track, in decode order.
    pub fn read_frames<R: Read + Seek>(
        &self,
        reader: &mut R,
        start_ms: u64,
        end_ms: u64,
        track_numbers: &[u64],
    ) -> CaramelResult<Vec<MkvFrame>> {
        // (track slot, sample index) pairs to read.
        let mut wanted: Vec<(usize, usize)> = Vec::new();
        for (slot, track) in self.samples.iter().enumerate() {
            if !track_numbers.contains(&track.track_number) {
                continue;
            }
            let (from, to) = if track.kind == TrackKind::Video {
                video_range(track, start_ms, end_ms)
            } else {
                timed_range(track, start_ms, end_ms)
            };
            wanted.extend((from..to).map(|i| (slot, i)));
        }

        // Read in file order (one forward pass), then restore decode order per track.
        wanted.sort_by_key(|&(slot, i)| self.samples[slot].samples[i].offset);
        let mut frames: Vec<(usize, usize, MkvFrame)> = Vec::with_capacity(wanted.len());
        let mut pos: Option<u64> = None;
        let mut kept_bytes = 0u64;
        for (slot, i) in wanted {
            let track = &self.samples[slot];
            let s = track.samples[i];
            if s.offset
                .checked_add(u64::from(s.size))
                .is_none_or(|end| end > self.file_size)
            {
                return Err(CaramelError::Validation(
                    "MP4 sample points past end of file".into(),
                ));
            }
            match pos {
                Some(p) if p == s.offset => {}
                _ => {
                    reader.seek(SeekFrom::Start(s.offset))?;
                }
            }
            // Samples may all point at the same bytes of the file: what they cost together
            // is counted before each buffer is made.
            charge_window_frame(&mut kept_bytes, s.size as usize)?;
            let mut data = vec![0u8; s.size as usize];
            reader.read_exact(&mut data)?;
            pos = Some(s.offset + u64::from(s.size));
            frames.push((
                slot,
                i,
                MkvFrame {
                    track_number: track.track_number,
                    kind: track.kind,
                    pts_ns: track.pts_ns(&s),
                    duration_ns: track.duration_ns(i),
                    is_keyframe: s.sync,
                    data,
                },
            ));
        }
        frames.sort_by_key(|&(slot, i, _)| (slot, i));
        Ok(frames.into_iter().map(|(_, _, f)| f).collect())
    }

    /// Seeks directly to the nearest keyframe (sync sample) at or before `ts_ms` (or the first
    /// sync sample if `ts_ms` precedes it) for `track_number`, reading ONLY that single sample.
    pub fn read_nearest_keyframe<R: Read + Seek>(
        &self,
        reader: &mut R,
        track_number: u64,
        ts_ms: u64,
    ) -> CaramelResult<Option<MkvFrame>> {
        let Some(track) = self.samples.iter().find(|t| t.track_number == track_number) else {
            return Ok(None);
        };
        if track.samples.is_empty() {
            return Ok(None);
        }

        // Find the last sync sample with pts_ms <= ts_ms, or fall back to the first sync sample.
        let mut best: Option<(usize, u64)> = None;
        let mut first_sync: Option<usize> = None;
        for (i, s) in track.samples.iter().enumerate() {
            if !s.sync {
                continue;
            }
            if first_sync.is_none() {
                first_sync = Some(i);
            }
            let pts = track.pts_ms(s);
            if pts <= ts_ms && best.is_none_or(|(_, best_pts)| pts >= best_pts) {
                best = Some((i, pts));
            }
        }
        let Some(idx) = best.map(|(i, _)| i).or(first_sync) else {
            return Ok(None);
        };

        let s = track.samples[idx];
        const MAX_SAMPLE_BYTES: u32 = 32 * 1024 * 1024;
        if s.size == 0 || s.size > MAX_SAMPLE_BYTES {
            return Err(CaramelError::Validation(
                "MP4 keyframe sample size is out of bounds".into(),
            ));
        }
        if s.offset
            .checked_add(u64::from(s.size))
            .is_none_or(|end| end > self.file_size)
        {
            return Err(CaramelError::Validation(
                "MP4 sample points past end of file".into(),
            ));
        }
        reader.seek(SeekFrom::Start(s.offset))?;
        let mut data = vec![0u8; s.size as usize];
        reader.read_exact(&mut data)?;

        Ok(Some(MkvFrame {
            track_number: track.track_number,
            kind: track.kind,
            pts_ns: track.pts_ns(&s),
            duration_ns: track.duration_ns(idx),
            is_keyframe: true,
            data,
        }))
    }
}

/// Decode-order range of a video track for a segment window (see [`Mp4Index::read_frames`]).
fn video_range(track: &TrackSamples, start_ms: u64, end_ms: u64) -> (usize, usize) {
    // Keyframes are sparse: binary search on dts narrows the scan.
    let from = scan_from(track, start_ms);
    let from = from
        + track.samples[from..]
            .iter()
            .position(|s| s.sync && track.pts_ms(s) >= start_ms)
            .unwrap_or(track.samples.len() - from);
    let to = if end_ms == u64::MAX {
        track.samples.len()
    } else {
        let base = scan_from(track, end_ms).max(from);
        base + track.samples[base..]
            .iter()
            .position(|s| s.sync && track.pts_ms(s) >= end_ms)
            .unwrap_or(track.samples.len() - base)
    };
    (from, to.max(from))
}

/// Presentation-time range of a non-video track.
fn timed_range(track: &TrackSamples, start_ms: u64, end_ms: u64) -> (usize, usize) {
    let from = if track.lossless_sound {
        // With the block under way at `start_ms`: one can last longer (4096 samples at 8 kHz)
        // than what is read ahead of a segment. Blocks an edit list cuts whole are left out.
        let start_ns = i128::from(start_ms) * 1_000_000;
        track
            .samples
            .partition_point(|s| track.ticks_to_signed_ns(track.pts_ticks(s)) <= start_ns)
            .saturating_sub(1)
    } else {
        track
            .samples
            .partition_point(|s| track.pts_ms(s) < start_ms)
    };
    let to = if end_ms == u64::MAX {
        track.samples.len()
    } else {
        track.samples.partition_point(|s| track.pts_ms(s) < end_ms)
    };
    (from, to.max(from))
}

/// First sample index worth scanning for a keyframe at or after `ms` (decode times only run
/// ahead of presentation by the reorder delay, a few frames).
fn scan_from(track: &TrackSamples, ms: u64) -> usize {
    let target = ms.saturating_sub(5_000);
    track.samples.partition_point(|s| {
        track.ticks_to_ns(i64::try_from(s.dts).unwrap_or(i64::MAX) - track.media_time) / 1_000_000
            < target
    })
}

fn build_cues(samples: &[TrackSamples]) -> Vec<CueEntry> {
    let mut cues: Vec<CueEntry> = Vec::new();
    if let Some(video) = samples.iter().find(|t| t.kind == TrackKind::Video) {
        for (i, s) in video.samples.iter().enumerate() {
            if s.sync {
                cues.push(CueEntry {
                    timestamp_ms: video.pts_ms(s),
                    cluster_offset: i as u64,
                    track_number: video.track_number,
                });
            }
        }
    } else if let Some(audio) = samples.first() {
        let mut next_ms = 0u64;
        for (i, s) in audio.samples.iter().enumerate() {
            let ms = audio.pts_ms(s);
            if ms >= next_ms {
                cues.push(CueEntry {
                    timestamp_ms: ms,
                    cluster_offset: i as u64,
                    track_number: audio.track_number,
                });
                next_ms = ms + 2_000;
            }
        }
    }
    cues.sort_by_key(|c| c.timestamp_ms);
    cues.dedup_by_key(|c| c.timestamp_ms);
    if let Some(first) = cues.first_mut() {
        // Segment 0 starts at 0 so the playlist covers the whole timeline.
        first.timestamp_ms = 0;
    }
    cues
}

/// Returns `true` when `path` starts like an ISO-BMFF file (`ftyp` or a leading `moov`).
pub fn looks_like_mp4(path: &Path) -> bool {
    let Ok(mut f) = File::open(path) else {
        return false;
    };
    let mut head = [0u8; 8];
    if f.read_exact(&mut head).is_err() {
        return false;
    }
    matches!(
        &head[4..8],
        b"ftyp" | b"moov" | b"free" | b"wide" | b"mdat" | b"skip"
    )
}

// ---------------------------------------------------------------------------------------
// Box parsing
// ---------------------------------------------------------------------------------------

fn read_moov<R: Read + Seek>(reader: &mut R, file_size: u64) -> CaramelResult<Vec<u8>> {
    let mut pos = 0u64;
    while pos + 8 <= file_size {
        reader.seek(SeekFrom::Start(pos))?;
        let mut hdr = [0u8; 8];
        reader.read_exact(&mut hdr)?;
        let mut size = u64::from(u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]));
        let kind = [hdr[4], hdr[5], hdr[6], hdr[7]];
        let mut header_len = 8u64;
        if size == 1 {
            let mut large = [0u8; 8];
            reader.read_exact(&mut large)?;
            size = u64::from_be_bytes(large);
            header_len = 16;
        } else if size == 0 {
            size = file_size - pos;
        }
        if size < header_len {
            return Err(CaramelError::Validation("invalid MP4 box size".into()));
        }
        if &kind == b"moov" {
            let body_len = size - header_len;
            if body_len > MAX_MOOV_BYTES {
                return Err(CaramelError::Validation("MP4 moov box too large".into()));
            }
            let mut body = vec![0u8; body_len as usize];
            reader.read_exact(&mut body)?;
            return Ok(body);
        }
        pos = pos.saturating_add(size);
    }
    Err(CaramelError::Validation("MP4 has no moov box".into()))
}

/// Iterates the child boxes of `data` as `(type, body)`. Stops at the first malformed box.
fn iter_boxes(data: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    let mut pos = 0usize;
    std::iter::from_fn(move || {
        if pos + 8 > data.len() {
            return None;
        }
        let size32 = u32::from_be_bytes(data[pos..pos + 4].try_into().ok()?) as usize;
        let kind: [u8; 4] = data[pos + 4..pos + 8].try_into().ok()?;
        let (size, header) = match size32 {
            0 => (data.len() - pos, 8),
            1 => {
                let large = u64::from_be_bytes(data.get(pos + 8..pos + 16)?.try_into().ok()?);
                (usize::try_from(large).ok()?, 16)
            }
            n => (n, 8),
        };
        if size < header || pos + size > data.len() {
            return None;
        }
        let body = &data[pos + header..pos + size];
        pos += size;
        Some((kind, body))
    })
}

/// Whether the scanner (`caramel_probe::mp4`) lists this `trak`, and so counts it in its stream
/// indices: an `hdlr` box with its name field, for video, sound or subtitles.
fn scanner_lists_trak(trak: &[u8]) -> bool {
    child(trak, b"mdia")
        .and_then(|mdia| child(mdia, b"hdlr"))
        .filter(|hdlr| hdlr.len() >= 24)
        .and_then(|hdlr| hdlr.get(8..12))
        .is_some_and(|handler| matches!(handler, b"vide" | b"soun" | b"subt" | b"text" | b"sbtl"))
}

fn child<'a>(data: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    iter_boxes(data).find(|(k, _)| k == kind).map(|(_, b)| b)
}

fn be16(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(d.get(at..at + 2)?.try_into().ok()?))
}
fn be32(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(d.get(at..at + 4)?.try_into().ok()?))
}
fn be64(d: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(d.get(at..at + 8)?.try_into().ok()?))
}

fn parse_mvhd(b: &[u8]) -> Option<(u32, u64)> {
    if *b.first()? == 1 {
        Some((be32(b, 20)?, be64(b, 24)?))
    } else {
        Some((be32(b, 12)?, u64::from(be32(b, 16)?)))
    }
}

fn parse_trak(
    trak: &[u8],
    movie_timescale: u32,
) -> CaramelResult<Option<(MkvTrack, TrackSamples)>> {
    let bad = |what: &str| CaramelError::Validation(format!("invalid MP4 {what}"));
    let Some(tkhd) = child(trak, b"tkhd") else {
        return Ok(None);
    };
    let track_id = if tkhd.first() == Some(&1) {
        be32(tkhd, 20)
    } else {
        be32(tkhd, 12)
    }
    .ok_or_else(|| bad("tkhd"))?;
    let quarter_turns = quarter_turns(tkhd);
    let Some(mdia) = child(trak, b"mdia") else {
        return Ok(None);
    };
    let mdhd = child(mdia, b"mdhd").ok_or_else(|| bad("mdhd"))?;
    let (timescale, lang_at) = if mdhd.first() == Some(&1) {
        (be32(mdhd, 20), 32)
    } else {
        (be32(mdhd, 12), 20)
    };
    let timescale = timescale.ok_or_else(|| bad("mdhd"))?.max(1);
    let language = be16(mdhd, lang_at).and_then(decode_language);
    let handler: [u8; 4] = child(mdia, b"hdlr")
        .and_then(|h| h.get(8..12))
        .and_then(|s| s.try_into().ok())
        .unwrap_or(*b"    ");
    let kind = match &handler {
        b"vide" => TrackKind::Video,
        b"soun" => TrackKind::Audio,
        _ => return Ok(None),
    };
    let Some(stbl) = child(mdia, b"minf").and_then(|m| child(m, b"stbl")) else {
        return Ok(None);
    };
    let Some(entry) = child(stbl, b"stsd").and_then(first_sample_entry) else {
        return Ok(None);
    };

    let mut track = MkvTrack {
        track_number: u64::from(track_id),
        kind,
        codec: MkvCodec::Other(String::from_utf8_lossy(&entry.0).into_owned()),
        codec_id: String::from_utf8_lossy(&entry.0).into_owned(),
        codec_private: Vec::new(),
        default_duration_ns: None,
        is_default: true,
        language,
        name: None,
        width: None,
        height: None,
        sample_rate: None,
        channels: None,
        bit_depth: None,
        header_strip_bytes: Vec::new(),
        zlib_compressed: false,
        dv_config: None,
        codec_delay_ns: 0,
        quarter_turns,
    };
    parse_sample_entry(&entry.0, entry.1, &mut track);
    let pcm = (kind == TrackKind::Audio)
        .then(|| PcmFormat::from_sample_entry(&entry.0, entry.1))
        .flatten();
    if let Some(format) = &pcm {
        describe_pcm(format, timescale, &mut track);
    }

    let samples = pcm
        .and_then(|format| parse_pcm_sample_table(stbl, format.frame_bytes()))
        .unwrap_or_else(|| parse_sample_table(stbl))
        .ok_or_else(|| bad("sample table"))?;
    let lossless_sound = track.codec == MkvCodec::Alac || track.codec.is_pcm();
    let (media_time, delay_ticks_movie) = child(trak, b"edts")
        .and_then(|e| child(e, b"elst"))
        .and_then(parse_elst)
        .unwrap_or((0, 0));
    let delay_ns =
        delay_ticks_movie.saturating_mul(1_000_000_000) / u64::from(movie_timescale.max(1));

    if kind == TrackKind::Video && samples.len() > 1 {
        let span = samples[samples.len() - 1]
            .dts
            .saturating_sub(samples[0].dts);
        let per = span / (samples.len() as u64 - 1);
        if per > 0 {
            track.default_duration_ns = Some(per * 1_000_000_000 / u64::from(timescale));
        }
    }

    Ok(Some((
        track,
        TrackSamples {
            track_number: u64::from(track_id),
            kind,
            timescale,
            media_time,
            delay_ns,
            lossless_sound,
            samples,
        },
    )))
}

/// How many quarter turns clockwise the picture is to be shown with (a phone held upright films
/// a lying picture), from the matrix of `tkhd`; 0 for any other matrix.
fn quarter_turns(tkhd: &[u8]) -> u8 {
    let matrix_at = if tkhd.first() == Some(&1) { 52 } else { 40 };
    // The matrix is `a b u c d v x y w`; one is 0x10000 in `a` to `d`.
    let [a, b, c, d] =
        [0, 4, 12, 16].map(|at| be32(tkhd, matrix_at + at).map(|v| v.cast_signed() >> 16));
    match [a, b, c, d] {
        [Some(0), Some(1), Some(-1), Some(0)] => 1,
        [Some(-1), Some(0), Some(0), Some(-1)] => 2,
        [Some(0), Some(-1), Some(1), Some(0)] => 3,
        _ => 0,
    }
}

/// ISO-639-2/T packed language (three 5-bit letters).
fn decode_language(packed: u16) -> Option<String> {
    let chars: Vec<u8> = [10u16, 5, 0]
        .iter()
        .map(|shift| (((packed >> shift) & 0x1F) as u8).wrapping_add(0x60))
        .collect();
    if chars.iter().all(u8::is_ascii_lowercase) {
        let s = String::from_utf8(chars).ok()?;
        (s != "und").then_some(s)
    } else {
        None
    }
}

/// Returns the first sample entry of `stsd` as `(fourcc, body)`.
fn first_sample_entry(stsd: &[u8]) -> Option<([u8; 4], &[u8])> {
    iter_boxes(stsd.get(8..)?).next()
}

fn parse_sample_entry(fourcc: &[u8; 4], body: &[u8], track: &mut MkvTrack) {
    match fourcc {
        b"avc1" | b"avc3" | b"hvc1" | b"hev1" | b"dvh1" | b"dvhe" => {
            track.width = be16(body, 24).map(u32::from);
            track.height = be16(body, 26).map(u32::from);
            let children = body.get(78..).unwrap_or_default();
            let (config_box, codec) = if matches!(fourcc, b"avc1" | b"avc3") {
                (b"avcC", MkvCodec::H264)
            } else {
                (b"hvcC", MkvCodec::Hevc)
            };
            if let Some(cfg) = child(children, config_box) {
                track.codec = codec;
                track.codec_private = cfg.to_vec();
            }
            track.dv_config = [b"dvcC", b"dvvC", b"dvwC"]
                .iter()
                .find_map(|k| child(children, k))
                .map(<[u8]>::to_vec);
        }
        b"av01" | b"vp09" => {
            track.width = be16(body, 24).map(u32::from);
            track.height = be16(body, 26).map(u32::from);
            let children = body.get(78..).unwrap_or_default();
            let (config_box, codec) = if fourcc == b"av01" {
                (b"av1C", MkvCodec::Av1)
            } else {
                (b"vpcC", MkvCodec::Vp9)
            };
            if let Some(cfg) = child(children, config_box) {
                track.codec = codec;
                track.codec_private = cfg.to_vec();
            }
        }
        b"apco" | b"apcs" | b"apcn" | b"apch" | b"ap4h" | b"ap4x" => {
            track.width = be16(body, 24).map(u32::from);
            track.height = be16(body, 26).map(u32::from);
            track.codec = MkvCodec::ProRes;
        }
        b"mp4a" | b"ac-3" | b"ec-3" | b"dtsc" | b"dtsh" | b"dtsl" | b"dtse" | b"dtsx" | b"fLaC"
        | b"Opus" | b".mp3" | b"alac" => {
            let version = be16(body, 8).unwrap_or(0);
            track.channels = be16(body, 16);
            track.bit_depth = be16(body, 18);
            track.sample_rate = be32(body, 24).map(|r| r >> 16).filter(|r| *r > 0);
            let extra = match version {
                1 => 16,
                2 => 36,
                _ => 0,
            };
            let children = body.get(28 + extra..).unwrap_or_default();
            match fourcc {
                b"mp4a" => {
                    if let Some((obj_type, dsi)) =
                        // QuickTime puts it one box deeper.
                        child(children, b"esds")
                            .or_else(|| child(child(children, b"wave")?, b"esds"))
                            .and_then(esds_decoder_config)
                    {
                        if matches!(obj_type, 0x69 | 0x6B) {
                            track.codec = MkvCodec::Mp3;
                        } else if let Some(asc) = dsi {
                            track.codec = MkvCodec::Aac;
                            track.codec_private = asc;
                        }
                    }
                }
                b".mp3" => {
                    track.codec = MkvCodec::Mp3;
                }
                b"alac" => {
                    // The box has the name of the entry, and QuickTime puts it one box deeper.
                    let Some(cookie) = child(children, b"alac")
                        .or_else(|| child(child(children, b"wave")?, b"alac"))
                        .and_then(|b| b.get(4..))
                        .filter(|cookie| cookie.len() >= 24)
                    else {
                        return;
                    };
                    track.codec = MkvCodec::Alac;
                    // `ALACSpecificConfig`: the entry's own 16-bit rate cannot say 96 kHz.
                    track.bit_depth = Some(u16::from(cookie[5]));
                    track.channels = Some(u16::from(cookie[9]));
                    track.sample_rate = be32(cookie, 20).filter(|r| *r > 0);
                    track.codec_private = cookie.to_vec();
                }
                b"fLaC" => {
                    track.codec = MkvCodec::Flac;
                    // `dfLa` is a FullBox (4-byte version+flags) followed by FLAC metadata blocks.
                    track.codec_private = child(children, b"dfLa")
                        .and_then(|b| b.get(4..))
                        .map(<[u8]>::to_vec)
                        .unwrap_or_default();
                }
                b"Opus" => {
                    track.codec = MkvCodec::Opus;
                    track.codec_private = child(children, b"dOps")
                        .map(<[u8]>::to_vec)
                        .unwrap_or_default();
                }
                b"ac-3" => {
                    track.codec = MkvCodec::Ac3;
                    track.codec_private = child(children, b"dac3")
                        .map(<[u8]>::to_vec)
                        .unwrap_or_default();
                }
                b"ec-3" => {
                    track.codec = MkvCodec::Eac3;
                    track.codec_private = child(children, b"dec3")
                        .map(<[u8]>::to_vec)
                        .unwrap_or_default();
                }
                _ => {
                    track.codec = MkvCodec::Dts;
                    track.codec_private = child(children, b"ddts")
                        .map(<[u8]>::to_vec)
                        .unwrap_or_default();
                }
            }
        }
        _ => {}
    }
}

/// Fills `track` in for uncompressed sound.
fn describe_pcm(format: &PcmFormat, timescale: u32, track: &mut MkvTrack) {
    track.codec = match (format.encoding, format.little_endian) {
        (PcmEncoding::SignedInt, _) if format.bits == 8 => MkvCodec::PcmS8,
        (PcmEncoding::SignedInt, true) => MkvCodec::PcmIntLe,
        (PcmEncoding::SignedInt, false) => MkvCodec::PcmIntBe,
        (PcmEncoding::UnsignedInt, _) => MkvCodec::PcmIntLe,
        (PcmEncoding::Float, true) => MkvCodec::PcmFloatLe,
        (PcmEncoding::Float, false) => MkvCodec::PcmFloatBe,
        (PcmEncoding::ALaw, _) => MkvCodec::PcmALaw,
        (PcmEncoding::MuLaw, _) => MkvCodec::PcmMuLaw,
    };
    track.bit_depth = Some(format.bits);
    track.channels = Some(format.channels);
    // A tick is one moment of sound, when the entry does not give the rate.
    track.sample_rate = Some(format.sample_rate.unwrap_or(timescale));
    track.codec_private.clone_from(&format.channel_order);
}

/// Extracts `(objectTypeIndication, Option<DecoderSpecificInfo>)` from an `esds` body.
fn esds_decoder_config(esds: &[u8]) -> Option<(u8, Option<Vec<u8>>)> {
    let mut d = esds.get(4..)?; // version + flags
    fn descriptor(d: &[u8]) -> Option<(u8, usize, usize)> {
        let tag = *d.first()?;
        let mut len = 0usize;
        let mut i = 1;
        loop {
            let b = *d.get(i)?;
            len = (len << 7) | usize::from(b & 0x7F);
            i += 1;
            if b & 0x80 == 0 || i > 4 {
                break;
            }
        }
        Some((tag, i, len))
    }
    // ES_Descriptor (0x03)
    let (tag, hdr, _) = descriptor(d)?;
    if tag != 0x03 {
        return None;
    }
    d = d.get(hdr..)?;
    let flags = *d.get(2)?;
    let mut skip = 3;
    if flags & 0x80 != 0 {
        skip += 2;
    }
    if flags & 0x40 != 0 {
        skip += 1 + usize::from(*d.get(skip)?);
    }
    if flags & 0x20 != 0 {
        skip += 2;
    }
    d = d.get(skip..)?;
    // DecoderConfigDescriptor (0x04)
    let (tag, hdr, _) = descriptor(d)?;
    if tag != 0x04 {
        return None;
    }
    let obj_type = *d.get(hdr)?;
    let dsi = d.get(hdr + 13..).and_then(|rest| {
        let (tag, hdr, len) = descriptor(rest)?;
        if tag != 0x05 {
            return None;
        }
        Some(rest.get(hdr..hdr + len)?.to_vec())
    });
    Some((obj_type, dsi))
}

/// Returns `(media_time, leading empty edit duration in movie ticks)`.
fn parse_elst(b: &[u8]) -> Option<(i64, u64)> {
    let version = *b.first()?;
    let count = be32(b, 4)? as usize;
    let mut at = 8;
    let mut delay = 0u64;
    for _ in 0..count.min(16) {
        let (duration, media_time) = if version == 1 {
            let d = be64(b, at)?;
            let m = be64(b, at + 8)? as i64;
            at += 20;
            (d, m)
        } else {
            let d = u64::from(be32(b, at)?);
            let m = i64::from(be32(b, at + 4)? as i32);
            at += 12;
            (d, m)
        };
        if media_time == -1 {
            delay = delay.saturating_add(duration);
        } else {
            return Some((media_time, delay));
        }
    }
    Some((0, delay))
}

/// Where each chunk of a track of `n` samples starts, and how many samples it holds; an item is
/// `None` where the table is cut. Read as it is asked for: the count in a file may be a lie, and
/// uncompressed sound has far more samples than any other track.
fn chunk_runs(stbl: &[u8], n: usize) -> Option<impl Iterator<Item = Option<(u64, u32)>> + use<'_>> {
    // Chunk offsets.
    let (offsets, wide) = match child(stbl, b"stco") {
        Some(stco) => (stco, false),
        None => (child(stbl, b"co64")?, true),
    };
    let count = (be32(offsets, 4)? as usize).min(n.max(1).saturating_mul(2));
    let offset_of = move |i: usize| {
        if wide {
            be64(offsets, 8 + i * 8)
        } else {
            be32(offsets, 8 + i * 4).map(u64::from)
        }
    };

    // Sample-to-chunk runs: (first_chunk (1-based), samples_per_chunk).
    let stsc = child(stbl, b"stsc")?;
    let runs: Vec<(u32, u32)> = (0..be32(stsc, 4)? as usize)
        .map(|i| Some((be32(stsc, 8 + i * 12)?, be32(stsc, 12 + i * 12)?)))
        .collect::<Option<_>>()?;

    // The format wants the runs in ascending chunk order; that lets one cursor follow the
    // chunks instead of a search through every run for each chunk.
    if !runs.is_sorted_by(|a, b| a.0 < b.0) {
        return None;
    }

    let mut run = 0usize;
    Some((0..count).zip(1u32..).map(move |(i, chunk_no)| {
        while runs
            .get(run + 1)
            .is_some_and(|(first, _)| *first <= chunk_no)
        {
            run += 1;
        }
        let per_chunk = runs
            .get(run)
            .filter(|(first, _)| *first <= chunk_no)
            .map_or(0, |(_, spc)| *spc);
        Some((offset_of(i)?, per_chunk))
    }))
}

/// The sample table of an uncompressed track whose samples are one moment of sound each, as
/// QuickTime writes them: 48,000 a second, put together here in blocks of
/// [`PCM_BLOCK_FRAMES`]. The outer `None`: the samples are longer, [`parse_sample_table`]
/// reads them. The inner one: a broken table.
fn parse_pcm_sample_table(stbl: &[u8], frame_bytes: u32) -> Option<Option<Vec<Sample>>> {
    let one_tick_each = child(stbl, b"stts")
        .and_then(|stts| be32(stts, 12))
        .is_some_and(|delta| delta == 1);
    // The size `stsz` gives is not looked at: QuickTime files say 1 for any uncompressed sound.
    let frames = child(stbl, b"stsz").and_then(|stsz| be32(stsz, 8));
    let (true, Some(frames)) = (one_tick_each, frames) else {
        return None;
    };
    Some(pcm_blocks(stbl, frames, frame_bytes))
}

fn pcm_blocks(stbl: &[u8], frames: u32, frame_bytes: u32) -> Option<Vec<Sample>> {
    // Every chunk with sound makes a block or more: a file with too many is refused before any
    // is kept.
    let chunks = child(stbl, b"stco").or_else(|| child(stbl, b"co64"))?;
    if be32(chunks, 4)? as usize > MAX_SAMPLES_PER_TRACK {
        return None;
    }
    let mut samples = Vec::new();
    let mut done = 0u32;
    for chunk in chunk_runs(stbl, frames as usize)? {
        let (mut offset, per_chunk) = chunk?;
        let mut left = per_chunk.min(frames - done);
        while left > 0 {
            if samples.len() >= MAX_SAMPLES_PER_TRACK {
                return None;
            }
            let block = left.min(PCM_BLOCK_FRAMES);
            let size = block.checked_mul(frame_bytes)?;
            samples.push(Sample {
                offset,
                size,
                dts: u64::from(done),
                cto: 0,
                sync: true,
            });
            offset = offset.saturating_add(u64::from(size));
            done += block;
            left -= block;
        }
    }
    (done == frames).then_some(samples)
}

fn parse_sample_table(stbl: &[u8]) -> Option<Vec<Sample>> {
    // Sample sizes.
    let sizes: Vec<u32> = if let Some(stsz) = child(stbl, b"stsz") {
        let fixed = be32(stsz, 4)?;
        let count = be32(stsz, 8)? as usize;
        if count > MAX_SAMPLES_PER_TRACK {
            return None;
        }
        if fixed != 0 {
            vec![fixed; count]
        } else {
            (0..count)
                .map(|i| be32(stsz, 12 + i * 4))
                .collect::<Option<_>>()?
        }
    } else {
        let stz2 = child(stbl, b"stz2")?;
        let field = *stz2.get(7)?;
        let count = be32(stz2, 8)? as usize;
        if count > MAX_SAMPLES_PER_TRACK {
            return None;
        }
        (0..count)
            .map(|i| match field {
                4 => stz2
                    .get(12 + i / 2)
                    .map(|b| u32::from(if i % 2 == 0 { b >> 4 } else { b & 0x0F })),
                8 => stz2.get(12 + i).map(|b| u32::from(*b)),
                16 => be16(stz2, 12 + i * 2).map(u32::from),
                _ => None,
            })
            .collect::<Option<_>>()?
    };
    let n = sizes.len();

    let mut samples = Vec::with_capacity(n);
    for chunk in chunk_runs(stbl, n)? {
        let (mut offset, per_chunk) = chunk?;
        let from = samples.len();
        for &size in sizes[from..].iter().take(per_chunk as usize) {
            samples.push(Sample {
                offset,
                size,
                dts: 0,
                cto: 0,
                sync: true,
            });
            offset = offset.saturating_add(u64::from(size));
        }
        if samples.len() >= n {
            break;
        }
    }
    if samples.len() != n {
        return None;
    }

    // Decode times.
    let stts = child(stbl, b"stts")?;
    let mut i = 0usize;
    let mut dts = 0u64;
    for e in 0..be32(stts, 4)? as usize {
        let count = be32(stts, 8 + e * 8)? as usize;
        let delta = u64::from(be32(stts, 12 + e * 8)?);
        for _ in 0..count {
            if i >= n {
                break;
            }
            samples[i].dts = dts;
            dts += delta;
            i += 1;
        }
    }
    for s in samples.iter_mut().skip(i) {
        s.dts = dts;
    }

    // Composition offsets.
    if let Some(ctts) = child(stbl, b"ctts") {
        let mut i = 0usize;
        for e in 0..be32(ctts, 4)? as usize {
            let count = be32(ctts, 8 + e * 8)? as usize;
            // Version 0 is unsigned on paper, but writers use it for signed offsets too.
            let cto = be32(ctts, 12 + e * 8)? as i32;
            for _ in 0..count {
                if i >= n {
                    break;
                }
                samples[i].cto = cto;
                i += 1;
            }
        }
    }

    // Sync samples (absent `stss` = every sample is a sync sample).
    if let Some(stss) = child(stbl, b"stss") {
        for s in &mut samples {
            s.sync = false;
        }
        for e in 0..be32(stss, 4)? as usize {
            let number = be32(stss, 8 + e * 4)? as usize;
            if let Some(s) = number.checked_sub(1).and_then(|k| samples.get_mut(k)) {
                s.sync = true;
            }
        }
    }

    Some(samples)
}

/// Samples of the `ordinal`-th subtitle track (handler `subt`, `text` or `sbtl`, counted in
/// file order from 0) whose start lies in `[start_ms, end_ms)`, as
/// `(sample entry fourcc, [(start_ns, duration_ns, payload)])`. `None` when there is no such
/// track.
pub fn read_subtitle_samples(
    path: &Path,
    ordinal: usize,
    start_ms: u64,
    end_ms: u64,
) -> CaramelResult<Option<SparseSamples>> {
    let file = File::open(path)?;
    let file_size = file.metadata()?.len();
    let mut reader = TrackedReader::with_capacity(8 * 1024, file);
    let moov = read_moov(&mut reader, file_size)?;
    let movie_timescale = child(&moov, b"mvhd")
        .and_then(parse_mvhd)
        .map_or(1000, |(ts, _)| ts.max(1));

    let Some(trak) = iter_boxes(&moov)
        .filter(|(k, _)| k == b"trak")
        .map(|(_, b)| b)
        .filter(|trak| {
            let handler = child(trak, b"mdia")
                .and_then(|m| child(m, b"hdlr"))
                .and_then(|h| h.get(8..12));
            matches!(handler, Some(b"subt" | b"text" | b"sbtl"))
        })
        .nth(ordinal)
    else {
        return Ok(None);
    };

    let bad = || CaramelError::Validation("invalid MP4 subtitle track".into());
    let mdia = child(trak, b"mdia").ok_or_else(bad)?;
    let mdhd = child(mdia, b"mdhd").ok_or_else(bad)?;
    let timescale = if mdhd.first() == Some(&1) {
        be32(mdhd, 20)
    } else {
        be32(mdhd, 12)
    }
    .ok_or_else(bad)?
    .max(1);
    let stbl = child(mdia, b"minf")
        .and_then(|m| child(m, b"stbl"))
        .ok_or_else(bad)?;
    let fourcc = child(stbl, b"stsd")
        .and_then(first_sample_entry)
        .map(|(k, _)| k)
        .ok_or_else(bad)?;
    let samples = parse_sample_table(stbl).ok_or_else(bad)?;
    let (media_time, delay_movie) = child(trak, b"edts")
        .and_then(|e| child(e, b"elst"))
        .and_then(parse_elst)
        .unwrap_or((0, 0));
    let track = TrackSamples {
        track_number: 0,
        kind: TrackKind::Subtitle,
        timescale,
        media_time,
        delay_ns: delay_movie.saturating_mul(1_000_000_000) / u64::from(movie_timescale),
        lossless_sound: false,
        samples,
    };

    let (from, to) = timed_range(&track, start_ms, end_ms);
    let mut out = Vec::new();
    let mut kept_bytes = 0u64;
    for i in from..to {
        let s = track.samples[i];
        if s.size == 0
            || s.offset
                .checked_add(u64::from(s.size))
                .is_none_or(|end| end > file_size)
        {
            continue;
        }
        // The same total as for Matroska subtitle tracks, counted before each buffer.
        kept_bytes = kept_bytes.saturating_add(u64::from(s.size));
        if kept_bytes > MAX_SPARSE_READ_BYTES {
            return Err(CaramelError::Validation(format!(
                "the subtitle track holds more than {MAX_SPARSE_READ_BYTES} bytes in the requested range"
            )));
        }
        reader.seek(SeekFrom::Start(s.offset))?;
        let mut data = vec![0u8; s.size as usize];
        reader.read_exact(&mut data)?;
        out.push((track.pts_ns(&s), track.duration_ns(i), data));
    }
    Ok(Some((fourcc, out)))
}

/// A sparse track's samples: sample entry fourcc, then `(start_ns, duration_ns, payload)`.
pub type SparseSamples = ([u8; 4], Vec<(u64, Option<u64>, Vec<u8>)>);

#[cfg(test)]
mod sample_table_tests {
    use super::*;

    fn boxed(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(body);
        out
    }

    /// A sample table of `chunks` chunks at offsets 1000, 2000, … with one-byte samples and
    /// the given `(first_chunk, samples_per_chunk)` runs.
    fn sample_table(samples: u32, chunks: u32, runs: &[(u32, u32)]) -> Vec<u8> {
        let mut stsz = vec![0u8; 4];
        stsz.extend_from_slice(&1u32.to_be_bytes());
        stsz.extend_from_slice(&samples.to_be_bytes());
        let mut stco = vec![0u8; 4];
        stco.extend_from_slice(&chunks.to_be_bytes());
        for chunk in 0..chunks {
            stco.extend_from_slice(&((chunk + 1) * 1000).to_be_bytes());
        }
        let mut stsc = vec![0u8; 4];
        stsc.extend_from_slice(&(runs.len() as u32).to_be_bytes());
        for (first, per_chunk) in runs {
            stsc.extend_from_slice(&first.to_be_bytes());
            stsc.extend_from_slice(&per_chunk.to_be_bytes());
            stsc.extend_from_slice(&1u32.to_be_bytes());
        }
        let mut stbl = boxed(b"stsz", &stsz);
        stbl.extend(boxed(b"stco", &stco));
        stbl.extend(boxed(b"stsc", &stsc));
        let mut stts = vec![0u8; 4];
        stts.extend_from_slice(&1u32.to_be_bytes());
        stts.extend_from_slice(&samples.to_be_bytes());
        stts.extend_from_slice(&1u32.to_be_bytes());
        stbl.extend(boxed(b"stts", &stts));
        stbl
    }

    #[test]
    fn each_chunk_takes_the_last_run_that_starts_at_or_before_it() {
        // Chunks 1-2 hold 2 samples each, chunk 3 holds 1, chunks 4-5 hold 3 each.
        let stbl = sample_table(11, 5, &[(1, 2), (3, 1), (4, 3)]);
        let offsets: Vec<u64> = parse_sample_table(&stbl)
            .expect("table")
            .iter()
            .map(|s| s.offset)
            .collect();
        assert_eq!(
            offsets,
            [
                1000, 1001, 2000, 2001, 3000, 4000, 4001, 4002, 5000, 5001, 5002
            ]
        );

        // A first run that starts after chunk 1 leaves the chunks before it empty.
        let stbl = sample_table(2, 3, &[(3, 2)]);
        let offsets: Vec<u64> = parse_sample_table(&stbl)
            .expect("table")
            .iter()
            .map(|s| s.offset)
            .collect();
        assert_eq!(offsets, [3000, 3001]);
    }

    #[test]
    fn runs_out_of_order_are_refused() {
        assert!(parse_sample_table(&sample_table(4, 4, &[(2, 1), (1, 1)])).is_none());
        assert!(parse_sample_table(&sample_table(4, 4, &[(1, 1), (1, 2)])).is_none());
    }

    #[test]
    fn as_many_runs_as_chunks_are_resolved_in_one_pass() {
        // 300,000 chunks and as many runs: 45 billion comparisons when every chunk searches
        // the runs again, which no test run would wait for.
        let count = 300_000u32;
        let runs: Vec<(u32, u32)> = (1..=count).map(|chunk| (chunk, 1)).collect();
        let samples = parse_sample_table(&sample_table(count, count, &runs)).expect("table");
        assert_eq!(samples.len(), count as usize);
        assert_eq!(
            samples.last().map(|s| s.offset),
            Some(u64::from(count) * 1000)
        );
    }

    #[test]
    fn uncompressed_sound_is_read_in_blocks() {
        // `sample_table` gives every chunk 1000 bytes: chunks 1 and 2 hold 5,000 moments of 4
        // bytes, chunk 3 the last 10.
        let stbl = sample_table(10_010, 3, &[(1, 5_000)]);
        let blocks = parse_pcm_sample_table(&stbl, 4)
            .expect("one tick for each sample")
            .expect("table");
        let read: Vec<_> = blocks.iter().map(|s| (s.dts, s.offset, s.size)).collect();
        assert_eq!(
            read,
            [
                (0, 1_000, 16_384),
                (4_096, 17_384, 3_616),
                (5_000, 2_000, 16_384),
                (9_096, 18_384, 3_616),
                (10_000, 3_000, 40),
            ]
        );
    }

    #[test]
    fn an_uncompressed_track_declared_huge_is_bounded() {
        // Four billion moments in one chunk: more blocks than memory should hold.
        let stbl = sample_table(u32::MAX, 1, &[(1, u32::MAX)]);
        let blocks = parse_pcm_sample_table(&stbl, 512)
            .expect("one tick for each sample")
            .expect("a million blocks");
        assert!(blocks.len() <= 1 << 20);
        // Chunks that do not hold what is declared, and a block over 4 GiB.
        assert_eq!(
            parse_pcm_sample_table(&sample_table(100, 2, &[(1, 10)]), 4).map(|t| t.is_none()),
            Some(true)
        );
        assert_eq!(
            parse_pcm_sample_table(&stbl, u32::MAX).map(|t| t.is_none()),
            Some(true)
        );
    }
}
