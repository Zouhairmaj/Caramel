//! Integration tests for MKV embedded font extraction (`ttf-parser`), raw ASS script
//! extraction, Blu-ray PGS (`.sup` + decoded RGBA PNG cues via `libpgs`) and DVD VobSub.

use std::fs;
use std::io::Write;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use caramel_streamer::{
    BitmapSubtitleKind, list_embedded_fonts, read_ass_subtitle_script, read_bitmap_subtitle_cues,
    read_embedded_font, read_pgs_subtitle_cues, read_pgs_sup_stream,
};
use flate2::Compression;
use flate2::write::ZlibEncoder;
use libpgs::pgs::{
    CompositionObject, CompositionState, DisplaySetBuilder, ObjectBitmap, PaletteEntry, PcsData,
    PdsData, PgsSegment,
};
use tempfile::tempdir;

// Minimal EBML / Matroska writer helpers
const ID_EBML: u32 = 0x1A45_DFA3;
const ID_DOC_TYPE: u32 = 0x4282;
const ID_SEGMENT: u32 = 0x1853_8067;
const ID_SEEK_HEAD: u32 = 0x114D_9B74;
const ID_SEEK: u32 = 0x4DBB;
const ID_SEEK_ID: u32 = 0x53AB;
const ID_SEEK_POSITION: u32 = 0x53AC;
const ID_INFO: u32 = 0x1549_A966;
const ID_TIMESTAMP_SCALE: u32 = 0x2A_D7B1;
const ID_DURATION: u32 = 0x4489;
const ID_TRACKS: u32 = 0x1654_AE6B;
const ID_TRACK_ENTRY: u32 = 0xAE;
const ID_TRACK_NUMBER: u32 = 0xD7;
const ID_TRACK_TYPE: u32 = 0x83;
const ID_CODEC_ID: u32 = 0x86;
const ID_CODEC_PRIVATE: u32 = 0x63A2;
const ID_CONTENT_ENCODINGS: u32 = 0x6D80;
const ID_CONTENT_ENCODING: u32 = 0x6240;
const ID_CONTENT_COMPRESSION: u32 = 0x5034;
const ID_CONTENT_COMP_ALGO: u32 = 0x4254;
const ID_ATTACHMENTS: u32 = 0x1941_A469;
const ID_ATTACHED_FILE: u32 = 0x61A7;
const ID_FILE_NAME: u32 = 0x466E;
const ID_FILE_MIME_TYPE: u32 = 0x4660;
const ID_FILE_DATA: u32 = 0x465C;
const ID_CLUSTER: u32 = 0x1F43_B675;
const ID_CLUSTER_TIMESTAMP: u32 = 0xE7;
const ID_SIMPLE_BLOCK: u32 = 0xA3;
const ID_BLOCK_GROUP: u32 = 0xA0;
const ID_BLOCK: u32 = 0xA1;
const ID_BLOCK_DURATION: u32 = 0x9B;

fn encode_id(id: u32) -> Vec<u8> {
    if id <= 0xFF {
        vec![id as u8]
    } else if id <= 0xFFFF {
        (id as u16).to_be_bytes().to_vec()
    } else if id <= 0xFF_FFFF {
        vec![
            ((id >> 16) & 0xFF) as u8,
            ((id >> 8) & 0xFF) as u8,
            (id & 0xFF) as u8,
        ]
    } else {
        id.to_be_bytes().to_vec()
    }
}

fn encode_vint_size(size: u64) -> Vec<u8> {
    if size < 0x7F {
        vec![(size as u8) | 0x80]
    } else if size < 0x3FFF {
        ((size as u16) | 0x4000).to_be_bytes().to_vec()
    } else {
        ((size as u32) | 0x1000_0000).to_be_bytes().to_vec()
    }
}

fn elem(id: u32, payload: &[u8]) -> Vec<u8> {
    let mut out = encode_id(id);
    out.extend_from_slice(&encode_vint_size(payload.len() as u64));
    out.extend_from_slice(payload);
    out
}

fn elem_uint(id: u32, val: u64) -> Vec<u8> {
    let bytes = val.to_be_bytes();
    let first_nz = bytes.iter().position(|&b| b != 0).unwrap_or(7);
    elem(id, &bytes[first_nz..])
}

fn make_block_payload(track_number: u8, rel_ts: i16, payload: &[u8]) -> Vec<u8> {
    let mut buf = Vec::with_capacity(4 + payload.len());
    buf.push(track_number | 0x80);
    buf.extend_from_slice(&rel_ts.to_be_bytes());
    buf.push(0x00); // flags: no lacing
    buf.extend_from_slice(payload);
    buf
}

