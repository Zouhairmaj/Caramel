//! Dolby Vision Profile 7 → 8.1 for Direct Play, at the same file size (`CAR-36`).
//!
//! The HLS remux converts a Profile 7 film to Profile 8.1 while it builds new segments
//! (`CAR-12`). A player that plays the Matroska file directly reads it by byte ranges, so the
//! file it receives must keep every byte at its place. [`DvDirectReader`] serves the file as it
//! is on disk, except for two things, both rewritten at the same size:
//!
//! - the `BlockAdditionMapping` of the video track: `dvcC` becomes `dvvC` and its
//!   `DOVIDecoderConfigurationRecord` says Profile 8.1 (`dv_bl_signal_compatibility_id = 1`);
//! - each video frame: the enhancement layer is dropped and the RPU rewritten, the freed bytes
//!   going to a filler NAL unit ([`convert_p7_sample_same_size`]).
//!
//! The reader walks the clusters from the nearest `Cues` entry, so a seek costs a few element
//! headers, and reads each video frame whole before handing out any of its bytes. Laced blocks
//! are converted frame by frame, inside their lacing. A frame that cannot be converted loses its
//! Dolby Vision data instead (a plain HDR10 frame), and a `CRC-32` over rewritten bytes becomes
//! a `Void` element of the same size.
//!
//! The bytes served for one offset never depend on where a read started: a range request gets
//! what a read of the whole file gets at the same place. This holds for files whose `Cues`
//! point at clusters (a cue that does not start with a cluster ID is passed over; one forged to
//! look like a cluster inside another cluster's data is not detected). Every limit on the walk (elements in a
//! cluster, clusters since the last `Cues` entry) is counted from the file's structure, not from
//! the work one read does.

use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use caramel_core::{CaramelError, CaramelResult, TrackKind, TrackedReader};

use crate::remux::dolby_vision::{
    SameSizeOutcome, convert_p7_sample_same_size, parse_hvcc_nal_length_size,
    rewrite_dv_config_p7_to_81, strip_dv_sample_same_size,
};
use crate::remux::mkv_reader::{
    DV_BLOCK_ADD_DVCC, DV_BLOCK_ADD_DVVC, EbmlHeader, ID_BLOCK, ID_BLOCK_ADD_ID_EXTRA_DATA,
    ID_BLOCK_ADD_ID_TYPE, ID_BLOCK_ADDITION_MAPPING, ID_BLOCK_GROUP, ID_CLUSTER,
    ID_CLUSTER_TIMESTAMP, ID_CRC32, ID_SIMPLE_BLOCK, ID_TRACK_ENTRY, ID_TRACK_NUMBER, ID_TRACKS,
    ID_VOID, MAX_BLOCK_BYTES, MAX_CLUSTERS_SCAN, MAX_HEADER_ELEMENTS, MkvCodec, MkvIndex,
    read_element_header, read_uint, seek_to,
};

/// `Cluster` children other than blocks (Matroska: `Position`, `PrevSize`, `SilentTracks`,
/// `EncryptedBlock`). An unknown-size cluster ends at the first element not in this list.
const ID_POSITION: u32 = 0xA7;
const ID_PREV_SIZE: u32 = 0xAB;
const ID_SILENT_TRACKS: u32 = 0x5854;
const ID_ENCRYPTED_BLOCK: u32 = 0xAF;

fn is_cluster_child(id: u32) -> bool {
    matches!(
        id,
        ID_CLUSTER_TIMESTAMP
            | ID_SIMPLE_BLOCK
            | ID_BLOCK_GROUP
            | ID_POSITION
            | ID_PREV_SIZE
            | ID_SILENT_TRACKS
            | ID_ENCRYPTED_BLOCK
            | ID_VOID
            | ID_CRC32
    )
}

/// What the reader needs to know about one Profile 7 Matroska file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DvDirectPlan {
    file_size: u64,
    video_track: u64,
    nal_length_size: usize,
    /// Bytes rewritten in the header, by absolute offset (same length as on disk).
    patches: Vec<(u64, Vec<u8>)>,
    /// Offset of the first `Cluster`: everything before it is header.
    clusters_start: u64,
    /// Known `Cluster` offsets, sorted: the first cluster and every `Cues` entry.
    cluster_hints: Vec<u64>,
}

