//! Writes disc images (`.iso`) for tests (`CAR-106`): a folder of the disk as a UDF 2.50 file
//! system with a metadata partition, as on a Blu-ray disc, or as UDF 1.02 without one. The
//! layouts are those `libudfread` reads (the reader of `libbluray`), so FFmpeg's `bluray:`
//! input opens these images too. Also a bare ISO 9660 image.
//!
//! Shared by several test files (`#[path]`), like `bluray_disc.rs`.
#![allow(dead_code, reason = "each test file uses a part of it")]

use std::fs;
use std::path::Path;

pub const BLOCK: usize = 2048;
/// First block of the partition, as on Blu-ray discs.
pub const PARTITION: usize = 288;
/// Where the metadata (directories and file entries) starts in the partition.
pub const METADATA: usize = 32;

/// How [`udf`] writes an image.
#[derive(Clone, Copy)]
pub struct Layout {
    /// UDF 2.50 with a metadata partition; UDF 1.02 otherwise.
    pub metadata_partition: bool,
    /// Largest extent of a file, in blocks. Another block sits between two extents.
    pub extent_blocks: usize,
    /// Directories stored inside their file entry.
    pub inline_directories: bool,
}

pub const BLU_RAY: Layout = Layout {
    metadata_partition: true,
    extent_blocks: 1 << 18,
    inline_directories: false,
};

fn crc(data: &[u8]) -> u16 {
    data.iter().fold(0_u16, |crc, byte| {
        (0..8).fold(crc ^ u16::from(*byte) << 8, |c, _| {
            if c & 0x8000 == 0 {
                c << 1
            } else {
                c << 1 ^ 0x1021
            }
        })
    })
}

fn put(block: &mut [u8], at: usize, bytes: &[u8]) {
    block[at..at + bytes.len()].copy_from_slice(bytes);
}

fn n16(n: usize) -> [u8; 2] {
    u16::try_from(n).expect("test data fits").to_le_bytes()
}

fn n32(n: usize) -> [u8; 4] {
    u32::try_from(n).expect("test data fits").to_le_bytes()
}

/// Fills in the descriptor tag of `block`, whose content is `len` bytes long.
pub fn tag(block: &mut [u8], id: usize, location: usize, version: usize, len: usize) {
    let check = crc(&block[16..len]);
    put(block, 0, &n16(id));
    put(block, 2, &n16(version));
    block[4] = 0;
    put(block, 8, &check.to_le_bytes());
    put(block, 10, &n16(len - 16));
    put(block, 12, &n32(location));
    block[4] = block[..16].iter().fold(0_u8, |sum, b| sum.wrapping_add(*b));
}

fn long_ad(kind: usize, len: usize, block: usize, partition: usize) -> [u8; 16] {
    let mut ad = [0; 16];
    put(&mut ad, 0, &n32(kind << 30 | len));
    put(&mut ad, 4, &n32(block));
    put(&mut ad, 8, &n16(partition));
    ad
}

fn short_ad(len: usize, block: usize) -> [u8; 8] {
    let mut ad = [0; 8];
    put(&mut ad, 0, &n32(len));
    put(&mut ad, 4, &n32(block));
    ad
}

fn regid(name: &str, suffix: &[u8]) -> [u8; 32] {
    let mut id = [0; 32];
    put(&mut id, 1, name.as_bytes());
    put(&mut id, 24, suffix);
    id
}

struct Writer {
    layout: Layout,
    /// Blocks of the metadata: file set, file entries, directories.
    metadata: Vec<[u8; BLOCK]>,
    /// File contents, from the block after the metadata.
    data: Vec<u8>,
    /// First block of `data` in the partition.
    data_at: usize,
}

impl Writer {
    fn version(&self) -> usize {
        if self.layout.metadata_partition { 3 } else { 2 }
    }

