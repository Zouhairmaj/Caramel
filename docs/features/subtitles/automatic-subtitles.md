---
name: Automatic subtitles
category: subtitles
audience: user
status: beta
verified: tests
since: 0.6.0-beta.1
tickets: [CAR-169]
docs: https://caramel.video/docs/libraries#subtitle-files
depends_on: [subtitle-download]
related: [external-subtitles, zero-telemetry]
platforms: [web app, server]
---

# Automatic subtitles

## In one line

When a new film or episode has no subtitles in the owner's languages, Caramel finds them online and saves them next to the video. Off by default.

## What it does

An admin turns on **Settings › Subtitles & Audio › Online subtitles › Add missing subtitles automatically** and checks one to five languages (the browser's language at first). From then on, each film or episode added to a library is looked at as soon as its details are known: for every chosen language that has no subtitle, inside the video or next to it, Caramel asks OpenSubtitles.com and SubDL and saves the best file as `<film>.<language>.<service>.srt`, as if an admin had picked it in the player ([Subtitle download](subtitle-download.md)).

Titles that were there before the option was turned on are left alone. A subtitle saved this way, then deleted by the owner, does not come back.

## How it works

1. `GET` and `PUT /api/v1/settings/auto-subtitles` (`{enabled, languages}`, admins only) read and save the choice in `<data_dir>/.auto_subtitles`, with the moment it was turned on. Changing the languages keeps that moment; turning it off then on again starts from now.
2. A background pass runs when a library's enrichment ends, when the setting changes, at start-up, and every 6 hours. It takes the files first seen since that moment, newest first, and leaves out those the enrichment has not been over yet: without a TMDB id a lookup would be wasted. A forced subtitle does not count as having the language. `fre`, `fra` and `fr` are one language, and so are `pt` and `pt-br`.
3. The best file is one made for this exact video (same hash), then one without descriptions for the hard of hearing, then the most downloaded. Files that translate only the foreign-language parts are never picked. At most one download is tried per service.
4. When a service says its daily limit is reached, for a download or a search, it is left alone for 6 hours from that answer; a title that got nothing only because of the limit keeps its turn. Meanwhile the other service is asked alone, and a title it has nothing for is tried again a day or more later, without that lookup counting as one of the four of the next point. With both services at their limit the pass stops.
5. A lookup that finds nothing or fails is noted in the `auto_subtitle_lookups` table and tried again after 1, 3, then 7 days, then no more: four lookups in all. A file removed from the library meanwhile is skipped. Three failures in one pass (no network, for example) end it.
6. Nothing is downloaded for a folder Caramel cannot write in: before each download it makes and removes an empty `.caramel-….part` file, which the library watcher ignores. Each lookup waits its turn with the other background work, held while memory is short and slowed down while a film is playing.

What is sent is what a manual search sends: the TMDB id (plus season and episode numbers) and the language to both services, the file's hash to OpenSubtitles, and the owner's OpenSubtitles account when there is one.

## Where in the code

- `crates/caramel-server/src/auto_subtitles.rs`: the setting, the pass (`AutoSubtitles::run_pass`) and the choice of a file (`picks`).
- `crates/caramel-server/src/routes/online_subtitles.rs`: search and save, shared with the player.
- `crates/caramel-db/src/auto_subtitles.rs`, `crates/caramel-db/migrations/0024_auto_subtitle_lookups.sql`: what was already looked for.
- `web/src/components/OnlineSubtitlesCard.tsx`: the card in Settings.
- Tests: `crates/caramel-server/tests/online_subtitles.rs` (`a_new_file_gets_the_subtitles_it_lacks_once`, `a_title_only_one_service_was_asked_for_is_not_given_up`).

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

- SubDL allows 2,000 requests a day for Caramel's key, shared by every Caramel server, and 300 downloads a day per address.
- The card shows only on a server that has a key for at least one of the two services: one built into the binary (release builds), or its own in the environment (`CARAMEL_OPENSUBTITLES_API_KEY`, `CARAMEL_SUBDL_API_KEY`). A build made without the keys (a fork, or one made at home) shows it once one of these is set.
- A title TMDB does not know is looked for only within a day of an enrichment (the "nothing found" is kept in memory for 24 hours), so its later lookups can come later than said above.
- Automatic and manual downloads share the same daily limits (OpenSubtitles: 5 a day per address, 10 with a free account), so a large batch of new titles takes days.
- A film with sound in one of the languages still gets subtitles in it.
- A subtitle inside the video with no language written is not recognized, so a second one may be added.
- Two versions of one film are looked at separately.
- A library removed and added again counts as new. So does a file renamed or moved: it is looked for again, even when its subtitle had been deleted.
- A subtitle deleted by the owner that Caramel had not added on its own (downloaded in the player, or put there by hand) leaves the title without one: the next pass may add one.

## Verified

Automated tests against fake services: off by default, members refused, only new files, a language already there, a forced subtitle ignored, a deleted subtitle that stays away, a spent daily limit, a title not given up while a service is at its limit (downloads or searches), a file removed during a pass, a film without its details yet, a failed lookup tried again the next day. The card was checked in a browser with a 256-character username and five long language names from 320 to 1440 px wide. Not tried against the real services or on a device.

## Links

- Depends on: [Subtitle download](../subtitles/subtitle-download.md)
- Related: [Subtitle files next to the film](../subtitles/external-subtitles.md), [Zero telemetry](../accounts-security/zero-telemetry.md)
