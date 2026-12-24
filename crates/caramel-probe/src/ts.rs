//! MPEG transport streams (`CAR-104`): broadcast and camcorder `.ts` files (188-byte
//! packets) and Blu-ray `.m2ts` files (192 bytes: a 4-byte timestamp, then the same packet).
//!
//! A transport stream has no header that lists its tracks with their sizes and durations.
//! The probe reads the Program Association and Program Map tables at the start of the file,
//! then the first bytes of each stream (SPS, audio frame headers, see [`crate::es`]), and the
//! last presentation timestamps from the end of the file for the duration. It reads at most
//! `HEAD_LIMIT` bytes from the start and `TAIL_BYTES` from the end, whatever the file size.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};

use caramel_core::{CaramelError, CaramelResult, TrackKind};

use crate::{ProbeResult, ProbedTrack, classify_hdr, compute_bitrate_bps, normalize_language};
use crate::{es, latm};

/// Most bytes read from the start of the file to find the tables and the stream headers.
const HEAD_LIMIT: u64 = 16 * 1024 * 1024;
/// Bytes read from the end of the file for the last timestamps.
const TAIL_BYTES: u64 = 4 * 1024 * 1024;
/// Packets read at a time.
const CHUNK_PACKETS: usize = 2048;
/// First bytes of a video stream kept to find its sequence header.
const VIDEO_KEEP: usize = 4 * 1024 * 1024;
/// First bytes of an audio stream kept to find a frame header.
const AUDIO_KEEP: usize = 64 * 1024;
/// Most streams taken from one Program Map Table.
const MAX_STREAMS: usize = 64;
/// PTS and DTS are 33-bit counters of a 90 kHz clock.
pub const PTS_MASK: u64 = (1 << 33) - 1;
const PTS_CLOCK: f64 = 90_000.0;

const PACKET: usize = 188;

/// Where the 188-byte packets sit in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    /// 188 for `.ts`, 192 for `.m2ts`.
    pub stride: usize,
    /// Bytes before the sync byte of each packet (4 in `.m2ts`).
    pub prefix: usize,
}

/// Recognizes a transport stream from its first bytes: three sync bytes (`0x47`) one packet
/// apart, at 188 or 192 bytes.
pub(crate) fn detect(head: &[u8]) -> Option<&'static str> {
    layout_of(head).map(Layout::container)
}

impl Layout {
    /// Container name of the probe result.
    fn container(self) -> &'static str {
        if self.stride == 192 { "m2ts" } else { "ts" }
    }
}

/// The packet layout of a transport stream, from its first bytes.
#[must_use]
pub fn layout_of(head: &[u8]) -> Option<Layout> {
    [
        Layout {
            stride: 188,
            prefix: 0,
        },
        Layout {
            stride: 192,
            prefix: 4,
        },
    ]
    .into_iter()
    .find(|l| (0..3).all(|i| head.get(l.prefix + i * l.stride) == Some(&0x47)))
}

/// A table section being put back together from the packets of one PID.
#[derive(Default)]
struct Section {
    buf: Vec<u8>,
    open: bool,
}

impl Section {
    /// Adds one packet's payload; returns the whole section once it is complete.
    fn push(&mut self, payload: &[u8], unit_start: bool) -> Option<Vec<u8>> {
        if unit_start {
            let pointer = usize::from(*payload.first()?);
            self.buf.clear();
            self.buf.extend_from_slice(payload.get(1 + pointer..)?);
            self.open = true;
        } else if self.open {
            self.buf.extend_from_slice(payload);
        } else {
            return None;
        }
        if self.buf.len() < 3 {
            return None;
        }
        let length = (usize::from(self.buf[1] & 0x0F) << 8 | usize::from(self.buf[2])) + 3;
        if length > 4096 {
            self.open = false;
            return None;
        }
        if self.buf.len() < length {
            return None;
        }
        self.open = false;
        Some(self.buf[..length].to_vec())
    }
}

/// One stream listed in the Program Map Table.
struct Stream {
    stream_type: u8,
    /// The stream's descriptors, raw.
    descriptors: Vec<u8>,
    first_pts: Option<u64>,
    last_pts: Option<u64>,
    /// First bytes of the stream's payload.
    data: Vec<u8>,
    /// Payload of the current PES is being kept.
    collecting: bool,
    /// Most bytes kept; 0 for a stream whose bytes are not needed (subtitles).
    keep: usize,
    /// Kept bytes at which to look for the headers again (doubles each time).
    next_check: usize,
    /// The headers were found in the kept bytes: nothing more to keep.
    ready: bool,
    /// Start of a PES header the packet ended in the middle of.
    cut_header: Vec<u8>,
    /// Bytes of a PES header still to come in the next packets.
    header_left: usize,
}

/// First look for a stream's headers after this many bytes.
const FIRST_CHECK: usize = 2048;

impl Stream {
    fn full(&self) -> bool {
        self.ready || self.data.len() >= self.keep
    }

    /// Looks for the headers once the kept bytes reach the next check.
    fn check(&mut self) {
        if self.ready || self.data.len() < self.next_check.min(self.keep) {
            return;
        }
        self.next_check = self.next_check.saturating_mul(2);
        // A sequence header still being received may already give its size, but not yet what
        // comes last in it: whether the picture is HDR.
        let video = |codec| es::video_params(codec, es::whole_units(&self.data)).is_some();
        self.ready = codec_of(self.stream_type, &self.descriptors, true).is_some_and(
            |(_, codec)| match codec {
                "h264" | "hevc" | "mpeg2video" | "vc1" => video(codec),
                "aac" => es::adts_channels(&self.data).is_some(),
                "aac_latm" => latm::first_mux(&self.data).is_some(),
                "ac3" | "eac3" => es::ac3_channels(&self.data).is_some(),
                "dts" => es::dts_channels(&self.data).is_some(),
                "truehd" => es::truehd_channels(&self.data).is_some(),
                SNIFF => sniff_audio(&self.data).is_some(),
                // MP2/MP3, LPCM: their first frame header is enough.
                _ => self.data.len() >= FIRST_CHECK,
            },
        );
    }
}

/// The state of the walk over the packets.
#[derive(Default)]
struct Walk {
    pat: Section,
    pmt: Section,
    pmt_pid: Option<u16>,
    /// The program's own descriptors (registration `HDMV` on Blu-ray).
    program_descriptors: Vec<u8>,
    /// Blu-ray stream types apply: 192-byte packets, or an `HDMV`/`HDPR` registration.
    bluray: bool,
    streams: Vec<Stream>,
    /// PID of each entry of `streams`.
    pids: Vec<u16>,
    by_pid: HashMap<u16, usize>,
    pmt_done: bool,
}

/// One 188-byte packet, read by [`packet`].
#[derive(Debug, Clone, Copy)]
pub struct Packet<'a> {
    /// A PES packet or a table section starts in this packet.
    pub unit_start: bool,
    pub pid: u16,
    /// The adaptation field's `random_access_indicator`: the stream can be decoded from here.
    pub random_access: bool,
    pub payload: &'a [u8],
}

