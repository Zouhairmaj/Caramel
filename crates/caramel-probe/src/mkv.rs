//! Pure-Rust EBML / Matroska (`.mkv`, `.webm`) binary header parser.
//!
//! Reads only `EBML`, `Segment` → `SeekHead`, `Info`, and `Tracks`, skipping `Cluster` and other
//! payload elements via `Seek` so multi-gigabyte files probe in sub-millisecond time.

use std::io::{Read, Seek, SeekFrom};

use caramel_core::{
    CaramelError, CaramelResult, HdrFormat, MAX_CACHED_MKV_CUES, MkvCuePoint, TrackKind,
};

use crate::{
    ProbeResult, ProbedChapter, ProbedTrack, classify_hdr, compute_bitrate_bps, finish_chapters,
    normalize_language, normalize_title, parse_dv_profile,
};

// Top-level & Segment EBML IDs
const ID_EBML: u32 = 0x1A45_DFA3;
const ID_DOC_TYPE: u32 = 0x4282;
const ID_SEGMENT: u32 = 0x1853_8067;
const ID_SEEK_HEAD: u32 = 0x114D_9B74;
const ID_SEEK: u32 = 0x4DBB;
const ID_SEEK_ID: u32 = 0x53AB;
const ID_SEEK_POSITION: u32 = 0x53AC;
const ID_INFO: u32 = 0x1549_A966;
const ID_TIMESTAMP_SCALE: u32 = 0x002A_D7B1;
const ID_DURATION: u32 = 0x4489;
const ID_TRACKS: u32 = 0x1654_AE6B;
const ID_CUES: u32 = 0x1C53_BB6B;
const ID_CLUSTER: u32 = 0x1F43_B675;

// Chapters & children IDs
const ID_CHAPTERS: u32 = 0x1043_A770;
const ID_EDITION_ENTRY: u32 = 0x45B9;
const ID_EDITION_FLAG_DEFAULT: u32 = 0x45DB;
const ID_EDITION_FLAG_ORDERED: u32 = 0x45DD;
const ID_CHAPTER_ATOM: u32 = 0xB6;
const ID_CHAPTER_TIME_START: u32 = 0x91;
const ID_CHAPTER_TIME_END: u32 = 0x92;
const ID_CHAPTER_FLAG_HIDDEN: u32 = 0x98;
const ID_CHAPTER_FLAG_ENABLED: u32 = 0x4598;
const ID_CHAPTER_DISPLAY: u32 = 0x80;
const ID_CHAP_STRING: u32 = 0x85;
/// Maximum chapters kept per file (a feature film rarely has more than ~50).
const MAX_CHAPTERS: usize = 512;
/// Most secondary SeekHeads followed from the first one.
const MAX_FOLLOWED_SEEK_HEADS: usize = 4;

// Cues & children IDs
const ID_CUE_POINT: u32 = 0xBB;
const ID_CUE_TIME: u32 = 0xB3;
const ID_CUE_TRACK_POSITIONS: u32 = 0xB7;
const ID_CUE_TRACK: u32 = 0xF7;
const ID_CUE_CLUSTER_POSITION: u32 = 0xF1;

// TrackEntry & children IDs
const ID_TRACK_ENTRY: u32 = 0xAE;
const ID_TRACK_NUMBER: u32 = 0xD7;
const ID_CODEC_PRIVATE: u32 = 0x63A2;
const ID_SIMPLE_BLOCK: u32 = 0xA3;
const ID_BLOCK_GROUP: u32 = 0xA0;
const ID_BLOCK: u32 = 0xA1;
const ID_TRACK_TYPE: u32 = 0x83;
const ID_FLAG_DEFAULT: u32 = 0x88;
const ID_FLAG_FORCED: u32 = 0x55AA;
const ID_NAME: u32 = 0x536E;
const ID_LANGUAGE: u32 = 0x0022_B59C;
const ID_LANGUAGE_BCP47: u32 = 0x0022_B59D;
const ID_CODEC_ID: u32 = 0x86;
const ID_VIDEO: u32 = 0xE0;
const ID_PIXEL_WIDTH: u32 = 0xB0;
const ID_PIXEL_HEIGHT: u32 = 0xBA;
const ID_COLOUR: u32 = 0x55B0;
const ID_TRANSFER_CHARACTERISTICS: u32 = 0x55BA;
const ID_PRIMARIES: u32 = 0x55BB;
const ID_AUDIO: u32 = 0xE1;
const ID_CHANNELS: u32 = 0x9F;
const ID_BLOCK_ADDITION_MAPPING: u32 = 0x41E4;
const ID_BLOCK_ADD_ID_TYPE: u32 = 0x41E7;
const ID_BLOCK_ADD_ID_EXTRA_DATA: u32 = 0x41ED;

// Dolby Vision BlockAddIDType fourccs
const DV_BLOCK_ADD_DVCC: u64 = 0x6476_6343; // "dvcC"
const DV_BLOCK_ADD_DVVC: u64 = 0x6476_7643; // "dvvC"
const DV_BLOCK_ADD_DVWC: u64 = 0x6476_7743; // "dvwC"

/// Maximum bytes we will read into memory for any single leaf string/binary element.
const MAX_LEAF_BYTES: u64 = 64 * 1024;
/// Maximum number of sibling elements to scan in a single container loop to prevent DoS.
const MAX_ELEMENTS_PER_LEVEL: usize = 4096;
/// Maximum `CuePoint` elements scanned when extracting `Cues` during probe.
/// Higher than `MAX_CACHED_MKV_CUES` so interleaved audio/subtitle cues do not crowd out video cues.
const MAX_PROBED_CUE_POINTS: usize = MAX_CACHED_MKV_CUES * 4;

#[derive(Debug, Clone, Copy)]
struct EbmlHeader {
    id: u32,
    size: Option<u64>,
    data_start: u64,
}

impl EbmlHeader {
    fn data_end(self, parent_end: u64) -> Option<u64> {
        self.size
            .map(|sz| self.data_start.saturating_add(sz).min(parent_end))
    }
}

