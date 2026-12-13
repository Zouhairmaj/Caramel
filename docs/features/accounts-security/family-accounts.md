---
name: Accounts for the family
category: accounts-security
audience: user
status: stable
verified: tests
since: 0.2.0-beta.1
tickets: [CAR-20]
docs: https://caramel.video/docs/accounts
depends_on: [sessions-passwords, per-account-preferences]
related: []
platforms: [web app, Jellyfin apps]
---

# Accounts for the family

## In one line

Admins add accounts in Settings › Users & Family; each person has their own progress, watched badges and languages.

## What it does

Roles Member and Admin; admins reset passwords; everyone can change their own password in Settings › Account. One colour per account for avatars since 0.4.0-beta.1.

## How it works

Secure local accounts (Argon2, login rate limiting, HMAC-SHA256 stream tickets)

## Where in the code

- `crates/caramel-server/src/routes/users.rs`
- `crates/caramel-server/src/auth.rs`
- `web/src/components/UsersPanel.tsx`
- `web/src/components/Avatar.tsx`

## Compared to Plex / Jellyfin

Free and without a cloud account (unlike Plex Pass / Plex Home)

## Limits

No parental controls or per-account library limits yet.

## Verified

Automated tests only: unit tests: `crates/caramel-server/src/routes/users.rs`, `crates/caramel-server/src/auth.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Sessions and passwords](../security/sessions-passwords.md), [Per-account preferences](../data/per-account-preferences.md)
