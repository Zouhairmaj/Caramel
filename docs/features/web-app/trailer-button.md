---
name: Trailer button
category: web-app
audience: user
status: beta
verified: tests
since: 0.5.0-beta.6
tickets: [CAR-312]
docs: /docs/libraries#trailers
depends_on: []
related: [title-menu-actions, title-pages]
platforms: [web app]
---

# Trailer button

## In one line

Watch a film's or a series' trailer from its page, in a small window, in your metadata language when TMDB has one.

## What it does

Film and series pages show a trailer button (clapperboard icon) when TMDB lists a YouTube trailer or teaser for the title. Pressing it opens the trailer in a 16:9 window over the page; Escape, the close button or a click outside closes it and stops the video. No button when there is no trailer: a title not matched on TMDB, TMDB turned off or unreachable, or no trailer listed. Episodes and seasons have no button.

## How it works

`GET /api/v1/media/{id}/trailer` asks TMDB's `/movie/{id}/videos` or `/tv/{id}/videos` the first time a title page asks for it (when the page opens, not during the scan, so no database change and no rescan; the YouTube player itself loads only on a click). It keeps YouTube trailers and teasers only and picks, in order: the metadata language, then English, then a video with no language set; a trailer before a teaser; an official video before a fan upload; the sharper one. The key is checked to hold only YouTube id characters. Answers are kept in memory for a day (10 minutes after a TMDB error), at most 2,048 titles. The web app plays the video from `youtube-nocookie.com`, loaded only when the button is pressed.

## Where in the code

- `crates/caramel-metadata/src/trailer.rs`
- `crates/caramel-metadata/src/tmdb.rs` (`get_trailer`)
- `crates/caramel-server/src/routes/trailer.rs`
- `web/src/components/TrailerModal.tsx`
- `web/src/lib/trailer.ts`
- `web/src/routes/MediaDetailPage.tsx`
- Tests: `crates/caramel-metadata/src/trailer.rs`, `crates/caramel-server/src/metadata_tmdb_tests.rs`, `web/src/lib/trailer.test.ts`, `web/src/api/client.test.ts`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

- Needs TMDB (on by default) and Internet access from the viewer's browser to YouTube: the video is not on your server.
- Series pages get the series' trailer; episodes and seasons have none.
- Trailer files kept next to the film (`Movie-trailer.mkv`, a `Trailers/` folder) are still skipped by the scanner and not offered.
- Jellyfin apps (Infuse, Swiftfin…) do not get the trailer yet: the Jellyfin API still answers `RemoteTrailers: []`.

## Verified

Automated tests only: the picking order (`crates/caramel-metadata/src/trailer.rs`), the route against a fake TMDB (film, series, episode, language, TMDB off, TMDB down, one request per title) in `crates/caramel-server/src/metadata_tmdb_tests.rs`, and the web client. Window checked in a headless browser on desktop and phone sizes with a stand-in player. Not tried on a real device yet.

## Links

- Related: [Title and episode menus: My List, collections, playlists, edit, share, delete](../web-app/title-menu-actions.md), [Film and series pages](../web-app/title-pages.md)
