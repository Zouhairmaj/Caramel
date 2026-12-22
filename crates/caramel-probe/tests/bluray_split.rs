//! A Blu-ray film cut over several stream files is read as one (`CAR-380`). `ffprobe` reads
//! the joined bytes to check their times.

#[path = "support/bluray_disc.rs"]
mod disc;

use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::process::Command;

use caramel_core::TrackKind;
use caramel_probe::bluray::{NoTitle, main_title};
use caramel_probe::disc_film::{MediaReader, NotJoined, media_stat};
use caramel_probe::probe_file;
use disc::{CLOCK, Item, SPLIT_CLIPS, SPLIT_STREAMS, Stream, split_film, write_disc};

/// Times (90 kHz) of the packets of a stream of `file`, in file order.
fn ffprobe_times(file: &Path, stream: &str, field: &str) -> Vec<i64> {
    let output = Command::new("ffprobe")
        .args(["-v", "error", "-select_streams", stream])
        .args(["-show_entries", &format!("packet={field}")])
        .args(["-of", "csv=p=0"])
        .arg(file)
        .output()
        .expect("ffprobe must be installed for tests");
    assert!(output.stderr.is_empty(), "{output:?}");
    String::from_utf8_lossy(&output.stdout)
        .split_whitespace()
        .map(|t| t.trim_matches(',').parse().unwrap())
        .collect()
}

#[test]
fn the_clips_of_a_split_film_are_read_as_one_file() {
    let dir = tempfile::tempdir().unwrap();
    let bdmv = split_film(&dir.path().join("Split (2020)"));
    let title = main_title(&bdmv).unwrap();
    assert_eq!(title.path, bdmv.join("PLAYLIST").join("00800.mpls"));
    assert!((title.seconds - 12.0).abs() < 0.001);

    let mut reader = MediaReader::open(&title.path).unwrap();
    let mut whole = Vec::new();
    reader.read_to_end(&mut whole).unwrap();
    let sizes: u64 = SPLIT_CLIPS
        .iter()
        .map(|(clip, ..)| {
            let path = bdmv.join("STREAM").join(format!("{clip}.m2ts"));
            fs::metadata(path).unwrap().len()
        })
        .sum();
    assert_eq!(whole.len() as u64, sizes);
    assert_eq!(reader.size().unwrap(), sizes);

    // Every picture, 1/24 s apart, across the two joins; the decoding order only goes forward.
    let joined = dir.path().join("joined.m2ts");
    fs::write(&joined, &whole).unwrap();
    let mut shown = ffprobe_times(&joined, "v:0", "pts");
    shown.sort_unstable();
    assert_eq!(shown.len(), 12 * 24);
    for pair in shown.windows(2) {
        // The playlist clock is half as fine as the packets'.
        assert!((pair[1] - pair[0] - 3_750).abs() <= 1, "{pair:?}");
    }
    let decoded = ffprobe_times(&joined, "v:0", "dts");
    assert!(decoded.windows(2).all(|p| p[0] < p[1]), "{decoded:?}");

    // The bytes at an offset do not depend on where the reading starts.
    for at in [1, 191, 192, 65_473, sizes / 3 + 7, sizes / 2, sizes - 5] {
        reader.seek(SeekFrom::Start(at)).unwrap();
        let mut part = vec![0; 1_000];
        let mut got = 0;
        while got < part.len() {
            let n = reader.read(&mut part[got..]).unwrap();
            if n == 0 {
                break;
            }
            got += n;
        }
        let from = usize::try_from(at).unwrap();
        assert_eq!(part[..got], whole[from..(from + 1_000).min(whole.len())]);
    }

    let probe = probe_file(&title.path).unwrap();
    assert_eq!(probe.container, "m2ts");
    let seconds = probe.duration_seconds.unwrap();
    assert!((seconds - 12.0).abs() < 0.1, "{seconds}");
    let audio: Vec<_> = probe
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Audio)
        .map(|t| t.language.as_deref())
        .collect();
    assert_eq!(audio, [Some("eng"), Some("fra")]);
}

