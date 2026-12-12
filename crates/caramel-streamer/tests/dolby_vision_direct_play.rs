//! Dolby Vision Profile 7 → 8.1 in Direct Play, at the same file size (`CAR-36`).
//!
//! A synthetic Matroska file with several clusters (one of unknown size), `Cues`, an audio
//! track and a `BlockGroup` is read through [`DvDirectReader`]:
//! - the result has the size of the file, and every byte outside the video frames and the
//!   Dolby Vision record is the byte on disk;
//! - each video frame has lost its enhancement layer and carries a Profile 8.1 RPU, the freed
//!   bytes going to a filler NAL unit;
//! - any range read alone gives the bytes of the whole read at that place (seeking);
//! - the HTTP layer serves the same bytes, with the size of the file and its own `ETag`.

use std::io::{Cursor, Read, Seek, SeekFrom};
use std::sync::Arc;

use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use caramel_core::TrackKind;
use caramel_streamer::remux::{
    DvDirectPlan, DvDirectReader, HEVC_NAL_UNSPEC62, HEVC_NAL_UNSPEC63, MkvIndex, SameSizeOutcome,
    convert_p7_sample_same_size,
};
use caramel_streamer::{DirectPlayBytes, stream_media_file_as};
use dolby_vision::rpu::ConversionMode;
use dolby_vision::rpu::dovi_rpu::DoviRpu;
use dolby_vision::rpu::generate::GenerateConfig;
use http_body_util::BodyExt;
use tempfile::tempdir;

const FD_NUT: u8 = 38;

fn p7_rpu_nalu() -> Vec<u8> {
    let mut rpu = DoviRpu::profile81_config(&GenerateConfig::default()).unwrap();
    rpu.convert_with_mode(ConversionMode::ToMel).unwrap();
    assert_eq!(rpu.dovi_profile, 7);
    rpu.write_hevc_unspec62_nalu().unwrap()
}

fn p7_record() -> Vec<u8> {
    let mut rec = vec![0u8; 24];
    rec[0] = 1;
    rec[2] = 7 << 1;
    rec[3] = (6 << 3) | 0b111;
    rec[4] = 6 << 4;
    rec
}

fn hvcc() -> Vec<u8> {
    let mut hvcc = vec![0u8; 23];
    hvcc[0] = 1;
    hvcc[1] = 0x02;
    hvcc[12] = 153;
    hvcc[21] = 0xFC | 3;
    hvcc
}

fn prefixed(nalus: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    for n in nalus {
        out.extend_from_slice(&(n.len() as u32).to_be_bytes());
        out.extend_from_slice(n);
    }
    out
}

fn split(sample: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < sample.len() {
        let len = u32::from_be_bytes(sample[pos..pos + 4].try_into().unwrap()) as usize;
        out.push(sample[pos + 4..pos + 4 + len].to_vec());
        pos += 4 + len;
    }
    out
}

fn nal_type(nalu: &[u8]) -> u8 {
    (nalu[0] >> 1) & 0x3F
}

/// A Profile 7 sample: one slice (temporal id 2), an enhancement layer of `el_len` bytes, the RPU.
fn p7_sample(seed: u8, el_len: usize) -> Vec<u8> {
    let slice: Vec<u8> = [0x26, 0x03]
        .into_iter()
        .chain((0..200).map(|i| seed.wrapping_add(i as u8) | 1))
        .collect();
    let mut el = vec![HEVC_NAL_UNSPEC63 << 1, 0x01];
    el.extend((0..el_len).map(|i| (i as u8) | 0x10));
    prefixed(&[&slice, &el, &p7_rpu_nalu()])
}

// --- same-size conversion of one sample ---

