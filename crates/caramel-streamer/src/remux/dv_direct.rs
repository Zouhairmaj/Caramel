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
//! headers, and reads each video frame whole before handing out any of its bytes.

use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use caramel_core::{CaramelError, CaramelResult, TrackKind};

use crate::remux::dolby_vision::{
    SameSizeOutcome, convert_p7_sample_same_size, parse_hvcc_nal_length_size,
    rewrite_dv_config_p7_to_81,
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
    /// or no cluster.
    ///
    /// # Errors
    /// Returns an error when the file cannot be read or is not Matroska.
    pub fn open(path: &Path) -> CaramelResult<Option<Self>> {
        let index = MkvIndex::open(path)?;
        let mut file = io::BufReader::with_capacity(16 * 1024, std::fs::File::open(path)?);
        Self::from_index(&index, &mut file)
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
    let mut pos = start;
    for _ in 0..MAX_HEADER_ELEMENTS {
        if pos >= end {
            break;
        }
        seek_to(reader, pos)?;
        let entry = read_element_header(reader, end)?;
        let Some(entry_end) = entry.data_end(end) else {
            break;
        };
        if entry.id == ID_TRACK_ENTRY {
            let children = children_of(reader, entry.data_start, entry_end)?;
            let number = children.iter().find(|c| c.0.id == ID_TRACK_NUMBER);
            if let Some((h, len)) = number
                && *len <= 8
            {
                seek_to(reader, h.data_start)?;
                if read_uint(reader, *len)? == track_number {
                    let mut patches = Vec::new();
                    for (mapping, len) in children
                        .iter()
                        .filter(|c| c.0.id == ID_BLOCK_ADDITION_MAPPING)
                    {
                        let end = mapping.data_start + len;
                        patches.extend(mapping_patches(reader, mapping.data_start, end)?);
                    }
                    return Ok(patches);
                }
            }
        }
        pos = entry_end;
    }
    Ok(Vec::new())
}

/// The direct children of the element whose data spans `start..end`, with their data lengths.
fn children_of<R: Read + Seek>(
    reader: &mut R,
    start: u64,
    end: u64,
) -> CaramelResult<Vec<(EbmlHeader, u64)>> {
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
        out.push((header, child_end - header.data_start));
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
    for (header, len) in &children {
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
    /// The payload of one video frame, converted as a whole.
    Frame { start: u64, end: u64 },
}

/// Where the walk through a cluster stands.
#[derive(Debug, Clone, Copy)]
struct Walk {
    /// End of the cluster's data (for an unknown size, found by walking).
    cluster_end: Option<u64>,
    /// Offset of the next element to read.
    next: u64,
    /// End of the `BlockGroup` the walk is in.
    group_end: Option<u64>,
    /// The last video frame found, which the next read usually asks for.
    frame: Option<(u64, u64)>,
}

/// Counts of frames, for the log at the end of a stream.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DvDirectStats {
    /// Frames converted to Profile 8.1.
    pub converted: u64,
    /// Frames with Dolby Vision data served as they are (see [`SameSizeOutcome::Kept`]).
    pub kept: u64,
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

    /// Frames converted and kept so far.
    #[must_use]
    pub const fn stats(&self) -> DvDirectStats {
        self.stats
    }

    /// Where the stretch holding `pos` ends, and whether it is a frame.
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
                // range request starting at that cluster would.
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
            && let Some((start, end)) = walk.frame
            && (start..end).contains(&pos)
        {
            return Ok(Span::Frame { start, end });
        }
        let usable = self
            .walk
            .is_some_and(|w| w.next <= pos && w.cluster_end.is_none_or(|end| pos < end));
        if !usable {
            let hint_index = self.plan.cluster_hints.partition_point(|&o| o <= pos);
            let from = self.plan.cluster_hints[hint_index.saturating_sub(1)];
            if let Some(span) = self.seat(from, pos)? {
                return Ok(span);
            }
        }
        self.walk_inside(pos)
    }

    /// Hops over top-level elements from `from` to the one holding `pos`. Returns a span when
    /// `pos` is not inside a cluster's elements (a cluster header, another top-level element).
    fn seat(&mut self, mut from: u64, pos: u64) -> CaramelResult<Option<Span>> {
        let file_size = self.plan.file_size;
        self.walk = None;
        for _ in 0..MAX_CLUSTERS_SCAN {
            if from >= file_size {
                return Ok(Some(Span::Raw { end: file_size }));
            }
            seek_to(&mut self.inner, from)?;
            let header = read_element_header(&mut self.inner, file_size)?;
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
        Err(CaramelError::Validation("too many clusters".into()))
    }

    /// The end of a cluster written without a size: the first element that is not one of its
    /// children.
    fn unknown_cluster_end(&mut self, data_start: u64) -> CaramelResult<u64> {
        let file_size = self.plan.file_size;
        let mut pos = data_start;
        for _ in 0..MAX_HEADER_ELEMENTS * 16 {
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
        for _ in 0..MAX_HEADER_ELEMENTS * 16 {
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
                if let Some(span) = self.seat(cluster_end, pos)? {
                    return Ok(span);
                }
                continue;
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
                    Some(payload_start) => {
                        walk.frame = Some((payload_start, element_end));
                        if pos < payload_start {
                            Span::Raw { end: payload_start }
                        } else {
                            Span::Frame {
                                start: payload_start,
                                end: element_end,
                            }
                        }
                    }
                    None => Span::Raw { end: element_end },
                }
            } else {
                walk.next = element_end;
                Span::Raw { end: element_end }
            };
            self.walk = Some(walk);

            let span_end = match span {
                Span::Raw { end } | Span::Frame { end, .. } => end,
            };
            if pos >= element_start && pos < span_end {
                return Ok(span);
            }
            if pos < element_start {
                return Err(CaramelError::Validation("walk went past its target".into()));
            }
        }
        Err(CaramelError::Validation(
            "cluster has too many elements".into(),
        ))
    }

    /// The offset of a block's frame when it is an unlaced frame of the video track.
    fn video_payload_start(
        &mut self,
        header: EbmlHeader,
        element_end: u64,
    ) -> CaramelResult<Option<u64>> {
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
        let mut track = u64::from(first & (0xFF >> vint_len));
        for &b in &head[1..vint_len] {
            track = (track << 8) | u64::from(b);
        }
        let flags = head[vint_len + 2];
        let lacing = (flags >> 1) & 0x03;
        if track != self.plan.video_track || lacing != 0 {
            return Ok(None);
        }
        let payload_start = header.data_start + vint_len as u64 + 3;
        if element_end - payload_start > MAX_BLOCK_BYTES {
            return Ok(None);
        }
        Ok(Some(payload_start))
    }

    /// Reads and converts the frame `start..end`, keeping it for the reads that follow.
    fn load_frame(&mut self, start: u64, end: u64) -> io::Result<()> {
        if self.frame.as_ref().is_some_and(|(s, _)| *s == start) {
            return Ok(());
        }
        let len = usize::try_from(end - start)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "frame too large"))?;
        let mut buf = vec![0u8; len];
        seek_to(&mut self.inner, start)?;
        self.inner.read_exact(&mut buf)?;
        match convert_p7_sample_same_size(&mut buf, self.plan.nal_length_size) {
            SameSizeOutcome::Converted => self.stats.converted += 1,
            SameSizeOutcome::Kept => self.stats.kept += 1,
            SameSizeOutcome::NoDolbyVision => {}
        }
        self.frame = Some((start, buf));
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
        match self.span_at(pos)? {
            Span::Frame { start, end } => {
                self.load_frame(start, end)?;
                self.read(buf)
            }
            Span::Raw { end } => {
                let end = end.min(self.plan.file_size);
                let want = usize::try_from(end.saturating_sub(pos))
                    .unwrap_or(usize::MAX)
                    .min(buf.len());
                if want == 0 {
                    return Ok(0);
                }
                seek_to(&mut self.inner, pos)?;
                let n = self.inner.read(&mut buf[..want])?;
                self.apply_patches(pos, &mut buf[..n]);
                self.pos += n as u64;
                Ok(n)
            }
        }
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
