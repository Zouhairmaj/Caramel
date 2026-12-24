//! Disc images (`.iso`, `CAR-106`), read without mounting them. Checked against FFmpeg's
//! `bluray:` input, which reads the same images with `libudfread` and `libbluray`.

#[path = "support/bluray_disc.rs"]
mod disc;
#[path = "support/udf_image.rs"]
mod image;

use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Command;

use caramel_core::TrackKind;
use caramel_probe::bluray::{NoTitle, main_title};
use caramel_probe::disc_film::{MediaReader, media_stat};
use caramel_probe::disc_image::{NoFilm, film_of_image};
use caramel_probe::probe_file;
use disc::{CLOCK, Item, SPLIT_STREAMS, Stream, split_film, write_disc};
use image::{BLOCK, BLU_RAY, Layout, METADATA, PARTITION, iso9660, scramble, tag, udf};

const LAYOUTS: [Layout; 3] = [
    BLU_RAY,
    // More extents than a file entry holds.
    Layout {
        extent_blocks: 3,
        inline_directories: true,
        ..BLU_RAY
    },
    Layout {
        metadata_partition: false,
        extent_blocks: 1,
        inline_directories: false,
    },
];

fn read_all(path: &Path) -> Vec<u8> {
    let mut data = Vec::new();
    MediaReader::open(path)
        .unwrap()
        .read_to_end(&mut data)
        .unwrap();
    data
}

/// Writes `data` as a new image of `dir`.
fn iso(dir: &Path, name: &str, data: &[u8]) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, data).unwrap();
    path
}

#[test]
fn a_film_in_an_image_has_the_bytes_and_tracks_of_the_same_disc_folder() {
    let dir = tempfile::tempdir().unwrap();
    let split = split_film(&dir.path().join("split"));
    // The same film in one clip, with a logo: played by the clip alone.
    let clip = fs::read(split.join("STREAM/00013.m2ts")).unwrap();
    let start = 4_000 * CLOCK;
    let film = [("00055", start, start + 5 * CLOCK, SPLIT_STREAMS)];
    let whole = write_disc(
        &dir.path().join("whole"),
        &[
            ("00800.mpls", &film),
            ("00001.mpls", &[("00002", 0, CLOCK, &[])]),
        ],
        &[("00055", &clip), ("00002", &clip[..1920])],
    );
    for (name, bdmv) in [("split", split), ("whole", whole)] {
        let folder = main_title(&bdmv).unwrap().path;
        let expected = read_all(&folder);
        let expected_probe = probe_file(&folder).unwrap();
        for (n, layout) in LAYOUTS.into_iter().enumerate() {
            let path = iso(
                dir.path(),
                &format!("{name}{n}.iso"),
                &udf(bdmv.parent().unwrap(), layout),
            );
            assert!(read_all(&path) == expected, "{name} {n}");
            let (size, modified) = media_stat(&path).unwrap();
            assert_eq!(size, expected.len() as u64);
            assert_eq!(modified, fs::metadata(&path).unwrap().modified().ok());

            let probe = probe_file(&path).unwrap();
            assert_eq!(format!("{probe:?}"), format!("{expected_probe:?}"));
            let audio = probe.tracks.iter().filter(|t| t.kind == TrackKind::Audio);
            let languages: Vec<_> = audio.map(|t| t.language.as_deref().unwrap()).collect();
            assert_eq!(languages, ["eng", "fra"]);

            // The bytes at an offset do not depend on where the reading starts.
            let mut reader = MediaReader::open(&path).unwrap();
            for at in [1, 6_143, 65_473, expected.len() / 2, expected.len() - 5] {
                reader.seek(SeekFrom::Start(at as u64)).unwrap();
                let mut part = Vec::new();
                (&mut reader).take(100_000).read_to_end(&mut part).unwrap();
                assert!(
                    part == expected[at..expected.len().min(at + 100_000)],
                    "{name} {n} {at}"
                );
            }
        }
    }
}