/// Parses an EBML / Matroska / WebM stream into a [`ProbeResult`].
///
/// # Errors
/// Returns [`CaramelError::Validation`] on malformed EBML structure or missing `Segment`.
pub fn parse_mkv<R: Read + Seek>(reader: &mut R, size_bytes: u64) -> CaramelResult<ProbeResult> {
    reader.seek(SeekFrom::Start(0))?;

    let mut container = "mkv".to_string();
    let mut found_ebml = false;
    let mut segment_header: Option<EbmlHeader> = None;

    for _ in 0..MAX_ELEMENTS_PER_LEVEL {
        let pos = reader.stream_position()?;
        if pos >= size_bytes {
            break;
        }
        let header = read_element_header(reader, size_bytes)?;
        match header.id {
            ID_EBML => {
                found_ebml = true;
                let end = header.data_end(size_bytes).ok_or_else(|| {
                    CaramelError::Validation("EBML header has unknown size".into())
                })?;
                if let Some(doc_type) = parse_ebml_doc_type(reader, end)?
                    && doc_type.eq_ignore_ascii_case("webm")
                {
                    container = "webm".to_string();
                }
                reader.seek(SeekFrom::Start(end))?;
            }
            ID_SEGMENT => {
                segment_header = Some(header);
                break;
            }
            _ => {
                let Some(end) = header.data_end(size_bytes) else {
                    break;
                };
                reader.seek(SeekFrom::Start(end))?;
            }
        }
    }

    if !found_ebml {
        return Err(CaramelError::Validation(
            "invalid MKV: missing EBML header".into(),
        ));
    }

    let seg = segment_header
        .ok_or_else(|| CaramelError::Validation("invalid MKV: missing Segment element".into()))?;
    let segment_data_start = seg.data_start;
    let segment_end = seg.data_end(size_bytes).unwrap_or(size_bytes);

    let mut info_parsed = false;
    let mut tracks_parsed = false;
    let mut cues_parsed = false;
    let mut chapters_parsed = false;
    let mut chapters: Vec<ProbedChapter> = Vec::new();
    let mut timestamp_scale: u64 = 1_000_000;
    let mut raw_duration: Option<f64> = None;
    let mut tracks: Vec<ProbedTrack> = Vec::new();
    let mut hints: Vec<FrameHint> = Vec::new();
    let mut raw_cues: Vec<(u64, u64, u64)> = Vec::new();
    let mut first_cluster: Option<u64> = None;
    let mut seek_targets: Vec<(u32, u64)> = Vec::new();

    for _ in 0..MAX_ELEMENTS_PER_LEVEL {
        let pos = reader.stream_position()?;
        if pos >= segment_end || (info_parsed && tracks_parsed && cues_parsed && chapters_parsed) {
            break;
        }
        let Ok(header) = read_element_header(reader, segment_end) else {
            break;
        };

        match header.id {
            ID_INFO => {
                let end = header.data_end(segment_end).unwrap_or(segment_end);
                let (scale, dur) = parse_info(reader, end)?;
                if let Some(s) = scale {
                    timestamp_scale = s;
                }
                if dur.is_some() {
                    raw_duration = dur;
                }
                info_parsed = true;
                reader.seek(SeekFrom::Start(end))?;
            }
            ID_TRACKS => {
                let end = header.data_end(segment_end).unwrap_or(segment_end);
                (tracks, hints) = parse_tracks(reader, end)?;
                tracks_parsed = true;
                reader.seek(SeekFrom::Start(end))?;
            }
            ID_CUES => {
                let end = header.data_end(segment_end).unwrap_or(segment_end);
                if let Ok(parsed) = parse_cues_raw(reader, end, segment_data_start, timestamp_scale)
                {
                    raw_cues = parsed;
                    cues_parsed = true;
                }
                reader.seek(SeekFrom::Start(end))?;
            }
            ID_CHAPTERS => {
                let end = header.data_end(segment_end).unwrap_or(segment_end);
                if let Ok(parsed) = parse_chapters(reader, end) {
                    chapters = parsed;
                    chapters_parsed = true;
                }
                reader.seek(SeekFrom::Start(end))?;
            }
            ID_SEEK_HEAD => {
                let end = header.data_end(segment_end).unwrap_or(segment_end);
                parse_seek_head(reader, end, segment_data_start, &mut seek_targets)?;
                reader.seek(SeekFrom::Start(end))?;
            }
            ID_CLUSTER => {
                // Never scan Cluster payloads! If Info or Tracks are still missing, consult
                // SeekHead offsets (e.g., muxers that place Tracks/Info at the end of Segment).
                first_cluster = Some(pos);
                if !info_parsed || !tracks_parsed {
                    let mut idx = 0;
                    while idx < seek_targets.len() && idx < 64 {
                        let (target_id, abs_offset) = seek_targets[idx];
                        idx += 1;
                        if abs_offset >= segment_end {
                            continue;
                        }
                        if target_id == ID_INFO && !info_parsed {
                            reader.seek(SeekFrom::Start(abs_offset))?;
                            if let Ok(h) = read_element_header(reader, segment_end)
                                && h.id == ID_INFO
                            {
                                let end = h.data_end(segment_end).unwrap_or(segment_end);
                                let (scale, dur) = parse_info(reader, end)?;
                                if let Some(s) = scale {
                                    timestamp_scale = s;
                                }
                                if dur.is_some() {
                                    raw_duration = dur;
                                }
                                info_parsed = true;
                            }
                        } else if target_id == ID_TRACKS && !tracks_parsed {
                            reader.seek(SeekFrom::Start(abs_offset))?;
                            if let Ok(h) = read_element_header(reader, segment_end)
                                && h.id == ID_TRACKS
                            {
                                let end = h.data_end(segment_end).unwrap_or(segment_end);
                                (tracks, hints) = parse_tracks(reader, end)?;
                                tracks_parsed = true;
                            }
                        }
                    }
                }
                break;
            }
            _ => {
                let Some(end) = header.data_end(segment_end) else {
                    break;
                };
                if end <= pos {
                    break;
                }
                reader.seek(SeekFrom::Start(end))?;
            }
        }
    }

    // Dolby Atmos and HDR10+ are only signalled inside the coded frames: sample the first
    // ones. Failures here never fail the probe, the header data above stays valid.
    if hints.iter().any(|h| h.target.is_some()) {
        let cluster = match first_cluster {
            Some(pos) => Some(pos),
            None => find_first_cluster(reader, segment_end).unwrap_or(None),
        };
        if let Some(cluster_pos) = cluster {
            let _ = sample_first_frames(reader, cluster_pos, segment_end, &mut tracks, &mut hints);
        }
    }

    // Best-effort MKV Cues extraction via SeekHead (including secondary SeekHeads) so
    // caramel-scanner can cache the seek index in SQLite without ever scanning Clusters.
    if (!cues_parsed || !chapters_parsed) && !seek_targets.is_empty() {
        let mut visited_seek_heads = Vec::new();
        let mut idx = 0;
        while idx < seek_targets.len() && idx < 64 && !(cues_parsed && chapters_parsed) {
            let (target_id, abs_offset) = seek_targets[idx];
            idx += 1;
            if abs_offset >= segment_end {
                continue;
            }
            match target_id {
                // Real files have one SeekHead, sometimes a second one at the end. Each one
                // followed is parsed with fresh limits, and a file can make them overlap.
                ID_SEEK_HEAD
                    if visited_seek_heads.len() < MAX_FOLLOWED_SEEK_HEADS
                        && !visited_seek_heads.contains(&abs_offset) =>
                {
                    visited_seek_heads.push(abs_offset);
                    if reader.seek(SeekFrom::Start(abs_offset)).is_ok()
                        && let Ok(h) = read_element_header(reader, segment_end)
                        && h.id == ID_SEEK_HEAD
                    {
                        let end = h.data_end(segment_end).unwrap_or(segment_end);
                        let _ = parse_seek_head(reader, end, segment_data_start, &mut seek_targets);
                    }
                }
                ID_CHAPTERS if !chapters_parsed => {
                    if reader.seek(SeekFrom::Start(abs_offset)).is_ok()
                        && let Ok(h) = read_element_header(reader, segment_end)
                        && h.id == ID_CHAPTERS
                    {
                        let end = h.data_end(segment_end).unwrap_or(segment_end);
                        if let Ok(parsed) = parse_chapters(reader, end) {
                            chapters = parsed;
                        }
                    }
                    chapters_parsed = true;
                }
                ID_CUES if !cues_parsed => {
                    if reader.seek(SeekFrom::Start(abs_offset)).is_ok()
                        && let Ok(h) = read_element_header(reader, segment_end)
                        && h.id == ID_CUES
                    {
                        let end = h.data_end(segment_end).unwrap_or(segment_end);
                        if let Ok(parsed) =
                            parse_cues_raw(reader, end, segment_data_start, timestamp_scale)
                        {
                            raw_cues = parsed;
                            cues_parsed = true;
                        }
                    }
                }
                _ => {}
            }
        }
    }

    let cues = normalize_probed_cues(raw_cues, &tracks, &hints);

    let duration_seconds = raw_duration.and_then(|d| {
        if d.is_finite() && d > 0.0 && timestamp_scale > 0 {
            Some(d * (timestamp_scale as f64) / 1_000_000_000.0)
        } else {
            None
        }
    });
    let bitrate_bps = compute_bitrate_bps(size_bytes, duration_seconds);
    let chapters = finish_chapters(chapters, duration_seconds);

    Ok(ProbeResult {
        container,
        size_bytes,
        duration_seconds,
        bitrate_bps,
        tracks,
        cues,
        chapters,
    })
}

/// Parses `Chapters` and returns the visible top-level chapters of the edition to play: the
/// first default, non-ordered edition, else the first non-ordered one. Ordered editions
/// (segment linking) describe a virtual timeline and are ignored. `ChapterTimeStart` /
/// `ChapterTimeEnd` are absolute nanoseconds, independent of `TimestampScale`.
fn parse_chapters<R: Read + Seek>(reader: &mut R, end: u64) -> CaramelResult<Vec<ProbedChapter>> {
    let mut chosen: Option<(bool, Vec<ProbedChapter>)> = None;
    for _ in 0..MAX_ELEMENTS_PER_LEVEL {
        let pos = reader.stream_position()?;
        if pos >= end {
            break;
        }
        let header = read_element_header(reader, end)?;
        let elem_end = header.data_end(end).unwrap_or(end);
        if header.id == ID_EDITION_ENTRY && chosen.as_ref().is_none_or(|(default, _)| !default) {
            let (is_default, is_ordered, chapters) = parse_edition(reader, elem_end)?;
            if !is_ordered && (chosen.is_none() || is_default) {
                chosen = Some((is_default, chapters));
            }
        }
        reader.seek(SeekFrom::Start(elem_end))?;
    }
    Ok(chosen.map(|(_, chapters)| chapters).unwrap_or_default())
}

fn parse_edition<R: Read + Seek>(
    reader: &mut R,
    end: u64,
) -> CaramelResult<(bool, bool, Vec<ProbedChapter>)> {
    let mut is_default = false;
    let mut is_ordered = false;
    let mut chapters = Vec::new();
    for _ in 0..MAX_ELEMENTS_PER_LEVEL {
        let pos = reader.stream_position()?;
        if pos >= end {
            break;
        }
        let header = read_element_header(reader, end)?;
        let elem_end = header.data_end(end).unwrap_or(end);
        let len = elem_end.saturating_sub(header.data_start);
        match header.id {
            ID_EDITION_FLAG_DEFAULT if len <= 8 => is_default = read_uint(reader, len)? != 0,
            ID_EDITION_FLAG_ORDERED if len <= 8 => is_ordered = read_uint(reader, len)? != 0,
            ID_CHAPTER_ATOM if chapters.len() < MAX_CHAPTERS => {
                if let Some(chapter) = parse_chapter_atom(reader, elem_end)? {
                    chapters.push(chapter);
                }
            }
            _ => {}
        }
        reader.seek(SeekFrom::Start(elem_end))?;
    }
    Ok((is_default, is_ordered, chapters))
}

fn parse_chapter_atom<R: Read + Seek>(
    reader: &mut R,
    end: u64,
) -> CaramelResult<Option<ProbedChapter>> {
    let mut start_ns: Option<u64> = None;
    let mut end_ns: Option<u64> = None;
    let mut hidden = false;
    let mut enabled = true;
    let mut title: Option<String> = None;
    for _ in 0..MAX_ELEMENTS_PER_LEVEL {
        let pos = reader.stream_position()?;
        if pos >= end {
            break;
        }
        let header = read_element_header(reader, end)?;
        let elem_end = header.data_end(end).unwrap_or(end);
        let len = elem_end.saturating_sub(header.data_start);
        match header.id {
            ID_CHAPTER_TIME_START if len <= 8 => start_ns = Some(read_uint(reader, len)?),
            ID_CHAPTER_TIME_END if len <= 8 => end_ns = Some(read_uint(reader, len)?),
            ID_CHAPTER_FLAG_HIDDEN if len <= 8 => hidden = read_uint(reader, len)? != 0,
            ID_CHAPTER_FLAG_ENABLED if len <= 8 => enabled = read_uint(reader, len)? != 0,
            ID_CHAPTER_DISPLAY if title.is_none() => {
                title = parse_chapter_display(reader, elem_end)?;
            }
            _ => {}
        }
        reader.seek(SeekFrom::Start(elem_end))?;
    }
    if hidden || !enabled {
        return Ok(None);
    }
    Ok(start_ns.map(|start| ProbedChapter {
        start_ms: start / 1_000_000,
        end_ms: end_ns.map(|e| e / 1_000_000),
        title,
    }))
}

