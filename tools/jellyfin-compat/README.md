# Jellyfin compatibility test

Caramel announces itself to Jellyfin clients as Jellyfin `12.4.0`
(`JELLYFIN_COMPAT_VERSION`). This folder checks that claim against the real thing
instead of against anyone's memory of the API.

## What runs

`run.sh` (CI job "Jellyfin compatibility", also runnable locally with Docker):

1. generates a tiny library with ffmpeg: 2 movies, 1 show, 1 season, 3 episodes;
2. starts the official `jellyfin/jellyfin:12.4` image and a Caramel binary on those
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
| Jellyfin 12.4 server (Docker image) and its own OpenAPI description | Verified on every CI run |
| `client-calls.json`: SDK calls found in the source of Swiftfin, Streamyfin, Findroid and jellyfin-web by `extract-client-calls.py` | Verified by reading their source (7 Dec 2026, against the 12.4 description); hand-built URLs are not seen |
| Infuse | Closed source. Nothing here is known about its calls. Caramel's request log is the only way to see them |

`scenarios.json` is hand-written from those client calls: startup, browsing, playback.
The legacy `/Users/{userId}/…` routes are not in the OpenAPI description, but the real
server answers them, so they are compared too. A route the server still answers but no
longer describes (deprecated in Jellyfin 12: `/MusicGenres`, `/Artists/InstantMix`…)
carries `notInSpec`: it is compared with the server's answer, not with the description.
A call that must deliver something (the subtitle files) carries `expectOk`: both servers
must answer 2xx, so two matching 404s fail instead of passing as the same answer.

## Jellyfin 12 and older apps

Jellyfin 12 dropped what Caramel keeps on purpose, so apps made for Jellyfin 10.11
(Infuse included) keep working. Each is a documented difference (`caramelStatus`):

- the `/emby` and `/mediabrowser` base paths (404 in Jellyfin 12);
- `GET /Items/{id}/CriticReviews` (removed);
- signing calls with `X-Emby-Token`, `X-Emby-Authorization`, `X-MediaBrowser-Token` or
  `?api_key=` (refused by default since 12.0). `run.sh` and `compare.mjs` therefore sign
  with `Authorization: MediaBrowser Token="…"`, which both servers accept.

Clients read the announced version: Streamyfin, for one, turns on the collections of an
item, the language filters and the "original language" audio choice from 12 on. Announce
a newer version only once what it switches on is in place and compared here.

One exception, known: Caramel does not keep the user's audio and subtitle language
preferences (`POST /Users/Configuration` is accepted and ignored), whatever the version.
Picking "original language" in Streamyfin therefore changes nothing, like picking any
language: the file's default track plays. `IsOriginal` is always `false`, as on a
Jellyfin without metadata.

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
