//! Pure-Rust ISOBMFF (`.mp4`, `.m4v`, `.mov`) seekable box parser.
//!
//! Walks top-level boxes and skips `mdat` payloads via `Seek` (supporting 64-bit `largesize` boxes)
//! so multi-gigabyte files probe in sub-millisecond time even when `moov` sits at the end.

use std::io::{Read, Seek, SeekFrom};

use caramel_core::{CaramelError, CaramelResult, HdrFormat, TrackKind};

use crate::pcm::PcmFormat;
use crate::{
    ProbeResult, ProbedTrack, classify_hdr, compute_bitrate_bps, normalize_language,
    normalize_title, parse_dv_profile,
};

/// Maximum number of sibling boxes scanned per container level to prevent DoS.
const MAX_BOXES_PER_LEVEL: usize = 4096;
/// Maximum payload size read into memory for small metadata boxes (`colr`, `esds`, `dvcC`, etc.).
const MAX_META_BOX_BYTES: u64 = 64 * 1024;
/// Most tracks whose first sample is read (Atmos and HDR10+ detection) in one file.
const MAX_SAMPLE_READS_PER_FILE: u32 = 64;

#[derive(Debug, Clone, Copy)]
struct BoxHeader {
    fourcc: [u8; 4],
    payload_start: u64,
    end: u64,
}

impl BoxHeader {
    fn payload_len(self) -> u64 {
        self.end.saturating_sub(self.payload_start)
    }
}

/// Parses an ISOBMFF (MP4 / M4V / MOV) stream into a [`ProbeResult`].
///
/// # Errors
/// Returns [`CaramelError::Validation`] if box headers are invalid or `moov` is missing.
pub fn parse_mp4<R: Read + Seek>(reader: &mut R, size_bytes: u64) -> CaramelResult<ProbeResult> {
    reader.seek(SeekFrom::Start(0))?;

    let mut container = "mp4".to_string();
    let mut found_ftyp = false;
    let mut found_moov = false;
    let mut duration_seconds: Option<f64> = None;
    let mut tracks: Vec<ProbedTrack> = Vec::new();

    for _ in 0..MAX_BOXES_PER_LEVEL {
        let pos = reader.stream_position()?;
        if pos >= size_bytes || (found_ftyp && found_moov) {
            break;
        }
        let header = read_box_header(reader, size_bytes)?;
        match &header.fourcc {
            b"ftyp" => {
                found_ftyp = true;
                if header.payload_len() >= 4 {
                    let mut brand = [0u8; 4];
                    reader.read_exact(&mut brand)?;
                    container = map_ftyp_brand(&brand).to_string();
                }
            }
            b"moov" => {
                found_moov = true;
                let (dur, parsed_tracks) = parse_moov(reader, header.end)?;
                duration_seconds = dur;
                tracks = parsed_tracks;
            }
            _ => {
                // Skip `mdat`, `free`, `skip`, `wide`, etc. via Seek — O(1) even for multi-GB mdat!
            }
        }
        if header.end <= pos {
            break;
        }
        reader.seek(SeekFrom::Start(header.end))?;
    }

    if !found_moov {
        return Err(CaramelError::Validation(
            "invalid MP4/MOV: missing moov box".into(),
        ));
    }

    let bitrate_bps = compute_bitrate_bps(size_bytes, duration_seconds);

    Ok(ProbeResult {
        container,
        size_bytes,
        duration_seconds,
        bitrate_bps,
        tracks,
        cues: Vec::new(),
        chapters: Vec::new(),
    })
}

fn map_ftyp_brand(brand: &[u8; 4]) -> &'static str {
    match brand {
        b"qt  " => "mov",
        b"M4V " | b"M4VH" | b"M4VP" => "m4v",
        _ => "mp4",
    }
}

fn parse_moov<R: Read + Seek>(
    reader: &mut R,
    moov_end: u64,
) -> CaramelResult<(Option<f64>, Vec<ProbedTrack>)> {
    let mut duration_seconds: Option<f64> = None;
    let mut tracks: Vec<ProbedTrack> = Vec::new();
    let mut sample_reads_left = MAX_SAMPLE_READS_PER_FILE;

    for _ in 0..MAX_BOXES_PER_LEVEL {
        let pos = reader.stream_position()?;
        if pos >= moov_end {
            break;
        }
        let header = read_box_header(reader, moov_end)?;
        match &header.fourcc {
            b"mvhd" => {
                duration_seconds = parse_mvhd(reader, header)?;
            }
            b"trak" => {
                let stream_index = i32::try_from(tracks.len()).unwrap_or(i32::MAX);
                if let Some(track) =
                    parse_trak(reader, header.end, stream_index, &mut sample_reads_left)?
                {
                    tracks.push(track);
                }
            }
            _ => {}
        }
        if header.end <= pos {
            break;
        }
        reader.seek(SeekFrom::Start(header.end))?;
    }

    Ok((duration_seconds, tracks))
}

fn parse_mvhd<R: Read + Seek>(reader: &mut R, header: BoxHeader) -> CaramelResult<Option<f64>> {
    if header.payload_len() < 4 {
        return Ok(None);
    }
    let mut vf = [0u8; 4];
    reader.read_exact(&mut vf)?;
    let version = vf[0];

    let (timescale, duration) = match version {
        0 => {
            if header.payload_len() < 20 {
                return Ok(None);
            }
            reader.seek(SeekFrom::Current(8))?; // creation_time + modification_time
            let ts = read_u32_be(reader)?;
            let dur = read_u32_be(reader)?;
            if dur == u32::MAX {
                return Ok(None);
            }
            (ts, u64::from(dur))
        }
        1 => {
            if header.payload_len() < 32 {
                return Ok(None);
            }
            reader.seek(SeekFrom::Current(16))?; // creation_time + modification_time
            let ts = read_u32_be(reader)?;
            let dur = read_u64_be(reader)?;
            if dur == u64::MAX {
                return Ok(None);
            }
            (ts, dur)
        }
        _ => return Ok(None),
    };

    if timescale == 0 || duration == 0 {
        return Ok(None);
    }
    Ok(Some(duration as f64 / f64::from(timescale)))
}