fn ffmpeg_reads_blu_ray() -> bool {
    let output = Command::new("ffprobe")
        .args(["-hide_banner", "-protocols"])
        .output();
    let reads = output.is_ok_and(|o| {
        String::from_utf8_lossy(&o.stdout)
            .lines()
            .any(|l| l.trim() == "bluray")
    });
    if !reads {
        eprintln!("skipped: this ffprobe has no bluray input (built without libbluray)");
    }
    reads
}

/// The playlists FFmpeg lists for a disc and the one it selects, in its own words.
fn ffprobe_playlists(input: &Path) -> Vec<String> {
    let output = Command::new("ffprobe")
        .args(["-hide_banner", "-v", "verbose"])
        .arg(format!("bluray:{}", input.display()))
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stderr)
        .lines()
        .filter_map(|l| l.split_once("] ").map(|l| l.1.to_owned()))
        .filter(|l| l.starts_with("playlist ") || l.starts_with("selected "))
        .collect()
}

const AUDIO: &[Stream<'_>] = &[(0x1011, 0x1B, ""), (0x1100, 0x81, "eng")];

/// A disc with a menu, a trailer, a decoy and a film of 2 hours in clip 00055.
fn listed_disc(root: &Path, clips: &[(&str, &[u8])]) -> PathBuf {
    let item = |clip, seconds: u32| -> Item<'static> { (clip, 0, CLOCK * seconds, AUDIO) };
    write_disc(
        root,
        &[
            ("00000.mpls", &[item("00001", 1)]),
            ("00010.mpls", &[item("00002", 200)]),
            ("00100.mpls", &[item("00055", 7_200); 3]),
            ("00800.mpls", &[item("00009", 12), item("00055", 7_200)]),
            ("00801.mpls", &[item("00055", 7_200)]),
        ],
        clips,
    )
}

/// Bytes that differ from one place to another, in whole `.m2ts` packets.
fn packets(count: usize) -> Vec<u8> {
    let packet = |n: usize| {
        let mut p = [u8::try_from(n % 251).unwrap(); 192];
        p[0] = 0;
        p[4..8].copy_from_slice(&[0x47, 0x1F, 0xFF, 0x10]); // a null packet
        p
    };
    (0..count).flat_map(packet).collect()
}

#[test]
fn caramel_takes_the_playlist_and_the_bytes_ffmpeg_takes_from_an_image() {
    if !ffmpeg_reads_blu_ray() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let film = packets(6_400);
    let root = dir.path().join("disc");
    let bdmv = listed_disc(&root, &[("00055", &film), ("00009", &packets(32))]);
    let mut listed = ffprobe_playlists(&root);
    listed.sort();
    assert_eq!(listed.len(), 4, "{listed:?}");
    let title = main_title(&bdmv).unwrap();
    assert!(
        listed.contains(&format!("selected {}", title.playlist)),
        "{listed:?}"
    );
    for (n, layout) in LAYOUTS.into_iter().enumerate() {
        let path = iso(dir.path(), &format!("{n}.iso"), &udf(&root, layout));
        // FFmpeg opens the image, and finds the disc it finds in the folder.
        let mut from_image = ffprobe_playlists(&path);
        from_image.sort();
        assert_eq!(from_image, listed, "{n}");
        assert!(read_all(&path) == film, "{n}");
    }
}

/// An image written by another program: `genisoimage` (UDF 1.02 beside ISO 9660). Not on the
/// CI machines.
#[test]
fn an_image_written_by_genisoimage_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("disc");
    let film = packets(3_200);
    listed_disc(&root, &[("00055", &film), ("00009", &packets(32))]);
    let make = |root: &Path, name: &str| {
        let out = dir.path().join(name);
        let made = Command::new("genisoimage")
            .args(["-quiet", "-udf", "-allow-limited-size", "-o"])
            .args([&out, root])
            .status();
        made.is_ok_and(|s| s.success()).then_some(out)
    };
    let Some(path) = make(&root, "film.iso") else {
        eprintln!("skipped: genisoimage is not installed");
        return;
    };
    assert!(read_all(&path) == film);

    for (folder, expected) in [("VIDEO_TS", NoFilm::Dvd), ("casper", NoFilm::NotADisc)] {
        let root = dir.path().join(folder);
        fs::create_dir_all(root.join(folder)).unwrap();
        fs::write(root.join(folder).join("FILE.IFO"), b"x").unwrap();
        let path = make(&root, &format!("{folder}.iso")).unwrap();
        assert_eq!(film_of_image(&path).unwrap_err(), expected);
    }
}

