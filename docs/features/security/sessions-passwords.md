---
name: Sessions and passwords
category: security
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

# Sessions and passwords

## In one line

Hashes passwords with Argon2 and signs session tokens and stream links with the server's own secret.

## What it does

Changing a password ends that account's other sessions. Stream links carry a signed, short-lived ticket instead of the session token.

## How it works

`hash_password`, `verify_password` in `crates/caramel-db/src/auth.rs`; `sign_session_token`, `issue_stream_ticket`, `require_session`, `load_or_create_secret` in `crates/caramel-server/src/auth.rs`; session epoch in `0004_user_session_epoch.sql`. Test `crates/caramel-server/tests/multi_user.rs`.

## Where in the code

- `crates/caramel-db/src/auth.rs`
- `crates/caramel-server/src/auth.rs`
- `crates/caramel-db/migrations/0004_user_session_epoch.sql`
- Entry points: `hash_password`, `verify_password`, `sign_session_token`, `issue_stream_ticket`, `require_session`, `load_or_create_secret`
- Tests: `crates/caramel-server/tests/multi_user.rs`

## Limits

The secret file is made readable by its owner only on macOS, Linux, NAS and Docker, not on Windows.

## Verified

Automated tests only: `crates/caramel-server/tests/multi_user.rs`; unit tests: `crates/caramel-server/src/auth.rs`. Not tried on a real device as part of this catalog.
