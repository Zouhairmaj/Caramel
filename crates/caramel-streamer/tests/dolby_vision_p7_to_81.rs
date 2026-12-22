//! Integration tests for on-the-fly Dolby Vision Profile 7 → 8.1 conversion (`CAR-12`).
//!
//! Verifies:
//! 1. Real Profile 7 `DoviRpu` (`UNSPEC62`) rewriting to Profile 8.1 (`dovi_profile == 8`,
//!    `el_type == None`), `UNSPEC63` EL dropping, and bit-identical preservation of video slices.
//! 2. `dvcC` / `dvvC` codec configuration rewriting (both raw record and framed ISOBMFF box)
//!    while leaving non-Profile-7 configs untouched.
//! 3. Bit-for-bit pass-through for non-DV HEVC samples and configurable `nal_length_size`.
//! 4. End-to-end integration with `fmp4::build_init_segment`, `fmp4::build_media_segment`,
//!    and `HlsSession::open_with_dv_p7_to_81` from a real EBML/MKV containing Profile 7 metadata.

use std::fs;

use caramel_core::TrackKind;
use caramel_streamer::remux::{
    DvProfile7To81Transform, Fmp4TrackConfig, FrameContext, FrameTransform, HEVC_NAL_UNSPEC62,
    HEVC_NAL_UNSPEC63, HlsOptions, HlsSession, MkvCodec, MkvFrame, VIDEO_TIMESCALE,
    build_init_segment, build_media_segment,
};
use dolby_vision::rpu::ConversionMode;
use dolby_vision::rpu::dovi_rpu::DoviRpu;
use dolby_vision::rpu::generate::GenerateConfig;
use tempfile::tempdir;

/// Builds a genuine, CRC32-valid Profile 7 (MEL) HEVC `UNSPEC62` RPU NALU via `dolby_vision`.
fn build_valid_p7_rpu_nalu() -> Vec<u8> {
    let mut rpu = DoviRpu::profile81_config(&GenerateConfig::default())
        .expect("profile81_config must build a valid base RPU");
    rpu.convert_with_mode(ConversionMode::ToMel)
        .expect("ToMel conversion must produce a valid Profile 7 MEL RPU");
    assert_eq!(rpu.dovi_profile, 7, "fixture RPU must be Profile 7");
    assert!(rpu.el_type.is_some(), "fixture Profile 7 RPU must carry EL");

    let nalu = rpu
        .write_hevc_unspec62_nalu()
        .expect("serializing Profile 7 UNSPEC62 NALU must succeed");

    // Sanity check round-trip before running transform.
    let reparsed = DoviRpu::parse_unspec62_nalu(&nalu).expect("fixture RPU must reparse");
    assert_eq!(reparsed.dovi_profile, 7);
    assert!(reparsed.el_type.is_some());
    nalu
}

/// Builds a 24-byte `DOVIDecoderConfigurationRecord` for Profile 7 (`el_present=1, compat_id=6`).
fn build_p7_dvcc_record() -> Vec<u8> {
    let mut rec = vec![0u8; 24];
    rec[0] = 1; // dv_version_major
    rec[1] = 0; // dv_version_minor
    rec[2] = 7 << 1; // dv_profile = 7, dv_level MSB = 0
    rec[3] = (6 << 3) | 0b111; // dv_level = 6, rpu=1, el=1, bl=1
    rec[4] = 6 << 4; // dv_bl_signal_compatibility_id = 6 (Blu-ray P7)
    rec
}

/// Builds a minimal 23-byte `HEVCDecoderConfigurationRecord` (`hvcC`) with the given `nal_length_size`.
fn build_minimal_hvcc(nal_length_size: usize) -> Vec<u8> {
    let mut hvcc = vec![0u8; 23];
    hvcc[0] = 1; // configurationVersion
    hvcc[1] = 0x02; // general_profile_idc = 2 (Main 10)
    hvcc[12] = 153; // general_level_idc = 5.1 (153)
    hvcc[13] = 0xF0;
    hvcc[15] = 0xFC;
    hvcc[16] = 0xFD; // chromaFormat = 1 (4:2:0)
    hvcc[17] = 0xFA; // bitDepthLumaMinus8 = 2 (10-bit)
    hvcc[18] = 0xFA; // bitDepthChromaMinus8 = 2 (10-bit)
    let len_minus_one = (nal_length_size - 1) as u8;
    hvcc[21] = 0xFC | (len_minus_one & 0x03);
    hvcc[22] = 0; // numOfArrays = 0
    hvcc
}