impl DvDirectPlan {
    /// Reads the header of the Matroska file at `path`.
    ///
    /// Returns `Ok(None)` when there is nothing to convert: no HEVC video track, a track
    /// whose Dolby Vision record is not Profile 7, compressed frames (`ContentCompression`),
    /// no cluster, or no Profile 7 mapping in a `Tracks` element before the first cluster.
    ///
    /// # Errors
    /// Returns an error when the file cannot be read or is not Matroska.
    pub fn open(path: &Path) -> CaramelResult<Option<Self>> {
        let file = std::fs::File::open(path)?;
        let size = file.metadata()?.len();
        Self::from_file(&file, size)
    }

    /// Like [`Self::open`], for a file already open (`size` bytes long), so that the plan
    /// describes the very file a response then reads.
    ///
    /// # Errors
    /// Returns an error when the file cannot be read or is not Matroska.
    pub fn from_file(file: &std::fs::File, size: u64) -> CaramelResult<Option<Self>> {
        // `TrackedReader` counts its position in memory: the header walk asks where it is
        // before every element, which is a system call each time on a plain `BufReader`.
        let mut file = file;
        file.seek(SeekFrom::Start(0))?;
        let mut reader = TrackedReader::with_capacity(16 * 1024, file);
        let index = MkvIndex::parse(&mut reader, size)?;
        Self::from_index(&index, &mut reader)
    }

    /// Like [`Self::open`], for an index already read from `reader`.
    ///
    /// # Errors
    /// Returns an error when the header cannot be read again from `reader`.
    pub fn from_index<R: Read + Seek>(
        index: &MkvIndex,
        reader: &mut R,
    ) -> CaramelResult<Option<Self>> {
        let Some(track) = index
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Video && t.codec == MkvCodec::Hevc)
        else {
            return Ok(None);
        };
        if !track.header_strip_bytes.is_empty() || track.zlib_compressed {
            return Ok(None);
        }
        // A record that says another profile: not a film this conversion is for.
        if let Some(record) = &track.dv_config
            && rewrite_dv_config_p7_to_81(record).is_none()
        {
            return Ok(None);
        }
        let Some(clusters_start) = index.first_cluster_offset else {
            return Ok(None);
        };

        let patches = locate_dv_mapping_patches(
            reader,
            index.segment_data_start,
            clusters_start,
            track.track_number,
        )?;
        // No Profile 7 mapping before the first cluster (none at all, or `Tracks` written after
        // the clusters): frames converted under a header still saying Profile 7 would not match
        // it, so the file is sent as it is.
        if patches.is_empty() {
            return Ok(None);
        }

        let mut cluster_hints: Vec<u64> = index
            .cues
            .iter()
            .map(|c| c.cluster_offset)
            .filter(|&o| o >= clusters_start && o < index.file_size)
            .collect();
        cluster_hints.push(clusters_start);
        cluster_hints.sort_unstable();
        cluster_hints.dedup();

        Ok(Some(Self {
            file_size: index.file_size,
            video_track: track.track_number,
            nal_length_size: parse_hvcc_nal_length_size(&track.codec_private).unwrap_or(4),
            patches,
            clusters_start,
            cluster_hints,
        }))
    }

    /// Size of the file, which the conversion keeps.
    #[must_use]
    pub const fn file_size(&self) -> u64 {
        self.file_size
    }
}

/// Finds the `BlockAddIDType` and `BlockAddIDExtraData` of `track_number` and returns them
/// rewritten for Profile 8.1, by offset. Empty when the track has no Dolby Vision mapping.
fn locate_dv_mapping_patches<R: Read + Seek>(
    reader: &mut R,
    segment_data_start: u64,
    clusters_start: u64,
    track_number: u64,
) -> CaramelResult<Vec<(u64, Vec<u8>)>> {
    let mut pos = segment_data_start;
    for _ in 0..MAX_HEADER_ELEMENTS {
        if pos >= clusters_start {
            break;
        }
        seek_to(reader, pos)?;
        let header = read_element_header(reader, clusters_start)?;
        let Some(end) = header.data_end(clusters_start) else {
            break;
        };
        if header.id == ID_TRACKS {
            return track_entries_patches(reader, header.data_start, end, track_number);
        }
        pos = end;
    }
    Ok(Vec::new())
}