#[test]
fn converts_a_p7_sample_at_the_same_size_with_a_filler_before_the_rpu() {
    let original = p7_sample(7, 120);
    let mut sample = original.clone();
    assert_eq!(
        convert_p7_sample_same_size(&mut sample, 4),
        SameSizeOutcome::Converted
    );
    assert_eq!(sample.len(), original.len());

    let nalus = split(&sample);
    assert_eq!(nalus.len(), 3, "slice, filler, RPU");
    assert_eq!(nalus[0], split(&original)[0], "the slice is untouched");
    assert_eq!(nal_type(&nalus[1]), FD_NUT);
    // Same temporal id as the slice, filler bytes, stop bit.
    assert_eq!(nalus[1][1], 0x03);
    assert!(nalus[1][2..nalus[1].len() - 1].iter().all(|&b| b == 0xFF));
    assert_eq!(*nalus[1].last().unwrap(), 0x80);
    assert_eq!(nal_type(&nalus[2]), HEVC_NAL_UNSPEC62);
    let rpu = DoviRpu::parse_unspec62_nalu(&nalus[2]).unwrap();
    assert_eq!(rpu.dovi_profile, 8);
    assert!(rpu.el_type.is_none());
    assert!(nalus.iter().all(|n| nal_type(n) != HEVC_NAL_UNSPEC63));
}

#[test]
fn keeps_a_sample_without_room_for_a_filler() {
    // An RPU that stays the same and a 2-byte enhancement layer: 6 bytes freed, one short of
    // the smallest filler unit (4-byte length, 2-byte header, stop byte).
    let rpu = DoviRpu::profile81_config(&GenerateConfig::default())
        .unwrap()
        .write_hevc_unspec62_nalu()
        .unwrap();
    let el = [HEVC_NAL_UNSPEC63 << 1, 0x01];
    let mut sample = prefixed(&[&[0x26, 0x01, 0xAB], &el, &rpu]);
    let original = sample.clone();
    assert_eq!(
        convert_p7_sample_same_size(&mut sample, 4),
        SameSizeOutcome::Kept
    );
    assert_eq!(sample, original);

    // One more byte of layer: the filler fits exactly, with no 0xFF byte at all.
    let el = [HEVC_NAL_UNSPEC63 << 1, 0x01, 0x10];
    let mut sample = prefixed(&[&[0x26, 0x01, 0xAB], &el, &rpu]);
    let len = sample.len();
    assert_eq!(
        convert_p7_sample_same_size(&mut sample, 4),
        SameSizeOutcome::Converted
    );
    assert_eq!(sample.len(), len);
    assert_eq!(split(&sample)[1], [FD_NUT << 1, 0x01, 0x80]);
}

#[test]
fn keeps_a_sample_whose_rpu_comes_before_the_slices() {
    // A filler unit may not precede the first slice of its access unit.
    let mut el = vec![HEVC_NAL_UNSPEC63 << 1, 0x01];
    el.extend([0x55; 64]);
    let mut sample = prefixed(&[&p7_rpu_nalu(), &[0x26, 0x01, 0xAB], &el]);
    let original = sample.clone();
    assert_eq!(
        convert_p7_sample_same_size(&mut sample, 4),
        SameSizeOutcome::Kept
    );
    assert_eq!(sample, original);
}

#[test]
fn keeps_a_sample_whose_rpu_is_damaged() {
    let mut el = vec![HEVC_NAL_UNSPEC63 << 1, 0x01];
    el.extend([0x55; 64]);
    let bad_rpu = [HEVC_NAL_UNSPEC62 << 1, 0x01, 0x19, 0x00, 0x00, 0x01];
    let mut sample = prefixed(&[&[0x26, 0x01, 0xAB], &el, &bad_rpu]);
    let original = sample.clone();
    assert_eq!(
        convert_p7_sample_same_size(&mut sample, 4),
        SameSizeOutcome::Kept
    );
    assert_eq!(sample, original);
}

#[test]
fn leaves_samples_without_dolby_vision_alone() {
    let mut sample = prefixed(&[&[0x26, 0x01, 0xAB, 0xCD]]);
    let original = sample.clone();
    assert_eq!(
        convert_p7_sample_same_size(&mut sample, 4),
        SameSizeOutcome::NoDolbyVision
    );
    assert_eq!(sample, original);
    let mut garbage = vec![0xFF; 40];
    assert_eq!(
        convert_p7_sample_same_size(&mut garbage, 4),
        SameSizeOutcome::NoDolbyVision
    );
}

