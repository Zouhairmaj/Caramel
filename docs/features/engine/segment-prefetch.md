---
name: Next 2 HLS pieces prepared ahead
category: engine
audience: internal
status: beta
verified: tests
since: 0.5.0-beta.3
tickets: [CAR-296]
docs: 
depends_on: []
related: [segment-once, fmp4-hls-writer]
platforms: [web app, Jellyfin apps]
---

# Next 2 HLS pieces prepared ahead

## In one line

While the player downloads one piece, the server prepares the next two, so a slow NAS no longer adds its time to the network's.

## What it does

A seek stops the pieces nobody needs any more. Not used for a fallback video conversion, which keeps its one-at-a-time turn.

## How it works

After serving a segment, `serve_hls_segment_session` (`crates/caramel-streamer/src/remux/hls.rs`) asks `SegmentJobs::prefetch` (`segment_jobs.rs`) for the next `PREFETCH_AHEAD` = 2 segments, prepared one after the other (n + 1 first, so the next one is never slowed by the one after); the prefetch holds only a weak reference to its session; a request for a segment being prefetched joins that work; a prefetch the player no longer needs (after a seek) stops; finished segments stay 30 s (at most 3). Not for a fallback video conversion, which keeps its one-at-a-time turn. Seen on a DS223j on 13/12 with a 4K remux over Wi-Fi: preparing a segment took 2.5 to 9 s and the TV then needed about 4.5 s to download its 37 MB, one after the other, so the film paused every 5 to 6 s. Tests `remux::segment_jobs::tests` (a prefetched segment is served without new work, segments ahead start one after the other, a seek stops the old prefetch, the window moves by one) and `tests/hls_prefetch.rs` (a dropped session is freed). Not measured on the NAS yet

## Where in the code

- `crates/caramel-streamer/src/remux/hls.rs`
- `crates/caramel-streamer/src/remux/segment_jobs.rs`
- Entry points: `serve_hls_segment_session`, `SegmentJobs::prefetch`, `remux::segment_jobs::tests`
- Tests: `crates/caramel-streamer/tests/hls_prefetch.rs`

## Limits

Not measured on the NAS yet. The TV's Wi-Fi can still be the limit for a 4K remux.

## Verified

Automated tests only: `crates/caramel-streamer/tests/hls_prefetch.rs`; unit tests: `crates/caramel-streamer/src/remux/hls.rs`, `crates/caramel-streamer/src/remux/segment_jobs.rs`. Not tried on a real device as part of this catalog.

## Links

- Related: [Each HLS piece prepared once](../engine/segment-once.md), [fMP4 and HLS writer](../engine/fmp4-hls-writer.md)
