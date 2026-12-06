# Jellyfin compatibility test

Caramel announces itself to Jellyfin clients as Jellyfin `10.11.11`
(`JELLYFIN_COMPAT_VERSION`). This folder checks that claim against the real thing
instead of against anyone's memory of the API.

## What runs

`run.sh` (CI job "Jellyfin compatibility", also runnable locally with Docker):

1. generates a tiny library with ffmpeg: 2 movies, 1 show, 1 season, 3 episodes;
2. starts the official `jellyfin/jellyfin:10.11.11` image and a Caramel binary on those
   same folders (no internet metadata on either side);
3. runs `compare.mjs`, which sends the calls of `scenarios.json` to both servers.

For every call the test fails when:

- the HTTP status differs;
- one server answers JSON and the other does not;
- Caramel's JSON breaks the OpenAPI description served by that Jellyfin
  (`/api-docs/openapi.json`): unknown field, wrong type, bad id or date, unknown enum value;
- Jellyfin sends a field that Caramel does not, unless it is listed in `known-gaps.json`
  with its reason (and an entry that is no longer true must be removed);
- the items returned differ in number or type.

It also sends every operation of `client-calls.json` and a few made-up paths to
Caramel: none may answer with the web page or a 5xx.

The report goes to the job summary: calls compared, documented differences, and the
client operations Caramel does not implement (they answer a JSON `404`).

## Where the reference comes from

| Source | Status |
| :-- | :-- |
| Jellyfin 10.11.11 server (Docker image) and its own OpenAPI description | Verified on every CI run |
| `client-calls.json`: SDK calls found in the source of Swiftfin, Streamyfin, Findroid and jellyfin-web by `extract-client-calls.py` | Verified by reading their source (6 Dec 2026); hand-built URLs are not seen |
| Infuse | Closed source. Nothing here is known about its calls. Caramel's request log is the only way to see them |

`scenarios.json` is hand-written from those client calls: startup, browsing, playback.
The legacy `/Users/{userId}/…` routes and the `/emby` and `/mediabrowser` base paths are
not in the OpenAPI description, but the real server answers them, so they are compared too.

## Working on it

```sh
cargo build -p caramel-server
CARAMEL_BIN=target/debug/caramel tools/jellyfin-compat/run.sh --keep   # leaves both servers up
node tools/jellyfin-compat/compare.mjs                                 # run again after a rebuild
node tools/jellyfin-compat/compare.mjs --update-gaps                   # rewrite known-gaps.json
```

A new Jellyfin route in Caramel needs a line in `scenarios.json`. When Caramel moves to
another Jellyfin version, change `JELLYFIN_COMPAT_VERSION` and the image in `run.sh`
together: the test fails if they differ.
