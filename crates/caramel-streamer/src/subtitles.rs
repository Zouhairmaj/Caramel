//! Subtitles & embedded font extraction straight from the container, for the web player.
//!
//! - Text subtitles: MP4 `tx3g` (mov_text) and `wvtt`, and Matroska `S_TEXT/UTF8` (SRT),
//!   `S_TEXT/ASS`, `S_TEXT/SSA`, `S_TEXT/WEBVTT` and `S_TEXT/ASCII`.
//! - Raw ASS/SSA script extraction (`S_TEXT/ASS`, `S_TEXT/SSA`) for client-side `jassub`/`libass` Wasm.
//! - MKV embedded font extraction (`Attachments` -> `AttachedFile`) validated with `ttf-parser`.
//! - Blu-ray PGS (`S_HDMV/PGS`) raw `.sup` extraction and pure-Rust RGBA PNG cue decoding via `libpgs`.
//! - DVD VobSub (`S_VOBSUB`) RGBA PNG cue decoding ([`crate::vobsub`]).
//! - TV recordings (`.ts`, `.m2ts`): Blu-ray PGS, DVB bitmap subtitles (`crate::dvbsub`) and
//!   teletext subtitle pages (`crate::teletext`).
//! - Subtitle files stored next to the video (`.srt`, `.vtt`, `.ass`, `.ssa`) are read whole by
//!   [`read_external_subtitle_cues`] (text cues) and [`read_external_ass_script`] (styled).
//!
//! Text cue markup is reduced to WebVTT-safe `<i>`, `<b>` and `<u>`; anything else is escaped.

use std::collections::HashMap;
use std::fs::File;
use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use caramel_core::{CaramelResult, TrackKind, TrackedReader};
use caramel_probe::disc_film::MediaReader;
use caramel_probe::ts::SubtitlePages;
use image::codecs::png::PngEncoder;
use image::{ExtendedColorType, ImageEncoder};
use libpgs::pgs::{
    CompositionState, DisplaySet, DisplaySetAssembler, OdsData, PcsData, PdsData, PgsSegment,
    SegmentType, SequenceFlag, decode_rle,
};
use ttf_parser::{Face, name_id};

use crate::remux::mkv_reader::{
    MkvAttachment, MkvIndex, SparseBlock, parse_mkv_attachments, read_attachment_data,
};
use crate::remux::mp4_reader::{looks_like_mp4, read_subtitle_samples};
use crate::remux::ts_reader::{TsIndex, TsSubtitle, looks_like_ts};
use crate::{dvbsub, teletext, vobsub};

/// How long a cue stays up when the container gives no duration.
const DEFAULT_CUE_MS: u64 = 4_000;

/// Read buffer when a Matroska subtitle track is read by walking every block of the window
/// (256 KiB cuts HDD syscalls on 4K remuxes).
const MKV_SUBTITLE_READ_BUF_BYTES: usize = 256 * 1024;

/// Read buffer when the file's cue entries lead straight to each subtitle block: every block
/// is a jump elsewhere in the file, and a large buffer would read 256 KiB of film each time
/// for a line of text.
const MKV_SUBTITLE_JUMP_BUF_BYTES: usize = 8 * 1024;

/// Opens `path` to read the blocks of subtitle track `track_number` of `index`.
fn mkv_subtitle_reader(
    index: &MkvIndex,
    track_number: u64,
    path: &Path,
) -> CaramelResult<TrackedReader<File>> {
    let capacity = if index.jumps_to_subtitle_blocks(track_number) {
        MKV_SUBTITLE_JUMP_BUF_BYTES
    } else {
        MKV_SUBTITLE_READ_BUF_BYTES
    };
    Ok(TrackedReader::with_capacity(capacity, File::open(path)?))
}

/// One subtitle cue (times in milliseconds from the start of the film).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubtitleCue {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

/// Text formats this module can decode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TextFormat {
    Tx3g,
    Wvtt,
    Srt,
    Ass,
    WebVtt,
    /// WebVTT as older WebM files hold it (`D_WEBVTT/…`).
    WebmVtt,
}

/// Reads the cues of the `ordinal`-th subtitle track of `path` (counted in file order from
/// 0, like the scanner) that start in `[start_ms, end_ms)`.
///
/// Returns `Ok(None)` when the track does not exist or is not a text format.
pub fn read_text_subtitle_cues(
    path: &Path,
    ordinal: usize,
    start_ms: u64,
    end_ms: u64,
) -> CaramelResult<Option<Vec<SubtitleCue>>> {
    if looks_like_ts(path) {
        return read_teletext_cues(path, ordinal, start_ms, end_ms);
    }
    let (format, samples) = if looks_like_mp4(path) {
        let Some((fourcc, samples)) = read_subtitle_samples(path, ordinal, start_ms, end_ms)?
        else {
            return Ok(None);
        };
        let format = match &fourcc {
            b"tx3g" | b"text" => TextFormat::Tx3g,
            b"wvtt" => TextFormat::Wvtt,
            _ => return Ok(None),
        };
        (format, samples)
    } else {
        let index = MkvIndex::open_for_subtitle_track(path, ordinal)?;
        let Some(track) = index
            .tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Subtitle)
            .nth(ordinal)
        else {
            return Ok(None);
        };
        let format = match track.codec_id.trim_end_matches('\0') {
            "S_TEXT/UTF8" | "S_TEXT/ASCII" => TextFormat::Srt,
            "S_TEXT/ASS" | "S_TEXT/SSA" | "S_ASS" | "S_SSA" => TextFormat::Ass,
            "S_TEXT/WEBVTT" => TextFormat::WebVtt,
            id if id.starts_with("D_WEBVTT/") => TextFormat::WebmVtt,
            _ => return Ok(None),
        };
        let mut reader = mkv_subtitle_reader(&index, track.track_number, path)?;
        let samples =
            index.read_sparse_blocks(&mut reader, track.track_number, start_ms, end_ms)?;
        (format, samples)
    };

    let mut cues: Vec<SubtitleCue> = samples
        .into_iter()
        .filter_map(|(start_ns, duration_ns, data)| {
            let text = decode_text(format, &data)?;
            let start = start_ns / 1_000_000;
            let duration = duration_ns.map_or(DEFAULT_CUE_MS, |d| d / 1_000_000);
            Some(SubtitleCue {
                start_ms: start,
                end_ms: start + duration.clamp(1, 60_000),
                text,
            })
        })
        .collect();
    cues.sort_by_key(|c| c.start_ms);
    Ok(Some(cues))
}

/// A subtitle stream of a TV recording and its units, with their times in milliseconds.
type TsSubtitleUnits = (TsSubtitle, Vec<(u64, Vec<u8>)>);

/// The units of the `ordinal`-th subtitle stream of a TV recording around a window; `None`
/// when there is no such stream or it is of another format than `codecs`.
fn read_ts_subtitle(
    path: &Path,
    ordinal: usize,
    codecs: &[&str],
    start_ms: u64,
    end_ms: u64,
) -> CaramelResult<Option<TsSubtitleUnits>> {
    let index = TsIndex::open(path)?;
    let Some(subtitle) = index
        .subtitles
        .get(ordinal)
        .filter(|s| codecs.contains(&s.codec.as_str()))
    else {
        return Ok(None);
    };
    let mut file = MediaReader::open(path)?;
    let units = index.read_subtitle(&mut file, subtitle, start_ms, end_ms)?;
    Ok(Some((subtitle.clone(), units)))
}

/// The cues of a teletext subtitle page that start in `[start_ms, end_ms)`.
fn read_teletext_cues(
    path: &Path,
    ordinal: usize,
    start_ms: u64,
    end_ms: u64,
) -> CaramelResult<Option<Vec<SubtitleCue>>> {
    let Some((subtitle, units)) =
        read_ts_subtitle(path, ordinal, &["dvb_teletext"], start_ms, end_ms)?
    else {
        return Ok(None);
    };
    let page = match subtitle.pages {
        Some(SubtitlePages::Teletext { magazine, page }) => Some((magazine, page)),
        _ => None,
    };
    let mut decoder = teletext::Decoder::new(page, subtitle.language.as_deref());
    for (at_ms, data) in &units {
        decoder.push(*at_ms, data);
    }
    let mut cues = decoder.finish();
    cues.retain(|c| c.start_ms >= start_ms && c.start_ms < end_ms);
    for cue in &mut cues {
        cue.text = escape(&cue.text);
    }
    Ok(Some(cues))
}

/// Largest external subtitle file read (a full film's SRT is usually under 200 KB).
const MAX_EXTERNAL_SUBTITLE_BYTES: u64 = 16 * 1024 * 1024;

/// Lowercase extension of a subtitle file.
fn subtitle_extension(path: &Path) -> Option<String> {
    path.extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
}

/// Reads a whole subtitle file next to the video as text, or `None` when it is too large.
fn read_subtitle_file_text(path: &Path) -> CaramelResult<Option<String>> {
    use std::io::Read as _;
    // `take` bounds the read itself, so a file that grows after a size check cannot get past.
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_EXTERNAL_SUBTITLE_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_EXTERNAL_SUBTITLE_BYTES {
        return Ok(None);
    }
    Ok(Some(decode_subtitle_file(&bytes)))
}

/// Reads the cues of a subtitle file stored next to the video (`.srt`, `.vtt`, `.ass` or
/// `.ssa`) that start in `[start_ms, end_ms)`. ASS styling is dropped (italics stay): the
/// web player draws the styled script itself from [`read_external_ass_script`].
///
/// Returns `Ok(None)` when the file is not a supported text format or is too large.
pub fn read_external_subtitle_cues(
    path: &Path,
    start_ms: u64,
    end_ms: u64,
) -> CaramelResult<Option<Vec<SubtitleCue>>> {
    let ext = subtitle_extension(path);
    let is_ass = match ext.as_deref() {
        Some("srt" | "vtt") => false,
        Some("ass" | "ssa") => true,
        _ => return Ok(None),
    };
    let Some(text) = read_subtitle_file_text(path)? else {
        return Ok(None);
    };
    let cues = if is_ass {
        parse_ass_events(&text)
    } else {
        parse_srt_or_vtt(&text)
    };
    Ok(Some(
        cues.into_iter()
            .filter(|c| c.start_ms >= start_ms && c.start_ms < end_ms)
            .collect(),
    ))
}

/// The whole script of an `.ass` or `.ssa` file stored next to the video, as UTF-8 text for
/// the web player's styled renderer (the file may be UTF-16 or Windows-1252 on disk).
///
/// Returns `Ok(None)` when the file is not ASS/SSA or is too large.
pub fn read_external_ass_script(path: &Path) -> CaramelResult<Option<String>> {
    if !matches!(subtitle_extension(path).as_deref(), Some("ass" | "ssa")) {
        return Ok(None);
    }
    read_subtitle_file_text(path)
}

