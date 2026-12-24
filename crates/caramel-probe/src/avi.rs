//! AVI files (`CAR-105`): the DivX and Xvid films of the 2000s, `.avi` or `.divx`.
//!
//! An AVI is a RIFF file: chunks of a four-letter name, a 32-bit size and that many bytes,
//! some of them (`LIST`) holding other chunks. The headers come first (`avih`, then `strh` and
//! `strf` for each stream), followed by the pictures and the sound in a `movi` list, then an
//! index (`idx1`). A file over 1 GiB (OpenDML) goes on in further `RIFF` parts, and gives its
//! whole length in `dmlh`.
//!
//! The probe reads the headers and the names of the first chunks of `movi`, where the first
//! sound frame tells the real channel count. It never reads an index, so a missing or wrong
//! one changes nothing. The sizes of the lists do not guide it either: the walk enters them
//! and goes on to the next chunk, wherever they claim to end. Only the size of `movi` counts,
//! to tell how much of a cut file is there.

use std::io::{Read, Seek, SeekFrom};

use caramel_core::{CaramelError, CaramelResult, TrackKind, utf8_or_windows_1252};

use crate::ts::read_full;
use crate::{ProbeResult, ProbedTrack, classify_hdr, compute_bitrate_bps, es, normalize_title};

/// Most chunks looked at in the headers.
const MAX_HEADER_CHUNKS: usize = 4096;
/// Most streams kept: the name of a `movi` chunk starts with a stream number on two digits.
const MAX_STREAMS: usize = 100;
/// Most bytes read from one header chunk (`strf` is 40 bytes plus the codec's settings).
const MAX_HEADER_READ: u64 = 1024;
/// Most chunks of `movi` looked at for the first frame of every sound track.
const SOUND_CHUNKS: usize = 512;
/// Most chunks of `movi` counted to estimate a length the headers do not give.
const LENGTH_CHUNKS: usize = 4096;
/// First bytes of a sound chunk kept to find a frame header.
const SOUND_KEEP: u64 = 4096;
/// A header that gives a longer film than this is damaged.
const MAX_SECONDS: f64 = 7.0 * 86_400.0;

/// The format number of Dolby Digital, also used for Dolby Digital Plus: the first frame tells
/// which one it is.
const TAG_AC3: u16 = 0x2000;
/// Start of the GUIDs that stand for the two in an extended header.
const DOLBY_AC3_GUID: [u8; 4] = [0x2C, 0x80, 0x6D, 0xE0];
const DOLBY_EAC3_GUID: [u8; 4] = [0xAF, 0x87, 0xFB, 0xA7];

/// Whether a file starts like an AVI: `RIFF`, a size, then `AVI ` (the other RIFF files are
/// WAV sound, WebP pictures…).
pub(crate) fn detect(head: &[u8]) -> bool {
    head.starts_with(b"RIFF") && head.get(8..12) == Some(b"AVI ")
}

/// One stream, from its `strh`, `strf` and `strn` chunks.
#[derive(Debug, Default)]
struct Stream {
    /// `vids`, `auds`, `txts`…
    kind: [u8; 4],
    /// Units per second are `rate / scale`: pictures for video, blocks for sound.
    scale: u32,
    rate: u32,
    /// Length in those units.
    length: u32,
    /// The codec's own header: `BITMAPINFOHEADER` or `WAVEFORMATEX`, `DVINFO` for `iavs`.
    format: Vec<u8>,
    title: Option<String>,
    /// First bytes of the first sound chunk.
    first_frame: Vec<u8>,
}

/// What the header chunks say.
#[derive(Debug, Default)]
struct Headers {
    streams: Vec<Stream>,
    micros_per_frame: u32,
    /// Pictures in the first `RIFF` part.
    first_part_frames: u32,
    width: u32,
    height: u32,
    /// Pictures in the whole file, from the OpenDML header.
    all_frames: u32,
    /// Where the chunks of `movi` start, and the size the list gives itself.
    movi: Option<(u64, u32)>,
}

