---
name: Direct Play of the original file
category: playback
audience: user
status: stable
verified: tests
since: 0.1.0-beta.1
tickets: [CAR-309]
docs: https://caramel.video/docs/formats
depends_on: [range-streaming, sessions-passwords, path-containment]
related: []
platforms: [web app, Jellyfin apps]
---

# Direct Play of the original file

## In one line

Devices that can read the file get it exactly as it is, with seeking, over signed links.

## What it does

When a player can open the file itself (Infuse, Kodi, Android TV, an MP4 in a browser), Caramel sends the original bytes as they are, by ranges, so seeking is instant and nothing is converted. Lossless sound (TrueHD Atmos, DTS-HD MA, DTS:X) stays untouched.

## How it works

Pure zero-copy HTTP Range streaming with HMAC-SHA256 signed tickets (`crates/caramel-server/src/routes/stream.rs`, `crates/caramel-streamer/src/stream.rs`).

Every range request (the start and each seek) first finds the file. The web app's `streamUrl` names the file the player gets (`/api/v1/stream/{file id}`), and a Jellyfin app names it with `MediaSourceId`: one SQL query (`Database::get_playback_target`) then reads the file, its title, its library root and whether a video track is Dolby Vision Profile 7. A title id (older links, apps without `MediaSourceId`) still works: Caramel picks the same version as the HLS endpoint and the media page (`preferred_playback_file`), in 3 queries, 4 with several versions (`CAR-309`). The path check that keeps the file inside its library runs on a blocking thread, not on the async workers. Measured in-process on a 4-core cloud machine: about 0.48 ms per range request, instead of 0.90 ms (web) and 0.74 ms (Jellyfin with `MediaSourceId`) before; small next to the time to the first frame.

## Where in the code

- `crates/caramel-server/src/routes/stream.rs` (`resolve_playback_target`, `serve_playback_target`)
- `crates/caramel-server/src/jellyfin/playback.rs` (`direct_play_target`, `/Videos/{id}/stream`, `/Items/{id}/Download`)
- `crates/caramel-server/src/dto.rs` (`streamUrl`)
- `crates/caramel-db/src/repo.rs` (`get_playback_target`)
- `crates/caramel-streamer/src/stream.rs`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

A browser cannot open most MKV files: they go through the HLS remux instead. Dolby Vision Profile 7 is the one case where Direct Play changes bytes (see its own page). An open web player keeps the file id it was given: if a rescan replaces that file, its next seek fails until the page is reloaded.

## Verified

Automated tests only: unit tests in `crates/caramel-server/src/routes/stream.rs` and `crates/caramel-streamer/src/stream.rs`; `crates/caramel-server/tests/dolby_vision_direct_play.rs` (the same bytes and `ETag` by file id, title id and both Jellyfin URLs; a two-version title sends the version its `streamUrl` names); `crates/caramel-server/tests/sql_query_budget.rs` (1 query by file id, at most 4 by title id). Not tried on a real device as part of this catalog.

## Links

- Depends on: [Range streaming with read-ahead](../engine/range-streaming.md), [Sessions and passwords](../security/sessions-passwords.md), [Safe file paths](../security/path-containment.md)
