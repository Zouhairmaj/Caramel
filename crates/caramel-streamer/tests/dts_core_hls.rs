//! Integration tests for CAR-88: on-the-fly DTS 5.1 Core extraction (`dtsc` + `ddts`, 0 % CPU
//! `EXSS` stripping) in CMAF/fMP4 HLS remuxing.

use std::fs;

use caramel_streamer::remux::dts::{
    DTS_CORE_SYNC_BYTES, DTS_EXSS_SYNC_BYTES, has_exss_extension, parse_core_header,
};
use caramel_streamer::{HlsOptions, HlsSession};
use tempfile::tempdir;

/// Encodes an unsigned integer as a minimal big-endian byte vector.
fn be_uint(v: u64) -> Vec<u8> {
    let bytes = v.to_be_bytes();
    let first = bytes.iter().position(|&b| b != 0).unwrap_or(7);
    bytes[first..].to_vec()
}

/// Encodes an EBML VINT size (1..=4 bytes).
fn ebml_vint_size(len: usize) -> Vec<u8> {
    if len < 0x7F {
        vec![0x80 | (len as u8)]
    } else if len < 0x3FFF {
        vec![0x40 | ((len >> 8) as u8), (len & 0xFF) as u8]
    } else if len < 0x1F_FFFF {
        vec![
            0x20 | ((len >> 16) as u8),
            ((len >> 8) & 0xFF) as u8,
            (len & 0xFF) as u8,
        ]
    } else {
        vec![
            0x10 | ((len >> 24) as u8),
            ((len >> 16) & 0xFF) as u8,
            ((len >> 8) & 0xFF) as u8,
            (len & 0xFF) as u8,
        ]
    }
}

/// Wraps `payload` in an EBML element with the given raw element ID bytes.
fn ebml_elem(id: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(id.len() + 4 + payload.len());
    out.extend_from_slice(id);
    out.extend_from_slice(&ebml_vint_size(payload.len()));
    out.extend_from_slice(payload);
    out
}

/// Builds a synthetic 5.1 48 kHz 1536 kbps DTS Core frame (`frame_size` bytes) + `EXSS` extension.
fn synthetic_dts_hd_ma_packet(core_size: usize, exss_extra: usize) -> (Vec<u8>, Vec<u8>) {
    // Bit-pack the 11-byte DTS Core header:
    // SYNC(32) = 0x7FFE8001
    // FTYPE(1)=1, SHORT(5)=31, CPF(1)=0, NBLKS(7)=15 (512 samples)
    // FSIZE(14) = core_size - 1
    // AMODE(6) = 9 (5.0), SFREQ(4) = 13 (48 kHz), RATE(5) = 24 (1536 kbps)
    // fixedbit..aspf(10) = 0, LFF(2) = 2 (LFE present), HFLAG(1) = 0
    let mut bits = Vec::new();
    let mut push = |n: u32, v: u32| {
        for i in (0..n).rev() {
            bits.push(((v >> i) & 1) as u8);
        }
    };
    push(32, 0x7FFE_8001);
    push(1, 1);
    push(5, 31);
    push(1, 0);
    push(7, 15);
    push(14, (core_size - 1) as u32);
    push(6, 9);
    push(4, 13);
    push(5, 24);
    push(10, 0);
    push(2, 2);
    push(1, 0);

    let mut core = Vec::with_capacity(core_size);
    for chunk in bits.chunks(8) {
        let mut byte = 0u8;
        for (i, &b) in chunk.iter().enumerate() {
            byte |= b << (7 - i);
        }
        core.push(byte);
    }
    assert_eq!(core.len(), 11);
    core.resize(core_size, 0xAB);

    let mut dts_hd = core.clone();
    dts_hd.extend_from_slice(&DTS_EXSS_SYNC_BYTES);
    dts_hd.resize(dts_hd.len() + exss_extra, 0xCD);
    (core, dts_hd)
}