/// A chunk's name, its size and where its bytes start.
#[derive(Debug, Clone, Copy)]
struct Chunk {
    name: [u8; 4],
    size: u32,
    data: u64,
}

impl Chunk {
    /// The chunk at `at`; `None` at the end of the file or where no chunk name is.
    fn read<R: Read + Seek>(reader: &mut R, at: u64) -> CaramelResult<Option<Self>> {
        reader.seek(SeekFrom::Start(at))?;
        let mut head = [0_u8; 8];
        if read_full(reader, &mut head)? < head.len() {
            return Ok(None);
        }
        let [a, b, c, d, size @ ..] = head;
        let name = [a, b, c, d];
        Ok(name
            .iter()
            .all(|byte| byte.is_ascii_graphic() || *byte == b' ')
            .then_some(Self {
                name,
                size: u32::from_le_bytes(size),
                data: at.saturating_add(8),
            }))
    }

    /// Where the next chunk starts: they are aligned on two bytes.
    fn next(self) -> u64 {
        let size = u64::from(self.size);
        self.data.saturating_add(size + size % 2)
    }

    /// The first bytes of the chunk, at most `max`.
    fn head<R: Read + Seek>(self, reader: &mut R, max: u64) -> CaramelResult<Vec<u8>> {
        reader.seek(SeekFrom::Start(self.data))?;
        let mut out = Vec::new();
        reader
            .take(u64::from(self.size).min(max))
            .read_to_end(&mut out)?;
        Ok(out)
    }

    /// Whether the chunk holds other chunks after a four-letter type.
    fn is_list(self) -> bool {
        matches!(&self.name, b"LIST" | b"RIFF")
    }
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    data.get(at..)?
        .first_chunk()
        .map(|b| u16::from_le_bytes(*b))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    data.get(at..)?
        .first_chunk()
        .map(|b| u32::from_le_bytes(*b))
}

/// Probes an AVI file.
pub(crate) fn parse_avi<R: Read + Seek>(
    reader: &mut R,
    size_bytes: u64,
) -> CaramelResult<ProbeResult> {
    let mut headers = read_headers(reader)?;
    if headers.streams.is_empty() {
        return Err(CaramelError::Validation(
            "AVI file without a stream header".into(),
        ));
    }
    read_first_frames(reader, &mut headers)?;
    let duration_seconds = match headers.length(size_bytes) {
        Some(seconds) => Some(seconds),
        None => estimated_length(reader, &headers, size_bytes)?,
    };

    let mut tracks = Vec::new();
    let (mut first_video, mut first_audio) = (true, true);
    for (index, stream) in headers.streams.iter().enumerate() {
        let Some(mut track) = stream.track(&headers) else {
            continue;
        };
        // The number of the stream in the file, which is how the apps that open it name it.
        track.stream_index = i32::try_from(index).unwrap_or(i32::MAX);
        track.is_default = match track.kind {
            TrackKind::Video => std::mem::take(&mut first_video),
            TrackKind::Audio => std::mem::take(&mut first_audio),
            TrackKind::Subtitle => false,
        };
        tracks.push(track);
    }
    if tracks.is_empty() {
        return Err(CaramelError::Validation(
            "AVI file without a video or audio stream".into(),
        ));
    }
    Ok(ProbeResult {
        container: "avi".to_owned(),
        size_bytes,
        duration_seconds,
        bitrate_bps: compute_bitrate_bps(size_bytes, duration_seconds),
        tracks,
        cues: Vec::new(),
        chapters: Vec::new(),
    })
}