    /// The number of the partition that holds the metadata, and what a block of the metadata
    /// is called there.
    fn metadata_place(&self, block: usize) -> (usize, usize) {
        if self.layout.metadata_partition {
            (1, block)
        } else {
            (0, METADATA + block)
        }
    }

    fn reserve(&mut self) -> usize {
        self.metadata.push([0; BLOCK]);
        self.metadata.len() - 1
    }

    /// A file entry: `ad_kind` 0 for short descriptors, 1 for long ones, 3 for data inside.
    fn entry(&self, kind: u8, ad_kind: usize, len: usize, ads: &[u8], block: usize) -> [u8; BLOCK] {
        let mut b = [0; BLOCK];
        put(&mut b, 20, &n16(4));
        put(&mut b, 24, &n16(1));
        b[27] = kind;
        put(&mut b, 34, &n16(ad_kind));
        put(&mut b, 48, &n16(1));
        put(&mut b, 56, &(len as u64).to_le_bytes());
        // An extended file entry in UDF 2.50, a plain one before.
        let (id, sizes_at) = if self.layout.metadata_partition {
            put(&mut b, 64, &(len as u64).to_le_bytes());
            (266, 208)
        } else {
            (261, 168)
        };
        put(&mut b, sizes_at + 4, &n32(ads.len()));
        put(&mut b, sizes_at + 8, ads);
        tag(&mut b, id, block, self.version(), sizes_at + 8 + ads.len());
        b
    }

    fn file(&mut self, content: &[u8]) -> usize {
        let icb = self.reserve();
        let mut ads: Vec<[u8; 16]> = Vec::new();
        for part in content.chunks(self.layout.extent_blocks * BLOCK) {
            let at = self.data_at + self.data.len() / BLOCK;
            ads.push(long_ad(0, part.len(), at, 0));
            self.data.extend_from_slice(part);
            let end = self.data.len().next_multiple_of(BLOCK);
            self.data.resize(end, 0);
            // What sits between two extents is not the file's.
            self.data.extend_from_slice(&[0xEE; BLOCK]);
        }
        // What does not fit in the entry goes to allocation extent descriptors.
        const HELD: usize = 100;
        let mut chunks: Vec<Vec<u8>> = ads.chunks(HELD).map(|c| c.concat()).collect();
        let next: Vec<usize> = chunks.iter().skip(1).map(|_| self.reserve()).collect();
        for (n, block) in next.iter().enumerate() {
            let (partition, place) = self.metadata_place(*block);
            chunks[n].extend_from_slice(&long_ad(3, BLOCK, place, partition));
        }
        for (block, ads) in next.iter().zip(chunks.iter().skip(1)) {
            let mut b = [0; BLOCK];
            put(&mut b, 20, &n32(ads.len()));
            put(&mut b, 24, ads);
            let place = self.metadata_place(*block).1;
            tag(&mut b, 258, place, self.version(), 24 + ads.len());
            self.metadata[*block] = b;
        }
        let held = chunks.first().map_or(&[][..], Vec::as_slice);
        let place = self.metadata_place(icb).1;
        self.metadata[icb] = self.entry(5, 1, content.len(), held, place);
        icb
    }

    fn directory(&mut self, dir: &Path, parent: Option<usize>) -> usize {
        let icb = self.reserve();
        let mut listing = self.identifier(8 | 2, "", parent.unwrap_or(icb));
        let mut children: Vec<_> = fs::read_dir(dir)
            .expect("read the folder")
            .map(|e| e.expect("folder entry").path())
            .collect();
        children.sort();
        for path in children {
            let name = path.file_name().unwrap().to_str().unwrap().to_owned();
            let id = if path.is_dir() {
                let child = self.directory(&path, Some(icb));
                self.identifier(2, &name, child)
            } else {
                let child = self.file(&fs::read(&path).expect("read the file"));
                self.identifier(0, &name, child)
            };
            listing.extend(id);
        }
        let place = self.metadata_place(icb).1;
        self.metadata[icb] = if self.layout.inline_directories {
            self.entry(4, 3, listing.len(), &listing, place)
        } else {
            let first = self.metadata.len();
            for part in listing.chunks(BLOCK) {
                let block = self.reserve();
                self.metadata[block][..part.len()].copy_from_slice(part);
            }
            let ad = short_ad(listing.len(), self.metadata_place(first).1);
            self.entry(4, 0, listing.len(), &ad, place)
        };
        icb
    }