fn parse_chapter_display<R: Read + Seek>(
    reader: &mut R,
    end: u64,
) -> CaramelResult<Option<String>> {
    for _ in 0..64 {
        let pos = reader.stream_position()?;
        if pos >= end {
            break;
        }
        let header = read_element_header(reader, end)?;
        let elem_end = header.data_end(end).unwrap_or(end);
        if header.id == ID_CHAP_STRING {
            let len = elem_end.saturating_sub(header.data_start);
            return Ok(normalize_title(&read_string(reader, len)?));
        }
        reader.seek(SeekFrom::Start(elem_end))?;
    }
    Ok(None)
}

fn parse_ebml_doc_type<R: Read + Seek>(reader: &mut R, end: u64) -> CaramelResult<Option<String>> {
    let mut doc_type = None;
    for _ in 0..MAX_ELEMENTS_PER_LEVEL {
        let pos = reader.stream_position()?;
        if pos >= end {
            break;
        }
        let header = read_element_header(reader, end)?;
        let elem_end = header.data_end(end).unwrap_or(end);
        if header.id == ID_DOC_TYPE {
            let len = elem_end.saturating_sub(header.data_start);
            doc_type = Some(read_string(reader, len)?);
        }
        reader.seek(SeekFrom::Start(elem_end))?;
    }
    Ok(doc_type)
}

fn parse_seek_head<R: Read + Seek>(
    reader: &mut R,
    end: u64,
    segment_data_start: u64,
    targets: &mut Vec<(u32, u64)>,
) -> CaramelResult<()> {
    for _ in 0..MAX_ELEMENTS_PER_LEVEL {
        let pos = reader.stream_position()?;
        if pos >= end {
            break;
        }
        let header = read_element_header(reader, end)?;
        let elem_end = header.data_end(end).unwrap_or(end);
        if header.id == ID_SEEK {
            let mut seek_id: Option<u32> = None;
            let mut seek_pos: Option<u64> = None;
            for _ in 0..64 {
                let sub_pos = reader.stream_position()?;
                if sub_pos >= elem_end {
                    break;
                }
                let sub = read_element_header(reader, elem_end)?;
                let sub_end = sub.data_end(elem_end).unwrap_or(elem_end);
                let len = sub_end.saturating_sub(sub.data_start);
                match sub.id {
                    ID_SEEK_ID if len > 0 && len <= 4 => {
                        let raw = read_uint(reader, len)?;
                        seek_id = u32::try_from(raw).ok();
                    }
                    ID_SEEK_POSITION if len <= 8 => {
                        seek_pos = Some(read_uint(reader, len)?);
                    }
                    _ => {}
                }
                reader.seek(SeekFrom::Start(sub_end))?;
            }
            if let (Some(id), Some(rel)) = (seek_id, seek_pos)
                && matches!(
                    id,
                    ID_INFO | ID_TRACKS | ID_CUES | ID_CHAPTERS | ID_SEEK_HEAD
                )
                && let Some(abs) = segment_data_start.checked_add(rel)
            {
                targets.push((id, abs));
            }
        }
        reader.seek(SeekFrom::Start(elem_end))?;
    }
    Ok(())
}

fn parse_info<R: Read + Seek>(
    reader: &mut R,
    end: u64,
) -> CaramelResult<(Option<u64>, Option<f64>)> {
    let mut timestamp_scale = None;
    let mut duration = None;
    for _ in 0..MAX_ELEMENTS_PER_LEVEL {
        let pos = reader.stream_position()?;
        if pos >= end {
            break;
        }
        let header = read_element_header(reader, end)?;
        let elem_end = header.data_end(end).unwrap_or(end);
        let len = elem_end.saturating_sub(header.data_start);
        match header.id {
            ID_TIMESTAMP_SCALE if len <= 8 => {
                timestamp_scale = Some(read_uint(reader, len)?);
            }
            ID_DURATION if len == 4 || len == 8 => {
                duration = Some(read_float(reader, len)?);
            }
            _ => {}
        }
        reader.seek(SeekFrom::Start(elem_end))?;
    }
    Ok((timestamp_scale, duration))
}

fn parse_tracks<R: Read + Seek>(
    reader: &mut R,
    end: u64,
) -> CaramelResult<(Vec<ProbedTrack>, Vec<FrameHint>)> {
    let mut tracks = Vec::new();
    let mut hints = Vec::new();
    for _ in 0..MAX_ELEMENTS_PER_LEVEL {
        let pos = reader.stream_position()?;
        if pos >= end {
            break;
        }
        let header = read_element_header(reader, end)?;
        let elem_end = header.data_end(end).unwrap_or(end);
        if header.id == ID_TRACK_ENTRY {
            let stream_index = i32::try_from(tracks.len()).unwrap_or(i32::MAX);
            if let Some((track, hint)) = parse_track_entry(reader, elem_end, stream_index)? {
                tracks.push(track);
                hints.push(hint);
            }
        }
        reader.seek(SeekFrom::Start(elem_end))?;
    }
    Ok((tracks, hints))
}

fn parse_track_entry<R: Read + Seek>(
    reader: &mut R,
    end: u64,
    stream_index: i32,
) -> CaramelResult<Option<(ProbedTrack, FrameHint)>> {
    let mut track_type: Option<u64> = None;
    let mut track_number: Option<u64> = None;
    let mut nal_length_size = 4usize;
    let mut codec_id: Option<String> = None;
    let mut language: Option<String> = None;
    let mut language_bcp47: Option<String> = None;
    let mut title: Option<String> = None;
    // Per Matroska spec, FlagDefault defaults to 1 (true), FlagForced defaults to 0 (false).
    let mut is_default = true;
    let mut is_forced = false;
    let mut width: Option<i32> = None;
    let mut height: Option<i32> = None;
    let mut transfer: Option<u64> = None;
    let mut primaries: Option<u64> = None;
    let mut dv_profile: Option<i32> = None;
    let mut channels: Option<i32> = None;

    for _ in 0..MAX_ELEMENTS_PER_LEVEL {
        let pos = reader.stream_position()?;
        if pos >= end {
            break;
        }
        let header = read_element_header(reader, end)?;
        let elem_end = header.data_end(end).unwrap_or(end);
        let len = elem_end.saturating_sub(header.data_start);

        match header.id {
            ID_TRACK_TYPE if len <= 8 => {
                track_type = Some(read_uint(reader, len)?);
            }
            ID_TRACK_NUMBER if len <= 8 => {
                track_number = Some(read_uint(reader, len)?);
            }
            ID_CODEC_PRIVATE if len >= 22 => {
                // HEVCDecoderConfigurationRecord: byte 21 ends with lengthSizeMinusOne.
                let mut head = [0u8; 22];
                reader.read_exact(&mut head)?;
                nal_length_size = usize::from(head[21] & 0x03) + 1;
            }
            ID_FLAG_DEFAULT if len <= 8 => {
                is_default = read_uint(reader, len)? != 0;
            }
            ID_FLAG_FORCED if len <= 8 => {
                is_forced = read_uint(reader, len)? != 0;
            }
            ID_NAME => {
                let raw = read_string(reader, len)?;
                title = normalize_title(&raw);
            }
            ID_LANGUAGE => {
                let raw = read_string(reader, len)?;
                language = normalize_language(&raw);
            }
            ID_LANGUAGE_BCP47 => {
                let raw = read_string(reader, len)?;
                language_bcp47 = normalize_language(&raw);
            }
            ID_CODEC_ID => {
                codec_id = Some(read_string(reader, len)?);
            }
            ID_VIDEO => {
                parse_video_element(
                    reader,
                    elem_end,
                    &mut width,
                    &mut height,
                    &mut transfer,
                    &mut primaries,
                )?;
            }
            ID_AUDIO => {
                parse_audio_element(reader, elem_end, &mut channels)?;
            }
            ID_BLOCK_ADDITION_MAPPING => {
                if let Some(profile) = parse_block_addition_mapping(reader, elem_end)? {
                    dv_profile = Some(profile);
                }
            }
            _ => {}
        }
        reader.seek(SeekFrom::Start(elem_end))?;
    }

    let kind = match track_type {
        Some(1) => TrackKind::Video,
        Some(2) => TrackKind::Audio,
        Some(17) => TrackKind::Subtitle,
        _ => return Ok(None),
    };

    let codec = codec_id
        .as_deref()
        .map(map_mkv_codec)
        .unwrap_or_else(|| "unknown".to_string());

    let hdr_format = if kind == TrackKind::Video {
        Some(classify_hdr(dv_profile, transfer, primaries))
    } else {
        None
    };

    let resolved_channels = if kind == TrackKind::Audio {
        Some(channels.unwrap_or(1))
    } else {
        None
    };

    let target = match (kind, codec.as_str(), hdr_format) {
        (TrackKind::Audio, "eac3", _) => Some(FrameTarget::Eac3),
        (TrackKind::Audio, "truehd", _) => Some(FrameTarget::TrueHd),
        // HDR10+ rides on an HDR10 (PQ) base layer; Dolby Vision keeps its own label.
        (TrackKind::Video, "hevc", Some(HdrFormat::Hdr10)) => {
            Some(FrameTarget::Hevc { nal_length_size })
        }
        _ => None,
    };
    let hint = FrameHint {
        track_number: track_number.unwrap_or(0),
        target,
        attempts: 0,
    };

    Ok(Some((
        ProbedTrack {
            stream_index,
            kind,
            codec,
            language: language_bcp47.or(language),
            title,
            is_default,
            is_forced,
            width: if kind == TrackKind::Video {
                width
            } else {
                None
            },
            height: if kind == TrackKind::Video {
                height
            } else {
                None
            },
            hdr_format,
            dv_profile: if kind == TrackKind::Video {
                dv_profile
            } else {
                None
            },
            channels: resolved_channels,
            bitrate_bps: None,
            atmos: false,
        },
        hint,
    )))
}

