//! Property tests of the container parsers (proptest): on random or damaged bytes they
//! return an error, never panic. Complements the cargo-fuzz targets in `fuzz/`, which run
//! longer but only weekly.

use proptest::prelude::*;

/// Start of a Matroska file (EBML header ID) and of an MP4 (`ftyp` box), so that the random
/// tail reaches deep into each parser instead of failing on the first bytes.
const EBML_MAGIC: [u8; 4] = [0x1A, 0x45, 0xDF, 0xA3];
const MP4_FTYP: [u8; 8] = [0, 0, 0, 0x18, b'f', b't', b'y', b'p'];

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
}