/// Builds a minimal valid TrueType font (SFNT) with `head`, `hhea`, `maxp`, `name`, `OS/2`
/// tables that `ttf_parser::Face::parse` validates cleanly.
fn build_minimal_ttf(family: &str, subfamily: &str) -> Vec<u8> {
    // 1. `head` table (54 bytes, magic 0x5F0F3CF5 at offset 12, unitsPerEm=1000 at 18)
    let mut head = vec![0u8; 54];
    head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes()); // major/minor version 1.0
    head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes()); // magicNumber
    head[18..20].copy_from_slice(&1000u16.to_be_bytes()); // unitsPerEm

    // 2. `hhea` table (36 bytes)
    let mut hhea = vec![0u8; 36];
    hhea[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    hhea[34..36].copy_from_slice(&1u16.to_be_bytes()); // numberOfHMetrics

    // 3. `maxp` table (6 bytes, version 0.5 / CFF or 32 bytes for TrueType 1.0)
    let mut maxp = vec![0u8; 32];
    maxp[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    maxp[4..6].copy_from_slice(&1u16.to_be_bytes()); // numGlyphs = 1

    // 4. `name` table with Windows Unicode BMP (platform 3, encoding 1, lang 0x0409)
    let fam_utf16: Vec<u8> = family
        .encode_utf16()
        .flat_map(|u| u.to_be_bytes())
        .collect();
    let sub_utf16: Vec<u8> = subfamily
        .encode_utf16()
        .flat_map(|u| u.to_be_bytes())
        .collect();
    let mut name = Vec::new();
    let count: u16 = 2;
    let string_offset: u16 = 6 + count * 12;
    name.extend_from_slice(&0u16.to_be_bytes()); // format 0
    name.extend_from_slice(&count.to_be_bytes());
    name.extend_from_slice(&string_offset.to_be_bytes());
    // Record 0: Family (nameID = 1)
    name.extend_from_slice(&3u16.to_be_bytes()); // platformID = Windows
    name.extend_from_slice(&1u16.to_be_bytes()); // encodingID = Unicode BMP
    name.extend_from_slice(&0x0409u16.to_be_bytes()); // languageID = en-US
    name.extend_from_slice(&1u16.to_be_bytes()); // nameID = Family
    name.extend_from_slice(&(fam_utf16.len() as u16).to_be_bytes());
    name.extend_from_slice(&0u16.to_be_bytes()); // offset
    // Record 1: Subfamily (nameID = 2)
    name.extend_from_slice(&3u16.to_be_bytes());
    name.extend_from_slice(&1u16.to_be_bytes());
    name.extend_from_slice(&0x0409u16.to_be_bytes());
    name.extend_from_slice(&2u16.to_be_bytes()); // nameID = Subfamily
    name.extend_from_slice(&(sub_utf16.len() as u16).to_be_bytes());
    name.extend_from_slice(&(fam_utf16.len() as u16).to_be_bytes());
    name.extend_from_slice(&fam_utf16);
    name.extend_from_slice(&sub_utf16);

    let tables: [([u8; 4], Vec<u8>); 4] = [
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"maxp", maxp),
        (*b"name", name),
    ];

    let num_tables = tables.len() as u16;
    let mut out = Vec::new();
    out.extend_from_slice(&0x0001_0000u32.to_be_bytes()); // sfntVersion (TrueType)
    out.extend_from_slice(&num_tables.to_be_bytes());
    out.extend_from_slice(&64u16.to_be_bytes()); // searchRange
    out.extend_from_slice(&2u16.to_be_bytes()); // entrySelector
    out.extend_from_slice(&0u16.to_be_bytes()); // rangeShift

    let mut offset = 12usize + tables.len() * 16;
    for (tag, data) in &tables {
        out.extend_from_slice(tag);
        out.extend_from_slice(&0u32.to_be_bytes()); // checksum
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        offset += (data.len() + 3) & !3;
    }
    for (_, data) in &tables {
        out.extend_from_slice(data);
        while !out.len().is_multiple_of(4) {
            out.push(0);
        }
    }
    out
}

fn display_set_to_raw_mkv_payload(ds: &libpgs::pgs::DisplaySet) -> Vec<u8> {
    let mut out = Vec::new();
    for seg in &ds.segments {
        out.push(seg.segment_type.to_byte());
        out.extend_from_slice(&(seg.payload.len() as u16).to_be_bytes());
        out.extend_from_slice(&seg.payload);
    }
    out
}

fn build_sample_pgs_display_sets() -> (libpgs::pgs::DisplaySet, libpgs::pgs::DisplaySet) {
    let show = DisplaySetBuilder::new(1500 * 90)
        .pcs(PcsData {
            video_width: 1920,
            video_height: 1080,
            composition_number: 0,
            composition_state: CompositionState::EpochStart,
            palette_only: false,
            palette_id: 0,
            objects: vec![CompositionObject {
                object_id: 0,
                window_id: 0,
                x: 200,
                y: 900,
                crop: None,
            }],
        })
        .palette(PdsData {
            id: 0,
            version: 0,
            entries: vec![
                PaletteEntry {
                    id: 0,
                    luminance: 16,
                    cr: 128,
                    cb: 128,
                    alpha: 0,
                },
                PaletteEntry {
                    id: 1,
                    luminance: 235,
                    cr: 128,
                    cb: 128,
                    alpha: 255,
                },
            ],
        })
        .object(ObjectBitmap {
            id: 0,
            version: 0,
            width: 4,
            height: 2,
            pixels: vec![1; 8],
        })
        .build()
        .expect("build show display set");

    let clear = DisplaySetBuilder::new(4000 * 90)
        .pcs(PcsData {
            video_width: 1920,
            video_height: 1080,
            composition_number: 1,
            composition_state: CompositionState::Normal,
            palette_only: false,
            palette_id: 0,
            objects: vec![],
        })
        .build()
        .expect("build clear display set");

    (show, clear)
}