/// What to look for in the first coded frames of a track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FrameTarget {
    /// Dolby Atmos (JOC) flag in the E-AC-3 `addbsi`.
    Eac3,
    /// Dolby Atmos 16-channel presentation in a TrueHD major sync.
    TrueHd,
    /// HDR10+ SEI in an HEVC access unit.
    Hevc { nal_length_size: usize },
}

/// Per-track state of the first-frames sampling, parallel to the probed tracks.
#[derive(Debug, Clone, Copy)]
struct FrameHint {
    track_number: u64,
    /// `None` once answered (or when the track needs no sampling).
    target: Option<FrameTarget>,
    attempts: u32,
}

/// Bytes read from the start of a video frame: parameter sets and SEI come first.
const VIDEO_SAMPLE_BYTES: u64 = 64 * 1024;
/// Bytes read from the start of an audio frame: only its header matters.
const AUDIO_SAMPLE_BYTES: u64 = 1024;
/// Video frames checked for HDR10+ before giving up (every HDR10+ frame carries the SEI).
const MAX_VIDEO_ATTEMPTS: u32 = 3;
/// Audio frames checked before giving up (TrueHD restarts with a major sync every few frames).
const MAX_AUDIO_ATTEMPTS: u32 = 64;
/// Hard stop: never walk further than this into the media data.
const MAX_SAMPLING_SPAN: u64 = 48 * 1024 * 1024;
/// Hard stop on the number of elements visited while sampling.
const MAX_SAMPLING_ELEMENTS: usize = 4096;

/// Finds the first `Cluster` after the current position (Tracks parsed before any Cluster).
fn find_first_cluster<R: Read + Seek>(
    reader: &mut R,
    segment_end: u64,
) -> CaramelResult<Option<u64>> {
    for _ in 0..MAX_ELEMENTS_PER_LEVEL {
        let pos = reader.stream_position()?;
        if pos >= segment_end {
            break;
        }
        let header = read_element_header(reader, segment_end)?;
        if header.id == ID_CLUSTER {
            return Ok(Some(pos));
        }
        let Some(end) = header.data_end(segment_end) else {
            break;
        };
        if end <= pos {
            break;
        }
        reader.seek(SeekFrom::Start(end))?;
    }
    Ok(None)
}

/// Walks the first blocks of the file and reads the head of the first frames of the tracks
/// that need it, seeking over everything else. Bounded in elements, bytes and attempts.
fn sample_first_frames<R: Read + Seek>(
    reader: &mut R,
    cluster_pos: u64,
    segment_end: u64,
    tracks: &mut [ProbedTrack],
    hints: &mut [FrameHint],
) -> CaramelResult<()> {
    let limit = segment_end.min(cluster_pos.saturating_add(MAX_SAMPLING_SPAN));
    reader.seek(SeekFrom::Start(cluster_pos))?;

    for _ in 0..MAX_SAMPLING_ELEMENTS {
        if hints.iter().all(|h| h.target.is_none()) {
            break;
        }
        let pos = reader.stream_position()?;
        if pos >= limit {
            break;
        }
        let header = read_element_header(reader, segment_end)?;
        match header.id {
            // Containers: step inside, their children are visited by this same loop.
            ID_CLUSTER | ID_BLOCK_GROUP => {}
            ID_SIMPLE_BLOCK | ID_BLOCK => {
                let Some(end) = header.data_end(segment_end) else {
                    break;
                };
                sample_block(reader, header.data_start, end, tracks, hints)?;
                reader.seek(SeekFrom::Start(end))?;
            }
            _ => {
                let Some(end) = header.data_end(segment_end) else {
                    break;
                };
                if end <= pos {
                    break;
                }
                reader.seek(SeekFrom::Start(end))?;
            }
        }
    }
    Ok(())
}

/// Reads the head of one (Simple)Block if its track is still waiting for an answer.
fn sample_block<R: Read + Seek>(
    reader: &mut R,
    start: u64,
    end: u64,
    tracks: &mut [ProbedTrack],
    hints: &mut [FrameHint],
) -> CaramelResult<()> {
    let block_len = end.saturating_sub(start);
    if block_len < 5 {
        return Ok(());
    }
    // Block header: track number (EBML varint), 16-bit timestamp, flags.
    let mut first = [0u8; 1];
    reader.read_exact(&mut first)?;
    let vint_len = first[0].leading_zeros() as usize + 1;
    if vint_len > 8 || (vint_len as u64) + 3 > block_len {
        return Ok(());
    }
    let mut track_number = u64::from(first[0]) & (0xFFu64 >> vint_len);
    let mut rest = [0u8; 7];
    reader.read_exact(&mut rest[..vint_len - 1])?;
    for &b in &rest[..vint_len - 1] {
        track_number = (track_number << 8) | u64::from(b);
    }

    let Some(index) = hints
        .iter()
        .position(|h| h.track_number == track_number && h.target.is_some())
    else {
        return Ok(());
    };
    let Some(target) = hints[index].target else {
        return Ok(());
    };

    let mut head = [0u8; 3];
    reader.read_exact(&mut head)?;
    let lacing = (head[2] >> 1) & 0x03;
    let cap = match target {
        FrameTarget::Hevc { .. } => VIDEO_SAMPLE_BYTES,
        FrameTarget::Eac3 | FrameTarget::TrueHd => AUDIO_SAMPLE_BYTES,
    };
    let payload_len = block_len - vint_len as u64 - 3;
    let mut buf = vec![0u8; payload_len.min(cap) as usize];
    reader.read_exact(&mut buf)?;
    let frame = buf.get(lace_header_len(&buf, lacing)..).unwrap_or(&[]);

    let hint = &mut hints[index];
    hint.attempts += 1;
    match target {
        FrameTarget::Eac3 => {
            if let Some(ext) = crate::bitstream::eac3_extension(frame) {
                tracks[index].atmos = ext.atmos;
                hint.target = None;
            }
        }
        FrameTarget::TrueHd => {
            if let Some(atmos) = crate::bitstream::truehd_atmos(frame) {
                tracks[index].atmos = atmos;
                hint.target = None;
            }
        }
        FrameTarget::Hevc { nal_length_size } => {
            if crate::bitstream::hevc_has_hdr10_plus(frame, nal_length_size) {
                tracks[index].hdr_format = Some(HdrFormat::Hdr10Plus);
                hint.target = None;
            }
        }
    }
    let max_attempts = match target {
        FrameTarget::Hevc { .. } => MAX_VIDEO_ATTEMPTS,
        FrameTarget::Eac3 | FrameTarget::TrueHd => MAX_AUDIO_ATTEMPTS,
    };
    if hint.attempts >= max_attempts {
        hint.target = None;
    }
    Ok(())
}

/// Size of the lacing header in front of the first frame of a block (0 without lacing).
fn lace_header_len(payload: &[u8], lacing: u8) -> usize {
    let Some(&count) = payload.first() else {
        return 0;
    };
    // `count` is the number of frames minus one; all but the last frame have a coded size.
    let sizes = usize::from(count);
    let mut pos = 1usize;
    match lacing {
        // Xiph: each size is a run of 0xFF bytes ended by a smaller one.
        1 => {
            for _ in 0..sizes {
                while payload.get(pos) == Some(&0xFF) {
                    pos += 1;
                }
                pos += 1;
            }
            pos
        }
        // Fixed-size: only the frame count.
        2 => 1,
        // EBML: varints, whose length is given by the leading zeros of their first byte.
        3 => {
            for _ in 0..sizes {
                let Some(&b) = payload.get(pos) else {
                    return payload.len();
                };
                pos += b.leading_zeros() as usize + 1;
            }
            pos
        }
        _ => 0,
    }
}

fn parse_video_element<R: Read + Seek>(
    reader: &mut R,
    end: u64,
    width: &mut Option<i32>,
    height: &mut Option<i32>,
    transfer: &mut Option<u64>,
    primaries: &mut Option<u64>,
) -> CaramelResult<()> {
    for _ in 0..MAX_ELEMENTS_PER_LEVEL {
        let pos = reader.stream_position()?;
        if pos >= end {
            break;
        }
        let header = read_element_header(reader, end)?;
        let elem_end = header.data_end(end).unwrap_or(end);
        let len = elem_end.saturating_sub(header.data_start);
        match header.id {
            ID_PIXEL_WIDTH if len <= 8 => {
                *width = i32::try_from(read_uint(reader, len)?).ok();
            }
            ID_PIXEL_HEIGHT if len <= 8 => {
                *height = i32::try_from(read_uint(reader, len)?).ok();
            }
            ID_COLOUR => {
                parse_colour_element(reader, elem_end, transfer, primaries)?;
            }
            _ => {}
        }
        reader.seek(SeekFrom::Start(elem_end))?;
    }
    Ok(())
}