fn track_entries_patches<R: Read + Seek>(
    reader: &mut R,
    start: u64,
    end: u64,
    track_number: u64,
) -> CaramelResult<Vec<(u64, Vec<u8>)>> {
    // A `CRC-32` of `Tracks`, of the track's entry or of its mapping covers bytes rewritten
    // below: it becomes a `Void` element of the same size (only its ID changes).
    let mut crcs = Vec::new();
    let mut found = Vec::new();
    for (entry_start, entry, entry_len) in children_of(reader, start, end)? {
        if entry.id == ID_CRC32 {
            crcs.push(entry_start);
            continue;
        }
        if entry.id != ID_TRACK_ENTRY || !found.is_empty() {
            continue;
        }
        let entry_end = entry.data_start + entry_len;
        let children = children_of(reader, entry.data_start, entry_end)?;
        let number = children.iter().find(|c| c.1.id == ID_TRACK_NUMBER);
        let Some((_, h, len)) = number else {
            continue;
        };
        if *len > 8 {
            continue;
        }
        seek_to(reader, h.data_start)?;
        if read_uint(reader, *len)? != track_number {
            continue;
        }
        crcs.extend(children.iter().filter(|c| c.1.id == ID_CRC32).map(|c| c.0));
        for (_, mapping, len) in children
            .iter()
            .filter(|c| c.1.id == ID_BLOCK_ADDITION_MAPPING)
        {
            let mapping_end = mapping.data_start + len;
            let patches = mapping_patches(reader, mapping.data_start, mapping_end)?;
            if !patches.is_empty() {
                crcs.extend(
                    children_of(reader, mapping.data_start, mapping_end)?
                        .iter()
                        .filter(|c| c.1.id == ID_CRC32)
                        .map(|c| c.0),
                );
            }
            found.extend(patches);
        }
        if found.is_empty() {
            // The video track has no Profile 7 mapping: nothing to rewrite in this file.
            return Ok(Vec::new());
        }
    }
    if !found.is_empty() {
        found.extend(crcs.into_iter().map(|at| (at, vec![VOID_ID_BYTE])));
    }
    Ok(found)
}

/// The one-byte ID of a `Void` element, which replaces the ID of a `CRC-32` element of the same
/// size (`CRC-32` is `0xBF`, one byte too).
const VOID_ID_BYTE: u8 = 0xEC;
const _: () = assert!(ID_VOID == VOID_ID_BYTE as u32 && ID_CRC32 == 0xBF);

/// The direct children of the element whose data spans `start..end`: where each starts, its
/// header and its data length.
fn children_of<R: Read + Seek>(
    reader: &mut R,
    start: u64,
    end: u64,
) -> CaramelResult<Vec<(u64, EbmlHeader, u64)>> {
    let mut out = Vec::new();
    let mut pos = start;
    for _ in 0..MAX_HEADER_ELEMENTS {
        if pos >= end {
            break;
        }
        seek_to(reader, pos)?;
        let header = read_element_header(reader, end)?;
        let Some(child_end) = header.data_end(end) else {
            break;
        };
        out.push((pos, header, child_end - header.data_start));
        pos = child_end;
    }
    Ok(out)
}