#[test]
fn a_protected_disc_is_recognised_and_an_unprotected_one_with_leftovers_plays() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("disc");
    let mut film = packets(6_400);
    let bdmv = listed_disc(&root, &[("00055", &film), ("00009", &packets(32))]);
    // Programs that remove the protection can leave its folder behind.
    fs::create_dir(root.join("AACS")).unwrap();
    fs::write(root.join("AACS/Unit_Key_RO.inf"), [0; 64]).unwrap();
    let path = iso(dir.path(), "clear.iso", &udf(&root, BLU_RAY));
    assert!(read_all(&path) == film);

    scramble(&mut film);
    fs::write(bdmv.join("STREAM/00055.m2ts"), &film).unwrap();
    for (name, aacs) in [("aacs.iso", true), ("no_aacs.iso", false)] {
        if !aacs {
            fs::remove_dir_all(root.join("AACS")).unwrap();
        }
        let path = iso(dir.path(), name, &udf(&root, BLU_RAY));
        assert_eq!(film_of_image(&path).unwrap_err(), NoFilm::Protected);
        assert!(MediaReader::open(&path).is_err());
    }
}

#[test]
fn an_image_that_is_no_blu_ray_says_what_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let empty = dir.path().join("empty");
    fs::create_dir_all(empty.join("VIDEO_TS")).unwrap();
    let dvd = udf(&empty, LAYOUTS[2]);
    fs::rename(empty.join("VIDEO_TS"), empty.join("données")).unwrap();
    let data = udf(&empty, BLU_RAY);
    let cases: [(&str, Vec<u8>, NoFilm); 6] = [
        ("dvd.iso", iso9660(&["VIDEO_TS"]), NoFilm::Dvd),
        ("dvd_udf.iso", dvd, NoFilm::Dvd),
        ("linux.iso", iso9660(&["CASPER"]), NoFilm::NotADisc),
        ("data.iso", data, NoFilm::NotADisc),
        ("text.iso", vec![b'x'; 100_000], NoFilm::NotADisc),
        ("short.iso", vec![0; 10], NoFilm::NotADisc),
    ];
    for (name, data, expected) in cases {
        let path = iso(dir.path(), name, &data);
        assert_eq!(film_of_image(&path).unwrap_err(), expected, "{name}");
    }
    let missing = MediaReader::open(&dir.path().join("missing.iso")).unwrap_err();
    assert_eq!(missing.kind(), std::io::ErrorKind::NotFound);

    // A Blu-ray whose film is not there.
    let root = dir.path().join("disc");
    let bdmv = listed_disc(&root, &[]);
    fs::remove_file(bdmv.join("STREAM/00055.m2ts")).unwrap();
    let path = iso(dir.path(), "no_clip.iso", &udf(&root, BLU_RAY));
    assert_eq!(
        film_of_image(&path).unwrap_err(),
        NoFilm::NoTitle(NoTitle::Unreadable)
    );
}

/// The image at `path` is refused, whatever the reason; it takes neither long nor much memory.
fn refused(path: &Path, what: &str) {
    let started = std::time::Instant::now();
    assert!(
        matches!(
            film_of_image(path),
            Err(NoFilm::Unreadable { .. } | NoFilm::NoTitle(_))
        ),
        "{what}"
    );
    assert!(started.elapsed().as_secs() < 20, "{what}");
}

