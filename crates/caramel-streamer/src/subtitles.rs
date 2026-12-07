//! Text subtitles read straight from the container, for the web player.
//!
//! Supports MP4 `tx3g` (mov_text) and `wvtt`, and Matroska `S_TEXT/UTF8` (SRT), `S_TEXT/ASS`,
//! `S_TEXT/SSA`, `S_TEXT/WEBVTT` and `S_TEXT/ASCII`. Image subtitles (PGS, VobSub, DVB) are
//! not text and return `None`. Cue text is reduced to WebVTT-safe markup: `<i>`, `<b>` and
//! `<u>` are kept, anything else is escaped.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use caramel_core::{CaramelResult, TrackKind};

use crate::remux::mkv_reader::MkvIndex;
use crate::remux::mp4_reader::{looks_like_mp4, read_subtitle_samples};

/// How long a cue stays up when the container gives no duration.
const DEFAULT_CUE_MS: u64 = 4_000;

/// Read buffer for Matroska subtitle block scanning (256 KiB cuts HDD syscalls on 4K remuxes).
const MKV_SUBTITLE_READ_BUF_BYTES: usize = 256 * 1024;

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
        let index = MkvIndex::open(path)?;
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
            _ => return Ok(None),
        };
        let file = File::open(path)?;
        let mut reader = BufReader::with_capacity(MKV_SUBTITLE_READ_BUF_BYTES, file);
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

/// Decodes one sample to WebVTT-safe cue text; `None` for an empty (gap) sample.
fn decode_text(format: TextFormat, data: &[u8]) -> Option<String> {
    let raw = match format {
        TextFormat::Tx3g => {
            let len = usize::from(u16::from_be_bytes([*data.first()?, *data.get(1)?]));
            decode_utf(data.get(2..2 + len)?)
        }
        TextFormat::Wvtt => wvtt_payload(data)?,
        TextFormat::Srt | TextFormat::WebVtt => decode_utf(data),
        TextFormat::Ass => ass_text(&decode_utf(data)),
    };
    let text = sanitize(&raw.replace("\r\n", "\n").replace('\r', "\n"));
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
    let text = event.splitn(9, ',').nth(8).unwrap_or(event);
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

/// Keeps `<i>`, `<b>`, `<u>` (and their closing tags); escapes every other `<`, `>` and `&`.
fn sanitize(text: &str) -> String {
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
            if let Some(end) = rest.find('>')
                && !rest[..end].contains('\n')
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
            out.push_str("&amp;");
        } else {
            out.push(ch);
        }
        rest = &rest[ch.len_utf8()..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