fn mapping_patches<R: Read + Seek>(
    reader: &mut R,
    start: u64,
    end: u64,
) -> CaramelResult<Vec<(u64, Vec<u8>)>> {
    let children = children_of(reader, start, end)?;
    let mut add_type: Option<(u64, u64, u64)> = None;
    let mut record: Option<(u64, Vec<u8>)> = None;
    for (_, header, len) in &children {
        match header.id {
            ID_BLOCK_ADD_ID_TYPE if (1..=8).contains(len) => {
                seek_to(reader, header.data_start)?;
                add_type = Some((header.data_start, *len, read_uint(reader, *len)?));
            }
            ID_BLOCK_ADD_ID_EXTRA_DATA if *len <= 64 => {
                seek_to(reader, header.data_start)?;
                let mut buf = vec![0u8; usize::try_from(*len).unwrap_or(0)];
                reader.read_exact(&mut buf)?;
                record = Some((header.data_start, buf));
            }
            _ => {}
        }
    }
    let Some((type_offset, type_len, type_value)) = add_type else {
        return Ok(Vec::new());
    };
    if !matches!(type_value, DV_BLOCK_ADD_DVCC | DV_BLOCK_ADD_DVVC) {
        return Ok(Vec::new());
    }
    let mut patches = Vec::new();
    if let Some((offset, bytes)) = record
        && let Some(rewritten) = rewrite_dv_config_p7_to_81(&bytes)
    {
        patches.push((offset, rewritten));
        // Profile 8 and above are announced as `dvvC`.
        if type_value == DV_BLOCK_ADD_DVCC {
            let width = usize::try_from(type_len).unwrap_or(8);
            let be = DV_BLOCK_ADD_DVVC.to_be_bytes();
            patches.push((type_offset, be[8 - width..].to_vec()));
        }
    }
    Ok(patches)
}

/// A stretch of the file as the reader serves it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Span {
    /// Bytes served as they are on disk (header patches aside), up to `end`.
    Raw { end: u64 },
    /// A `CRC-32` element inside a cluster, served as a `Void` element: its ID byte at `start`
    /// is rewritten, the rest is served as it is on disk, up to `end`.
    Crc { start: u64, end: u64 },
    /// The payload of one video block, converted as a whole: one frame, or the lacing header
    /// and frames of a laced block (`lacing` as in the block's flags, 0 for none).
    Frame { start: u64, end: u64, lacing: u8 },
}

impl Span {
    const fn end(self) -> u64 {
        match self {
            Self::Raw { end } | Self::Crc { end, .. } | Self::Frame { end, .. } => end,
        }
    }
}

/// Elements one cluster may hold before the reader stops looking inside it.
const MAX_CLUSTER_ELEMENTS: usize = MAX_HEADER_ELEMENTS * 16;

/// Where the walk through a cluster stands.
#[derive(Debug, Clone, Copy)]
struct Walk {
    /// End of the cluster's data (for an unknown size, found by walking).
    cluster_end: Option<u64>,
    /// Offset of the next element to read.
    next: u64,
    /// End of the `BlockGroup` the walk is in.
    group_end: Option<u64>,
    /// The last video block found, which the next read usually asks for.
    frame: Option<(u64, u64, u8)>,
    /// Elements read in this cluster so far, from its start.
    elements: usize,
    /// Top-level elements hopped over since the last `Cues` entry (0 at that entry).
    hops: usize,
}

/// Counts of frames, for the log at the end of a stream.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DvDirectStats {
    /// Frames converted to Profile 8.1.
    pub converted: u64,
    /// Frames that could not be converted (see [`SameSizeOutcome::Kept`]) and were served
    /// without their Dolby Vision data, as plain HDR10 frames.
    pub stripped: u64,
}

/// A reader over a Profile 7 Matroska file that gives the bytes of its Profile 8.1 version.
pub struct DvDirectReader<R> {
    inner: R,
    plan: std::sync::Arc<DvDirectPlan>,
    pos: u64,
    walk: Option<Walk>,
    /// The converted payload of the last frame read, with its offset.
    frame: Option<(u64, Vec<u8>)>,
    stats: DvDirectStats,
}

impl<R: Read + Seek> DvDirectReader<R> {
    /// Wraps `inner`, the file `plan` was read from, positioned at byte 0.
    pub fn new(inner: R, plan: std::sync::Arc<DvDirectPlan>) -> Self {
        Self {
            inner,
            plan,
            pos: 0,
            walk: None,
            frame: None,
            stats: DvDirectStats::default(),
        }
    }