/// Reads the header chunks, up to the pictures and the sound.
fn read_headers<R: Read + Seek>(reader: &mut R) -> CaramelResult<Headers> {
    let mut headers = Headers::default();
    let mut at = 0;
    for _ in 0..MAX_HEADER_CHUNKS {
        let Some(chunk) = Chunk::read(reader, at)? else {
            break;
        };
        at = chunk.next();
        if chunk.is_list() {
            let inside = chunk.data.saturating_add(4);
            // Read whatever size the list gives itself: 0 in a capture never finished.
            let mut kind = [0_u8; 4];
            reader.seek(SeekFrom::Start(chunk.data))?;
            read_full(reader, &mut kind)?;
            match &kind {
                b"movi" => {
                    headers.movi = Some((inside, chunk.size));
                    break;
                }
                // Titles and software names.
                b"INFO" => {}
                _ => at = inside,
            }
            continue;
        }
        match &chunk.name {
            b"avih" => {
                let data = chunk.head(reader, MAX_HEADER_READ)?;
                let field = |at| u32_at(&data, at).unwrap_or(0);
                headers.micros_per_frame = field(0);
                headers.first_part_frames = field(16);
                headers.width = field(32);
                headers.height = field(36);
            }
            b"dmlh" => {
                let data = chunk.head(reader, 4)?;
                headers.all_frames = u32_at(&data, 0).unwrap_or(0);
            }
            b"strh" => {
                if headers.streams.len() >= MAX_STREAMS {
                    break;
                }
                let data = chunk.head(reader, MAX_HEADER_READ)?;
                let field = |at| u32_at(&data, at).unwrap_or(0);
                headers.streams.push(Stream {
                    kind: data.first_chunk().copied().unwrap_or_default(),
                    scale: field(20),
                    rate: field(24),
                    length: field(32),
                    ..Stream::default()
                });
            }
            b"strf" => {
                if let Some(stream) = headers.streams.last_mut() {
                    stream.format = chunk.head(reader, MAX_HEADER_READ)?;
                }
            }
            b"strn" => {
                if let Some(stream) = headers.streams.last_mut() {
                    let name = chunk.head(reader, MAX_HEADER_READ)?;
                    stream.title = normalize_title(&utf8_or_windows_1252(&name));
                }
            }
            _ => {}
        }
    }
    Ok(headers)
}

/// Goes over the chunks of `movi`, at most `max`, until `visit` returns `false`. Returns where
/// it stopped.
fn walk_movi<R: Read + Seek>(
    reader: &mut R,
    start: u64,
    max: usize,
    mut visit: impl FnMut(&mut R, Chunk) -> CaramelResult<bool>,
) -> CaramelResult<u64> {
    let mut at = start;
    for _ in 0..max {
        let Some(chunk) = Chunk::read(reader, at)? else {
            break;
        };
        // `rec ` groups, and the next parts of an OpenDML file.
        if chunk.is_list() {
            at = chunk.data.saturating_add(4);
            continue;
        }
        if !visit(reader, chunk)? {
            break;
        }
        at = chunk.next();
    }
    Ok(at)
}

/// The stream a `movi` chunk belongs to, from the two digits its name starts with.
fn stream_of(name: [u8; 4]) -> Option<usize> {
    let [tens, ones, ..] = name;
    let digit = |byte: u8| char::from(byte).to_digit(10);
    usize::try_from(digit(tens)? * 10 + digit(ones)?).ok()
}

/// Keeps the start of the first sound chunk of every track whose frames say more than its
/// header.
fn read_first_frames<R: Read + Seek>(reader: &mut R, headers: &mut Headers) -> CaramelResult<()> {
    let Some((start, _)) = headers.movi else {
        return Ok(());
    };
    let streams = &mut headers.streams;
    let mut missing = streams.iter().filter(|s| s.wants_first_frame()).count();
    if missing == 0 {
        return Ok(());
    }
    walk_movi(reader, start, SOUND_CHUNKS, |reader, chunk| {
        if let Some(stream) = stream_of(chunk.name).and_then(|i| streams.get_mut(i))
            && chunk.size > 0
            && stream.first_frame.is_empty()
            && stream.wants_first_frame()
        {
            stream.first_frame = chunk.head(reader, SOUND_KEEP)?;
            missing -= 1;
        }
        Ok(missing > 0)
    })?;
    Ok(())
}