fn parse_colour_element<R: Read + Seek>(
    reader: &mut R,
    end: u64,
    transfer: &mut Option<u64>,
    primaries: &mut Option<u64>,
) -> CaramelResult<()> {
    for _ in 0..MAX_ELEMENTS_PER_LEVEL {
        let pos = reader.stream_position()?;
        if pos >= end {
            break;
        }
        let header = read_element_header(reader, end)?;
        let elem_end = header.data_end(end).unwrap_or(end);
        let len = elem_end.saturating_sub(header.data_start);
        match header.id {
            ID_TRANSFER_CHARACTERISTICS if len <= 8 => {
                *transfer = Some(read_uint(reader, len)?);
            }
            ID_PRIMARIES if len <= 8 => {
                *primaries = Some(read_uint(reader, len)?);
            }
            _ => {}
        }
        reader.seek(SeekFrom::Start(elem_end))?;
    }
    Ok(())
}

fn parse_audio_element<R: Read + Seek>(
    reader: &mut R,
    end: u64,
    channels: &mut Option<i32>,
) -> CaramelResult<()> {
    for _ in 0..MAX_ELEMENTS_PER_LEVEL {
        let pos = reader.stream_position()?;
        if pos >= end {
            break;
        }
        let header = read_element_header(reader, end)?;
        let elem_end = header.data_end(end).unwrap_or(end);
        let len = elem_end.saturating_sub(header.data_start);
        if header.id == ID_CHANNELS && len <= 8 {
            *channels = i32::try_from(read_uint(reader, len)?).ok();
        }
        reader.seek(SeekFrom::Start(elem_end))?;
    }
    Ok(())
}

fn parse_block_addition_mapping<R: Read + Seek>(
    reader: &mut R,
    end: u64,
) -> CaramelResult<Option<i32>> {
    let mut add_id_type: Option<u64> = None;
    let mut extra_data: Option<Vec<u8>> = None;

    for _ in 0..MAX_ELEMENTS_PER_LEVEL {
        let pos = reader.stream_position()?;
        if pos >= end {
            break;
        }
        let header = read_element_header(reader, end)?;
        let elem_end = header.data_end(end).unwrap_or(end);
        let len = elem_end.saturating_sub(header.data_start);
        match header.id {
            ID_BLOCK_ADD_ID_TYPE if len <= 8 => {
                add_id_type = Some(read_uint(reader, len)?);
            }
            ID_BLOCK_ADD_ID_EXTRA_DATA if len <= MAX_LEAF_BYTES => {
                let mut buf = vec![0u8; len as usize];
                reader.read_exact(&mut buf)?;
                extra_data = Some(buf);
            }
            _ => {}
        }
        reader.seek(SeekFrom::Start(elem_end))?;
    }

    if matches!(
        add_id_type,
        Some(DV_BLOCK_ADD_DVCC | DV_BLOCK_ADD_DVVC | DV_BLOCK_ADD_DVWC)
    ) && let Some(ref data) = extra_data
    {
        return Ok(parse_dv_profile(data));
    }

    Ok(None)
}

/// Maps Matroska `CodecID` strings to canonical lowercase codec names.
fn map_mkv_codec(codec_id: &str) -> String {
    let trimmed = codec_id.trim_end_matches('\0');
    match trimmed {
        "V_MPEG4/ISO/AVC" => "h264".into(),
        "V_MPEGH/ISO/HEVC" => "hevc".into(),
        "V_AV1" => "av1".into(),
        "V_VP9" => "vp9".into(),
        "V_VP8" => "vp8".into(),
        "V_PRORES" => "prores".into(),
        "V_MPEG2" => "mpeg2video".into(),
        "V_MPEG4/ISO/ASP" | "V_MPEG4/ISO/SP" | "V_MPEG4/ISO/AP" => "mpeg4".into(),
        "A_AAC" => "aac".into(),
        "A_AC3" => "ac3".into(),
        "A_EAC3" => "eac3".into(),
        "A_TRUEHD" => "truehd".into(),
        "A_DTS" => "dts".into(),
        "A_OPUS" => "opus".into(),
        "A_FLAC" => "flac".into(),
        "A_ALAC" => "alac".into(),
        "A_MPEG/L3" => "mp3".into(),
        "A_MPEG/L2" => "mp2".into(),
        "A_MPEG/L1" => "mp1".into(),
        "A_VORBIS" => "vorbis".into(),
        "A_PCM/INT/LIT" | "A_PCM/INT/BIG" | "A_PCM/FLOAT/IEEE" => "pcm".into(),
        "S_TEXT/UTF8" | "S_TEXT/ASCII" => "srt".into(),
        "S_TEXT/ASS" | "S_TEXT/SSA" => "ass".into(),
        "S_TEXT/WEBVTT" | "D_WEBVTT/SUBTITLES" | "D_WEBVTT/CAPTIONS" => "webvtt".into(),
        "S_HDMV/PGS" => "pgs".into(),
        "S_VOBSUB" => "vobsub".into(),
        other if other.starts_with("A_AAC/") => "aac".into(),
        other if other.starts_with("A_DTS/") => "dts".into(),
        other => other.to_ascii_lowercase(),
    }
}

fn read_element_header<R: Read + Seek>(reader: &mut R, limit: u64) -> CaramelResult<EbmlHeader> {
    let id = read_element_id(reader, limit)?;
    let size = read_vint_size(reader, limit)?;
    let data_start = reader.stream_position()?;
    Ok(EbmlHeader {
        id,
        size,
        data_start,
    })
}

fn read_element_id<R: Read + Seek>(reader: &mut R, limit: u64) -> CaramelResult<u32> {
    let pos = reader.stream_position()?;
    if pos >= limit {
        return Err(CaramelError::Validation(
            "unexpected EOF reading EBML element ID".into(),
        ));
    }
    let mut first = [0u8; 1];
    reader.read_exact(&mut first)?;
    let b0 = first[0];
    if b0 == 0 {
        return Err(CaramelError::Validation(
            "invalid EBML element ID 0x00".into(),
        ));
    }
    let leading_zeros = b0.leading_zeros() as usize;
    if leading_zeros > 3 {
        return Err(CaramelError::Validation(
            "EBML element ID exceeds 4 bytes".into(),
        ));
    }
    let len = leading_zeros + 1;
    if pos.saturating_add(len as u64) > limit {
        return Err(CaramelError::Validation("truncated EBML element ID".into()));
    }
    let mut id = u32::from(b0);
    if len > 1 {
        let mut rest = [0u8; 3];
        reader.read_exact(&mut rest[..len - 1])?;
        for &b in &rest[..len - 1] {
            id = (id << 8) | u32::from(b);
        }
    }
    Ok(id)
}

fn read_vint_size<R: Read + Seek>(reader: &mut R, limit: u64) -> CaramelResult<Option<u64>> {
    let pos = reader.stream_position()?;
    if pos >= limit {
        return Err(CaramelError::Validation(
            "unexpected EOF reading EBML VINT size".into(),
        ));
    }
    let mut first = [0u8; 1];
    reader.read_exact(&mut first)?;
    let b0 = first[0];
    if b0 == 0 {
        return Err(CaramelError::Validation(
            "invalid EBML VINT size 0x00".into(),
        ));
    }
    let leading_zeros = b0.leading_zeros() as usize; // 0..=7
    let len = leading_zeros + 1;
    if pos.saturating_add(len as u64) > limit {
        return Err(CaramelError::Validation("truncated EBML VINT size".into()));
    }
    let mask = if leading_zeros == 7 {
        0u8
    } else {
        0xFFu8 >> (leading_zeros + 1)
    };
    let mut value = u64::from(b0 & mask);
    if len > 1 {
        let mut rest = [0u8; 7];
        reader.read_exact(&mut rest[..len - 1])?;
        for &b in &rest[..len - 1] {
            value = (value << 8) | u64::from(b);
        }
    }

    // All data bits set to 1 denotes an unknown/streaming size.
    let unknown_sentinel = (1u64 << (7 * len)) - 1;
    if value == unknown_sentinel {
        Ok(None)
    } else {
        Ok(Some(value))
    }
}

fn read_uint<R: Read>(reader: &mut R, len: u64) -> CaramelResult<u64> {
    if len > 8 {
        return Err(CaramelError::Validation(
            "EBML unsigned integer exceeds 8 bytes".into(),
        ));
    }
    let mut buf = [0u8; 8];
    let n = len as usize;
    reader.read_exact(&mut buf[..n])?;
    let mut val = 0u64;
    for &b in &buf[..n] {
        val = (val << 8) | u64::from(b);
    }
    Ok(val)
}

fn read_float<R: Read>(reader: &mut R, len: u64) -> CaramelResult<f64> {
    match len {
        4 => {
            let mut buf = [0u8; 4];
            reader.read_exact(&mut buf)?;
            Ok(f64::from(f32::from_be_bytes(buf)))
        }
        8 => {
            let mut buf = [0u8; 8];
            reader.read_exact(&mut buf)?;
            Ok(f64::from_be_bytes(buf))
        }
        _ => Err(CaramelError::Validation(format!(
            "unsupported EBML float width: {len}"
        ))),
    }
}