/// Cues of an ASS/SSA script: every `Dialogue:` line of `[Events]`, with the fields named
/// by its `Format:` line (the standard order when there is none), sorted by start time.
fn parse_ass_events(script: &str) -> Vec<SubtitleCue> {
    let mut in_events = false;
    // Positions of Start, End and Text; Text is always the last field.
    let (mut start_at, mut end_at, mut fields) = (1usize, 2usize, 10usize);
    let mut cues = Vec::new();
    for line in script.lines() {
        let line = line.trim_start_matches('\u{feff}').trim();
        if line.starts_with('[') {
            in_events = line.eq_ignore_ascii_case("[events]");
            continue;
        }
        if !in_events {
            continue;
        }
        if let Some(format) = line.strip_prefix("Format:") {
            let names: Vec<String> = format
                .split(',')
                .map(|n| n.trim().to_ascii_lowercase())
                .collect();
            if let (Some(s), Some(e)) = (
                names.iter().position(|n| n == "start"),
                names.iter().position(|n| n == "end"),
            ) {
                (start_at, end_at, fields) = (s, e, names.len());
            }
            continue;
        }
        let Some(event) = line.strip_prefix("Dialogue:") else {
            continue;
        };
        let parts: Vec<&str> = event.splitn(fields, ',').collect();
        if parts.len() < fields {
            continue;
        }
        let (Some(start), Some(end)) = (
            parse_timestamp(parts[start_at]),
            parse_timestamp(parts[end_at]),
        ) else {
            continue;
        };
        let text = sanitize(&ass_markup_text(parts[fields - 1]), false);
        let text = text.trim();
        if text.is_empty() || end <= start {
            continue;
        }
        cues.push(SubtitleCue {
            start_ms: start,
            end_ms: end,
            text: text.to_owned(),
        });
    }
    cues.sort_by_key(|c| c.start_ms);
    cues
}

/// Text of a subtitle file: UTF-8 or UTF-16 (with BOM), else Windows-1252 (common for old
/// French and Spanish SRT files).
fn decode_subtitle_file(bytes: &[u8]) -> String {
    match bytes {
        [0xFE, 0xFF, ..] | [0xFF, 0xFE, ..] | [0xEF, 0xBB, 0xBF, ..] => decode_utf(bytes),
        _ => match std::str::from_utf8(bytes) {
            Ok(text) => text.to_owned(),
            Err(_) => bytes.iter().map(|&b| windows_1252_char(b)).collect(),
        },
    }
}

/// Windows-1252 byte to char (0x80–0x9F hold curly quotes, dashes, `œ`, `€`…).
fn windows_1252_char(byte: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}',
        'ž', 'Ÿ',
    ];
    match byte {
        0x80..=0x9F => HIGH[usize::from(byte - 0x80)],
        _ => char::from(byte),
    }
}

/// Parses SRT or WebVTT text line by line: each `start --> end` line opens a cue whose text
/// runs until the next blank line or timing line (files with no blank line between cues, or
/// with spaces on the separator line, are common). A cue number just before a timing line is
/// dropped.
fn parse_srt_or_vtt(text: &str) -> Vec<SubtitleCue> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    // WebVTT cue text carries character references (`&amp;`, `&lt;`…): decode them once
    // before escaping, or `&amp;` would come out as `&amp;amp;`. SRT has none.
    let is_vtt = text.trim_start_matches('\u{feff}').starts_with("WEBVTT");
    let lines: Vec<&str> = text.lines().collect();
    let mut cues = Vec::new();
    let mut current: Option<(u64, u64, Vec<&str>)> = None;
    let flush = |cue: Option<(u64, u64, Vec<&str>)>, cues: &mut Vec<SubtitleCue>| {
        if let Some((start_ms, end_ms, body)) = cue {
            let body = body.join("\n");
            let text = sanitize(&body, is_vtt);
            let text = text.trim();
            if !text.is_empty() {
                cues.push(SubtitleCue {
                    start_ms,
                    end_ms: end_ms.max(start_ms.saturating_add(1)),
                    text: text.to_owned(),
                });
            }
        }
    };
    for (i, line) in lines.iter().enumerate() {
        if let Some(timing) = parse_timing_line(line) {
            flush(current.take(), &mut cues);
            current = Some((timing.0, timing.1, Vec::new()));
            continue;
        }
        if line.trim().is_empty() {
            flush(current.take(), &mut cues);
            continue;
        }
        let next_is_timing = lines
            .get(i + 1)
            .is_some_and(|next| parse_timing_line(next).is_some());
        if next_is_timing && line.trim().chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        if let Some((_, _, body)) = current.as_mut() {
            body.push(line);
        }
    }
    flush(current.take(), &mut cues);
    cues.sort_by_key(|c| c.start_ms);
    cues
}

/// Longest WebVTT character reference read after a `&`: `#x10FFFF;` (9 bytes) fits.
const MAX_CHAR_REF_LEN: usize = 10;

/// Reads the WebVTT character reference at the start of `rest` (which starts with `&`):
/// `&amp;`, `&lt;`, `&gt;`, `&quot;`, `&apos;`, `&nbsp;`, `&lrm;`, `&rlm;`, `&#38;`,
/// `&#x26;`. Returns the character and the length of the reference, or `None` when the
/// text is not one of them. The `;` is only looked for in the next few bytes, so a cue
/// full of lone `&` stays linear.
fn char_ref_at(rest: &str) -> Option<(char, usize)> {
    let end = rest
        .bytes()
        .take(MAX_CHAR_REF_LEN + 1)
        .position(|b| b == b';')?;
    let name = rest.get(1..end)?;
    let ch = match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "lrm" => '\u{200e}',
        "rlm" => '\u{200f}',
        _ => {
            // Digits only: `parse` would also take a leading `+`.
            let code =
                if let Some(hex) = name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")) {
                    hex.bytes()
                        .all(|b| b.is_ascii_hexdigit())
                        .then(|| u32::from_str_radix(hex, 16).ok())
                        .flatten()
                } else {
                    name.strip_prefix('#').and_then(|dec| {
                        dec.bytes()
                            .all(|b| b.is_ascii_digit())
                            .then(|| dec.parse::<u32>().ok())
                            .flatten()
                    })
                };
            // No control characters (`&#0;`…) in cue text.
            code.and_then(char::from_u32).filter(|c| !c.is_control())?
        }
    };
    Some((ch, end + 1))
}

/// `start --> end [settings]` to milliseconds.
fn parse_timing_line(line: &str) -> Option<(u64, u64)> {
    let (start, end) = line.split_once("-->")?;
    Some((
        parse_timestamp(start)?,
        parse_timestamp(end.split_whitespace().next()?)?,
    ))
}

/// `HH:MM:SS,mmm`, `HH:MM:SS.mmm` or `MM:SS.mmm` to milliseconds (`None` on overflow).
fn parse_timestamp(raw: &str) -> Option<u64> {
    let raw = raw.trim();
    let (clock, frac) = raw.split_once([',', '.']).unwrap_or((raw, "0"));
    let mut parts = clock.split(':').rev();
    let secs: u64 = parts.next()?.trim().parse().ok()?;
    let mins: u64 = parts.next().map_or(Some(0), |m| m.trim().parse().ok())?;
    let hours: u64 = parts.next().map_or(Some(0), |h| h.trim().parse().ok())?;
    let digits: String = frac
        .chars()
        .take_while(char::is_ascii_digit)
        .take(3)
        .collect();
    let millis: u64 = format!("{digits:0<3}").parse().ok()?;
    hours
        .checked_mul(60)?
        .checked_add(mins)?
        .checked_mul(60)?
        .checked_add(secs)?
        .checked_mul(1000)?
        .checked_add(millis)
}