/// Reads a 188-byte packet (from its sync byte); `None` for a damaged packet, one marked as
/// carrying errors, or one without payload.
#[must_use]
pub fn packet(packet: &[u8]) -> Option<Packet<'_>> {
    let (unit_start, pid, payload) = payload_of(packet)?;
    let random_access = packet[3] & 0x20 != 0 && packet[4] > 0 && packet[5] & 0x40 != 0;
    Some(Packet {
        unit_start,
        pid,
        random_access,
        payload,
    })
}

/// Payload of a 188-byte packet: unit start flag, PID, payload bytes.
fn payload_of(packet: &[u8]) -> Option<(bool, u16, &[u8])> {
    if packet.len() < PACKET || packet[0] != 0x47 || packet[1] & 0x80 != 0 {
        return None;
    }
    let unit_start = packet[1] & 0x40 != 0;
    let pid = u16::from(packet[1] & 0x1F) << 8 | u16::from(packet[2]);
    let control = (packet[3] >> 4) & 0x03;
    if control & 0x01 == 0 {
        return None;
    }
    let start = if control & 0x02 != 0 {
        5 + usize::from(packet[4])
    } else {
        4
    };
    Some((unit_start, pid, packet.get(start..PACKET)?))
}

/// The timestamps of a PES header (90 kHz) and where its payload starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PesHeader {
    pub pts: Option<u64>,
    /// Decode timestamp; `None` when the PES gives only a PTS (then DTS = PTS).
    pub dts: Option<u64>,
    /// Offset of the elementary stream bytes in the payload.
    pub payload_start: usize,
}

/// Reads the PES header at the start of a payload whose packet has the unit start flag.
#[must_use]
pub fn pes(payload: &[u8]) -> Option<PesHeader> {
    let (pts, payload_start) = pes_header(payload)?;
    // A DTS only follows a PTS ('11' flags) and only counts inside the header's length.
    let dts = if pts.is_some()
        && payload.get(7).is_some_and(|f| f & 0xC0 == 0xC0)
        && payload.get(8).is_some_and(|&len| len >= 10)
    {
        payload.get(14..19).map(|p| {
            (u64::from(p[0] >> 1) & 0x07) << 30
                | u64::from(p[1]) << 22
                | u64::from(p[2] >> 1) << 15
                | u64::from(p[3]) << 7
                | u64::from(p[4] >> 1)
        })
    } else {
        None
    };
    Some(PesHeader {
        pts,
        dts,
        payload_start,
    })
}

/// PTS of a PES header and where its payload starts.
fn pes_header(payload: &[u8]) -> Option<(Option<u64>, usize)> {
    if payload.get(..3)? != [0, 0, 1] {
        return None;
    }
    let stream_id = *payload.get(3)?;
    // Streams without the optional PES header (padding, private_stream_2…).
    if matches!(
        stream_id,
        0xBC | 0xBE | 0xBF | 0xF0 | 0xF1 | 0xF2 | 0xF8 | 0xFF
    ) {
        return Some((None, 6));
    }
    let flags = *payload.get(7)?;
    let header_len = usize::from(*payload.get(8)?);
    let pts = if flags & 0x80 != 0 && header_len >= 5 {
        let p = payload.get(9..14)?;
        Some(
            (u64::from(p[0] >> 1) & 0x07) << 30
                | u64::from(p[1]) << 22
                | u64::from(p[2] >> 1) << 15
                | u64::from(p[3]) << 7
                | u64::from(p[4] >> 1),
        )
    } else {
        None
    };
    Some((pts, 9 + header_len))
}

/// Whether [`pes_header`] could not read this start of a PES packet only because the packet of
/// the transport stream ends inside it.
fn pes_header_is_cut(payload: &[u8]) -> bool {
    payload.len() < 14 && payload.iter().zip(&[0, 0, 1]).all(|(a, b)| a == b)
}

impl Walk {
    fn packet(&mut self, packet: &[u8]) {
        let Some((unit_start, pid, payload)) = payload_of(packet) else {
            return;
        };
        if pid == 0 && self.pmt_pid.is_none() {
            if let Some(section) = self.pat.push(payload, unit_start) {
                self.pmt_pid = program_map_pid(&section);
            }
            return;
        }
        if Some(pid) == self.pmt_pid && !self.pmt_done {
            if let Some(section) = self.pmt.push(payload, unit_start) {
                self.read_pmt(&section);
            }
            return;
        }
        let Some(&index) = self.by_pid.get(&pid) else {
            return;
        };
        let stream = &mut self.streams[index];
        let mut body = payload;
        let mut joined = std::mem::take(&mut stream.cut_header);
        if unit_start || !joined.is_empty() {
            if !unit_start {
                joined.extend_from_slice(payload);
                body = &joined;
            }
            let Some((pts, at)) = pes_header(body) else {
                stream.collecting = false;
                if pes_header_is_cut(body) {
                    stream.cut_header = body.to_vec();
                }
                return;
            };
            stream.header_left = at.saturating_sub(body.len());
            if let Some(pts) = pts {
                stream.first_pts.get_or_insert(pts);
            }
            body = body.get(at..).unwrap_or_default();
            stream.collecting = !stream.full();
        } else if stream.header_left > 0 {
            let skipped = stream.header_left.min(body.len());
            stream.header_left -= skipped;
            body = &body[skipped..];
        }
        if stream.collecting {
            let room = stream.keep.saturating_sub(stream.data.len());
            stream.data.extend_from_slice(&body[..body.len().min(room)]);
            stream.check();
            stream.collecting = !stream.full();
        }
    }

    fn read_pmt(&mut self, section: &[u8]) {
        if section.first() != Some(&0x02) || section.len() < 16 {
            return;
        }
        let end = section.len() - 4; // CRC
        if !pmt_lengths_fit(section, end) {
            // A damaged table: wait for the next copy (it repeats every fraction of a second).
            return;
        }
        let program_info = usize::from(section[10] & 0x0F) << 8 | usize::from(section[11]);
        let mut at = 12 + program_info;
        self.program_descriptors = section.get(12..at).unwrap_or_default().to_vec();
        self.bluray |= matches!(
            registration(&self.program_descriptors).as_ref(),
            Some(b"HDMV" | b"HDPR")
        );
        while at + 5 <= end && self.streams.len() < MAX_STREAMS {
            let stream_type = section[at];
            let pid = u16::from(section[at + 1] & 0x1F) << 8 | u16::from(section[at + 2]);
            let info = usize::from(section[at + 3] & 0x0F) << 8 | usize::from(section[at + 4]);
            let descriptors = section
                .get(at + 5..(at + 5 + info).min(end))
                .unwrap_or_default()
                .to_vec();
            at += 5 + info;
            if self.by_pid.contains_key(&pid) {
                continue;
            }
            let keep = match codec_of(stream_type, &descriptors, self.bluray).map(|(kind, _)| kind)
            {
                Some(TrackKind::Video) => VIDEO_KEEP,
                Some(TrackKind::Audio) => AUDIO_KEEP,
                _ => 0,
            };
            self.by_pid.insert(pid, self.streams.len());
            self.pids.push(pid);
            self.streams.push(Stream {
                stream_type,
                descriptors,
                first_pts: None,
                last_pts: None,
                data: Vec::new(),
                collecting: false,
                keep,
                next_check: FIRST_CHECK,
                ready: false,
                cut_header: Vec::new(),
                header_left: 0,
            });
        }
        self.pmt_done = true;
    }

