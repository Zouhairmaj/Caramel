//! Property tests of the container parsers (proptest): on random or damaged bytes they
//! return an error, never panic. Complements the cargo-fuzz targets in `fuzz/`, which run
//! longer but only weekly.

use proptest::prelude::*;

/// Start of a Matroska file (EBML header ID) and of an MP4 (`ftyp` box), so that the random
/// tail reaches deep into each parser instead of failing on the first bytes.
const EBML_MAGIC: [u8; 4] = [0x1A, 0x45, 0xDF, 0xA3];
const MP4_FTYP: [u8; 8] = [0, 0, 0, 0x18, b'f', b't', b'y', b'p'];

/// The chunk names an AVI parser acts on, and one it does not know.
const AVI_CHUNKS: [&[u8; 4]; 12] = [
    b"LIST", b"RIFF", b"avih", b"dmlh", b"strh", b"strf", b"strn", b"JUNK", b"00dc", b"01wb",
    b"idx1", b"zzzz",
];
/// What a `LIST` holds, or the kind of stream in a `strh`.
const AVI_TYPES: [&[u8; 4]; 6] = [b"hdrl", b"strl", b"movi", b"rec ", b"vids", b"auds"];

proptest! {
    #[test]
    fn random_bytes_never_panic(data in proptest::collection::vec(any::<u8>(), 0..4096)) {
        let _ = caramel_probe::probe_bytes(&data);
    }

    #[test]
    fn random_matroska_never_panics(tail in proptest::collection::vec(any::<u8>(), 0..4096)) {
        let data = [EBML_MAGIC.as_slice(), &tail].concat();
        let _ = caramel_probe::probe_bytes(&data);
    }

    #[test]
    fn random_mp4_never_panics(tail in proptest::collection::vec(any::<u8>(), 0..4096)) {
        let data = [MP4_FTYP.as_slice(), &tail].concat();
        let _ = caramel_probe::probe_bytes(&data);
    }

    /// Chunks in any order, with sizes that lie: an answer or an error, always.
    #[test]
    fn random_avi_chunks_never_panic(
        chunks in proptest::collection::vec(
            (
                proptest::sample::select(&AVI_CHUNKS[..]),
                proptest::option::of(any::<u32>()),
                proptest::sample::select(&AVI_TYPES[..]),
                proptest::collection::vec(any::<u8>(), 0..64),
            ),
            0..40,
        ),
    ) {
        let mut data = b"RIFF\0\0\0\0AVI ".to_vec();
        for (name, lie, kind, body) in chunks {
            let size = lie.unwrap_or(4 + body.len() as u32);
            data.extend_from_slice(name);
            data.extend_from_slice(&size.to_le_bytes());
            data.extend_from_slice(kind);
            data.extend_from_slice(&body);
            if body.len() % 2 == 1 {
                data.push(0);
            }
        }
        let _ = caramel_probe::probe_bytes(&data);
    }
}