#[test]
fn extracts_mkv_embedded_fonts_from_header_and_seekhead() {
    let dir = tempdir().unwrap();
    let ttf_bytes = build_minimal_ttf("Caramel Sans", "Regular");

    // Attachments container with: 1 valid TTF, 1 non-font JPEG, 1 corrupt TTF
    let mut attachments_payload = Vec::new();
    let mut valid_font = Vec::new();
    valid_font.extend_from_slice(&elem(ID_FILE_NAME, b"CaramelSans-Regular.ttf"));
    valid_font.extend_from_slice(&elem(ID_FILE_MIME_TYPE, b"application/x-truetype-font"));
    valid_font.extend_from_slice(&elem(ID_FILE_DATA, &ttf_bytes));
    attachments_payload.extend_from_slice(&elem(ID_ATTACHED_FILE, &valid_font));

    let mut cover = Vec::new();
    cover.extend_from_slice(&elem(ID_FILE_NAME, b"cover.jpg"));
    cover.extend_from_slice(&elem(ID_FILE_MIME_TYPE, b"image/jpeg"));
    cover.extend_from_slice(&elem(ID_FILE_DATA, &[0xFF, 0xD8, 0xFF, 0xD9]));
    attachments_payload.extend_from_slice(&elem(ID_ATTACHED_FILE, &cover));

    let mut corrupt_font = Vec::new();
    corrupt_font.extend_from_slice(&elem(ID_FILE_NAME, b"broken.ttf"));
    corrupt_font.extend_from_slice(&elem(ID_FILE_MIME_TYPE, b"font/ttf"));
    corrupt_font.extend_from_slice(&elem(ID_FILE_DATA, b"not-a-valid-ttf"));
    attachments_payload.extend_from_slice(&elem(ID_ATTACHED_FILE, &corrupt_font));

    // A ".woff2" name with a non-font payload must not be listed nor served.
    let mut fake_woff = Vec::new();
    fake_woff.extend_from_slice(&elem(ID_FILE_NAME, b"fake.woff2"));
    fake_woff.extend_from_slice(&elem(ID_FILE_MIME_TYPE, b"text/html"));
    fake_woff.extend_from_slice(&elem(ID_FILE_DATA, b"<script>alert(1)</script>"));
    attachments_payload.extend_from_slice(&elem(ID_ATTACHED_FILE, &fake_woff));

    let attachments = elem(ID_ATTACHMENTS, &attachments_payload);
    let ebml = elem(ID_EBML, &elem(ID_DOC_TYPE, b"matroska"));
    let info = elem(ID_INFO, &elem_uint(ID_TIMESTAMP_SCALE, 1_000_000));
    let cluster = elem(ID_CLUSTER, &elem_uint(ID_CLUSTER_TIMESTAMP, 0));

    // Case A: Attachments in Segment header before Cluster
    let mut seg_a = Vec::new();
    seg_a.extend_from_slice(&info);
    seg_a.extend_from_slice(&attachments);
    seg_a.extend_from_slice(&cluster);
    let path_a = dir.path().join("header_fonts.mkv");
    fs::write(&path_a, [&ebml[..], &elem(ID_SEGMENT, &seg_a)[..]].concat()).unwrap();

    let fonts_a = list_embedded_fonts(&path_a).unwrap();
    assert_eq!(fonts_a.len(), 1);
    assert_eq!(fonts_a[0].index, 0);
    assert_eq!(fonts_a[0].filename, "CaramelSans-Regular.ttf");
    // Content-Type comes from the font's signature, not from the declared FileMimeType.
    assert_eq!(fonts_a[0].mime_type, "font/ttf");
    assert_eq!(fonts_a[0].family.as_deref(), Some("Caramel Sans"));
    assert_eq!(fonts_a[0].subfamily.as_deref(), Some("Regular"));

    let font_data = read_embedded_font(&path_a, 0).unwrap().unwrap();
    assert_eq!(font_data.bytes, ttf_bytes);
    assert!(read_embedded_font(&path_a, 1).unwrap().is_none());

    // Case B: Attachments placed AFTER Cluster, located exclusively via SeekHead
    // Build a SeekHead pointing to Attachments' relative offset inside Segment data.
    // First compute placeholder SeekHead length with 2-byte SeekPosition so offset is exact.
    let make_seek_head = |pos: u64| {
        let mut seek_entry = Vec::new();
        seek_entry.extend_from_slice(&elem(ID_SEEK_ID, &ID_ATTACHMENTS.to_be_bytes()));
        seek_entry.extend_from_slice(&elem(ID_SEEK_POSITION, &(pos as u16).to_be_bytes()));
        elem(ID_SEEK_HEAD, &elem(ID_SEEK, &seek_entry))
    };
    let sh_len = make_seek_head(0x0100).len();
    let att_rel_offset = (sh_len + info.len() + cluster.len()) as u64;
    let seek_head = make_seek_head(att_rel_offset);
    assert_eq!(seek_head.len(), sh_len);

    let mut seg_b = Vec::new();
    seg_b.extend_from_slice(&seek_head);
    seg_b.extend_from_slice(&info);
    seg_b.extend_from_slice(&cluster);
    seg_b.extend_from_slice(&attachments);
    let path_b = dir.path().join("seekhead_fonts.mkv");
    fs::write(&path_b, [&ebml[..], &elem(ID_SEGMENT, &seg_b)[..]].concat()).unwrap();

    let fonts_b = list_embedded_fonts(&path_b).unwrap();
    assert_eq!(fonts_b.len(), 1);
    assert_eq!(fonts_b[0].family.as_deref(), Some("Caramel Sans"));
    assert_eq!(
        read_embedded_font(&path_b, 0).unwrap().unwrap().bytes,
        ttf_bytes
    );
}

