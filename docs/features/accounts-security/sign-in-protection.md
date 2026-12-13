---
name: Protected sign-in
category: accounts-security
audience: user
status: stable
verified: tests
since: 0.1.0-beta.1
tickets: []
docs: https://caramel.video/docs/remote-access
depends_on: [sessions-passwords, login-limiter, forged-request-guard]
related: []
platforms: [web app, Jellyfin apps]
---

# Protected sign-in

## In one line

Every page, API call and stream needs a signed-in account; passwords are hashed and repeated wrong passwords pause sign-in.

## What it does

Argon2 passwords, a login limit, signed stream links, and writes from another website refused (since 0.4.0-beta.7). Before the first account exists, setup only answers the local network.

## How it works

`crates/caramel-server/src/auth.rs`, `login_limit.rs`, `csrf.rs`, `routes/stream.rs`.

## Where in the code

- `crates/caramel-server/src/auth.rs`
- `crates/caramel-server/src/login_limit.rs`
- `crates/caramel-server/src/csrf.rs`
- `crates/caramel-server/src/routes/stream.rs`

## Compared to Plex / Jellyfin

Not compared yet.

## Limits

`SECURITY.md` lists the routes that answer before sign-in.

## Verified

Automated tests only: unit tests: `crates/caramel-server/src/auth.rs`, `crates/caramel-server/src/login_limit.rs`, `crates/caramel-server/src/csrf.rs`, `crates/caramel-server/src/routes/stream.rs`. Not tried on a real device as part of this catalog.

## Links

- Depends on: [Sessions and passwords](../security/sessions-passwords.md), [Sign-in limiter](../security/login-limiter.md), [Forged request guard](../security/forged-request-guard.md)