    /// Frames converted and stripped so far.
    #[must_use]
    pub const fn stats(&self) -> DvDirectStats {
        self.stats
    }

    /// Where the stretch holding `pos` ends, and how it is served.
    fn span_at(&mut self, pos: u64) -> io::Result<Span> {
        if pos < self.plan.clusters_start {
            return Ok(Span::Raw {
                end: self.plan.clusters_start,
            });
        }
        match self.walk_to(pos) {
            Ok(span) => Ok(span),
            Err(CaramelError::Io(err)) => Err(err),
            Err(_) => {
                // A damaged or unusual structure: the bytes up to the next cluster listed in
                // `Cues` go out as they are on disk, and the walk starts again there, as a
                // range request starting at that cluster would. The walk fails at the same
                // element whatever offset it was asked for, so every read agrees on this.
                self.walk = None;
                let next = self.plan.cluster_hints.partition_point(|&o| o <= pos);
                let end = self
                    .plan
                    .cluster_hints
                    .get(next)
                    .copied()
                    .unwrap_or(self.plan.file_size);
                Ok(Span::Raw { end })
            }
        }
    }

    fn walk_to(&mut self, pos: u64) -> CaramelResult<Span> {
        if let Some(walk) = self.walk
            && let Some((start, end, lacing)) = walk.frame
            && (start..end).contains(&pos)
        {
            return Ok(Span::Frame { start, end, lacing });
        }
        let usable = self
            .walk
            .is_some_and(|w| w.next <= pos && w.cluster_end.is_none_or(|end| pos < end));
        if !usable {
            let from = self.cluster_hint_before(pos)?;
            if let Some(span) = self.seat(from, pos, 0)? {
                return Ok(span);
            }
        }
        self.walk_inside(pos)
    }

    /// The last `Cues` entry at or before `pos` that really starts a cluster. A cue may point
    /// elsewhere (at a block inside its cluster): starting a walk there would read blocks as
    /// top-level elements, so such entries are passed over. The first cluster always qualifies.
    fn cluster_hint_before(&mut self, pos: u64) -> CaramelResult<u64> {
        let mut next = self.plan.cluster_hints.partition_point(|&o| o <= pos);
        while next > 0 {
            next -= 1;
            let hint = self.plan.cluster_hints[next];
            if hint == self.plan.clusters_start || self.is_cluster_at(hint)? {
                return Ok(hint);
            }
        }
        Ok(self.plan.clusters_start)
    }

    fn is_cluster_at(&mut self, offset: u64) -> CaramelResult<bool> {
        seek_to(&mut self.inner, offset)?;
        match read_element_header(&mut self.inner, self.plan.file_size) {
            Ok(header) => Ok(header.id == ID_CLUSTER),
            Err(CaramelError::Io(err)) if err.kind() != io::ErrorKind::UnexpectedEof => {
                Err(CaramelError::Io(err))
            }
            Err(_) => Ok(false),
        }
    }

    /// Hops over top-level elements from `from` to the one holding `pos`, `hops` being the
    /// count of elements hopped over since the last `Cues` entry before `from`. Returns a span
    /// when `pos` is not inside a cluster's elements (a cluster header, another top-level
    /// element).
    fn seat(&mut self, mut from: u64, pos: u64, mut hops: usize) -> CaramelResult<Option<Span>> {
        let file_size = self.plan.file_size;
        self.walk = None;
        loop {
            if from >= file_size {
                return Ok(Some(Span::Raw { end: file_size }));
            }
            seek_to(&mut self.inner, from)?;
            let header = read_element_header(&mut self.inner, file_size)?;
            // Counted from the structure: the same whichever read got here.
            hops = if header.id == ID_CLUSTER
                && self.plan.cluster_hints.binary_search(&from).is_ok()
            {
                0
            } else {
                hops + 1
            };
            if hops > MAX_CLUSTERS_SCAN {
                return Err(CaramelError::Validation("too many clusters".into()));
            }
            if header.id == ID_CLUSTER {
                let end_for_hop = match header.data_end(file_size) {
                    Some(end) => end,
                    None => self.unknown_cluster_end(header.data_start)?,
                };
                if pos < end_for_hop {
                    self.walk = Some(Walk {
                        cluster_end: Some(end_for_hop),
                        next: header.data_start,
                        group_end: None,
                        frame: None,
                        elements: 0,
                        hops,
                    });
                    if pos < header.data_start {
                        return Ok(Some(Span::Raw {
                            end: header.data_start,
                        }));
                    }
                    return Ok(None);
                }
                from = end_for_hop;
            } else {
                let end = header.data_end(file_size).ok_or_else(|| {
                    CaramelError::Validation("top-level element of unknown size".into())
                })?;
                if pos < end {
                    return Ok(Some(Span::Raw { end }));
                }
                from = end;
            }
        }
    }