// --- a whole Matroska file ---

fn vint_size(len: usize) -> Vec<u8> {
    // Always 8 bytes: sizes in this builder never depend on the content.
    let mut out = (len as u64).to_be_bytes();
    out[0] = 0x01;
    out.to_vec()
}

fn elem(id: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut out = id.to_vec();
    out.extend_from_slice(&vint_size(payload.len()));
    out.extend_from_slice(payload);
    out
}

fn unknown_size_elem(id: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut out = id.to_vec();
    out.push(0xFF);
    out.extend_from_slice(payload);
    out
}

fn block(track: u8, timecode: i16, flags: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![0x80 | track];
    out.extend_from_slice(&timecode.to_be_bytes());
    out.push(flags);
    out.extend_from_slice(payload);
    out
}

struct Built {
    bytes: Vec<u8>,
    /// Absolute ranges of the video frame payloads.
    frames: Vec<(usize, usize)>,
}

/// Three clusters: the first and the last of known size, the middle one of unknown size.
/// Each holds video `SimpleBlock`s and audio blocks, the first one also a video `BlockGroup`.
fn build_file() -> Built {
    let ebml = elem(&[0x1A, 0x45, 0xDF, 0xA3], &elem(&[0x42, 0x82], b"matroska"));
    let mut info = elem(&[0x2A, 0xD7, 0xB1], &1_000_000u32.to_be_bytes());
    info.extend(elem(&[0x44, 0x89], &3000.0f64.to_be_bytes()));
    let info = elem(&[0x15, 0x49, 0xA9, 0x66], &info);

    let mut mapping = elem(&[0x41, 0xE7], &0x6476_6343u32.to_be_bytes());
    mapping.extend(elem(&[0x41, 0xED], &p7_record()));
    let mut video = elem(&[0xD7], &[1]);
    video.extend(elem(&[0x83], &[1]));
    video.extend(elem(&[0x86], b"V_MPEGH/ISO/HEVC"));
    video.extend(elem(&[0x63, 0xA2], &hvcc()));
    let mut dims = elem(&[0xB0], &3840u16.to_be_bytes());
    dims.extend(elem(&[0xBA], &2160u16.to_be_bytes()));
    video.extend(elem(&[0xE0], &dims));
    video.extend(elem(&[0x41, 0xE4], &mapping));
    let mut audio = elem(&[0xD7], &[2]);
    audio.extend(elem(&[0x83], &[2]));
    audio.extend(elem(&[0x86], b"A_AC3"));
    let mut audio_settings = elem(&[0xB5], &48000.0f64.to_be_bytes());
    audio_settings.extend(elem(&[0x9F], &[6]));
    audio.extend(elem(&[0xE1], &audio_settings));
    let mut tracks = elem(&[0xAE], &video);
    tracks.extend(elem(&[0xAE], &audio));
    let tracks = elem(&[0x16, 0x54, 0xAE, 0x6B], &tracks);

    let mut segment_body = Vec::new();
    segment_body.extend(info);
    segment_body.extend(tracks);

    let mut samples = Vec::new();
    let mut cluster_offsets = Vec::new();
    for c in 0..3u8 {
        let mut body = elem(&[0xE7], &[c]);
        for f in 0..4u8 {
            let sample = p7_sample(c * 16 + f, 40 + usize::from(f) * 30);
            let flags = if f == 0 { 0x80 } else { 0 };
            body.extend(elem(&[0xA3], &block(1, i16::from(f) * 40, flags, &sample)));
            body.extend(elem(
                &[0xA3],
                &block(2, i16::from(f) * 40, 0x80, &[0x0B, 0x77, c, f]),
            ));
            samples.push(sample);
        }
        if c == 0 {
            let sample = p7_sample(200, 90);
            let mut group = elem(&[0xA1], &block(1, 170, 0, &sample));
            group.extend(elem(&[0x9B], &[40]));
            body.extend(elem(&[0xA0], &group));
            samples.push(sample);
        }
        cluster_offsets.push(segment_body.len());
        if c == 1 {
            segment_body.extend(unknown_size_elem(&[0x1F, 0x43, 0xB6, 0x75], &body));
        } else {
            segment_body.extend(elem(&[0x1F, 0x43, 0xB6, 0x75], &body));
        }
    }

    // Cues: one entry per known-size cluster (the unknown one is reached by walking).
    let mut cues = Vec::new();
    for (i, offset) in cluster_offsets.iter().enumerate() {
        if i == 1 {
            continue;
        }
        let mut positions = elem(&[0xF7], &[1]);
        positions.extend(elem(&[0xF1], &(*offset as u64).to_be_bytes()));
        let mut point = elem(&[0xB3], &[(i as u8) * 10]);
        point.extend(elem(&[0xB7], &positions));
        cues.extend(elem(&[0xBB], &point));
    }
    segment_body.extend(elem(&[0x1C, 0x53, 0xBB, 0x6B], &cues));
    // Tags after the Cues: bytes the reader must pass as they are.
    segment_body.extend(elem(&[0x12, 0x54, 0xC3, 0x67], &[0x42; 300]));

    let mut bytes = ebml;
    bytes.extend(elem(&[0x18, 0x53, 0x80, 0x67], &segment_body));
    let frames = samples
        .iter()
        .map(|sample| {
            let at = bytes
                .windows(sample.len())
                .position(|w| w == sample.as_slice())
                .expect("each sample is in the file");
            (at, at + sample.len())
        })
        .collect();
    Built { bytes, frames }
}

