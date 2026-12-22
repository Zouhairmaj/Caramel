//! Integration tests for the on-the-fly Dolby Vision sanitizer (`CAR-87`).
//!
//! Verifies end-to-end through `fmp4` and `HlsSession`:
//! 1. Level 5 active area offset zeroing on real parsed RPUs (both P7 → 8.1 and P8.1).
//! 2. CMv4.0 → CMv2.9 downgrade stripping CMv4.0 extension metadata (L8/L9/L11/L254) while
//!    preserving CMv2.9 metadata.
//! 3. Clean HDR10 fallback stripping `UNSPEC62` (RPU) + `UNSPEC63` (EL) NALUs from fMP4 media
//!    segments, omitting `dvcC`/`dvvC` from `init.mp4`, and omitting `SUPPLEMENTAL-CODECS`
//!    from `master.m3u8`.

use std::fs;

use caramel_core::TrackKind;
use caramel_streamer::remux::{
    DvSanitizeConfig, DvSanitizeTransform, Fmp4TrackConfig, HEVC_NAL_UNSPEC62, HEVC_NAL_UNSPEC63,
    HlsOptions, HlsSession, MkvCodec, MkvFrame, VIDEO_TIMESCALE, build_init_segment,
    build_media_segment,
};
use dolby_vision::rpu::ConversionMode;
use dolby_vision::rpu::dovi_rpu::DoviRpu;
use dolby_vision::rpu::extension_metadata::blocks::ExtMetadataBlock;
use dolby_vision::rpu::generate::GenerateConfig;
use tempfile::tempdir;

fn build_minimal_hvcc(nal_length_size: usize) -> Vec<u8> {
    let mut hvcc = vec![0u8; 23];
    hvcc[0] = 1;
    hvcc[1] = 0x02; // Main 10
    hvcc[12] = 153; // Level 5.1
    hvcc[13] = 0xF0;
    hvcc[15] = 0xFC;
    hvcc[16] = 0xFD;
    hvcc[17] = 0xFA;
    hvcc[18] = 0xFA;
    hvcc[21] = 0xFC | (((nal_length_size - 1) as u8) & 0x03);
    hvcc[22] = 0;
    hvcc
}

fn build_dv_record(profile: u8, el_present: bool, compat_id: u8) -> Vec<u8> {
    let mut rec = vec![0u8; 24];
    rec[0] = 1;
    rec[1] = 0;
    rec[2] = profile << 1;
    rec[3] = (6 << 3) | 0b101 | (u8::from(el_present) << 1);
    rec[4] = compat_id << 4;
    rec
}

fn wrap_nalus(nalus: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    for nalu in nalus {
        out.extend_from_slice(&(nalu.len() as u32).to_be_bytes());
        out.extend_from_slice(nalu);
    }
    out
}

fn split_nalus(sample: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos < sample.len() {
        let len = u32::from_be_bytes([
            sample[pos],
            sample[pos + 1],
            sample[pos + 2],
            sample[pos + 3],
        ]) as usize;
        let start = pos + 4;
        let end = start + len;
        out.push(sample[start..end].to_vec());
        pos = end;
    }
    out
}

fn find_box_payload<'a>(buf: &'a [u8], fourcc: &[u8; 4]) -> Option<&'a [u8]> {
    for i in 4..buf.len().saturating_sub(4) {
        if &buf[i..i + 4] == fourcc {
            let size =
                u32::from_be_bytes([buf[i - 4], buf[i - 3], buf[i - 2], buf[i - 1]]) as usize;
            let payload_start = i + 4;
            let box_end = (i - 4).checked_add(size)?;
            if box_end <= buf.len() && payload_start <= box_end {
                return Some(&buf[payload_start..box_end]);
            }
        }
    }
    None
}