    /// Every video and audio stream has its first timestamp and its kept bytes.
    fn has_enough(&self) -> bool {
        self.pmt_done
            && self
                .streams
                .iter()
                .filter(|s| s.keep > 0)
                .all(|s| s.first_pts.is_some() && s.full())
    }
}

/// Every descriptor length of a Program Map section ends inside the section, before its CRC.
fn pmt_lengths_fit(section: &[u8], end: usize) -> bool {
    let program_info = usize::from(section[10] & 0x0F) << 8 | usize::from(section[11]);
    let mut at = 12 + program_info;
    if at > end {
        return false;
    }
    while at < end {
        let Some(info) = section.get(at + 3..at + 5) else {
            return false;
        };
        at += 5 + (usize::from(info[0] & 0x0F) << 8 | usize::from(info[1]));
        if at > end {
            return false;
        }
    }
    true
}

/// PID of the first program's Map Table in a Program Association section.
fn program_map_pid(section: &[u8]) -> Option<u16> {
    if section.first() != Some(&0x00) || section.len() < 12 {
        return None;
    }
    section[8..section.len() - 4]
        .as_chunks::<4>()
        .0
        .iter()
        .find(|[hi, lo, _, _]| u16::from_be_bytes([*hi, *lo]) != 0)
        .map(|[_, _, hi, lo]| u16::from(hi & 0x1F) << 8 | u16::from(*lo))
}

/// Descriptors of a descriptor loop, as (tag, content).
fn descriptors(raw: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let tag = *raw.get(at)?;
        let len = usize::from(*raw.get(at + 1)?);
        let content = raw.get(at + 2..at + 2 + len)?;
        at += 2 + len;
        Some((tag, content))
    })
}

fn has_descriptor(raw: &[u8], wanted: u8) -> bool {
    descriptors(raw).any(|(tag, _)| tag == wanted)
}

fn registration(raw: &[u8]) -> Option<[u8; 4]> {
    descriptors(raw)
        .find(|(tag, c)| *tag == 0x05 && c.len() >= 4)
        .map(|(_, c)| [c[0], c[1], c[2], c[3]])
}

/// Kind and codec name of a stream, from its type and descriptors; `None` for streams that
/// are not video, audio or subtitles (data, interactive menus, Blu-ray 3D extension views…).
pub(crate) fn codec_of(
    stream_type: u8,
    raw: &[u8],
    bluray: bool,
) -> Option<(TrackKind, &'static str)> {
    use TrackKind::{Audio, Subtitle, Video};
    Some(match stream_type {
        0x01 | 0x02 => (Video, "mpeg2video"),
        0x10 => (Video, "mpeg4"),
        0x1B => (Video, "h264"),
        0x24 => (Video, "hevc"),
        0xEA => (Video, "vc1"),
        0x03 | 0x04 => (Audio, "mp2"),
        0x0F => (Audio, "aac"),
        0x11 => (Audio, "aac_latm"),
        // Blu-ray (HDMV) values: the same numbers mean something else elsewhere, such as
        // 0x86 for the SCTE-35 cues of cable recordings, so they count only on a Blu-ray.
        0x80 if bluray => (Audio, "pcm_bluray"),
        0x82 | 0x85 | 0x86 | 0xA2 if bluray => (Audio, "dts"),
        0x83 if bluray => (Audio, "truehd"),
        0x84 | 0xA1 if bluray => (Audio, "eac3"),
        0x90 if bluray => (Subtitle, "pgs"),
        0x92 if bluray => (Subtitle, "hdmv_text_subtitle"),
        // ATSC values, also read by FFmpeg without a Blu-ray registration.
        0x81 => (Audio, "ac3"),
        0x87 => (Audio, "eac3"),
        0x8A => (Audio, "dts"),
        0x06 => {
            if has_descriptor(raw, 0x6A) {
                (Audio, "ac3")
            } else if has_descriptor(raw, 0x7A) {
                (Audio, "eac3")
            } else if has_descriptor(raw, 0x7B) {
                (Audio, "dts")
            } else if has_descriptor(raw, 0x59) {
                (Subtitle, "dvb_subtitle")
            } else if has_descriptor(raw, 0x56) {
                (Subtitle, "dvb_teletext")
            } else if registration(raw).is_none() {
                // Nothing says what it is: FFmpeg writes MP2 like this. The first bytes tell.
                (Audio, SNIFF)
            } else {
                match &registration(raw)? {
                    b"AC-3" => (Audio, "ac3"),
                    b"EAC3" => (Audio, "eac3"),
                    b"DTS1" | b"DTS2" | b"DTS3" => (Audio, "dts"),
                    b"HEVC" => (Video, "hevc"),
                    _ => return None,
                }
            }
        }
        _ => return None,
    })
}

/// Codec name of a private stream whose descriptors say nothing: read from its first bytes.
const SNIFF: &str = "";

/// The audio codec a payload starts with, for [`SNIFF`] streams.
fn sniff_audio(data: &[u8]) -> Option<&'static str> {
    match data {
        [0x0B, 0x77, ..] => es::ac3_channels(data).map(|(_, e)| if e { "eac3" } else { "ac3" }),
        [0x7F, 0xFE, 0x80, 0x01, ..] => Some("dts"),
        [0xFF, b, ..] if b & 0xF6 == 0xF0 => Some("aac"),
        [0xFF, b, ..] if b & 0xE0 == 0xE0 => es::mpeg_audio(data).map(|_| "mp2"),
        _ => None,
    }
}

/// One subtitle a DVB subtitle or teletext stream holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SubtitleEntry {
    code: [u8; 3],
    pages: SubtitlePages,
    hearing_impaired: bool,
}

impl SubtitleEntry {
    fn title(&self) -> Option<String> {
        self.hearing_impaired.then(|| "SDH".to_owned())
    }
}

/// The subtitles the descriptors of a stream name, each page once: a channel may put several
/// languages in one stream. Teletext pages of type 2 (subtitles) come before those of type 5
/// (for the hard of hearing); the other types are not subtitles.
fn subtitle_entries(raw: &[u8]) -> Vec<SubtitleEntry> {
    let mut entries: Vec<SubtitleEntry> = if has_descriptor(raw, 0x59) {
        descriptors(raw)
            .filter(|(tag, _)| *tag == 0x59)
            .flat_map(|(_, content)| content.as_chunks::<8>().0)
            .map(|&[a, b, c, kind, p0, p1, p2, p3]| SubtitleEntry {
                code: [a, b, c],
                pages: SubtitlePages::Dvb {
                    composition: u16::from_be_bytes([p0, p1]),
                    ancillary: u16::from_be_bytes([p2, p3]),
                },
                hearing_impaired: matches!(kind, 0x20..=0x25),
            })
            .collect()
    } else {
        descriptors(raw)
            .filter(|(tag, _)| *tag == 0x56)
            .flat_map(|(_, content)| content.as_chunks::<5>().0)
            .filter(|entry| matches!(entry[3] >> 3, 2 | 5))
            .map(|&[a, b, c, kind, page]| SubtitleEntry {
                code: [a, b, c],
                pages: SubtitlePages::Teletext {
                    magazine: if kind & 7 == 0 { 8 } else { kind & 7 },
                    page,
                },
                hearing_impaired: kind >> 3 == 5,
            })
            .collect()
    };
    if entries
        .iter()
        .any(|e| matches!(e.pages, SubtitlePages::Teletext { .. }))
    {
        entries.sort_by_key(|e| e.hearing_impaired);
    }
    let mut seen = Vec::new();
    entries.retain(|e| {
        let new = !seen.contains(&e.pages);
        seen.push(e.pages);
        new
    });
    entries
}

