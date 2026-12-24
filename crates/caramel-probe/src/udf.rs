//! Reads files inside a disc image (`.iso`) without mounting it (`CAR-106`): the UDF file
//! system of Blu-ray discs (2.50 and 2.60, with their metadata partition) and of DVDs (1.02),
//! as ECMA-167 and OSTA UDF describe it, and the names in the root folder of an ISO 9660 one.
//!
//! An image is an untrusted file. All the places it gives are checked against its size, and
//! opening one stops after [`MAX_READ`] bytes and [`MAX_EXTENTS`] extents, which also ends any
//! loop between its descriptors.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};

/// Size of a block; the only one on optical discs.
pub(crate) const BLOCK: u64 = 2048;
/// Most bytes read from one image to find its film (playlists and clip information included).
/// Room for a disc that hides its film among [`crate::bluray::MAX_PLAYLISTS`] long playlists of
/// 100 KiB.
const MAX_READ: u64 = 256 * 1024 * 1024;
/// Most extents kept for one image. A 3D disc, whose two views are interleaved, has some
/// thousands per clip; the others have a few.
const MAX_EXTENTS: usize = 100_000;
/// Largest folder listing read.
const MAX_DIRECTORY: u64 = 1024 * 1024;
/// Most blocks of a volume descriptor sequence.
const MAX_SEQUENCE: u64 = 64;
/// Most partitions read.
const MAX_PARTITIONS: usize = 8;

const FOLDER: u8 = 4;

/// A run of bytes of a file inside an image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Extent {
    /// Where it starts in the file.
    pub start: u64,
    /// Where it is in the image.
    pub at: u64,
    pub len: u64,
}

/// Appends to `out` the `want` bytes at `from` of the file made of `extents`. Fewer when the
/// file on disk ends before.
pub(crate) fn read_extents(
    file: &mut File,
    extents: &[Extent],
    mut from: u64,
    mut want: u64,
    out: &mut Vec<u8>,
) -> io::Result<()> {
    let first = extents.partition_point(|e| e.start + e.len <= from);
    for extent in &extents[first..] {
        if want == 0 {
            break;
        }
        let inside = from - extent.start;
        let len = (extent.len - inside).min(want);
        file.seek(SeekFrom::Start(extent.at + inside))?;
        if (&mut *file).take(len).read_to_end(out)? as u64 != len {
            break;
        }
        from += len;
        want -= len;
    }
    Ok(())
}

fn bad(why: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

const CUT_SHORT: &str = "it is cut short or damaged";

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    let bytes = data.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes(bytes.try_into().ok()?))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    let bytes = data.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

fn u64_at(data: &[u8], at: usize) -> Option<u64> {
    let bytes = data.get(at..at.checked_add(8)?)?;
    Some(u64::from_le_bytes(bytes.try_into().ok()?))
}

/// The identifier of the descriptor `data` starts with, when its checksum is right.
fn tag_of(data: &[u8]) -> Option<u16> {
    let tag = data.get(..16)?;
    let sum = tag
        .iter()
        .enumerate()
        .filter(|(n, _)| *n != 4)
        .fold(0_u8, |sum, (_, b)| sum.wrapping_add(*b));
    (sum == tag[4]).then(|| u16_at(tag, 0)).flatten()
}

/// A block of a partition, by the number the logical volume gives to that partition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Place {
    block: u32,
    partition: u16,
}

/// The place in a long allocation descriptor (`long_ad`).
fn place_at(data: &[u8], at: usize) -> Option<Place> {
    Some(Place {
        block: u32_at(data, at.checked_add(4)?)?,
        partition: u16_at(data, at.checked_add(8)?)?,
    })
}

enum Partition {
    /// First block in the image and number of blocks.
    Physical { first: u32, blocks: u32 },
    /// The extents of the metadata file, which holds the folders and file entries.
    Metadata(Vec<Extent>),
}

enum Content {
    /// Small files may sit inside their entry.
    Inside(Vec<u8>),
    Extents(Vec<Extent>),
}

/// A file or folder, from its entry.
struct Entry {
    kind: u8,
    len: u64,
    content: Content,
}

/// The image being read, with what is left of its allowance.
struct Source {
    file: File,
    size: u64,
    read: u64,
    extents: usize,
    /// The first error that says nothing of the image's content (a failing disk, a share that
    /// went away) or that stopped the reading: what was found until then cannot be trusted.
    failed: Option<io::Error>,
}

