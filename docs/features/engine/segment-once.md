---
name: Each HLS piece prepared once
category: engine
audience: internal
status: beta
verified: tests
since: 0.5.0-beta.2
tickets: [CAR-292, CAR-341]
docs: 
depends_on: []
related: [segment-prefetch, fmp4-hls-writer]
platforms: [web app, Jellyfin apps]
---

# Each HLS piece prepared once

## In one line

When a player asks again for a piece still being prepared, Caramel finishes it once and sends it to both requests.

## What it does

Seen on a DS223j: a TV app gave up on slow 4K pieces after 8 s and asked again up to 5 times, each copy slowing the others. Now a NAS that falls behind catches up instead of slowing down further.

## How it works

Segment work is shared per session (`SegmentJobs`, `crates/caramel-streamer/src/remux/segment_jobs.rs`, used by `serve_hls_segment_session` in `hls.rs`): a request for a segment already being prepared waits for that work instead of starting a second copy; work nobody has waited for during 3 s stops (also before the audio conversion, the slow part on a NAS); the last 2 finished segments stay in memory for 30 s and are then freed, or at once when their session leaves the cache. The session cache (`SessionCache`, `crates/caramel-server/src/state.rs`) keeps every session asked for in the last 60 s, up to 32, and only 4 idle ones: before `CAR-341` it kept 4 whatever their use, so a fifth player made every segment request open its session again and prepare 2 segments ahead for nothing, and the memory climbed by gigabytes (7.6 GB for 8 players of a 12 Mbit/s film on a musl build, 130 MB after the fix). Seen on a DS223j on 12/12: a 4K Dolby Vision film with audio converted to Opus, Wholphin gave up on segments after about 8 s and asked again 2 to 5 times, each copy slowing the others down. Tests `remux::segment_jobs::tests` (a retry after 8 s joins the running work, abandoned work stops, at most 2 segments kept, a dropped session frees its segments) and `state::session_cache_tests`. Not measured on the NAS yet

## Where in the code

- `crates/caramel-streamer/src/remux/segment_jobs.rs`
- `crates/caramel-streamer/src/remux/hls.rs`
- `crates/caramel-server/src/state.rs`
- Entry points: `SegmentJobs`, `serve_hls_segment_session`, `SessionCache`, `remux::segment_jobs::tests`

## Limits

Not measured on the NAS yet. Each session in use keeps up to 3 finished segments: about 120 MB for one 4K player, more with several.

## Verified

Automated tests only: unit tests: `crates/caramel-streamer/src/remux/segment_jobs.rs`, `crates/caramel-streamer/src/remux/hls.rs`, `crates/caramel-server/src/state.rs`. Not tried on a real device as part of this catalog.

## Links

- Related: [Next 2 HLS pieces prepared ahead](../engine/segment-prefetch.md), [fMP4 and HLS writer](../engine/fmp4-hls-writer.md)