fn plan_for(bytes: &[u8]) -> Arc<DvDirectPlan> {
    let index = MkvIndex::parse(&mut Cursor::new(bytes), bytes.len() as u64).unwrap();
    Arc::new(
        DvDirectPlan::from_index(&index, &mut Cursor::new(bytes))
            .unwrap()
            .expect("a Profile 7 file has a plan"),
    )
}

fn read_all(bytes: &[u8], plan: &Arc<DvDirectPlan>) -> Vec<u8> {
    let mut reader = DvDirectReader::new(Cursor::new(bytes.to_vec()), Arc::clone(plan));
    let mut out = Vec::new();
    reader.read_to_end(&mut out).unwrap();
    assert_eq!(reader.stats().kept, 0);
    out
}

#[test]
fn the_file_keeps_its_size_and_every_byte_outside_the_frames() {
    let built = build_file();
    let plan = plan_for(&built.bytes);
    assert_eq!(plan.file_size(), built.bytes.len() as u64);
    let out = read_all(&built.bytes, &plan);
    assert_eq!(out.len(), built.bytes.len());
    assert_eq!(built.frames.len(), 13);

    // Bytes outside the frames: the same, but for the Dolby Vision mapping.
    let record = p7_record();
    let record_at = built
        .bytes
        .windows(record.len())
        .position(|w| w == record.as_slice())
        .unwrap();
    let type_at = built.bytes.windows(4).position(|w| w == b"dvcC").unwrap();
    let mut patched = std::collections::BTreeSet::new();
    patched.extend(type_at..type_at + 4);
    patched.extend(record_at..record_at + record.len());
    for (i, (&a, &b)) in built.bytes.iter().zip(&out).enumerate() {
        let in_frame = built.frames.iter().any(|&(s, e)| (s..e).contains(&i));
        if !in_frame && !patched.contains(&i) {
            assert_eq!(a, b, "byte {i} outside the frames changed");
        }
    }
    assert_eq!(&out[type_at..type_at + 4], b"dvvC");

    // The converted file is a Profile 8.1 file for a Matroska reader.
    let index = MkvIndex::parse(&mut Cursor::new(&out), out.len() as u64).unwrap();
    let video = index
        .tracks
        .iter()
        .find(|t| t.kind == TrackKind::Video)
        .unwrap();
    let dv = video.dv_config.as_ref().unwrap();
    assert_eq!((dv[2] >> 1) & 0x7F, 8);
    assert_eq!(dv[4] >> 4, 1);

    // Every frame: no enhancement layer, a Profile 8.1 RPU last.
    for &(s, e) in &built.frames {
        let nalus = split(&out[s..e]);
        assert!(nalus.iter().all(|n| nal_type(n) != HEVC_NAL_UNSPEC63));
        let rpu = DoviRpu::parse_unspec62_nalu(nalus.last().unwrap()).unwrap();
        assert_eq!(rpu.dovi_profile, 8);
        assert_eq!(nal_type(&nalus[nalus.len() - 2]), FD_NUT);
    }
}

