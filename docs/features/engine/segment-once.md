---
name: Each HLS piece prepared once
category: engine
audience: internal
status: beta
verified: tests
since: 0.5.0-beta.2
tickets: [CAR-292, CAR-341, CAR-356]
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

Segment work is shared per session (`SegmentJobs`, `crates/caramel-streamer/src/remux/segment_jobs.rs`, used by `serve_hls_segment_session` in `hls.rs`): a request for a segment already being prepared waits for that work instead of starting a second copy; work nobody has waited for during 3 s stops (also before the audio conversion, the slow part on a NAS); a segment that finished after its player gave up stays in memory until the retry takes it (30 s at most, or until its session leaves the cache); a segment handed to the request that waited for it is not kept (`CAR-356`: before, the last 3 stayed 30 s per player, most of the memory of a busy server). The session cache (`SessionCache`, `crates/caramel-server/src/state.rs`) keeps every session asked for in the last 60 s, up to 32, and only 4 idle ones: before `CAR-341` it kept 4 whatever their use, so a fifth player made every segment request open its session again and prepare segments ahead for nothing, and the memory climbed by gigabytes (7.6 GB for 8 players of a 12 Mbit/s film on a musl build, 130 MB after the fix). Seen on a DS223j on 12/12: a 4K Dolby Vision film with audio converted to Opus, Wholphin gave up on segments after about 8 s and asked again 2 to 5 times, each copy slowing the others down. Tests `remux::segment_jobs::tests` (a retry after 8 s joins the running work, abandoned work stops, a segment finished after the player gave up waits for the retry, a segment handed over is not kept, an untaken one goes after 30 s, a dropped session frees its segments) and `state::session_cache_tests`. Not measured on the NAS yet

## Where in the code

- `crates/caramel-streamer/src/remux/segment_jobs.rs`
- `crates/caramel-streamer/src/remux/hls.rs`
- `crates/caramel-server/src/state.rs`
- Entry points: `SegmentJobs`, `serve_hls_segment_session`, `SessionCache`, `remux::segment_jobs::tests`

## Limits

Not measured on the NAS yet. A short rewind in the Jellyfin TV apps and Wholphin (ExoPlayer keeps no back buffer) asks again for a segment already played, which is prepared again: 2.5 to 9 s for a 4K segment on a DS223j. The web app (hls.js keeps its back buffer) is not affected. To check on the TV at the beta.8. A player that asks again for a segment it already received in full (a download cut off half way) makes the server prepare it again. Each session in use keeps at most 2 segments nobody took yet: about 80 MB for one 4K player.

## Verified

Automated tests only: unit tests: `crates/caramel-streamer/src/remux/segment_jobs.rs`, `crates/caramel-streamer/src/remux/hls.rs`, `crates/caramel-server/src/state.rs`. Not tried on a real device as part of this catalog.

## Links

- Related: [Next HLS piece prepared ahead](../engine/segment-prefetch.md), [fMP4 and HLS writer](../engine/fmp4-hls-writer.md)
