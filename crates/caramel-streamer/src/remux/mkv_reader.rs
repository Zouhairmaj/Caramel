//! Pure-Rust EBML / Matroska (`.mkv`) cue-indexed reader for on-the-fly remuxing.
//!
//! Reads `Segment` → `SeekHead`, `Info`, `Tracks` (including `CodecPrivate`), and `Cues`
//! to build an instant seek table without scanning the full file. When an MKV has no
//! `Cues` element, falls back cleanly to Cluster-by-Cluster header scanning.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use caramel_core::{CaramelError, CaramelResult, MkvCuePoint, TrackKind, TrackedReader};

// Top-level & Segment EBML IDs
pub(crate) const ID_EBML: u32 = 0x1A45_DFA3;
pub(crate) const ID_SEGMENT: u32 = 0x1853_8067;
const ID_SEEK_HEAD: u32 = 0x114D_9B74;
const ID_SEEK: u32 = 0x4DBB;
const ID_SEEK_ID: u32 = 0x53AB;
const ID_SEEK_POSITION: u32 = 0x53AC;
const ID_INFO: u32 = 0x1549_A966;
const ID_TIMESTAMP_SCALE: u32 = 0x002A_D7B1;
const ID_DURATION: u32 = 0x4489;
const ID_MUXING_APP: u32 = 0x4D80;
pub(crate) const ID_TRACKS: u32 = 0x1654_AE6B;
const ID_CUES: u32 = 0x1C53_BB6B;
const ID_ATTACHMENTS: u32 = 0x1941_A469;
const ID_ATTACHED_FILE: u32 = 0x61A7;
const ID_FILE_NAME: u32 = 0x466E;
const ID_FILE_MIME_TYPE: u32 = 0x4660;
const ID_FILE_DATA: u32 = 0x465C;
pub(crate) const ID_CLUSTER: u32 = 0x1F43_B675;

// TrackEntry & children IDs
pub(crate) const ID_TRACK_ENTRY: u32 = 0xAE;
pub(crate) const ID_TRACK_NUMBER: u32 = 0xD7;
const ID_TRACK_TYPE: u32 = 0x83;
const ID_FLAG_DEFAULT: u32 = 0x88;
const ID_DEFAULT_DURATION: u32 = 0x0023_E383;
const ID_CODEC_DELAY: u32 = 0x56AA;
const ID_NAME: u32 = 0x536E;
const ID_LANGUAGE: u32 = 0x0022_B59C;
const ID_LANGUAGE_BCP47: u32 = 0x0022_B59D;
const ID_CODEC_ID: u32 = 0x86;
const ID_CODEC_PRIVATE: u32 = 0x63A2;
const ID_VIDEO: u32 = 0xE0;
const ID_PIXEL_WIDTH: u32 = 0xB0;
const ID_PIXEL_HEIGHT: u32 = 0xBA;
const ID_AUDIO: u32 = 0xE1;
const ID_SAMPLING_FREQUENCY: u32 = 0xB5;
const ID_OUTPUT_SAMPLING_FREQUENCY: u32 = 0x78B5;
const ID_CHANNELS: u32 = 0x9F;
const ID_BIT_DEPTH: u32 = 0x6264;
const ID_CONTENT_ENCODINGS: u32 = 0x6D80;
const ID_CONTENT_ENCODING: u32 = 0x6240;
const ID_CONTENT_COMPRESSION: u32 = 0x5034;
const ID_CONTENT_COMP_ALGO: u32 = 0x4254;
const ID_CONTENT_COMP_SETTINGS: u32 = 0x4255;
pub(crate) const ID_BLOCK_ADDITION_MAPPING: u32 = 0x41E4;
pub(crate) const ID_BLOCK_ADD_ID_TYPE: u32 = 0x41E7;
pub(crate) const ID_BLOCK_ADD_ID_EXTRA_DATA: u32 = 0x41ED;

// Dolby Vision BlockAddIDType fourccs
pub(crate) const DV_BLOCK_ADD_DVCC: u64 = 0x6476_6343; // "dvcC"
pub(crate) const DV_BLOCK_ADD_DVVC: u64 = 0x6476_7643; // "dvvC"

// Cues & children IDs
const ID_CUE_POINT: u32 = 0xBB;
const ID_CUE_TIME: u32 = 0xB3;
const ID_CUE_TRACK_POSITIONS: u32 = 0xB7;
const ID_CUE_TRACK: u32 = 0xF7;
const ID_CUE_CLUSTER_POSITION: u32 = 0xF1;
const ID_CUE_RELATIVE_POSITION: u32 = 0xF0;
const ID_CUE_DURATION: u32 = 0xB2;
const ID_CUE_BLOCK_NUMBER: u32 = 0x5378;
const ID_CUE_CODEC_STATE: u32 = 0xEA;
const ID_CUE_REFERENCE: u32 = 0xDB;

// Elements allowed anywhere
pub(crate) const ID_VOID: u32 = 0xEC;
pub(crate) const ID_CRC32: u32 = 0xBF;

// Cluster & Block IDs
pub(crate) const ID_CLUSTER_TIMESTAMP: u32 = 0xE7;
pub(crate) const ID_SIMPLE_BLOCK: u32 = 0xA3;
pub(crate) const ID_BLOCK_GROUP: u32 = 0xA0;
pub(crate) const ID_BLOCK: u32 = 0xA1;
const ID_BLOCK_DURATION: u32 = 0x9B;
const ID_REFERENCE_BLOCK: u32 = 0xFB;

/// Maximum bytes for string/small leaf elements.
const MAX_LEAF_BYTES: u64 = 64 * 1024;
/// Maximum bytes for `CodecPrivate` (e.g., `avcC`, `hvcC`, `AudioSpecificConfig`).
const MAX_CODEC_PRIVATE_BYTES: u64 = 1024 * 1024;
/// Maximum bytes for a single compressed video/audio block payload (32 MiB).
pub(crate) const MAX_BLOCK_BYTES: u64 = 32 * 1024 * 1024;
/// Maximum sibling elements scanned in header containers.
pub(crate) const MAX_HEADER_ELEMENTS: usize = 8192;
/// Maximum cue points parsed from `Cues`.
const MAX_CUE_POINTS: usize = 200_000;
/// Maximum clusters scanned when reading a segment range or building fallback index.
pub(crate) const MAX_CLUSTERS_SCAN: usize = 200_000;
/// Maximum number of `AttachedFile` entries parsed from `Attachments`.
const MAX_ATTACHMENTS: usize = 512;
/// Maximum bytes for a single embedded attachment (64 MiB).
const MAX_ATTACHMENT_BYTES: u64 = 64 * 1024 * 1024;

/// A single Matroska `AttachedFile` entry (typically an embedded font for ASS/SSA).
///
/// Only the location of `FileData` is kept: anime releases often carry dozens of fonts
/// (CJK fonts weigh 10-20 MiB each), so payloads are read one at a time with
/// [`read_attachment_data`] instead of all at once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MkvAttachment {
    pub filename: String,
    pub mime_type: String,
    /// Absolute file offset of the `FileData` payload.
    pub data_offset: u64,
    /// Length of the `FileData` payload in bytes (at most `MAX_ATTACHMENT_BYTES`).
    pub data_len: u64,
}

/// Reads the `FileData` payload of one attachment found by [`parse_mkv_attachments`].
pub fn read_attachment_data<R: Read + Seek>(
    reader: &mut R,
    attachment: &MkvAttachment,
) -> CaramelResult<Vec<u8>> {
    seek_to(reader, attachment.data_offset)?;
    let len = usize::try_from(attachment.data_len.min(MAX_ATTACHMENT_BYTES))
        .map_err(|_| CaramelError::Validation("attachment too large".into()))?;
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf)?;
    Ok(buf)
}

/// Supported codec identifiers for fMP4 remuxing and pure-Rust Night Mode transcoding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MkvCodec {
    H264,
    Hevc,
    /// AV1 (`V_AV1` / `av01`): copied as is into fMP4 (`av01` + `av1C`).
    Av1,
    /// VP9 (`V_VP9` / `vp09`): copied as is into fMP4 (`vp09` + `vpcC` built from the stream).
    Vp9,
    /// MPEG-2 / MPEG-1 video (`V_MPEG2`, `V_MPEG1`, DVD rips): no browser plays it, so it is
    /// only ever transcoded to H.264.
    Mpeg2,
    /// VP8 (`V_VP8`, old WebM): browsers play it but not from fMP4, so it is transcoded to H.264
    /// when the remux has to serve it (another audio track, `CAR-388`).
    Vp8,
    /// Apple ProRes (`apcn`… / `V_PRORES`): no browser but Safari plays it, only ever transcoded.
    ProRes,
    Aac,
    Ac3,
    Eac3,
    /// DTS / DTS-HD MA / DTS:X (muxed as pure DTS Core `dtsc` only when explicitly enabled).
    Dts,
    /// Dolby TrueHD / TrueHD Atmos (`A_TRUEHD`): never muxed as is, only converted to Opus.
    TrueHd,
    /// Opus (both read from MKV/MP4 for Night Mode and produced by server-side audio conversion).
    Opus,
    /// FLAC lossless audio (`A_FLAC` / `fLaC`) — decoded in pure Rust for Night Mode.
    Flac,
    /// Apple Lossless (`alac` / `A_ALAC`): always converted (`CAR-388`).
    Alac,
    /// MPEG-1/2 Audio Layer 3 (`A_MPEG/L3` / `.mp3` / `mp4a`) — decoded in pure Rust for Night Mode.
    Mp3,
    /// MPEG-1/2 Audio Layer II (the sound of most DVB TV recordings, `CAR-104`): no browser
    /// plays it in fMP4, so it is always converted, like DTS and TrueHD.
    Mp2,
    /// MPEG-1/2 Audio Layer I (old broadcasts, `CAR-379`): always converted, like Layer II.
    Mp1,
    /// Ogg Vorbis (`A_VORBIS`) — decoded in pure Rust for Night Mode.
    Vorbis,
    /// Uncompressed little-endian integer PCM (`A_PCM/INT/LIT`) — decoded in pure Rust for Night Mode.
    ///
    /// For every PCM kind, `codec_private` is empty or holds the channel order of a QuickTime
    /// `chan` box ([`caramel_probe::pcm::PcmFormat::channel_order`]). 8 bits are unsigned here.
    PcmIntLe,
    /// Uncompressed big-endian integer PCM (`A_PCM/INT/BIG`) — decoded in pure Rust for Night Mode.
    PcmIntBe,
    /// Uncompressed IEEE 754 floating-point PCM (`A_PCM/FLOAT/IEEE`) — decoded in pure Rust for Night Mode.
    PcmFloatLe,
    /// Big-endian floating-point PCM (`fl32` / `fl64` in QuickTime files).
    PcmFloatBe,
    /// Signed 8-bit PCM (`sowt` / `twos` in QuickTime files).
    PcmS8,
    /// G.711 A-law (`alaw`).
    PcmALaw,
    /// G.711 µ-law (`ulaw`).
    PcmMuLaw,
    Other(String),
}

impl MkvCodec {
    fn from_codec_id(codec_id: &str) -> Self {
        let trimmed = codec_id.trim_end_matches('\0');
        match trimmed {
            "V_MPEG4/ISO/AVC" => Self::H264,
            "V_MPEGH/ISO/HEVC" => Self::Hevc,
            "V_AV1" => Self::Av1,
            "V_VP9" => Self::Vp9,
            "V_MPEG2" | "V_MPEG1" => Self::Mpeg2,
            "V_VP8" => Self::Vp8,
            "V_PRORES" => Self::ProRes,
            "A_AAC" => Self::Aac,
            "A_AC3" => Self::Ac3,
            "A_EAC3" => Self::Eac3,
            "A_DTS" => Self::Dts,
            "A_TRUEHD" => Self::TrueHd,
            "A_OPUS" => Self::Opus,
            "A_FLAC" => Self::Flac,
            "A_ALAC" => Self::Alac,
            "A_MPEG/L1" => Self::Mp1,
            "A_MPEG/L2" => Self::Mp2,
            "A_MPEG/L3" => Self::Mp3,
            "A_VORBIS" => Self::Vorbis,
            "A_PCM/INT/LIT" => Self::PcmIntLe,
            "A_PCM/INT/BIG" => Self::PcmIntBe,
            "A_PCM/FLOAT/IEEE" => Self::PcmFloatLe,
            other if other.starts_with("A_AAC/") => Self::Aac,
            other if other.starts_with("A_DTS/") => Self::Dts,
            other => Self::Other(other.to_string()),
        }
    }

    /// Returns `true` if this codec can be muxed directly into CMAF/fMP4 for general players.
    pub fn is_fmp4_compatible(&self) -> bool {
        matches!(
            self,
            Self::H264 | Self::Hevc | Self::Av1 | Self::Vp9 | Self::Aac | Self::Ac3 | Self::Eac3
        )
    }

    /// Returns `true` if this codec can be muxed into CMAF/fMP4 given `dts_core_passthrough`.
    pub fn is_fmp4_compatible_with_dts(&self, dts_core_passthrough: bool) -> bool {
        self.is_fmp4_compatible() || (dts_core_passthrough && matches!(self, Self::Dts))
    }

    /// Returns `true` for audio the remux does not copy (no browser plays DTS or TrueHD, and
    /// not every one plays the others from fMP4) but that the server decodes in pure Rust and
    /// converts to Opus. Such a track is used when no fMP4-compatible track exists or when the
    /// player asks for it by index.
    pub fn needs_opus_conversion(&self) -> bool {
        matches!(
            self,
            Self::Dts
                | Self::TrueHd
                | Self::Mp1
                | Self::Mp2
                | Self::Mp3
                | Self::Flac
                | Self::Vorbis
                | Self::Opus
                | Self::Alac
        ) || self.is_pcm()
    }

    /// Returns `true` for uncompressed sound of any kind.
    pub fn is_pcm(&self) -> bool {
        matches!(
            self,
            Self::PcmIntLe
                | Self::PcmIntBe
                | Self::PcmFloatLe
                | Self::PcmFloatBe
                | Self::PcmS8
                | Self::PcmALaw
                | Self::PcmMuLaw
        )
    }

    /// Returns `true` if this audio codec can be decoded in pure Rust by the Night Mode pipeline
    /// (`CAR-89`: AC-3, E-AC-3, AAC, FLAC, ALAC, MP3, Vorbis, PCM, Opus). DTS and TrueHD are
    /// decodable too ([`Self::needs_opus_conversion`]) but are only picked as a last resort, so turning
    /// Night Mode on keeps a cheaper compatibility track when the file has one.
    pub fn is_night_mode_decodable(&self) -> bool {
        matches!(
            self,
            Self::Ac3
                | Self::Eac3
                | Self::Aac
                | Self::Flac
                | Self::Mp3
                | Self::Vorbis
                | Self::Opus
                | Self::Alac
        ) || self.is_pcm()
    }
}

/// Parsed Matroska track metadata needed for remuxing.
#[derive(Debug, Clone)]
pub struct MkvTrack {
    pub track_number: u64,
    pub kind: TrackKind,
    pub codec: MkvCodec,
    pub codec_id: String,
    pub codec_private: Vec<u8>,
    pub default_duration_ns: Option<u64>,
    pub is_default: bool,
    pub language: Option<String>,
    pub name: Option<String>,
    // Video properties
    pub width: Option<u32>,
    pub height: Option<u32>,
    // Audio properties
    pub sample_rate: Option<u32>,
    pub channels: Option<u16>,
    pub bit_depth: Option<u16>,
    /// Optional prefix bytes stripped by Matroska ContentCompression (algo=3).
    pub header_strip_bytes: Vec<u8>,
    /// True when Matroska ContentCompression uses zlib (algo=0), common for PGS/VobSub tracks.
    pub zlib_compressed: bool,
    /// Optional raw `DOVIDecoderConfigurationRecord` (`dvcC`/`dvvC`) from `BlockAdditionMapping`.
    pub dv_config: Option<Vec<u8>>,
    /// `CodecDelay`, in nanoseconds: how much decoded audio the encoder put before the real
    /// start (its priming samples), to drop when decoding. Every frame plays this much earlier
    /// than its timestamp. 0 when absent (and for MP4, whose edit list says it instead).
    pub codec_delay_ns: u64,
    /// Quarter turns clockwise the picture is to be shown with (MP4 phone videos).
    pub quarter_turns: u8,
}

/// Single seekable keyframe cluster entry from `Cues` (or fallback cluster scan).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CueEntry {
    /// Presentation timestamp in milliseconds.
    pub timestamp_ms: u64,
    /// Absolute byte offset of the `Cluster` element header in the file.
    pub cluster_offset: u64,
    /// Track number associated with this cue (0 if unknown / fallback).
    pub track_number: u64,
}

/// A `Cues` entry that says where one block of a subtitle track is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct SubtitleBlockCue {
    track_number: u64,
    /// Absolute byte offset of the `Cluster` element header in the file.
    cluster_offset: u64,
    /// Offset of the block inside the data of its cluster (`CueRelativePosition`).
    relative_position: u64,
    /// `CueTime`, in `TimestampScale` units: the timestamp of the block.
    timestamp_ticks: u64,
}

/// Whether the muxer named by `MuxingApp` writes a `Cues` entry for every block of a
/// subtitle track: mkvmerge (libmatroska) and FFmpeg (libavformat) do, checked on files
/// from both. Matroska does not require it, so the entries of any other muxer are not
/// taken as the list of a track's blocks.
fn indexes_every_subtitle_block(muxing_app: &str) -> bool {
    (muxing_app.starts_with("libebml v") && muxing_app.contains(" + libmatroska v"))
        || muxing_app.starts_with("Lavf")
}

/// Gathers the `Cues` entries of one subtitle track while `Cues` is parsed.
struct SubtitleCueSink {
    /// The track to keep, once the tracks are known; before that every entry is kept.
    track_number: Option<u64>,
    /// `(track, cluster offset, position in the cluster, cue time)`.
    entries: Vec<(u64, u64, Option<u64>, u64)>,
    /// False once the list cannot be trusted to name every block: cut short, damaged, or
    /// too long to keep.
    whole: bool,
}

impl SubtitleCueSink {
    fn push(&mut self, track: u64, cluster_offset: u64, in_cluster: Option<u64>, ticks: u64) {
        if !self.whole || self.track_number.is_some_and(|wanted| wanted != track) {
            return;
        }
        if self.entries.len() >= MAX_CUE_POINTS {
            self.reject();
            return;
        }
        self.entries
            .push((track, cluster_offset, in_cluster, ticks));
    }

    fn reject(&mut self) {
        self.whole = false;
        self.entries = Vec::new();
    }
}

/// A block of a sparse (subtitle) track: `(start_ns, duration_ns, payload)`.
pub type SparseBlock = (u64, Option<u64>, Vec<u8>);

/// Most memory the frames of one window (an HLS segment and its lookahead) may hold, the
/// record of each frame included. A ten-second segment of a UHD Blu-ray remux stays under
/// 200 MiB; a file can point any number of blocks or samples at the same few bytes.
pub(crate) const MAX_WINDOW_FRAME_BYTES: u64 = 1024 * 1024 * 1024;

/// Charges one more frame of `payload_bytes` to `kept_bytes`, the running cost of a window.
pub(crate) fn charge_window_frame(kept_bytes: &mut u64, payload_bytes: usize) -> CaramelResult<()> {
    let cost = (payload_bytes + std::mem::size_of::<MkvFrame>()) as u64;
    *kept_bytes = kept_bytes.saturating_add(cost);
    if *kept_bytes > MAX_WINDOW_FRAME_BYTES {
        return Err(CaramelError::Validation(format!(
            "the requested range holds more than {MAX_WINDOW_FRAME_BYTES} bytes of frames"
        )));
    }
    Ok(())
}

