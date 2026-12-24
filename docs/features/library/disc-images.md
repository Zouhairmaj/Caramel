---
name: Blu-ray disc images (.iso)
category: library
audience: user
status: beta
verified: tests
since: 0.6.0-beta.2
tickets: [CAR-106]
docs: https://caramel.video/docs/libraries#name-your-files
depends_on: [blu-ray-folders, ts-m2ts-files, media-probe]
related: [library-folders, missing-folder-keeps-titles]
platforms: [web app, Jellyfin apps, server]
---

# Blu-ray disc images (.iso)

## In one line

The image of an unprotected Blu-ray (`.iso`) shows up as one film, named by its file, and plays without being mounted or unpacked.

## What it does

`Films/Dune (2021).iso` is "Dune", 2021, with the languages the disc gives its tracks. The film is chosen as in a [Blu-ray disc folder](blu-ray-folders.md), whether it is one stream file or cut over several. It plays like a `.m2ts` file: in the web player through the HLS remux, with its PGS subtitles, and in the Jellyfin apps as the film's own bytes, not the image's. Subtitle files next to the image are found by its name, as for any film.

What cannot be played is left out, and the scan says why:

- a Blu-ray that is still copy-protected (nothing is decrypted);
- a DVD (`VIDEO_TS`), which Caramel does not play yet;
- a Blu-ray image that is cut short or damaged, or whose film cannot be read.

Any other image (a Linux or Windows installer) is ignored without a message.

## How it works

`crates/caramel-probe/src/udf.rs` reads the file system of the image: UDF 2.50 and 2.60 with their metadata partition (Blu-ray), UDF 1.02 (DVD, and images made by `genisoimage`), and the names in the root folder of an ISO 9660 one. `disc_image.rs` looks at a few blocks to tell what the image is. For a Blu-ray, it hands the files of `BDMV` to the playlist choice of `bluray.rs`, the same code as for a folder, and gets a `DiscFilm` whose clips are lists of extents in the image. `DiscReader` reads it as one `.m2ts`; the probe, the remux, the subtitles and Direct Play by byte ranges use it as they use a film cut over several files. The path of the film in the library is the image's; its size is the film's.

A protected disc is told by its stream, at 8 places of the film: AACS leaves only the first 16 bytes of every 6,144 readable, so the packets after the first cannot be recognised. The `AACS` folder alone means nothing, since programs that remove the protection may leave it.

An image is an untrusted file. Every place it gives is checked against its size, extents must be whole blocks, a film cannot be larger than twice the image, and finding the film stops after 256 MiB read or 100,000 extents, which also ends loops between descriptors. The answer for the last 256 images is kept in memory (by path, size and date), because every byte range and every HLS piece opens the film again; read errors are not kept.

A title already read from an image stays, with its watch history, as long as the file is there, even if it can no longer be read (a copy going on, a failing disk). Symbolic links are not followed.

## Where in the code

- `crates/caramel-probe/src/udf.rs` (`Volumes`, `Udf`, `read_extents`): the file systems.
- `crates/caramel-probe/src/disc_image.rs` (`film_of_image`, `NoFilm`, `is_encrypted`): what the image is, its film, the images remembered.
- `crates/caramel-probe/src/bluray.rs` (`Disc`, `film_files`): the film of a disc, in a folder or in an image.
- `crates/caramel-probe/src/disc_film.rs` (`DiscFilm`, `DiscReader`, `MediaReader`): its bytes.
- `crates/caramel-scanner/src/scanner.rs` (`film_in_image`): the title, or the scan error.

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

- DVD images are recognised but not played: that needs a reader for MPEG program streams (`.vob`) and for the title tables (`.ifo`), which do not exist in Caramel.
- One film per image: a disc of episodes is taken for one film, and the other limits of [Blu-ray disc folders](blu-ray-folders.md) apply (no menus, chapters, editions or angles; some cut films are refused).
- Only a disc whose `BDMV` folder is at the root of the image is found.
- Images in other formats (`.img`, `.bin`/`.cue`, `.nrg`, `.mdf`), in several parts, or with a UDF virtual or sparable partition (packet-written discs) are not read.
- The number of videos shown before a folder is added counts every `.iso` file, film or not: no file is opened to count.
- No online subtitle search by file hash (the search by title works), and no seek preview pictures, as for `.m2ts` files.
- The protection check looks for AACS. It was tried with made-up streams only, not with a real protected disc.

## Verified

Automated tests only. No real disc image was tried, nor a Jellyfin app.

- `crates/caramel-probe/tests/disc_image.rs`, with images written by `tests/support/udf_image.rs` (UDF 2.50 with a metadata partition, with one or hundreds of extents per file; UDF 1.02): the film has the bytes, tracks and languages of the same disc in a folder, wherever the reading starts. FFmpeg's `bluray:` input (`libudfread`, `libbluray`) opens the same images and selects the same playlist; skipped where FFmpeg has no such input. An image written by `genisoimage` is read (skipped where it is not installed, as in the CI). Protected, DVD, installer, cut and crafted images; changed bytes all over the file system never cause a panic.
- `crates/caramel-scanner/tests/disc_image_scan.rs`: one film named by its file; a rescan changes nothing; a broken image keeps its title; errors for a DVD and a protected disc, none for an installer; a linked image is not followed.
- `crates/caramel-server/tests/ts_playback_e2e.rs`: every picture and the whole sound over HLS, byte ranges in Direct Play. `crates/caramel-streamer/tests/ts_subtitles.rs`: PGS subtitles at their time.

## Links

- Depends on: [Blu-ray disc folders](blu-ray-folders.md), [TS and M2TS files](ts-m2ts-files.md), [MKV, MP4 and TS reader (probe)](../engine/media-probe.md)
- Related: [Library folders and automatic rescan](library-folders.md), [An unplugged disk deletes nothing](missing-folder-keeps-titles.md)