/// Wraps raw NALUs with big-endian `nal_length_size`-byte length prefixes.
fn wrap_length_prefixed_nalus(nalus: &[&[u8]], nal_length_size: usize) -> Vec<u8> {
    let mut out = Vec::new();
    for nalu in nalus {
        match nal_length_size {
            1 => out.push(nalu.len() as u8),
            2 => out.extend_from_slice(&(nalu.len() as u16).to_be_bytes()),
            4 => out.extend_from_slice(&(nalu.len() as u32).to_be_bytes()),
            other => panic!("unsupported nal_length_size {other}"),
        }
        out.extend_from_slice(nalu);
    }
    out
}

/// Splits a length-prefixed HEVC sample into individual NALU payloads.
fn split_length_prefixed_nalus(sample: &[u8], nal_length_size: usize) -> Vec<Vec<u8>> {
    let mut nalus = Vec::new();
    let mut pos = 0usize;
    while pos < sample.len() {
        let len = match nal_length_size {
            1 => usize::from(sample[pos]),
            2 => usize::from(u16::from_be_bytes([sample[pos], sample[pos + 1]])),
            4 => u32::from_be_bytes([
                sample[pos],
                sample[pos + 1],
                sample[pos + 2],
                sample[pos + 3],
            ]) as usize,
            other => panic!("unsupported nal_length_size {other}"),
        };
        let start = pos + nal_length_size;
        let end = start + len;
        nalus.push(sample[start..end].to_vec());
        pos = end;
    }
    nalus
}

/// Finds the first occurrence of a 4-byte ISOBMFF box fourcc and returns its payload slice.
fn find_isobmff_box_payload<'a>(buf: &'a [u8], fourcc: &[u8; 4]) -> Option<&'a [u8]> {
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

#[test]
fn transforms_p7_sample_drops_el_preserves_slice_and_rewrites_rpu_to_p81() {
    let idr_slice = vec![0x26, 0x01, 0xAF, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06];
    let el_nalu = vec![
        (HEVC_NAL_UNSPEC63 << 1),
        0x01,
        0xCA,
        0xFE,
        0xBA,
        0xBE,
        0x12,
        0x34,
    ];
    let p7_rpu = build_valid_p7_rpu_nalu();

    let sample = wrap_length_prefixed_nalus(&[&idr_slice, &el_nalu, &p7_rpu], 4);
    let transform = DvProfile7To81Transform::new();
    let ctx = FrameContext {
        track_id: 1,
        track_kind: TrackKind::Video,
        pts_ms: 0,
        is_keyframe: true,
        segment_index: 0,
    };

    let transformed = transform
        .transform_frame(&ctx, sample)
        .expect("transform_frame must succeed");

    let nalus = split_length_prefixed_nalus(&transformed, 4);
    assert_eq!(nalus.len(), 2, "EL (UNSPEC63) NALU must be dropped");
    assert_eq!(nalus[0], idr_slice, "IDR video slice must be bit-identical");

    let rpu_nalu = &nalus[1];
    assert_eq!((rpu_nalu[0] >> 1) & 0x3F, HEVC_NAL_UNSPEC62);

    let parsed =
        DoviRpu::parse_unspec62_nalu(rpu_nalu).expect("rewritten RPU must parse with dolby_vision");
    assert_eq!(parsed.dovi_profile, 8, "RPU must be converted to Profile 8");
    assert!(
        parsed.el_type.is_none(),
        "EL type must be cleared for single-layer Profile 8.1"
    );
}