/// Most decoded bytes one sparse read (a subtitle track, whole or a window of it) keeps in
/// memory. A full PGS track of a long film is tens of megabytes; each block has its own
/// limit, but a file can hold any number of blocks that each inflate to it.
pub(crate) const MAX_SPARSE_READ_BYTES: u64 = 256 * 1024 * 1024;

/// The blocks a sparse read has kept so far and what they weigh.
#[derive(Default)]
struct SparseBlocks {
    blocks: Vec<SparseBlock>,
    bytes: u64,
}

impl SparseBlocks {
    /// What one more block may still weigh, never more than a block's own limit.
    fn allowance(&self) -> u64 {
        MAX_BLOCK_BYTES.min(MAX_SPARSE_READ_BYTES.saturating_sub(self.bytes))
    }

    fn check_budget(&self) -> CaramelResult<()> {
        if self.bytes > MAX_SPARSE_READ_BYTES {
            return Err(CaramelError::Validation(format!(
                "the track holds more than {MAX_SPARSE_READ_BYTES} decoded bytes in the requested range"
            )));
        }
        Ok(())
    }
}

/// What [`MkvIndex::read_sparse_blocks`] needs to know about the track it reads.
struct SparseTrack {
    number: u64,
    header_strip_bytes: Vec<u8>,
    zlib_compressed: bool,
}

/// Extracted media frame from a Matroska `SimpleBlock` or `BlockGroup`.
#[derive(Debug, Clone)]
pub struct MkvFrame {
    pub track_number: u64,
    pub kind: TrackKind,
    /// Presentation timestamp in nanoseconds.
    pub pts_ns: u64,
    /// Optional explicit duration in nanoseconds (from `BlockDuration` or `DefaultDuration`).
    pub duration_ns: Option<u64>,
    pub is_keyframe: bool,
    pub data: Vec<u8>,
}

/// Indexed metadata for an MKV file, built without scanning cluster payloads.
#[derive(Debug, Clone)]
pub struct MkvIndex {
    pub file_size: u64,
    pub segment_data_start: u64,
    pub segment_end: u64,
    pub first_cluster_offset: Option<u64>,
    pub timestamp_scale: u64,
    pub duration_ms: u64,
    pub tracks: Vec<MkvTrack>,
    pub cues: Vec<CueEntry>,
    pub has_native_cues: bool,
    /// The `Cues` entries of one subtitle track, sorted by place in the file, when they can
    /// be taken as the list of its blocks. Empty unless the index was opened with
    /// [`MkvIndex::open_for_subtitle_track`]. Private: the readers rely on the order.
    subtitle_cues: Vec<SubtitleBlockCue>,
}

impl MkvIndex {
    /// Parses an MKV file's header, tracks, and cues from disk.
    pub fn open(path: &Path) -> CaramelResult<Self> {
        Self::open_with_cached_cues(path, None)
    }

    /// Like [`Self::open`], and also keeps the `Cues` entries of the `ordinal`-th subtitle
    /// track (counted in file order from 0), which [`Self::read_sparse_blocks`] then uses
    /// to jump straight to each of its blocks.
    ///
    /// They are kept only when they can be taken as the list of the track's blocks: the
    /// file comes from a muxer known to index every subtitle block, the `Cues` element was
    /// read whole, and every entry of the track says where its block is in its cluster.
    /// Otherwise the index is the one of [`Self::open`] and the track is read by walking.
    pub fn open_for_subtitle_track(path: &Path, ordinal: usize) -> CaramelResult<Self> {
        let file = File::open(path)?;
        let size = file.metadata()?.len();
        let mut reader = TrackedReader::new(file);
        Self::parse_inner(&mut reader, size, None, Some(ordinal))
    }

    /// Parses an MKV file's header and tracks from disk, reusing pre-loaded `Cues` from SQLite
    /// when available so multi-gigabyte MKV files never require seeking to their tail.
    pub fn open_with_cached_cues(
        path: &Path,
        cached_cues: Option<&[MkvCuePoint]>,
    ) -> CaramelResult<Self> {
        let file = File::open(path)?;
        let size = file.metadata()?.len();
        let mut reader = TrackedReader::new(file);
        Self::parse_with_cached_cues(&mut reader, size, cached_cues)
    }

    /// Parses an MKV stream like [`Self::parse`], keeping the `Cues` entries of one subtitle
    /// track (see [`Self::open_for_subtitle_track`]).
    pub fn parse_for_subtitle_track<R: Read + Seek>(
        reader: &mut R,
        file_size: u64,
        ordinal: usize,
    ) -> CaramelResult<Self> {
        Self::parse_inner(reader, file_size, None, Some(ordinal))
    }

    /// Parses an MKV stream's header, tracks, and cues.
    pub fn parse<R: Read + Seek>(reader: &mut R, file_size: u64) -> CaramelResult<Self> {
        Self::parse_with_cached_cues(reader, file_size, None)
    }

    /// Parses an MKV stream's header and tracks, using `cached_cues` (when non-empty and
    /// within the segment bounds) instead of reading `Cues` from the stream.
    pub fn parse_with_cached_cues<R: Read + Seek>(
        reader: &mut R,
        file_size: u64,
        cached_cues: Option<&[MkvCuePoint]>,
    ) -> CaramelResult<Self> {
        Self::parse_inner(reader, file_size, cached_cues, None)
    }

    fn parse_inner<R: Read + Seek>(
        reader: &mut R,
        file_size: u64,
        cached_cues: Option<&[MkvCuePoint]>,
        subtitle_ordinal: Option<usize>,
    ) -> CaramelResult<Self> {
        seek_to(reader, 0)?;

        let mut found_ebml = false;
        let mut segment_header: Option<EbmlHeader> = None;

        for _ in 0..MAX_HEADER_ELEMENTS {
            let pos = reader.stream_position()?;
            if pos >= file_size {
                break;
            }
            let header = read_element_header(reader, file_size)?;
            match header.id {
                ID_EBML => {
                    found_ebml = true;
                    let end = header.data_end(file_size).ok_or_else(|| {
                        CaramelError::Validation("EBML header has unknown size".into())
                    })?;
                    seek_to(reader, end)?;
                }
                ID_SEGMENT => {
                    segment_header = Some(header);
                    break;
                }
                _ => {
                    let Some(end) = header.data_end(file_size) else {
                        break;
                    };
                    seek_to(reader, end)?;
                }
            }
        }

        if !found_ebml {
            return Err(CaramelError::Validation(
                "invalid MKV: missing EBML header".into(),
            ));
        }
        let seg = segment_header.ok_or_else(|| {
            CaramelError::Validation("invalid MKV: missing Segment element".into())
        })?;

        let segment_data_start = seg.data_start;
        let segment_end = seg.data_end(file_size).unwrap_or(file_size);

        let mut timestamp_scale: u64 = 1_000_000;
        let mut raw_duration: Option<f64> = None;
        let mut info_parsed = false;
        let mut tracks: Vec<MkvTrack> = Vec::new();
        let mut tracks_parsed = false;
        let (mut cues, mut cues_parsed) = match cached_cues {
            Some(preloaded)
                if !preloaded.is_empty()
                    && preloaded.iter().all(|c| c.cluster_offset < segment_end) =>
            {
                let entries = preloaded
                    .iter()
                    .map(|c| CueEntry {
                        timestamp_ms: c.timestamp_ms,
                        cluster_offset: c.cluster_offset,
                        track_number: 0,
                    })
                    .collect();
                (entries, true)
            }
            _ => (Vec::new(), false),
        };
        let mut first_cluster_offset: Option<u64> = None;
        let mut seek_targets: Vec<(u32, u64)> = Vec::new();
        let mut muxing_app: Option<String> = None;
        let mut subtitle_sink = subtitle_ordinal.map(|_| SubtitleCueSink {
            track_number: None,
            entries: Vec::new(),
            whole: true,
        });
        // The number of the wanted subtitle track (none in the file: a number no track has).
        let wanted_subtitle_track = |tracks: &[MkvTrack]| {
            subtitle_ordinal.map(|ordinal| {
                tracks
                    .iter()
                    .filter(|t| t.kind == TrackKind::Subtitle)
                    .nth(ordinal)
                    .map_or(u64::MAX, |t| t.track_number)
            })
        };

        for _ in 0..MAX_HEADER_ELEMENTS {
            let pos = reader.stream_position()?;
            if pos >= segment_end {
                break;
            }
            let Ok(header) = read_element_header(reader, segment_end) else {
                break;
            };

            match header.id {
                ID_INFO => {
                    let end = header.data_end(segment_end).unwrap_or(segment_end);
                    let (scale, dur, app) = parse_info(reader, end)?;
                    if let Some(s) = scale {
                        timestamp_scale = s;
                    }
                    if dur.is_some() {
                        raw_duration = dur;
                    }
                    muxing_app = app;
                    info_parsed = true;
                    seek_to(reader, end)?;
                }
                ID_TRACKS => {
                    let end = header.data_end(segment_end).unwrap_or(segment_end);
                    tracks = parse_tracks(reader, end)?;
                    tracks_parsed = true;
                    seek_to(reader, end)?;
                }
                ID_CUES => {
                    let end = header.data_end(segment_end).unwrap_or(segment_end);
                    if !cues_parsed {
                        if tracks_parsed && let Some(sink) = subtitle_sink.as_mut() {
                            sink.track_number = wanted_subtitle_track(&tracks);
                        }
                        cues = parse_cues(
                            reader,
                            end,
                            segment_data_start,
                            timestamp_scale,
                            subtitle_sink.as_mut(),
                        )?;
                        cues_parsed = true;
                    }
                    seek_to(reader, end)?;
                }
                ID_SEEK_HEAD => {
                    let end = header.data_end(segment_end).unwrap_or(segment_end);
                    parse_seek_head(reader, end, segment_data_start, &mut seek_targets)?;
                    seek_to(reader, end)?;
                }
                ID_CLUSTER => {
                    first_cluster_offset = Some(pos);
                    break;
                }
                _ => {
                    let Some(end) = header.data_end(segment_end) else {
                        break;
                    };
                    if end <= pos {
                        break;
                    }
                    seek_to(reader, end)?;
                }
            }
        }

        // Follow SeekHead pointers (including secondary SeekHeads) only when Info, Tracks,
        // or Cues are still missing. When Cues were pre-loaded from SQLite and Info/Tracks
        // sit at the front of the file, this skips tail seeks completely.
        if !info_parsed || !tracks_parsed || !cues_parsed {
            let mut visited_seek_heads = Vec::new();
            let mut idx = 0;
            while idx < seek_targets.len() && idx < 64 {
                if info_parsed && tracks_parsed && cues_parsed {
                    break;
                }
                let (target_id, abs_offset) = seek_targets[idx];
                idx += 1;
                if abs_offset >= segment_end {
                    continue;
                }
                match target_id {
                    ID_SEEK_HEAD if !visited_seek_heads.contains(&abs_offset) => {
                        visited_seek_heads.push(abs_offset);
                        seek_to(reader, abs_offset)?;
                        if let Ok(h) = read_element_header(reader, segment_end)
                            && h.id == ID_SEEK_HEAD
                        {
                            let end = h.data_end(segment_end).unwrap_or(segment_end);
                            parse_seek_head(reader, end, segment_data_start, &mut seek_targets)?;
                        }
                    }
                    ID_INFO if !info_parsed => {
                        seek_to(reader, abs_offset)?;
                        if let Ok(h) = read_element_header(reader, segment_end)
                            && h.id == ID_INFO
                        {
                            let end = h.data_end(segment_end).unwrap_or(segment_end);
                            let (scale, dur, app) = parse_info(reader, end)?;
                            if let Some(s) = scale {
                                timestamp_scale = s;
                            }
                            if dur.is_some() {
                                raw_duration = dur;
                            }
                            muxing_app = app;
                            info_parsed = true;
                        }
                    }
                    ID_TRACKS if !tracks_parsed => {
                        seek_to(reader, abs_offset)?;
                        if let Ok(h) = read_element_header(reader, segment_end)
                            && h.id == ID_TRACKS
                        {
                            let end = h.data_end(segment_end).unwrap_or(segment_end);
                            tracks = parse_tracks(reader, end)?;
                            tracks_parsed = true;
                        }
                    }
                    ID_CUES if !cues_parsed => {
                        seek_to(reader, abs_offset)?;
                        if let Ok(h) = read_element_header(reader, segment_end)
                            && h.id == ID_CUES
                        {
                            let end = h.data_end(segment_end).unwrap_or(segment_end);
                            if tracks_parsed && let Some(sink) = subtitle_sink.as_mut() {
                                sink.track_number = wanted_subtitle_track(&tracks);
                            }
                            cues = parse_cues(
                                reader,
                                end,
                                segment_data_start,
                                timestamp_scale,
                                subtitle_sink.as_mut(),
                            )?;
                            cues_parsed = true;
                        }
                    }
                    _ => {}
                }
            }
        }

        // Recompute cue timestamps if Info was parsed after Cues with a non-default TimestampScale.
        // (In practice Info precedes Cues, or SeekHead resolves Info before Cues; if not,
        // re-parsing Cues is only needed if timestamp_scale != 1_000_000.)
        let has_native_cues = cues_parsed && !cues.is_empty();

        // Same track as HLS remuxes (`primary_video_track`), else any video track.
        let primary_video_track = index_video_track(&tracks).map(|t| t.track_number);

        // Timestamp of the last cluster seen by the fallback scan, before its index keeps
        // only the clusters that start on a keyframe: the duration estimate needs the end.
        let mut last_scanned_cluster_ms = None;
        // Fallback: if the MKV has no Cues, scan Cluster headers sequentially (skipping payloads).
        if cues.is_empty()
            && let Some(cluster_start) = first_cluster_offset
        {
            let scan = scan_cluster_index(
                reader,
                cluster_start,
                segment_end,
                timestamp_scale,
                primary_video_track,
            )?;
            cues = scan.cues;
            last_scanned_cluster_ms = scan.last_cluster_ms;
        }

        // Normalize cues: prefer primary video track cues if available, sort & deduplicate by offset.

        if let Some(v_num) = primary_video_track {
            let video_cues: Vec<CueEntry> = cues
                .iter()
                .copied()
                .filter(|c| c.track_number == v_num || c.track_number == 0)
                .collect();
            if !video_cues.is_empty() {
                cues = video_cues;
            }
        }

        cues.sort_by_key(|c| (c.timestamp_ms, c.cluster_offset));
        cues.dedup_by(|a, b| a.cluster_offset == b.cluster_offset);

        // The entries of the wanted subtitle track, when they can be taken as the list of
        // its blocks (see `open_for_subtitle_track`).
        let mut subtitle_cues: Vec<SubtitleBlockCue> = Vec::new();
        if let Some(sink) = subtitle_sink
            && sink.whole
            && muxing_app
                .as_deref()
                .is_some_and(indexes_every_subtitle_block)
            && let Some(wanted) = wanted_subtitle_track(&tracks)
        {
            let of_track = sink.entries.iter().filter(|(track, ..)| *track == wanted);
            // One entry without its place in the cluster, or that names a cluster outside
            // the segment: the track is read by walking.
            if of_track
                .clone()
                .all(|(_, offset, in_cluster, _)| in_cluster.is_some() && *offset < segment_end)
            {
                subtitle_cues = of_track
                    .filter_map(|&(track_number, cluster_offset, in_cluster, ticks)| {
                        Some(SubtitleBlockCue {
                            track_number,
                            cluster_offset,
                            relative_position: in_cluster?,
                            timestamp_ticks: ticks,
                        })
                    })
                    .collect();
                // Two entries for one place stay two: the reader finds them out and walks.
                subtitle_cues.sort_unstable();
            }
        }

        let duration_ms = raw_duration
            .and_then(|d| {
                if d.is_finite() && d > 0.0 && timestamp_scale > 0 {
                    Some((d * (timestamp_scale as f64) / 1_000_000.0).round() as u64)
                } else {
                    None
                }
            })
            .unwrap_or_else(|| {
                cues.last()
                    .map(|c| c.timestamp_ms)
                    .max(last_scanned_cluster_ms)
                    .map_or(0, |ms| ms + 1000)
            });

        Ok(Self {
            file_size,
            segment_data_start,
            segment_end,
            first_cluster_offset,
            timestamp_scale,
            duration_ms,
            tracks,
            cues,
            has_native_cues,
            subtitle_cues,
        })
    }

    /// Returns the primary fMP4-compatible video track, if any.
    pub fn primary_video_track(&self) -> Option<&MkvTrack> {
        primary_fmp4_video_track(&self.tracks)
    }

    /// Returns the primary audio track for HLS (fMP4-compatible, else one to convert).
    pub fn primary_audio_track(&self) -> Option<&MkvTrack> {
        self.primary_audio_track_with_dts(false)
    }

    /// Returns the primary fMP4-compatible audio track, optionally allowing DTS Core (`dtsc`).
    pub fn primary_audio_track_with_dts(&self, dts_core_passthrough: bool) -> Option<&MkvTrack> {
        self.primary_audio_track_with_options(dts_core_passthrough, false)
    }

    /// Returns the primary audio track eligible for HLS remuxing, optionally allowing DTS Core
    /// (`dtsc`) passthrough or any pure-Rust Night Mode decodable audio codec. When none is
    /// eligible, falls back to a track to convert ([`MkvCodec::needs_opus_conversion`]).
    pub fn primary_audio_track_with_options(
        &self,
        dts_core_passthrough: bool,
        night_mode: bool,
    ) -> Option<&MkvTrack> {
        let eligible = |t: &&MkvTrack| {
            t.kind == TrackKind::Audio
                && (t.codec.is_fmp4_compatible_with_dts(dts_core_passthrough)
                    || (night_mode && t.codec.is_night_mode_decodable()))
        };
        self.tracks
            .iter()
            .find(|t| eligible(t) && t.is_default)
            .or_else(|| self.tracks.iter().find(eligible))
            .or_else(|| self.opus_conversion_fallback_track())
    }

    /// The audio track to convert to Opus when the file has no other playable audio (a film with
    /// only DTS, TrueHD, FLAC… sound). The default track wins.
    fn opus_conversion_fallback_track(&self) -> Option<&MkvTrack> {
        let convertible =
            |t: &&MkvTrack| t.kind == TrackKind::Audio && t.codec.needs_opus_conversion();
        self.tracks
            .iter()
            .find(|t| convertible(t) && t.is_default)
            .or_else(|| self.tracks.iter().find(convertible))
    }

    /// Finds the best cluster byte offset to start reading for `start_ms`.
    pub fn seek_offset_for_ms(&self, start_ms: u64) -> Option<u64> {
        if self.cues.is_empty() {
            return self.first_cluster_offset;
        }
        // Binary search for the last cue with timestamp_ms <= start_ms.
        let idx = self.cues.partition_point(|c| c.timestamp_ms <= start_ms);
        if idx == 0 {
            Some(self.cues[0].cluster_offset)
        } else {
            Some(self.cues[idx - 1].cluster_offset)
        }
    }

    /// Extracts all video & audio frames for `track_numbers` within `[start_ms, end_ms)`
    /// by seeking directly to the nearest Cue cluster.
    pub fn read_frames_in_range<R: Read + Seek>(
        &self,
        reader: &mut R,
        start_ms: u64,
        end_ms: u64,
        track_numbers: &[u64],
    ) -> CaramelResult<Vec<MkvFrame>> {
        let Some(start_offset) = self.seek_offset_for_ms(start_ms) else {
            return Ok(Vec::new());
        };
        self.read_frames_from_offset(reader, start_offset, start_ms, end_ms, track_numbers)
    }