#[test]
fn subtitles_that_start_in_a_later_clip_are_listed() {
    let dir = tempfile::tempdir().unwrap();
    let bdmv = split_film(dir.path());
    let path = bdmv.join("PLAYLIST/00800.mpls");
    let data = fs::read(&path).unwrap();
    let items = caramel_probe::bluray::parse_playlist(&data).unwrap().items;
    let later: Vec<Stream<'_>> = [SPLIT_STREAMS, &[(0x1200, 0x90, "fra")]].concat();
    let items: Vec<Item<'_>> = items
        .iter()
        .enumerate()
        .map(|(n, i)| {
            let streams = if n == 0 { SPLIT_STREAMS } else { &later };
            (i.clip.as_str(), i.in_time, i.out_time, streams)
        })
        .collect();
    fs::write(&path, disc::playlist(&items)).unwrap();

    let tracks = probe_file(&main_title(&bdmv).unwrap().path).unwrap().tracks;
    assert_eq!(tracks.len(), 4);
    let subtitle = &tracks[3];
    assert_eq!(subtitle.kind, TrackKind::Subtitle);
    assert_eq!(
        (
            subtitle.stream_index,
            subtitle.codec.as_str(),
            subtitle.language.as_deref()
        ),
        (3, "pgs", Some("fra"))
    );
}

#[test]
fn a_playlist_that_changes_changes_the_date_of_the_film() {
    let dir = tempfile::tempdir().unwrap();
    let bdmv = split_film(dir.path());
    let path = bdmv.join("PLAYLIST/00800.mpls");
    let (size, before) = media_stat(&path).unwrap();
    let later = before.unwrap() + std::time::Duration::from_secs(60);
    let file = fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(later).unwrap();
    assert_eq!(media_stat(&path).unwrap(), (size, Some(later)));

    fs::remove_file(bdmv.join("STREAM/00012.m2ts")).unwrap();
    let missing = media_stat(&path).unwrap_err();
    assert_eq!(missing.kind(), std::io::ErrorKind::NotFound);
}

#[cfg(unix)]
#[test]
fn a_linked_stream_or_clip_information_file_is_not_followed() {
    for (folder, file) in [("STREAM", "00012.m2ts"), ("CLIPINF", "00012.clpi")] {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let bdmv = split_film(dir.path());
        let inside = bdmv.join(folder).join(file);
        fs::rename(&inside, outside.path().join(file)).unwrap();
        std::os::unix::fs::symlink(outside.path().join(file), &inside).unwrap();
        let Err(NoTitle::Split { why, .. }) = main_title(&bdmv) else {
            panic!("a linked file in {folder} is not read");
        };
        assert_eq!(why, NotJoined::MissingClip);
    }
}