fn language_code(code: &[u8]) -> Option<String> {
    normalize_language(std::str::from_utf8(code.get(..3)?).ok()?)
}

/// Language of a stream: that of its first subtitle, else the first usable one of its ISO 639
/// descriptor; `entries` are its [`subtitle_entries`].
fn language_of(raw: &[u8], entries: &[SubtitleEntry]) -> Option<String> {
    let first = entries.first().and_then(|e| language_code(&e.code));
    first.or_else(|| {
        descriptors(raw)
            // Once a subtitle is chosen, the language of another one would be wrong.
            .filter(|(tag, _)| *tag == 0x0A || matches!(tag, 0x59 | 0x56) && entries.is_empty())
            .find_map(|(_, content)| language_code(content))
    })
}

/// Fills `buf` as far as the reader goes: a reader may return fewer bytes than asked.
pub fn read_full<R: Read>(reader: &mut R, buf: &mut [u8]) -> CaramelResult<usize> {
    let mut filled = 0;
    while filled < buf.len() {
        let n = reader.read(&mut buf[filled..])?;
        if n == 0 {
            break;
        }
        filled += n;
    }
    Ok(filled)
}

/// Reads packets from `start` until `limit` bytes are read, the end of the file, or `stop`.
fn read_packets<R: Read + Seek>(
    reader: &mut R,
    layout: Layout,
    start: u64,
    limit: u64,
    mut on_packet: impl FnMut(&[u8]) -> bool,
) -> CaramelResult<()> {
    reader.seek(SeekFrom::Start(start))?;
    let mut read = 0_u64;
    let mut chunk = vec![0_u8; layout.stride * CHUNK_PACKETS];
    while read < limit {
        // Never past `limit`: the last chunk is cut to the packets that still fit.
        let room = usize::try_from(limit - read).unwrap_or(usize::MAX);
        let want = chunk.len().min(room / layout.stride * layout.stride);
        if want == 0 {
            break;
        }
        let mut filled = 0;
        while filled < want {
            let n = reader.read(&mut chunk[filled..want])?;
            if n == 0 {
                break;
            }
            filled += n;
        }
        if filled < layout.stride {
            break;
        }
        read += filled as u64;
        for packet in chunk[..filled].chunks_exact(layout.stride) {
            if !on_packet(&packet[layout.prefix..]) {
                return Ok(());
            }
        }
        if filled < want {
            break;
        }
    }
    Ok(())
}

/// First packet boundary at or after `start`: the packets of the end of the file may not
/// line up with the first ones (a cut recording, a lost byte), so look for three sync bytes
/// in a row again.
pub fn resync<R: Read + Seek>(reader: &mut R, layout: Layout, start: u64) -> CaramelResult<u64> {
    reader.seek(SeekFrom::Start(start))?;
    let mut buf = vec![0_u8; 4 * layout.stride];
    let filled = read_full(reader, &mut buf)?;
    let buf = &buf[..filled];
    let shift = (0..layout.stride)
        .find(|&at| (0..3).all(|i| buf.get(at + layout.prefix + i * layout.stride) == Some(&0x47)))
        .unwrap_or(0);
    Ok(start + u64::try_from(shift).unwrap_or(0))
}

/// `stream_index` of the first of the subtitles that share a stream with another one (its other
/// languages). They have no number of their own in the file, so they come after every stream:
/// the numbers of the others stay those an app reads in the file itself.
pub const MORE_SUBTITLES_STREAM_INDEX: i32 = 5_000;
/// Most of them kept in one file.
const MAX_MORE_SUBTITLES: usize = 64;

/// One track of a [`Program`].
#[derive(Debug, Clone)]
pub struct ProgramTrack {
    /// The track as the probe reports it (its `stream_index` is the scanner's).
    pub track: ProbedTrack,
    pub pid: u16,
    /// The first bytes of its elementary stream (up to a few MB for video, 64 KiB for audio):
    /// the sequence headers and the first audio frame headers are in them.
    pub head: Vec<u8>,
    /// Which pages of a DVB subtitle or teletext stream hold the subtitles.
    pub pages: Option<SubtitlePages>,
}

/// The pages a DVB descriptor names for one subtitle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubtitlePages {
    /// Page numbers of a DVB subtitle stream (ETSI EN 300 468 § 6.2.41).
    Dvb { composition: u16, ancillary: u16 },
    /// A teletext subtitle page (EN 300 468 § 6.2.43): magazine 1 to 8, then the page's two
    /// digits as two nibbles.
    Teletext { magazine: u8, page: u8 },
}

/// What the start and the end of a transport stream say: packet layout, tracks and times.
#[derive(Debug, Clone)]
pub struct Program {
    pub layout: Layout,
    /// The earliest first PTS of the tracks (90 kHz): time 0 of the file.
    pub start_pts: Option<u64>,
    pub duration_seconds: Option<f64>,
    pub tracks: Vec<ProgramTrack>,
}

/// Probes a `.ts` / `.m2ts` file.
pub(crate) fn parse_ts<R: Read + Seek>(
    reader: &mut R,
    size_bytes: u64,
) -> CaramelResult<ProbeResult> {
    let program = read_program(reader, size_bytes)?;
    Ok(result_of(program, size_bytes))
}

/// The probe result of a program read by [`read_program`].
pub(crate) fn result_of(program: Program, size_bytes: u64) -> ProbeResult {
    let duration_seconds = program.duration_seconds;
    ProbeResult {
        container: program.layout.container().to_owned(),
        size_bytes,
        duration_seconds,
        bitrate_bps: compute_bitrate_bps(size_bytes, duration_seconds),
        tracks: program.tracks.into_iter().map(|t| t.track).collect(),
        cues: Vec::new(),
        chapters: Vec::new(),
    }
}