    /// Extracts frames starting from a specific `cluster_offset` for the window
    /// `[start_ms, end_ms)`.
    ///
    /// Video is cut in *decode* order: it starts at the first keyframe at or after
    /// `start_ms` and stops right before the first keyframe at or after `end_ms`. Cutting
    /// by presentation time instead would move reordered B-frames (including HEVC open-GOP
    /// leading pictures) into the wrong segment, leaving each segment with dangling
    /// references. Other tracks are cut by presentation time.
    pub fn read_frames_from_offset<R: Read + Seek>(
        &self,
        reader: &mut R,
        cluster_offset: u64,
        start_ms: u64,
        end_ms: u64,
        track_numbers: &[u64],
    ) -> CaramelResult<Vec<MkvFrame>> {
        seek_to(reader, cluster_offset)?;

        let mut window = FrameWindow::new(start_ms, end_ms);
        let wants_video = self
            .tracks
            .iter()
            .any(|t| t.kind == TrackKind::Video && track_numbers.contains(&t.track_number));
        // Non-video tracks are cut by timestamp: keep scanning a little past `end_ms` so
        // interleaving jitter cannot drop their last frames.
        let stop_cluster_ms = end_ms.saturating_add(500);
        // Upper bound on how far past `end_ms` an open video cut may read to reach the
        // next keyframe (long GOPs without Cues); frames beyond it are dropped.
        let max_video_lookahead_ms = end_ms.saturating_add(MAX_VIDEO_LOOKAHEAD_MS);

        let mut frames = Vec::new();

        for _ in 0..MAX_CLUSTERS_SCAN {
            let pos = reader.stream_position()?;
            if pos >= self.segment_end {
                break;
            }
            let Ok(header) = read_element_header(reader, self.segment_end) else {
                break;
            };

            if header.id != ID_CLUSTER {
                // Skip non-cluster elements (e.g., Void, Cues at EOF).
                if header.id == ID_CUES {
                    break;
                }
                let Some(end) = header.data_end(self.segment_end) else {
                    break;
                };
                if end <= pos {
                    break;
                }
                seek_to(reader, end)?;
                continue;
            }

            let cluster_end = header
                .data_end(self.segment_end)
                .unwrap_or(self.segment_end);
            let mut cluster_ts_ticks: u64 = 0;
            let mut cluster_exceeded = false;

            while reader.stream_position()? < cluster_end {
                let sub_pos = reader.stream_position()?;
                let Ok(sub) = read_element_header(reader, cluster_end) else {
                    break;
                };

                // If the parent Cluster had unknown size, a new top-level Segment child ends it.
                if header.size.is_none()
                    && matches!(
                        sub.id,
                        ID_CLUSTER | ID_CUES | ID_INFO | ID_TRACKS | ID_SEEK_HEAD
                    )
                {
                    seek_to(reader, sub_pos)?;
                    break;
                }

                let sub_end = sub.data_end(cluster_end).unwrap_or(cluster_end);
                let len = sub_end.saturating_sub(sub.data_start);

                match sub.id {
                    ID_CLUSTER_TIMESTAMP if len <= 8 => {
                        cluster_ts_ticks = read_uint(reader, len)?;
                        let cluster_ms =
                            cluster_ts_ticks.saturating_mul(self.timestamp_scale) / 1_000_000;
                        // Video is cut in decode order at the next keyframe, which may sit
                        // past the lookahead (e.g. Cluster-scan fallback): keep reading an
                        // open video cut until it closes, within a bounded lookahead. A cut
                        // still waiting for its first keyframe can no longer open here.
                        let video_settled = !wants_video
                            || match window.video {
                                VideoCut::Waiting | VideoCut::Closed => true,
                                VideoCut::Open => cluster_ms >= max_video_lookahead_ms,
                            };
                        if cluster_ms >= stop_cluster_ms && video_settled {
                            cluster_exceeded = true;
                            break;
                        }
                    }
                    ID_SIMPLE_BLOCK if len > 0 && len <= MAX_BLOCK_BYTES => {
                        if let Some(buf) = self.read_block_if_wanted(reader, len, track_numbers)? {
                            self.parse_block_into_frames(
                                &buf,
                                cluster_ts_ticks,
                                None,
                                None,
                                &mut window,
                                track_numbers,
                                &mut frames,
                            )?;
                        }
                    }
                    ID_BLOCK_GROUP => {
                        self.parse_block_group(
                            reader,
                            sub_end,
                            cluster_ts_ticks,
                            &mut window,
                            track_numbers,
                            &mut frames,
                        )?;
                    }
                    _ => {}
                }

                if sub_end <= sub_pos {
                    break;
                }
                seek_to(reader, sub_end)?;
            }

            if cluster_exceeded {
                break;
            }
            if header.size.is_some() {
                seek_to(reader, cluster_end)?;
            }
        }

        Ok(frames)
    }

    /// Reads the blocks of one sparse track (subtitles) whose start lies in
    /// `[start_ms, end_ms)`, as `(start_ns, duration_ns, payload)`.
    ///
    /// Unlike [`Self::read_frames_from_offset`], only the few header bytes of other tracks'
    /// blocks are read before seeking past them, so scanning a window costs little I/O.
    pub fn read_sparse_blocks<R: Read + Seek>(
        &self,
        reader: &mut R,
        track_number: u64,
        start_ms: u64,
        end_ms: u64,
    ) -> CaramelResult<Vec<SparseBlock>> {
        let (header_strip_bytes, zlib_compressed) = self
            .tracks
            .iter()
            .find(|t| t.track_number == track_number)
            .map(|t| (t.header_strip_bytes.clone(), t.zlib_compressed))
            .unwrap_or_default();
        let track = SparseTrack {
            number: track_number,
            header_strip_bytes,
            zlib_compressed,
        };

        // The file's own cue entries for this track, when the index kept them: two small
        // reads per block. Anything odd on that road (an entry that does not lead to a block
        // of the track with the entry's timestamp, a cluster without a timestamp, a read
        // error) falls back to the walk below, which needs no cue entry.
        if let Ok(Some(blocks)) = self.read_sparse_blocks_by_cues(reader, &track, start_ms, end_ms)
        {
            return Ok(blocks);
        }

        // Without them: walk every block of the window, starting one cue point early so a
        // block at the very start of the window is not missed.
        let Some(offset) = self.seek_offset_for_ms(start_ms.saturating_sub(1)) else {
            return Ok(Vec::new());
        };
        seek_to(reader, offset)?;
        let mut out = SparseBlocks::default();
        let mut past_end = false;

        for _ in 0..MAX_CLUSTERS_SCAN {
            let pos = reader.stream_position()?;
            if pos >= self.segment_end {
                break;
            }
            let Ok(header) = read_element_header(reader, self.segment_end) else {
                break;
            };
            if header.id != ID_CLUSTER {
                if header.id == ID_CUES {
                    break;
                }
                match header.data_end(self.segment_end) {
                    Some(end) if end > pos => {
                        seek_to(reader, end)?;
                        continue;
                    }
                    _ => break,
                }
            }
            let cluster_end = header
                .data_end(self.segment_end)
                .unwrap_or(self.segment_end);
            let mut cluster_ts: u64 = 0;

            while reader.stream_position()? < cluster_end {
                let sub_pos = reader.stream_position()?;
                let Ok(sub) = read_element_header(reader, cluster_end) else {
                    break;
                };
                if header.size.is_none()
                    && matches!(
                        sub.id,
                        ID_CLUSTER | ID_CUES | ID_INFO | ID_TRACKS | ID_SEEK_HEAD
                    )
                {
                    seek_to(reader, sub_pos)?;
                    break;
                }
                let sub_end = sub.data_end(cluster_end).unwrap_or(cluster_end);
                let len = sub_end.saturating_sub(sub.data_start);
                match sub.id {
                    ID_CLUSTER_TIMESTAMP if len <= 8 => {
                        cluster_ts = read_uint(reader, len)?;
                        // A line may start a little before the cluster that holds it: the
                        // first cluster past the window is still read, then the walk stops
                        // (CAR-189).
                        past_end =
                            cluster_ts.saturating_mul(self.timestamp_scale) / 1_000_000 >= end_ms;
                    }
                    ID_SIMPLE_BLOCK | ID_BLOCK_GROUP => {
                        self.read_sparse_element(
                            reader, sub, sub_end, &track, cluster_ts, start_ms, end_ms, &mut out,
                        )?;
                    }
                    _ => {}
                }
                if sub_end <= sub_pos {
                    break;
                }
                seek_to(reader, sub_end)?;
            }
            if past_end {
                break;
            }
            if header.size.is_some() {
                seek_to(reader, cluster_end)?;
            }
        }
        Ok(out.blocks)
    }

    /// Whether [`Self::read_sparse_blocks`] reaches the blocks of `track_number` by jumping to
    /// each of them, so that a small read buffer serves it best.
    pub fn jumps_to_subtitle_blocks(&self, track_number: u64) -> bool {
        !self.subtitle_cues_of(track_number).is_empty()
    }

    /// How many `Cues` entries of a subtitle track the index kept.
    pub fn subtitle_cue_count(&self) -> usize {
        self.subtitle_cues.len()
    }

    fn subtitle_cues_of(&self, track_number: u64) -> &[SubtitleBlockCue] {
        let from = self
            .subtitle_cues
            .partition_point(|c| c.track_number < track_number);
        let to = self
            .subtitle_cues
            .partition_point(|c| c.track_number <= track_number);
        self.subtitle_cues.get(from..to).unwrap_or_default()
    }

    /// Reads the blocks of a subtitle track through the track's own `Cues` entries: one
    /// entry, one block.
    ///
    /// `Ok(None)` when the index kept no entry for the track, or when an entry of the
    /// window does not lead to a block of the track that carries the entry's timestamp:
    /// the caller then walks the window instead.
    ///
    /// Every entry must lie further in the file than what was read before it: the reads
    /// only go forward, whatever the file claims. And a block of the track that sits right
    /// behind a block just read must have the next entry for itself: a file that indexes
    /// only the first of several blocks written together is walked. The last entry before
    /// the window is followed too, for that check alone: the block behind it may be a
    /// line of the window.
    fn read_sparse_blocks_by_cues<R: Read + Seek>(
        &self,
        reader: &mut R,
        track: &SparseTrack,
        start_ms: u64,
        end_ms: u64,
    ) -> CaramelResult<Option<Vec<SparseBlock>>> {
        let cues = self.subtitle_cues_of(track.number);
        if cues.is_empty() {
            return Ok(None);
        }
        let mut out = SparseBlocks::default();

        // The cluster being read: (offset, start of its data, end of its data, timestamp).
        let mut cluster: Option<(u64, u64, u64, u64)> = None;
        // Where the entries have led so far: the next one must lead further.
        let mut read_up_to: u64 = 0;

        // The same sum as for the block itself (`push_sparse`), which must carry this very
        // timestamp: the entries of the window are the blocks of the window.
        let cue_ms = |cue: &SubtitleBlockCue| {
            cue.timestamp_ticks.saturating_mul(self.timestamp_scale) / 1_000_000
        };
        let in_window = |cue: &SubtitleBlockCue| (start_ms..end_ms).contains(&cue_ms(cue));
        // The last entry before the window, in the file as in time: followed without
        // keeping its block.
        let first_in_window = cues.iter().position(in_window).unwrap_or(cues.len());
        let before_window = cues
            .get(..first_in_window)
            .unwrap_or_default()
            .iter()
            .rposition(|cue| cue_ms(cue) < start_ms);

        // Sorted by place in the file: the blocks come out in file order, like the walk.
        for (i, cue) in cues.iter().enumerate() {
            let (start_ms, end_ms) = if Some(i) == before_window {
                (0, 0)
            } else if in_window(cue) {
                (start_ms, end_ms)
            } else {
                continue;
            };
            let (data_start, cluster_end, cluster_ts) = match cluster {
                Some((offset, data_start, end, ts)) if offset == cue.cluster_offset => {
                    (data_start, end, ts)
                }
                _ => {
                    if cue.cluster_offset < read_up_to {
                        return Ok(None);
                    }
                    seek_to(reader, cue.cluster_offset)?;
                    let header = read_element_header(reader, self.segment_end)?;
                    if header.id != ID_CLUSTER {
                        return Ok(None);
                    }
                    let end = header
                        .data_end(self.segment_end)
                        .unwrap_or(self.segment_end);
                    let Some(ts) = peek_cluster_timestamp_ticks(reader, end)? else {
                        return Ok(None);
                    };
                    cluster = Some((cue.cluster_offset, header.data_start, end, ts));
                    read_up_to = reader.stream_position()?;
                    (header.data_start, end, ts)
                }
            };

            let block_pos = match data_start.checked_add(cue.relative_position) {
                Some(pos) if pos >= read_up_to && pos < cluster_end => pos,
                _ => return Ok(None),
            };
            seek_to(reader, block_pos)?;
            let sub = read_element_header(reader, cluster_end)?;
            let sub_end = match sub.data_end(cluster_end) {
                Some(end) if matches!(sub.id, ID_SIMPLE_BLOCK | ID_BLOCK_GROUP) => end,
                _ => return Ok(None),
            };
            let ticks = self.read_sparse_element(
                reader, sub, sub_end, track, cluster_ts, start_ms, end_ms, &mut out,
            )?;
            if ticks != Some(cue.timestamp_ticks) {
                return Ok(None);
            }
            read_up_to = sub_end;

            // The element right behind: when it is a block of the track too, the next entry
            // must be the one that names it.
            if sub_end < cluster_end {
                seek_to(reader, sub_end)?;
                if let Ok(next) = read_element_header(reader, cluster_end)
                    && matches!(next.id, ID_SIMPLE_BLOCK | ID_BLOCK_GROUP)
                    && let Some(next_end) = next.data_end(cluster_end)
                {
                    let of_track = self
                        .read_sparse_element(
                            reader,
                            next,
                            next_end,
                            track,
                            cluster_ts,
                            0,
                            0,
                            &mut SparseBlocks::default(),
                        )
                        .is_ok_and(|ticks| ticks.is_some());
                    let has_its_entry = cues.get(i + 1).is_some_and(|following| {
                        following.cluster_offset == cue.cluster_offset
                            && data_start.checked_add(following.relative_position) == Some(sub_end)
                    });
                    if of_track && !has_its_entry {
                        return Ok(None);
                    }
                }
            }
        }
        Ok(Some(out.blocks))
    }