/// Decodes one sample to WebVTT-safe cue text; `None` for an empty (gap) sample.
fn decode_text(format: TextFormat, data: &[u8]) -> Option<String> {
    // WebVTT cue text (MKV `S_TEXT/WEBVTT`, MP4 `wvtt`) carries character references.
    let (raw, char_refs) = match format {
        TextFormat::Tx3g => {
            let len = usize::from(u16::from_be_bytes([*data.first()?, *data.get(1)?]));
            (decode_utf(data.get(2..2 + len)?), false)
        }
        TextFormat::Wvtt => (wvtt_payload(data)?, true),
        TextFormat::WebVtt => (decode_utf(data), true),
        // A line for the cue's name, one for its settings, then its text.
        TextFormat::WebmVtt => (decode_utf(data).splitn(3, '\n').nth(2)?.to_owned(), true),
        TextFormat::Srt => (decode_utf(data), false),
        TextFormat::Ass => (ass_text(&decode_utf(data)), false),
    };
    let text = sanitize(&raw.replace("\r\n", "\n").replace('\r', "\n"), char_refs);
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// UTF-8, or UTF-16 when the text starts with a byte-order mark (allowed in `tx3g`).
fn decode_utf(bytes: &[u8]) -> String {
    match bytes {
        [0xFE, 0xFF, rest @ ..] => {
            let units: Vec<u16> = rest
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_be_bytes(*c))
                .collect();
            String::from_utf16_lossy(&units)
        }
        [0xFF, 0xFE, rest @ ..] => {
            let units: Vec<u16> = rest
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes(*c))
                .collect();
            String::from_utf16_lossy(&units)
        }
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// Text of a WebVTT-in-MP4 sample: the `payl` boxes inside its `vttc` boxes.
fn wvtt_payload(data: &[u8]) -> Option<String> {
    let mut lines = Vec::new();
    let mut pos = 0usize;
    while pos + 8 <= data.len() {
        let size = u32::from_be_bytes(data[pos..pos + 4].try_into().ok()?) as usize;
        if size < 8 || pos + size > data.len() {
            break;
        }
        if &data[pos + 4..pos + 8] == b"vttc" {
            let inner = &data[pos + 8..pos + size];
            let mut ip = 0usize;
            while ip + 8 <= inner.len() {
                let isize = u32::from_be_bytes(inner[ip..ip + 4].try_into().ok()?) as usize;
                if isize < 8 || ip + isize > inner.len() {
                    break;
                }
                if &inner[ip + 4..ip + 8] == b"payl" {
                    lines.push(String::from_utf8_lossy(&inner[ip + 8..ip + isize]).into_owned());
                }
                ip += isize;
            }
        }
        pos += size;
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// Text field of a Matroska ASS/SSA event (`ReadOrder,Layer,Style,Name,MarginL,MarginR,
/// MarginV,Effect,Text`), without override tags.
fn ass_text(event: &str) -> String {
    ass_markup_text(event.splitn(9, ',').nth(8).unwrap_or(event))
}

/// The `Text` field of an ASS event as cue text: override tags dropped but italics, line
/// breaks (`\N`, `\n`) and hard spaces (`\h`) kept.
fn ass_markup_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut italic = false;
    let mut in_tag = false;
    let mut tag = String::new();
    for ch in text.chars() {
        match (in_tag, ch) {
            (false, '{') => {
                in_tag = true;
                tag.clear();
            }
            (true, '}') => {
                in_tag = false;
                // Keep italics, the one style that changes meaning in subtitles.
                if tag.contains("\\i1") && !italic {
                    out.push_str("<i>");
                    italic = true;
                } else if tag.contains("\\i0") && italic {
                    out.push_str("</i>");
                    italic = false;
                }
            }
            (true, c) => tag.push(c),
            (false, c) => out.push(c),
        }
    }
    if italic {
        out.push_str("</i>");
    }
    out.replace("\\N", "\n")
        .replace("\\n", "\n")
        .replace("\\h", " ")
}

/// Cue text as plain text for formats with no character references (SRT): reverses the
/// only three references the subtitle readers write. The allowed `<i>`/`<b>`/`<u>` tags stay.
#[must_use]
pub fn cue_text_without_references(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// Escapes text of a format without markup: what looks like a tag is text too.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Longest tag [`sanitize`] drops whole (`<font face=… color=…>`); a longer one is text.
const MAX_DROPPED_TAG_BYTES: usize = 256;

/// Keeps `<i>`, `<b>`, `<u>` (and their closing tags); escapes every other `<`, `>` and `&`.
/// With `char_refs` (WebVTT text), a character reference is decoded once and escaped
/// again when needed, so `&amp;` stays `&amp;` and `&lt;i&gt;` stays text, never a tag.
fn sanitize(text: &str, char_refs: bool) -> String {
    const ALLOWED: [&str; 6] = ["<i>", "</i>", "<b>", "</b>", "<u>", "</u>"];
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(ch) = rest.chars().next() {
        if ch == '<' {
            let lower = rest
                .get(..4.min(rest.len()))
                .unwrap_or("")
                .to_ascii_lowercase();
            if let Some(tag) = ALLOWED.iter().find(|t| lower.starts_with(**t)) {
                out.push_str(tag);
                rest = &rest[tag.len()..];
                continue;
            }
            // Other tags (`<font color=…>`) are dropped whole when they close on this line.
            // Looked for on this line and within the length of a real tag only: searching
            // the whole rest of the cue for each `<` is quadratic on a cue full of them.
            let close = rest
                .char_indices()
                .take_while(|(at, c)| *at <= MAX_DROPPED_TAG_BYTES && *c != '\n')
                .find(|(_, c)| *c == '>')
                .map(|(at, _)| at);
            if let Some(end) = close
                && rest[1..end]
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphabetic() || c == '/')
            {
                rest = &rest[end + 1..];
                continue;
            }
            out.push_str("&lt;");
        } else if ch == '>' {
            out.push_str("&gt;");
        } else if ch == '&' {
            match char_ref_at(rest).filter(|_| char_refs) {
                Some((decoded, len)) => {
                    match decoded {
                        '<' => out.push_str("&lt;"),
                        '>' => out.push_str("&gt;"),
                        '&' => out.push_str("&amp;"),
                        c => out.push(c),
                    }
                    rest = &rest[len..];
                    continue;
                }
                None => out.push_str("&amp;"),
            }
        } else {
            out.push(ch);
        }
        rest = &rest[ch.len_utf8()..];
    }
    out
}

// =============================================================================
// Raw ASS/SSA script extraction (for jassub / libass Wasm)
// =============================================================================

/// Extracts a complete `.ass` script (header from `CodecPrivate` + timed `Dialogue:` lines)
/// for the `ordinal`-th subtitle track of an MKV file.
///
/// Returns `Ok(None)` when the file is not an MKV or the track is not ASS/SSA.
pub fn read_ass_subtitle_script(path: &Path, ordinal: usize) -> CaramelResult<Option<String>> {
    if looks_like_mp4(path) {
        return Ok(None);
    }
    let index = MkvIndex::open_for_subtitle_track(path, ordinal)?;
    let Some(track) = index
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Subtitle)
        .nth(ordinal)
    else {
        return Ok(None);
    };
    let codec = track.codec_id.trim_end_matches('\0');
    if !matches!(codec, "S_TEXT/ASS" | "S_TEXT/SSA" | "S_ASS" | "S_SSA") {
        return Ok(None);
    }

    let mut reader = mkv_subtitle_reader(&index, track.track_number, path)?;
    let samples = index.read_sparse_blocks(&mut reader, track.track_number, 0, u64::MAX)?;

    let header = String::from_utf8_lossy(&track.codec_private)
        .trim_end_matches('\0')
        .replace("\r\n", "\n")
        .replace('\r', "\n");

    let mut out = String::with_capacity(header.len() + samples.len() * 96 + 128);
    if !header.is_empty() {
        out.push_str(header.trim_end());
        out.push('\n');
    } else {
        out.push_str("[Script Info]\nScriptType: v4.00+\n");
    }
    if !out.contains("[Events]") {
        out.push_str(
            "\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n",
        );
    }

    let mut ordered: Vec<(u64, u64, String)> = samples
        .into_iter()
        .map(|(start_ns, duration_ns, data)| {
            let start_ms = start_ns / 1_000_000;
            let dur_ms = duration_ns.map_or(DEFAULT_CUE_MS, |d| d / 1_000_000).max(1);
            let raw = decode_utf(&data);
            (start_ms, start_ms.saturating_add(dur_ms), raw)
        })
        .collect();
    ordered.sort_by_key(|(start_ms, _, _)| *start_ms);

    for (start_ms, end_ms, raw) in ordered {
        let line = raw.trim_end_matches(['\r', '\n', '\0']);
        if line.is_empty() {
            continue;
        }
        // MKV ASS block format: ReadOrder,Layer,Style,Name,MarginL,MarginR,MarginV,Effect,Text
        let without_read_order = line.split_once(',').map_or(line, |(_, rest)| rest);
        let (layer, rest) = without_read_order
            .split_once(',')
            .unwrap_or(("0", without_read_order));
        out.push_str("Dialogue: ");
        out.push_str(layer);
        out.push(',');
        out.push_str(&format_ass_timestamp(start_ms));
        out.push(',');
        out.push_str(&format_ass_timestamp(end_ms));
        out.push(',');
        out.push_str(rest);
        out.push('\n');
    }

    Ok(Some(out))
}

fn format_ass_timestamp(ms: u64) -> String {
    let total_cs = ms / 10;
    let cs = total_cs % 100;
    let total_s = total_cs / 100;
    let s = total_s % 60;
    let total_m = total_s / 60;
    let m = total_m % 60;
    let h = total_m / 60;
    format!("{h}:{m:02}:{s:02}.{cs:02}")
}

// =============================================================================
// MKV Embedded Font Extraction (validated with ttf-parser)
// =============================================================================

/// Metadata of one embedded font extracted from a Matroska `Attachments` element.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmbeddedFont {
    pub index: usize,
    pub filename: String,
    pub mime_type: String,
    pub family: Option<String>,
    pub subfamily: Option<String>,
    pub weight: Option<u16>,
    pub is_italic: Option<bool>,
}

/// Embedded font metadata together with its raw binary payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmbeddedFontData {
    pub meta: EmbeddedFont,
    pub bytes: Vec<u8>,
}

/// Lists all valid embedded fonts in an MKV file's `Attachments` without scanning Clusters.
/// Returns an empty list for non-MKV files (e.g. MP4) or MKVs without font attachments.
///
/// Fonts are read and validated one at a time, so peak memory is the largest font, not the
/// sum of all of them (anime releases can embed hundreds of MiB of fonts).
pub fn list_embedded_fonts(path: &Path) -> CaramelResult<Vec<EmbeddedFont>> {
    if looks_like_mp4(path) {
        return Ok(Vec::new());
    }
    let file = File::open(path)?;
    Ok(font_layout(path, &file)?
        .iter()
        .map(|f| f.meta.clone())
        .collect())
}

/// Reads a single embedded font by its `index` (matching [`list_embedded_fonts`]).
///
/// Only that font is read from the file: where the valid fonts are is remembered from the
/// listing (`font_layout`), so serving the fonts of a film one by one reads each once
/// instead of reading every font before it again.
///
/// The cache key, the layout and the font bytes all come from one opened file, so a file
/// replaced at the same path in between cannot mix two films (CAR-340).
pub fn read_embedded_font(path: &Path, index: usize) -> CaramelResult<Option<EmbeddedFontData>> {
    if looks_like_mp4(path) {
        return Ok(None);
    }
    let file = File::open(path)?;
    let layout = match known_fonts(path, &file)? {
        KnownFonts::Whole(layout) => layout,
        KnownFonts::Spots(spots) => {
            let Some(spot) = spots.get(index) else {
                return Ok(None);
            };
            match attachment_at_spot(&file, *spot)? {
                Some(att) => return read_font_attachment(&file, index, &att),
                // Another film took the place of the first one, with its size and date: its
                // fonts are listed again (CAR-375).
                None => scan_and_remember(font_layout_key(path, &file)?, &file)?,
            }
        }
    };
    let Some(located) = layout.get(index) else {
        return Ok(None);
    };
    let mut reader = reader_at_start(&file)?;
    let bytes = read_attachment_data(&mut reader, &located.attachment())?;
    // The file changed under the same size and date: these are not the bytes that were
    // checked. Check them the way the listing did, signature and then font tables (CAR-340).
    if sniff_font_mime(&bytes) != Some(located.meta.mime_type.as_str()) {
        return Ok(None);
    }
    if is_sfnt_mime(&located.meta.mime_type) && Face::parse(&bytes, 0).is_err() {
        return Ok(None);
    }
    Ok(Some(EmbeddedFontData {
        meta: located.meta.clone(),
        bytes,
    }))
}

/// The attachment remembered as `spot`, from the attachment headers read again (see
/// [`KnownFonts::Spots`]); `None` when this file has no such attachment.
fn attachment_at_spot(file: &File, spot: FontSpot) -> CaramelResult<Option<MkvAttachment>> {
    let size = file.metadata()?.len();
    let mut reader = reader_at_start(file)?;
    Ok(parse_mkv_attachments(&mut reader, size)?
        .into_iter()
        .find(|a| FontSpot::of(&a.filename, a.data_offset, a.data_len) == spot))
}