/// Reads the tables and the stream headers at the start of a `.ts` / `.m2ts` file and the
/// timestamps at its end: at most a few tens of MB, whatever the file size.
pub fn read_program<R: Read + Seek>(reader: &mut R, size_bytes: u64) -> CaramelResult<Program> {
    let mut head = [0_u8; 3 * 192 + 4];
    reader.seek(SeekFrom::Start(0))?;
    let got = read_full(reader, &mut head)?;
    let layout = layout_of(&head[..got])
        .ok_or_else(|| CaramelError::Validation("not an MPEG transport stream".into()))?;

    let mut walk = Walk {
        bluray: layout.stride == 192,
        ..Walk::default()
    };
    read_packets(reader, layout, 0, HEAD_LIMIT, |packet| {
        walk.packet(packet);
        !walk.has_enough()
    })?;
    if !walk.pmt_done {
        return Err(CaramelError::Validation(
            "transport stream without a program map table".into(),
        ));
    }

    // Last timestamps, from the packets of the end of the file.
    let stride = layout.stride as u64;
    let tail_start = resync(
        reader,
        layout,
        size_bytes.saturating_sub(TAIL_BYTES) / stride * stride,
    )?;
    let tail_len = size_bytes.saturating_sub(tail_start);
    read_packets(reader, layout, tail_start, tail_len, |packet| {
        if let Some((true, pid, payload)) = payload_of(packet)
            && let Some(&index) = walk.by_pid.get(&pid)
            && let Some((Some(pts), _)) = pes_header(payload)
        {
            let stream = &mut walk.streams[index];
            // Reordered video sends a later picture before an earlier one: keep the latest.
            let later = match (stream.first_pts, stream.last_pts) {
                (Some(first), Some(last)) => {
                    pts.wrapping_sub(first) & PTS_MASK > last.wrapping_sub(first) & PTS_MASK
                }
                _ => true,
            };
            if later {
                stream.last_pts = Some(pts);
            }
        }
        true
    })?;

    let start_pts = start_of(&walk.streams);
    let duration_seconds = match duration_of(&walk.streams) {
        Some(seconds) => Some(seconds),
        None => long_duration(reader, layout, size_bytes, &walk)?,
    };
    let bluray = walk.bluray;
    let mut tracks = Vec::new();
    let mut more_subtitles = Vec::new();
    let (mut first_video, mut first_audio) = (true, true);
    for (stream, pid) in walk.streams.iter().zip(&walk.pids) {
        let Some((kind, mut codec)) = codec_of(stream.stream_type, &stream.descriptors, bluray)
        else {
            continue;
        };
        if codec == SNIFF {
            let Some(found) = sniff_audio(&stream.data) else {
                continue;
            };
            codec = found;
        }
        let entries = if kind == TrackKind::Subtitle {
            subtitle_entries(&stream.descriptors)
        } else {
            Vec::new()
        };
        let mut track = ProbedTrack {
            stream_index: i32::try_from(tracks.len()).unwrap_or(i32::MAX),
            kind,
            codec: codec.to_owned(),
            language: language_of(&stream.descriptors, &entries),
            title: entries.first().and_then(SubtitleEntry::title),
            is_default: false,
            is_forced: false,
            width: None,
            height: None,
            hdr_format: None,
            dv_profile: None,
            channels: None,
            bitrate_bps: None,
            atmos: false,
        };
        match kind {
            TrackKind::Video => {
                track.is_default = std::mem::take(&mut first_video);
                fill_video(&mut track, stream);
            }
            TrackKind::Audio => {
                track.is_default = std::mem::take(&mut first_audio);
                fill_audio(&mut track, stream);
            }
            TrackKind::Subtitle => {}
        }
        for entry in entries.iter().skip(1) {
            more_subtitles.push(ProgramTrack {
                track: ProbedTrack {
                    language: language_code(&entry.code),
                    title: entry.title(),
                    ..track.clone()
                },
                pid: *pid,
                head: Vec::new(),
                pages: Some(entry.pages),
            });
        }
        tracks.push(ProgramTrack {
            track,
            pid: *pid,
            head: stream.data.clone(),
            pages: entries.first().map(|e| e.pages),
        });
    }
    more_subtitles.truncate(MAX_MORE_SUBTITLES);
    for (item, index) in more_subtitles.iter_mut().zip(MORE_SUBTITLES_STREAM_INDEX..) {
        item.track.stream_index = index;
    }
    tracks.extend(more_subtitles);

    Ok(Program {
        layout,
        start_pts,
        duration_seconds,
        tracks,
    })
}

/// The earliest first timestamp of the streams: the one every other start follows. On a
/// clock that wrapped past 2^33 between two tracks, the smallest number is not the earliest.
fn start_of(streams: &[Stream]) -> Option<u64> {
    let firsts: Vec<u64> = streams.iter().filter_map(|s| s.first_pts).collect();
    firsts.iter().copied().find(|&candidate| {
        firsts
            .iter()
            .all(|&other| other.wrapping_sub(candidate) & PTS_MASK < 1 << 32)
    })
}

/// From the earliest first timestamp to the latest last one, over all streams.
fn duration_of(streams: &[Stream]) -> Option<f64> {
    let span = span_of(streams, start_of(streams)?, 1 << 32)?;
    (span > 0).then_some(span as f64 / PTS_CLOCK)
}

/// The longest time from `start` to a stream's last timestamp. `limit` and more is a "last"
/// timestamp before the start (B-frames, a stream that ended early).
fn span_of(streams: &[Stream], start: u64, limit: u64) -> Option<u64> {
    streams
        .iter()
        .filter_map(|s| s.last_pts)
        .map(|last| last.wrapping_sub(start) & PTS_MASK)
        .filter(|span| *span < limit)
        .max()
}

/// Longest recording whose length is read: the clock comes back to 0 after 26.5 hours, and
/// what is less than an hour from that is taken for a time before the start.
const MAX_SPAN: u64 = (1 << 33) - 3600 * 90_000;
/// Most bytes read at each place [`long_duration`] looks at.
const LONG_CHECK_BYTES: u64 = 1024 * 1024;

/// [`duration_of`] for a span of 13 to 25 hours. The end of a recording whose clock went back
/// looks the same, so the times at a quarter, half and three quarters of the file must move
/// on without a jump.
fn long_duration<R: Read + Seek>(
    reader: &mut R,
    layout: Layout,
    size_bytes: u64,
    walk: &Walk,
) -> CaramelResult<Option<f64>> {
    let Some(start) = start_of(&walk.streams) else {
        return Ok(None);
    };
    let Some(span) = span_of(&walk.streams, start, MAX_SPAN) else {
        return Ok(None);
    };
    let since_start = |pts: u64| pts.wrapping_sub(start) & PTS_MASK;
    let mut before = 0;
    for quarter in 1..=3 {
        let from = resync(reader, layout, size_bytes / 4 * quarter)?;
        let mut found = None;
        read_packets(reader, layout, from, LONG_CHECK_BYTES, |packet| {
            if let Some((true, pid, payload)) = payload_of(packet)
                && walk.by_pid.contains_key(&pid)
            {
                found = pes_header(payload).and_then(|(pts, _)| pts);
            }
            found.is_none()
        })?;
        match found.map(since_start) {
            Some(at) if at >= before && at - before < span / 2 => before = at,
            _ => return Ok(None),
        }
    }
    Ok((before <= span && span - before < span / 2).then_some(span as f64 / PTS_CLOCK))
}

fn fill_video(track: &mut ProbedTrack, stream: &Stream) {
    let params = match track.codec.as_str() {
        "h264" => es::h264_params(&stream.data),
        "hevc" => es::hevc_params(&stream.data),
        "mpeg2video" => es::mpeg2_params(&stream.data),
        "vc1" => es::vc1_params(&stream.data),
        _ => None,
    };
    let dv_profile = descriptors(&stream.descriptors)
        .find(|(tag, _)| *tag == 0xB0)
        .and_then(|(_, c)| crate::parse_dv_profile(c));
    if let Some(p) = params {
        track.width = i32::try_from(p.width).ok();
        track.height = i32::try_from(p.height).ok();
    }
    track.dv_profile = dv_profile;
    track.hdr_format = Some(classify_hdr(
        dv_profile,
        params.and_then(|p| p.transfer).map(u64::from),
        None,
    ));
}