#[test]
fn extracts_pgs_sup_and_decodes_rgba_png_cues() {
    for zlib_compressed in [false, true] {
        let dir = tempdir().unwrap();
        let (show_ds, clear_ds) = build_sample_pgs_display_sets();

        let compress = |raw: Vec<u8>| -> Vec<u8> {
            if !zlib_compressed {
                return raw;
            }
            let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
            enc.write_all(&raw).unwrap();
            enc.finish().unwrap()
        };

        let show_payload = compress(display_set_to_raw_mkv_payload(&show_ds));
        let clear_payload = compress(display_set_to_raw_mkv_payload(&clear_ds));

        let mut pgs_track = Vec::new();
        pgs_track.extend_from_slice(&elem_uint(ID_TRACK_NUMBER, 1));
        pgs_track.extend_from_slice(&elem_uint(ID_TRACK_TYPE, 17)); // Subtitle
        pgs_track.extend_from_slice(&elem(ID_CODEC_ID, b"S_HDMV/PGS"));
        if zlib_compressed {
            let comp = elem(ID_CONTENT_COMPRESSION, &elem_uint(ID_CONTENT_COMP_ALGO, 0));
            let ce = elem(ID_CONTENT_ENCODING, &comp);
            pgs_track.extend_from_slice(&elem(ID_CONTENT_ENCODINGS, &ce));
        }

        let tracks = elem(ID_TRACKS, &elem(ID_TRACK_ENTRY, &pgs_track));
        let mut info_payload = Vec::new();
        info_payload.extend_from_slice(&elem_uint(ID_TIMESTAMP_SCALE, 1_000_000));
        info_payload.extend_from_slice(&elem(ID_DURATION, &10_000.0f64.to_be_bytes()));
        let info = elem(ID_INFO, &info_payload);

        let mut cluster_payload = Vec::new();
        cluster_payload.extend_from_slice(&elem_uint(ID_CLUSTER_TIMESTAMP, 0));
        cluster_payload.extend_from_slice(&elem(
            ID_SIMPLE_BLOCK,
            &make_block_payload(1, 1500, &show_payload),
        ));
        cluster_payload.extend_from_slice(&elem(
            ID_SIMPLE_BLOCK,
            &make_block_payload(1, 4000, &clear_payload),
        ));
        let cluster = elem(ID_CLUSTER, &cluster_payload);

        let ebml = elem(ID_EBML, &elem(ID_DOC_TYPE, b"matroska"));
        let seg = elem(ID_SEGMENT, &[&info[..], &tracks[..], &cluster[..]].concat());
        let path = dir.path().join(if zlib_compressed {
            "pgs_zlib.mkv"
        } else {
            "pgs_raw.mkv"
        });
        fs::write(&path, [&ebml[..], &seg[..]].concat()).unwrap();

        // 1. Raw .sup extraction
        let sup = read_pgs_sup_stream(&path, 0).unwrap().unwrap();
        assert!(sup.starts_with(b"PG"));
        let (first_seg, _) = PgsSegment::parse(&sup).expect("valid .sup header");
        assert_eq!(first_seg.pts, 1500 * 90);

        // 2. Decoded timed RGBA PNG cues
        let cues = read_pgs_subtitle_cues(&path, 0, 0, 10_000)
            .unwrap()
            .unwrap();
        assert_eq!(cues.len(), 1);

        // A window after the cue ended, or before it starts, builds no bitmap.
        assert!(
            read_pgs_subtitle_cues(&path, 0, 5_000, 10_000)
                .unwrap()
                .unwrap()
                .is_empty()
        );
        assert!(
            read_pgs_subtitle_cues(&path, 0, 0, 1_000)
                .unwrap()
                .unwrap()
                .is_empty()
        );
        // A window starting mid-cue still returns it (lookback rebuilds the epoch).
        assert_eq!(
            read_pgs_subtitle_cues(&path, 0, 3_000, 10_000)
                .unwrap()
                .unwrap()
                .len(),
            1
        );

        let cue = &cues[0];
        assert_eq!(cue.start_ms, 1500);
        assert_eq!(cue.end_ms, 4000);
        assert_eq!(cue.canvas_width, 1920);
        assert_eq!(cue.canvas_height, 1080);
        assert_eq!(cue.x, 200);
        assert_eq!(cue.y, 900);
        assert_eq!(cue.width, 4);
        assert_eq!(cue.height, 2);

        let png_bytes = BASE64_STANDARD
            .decode(&cue.png_base64)
            .expect("valid base64");
        assert!(png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        let img = image::load_from_memory_with_format(&png_bytes, image::ImageFormat::Png)
            .expect("valid PNG image")
            .to_rgba8();
        assert_eq!(img.dimensions(), (4, 2));
        for px in img.pixels() {
            assert_eq!(px.0, [255, 255, 255, 255]);
        }
    }
}

#[test]
fn extracts_raw_ass_script_from_mkv() {
    let dir = tempdir().unwrap();
    let ass_header = "[Script Info]\nTitle: Test\nScriptType: v4.00+\n\n[V4+ Styles]\nFormat: Name, Fontname, Fontsize\nStyle: Default,Caramel Sans,48\n";

    let mut ass_track = Vec::new();
    ass_track.extend_from_slice(&elem_uint(ID_TRACK_NUMBER, 1));
    ass_track.extend_from_slice(&elem_uint(ID_TRACK_TYPE, 17));
    ass_track.extend_from_slice(&elem(ID_CODEC_ID, b"S_TEXT/ASS"));
    ass_track.extend_from_slice(&elem(ID_CODEC_PRIVATE, ass_header.as_bytes()));

    let tracks = elem(ID_TRACKS, &elem(ID_TRACK_ENTRY, &ass_track));
    let info = elem(ID_INFO, &elem_uint(ID_TIMESTAMP_SCALE, 1_000_000));

    let mut bg = Vec::new();
    bg.extend_from_slice(&elem(
        ID_BLOCK,
        &make_block_payload(1, 1250, b"0,0,Default,,0,0,0,,{\\an8}Bonjour!"),
    ));
    bg.extend_from_slice(&elem_uint(ID_BLOCK_DURATION, 2500));

    let mut cluster_payload = Vec::new();
    cluster_payload.extend_from_slice(&elem_uint(ID_CLUSTER_TIMESTAMP, 0));
    cluster_payload.extend_from_slice(&elem(ID_BLOCK_GROUP, &bg));
    let cluster = elem(ID_CLUSTER, &cluster_payload);

    let ebml = elem(ID_EBML, &elem(ID_DOC_TYPE, b"matroska"));
    let seg = elem(ID_SEGMENT, &[&info[..], &tracks[..], &cluster[..]].concat());
    let path = dir.path().join("anime.mkv");
    fs::write(&path, [&ebml[..], &seg[..]].concat()).unwrap();

    let script = read_ass_subtitle_script(&path, 0).unwrap().unwrap();
    assert!(script.contains("[Script Info]"));
    assert!(script.contains("Style: Default,Caramel Sans,48"));
    assert!(script.contains("[Events]"));
    assert!(script.contains("Dialogue: 0,0:00:01.25,0:00:03.75,Default,,0,0,0,,{\\an8}Bonjour!"));
}

/// A Matroska file whose attachments are `fonts` (name, payload), in that order.
fn mkv_with_attachments(fonts: &[(&str, &[u8])]) -> Vec<u8> {
    let mut payload = Vec::new();
    for (name, data) in fonts {
        let mut file = Vec::new();
        file.extend_from_slice(&elem(ID_FILE_NAME, name.as_bytes()));
        file.extend_from_slice(&elem(ID_FILE_MIME_TYPE, b"font/ttf"));
        file.extend_from_slice(&elem(ID_FILE_DATA, data));
        payload.extend_from_slice(&elem(ID_ATTACHED_FILE, &file));
    }
    let mut segment = elem(ID_INFO, &elem_uint(ID_TIMESTAMP_SCALE, 1_000_000));
    segment.extend_from_slice(&elem(ID_ATTACHMENTS, &payload));
    segment.extend_from_slice(&elem(ID_CLUSTER, &elem_uint(ID_CLUSTER_TIMESTAMP, 0)));
    let ebml = elem(ID_EBML, &elem(ID_DOC_TYPE, b"matroska"));
    [&ebml[..], &elem(ID_SEGMENT, &segment)[..]].concat()
}

#[test]
fn each_font_is_served_by_its_listing_index_whatever_is_asked_first() {
    let dir = tempdir().unwrap();
    let regular = build_minimal_ttf("Caramel Sans", "Regular");
    let bold = build_minimal_ttf("Caramel Sans", "Bold");
    let italic = build_minimal_ttf("Caramel Serif", "Italic");
    let path = dir.path().join("three_fonts.mkv");
    fs::write(
        &path,
        mkv_with_attachments(&[
            ("a.ttf", &regular),
            ("broken.ttf", b"not-a-valid-ttf"),
            ("b.ttf", &bold),
            ("c.ttf", &italic),
        ]),
    )
    .unwrap();

    // The last font first, before any listing: the broken one does not count.
    let last = read_embedded_font(&path, 2).unwrap().unwrap();
    assert_eq!(last.bytes, italic);
    assert_eq!(last.meta.filename, "c.ttf");
    assert_eq!(last.meta.index, 2);

    let listed = list_embedded_fonts(&path).unwrap();
    let names: Vec<&str> = listed.iter().map(|f| f.filename.as_str()).collect();
    assert_eq!(names, ["a.ttf", "b.ttf", "c.ttf"]);
    for (font, bytes) in listed.iter().zip([&regular, &bold, &italic]) {
        let served = read_embedded_font(&path, font.index).unwrap().unwrap();
        assert_eq!(&served.bytes, bytes);
        assert_eq!(&served.meta, font);
    }
    assert!(read_embedded_font(&path, 3).unwrap().is_none());
}

#[test]
fn a_file_replaced_at_the_same_path_serves_its_own_fonts() {
    let dir = tempdir().unwrap();
    let regular = build_minimal_ttf("Caramel Sans", "Regular");
    let bold = build_minimal_ttf("Caramel Sans Display", "Bold");
    let path = dir.path().join("replaced.mkv");
    fs::write(&path, mkv_with_attachments(&[("a.ttf", &regular)])).unwrap();
    assert_eq!(list_embedded_fonts(&path).unwrap().len(), 1);
    assert_eq!(
        read_embedded_font(&path, 0).unwrap().unwrap().bytes,
        regular
    );

    // Another film under the same name (another size): nothing of the first one is served.
    fs::write(
        &path,
        mkv_with_attachments(&[
            ("broken.ttf", b"nope"),
            ("b.ttf", &bold),
            ("a.ttf", &regular),
        ]),
    )
    .unwrap();
    let listed = list_embedded_fonts(&path).unwrap();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].filename, "b.ttf");
    assert_eq!(read_embedded_font(&path, 0).unwrap().unwrap().bytes, bold);
    assert_eq!(
        read_embedded_font(&path, 1).unwrap().unwrap().bytes,
        regular
    );
}