/// Reads this one font, checked the way the listing checked it: only its bytes are read, not
/// every font of the file (CAR-373).
fn read_font_attachment(
    file: &File,
    index: usize,
    att: &MkvAttachment,
) -> CaramelResult<Option<EmbeddedFontData>> {
    let mut reader = reader_at_start(file)?;
    let Some(kind) = classify_font_attachment(&att.filename, &att.mime_type) else {
        return Ok(None);
    };
    let bytes = read_attachment_data(&mut reader, att)?;
    let Some((mime_type, face_info)) = check_font(kind, &bytes) else {
        return Ok(None);
    };
    Ok(Some(EmbeddedFontData {
        meta: font_meta(index, att, mime_type, face_info),
        bytes,
    }))
}

/// One valid embedded font and where its bytes are in the file. The file name lives in
/// `meta` only, so a long name is kept once.
#[derive(Debug)]
struct LocatedFont {
    meta: EmbeddedFont,
    data_offset: u64,
    data_len: u64,
}

impl LocatedFont {
    fn attachment(&self) -> MkvAttachment {
        MkvAttachment {
            filename: String::new(),
            mime_type: String::new(),
            data_offset: self.data_offset,
            data_len: self.data_len,
        }
    }

    /// Bytes this entry holds in memory, strings included.
    fn heap_bytes(&self) -> usize {
        let m = &self.meta;
        std::mem::size_of::<Self>()
            + m.filename.len()
            + m.mime_type.len()
            + m.family.as_ref().map_or(0, String::len)
            + m.subfamily.as_ref().map_or(0, String::len)
    }
}

/// The file a font layout was read from: a changed size or date reads it again.
#[derive(Debug, Clone, PartialEq, Eq)]
struct FontLayoutKey {
    path: std::path::PathBuf,
    size: u64,
    modified: Option<std::time::SystemTime>,
}

/// Files whose font layout is remembered.
const FONT_LAYOUTS_KEPT: usize = 8;

/// Most bytes all remembered layouts may hold together. A layout is usually a few hundred
/// bytes per font, but a file can carry 512 attachments with 64 KiB names (CAR-340): of
/// such a layout only the positions of its fonts are kept (CAR-373).
const FONT_LAYOUTS_MAX_BYTES: usize = 1024 * 1024;

type FontLayout = std::sync::Arc<Vec<LocatedFont>>;

/// Where a valid font's bytes are in the file, with a hash of its file name in place of the
/// name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FontSpot {
    data_offset: u64,
    data_len: u64,
    name_hash: u64,
}

impl FontSpot {
    fn of(filename: &str, data_offset: u64, data_len: u64) -> Self {
        use std::hash::{BuildHasher as _, BuildHasherDefault, DefaultHasher};
        Self {
            data_offset,
            data_len,
            name_hash: BuildHasherDefault::<DefaultHasher>::default().hash_one(filename),
        }
    }
}

/// What is remembered of the fonts of one file.
#[derive(Debug, Clone)]
enum KnownFonts {
    /// Every valid font with its names, as listed.
    Whole(FontLayout),
    /// Only where each valid font is, in listing order: the whole layout was too big to
    /// keep. A font asked for reads the attachment names again, but no other font (CAR-373).
    Spots(std::sync::Arc<[FontSpot]>),
}

/// The last font layouts asked for, oldest first, bounded in count and in bytes.
#[derive(Debug, Default)]
struct FontLayoutCache {
    entries: std::collections::VecDeque<(FontLayoutKey, KnownFonts, usize)>,
    bytes: usize,
}

impl FontLayoutCache {
    const fn new() -> Self {
        Self {
            entries: std::collections::VecDeque::new(),
            bytes: 0,
        }
    }

    fn get(&self, key: &FontLayoutKey) -> Option<KnownFonts> {
        self.entries
            .iter()
            .find(|(k, _, _)| k == key)
            .map(|(_, known, _)| known.clone())
    }

    fn insert(&mut self, key: FontLayoutKey, layout: &FontLayout) {
        let key_size = std::mem::size_of::<FontLayoutKey>() + key.path.as_os_str().len();
        let whole_size = key_size + layout.iter().map(LocatedFont::heap_bytes).sum::<usize>();
        let (known, size) = if whole_size <= FONT_LAYOUTS_MAX_BYTES {
            (KnownFonts::Whole(std::sync::Arc::clone(layout)), whole_size)
        } else {
            let spots: Vec<FontSpot> = layout
                .iter()
                .map(|f| FontSpot::of(&f.meta.filename, f.data_offset, f.data_len))
                .collect();
            let size = key_size + spots.len() * std::mem::size_of::<FontSpot>();
            (KnownFonts::Spots(std::sync::Arc::from(spots)), size)
        };
        let bytes = &mut self.bytes;
        self.entries.retain(|(k, _, s)| {
            let keep = k.path != key.path;
            if !keep {
                *bytes -= s;
            }
            keep
        });
        if size > FONT_LAYOUTS_MAX_BYTES {
            return;
        }
        while self.entries.len() >= FONT_LAYOUTS_KEPT || self.bytes + size > FONT_LAYOUTS_MAX_BYTES
        {
            let Some((_, _, s)) = self.entries.pop_front() else {
                break;
            };
            self.bytes -= s;
        }
        self.entries.push_back((key, known, size));
        self.bytes += size;
    }
}

static FONT_LAYOUTS: std::sync::Mutex<FontLayoutCache> =
    std::sync::Mutex::new(FontLayoutCache::new());

fn font_layouts() -> std::sync::MutexGuard<'static, FontLayoutCache> {
    FONT_LAYOUTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The cache key of `file`, opened from `path`.
fn font_layout_key(path: &Path, file: &File) -> CaramelResult<FontLayoutKey> {
    let metadata = file.metadata()?;
    Ok(FontLayoutKey {
        path: path.to_path_buf(),
        size: metadata.len(),
        modified: metadata.modified().ok(),
    })
}

/// Reads the valid fonts of `file` and remembers them (see [`FontLayoutCache`]).
fn scan_and_remember(key: FontLayoutKey, file: &File) -> CaramelResult<FontLayout> {
    // Read outside the lock: fonts can weigh hundreds of MiB and other films must not wait.
    let layout: FontLayout = std::sync::Arc::new(scan_embedded_fonts(file, key.size)?);
    font_layouts().insert(key, &layout);
    Ok(layout)
}

/// The valid fonts of `file` (opened from `path`) with their names, in listing order, read
/// once per file version and remembered for the files asked for last.
fn font_layout(path: &Path, file: &File) -> CaramelResult<FontLayout> {
    let key = font_layout_key(path, file)?;
    if let Some(KnownFonts::Whole(layout)) = font_layouts().get(&key) {
        return Ok(layout);
    }
    scan_and_remember(key, file)
}

/// What is known of the fonts of `file` (opened from `path`): the remembered layout or
/// positions, else a fresh read of the file.
fn known_fonts(path: &Path, file: &File) -> CaramelResult<KnownFonts> {
    let key = font_layout_key(path, file)?;
    if let Some(known) = font_layouts().get(&key) {
        return Ok(known);
    }
    Ok(KnownFonts::Whole(scan_and_remember(key, file)?))
}

/// Walks the font attachments in order and keeps the valid ones. Fonts are read and
/// validated one at a time, so peak memory is the largest font, not the sum of all of them.
fn scan_embedded_fonts(file: &File, size: u64) -> CaramelResult<Vec<LocatedFont>> {
    let mut reader = reader_at_start(file)?;
    let attachments = parse_mkv_attachments(&mut reader, size)?;

    let mut fonts = Vec::new();
    for att in attachments {
        let Some(kind) = classify_font_attachment(&att.filename, &att.mime_type) else {
            continue;
        };
        let index = fonts.len();
        let data = read_attachment_data(&mut reader, &att)?;
        let Some((mime_type, face_info)) = check_font(kind, &data) else {
            continue;
        };
        fonts.push(LocatedFont {
            meta: font_meta(index, &att, mime_type, face_info),
            data_offset: att.data_offset,
            data_len: att.data_len,
        });
    }
    Ok(fonts)
}

/// The served MIME type and the face names of a font attachment of `kind`, or `None` when
/// its bytes are not really a font of that kind. The served Content-Type comes from the
/// payload's own magic bytes, never from the file-declared `FileMimeType`.
fn check_font(kind: FontKind, data: &[u8]) -> Option<(&'static str, Option<FaceInfo>)> {
    let mime_type = sniff_font_mime(data)?;
    if is_sfnt_mime(mime_type) != (kind == FontKind::Sfnt) {
        return None;
    }
    let face_info = match kind {
        FontKind::Sfnt => {
            // Validate TTF/OTF/TTC binary with ttf-parser and extract metadata.
            let face = Face::parse(data, 0).ok()?;
            Some((
                extract_face_name(&face, name_id::TYPOGRAPHIC_FAMILY)
                    .or_else(|| extract_face_name(&face, name_id::FAMILY)),
                extract_face_name(&face, name_id::TYPOGRAPHIC_SUBFAMILY)
                    .or_else(|| extract_face_name(&face, name_id::SUBFAMILY)),
                Some(face.weight().to_number()),
                Some(face.is_italic()),
            ))
        }
        FontKind::Woff => None,
    };
    Some((mime_type, face_info))
}

/// A buffered reader over `file` from its start. `TrackedReader` needs its inner reader at
/// offset 0, and the same opened file serves the listing and then the font bytes.
fn reader_at_start(file: &File) -> CaramelResult<TrackedReader<&File>> {
    let mut inner = file;
    std::io::Seek::rewind(&mut inner)?;
    Ok(TrackedReader::with_capacity(64 * 1024, inner))
}

/// TrueType, OpenType or a collection: the formats `ttf-parser` checks (not WOFF).
fn is_sfnt_mime(mime_type: &str) -> bool {
    !matches!(mime_type, "font/woff" | "font/woff2")
}

type FaceInfo = (Option<String>, Option<String>, Option<u16>, Option<bool>);

/// Font MIME type from the payload's signature (TrueType, OpenType CFF, collection, WOFF).
fn sniff_font_mime(data: &[u8]) -> Option<&'static str> {
    match data.get(..4)? {
        [0x00, 0x01, 0x00, 0x00] | b"true" => Some("font/ttf"),
        b"OTTO" => Some("font/otf"),
        b"ttcf" => Some("font/collection"),
        b"wOFF" => Some("font/woff"),
        b"wOF2" => Some("font/woff2"),
        _ => None,
    }
}