    /// Reads the cluster element `sub` (a `SimpleBlock` or a `BlockGroup`) when it holds a
    /// block of `track`, and adds it to `out` if it starts in `[start_ms, end_ms)`.
    ///
    /// Returns the timestamp of the block, in `TimestampScale` units, when it was a block
    /// of that track. Of another track's block only the track number is read. The reader
    /// is left somewhere inside the element.
    #[expect(
        clippy::too_many_arguments,
        reason = "hot block-parsing path: reader state is passed explicitly to avoid a per-block struct"
    )]
    fn read_sparse_element<R: Read + Seek>(
        &self,
        reader: &mut R,
        sub: EbmlHeader,
        sub_end: u64,
        track: &SparseTrack,
        cluster_ts: u64,
        start_ms: u64,
        end_ms: u64,
        out: &mut SparseBlocks,
    ) -> CaramelResult<Option<u64>> {
        let len = sub_end.saturating_sub(sub.data_start);
        let (block, duration) = if sub.id == ID_SIMPLE_BLOCK {
            (self.read_block_if_track(reader, len, track.number)?, None)
        } else {
            let mut block = None;
            let mut duration = None;
            while reader.stream_position()? < sub_end {
                let g_pos = reader.stream_position()?;
                let Ok(g) = read_element_header(reader, sub_end) else {
                    break;
                };
                let g_end = g.data_end(sub_end).unwrap_or(sub_end);
                let g_len = g_end.saturating_sub(g.data_start);
                match g.id {
                    ID_BLOCK => {
                        block = self.read_block_if_track(reader, g_len, track.number)?;
                        if block.is_none() {
                            break;
                        }
                    }
                    ID_BLOCK_DURATION if g_len <= 8 => {
                        duration =
                            Some(read_uint(reader, g_len)?.saturating_mul(self.timestamp_scale));
                    }
                    _ => {}
                }
                if g_end <= g_pos {
                    break;
                }
                seek_to(reader, g_end)?;
            }
            (block, duration)
        };
        let Some(block) = block else {
            return Ok(None);
        };
        let ticks = self.push_sparse(
            &block,
            cluster_ts,
            duration,
            &track.header_strip_bytes,
            track.zlib_compressed,
            start_ms,
            end_ms,
            out,
        );
        out.check_budget()?;
        Ok(ticks)
    }

    /// Seeks directly to the nearest keyframe at or before `ts_ms` (or the first keyframe in
    /// the file if `ts_ms` precedes the first cue) for `track_number`, reading ONLY that single
    /// keyframe packet without scanning subsequent frames or other tracks.
    pub fn read_nearest_keyframe<R: Read + Seek>(
        &self,
        reader: &mut R,
        track_number: u64,
        ts_ms: u64,
    ) -> CaramelResult<Option<MkvFrame>> {
        let Some(start_offset) = self.seek_offset_for_ms(ts_ms) else {
            return Ok(None);
        };
        let Some(track) = self.tracks.iter().find(|t| t.track_number == track_number) else {
            return Ok(None);
        };
        let kind = track.kind;
        let prefix = track.header_strip_bytes.clone();
        let default_dur = track.default_duration_ns;

        seek_to(reader, start_offset)?;

        // Bound cluster scan to avoid ever scanning a huge file if a cue is malformed.
        const MAX_KEYFRAME_CLUSTERS: usize = 64;
        for _ in 0..MAX_KEYFRAME_CLUSTERS {
            let pos = reader.stream_position()?;
            if pos >= self.segment_end {
                break;
            }
            let Ok(header) = read_element_header(reader, self.segment_end) else {
                break;
            };
            if header.id != ID_CLUSTER {
                if header.id == ID_CUES {
                    break;
                }
                match header.data_end(self.segment_end) {
                    Some(end) if end > pos => {
                        seek_to(reader, end)?;
                        continue;
                    }
                    _ => break,
                }
            }

            let cluster_end = header
                .data_end(self.segment_end)
                .unwrap_or(self.segment_end);
            let mut cluster_ts: u64 = 0;

            while reader.stream_position()? < cluster_end {
                let sub_pos = reader.stream_position()?;
                let Ok(sub) = read_element_header(reader, cluster_end) else {
                    break;
                };
                if header.size.is_none()
                    && matches!(
                        sub.id,
                        ID_CLUSTER | ID_CUES | ID_INFO | ID_TRACKS | ID_SEEK_HEAD
                    )
                {
                    seek_to(reader, sub_pos)?;
                    break;
                }
                let sub_end = sub.data_end(cluster_end).unwrap_or(cluster_end);
                let len = sub_end.saturating_sub(sub.data_start);

                match sub.id {
                    ID_CLUSTER_TIMESTAMP if len <= 8 => {
                        cluster_ts = read_uint(reader, len)?;
                    }
                    ID_SIMPLE_BLOCK => {
                        if let Some(block) = self.read_block_if_track(reader, len, track_number)?
                            && let Some(frame) = self.extract_keyframe_from_block(
                                &block,
                                cluster_ts,
                                default_dur,
                                None,
                                track_number,
                                kind,
                                &prefix,
                            )
                        {
                            return Ok(Some(frame));
                        }
                    }
                    ID_BLOCK_GROUP => {
                        let mut block = None;
                        let mut duration = default_dur;
                        let mut has_reference = false;
                        while reader.stream_position()? < sub_end {
                            let g_pos = reader.stream_position()?;
                            let Ok(g) = read_element_header(reader, sub_end) else {
                                break;
                            };
                            let g_end = g.data_end(sub_end).unwrap_or(sub_end);
                            let g_len = g_end.saturating_sub(g.data_start);
                            match g.id {
                                ID_BLOCK => {
                                    block =
                                        self.read_block_if_track(reader, g_len, track_number)?;
                                    if block.is_none() {
                                        break;
                                    }
                                }
                                ID_BLOCK_DURATION if g_len <= 8 => {
                                    duration = Some(
                                        read_uint(reader, g_len)?
                                            .saturating_mul(self.timestamp_scale),
                                    );
                                }
                                ID_REFERENCE_BLOCK => {
                                    has_reference = true;
                                }
                                _ => {}
                            }
                            if g_end <= g_pos {
                                break;
                            }
                            seek_to(reader, g_end)?;
                        }
                        if let Some(block) = block
                            && let Some(frame) = self.extract_keyframe_from_block(
                                &block,
                                cluster_ts,
                                duration,
                                Some(!has_reference),
                                track_number,
                                kind,
                                &prefix,
                            )
                        {
                            return Ok(Some(frame));
                        }
                    }
                    _ => {}
                }

                if sub_end <= sub_pos {
                    break;
                }
                seek_to(reader, sub_end)?;
            }

            if header.size.is_some() {
                seek_to(reader, cluster_end)?;
            }
        }

        Ok(None)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "hot block-parsing path: reader state is passed explicitly to avoid a per-block struct"
    )]
    fn extract_keyframe_from_block(
        &self,
        block: &[u8],
        cluster_ts: u64,
        duration_ns: Option<u64>,
        block_group_keyframe: Option<bool>,
        track_number: u64,
        kind: TrackKind,
        prefix: &[u8],
    ) -> Option<MkvFrame> {
        let (_, consumed) = read_slice_vint(block).ok()?;
        if block.len() < consumed + 3 {
            return None;
        }
        let rel = i16::from_be_bytes([block[consumed], block[consumed + 1]]);
        let flags = block[consumed + 2];
        let is_keyframe = block_group_keyframe.unwrap_or((flags & 0x80) != 0);
        if !is_keyframe {
            return None;
        }
        let ticks = (cluster_ts as i64).saturating_add(i64::from(rel)).max(0) as u64;
        let pts_ns = ticks.saturating_mul(self.timestamp_scale);
        let payload = &block[consumed + 3..];
        let lacing = (flags >> 1) & 0x03;
        let first_slice = if lacing == 0 {
            payload
        } else {
            let slices = split_laced_frames(payload, lacing).ok()?;
            *slices.first()?
        };
        let mut data = Vec::with_capacity(prefix.len() + first_slice.len());
        data.extend_from_slice(prefix);
        data.extend_from_slice(first_slice);
        Some(MkvFrame {
            track_number,
            kind,
            pts_ns,
            duration_ns,
            is_keyframe: true,
            data,
        })
    }

    /// Reads a (Simple)Block body of `len` bytes if it belongs to `track_number`; otherwise
    /// reads only its track number and returns `None`.
    fn read_block_if_track<R: Read + Seek>(
        &self,
        reader: &mut R,
        len: u64,
        track_number: u64,
    ) -> CaramelResult<Option<Vec<u8>>> {
        if len == 0 || len > MAX_BLOCK_BYTES {
            return Ok(None);
        }
        let mut head = [0u8; 8];
        let n = usize::try_from(len.min(8)).unwrap_or(8);
        reader.read_exact(&mut head[..n])?;
        let Ok((num, _)) = read_slice_vint(&head[..n]) else {
            return Ok(None);
        };
        if num != track_number {
            return Ok(None);
        }
        let mut buf = vec![0u8; len as usize];
        buf[..n].copy_from_slice(&head[..n]);
        reader.read_exact(&mut buf[n..])?;
        Ok(Some(buf))
    }

    /// Reads a (Simple)Block body of `len` bytes when its track is one of `track_numbers`.
    /// Otherwise only its track number is read and `None` comes back: the caller then
    /// jumps over the body. Converting the sound of a 4K film used to read (and allocate)
    /// every video frame of the segment just to drop it.
    fn read_block_if_wanted<R: Read + Seek>(
        &self,
        reader: &mut R,
        len: u64,
        track_numbers: &[u64],
    ) -> CaramelResult<Option<Vec<u8>>> {
        let mut head = [0u8; 8];
        let n = usize::try_from(len.min(8)).unwrap_or(8);
        reader.read_exact(&mut head[..n])?;
        // A track number never takes more than 8 bytes: same answer as on the whole block.
        let (track_number, _) = read_slice_vint(&head[..n])?;
        if !track_numbers.contains(&track_number) {
            return Ok(None);
        }
        let mut buf = vec![0u8; len as usize];
        buf[..n].copy_from_slice(&head[..n]);
        reader.read_exact(&mut buf[n..])?;
        Ok(Some(buf))
    }

    /// Adds a block of a sparse track to `out` when it starts in `[start_ms, end_ms)`.
    /// Returns its timestamp in `TimestampScale` units (`None`: no readable block header).
    #[expect(
        clippy::too_many_arguments,
        reason = "hot block-parsing path: reader state is passed explicitly to avoid a per-block struct"
    )]
    fn push_sparse(
        &self,
        block: &[u8],
        cluster_ts: u64,
        duration_ns: Option<u64>,
        prefix: &[u8],
        zlib_compressed: bool,
        start_ms: u64,
        end_ms: u64,
        out: &mut SparseBlocks,
    ) -> Option<u64> {
        let (_, consumed) = read_slice_vint(block).ok()?;
        if block.len() < consumed + 3 {
            return None;
        }
        let rel = i16::from_be_bytes([block[consumed], block[consumed + 1]]);
        let ticks = (cluster_ts as i64).saturating_add(i64::from(rel)).max(0) as u64;
        let start_ns = ticks.saturating_mul(self.timestamp_scale);
        let ms = start_ns / 1_000_000;
        if ms < start_ms || ms >= end_ms {
            return Some(ticks);
        }
        let mut data = prefix.to_vec();
        data.extend_from_slice(&block[consumed + 3..]);
        if zlib_compressed {
            // Read one byte past the limit so an oversized frame is rejected instead of
            // silently truncated; a frame that fails to inflate is dropped, never passed on
            // still compressed.
            // Never inflated past what the whole read may still keep either.
            let allowance = out.allowance();
            let mut decoder = flate2::read::ZlibDecoder::new(data.as_slice()).take(allowance + 1);
            let mut decompressed = Vec::new();
            match decoder.read_to_end(&mut decompressed) {
                Ok(n) if (n as u64) <= allowance => data = decompressed,
                // Over the block limit: dropped, as before. Over the read's budget: counted,
                // so the caller refuses the read instead of returning a track cut short.
                Ok(n) if allowance < MAX_BLOCK_BYTES => {
                    out.bytes = out.bytes.saturating_add(n as u64);
                    return Some(ticks);
                }
                _ => return Some(ticks),
            }
        }
        out.bytes = out.bytes.saturating_add(data.len() as u64);
        out.blocks.push((start_ns, duration_ns, data));
        Some(ticks)
    }

    fn parse_block_group<R: Read + Seek>(
        &self,
        reader: &mut R,
        end: u64,
        cluster_ts_ticks: u64,
        window: &mut FrameWindow,
        track_numbers: &[u64],
        frames: &mut Vec<MkvFrame>,
    ) -> CaramelResult<()> {
        let mut block_data: Option<Vec<u8>> = None;
        let mut block_duration_ns: Option<u64> = None;
        let mut has_reference = false;

        while reader.stream_position()? < end {
            let sub_pos = reader.stream_position()?;
            let Ok(sub) = read_element_header(reader, end) else {
                break;
            };
            let sub_end = sub.data_end(end).unwrap_or(end);
            let len = sub_end.saturating_sub(sub.data_start);

            match sub.id {
                ID_BLOCK if len > 0 && len <= MAX_BLOCK_BYTES => {
                    block_data = self.read_block_if_wanted(reader, len, track_numbers)?;
                }
                ID_BLOCK_DURATION if len <= 8 => {
                    let ticks = read_uint(reader, len)?;
                    block_duration_ns = Some(ticks.saturating_mul(self.timestamp_scale));
                }
                ID_REFERENCE_BLOCK => {
                    has_reference = true;
                }
                _ => {}
            }

            if sub_end <= sub_pos {
                break;
            }
            seek_to(reader, sub_end)?;
        }

        if let Some(buf) = block_data {
            self.parse_block_into_frames(
                &buf,
                cluster_ts_ticks,
                block_duration_ns,
                Some(!has_reference),
                window,
                track_numbers,
                frames,
            )?;
        }

        Ok(())
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "hot block-parsing path: reader state is passed explicitly to avoid a per-block struct"
    )]
    fn parse_block_into_frames(
        &self,
        buf: &[u8],
        cluster_ts_ticks: u64,
        block_duration_ns: Option<u64>,
        block_group_keyframe: Option<bool>,
        window: &mut FrameWindow,
        track_numbers: &[u64],
        out: &mut Vec<MkvFrame>,
    ) -> CaramelResult<()> {
        let (track_num, consumed) = read_slice_vint(buf)?;
        if !track_numbers.contains(&track_num) {
            return Ok(());
        }
        if buf.len() < consumed + 3 {
            return Ok(());
        }

        let Some(track) = self.tracks.iter().find(|t| t.track_number == track_num) else {
            return Ok(());
        };

        let rel_ts = i16::from_be_bytes([buf[consumed], buf[consumed + 1]]);
        let flags = buf[consumed + 2];
        let is_keyframe = block_group_keyframe.unwrap_or((flags & 0x80) != 0);
        let lacing = (flags >> 1) & 0x03;
        let payload = &buf[consumed + 3..];

        let base_ticks = (cluster_ts_ticks as i64).saturating_add(i64::from(rel_ts));
        let base_pts_ns = (base_ticks.max(0) as u64).saturating_mul(self.timestamp_scale);

        let slices = split_laced_frames(payload, lacing)?;
        let count = slices.len() as u64;
        if count == 0 {
            return Ok(());
        }

        let explicit_dur_ns = block_duration_ns
            .map(|d| d / count)
            .or(track.default_duration_ns);
        let sample_rate = u64::from(track.sample_rate.unwrap_or(48_000).max(1));

        let mut offset_ns = 0u64;
        for (i, frame_slice) in slices.into_iter().enumerate() {
            // Laced audio without BlockDuration/DefaultDuration: use the codec's frame length so
            // laced frames do not all share the block timestamp. E-AC-3 syncframes carry 1, 2,
            // 3 or 6 blocks of 256 samples, read from each frame's header.
            let frame_dur_ns = explicit_dur_ns.or_else(|| {
                let samples = match (track.kind, &track.codec) {
                    (TrackKind::Audio, MkvCodec::Aac) => 1024,
                    (TrackKind::Audio, MkvCodec::Ac3) => 1536,
                    (TrackKind::Audio, MkvCodec::Eac3) => {
                        let mut head = [0u8; 5];
                        let prefix = &track.header_strip_bytes;
                        for (dst, src) in
                            head.iter_mut().zip(prefix.iter().chain(frame_slice.iter()))
                        {
                            *dst = *src;
                        }
                        u64::from(crate::remux::ac3::eac3_frame_samples(&head).unwrap_or(1536))
                    }
                    _ => return None,
                };
                Some(samples * 1_000_000_000 / sample_rate)
            });
            let pts_ns = base_pts_ns.saturating_add(offset_ns);
            offset_ns = offset_ns.saturating_add(frame_dur_ns.unwrap_or(0));
            // An empty laced slice is no frame of any codec: giving each one its restored
            // header would turn a block of a few bytes into hundreds of frames.
            if frame_slice.is_empty() && lacing != 0 {
                continue;
            }
            if !window.accepts(track.kind, pts_ns, is_keyframe && i == 0) {
                continue;
            }
            charge_window_frame(
                &mut window.kept_bytes,
                track.header_strip_bytes.len() + frame_slice.len(),
            )?;

            let mut data = Vec::with_capacity(track.header_strip_bytes.len() + frame_slice.len());
            if !track.header_strip_bytes.is_empty() {
                data.extend_from_slice(&track.header_strip_bytes);
            }
            data.extend_from_slice(frame_slice);

            out.push(MkvFrame {
                track_number: track_num,
                kind: track.kind,
                pts_ns,
                duration_ns: frame_dur_ns,
                is_keyframe: is_keyframe && i == 0,
                data,
            });
        }

        Ok(())
    }
}

/// Longest GOP tail (in ms) a segment reads past its end to reach the next keyframe.
const MAX_VIDEO_LOOKAHEAD_MS: u64 = 30_000;

/// Tolerance when matching a keyframe against a segment boundary: Cue times are rounded
/// down to whole milliseconds, so a keyframe may sit just after its boundary.
const BOUNDARY_TOLERANCE_NS: u64 = 1_000_000;

/// Decode-order state of the video cut for one segment window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VideoCut {
    /// Waiting for the keyframe that opens the segment.
    Waiting,
    /// Collecting every video frame in decode order.
    Open,
    /// The keyframe that opens the next segment was reached.
    Closed,
}

/// Selects which frames belong to a segment `[start_ns, end_ns)`.
#[derive(Debug)]
struct FrameWindow {
    start_ns: u64,
    end_ns: u64,
    video: VideoCut,
    /// What the frames kept so far cost, see [`charge_window_frame`].
    kept_bytes: u64,
}

impl FrameWindow {
    fn new(start_ms: u64, end_ms: u64) -> Self {
        Self {
            start_ns: start_ms.saturating_mul(1_000_000),
            end_ns: end_ms.saturating_mul(1_000_000),
            video: VideoCut::Waiting,
            kept_bytes: 0,
        }
    }

    fn reaches(pts_ns: u64, boundary_ns: u64) -> bool {
        pts_ns.saturating_add(BOUNDARY_TOLERANCE_NS) > boundary_ns
    }

    /// Returns `true` if a frame of `kind` at `pts_ns` belongs to this window.
    fn accepts(&mut self, kind: TrackKind, pts_ns: u64, is_keyframe: bool) -> bool {
        if kind != TrackKind::Video {
            return pts_ns >= self.start_ns && pts_ns < self.end_ns;
        }
        match self.video {
            VideoCut::Waiting => {
                if is_keyframe
                    && Self::reaches(pts_ns, self.start_ns)
                    && !Self::reaches(pts_ns, self.end_ns)
                {
                    self.video = VideoCut::Open;
                    true
                } else {
                    false
                }
            }
            VideoCut::Open => {
                if is_keyframe && Self::reaches(pts_ns, self.end_ns) {
                    self.video = VideoCut::Closed;
                    false
                } else {
                    true
                }
            }
            VideoCut::Closed => false,
        }
    }
}

/// Splits a Matroska block payload into individual frames according to its lacing mode:
/// - `0`: no lacing
/// - `1`: Xiph lacing
/// - `2`: fixed-size lacing
/// - `3`: EBML lacing
fn split_laced_frames(payload: &[u8], lacing: u8) -> CaramelResult<Vec<&[u8]>> {
    if lacing == 0 {
        return Ok(vec![payload]);
    }
    if payload.is_empty() {
        return Ok(Vec::new());
    }

    let num_frames = usize::from(payload[0]) + 1;
    let mut cursor = 1usize;

    match lacing {
        // Xiph lacing
        1 => {
            let mut sizes = Vec::with_capacity(num_frames);
            let mut total = 0usize;
            for _ in 0..num_frames - 1 {
                let mut frame_size = 0usize;
                loop {
                    if cursor >= payload.len() {
                        return Err(CaramelError::Validation("truncated Xiph lacing".into()));
                    }
                    let b = payload[cursor];
                    cursor += 1;
                    frame_size = frame_size.saturating_add(usize::from(b));
                    if b != 255 {
                        break;
                    }
                }
                sizes.push(frame_size);
                total = total.saturating_add(frame_size);
            }
            let remaining = payload.len().saturating_sub(cursor);
            if total > remaining {
                return Err(CaramelError::Validation(
                    "Xiph lacing frame sizes exceed payload".into(),
                ));
            }
            sizes.push(remaining - total);

            let mut frames = Vec::with_capacity(num_frames);
            for sz in sizes {
                let end = cursor.saturating_add(sz).min(payload.len());
                frames.push(&payload[cursor..end]);
                cursor = end;
            }
            Ok(frames)
        }
        // Fixed-size lacing
        2 => {
            let remaining = payload.len().saturating_sub(cursor);
            if !remaining.is_multiple_of(num_frames) {
                return Err(CaramelError::Validation(
                    "fixed-size lacing payload not divisible by frame count".into(),
                ));
            }
            let frame_size = remaining / num_frames;
            let mut frames = Vec::with_capacity(num_frames);
            for _ in 0..num_frames {
                frames.push(&payload[cursor..cursor + frame_size]);
                cursor += frame_size;
            }
            Ok(frames)
        }
        // EBML lacing
        3 => {
            let mut sizes = Vec::with_capacity(num_frames);
            let mut total = 0usize;
            let mut prev_size: i64 = 0;

            for i in 0..num_frames - 1 {
                if cursor >= payload.len() {
                    return Err(CaramelError::Validation("truncated EBML lacing".into()));
                }
                let (val, len) = read_slice_vint(&payload[cursor..])?;
                cursor += len;
                let frame_size: i64 = if i == 0 {
                    val as i64
                } else {
                    // Signed VINT bias: 2^(7*len - 1) - 1
                    let bias = (1i64 << (7 * len - 1)) - 1;
                    let delta = (val as i64) - bias;
                    prev_size + delta
                };
                if frame_size < 0 {
                    return Err(CaramelError::Validation(
                        "negative EBML lacing frame size".into(),
                    ));
                }
                prev_size = frame_size;
                let sz = frame_size as usize;
                sizes.push(sz);
                total = total.saturating_add(sz);
            }

            let remaining = payload.len().saturating_sub(cursor);
            if total > remaining {
                return Err(CaramelError::Validation(
                    "EBML lacing frame sizes exceed payload".into(),
                ));
            }
            sizes.push(remaining - total);

            let mut frames = Vec::with_capacity(num_frames);
            for sz in sizes {
                let end = cursor.saturating_add(sz).min(payload.len());
                frames.push(&payload[cursor..end]);
                cursor = end;
            }
            Ok(frames)
        }
        _ => Ok(vec![payload]),
    }
}

fn read_slice_vint(buf: &[u8]) -> CaramelResult<(u64, usize)> {
    let Some(&b0) = buf.first() else {
        return Err(CaramelError::Validation("empty VINT slice".into()));
    };
    if b0 == 0 {
        return Err(CaramelError::Validation("invalid VINT 0x00".into()));
    }
    let leading_zeros = b0.leading_zeros() as usize;
    let len = leading_zeros + 1;
    if buf.len() < len {
        return Err(CaramelError::Validation("truncated VINT slice".into()));
    }
    let mask = if leading_zeros == 7 {
        0u8
    } else {
        0xFFu8 >> (leading_zeros + 1)
    };
    let mut value = u64::from(b0 & mask);
    for &b in &buf[1..len] {
        value = (value << 8) | u64::from(b);
    }
    Ok((value, len))
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct EbmlHeader {
    pub(crate) id: u32,
    pub(crate) size: Option<u64>,
    pub(crate) data_start: u64,
}

impl EbmlHeader {
    pub(crate) fn data_end(self, parent_end: u64) -> Option<u64> {
        self.size
            .map(|sz| self.data_start.saturating_add(sz).min(parent_end))
    }
}

fn parse_seek_head<R: Read + Seek>(
    reader: &mut R,
    end: u64,
    segment_data_start: u64,
    targets: &mut Vec<(u32, u64)>,
) -> CaramelResult<()> {
    for _ in 0..MAX_HEADER_ELEMENTS {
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
                        seek_id = u32::try_from(read_uint(reader, len)?).ok();
                    }
                    ID_SEEK_POSITION if len <= 8 => {
                        seek_pos = Some(read_uint(reader, len)?);
                    }
                    _ => {}
                }
                seek_to(reader, sub_end)?;
            }
            if let (Some(id), Some(rel)) = (seek_id, seek_pos)
                && matches!(
                    id,
                    ID_INFO | ID_TRACKS | ID_CUES | ID_ATTACHMENTS | ID_SEEK_HEAD
                )
                && let Some(abs) = segment_data_start.checked_add(rel)
            {
                targets.push((id, abs));
            }
        }
        seek_to(reader, elem_end)?;
    }
    Ok(())
}