#[test]
fn any_range_read_alone_gives_the_same_bytes() {
    let built = build_file();
    let plan = plan_for(&built.bytes);
    let whole = read_all(&built.bytes, &plan);
    let len = whole.len() as u64;

    // Starts everywhere around the frames and the cluster boundaries, short odd buffers.
    let mut starts: Vec<u64> = (0..len).step_by(37).collect();
    for &(s, e) in &built.frames {
        starts.extend([
            s as u64 - 5,
            s as u64 - 1,
            s as u64,
            s as u64 + 3,
            e as u64 - 1,
            e as u64,
        ]);
    }
    for start in starts {
        let mut reader = DvDirectReader::new(Cursor::new(built.bytes.clone()), Arc::clone(&plan));
        reader.seek(SeekFrom::Start(start)).unwrap();
        let mut got = Vec::new();
        let mut chunk = [0u8; 13];
        while got.len() < 400 {
            let n = reader.read(&mut chunk).unwrap();
            if n == 0 {
                break;
            }
            got.extend_from_slice(&chunk[..n]);
        }
        let end = (start as usize + got.len()).min(whole.len());
        assert_eq!(got, &whole[start as usize..end], "range from {start}");
        assert!(got.len() >= 400 || end == whole.len());
    }
}

#[test]
fn files_that_are_not_profile_7_have_no_plan() {
    let built = build_file();
    // The same file announcing Profile 8.1 already.
    let mut bytes = built.bytes;
    let record = p7_record();
    let at = bytes
        .windows(record.len())
        .position(|w| w == record.as_slice())
        .unwrap();
    bytes[at + 2] = 8 << 1;
    let index = MkvIndex::parse(&mut Cursor::new(&bytes), bytes.len() as u64).unwrap();
    assert!(
        DvDirectPlan::from_index(&index, &mut Cursor::new(&bytes))
            .unwrap()
            .is_none()
    );
}

// --- over HTTP ---

async fn body_of(response: axum::response::Response) -> Vec<u8> {
    response
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes()
        .to_vec()
}

