---
name: Dolby Vision Profile 7 → 8.1 in Direct Play
category: picture-hdr
audience: user
status: beta
verified: tests
since: 0.5.0-beta.1
tickets: [CAR-36]
docs: 
depends_on: [dolby-vision-toolkit, range-streaming]
related: [dolby-vision-7-to-8-hls, dolby-vision-auto-profile, dolby-vision-cleaner, dolby-vision-to-hdr10plus-samsung, hdr10plus-to-dolby-vision]
platforms: [Jellyfin apps]
---

# Dolby Vision Profile 7 → 8.1 in Direct Play

## In one line

Profile 7 films are served as Profile 8.1 in Direct Play too, at exactly the same file size, with seeking and every track intact.

## What it does

Each frame is rewritten in place while the file streams; the download route still sends the original file.

## How it works

Each video frame is rewritten in place while the file is streamed by byte ranges: enhancement layer dropped, RPU converted, freed bytes given to a filler NAL unit; laced blocks are converted frame by frame; a frame that cannot be converted loses its Dolby Vision data (plain HDR10 frame), so no Profile 7 data goes out under the 8.1 record; a `CRC-32` over rewritten bytes becomes a `Void` element; a range read gives the bytes of a whole read at the same place; the `dvcC` record becomes `dvvC` 8.1 (`crates/caramel-streamer/src/remux/dv_direct.rs`, `convert_p7_sample_same_size` in `dolby_vision.rs`, tests `tests/dolby_vision_direct_play.rs` in `caramel-streamer` and `caramel-server`). Seeking, every audio track and every subtitle keep working; `/Items/{id}/Download` still sends the original file

## Where in the code

- `crates/caramel-streamer/src/remux/dv_direct.rs`
- `crates/caramel-streamer/src/remux/dolby_vision.rs`
- Entry points: `convert_p7_sample_same_size`
- Tests: `crates/caramel-server/tests/dolby_vision_direct_play.rs`, `crates/caramel-streamer/tests/dolby_vision_direct_play.rs`

## Compared to Plex / Jellyfin

Plex/Jellyfin send the P7 file as it is in Direct Play: a TV or Apple TV can show a purple or green picture

## Limits

Checked frame by frame against FFmpeg, not on a real TV yet. Dolby Vision in MP4 files stays as it is.

## Verified

Automated tests only: `crates/caramel-server/tests/dolby_vision_direct_play.rs`, `crates/caramel-streamer/tests/dolby_vision_direct_play.rs`; unit tests: `crates/caramel-streamer/src/remux/dolby_vision.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Dolby Vision and HDR10+ metadata toolkit](../engine/dolby-vision-toolkit.md), [Range streaming with read-ahead](../engine/range-streaming.md)
- Related: [Dolby Vision Profile 7 → 8.1 over HLS](../picture-hdr/dolby-vision-7-to-8-hls.md), [Dolby Vision profile picked for each TV](../picture-hdr/dolby-vision-auto-profile.md), [Dolby Vision clean-up for older and HDR10 TVs](../picture-hdr/dolby-vision-cleaner.md), [Dolby Vision → HDR10+ for Samsung TVs](../picture-hdr/dolby-vision-to-hdr10plus-samsung.md), [HDR10+ → Dolby Vision 8.1](../picture-hdr/hdr10plus-to-dolby-vision.md)