#[derive(Default)]
struct TrackBuilder {
    kind: Option<TrackKind>,
    codec: Option<String>,
    language: Option<String>,
    title: Option<String>,
    is_default: bool,
    is_forced: bool,
    tkhd_width: Option<i32>,
    tkhd_height: Option<i32>,
    width: Option<i32>,
    height: Option<i32>,
    transfer: Option<u64>,
    primaries: Option<u64>,
    dv_profile: Option<i32>,
    channels: Option<i32>,
    bitrate_bps: Option<i64>,
    atmos: bool,
    /// File offset of the track's first sample (first `stco` / `co64` entry).
    first_sample_offset: Option<u64>,
    /// NAL length prefix size from `hvcC` (`lengthSizeMinusOne + 1`).
    nal_length_size: Option<usize>,
}

fn parse_trak<R: Read + Seek>(
    reader: &mut R,
    trak_end: u64,
    stream_index: i32,
    sample_reads_left: &mut u32,
) -> CaramelResult<Option<ProbedTrack>> {
    let mut tb = TrackBuilder {
        is_default: true,
        ..TrackBuilder::default()
    };

    for _ in 0..MAX_BOXES_PER_LEVEL {
        let pos = reader.stream_position()?;
        if pos >= trak_end {
            break;
        }
        let header = read_box_header(reader, trak_end)?;
        match &header.fourcc {
            b"tkhd" => parse_tkhd(reader, header, &mut tb)?,
            b"mdia" => parse_mdia(reader, header.end, &mut tb)?,
            _ => {}
        }
        if header.end <= pos {
            break;
        }
        reader.seek(SeekFrom::Start(header.end))?;
    }

    let Some(kind) = tb.kind else {
        return Ok(None);
    };

    let codec = tb.codec.unwrap_or_else(|| "unknown".to_string());
    let mut hdr_format = if kind == TrackKind::Video {
        Some(classify_hdr(tb.dv_profile, tb.transfer, tb.primaries))
    } else {
        None
    };

    // Dolby Atmos and HDR10+ are only signalled inside the coded frames (older muxers do not
    // even copy the Atmos flag into `dec3`): read the head of the track's first sample.
    // The caller seeks to the end of this `trak` afterwards. A failed read changes nothing.
    if let Some(offset) = tb.first_sample_offset {
        let wanted = match (kind, codec.as_str(), hdr_format) {
            (TrackKind::Audio, "eac3", _) if !tb.atmos => 1024,
            (TrackKind::Audio, "truehd", _) => 1024,
            (TrackKind::Video, "hevc", Some(HdrFormat::Hdr10)) => 64 * 1024,
            _ => 0,
        };
        // Any number of tracks can point at the same sample: only so many are read per file.
        if wanted > 0 && *sample_reads_left > 0 {
            *sample_reads_left -= 1;
            let head = read_sample_head(reader, offset, wanted);
            match kind {
                TrackKind::Video => {
                    if crate::bitstream::hevc_has_hdr10_plus(&head, tb.nal_length_size.unwrap_or(4))
                    {
                        hdr_format = Some(HdrFormat::Hdr10Plus);
                    }
                }
                _ if codec == "eac3" => {
                    tb.atmos = crate::bitstream::eac3_extension(&head).is_some_and(|e| e.atmos);
                }
                _ => tb.atmos = crate::bitstream::truehd_atmos(&head).unwrap_or(false),
            }
        }
    }

    Ok(Some(ProbedTrack {
        stream_index,
        kind,
        codec,
        language: tb.language,
        title: tb.title,
        is_default: tb.is_default,
        is_forced: tb.is_forced,
        width: if kind == TrackKind::Video {
            tb.width.or(tb.tkhd_width)
        } else {
            None
        },
        height: if kind == TrackKind::Video {
            tb.height.or(tb.tkhd_height)
        } else {
            None
        },
        hdr_format,
        dv_profile: if kind == TrackKind::Video {
            tb.dv_profile
        } else {
            None
        },
        channels: if kind == TrackKind::Audio {
            tb.channels
        } else {
            None
        },
        bitrate_bps: tb.bitrate_bps,
        atmos: kind == TrackKind::Audio && tb.atmos,
    }))
}

/// Reads up to `len` bytes at `offset`; returns what could be read (empty on any error).
fn read_sample_head<R: Read + Seek>(reader: &mut R, offset: u64, len: u64) -> Vec<u8> {
    let mut head = Vec::new();
    if reader.seek(SeekFrom::Start(offset)).is_ok() {
        let _ = reader.by_ref().take(len).read_to_end(&mut head);
    }
    head
}

fn parse_tkhd<R: Read + Seek>(
    reader: &mut R,
    header: BoxHeader,
    tb: &mut TrackBuilder,
) -> CaramelResult<()> {
    if header.payload_len() < 4 {
        return Ok(());
    }
    let mut vf = [0u8; 4];
    reader.read_exact(&mut vf)?;
    let version = vf[0];
    let flags = u32::from_be_bytes([0, vf[1], vf[2], vf[3]]);
    tb.is_default = (flags & 0x0000_0001) != 0;

    let min_len: u64 = if version == 1 { 96 } else { 84 };
    if header.payload_len() >= min_len {
        let dims_offset = header.payload_start + (min_len - 8);
        reader.seek(SeekFrom::Start(dims_offset))?;
        let w = read_u32_be(reader)? >> 16;
        let h = read_u32_be(reader)? >> 16;
        if w > 0 {
            tb.tkhd_width = i32::try_from(w).ok();
        }
        if h > 0 {
            tb.tkhd_height = i32::try_from(h).ok();
        }
    }
    Ok(())
}