fn fill_audio(track: &mut ProbedTrack, stream: &Stream) {
    let data = &stream.data;
    let channels = match track.codec.as_str() {
        "aac" => es::adts_channels(data),
        "aac_latm" => latm::first_mux(data).map(|mux| u32::from(mux.channels)),
        "ac3" | "eac3" => es::ac3_channels(data).map(|(n, _)| n),
        "mp2" => es::mpeg_audio(data).map(|(layer, n)| {
            match layer {
                1 => track.codec = "mp1".into(),
                3 => track.codec = "mp3".into(),
                _ => {}
            }
            n
        }),
        "dts" => es::dts_channels(data),
        "truehd" => es::truehd_channels(data),
        "pcm_bluray" => es::bluray_lpcm_channels(data),
        _ => None,
    };
    track.channels = channels.and_then(|n| i32::try_from(n).ok());
    track.atmos = match track.codec.as_str() {
        "eac3" => data
            .windows(2)
            .position(|w| w == [0x0B, 0x77])
            .and_then(|at| crate::bitstream::eac3_extension(&data[at..]))
            .is_some_and(|ext| ext.atmos),
        "truehd" => data
            .windows(4)
            .position(|w| w == [0xF8, 0x72, 0x6F, 0xBA])
            .and_then(|at| at.checked_sub(4))
            .and_then(|at| crate::bitstream::truehd_atmos(&data[at..]))
            .unwrap_or(false),
        _ => false,
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_by_packet_size() {
        let mut ts = vec![0_u8; 600];
        for i in 0..3 {
            ts[i * 188] = 0x47;
        }
        assert_eq!(detect(&ts), Some("ts"));
        let mut m2ts = vec![0_u8; 600];
        for i in 0..3 {
            m2ts[4 + i * 192] = 0x47;
        }
        assert_eq!(detect(&m2ts), Some("m2ts"));
        assert_eq!(detect(&[0x47; 10]), None);
        assert_eq!(detect(&[0_u8; 600]), None);
    }

    #[test]
    fn pes_timestamps() {
        // PTS 900000 (10 s): '0010' + bits, marker bits set.
        let pts: u64 = 900_000;
        let p = [
            0x21 | ((pts >> 29) as u8 & 0x0E),
            (pts >> 22) as u8,
            ((pts >> 14) as u8 & 0xFE) | 1,
            (pts >> 7) as u8,
            ((pts << 1) as u8 & 0xFE) | 1,
        ];
        let mut pes = vec![0, 0, 1, 0xE0, 0, 0, 0x80, 0x80, 5];
        pes.extend_from_slice(&p);
        pes.push(0xAA);
        assert_eq!(pes_header(&pes), Some((Some(pts), 14)));
        assert_eq!(pes_header(&[0, 0, 2, 0xE0]), None);
    }

    #[test]
    fn timestamps_are_read_only_inside_the_header_length() {
        // Flags say PTS and DTS, but the header holds 5 bytes: the next 5 are payload.
        let stamp = [0x31, 0, 1, 0, 1];
        let mut short = vec![0, 0, 1, 0xE0, 0, 0, 0x80, 0xC0, 5];
        short.extend_from_slice(&stamp);
        short.extend_from_slice(&[0x11, 0, 1, 0, 1]);
        let header = pes(&short).unwrap();
        assert_eq!(header.pts, Some(0));
        assert_eq!(header.dts, None);
        assert_eq!(header.payload_start, 14);
        // A PTS flag over an empty header is no PTS.
        let empty = [0, 0, 1, 0xE0, 0, 0, 0x80, 0x80, 0, 0x31, 0, 1, 0, 1];
        assert_eq!(pes(&empty).unwrap().pts, None);
        // A DTS flag without the PTS flag is not a valid pair.
        let mut lone = vec![0, 0, 1, 0xE0, 0, 0, 0x80, 0x40, 10];
        lone.extend_from_slice(&stamp);
        lone.extend_from_slice(&stamp);
        assert_eq!(pes(&lone).unwrap().dts, None);
    }

    /// A 188-byte packet of `pid` that holds exactly this payload, after stuffing.
    fn packet_of(pid: u16, unit_start: bool, payload: &[u8]) -> Vec<u8> {
        let [hi, lo] = pid.to_be_bytes();
        let stuffing = PACKET - 4 - payload.len();
        let mut out = vec![0x47, hi | u8::from(unit_start) << 6, lo, 0x30];
        out.push(u8::try_from(stuffing - 1).unwrap());
        if stuffing > 1 {
            out.push(0);
            out.resize(4 + stuffing, 0xFF);
        }
        out.extend_from_slice(payload);
        assert_eq!(out.len(), PACKET);
        out
    }

    /// A walk that has read a program map with one H.264 stream, on PID 256.
    fn walk_h264() -> Walk {
        let mut walk = Walk::default();
        let mut section = vec![2, 0xB0, 18, 0, 1, 0xC1, 0, 0, 0xE1, 0, 0xF0, 0];
        section.extend([0x1B, 0xE1, 0, 0xF0, 0, 0, 0, 0, 0]);
        walk.read_pmt(&section);
        assert_eq!(walk.pids, [256]);
        walk
    }

    /// The sequence header of a 1280x720 picture.
    const SPS: [u8; 26] = [
        0x67, 0x64, 0x00, 0x1F, 0xAC, 0xD9, 0x40, 0x50, 0x05, 0xBB, 0x01, 0x10, 0x00, 0x00, 0x03,
        0x00, 0x10, 0x00, 0x00, 0x03, 0x03, 0xC0, 0xF1, 0x83, 0x19, 0x60,
    ];

    #[test]
    fn a_pes_header_split_over_packets_is_read() {
        let mut pes = vec![0, 0, 1, 0xE0, 0, 0, 0x80, 0x80, 8];
        pes.extend([0x21, 0, 5, 0xBF, 0x21, 0xFF, 0xFF, 0xFF]); // PTS 90000, then stuffing.
        pes.extend(*b"PICTURE");
        for cut in 1..pes.len() {
            let mut walk = walk_h264();
            walk.packet(&packet_of(256, true, &pes[..cut]));
            walk.packet(&packet_of(256, false, &pes[cut..]));
            assert_eq!(walk.streams[0].first_pts, Some(90_000), "cut at {cut}");
            assert_eq!(walk.streams[0].data, b"PICTURE", "cut at {cut}");
        }
    }

    #[test]
    fn a_sequence_header_is_ready_once_it_is_whole() {
        let mut walk = walk_h264();
        let stream = &mut walk.streams[0];
        // Filler data, then the sequence header without its end.
        stream.data = [
            &[0, 0, 1, 0x0C][..],
            &[0xFF; FIRST_CHECK],
            &[0, 0, 1],
            &SPS[..20],
        ]
        .concat();
        assert!(es::h264_params(&stream.data).is_some(), "the size is there");
        stream.check();
        assert!(!stream.ready);
        stream.data.extend_from_slice(&SPS[20..]);
        stream.data.extend_from_slice(&[0, 0, 1, 0x68]);
        stream.next_check = 0;
        stream.check();
        assert!(stream.ready);
    }

    #[test]
    fn every_language_of_a_subtitle_stream_is_an_entry() {
        let list = |raw: &[u8]| -> Vec<_> {
            subtitle_entries(raw)
                .into_iter()
                .map(|e| {
                    (
                        language_code(&e.code).unwrap_or_default(),
                        e.pages,
                        e.title(),
                    )
                })
                .collect()
        };
        let dvb = |composition| SubtitlePages::Dvb {
            composition,
            ancillary: 9,
        };
        let sdh = Some("SDH".to_owned());
        let raw = [
            &[0x59, 32][..],
            b"fra\x10\0\x01\0\x09fra\x20\0\x02\0\x09",
            b"deu\x10\0\x03\0\x09deu\x10\0\x03\0\x09",
        ]
        .concat();
        assert_eq!(
            list(&raw),
            [
                ("fra".into(), dvb(1), None),
                ("fra".into(), dvb(2), sdh.clone()),
                ("deu".into(), dvb(3), None)
            ]
        );
        let page = |magazine, page| SubtitlePages::Teletext { magazine, page };
        // Page 100 (type 1) is not a subtitle; those for the hard of hearing come last.
        let raw = [
            &[0x56, 20][..],
            b"fra\x09\0fra\x28\x89nld\x10\x88",
            b"eng\x11\x50",
        ]
        .concat();
        assert_eq!(
            list(&raw),
            [
                ("nld".into(), page(8, 0x88), None),
                ("eng".into(), page(1, 0x50), None),
                ("fra".into(), page(8, 0x89), sdh)
            ]
        );
    }

    #[test]
    fn stream_types_and_descriptors() {
        assert_eq!(codec_of(0x1B, &[], false), Some((TrackKind::Video, "h264")));
        assert_eq!(codec_of(0x80, &[], false), None);
        assert_eq!(
            codec_of(0x80, &[], true),
            Some((TrackKind::Audio, "pcm_bluray"))
        );
        let ac3 = [0x6A, 1, 0];
        assert_eq!(codec_of(0x06, &ac3, false), Some((TrackKind::Audio, "ac3")));
        let dvb_sub = [0x59, 8, b'f', b'r', b'a', 0x10, 0, 1, 0, 1];
        assert_eq!(
            codec_of(0x06, &dvb_sub, false),
            Some((TrackKind::Subtitle, "dvb_subtitle"))
        );
        let language_of = |raw: &[u8]| super::language_of(raw, &subtitle_entries(raw));
        let page_of = |raw: &[u8]| subtitle_entries(raw).first().map(|e| e.pages);
        assert_eq!(language_of(&dvb_sub).as_deref(), Some("fra"));
        assert_eq!(
            page_of(&dvb_sub),
            Some(SubtitlePages::Dvb {
                composition: 1,
                ancillary: 1
            })
        );
        // The first page (100, type 1) is the start of the teletext; subtitles are on 888.
        let teletext = [
            0x56,
            10,
            b'f',
            b'r',
            b'a',
            1 << 3 | 1,
            0x00,
            b'f',
            b'r',
            b'a',
            2 << 3,
            0x88,
        ];
        assert_eq!(
            page_of(&teletext),
            Some(SubtitlePages::Teletext {
                magazine: 8,
                page: 0x88
            })
        );
        assert_eq!(page_of(&teletext[..7]), None, "cut short");
        // Another language on the page that is read: the track has that one, whatever the
        // type of the first page and with an ISO 639 descriptor too.
        for first in [1 << 3 | 1, 5 << 3] {
            let mut two = teletext;
            two[5] = first;
            two[7..10].copy_from_slice(b"eng");
            assert_eq!(language_of(&two).as_deref(), Some("eng"));
            let iso = [&[0x0A, 4, b'f', b'r', b'a', 0][..], &two].concat();
            assert_eq!(language_of(&iso).as_deref(), Some("eng"));
        }
        // No usable code on the page that is read: the ISO 639 descriptor says the language,
        // and never the code of another page.
        for code in [b"und", b"\0\0\0", b"\xFF\xFF\xFF"] {
            let mut unnamed = teletext;
            unnamed[7..10].copy_from_slice(code);
            assert_eq!(language_of(&unnamed), None);
            let iso = [&unnamed[..], &[0x0A, 4, b'e', b'n', b'g', 0]].concat();
            assert_eq!(language_of(&iso).as_deref(), Some("eng"));
        }
        let lang = [0x0A, 4, b'e', b'n', b'g', 0];
        assert_eq!(language_of(&lang).as_deref(), Some("eng"));
        // A descriptor cut short ends the loop instead of reading past it.
        assert_eq!(language_of(&[0x0A, 9, b'e']), None);
        assert_eq!(
            codec_of(0x06, &[0x05, 4, b'X', b'Y', b'Z', b'W'], false),
            None
        );
        assert_eq!(codec_of(0x06, &[], false), Some((TrackKind::Audio, SNIFF)));
        assert_eq!(sniff_audio(&[0xFF, 0xFD, 0x90, 0x40]), Some("mp2"));
        assert_eq!(sniff_audio(&[0xFF, 0xF1, 0x51, 0x80]), Some("aac"));
        assert_eq!(sniff_audio(b"text"), None);
    }

    #[test]
    fn sections_across_packets() {
        let mut section = Section::default();
        // pointer 0, table 2, length 20 (23 bytes in all), split in two payloads.
        let mut first = vec![0, 0x02, 0xB0, 20];
        first.extend_from_slice(&[0xAB; 10]);
        assert_eq!(section.push(&first, true), None);
        let whole = section.push(&[0xCD; 30], false).unwrap();
        assert_eq!(whole.len(), 23);
        // A continuation without a start is ignored.
        assert_eq!(Section::default().push(&[1, 2, 3], false), None);
    }

    /// One 188-byte packet carrying `payload` on `pid`, padded with 0xFF.
    fn packet(pid: u16, unit_start: bool, payload: &[u8]) -> Vec<u8> {
        let [high, low] = pid.to_be_bytes();
        let mut p = vec![
            0x47,
            (if unit_start { 0x40 } else { 0 }) | (high & 0x1F),
            low,
            0x10,
        ];
        p.extend_from_slice(payload);
        p.resize(PACKET, 0xFF);
        p
    }

    /// An audio PES with a PTS and one stereo AAC (ADTS) frame header.
    fn aac_pes(pts: u64) -> Vec<u8> {
        let mut pes = vec![0, 0, 1, 0xC0, 0, 0, 0x80, 0x80, 5];
        pes.extend_from_slice(&[
            0x21 | ((pts >> 29) as u8 & 0x0E),
            (pts >> 22) as u8,
            ((pts >> 14) as u8 & 0xFE) | 1,
            (pts >> 7) as u8,
            ((pts << 1) as u8 & 0xFE) | 1,
        ]);
        pes.extend_from_slice(&[0xFF, 0xF1, 0x4C, 0x80, 0x20, 0x1F, 0xFC]);
        pes
    }

    /// A cable recording: AAC on PID 0x101 and SCTE-35 cues (type 0x86) on PID 0x102, no
    /// Blu-ray registration, `filler` null packets between the first seconds and the last one.
    fn cable_recording(filler: usize) -> Vec<u8> {
        let pat = [
            0, 0x00, 0xB0, 13, 0, 1, 0xC1, 0, 0, 0, 1, 0xE1, 0x00, 0, 0, 0, 0,
        ];
        let pmt = [
            0, 0x02, 0xB0, 23, 0, 1, 0xC1, 0, 0, 0xE1, 0x01, 0xF0, 0, // header, no descriptor
            0x0F, 0xE1, 0x01, 0xF0, 0, // AAC
            0x86, 0xE1, 0x02, 0xF0, 0, // SCTE-35
            0, 0, 0, 0, // CRC
        ];
        let mut ts = Vec::new();
        ts.extend(packet(0, true, &pat));
        ts.extend(packet(0x100, true, &pmt));
        // A few seconds of sound, enough for the probe to stop reading the head.
        for frame in 0..256 {
            ts.extend(packet(0x101, true, &aac_pes(frame * 1920)));
        }
        for _ in 0..filler {
            ts.extend(packet(0x1FFF, false, &[]));
        }
        ts.extend(packet(0x101, true, &aac_pes(60 * 90_000)));
        ts
    }

    struct Counting<R> {
        inner: R,
        read: u64,
    }

    impl<R: Read> Read for Counting<R> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = self.inner.read(buf)?;
            self.read += n as u64;
            Ok(n)
        }
    }

    impl<R: Seek> Seek for Counting<R> {
        fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
            self.inner.seek(pos)
        }
    }

    fn probe_counting(ts: Vec<u8>) -> (ProbeResult, u64) {
        let size = ts.len() as u64;
        let mut reader = Counting {
            inner: std::io::Cursor::new(ts),
            read: 0,
        };
        let probe = parse_ts(&mut reader, size).unwrap();
        (probe, reader.read)
    }

    #[test]
    fn scte_35_cues_of_a_cable_recording_are_not_dts_audio() {
        assert_eq!(codec_of(0x86, &[], false), None);
        assert_eq!(codec_of(0x86, &[], true), Some((TrackKind::Audio, "dts")));
        assert_eq!(codec_of(0x87, &[], false), Some((TrackKind::Audio, "eac3")));
        assert_eq!(codec_of(0x90, &[], false), None);

        // 12 MiB: the head stops at the first AAC frame, then only the 4 MiB tail is read.
        let (probe, read) = probe_counting(cable_recording(12 * 1024 * 1024 / PACKET));
        assert_eq!(probe.tracks.len(), 1);
        assert_eq!(probe.tracks[0].codec, "aac");
        assert_eq!(probe.duration_seconds, Some(60.0));
        assert!(read < 5 << 20, "read {read} bytes");
    }

    #[test]
    fn the_head_never_reads_past_its_limit() {
        let ts = vec![0_u8; 3 * PACKET * CHUNK_PACKETS];
        let mut reader = Counting {
            inner: std::io::Cursor::new(ts),
            read: 0,
        };
        let layout = Layout {
            stride: PACKET,
            prefix: 0,
        };
        let limit = (PACKET * CHUNK_PACKETS + 10 * PACKET + 7) as u64;
        read_packets(&mut reader, layout, 0, limit, |_| true).unwrap();
        assert_eq!(reader.read, (PACKET * CHUNK_PACKETS + 10 * PACKET) as u64);
    }

    #[test]
    fn the_tail_finds_packets_again_after_a_lost_byte() {
        // A byte lost in the middle: every later packet is one byte off the 188 grid.
        let mut ts = cable_recording(8 * 1024 * 1024 / PACKET);
        ts.remove(2 * 1024 * 1024);
        let (probe, _) = probe_counting(ts);
        assert_eq!(probe.duration_seconds, Some(60.0));
    }

    fn stream_with(first: Option<u64>, last: Option<u64>) -> Stream {
        Stream {
            stream_type: 0x0F,
            descriptors: Vec::new(),
            first_pts: first,
            last_pts: last,
            data: Vec::new(),
            collecting: false,
            keep: 0,
            next_check: FIRST_CHECK,
            ready: false,
            cut_header: Vec::new(),
            header_left: 0,
        }
    }

    #[test]
    fn mpeg_audio_is_named_after_its_layer() {
        // Stereo frames of Layers I, II and III, all under the same stream type.
        for (header, codec) in [(0xFF, "mp1"), (0xFD, "mp2"), (0xFB, "mp3")] {
            let mut stream = stream_with(None, None);
            stream.data = vec![0xFF, header, 0xC4, 0x00];
            let mut track = probed_track("mp2");
            fill_audio(&mut track, &stream);
            assert_eq!((track.codec.as_str(), track.channels), (codec, Some(2)));
        }
    }

    fn probed_track(codec: &str) -> ProbedTrack {
        ProbedTrack {
            stream_index: 0,
            kind: TrackKind::Audio,
            codec: codec.to_owned(),
            language: None,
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
        }
    }

    #[test]
    fn duration_across_a_clock_wrap_between_tracks() {
        // Video starts one second before the 33-bit wrap, audio right after it; the last
        // timestamp is one second after the wrap: two seconds in all.
        let streams = [
            stream_with(Some(PTS_MASK + 1 - 90_000), None),
            stream_with(Some(0), Some(90_000)),
        ];
        assert_eq!(duration_of(&streams), Some(2.0));
    }

    #[test]
    fn a_damaged_program_map_waits_for_the_next_copy() {
        let mut walk = Walk::default();
        // Program info length 0x0FF runs past the section.
        let bad = [
            0x02, 0xB0, 18, 0, 1, 0xC1, 0, 0, 0xE1, 0x01, 0xF0, 0xFF, 0x0F, 0xE1, 0x01, 0xF0, 0, 0,
            0, 0, 0,
        ];
        walk.read_pmt(&bad);
        assert!(!walk.pmt_done);
        let good = [
            0x02, 0xB0, 18, 0, 1, 0xC1, 0, 0, 0xE1, 0x01, 0xF0, 0, 0x0F, 0xE1, 0x01, 0xF0, 0, 0, 0,
            0, 0,
        ];
        walk.read_pmt(&good);
        assert!(walk.pmt_done);
        assert_eq!(walk.streams.len(), 1);
    }

    #[test]
    fn a_reader_that_returns_little_at_a_time_is_still_recognized() {
        struct Trickle(std::io::Cursor<Vec<u8>>);
        impl Read for Trickle {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                let n = buf.len().min(100);
                self.0.read(&mut buf[..n])
            }
        }
        impl Seek for Trickle {
            fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
                self.0.seek(pos)
            }
        }
        let mut reader = Trickle(std::io::Cursor::new(cable_recording(1000)));
        let probe = crate::probe_reader(&mut reader).unwrap();
        assert_eq!(probe.container, "ts");
        assert_eq!(probe.duration_seconds, Some(60.0));
    }
}
