//! The audio and video bitstream readers that look inside the first packets
//! (E-AC-3 extension, TrueHD Atmos, HEVC HDR10+ SEI).
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = caramel_probe::bitstream::eac3_extension(data);
    let _ = caramel_probe::bitstream::truehd_atmos(data);
    if let Some((&first, rest)) = data.split_first() {
        // NAL length size is 1, 2 or 4 in real files; let the input pick it.
        let nal_length_size = [1, 2, 4][usize::from(first % 3)];
        let _ = caramel_probe::bitstream::hevc_has_hdr10_plus(rest, nal_length_size);
    }
});