impl Source {
    fn stop(&mut self, error: io::Error) -> io::Error {
        let copy = io::Error::new(error.kind(), error.to_string());
        self.failed.get_or_insert(error);
        copy
    }

    fn read(&mut self, extents: &[Extent], limit: u64) -> io::Result<Vec<u8>> {
        let len = extents.last().map_or(0, |e| e.start + e.len).min(limit);
        // Every extent counts for a block at least: many small reads cost as much.
        self.read += len.max(extents.len() as u64 * BLOCK);
        if self.read > MAX_READ {
            return Err(self.stop(bad("it holds too much to read")));
        }
        let mut data = Vec::new();
        if let Err(error) = read_extents(&mut self.file, extents, 0, len, &mut data) {
            return Err(self.stop(error));
        }
        if data.len() as u64 != len {
            return Err(bad(CUT_SHORT));
        }
        Ok(data)
    }

    /// Reads a block by its number in the image.
    fn block(&mut self, number: u64) -> io::Result<Vec<u8>> {
        let at = number.checked_mul(BLOCK).ok_or_else(|| bad(CUT_SHORT))?;
        self.read(
            &[Extent {
                start: 0,
                at,
                len: BLOCK,
            }],
            BLOCK,
        )
    }
}

/// The file systems an image says it has.
pub(crate) struct Volumes {
    source: Source,
    pub udf: bool,
    /// Place and length of the root folder of its ISO 9660 file system.
    iso_root: Option<Extent>,
}

impl Volumes {
    /// Reads the descriptors at the start of the image: a few blocks.
    pub fn of(file: File, size: u64) -> io::Result<Self> {
        let mut volumes = Self {
            source: Source {
                file,
                size,
                read: 0,
                extents: 0,
                failed: None,
            },
            udf: false,
            iso_root: None,
        };
        for number in 16..48 {
            if (number + 1) * BLOCK > size {
                break;
            }
            let block = volumes.source.block(number)?;
            match &block[1..6] {
                b"CD001" => {
                    if block[0] == 1 && volumes.iso_root.is_none() {
                        volumes.iso_root = iso_extent(&block[156..]);
                    }
                }
                b"BEA01" | b"BOOT2" | b"CDW02" => {}
                b"NSR02" | b"NSR03" => volumes.udf = true,
                // The end, or something else.
                _ => break,
            }
        }
        Ok(volumes)
    }

    /// Whether the image has an ISO 9660 file system.
    pub fn iso9660(&self) -> bool {
        self.iso_root.is_some()
    }

    /// Names in the root folder of the ISO 9660 file system; empty when it cannot be read.
    pub fn iso_names(&mut self) -> io::Result<Vec<String>> {
        let Some(root) = self.iso_root.clone() else {
            return Ok(Vec::new());
        };
        let data = match self.source.read(&[root], MAX_DIRECTORY) {
            Ok(data) => data,
            Err(error) => {
                return self
                    .source
                    .failed
                    .take()
                    .map_or(Ok(Vec::new()), |_| Err(error));
            }
        };
        let mut names = Vec::new();
        // Records do not cross blocks; the rest of a block is zeros.
        for block in data.chunks(BLOCK as usize) {
            let mut rest = block;
            while let Some(len) = rest.first().map(|n| usize::from(*n)).filter(|n| *n >= 34) {
                let Some(record) = rest.get(..len) else {
                    break;
                };
                if let Some(name) = record.get(33..33 + usize::from(record[32])) {
                    names.push(String::from_utf8_lossy(name).into_owned());
                }
                rest = &rest[len..];
            }
        }
        Ok(names)
    }
}

/// The extent of an ISO 9660 directory record.
fn iso_extent(record: &[u8]) -> Option<Extent> {
    Some(Extent {
        start: 0,
        at: u64::from(u32_at(record, 2)?) * BLOCK,
        len: u64::from(u32_at(record, 10)?),
    })
}

/// What a folder lists: a name and where its file entry is.
pub(crate) struct Listed {
    pub name: String,
    pub entry: Place,
    pub folder: bool,
}

/// The UDF file system of an image.
pub(crate) struct Udf {
    source: Source,
    partitions: Vec<Partition>,
    root: Place,
}

