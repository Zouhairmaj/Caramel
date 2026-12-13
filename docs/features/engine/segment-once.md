---
name: Each HLS piece prepared once
category: engine
audience: internal
status: beta
verified: tests
since: 0.5.0-beta.2
tickets: [CAR-292]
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

Segment work is shared per session (`SegmentJobs`, `crates/caramel-streamer/src/remux/segment_jobs.rs`, used by `serve_hls_segment_session` in `hls.rs`): a request for a segment already being prepared waits for that work instead of starting a second copy; work nobody has waited for during 3 s stops (also before the audio conversion, the slow part on a NAS); the last 2 finished segments stay in memory for 30 s and are then freed. Seen on a DS223j on 12/12: a 4K Dolby Vision film with audio converted to Opus, Wholphin gave up on segments after about 8 s and asked again 2 to 5 times, each copy slowing the others down. Tests `remux::segment_jobs::tests` (a retry after 8 s joins the running work, abandoned work stops, at most 2 segments kept). Not measured on the NAS yet

## Where in the code

- `crates/caramel-streamer/src/remux/segment_jobs.rs`
- `crates/caramel-streamer/src/remux/hls.rs`
- Entry points: `SegmentJobs`, `serve_hls_segment_session`, `remux::segment_jobs::tests`

## Limits

Not measured on the NAS yet.

## Verified

Automated tests only: unit tests: `crates/caramel-streamer/src/remux/segment_jobs.rs`, `crates/caramel-streamer/src/remux/hls.rs`. Not tried on a real device as part of this catalog.

## Links

- Related: [Next 2 HLS pieces prepared ahead](../engine/segment-prefetch.md), [fMP4 and HLS writer](../engine/fmp4-hls-writer.md)
