//! The MP4 / MOV box parser alone, on any bytes.
#![no_main]

use std::io::Cursor;

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = caramel_probe::mp4::parse_mp4(&mut Cursor::new(data), data.len() as u64);
});
