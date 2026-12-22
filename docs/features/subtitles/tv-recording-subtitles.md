---
name: Subtitles inside TV recordings and Blu-ray streams
category: subtitles
audience: user
status: beta
verified: tests
since: 0.6.0-beta.2
tickets: [CAR-379, CAR-386]
docs: https://caramel.video/docs/formats
depends_on: [subtitle-engine, ts-m2ts-files]
related: [vobsub-dvd, pgs-ass-styled]
platforms: [web app]
---

# Subtitles inside TV recordings and Blu-ray streams

## In one line

The web player shows the DVB, teletext and Blu-ray PGS subtitles stored in a `.ts` or `.m2ts` file.

## What it does

A TV recording often carries its own subtitles: pictures (DVB) or teletext pages. A Blu-ray stream carries PGS pictures. The web player used to leave them out of the Audio & Subtitles panel. They are now listed there with their language (each one when a stream carries several), and picking one shows it: DVB and PGS pictures are drawn over the film at their place and in their colours, teletext is shown as plain text like an `.srt`. The film is not converted for it.

## How it works

- A transport stream has no index, so every packet of the part of the film that is asked for is read: from 15 s before it, to know what is on screen when it starts, to 15 s after it, to know when its last line goes (`TsIndex::read_subtitle`). The web player asks for a few minutes at a time.
- The program tables say which pages of a DVB or teletext stream hold the subtitles (`SubtitlePages`). The first one (for teletext, the first page for hearing viewers) is the stream's own track; the other languages and the pages for the hard of hearing (titled "SDH") are more tracks, numbered from 5,000 (`MORE_SUBTITLES_STREAM_INDEX`) after every stream of the file, so the numbers other apps read stay right. At most 64 of these extra tracks are kept per file. When the page of the stream's own track names no language, the track takes the one of the stream's language descriptor; an extra track has only the language of its page.
- DVB (ETSI EN 300 743): `dvbsub.rs` keeps the regions, objects and colour tables of a page, in 2, 4 or 8 bits per pixel, and gives one PNG per region each time the page changes. A page goes when the next one comes, or at its timeout.
- Teletext (ETSI EN 300 706): `teletext.rs` keeps the text inside the boxes of the subtitle page, with the national Latin alphabets and the accents of the X/26 packets, and the Cyrillic (Serbian and Macedonian, Russian and Bulgarian, Ukrainian), Greek and Hebrew ones. A Hebrew row is sent as it shows on screen: it is put back in reading order, numbers and Latin words kept as they are (`reading_order`). The alphabet comes from the stream, else from the language of the track. Signs such as `<` and `&` are text, never tags.
- PGS: the display sets are cut out of the stream and go through the decoder MKV tracks use.
- Damaged data is left out: every length is checked against what was received, one page holds a bounded number of pixels, and one request does a bounded amount of work (pixels, object bytes and names looked up for DVB; pages put together for teletext).
- Hardware: one CPU core and the disk in every install mode; there is nothing here for the video chip.

## Where in the code

- `crates/caramel-streamer/src/remux/ts_reader.rs`: `TsIndex::read_subtitle`
- `crates/caramel-streamer/src/dvbsub.rs`, `crates/caramel-streamer/src/teletext.rs`
- `crates/caramel-streamer/src/subtitles.rs`: `read_text_subtitle_cues`, `read_bitmap_subtitle_cues`
- `crates/caramel-probe/src/ts.rs`: `SubtitlePages`
- `crates/caramel-server/src/dto.rs`: which subtitles of a recording are offered
- `web/src/lib/subtitleRender.ts`: `subtitleRenderKind`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

- On a slow disk or NAS the first subtitles of a high-bitrate `.m2ts` take a while: the player asks for up to four windows of two minutes around the current place, and each one reads two and a half minutes of the file.
- A picture sent once and shown for more than 15 s across the edge of a window can end early or be missing from the next window.
- Teletext: a page in Arabic shows nothing. A page that switches to a second alphabet in the middle of a row is read in the first one. Colours and places are dropped.
- DVB: objects sent as text or as compressed pixels are not shown (channels send run-length pixels).
- The text subtitles of a few Blu-rays (HDMV text) are not offered.
- A teletext stream that names no subtitle page is listed: the first page marked as subtitles is shown, or nothing when there is none.
- A recording scanned before these languages were read shows them once its file is scanned again after a change. Do not remove the library and add it back for this: that deletes the watch history of its titles.
- The Jellyfin apps read these subtitles from the file themselves, so Caramel lists one track per stream to them, not its other languages. A language remembered for a series is not applied there when an episode has it only as one of those.

## Verified

Automated tests only: `crates/caramel-streamer/tests/ts_subtitles.rs` (PGS copied to `.m2ts` by FFmpeg comes out at its times, whole across two windows; a DVB track written by FFmpeg has the pixels of its source; hand-made DVB pictures in 2, 4 and 8 bits have the colours FFmpeg's decoder shows; hand-made teletext pages in 13 national Latin alphabets and in Cyrillic, Greek and Hebrew read as FFmpeg's libzvbi reads them, when FFmpeg has it; a stream with two languages gives two tracks), unit tests in `dvbsub.rs` and `teletext.rs` (reading order of Hebrew, timeouts, repeated pages, damaged data, work limits, accents), `crates/caramel-server/tests/ts_playback_e2e.rs` (a scanned `.m2ts` offers and serves its DVB and PGS tracks). Not tried on a real TV recording, ZouNAS or a real device.

## Links

- Depends on: [Subtitle extraction and cache](../engine/subtitle-engine.md), [TS and M2TS files](../library/ts-m2ts-files.md)
- Related: [DVD subtitles (VobSub)](../subtitles/vobsub-dvd.md), [Blu-ray PGS and styled ASS subtitles](../subtitles/pgs-ass-styled.md)