/// A length for a file whose headers give none (a capture that was never finished), from the
/// share of the file its first pictures take: exact for a file read to its end, else as good
/// as its bit rate is steady.
fn estimated_length<R: Read + Seek>(
    reader: &mut R,
    headers: &Headers,
    size_bytes: u64,
) -> CaramelResult<Option<f64>> {
    let (Some((start, _)), Some((video, stream))) = (headers.movi, headers.video()) else {
        return Ok(None);
    };
    let Some(frame_seconds) = headers.seconds_per_unit(stream) else {
        return Ok(None);
    };
    let mut pictures = 0_u32;
    let end = walk_movi(reader, start, LENGTH_CHUNKS, |_, chunk| {
        if stream_of(chunk.name) == Some(video) {
            pictures += 1;
        }
        Ok(true)
    })?;
    let walked = end.min(size_bytes).saturating_sub(start);
    if walked == 0 {
        return Ok(None);
    }
    let share = size_bytes.saturating_sub(start) as f64 / walked as f64;
    Ok(plausible(f64::from(pictures) * share * frame_seconds))
}

/// A length a film can have.
fn plausible(seconds: f64) -> Option<f64> {
    (seconds > 0.0 && seconds <= MAX_SECONDS).then_some(seconds)
}

impl Headers {
    /// The first picture stream and its number.
    fn video(&self) -> Option<(usize, &Stream)> {
        self.streams
            .iter()
            .enumerate()
            .find(|(_, s)| s.track_kind() == Some(TrackKind::Video))
    }

    fn seconds_per_unit(&self, stream: &Stream) -> Option<f64> {
        if stream.scale > 0 && stream.rate > 0 {
            return Some(f64::from(stream.scale) / f64::from(stream.rate));
        }
        (stream.track_kind() == Some(TrackKind::Video) && self.micros_per_frame > 0)
            .then(|| f64::from(self.micros_per_frame) / 1e6)
    }

    /// The length the headers give: that of the picture, else of the longest sound track. The
    /// sound of a VBR MP3 is counted in frames or in bytes depending on the program that wrote
    /// the file, so it only counts when there is no picture.
    fn length(&self, size_bytes: u64) -> Option<f64> {
        let seconds = match self.video() {
            Some((_, stream)) => {
                // Some programs give the pictures of the first part only in the stream header.
                let frames = match stream.length.max(self.all_frames) {
                    0 => self.first_part_frames,
                    frames => frames,
                };
                f64::from(frames) * self.seconds_per_unit(stream)?
            }
            None => self
                .streams
                .iter()
                .filter(|s| s.track_kind() == Some(TrackKind::Audio))
                .filter_map(|s| Some(f64::from(s.length) * self.seconds_per_unit(s)?))
                .fold(0.0, f64::max),
        };
        plausible(seconds * self.share_in_file(size_bytes))
    }

    /// How much of the film a cut file still holds (an unfinished download): 1 for a whole
    /// file, and for one in several parts, whose total size nothing gives.
    fn share_in_file(&self, size_bytes: u64) -> f64 {
        let Some((start, size)) = self.movi else {
            return 1.0;
        };
        // The list's size counts its type, four bytes before `start`.
        let declared = u64::from(size).saturating_sub(4);
        let held = size_bytes.saturating_sub(start);
        // An unfinished capture may carry the largest size, signed or not.
        let placeholder = [i32::MAX.cast_unsigned(), u32::MAX]
            .iter()
            .any(|max| (max - 1024..=*max).contains(&size));
        let several_parts = self.all_frames > self.first_part_frames;
        if held >= declared || several_parts || placeholder {
            return 1.0;
        }
        held as f64 / declared as f64
    }
}

impl Stream {
    fn track_kind(&self) -> Option<TrackKind> {
        match &self.kind {
            // XSUB, the picture subtitles of DivX files, is stored as a video stream.
            b"vids" if self.fourcc() == Some(*b"DXSB") => None,
            b"vids" => Some(TrackKind::Video),
            _ if self.is_dv_with_sound() => Some(TrackKind::Video),
            b"auds" => Some(TrackKind::Audio),
            _ => None,
        }
    }