    /// The end of a cluster written without a size: the first element that is not one of its
    /// children.
    fn unknown_cluster_end(&mut self, data_start: u64) -> CaramelResult<u64> {
        let file_size = self.plan.file_size;
        let mut pos = data_start;
        for _ in 0..MAX_CLUSTER_ELEMENTS {
            if pos >= file_size {
                return Ok(file_size);
            }
            seek_to(&mut self.inner, pos)?;
            let header = read_element_header(&mut self.inner, file_size)?;
            if !is_cluster_child(header.id) {
                return Ok(pos);
            }
            pos = header
                .data_end(file_size)
                .ok_or_else(|| CaramelError::Validation("cluster child of unknown size".into()))?;
        }
        Err(CaramelError::Validation("cluster too long".into()))
    }

    /// Reads elements of the current cluster until the one holding `pos`.
    fn walk_inside(&mut self, pos: u64) -> CaramelResult<Span> {
        let file_size = self.plan.file_size;
        loop {
            let Some(mut walk) = self.walk else {
                return Err(CaramelError::Validation("walk lost its cluster".into()));
            };
            let cluster_end = walk.cluster_end.unwrap_or(file_size);
            if let Some(group_end) = walk.group_end
                && walk.next >= group_end
            {
                walk.group_end = None;
            }
            if walk.next >= cluster_end {
                // Past this cluster: hop on from its end.
                if let Some(span) = self.seat(cluster_end, pos, walk.hops)? {
                    return Ok(span);
                }
                continue;
            }
            // Counted per cluster, from its start: a read that starts mid-cluster and one that
            // walked there give up at the same element.
            walk.elements += 1;
            if walk.elements > MAX_CLUSTER_ELEMENTS {
                return Err(CaramelError::Validation(
                    "cluster has too many elements".into(),
                ));
            }
            let element_start = walk.next;
            let limit = walk.group_end.unwrap_or(cluster_end);
            seek_to(&mut self.inner, element_start)?;
            let header = read_element_header(&mut self.inner, limit)?;
            let element_end = header
                .data_end(limit)
                .ok_or_else(|| CaramelError::Validation("element of unknown size".into()))?;

            let span = if header.id == ID_BLOCK_GROUP && walk.group_end.is_none() {
                walk.group_end = Some(element_end);
                walk.next = header.data_start;
                Span::Raw {
                    end: header.data_start,
                }
            } else if header.id == ID_SIMPLE_BLOCK
                || (header.id == ID_BLOCK && walk.group_end.is_some())
            {
                walk.next = element_end;
                match self.video_payload_start(header, element_end)? {
                    Some((payload_start, lacing)) => {
                        walk.frame = Some((payload_start, element_end, lacing));
                        if pos < payload_start {
                            Span::Raw { end: payload_start }
                        } else {
                            Span::Frame {
                                start: payload_start,
                                end: element_end,
                                lacing,
                            }
                        }
                    }
                    None => Span::Raw { end: element_end },
                }
            } else if header.id == ID_CRC32 {
                // The checksum of a cluster or a block group whose frames are rewritten.
                walk.next = element_end;
                Span::Crc {
                    start: element_start,
                    end: element_end,
                }
            } else {
                walk.next = element_end;
                Span::Raw { end: element_end }
            };
            self.walk = Some(walk);

            if pos >= element_start && pos < span.end() {
                return Ok(span);
            }
            if pos < element_start {
                return Err(CaramelError::Validation("walk went past its target".into()));
            }
        }
    }