impl Udf {
    /// Finds the partitions and the root folder.
    pub fn open(volumes: Volumes) -> io::Result<Self> {
        let mut source = volumes.source;
        let (physical, volume) = volume_descriptors(&mut source)?;
        let field = |at| u32_at(&volume, at).ok_or_else(|| bad(CUT_SHORT));
        if u64::from(field(212)?) != BLOCK {
            return Err(bad("its blocks are not 2,048 bytes long"));
        }
        let mut udf = Self {
            source,
            partitions: Vec::new(),
            root: Place {
                block: 0,
                partition: 0,
            },
        };
        // The partitions as the volume numbers them: a table of maps of variable length.
        let mut metadata = Vec::new();
        let mut at = 440;
        for _ in 0..field(268)?.min(MAX_PARTITIONS as u32) {
            let (Some(kind), Some(len)) = (volume.get(at), volume.get(at + 1)) else {
                return Err(bad(CUT_SHORT));
            };
            let map = volume
                .get(at..at + usize::from(*len))
                .ok_or_else(|| bad(CUT_SHORT))?;
            let number = match kind {
                1 => u16_at(map, 4),
                2 if map.get(5..28) == Some(b"*UDF Metadata Partition") => {
                    metadata.push((udf.partitions.len(), u32_at(map, 40), u32_at(map, 44)));
                    u16_at(map, 38)
                }
                // Packet writing on CD-R and rewritable discs, never on a film disc.
                _ => return Err(bad("it uses a kind of partition Caramel does not read")),
            };
            let (_, first, blocks) = *physical
                .iter()
                .find(|p| Some(p.0) == number)
                .ok_or_else(|| bad(CUT_SHORT))?;
            udf.partitions.push(Partition::Physical { first, blocks });
            at += usize::from(*len);
        }
        // The metadata file is read from the partition it is in, then stands for its own.
        for (index, main, mirror) in metadata {
            let partition = u16::try_from(index).map_err(io::Error::other)?;
            let mut extents = Err(bad(CUT_SHORT));
            for block in [main, mirror].into_iter().flatten() {
                extents = udf.metadata_file(Place { block, partition });
                if extents.is_ok() {
                    break;
                }
            }
            udf.partitions[index] = Partition::Metadata(extents?);
        }
        let set = place_at(&volume, 248).ok_or_else(|| bad(CUT_SHORT))?;
        let set = udf.block(set)?;
        if tag_of(&set) != Some(256) {
            return Err(bad(CUT_SHORT));
        }
        udf.root = place_at(&set, 400).ok_or_else(|| bad(CUT_SHORT))?;
        Ok(udf)
    }

    /// The error that makes everything read so far unreliable, if there was one.
    pub fn failure(&mut self) -> Option<io::Error> {
        self.source.failed.take()
    }

    pub const fn root(&self) -> Place {
        self.root
    }

    pub const fn image_size(&self) -> u64 {
        self.source.size
    }

    fn metadata_file(&mut self, place: Place) -> io::Result<Vec<Extent>> {
        match self.entry(place)? {
            Entry {
                kind: 250 | 251,
                content: Content::Extents(extents),
                ..
            } => Ok(extents),
            _ => Err(bad(CUT_SHORT)),
        }
    }

    /// What the folder at `place` holds.
    pub fn list(&mut self, place: Place) -> io::Result<Vec<Listed>> {
        let entry = self.entry(place)?;
        if entry.kind != FOLDER || entry.len > MAX_DIRECTORY {
            return Err(bad(CUT_SHORT));
        }
        let data = self.content(&entry, MAX_DIRECTORY)?;
        let mut listed = Vec::new();
        let mut rest = data.as_slice();
        while !rest.is_empty() {
            let parsed = identifier(rest).ok_or_else(|| bad(CUT_SHORT))?;
            rest = rest.get(parsed.0..).unwrap_or_default();
            listed.extend(parsed.1);
        }
        Ok(listed)
    }

    /// The content of the file at `place`, at most `limit` bytes.
    pub fn read(&mut self, place: Place, limit: u64) -> io::Result<Vec<u8>> {
        let entry = self.entry(place)?;
        self.content(&entry, limit)
    }

    /// Where the bytes of the file at `place` are in the image.
    pub fn extents(&mut self, place: Place) -> io::Result<Vec<Extent>> {
        match self.entry(place)?.content {
            Content::Extents(extents) => Ok(extents),
            Content::Inside(_) => Err(bad(CUT_SHORT)),
        }
    }

    fn content(&mut self, entry: &Entry, limit: u64) -> io::Result<Vec<u8>> {
        match &entry.content {
            Content::Inside(data) => {
                let len = usize::try_from(limit).map_or(data.len(), |l| l.min(data.len()));
                Ok(data[..len].to_vec())
            }
            Content::Extents(extents) => self.source.read(extents, limit),
        }
    }