fn encode_vint_size(len: usize) -> Vec<u8> {
    if len < 0x7F {
        vec![0x80 | (len as u8)]
    } else if len < 0x3FFF {
        (0x4000u16 | (len as u16)).to_be_bytes().to_vec()
    } else {
        (0x1000_0000u32 | (len as u32)).to_be_bytes().to_vec()
    }
}

fn ebml_elem(id: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(id.len() + 4 + payload.len());
    out.extend_from_slice(id);
    out.extend_from_slice(&encode_vint_size(payload.len()));
    out.extend_from_slice(payload);
    out
}

fn build_synthetic_dv_mkv(
    hvcc: &[u8],
    dv_fourcc: u32,
    dv_record: &[u8],
    video_sample: &[u8],
) -> Vec<u8> {
    let ebml = ebml_elem(
        &[0x1A, 0x45, 0xDF, 0xA3],
        &ebml_elem(&[0x42, 0x82], b"matroska"),
    );

    let mut info_body = Vec::new();
    info_body.extend_from_slice(&ebml_elem(&[0x2A, 0xD7, 0xB1], &1_000_000u32.to_be_bytes()));
    info_body.extend_from_slice(&ebml_elem(&[0x44, 0x89], &2000.0f64.to_be_bytes()));
    let info = ebml_elem(&[0x15, 0x49, 0xA9, 0x66], &info_body);

    let mut video_body = Vec::new();
    video_body.extend_from_slice(&ebml_elem(&[0xB0], &3840u16.to_be_bytes()));
    video_body.extend_from_slice(&ebml_elem(&[0xBA], &2160u16.to_be_bytes()));

    let mut bam_body = Vec::new();
    bam_body.extend_from_slice(&ebml_elem(&[0x41, 0xE7], &dv_fourcc.to_be_bytes()));
    bam_body.extend_from_slice(&ebml_elem(&[0x41, 0xED], dv_record));

    let mut te_body = Vec::new();
    te_body.extend_from_slice(&ebml_elem(&[0xD7], &[1]));
    te_body.extend_from_slice(&ebml_elem(&[0x83], &[1]));
    te_body.extend_from_slice(&ebml_elem(&[0x86], b"V_MPEGH/ISO/HEVC"));
    te_body.extend_from_slice(&ebml_elem(&[0x63, 0xA2], hvcc));
    te_body.extend_from_slice(&ebml_elem(&[0xE0], &video_body));
    te_body.extend_from_slice(&ebml_elem(&[0x41, 0xE4], &bam_body));

    let tracks = ebml_elem(&[0x16, 0x54, 0xAE, 0x6B], &ebml_elem(&[0xAE], &te_body));

    let mut simple_block = Vec::with_capacity(4 + video_sample.len());
    simple_block.push(0x81);
    simple_block.extend_from_slice(&0i16.to_be_bytes());
    simple_block.push(0x80);
    simple_block.extend_from_slice(video_sample);

    let mut cluster_body = Vec::new();
    cluster_body.extend_from_slice(&ebml_elem(&[0xE7], &[0]));
    cluster_body.extend_from_slice(&ebml_elem(&[0xA3], &simple_block));
    let cluster = ebml_elem(&[0x1F, 0x43, 0xB6, 0x75], &cluster_body);

    let mut segment_body = Vec::new();
    segment_body.extend_from_slice(&info);
    segment_body.extend_from_slice(&tracks);
    segment_body.extend_from_slice(&cluster);
    let segment = ebml_elem(&[0x18, 0x53, 0x80, 0x67], &segment_body);

    let mut file = Vec::with_capacity(ebml.len() + segment.len());
    file.extend_from_slice(&ebml);
    file.extend_from_slice(&segment);
    file
}