fn read_string<R: Read>(reader: &mut R, len: u64) -> CaramelResult<String> {
    let clamped = len.min(MAX_LEAF_BYTES) as usize;
    let mut buf = vec![0u8; clamped];
    reader.read_exact(&mut buf)?;
    // Strip trailing NUL bytes common in fixed-size EBML strings.
    while buf.last() == Some(&0) {
        buf.pop();
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

fn parse_cues_raw<R: Read + Seek>(
    reader: &mut R,
    end: u64,
    segment_data_start: u64,
    timestamp_scale: u64,
) -> CaramelResult<Vec<(u64, u64, u64)>> {
    let mut cues = Vec::new();
    for _ in 0..MAX_PROBED_CUE_POINTS {
        let pos = reader.stream_position()?;
        if pos >= end {
            break;
        }
        let Ok(header) = read_element_header(reader, end) else {
            break;
        };
        let elem_end = header.data_end(end).unwrap_or(end);
        if header.id == ID_CUE_POINT {
            let mut cue_time_ticks: Option<u64> = None;
            let mut track_positions: Vec<(u64, u64)> = Vec::new();

            for _ in 0..64 {
                let sub_pos = reader.stream_position()?;
                if sub_pos >= elem_end {
                    break;
                }
                let Ok(sub) = read_element_header(reader, elem_end) else {
                    break;
                };
                let sub_end = sub.data_end(elem_end).unwrap_or(elem_end);
                let len = sub_end.saturating_sub(sub.data_start);
                match sub.id {
                    ID_CUE_TIME if len <= 8 => {
                        cue_time_ticks = Some(read_uint(reader, len)?);
                    }
                    ID_CUE_TRACK_POSITIONS => {
                        let mut cue_track: u64 = 0;
                        let mut cluster_rel: Option<u64> = None;
                        for _ in 0..32 {
                            let tp_pos = reader.stream_position()?;
                            if tp_pos >= sub_end {
                                break;
                            }
                            let Ok(tp) = read_element_header(reader, sub_end) else {
                                break;
                            };
                            let tp_end = tp.data_end(sub_end).unwrap_or(sub_end);
                            let tp_len = tp_end.saturating_sub(tp.data_start);
                            match tp.id {
                                ID_CUE_TRACK if tp_len <= 8 => {
                                    cue_track = read_uint(reader, tp_len)?;
                                }
                                ID_CUE_CLUSTER_POSITION if tp_len <= 8 => {
                                    cluster_rel = Some(read_uint(reader, tp_len)?);
                                }
                                _ => {}
                            }
                            if tp_end <= tp_pos {
                                break;
                            }
                            reader.seek(SeekFrom::Start(tp_end))?;
                        }
                        if let Some(rel) = cluster_rel
                            && let Some(abs) = segment_data_start.checked_add(rel)
                        {
                            track_positions.push((cue_track, abs));
                        }
                    }
                    _ => {}
                }
                if sub_end <= sub_pos {
                    break;
                }
                reader.seek(SeekFrom::Start(sub_end))?;
            }

            if let Some(ticks) = cue_time_ticks {
                let timestamp_ms = ticks.saturating_mul(timestamp_scale) / 1_000_000;
                for (track_number, cluster_offset) in track_positions {
                    cues.push((timestamp_ms, cluster_offset, track_number));
                }
            }
        }
        if elem_end <= pos {
            break;
        }
        reader.seek(SeekFrom::Start(elem_end))?;
    }
    Ok(cues)
}

fn normalize_probed_cues(
    raw_cues: Vec<(u64, u64, u64)>,
    tracks: &[ProbedTrack],
    hints: &[FrameHint],
) -> Vec<MkvCuePoint> {
    if raw_cues.is_empty() {
        return Vec::new();
    }

    let primary_video_track = tracks
        .iter()
        .zip(hints.iter())
        .find(|(t, _)| t.kind == TrackKind::Video && t.is_default)
        .or_else(|| {
            tracks
                .iter()
                .zip(hints.iter())
                .find(|(t, _)| t.kind == TrackKind::Video)
        })
        .map(|(_, h)| h.track_number);

    let mut cues: Vec<MkvCuePoint> = if let Some(v_num) = primary_video_track {
        let filtered: Vec<MkvCuePoint> = raw_cues
            .iter()
            .filter(|&&(_, _, trk)| trk == v_num || trk == 0)
            .map(|&(timestamp_ms, cluster_offset, _)| MkvCuePoint {
                timestamp_ms,
                cluster_offset,
            })
            .collect();
        if filtered.is_empty() {
            raw_cues
                .into_iter()
                .map(|(timestamp_ms, cluster_offset, _)| MkvCuePoint {
                    timestamp_ms,
                    cluster_offset,
                })
                .collect()
        } else {
            filtered
        }
    } else {
        raw_cues
            .into_iter()
            .map(|(timestamp_ms, cluster_offset, _)| MkvCuePoint {
                timestamp_ms,
                cluster_offset,
            })
            .collect()
    };

    cues.sort_by_key(|c| (c.timestamp_ms, c.cluster_offset));
    cues.dedup_by(|a, b| a.cluster_offset == b.cluster_offset);
    cues.truncate(MAX_CACHED_MKV_CUES);
    cues
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::probe_bytes;
    use crate::test_io::CountingReader;
    use caramel_core::HdrFormat;
    use std::io::Write;

    fn encode_id(id: u32) -> Vec<u8> {
        if id <= 0xFF {
            vec![id as u8]
        } else if id <= 0xFFFF {
            (id as u16).to_be_bytes().to_vec()
        } else if id <= 0xFF_FFFF {
            vec![
                ((id >> 16) & 0xFF) as u8,
                ((id >> 8) & 0xFF) as u8,
                (id & 0xFF) as u8,
            ]
        } else {
            id.to_be_bytes().to_vec()
        }
    }

    fn encode_vint_size(size: u64) -> Vec<u8> {
        if size < 0x7F {
            vec![(size as u8) | 0x80]
        } else if size < 0x3FFF {
            let v = (size as u16) | 0x4000;
            v.to_be_bytes().to_vec()
        } else {
            let v = (size as u32) | 0x1000_0000;
            v.to_be_bytes().to_vec()
        }
    }

    fn elem(id: u32, payload: &[u8]) -> Vec<u8> {
        let mut out = encode_id(id);
        out.extend_from_slice(&encode_vint_size(payload.len() as u64));
        out.extend_from_slice(payload);
        out
    }

    fn elem_uint(id: u32, val: u64) -> Vec<u8> {
        let bytes = val.to_be_bytes();
        let first_nz = bytes.iter().position(|&b| b != 0).unwrap_or(7);
        elem(id, &bytes[first_nz..])
    }

    fn build_synthetic_mkv(
        doc_type: &str,
        transfer: Option<u64>,
        dv_profile: Option<u8>,
    ) -> Vec<u8> {
        let (mut out, mut seg_payload) = synthetic_mkv_head(doc_type, transfer, dv_profile);
        // Add a dummy Cluster that should never be scanned
        seg_payload.extend_from_slice(&elem(ID_CLUSTER, &[0u8; 64]));
        out.extend_from_slice(&elem(ID_SEGMENT, &seg_payload));
        out
    }

    /// The EBML header, then the Segment payload up to its first Cluster (Info + Tracks).
    fn synthetic_mkv_head(
        doc_type: &str,
        transfer: Option<u64>,
        dv_profile: Option<u8>,
    ) -> (Vec<u8>, Vec<u8>) {
        let ebml = elem(ID_EBML, &elem(ID_DOC_TYPE, doc_type.as_bytes()));

        let mut info_payload = Vec::new();
        info_payload.extend_from_slice(&elem_uint(ID_TIMESTAMP_SCALE, 1_000_000));
        info_payload.extend_from_slice(&elem(ID_DURATION, &120_000.0f64.to_be_bytes()));
        let info = elem(ID_INFO, &info_payload);

        // Video track
        let mut video_payload = Vec::new();
        video_payload.extend_from_slice(&elem_uint(ID_PIXEL_WIDTH, 3840));
        video_payload.extend_from_slice(&elem_uint(ID_PIXEL_HEIGHT, 2160));
        if let Some(tr) = transfer {
            let mut colour = Vec::new();
            colour.extend_from_slice(&elem_uint(ID_TRANSFER_CHARACTERISTICS, tr));
            colour.extend_from_slice(&elem_uint(ID_PRIMARIES, 9));
            video_payload.extend_from_slice(&elem(ID_COLOUR, &colour));
        }

        let mut vtrack = Vec::new();
        vtrack.extend_from_slice(&elem_uint(ID_TRACK_TYPE, 1));
        vtrack.extend_from_slice(&elem(ID_CODEC_ID, b"V_MPEGH/ISO/HEVC"));
        vtrack.extend_from_slice(&elem(ID_VIDEO, &video_payload));
        if let Some(prof) = dv_profile {
            let mut bam = Vec::new();
            bam.extend_from_slice(&elem_uint(ID_BLOCK_ADD_ID_TYPE, DV_BLOCK_ADD_DVVC));
            let dvcc = [1u8, 0, (prof << 1), 0x06, 0x10];
            bam.extend_from_slice(&elem(ID_BLOCK_ADD_ID_EXTRA_DATA, &dvcc));
            vtrack.extend_from_slice(&elem(ID_BLOCK_ADDITION_MAPPING, &bam));
        }

        // Audio track (TrueHD 7.1 French)
        let mut atrack = Vec::new();
        atrack.extend_from_slice(&elem_uint(ID_TRACK_TYPE, 2));
        atrack.extend_from_slice(&elem(ID_CODEC_ID, b"A_TRUEHD"));
        atrack.extend_from_slice(&elem(ID_LANGUAGE_BCP47, b"fr"));
        atrack.extend_from_slice(&elem(ID_NAME, b"TrueHD Atmos 7.1"));
        atrack.extend_from_slice(&elem(ID_AUDIO, &elem_uint(ID_CHANNELS, 8)));

        // Subtitle track (Forced SRT)
        let mut strack = Vec::new();
        strack.extend_from_slice(&elem_uint(ID_TRACK_TYPE, 17));
        strack.extend_from_slice(&elem(ID_CODEC_ID, b"S_TEXT/UTF8"));
        strack.extend_from_slice(&elem(ID_LANGUAGE, b"fre"));
        strack.extend_from_slice(&elem_uint(ID_FLAG_DEFAULT, 0));
        strack.extend_from_slice(&elem_uint(ID_FLAG_FORCED, 1));

        let mut tracks_payload = Vec::new();
        tracks_payload.extend_from_slice(&elem(ID_TRACK_ENTRY, &vtrack));
        tracks_payload.extend_from_slice(&elem(ID_TRACK_ENTRY, &atrack));
        tracks_payload.extend_from_slice(&elem(ID_TRACK_ENTRY, &strack));
        let tracks = elem(ID_TRACKS, &tracks_payload);

        let mut seg_payload = Vec::new();
        seg_payload.extend_from_slice(&info);
        seg_payload.extend_from_slice(&tracks);
        (ebml, seg_payload)
    }

    #[test]
    fn mpeg_audio_layers_have_the_names_the_server_converts() {
        // FFmpeg writes no Layer 1 file to compare with.
        for (id, name) in [
            ("A_MPEG/L1", "mp1"),
            ("A_MPEG/L2", "mp2"),
            ("A_MPEG/L3", "mp3"),
        ] {
            assert_eq!(map_mkv_codec(id), name);
        }
    }

    #[test]
    fn parses_dv_profile_8_and_multitrack_mkv() {
        let bytes = build_synthetic_mkv("matroska", Some(16), Some(8));
        let res = probe_bytes(&bytes).expect("valid synthetic MKV");
        assert_eq!(res.container, "mkv");
        assert!((res.duration_seconds.unwrap() - 120.0).abs() < 0.01);
        assert_eq!(res.tracks.len(), 3);

        let v = &res.tracks[0];
        assert_eq!(v.kind, TrackKind::Video);
        assert_eq!(v.codec, "hevc");
        assert_eq!(v.width, Some(3840));
        assert_eq!(v.height, Some(2160));
        assert_eq!(v.hdr_format, Some(HdrFormat::DolbyVision));
        assert_eq!(v.dv_profile, Some(8));

        let a = &res.tracks[1];
        assert_eq!(a.kind, TrackKind::Audio);
        assert_eq!(a.codec, "truehd");
        assert_eq!(a.channels, Some(8));
        assert_eq!(a.language.as_deref(), Some("fr"));
        assert_eq!(a.title.as_deref(), Some("TrueHD Atmos 7.1"));

        let s = &res.tracks[2];
        assert_eq!(s.kind, TrackKind::Subtitle);
        assert_eq!(s.codec, "srt");
        assert!(!s.is_default);
        assert!(s.is_forced);
        assert_eq!(s.language.as_deref(), Some("fre"));
    }

    #[test]
    fn detects_hdr10_and_hlg_and_webm() {
        let hdr10 = probe_bytes(&build_synthetic_mkv("matroska", Some(16), None)).unwrap();
        assert_eq!(hdr10.tracks[0].hdr_format, Some(HdrFormat::Hdr10));
        assert_eq!(hdr10.tracks[0].dv_profile, None);

        let hlg = probe_bytes(&build_synthetic_mkv("webm", Some(18), None)).unwrap();
        assert_eq!(hlg.container, "webm");
        assert_eq!(hlg.tracks[0].hdr_format, Some(HdrFormat::Hlg));
    }

    /// A SimpleBlock for `track` holding `frame`, optionally behind a lacing header.
    fn simple_block(track: u8, lacing: u8, lace_header: &[u8], frame: &[u8]) -> Vec<u8> {
        let mut payload = vec![0x80 | track, 0, 0, lacing << 1];
        payload.extend_from_slice(lace_header);
        payload.extend_from_slice(frame);
        elem(ID_SIMPLE_BLOCK, &payload)
    }

    /// HEVC (HDR10) + audio MKV whose first Cluster holds the given blocks.
    fn mkv_with_cluster(audio_codec: &[u8], blocks: &[Vec<u8>]) -> Vec<u8> {
        let ebml = elem(ID_EBML, &elem(ID_DOC_TYPE, b"matroska"));
        let mut colour = Vec::new();
        colour.extend_from_slice(&elem_uint(ID_TRANSFER_CHARACTERISTICS, 16));
        colour.extend_from_slice(&elem_uint(ID_PRIMARIES, 9));
        let mut vtrack = Vec::new();
        vtrack.extend_from_slice(&elem_uint(ID_TRACK_NUMBER, 1));
        vtrack.extend_from_slice(&elem_uint(ID_TRACK_TYPE, 1));
        vtrack.extend_from_slice(&elem(ID_CODEC_ID, b"V_MPEGH/ISO/HEVC"));
        vtrack.extend_from_slice(&elem(ID_VIDEO, &elem(ID_COLOUR, &colour)));
        let mut atrack = Vec::new();
        atrack.extend_from_slice(&elem_uint(ID_TRACK_NUMBER, 2));
        atrack.extend_from_slice(&elem_uint(ID_TRACK_TYPE, 2));
        atrack.extend_from_slice(&elem(ID_CODEC_ID, audio_codec));
        atrack.extend_from_slice(&elem(ID_AUDIO, &elem_uint(ID_CHANNELS, 6)));
        let mut tracks = elem(ID_TRACK_ENTRY, &vtrack);
        tracks.extend_from_slice(&elem(ID_TRACK_ENTRY, &atrack));

        let mut cluster = elem_uint(0xE7, 0); // Cluster timestamp
        for block in blocks {
            cluster.extend_from_slice(block);
        }
        let mut seg = elem(ID_TRACKS, &tracks);
        seg.extend_from_slice(&elem(ID_CLUSTER, &cluster));
        let mut out = ebml;
        out.extend_from_slice(&elem(ID_SEGMENT, &seg));
        out
    }

    #[test]
    fn detects_eac3_atmos_and_hdr10_plus_from_the_first_frames() {
        use crate::bitstream::test_support::{eac3_frame, hevc_access_unit};

        let atmos = mkv_with_cluster(
            b"A_EAC3",
            &[
                simple_block(1, 0, &[], &hevc_access_unit(true)),
                simple_block(2, 0, &[], &eac3_frame(Some(16))),
            ],
        );
        let res = probe_bytes(&atmos).unwrap();
        assert_eq!(res.tracks[0].hdr_format, Some(HdrFormat::Hdr10Plus));
        assert!(!res.tracks[0].atmos);
        assert!(res.tracks[1].atmos);

        let plain = mkv_with_cluster(
            b"A_EAC3",
            &[
                simple_block(1, 0, &[], &hevc_access_unit(false)),
                simple_block(2, 0, &[], &eac3_frame(None)),
            ],
        );
        let res = probe_bytes(&plain).unwrap();
        assert_eq!(res.tracks[0].hdr_format, Some(HdrFormat::Hdr10));
        assert!(!res.tracks[1].atmos);
    }

    #[test]
    fn reads_the_first_frame_behind_lacing_and_inside_block_groups() {
        use crate::bitstream::test_support::{eac3_frame, truehd_access_unit};

        let frame = eac3_frame(Some(16));
        // Xiph lacing, 2 frames: count - 1, then the first frame's size (64 bytes).
        let xiph = mkv_with_cluster(b"A_EAC3", &[simple_block(2, 1, &[1, 64], &frame)]);
        assert!(probe_bytes(&xiph).unwrap().tracks[1].atmos);
        // EBML lacing, 2 frames: count - 1, then the first size as a 1-byte varint.
        let ebml = mkv_with_cluster(b"A_EAC3", &[simple_block(2, 3, &[1, 0x80 | 64], &frame)]);
        assert!(probe_bytes(&ebml).unwrap().tracks[1].atmos);
        // Fixed-size lacing: only the count.
        let fixed = mkv_with_cluster(b"A_EAC3", &[simple_block(2, 2, &[1], &frame)]);
        assert!(probe_bytes(&fixed).unwrap().tracks[1].atmos);

        // TrueHD Atmos in a BlockGroup, after an access unit without major sync.
        let mut payload = vec![0x82, 0, 0, 0];
        payload.extend_from_slice(&truehd_access_unit(true));
        let group = elem(ID_BLOCK_GROUP, &elem(ID_BLOCK, &payload));
        let truehd = mkv_with_cluster(b"A_TRUEHD", &[simple_block(2, 0, &[], &[0u8; 40]), group]);
        assert!(probe_bytes(&truehd).unwrap().tracks[1].atmos);
        let plain = mkv_with_cluster(
            b"A_TRUEHD",
            &[simple_block(2, 0, &[], &truehd_access_unit(false))],
        );
        assert!(!probe_bytes(&plain).unwrap().tracks[1].atmos);
    }

    #[test]
    fn truncated_first_cluster_never_fails_the_probe() {
        use crate::bitstream::test_support::{eac3_frame, hevc_access_unit};

        let valid = mkv_with_cluster(
            b"A_EAC3",
            &[
                simple_block(1, 0, &[], &hevc_access_unit(true)),
                simple_block(2, 0, &[], &eac3_frame(Some(16))),
            ],
        );
        let headers_only = probe_bytes(&valid).unwrap().tracks.len();
        for cut in (valid.len() - 150)..valid.len() {
            if let Ok(res) = probe_bytes(&valid[..cut]) {
                assert_eq!(res.tracks.len(), headers_only);
            }
        }
    }

    #[test]
    fn handles_malformed_and_truncated_mkv_without_panicking() {
        // Truncated right after EBML magic
        assert!(probe_bytes(&[0x1A, 0x45, 0xDF, 0xA3, 0x9F, 0x42, 0x86, 0x81]).is_err());
        // Zero VINT ID
        assert!(probe_bytes(&[0x1A, 0x45, 0xDF, 0xA3, 0x00, 0x00, 0x00, 0x00]).is_err());
        // Truncated valid MKV at every byte prefix must never panic
        let valid = build_synthetic_mkv("matroska", Some(16), Some(8));
        for cut in 0..valid.len() {
            let _ = probe_bytes(&valid[..cut]);
        }
    }

    /// EBML size field on 8 bytes (marker `0x01` + 56-bit value), for sizes above 256 MiB.
    fn vint_size_8(size: u64) -> [u8; 8] {
        let mut bytes = size.to_be_bytes();
        bytes[0] = 0x01;
        bytes
    }

    #[test]
    fn skips_large_cluster_without_reading_it() {
        // A Segment whose Info and Tracks are followed by one Cluster of nearly 2 GiB that runs
        // to the end of the file. The payload is sparse (zeros, never written to disk).
        let size: u64 = 2 * 1024 * 1024 * 1024;
        let (ebml, head) = synthetic_mkv_head("matroska", Some(16), None);
        let cluster_header_len = 4 + 8;
        let segment_header_len = 4 + 8;
        let segment_size = size - (ebml.len() + segment_header_len) as u64;
        let cluster_size = segment_size - (head.len() + cluster_header_len) as u64;

        let mut prefix = ebml;
        prefix.extend_from_slice(&ID_SEGMENT.to_be_bytes());
        prefix.extend_from_slice(&vint_size_8(segment_size));
        prefix.extend_from_slice(&head);
        prefix.extend_from_slice(&ID_CLUSTER.to_be_bytes());
        prefix.extend_from_slice(&vint_size_8(cluster_size));

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("huge_cluster.mkv");
        {
            let mut f = std::fs::File::create(&path).unwrap();
            f.write_all(&prefix).unwrap();
            f.set_len(size).unwrap();
        }
        let res = crate::probe_file(&path).expect("probe MKV with a 2 GiB Cluster");
        assert_eq!(res.size_bytes, size);
        assert_eq!(res.tracks.len(), 3);

        // The same probe through a counting reader (CAR-259): the parser stops at the Cluster
        // header and never reads its payload. A wall-clock bound (< 5 ms) failed at random on
        // busy CI machines; the byte count does not depend on the machine.
        let mut reader = CountingReader::new(std::fs::File::open(&path).unwrap());
        let counted = crate::probe_reader(&mut reader).expect("probe through counting reader");
        assert_eq!(counted.tracks.len(), 3);
        let budget = prefix.len() as u64 + 4 * 1024;
        assert!(
            reader.bytes_read <= budget,
            "read {} bytes of an MKV with a 2 GiB Cluster, expected at most {budget}: \
             the Cluster payload was read",
            reader.bytes_read
        );
    }

    /// A film whose first SeekHead leads to its Cues through `secondary` SeekHeads at the
    /// tail, each pointing at the next one.
    fn mkv_with_chained_seek_heads(secondary: usize) -> Vec<u8> {
        let info_el = elem(ID_INFO, &elem_uint(ID_TIMESTAMP_SCALE, 1_000_000));
        let mut v_track = elem_uint(ID_TRACK_NUMBER, 1);
        v_track.extend(elem_uint(ID_TRACK_TYPE, 1));
        v_track.extend(elem(ID_CODEC_ID, b"V_MPEGH/ISO/HEVC"));
        let tracks_el = elem(ID_TRACKS, &elem(ID_TRACK_ENTRY, &v_track));
        let cluster = elem(ID_CLUSTER, &[0u8; 64]);

        let seek_head = |target: u32, rel_offset: u64| {
            let mut entry = elem(ID_SEEK_ID, &target.to_be_bytes());
            entry.extend(elem(ID_SEEK_POSITION, &rel_offset.to_be_bytes()));
            elem(ID_SEEK_HEAD, &elem(ID_SEEK, &entry))
        };
        let head_len = seek_head(ID_SEEK_HEAD, 0).len() as u64;
        assert_eq!(seek_head(ID_CUES, 0).len() as u64, head_len);
        let cluster_rel = head_len + (info_el.len() + tracks_el.len()) as u64;
        let tail_rel = cluster_rel + cluster.len() as u64;
        let cues_rel = tail_rel + secondary as u64 * head_len;

        let mut cue = elem_uint(ID_CUE_TIME, 0);
        let mut position = elem_uint(ID_CUE_TRACK, 1);
        position.extend(elem_uint(ID_CUE_CLUSTER_POSITION, cluster_rel));
        cue.extend(elem(ID_CUE_TRACK_POSITIONS, &position));
        let cues_el = elem(ID_CUES, &elem(ID_CUE_POINT, &cue));

        let next = |index: usize| {
            if index == secondary {
                seek_head(ID_CUES, cues_rel)
            } else {
                seek_head(ID_SEEK_HEAD, tail_rel + index as u64 * head_len)
            }
        };
        let mut seg_payload = next(0);
        seg_payload.extend(&info_el);
        seg_payload.extend(&tracks_el);
        seg_payload.extend(&cluster);
        for index in 1..=secondary {
            seg_payload.extend(next(index));
        }
        seg_payload.extend(&cues_el);

        let mut mkv = elem(ID_EBML, &elem(ID_DOC_TYPE, b"matroska"));
        mkv.extend(elem(ID_SEGMENT, &seg_payload));
        mkv
    }

    #[test]
    fn only_a_few_secondary_seek_heads_are_followed() {
        for secondary in 0..=MAX_FOLLOWED_SEEK_HEADS {
            let res = probe_bytes(&mkv_with_chained_seek_heads(secondary)).expect("probe");
            assert_eq!(res.cues.len(), 1, "{secondary} secondary SeekHeads");
        }
        // One more: the probe still succeeds, without the seek index behind the chain.
        let res =
            probe_bytes(&mkv_with_chained_seek_heads(MAX_FOLLOWED_SEEK_HEADS + 1)).expect("probe");
        assert!(res.cues.is_empty());
    }

    #[test]
    fn extracts_cues_via_seekhead_at_tail_without_scanning_clusters() {
        // Build an MKV with SeekHead -> Cues located after a Cluster,
        // containing interleaved video (track 1) and audio (track 2) cues.
        let mut info = elem_uint(ID_TIMESTAMP_SCALE, 1_000_000);
        info.extend(elem(ID_DURATION, &12_000.0_f64.to_be_bytes()));
        let info_el = elem(ID_INFO, &info);

        let mut v_track = elem_uint(ID_TRACK_NUMBER, 1);
        v_track.extend(elem_uint(ID_TRACK_TYPE, 1));
        v_track.extend(elem(ID_CODEC_ID, b"V_MPEGH/ISO/HEVC"));
        let mut a_track = elem_uint(ID_TRACK_NUMBER, 2);
        a_track.extend(elem_uint(ID_TRACK_TYPE, 2));
        a_track.extend(elem(ID_CODEC_ID, b"A_AC3"));
        let mut tracks_payload = elem(ID_TRACK_ENTRY, &v_track);
        tracks_payload.extend(elem(ID_TRACK_ENTRY, &a_track));
        let tracks_el = elem(ID_TRACKS, &tracks_payload);

        let cluster1 = elem(ID_CLUSTER, &[0u8; 64]);
        let cluster2 = elem(ID_CLUSTER, &[0u8; 64]);

        // Pre-compute SeekHead with a placeholder offset, then fill exact relative offset to Cues.
        let make_seek_head = |cues_rel_offset: u64| {
            let mut seek_entry = elem(ID_SEEK_ID, &ID_CUES.to_be_bytes());
            seek_entry.extend(elem(ID_SEEK_POSITION, &cues_rel_offset.to_be_bytes()));
            elem(ID_SEEK_HEAD, &elem(ID_SEEK, &seek_entry))
        };

        let seek_head_len = make_seek_head(0).len();
        let cluster1_rel = (seek_head_len + info_el.len() + tracks_el.len()) as u64;
        let cluster2_rel = cluster1_rel + cluster1.len() as u64;
        let cues_rel = cluster2_rel + cluster2.len() as u64;

        let seek_head_el = make_seek_head(cues_rel);
        assert_eq!(seek_head_el.len(), seek_head_len);

        let make_cue = |time_ms: u64, track: u64, rel_pos: u64| {
            let mut tp = elem_uint(ID_CUE_TRACK, track);
            tp.extend(elem_uint(ID_CUE_CLUSTER_POSITION, rel_pos));
            let mut pt = elem_uint(ID_CUE_TIME, time_ms);
            pt.extend(elem(ID_CUE_TRACK_POSITIONS, &tp));
            elem(ID_CUE_POINT, &pt)
        };

        let mut cues_payload = Vec::new();
        cues_payload.extend(make_cue(0, 1, cluster1_rel));
        cues_payload.extend(make_cue(0, 2, cluster1_rel + 10)); // audio cue should be filtered out
        cues_payload.extend(make_cue(4000, 1, cluster2_rel));
        let cues_el = elem(ID_CUES, &cues_payload);

        let mut seg_payload = Vec::new();
        seg_payload.extend(&seek_head_el);
        seg_payload.extend(&info_el);
        seg_payload.extend(&tracks_el);
        seg_payload.extend(&cluster1);
        seg_payload.extend(&cluster2);
        seg_payload.extend(&cues_el);

        let ebml_el = elem(ID_EBML, &elem(ID_DOC_TYPE, b"matroska"));
        let seg_el = elem(ID_SEGMENT, &seg_payload);
        let segment_data_start = (ebml_el.len() + (seg_el.len() - seg_payload.len())) as u64;

        let mut mkv = Vec::new();
        mkv.extend(&ebml_el);
        mkv.extend(&seg_el);

        let res = probe_bytes(&mkv).expect("probe MKV with SeekHead -> Cues");
        assert_eq!(
            res.cues,
            vec![
                MkvCuePoint {
                    timestamp_ms: 0,
                    cluster_offset: segment_data_start + cluster1_rel,
                },
                MkvCuePoint {
                    timestamp_ms: 4000,
                    cluster_offset: segment_data_start + cluster2_rel,
                },
            ]
        );
    }
}