    fn block(&mut self, place: Place) -> io::Result<Vec<u8>> {
        let mut extents = Vec::new();
        self.locate(place, BLOCK, &mut extents)?;
        self.source.read(&extents, BLOCK)
    }

    /// Adds to `extents` the `len` bytes at `place`, joined to the last when they follow it.
    fn locate(&mut self, place: Place, len: u64, extents: &mut Vec<Extent>) -> io::Result<()> {
        let from = u64::from(place.block) * BLOCK;
        let partition = self
            .partitions
            .get(usize::from(place.partition))
            .ok_or_else(|| bad(CUT_SHORT))?;
        let mut pieces = Vec::new();
        match partition {
            Partition::Physical { first, blocks } => {
                if from + len > u64::from(*blocks) * BLOCK {
                    return Err(bad(CUT_SHORT));
                }
                pieces.push((u64::from(*first) * BLOCK + from, len));
            }
            Partition::Metadata(parts) => {
                let (mut from, mut len) = (from, len);
                let first = parts.partition_point(|p| p.start + p.len <= from);
                for part in &parts[first..] {
                    let inside = from - part.start;
                    let here = (part.len - inside).min(len);
                    pieces.push((part.at + inside, here));
                    from += here;
                    len -= here;
                    if len == 0 {
                        break;
                    }
                }
                if len > 0 {
                    return Err(bad(CUT_SHORT));
                }
            }
        }
        for (at, len) in pieces {
            if at + len > self.source.size {
                return Err(bad(CUT_SHORT));
            }
            match extents.last_mut() {
                Some(last) if last.at + last.len == at => last.len += len,
                last => {
                    let start = last.map_or(0, |l| l.start + l.len);
                    extents.push(Extent { start, at, len });
                    self.source.extents += 1;
                }
            }
        }
        if self.source.extents > MAX_EXTENTS {
            return Err(self.source.stop(bad("its files are in too many parts")));
        }
        Ok(())
    }

    /// Reads a file entry (or an extended one) and the allocation descriptors of its content.
    fn entry(&mut self, place: Place) -> io::Result<Entry> {
        let block = self.block(place)?;
        let sizes = match tag_of(&block) {
            Some(261) => 168,
            Some(266) => 208,
            _ => return Err(bad(CUT_SHORT)),
        };
        let damaged = || bad(CUT_SHORT);
        // Strategy 4: one entry per file, the only one on read-only discs.
        if u16_at(&block, 20) != Some(4) {
            return Err(bad("it stores its files in a way Caramel does not read"));
        }
        let kind = block[27];
        let len = u64_at(&block, 56).ok_or_else(damaged)?;
        let length_at = |at| usize::try_from(u32_at(&block, at)?).ok();
        let from = length_at(sizes)
            .and_then(|attributes| attributes.checked_add(sizes + 8))
            .ok_or_else(damaged)?;
        let to = length_at(sizes + 4)
            .and_then(|n| from.checked_add(n))
            .ok_or_else(damaged)?;
        let descriptors = block.get(from..to).ok_or_else(damaged)?;
        let long = match u16_at(&block, 34).map(|flags| flags & 7) {
            Some(0) => false,
            Some(1) => true,
            Some(3) => {
                let data = usize::try_from(len)
                    .ok()
                    .and_then(|len| descriptors.get(..len));
                return Ok(Entry {
                    kind,
                    len,
                    content: Content::Inside(data.ok_or_else(damaged)?.to_vec()),
                });
            }
            _ => return Err(damaged()),
        };
        let content = self.allocation(descriptors.to_vec(), long, place.partition, len)?;
        Ok(Entry {
            kind,
            len,
            content: Content::Extents(content),
        })
    }