#[test]
fn hls_sanitizer_zeros_l5_offsets_and_downgrades_cmv40_to_cmv29() {
    let dir = tempdir().unwrap();
    let mkv_path = dir.path().join("dv_p7_cmv40_bad_l5.mkv");

    let mut rpu = DoviRpu::profile81_config(&GenerateConfig::default()).unwrap();
    rpu.convert_with_mode(ConversionMode::ToMel).unwrap();
    rpu.set_active_area_offsets(0, 0, 276, 276).unwrap();
    rpu.add_cmv40_safe_default_metadata().unwrap();
    assert_eq!(rpu.dovi_profile, 7);
    assert!(rpu.vdr_dm_data.as_ref().unwrap().cmv40_metadata.is_some());
    let rpu_nalu = rpu.write_hevc_unspec62_nalu().unwrap();

    let idr_slice = vec![0x26, 0x01, 0x10, 0x20, 0x30, 0x40];
    let el_nalu = vec![HEVC_NAL_UNSPEC63 << 1, 0x01, 0xCA, 0xFE];
    let sample = wrap_nalus(&[&idr_slice, &el_nalu, &rpu_nalu]);

    let hvcc = build_minimal_hvcc(4);
    let dvcc_p7 = build_dv_record(7, true, 6);
    fs::write(
        &mkv_path,
        build_synthetic_dv_mkv(&hvcc, 0x6476_6343, &dvcc_p7, &sample),
    )
    .unwrap();

    // 1. P7 -> 8.1 mode fixes L5 automatically while keeping CMv4.0 intact.
    let p81_session = HlsSession::open_with_options(
        &mkv_path,
        HlsOptions {
            dv_sanitize: Some(DvSanitizeConfig::p7_to_81()),
            ..HlsOptions::default()
        },
    )
    .unwrap();
    let seg_p81 = p81_session.generate_media_segment(0).unwrap();
    let nalus = split_nalus(find_box_payload(&seg_p81, b"mdat").unwrap());
    assert_eq!(nalus.len(), 2);
    assert_eq!(nalus[0], idr_slice);
    assert_eq!((nalus[1][0] >> 1) & 0x3F, HEVC_NAL_UNSPEC62);

    let parsed = DoviRpu::parse_unspec62_nalu(&nalus[1]).unwrap();
    assert_eq!(parsed.dovi_profile, 8);
    assert!(parsed.el_type.is_none());
    let dm = parsed.vdr_dm_data.as_ref().unwrap();
    let ExtMetadataBlock::Level5(l5) = dm.get_block(5).unwrap() else {
        panic!("expected L5 block");
    };
    assert_eq!(l5.get_offsets(), (0, 0, 0, 0), "L5 offsets must be zeroed");
    assert!(
        dm.cmv40_metadata.is_some(),
        "CMv4.0 metadata should remain when downgrade is not requested"
    );

    // 2. CMv2.9 mode converts P7 -> 8.1, zeros L5, AND strips CMv4.0 extension metadata.
    let cm29_session = HlsSession::open_with_options(
        &mkv_path,
        HlsOptions {
            dv_sanitize: Some(DvSanitizeConfig::cmv29()),
            ..HlsOptions::default()
        },
    )
    .unwrap();
    let seg_cm29 = cm29_session.generate_media_segment(0).unwrap();
    let nalus = split_nalus(find_box_payload(&seg_cm29, b"mdat").unwrap());
    assert_eq!(nalus.len(), 2);
    let parsed_cm29 = DoviRpu::parse_unspec62_nalu(&nalus[1]).unwrap();
    assert_eq!(parsed_cm29.dovi_profile, 8);
    let dm_cm29 = parsed_cm29.vdr_dm_data.as_ref().unwrap();
    let ExtMetadataBlock::Level5(l5) = dm_cm29.get_block(5).unwrap() else {
        panic!("expected L5 block");
    };
    assert_eq!(l5.get_offsets(), (0, 0, 0, 0));
    assert!(dm_cm29.cmv29_metadata.is_some(), "CMv2.9 must remain");
    assert!(
        dm_cm29.cmv40_metadata.is_none(),
        "CMv4.0 extension metadata must be stripped"
    );
}