fn parse_info<R: Read + Seek>(
    reader: &mut R,
    end: u64,
) -> CaramelResult<(Option<u64>, Option<f64>, Option<String>)> {
    let mut timestamp_scale = None;
    let mut duration = None;
    let mut muxing_app = None;
    for _ in 0..MAX_HEADER_ELEMENTS {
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
            ID_MUXING_APP if len <= 256 => {
                muxing_app = Some(read_string(reader, len)?);
            }
            _ => {}
        }
        seek_to(reader, elem_end)?;
    }
    Ok((timestamp_scale, duration, muxing_app))
}

fn parse_tracks<R: Read + Seek>(reader: &mut R, end: u64) -> CaramelResult<Vec<MkvTrack>> {
    let mut tracks = Vec::new();
    for _ in 0..MAX_HEADER_ELEMENTS {
        let pos = reader.stream_position()?;
        if pos >= end {
            break;
        }
        let header = read_element_header(reader, end)?;
        let elem_end = header.data_end(end).unwrap_or(end);
        if header.id == ID_TRACK_ENTRY
            && let Some(track) = parse_track_entry(reader, elem_end)?
        {
            tracks.push(track);
        }
        seek_to(reader, elem_end)?;
    }
    Ok(tracks)
}

fn parse_track_entry<R: Read + Seek>(reader: &mut R, end: u64) -> CaramelResult<Option<MkvTrack>> {
    let mut track_number: Option<u64> = None;
    let mut track_type: Option<u64> = None;
    let mut codec_id: Option<String> = None;
    let mut codec_private: Vec<u8> = Vec::new();
    let mut default_duration_ns: Option<u64> = None;
    let mut is_default = true;
    let mut language: Option<String> = None;
    let mut language_bcp47: Option<String> = None;
    let mut name: Option<String> = None;
    let mut width: Option<u32> = None;
    let mut height: Option<u32> = None;
    let mut sample_rate: Option<u32> = None;
    let mut output_sample_rate: Option<u32> = None;
    let mut channels: Option<u16> = None;
    let mut bit_depth: Option<u16> = None;
    let mut header_strip_bytes: Vec<u8> = Vec::new();
    let mut zlib_compressed = false;
    let mut dv_config: Option<Vec<u8>> = None;
    let mut codec_delay_ns = 0u64;

    for _ in 0..MAX_HEADER_ELEMENTS {
        let pos = reader.stream_position()?;
        if pos >= end {
            break;
        }
        let header = read_element_header(reader, end)?;
        let elem_end = header.data_end(end).unwrap_or(end);
        let len = elem_end.saturating_sub(header.data_start);

        match header.id {
            ID_TRACK_NUMBER if len <= 8 => {
                track_number = Some(read_uint(reader, len)?);
            }
            ID_TRACK_TYPE if len <= 8 => {
                track_type = Some(read_uint(reader, len)?);
            }
            ID_FLAG_DEFAULT if len <= 8 => {
                is_default = read_uint(reader, len)? != 0;
            }
            ID_DEFAULT_DURATION if len <= 8 => {
                default_duration_ns = Some(read_uint(reader, len)?);
            }
            ID_CODEC_DELAY if len <= 8 => {
                codec_delay_ns = read_uint(reader, len)?;
            }
            ID_CODEC_ID => {
                codec_id = Some(read_string(reader, len)?);
            }
            ID_CODEC_PRIVATE if len <= MAX_CODEC_PRIVATE_BYTES => {
                let mut buf = vec![0u8; len as usize];
                reader.read_exact(&mut buf)?;
                codec_private = buf;
            }
            ID_NAME => {
                let raw = read_string(reader, len)?;
                if !raw.trim().is_empty() {
                    name = Some(raw.trim().to_string());
                }
            }
            ID_LANGUAGE => {
                let raw = read_string(reader, len)?;
                if !raw.trim().is_empty() {
                    language = Some(raw.trim().to_ascii_lowercase());
                }
            }
            ID_LANGUAGE_BCP47 => {
                let raw = read_string(reader, len)?;
                if !raw.trim().is_empty() {
                    language_bcp47 = Some(raw.trim().to_ascii_lowercase());
                }
            }
            ID_VIDEO => {
                parse_video_element(reader, elem_end, &mut width, &mut height)?;
            }
            ID_AUDIO => {
                parse_audio_element(
                    reader,
                    elem_end,
                    &mut sample_rate,
                    &mut output_sample_rate,
                    &mut channels,
                    &mut bit_depth,
                )?;
            }
            ID_CONTENT_ENCODINGS => {
                let (stripped, is_zlib) = parse_content_encodings(reader, elem_end)?;
                if let Some(bytes) = stripped {
                    header_strip_bytes = bytes;
                }
                if is_zlib {
                    zlib_compressed = true;
                }
            }
            ID_BLOCK_ADDITION_MAPPING => {
                if let Some(cfg) = parse_block_addition_mapping(reader, elem_end)? {
                    dv_config = Some(cfg);
                }
            }
            _ => {}
        }
        seek_to(reader, elem_end)?;
    }

    let kind = match track_type {
        Some(1) => TrackKind::Video,
        Some(2) => TrackKind::Audio,
        Some(17) => TrackKind::Subtitle,
        _ => return Ok(None),
    };
    let Some(track_number) = track_number else {
        return Ok(None);
    };
    let codec_id_str = codec_id.unwrap_or_default();
    let codec = MkvCodec::from_codec_id(&codec_id_str);

    Ok(Some(MkvTrack {
        track_number,
        kind,
        codec,
        codec_id: codec_id_str,
        codec_private,
        default_duration_ns,
        is_default,
        language: language_bcp47.or(language),
        name,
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
        sample_rate: if kind == TrackKind::Audio {
            Some(output_sample_rate.or(sample_rate).unwrap_or(48_000))
        } else {
            None
        },
        channels: if kind == TrackKind::Audio {
            Some(channels.unwrap_or(2))
        } else {
            None
        },
        bit_depth: if kind == TrackKind::Audio {
            bit_depth
        } else {
            None
        },
        header_strip_bytes,
        zlib_compressed,
        dv_config,
        codec_delay_ns,
        quarter_turns: 0,
    }))
}

fn parse_block_addition_mapping<R: Read + Seek>(
    reader: &mut R,
    end: u64,
) -> CaramelResult<Option<Vec<u8>>> {
    let mut add_type: Option<u64> = None;
    let mut extra_data: Option<Vec<u8>> = None;

    for _ in 0..MAX_HEADER_ELEMENTS {
        let pos = reader.stream_position()?;
        if pos >= end {
            break;
        }
        let header = read_element_header(reader, end)?;
        let elem_end = header.data_end(end).unwrap_or(end);
        let len = elem_end.saturating_sub(header.data_start);

        match header.id {
            ID_BLOCK_ADD_ID_TYPE if len <= 8 => {
                add_type = Some(read_uint(reader, len)?);
            }
            ID_BLOCK_ADD_ID_EXTRA_DATA if len <= MAX_LEAF_BYTES => {
                let mut buf = vec![0u8; len as usize];
                reader.read_exact(&mut buf)?;
                extra_data = Some(buf);
            }
            _ => {}
        }
        seek_to(reader, elem_end)?;
    }

    if matches!(add_type, Some(DV_BLOCK_ADD_DVCC | DV_BLOCK_ADD_DVVC)) {
        Ok(extra_data.filter(|d| d.len() >= 5))
    } else {
        Ok(None)
    }
}

fn parse_video_element<R: Read + Seek>(
    reader: &mut R,
    end: u64,
    width: &mut Option<u32>,
    height: &mut Option<u32>,
) -> CaramelResult<()> {
    for _ in 0..MAX_HEADER_ELEMENTS {
        let pos = reader.stream_position()?;
        if pos >= end {
            break;
        }
        let header = read_element_header(reader, end)?;
        let elem_end = header.data_end(end).unwrap_or(end);
        let len = elem_end.saturating_sub(header.data_start);
        match header.id {
            ID_PIXEL_WIDTH if len <= 8 => {
                *width = u32::try_from(read_uint(reader, len)?).ok();
            }
            ID_PIXEL_HEIGHT if len <= 8 => {
                *height = u32::try_from(read_uint(reader, len)?).ok();
            }
            _ => {}
        }
        seek_to(reader, elem_end)?;
    }
    Ok(())
}

fn parse_audio_element<R: Read + Seek>(
    reader: &mut R,
    end: u64,
    sample_rate: &mut Option<u32>,
    output_sample_rate: &mut Option<u32>,
    channels: &mut Option<u16>,
    bit_depth: &mut Option<u16>,
) -> CaramelResult<()> {
    for _ in 0..MAX_HEADER_ELEMENTS {
        let pos = reader.stream_position()?;
        if pos >= end {
            break;
        }
        let header = read_element_header(reader, end)?;
        let elem_end = header.data_end(end).unwrap_or(end);
        let len = elem_end.saturating_sub(header.data_start);
        match header.id {
            ID_SAMPLING_FREQUENCY if len == 4 || len == 8 => {
                let f = read_float(reader, len)?;
                if f.is_finite() && f > 0.0 {
                    *sample_rate = Some(f.round() as u32);
                }
            }
            ID_OUTPUT_SAMPLING_FREQUENCY if len == 4 || len == 8 => {
                let f = read_float(reader, len)?;
                if f.is_finite() && f > 0.0 {
                    *output_sample_rate = Some(f.round() as u32);
                }
            }
            ID_CHANNELS if len <= 8 => {
                *channels = u16::try_from(read_uint(reader, len)?).ok();
            }
            ID_BIT_DEPTH if len <= 8 => {
                *bit_depth = u16::try_from(read_uint(reader, len)?).ok();
            }
            _ => {}
        }
        seek_to(reader, elem_end)?;
    }
    Ok(())
}

fn parse_content_encodings<R: Read + Seek>(
    reader: &mut R,
    end: u64,
) -> CaramelResult<(Option<Vec<u8>>, bool)> {
    let mut header_strip = None;
    let mut zlib_compressed = false;
    for _ in 0..64 {
        let pos = reader.stream_position()?;
        if pos >= end {
            break;
        }
        let header = read_element_header(reader, end)?;
        let elem_end = header.data_end(end).unwrap_or(end);
        if header.id == ID_CONTENT_ENCODING {
            while reader.stream_position()? < elem_end {
                let sub = read_element_header(reader, elem_end)?;
                let sub_end = sub.data_end(elem_end).unwrap_or(elem_end);
                if sub.id == ID_CONTENT_COMPRESSION {
                    let mut algo: u64 = 0;
                    let mut settings: Option<Vec<u8>> = None;
                    while reader.stream_position()? < sub_end {
                        let c = read_element_header(reader, sub_end)?;
                        let c_end = c.data_end(sub_end).unwrap_or(sub_end);
                        let c_len = c_end.saturating_sub(c.data_start);
                        match c.id {
                            ID_CONTENT_COMP_ALGO if c_len <= 8 => {
                                algo = read_uint(reader, c_len)?;
                            }
                            ID_CONTENT_COMP_SETTINGS if c_len <= 256 => {
                                let mut buf = vec![0u8; c_len as usize];
                                reader.read_exact(&mut buf)?;
                                settings = Some(buf);
                            }
                            _ => {}
                        }
                        seek_to(reader, c_end)?;
                    }
                    // Algorithm 0 = zlib, Algorithm 3 = Header Stripping
                    if algo == 0 {
                        zlib_compressed = true;
                    } else if algo == 3
                        && let Some(bytes) = settings
                    {
                        header_strip = Some(bytes);
                    }
                }
                seek_to(reader, sub_end)?;
            }
        }
        seek_to(reader, elem_end)?;
    }
    Ok((header_strip, zlib_compressed))
}

/// Parses Matroska `Attachments` from a seekable stream without scanning `Cluster` elements.
pub fn parse_mkv_attachments<R: Read + Seek>(
    reader: &mut R,
    file_size: u64,
) -> CaramelResult<Vec<MkvAttachment>> {
    seek_to(reader, 0)?;

    let mut found_ebml = false;
    let mut segment_header: Option<EbmlHeader> = None;

    for _ in 0..MAX_HEADER_ELEMENTS {
        let pos = reader.stream_position()?;
        if pos >= file_size {
            break;
        }
        let Ok(header) = read_element_header(reader, file_size) else {
            break;
        };
        match header.id {
            ID_EBML => {
                found_ebml = true;
                let Some(end) = header.data_end(file_size) else {
                    break;
                };
                seek_to(reader, end)?;
            }
            ID_SEGMENT => {
                segment_header = Some(header);
                break;
            }
            _ => {
                let Some(end) = header.data_end(file_size) else {
                    break;
                };
                if end <= pos {
                    break;
                }
                seek_to(reader, end)?;
            }
        }
    }

    if !found_ebml {
        return Ok(Vec::new());
    }
    let Some(seg) = segment_header else {
        return Ok(Vec::new());
    };
    let segment_data_start = seg.data_start;
    let segment_end = seg.data_end(file_size).unwrap_or(file_size);

    let mut attachments = Vec::new();
    let mut attachments_parsed = false;
    let mut seek_targets: Vec<(u32, u64)> = Vec::new();

    for _ in 0..MAX_HEADER_ELEMENTS {
        let pos = reader.stream_position()?;
        if pos >= segment_end {
            break;
        }
        let Ok(header) = read_element_header(reader, segment_end) else {
            break;
        };
        match header.id {
            ID_ATTACHMENTS => {
                let end = header.data_end(segment_end).unwrap_or(segment_end);
                parse_attachments_container(reader, end, &mut attachments)?;
                attachments_parsed = true;
                seek_to(reader, end)?;
            }
            ID_SEEK_HEAD => {
                let end = header.data_end(segment_end).unwrap_or(segment_end);
                parse_seek_head(reader, end, segment_data_start, &mut seek_targets)?;
                seek_to(reader, end)?;
            }
            ID_CLUSTER => {
                // Never scan video Clusters: rely on SeekHead for trailing Attachments.
                break;
            }
            _ => {
                let Some(end) = header.data_end(segment_end) else {
                    break;
                };
                if end <= pos {
                    break;
                }
                seek_to(reader, end)?;
            }
        }
    }

    if !attachments_parsed {
        let mut visited_seek_heads = Vec::new();
        let mut visited_attachments = Vec::new();
        let mut idx = 0;
        while idx < seek_targets.len() && idx < 64 {
            let (target_id, abs_offset) = seek_targets[idx];
            idx += 1;
            if abs_offset >= segment_end {
                continue;
            }
            match target_id {
                ID_SEEK_HEAD if !visited_seek_heads.contains(&abs_offset) => {
                    visited_seek_heads.push(abs_offset);
                    seek_to(reader, abs_offset)?;
                    if let Ok(h) = read_element_header(reader, segment_end)
                        && h.id == ID_SEEK_HEAD
                    {
                        let end = h.data_end(segment_end).unwrap_or(segment_end);
                        parse_seek_head(reader, end, segment_data_start, &mut seek_targets)?;
                    }
                }
                ID_ATTACHMENTS if !visited_attachments.contains(&abs_offset) => {
                    visited_attachments.push(abs_offset);
                    seek_to(reader, abs_offset)?;
                    if let Ok(h) = read_element_header(reader, segment_end)
                        && h.id == ID_ATTACHMENTS
                    {
                        let end = h.data_end(segment_end).unwrap_or(segment_end);
                        parse_attachments_container(reader, end, &mut attachments)?;
                    }
                }
                _ => {}
            }
        }
    }

    Ok(attachments)
}

fn parse_attachments_container<R: Read + Seek>(
    reader: &mut R,
    end: u64,
    out: &mut Vec<MkvAttachment>,
) -> CaramelResult<()> {
    for _ in 0..MAX_ATTACHMENTS {
        if out.len() >= MAX_ATTACHMENTS {
            break;
        }
        let pos = reader.stream_position()?;
        if pos >= end {
            break;
        }
        let Ok(header) = read_element_header(reader, end) else {
            break;
        };
        let elem_end = header.data_end(end).unwrap_or(end);
        if header.id == ID_ATTACHED_FILE
            && let Some(att) = parse_attached_file(reader, elem_end)?
        {
            out.push(att);
        }
        if elem_end <= pos {
            break;
        }
        seek_to(reader, elem_end)?;
    }
    Ok(())
}

fn parse_attached_file<R: Read + Seek>(
    reader: &mut R,
    end: u64,
) -> CaramelResult<Option<MkvAttachment>> {
    let mut filename: Option<String> = None;
    let mut mime_type: Option<String> = None;
    let mut data: Option<(u64, u64)> = None;

    for _ in 0..64 {
        let pos = reader.stream_position()?;
        if pos >= end {
            break;
        }
        let Ok(header) = read_element_header(reader, end) else {
            break;
        };
        let elem_end = header.data_end(end).unwrap_or(end);
        let len = elem_end.saturating_sub(header.data_start);
        match header.id {
            ID_FILE_NAME => {
                filename = Some(read_string(reader, len)?);
            }
            ID_FILE_MIME_TYPE => {
                mime_type = Some(read_string(reader, len)?);
            }
            ID_FILE_DATA if len > 0 && len <= MAX_ATTACHMENT_BYTES => {
                data = Some((header.data_start, len));
            }
            _ => {}
        }
        if elem_end <= pos {
            break;
        }
        seek_to(reader, elem_end)?;
    }

    let (Some(filename), Some((data_offset, data_len))) = (filename, data) else {
        return Ok(None);
    };
    Ok(Some(MkvAttachment {
        filename: filename.trim().to_string(),
        mime_type: mime_type.map(|m| m.trim().to_string()).unwrap_or_default(),
        data_offset,
        data_len,
    }))
}