fn font_meta(
    index: usize,
    att: &MkvAttachment,
    mime_type: &str,
    face_info: Option<FaceInfo>,
) -> EmbeddedFont {
    let (family, subfamily, weight, is_italic) = face_info.unwrap_or((None, None, None, None));
    EmbeddedFont {
        index,
        filename: att.filename.clone(),
        mime_type: mime_type.to_string(),
        family,
        subfamily,
        weight,
        is_italic,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FontKind {
    Sfnt,
    Woff,
}

fn classify_font_attachment(filename: &str, mime_type: &str) -> Option<FontKind> {
    let ext = Path::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    let mime = mime_type.trim().to_ascii_lowercase();

    match ext.as_deref() {
        Some("ttf" | "otf" | "ttc") => return Some(FontKind::Sfnt),
        Some("woff" | "woff2") => return Some(FontKind::Woff),
        _ => {}
    }

    match mime.as_str() {
        "application/x-truetype-font"
        | "application/vnd.ms-opentype"
        | "application/font-sfnt"
        | "font/ttf"
        | "font/otf"
        | "font/sfnt"
        | "font/collection" => Some(FontKind::Sfnt),
        "application/font-woff" | "font/woff" | "font/woff2" => Some(FontKind::Woff),
        _ => None,
    }
}

/// Most name records [`extract_face_name`] decodes for one name of one font.
const MAX_FONT_NAME_RECORDS_DECODED: usize = 32;

fn extract_face_name(face: &Face<'_>, target_id: u16) -> Option<String> {
    // Prefer English Unicode records first, then any Unicode record.
    let mut fallback: Option<String> = None;
    let mut decoded = 0;
    for name in face.names() {
        if name.name_id != target_id || !name.is_unicode() {
            continue;
        }
        // Windows English (US) = 0x0409, Mac/Unicode English = 0
        let english = name.language_id == 0x0409 || name.language_id == 0;
        // A font can declare thousands of records that all point at the same long string:
        // decode only what can still change the answer, and only so many times.
        if !english && fallback.is_some() {
            continue;
        }
        if decoded == MAX_FONT_NAME_RECORDS_DECODED {
            break;
        }
        decoded += 1;
        let Some(text) = name.to_string() else {
            continue;
        };
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        if english {
            return Some(trimmed.to_string());
        }
        if fallback.is_none() {
            fallback = Some(trimmed.to_string());
        }
    }
    fallback
}

// =============================================================================
// Blu-ray PGS (S_HDMV/PGS) Extraction (.sup) & Timed RGBA PNG Cue Decoding
// =============================================================================

/// One decoded bitmap subtitle cue (Blu-ray PGS or DVD VobSub), ready for browser `<canvas>` rendering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BitmapSubtitleCue {
    pub start_ms: u64,
    pub end_ms: u64,
    pub canvas_width: u16,
    pub canvas_height: u16,
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
    pub png_base64: String,
}

/// Extracts a raw Blu-ray PGS `.sup` stream (`PG` magic + 90 kHz PTS/DTS + segments)
/// for the `ordinal`-th subtitle track of an MKV file.
///
/// Returns `Ok(None)` when the file is not an MKV or the track is not `S_HDMV/PGS`.
pub fn read_pgs_sup_stream(path: &Path, ordinal: usize) -> CaramelResult<Option<Vec<u8>>> {
    let Some(blocks) = read_pgs_blocks(path, ordinal, 0, u64::MAX)? else {
        return Ok(None);
    };
    // Serialize block by block: each block's buffer is freed as soon as it is written,
    // so peak memory stays close to one copy of the track instead of three.
    let mut sup = Vec::new();
    for (start_ns, _duration_ns, data) in blocks {
        for seg in PgsSegment::parse_raw_segments(ns_to_90khz(start_ns), 0, &data) {
            sup.extend_from_slice(&seg.to_bytes());
        }
    }
    Ok(Some(sup))
}

/// Decodes Blu-ray PGS display sets for the `ordinal`-th subtitle track of an MKV file
/// into timed RGBA PNG bitmap cues overlapping `[start_ms, end_ms)`.
///
/// Returns `Ok(None)` when the file is not an MKV or the track is not `S_HDMV/PGS`.
pub fn read_pgs_subtitle_cues(
    path: &Path,
    ordinal: usize,
    start_ms: u64,
    end_ms: u64,
) -> CaramelResult<Option<Vec<BitmapSubtitleCue>>> {
    match read_bitmap_subtitle_cues(path, ordinal, start_ms, end_ms)? {
        Some((BitmapSubtitleKind::Pgs, cues)) => Ok(Some(cues)),
        _ => Ok(None),
    }
}

/// Which bitmap format a subtitle track holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BitmapSubtitleKind {
    /// Blu-ray PGS (`S_HDMV/PGS`).
    Pgs,
    /// DVD VobSub (`S_VOBSUB`).
    VobSub,
    /// DVB subtitles of a TV recording.
    Dvb,
}

/// Decodes the bitmap subtitles of the `ordinal`-th subtitle track of a film into timed RGBA
/// PNG cues overlapping `[start_ms, end_ms)`: Blu-ray PGS or DVD VobSub in an MKV file,
/// Blu-ray PGS or DVB subtitles in a TV recording.
///
/// Returns `Ok(None)` for another container, or a track of another format.
pub fn read_bitmap_subtitle_cues(
    path: &Path,
    ordinal: usize,
    start_ms: u64,
    end_ms: u64,
) -> CaramelResult<Option<(BitmapSubtitleKind, Vec<BitmapSubtitleCue>)>> {
    if looks_like_ts(path) {
        return read_ts_bitmap_cues(path, ordinal, start_ms, end_ms);
    }
    if looks_like_mp4(path) {
        return Ok(None);
    }
    let index = MkvIndex::open_for_subtitle_track(path, ordinal)?;
    let Some(track) = index
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Subtitle)
        .nth(ordinal)
    else {
        return Ok(None);
    };
    let kind = match track.codec_id.trim_end_matches('\0') {
        "S_HDMV/PGS" => BitmapSubtitleKind::Pgs,
        "S_VOBSUB" => BitmapSubtitleKind::VobSub,
        _ => return Ok(None),
    };
    // PGS refreshes its full state (palettes + objects) at every Epoch Start or Acquisition
    // Point, i.e. at least once per subtitle in practice: a short lookback is enough instead
    // of every block since t=0. A VobSub packet stands alone: only how long it may stay up
    // matters.
    let lookback = match kind {
        BitmapSubtitleKind::Pgs => PGS_LOOKBACK_MS,
        BitmapSubtitleKind::VobSub | BitmapSubtitleKind::Dvb => BITMAP_MAX_CUE_MS,
    };
    let read_from = start_ms.saturating_sub(lookback);
    // Also read a little past the window: the display set (or next packet) after the last
    // visible cue tells when it ends. Nothing past `end_ms` is PNG-encoded.
    let read_to = end_ms.saturating_add(BITMAP_LOOKAHEAD_MS);
    let mut reader = mkv_subtitle_reader(&index, track.track_number, path)?;
    let blocks = index.read_sparse_blocks(&mut reader, track.track_number, read_from, read_to)?;
    let cues = match kind {
        BitmapSubtitleKind::Pgs => {
            let units = blocks
                .iter()
                .map(|(start_ns, _, data)| (ns_to_90khz(*start_ns), data.as_slice()));
            decode_pgs_display_sets_in_window(&pgs_display_sets(units), start_ms, end_ms)
        }
        // `kind` comes from the MKV track: never DVB, which only a TV recording holds.
        BitmapSubtitleKind::VobSub | BitmapSubtitleKind::Dvb => {
            let header = vobsub::parse_idx_header(&track.codec_private);
            let fallback = track.width.zip(track.height);
            decode_vobsub_blocks(&blocks, &header, fallback, start_ms, end_ms)
        }
    };
    Ok(Some((kind, cues)))
}

/// The display sets of a PGS stream, from its units and their 90 kHz times.
fn pgs_display_sets<'a>(units: impl Iterator<Item = (u64, &'a [u8])>) -> Vec<DisplaySet> {
    let mut assembler = DisplaySetAssembler::new();
    units
        .flat_map(|(pts, data)| PgsSegment::parse_raw_segments(pts, 0, data))
        .filter_map(|segment| assembler.push(segment))
        .collect()
}

/// [`read_bitmap_subtitle_cues`] for a TV recording.
fn read_ts_bitmap_cues(
    path: &Path,
    ordinal: usize,
    start_ms: u64,
    end_ms: u64,
) -> CaramelResult<Option<(BitmapSubtitleKind, Vec<BitmapSubtitleCue>)>> {
    let codecs = ["pgs", "dvb_subtitle"];
    let Some((subtitle, units)) = read_ts_subtitle(path, ordinal, &codecs, start_ms, end_ms)?
    else {
        return Ok(None);
    };
    if subtitle.codec == "pgs" {
        let units = units
            .iter()
            .map(|(at_ms, data)| (at_ms * 90, data.as_slice()));
        let cues = decode_pgs_display_sets_in_window(&pgs_display_sets(units), start_ms, end_ms);
        return Ok(Some((BitmapSubtitleKind::Pgs, cues)));
    }
    let pages = match subtitle.pages {
        Some(SubtitlePages::Dvb {
            composition,
            ancillary,
        }) => Some((composition, ancillary)),
        _ => None,
    };
    let mut decoder = dvbsub::Decoder::new(pages, start_ms, end_ms);
    for (at_ms, data) in &units {
        decoder.push(*at_ms, data);
    }
    Ok(Some((BitmapSubtitleKind::Dvb, decoder.finish())))
}