    /// The offset of a block's payload, and its lacing, when it is a block of the video track.
    fn video_payload_start(
        &mut self,
        header: EbmlHeader,
        element_end: u64,
    ) -> CaramelResult<Option<(u64, u8)>> {
        let mut head = [0u8; 12];
        let available = usize::try_from(element_end - header.data_start)
            .unwrap_or(head.len())
            .min(head.len());
        seek_to(&mut self.inner, header.data_start)?;
        self.inner.read_exact(&mut head[..available])?;
        let Some(first) = head.first().copied().filter(|&b| b != 0) else {
            return Ok(None);
        };
        let vint_len = first.leading_zeros() as usize + 1;
        if vint_len > 8 || vint_len + 3 > available {
            return Ok(None);
        }
        // The mask is widened first: an 8-byte track number leaves no bit of its first byte.
        let mut track = u64::from(first) & (0xFF_u64 >> vint_len);
        for &b in &head[1..vint_len] {
            track = (track << 8) | u64::from(b);
        }
        let flags = head[vint_len + 2];
        let lacing = (flags >> 1) & 0x03;
        if track != self.plan.video_track {
            return Ok(None);
        }
        let payload_start = header.data_start + vint_len as u64 + 3;
        if element_end - payload_start > MAX_BLOCK_BYTES {
            return Ok(None);
        }
        Ok(Some((payload_start, lacing)))
    }

    /// Reads and converts the block payload `start..end`, keeping it for the reads that follow.
    fn load_frame(&mut self, start: u64, end: u64, lacing: u8) -> io::Result<()> {
        if self.frame.as_ref().is_some_and(|(s, _)| *s == start) {
            return Ok(());
        }
        let len = usize::try_from(end - start)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "frame too large"))?;
        let mut buf = vec![0u8; len];
        seek_to(&mut self.inner, start)?;
        self.inner.read_exact(&mut buf)?;
        if lacing == 0 {
            self.convert_frame(&mut buf)?;
        } else {
            // Each frame of the lace is converted at its own size: the lacing header and
            // the frame boundaries stay where they are.
            let (first, sizes) = lace_frame_sizes(&buf, lacing).ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "damaged lacing in a video block",
                )
            })?;
            let mut at = first;
            for size in sizes {
                self.convert_frame(&mut buf[at..at + size])?;
                at += size;
            }
        }
        self.frame = Some((start, buf));
        Ok(())
    }

    /// Converts one frame in place. A frame that cannot be converted loses its Dolby Vision
    /// data: the file announces Profile 8.1, so no Profile 7 data may go out. When even that is
    /// impossible, the stream stops with an error rather than serve a frame that contradicts
    /// its header.
    fn convert_frame(&mut self, frame: &mut [u8]) -> io::Result<()> {
        let nal_length_size = self.plan.nal_length_size;
        match convert_p7_sample_same_size(frame, nal_length_size) {
            SameSizeOutcome::Converted => self.stats.converted += 1,
            SameSizeOutcome::NoDolbyVision => {}
            SameSizeOutcome::Kept => {
                if !strip_dv_sample_same_size(frame, nal_length_size) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "a Dolby Vision frame can be neither converted nor stripped",
                    ));
                }
                self.stats.stripped += 1;
            }
        }
        Ok(())
    }

    fn apply_patches(&self, at: u64, buf: &mut [u8]) {
        let end = at + buf.len() as u64;
        for (offset, bytes) in &self.plan.patches {
            let patch_end = offset + bytes.len() as u64;
            if *offset >= end || patch_end <= at {
                continue;
            }
            let from = offset.max(&at);
            let to = patch_end.min(end);
            for p in *from..to {
                buf[usize::try_from(p - at).unwrap_or(0)] =
                    bytes[usize::try_from(p - offset).unwrap_or(0)];
            }
        }
    }
}

