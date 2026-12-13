---
name: Direct Play of the original file
category: playback
audience: user
status: stable
verified: tests
since: 0.1.0-beta.1
tickets: []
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

Pure zero-copy HTTP Range streaming with HMAC-SHA256 signed tickets (`crates/caramel-server/src/routes/stream.rs`, `crates/caramel-streamer/src/stream.rs`)

## Where in the code

- `crates/caramel-server/src/routes/stream.rs`
- `crates/caramel-streamer/src/stream.rs`

## Compared to Plex / Jellyfin

Raw, untouched bitstream on Infuse, Kodi, Android TV / Shield and Wholphin

## Limits

A browser cannot open most MKV files: they go through the HLS remux instead. Dolby Vision Profile 7 is the one case where Direct Play changes bytes (see its own page).

## Verified

Automated tests only: unit tests: `crates/caramel-server/src/routes/stream.rs`, `crates/caramel-streamer/src/stream.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Range streaming with read-ahead](../engine/range-streaming.md), [Sessions and passwords](../security/sessions-passwords.md), [Safe file paths](../security/path-containment.md)