/// Why the film of a disc with one playlist of `items` is not joined, `None` when it is.
fn refusal(items: &[Item<'_>], with_file: bool) -> Option<NotJoined> {
    let dir = tempfile::tempdir().unwrap();
    let packet = [0x47; 192];
    let streams: Vec<(&str, &[u8])> = items.iter().map(|i| (i.0, &packet[..])).collect();
    // Written with whole clips first, so that the clip information has their real length.
    let whole: Vec<Item<'_>> = items.iter().map(|i| (i.0, 0, CLOCK * 100, i.3)).collect();
    let bdmv = write_disc(dir.path(), &[("00001.mpls", &whole)], &streams);
    fs::write(bdmv.join("PLAYLIST/00001.mpls"), disc::playlist(items)).unwrap();
    if !with_file {
        fs::remove_file(bdmv.join("STREAM").join(format!("{}.m2ts", items[1].0))).unwrap();
    }
    match main_title(&bdmv) {
        Ok(title) => {
            assert!(title.joined.is_some());
            None
        }
        Err(NoTitle::Split { why, .. }) => Some(why),
        Err(other) => panic!("{other:?}"),
    }
}

#[test]
fn clips_that_cannot_be_joined_are_reported() {
    let full = CLOCK * 100;
    let other: &[Stream<'_>] = &[(0x1011, 0x24, ""), (0x1100, 0x81, "eng")];
    let part = |clip, from, to| -> Item<'static> { (clip, from, to, SPLIT_STREAMS) };
    let whole = |clip| part(clip, 0, full);

    assert_eq!(refusal(&[whole("00001"), whole("00002")], true), None);
    assert_eq!(
        refusal(&[whole("00001"), whole("00002")], false),
        Some(NotJoined::MissingClip)
    );
    // The first clip stops 20 s before its end.
    assert_eq!(
        refusal(&[part("00001", 0, CLOCK * 80), whole("00002")], true),
        Some(NotJoined::PartOfClip)
    );
    // The film may start and stop a little inside its first and last clips.
    let edges = [part("00001", CLOCK * 2, full), part("00002", 0, CLOCK * 95)];
    assert_eq!(refusal(&edges, true), None);
    // A clip with another picture in the middle of the film.
    let mixed = [whole("00001"), ("00002", 0, full, other), whole("00003")];
    assert_eq!(refusal(&mixed, true), Some(NotJoined::OtherStreams));
    // The last ten minutes of a two-hour film lack a commentary track: not a logo.
    let long = |clip, minutes, streams| (clip, 0, CLOCK * 60 * minutes, streams);
    let two_hours = [
        long("00001", 55, SPLIT_STREAMS),
        long("00002", 55, SPLIT_STREAMS),
        long("00003", 10, &SPLIT_STREAMS[..2]),
    ];
    assert_eq!(refusal(&two_hours, true), Some(NotJoined::OtherStreams));
    let two_hours = [two_hours[2], two_hours[0], two_hours[1]];
    assert_eq!(refusal(&two_hours, true), Some(NotJoined::OtherStreams));
}

/// A film of 110 + 10 minutes: the last ten are not dropped because the first clip holds 90 %.
#[test]
fn the_end_of_a_film_in_a_second_clip_is_kept() {
    let packet = [0x47; 192];
    let minutes = |clip, n, streams| (clip, 0, CLOCK * 60 * n, streams);
    let title = |items: &[Item<'_>]| {
        let dir = tempfile::tempdir().unwrap();
        let streams: Vec<(&str, &[u8])> = items.iter().map(|i| (i.0, &packet[..])).collect();
        let bdmv = write_disc(dir.path(), &[("00800.mpls", items)], &streams);
        let title = main_title(&bdmv).unwrap();
        let clips = title.joined.as_ref().map(|f| f.clip_count());
        (clips, title.incomplete)
    };
    let film = minutes("00001", 110, SPLIT_STREAMS);
    let end = minutes("00002", 10, SPLIT_STREAMS);
    assert_eq!(title(&[film, end]), (Some(2), None));
    // A minute or less is a logo.
    let logo = minutes("00002", 1, SPLIT_STREAMS);
    assert_eq!(title(&[logo, film]), (None, None));
    // It cannot be joined: the first clip plays as before, and the scan says so.
    let other = minutes("00002", 10, &SPLIT_STREAMS[..2]);
    let refused = Some(NotJoined::OtherStreams);
    assert_eq!(title(&[film, other]), (None, refused));
    // A logo with other tracks on each side: nothing is missing.
    let (a, b) = (
        minutes("00002", 1, &SPLIT_STREAMS[..1]),
        minutes("00003", 1, &SPLIT_STREAMS[..1]),
    );
    assert_eq!(title(&[a, film, b]), (None, None));
    // Not even when nothing says how long the film's clip is: it has nothing to be joined to.
    let dir = tempfile::tempdir().unwrap();
    let bdmv = write_disc(
        dir.path(),
        &[("00800.mpls", &[a, film, b])],
        &[("00001", &packet[..])],
    );
    std::fs::remove_file(bdmv.join("CLIPINF").join("00001.clpi")).unwrap();
    assert_eq!(main_title(&bdmv).unwrap().incomplete, None);
}

#[test]
fn a_logo_with_other_streams_is_left_out_of_the_film() {
    let dir = tempfile::tempdir().unwrap();
    let packet = [0x47; 192];
    let logo: &[Stream<'_>] = &[(0x1011, 0x24, "")];
    let items = [
        ("00001", 0, CLOCK * 5, logo),
        ("00002", 0, CLOCK * 100, SPLIT_STREAMS),
        ("00003", 0, CLOCK * 90, SPLIT_STREAMS),
    ];
    let streams: Vec<(&str, &[u8])> = items.iter().map(|i| (i.0, &packet[..])).collect();
    let bdmv = write_disc(dir.path(), &[("00800.mpls", &items)], &streams);
    let film = main_title(&bdmv).unwrap().joined.unwrap();
    assert_eq!(film.clip_count(), 2);
    assert_eq!(film.first_clip(), Some(&*bdmv.join("STREAM/00002.m2ts")));
}