fn parse_mdia<R: Read + Seek>(
    reader: &mut R,
    mdia_end: u64,
    tb: &mut TrackBuilder,
) -> CaramelResult<()> {
    for _ in 0..MAX_BOXES_PER_LEVEL {
        let pos = reader.stream_position()?;
        if pos >= mdia_end {
            break;
        }
        let header = read_box_header(reader, mdia_end)?;
        match &header.fourcc {
            b"mdhd" => parse_mdhd(reader, header, tb)?,
            b"hdlr" => parse_hdlr(reader, header, tb)?,
            b"minf" => parse_minf(reader, header.end, tb)?,
            _ => {}
        }
        if header.end <= pos {
            break;
        }
        reader.seek(SeekFrom::Start(header.end))?;
    }
    Ok(())
}

fn parse_mdhd<R: Read + Seek>(
    reader: &mut R,
    header: BoxHeader,
    tb: &mut TrackBuilder,
) -> CaramelResult<()> {
    if header.payload_len() < 4 {
        return Ok(());
    }
    let mut vf = [0u8; 4];
    reader.read_exact(&mut vf)?;
    let version = vf[0];

    let lang_offset = match version {
        0 => 20u64, // 4 (vf) + 4 (create) + 4 (mod) + 4 (ts) + 4 (dur)
        1 => 32u64, // 4 (vf) + 8 (create) + 8 (mod) + 4 (ts) + 8 (dur)
        _ => return Ok(()),
    };
    if header.payload_len() < lang_offset + 2 {
        return Ok(());
    }
    reader.seek(SeekFrom::Start(header.payload_start + lang_offset))?;
    let packed = read_u16_be(reader)?;
    let c1 = (((packed >> 10) & 0x1F) as u8).wrapping_add(0x60);
    let c2 = (((packed >> 5) & 0x1F) as u8).wrapping_add(0x60);
    let c3 = ((packed & 0x1F) as u8).wrapping_add(0x60);
    if c1.is_ascii_lowercase() && c2.is_ascii_lowercase() && c3.is_ascii_lowercase() {
        let lang = [c1, c2, c3];
        if let Ok(s) = std::str::from_utf8(&lang) {
            tb.language = normalize_language(s);
        }
    }
    Ok(())
}

fn parse_hdlr<R: Read + Seek>(
    reader: &mut R,
    header: BoxHeader,
    tb: &mut TrackBuilder,
) -> CaramelResult<()> {
    if header.payload_len() < 24 {
        return Ok(());
    }
    // Skip version+flags (4) + pre_defined (4)
    reader.seek(SeekFrom::Start(header.payload_start + 8))?;
    let mut handler_type = [0u8; 4];
    reader.read_exact(&mut handler_type)?;
    tb.kind = match &handler_type {
        b"vide" => Some(TrackKind::Video),
        b"soun" => Some(TrackKind::Audio),
        b"subt" | b"text" | b"sbtl" => Some(TrackKind::Subtitle),
        _ => None,
    };

    // Optional handler name after 12 reserved bytes (offset 24 from payload_start)
    let name_len = header.payload_len().saturating_sub(24).min(256) as usize;
    if name_len > 0 {
        reader.seek(SeekFrom::Start(header.payload_start + 24))?;
        let mut buf = vec![0u8; name_len];
        reader.read_exact(&mut buf)?;
        // QuickTime sometimes writes a Pascal string (length byte prefix)
        let raw_slice = if buf.len() > 1 && usize::from(buf[0]) == buf.len() - 1 {
            &buf[1..]
        } else {
            &buf[..]
        };
        let raw_str = String::from_utf8_lossy(raw_slice);
        if let Some(title) = normalize_title(&raw_str)
            && !is_generic_handler_name(&title)
        {
            tb.title = Some(title);
        }
    }
    Ok(())
}

fn is_generic_handler_name(name: &str) -> bool {
    matches!(
        name,
        "VideoHandler"
            | "SoundHandler"
            | "SubtitleHandler"
            | "Core Media Video"
            | "Core Media Audio"
            | "Apple Video Media Handler"
            | "Apple Sound Media Handler"
    )
}

fn parse_minf<R: Read + Seek>(
    reader: &mut R,
    minf_end: u64,
    tb: &mut TrackBuilder,
) -> CaramelResult<()> {
    for _ in 0..MAX_BOXES_PER_LEVEL {
        let pos = reader.stream_position()?;
        if pos >= minf_end {
            break;
        }
        let header = read_box_header(reader, minf_end)?;
        if &header.fourcc == b"stbl" {
            parse_stbl(reader, header.end, tb)?;
        }
        if header.end <= pos {
            break;
        }
        reader.seek(SeekFrom::Start(header.end))?;
    }
    Ok(())
}

fn parse_stbl<R: Read + Seek>(
    reader: &mut R,
    stbl_end: u64,
    tb: &mut TrackBuilder,
) -> CaramelResult<()> {
    for _ in 0..MAX_BOXES_PER_LEVEL {
        let pos = reader.stream_position()?;
        if pos >= stbl_end {
            break;
        }
        let header = read_box_header(reader, stbl_end)?;
        match &header.fourcc {
            b"stsd" => parse_stsd(reader, header, tb)?,
            // Chunk offsets: version+flags (4), entry_count (4), then 32- or 64-bit offsets.
            b"stco" | b"co64" if header.payload_len() >= 8 => {
                reader.seek(SeekFrom::Start(header.payload_start + 4))?;
                let wide = &header.fourcc == b"co64";
                let needed = if wide { 16 } else { 12 };
                if read_u32_be(reader)? > 0 && header.payload_len() >= needed {
                    let high = if wide { read_u32_be(reader)? } else { 0 };
                    let low = read_u32_be(reader)?;
                    tb.first_sample_offset = Some((u64::from(high) << 32) | u64::from(low));
                }
            }
            _ => {}
        }
        if header.end <= pos {
            break;
        }
        reader.seek(SeekFrom::Start(header.end))?;
    }
    Ok(())
}

fn parse_stsd<R: Read + Seek>(
    reader: &mut R,
    header: BoxHeader,
    tb: &mut TrackBuilder,
) -> CaramelResult<()> {
    if header.payload_len() < 8 {
        return Ok(());
    }
    // Skip version+flags (4), read entry_count (4)
    reader.seek(SeekFrom::Start(header.payload_start + 4))?;
    let entry_count = read_u32_be(reader)?;
    if entry_count == 0 {
        return Ok(());
    }

    let entry = read_box_header(reader, header.end)?;
    tb.codec = Some(map_mp4_fourcc(&entry.fourcc));

    match tb.kind {
        Some(TrackKind::Video) => parse_video_sample_entry(reader, entry, tb)?,
        Some(TrackKind::Audio) => parse_audio_sample_entry(reader, entry, tb)?,
        Some(TrackKind::Subtitle) | None => {}
    }

    Ok(())
}