    fn identifier(&self, flags: u8, name: &str, icb: usize) -> Vec<u8> {
        let mut coded = Vec::new();
        if !name.is_empty() {
            if name.is_ascii() {
                coded.push(8);
                coded.extend_from_slice(name.as_bytes());
            } else {
                coded.push(16);
                coded.extend(name.encode_utf16().flat_map(u16::to_be_bytes));
            }
        }
        let mut id = vec![0; 38];
        put(&mut id, 16, &n16(1));
        id[18] = flags;
        id[19] = u8::try_from(coded.len()).expect("a short name");
        let (partition, place) = self.metadata_place(icb);
        put(&mut id, 20, &long_ad(0, BLOCK, place, partition));
        id.extend(coded);
        let end = id.len().next_multiple_of(4);
        id.resize(end, 0);
        tag(&mut id, 257, 0, self.version(), end);
        id
    }
}

/// The bytes of a UDF image that holds what is in the folder `root`.
#[must_use]
pub fn udf(root: &Path, layout: Layout) -> Vec<u8> {
    // The data goes after the metadata, whose size is not known yet: lay it out twice.
    let mut w = lay_out(root, layout, 0);
    w = lay_out(root, layout, METADATA + w.metadata.len());

    let blocks = w.metadata.len();
    let length = w.data_at + w.data.len() / BLOCK;
    let version = w.version();
    let mut image = vec![0; (PARTITION + METADATA) * BLOCK];
    for (n, id) in [
        b"BEA01",
        if version == 3 { b"NSR03" } else { b"NSR02" },
        b"TEA01",
    ]
    .into_iter()
    .enumerate()
    {
        put(&mut image, (16 + n) * BLOCK + 1, id);
        image[(16 + n) * BLOCK + 6] = 1;
    }
    let revision: &[u8] = if version == 3 { &[0x50, 2] } else { &[2, 1] };

    for sequence in [32, 48] {
        let mut primary = [0; BLOCK];
        put(&mut primary, 24, &[8, b'D', b'I', b'S', b'C']);
        primary[55] = 5;

        let mut partition = [0; BLOCK];
        put(&mut partition, 20, &n16(1));
        put(
            &mut partition,
            24,
            &regid(if version == 3 { "+NSR03" } else { "+NSR02" }, &[]),
        );
        put(&mut partition, 184, &n32(1));
        put(&mut partition, 188, &n32(PARTITION));
        put(&mut partition, 192, &n32(length));

        let mut logical = [0; BLOCK];
        put(&mut logical, 84, &[8, b'D', b'I', b'S', b'C']);
        logical[211] = 5;
        put(&mut logical, 212, &n32(BLOCK));
        put(&mut logical, 216, &regid("*OSTA UDF Compliant", revision));
        let (number, place) = w.metadata_place(0);
        put(&mut logical, 248, &long_ad(0, BLOCK, place, number));
        let mut maps = vec![1, 6, 1, 0, 0, 0];
        if layout.metadata_partition {
            let mut map = [0; 64];
            put(&mut map, 0, &[2, 64]);
            put(&mut map, 4, &regid("*UDF Metadata Partition", revision));
            put(&mut map, 36, &n16(1));
            put(&mut map, 40, &n32(0)); // metadata file
            put(&mut map, 44, &n32(1)); // its mirror
            put(&mut map, 48, &[0xFF; 4]);
            put(&mut map, 52, &n32(32));
            put(&mut map, 56, &n16(32));
            maps.extend(map);
        }
        put(&mut logical, 264, &n32(maps.len()));
        put(
            &mut logical,
            268,
            &n32(if layout.metadata_partition { 2 } else { 1 }),
        );
        put(&mut logical, 440, &maps);

        let mut unallocated = [0; BLOCK];
        put(&mut unallocated, 20, &n32(0));
        let descriptors = [
            (1, primary, 512),
            (5, partition, 512),
            (6, logical, 440 + maps.len()),
            (7, unallocated, 24),
            (8, [0; BLOCK], 512),
        ];
        for (n, (id, mut block, len)) in descriptors.into_iter().enumerate() {
            put(&mut block, 16, &n32(n));
            tag(&mut block, id, sequence + n, version, len);
            put(&mut image, (sequence + n) * BLOCK, &block);
        }
    }
    let mut anchor = [0; BLOCK];
    for (at, sequence) in [(16, 32), (24, 48)] {
        put(&mut anchor, at, &n32(16 * BLOCK));
        put(&mut anchor, at + 4, &n32(sequence));
    }
    tag(&mut anchor, 2, 256, version, 512);
    put(&mut image, 256 * BLOCK, &anchor);

    if layout.metadata_partition {
        let ad = short_ad(blocks * BLOCK, METADATA);
        for (block, kind) in [(0, 250), (1, 251)] {
            let entry = w.entry(kind, 0, blocks * BLOCK, &ad, block);
            put(&mut image, (PARTITION + block) * BLOCK, &entry);
        }
    }
    image.extend(w.metadata.as_flattened());
    image.extend(&w.data);
    image
}