    /// DV video with its sound inside, as a camcorder capture may be saved ("type 1").
    fn is_dv_with_sound(&self) -> bool {
        &self.kind == b"iavs"
    }

    /// The `BITMAPINFOHEADER` of a picture stream; empty for DV with its sound, whose header
    /// says nothing of the size or the codec.
    fn picture_header(&self) -> &[u8] {
        if self.is_dv_with_sound() {
            &[]
        } else {
            &self.format
        }
    }

    /// `biCompression` of the picture header, in capitals.
    fn fourcc(&self) -> Option<[u8; 4]> {
        self.picture_header()
            .get(16..)?
            .first_chunk()
            .map(|letters: &[u8; 4]| letters.map(|b| b.to_ascii_uppercase()))
    }

    /// The sound format number. An extended header gives it at the start of a GUID.
    fn format_tag(&self) -> Option<u16> {
        let tag = u16_at(&self.format, 0)?;
        if tag != 0xFFFE {
            return Some(tag);
        }
        let guid = self.format.get(24..40)?;
        if guid.starts_with(&DOLBY_AC3_GUID) || guid.starts_with(&DOLBY_EAC3_GUID) {
            return Some(TAG_AC3);
        }
        u16_at(guid, 0)
    }

    fn wants_first_frame(&self) -> bool {
        self.track_kind() == Some(TrackKind::Audio)
            && matches!(
                self.format_tag().and_then(sound_codec),
                Some("mp2" | "mp3" | "ac3" | "dts")
            )
    }

