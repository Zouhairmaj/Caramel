//! Any bytes, through the same entry point as a scan: container detection, then the
//! MKV or MP4 parser. It must return an error, never panic or hang.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = caramel_probe::probe_bytes(data);
});