fn parse_cues<R: Read + Seek>(
    reader: &mut R,
    end: u64,
    segment_data_start: u64,
    timestamp_scale: u64,
    mut subtitle_sink: Option<&mut SubtitleCueSink>,
) -> CaramelResult<Vec<CueEntry>> {
    let mut cues = Vec::new();
    // Whether the whole element was read: not cut short by the cap, and no entry lost to
    // damage.
    let mut complete = false;
    let mut intact = true;
    for read in 0..=MAX_CUE_POINTS {
        let pos = reader.stream_position()?;
        if pos >= end {
            complete = true;
            break;
        }
        if read == MAX_CUE_POINTS {
            break;
        }
        let Ok(header) = read_element_header(reader, end) else {
            break;
        };
        let elem_end = header.data_end(end).unwrap_or(end);
        if header.id != ID_CUE_POINT && !matches!(header.id, ID_VOID | ID_CRC32) {
            intact = false;
        }
        if header.id == ID_CUE_POINT {
            if header.size.is_none() {
                intact = false;
            }
            let mut cue_time_ticks: Option<u64> = None;
            let mut track_positions: Vec<(u64, u64, Option<u64>)> = Vec::new();

            while reader.stream_position()? < elem_end {
                let sub_pos = reader.stream_position()?;
                let Ok(sub) = read_element_header(reader, elem_end) else {
                    intact = false;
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
                        let mut names_its_track = false;
                        let mut cluster_rel: Option<u64> = None;
                        let mut in_cluster: Option<u64> = None;
                        while reader.stream_position()? < sub_end {
                            let tp_pos = reader.stream_position()?;
                            let Ok(tp) = read_element_header(reader, sub_end) else {
                                intact = false;
                                break;
                            };
                            let tp_end = tp.data_end(sub_end).unwrap_or(sub_end);
                            let tp_len = tp_end.saturating_sub(tp.data_start);
                            match tp.id {
                                ID_CUE_TRACK if tp_len <= 8 => {
                                    cue_track = read_uint(reader, tp_len)?;
                                    names_its_track = true;
                                }
                                ID_CUE_CLUSTER_POSITION if tp_len <= 8 => {
                                    cluster_rel = Some(read_uint(reader, tp_len)?);
                                }
                                ID_CUE_RELATIVE_POSITION if tp_len <= 8 => {
                                    in_cluster = Some(read_uint(reader, tp_len)?);
                                }
                                ID_CUE_DURATION | ID_CUE_BLOCK_NUMBER | ID_CUE_CODEC_STATE
                                | ID_CUE_REFERENCE | ID_VOID | ID_CRC32 => {}
                                // Not a child of this element: a damaged size has swallowed
                                // what follows.
                                _ => intact = false,
                            }
                            if tp_end <= tp_pos {
                                break;
                            }
                            seek_to(reader, tp_end)?;
                        }
                        if !names_its_track {
                            intact = false;
                        }
                        if let Some(rel) = cluster_rel
                            && let Some(abs) = segment_data_start.checked_add(rel)
                        {
                            track_positions.push((cue_track, abs, in_cluster));
                        } else {
                            intact = false;
                        }
                    }
                    ID_VOID | ID_CRC32 => {}
                    // Not a child of this element (or a time too long to be one): a
                    // damaged size has swallowed what follows.
                    _ => intact = false,
                }
                if sub_end <= sub_pos {
                    break;
                }
                seek_to(reader, sub_end)?;
            }

            if let Some(ticks) = cue_time_ticks {
                let timestamp_ms = ticks.saturating_mul(timestamp_scale) / 1_000_000;
                for (track_number, cluster_offset, relative_position) in track_positions {
                    cues.push(CueEntry {
                        timestamp_ms,
                        cluster_offset,
                        track_number,
                    });
                    if let Some(sink) = subtitle_sink.as_deref_mut() {
                        sink.push(track_number, cluster_offset, relative_position, ticks);
                    }
                }
            } else {
                intact = false;
            }
        }
        if elem_end <= pos {
            break;
        }
        seek_to(reader, elem_end)?;
    }
    // A list cut short still serves seeking, but reading subtitles through it would lose
    // every line after the cut without a sign: leave those to the walk.
    if !(complete && intact)
        && let Some(sink) = subtitle_sink
    {
        sink.reject();
    }
    Ok(cues)
}

/// The default fMP4-compatible video track, else the first fMP4-compatible one: the
/// track HLS remuxes.
fn primary_fmp4_video_track(tracks: &[MkvTrack]) -> Option<&MkvTrack> {
    tracks
        .iter()
        .find(|t| t.kind == TrackKind::Video && t.codec.is_fmp4_compatible() && t.is_default)
        .or_else(|| {
            tracks
                .iter()
                .find(|t| t.kind == TrackKind::Video && t.codec.is_fmp4_compatible())
        })
}

/// The video track whose keyframes the seek index follows: the one HLS remuxes, else
/// (no fMP4-compatible video) the first video track.
fn index_video_track(tracks: &[MkvTrack]) -> Option<&MkvTrack> {
    primary_fmp4_video_track(tracks).or_else(|| tracks.iter().find(|t| t.kind == TrackKind::Video))
}

/// Result of [`scan_cluster_index`].
struct ClusterScan {
    cues: Vec<CueEntry>,
    /// Timestamp of the last cluster walked, also when the index left it out.
    last_cluster_ms: Option<u64>,
}

/// Fallback when an MKV has no `Cues` element: walks Cluster headers using `Seek`
/// to skip Cluster payloads, collecting `(timestamp_ms, cluster_offset)` pairs.
///
/// With a video track, only the clusters whose first video block is a keyframe become
/// entries (CAR-31): a segment that starts in the middle of a GOP has no picture of its
/// own, and its frames would have to be read past the end of the previous segment. A muxer
/// with a cluster time limit shorter than the GOP (FFmpeg's `-cluster_time_limit`, live
/// recordings) writes many such clusters. The first cluster always stays.
fn scan_cluster_index<R: Read + Seek>(
    reader: &mut R,
    first_cluster_offset: u64,
    segment_end: u64,
    timestamp_scale: u64,
    video_track: Option<u64>,
) -> CaramelResult<ClusterScan> {
    seek_to(reader, first_cluster_offset)?;
    let mut cues = Vec::new();
    // Per entry: does the cluster start with a video keyframe (`None`: no video block seen
    // among its first elements).
    let mut starts_with_key: Vec<Option<bool>> = Vec::new();

    for _ in 0..MAX_CLUSTERS_SCAN {
        let pos = reader.stream_position()?;
        if pos >= segment_end {
            break;
        }
        let Ok(header) = read_element_header(reader, segment_end) else {
            break;
        };
        let Some(elem_end) = header.data_end(segment_end) else {
            // Unknown-size Cluster: record its timestamp and stop scanning.
            if header.id == ID_CLUSTER {
                let ts_ms = peek_cluster_timestamp_ms(reader, segment_end, timestamp_scale)?;
                cues.push(CueEntry {
                    timestamp_ms: ts_ms,
                    cluster_offset: pos,
                    track_number: 0,
                });
            }
            break;
        };

        if header.id == ID_CLUSTER {
            let (ticks, key) = peek_cluster_start(reader, elem_end, video_track)?;
            cues.push(CueEntry {
                timestamp_ms: ticks.map_or(0, |t| t.saturating_mul(timestamp_scale) / 1_000_000),
                cluster_offset: pos,
                track_number: 0,
            });
            starts_with_key.push(key);
        }
        if elem_end <= pos {
            break;
        }
        seek_to(reader, elem_end)?;
    }

    let last_cluster_ms = cues.iter().map(|c| c.timestamp_ms).max();
    if video_track.is_some() && starts_with_key.iter().skip(1).any(|k| *k == Some(true)) {
        let mut i = 0;
        cues.retain(|_| {
            let keep = i == 0 || starts_with_key.get(i).copied().flatten() == Some(true);
            i += 1;
            keep
        });
    }
    Ok(ClusterScan {
        cues,
        last_cluster_ms,
    })
}

/// Elements of a cluster looked at to find its timestamp and first video block.
const CLUSTER_PEEK_ELEMENTS: usize = 64;

/// The `Timestamp` of the cluster whose data starts at the reader's position (in
/// `TimestampScale` units) and whether its first block of `video_track` is a keyframe.
/// Only element and block headers are read: payloads are jumped over.
fn peek_cluster_start<R: Read + Seek>(
    reader: &mut R,
    cluster_end: u64,
    video_track: Option<u64>,
) -> CaramelResult<(Option<u64>, Option<bool>)> {
    let mut ticks = None;
    let mut key = None;
    // The first video block was found but its kind could not be told: later blocks must
    // not stand in for it, the answer stays `None`.
    let mut first_video_unknown = false;
    for _ in 0..CLUSTER_PEEK_ELEMENTS {
        let pos = reader.stream_position()?;
        let key_settled = key.is_some() || video_track.is_none() || first_video_unknown;
        if pos >= cluster_end || (ticks.is_some() && key_settled) {
            break;
        }
        let Ok(sub) = read_element_header(reader, cluster_end) else {
            break;
        };
        let sub_end = sub.data_end(cluster_end).unwrap_or(cluster_end);
        let len = sub_end.saturating_sub(sub.data_start);
        match sub.id {
            ID_CLUSTER_TIMESTAMP if len <= 8 => ticks = Some(read_uint(reader, len)?),
            ID_SIMPLE_BLOCK if key.is_none() && !first_video_unknown => {
                if let (Some(video), Some((track, flags))) =
                    (video_track, read_block_track_and_flags(reader, len)?)
                    && track == video
                {
                    key = Some(flags & 0x80 != 0);
                }
            }
            ID_BLOCK_GROUP if key.is_none() && !first_video_unknown => {
                if let Some(video) = video_track {
                    match peek_block_group_key(reader, sub_end, video)? {
                        GroupKey::OtherTrack => {}
                        GroupKey::Key(is_key) => key = Some(is_key),
                        GroupKey::Unknown => first_video_unknown = true,
                    }
                }
            }
            _ => {}
        }
        if sub_end <= pos {
            break;
        }
        seek_to(reader, sub_end)?;
    }
    Ok((ticks, key))
}

/// Track number and flags byte of a (Simple)Block of `len` bytes at the reader's position.
fn read_block_track_and_flags<R: Read + Seek>(
    reader: &mut R,
    len: u64,
) -> CaramelResult<Option<(u64, u8)>> {
    let mut head = [0u8; 11];
    let n = usize::try_from(len.min(11)).unwrap_or(11);
    reader.read_exact(&mut head[..n])?;
    let Ok((track, vint_len)) = read_slice_vint(&head[..n]) else {
        return Ok(None);
    };
    // Track number, then a 16-bit relative timestamp, then the flags.
    Ok(head
        .get(..n)
        .and_then(|h| h.get(vint_len + 2))
        .map(|&flags| (track, flags)))
}

/// What [`peek_block_group_key`] found in a `BlockGroup`.
#[derive(Debug, PartialEq, Eq)]
enum GroupKey {
    /// Its block belongs to another track (or it has no block).
    OtherTrack,
    /// A block of the video track: keyframe or not.
    Key(bool),
    /// A block of the video track, but the group could not be read to its end: a
    /// `ReferenceBlock` may follow, so it is not known to be a keyframe.
    Unknown,
}

/// Whether the `BlockGroup` ending at `group_end` holds a keyframe of `video_track`.
/// A `ReferenceBlock` means the frame depends on another one; only a group read to its
/// end without one is a keyframe.
fn peek_block_group_key<R: Read + Seek>(
    reader: &mut R,
    group_end: u64,
    video_track: u64,
) -> CaramelResult<GroupKey> {
    let mut is_video = false;
    let mut has_reference = false;
    let mut complete = false;
    for _ in 0..CLUSTER_PEEK_ELEMENTS {
        let pos = reader.stream_position()?;
        if pos >= group_end {
            complete = true;
            break;
        }
        let Ok(g) = read_element_header(reader, group_end) else {
            break;
        };
        let g_end = g.data_end(group_end).unwrap_or(group_end);
        match g.id {
            ID_BLOCK => {
                let len = g_end.saturating_sub(g.data_start);
                match read_block_track_and_flags(reader, len)? {
                    Some((track, _)) if track == video_track => is_video = true,
                    _ => return Ok(GroupKey::OtherTrack),
                }
            }
            ID_REFERENCE_BLOCK => has_reference = true,
            _ => {}
        }
        if g_end <= pos {
            break;
        }
        seek_to(reader, g_end)?;
    }
    if !complete && reader.stream_position()? >= group_end {
        complete = true;
    }
    Ok(match (is_video, has_reference) {
        (false, _) => GroupKey::OtherTrack,
        (true, true) => GroupKey::Key(false),
        (true, false) if complete => GroupKey::Key(true),
        (true, false) => GroupKey::Unknown,
    })
}

fn peek_cluster_timestamp_ms<R: Read + Seek>(
    reader: &mut R,
    cluster_end: u64,
    timestamp_scale: u64,
) -> CaramelResult<u64> {
    Ok(peek_cluster_timestamp_ticks(reader, cluster_end)?
        .map_or(0, |ticks| ticks.saturating_mul(timestamp_scale) / 1_000_000))
}

/// The `Timestamp` of the cluster whose data starts at the reader's position, in
/// `TimestampScale` units; `None` when a block comes before it or it is missing.
fn peek_cluster_timestamp_ticks<R: Read + Seek>(
    reader: &mut R,
    cluster_end: u64,
) -> CaramelResult<Option<u64>> {
    for _ in 0..16 {
        let pos = reader.stream_position()?;
        if pos >= cluster_end {
            break;
        }
        let Ok(sub) = read_element_header(reader, cluster_end) else {
            break;
        };
        let sub_end = sub.data_end(cluster_end).unwrap_or(cluster_end);
        let len = sub_end.saturating_sub(sub.data_start);
        if sub.id == ID_CLUSTER_TIMESTAMP && len <= 8 {
            return Ok(Some(read_uint(reader, len)?));
        }
        if matches!(sub.id, ID_SIMPLE_BLOCK | ID_BLOCK_GROUP) {
            break;
        }
        if sub_end <= pos {
            break;
        }
        seek_to(reader, sub_end)?;
    }
    Ok(None)
}

/// Moves `reader` to the absolute offset `target`.
///
/// An absolute `seek` on a `BufReader` always throws its buffer away, so skipping over each
/// small EBML element that way reads 64 KiB again per element. A relative seek keeps the
/// buffer whenever the target is still inside it.
pub(crate) fn seek_to<R: Read + Seek>(reader: &mut R, target: u64) -> std::io::Result<()> {
    let pos = reader.stream_position()?;
    if target == pos {
        return Ok(());
    }
    let delta = if target > pos {
        i64::try_from(target - pos).ok()
    } else {
        i64::try_from(pos - target).ok().map(|d| -d)
    };
    match delta {
        Some(delta) => reader.seek_relative(delta),
        None => reader.seek(SeekFrom::Start(target)).map(drop),
    }
}

pub(crate) fn read_element_header<R: Read + Seek>(
    reader: &mut R,
    limit: u64,
) -> CaramelResult<EbmlHeader> {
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
    let leading_zeros = b0.leading_zeros() as usize;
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
    let unknown_sentinel = (1u64 << (7 * len)) - 1;
    if value == unknown_sentinel {
        Ok(None)
    } else {
        Ok(Some(value))
    }
}

