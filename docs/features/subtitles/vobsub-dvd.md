---
name: DVD subtitles (VobSub)
category: subtitles
audience: user
status: beta
verified: tests
since: 0.6.0-beta.1
tickets: [CAR-170, CAR-377, CAR-386]
docs: https://caramel.video/docs/formats
depends_on: [subtitle-engine]
related: [pgs-ass-styled, external-subtitles, embedded-text-subtitles]
platforms: [web app]
---

# DVD subtitles (VobSub)

## In one line

The web player shows the DVD picture subtitles (VobSub) of an MKV, drawn over the film without converting it.

## What it does

A DVD rip keeps its subtitles as pictures (`S_VOBSUB` tracks in an MKV made by MakeMKV or mkvmerge). Before 0.6.0-beta.1 they were listed but could not be shown. Picking one in the Audio & Subtitles panel now draws it over the picture, at its place on the DVD frame, with its own colours. The film is not converted for it.

## How it works

- `crates/caramel-streamer/src/vobsub.rs` decodes one subpicture unit (SPU) per MKV block: control sequences (start, stop, the four palette entries and their transparency, the picture's area, the two field offsets) and the 2-bit run-length picture, its two video fields interleaved again. The 16 colours and the picture size come from the track's `CodecPrivate` (the `.idx` header: `size:` and `palette:` lines). zlib-compressed tracks (mkvmerge's default) are inflated by the MKV reader.
- Every count and offset is checked against the packet; a picture larger than 1920×1080 is refused. Its time and size are read from the control sequences before its pixels, so pictures outside the requested window are never decoded and one request decodes at most 64 Mpx, like PGS.
- `read_bitmap_subtitle_cues` (`crates/caramel-streamer/src/subtitles.rs`) reads the packets of the window (one minute before it, one minute after) and turns each into a PNG cue with the same shape as a PGS cue. A picture goes at its stop time, or when a later command makes it fully transparent, else at its block duration; in every case it goes when the next packet starts, and it lasts one minute at most. A picture that fades in or out is drawn at its most solid, with the colours it has then.
- The route is the one PGS uses, `GET /api/v1/media/{id}/subtitles/{track_id}/pgs?start_ms&end_ms` (`crates/caramel-server/src/routes/subtitles.rs`); the web player draws the cues on its canvas in 2-minute windows (`web/src/components/GraphicSubtitles.tsx`, `subtitleRenderKind('vobsub')` is `pgs` in `web/src/lib/subtitleRender.ts`).
- Hardware: the decode is a few kilobytes of run-length data per line, on one CPU core in every install mode; the video chip has nothing to do here.

## Where in the code

- `crates/caramel-streamer/src/vobsub.rs`: SPU and `.idx` header decoding (entry points: `decode_spu`, `parse_idx_header`)
- `crates/caramel-streamer/src/subtitles.rs`: window reading and PNG cues (entry point: `read_bitmap_subtitle_cues`)
- `crates/caramel-server/src/routes/subtitles.rs`: `pgs_cues`
- `web/src/lib/subtitleRender.ts`, `web/src/components/GraphicSubtitles.tsx`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

- MKV only: DVD subtitles in an MP4 (`dvd_subtitle`) and `.idx`/`.sub` files next to the film are not shown.
- Colour changes inside one subpicture (the SPU `CHG_COLCON` command, used for karaoke) are skipped: the base colours stay.
- A window (2 minutes in the web player) decodes at most 64 Mpx of subtitle pictures, about 32 full-screen Full HD ones; past that, its remaining pictures are not shown and the player is not told. Ordinary dialogue stays far below (about 160 pictures filling the whole DVD frame).
- Jellyfin apps read these tracks themselves.

## Verified

Automated tests only: unit tests in `crates/caramel-streamer/src/vobsub.rs` and `crates/caramel-streamer/src/subtitles.rs` (including a test that packets outside the window or past the pixel budget are never decoded); `crates/caramel-streamer/tests/pgs_and_fonts.rs` decodes a VobSub track written by FFmpeg 6.1 and checks every pixel against the picture it was made from. Not tried on a real device.

## Links

- Depends on: [Subtitle extraction and cache](../engine/subtitle-engine.md)
- Related: [Blu-ray PGS and styled ASS subtitles](../subtitles/pgs-ass-styled.md), [Subtitle files next to the film](../subtitles/external-subtitles.md), [Subtitles inside the MKV, fast](../subtitles/embedded-text-subtitles.md)