fn parse_video_sample_entry<R: Read + Seek>(
    reader: &mut R,
    entry: BoxHeader,
    tb: &mut TrackBuilder,
) -> CaramelResult<()> {
    // VisualSampleEntry payload: 8 (SampleEntry) + 16 (pre_defined/reserved) + 4 (w/h) + 50 (rest) = 78 bytes
    if entry.payload_len() < 28 {
        return Ok(());
    }
    reader.seek(SeekFrom::Start(entry.payload_start + 24))?;
    let width = read_u16_be(reader)?;
    let height = read_u16_be(reader)?;
    if width > 0 {
        tb.width = Some(i32::from(width));
    }
    if height > 0 {
        tb.height = Some(i32::from(height));
    }

    if entry.payload_len() <= 78 {
        return Ok(());
    }
    reader.seek(SeekFrom::Start(entry.payload_start + 78))?;

    for _ in 0..MAX_BOXES_PER_LEVEL {
        let pos = reader.stream_position()?;
        if pos + 8 > entry.end {
            break;
        }
        let Ok(child) = read_box_header(reader, entry.end) else {
            break;
        };
        match &child.fourcc {
            b"colr" => parse_colr(reader, child, tb)?,
            b"hvcC" if child.payload_len() >= 22 => {
                // HEVCDecoderConfigurationRecord: byte 21 ends with lengthSizeMinusOne.
                let mut head = [0u8; 22];
                reader.read_exact(&mut head)?;
                tb.nal_length_size = Some(usize::from(head[21] & 0x03) + 1);
            }
            b"dvcC" | b"dvvC" | b"dvwC" => {
                let data = read_capped_bytes(reader, child.payload_len())?;
                if let Some(prof) = parse_dv_profile(&data) {
                    tb.dv_profile = Some(prof);
                }
            }
            b"btrt" => parse_btrt(reader, child, tb)?,
            _ => {}
        }
        if child.end <= pos {
            break;
        }
        reader.seek(SeekFrom::Start(child.end))?;
    }
    Ok(())
}

fn parse_colr<R: Read + Seek>(
    reader: &mut R,
    header: BoxHeader,
    tb: &mut TrackBuilder,
) -> CaramelResult<()> {
    if header.payload_len() < 10 {
        return Ok(());
    }
    let mut colr_type = [0u8; 4];
    reader.read_exact(&mut colr_type)?;
    if &colr_type == b"nclx" || &colr_type == b"nclc" {
        let primaries = read_u16_be(reader)?;
        let transfer = read_u16_be(reader)?;
        tb.primaries = Some(u64::from(primaries));
        tb.transfer = Some(u64::from(transfer));
    }
    Ok(())
}

fn parse_audio_sample_entry<R: Read + Seek>(
    reader: &mut R,
    entry: BoxHeader,
    tb: &mut TrackBuilder,
) -> CaramelResult<()> {
    // AudioSampleEntry v0 payload is 28 bytes before child boxes.
    if entry.payload_len() < 28 {
        return Ok(());
    }
    if is_pcm_fourcc(&entry.fourcc) {
        reader.seek(SeekFrom::Start(entry.payload_start))?;
        let body = read_capped_bytes(reader, entry.payload_len())?;
        if let Some(format) = PcmFormat::from_sample_entry(&entry.fourcc, &body) {
            tb.codec = Some(format.codec_name());
            tb.channels = Some(i32::from(format.channels));
            return Ok(());
        }
    }
    reader.seek(SeekFrom::Start(entry.payload_start + 8))?;
    let version = read_u16_be(reader)?;

    let children_offset: u64 = match version {
        0 => {
            reader.seek(SeekFrom::Start(entry.payload_start + 16))?;
            let ch = read_u16_be(reader)?;
            if ch > 0 {
                tb.channels = Some(i32::from(ch));
            }
            28
        }
        1 => {
            reader.seek(SeekFrom::Start(entry.payload_start + 16))?;
            let ch = read_u16_be(reader)?;
            if ch > 0 {
                tb.channels = Some(i32::from(ch));
            }
            44
        }
        2 => {
            // `SoundDescriptionV2`: the sample rate (a float) at 32, then the channels.
            if entry.payload_len() >= 44 {
                reader.seek(SeekFrom::Start(entry.payload_start + 40))?;
                let ch = read_u32_be(reader)?;
                if ch > 0 {
                    tb.channels = i32::try_from(ch).ok();
                }
            }
            64
        }
        _ => return Ok(()),
    };

    if entry.payload_len() <= children_offset {
        return Ok(());
    }
    reader.seek(SeekFrom::Start(entry.payload_start + children_offset))?;

    for _ in 0..MAX_BOXES_PER_LEVEL {
        let pos = reader.stream_position()?;
        if pos + 8 > entry.end {
            break;
        }
        let Ok(child) = read_box_header(reader, entry.end) else {
            break;
        };
        match &child.fourcc {
            b"dac3" => parse_dac3(reader, child, tb)?,
            b"dec3" => parse_dec3(reader, child, tb)?,
            b"dOps" => parse_dops(reader, child, tb)?,
            b"esds" => parse_esds(reader, child, tb)?,
            b"btrt" => parse_btrt(reader, child, tb)?,
            _ => {}
        }
        if child.end <= pos {
            break;
        }
        reader.seek(SeekFrom::Start(child.end))?;
    }
    Ok(())
}