#[test]
fn a_font_request_reads_that_font_only() {
    let dir = tempdir().unwrap();
    let regular = build_minimal_ttf("Caramel Sans", "Regular");
    let bold = build_minimal_ttf("Caramel Sans", "Bold");
    let path = dir.path().join("two_fonts.mkv");
    let mut bytes = mkv_with_attachments(&[("a.ttf", &regular), ("b.ttf", &bold)]);
    fs::write(&path, &bytes).unwrap();
    assert_eq!(list_embedded_fonts(&path).unwrap().len(), 2);
    let modified = fs::metadata(&path).unwrap().modified().unwrap();

    // The first font is damaged on disk, size and date kept. Before, serving the second
    // font read and checked the first one again, and so found one font only.
    let at = bytes
        .windows(regular.len())
        .position(|w| w == regular.as_slice())
        .unwrap();
    bytes[at..at + regular.len()].fill(0);
    fs::write(&path, &bytes).unwrap();
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(modified)
        .unwrap();

    assert_eq!(read_embedded_font(&path, 1).unwrap().unwrap().bytes, bold);
    // The damaged bytes themselves are not served as a font.
    assert!(read_embedded_font(&path, 0).unwrap().is_none());
}

#[test]
fn a_font_that_no_longer_parses_is_not_served() {
    let dir = tempdir().unwrap();
    let regular = build_minimal_ttf("Caramel Sans", "Regular");
    let path = dir.path().join("one_font.mkv");
    let mut bytes = mkv_with_attachments(&[("a.ttf", &regular)]);
    fs::write(&path, &bytes).unwrap();
    assert_eq!(list_embedded_fonts(&path).unwrap().len(), 1);
    let modified = fs::metadata(&path).unwrap().modified().unwrap();

    // Same size, same date, same TrueType signature: only the tables after it are gone.
    // Before, the signature alone was checked again and these bytes were served as a font.
    let at = bytes
        .windows(regular.len())
        .position(|w| w == regular.as_slice())
        .unwrap();
    bytes[at + 4..at + regular.len()].fill(0);
    fs::write(&path, &bytes).unwrap();
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(modified)
        .unwrap();

    assert!(read_embedded_font(&path, 0).unwrap().is_none());
}