/// Turns VobSub packets into cues overlapping `[window_start_ms, window_end_ms)`.
///
/// A packet ends at its stop time, else after its block duration, and in any case where the
/// next one starts; when nothing says, after [`DEFAULT_CUE_MS`]. A cue lasts one minute at most.
fn decode_vobsub_blocks(
    blocks: &[SparseBlock],
    header: &vobsub::VobSubHeader,
    track_size: Option<(u32, u32)>,
    window_start_ms: u64,
    window_end_ms: u64,
) -> Vec<BitmapSubtitleCue> {
    let mut pixel_budget = BITMAP_MAX_DECODED_PIXELS_PER_REQUEST;
    let mut cues = Vec::new();
    for (i, (start_ns, duration_ns, data)) in blocks.iter().enumerate() {
        let packet_ms = start_ns / 1_000_000;
        let next_ms = blocks.get(i + 1).map(|(ns, _, _)| ns / 1_000_000);
        // A cheap look before the decode: windows far from this one cost nothing.
        if packet_ms >= window_end_ms {
            break;
        }
        // Timing and size come from the control sequences alone, so packets outside the
        // window or past the budget are never decoded.
        let Some(layout) = vobsub::read_spu_layout(data) else {
            continue;
        };
        let start_ms = packet_ms + layout.start_delay_ms;
        // A DVD shows one subpicture at a time: the next packet always replaces this one,
        // even when the block claims a longer duration (FFmpeg writes `u32::MAX` ms).
        let own_end_ms = layout
            .stop_delay_ms
            .filter(|stop| *stop > layout.start_delay_ms)
            .map(|stop| packet_ms + stop)
            .or(duration_ns.map(|d| packet_ms + d / 1_000_000));
        let end_ms = own_end_ms
            .into_iter()
            .chain(next_ms)
            .min()
            .unwrap_or(start_ms + DEFAULT_CUE_MS);
        let end_ms = end_ms.clamp(start_ms + 1, start_ms + BITMAP_MAX_CUE_MS);
        if end_ms <= window_start_ms || start_ms >= window_end_ms {
            continue;
        }
        let pixels = layout.area.pixels();
        if pixels > pixel_budget {
            break;
        }
        pixel_budget -= pixels;
        let Some(picture) = vobsub::decode_spu_layout(data, &layout, header) else {
            continue;
        };
        let Some(png) = encode_rgba_png(
            &picture.rgba,
            u32::from(picture.width),
            u32::from(picture.height),
        ) else {
            continue;
        };
        // The picture the subtitles sit on: the `.idx` size, else the video track's size
        // stored on the subtitle track, else a full DVD frame of the right height.
        let (canvas_width, canvas_height) = header
            .size
            .or_else(|| {
                track_size.and_then(|(w, h)| Some((u16::try_from(w).ok()?, u16::try_from(h).ok()?)))
            })
            .unwrap_or_else(|| {
                let bottom = u32::from(picture.y) + u32::from(picture.height);
                (720, if bottom > 480 { 576 } else { 480 })
            });
        // A picture that a wrong size line would push off the canvas grows the canvas.
        let canvas_width = canvas_width.max(picture.x.saturating_add(picture.width));
        let canvas_height = canvas_height.max(picture.y.saturating_add(picture.height));
        cues.push(BitmapSubtitleCue {
            start_ms,
            end_ms,
            canvas_width,
            canvas_height,
            x: picture.x,
            y: picture.y,
            width: picture.width,
            height: picture.height,
            png_base64: BASE64_STANDARD.encode(&png),
        });
    }
    cues
}

/// How far before a requested window PGS blocks are read to rebuild palettes and objects.
const PGS_LOOKBACK_MS: u64 = 60_000;
/// Longest a VobSub picture stays on screen when its packet gives no end.
const BITMAP_MAX_CUE_MS: u64 = 60_000;
/// How far after a requested window bitmap subtitle blocks are read to find when the last cue clears.
const BITMAP_LOOKAHEAD_MS: u64 = 60_000;
/// Largest PGS object accepted (UHD Blu-ray graphics plane, 3840 x 2160).
const PGS_MAX_OBJECT_PIXELS: usize = 3840 * 2160;
/// Total decoded pixels one request may produce, bounding memory and CPU per window.
const BITMAP_MAX_DECODED_PIXELS_PER_REQUEST: usize = 64 * 1024 * 1024;

fn ns_to_90khz(ns: u64) -> u64 {
    ((u128::from(ns) * 90_000) / 1_000_000_000) as u64
}

fn read_pgs_blocks(
    path: &Path,
    ordinal: usize,
    start_ms: u64,
    end_ms: u64,
) -> CaramelResult<Option<Vec<SparseBlock>>> {
    if looks_like_mp4(path) || looks_like_ts(path) {
        return Ok(None);
    }
    let index = MkvIndex::open_for_subtitle_track(path, ordinal)?;
    let Some(track) = index
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Subtitle)
        .nth(ordinal)
    else {
        return Ok(None);
    };
    if track.codec_id.trim_end_matches('\0') != "S_HDMV/PGS" {
        return Ok(None);
    }

    let mut reader = mkv_subtitle_reader(&index, track.track_number, path)?;
    let blocks = index.read_sparse_blocks(&mut reader, track.track_number, start_ms, end_ms)?;
    Ok(Some(blocks))
}

/// A complete PGS object, kept RLE-encoded until a cue in the window actually needs it.
#[derive(Debug, Clone)]
struct PgsObject {
    width: u16,
    height: u16,
    rle_data: Vec<u8>,
}

/// Decodes an object's RLE bitmap, refusing sizes no Blu-ray produces (a file-declared
/// size is allocated up front by `decode_rle`) and charging the request's pixel budget.
fn decode_pgs_object(obj: &PgsObject, budget: &mut usize) -> Option<Vec<u8>> {
    let pixels = usize::from(obj.width) * usize::from(obj.height);
    if pixels == 0 || pixels > PGS_MAX_OBJECT_PIXELS || pixels > *budget {
        return None;
    }
    *budget -= pixels;
    decode_rle(&obj.rle_data, obj.width, obj.height)
}

#[derive(Debug, Default)]
struct PartialPgsObject {
    width: u16,
    height: u16,
    rle_data: Vec<u8>,
}

/// Decodes a sequence of assembled PGS [`DisplaySet`]s into timed RGBA PNG bitmap cues.
pub fn decode_pgs_display_sets(display_sets: &[DisplaySet]) -> Vec<BitmapSubtitleCue> {
    decode_pgs_display_sets_in_window(display_sets, 0, u64::MAX)
}

