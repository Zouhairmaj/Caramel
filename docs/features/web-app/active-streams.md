---
name: Active Streams (who is watching now)
category: web-app
audience: user
status: beta
verified: tests
since: 0.5.0-beta.5
tickets: [CAR-114, CAR-331, CAR-332, CAR-333, CAR-344]
docs: https://caramel.video/docs/accounts#active-streams
depends_on: [jellyfin-api-layer, rest-api]
related: []
platforms: [web app]
---

# Active Streams (who is watching now)

## In one line

Admins see every film playing right now, how it is sent, the subtitle track on screen and whether the server keeps up (what is sent, in Direct play), with Stop, a log and a graph per stream.

## What it does

Settings › Active Streams (admins only) lists every film playing in the web app or a Jellyfin app, refreshed every 2 seconds: who watches, on which device and player, over which network (local, Tailscale, Internet), and how it is sent (Direct play, Remux or Conversion). It shows the subtitle track on screen when the player says it (Jellyfin apps' playback reports; the web player's heartbeat sends the track it really draws, Off when a PGS track failed or the browser cannot draw the format), a Dolby Vision 7 film rewritten as 8.1 (in Direct play and in HLS, also when Caramel chooses it on its own), the seconds of film ready ahead and the preparation speed, which must stay above 1×; in Direct play, the film's average bitrate, what is sent now and how much was sent so far. Copy starts with a one-line summary of the session (before any bitrate is measured in Direct play it gives the bytes sent so far; in HLS it says nothing about stops to buffer until a buffer was measured). Logs shows what happened to that stream only, Graph draws the whole session with a Copy button (buffer and preparation speed, or the megabits per second sent in Direct play, where the player keeps its own buffer), and Stop ends the stream for 10 minutes with an optional message.

## How it works

One axum middleware in `crates/caramel-server/src/streams.rs` reads a note that each film answer carries (Direct Play, HLS playlist, init and segments of the Caramel and Jellyfin routes, Jellyfin progress reports, the web player's 5 s heartbeat) and counts the bytes sent; the streamer measures how long each HLS segment takes to prepare (`recent_preparations`). No timer runs at rest. Admin routes in `crates/caramel-server/src/routes/streams.rs`; the panel is `web/src/components/ActiveStreamsPanel.tsx` with `web/src/lib/activeStreams.ts`. End-to-end test `crates/caramel-server/tests/active_streams.rs`.

## Where in the code

- `crates/caramel-server/src/streams.rs`
- `crates/caramel-server/src/routes/streams.rs`
- `crates/caramel-server/src/jellyfin/playback.rs` (playback reports: position, subtitle track)
- `web/src/routes/PlayerPage.tsx` (web player heartbeat)
- `web/src/components/ActiveStreamsPanel.tsx`
- `web/src/lib/activeStreams.ts`
- Entry points: `recent_preparations`
- Tests: `crates/caramel-server/tests/active_streams.rs`

## Compared to Plex / Jellyfin

Plex and Jellyfin also show current sessions in their dashboard. Caramel adds the seconds of film ready ahead of the player and a session graph you can copy.

## Limits

Apps do not say whether they use Wi-Fi or Ethernet, nor their system: the page shows the network kind and guesses the system from the app or browser. Jellyfin apps show a playback error instead of the stop message. Everything is in memory only (2,000 log lines and up to 12 h of graph per stream, 64 streams, and 5 MiB of log and graph for all streams together, shared equally: with many long streams the oldest points and lines go first) and is gone 90 s after the last request. A paused stream counts as converting nothing and its buffer is not coloured. The lowest buffer of the graph turns red only after a stop to buffer.

## Verified

Automated tests only: `crates/caramel-server/tests/active_streams.rs`; unit tests: `crates/caramel-server/src/streams.rs`, `crates/caramel-server/src/routes/streams.rs`, `web/src/lib/activeStreams.test.ts`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Jellyfin-compatible API layer](../apis/jellyfin-api-layer.md), [Caramel REST API](../apis/rest-api.md)