#[test]
fn fonts_with_very_long_names_are_served_with_their_listing_meta() {
    // 17 fonts named with 62 KiB each: more than the 1 MiB the font cache keeps for names,
    // so only where the fonts are is remembered (CAR-373).
    let dir = tempdir().unwrap();
    let fonts: Vec<(String, Vec<u8>)> = (0..17)
        .map(|i| {
            let name = format!("{}{i:02}.ttf", "n".repeat(62 * 1024));
            let style = if i % 2 == 0 { "Regular" } else { "Bold" };
            (name, build_minimal_ttf(&format!("Caramel {i}"), style))
        })
        .collect();
    let borrowed: Vec<(&str, &[u8])> = fonts
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
        .collect();
    let path = dir.path().join("long_names.mkv");
    fs::write(&path, mkv_with_attachments(&borrowed)).unwrap();

    // The last font first, then the listing, then every font by its index.
    let last = read_embedded_font(&path, 16).unwrap().unwrap();
    assert_eq!(last.bytes, fonts[16].1);
    let listed = list_embedded_fonts(&path).unwrap();
    assert_eq!(listed.len(), 17);
    assert_eq!(last.meta, listed[16]);
    for (font, (name, bytes)) in listed.iter().zip(&fonts) {
        assert_eq!(&font.filename, name);
        let served = read_embedded_font(&path, font.index).unwrap().unwrap();
        assert_eq!(&served.bytes, bytes);
        assert_eq!(&served.meta, font);
    }
    assert!(read_embedded_font(&path, 17).unwrap().is_none());
}