#[test]
fn rewrites_dvcc_p7_to_p81_and_preserves_non_p7_configs() {
    let transform = DvProfile7To81Transform::new();
    let p7_record = build_p7_dvcc_record();

    // Framed `dvcC` box
    let mut dvcc_box = Vec::with_capacity(8 + p7_record.len());
    dvcc_box.extend_from_slice(&((8 + p7_record.len()) as u32).to_be_bytes());
    dvcc_box.extend_from_slice(b"dvcC");
    dvcc_box.extend_from_slice(&p7_record);

    let out_box = transform
        .transform_codec_config(TrackKind::Video, dvcc_box)
        .expect("transform_codec_config must succeed");
    assert_eq!(
        &out_box[4..8],
        b"dvvC",
        "Profile 8+ box fourcc must be dvvC"
    );
    let rec = &out_box[8..];
    assert_eq!((rec[2] >> 1) & 0x7F, 8, "dv_profile must be 8");
    assert_eq!(rec[3] >> 3, 6, "dv_level must be preserved");
    assert_eq!((rec[3] >> 2) & 1, 1, "rpu_present_flag must be 1");
    assert_eq!((rec[3] >> 1) & 1, 0, "el_present_flag must be 0");
    assert_eq!(rec[3] & 1, 1, "bl_present_flag must be 1");
    assert_eq!(
        rec[4] >> 4,
        1,
        "dv_bl_signal_compatibility_id must be 1 (HDR10)"
    );

    // Non-P7 Profile 8.1 `dvvC` box passes through untouched
    let out_p81_again = transform
        .transform_codec_config(TrackKind::Video, out_box.clone())
        .expect("re-running on Profile 8.1 must be a no-op");
    assert_eq!(out_p81_again, out_box);

    // Profile 5 `dvcC` box passes through untouched
    let mut p5_box = Vec::with_capacity(32);
    p5_box.extend_from_slice(&32u32.to_be_bytes());
    p5_box.extend_from_slice(b"dvcC");
    let mut p5_rec = vec![0u8; 24];
    p5_rec[0] = 1;
    p5_rec[2] = 5 << 1;
    p5_rec[3] = (6 << 3) | 0b101;
    p5_box.extend_from_slice(&p5_rec);
    assert_eq!(
        transform
            .transform_codec_config(TrackKind::Video, p5_box.clone())
            .unwrap(),
        p5_box
    );

    // Non-DV `hvcC` passes through untouched
    let hvcc = build_minimal_hvcc(4);
    assert_eq!(
        transform
            .transform_codec_config(TrackKind::Video, hvcc.clone())
            .unwrap(),
        hvcc
    );
}

#[test]
fn passes_non_dv_hevc_samples_through_bit_for_bit() {
    let transform = DvProfile7To81Transform::new();
    let vps = vec![0x40, 0x01, 0x0C, 0x01, 0xFF, 0xFF];
    let sps = vec![0x42, 0x01, 0x01, 0x02, 0x20, 0x00];
    let idr = vec![0x26, 0x01, 0xDE, 0xAD, 0xBE, 0xEF];
    let sample = wrap_length_prefixed_nalus(&[&vps, &sps, &idr], 4);

    let ctx = FrameContext {
        track_id: 1,
        track_kind: TrackKind::Video,
        pts_ms: 42,
        is_keyframe: true,
        segment_index: 0,
    };

    let out = transform
        .transform_frame(&ctx, sample.clone())
        .expect("non-DV HEVC sample must pass through");
    assert_eq!(out, sample);
}

#[test]
fn integrates_end_to_end_with_fmp4_init_and_media_segment_generation() {
    let hvcc = build_minimal_hvcc(4);
    let dv_p7 = build_p7_dvcc_record();
    let transform = DvProfile7To81Transform::from_hvcc(&hvcc);

    let track = Fmp4TrackConfig {
        track_id: 1,
        mkv_track_number: 1,
        kind: TrackKind::Video,
        codec: MkvCodec::Hevc,
        timescale: VIDEO_TIMESCALE,
        default_duration_ticks: 3_750,
        codec_private: hvcc,
        dv_config: Some(dv_p7),
        language: Some("eng".to_string()),
        width: 3840,
        height: 2160,
        sample_rate: 0,
        channels: 0,
        priming_ticks: 0,
        quarter_turns: 0,
    };

    // 1. Init segment: must contain `dvvC` rewritten to Profile 8.1
    let init_mp4 = build_init_segment(std::slice::from_ref(&track), 4_000, &transform)
        .expect("build_init_segment must succeed");
    let dvvc_payload = find_isobmff_box_payload(&init_mp4, b"dvvC")
        .expect("init.mp4 must contain a dvvC box for converted Profile 8.1 track");
    assert_eq!(
        (dvvc_payload[2] >> 1) & 0x7F,
        8,
        "init dvvC profile must be 8"
    );
    assert_eq!(dvvc_payload[3] & 0x07, 0b101, "rpu=1, el=0, bl=1");
    assert_eq!(dvvc_payload[4] >> 4, 1, "compat_id must be 1 (HDR10)");

    // 2. Media segment: must strip EL and rewrite Profile 7 RPU to 8.1 inside `mdat`
    let idr_slice = vec![0x26, 0x01, 0x10, 0x20, 0x30, 0x40];
    let el_nalu = vec![(HEVC_NAL_UNSPEC63 << 1), 0x01, 0x99, 0x88, 0x77];
    let p7_rpu = build_valid_p7_rpu_nalu();
    let raw_sample = wrap_length_prefixed_nalus(&[&idr_slice, &el_nalu, &p7_rpu], 4);

    let frame = MkvFrame {
        track_number: 1,
        kind: TrackKind::Video,
        pts_ns: 0,
        duration_ns: Some(41_666_667),
        is_keyframe: true,
        data: raw_sample,
    };

    let seg_m4s = build_media_segment(&[track], vec![frame], 0, &transform)
        .expect("build_media_segment must succeed");

    let mdat_payload =
        find_isobmff_box_payload(&seg_m4s, b"mdat").expect("media segment must contain mdat box");
    let nalus = split_length_prefixed_nalus(mdat_payload, 4);
    assert_eq!(
        nalus.len(),
        2,
        "mdat sample must contain IDR + converted RPU only"
    );
    assert_eq!(nalus[0], idr_slice);

    let parsed = DoviRpu::parse_unspec62_nalu(&nalus[1])
        .expect("RPU inside fMP4 mdat must parse as valid DoviRpu");
    assert_eq!(parsed.dovi_profile, 8);
    assert!(parsed.el_type.is_none());
}