#[tokio::test]
async fn direct_play_serves_the_converted_bytes_by_range() {
    let built = build_file();
    let plan = plan_for(&built.bytes);
    let whole = read_all(&built.bytes, &plan);
    let dir = tempdir().unwrap();
    let path = dir.path().join("p7.mkv");
    std::fs::write(&path, &built.bytes).unwrap();

    let full = stream_media_file_as(
        &path,
        &HeaderMap::new(),
        false,
        DirectPlayBytes::DolbyVisionP7To81,
    )
    .await;
    assert_eq!(full.status(), StatusCode::OK);
    let etag = full.headers()[header::ETAG].to_str().unwrap().to_owned();
    assert!(etag.ends_with("-dv81\""), "{etag}");
    assert_eq!(
        full.headers()[header::CONTENT_LENGTH],
        whole.len().to_string().as_str()
    );
    assert_eq!(body_of(full).await, whole);

    let (s, _) = built.frames[5];
    let mut headers = HeaderMap::new();
    headers.insert(
        header::RANGE,
        HeaderValue::from_str(&format!("bytes={}-{}", s - 3, s + 50)).unwrap(),
    );
    let part =
        stream_media_file_as(&path, &headers, false, DirectPlayBytes::DolbyVisionP7To81).await;
    assert_eq!(part.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(body_of(part).await, &whole[s - 3..=s + 50]);

    // The file as it is on disk keeps its own ETag and bytes.
    let original =
        stream_media_file_as(&path, &HeaderMap::new(), false, DirectPlayBytes::AsOnDisk).await;
    assert_ne!(original.headers()[header::ETAG].to_str().unwrap(), etag);
    assert_eq!(body_of(original).await, built.bytes);
}

#[tokio::test]
async fn a_file_with_nothing_to_convert_is_sent_as_it_is() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("not-matroska.mkv");
    let bytes: Vec<u8> = (0..5000u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(&path, &bytes).unwrap();
    let response = stream_media_file_as(
        &path,
        &HeaderMap::new(),
        false,
        DirectPlayBytes::DolbyVisionP7To81,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body_of(response).await, bytes);
}

// --- a real film (by hand) ---

/// Reads the start of a real Profile 7 film through the converter, checks that every Dolby
/// Vision frame was converted and that ranges read alone match, and writes the converted start
/// to `CARAMEL_DV_P7_OUT` for `ffprobe` / `ffmpeg`. Run by hand:
/// `CARAMEL_DV_P7_FILE=film.mkv CARAMEL_DV_P7_OUT=/tmp/out.mkv cargo test --release -p
/// caramel-streamer --test dolby_vision_direct_play real_film -- --ignored --nocapture`.
#[test]
#[ignore = "needs a real Dolby Vision Profile 7 film"]
fn real_film() {
    let path = std::env::var("CARAMEL_DV_P7_FILE").expect("CARAMEL_DV_P7_FILE");
    let wanted: u64 = std::env::var("CARAMEL_DV_P7_BYTES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(256 * 1024 * 1024);
    let started = std::time::Instant::now();
    let plan = Arc::new(
        DvDirectPlan::open(std::path::Path::new(&path))
            .unwrap()
            .expect("a Profile 7 Matroska film"),
    );
    println!("plan in {:?}: {plan:?}", started.elapsed());
    let open =
        || std::io::BufReader::with_capacity(256 * 1024, std::fs::File::open(&path).unwrap());

    let started = std::time::Instant::now();
    let mut reader = DvDirectReader::new(open(), Arc::clone(&plan));
    let mut head = vec![0u8; usize::try_from(wanted.min(plan.file_size())).unwrap()];
    reader.read_exact(&mut head).unwrap();
    let stats = reader.stats();
    let secs = started.elapsed().as_secs_f64();
    println!(
        "{} MiB in {secs:.2} s ({:.0} MiB/s): {stats:?}",
        head.len() >> 20,
        (head.len() >> 20) as f64 / secs
    );
    assert!(stats.converted > 0);
    assert_eq!(stats.kept, 0);

    // Ranges read alone, as a player seeking would.
    for k in 1..40u64 {
        let start = (head.len() as u64 * k / 40) - 7;
        let mut r = DvDirectReader::new(open(), Arc::clone(&plan));
        r.seek(SeekFrom::Start(start)).unwrap();
        let mut got = vec![0u8; 100_000.min(head.len() - start as usize)];
        r.read_exact(&mut got).unwrap();
        assert_eq!(
            got,
            &head[start as usize..start as usize + got.len()],
            "range at {start}"
        );
    }
    // And far into the film: the seek through `Cues` works.
    let far = plan.file_size() * 3 / 4;
    let started = std::time::Instant::now();
    let mut r = DvDirectReader::new(open(), Arc::clone(&plan));
    r.seek(SeekFrom::Start(far)).unwrap();
    let far_len = (8 * 1024 * 1024).min(usize::try_from(plan.file_size() - far).unwrap());
    let mut got = vec![0u8; far_len];
    r.read_exact(&mut got).unwrap();
    println!(
        "{far_len} bytes at 3/4 in {:?}: {:?}",
        started.elapsed(),
        r.stats()
    );

    if let Ok(out) = std::env::var("CARAMEL_DV_P7_OUT") {
        std::fs::write(out, &head).unwrap();
    }
}