/// A film replaced by another one of the same size and date: the positions remembered of the
/// first one's fonts are not those of the second one (CAR-375).
#[test]
fn remembered_font_positions_are_not_used_on_another_film() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("same_size_and_date.mkv");
    let date = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    // Names long enough for the positions alone to be kept. `shift` moves bytes from the
    // first name to the last one: every font lands elsewhere, the file keeps its size.
    let write = |family: &str, shift: usize| {
        let fonts: Vec<(String, Vec<u8>)> = (0..17)
            .map(|i| {
                let len = match i {
                    0 => 62 * 1024 - shift,
                    16 => 62 * 1024 + shift,
                    _ => 62 * 1024,
                };
                let name = format!("{}{i:02}.ttf", family[..1].repeat(len));
                (
                    name,
                    build_minimal_ttf(&format!("{family} {i:02}"), "Regular"),
                )
            })
            .collect();
        let borrowed: Vec<(&str, &[u8])> = fonts
            .iter()
            .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
            .collect();
        fs::write(&path, mkv_with_attachments(&borrowed)).unwrap();
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(date)
            .unwrap();
        fonts
    };
    write("Alpha", 0);
    let size = fs::metadata(&path).unwrap().len();
    assert_eq!(list_embedded_fonts(&path).unwrap().len(), 17);
    // Fonts at other places, then at the same places under other names.
    for (family, shift) in [("Bravo", 8), ("Delta", 8)] {
        let fonts = write(family, shift);
        assert_eq!(fs::metadata(&path).unwrap().len(), size);
        for index in [5, 0, 16] {
            let served = read_embedded_font(&path, index).unwrap().expect("a font");
            assert_eq!(served.bytes, fonts[index].1);
            assert_eq!(served.meta.filename, fonts[index].0);
        }
    }
}