    /// The extents of a file of `len` bytes. The list of descriptors may go on in other blocks;
    /// each costs a read, so a list that loops ends with the allowance.
    fn allocation(
        &mut self,
        mut descriptors: Vec<u8>,
        long: bool,
        partition: u16,
        len: u64,
    ) -> io::Result<Vec<Extent>> {
        let mut extents = Vec::new();
        let mut left = len;
        loop {
            let mut next = None;
            for ad in descriptors.chunks_exact(if long { 16 } else { 8 }) {
                let raw = u32_at(ad, 0).ok_or_else(|| bad(CUT_SHORT))?;
                let place = if long {
                    place_at(ad, 0)
                } else {
                    u32_at(ad, 4).map(|block| Place { block, partition })
                }
                .ok_or_else(|| bad(CUT_SHORT))?;
                let size = u64::from(raw & 0x3FFF_FFFF);
                if left == 0 || size == 0 {
                    break;
                }
                match raw >> 30 {
                    0 => {
                        let here = size.min(left);
                        // Only the last one may end inside a block.
                        if here < left && !here.is_multiple_of(BLOCK) {
                            return Err(bad(CUT_SHORT));
                        }
                        self.locate(place, here, &mut extents)?;
                        left -= here;
                    }
                    3 => {
                        next = Some(place);
                        break;
                    }
                    // Space without content.
                    _ => return Err(bad(CUT_SHORT)),
                }
            }
            let Some(place) = next.filter(|_| left > 0) else {
                break;
            };
            let block = self.block(place)?;
            let size = u32_at(&block, 20).and_then(|n| usize::try_from(n).ok());
            descriptors = size
                .filter(|_| tag_of(&block) == Some(258))
                .and_then(|n| block.get(24..n.checked_add(24)?))
                .ok_or_else(|| bad(CUT_SHORT))?
                .to_vec();
        }
        if left > 0 {
            return Err(bad(CUT_SHORT));
        }
        Ok(extents)
    }
}

/// A file identifier at the start of `data`: its length, and what it lists unless it is the
/// parent folder or a deleted file.
fn identifier(data: &[u8]) -> Option<(usize, Option<Listed>)> {
    if tag_of(data)? != 257 {
        return None;
    }
    let flags = *data.get(18)?;
    let name_len = usize::from(*data.get(19)?);
    let name_at = 38 + usize::from(u16_at(data, 36)?);
    let name = data.get(name_at..name_at + name_len)?;
    let len = (name_at + name_len).next_multiple_of(4);
    if flags & 0b1100 != 0 {
        return Some((len, None));
    }
    let name = match name.split_first() {
        Some((8 | 254, latin)) => latin.iter().map(|b| char::from(*b)).collect(),
        Some((16 | 255, wide)) => {
            let units: Vec<u16> = wide
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| u16::from_be_bytes(*b))
                .collect();
            String::from_utf16_lossy(&units)
        }
        _ => return Some((len, None)),
    };
    let listed = Listed {
        name,
        entry: place_at(data, 20)?,
        folder: flags & 2 != 0,
    };
    Some((len, Some(listed)))
}

/// Number, first block and length of a partition.
type PhysicalPartition = (u16, u32, u32);

/// The partitions and the logical volume descriptor.
fn volume_descriptors(source: &mut Source) -> io::Result<(Vec<PhysicalPartition>, Vec<u8>)> {
    let last = (source.size / BLOCK).saturating_sub(1);
    for at in [256, last.saturating_sub(256), last] {
        if (at + 1) * BLOCK > source.size {
            continue;
        }
        let anchor = source.block(at)?;
        if tag_of(&anchor) != Some(2) {
            continue;
        }
        // The sequence, then its copy.
        for field in [16, 24] {
            let (Some(len), Some(first)) = (u32_at(&anchor, field), u32_at(&anchor, field + 4))
            else {
                continue;
            };
            let blocks = (u64::from(len) / BLOCK).min(MAX_SEQUENCE);
            if let Some(found) = descriptor_sequence(source, u64::from(first), blocks) {
                return Ok(found);
            }
        }
    }
    Err(bad(CUT_SHORT))
}

fn descriptor_sequence(
    source: &mut Source,
    first: u64,
    blocks: u64,
) -> Option<(Vec<PhysicalPartition>, Vec<u8>)> {
    let mut partitions = Vec::new();
    let mut volume: Option<(u32, Vec<u8>)> = None;
    for number in first..first + blocks {
        let Ok(block) = source.block(number) else {
            break;
        };
        match tag_of(&block) {
            Some(5) if partitions.len() < MAX_PARTITIONS => {
                partitions.push((
                    u16_at(&block, 22)?,
                    u32_at(&block, 188)?,
                    u32_at(&block, 192)?,
                ));
            }
            // The one with the highest number counts.
            Some(6) => {
                let order = u32_at(&block, 16)?;
                if volume.as_ref().is_none_or(|v| v.0 <= order) {
                    volume = Some((order, block));
                }
            }
            None | Some(8) => break,
            Some(_) => {}
        }
    }
    let (_, volume) = volume?;
    (!partitions.is_empty()).then_some((partitions, volume))
}
