//! From the Annex B byte stream the PC encoders write (NAL units behind `00 00 01` start
//! codes, SPS and PPS ahead of each IDR) to what Caramel's MP4 writer takes: NAL units behind
//! 4-byte lengths, and the parameter sets apart, for the `avcC` record.

/// NAL unit types (ITU-T H.264 table 7-1) this module treats specially.
const NAL_IDR: u8 = 5;
const NAL_SPS: u8 = 7;
const NAL_PPS: u8 = 8;
const NAL_AUD: u8 = 9;
const NAL_FILLER: u8 = 12;

/// One encoded picture taken out of an Annex B stream.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct AccessUnit {
    /// The picture's NAL units behind 4-byte big-endian lengths. Parameter sets, access unit
    /// delimiters and filler are left out: the `avcC` record carries the first, an MP4 sample
    /// needs neither of the others.
    pub(crate) data: Vec<u8>,
    /// The picture is an IDR.
    pub(crate) keyframe: bool,
    /// The last SPS and PPS met in the stream, when it carried any.
    pub(crate) sps: Option<Vec<u8>>,
    pub(crate) pps: Option<Vec<u8>>,
}

/// The NAL units of an Annex B stream, without their start codes.
pub(crate) fn nal_units(stream: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut rest = stream;
    let mut started = false;
    std::iter::from_fn(move || {
        loop {
            if !started {
                // Skip to just after the first start code.
                let at = find_start_code(rest)?;
                rest = &rest[at + 3..];
                started = true;
            }
            if rest.is_empty() {
                return None;
            }
            let (nal, next) = match find_start_code(rest) {
                Some(at) => (&rest[..at], &rest[at + 3..]),
                None => (rest, &rest[rest.len()..]),
            };
            rest = next;
            // Zero bytes before a start code are padding (`trailing_zero_8bits`, or the first
            // byte of a 4-byte start code): a NAL unit never ends on a zero byte.
            let end = nal.iter().rposition(|b| *b != 0).map_or(0, |i| i + 1);
            if end > 0 {
                return Some(&nal[..end]);
            }
        }
    })
}

/// Position of the next `00 00 01` in `bytes`.
fn find_start_code(bytes: &[u8]) -> Option<usize> {
    bytes.windows(3).position(|w| w == [0, 0, 1])
}

/// Reads the Annex B bytes of one picture.
pub(crate) fn access_unit(stream: &[u8]) -> AccessUnit {
    let mut unit = AccessUnit {
        data: Vec::with_capacity(stream.len()),
        ..AccessUnit::default()
    };
    for nal in nal_units(stream) {
        match nal[0] & 0x1F {
            NAL_SPS => unit.sps = Some(nal.to_vec()),
            NAL_PPS => unit.pps = Some(nal.to_vec()),
            NAL_AUD | NAL_FILLER => {}
            kind => {
                // A NAL unit over 4 GiB cannot come out of an encoder; skipped rather than
                // written with a wrong length.
                let Ok(len) = u32::try_from(nal.len()) else {
                    continue;
                };
                unit.keyframe |= kind == NAL_IDR;
                unit.data.extend_from_slice(&len.to_be_bytes());
                unit.data.extend_from_slice(nal);
            }
        }
    }
    unit
}

/// Interleaves the U and V planes of a `width`×`height` 4:2:0 picture into `out` as NV12
/// (the Y plane, then one plane of U,V pairs), tightly packed. `out` is resized and fully
/// rewritten, so one buffer serves every picture.
pub(crate) fn nv12(picture: &crate::Yuv420<'_>, width: u32, height: u32, out: &mut Vec<u8>) {
    let (w, h) = (width as usize, height as usize);
    let luma = w * h;
    let chroma = (w / 2) * (h / 2);
    out.clear();
    out.reserve(luma + 2 * chroma);
    out.extend_from_slice(&picture.y[..luma]);
    for (u, v) in picture.u[..chroma].iter().zip(&picture.v[..chroma]) {
        out.push(*u);
        out.push(*v);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nal_units_are_split_on_three_and_four_byte_start_codes() {
        let stream = [
            0, 0, 0, 1, 0x67, 1, 2, // SPS behind a 4-byte start code
            0, 0, 1, 0x68, 3, // PPS behind a 3-byte one
            0, 0, 0, 1, 0x65, 4, 5, 6, // IDR slice
        ];
        let nals: Vec<&[u8]> = nal_units(&stream).collect();
        assert_eq!(
            nals,
            [&[0x67, 1, 2][..], &[0x68, 3][..], &[0x65, 4, 5, 6][..]]
        );
    }

    #[test]
    fn bytes_before_the_first_start_code_and_empty_units_are_ignored() {
        assert_eq!(nal_units(&[]).count(), 0);
        assert_eq!(nal_units(&[9, 9, 9]).count(), 0);
        assert_eq!(nal_units(&[0, 0, 1]).count(), 0);
        let stream = [7, 0, 0, 1, 0, 0, 1, 0x41, 9, 0, 0, 0];
        let nals: Vec<&[u8]> = nal_units(&stream).collect();
        assert_eq!(nals, [&[0x41, 9][..]]);
    }

    #[test]
    fn an_idr_access_unit_gives_its_parameter_sets_and_length_prefixed_slices() {
        let stream = [
            0, 0, 0, 1, 0x09, 0x10, // access unit delimiter: dropped
            0, 0, 0, 1, 0x67, 100, 0, 31, // SPS
            0, 0, 0, 1, 0x68, 0xEE, // PPS
            0, 0, 0, 1, 0x06, 5, 1, // SEI: kept
            0, 0, 1, 0x65, 0xAA, // IDR slice
            0, 0, 1, 0x65, 0xBB, 0xCC, // second slice of the same picture
            0, 0, 1, 0x0C, 0xFF, 0x80, // filler: dropped
        ];
        let unit = access_unit(&stream);
        assert!(unit.keyframe);
        assert_eq!(unit.sps.as_deref(), Some(&[0x67, 100, 0, 31][..]));
        assert_eq!(unit.pps.as_deref(), Some(&[0x68, 0xEE][..]));
        assert_eq!(
            unit.data,
            [
                0, 0, 0, 3, 0x06, 5, 1, // SEI
                0, 0, 0, 2, 0x65, 0xAA, // slice 1
                0, 0, 0, 3, 0x65, 0xBB, 0xCC, // slice 2
            ]
        );
    }

    #[test]
    fn a_p_picture_is_not_a_keyframe_and_has_no_parameter_sets() {
        let unit = access_unit(&[0, 0, 0, 1, 0x41, 1, 2, 3]);
        assert!(!unit.keyframe);
        assert_eq!(unit.sps, None);
        assert_eq!(unit.pps, None);
        assert_eq!(unit.data, [0, 0, 0, 4, 0x41, 1, 2, 3]);
    }

    #[test]
    fn nv12_interleaves_the_chroma_planes_and_forgets_the_previous_picture() {
        let y: Vec<u8> = (0..16).collect();
        let u = [100, 101, 102, 103];
        let v = [200, 201, 202, 203];
        let mut out = vec![7; 99];
        nv12(
            &crate::Yuv420 {
                y: &y,
                u: &u,
                v: &v,
            },
            4,
            4,
            &mut out,
        );
        assert_eq!(&out[..16], &y[..]);
        assert_eq!(&out[16..], [100, 200, 101, 201, 102, 202, 103, 203]);
    }
}