/// A Blu-ray PGS track written by hand, then turned into DVD VobSub by FFmpeg (test-only):
/// Caramel's VobSub decoder must give back the same picture, place and times.
#[test]
fn a_dvd_vobsub_track_written_by_ffmpeg_decodes_to_the_same_bitmap() {
    let dir = tempdir().unwrap();
    // 40×10, a white bar with a clear hole: rows 0..=4 white from x 4, rows 5..=9 white
    // except x 10..=19.
    let (width, height) = (40u16, 10u16);
    let pixels: Vec<u8> = (0..height)
        .flat_map(|y| {
            (0..width).map(move |x| {
                let white = if y < 5 {
                    x >= 4
                } else {
                    !(10..20).contains(&x)
                };
                u8::from(white)
            })
        })
        .collect();
    let (mut show, clear) = build_sample_pgs_display_sets();
    show = DisplaySetBuilder::new(1500 * 90)
        .pcs(PcsData {
            video_width: 720,
            video_height: 576,
            composition_number: 0,
            composition_state: CompositionState::EpochStart,
            palette_only: false,
            palette_id: 0,
            objects: vec![CompositionObject {
                object_id: 0,
                window_id: 0,
                x: 100,
                y: 500,
                crop: None,
            }],
        })
        .palette(PdsData {
            id: 0,
            version: 0,
            entries: vec![
                PaletteEntry {
                    id: 0,
                    luminance: 16,
                    cr: 128,
                    cb: 128,
                    alpha: 0,
                },
                PaletteEntry {
                    id: 1,
                    luminance: 235,
                    cr: 128,
                    cb: 128,
                    alpha: 255,
                },
            ],
        })
        .object(ObjectBitmap {
            id: 0,
            version: 0,
            width,
            height,
            pixels: pixels.clone(),
        })
        .build()
        .unwrap_or(show);

    let mut track = Vec::new();
    track.extend_from_slice(&elem_uint(ID_TRACK_NUMBER, 1));
    track.extend_from_slice(&elem_uint(ID_TRACK_TYPE, 17));
    track.extend_from_slice(&elem(ID_CODEC_ID, b"S_HDMV/PGS"));
    let tracks = elem(ID_TRACKS, &elem(ID_TRACK_ENTRY, &track));
    let mut info_payload = Vec::new();
    info_payload.extend_from_slice(&elem_uint(ID_TIMESTAMP_SCALE, 1_000_000));
    info_payload.extend_from_slice(&elem(ID_DURATION, &10_000.0f64.to_be_bytes()));
    let info = elem(ID_INFO, &info_payload);
    let mut cluster_payload = elem_uint(ID_CLUSTER_TIMESTAMP, 0);
    for (ts, ds) in [(1500, &show), (4000, &clear)] {
        cluster_payload.extend_from_slice(&elem(
            ID_SIMPLE_BLOCK,
            &make_block_payload(1, ts, &display_set_to_raw_mkv_payload(ds)),
        ));
    }
    let cluster = elem(ID_CLUSTER, &cluster_payload);
    let ebml = elem(ID_EBML, &elem(ID_DOC_TYPE, b"matroska"));
    let seg = elem(ID_SEGMENT, &[&info[..], &tracks[..], &cluster[..]].concat());
    let pgs = dir.path().join("pgs.mkv");
    fs::write(&pgs, [&ebml[..], &seg[..]].concat()).unwrap();

    // From a `.sup` file: FFmpeg reads its times better than those of this hand-made MKV.
    let sup = dir.path().join("pgs.sup");
    fs::write(&sup, read_pgs_sup_stream(&pgs, 0).unwrap().unwrap()).unwrap();
    let vobsub = dir.path().join("vobsub.mkv");
    let status = std::process::Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y", "-copyts", "-i"])
        .arg(&sup)
        .args(["-map", "0:s", "-c:s", "dvdsub"])
        .arg(&vobsub)
        .status()
        .expect("ffmpeg must be installed for tests");
    assert!(status.success());

    let (kind, cues) = read_bitmap_subtitle_cues(&vobsub, 0, 0, 10_000)
        .unwrap()
        .expect("a VobSub track");
    assert_eq!(kind, BitmapSubtitleKind::VobSub);
    assert_eq!(cues.len(), 1, "{cues:?}");
    let cue = &cues[0];
    assert!(cue.start_ms.abs_diff(1500) <= 20, "{cue:?}");
    // FFmpeg drops the clearing display set and writes no stop time (a block duration of
    // `u32::MAX` ms instead): the cue is capped at one minute.
    assert_eq!(cue.end_ms, cue.start_ms + 60_000, "{cue:?}");
    // Read from a window that starts near the end of that minute, it is still there.
    let late = read_bitmap_subtitle_cues(&vobsub, 0, 55_000, 58_000).unwrap();
    assert_eq!(late.map(|(_, cues)| cues).as_ref(), Some(&cues));
    // FFmpeg may trim the clear border of the picture: compare where the white pixels land
    // on the full frame.
    let png = BASE64_STANDARD.decode(&cue.png_base64).unwrap();
    let img = image::load_from_memory(&png).unwrap().to_rgba8();
    let mut white_on_frame = std::collections::BTreeSet::new();
    for (x, y, px) in img.enumerate_pixels() {
        if px.0[3] > 128 {
            assert!(px.0[0] > 200 && px.0[1] > 200 && px.0[2] > 200, "{px:?}");
            white_on_frame.insert((u32::from(cue.x) + x, u32::from(cue.y) + y));
        }
    }
    let expected: std::collections::BTreeSet<(u32, u32)> = pixels
        .iter()
        .enumerate()
        .filter(|(_, v)| **v == 1)
        .map(|(i, _)| {
            (
                100 + (i % usize::from(width)) as u32,
                500 + (i / usize::from(width)) as u32,
            )
        })
        .collect();
    assert_eq!(white_on_frame, expected);
    // Nothing shows before the cue.
    assert!(
        read_bitmap_subtitle_cues(&vobsub, 0, 0, 1_000)
            .unwrap()
            .unwrap()
            .1
            .is_empty()
    );
    // The PGS reader leaves the VobSub track alone.
    assert_eq!(read_pgs_subtitle_cues(&vobsub, 0, 0, 10_000).unwrap(), None);
}
