---
name: Subtitle extraction and cache
category: engine
audience: internal
status: stable
verified: tests
since: 0.2.0-beta.1
tickets: [CAR-334, CAR-340, CAR-373, CAR-170, CAR-379, CAR-375, CAR-377]
docs: 
depends_on: []
related: []
platforms: [server]
---

# Subtitle extraction and cache

## In one line

Extracts text, ASS, PGS, VobSub, DVB and teletext subtitles and the MKV's fonts (where they are kept in at most 1 MiB, each font checked again when served), reads external .srt/.vtt/.ass/.ssa files, and keeps whole tracks on disk.

## What it does

Behind every subtitle shown in the web player and the Jellyfin apps.

## How it works

`crates/caramel-streamer/src/subtitles.rs` (8-entry LRU in memory, `read_external_subtitle_cues` and `read_external_ass_script` for files next to the film, `read_bitmap_subtitle_cues` for PGS, VobSub (`crates/caramel-streamer/src/vobsub.rs`) and the DVB subtitles of a TS recording (`dvbsub.rs`), whose teletext goes through `read_text_subtitle_cues` (`teletext.rs`); `font_layout` remembers where the valid fonts of the last 8 files are, in at most 1 MiB, so a font request reads that font only; a file whose font names alone pass 1 MiB keeps only the positions of its fonts and reads the attachment names again, never the other fonts (CAR-373); a served font is checked again, signature then font tables, in case the file changed under the same size and date (CAR-340); remembered positions also hold a hash of the font's name, and a file that no longer matches is listed again (CAR-375)), routes in `crates/caramel-server/src/routes/subtitles.rs`; disk cache `<data_dir>/cache/subtitles` (256 MB max), its file names carry the source's date to the nanosecond, so a subtitle saved twice in one second is read again. Tests `crates/caramel-server/tests/embedded_subtitles.rs`, `external_subtitles.rs`, `subtitles_pgs_fonts.rs`.

## Where in the code

- `crates/caramel-streamer/src/subtitles.rs`
- `crates/caramel-streamer/src/vobsub.rs`
- `crates/caramel-streamer/src/dvbsub.rs`, `crates/caramel-streamer/src/teletext.rs`
- `crates/caramel-server/src/routes/subtitles.rs`
- Entry points: `read_text_subtitle_cues`, `read_external_subtitle_cues`, `read_external_ass_script`, `read_bitmap_subtitle_cues`
- Tests: `crates/caramel-streamer/tests/ts_subtitles.rs`, `crates/caramel-server/tests/embedded_subtitles.rs`, `crates/caramel-server/tests/external_subtitles.rs`, `crates/caramel-server/tests/subtitles_pgs_fonts.rs`

## Limits

See the user pages in Subtitles.

## Verified

Automated tests only: `crates/caramel-server/tests/embedded_subtitles.rs`, `crates/caramel-server/tests/external_subtitles.rs`, `crates/caramel-server/tests/subtitles_pgs_fonts.rs`; unit tests: `crates/caramel-streamer/src/subtitles.rs`, `crates/caramel-server/src/routes/subtitles.rs`. Not tried on a real device as part of this catalog.