/// Builds a minimal Matroska (`.mkv`) file with 1 H.264 video track + 1 DTS-HD MA audio track
/// (and optionally a non-default AC-3 audio track).
fn build_synthetic_dts_hd_mkv(dts_packets: &[Vec<u8>], include_ac3_fallback: bool) -> Vec<u8> {
    // EBML header
    let doc_type = ebml_elem(&[0x42, 0x82], b"matroska");
    let ebml = ebml_elem(&[0x1A, 0x45, 0xDF, 0xA3], &doc_type);

    // Info: TimestampScale = 1_000_000 (1 ms), Duration = 2000.0 ms
    let mut info_body = Vec::new();
    info_body.extend_from_slice(&ebml_elem(&[0x2A, 0xD7, 0xB1], &be_uint(1_000_000)));
    info_body.extend_from_slice(&ebml_elem(&[0x44, 0x89], &2000.0f64.to_be_bytes()));
    let info = ebml_elem(&[0x15, 0x49, 0xA9, 0x66], &info_body);

    // Track 1: H.264 Video
    let mut v_video = Vec::new();
    v_video.extend_from_slice(&ebml_elem(&[0xB0], &be_uint(1920)));
    v_video.extend_from_slice(&ebml_elem(&[0xBA], &be_uint(1080)));
    let avcc: [u8; 11] = [
        1, 0x64, 0x00, 0x28, 0xFF, 0xE1, 0x00, 0x01, 0x67, 0x01, 0x00,
    ];
    let mut t1 = Vec::new();
    t1.extend_from_slice(&ebml_elem(&[0xD7], &be_uint(1)));
    t1.extend_from_slice(&ebml_elem(&[0x83], &be_uint(1))); // video
    t1.extend_from_slice(&ebml_elem(&[0x88], &be_uint(1))); // FlagDefault = 1
    t1.extend_from_slice(&ebml_elem(&[0x86], b"V_MPEG4/ISO/AVC"));
    t1.extend_from_slice(&ebml_elem(&[0x63, 0xA2], &avcc));
    t1.extend_from_slice(&ebml_elem(&[0xE0], &v_video));

    // Track 2: DTS-HD MA Audio (default)
    let mut a_audio = Vec::new();
    a_audio.extend_from_slice(&ebml_elem(&[0xB5], &48_000.0f32.to_be_bytes()));
    a_audio.extend_from_slice(&ebml_elem(&[0x9F], &be_uint(8))); // 7.1 container header, core is 5.1
    let mut t2 = Vec::new();
    t2.extend_from_slice(&ebml_elem(&[0xD7], &be_uint(2)));
    t2.extend_from_slice(&ebml_elem(&[0x83], &be_uint(2))); // audio
    t2.extend_from_slice(&ebml_elem(&[0x88], &be_uint(1))); // FlagDefault = 1
    t2.extend_from_slice(&ebml_elem(&[0x86], b"A_DTS"));
    t2.extend_from_slice(&ebml_elem(&[0xE1], &a_audio));

    let mut tracks_body = Vec::new();
    tracks_body.extend_from_slice(&ebml_elem(&[0xAE], &t1));
    tracks_body.extend_from_slice(&ebml_elem(&[0xAE], &t2));

    if include_ac3_fallback {
        let mut a3 = Vec::new();
        a3.extend_from_slice(&ebml_elem(&[0xB5], &48_000.0f32.to_be_bytes()));
        a3.extend_from_slice(&ebml_elem(&[0x9F], &be_uint(6)));
        let mut t3 = Vec::new();
        t3.extend_from_slice(&ebml_elem(&[0xD7], &be_uint(3)));
        t3.extend_from_slice(&ebml_elem(&[0x83], &be_uint(2))); // audio
        t3.extend_from_slice(&ebml_elem(&[0x88], &be_uint(0))); // FlagDefault = 0
        t3.extend_from_slice(&ebml_elem(&[0x86], b"A_AC3"));
        t3.extend_from_slice(&ebml_elem(&[0xE1], &a3));
        tracks_body.extend_from_slice(&ebml_elem(&[0xAE], &t3));
    }

    let tracks = ebml_elem(&[0x16, 0x54, 0xAE, 0x6B], &tracks_body);

    // Cluster at timestamp 0 ms
    let mut cluster_body = Vec::new();
    cluster_body.extend_from_slice(&ebml_elem(&[0xE7], &be_uint(0)));

    // One H.264 keyframe SimpleBlock on track 1 at t=0 ms
    let mut v_block = vec![0x81, 0x00, 0x00, 0x80]; // track=1, ts=0, keyframe=1
    v_block.extend_from_slice(&[0x00, 0x00, 0x00, 0x04, 0x65, 0x88, 0x84, 0x00]);
    cluster_body.extend_from_slice(&ebml_elem(&[0xA3], &v_block));

    // DTS-HD MA SimpleBlocks on track 2 spaced by 11 ms (~512/48000 s)
    for (i, pkt) in dts_packets.iter().enumerate() {
        let ts = (i as i16) * 11;
        let mut a_block = Vec::with_capacity(4 + pkt.len());
        a_block.push(0x82); // track=2
        a_block.extend_from_slice(&ts.to_be_bytes());
        a_block.push(0x80); // keyframe
        a_block.extend_from_slice(pkt);
        cluster_body.extend_from_slice(&ebml_elem(&[0xA3], &a_block));
    }

    let cluster = ebml_elem(&[0x1F, 0x43, 0xB6, 0x75], &cluster_body);

    let mut seg_body = Vec::new();
    seg_body.extend_from_slice(&info);
    seg_body.extend_from_slice(&tracks);
    seg_body.extend_from_slice(&cluster);
    let segment = ebml_elem(&[0x18, 0x53, 0x80, 0x67], &seg_body);

    let mut out = ebml;
    out.extend_from_slice(&segment);
    out
}