fn lay_out(root: &Path, layout: Layout, data_at: usize) -> Writer {
    let mut w = Writer {
        layout,
        metadata: Vec::new(),
        data: Vec::new(),
        data_at,
    };
    let set = w.reserve();
    let icb = w.directory(root, None);
    let mut b = [0; BLOCK];
    let (partition, place) = w.metadata_place(icb);
    put(&mut b, 400, &long_ad(0, BLOCK, place, partition));
    put(&mut b, 416, &regid("*OSTA UDF Compliant", &[0x50, 2]));
    tag(&mut b, 256, w.metadata_place(set).1, w.version(), 512);
    w.metadata[set] = b;
    w
}

/// An ISO 9660 image without UDF, whose root holds the empty folders `names`.
#[must_use]
pub fn iso9660(names: &[&str]) -> Vec<u8> {
    let record = |name: &[u8], block: usize| {
        let len = (33 + name.len()).next_multiple_of(2);
        let mut r = vec![0; len];
        r[0] = u8::try_from(len).expect("a short name");
        put(&mut r, 2, &n32(block));
        put(&mut r, 10, &n32(BLOCK));
        r[25] = 2; // a folder
        r[32] = u8::try_from(name.len()).expect("a short name");
        put(&mut r, 33, name);
        r
    };
    let mut image = vec![0; 20 * BLOCK];
    for (block, kind) in [(16, 1), (17, 255)] {
        image[block * BLOCK] = kind;
        put(&mut image, block * BLOCK + 1, b"CD001\x01");
    }
    put(&mut image, 16 * BLOCK + 156, &record(&[0], 18));
    let mut root = [record(&[0], 18), record(&[1], 18)].concat();
    for name in names {
        root.extend(record(name.as_bytes(), 19));
    }
    put(&mut image, 18 * BLOCK, &root);
    image
}

/// Encrypts nothing, but makes the stream file `data` look as AACS leaves it: units of 6,144
/// bytes of which only the first 16 can be read.
pub fn scramble(data: &mut [u8]) {
    let mut noise = 0x1234_5678_u32;
    for unit in data.chunks_mut(6144) {
        for byte in unit.iter_mut().skip(16) {
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *byte = noise.to_be_bytes()[0];
        }
        unit[0] |= 0xC0;
    }
}
