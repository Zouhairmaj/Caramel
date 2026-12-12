//! The Matroska / WebM parser alone, on any bytes (starts with an EBML header most of the
//! time once the corpus has grown).
#![no_main]

use std::io::Cursor;

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = caramel_probe::mkv::parse_mkv(&mut Cursor::new(data), data.len() as u64);
});