/// Finds the payload of the first occurrence of a 4-byte ISOBMFF box type in `buf`.
fn find_box_payload<'a>(buf: &'a [u8], fourcc: &[u8; 4]) -> Option<&'a [u8]> {
    for i in 0..buf.len().saturating_sub(8) {
        if &buf[i + 4..i + 8] == fourcc {
            let size = u32::from_be_bytes([buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]) as usize;
            if size >= 8 && i + size <= buf.len() {
                return Some(&buf[i + 8..i + size]);
            }
        }
    }
    None
}

#[test]
fn mkv_dts_hd_ma_remuxes_to_hls_fmp4_dtsc_with_exss_stripped() {
    let dir = tempdir().unwrap();
    let mkv_path = dir.path().join("movie_dtshd.mkv");

    let (expected_core, dts_hd_pkt) = synthetic_dts_hd_ma_packet(2012, 1024);
    assert!(has_exss_extension(&dts_hd_pkt));
    let mkv_bytes = build_synthetic_dts_hd_mkv(&[dts_hd_pkt.clone(), dts_hd_pkt.clone()], true);
    fs::write(&mkv_path, &mkv_bytes).unwrap();

    // 1. Default options (browsers): dts_core_passthrough is false, so AC-3 fallback is selected.
    let browser_session = HlsSession::open(&mkv_path).expect("open default session");
    assert!(!browser_session.extracts_dts_core());
    let browser_master = browser_session.build_master_playlist("media.m3u8");
    assert!(
        browser_master.contains("ac-3") && !browser_master.contains("dtsc"),
        "default session must not serve dtsc to browsers: {browser_master}"
    );

    // 2. With dts_core_passthrough = true: default DTS-HD MA track is selected as `dtsc`.
    let session = HlsSession::open_with_options(
        &mkv_path,
        HlsOptions {
            dts_core_passthrough: true,
            ..HlsOptions::default()
        },
    )
    .expect("open DTS Core session");
    assert!(session.extracts_dts_core());

    let master = session.build_master_playlist("media.m3u8");
    assert!(
        master.contains("dtsc"),
        "master playlist must announce dtsc in CODECS: {master}"
    );
    assert!(
        master.contains("media.m3u8?dts_core=1"),
        "master playlist must propagate ?dts_core=1: {master}"
    );

    let media = session.build_media_playlist("init.mp4", "");
    assert!(
        media.contains("#EXT-X-MAP:URI=\"init.mp4?dts_core=1\""),
        "media playlist must propagate ?dts_core=1 to init.mp4: {media}"
    );
    assert!(
        media.contains("seg_0.m4s?dts_core=1"),
        "media playlist must propagate ?dts_core=1 to segments: {media}"
    );

    // 3. Init segment must contain a `dtsc` sample entry and a 20-byte `ddts` box.
    let init = session
        .generate_init_segment()
        .expect("init segment must build");
    assert!(
        find_box_payload(&init, b"dtsc").is_some(),
        "init.mp4 must contain dtsc sample entry"
    );
    let ddts = find_box_payload(&init, b"ddts").expect("init.mp4 must contain ddts box");
    assert_eq!(ddts.len(), 20);
    assert_eq!(
        u32::from_be_bytes([ddts[0], ddts[1], ddts[2], ddts[3]]),
        48_000
    );
    assert_eq!(ddts[12], 16); // pcmSampleDepth = 16
    assert_eq!(ddts[13], 0x03); // FrameDuration=0 (512), StreamConstruction=1 (Core), CoreLFEPresent=1
    assert_eq!(u16::from_be_bytes([ddts[17], ddts[18]]), 0x000F); // 5.1 ChannelLayout

    // 4. Media segment `mdat` must contain the pure 2012-byte DTS Core frames and ZERO EXSS sync words.
    let seg = session
        .generate_media_segment(0)
        .expect("media segment 0 must build");
    let mdat = find_box_payload(&seg, b"mdat").expect("seg_0.m4s must contain mdat");

    let core_sync_count = mdat
        .windows(4)
        .filter(|w| *w == DTS_CORE_SYNC_BYTES)
        .count();
    let exss_sync_count = mdat
        .windows(4)
        .filter(|w| *w == DTS_EXSS_SYNC_BYTES)
        .count();
    assert_eq!(core_sync_count, 2, "expected 2 DTS Core frames in mdat");
    assert_eq!(
        exss_sync_count, 0,
        "EXSS extension substream must be completely stripped from mdat"
    );

    // Verify exact byte-for-byte match of the stripped DTS Core frames in mdat.
    let first_core_pos = mdat
        .windows(4)
        .position(|w| w == DTS_CORE_SYNC_BYTES)
        .expect("DTS core sync in mdat");
    let first_core = &mdat[first_core_pos..first_core_pos + expected_core.len()];
    assert_eq!(first_core, expected_core.as_slice());
    let hdr = parse_core_header(first_core).expect("valid DTS core in mdat");
    assert_eq!(hdr.channels, 6);
    assert_eq!(hdr.sample_rate, 48_000);
    assert_eq!(hdr.frame_size, 2012);
}
