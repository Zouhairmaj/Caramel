---
name: Blurred previews while posters load
category: tv-and-phone-apps
audience: user
status: beta
verified: tests
since: 0.5.0-beta.8
tickets: [CAR-343]
docs: 
depends_on: [jellyfin-api, background-images]
related: [jellyfin-api-layer]
platforms: [Jellyfin apps]
---

# Blurred previews while posters load

## In one line

Jellyfin apps show a blurred version of each poster and backdrop while the real picture loads, instead of an empty box.

## What it does

Each item Caramel sends to a Jellyfin app carries the BlurHash of its pictures in `ImageBlurHashes`, as Jellyfin does: a text of about 30 characters that the app turns into a soft blur of the picture's colours. Apps that read it draw that blur at once and replace it with the poster when it arrives. Posters, backdrops and episode images get one, and so do the series poster and backdrop shown on a season or an episode. Title logos do not.

Nothing to set: the hashes are computed in the background after each library scan, and kept.

## How it works

- After each metadata enrichment (and once at start-up), a background pass lists the artwork cache and hashes every poster, backdrop and episode image that is new or whose file changed since its last hash (modification time). Each picture is decoded, shrunk to 32 px and hashed with the `blurhash` crate: 4 colour waves across and 3 down for a landscape picture, 3 by 4 for a portrait one. The pass waits its turn behind the memory guard (`load_guard::METADATA`) like the other image work.
- Hashes are saved in the `artwork_blurhashes` table (migration `0019`), keyed by file name, and loaded into memory at start-up, so building a list of items reads no file and asks SQLite nothing more. Hashes of files that left the cache are forgotten.
- `build_item` puts each hash under the picture's type and tag: `{"Primary": {"<tag>": "<hash>"}, "Backdrop": {…}}`. An episode's own image is sent under `Primary` and `Thumb`, like its tags.
- Memory: about 100 bytes per picture (key, hash and map overhead), so about 1 MB for 10,000 pictures. Time: one decode of the cached JPEG (600 px poster, 1280 px backdrop) per picture, once.

## Where in the code

- `crates/caramel-server/src/blurhash.rs`: background pass and in-memory map (entry points: `BlurHashes::refresh`, `spawn`, `request_refresh`)
- `crates/caramel-metadata/src/cache.rs`: `blurhash_of_image`
- `crates/caramel-db/src/artwork.rs` and `crates/caramel-db/migrations/0019_artwork_blurhashes.sql`: saved hashes
- `crates/caramel-server/src/jellyfin/dto.rs`: `add_blur_hashes`, called from `build_item`
- Tests: `crates/caramel-server/tests/jellyfin_compat.rs` (`hashed_pictures_come_with_their_blurhash_like_in_jellyfin`), unit tests in `blurhash.rs`, `cache.rs` and `artwork.rs`

## Limits

- A picture gets its hash a little after it is cached (after the library scan finishes): until then the app shows its usual placeholder.
- Only items of the Jellyfin API carry hashes; the web app does not use them yet.
- Logos and people photos get none.
- The first pass after the upgrade hashes every cached picture once; on a small NAS with thousands of titles this takes a few minutes in the background.
- Not tried in a real Jellyfin app yet.

## Compared to Plex / Jellyfin

Jellyfin computes BlurHashes for its images and sends them in the same `ImageBlurHashes` field. Plex: not compared yet.

## Verified

Automated tests only: `crates/caramel-server/tests/jellyfin_compat.rs` (`hashed_pictures_come_with_their_blurhash_like_in_jellyfin`), unit tests in `crates/caramel-server/src/blurhash.rs`, `crates/caramel-metadata/src/cache.rs` and `crates/caramel-db/src/artwork.rs`. Not tried in a real Jellyfin app.