/// Like [`decode_pgs_display_sets`], but only builds (PNG-encodes) the cues overlapping
/// `[window_start_ms, window_end_ms)`. Earlier display sets still update palettes and objects.
fn decode_pgs_display_sets_in_window(
    display_sets: &[DisplaySet],
    window_start_ms: u64,
    window_end_ms: u64,
) -> Vec<BitmapSubtitleCue> {
    let mut palettes: HashMap<u8, [[u8; 4]; 256]> = HashMap::new();
    let mut objects: HashMap<u16, PgsObject> = HashMap::new();
    let mut pixel_budget = BITMAP_MAX_DECODED_PIXELS_PER_REQUEST;
    let mut partial_objects: HashMap<u16, PartialPgsObject> = HashMap::new();

    let mut cues: Vec<BitmapSubtitleCue> = Vec::new();
    let mut open_indices: Vec<usize> = Vec::new();

    for (ds_idx, ds) in display_sets.iter().enumerate() {
        let start_ms = ds.pts_ms.round().max(0.0) as u64;
        // A cue stays up until the next display set (or DEFAULT_CUE_MS for the last one).
        let visible_until = display_sets
            .get(ds_idx + 1)
            .map_or(start_ms.saturating_add(DEFAULT_CUE_MS), |next| {
                (next.pts_ms.round().max(0.0) as u64).max(start_ms.saturating_add(1))
            });
        let in_window = visible_until > window_start_ms && start_ms < window_end_ms;

        // Every new display set closes the previous display set's visible cues.
        for idx in open_indices.drain(..) {
            let cue = &mut cues[idx];
            cue.end_ms = start_ms.max(cue.start_ms.saturating_add(1));
        }

        let mut pcs: Option<PcsData> = None;
        for seg in &ds.segments {
            if seg.segment_type == SegmentType::PresentationComposition {
                pcs = PcsData::parse(&seg.payload);
                break;
            }
        }
        let Some(pcs) = pcs else {
            continue;
        };

        if pcs.composition_state == CompositionState::EpochStart {
            palettes.clear();
            objects.clear();
            partial_objects.clear();
        }

        let is_hd = pcs.video_height >= 720;

        for seg in &ds.segments {
            match seg.segment_type {
                SegmentType::PaletteDefinition => {
                    if let Some(pds) = PdsData::parse(&seg.payload) {
                        let table = palettes.entry(pds.id).or_insert([[0u8; 4]; 256]);
                        for entry in &pds.entries {
                            table[usize::from(entry.id)] = ycbcr_to_rgba(
                                entry.luminance,
                                entry.cb,
                                entry.cr,
                                entry.alpha,
                                is_hd,
                            );
                        }
                    }
                }
                SegmentType::ObjectDefinition => {
                    if let Some(ods) = OdsData::parse(&seg.payload) {
                        match ods.sequence {
                            SequenceFlag::Complete => {
                                if let (Some(w), Some(h)) = (ods.width, ods.height) {
                                    objects.insert(
                                        ods.id,
                                        PgsObject {
                                            width: w,
                                            height: h,
                                            rle_data: ods.rle_data,
                                        },
                                    );
                                }
                                partial_objects.remove(&ods.id);
                            }
                            SequenceFlag::First => {
                                if let (Some(w), Some(h)) = (ods.width, ods.height) {
                                    partial_objects.insert(
                                        ods.id,
                                        PartialPgsObject {
                                            width: w,
                                            height: h,
                                            rle_data: ods.rle_data,
                                        },
                                    );
                                }
                            }
                            SequenceFlag::Continuation => {
                                if let Some(part) = partial_objects.get_mut(&ods.id) {
                                    part.rle_data.extend_from_slice(&ods.rle_data);
                                }
                            }
                            SequenceFlag::Last => {
                                if let Some(mut part) = partial_objects.remove(&ods.id) {
                                    part.rle_data.extend_from_slice(&ods.rle_data);
                                    objects.insert(
                                        ods.id,
                                        PgsObject {
                                            width: part.width,
                                            height: part.height,
                                            rle_data: part.rle_data,
                                        },
                                    );
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        if pcs.objects.is_empty() || !in_window {
            continue;
        }
        let Some(palette) = palettes.get(&pcs.palette_id) else {
            continue;
        };

        for comp in &pcs.objects {
            let Some(obj) = objects.get(&comp.object_id) else {
                continue;
            };
            let (crop_x, crop_y, out_w, out_h) = match &comp.crop {
                Some(crop) => {
                    let cx = crop.x.min(obj.width);
                    let cy = crop.y.min(obj.height);
                    let cw = crop.width.min(obj.width.saturating_sub(cx));
                    let ch = crop.height.min(obj.height.saturating_sub(cy));
                    (cx, cy, cw, ch)
                }
                None => (0, 0, obj.width, obj.height),
            };
            if out_w == 0 || out_h == 0 {
                continue;
            }

            // Decode first: it refuses an object over the per-object and per-request pixel
            // limits. The crop never exceeds the object, so the buffer reserved after it is
            // bounded too (a file may declare 65535 x 65535, about 16 GiB of RGBA).
            let Some(obj_pixels) = decode_pgs_object(obj, &mut pixel_budget) else {
                continue;
            };
            let mut rgba = Vec::with_capacity(usize::from(out_w) * usize::from(out_h) * 4);
            let stride = usize::from(obj.width);
            for row in usize::from(crop_y)..usize::from(crop_y) + usize::from(out_h) {
                let row_start = row * stride + usize::from(crop_x);
                for col in 0..usize::from(out_w) {
                    let pal_idx = obj_pixels.get(row_start + col).copied().unwrap_or(0);
                    rgba.extend_from_slice(&palette[usize::from(pal_idx)]);
                }
            }

            let Some(png_bytes) = encode_rgba_png(&rgba, u32::from(out_w), u32::from(out_h)) else {
                continue;
            };

            let cue_idx = cues.len();
            cues.push(BitmapSubtitleCue {
                start_ms,
                end_ms: start_ms.saturating_add(DEFAULT_CUE_MS),
                canvas_width: pcs.video_width,
                canvas_height: pcs.video_height,
                x: comp.x,
                y: comp.y,
                width: out_w,
                height: out_h,
                png_base64: BASE64_STANDARD.encode(&png_bytes),
            });
            open_indices.push(cue_idx);
        }
    }

    cues
}

pub(crate) fn ycbcr_to_rgba(y: u8, cb: u8, cr: u8, alpha: u8, is_hd: bool) -> [u8; 4] {
    let yf = (f64::from(y) - 16.0) * (255.0 / 219.0);
    let cbf = (f64::from(cb) - 128.0) * (255.0 / 224.0);
    let crf = (f64::from(cr) - 128.0) * (255.0 / 224.0);

    let (r, g, b) = if is_hd {
        // BT.709 (Blu-ray HD)
        (
            yf + 1.5748 * crf,
            yf - 0.187_324 * cbf - 0.468_124 * crf,
            yf + 1.8556 * cbf,
        )
    } else {
        // BT.601 (SD)
        (
            yf + 1.402 * crf,
            yf - 0.344_136 * cbf - 0.714_136 * crf,
            yf + 1.772 * cbf,
        )
    };

    [
        r.clamp(0.0, 255.0).round() as u8,
        g.clamp(0.0, 255.0).round() as u8,
        b.clamp(0.0, 255.0).round() as u8,
        alpha,
    ]
}

pub(crate) fn encode_rgba_png(rgba: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let encoder = PngEncoder::new(&mut out);
    encoder
        .write_image(rgba, width, height, ExtendedColorType::Rgba8)
        .ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout_named(name_len: usize, fonts: usize) -> FontLayout {
        std::sync::Arc::new(
            (0..fonts)
                .map(|index| LocatedFont {
                    meta: EmbeddedFont {
                        index,
                        filename: "n".repeat(name_len),
                        mime_type: "font/ttf".into(),
                        family: None,
                        subfamily: None,
                        weight: None,
                        is_italic: None,
                    },
                    data_offset: 0,
                    data_len: 0,
                })
                .collect(),
        )
    }

    fn key(name: &str) -> FontLayoutKey {
        FontLayoutKey {
            path: name.into(),
            size: 1,
            modified: None,
        }
    }

    #[test]
    fn the_font_layout_cache_is_bounded_in_bytes() {
        let mut cache = FontLayoutCache::new();
        // 512 attachments with 64 KiB names: 32 MiB for one file. Only where its fonts
        // are is kept, so serving them one by one does not read every font again (CAR-373).
        cache.insert(key("huge.mkv"), &layout_named(64 * 1024, 512));
        match cache.get(&key("huge.mkv")) {
            Some(KnownFonts::Spots(spots)) => assert_eq!(spots.len(), 512),
            other => panic!("expected the font positions, got {other:?}"),
        }
        assert!(cache.bytes < 16 * 1024, "{}", cache.bytes);

        // Layouts of 300 KiB each: only three fit in 1 MiB, the oldest goes first.
        for name in ["a.mkv", "b.mkv", "c.mkv", "d.mkv"] {
            cache.insert(key(name), &layout_named(3 * 1024, 100));
        }
        assert!(cache.get(&key("a.mkv")).is_none());
        for name in ["b.mkv", "c.mkv", "d.mkv"] {
            assert!(cache.get(&key(name)).is_some(), "{name}");
        }
        assert!(cache.bytes <= FONT_LAYOUTS_MAX_BYTES);
        let counted: usize = cache.entries.iter().map(|(_, _, s)| s).sum();
        assert_eq!(cache.bytes, counted);
    }

    #[test]
    fn the_font_layout_cache_keeps_eight_small_files_and_one_version_per_path() {
        let mut cache = FontLayoutCache::new();
        for i in 0..10 {
            cache.insert(key(&format!("{i}.mkv")), &layout_named(8, 3));
        }
        assert_eq!(cache.entries.len(), FONT_LAYOUTS_KEPT);
        assert!(cache.get(&key("1.mkv")).is_none());
        assert!(cache.get(&key("9.mkv")).is_some());

        let newer = FontLayoutKey {
            size: 2,
            ..key("9.mkv")
        };
        cache.insert(newer.clone(), &layout_named(8, 1));
        assert!(cache.get(&key("9.mkv")).is_none());
        assert!(matches!(cache.get(&newer), Some(KnownFonts::Whole(l)) if l.len() == 1));
        let counted: usize = cache.entries.iter().map(|(_, _, s)| s).sum();
        assert_eq!(cache.bytes, counted);
    }

    // Windows refuses to replace a file that is open.
    #[cfg(unix)]
    #[test]
    fn the_layout_key_comes_from_the_opened_file_not_the_path() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("film.mkv");
        std::fs::write(&path, b"first film").expect("write");
        let file = File::open(&path).expect("open");
        // Another film lands at the same path after the open.
        let other = dir.path().join("other.mkv");
        std::fs::write(&other, b"a longer second film").expect("write");
        std::fs::rename(&other, &path).expect("rename");

        // Not an MKV: the layout is empty, but it is the first file's size that is cached.
        assert!(font_layout(&path, &file).expect("layout").is_empty());
        let first = FontLayoutKey {
            path,
            size: 10,
            modified: file.metadata().expect("meta").modified().ok(),
        };
        assert!(FONT_LAYOUTS.lock().expect("lock").get(&first).is_some());
    }

    #[test]
    fn a_cue_full_of_unclosed_brackets_is_escaped_in_one_pass() {
        // A million `<` with no `>`: minutes when each one searches the rest of the cue.
        let cue = "<a".repeat(500_000);
        assert_eq!(sanitize(&cue, false), "&lt;a".repeat(500_000));
    }

    #[test]
    fn only_a_tag_of_plausible_length_is_dropped() {
        assert_eq!(sanitize("<font color=\"#fff\">Oui</font>", false), "Oui");
        let long = format!("<font {}>Oui", "x".repeat(MAX_DROPPED_TAG_BYTES));
        assert!(sanitize(&long, false).starts_with("&lt;font "));
        assert_eq!(
            sanitize("<font\ncolor>Oui", false),
            "&lt;font\ncolor&gt;Oui"
        );
    }

    #[test]
    fn decodes_tx3g_and_skips_gaps() {
        let mut sample = vec![0, 5];
        sample.extend_from_slice(b"Hello");
        sample.extend_from_slice(&[0, 0, 0, 8, b's', b't', b'y', b'l']); // trailing style box
        assert_eq!(
            decode_text(TextFormat::Tx3g, &sample).as_deref(),
            Some("Hello")
        );
        assert_eq!(decode_text(TextFormat::Tx3g, &[0, 0]), None);
    }

    #[test]
    fn cleans_srt_and_ass() {
        assert_eq!(
            decode_text(
                TextFormat::Srt,
                b"<font color=\"#fff\"><i>Oui</i></font> & non\r\n<3"
            )
            .as_deref(),
            Some("<i>Oui</i> &amp; non\n&lt;3")
        );
        assert_eq!(
            decode_text(
                TextFormat::Ass,
                b"0,0,Default,,0,0,0,,{\\an8}Line one\\N{\\i1}two{\\i0}"
            )
            .as_deref(),
            Some("Line one\n<i>two</i>")
        );
    }

    #[test]
    fn reads_wvtt_payloads() {
        let payl = [&[0, 0, 0, 11][..], b"payl", b"Hi!"].concat();
        let vttc = [&(8 + payl.len() as u32).to_be_bytes()[..], b"vttc", &payl].concat();
        assert_eq!(decode_text(TextFormat::Wvtt, &vttc).as_deref(), Some("Hi!"));
        assert_eq!(
            decode_text(TextFormat::Wvtt, &[0, 0, 0, 8, b'v', b't', b't', b'e']),
            None
        );
    }

    #[test]
    fn parses_srt_file_with_windows_1252_text() {
        let srt = b"1\r\n00:00:01,500 --> 00:00:03,000\r\n<i>D\xe9j\xe0</i> vu\r\n\r\n2\r\n00:01:02,000 --> 00:01:04,250\r\nLine one\r\nline two\r\n";
        let cues = parse_srt_or_vtt(&decode_subtitle_file(srt));
        assert_eq!(
            cues,
            vec![
                SubtitleCue {
                    start_ms: 1_500,
                    end_ms: 3_000,
                    text: "<i>Déjà</i> vu".into()
                },
                SubtitleCue {
                    start_ms: 62_000,
                    end_ms: 64_250,
                    text: "Line one\nline two".into()
                },
            ]
        );
    }

    #[test]
    fn parses_srt_without_blank_lines_and_rejects_huge_times() {
        let srt = "1\n00:00:01,000 --> 00:00:02,000\nA\n2\n00:00:03,000 --> 00:00:04,000\nB\n  \n3\n99999999999999999:00:00,000 --> 99999999999999999:00:01,000\nC\n";
        let cues = parse_srt_or_vtt(srt);
        assert_eq!(
            cues.iter()
                .map(|c| (c.start_ms, c.text.as_str()))
                .collect::<Vec<_>>(),
            vec![(1_000, "A"), (3_000, "B")]
        );
    }

    #[test]
    fn parses_webvtt_file() {
        let vtt =
            "\u{feff}WEBVTT\n\nNOTE hello\n\nintro\n00:05.000 --> 00:06.500 line:90%\nHi & bye\n";
        let cues = parse_srt_or_vtt(&decode_subtitle_file(vtt.as_bytes()));
        assert_eq!(
            cues,
            vec![SubtitleCue {
                start_ms: 5_000,
                end_ms: 6_500,
                text: "Hi &amp; bye".into()
            }]
        );
    }

    #[test]
    fn webvtt_character_references_are_decoded_once() {
        let vtt = "WEBVTT\n\n00:01.000 --> 00:02.000\nTom &amp; Jerry &lt;i&gt; &#38; &#x3C;b> <i>x</i> &bogus; & y\n";
        let cues = parse_srt_or_vtt(vtt);
        assert_eq!(
            cues[0].text,
            "Tom &amp; Jerry &lt;i&gt; &amp; &lt;b&gt; <i>x</i> &amp;bogus; &amp; y"
        );
        let odd = parse_srt_or_vtt("WEBVTT\n\n00:01.000 --> 00:02.000\na&#0;b &#+38;\n");
        assert_eq!(odd[0].text, "a&amp;#0;b &amp;#+38;");
        assert_eq!(
            cue_text_without_references(&cues[0].text),
            "Tom & Jerry <i> & <b> <i>x</i> &bogus; & y"
        );
        // SRT has no character references: `&amp;` there is literal text.
        let srt = "1\n00:00:01,000 --> 00:00:02,000\nTom &amp; Jerry\n";
        assert_eq!(parse_srt_or_vtt(srt)[0].text, "Tom &amp;amp; Jerry");
        // Private-use characters written in the file stay as they are.
        let private = "a \u{f8f0} \u{f8f1} b";
        let srt = format!("1\n00:00:01,000 --> 00:00:02,000\n{private}\n");
        assert_eq!(parse_srt_or_vtt(&srt)[0].text, private);
        let vtt = format!("WEBVTT\n\n00:01.000 --> 00:02.000\n{private} &lt;\n");
        assert_eq!(parse_srt_or_vtt(&vtt)[0].text, format!("{private} &lt;"));
        // A cue full of lone `&` is read in one pass.
        let many = "&".repeat(1 << 20);
        let vtt = format!("WEBVTT\n\n00:01.000 --> 00:02.000\n{many}\n");
        assert_eq!(parse_srt_or_vtt(&vtt)[0].text, "&amp;".repeat(1 << 20));
    }

    #[test]
    fn reads_external_file_window() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Movie.en.srt");
        std::fs::write(
            &path,
            "1\n00:00:01,000 --> 00:00:02,000\nA\n\n2\n00:02:01,000 --> 00:02:02,000\nB\n",
        )
        .unwrap();
        let cues = read_external_subtitle_cues(&path, 120_000, 240_000)
            .unwrap()
            .unwrap();
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].text, "B");
        let other = dir.path().join("Movie.sub");
        std::fs::write(&other, "x").unwrap();
        assert_eq!(read_external_subtitle_cues(&other, 0, 1).unwrap(), None);
    }

    const ASS_SCRIPT: &str = "[Script Info]\r\nScriptType: v4.00+\r\n\r\n[V4+ Styles]\r\n\
        Format: Name, Fontname\r\nStyle: Default,Arial\r\n\r\n[Events]\r\n\
        Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\r\n\
        Comment: 0,0:00:00.00,0:00:01.00,Default,,0,0,0,,not shown\r\n\
        Dialogue: 0,0:02:01.50,0:02:03.00,Default,,0,0,0,,{\\an8}Later, {\\i1}much{\\i0} later\r\n\
        Dialogue: 0,0:00:01.00,0:00:02.25,Default,,0,0,0,,Hello,\\Nworld\r\n";

    #[test]
    fn an_ass_file_next_to_the_film_gives_text_cues_and_its_whole_script() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Movie.fr.ass");
        std::fs::write(&path, ASS_SCRIPT).unwrap();

        let cues = read_external_subtitle_cues(&path, 0, u64::MAX)
            .unwrap()
            .unwrap();
        assert_eq!(
            cues,
            vec![
                SubtitleCue {
                    start_ms: 1_000,
                    end_ms: 2_250,
                    text: "Hello,\nworld".into()
                },
                SubtitleCue {
                    start_ms: 121_500,
                    end_ms: 123_000,
                    text: "Later, <i>much</i> later".into()
                },
            ],
            "sorted, commas in the text kept, tags dropped but italics"
        );
        let window = read_external_subtitle_cues(&path, 120_000, 240_000)
            .unwrap()
            .unwrap();
        assert_eq!(window.len(), 1);

        assert_eq!(
            read_external_ass_script(&path).unwrap().as_deref(),
            Some(ASS_SCRIPT)
        );
        let srt = dir.path().join("Movie.srt");
        std::fs::write(&srt, "1\n00:00:01,000 --> 00:00:02,000\nA\n").unwrap();
        assert_eq!(read_external_ass_script(&srt).unwrap(), None);
    }

    #[test]
    fn an_ssa_file_with_its_own_field_order_and_a_legacy_encoding_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Movie.SSA");
        // SSA v4 names Marked first; Windows-1252 "é" (0xE9).
        let mut bytes = b"[Events]\nFormat: Marked, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: Marked=0,0:00:05.00,0:00:06.00,Default,,0,0,0,,Caf".to_vec();
        bytes.push(0xE9);
        bytes.push(b'\n');
        std::fs::write(&path, bytes).unwrap();
        let cues = read_external_subtitle_cues(&path, 0, u64::MAX)
            .unwrap()
            .unwrap();
        assert_eq!(cues.len(), 1);
        assert_eq!((cues[0].start_ms, cues[0].end_ms), (5_000, 6_000));
        assert_eq!(cues[0].text, "Café");
        assert!(
            read_external_ass_script(&path)
                .unwrap()
                .unwrap()
                .contains("Café")
        );
    }

    /// A one-line DVD subpicture: 4×2 white pixels at (10, 500), stopping `stop_ticks` later.
    fn vobsub_packet(stop_ticks: Option<u16>) -> Vec<u8> {
        // x 10..=13, y 500..=501.
        vobsub_packet_with_area(stop_ticks, [0x00, 0xa0, 0x0d, 0x1f, 0x41, 0xf5])
    }

    fn vobsub_packet_with_area(stop_ticks: Option<u16>, area: [u8; 6]) -> Vec<u8> {
        // Each line: one run to the end of the line in pixel value 1 (4 nibbles: 0 0 0 1).
        let mut out = vec![0, 0, 0, 0, 0x00, 0x01, 0x00, 0x01];
        let control_at = out.len() as u16;
        let next_at = control_at + 4 + 1 + 3 + 3 + 7 + 5 + 1;
        let mut ctrl = vec![0, 0];
        let last = if stop_ticks.is_some() {
            next_at
        } else {
            control_at
        };
        ctrl.extend_from_slice(&last.to_be_bytes());
        ctrl.extend_from_slice(&[0x01, 0x03, 0x00, 0x10, 0x04, 0x00, 0xf0]);
        ctrl.push(0x05);
        ctrl.extend_from_slice(&area);
        ctrl.extend_from_slice(&[0x06, 0x00, 0x04, 0x00, 0x06, 0xff]);
        if let Some(stop) = stop_ticks {
            ctrl.extend_from_slice(&stop.to_be_bytes());
            ctrl.extend_from_slice(&next_at.to_be_bytes());
            ctrl.extend_from_slice(&[0x02, 0xff]);
        }
        out[2..4].copy_from_slice(&control_at.to_be_bytes());
        out.extend_from_slice(&ctrl);
        let size = out.len() as u16;
        out[..2].copy_from_slice(&size.to_be_bytes());
        out
    }

    #[test]
    fn vobsub_packets_become_timed_bitmap_cues_in_their_window() {
        let header = vobsub::parse_idx_header(b"palette: 000000, ffffff\n");
        let blocks: Vec<SparseBlock> = vec![
            // 1 s, stops after 90 ticks (1 024 ms).
            (1_000_000_000, None, vobsub_packet(Some(90))),
            // 10 s, no stop: ends when the next packet starts.
            (10_000_000_000, None, vobsub_packet(None)),
            (12_000_000_000, Some(500_000_000), vobsub_packet(None)),
            // 20 s, stops after 10 s: the next packet takes its place before that.
            (20_000_000_000, None, vobsub_packet(Some(879))),
            (23_000_000_000, None, vobsub_packet(Some(90))),
            // Outside the window.
            (200_000_000_000, None, vobsub_packet(Some(90))),
        ];
        let cues = decode_vobsub_blocks(&blocks, &header, None, 0, 120_000);
        let times: Vec<(u64, u64)> = cues.iter().map(|c| (c.start_ms, c.end_ms)).collect();
        assert_eq!(
            times,
            vec![
                (1_000, 2_024),
                (10_000, 12_000),
                (12_000, 12_500),
                (20_000, 23_000),
                (23_000, 24_024)
            ]
        );
        let cue = &cues[0];
        assert_eq!((cue.x, cue.y, cue.width, cue.height), (10, 500, 4, 2));
        assert_eq!(
            (cue.canvas_width, cue.canvas_height),
            (720, 576),
            "no size line: a PAL frame since the picture sits below line 480"
        );
        let png = BASE64_STANDARD.decode(&cue.png_base64).unwrap();
        let img = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!(img.get_pixel(0, 0).0, [255, 255, 255, 255]);

        // A window that starts during the second cue still shows it.
        let later = decode_vobsub_blocks(&blocks, &header, None, 11_000, 120_000);
        assert_eq!(later[0].start_ms, 10_000);
        let with_size = vobsub::parse_idx_header(b"size: 704x576\npalette: 000000, ffffff\n");
        let cues = decode_vobsub_blocks(&blocks, &with_size, None, 0, 5_000);
        assert_eq!((cues[0].canvas_width, cues[0].canvas_height), (704, 576));
        // A size line too small for the picture (it ends at 14 x 502) never cuts it off.
        let too_small = vobsub::parse_idx_header(b"size: 320x240\npalette: 000000, ffffff\n");
        let cues = decode_vobsub_blocks(&blocks, &too_small, None, 0, 5_000);
        assert_eq!((cues[0].canvas_width, cues[0].canvas_height), (320, 502));
    }

    #[test]
    fn vobsub_packets_outside_the_window_or_past_the_budget_are_never_decoded() {
        let header = vobsub::parse_idx_header(b"palette: 000000, ffffff\n");
        // Full-HD pictures (x 0..=1919, y 0..=1079, about 2 Mpx each), one a second: the
        // 64 Mi pixel budget holds 32 of them.
        let full_frame = vobsub_packet_with_area(None, [0x00, 0x07, 0x7f, 0x00, 0x04, 0x37]);
        let blocks: Vec<SparseBlock> = (0..40u64)
            .map(|i| (i * 1_000_000_000, None, full_frame.clone()))
            .collect();

        vobsub::reset_decode_count();
        let cues = decode_vobsub_blocks(&blocks, &header, None, 0, 120_000);
        assert_eq!(cues.len(), 32, "the budget stops the request");
        assert_eq!(
            vobsub::decode_count(),
            32,
            "packets past the budget are not decoded"
        );

        // A window late in the track: the earlier packets (read as lookback) end before it.
        vobsub::reset_decode_count();
        let cues = decode_vobsub_blocks(&blocks, &header, None, 35_000, 120_000);
        assert_eq!(cues.len(), 5);
        assert_eq!(cues[0].start_ms, 35_000);
        assert_eq!(
            vobsub::decode_count(),
            5,
            "lookback packets are not decoded"
        );
    }
}