fn parse_dac3<R: Read>(
    reader: &mut R,
    header: BoxHeader,
    tb: &mut TrackBuilder,
) -> CaramelResult<()> {
    if header.payload_len() < 3 {
        return Ok(());
    }
    let mut buf = [0u8; 3];
    reader.read_exact(&mut buf)?;
    // Bits: fscod(2) | bsid(5) | bsmod(3) | acmod(3) | lfeon(1) | bit_rate_code(5) | reserved(5)
    let bits = (u32::from(buf[0]) << 16) | (u32::from(buf[1]) << 8) | u32::from(buf[2]);
    let acmod = ((bits >> 11) & 0x07) as u8;
    let lfeon = ((bits >> 10) & 0x01) as i32;
    tb.channels = Some(ac3_acmod_channels(acmod) + lfeon);
    Ok(())
}

fn parse_dec3<R: Read>(
    reader: &mut R,
    header: BoxHeader,
    tb: &mut TrackBuilder,
) -> CaramelResult<()> {
    if header.payload_len() < 5 {
        return Ok(());
    }
    let mut buf = [0u8; 5];
    reader.read_exact(&mut buf)?;
    // Skip 2 bytes (data_rate 13 + num_ind_sub 3).
    // Next 3 bytes: fscod(2) | bsid(5) | reserved(1) | asvc(1) | bsmod(3) | acmod(3) | lfeon(1) | ...
    let b3 = buf[3];
    let acmod = (b3 >> 1) & 0x07;
    let lfeon = i32::from(b3 & 0x01);
    tb.channels = Some(ac3_acmod_channels(acmod) + lfeon);

    // One independent substream (the only layout muxers write for films): the box ends with
    // an optional Dolby Atmos extension, reserved(7) flag_ec3_extension_type_a(1)
    // complexity_index_type_a(8) (ETSI TS 103 420 §C.3.1).
    let num_ind_sub = buf[1] & 0x07;
    let num_dep_sub = (buf[4] >> 1) & 0x0F;
    if num_ind_sub == 0 {
        let substream_len: u64 = if num_dep_sub > 0 { 4 } else { 3 };
        let extension_at = 2 + substream_len;
        if header.payload_len() >= extension_at + 2 {
            let mut ext = [0u8; 1];
            if extension_at > 5 {
                reader.read_exact(&mut ext)?; // second chan_loc byte
            }
            reader.read_exact(&mut ext)?;
            tb.atmos = ext[0] & 0x01 == 1;
        }
    }
    Ok(())
}

const fn ac3_acmod_channels(acmod: u8) -> i32 {
    match acmod {
        0 => 2, // 1+1 (dual mono)
        1 => 1, // 1/0 (mono)
        2 => 2, // 2/0 (stereo)
        3 => 3, // 3/0
        4 => 3, // 2/1
        5 => 4, // 3/1
        6 => 4, // 2/2
        7 => 5, // 3/2 (5.0)
        _ => 2,
    }
}

fn parse_dops<R: Read>(
    reader: &mut R,
    header: BoxHeader,
    tb: &mut TrackBuilder,
) -> CaramelResult<()> {
    if header.payload_len() < 2 {
        return Ok(());
    }
    let mut buf = [0u8; 2];
    reader.read_exact(&mut buf)?;
    if buf[1] > 0 {
        tb.channels = Some(i32::from(buf[1]));
    }
    Ok(())
}

fn parse_esds<R: Read>(
    reader: &mut R,
    header: BoxHeader,
    tb: &mut TrackBuilder,
) -> CaramelResult<()> {
    if header.payload_len() < 8 {
        return Ok(());
    }
    let data = read_capped_bytes(reader, header.payload_len())?;
    // Skip FullBox version+flags (4 bytes)
    let mut i = 4usize;
    while i < data.len() {
        let tag = data[i];
        i += 1;
        let Some((desc_len, next_i)) = read_esds_len(&data, i) else {
            break;
        };
        i = next_i;
        let desc_end = i.saturating_add(desc_len).min(data.len());
        match tag {
            0x03 => {
                // ES_Descriptor: ES_ID(2) + flags(1) + optional fields, then nested descriptors
                if i + 3 > desc_end {
                    break;
                }
                let flags = data[i + 2];
                i += 3;
                if (flags & 0x80) != 0 {
                    i = i.saturating_add(2);
                }
                if (flags & 0x40) != 0 && i < desc_end {
                    let url_len = usize::from(data[i]);
                    i = i.saturating_add(1 + url_len);
                }
                if (flags & 0x20) != 0 {
                    i = i.saturating_add(2);
                }
                // Continue loop to parse nested tag 0x04
            }
            0x04 => {
                // DecoderConfigDescriptor: 13 bytes fixed header + nested tag 0x05
                if i + 13 > desc_end {
                    break;
                }
                let oti = data[i];
                let avg_bitrate =
                    u32::from_be_bytes([data[i + 9], data[i + 10], data[i + 11], data[i + 12]]);
                if avg_bitrate > 0 && tb.bitrate_bps.is_none() {
                    tb.bitrate_bps = Some(i64::from(avg_bitrate));
                }
                if let Some(codec) = map_esds_oti(oti) {
                    tb.codec = Some(codec.to_string());
                }
                i += 13;
                // Continue loop to parse nested tag 0x05
            }
            0x05 => {
                // AudioSpecificConfig (for AAC): extract channelConfiguration if present
                if tb.codec.as_deref() == Some("aac")
                    && let Some(ch) = parse_aac_asc_channels(&data[i..desc_end])
                {
                    tb.channels = Some(ch);
                }
                i = desc_end;
            }
            _ => {
                i = desc_end;
            }
        }
    }
    Ok(())
}

fn read_esds_len(data: &[u8], mut i: usize) -> Option<(usize, usize)> {
    let mut len = 0usize;
    for _ in 0..4 {
        let b = *data.get(i)?;
        i += 1;
        len = (len << 7) | usize::from(b & 0x7F);
        if (b & 0x80) == 0 {
            return Some((len, i));
        }
    }
    Some((len, i))
}

fn map_esds_oti(oti: u8) -> Option<&'static str> {
    match oti {
        0x40 | 0x66 | 0x67 | 0x68 => Some("aac"),
        0x69 | 0x6B => Some("mp3"),
        0xA5 => Some("ac3"),
        0xA6 => Some("eac3"),
        0xA9 => Some("dts"),
        0xAD => Some("opus"),
        _ => None,
    }
}

