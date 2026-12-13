---
name: Range streaming with read-ahead
category: engine
audience: internal
status: stable
verified: tests
since: 0.1.0-beta.1
tickets: []
docs: 
depends_on: []
related: []
platforms: [server]
---

# Range streaming with read-ahead

## In one line

Serves a file by byte ranges inside its library folder, with a bounded read-ahead buffer and no needless copies.

## What it does

Every Direct Play and download goes through it.

## How it works

`stream_media_file_in_library` in `crates/caramel-streamer/src/stream.rs` (read-ahead `ReadAheadStream`, size set by `CARAMEL_STREAM_READAHEAD_BYTES`), range parsing in `range.rs`, headers in `headers.rs`.

## Where in the code

- `crates/caramel-streamer/src/stream.rs`
- `crates/caramel-streamer/src/range.rs`
- `crates/caramel-streamer/src/headers.rs`
- Entry points: `stream_media_file_in_library`, `ReadAheadStream`
- Environment: `CARAMEL_STREAM_READAHEAD_BYTES`

## Limits

None known.

## Verified

Automated tests only: unit tests: `crates/caramel-streamer/src/stream.rs`, `crates/caramel-streamer/src/range.rs`, `crates/caramel-streamer/src/headers.rs`. Not tried on a real device as part of this catalog.