pub(crate) fn read_uint<R: Read>(reader: &mut R, len: u64) -> CaramelResult<u64> {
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
    while buf.last() == Some(&0) {
        buf.pop();
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

#[cfg(test)]
mod tests {
    use std::io::BufReader;

    use super::*;

    /// Writes one EBML element with an 8-byte size field.
    fn ebml(id: u32, payload: &[u8]) -> Vec<u8> {
        let id_bytes = id.to_be_bytes();
        let skip = id_bytes.iter().take_while(|b| **b == 0).count();
        let mut out = id_bytes[skip..].to_vec();
        let mut size = (payload.len() as u64).to_be_bytes();
        size[0] = 0x01;
        out.extend_from_slice(&size);
        out.extend_from_slice(payload);
        out
    }

    fn ebml_uint(id: u32, value: u64) -> Vec<u8> {
        ebml(id, &value.to_be_bytes())
    }

    /// Counts the bytes a reader pulls from the underlying file.
    struct CountingReader<R> {
        inner: R,
        bytes_read: std::rc::Rc<std::cell::Cell<u64>>,
    }

    impl<R: Read> Read for CountingReader<R> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = self.inner.read(buf)?;
            self.bytes_read.set(self.bytes_read.get() + n as u64);
            Ok(n)
        }
    }

    impl<R: Seek> Seek for CountingReader<R> {
        fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
            self.inner.seek(pos)
        }
    }

    /// A 4K Blu-ray remux carries tens of thousands of cue points. Reading them must not
    /// refill the 64 KiB read buffer after every tiny element: on a NAS that turned opening
    /// the playlist of an 80 GB film into a 9 s wait, longer than some players accept.
    #[test]
    fn parsing_many_cues_reads_the_file_about_once() {
        const CUE_POINTS: u64 = 20_000;

        let mut info = ebml_uint(ID_TIMESTAMP_SCALE, 1_000_000);
        info.extend(ebml(
            ID_DURATION,
            &(CUE_POINTS as f64 * 1000.0).to_be_bytes(),
        ));

        let mut entry = ebml_uint(ID_TRACK_NUMBER, 1);
        entry.extend(ebml_uint(ID_TRACK_TYPE, 1));
        entry.extend(ebml(ID_CODEC_ID, b"V_MPEGH/ISO/HEVC"));
        let tracks = ebml(ID_TRACK_ENTRY, &entry);

        let mut cues = Vec::new();
        for i in 0..CUE_POINTS {
            let mut positions = ebml_uint(ID_CUE_TRACK, 1);
            positions.extend(ebml_uint(ID_CUE_CLUSTER_POSITION, 1_000 + i));
            let mut point = ebml_uint(ID_CUE_TIME, i * 1000);
            point.extend(ebml(ID_CUE_TRACK_POSITIONS, &positions));
            cues.extend(ebml(ID_CUE_POINT, &point));
        }

        let mut segment = ebml(ID_INFO, &info);
        segment.extend(ebml(ID_TRACKS, &tracks));
        segment.extend(ebml(ID_CUES, &cues));
        segment.extend(ebml(ID_CLUSTER, &ebml_uint(ID_CLUSTER_TIMESTAMP, 0)));

        let mut file = ebml(ID_EBML, &[]);
        file.extend(ebml(ID_SEGMENT, &segment));
        let file_size = file.len() as u64;

        let bytes_read = std::rc::Rc::new(std::cell::Cell::new(0u64));
        let counting = CountingReader {
            inner: std::io::Cursor::new(file),
            bytes_read: std::rc::Rc::clone(&bytes_read),
        };
        let mut reader = BufReader::with_capacity(64 * 1024, counting);
        let index = MkvIndex::parse(&mut reader, file_size).expect("index");

        assert_eq!(index.cues.len() as u64, CUE_POINTS);
        assert_eq!(index.cues[1].timestamp_ms, 1000);
        assert!(
            bytes_read.get() <= file_size * 2,
            "read {} bytes to index a {file_size}-byte file",
            bytes_read.get()
        );
    }

    /// Without `Cues`, the index comes from a scan that stops at every cluster to read its
    /// timestamp and first block. It must read those few bytes, not a 64 KiB buffer per
    /// cluster: on a film muxed with ffmpeg that read 472 MB of a 641 MB file before the
    /// first piece could be served (`CAR-350`).
    #[test]
    fn scanning_clusters_without_cues_reads_only_their_starts() {
        const CLUSTERS: u64 = 200;
        const PAYLOAD: usize = 64 * 1024;

        let mut info = ebml_uint(ID_TIMESTAMP_SCALE, 1_000_000);
        info.extend(ebml(ID_DURATION, &(CLUSTERS as f64 * 1000.0).to_be_bytes()));

        let mut entry = ebml_uint(ID_TRACK_NUMBER, 1);
        entry.extend(ebml_uint(ID_TRACK_TYPE, 1));
        entry.extend(ebml(ID_CODEC_ID, b"V_MPEG4/ISO/AVC"));
        let tracks = ebml(ID_TRACK_ENTRY, &entry);

        let mut segment = ebml(ID_INFO, &info);
        segment.extend(ebml(ID_TRACKS, &tracks));
        // Track 1, relative timestamp 0, keyframe, then the picture.
        let mut block = vec![0x81, 0x00, 0x00, 0x80];
        block.resize(4 + PAYLOAD, 0x55);
        for i in 0..CLUSTERS {
            let mut cluster = ebml_uint(ID_CLUSTER_TIMESTAMP, i * 1000);
            cluster.extend(ebml(ID_SIMPLE_BLOCK, &block));
            segment.extend(ebml(ID_CLUSTER, &cluster));
        }

        let mut file = ebml(ID_EBML, &[]);
        file.extend(ebml(ID_SEGMENT, &segment));
        let file_size = file.len() as u64;

        let bytes_read = std::rc::Rc::new(std::cell::Cell::new(0u64));
        let counting = CountingReader {
            inner: std::io::Cursor::new(file),
            bytes_read: std::rc::Rc::clone(&bytes_read),
        };
        let mut reader = TrackedReader::with_capacity(64 * 1024, counting);
        let index = MkvIndex::parse(&mut reader, file_size).expect("index");

        assert!(!index.has_native_cues);
        assert_eq!(index.cues.len() as u64, CLUSTERS);
        assert_eq!(index.cues[7].timestamp_ms, 7000);
        assert!(
            bytes_read.get() <= CLUSTERS * 8 * 1024,
            "read {} bytes of a {file_size}-byte file to index {CLUSTERS} clusters",
            bytes_read.get()
        );
    }

    /// Converting the sound of a film must not read its picture: the blocks of the other
    /// tracks are jumped over after their track number, not loaded and dropped.
    #[test]
    fn reading_one_track_does_not_load_the_blocks_of_the_others() {
        const PAIRS: u64 = 40;
        const VIDEO_FRAME_BYTES: usize = 256 * 1024;

        let info = ebml_uint(ID_TIMESTAMP_SCALE, 1_000_000);
        let mut tracks = Vec::new();
        for (number, kind, codec) in [(1, 1, &b"V_MPEGH/ISO/HEVC"[..]), (2, 2, &b"A_AAC"[..])] {
            let mut entry = ebml_uint(ID_TRACK_NUMBER, number);
            entry.extend(ebml_uint(ID_TRACK_TYPE, kind));
            entry.extend(ebml(ID_CODEC_ID, codec));
            tracks.extend(ebml(ID_TRACK_ENTRY, &entry));
        }
        let tracks = ebml(ID_TRACKS, &tracks);
        let info = ebml(ID_INFO, &info);
        let cues_for = |cluster_position: u64| {
            let mut positions = ebml_uint(ID_CUE_TRACK, 1);
            positions.extend(ebml_uint(ID_CUE_CLUSTER_POSITION, cluster_position));
            let mut point = ebml_uint(ID_CUE_TIME, 0);
            point.extend(ebml(ID_CUE_TRACK_POSITIONS, &positions));
            ebml(ID_CUES, &ebml(ID_CUE_POINT, &point))
        };
        // Every size and number is written on 8 bytes: the length does not depend on the value.
        let cluster_position = (info.len() + tracks.len() + cues_for(0).len()) as u64;

        let mut cluster = ebml_uint(ID_CLUSTER_TIMESTAMP, 0);
        for i in 0..PAIRS {
            let time = (i as i16).to_be_bytes();
            let mut video = vec![0x81, time[0], time[1], 0x80];
            video.resize(4 + VIDEO_FRAME_BYTES, 0xAB);
            let mut audio = vec![0x82, time[0], time[1], 0x80];
            audio.extend_from_slice(&[i as u8; 100]);
            // Both ways a file stores a block: bare, and inside a group with a duration.
            for block in [video, audio] {
                if i % 2 == 0 {
                    cluster.extend(ebml(ID_SIMPLE_BLOCK, &block));
                } else {
                    let mut group = ebml(ID_BLOCK, &block);
                    group.extend(ebml_uint(ID_BLOCK_DURATION, 20));
                    cluster.extend(ebml(ID_BLOCK_GROUP, &group));
                }
            }
        }

        let mut segment = info;
        segment.extend(tracks);
        segment.extend(cues_for(cluster_position));
        segment.extend(ebml(ID_CLUSTER, &cluster));
        let mut file = ebml(ID_EBML, &[]);
        file.extend(ebml(ID_SEGMENT, &segment));
        let file_size = file.len() as u64;

        let bytes_read = std::rc::Rc::new(std::cell::Cell::new(0u64));
        let counting = CountingReader {
            inner: std::io::Cursor::new(file),
            bytes_read: std::rc::Rc::clone(&bytes_read),
        };
        let mut reader = TrackedReader::new(counting);
        let index = MkvIndex::parse(&mut reader, file_size).expect("index");
        let offset = index.seek_offset_for_ms(0).expect("a cue");
        let before = bytes_read.get();

        let audio = index
            .read_frames_from_offset(&mut reader, offset, 0, u64::MAX, &[2])
            .expect("audio frames");
        assert_eq!(audio.len() as u64, PAIRS);
        assert!(audio.iter().all(|frame| frame.data.len() == 100));
        let read_for_audio = bytes_read.get() - before;
        assert!(
            read_for_audio < file_size / 2,
            "read {read_for_audio} bytes of a {file_size}-byte file for 4 KB of sound"
        );

        // The picture itself still comes out whole.
        let video = index
            .read_frames_from_offset(&mut reader, offset, 0, u64::MAX, &[1])
            .expect("video frames");
        assert_eq!(video.len() as u64, PAIRS);
        assert!(video.iter().all(|f| f.data.len() == VIDEO_FRAME_BYTES));
    }

    /// How the test film below indexes its subtitle blocks.
    #[derive(Clone, Copy, PartialEq)]
    enum SubtitleCues {
        /// No entry for the subtitle tracks (the picture only).
        Absent,
        /// One entry per block, with its position inside the cluster (mkvmerge, FFmpeg).
        PerBlock,
        /// The same entries, in a file that does not say it comes from mkvmerge or FFmpeg.
        PerBlockOtherMuxer,
        /// Track 2: one entry per block, without that position (old muxers).
        NoPosition,
        /// Entries of track 2 that lead to a picture block.
        Wrong,
        /// Entries of track 2 that carry the time of the cluster, not of the block.
        WrongTime,
        /// One entry per block, but the list is unreadable from its middle on.
        Damaged,
        /// One entry per block, but one of them holds an element that has no place there
        /// (what a damaged size leaves behind).
        StrangeChild,
        /// Track 2: of two lines written side by side, only the first has an entry.
        FirstOfRun,
        /// Track 2: of two lines written side by side, both entries name the first.
        SamePlaceTwice,
        /// Fifty more entries that all lead to the first line of track 2, each through a
        /// made-up cluster of its own.
        ManyRoadsToOneBlock,
        /// Track 2: one entry per block, and one more that names a cluster past the end of
        /// the file.
        OutsideSegment,
        /// Track 2: of two lines written side by side, the second starts half a second
        /// later and has no entry.
        LateNeighbour,
    }

    const SUB_CLUSTERS: u64 = 30;
    const SUB_VIDEO_FRAME_BYTES: usize = 64 * 1024;
    const SUB_MADE_UP_CLUSTERS: u64 = 50;

    /// A film of 30 one-second clusters: picture on track 1 (two 64 KiB frames per cluster),
    /// subtitles on tracks 2 and 3. Track 2 has a line in two clusters out of three, as a
    /// `BlockGroup` with a duration, sometimes two lines side by side; track 3 has a
    /// `SimpleBlock` every five clusters, and now and then a line that starts 40 ms before
    /// the cluster that holds it (FFmpeg writes those).
    fn subtitle_film(style: SubtitleCues) -> Vec<u8> {
        let app: &[u8] = if style == SubtitleCues::PerBlockOtherMuxer {
            b"SomeMuxer 1.0"
        } else {
            b"libebml v1.4.5 + libmatroska v1.7.1"
        };
        let mut info = ebml_uint(ID_TIMESTAMP_SCALE, 1_000_000);
        info.extend(ebml(ID_MUXING_APP, app));
        let info = ebml(ID_INFO, &info);
        let mut tracks = Vec::new();
        for (number, kind, codec) in [
            (1, 1, &b"V_MPEGH/ISO/HEVC"[..]),
            (2, 17, &b"S_TEXT/UTF8"[..]),
            (3, 17, &b"S_TEXT/UTF8"[..]),
        ] {
            let mut entry = ebml_uint(ID_TRACK_NUMBER, number);
            entry.extend(ebml_uint(ID_TRACK_TYPE, kind));
            entry.extend(ebml(ID_CODEC_ID, codec));
            tracks.extend(ebml(ID_TRACK_ENTRY, &entry));
        }
        let tracks = ebml(ID_TRACKS, &tracks);

        // (track, time in ms, cluster, offset in the cluster's data, offset of the line of
        // the same track written just before it)
        let mut placed: Vec<(u64, u64, u64, u64, Option<u64>)> = Vec::new();
        let mut clusters: Vec<Vec<u8>> = Vec::new();
        for c in 0..SUB_CLUSTERS {
            let mut data = ebml_uint(ID_CLUSTER_TIMESTAMP, c * 1000);
            let video = |rel: i16| {
                let t = rel.to_be_bytes();
                let mut block = vec![0x81, t[0], t[1], 0x80];
                block.resize(4 + SUB_VIDEO_FRAME_BYTES, 0xAB);
                ebml(ID_SIMPLE_BLOCK, &block)
            };
            let text = |track: u8, rel: i16, line: String| {
                let t = rel.to_be_bytes();
                let mut block = vec![0x80 | track, t[0], t[1], 0x00];
                block.extend_from_slice(line.as_bytes());
                block
            };
            placed.push((1, c * 1000, c, data.len() as u64, None));
            data.extend(video(0));
            if c % 7 == 3 {
                placed.push((3, c * 1000 - 40, c, data.len() as u64, None));
                data.extend(ebml(ID_SIMPLE_BLOCK, &text(3, -40, format!("early {c}"))));
            }
            if c % 3 != 2 {
                let lines = if c % 6 == 0 { 2 } else { 1 };
                let mut before = None;
                for n in 0..lines {
                    let rel = if style == SubtitleCues::LateNeighbour && n == 1 {
                        600
                    } else {
                        100
                    };
                    let mut group = ebml(ID_BLOCK, &text(2, rel, format!("line {c}.{n}")));
                    group.extend(ebml_uint(ID_BLOCK_DURATION, 800 + n));
                    placed.push((2, c * 1000 + rel as u64, c, data.len() as u64, before));
                    before = Some(data.len() as u64);
                    data.extend(ebml(ID_BLOCK_GROUP, &group));
                }
            }
            data.extend(video(500));
            if c % 5 == 0 {
                placed.push((3, c * 1000 + 600, c, data.len() as u64, None));
                data.extend(ebml(ID_SIMPLE_BLOCK, &text(3, 600, format!("other {c}"))));
            }
            clusters.push(data);
        }

        // A made-up cluster: a header that claims everything up to the end of the first
        // real cluster, and the same timestamp as that cluster.
        let made_up_clusters = if style == SubtitleCues::ManyRoadsToOneBlock {
            SUB_MADE_UP_CLUSTERS
        } else {
            0
        };
        let cluster_header = ebml(ID_CLUSTER, &[]).len() as u64;
        let made_up_len = cluster_header + ebml_uint(ID_CLUSTER_TIMESTAMP, 0).len() as u64;
        let first_line_in_cluster = placed
            .iter()
            .find(|entry| entry.0 == 2)
            .map(|entry| entry.3)
            .unwrap();

        let cue_point =
            |track: u64, time: u64, cluster_at: u64, in_cluster: Option<u64>, extra: &[u8]| {
                let mut positions = ebml_uint(ID_CUE_TRACK, track);
                positions.extend(ebml_uint(ID_CUE_CLUSTER_POSITION, cluster_at));
                if let Some(in_cluster) = in_cluster {
                    positions.extend(ebml_uint(ID_CUE_RELATIVE_POSITION, in_cluster));
                }
                let mut point = ebml_uint(ID_CUE_TIME, time);
                point.extend(ebml(ID_CUE_TRACK_POSITIONS, &positions));
                point.extend_from_slice(extra);
                ebml(ID_CUE_POINT, &point)
            };
        let build_cues = |first_made_up: u64| {
            let first_cluster = first_made_up + made_up_clusters * made_up_len;
            let mut offsets = Vec::new();
            let mut at = first_cluster;
            for data in &clusters {
                offsets.push(at);
                at += cluster_header + data.len() as u64;
            }
            let mut cues = Vec::new();
            for i in 0..made_up_clusters {
                let made_up_at = first_made_up + i * made_up_len;
                let data_start = made_up_at + cluster_header;
                let block_at = first_cluster + cluster_header + first_line_in_cluster;
                cues.extend(cue_point(
                    2,
                    100,
                    made_up_at,
                    Some(block_at - data_start),
                    &[],
                ));
            }
            if style == SubtitleCues::OutsideSegment {
                cues.extend(cue_point(2, 100, 1 << 40, Some(0), &[]));
            }
            for &(track, time, c, in_cluster, before) in &placed {
                let mut time = time;
                let mut in_cluster = Some(in_cluster);
                if track != 1 {
                    match style {
                        SubtitleCues::Absent => continue,
                        SubtitleCues::FirstOfRun | SubtitleCues::LateNeighbour
                            if track == 2 && before.is_some() =>
                        {
                            continue;
                        }
                        SubtitleCues::SamePlaceTwice if track == 2 && before.is_some() => {
                            in_cluster = before;
                        }
                        SubtitleCues::NoPosition if track == 2 => in_cluster = None,
                        // The first picture frame of the cluster, right after its timestamp.
                        SubtitleCues::Wrong if track == 2 => {
                            in_cluster = Some(ebml_uint(ID_CLUSTER_TIMESTAMP, 0).len() as u64);
                        }
                        SubtitleCues::WrongTime if track == 2 => time = c * 1000,
                        _ => {}
                    }
                }
                if style == SubtitleCues::Damaged && c == SUB_CLUSTERS / 2 && track == 1 {
                    // An element ID can never be 0x00: reading the list stops here.
                    cues.push(0x00);
                }
                let strange =
                    style == SubtitleCues::StrangeChild && c == SUB_CLUSTERS / 2 && track == 1;
                let extra = if strange {
                    ebml_uint(ID_MUXING_APP, 0)
                } else {
                    Vec::new()
                };
                cues.extend(cue_point(
                    track,
                    time,
                    offsets[c as usize],
                    in_cluster,
                    &extra,
                ));
            }
            (ebml(ID_CUES, &cues), first_cluster)
        };
        // Every size and number is written on 8 bytes: the length does not depend on the value.
        let first_made_up = (info.len() + tracks.len() + build_cues(0).0.len()) as u64;
        let (cues, first_cluster) = build_cues(first_made_up);

        let mut segment = info;
        segment.extend(tracks);
        segment.extend(cues);
        let first_cluster_end = first_cluster + cluster_header + clusters[0].len() as u64;
        for i in 0..made_up_clusters {
            let data_start = first_made_up + i * made_up_len + cluster_header;
            let mut header = ebml(ID_CLUSTER, &[]);
            let size_at = header.len() - 8;
            let mut size = (first_cluster_end - data_start).to_be_bytes();
            size[0] = 0x01;
            header[size_at..].copy_from_slice(&size);
            segment.extend(header);
            segment.extend(ebml_uint(ID_CLUSTER_TIMESTAMP, 0));
        }
        assert_eq!(segment.len() as u64, first_cluster);
        for data in &clusters {
            segment.extend(ebml(ID_CLUSTER, data));
        }
        let mut file = ebml(ID_EBML, &[]);
        file.extend(ebml(ID_SEGMENT, &segment));
        file
    }

    #[test]
    fn a_window_counts_each_frame_and_its_record_against_one_budget() {
        let record = std::mem::size_of::<MkvFrame>() as u64;
        let mut kept = 0;
        charge_window_frame(&mut kept, 100).expect("first frame");
        charge_window_frame(&mut kept, 0).expect("empty frame");
        assert_eq!(kept, 100 + 2 * record);

        let mut kept = MAX_WINDOW_FRAME_BYTES - record - 10;
        charge_window_frame(&mut kept, 10).expect("exactly at the budget");
        assert!(charge_window_frame(&mut kept, 0).is_err());
    }

    #[test]
    fn empty_laced_slices_are_not_turned_into_frames() {
        let file = subtitle_film(SubtitleCues::PerBlock);
        let index =
            MkvIndex::parse(&mut std::io::Cursor::new(&file), file.len() as u64).expect("index");
        let frames_of = |block: &[u8]| {
            let mut out = Vec::new();
            index
                .parse_block_into_frames(
                    block,
                    0,
                    None,
                    None,
                    &mut FrameWindow::new(0, u64::MAX),
                    &[1],
                    &mut out,
                )
                .expect("block");
            out.len()
        };
        // Track 1, keyframe, fixed-size lacing (0x04), 256 slices of no byte at all.
        assert_eq!(frames_of(&[0x81, 0, 0, 0x84, 0xFF]), 0);
        // The same lacing with one byte per slice still gives its two frames.
        assert_eq!(frames_of(&[0x81, 0, 0, 0x84, 0x01, 0xAA, 0xBB]), 2);
    }

    #[test]
    fn a_sparse_read_refuses_blocks_that_inflate_past_its_total_budget() {
        use std::io::Write as _;

        let index = subtitle_index(&subtitle_film(SubtitleCues::PerBlock), 2);
        let mut encoder =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(&[0u8; 1000]).unwrap();
        // Track number, relative timestamp, flags, then the compressed payload.
        let mut block = vec![0x82, 0, 0, 0];
        block.extend(encoder.finish().unwrap());
        let push = |out: &mut SparseBlocks| {
            index.push_sparse(&block, 0, None, &[], true, 0, u64::MAX, out);
        };

        let mut out = SparseBlocks::default();
        push(&mut out);
        assert_eq!(out.blocks.len(), 1);
        assert_eq!(out.bytes, 1000);
        assert!(out.check_budget().is_ok());

        // 999 bytes left: the 1000-byte block is not kept, and the read is refused.
        let mut out = SparseBlocks {
            blocks: Vec::new(),
            bytes: MAX_SPARSE_READ_BYTES - 999,
        };
        push(&mut out);
        assert!(out.blocks.is_empty());
        assert!(out.check_budget().is_err());

        // Exactly enough left: kept.
        let mut out = SparseBlocks {
            blocks: Vec::new(),
            bytes: MAX_SPARSE_READ_BYTES - 1000,
        };
        push(&mut out);
        assert_eq!(out.blocks.len(), 1);
        assert!(out.check_budget().is_ok());
    }

    /// The index of `file`, opened for the subtitle track `track` (2 or 3) the way the
    /// subtitle readers open it.
    fn subtitle_index(file: &[u8], track: u64) -> MkvIndex {
        let ordinal = (track - 2) as usize;
        MkvIndex::parse_for_subtitle_track(
            &mut std::io::Cursor::new(file),
            file.len() as u64,
            ordinal,
        )
        .expect("index")
    }

    /// Reads `track` in `[start_ms, end_ms)` and tells how many bytes of the file that took.
    /// `by_cues` opens the film the way the subtitle readers do, read buffer included;
    /// without it the film is opened like before and the window is walked.
    fn read_subtitles(
        file: &[u8],
        by_cues: bool,
        track: u64,
        start_ms: u64,
        end_ms: u64,
    ) -> (Vec<SparseBlock>, u64) {
        let size = file.len() as u64;
        let index = if by_cues {
            subtitle_index(file, track)
        } else {
            MkvIndex::parse(&mut std::io::Cursor::new(file), size).expect("index")
        };
        let capacity = if index.jumps_to_subtitle_blocks(track) {
            8 * 1024
        } else {
            256 * 1024
        };
        let bytes_read = std::rc::Rc::new(std::cell::Cell::new(0u64));
        let counting = CountingReader {
            inner: std::io::Cursor::new(file.to_vec()),
            bytes_read: std::rc::Rc::clone(&bytes_read),
        };
        let mut reader = TrackedReader::with_capacity(capacity, counting);
        let blocks = index
            .read_sparse_blocks(&mut reader, track, start_ms, end_ms)
            .expect("subtitle blocks");
        (blocks, bytes_read.get())
    }

    /// Follows the cue entries of `track` alone, as [`MkvIndex::read_sparse_blocks`] first
    /// tries to: how many blocks they gave, or `None` when they sent the reader to the walk.
    fn follow_cue_entries(file: &[u8], track: u64, start_ms: u64, end_ms: u64) -> Option<usize> {
        let index = subtitle_index(file, track);
        let sparse = SparseTrack {
            number: track,
            header_strip_bytes: Vec::new(),
            zlib_compressed: false,
        };
        index
            .read_sparse_blocks_by_cues(
                &mut TrackedReader::with_capacity(8 * 1024, std::io::Cursor::new(file)),
                &sparse,
                start_ms,
                end_ms,
            )
            .expect("no read error")
            .map(|blocks| blocks.len())
    }

    const SUB_WINDOWS: [(u64, u64); 8] = [
        (0, u64::MAX),
        (0, 5_000),
        (4_100, 9_100),
        (4_101, 9_100),
        (6_100, 6_101),
        (12_000, 13_000),
        (29_000, 40_000),
        (50_000, 60_000),
    ];

    fn assert_same_as_the_walk(film: &[u8], what: &str) {
        for track in [2, 3] {
            for (start, end) in SUB_WINDOWS {
                let (walked, _) = read_subtitles(film, false, track, start, end);
                let (read, _) = read_subtitles(film, true, track, start, end);
                assert_eq!(read, walked, "{what}, track {track}, {start}..{end}");
            }
        }
    }

    /// The lines read through the file's cue entries are the very ones found by walking
    /// every block, in the same order, for both tracks and every window, and reading them
    /// no longer goes through the picture.
    #[test]
    fn subtitle_blocks_reached_by_their_cue_entries_match_the_walk() {
        let film = subtitle_film(SubtitleCues::PerBlock);
        assert_same_as_the_walk(&film, "one entry per block");

        assert_eq!(follow_cue_entries(&film, 2, 0, u64::MAX), Some(25));
        assert_eq!(follow_cue_entries(&film, 3, 0, u64::MAX), Some(10));
        assert_eq!(follow_cue_entries(&film, 2, 50_000, 60_000), Some(0));
        let (all, jumped_bytes) = read_subtitles(&film, true, 2, 0, u64::MAX);
        assert_eq!(all.len(), 25);
        assert_eq!(
            all[0],
            (100_000_000, Some(800_000_000), b"line 0.0".to_vec())
        );
        assert_eq!(
            all[1],
            (100_000_000, Some(801_000_000), b"line 0.1".to_vec())
        );
        // The walk skips the picture blocks it does not want. It used to pull them from the
        // file anyway, a 64 KiB buffer at a time; it now reads little more than their
        // headers (`CAR-350`).
        let (_, walked_bytes) = read_subtitles(&film, false, 2, 0, u64::MAX);
        assert!(
            walked_bytes < SUB_CLUSTERS * 2 * SUB_VIDEO_FRAME_BYTES as u64 / 8,
            "the walk read {walked_bytes} bytes"
        );
        assert!(
            jumped_bytes < 25 * 2 * 8 * 1024,
            "read {jumped_bytes} bytes for 25 lines of text"
        );

        // The entries of the asked track only, and only for the subtitle readers: every
        // other index stays as small as before.
        let index = subtitle_index(&film, 2);
        assert_eq!(index.subtitle_cue_count(), 25);
        assert!(index.jumps_to_subtitle_blocks(2));
        assert!(!index.jumps_to_subtitle_blocks(3));
        assert!(!index.jumps_to_subtitle_blocks(1));
        assert_eq!(subtitle_index(&film, 3).subtitle_cue_count(), 10);
        let size = film.len() as u64;
        let plain = MkvIndex::parse(&mut std::io::Cursor::new(&film), size).expect("index");
        assert_eq!(plain.subtitle_cue_count(), 0);
        assert_eq!(plain.cues, index.cues);
        assert_eq!(plain.duration_ms, index.duration_ms);
    }

    /// A line that starts just before the cluster that holds it belongs to the window of
    /// its own time. Read by one-second windows, every line of the track comes out once.
    #[test]
    fn a_subtitle_line_placed_before_its_cluster_time_is_found_in_its_window() {
        let film = subtitle_film(SubtitleCues::PerBlock);
        let (early, _) = read_subtitles(&film, true, 3, 2_000, 3_000);
        assert_eq!(early, [(2_960_000_000, None, b"early 3".to_vec())]);
        let (after, _) = read_subtitles(&film, true, 3, 3_000, 4_000);
        assert!(after.is_empty());

        let (whole, _) = read_subtitles(&film, false, 3, 0, u64::MAX);
        assert_eq!(whole.len(), 10);
        // Through the cue entries, and by walking the clusters (CAR-189).
        for by_cues in [true, false] {
            let mut by_windows = Vec::new();
            for second in 0..SUB_CLUSTERS {
                let (blocks, _) =
                    read_subtitles(&film, by_cues, 3, second * 1000, (second + 1) * 1000);
                by_windows.extend(blocks);
            }
            assert_eq!(by_windows, whole, "by cues: {by_cues}");
        }
    }

    /// The cue entries are used only when they can be taken as the list of the track's
    /// blocks. In every other file the lines still come out, by walking.
    #[test]
    fn subtitle_cue_entries_that_cannot_be_trusted_leave_the_track_to_the_walk() {
        // Matroska does not ask a muxer to index every block: only the muxers known to
        // do it are believed.
        let other = subtitle_film(SubtitleCues::PerBlockOtherMuxer);
        assert_eq!(subtitle_index(&other, 2).subtitle_cue_count(), 0);
        assert_eq!(subtitle_index(&other, 3).subtitle_cue_count(), 0);
        assert_same_as_the_walk(&other, "another muxer");
        assert!(indexes_every_subtitle_block(
            "libebml v1.3.5 + libmatroska v1.4.8"
        ));
        assert!(indexes_every_subtitle_block("Lavf61.7.100"));
        assert!(!indexes_every_subtitle_block(
            "libebml2 v0.21.3 + libmatroska2 v0.22.3"
        ));
        assert!(!indexes_every_subtitle_block("libmakemkv v1.17.7"));

        // No entry at all for the subtitles.
        let absent = subtitle_film(SubtitleCues::Absent);
        assert_eq!(subtitle_index(&absent, 2).subtitle_cue_count(), 0);
        assert_same_as_the_walk(&absent, "no entry");

        // No place in the cluster: nowhere to jump. The other track keeps its entries.
        let no_position = subtitle_film(SubtitleCues::NoPosition);
        assert_eq!(subtitle_index(&no_position, 2).subtitle_cue_count(), 0);
        assert_eq!(subtitle_index(&no_position, 3).subtitle_cue_count(), 10);
        assert_same_as_the_walk(&no_position, "no position");

        // An entry that names a cluster outside the file: the list is not the file's.
        let outside = subtitle_film(SubtitleCues::OutsideSegment);
        assert_eq!(subtitle_index(&outside, 2).subtitle_cue_count(), 0);
        assert_eq!(subtitle_index(&outside, 3).subtitle_cue_count(), 10);
        assert_same_as_the_walk(&outside, "an entry outside the file");

        // Half a list of entries would silently lose the second half of the film.
        let damaged = subtitle_film(SubtitleCues::Damaged);
        let index = subtitle_index(&damaged, 2);
        assert!(!index.cues.is_empty());
        assert_eq!(index.subtitle_cue_count(), 0);
        assert_same_as_the_walk(&damaged, "damaged list");

        // The same with an element that has no place in the list.
        let strange = subtitle_film(SubtitleCues::StrangeChild);
        let index = subtitle_index(&strange, 2);
        assert!(!index.cues.is_empty());
        assert_eq!(index.subtitle_cue_count(), 0);
        assert_same_as_the_walk(&strange, "strange child");

        // Entries kept, then found out when followed: one that leads to another track's
        // block, one that carries another time than its block, a line written right behind
        // another without an entry of its own, two entries for one place.
        for (style, what) in [
            (SubtitleCues::Wrong, "wrong place"),
            (SubtitleCues::WrongTime, "wrong time"),
            (SubtitleCues::FirstOfRun, "first of a run only"),
            (SubtitleCues::SamePlaceTwice, "same place twice"),
        ] {
            let film = subtitle_film(style);
            assert!(
                subtitle_index(&film, 2).jumps_to_subtitle_blocks(2),
                "{what}"
            );
            assert_eq!(follow_cue_entries(&film, 2, 0, u64::MAX), None, "{what}");
            // The other track of the same file is in order.
            assert_eq!(
                follow_cue_entries(&film, 3, 0, u64::MAX),
                Some(10),
                "{what}"
            );
            let (walked, _) = read_subtitles(&film, false, 2, 0, u64::MAX);
            let (read, _) = read_subtitles(&film, true, 2, 0, u64::MAX);
            assert_eq!(read, walked, "{what}");
            assert_eq!(read.len(), 25, "{what}");
        }
        for style in [
            SubtitleCues::Wrong,
            SubtitleCues::FirstOfRun,
            SubtitleCues::SamePlaceTwice,
        ] {
            assert_same_as_the_walk(&subtitle_film(style), "entries found out");
        }
    }

    /// A line without an entry, written right behind a line that has one and starts before
    /// the window: the entries of the window alone would not show it. The entry just before
    /// the window is followed as well, and the line behind it sends the reader to the walk.
    #[test]
    fn a_subtitle_line_without_entry_behind_a_line_before_the_window_is_not_lost() {
        let film = subtitle_film(SubtitleCues::LateNeighbour);
        assert!(subtitle_index(&film, 2).jumps_to_subtitle_blocks(2));
        // Cluster 0 holds "line 0.0" at 100 ms, with an entry, and right behind it
        // "line 0.1" at 600 ms, without one.
        for (start, end) in [(600, 601), (600, 5_000), (200, 1_000), (0, u64::MAX)] {
            assert_eq!(
                follow_cue_entries(&film, 2, start, end),
                None,
                "{start}..{end}"
            );
        }
        let (walked, _) = read_subtitles(&film, false, 2, 600, 601);
        let (read, _) = read_subtitles(&film, true, 2, 600, 601);
        assert_eq!(walked.len(), 1);
        assert_eq!(walked[0].2, b"line 0.1");
        assert_eq!(read, walked);
        assert_same_as_the_walk(&film, "a late line without entry");

        // In a file in order, the entry before the window costs one more small read and
        // changes nothing to what comes out.
        let film = subtitle_film(SubtitleCues::PerBlock);
        assert_eq!(follow_cue_entries(&film, 2, 600, 601), Some(0));
        assert_eq!(follow_cue_entries(&film, 2, 1_000, 2_000), Some(1));
    }

    /// A file cannot make the reader read the same block again and again: an entry that
    /// does not lie after the block read before it ends the jumps.
    #[test]
    fn subtitle_cue_entries_never_read_a_block_twice() {
        let film = subtitle_film(SubtitleCues::ManyRoadsToOneBlock);
        assert_eq!(
            subtitle_index(&film, 2).subtitle_cue_count() as u64,
            25 + SUB_MADE_UP_CLUSTERS
        );
        assert_eq!(follow_cue_entries(&film, 2, 0, u64::MAX), None);
        let (walked, walked_bytes) = read_subtitles(&film, false, 2, 0, u64::MAX);
        let (read, read_bytes) = read_subtitles(&film, true, 2, 0, u64::MAX);
        assert_eq!(walked.len(), 25);
        assert_eq!(read, walked);
        assert!(
            read_bytes < walked_bytes + 64 * 1024,
            "read {read_bytes} bytes, the walk alone {walked_bytes}"
        );
        assert_same_as_the_walk(&film, "many roads to one block");
    }

    #[test]
    fn splits_xiph_fixed_and_ebml_lacing() {
        // No lacing
        let raw = [1u8, 2, 3, 4];
        assert_eq!(split_laced_frames(&raw, 0).unwrap(), vec![&raw[..]]);

        // Fixed-size lacing: 2 frames of 3 bytes each
        let fixed = [1u8, 10, 11, 12, 20, 21, 22];
        assert_eq!(
            split_laced_frames(&fixed, 2).unwrap(),
            vec![&[10u8, 11, 12][..], &[20u8, 21, 22][..]]
        );

        // Xiph lacing: 2 frames, first is 2 bytes, second is 3 bytes
        let xiph = [1u8, 2, 0xAA, 0xBB, 0xCC, 0xDD, 0xEE];
        assert_eq!(
            split_laced_frames(&xiph, 1).unwrap(),
            vec![&[0xAA, 0xBB][..], &[0xCC, 0xDD, 0xEE][..]]
        );

        // EBML lacing: 3 frames of sizes 2, 3 (delta +1 -> 63+1=64 -> 0xC0), 1
        let ebml = [2u8, 0x82, 0xC0, 1, 2, 3, 4, 5, 6];
        assert_eq!(
            split_laced_frames(&ebml, 3).unwrap(),
            vec![&[1u8, 2][..], &[3u8, 4, 5][..], &[6u8][..]]
        );
    }

    #[test]
    fn parse_with_cached_cues_skips_tail_seek_completely() {
        /// Reader wrapper that records the highest byte offset ever read or sought to.
        struct MaxOffsetReader<R> {
            inner: R,
            max_offset: std::rc::Rc<std::cell::Cell<u64>>,
        }

        impl<R: Read + Seek> Read for MaxOffsetReader<R> {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                let n = self.inner.read(buf)?;
                let pos = self.inner.stream_position()?;
                if pos > self.max_offset.get() {
                    self.max_offset.set(pos);
                }
                Ok(n)
            }
        }

        impl<R: Seek> Seek for MaxOffsetReader<R> {
            fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
                let new_pos = self.inner.seek(pos)?;
                if new_pos > self.max_offset.get() {
                    self.max_offset.set(new_pos);
                }
                Ok(new_pos)
            }
        }

        let mut info = ebml_uint(ID_TIMESTAMP_SCALE, 1_000_000);
        info.extend(ebml(ID_DURATION, &8_000.0_f64.to_be_bytes()));
        let info_el = ebml(ID_INFO, &info);

        let mut entry = ebml_uint(ID_TRACK_NUMBER, 1);
        entry.extend(ebml_uint(ID_TRACK_TYPE, 1));
        entry.extend(ebml(ID_CODEC_ID, b"V_MPEGH/ISO/HEVC"));
        let tracks_el = ebml(ID_TRACKS, &ebml(ID_TRACK_ENTRY, &entry));

        // 1 MiB dummy cluster body simulating a multi-GB movie before tail Cues.
        let cluster_el = ebml(ID_CLUSTER, &vec![0u8; 1024 * 1024]);

        let make_seek_head = |cues_rel: u64| {
            let mut seek_entry = ebml(ID_SEEK_ID, &ID_CUES.to_be_bytes());
            seek_entry.extend(ebml(ID_SEEK_POSITION, &cues_rel.to_be_bytes()));
            ebml(ID_SEEK_HEAD, &ebml(ID_SEEK, &seek_entry))
        };
        let sh_len = make_seek_head(0).len();
        let cluster_rel = (sh_len + info_el.len() + tracks_el.len()) as u64;
        let cues_rel = cluster_rel + cluster_el.len() as u64;
        let seek_head_el = make_seek_head(cues_rel);
        assert_eq!(seek_head_el.len(), sh_len);

        let mut tp = ebml_uint(ID_CUE_TRACK, 1);
        tp.extend(ebml_uint(ID_CUE_CLUSTER_POSITION, cluster_rel));
        let mut pt = ebml_uint(ID_CUE_TIME, 0);
        pt.extend(ebml(ID_CUE_TRACK_POSITIONS, &tp));
        let cues_el = ebml(ID_CUES, &ebml(ID_CUE_POINT, &pt));

        let mut segment = Vec::new();
        segment.extend(&seek_head_el);
        segment.extend(&info_el);
        segment.extend(&tracks_el);
        segment.extend(&cluster_el);
        segment.extend(&cues_el);

        let ebml_el = ebml(ID_EBML, &[]);
        let seg_el = ebml(ID_SEGMENT, &segment);
        let segment_data_start = (ebml_el.len() + (seg_el.len() - segment.len())) as u64;
        let mut file = Vec::new();
        file.extend(&ebml_el);
        file.extend(&seg_el);
        let file_size = file.len() as u64;
        let cluster_abs = segment_data_start + cluster_rel;
        let cues_abs = segment_data_start + cues_rel;

        // 1. With cached cues: reader must NEVER seek anywhere near tail Cues!
        let max_offset = std::rc::Rc::new(std::cell::Cell::new(0u64));
        let mut reader = MaxOffsetReader {
            inner: std::io::Cursor::new(file.clone()),
            max_offset: std::rc::Rc::clone(&max_offset),
        };
        let cached = [MkvCuePoint {
            timestamp_ms: 0,
            cluster_offset: cluster_abs,
        }];
        let index =
            MkvIndex::parse_with_cached_cues(&mut reader, file_size, Some(&cached)).expect("index");
        assert!(index.has_native_cues);
        assert_eq!(index.cues.len(), 1);
        assert_eq!(index.cues[0].cluster_offset, cluster_abs);
        assert!(
            max_offset.get() < cues_abs,
            "cached cues should skip tail seek (max_offset={}, cues_abs={cues_abs})",
            max_offset.get()
        );

        // 2. Out-of-bounds cached cue falls back seamlessly to reading Cues from disk.
        let stale = [MkvCuePoint {
            timestamp_ms: 0,
            cluster_offset: file_size + 9999,
        }];
        let mut cursor = std::io::Cursor::new(file);
        let fallback = MkvIndex::parse_with_cached_cues(&mut cursor, file_size, Some(&stale))
            .expect("fallback index");
        assert!(fallback.has_native_cues);
        assert_eq!(fallback.cues.len(), 1);
        assert_eq!(fallback.cues[0].cluster_offset, cluster_abs);
    }
}