#[test]
fn hls_hdr10_fallback_strips_rpu_el_and_omits_dvcc_box() {
    let dir = tempdir().unwrap();
    let mkv_path = dir.path().join("dv_p81_for_hdr10_fallback.mkv");

    let rpu = DoviRpu::profile81_config(&GenerateConfig::default()).unwrap();
    let rpu_nalu = rpu.write_hevc_unspec62_nalu().unwrap();
    let idr_slice = vec![0x26, 0x01, 0xAA, 0xBB, 0xCC, 0xDD];
    let el_nalu = vec![HEVC_NAL_UNSPEC63 << 1, 0x01, 0xDE, 0xAD];
    let sample = wrap_nalus(&[&idr_slice, &el_nalu, &rpu_nalu]);

    let hvcc = build_minimal_hvcc(4);
    let dvvc_p81 = build_dv_record(8, false, 1);
    fs::write(
        &mkv_path,
        build_synthetic_dv_mkv(&hvcc, 0x6476_7643, &dvvc_p81, &sample),
    )
    .unwrap();

    // Direct fMP4 init + media segment verification
    let track = Fmp4TrackConfig {
        track_id: 1,
        mkv_track_number: 1,
        kind: TrackKind::Video,
        codec: MkvCodec::Hevc,
        timescale: VIDEO_TIMESCALE,
        default_duration_ticks: 3_750,
        codec_private: hvcc.clone(),
        dv_config: Some(dvvc_p81),
        language: Some("eng".to_string()),
        width: 3840,
        height: 2160,
        sample_rate: 0,
        channels: 0,
        priming_ticks: 0,
        quarter_turns: 0,
    };
    let strip_transform = DvSanitizeTransform::from_hvcc(&hvcc, DvSanitizeConfig::strip_to_hdr10());
    let init_mp4 = build_init_segment(std::slice::from_ref(&track), 2_000, &strip_transform)
        .expect("init segment must build");
    assert!(
        find_box_payload(&init_mp4, b"hvcC").is_some(),
        "init.mp4 must keep hvcC"
    );
    assert!(
        find_box_payload(&init_mp4, b"dvcC").is_none(),
        "init.mp4 must omit dvcC"
    );
    assert!(
        find_box_payload(&init_mp4, b"dvvC").is_none(),
        "init.mp4 must omit dvvC"
    );

    let frame = MkvFrame {
        track_number: 1,
        kind: TrackKind::Video,
        pts_ns: 0,
        duration_ns: Some(41_666_667),
        is_keyframe: true,
        data: sample,
    };
    let seg = build_media_segment(&[track], vec![frame], 0, &strip_transform).unwrap();
    let nalus = split_nalus(find_box_payload(&seg, b"mdat").unwrap());
    assert_eq!(nalus.len(), 1, "RPU (62) and EL (63) must both be stripped");
    assert_eq!(nalus[0], idr_slice);

    // End-to-end HlsSession verification
    let session = HlsSession::open_with_options(
        &mkv_path,
        HlsOptions {
            dv_sanitize: Some(DvSanitizeConfig::strip_to_hdr10()),
            ..HlsOptions::default()
        },
    )
    .unwrap();
    let master = session.build_master_playlist("media.m3u8");
    assert!(
        !master.contains("SUPPLEMENTAL-CODECS"),
        "HDR10 fallback master playlist must not announce Dolby Vision: {master}"
    );
    let hls_init = session.generate_init_segment().unwrap();
    assert!(find_box_payload(&hls_init, b"hvcC").is_some());
    assert!(find_box_payload(&hls_init, b"dvcC").is_none());
    assert!(find_box_payload(&hls_init, b"dvvC").is_none());

    let hls_seg = session.generate_media_segment(0).unwrap();
    let hls_nalus = split_nalus(find_box_payload(&hls_seg, b"mdat").unwrap());
    assert_eq!(hls_nalus, vec![idr_slice]);
}
