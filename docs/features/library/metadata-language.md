---
name: Details in your language
category: library
audience: user
status: stable
verified: tests
since: 0.4.0-beta.3
tickets: [CAR-231]
docs: 
depends_on: [metadata-enrichment, per-account-preferences]
related: [metadata-nfo-tmdb, tmdb-switch-and-key, tmdb-rating]
platforms: [web app, Jellyfin apps]
---

# Details in your language

## In one line

Titles, summaries and taglines from TMDB come in the language picked in Settings › Metadata.

## What it does

Ten languages are offered (English, French, Spanish, German, Italian, Portuguese ×2, Dutch, Japanese, Arabic).

## How it works

Language list in `web/src/routes/SettingsPage.tsx`, TMDB requests in `crates/caramel-metadata/src/tmdb.rs`.

## Where in the code

- `web/src/routes/SettingsPage.tsx`
- `crates/caramel-metadata/src/tmdb.rs`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

Changing the language refreshes details in the background, not at once.

## Verified

Automated tests only: unit tests: `crates/caramel-metadata/src/tmdb.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Details and artwork fetching](../background-jobs/metadata-enrichment.md), [Per-account preferences](../data/per-account-preferences.md)
- Related: [Posters and details from .nfo files and TMDB](../library/metadata-nfo-tmdb.md), [TMDB switch and own TMDB key](../library/tmdb-switch-and-key.md), [TMDB rating in stars](../library/tmdb-rating.md)