#[cfg(test)]
mod car254_tests {
    use std::io::Cursor;

    use super::*;

    fn video_track(number: u64, codec: MkvCodec, is_default: bool) -> MkvTrack {
        MkvTrack {
            track_number: number,
            kind: TrackKind::Video,
            codec,
            codec_id: String::new(),
            codec_private: Vec::new(),
            default_duration_ns: None,
            is_default,
            language: None,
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
            quarter_turns: 0,
        }
    }

    #[test]
    fn seek_index_follows_the_default_video_track_like_hls() {
        let tracks = vec![
            video_track(1, MkvCodec::H264, false),
            video_track(2, MkvCodec::H264, true),
        ];
        assert_eq!(index_video_track(&tracks).map(|t| t.track_number), Some(2));
        assert_eq!(
            primary_fmp4_video_track(&tracks).map(|t| t.track_number),
            Some(2)
        );
        let no_default = vec![
            video_track(1, MkvCodec::H264, false),
            video_track(2, MkvCodec::H264, false),
        ];
        assert_eq!(
            index_video_track(&no_default).map(|t| t.track_number),
            Some(1)
        );
    }

    /// A `BlockGroup` body: a `Block` of track 1, `voids` empty `Void` elements, then an
    /// optional `ReferenceBlock`.
    fn block_group(voids: usize, reference: bool) -> Vec<u8> {
        // Block: id 0xA1, size 4, track 1 (0x81), timestamp 0, flags 0.
        let mut body = vec![0xA1, 0x84, 0x81, 0x00, 0x00, 0x00];
        for _ in 0..voids {
            body.extend_from_slice(&[0xEC, 0x80]);
        }
        if reference {
            // ReferenceBlock: id 0xFB, size 1, value -1.
            body.extend_from_slice(&[0xFB, 0x81, 0xFF]);
        }
        body
    }

    fn peek(body: &[u8]) -> GroupKey {
        let mut reader = Cursor::new(body.to_vec());
        peek_block_group_key(&mut reader, body.len() as u64, 1).unwrap()
    }

    #[test]
    fn block_group_keyframe_needs_the_whole_group() {
        assert_eq!(peek(&block_group(0, false)), GroupKey::Key(true));
        assert_eq!(peek(&block_group(0, true)), GroupKey::Key(false));
        assert_eq!(peek(&block_group(10, true)), GroupKey::Key(false));
        // 63 Voids: the 64-element limit stops before the ReferenceBlock.
        assert_eq!(peek(&block_group(63, true)), GroupKey::Unknown);
        // Same length without a reference: the limit stops right at the group's end.
        assert_eq!(peek(&block_group(63, false)), GroupKey::Key(true));
        assert_eq!(peek(&block_group(64, false)), GroupKey::Unknown);
    }

    #[test]
    fn block_group_of_another_track_is_skipped() {
        let body = [0xA1, 0x84, 0x82, 0x00, 0x00, 0x00];
        assert_eq!(peek(&body), GroupKey::OtherTrack);
    }
}