/// Where the frames of a laced block payload start, and their sizes. `payload` starts at the
/// lace count byte; `lacing` is 1 (Xiph), 2 (fixed size) or 3 (EBML). `None` when the sizes do
/// not fit the payload.
fn lace_frame_sizes(payload: &[u8], lacing: u8) -> Option<(usize, Vec<usize>)> {
    let count = usize::from(*payload.first()?) + 1;
    let mut pos = 1usize;
    let mut sizes = Vec::with_capacity(count);
    match lacing {
        1 => {
            for _ in 1..count {
                let mut size = 0usize;
                loop {
                    let b = *payload.get(pos)?;
                    pos += 1;
                    size = size.checked_add(usize::from(b))?;
                    if b != 0xFF {
                        break;
                    }
                }
                sizes.push(size);
            }
        }
        2 => {
            let total = payload.len() - 1;
            if !total.is_multiple_of(count) {
                return None;
            }
            return Some((1, vec![total / count; count]));
        }
        3 if count > 1 => {
            let (first, n) = read_vint(payload.get(pos..)?)?;
            pos += n;
            let mut size = i128::from(first);
            sizes.push(usize::try_from(size).ok()?);
            for _ in 2..count {
                let (raw, n) = read_vint(payload.get(pos..)?)?;
                pos += n;
                // A signed difference: the raw value minus half its range.
                let bias = (1_i128 << (7 * n - 1)) - 1;
                size += i128::from(raw) - bias;
                sizes.push(usize::try_from(size).ok()?);
            }
        }
        3 => {}
        _ => return None,
    }
    let used = sizes.iter().try_fold(0usize, |a, &b| a.checked_add(b))?;
    let last = payload.len().checked_sub(pos)?.checked_sub(used)?;
    sizes.push(last);
    Some((pos, sizes))
}

/// An EBML variable-length number at the start of `bytes`, and its length.
fn read_vint(bytes: &[u8]) -> Option<(u64, usize)> {
    let first = *bytes.first()?;
    if first == 0 {
        return None;
    }
    let len = usize::try_from(first.leading_zeros()).ok()? + 1;
    let mut value = u64::from(first) & (0xFF_u64 >> len);
    for &b in bytes.get(1..len)? {
        value = (value << 8) | u64::from(b);
    }
    Some((value, len))
}

impl<R: Read + Seek> Read for DvDirectReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let pos = self.pos;
        if buf.is_empty() || pos >= self.plan.file_size {
            return Ok(0);
        }
        if let Some((start, data)) = &self.frame {
            let frame_end = start + data.len() as u64;
            if (*start..frame_end).contains(&pos) {
                let from = usize::try_from(pos - start).unwrap_or(0);
                let n = buf.len().min(data.len() - from);
                buf[..n].copy_from_slice(&data[from..from + n]);
                self.pos += n as u64;
                return Ok(n);
            }
        }
        let span = self.span_at(pos)?;
        if let Span::Frame { start, end, lacing } = span {
            self.load_frame(start, end, lacing)?;
            return self.read(buf);
        }
        let end = span.end().min(self.plan.file_size);
        let want = usize::try_from(end.saturating_sub(pos))
            .unwrap_or(usize::MAX)
            .min(buf.len());
        if want == 0 {
            return Ok(0);
        }
        seek_to(&mut self.inner, pos)?;
        let n = self.inner.read(&mut buf[..want])?;
        self.apply_patches(pos, &mut buf[..n]);
        if let Span::Crc { start, .. } = span
            && (pos..pos + n as u64).contains(&start)
            && let Ok(at) = usize::try_from(start - pos)
        {
            buf[at] = VOID_ID_BYTE;
        }
        self.pos += n as u64;
        Ok(n)
    }
}

impl<R: Read + Seek> Seek for DvDirectReader<R> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let target = match to {
            SeekFrom::Start(p) => Some(p),
            SeekFrom::End(d) => self.plan.file_size.checked_add_signed(d),
            SeekFrom::Current(d) => self.pos.checked_add_signed(d),
        }
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "seek before byte 0"))?;
        self.pos = target;
        Ok(target)
    }
}