#[test]
fn a_damaged_or_crafted_image_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("disc");
    let film = packets(3_200);
    listed_disc(&root, &[("00055", &film), ("00009", &packets(32))]);
    let layout = Layout {
        extent_blocks: 1,
        ..BLU_RAY
    };
    let good = udf(&root, BLU_RAY);
    let path = iso(dir.path(), "good.iso", &good);
    assert!(read_all(&path) == film);

    // Cut short, as while it is copied.
    for blocks in [
        260,
        PARTITION,
        PARTITION + METADATA + 3,
        good.len() / BLOCK - 40,
    ] {
        let path = iso(
            dir.path(),
            &format!("cut{blocks}.iso"),
            &good[..blocks * BLOCK],
        );
        refused(&path, &format!("cut at {blocks}"));
    }

    // The entry of the film's file: the one whose size is the film's.
    let entry_of_film = |data: &[u8]| {
        (0..data.len())
            .step_by(BLOCK)
            .find(|at| {
                data[*at..*at + 2] == 266_u16.to_le_bytes()
                    && data[at + 56..at + 64] == (film.len() as u64).to_le_bytes()
            })
            .unwrap()
    };
    let crafted = |name: &str, source: &[u8], change: &dyn Fn(&mut [u8])| {
        let mut data = source.to_vec();
        let at = entry_of_film(&data);
        let block = &mut data[at..at + BLOCK];
        change(block);
        let location = usize::try_from(u32::from_le_bytes(block[12..16].try_into().unwrap()));
        tag(block, 266, location.unwrap(), 3, BLOCK);
        refused(&iso(dir.path(), name, &data), name);
    };
    crafted("far.iso", &good, &|b| b[220..224].fill(0xFF));
    crafted("partition.iso", &good, &|b| b[224..226].fill(9));
    crafted("hole.iso", &good, &|b| b[219] |= 0x40);
    crafted("huge.iso", &good, &|b| b[56..64].fill(0xFF));
    crafted("descriptors.iso", &good, &|b| b[212..216].fill(0xFF));
    crafted("attributes.iso", &good, &|b| b[208..212].fill(0xFF));
    crafted("strategy.iso", &good, &|b| b[20] = 0);
    // The rest of the descriptors is in a block that sends back to itself.
    let mut looped = udf(&root, layout);
    let at = (0..looped.len())
        .step_by(BLOCK)
        .find(|at| looped[*at..*at + 2] == 258_u16.to_le_bytes())
        .unwrap();
    let place = looped[at + 12..at + 16].to_vec();
    let block = &mut looped[at..at + BLOCK];
    block[20..24].copy_from_slice(&16_u32.to_le_bytes());
    block[24..40].fill(0);
    block[24..28].copy_from_slice(&(3_u32 << 30 | 2048).to_le_bytes());
    block[28..32].copy_from_slice(&place);
    block[32] = 1;
    let location = u32::from_le_bytes(place.try_into().unwrap());
    tag(block, 258, usize::try_from(location).unwrap(), 3, 40);
    refused(&iso(dir.path(), "loop.iso", &looped), "loop");
}

#[test]
fn no_changed_byte_of_the_file_system_makes_the_reader_panic() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("disc");
    listed_disc(&root, &[("00055", &packets(64))]);
    let good = udf(&root, BLU_RAY);
    let mut at = 16 * BLOCK;
    let mut n = 0_u8;
    let path = dir.path().join("changed.iso");
    while at < good.len() {
        let mut data = good.clone();
        n = n.wrapping_add(1);
        data[at] ^= n | 1;
        // The checksum of the block is made right again, so that the change is read.
        let block = at / BLOCK * BLOCK;
        let sum = (0..16)
            .filter(|i| *i != 4)
            .fold(0_u8, |sum, i| sum.wrapping_add(data[block + i]));
        data[block + 4] = sum;
        fs::write(&path, &data).unwrap();
        if let Ok(film) = film_of_image(&path) {
            assert!(film.size() <= 2 * data.len() as u64);
            let _ = MediaReader::open(&path).map(|r| r.take(1 << 20).read_to_end(&mut Vec::new()));
        }
        // Every byte of what the image starts with would take minutes.
        at += if at % BLOCK > 512 { 499 } else { 7 };
        if good[at / BLOCK * BLOCK..]
            .iter()
            .take(BLOCK)
            .all(|b| *b == 0)
        {
            at = (at / BLOCK + 1) * BLOCK;
        }
    }
}
