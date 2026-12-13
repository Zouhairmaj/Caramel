---
name: Skip Intro, Recap, Credits and Preview
category: web-app
audience: user
status: stable
verified: tests
since: 0.2.0-beta.8
tickets: [CAR-26]
docs: 
depends_on: [intro-detection]
related: [playback-preference-switches]
platforms: [web app, Jellyfin apps]
---

# Skip Intro, Recap, Credits and Preview

## In one line

Buttons to skip the intro, recap, credits or preview, from the file's chapter names, with no audio analysis.

## What it does

Also in Jellyfin apps that read media segments (Swiftfin, Jellyfin web). An "Auto skip intros" switch in Settings › Playback skips without a click; TheIntroDB can fill in when an admin turns it on.

## How it works

Titled MKV chapters read from the headers (`crates/caramel-probe/src/mkv.rs`, differential test `ffprobe -show_chapters`), French/English title recognition (`crates/caramel-core/src/segments.rs`), free TheIntroDB complement that can be turned off (`crates/caramel-metadata/src/introdb.rs`), per-file SQLite cache (`0011_media_segments.sql`, `crates/caramel-server/src/skip_segments.rs`), `GET /api/v1/media/{id}/segments` + Jellyfin `/MediaSegments/{id}`

## Where in the code

- `crates/caramel-probe/src/mkv.rs`
- `crates/caramel-core/src/segments.rs`
- `crates/caramel-metadata/src/introdb.rs`
- `crates/caramel-db/migrations/0011_media_segments.sql`
- `crates/caramel-server/src/skip_segments.rs`

## Compared to Plex / Jellyfin

Jellyfin needs a plugin: the official Chapter Segments Provider for chapters, or Intro Skipper, which decodes the audio of the whole series (hours on an ARM NAS); here built in, 0 % CPU, with the button also in Jellyfin 10.10+ apps that read `MediaSegments` (Swiftfin, Jellyfin web)

## Limits

Needs titled chapters in the file, or TheIntroDB (off by default). The auto-skip choice is kept in this browser only.

## Verified

Automated tests only: unit tests: `crates/caramel-probe/src/mkv.rs`, `crates/caramel-core/src/segments.rs`, `crates/caramel-metadata/src/introdb.rs`, `crates/caramel-server/src/skip_segments.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Intro and credits detection](../background-jobs/intro-detection.md)
- Related: [Playback preference switches](../web-app/playback-preference-switches.md)
