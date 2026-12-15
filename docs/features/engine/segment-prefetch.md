---
name: Next HLS piece prepared ahead
category: engine
audience: internal
status: beta
verified: tests
since: 0.5.0-beta.3
tickets: [CAR-296, CAR-356]
docs: 
depends_on: []
related: [segment-once, fmp4-hls-writer]
platforms: [web app, Jellyfin apps]
---

# Next HLS piece prepared ahead

## In one line

While the player downloads one piece, the server prepares the next one, so a slow NAS no longer adds its time to the network's.

## What it does

A seek stops the pieces nobody needs any more. Not used for a fallback video conversion, which keeps its one-at-a-time turn.

## How it works

After serving a segment, `serve_hls_segment_session` (`crates/caramel-streamer/src/remux/hls.rs`) asks `SegmentJobs::prefetch` (`segment_jobs.rs`) for the next `PREFETCH_AHEAD` = 1 segment; the prefetch holds only a weak reference to its session; a request for a segment being prefetched joins that work; a prefetch the player no longer needs (after a seek) stops; a finished segment stays until the player takes it, 30 s at most, and is then forgotten. Until `CAR-356` it prepared 2 segments ahead and kept the last 3 for 30 s: on a test server with 8 players at once (cloud, 2 cores, musl build), one segment ahead and no copy of the segments already sent brought the peak of 8 players from 350 to 238 MB (391 to 279 MB with Opus audio), and of 4 players of a 60 Mbit/s 4K film from 745 to 427 MB; 8 players fetching 40 segments took the same time (median 1.15 s before, 1.09 s after; 8.67 and 8.15 s with Opus audio). Not for a fallback video conversion, which keeps its one-at-a-time turn. Seen on a DS223j on 13/12 with a 4K remux over Wi-Fi: preparing a segment took 2.5 to 9 s and the TV then needed about 4.5 s to download its 37 MB, one after the other, so the film paused every 5 to 6 s. Tests `remux::segment_jobs::tests` (a prefetched segment is served without new work and handed over once, one segment ahead and nothing past it, a seek stops the old prefetch, the window moves by one) and `tests/hls_prefetch.rs` (a dropped session is freed). Not measured on the NAS yet

## Where in the code

- `crates/caramel-streamer/src/remux/hls.rs`
- `crates/caramel-streamer/src/remux/segment_jobs.rs`
- Entry points: `serve_hls_segment_session`, `SegmentJobs::prefetch`, `remux::segment_jobs::tests`
- Tests: `crates/caramel-streamer/tests/hls_prefetch.rs`

## Limits

Not measured on the NAS yet. A short rewind in the Jellyfin TV apps and Wholphin (ExoPlayer keeps no back buffer) asks again for a segment already played, which is prepared again: 2.5 to 9 s for a 4K segment on a DS223j. The web app (hls.js keeps its back buffer) is not affected. To check on the TV at the beta.8. The TV's Wi-Fi can still be the limit for a 4K remux. With one segment ahead, a single segment much slower than the others (a cold disk) is no longer hidden by a second one prepared earlier.

## Verified

Automated tests only: `crates/caramel-streamer/tests/hls_prefetch.rs`; unit tests: `crates/caramel-streamer/src/remux/hls.rs`, `crates/caramel-streamer/src/remux/segment_jobs.rs`. Not tried on a real device as part of this catalog.

## Links

- Related: [Each HLS piece prepared once](../engine/segment-once.md), [fMP4 and HLS writer](../engine/fmp4-hls-writer.md)