fn parse_aac_asc_channels(asc: &[u8]) -> Option<i32> {
    if asc.len() < 2 {
        return None;
    }
    // Bitstream: audioObjectType(5, +6 if == 31), samplingFrequencyIndex(4, +24 if == 15), channelConfiguration(4)
    let mut bit_pos = 0usize;
    let aot = read_bits(asc, &mut bit_pos, 5)?;
    if aot == 31 {
        let _ = read_bits(asc, &mut bit_pos, 6)?;
    }
    let sfi = read_bits(asc, &mut bit_pos, 4)?;
    if sfi == 15 {
        let _ = read_bits(asc, &mut bit_pos, 24)?;
    }
    let ch_cfg = read_bits(asc, &mut bit_pos, 4)?;
    match ch_cfg {
        1..=6 => Some(ch_cfg as i32),
        7 => Some(8),
        _ => None,
    }
}

fn read_bits(buf: &[u8], bit_pos: &mut usize, count: usize) -> Option<u32> {
    if *bit_pos + count > buf.len() * 8 {
        return None;
    }
    let mut val = 0u32;
    for _ in 0..count {
        let byte = buf[*bit_pos / 8];
        let shift = 7 - (*bit_pos % 8);
        val = (val << 1) | u32::from((byte >> shift) & 1);
        *bit_pos += 1;
    }
    Some(val)
}

fn parse_btrt<R: Read>(
    reader: &mut R,
    header: BoxHeader,
    tb: &mut TrackBuilder,
) -> CaramelResult<()> {
    if header.payload_len() < 12 {
        return Ok(());
    }
    let mut buf = [0u8; 12];
    reader.read_exact(&mut buf)?;
    let avg_bitrate = u32::from_be_bytes([buf[8], buf[9], buf[10], buf[11]]);
    if avg_bitrate > 0 {
        tb.bitrate_bps = Some(i64::from(avg_bitrate));
    }
    Ok(())
}

/// The codes QuickTime and MP4 files give uncompressed sound.
fn is_pcm_fourcc(fourcc: &[u8; 4]) -> bool {
    matches!(
        fourcc,
        b"sowt"
            | b"twos"
            | b"raw "
            | b"NONE"
            | b"in24"
            | b"in32"
            | b"fl32"
            | b"fl64"
            | b"lpcm"
            | b"alaw"
            | b"ulaw"
            | b"ipcm"
            | b"fpcm"
    )
}

fn map_mp4_fourcc(fourcc: &[u8; 4]) -> String {
    match fourcc {
        b"avc1" | b"avc3" => "h264".into(),
        b"hvc1" | b"hev1" | b"dvh1" | b"dvhe" => "hevc".into(),
        b"av01" | b"dav1" => "av1".into(),
        b"vp09" => "vp9".into(),
        b"vp08" => "vp8".into(),
        b"mp4v" => "mpeg4".into(),
        b"mp4a" => "aac".into(),
        b"ac-3" => "ac3".into(),
        b"ec-3" => "eac3".into(),
        b"mlpa" => "truehd".into(),
        b"Opus" => "opus".into(),
        b"fLaC" => "flac".into(),
        b"dtsc" | b"dtsh" | b"dtsl" | b"dtse" | b"dtsx" => "dts".into(),
        b"apco" | b"apcs" | b"apcn" | b"apch" | b"ap4h" | b"ap4x" => "prores".into(),
        b"tx3g" | b"text" => "mov_text".into(),
        b"wvtt" => "webvtt".into(),
        b"stpp" => "ttml".into(),
        b"mp4s" => "dvd_subtitle".into(),
        other => String::from_utf8_lossy(other).to_ascii_lowercase(),
    }
}

fn read_box_header<R: Read + Seek>(reader: &mut R, parent_end: u64) -> CaramelResult<BoxHeader> {
    let start = reader.stream_position()?;
    if start.saturating_add(8) > parent_end {
        return Err(CaramelError::Validation(
            "truncated ISOBMFF box header".into(),
        ));
    }

    let mut raw = [0u8; 8];
    reader.read_exact(&mut raw)?;
    let size32 = u32::from_be_bytes([raw[0], raw[1], raw[2], raw[3]]);
    let fourcc = [raw[4], raw[5], raw[6], raw[7]];

    let (payload_start, end) = if size32 == 0 {
        (start + 8, parent_end)
    } else if size32 == 1 {
        if start.saturating_add(16) > parent_end {
            return Err(CaramelError::Validation(
                "truncated 64-bit ISOBMFF box header".into(),
            ));
        }
        let size64 = read_u64_be(reader)?;
        if size64 < 16 {
            return Err(CaramelError::Validation(
                "invalid 64-bit ISOBMFF box size < 16".into(),
            ));
        }
        let end = start
            .checked_add(size64)
            .ok_or_else(|| CaramelError::Validation("ISOBMFF box size overflow".into()))?;
        if end > parent_end {
            return Err(CaramelError::Validation(
                "ISOBMFF box extends past parent boundary".into(),
            ));
        }
        (start + 16, end)
    } else {
        if size32 < 8 {
            return Err(CaramelError::Validation(
                "invalid ISOBMFF box size < 8".into(),
            ));
        }
        let end = start.saturating_add(u64::from(size32));
        if end > parent_end {
            return Err(CaramelError::Validation(
                "ISOBMFF box extends past parent boundary".into(),
            ));
        }
        (start + 8, end)
    };

    Ok(BoxHeader {
        fourcc,
        payload_start,
        end,
    })
}

fn read_capped_bytes<R: Read>(reader: &mut R, len: u64) -> CaramelResult<Vec<u8>> {
    let n = len.min(MAX_META_BOX_BYTES) as usize;
    let mut buf = vec![0u8; n];
    reader.read_exact(&mut buf)?;
    Ok(buf)
}

fn read_u16_be<R: Read>(reader: &mut R) -> CaramelResult<u16> {
    let mut b = [0u8; 2];
    reader.read_exact(&mut b)?;
    Ok(u16::from_be_bytes(b))
}