    /// The track of a picture or sound stream; `None` for the others (subtitles, MIDI).
    fn track(&self, headers: &Headers) -> Option<ProbedTrack> {
        let kind = self.track_kind()?;
        let mut track = ProbedTrack {
            stream_index: 0,
            kind,
            codec: String::new(),
            language: None,
            title: self.title.clone(),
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
        if kind == TrackKind::Video {
            // The height is negative in a picture stored from top to bottom.
            let side = |at, main: u32| {
                u32_at(self.picture_header(), at)
                    .map(|v| v.cast_signed().unsigned_abs())
                    .filter(|v| *v > 0)
                    .or(Some(main).filter(|v| *v > 0))
                    .and_then(|v| i32::try_from(v).ok())
            };
            track.width = side(4, headers.width);
            track.height = side(8, headers.height);
            track.codec = if self.is_dv_with_sound() {
                "dvvideo".to_owned()
            } else {
                self.fourcc()
                    .map_or_else(|| "unknown".to_owned(), video_codec_name)
            };
            track.hdr_format = Some(classify_hdr(None, None, None));
        } else {
            let tag = self.format_tag();
            let (codec, channels) = self.sound(tag.and_then(sound_codec));
            track.codec = codec.map_or_else(
                || tag.map_or_else(|| "unknown".to_owned(), |t| format!("wav_0x{t:04x}")),
                str::to_owned,
            );
            track.channels = channels
                .or_else(|| u16_at(&self.format, 2).map(u32::from))
                .filter(|n| *n > 0)
                .and_then(|n| i32::try_from(n).ok());
        }
        Some(track)
    }

    /// The codec and channels the first sound frame gives, which many files get wrong in their
    /// header: Dolby Digital Plus has the number of Dolby Digital, 5.1 sound says stereo.
    fn sound(&self, codec: Option<&'static str>) -> (Option<&'static str>, Option<u32>) {
        let data = self.first_frame.as_slice();
        let found = match codec {
            Some("ac3") => {
                es::ac3_channels(data).map(|(n, plus)| (if plus { "eac3" } else { "ac3" }, n))
            }
            Some("dts") => es::dts_channels(data).map(|n| ("dts", n)),
            // Its sync word is short: only at the very start.
            Some("mp2" | "mp3") if data.first() == Some(&0xFF) => es::mpeg_audio(data)
                .filter(|_| data.get(1).is_some_and(|b| b & 0xE0 == 0xE0))
                .map(|(layer, n)| (["mp1", "mp2", "mp3"][layer.clamp(1, 3) as usize - 1], n)),
            _ => None,
        };
        found.map_or((codec, None), |(codec, n)| (Some(codec), Some(n)))
    }
}

/// The codec name of a picture stream; its four letters themselves for a rare one.
fn video_codec_name(fourcc: [u8; 4]) -> String {
    if let Some(known) = video_codec(fourcc) {
        return known.to_owned();
    }
    let letters: String = fourcc
        .iter()
        .filter(|b| b.is_ascii_alphanumeric())
        .map(|b| char::from(b.to_ascii_lowercase()))
        .collect();
    if letters.is_empty() {
        "unknown".to_owned()
    } else {
        letters
    }
}

/// The names FFmpeg gives the four letters of a picture header, in capitals.
fn video_codec(fourcc: [u8; 4]) -> Option<&'static str> {
    Some(match &fourcc {
        b"XVID" | b"DIVX" | b"DX50" | b"FMP4" | b"MP4V" | b"MP4S" | b"M4S2" | b"3IV2" | b"3IVX"
        | b"DIV1" | b"RMP4" | b"SEDG" | b"WV1F" | b"BLZ0" | b"UMP4" | b"XVIX" | b"DXGM"
        | b"SMP4" | b"HDX4" | b"PM4V" | b"FFDS" | b"FVFW" => "mpeg4",
        b"DIV3" | b"DIV4" | b"DIV5" | b"DIV6" | b"MP43" | b"MPG3" | b"AP41" | b"COL0" | b"COL1"
        | b"DVX3" => "msmpeg4v3",
        b"MP42" | b"DIV2" => "msmpeg4v2",
        b"MPG4" | b"MP41" => "msmpeg4v1",
        b"H264" | b"X264" | b"AVC1" | b"DAVC" | b"VSSH" => "h264",
        b"HEVC" | b"H265" | b"X265" | b"HVC1" => "hevc",
        b"AV01" => "av1",
        b"VP80" => "vp8",
        b"VP90" => "vp9",
        b"MPG1" => "mpeg1video",
        b"MPG2" | b"MPEG" | b"\x02\0\0\x10" => "mpeg2video",
        b"\x01\0\0\x10" => "mpeg1video",
        b"MJPG" | b"JPEG" | b"DMB1" => "mjpeg",
        b"DVSD" | b"DVHD" | b"DV25" | b"DV50" | b"DVC " | b"CDVC" | b"DVSL" => "dvvideo",
        b"WMV1" => "wmv1",
        b"WMV2" => "wmv2",
        b"WMV3" => "wmv3",
        b"WVC1" | b"WMVA" => "vc1",
        b"H263" | b"X263" | b"M263" => "h263",
        b"CVID" => "cinepak",
        b"HFYU" => "huffyuv",
        b"\0\0\0\0" | b"DIB " | b"RGB " | b"I420" | b"IYUV" | b"YV12" | b"YUY2" | b"UYVY" => {
            "rawvideo"
        }
        _ => return None,
    })
}

/// The codec name of a sound format number.
fn sound_codec(tag: u16) -> Option<&'static str> {
    Some(match tag {
        0x0001 | 0x0003 => "pcm",
        0x0002 => "adpcm_ms",
        0x0011 => "adpcm_ima_wav",
        0x0050 => "mp2",
        0x0055 => "mp3",
        0x00FF | 0x1600 | 0x706D | 0xA106 => "aac",
        0x0160 => "wmav1",
        0x0161 => "wmav2",
        0x0162 => "wmapro",
        0x0163 => "wmalossless",
        TAG_AC3 => "ac3",
        0x2001 => "dts",
        0x566F | 0x674F | 0x6750 | 0x6751 | 0x676F | 0x6770 | 0x6771 => "vorbis",
        0xF1AC => "flac",
        _ => return None,
    })
}