// --- Minimal EBML/MKV builder for end-to-end HlsSession::open_with_dv_p7_to_81 test ---

fn encode_vint_size(len: usize) -> Vec<u8> {
    if len < 0x7F {
        vec![0x80 | (len as u8)]
    } else if len < 0x3FFF {
        let v = 0x4000u16 | (len as u16);
        v.to_be_bytes().to_vec()
    } else {
        let v = 0x1000_0000u32 | (len as u32);
        v.to_be_bytes().to_vec()
    }
}

fn ebml_elem(id: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(id.len() + 4 + payload.len());
    out.extend_from_slice(id);
    out.extend_from_slice(&encode_vint_size(payload.len()));
    out.extend_from_slice(payload);
    out
}

fn build_synthetic_dv_p7_mkv(hvcc: &[u8], dvcc_p7: &[u8], video_sample: &[u8]) -> Vec<u8> {
    // EBML Header
    let mut ebml_body = Vec::new();
    ebml_body.extend_from_slice(&ebml_elem(&[0x42, 0x82], b"matroska"));
    let ebml = ebml_elem(&[0x1A, 0x45, 0xDF, 0xA3], &ebml_body);

    // Info (TimestampScale = 1_000_000, Duration = 2000.0 ms)
    let mut info_body = Vec::new();
    info_body.extend_from_slice(&ebml_elem(&[0x2A, 0xD7, 0xB1], &1_000_000u32.to_be_bytes()));
    info_body.extend_from_slice(&ebml_elem(&[0x44, 0x89], &2000.0f64.to_be_bytes()));
    let info = ebml_elem(&[0x15, 0x49, 0xA9, 0x66], &info_body);

    // Tracks -> TrackEntry (HEVC + dvcC BlockAdditionMapping)
    let mut video_body = Vec::new();
    video_body.extend_from_slice(&ebml_elem(&[0xB0], &3840u16.to_be_bytes()));
    video_body.extend_from_slice(&ebml_elem(&[0xBA], &2160u16.to_be_bytes()));

    let mut bam_body = Vec::new();
    bam_body.extend_from_slice(&ebml_elem(&[0x41, 0xE7], &0x6476_6343u32.to_be_bytes())); // "dvcC"
    bam_body.extend_from_slice(&ebml_elem(&[0x41, 0xED], dvcc_p7));

    let mut te_body = Vec::new();
    te_body.extend_from_slice(&ebml_elem(&[0xD7], &[1])); // TrackNumber = 1
    te_body.extend_from_slice(&ebml_elem(&[0x83], &[1])); // TrackType = Video
    te_body.extend_from_slice(&ebml_elem(&[0x86], b"V_MPEGH/ISO/HEVC"));
    te_body.extend_from_slice(&ebml_elem(&[0x63, 0xA2], hvcc));
    te_body.extend_from_slice(&ebml_elem(&[0xE0], &video_body));
    te_body.extend_from_slice(&ebml_elem(&[0x41, 0xE4], &bam_body));

    let tracks_body = ebml_elem(&[0xAE], &te_body);
    let tracks = ebml_elem(&[0x16, 0x54, 0xAE, 0x6B], &tracks_body);

    // Cluster (Timestamp = 0, SimpleBlock for track 1, keyframe, timecode=0)
    let mut simple_block = Vec::with_capacity(4 + video_sample.len());
    simple_block.push(0x81); // track_number = 1 (VINT)
    simple_block.extend_from_slice(&0i16.to_be_bytes()); // relative timestamp = 0
    simple_block.push(0x80); // flags: keyframe
    simple_block.extend_from_slice(video_sample);

    let mut cluster_body = Vec::new();
    cluster_body.extend_from_slice(&ebml_elem(&[0xE7], &[0])); // Cluster Timestamp = 0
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
fn hls_session_converts_dv_p7_mkv_to_p81_on_the_fly() {
    let dir = tempdir().unwrap();
    let mkv_path = dir.path().join("dv_profile7_sample.mkv");

    let hvcc = build_minimal_hvcc(4);
    let dvcc_p7 = build_p7_dvcc_record();
    let idr_slice = vec![0x26, 0x01, 0x55, 0x66, 0x77, 0x88];
    let el_nalu = vec![(HEVC_NAL_UNSPEC63 << 1), 0x01, 0xAA, 0xBB];
    let p7_rpu = build_valid_p7_rpu_nalu();
    let sample = wrap_length_prefixed_nalus(&[&idr_slice, &el_nalu, &p7_rpu], 4);

    let mkv_bytes = build_synthetic_dv_p7_mkv(&hvcc, &dvcc_p7, &sample);
    fs::write(&mkv_path, &mkv_bytes).unwrap();

    // Open with HlsOptions { convert_dv_p7_to_81: true } via open_with_dv_p7_to_81
    let session = HlsSession::open_with_dv_p7_to_81(&mkv_path)
        .expect("HlsSession::open_with_dv_p7_to_81 must succeed");

    // Settings › Active Streams says the stream turns Dolby Vision 7 into 8.1 (CAR-333).
    assert!(session.converts_dv_p7_to_81());

    let init_mp4 = session
        .generate_init_segment()
        .expect("init.mp4 generation must succeed");
    let dvvc = find_isobmff_box_payload(&init_mp4, b"dvvC")
        .expect("HLS init.mp4 must expose converted dvvC box");
    assert_eq!((dvvc[2] >> 1) & 0x7F, 8);
    assert_eq!(dvvc[3] & 0x07, 0b101);
    assert_eq!(dvvc[4] >> 4, 1);

    // The master playlist announces what the converted stream is: base HEVC in CODECS and
    // Dolby Vision 8.1 in SUPPLEMENTAL-CODECS, so a player picks the Dolby Vision decoder
    // when it has one and the HDR10 base layer otherwise.
    let dv_level = ((dvvc[2] & 0x01) << 5) | (dvvc[3] >> 3);
    let master = session.build_master_playlist("media.m3u8");
    assert!(
        master.contains(&format!(
            ",SUPPLEMENTAL-CODECS=\"dvh1.08.{dv_level:02}/db1p\",VIDEO-RANGE=PQ"
        )),
        "master playlist must announce Dolby Vision 8.1: {master}"
    );
    assert!(master.contains("CODECS=\"hvc1."), "{master}");

    let seg_0 = session
        .generate_media_segment(0)
        .expect("seg_0.m4s generation must succeed");
    let mdat = find_isobmff_box_payload(&seg_0, b"mdat").expect("seg_0.m4s must contain mdat");
    let nalus = split_length_prefixed_nalus(mdat, 4);
    assert_eq!(nalus.len(), 2, "EL must be stripped in HLS media segment");
    assert_eq!(nalus[0], idr_slice);

    let parsed = DoviRpu::parse_unspec62_nalu(&nalus[1]).expect("RPU must parse");
    assert_eq!(parsed.dovi_profile, 8);
    assert!(parsed.el_type.is_none());

    // Also verify default HlsOptions (convert_dv_p7_to_81: false) keeps Profile 7 untouched.
    let passthrough = HlsSession::open_with_options(&mkv_path, HlsOptions::default())
        .expect("HlsSession::open_with_options(default) must succeed");
    assert!(!passthrough.converts_dv_p7_to_81());
    let init_p7 = passthrough.generate_init_segment().unwrap();
    let dvcc = find_isobmff_box_payload(&init_p7, b"dvcC")
        .expect("passthrough init.mp4 must keep dvcC box");
    assert_eq!((dvcc[2] >> 1) & 0x7F, 7);
    // Profile 7 is not a cross-compatible stream: nothing is announced for it.
    assert!(
        !passthrough
            .build_master_playlist("media.m3u8")
            .contains("SUPPLEMENTAL-CODECS")
    );
}