fn read_u32_be<R: Read>(reader: &mut R) -> CaramelResult<u32> {
    let mut b = [0u8; 4];
    reader.read_exact(&mut b)?;
    Ok(u32::from_be_bytes(b))
}

fn read_u64_be<R: Read>(reader: &mut R) -> CaramelResult<u64> {
    let mut b = [0u8; 8];
    reader.read_exact(&mut b)?;
    Ok(u64::from_be_bytes(b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::probe_bytes;
    use crate::test_io::CountingReader;
    use caramel_core::HdrFormat;
    use std::io::Write;

    fn mp4_box(fourcc: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let size = (8 + payload.len()) as u32;
        let mut out = Vec::with_capacity(size as usize);
        out.extend_from_slice(&size.to_be_bytes());
        out.extend_from_slice(fourcc);
        out.extend_from_slice(payload);
        out
    }

    fn full_box(fourcc: &[u8; 4], version: u8, flags: u32, payload: &[u8]) -> Vec<u8> {
        let mut body = Vec::with_capacity(4 + payload.len());
        body.push(version);
        body.push(((flags >> 16) & 0xFF) as u8);
        body.push(((flags >> 8) & 0xFF) as u8);
        body.push((flags & 0xFF) as u8);
        body.extend_from_slice(payload);
        mp4_box(fourcc, &body)
    }

    fn build_synthetic_mp4(
        brand: &[u8; 4],
        transfer: Option<u16>,
        dv_profile: Option<u8>,
    ) -> (Vec<u8>, Vec<u8>) {
        // ftyp
        let mut ftyp_body = Vec::new();
        ftyp_body.extend_from_slice(brand);
        ftyp_body.extend_from_slice(&0u32.to_be_bytes());
        let ftyp = mp4_box(b"ftyp", &ftyp_body);

        // mvhd (version 0: timescale=1000, duration=90_000 -> 90.0s)
        let mut mvhd_body = vec![0u8; 8];
        mvhd_body.extend_from_slice(&1000u32.to_be_bytes());
        mvhd_body.extend_from_slice(&90_000u32.to_be_bytes());
        let mvhd = full_box(b"mvhd", 0, 0, &mvhd_body);

        // Video trak
        let tkhd_v = full_box(b"tkhd", 0, 1, &[0u8; 80]);
        let mut mdhd_v_body = vec![0u8; 16];
        // "eng" packed: e=5, n=14, g=7 -> (5<<10)|(14<<5)|7 = 0x15C7
        mdhd_v_body.extend_from_slice(&0x15C7u16.to_be_bytes());
        mdhd_v_body.extend_from_slice(&0u16.to_be_bytes());
        let mdhd_v = full_box(b"mdhd", 0, 0, &mdhd_v_body);

        let mut hdlr_v_body = vec![0u8; 4];
        hdlr_v_body.extend_from_slice(b"vide");
        hdlr_v_body.extend_from_slice(&[0u8; 12]);
        hdlr_v_body.extend_from_slice(b"VideoHandler\0");
        let hdlr_v = full_box(b"hdlr", 0, 0, &hdlr_v_body);

        let mut hvc1_body = vec![0u8; 78];
        hvc1_body[24..26].copy_from_slice(&3840u16.to_be_bytes());
        hvc1_body[26..28].copy_from_slice(&2160u16.to_be_bytes());
        if let Some(tr) = transfer {
            let mut colr_body = Vec::new();
            colr_body.extend_from_slice(b"nclx");
            colr_body.extend_from_slice(&9u16.to_be_bytes()); // BT.2020
            colr_body.extend_from_slice(&tr.to_be_bytes());
            colr_body.extend_from_slice(&9u16.to_be_bytes());
            colr_body.push(0);
            hvc1_body.extend_from_slice(&mp4_box(b"colr", &colr_body));
        }
        if let Some(prof) = dv_profile {
            let dvcc = [1u8, 0, (prof << 1), 0x06, 0x10];
            hvc1_body.extend_from_slice(&mp4_box(b"dvcC", &dvcc));
        }
        let hvc1 = mp4_box(b"hvc1", &hvc1_body);

        let mut stsd_v_body = 1u32.to_be_bytes().to_vec();
        stsd_v_body.extend_from_slice(&hvc1);
        let stsd_v = full_box(b"stsd", 0, 0, &stsd_v_body);
        let stbl_v = mp4_box(b"stbl", &stsd_v);
        let minf_v = mp4_box(b"minf", &stbl_v);
        let mut mdia_v_body = mdhd_v;
        mdia_v_body.extend_from_slice(&hdlr_v);
        mdia_v_body.extend_from_slice(&minf_v);
        let mdia_v = mp4_box(b"mdia", &mdia_v_body);
        let mut trak_v_body = tkhd_v;
        trak_v_body.extend_from_slice(&mdia_v);
        let trak_v = mp4_box(b"trak", &trak_v_body);

        // Audio trak (AC-3 5.1 via dac3)
        let tkhd_a = full_box(b"tkhd", 0, 1, &[0u8; 80]);
        let mut mdhd_a_body = vec![0u8; 16];
        // "fra" packed: f=6, r=18, a=1 -> (6<<10)|(18<<5)|1 = 0x1A41
        mdhd_a_body.extend_from_slice(&0x1A41u16.to_be_bytes());
        mdhd_a_body.extend_from_slice(&0u16.to_be_bytes());
        let mdhd_a = full_box(b"mdhd", 0, 0, &mdhd_a_body);

        let mut hdlr_a_body = vec![0u8; 4];
        hdlr_a_body.extend_from_slice(b"soun");
        hdlr_a_body.extend_from_slice(&[0u8; 12]);
        let hdlr_a = full_box(b"hdlr", 0, 0, &hdlr_a_body);

        let mut ac3_body = vec![0u8; 28];
        ac3_body[16..18].copy_from_slice(&2u16.to_be_bytes()); // container says 2, dac3 says 5.1!
        // dac3: acmod=7 (5ch) at bits 11..=13, lfeon=1 at bit 10 => (7<<11)|(1<<10) = 0x3C00
        let dac3_bits: u32 = (7 << 11) | (1 << 10);
        let dac3_bytes = [
            ((dac3_bits >> 16) & 0xFF) as u8,
            ((dac3_bits >> 8) & 0xFF) as u8,
            (dac3_bits & 0xFF) as u8,
        ];
        ac3_body.extend_from_slice(&mp4_box(b"dac3", &dac3_bytes));
        let ac3_entry = mp4_box(b"ac-3", &ac3_body);

        let mut stsd_a_body = 1u32.to_be_bytes().to_vec();
        stsd_a_body.extend_from_slice(&ac3_entry);
        let stsd_a = full_box(b"stsd", 0, 0, &stsd_a_body);
        let stbl_a = mp4_box(b"stbl", &stsd_a);
        let minf_a = mp4_box(b"minf", &stbl_a);
        let mut mdia_a_body = mdhd_a;
        mdia_a_body.extend_from_slice(&hdlr_a);
        mdia_a_body.extend_from_slice(&minf_a);
        let mdia_a = mp4_box(b"mdia", &mdia_a_body);
        let mut trak_a_body = tkhd_a;
        trak_a_body.extend_from_slice(&mdia_a);
        let trak_a = mp4_box(b"trak", &trak_a_body);

        let mut moov_body = mvhd;
        moov_body.extend_from_slice(&trak_v);
        moov_body.extend_from_slice(&trak_a);
        let moov = mp4_box(b"moov", &moov_body);

        (ftyp, moov)
    }

    #[test]
    fn parses_dv_profile_5_and_ac3_51_in_mp4() {
        let (ftyp, moov) = build_synthetic_mp4(b"isom", Some(16), Some(5));
        let mut bytes = ftyp;
        bytes.extend_from_slice(&moov);
        let res = probe_bytes(&bytes).expect("valid synthetic MP4");

        assert_eq!(res.container, "mp4");
        assert!((res.duration_seconds.unwrap() - 90.0).abs() < 0.01);
        assert_eq!(res.tracks.len(), 2);

        let v = &res.tracks[0];
        assert_eq!(v.kind, TrackKind::Video);
        assert_eq!(v.codec, "hevc");
        assert_eq!(v.width, Some(3840));
        assert_eq!(v.height, Some(2160));
        assert_eq!(v.language.as_deref(), Some("eng"));
        assert_eq!(v.hdr_format, Some(HdrFormat::DolbyVision));
        assert_eq!(v.dv_profile, Some(5));

        let a = &res.tracks[1];
        assert_eq!(a.kind, TrackKind::Audio);
        assert_eq!(a.codec, "ac3");
        assert_eq!(a.channels, Some(6));
        assert_eq!(a.language.as_deref(), Some("fra"));
    }

    #[test]
    fn detects_hdr10_hlg_mov_and_m4v() {
        let (ftyp, moov) = build_synthetic_mp4(b"qt  ", Some(16), None);
        let mut mov_bytes = ftyp;
        mov_bytes.extend_from_slice(&moov);
        let mov = probe_bytes(&mov_bytes).unwrap();
        assert_eq!(mov.container, "mov");
        assert_eq!(mov.tracks[0].hdr_format, Some(HdrFormat::Hdr10));

        let (ftyp2, moov2) = build_synthetic_mp4(b"M4V ", Some(18), None);
        let mut m4v_bytes = ftyp2;
        m4v_bytes.extend_from_slice(&moov2);
        let m4v = probe_bytes(&m4v_bytes).unwrap();
        assert_eq!(m4v.container, "m4v");
        assert_eq!(m4v.tracks[0].hdr_format, Some(HdrFormat::Hlg));
    }

    #[test]
    fn handles_malformed_and_truncated_mp4_without_panicking() {
        // Missing moov
        let ftyp = mp4_box(b"ftyp", b"isom\0\0\0\0");
        assert!(probe_bytes(&ftyp).is_err());

        // Truncated at every byte prefix must never panic
        let (f, m) = build_synthetic_mp4(b"isom", Some(16), Some(8));
        let mut full = f;
        full.extend_from_slice(&m);
        for cut in 0..full.len() {
            let _ = probe_bytes(&full[..cut]);
        }
    }

    #[test]
    fn skips_2gib_mdat_to_reach_trailing_moov_without_reading_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("trailing_moov_2gib.mp4");
        let (ftyp, moov) = build_synthetic_mp4(b"isom", Some(16), None);
        let mdat_size: u64 = 2 * 1024 * 1024 * 1024; // 2 GiB using 64-bit largesize box

        {
            let mut f = std::fs::File::create(&path).unwrap();
            f.write_all(&ftyp).unwrap();
            // 64-bit extended box header: size32=1, fourcc="mdat", size64=mdat_size
            f.write_all(&1u32.to_be_bytes()).unwrap();
            f.write_all(b"mdat").unwrap();
            f.write_all(&mdat_size.to_be_bytes()).unwrap();
            // Sparse-seek to end of 2 GiB mdat and write trailing moov!
            let moov_offset = (ftyp.len() as u64) + mdat_size;
            f.seek(SeekFrom::Start(moov_offset)).unwrap();
            f.write_all(&moov).unwrap();
        }

        let res = crate::probe_file(&path).expect("probe 2 GiB MP4 with trailing moov");
        assert_eq!(res.container, "mp4");
        assert_eq!(res.tracks.len(), 2);
        assert_eq!(res.tracks[0].hdr_format, Some(HdrFormat::Hdr10));

        // The same probe through a counting reader: only the box headers and the `moov` are
        // read, never the payload of the `mdat` (a few KiB against 2 GiB).
        let mut reader = CountingReader::new(std::fs::File::open(&path).unwrap());
        let counted = crate::probe_reader(&mut reader).expect("probe through counting reader");
        assert_eq!(counted.tracks.len(), 2);
        let budget = (ftyp.len() + moov.len()) as u64 + 64 * 1024;
        assert!(
            reader.bytes_read <= budget,
            "read {} bytes of a 2 GiB MP4, expected at most {budget}: the mdat was not skipped",
            reader.bytes_read
        );
    }
}
