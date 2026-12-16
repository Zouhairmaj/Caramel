---
name: Playback preference switches
category: web-app
audience: user
status: beta
verified: tests
since: 0.5.0-beta.8
tickets: [CAR-313, CAR-353]
docs: https://caramel.video/docs/accounts#playback-settings
depends_on: [player]
related: [skip-intro]
platforms: [web app]
---

# Playback preference switches

## In one line

Each account chooses how a film starts in the web app: original or own language, automatic subtitles, Direct Play or conversion.

## What it does

Settings › Playback and Settings › Subtitles & Audio keep three switches per account, on every browser it signs in from:

- **Prefer original audio language**: a film starts on a track in its original language (TMDB) when the file has one; off, on a track in the browser's language. Without a match, the file's default track plays, as before.
- **Enable subtitles automatically**: when the sound is in another language than the browser's, subtitles in the browser's language turn on; when it is in the browser's language, only forced subtitles (foreign lines). Off, only forced subtitles in the sound's language show, and none (Off) when that language is unknown. On, with the sound's language unknown (`und`) or no full track in the browser's language: the file's default subtitle track.
- **Prefer Direct Play whenever supported**: off, the web player asks the server's H.264 conversion for every film the server can convert; a film it cannot convert still plays as it is.

The player's Audio & Subtitles panel now lists **Off** first, so subtitles can always be turned off. A track picked there wins, and a series keeps the tracks last picked in it (CAR-111): when only its sound is remembered, the subtitles are chosen again for that sound. An address that names tracks wins over both. The player waits for the account's switches before it picks the tracks, so a slow reload does not start with the defaults.

## How it works

Three columns on `users` (migration `0020_user_playback_preferences.sql`), saved by `PATCH /api/v1/users/me` (only the switches it names, in one SQL `UPDATE`, so two changes at once both stay) and returned by `/auth/me`. After a failed save the web app reads the session again instead of putting back an older copy. The original language of movies and series comes from TMDB's `original_language` (column `media_items.original_language`, migration `0021`), sent as `originalLanguage` by `GET /api/v1/media/{id}`; titles enriched before it was stored get it at the next scan (one TMDB request per title, once; a title TMDB no longer knows is stored without one and the others go on). The web player picks the starting tracks in `web/src/lib/trackDefaults.ts`, comparing ISO 639 codes through `Intl.getCanonicalLocales` (`fre`, `fra`, `fr` are all French).

## Where in the code

- `web/src/lib/trackDefaults.ts`
- `web/src/routes/PlayerPage.tsx`, `web/src/routes/SettingsPage.tsx`
- `web/src/api/queries.ts` (`useUpdatePlaybackPreferences`)
- `crates/caramel-server/src/routes/users.rs` (`update_me`)
- `crates/caramel-server/src/metadata.rs` (`backfill_original_languages`)
- Tests: `web/src/lib/trackDefaults.test.ts`, `web/src/api/playbackPreferences.test.ts`, `crates/caramel-db/tests/database_integration.rs`, `crates/caramel-metadata/tests/metadata_integration.rs`

## Compared to Plex / Jellyfin

Plex and Jellyfin ask for a preferred audio and subtitle language per account. Caramel uses the browser's language and the film's original language instead, with two switches.

## Limits

Web app only: Infuse and Jellyfin apps keep their own settings. The viewer's language is the browser's first language, not a choice in Caramel. A commentary track is recognised by its title only. A title not matched on TMDB has no original language.

## Verified

Automated tests only (track choice, saving, TMDB field, backfill listing). Not tried in a browser against a real library yet.

## Links

- Depends on: [Web player](../web-app/player.md)
- Related: [Skip Intro, Recap, Credits and Preview](../web-app/skip-intro.md)
