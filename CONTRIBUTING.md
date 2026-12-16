# Contributing to Caramel

Thanks for your interest in Caramel. This guide explains how the project is organised and what a pull request needs before it can be merged.

## Before you start

- **Bugs and ideas**: open an [issue](https://github.com/Zouhairmaj/caramel/issues/new/choose) first, using one of the forms. For anything larger than a small fix, wait for a reply before writing code, so your work fits the plan.
- **Security problems**: do not open a public issue. Follow [SECURITY.md](SECURITY.md).
- **Questions**: see [SUPPORT.md](SUPPORT.md).

## Branches

```text
task PR ──squash──▶ alpha ──▶ beta (pre-releases) ──▶ main (stable)
```

- Open your pull request against **`alpha`**. `beta` and `main` only receive promotions from `alpha`, done by the maintainer.
- Keep one topic per pull request. Small, focused PRs are reviewed faster.

## Set-up

- Rust 1.99 or later (stable).
- Node.js 24 and pnpm 10 for the web app (`web/`) and the website (`site/`).
- FFmpeg (`ffprobe`) for the differential tests of `crates/caramel-probe`.

```bash
git clone https://github.com/Zouhairmaj/caramel && cd caramel
cargo test --workspace
(cd web && pnpm install && pnpm typecheck && pnpm test)
```

The CI runs the Rust tests with [cargo-nextest](https://nexte.st) (`cargo nextest run --workspace`, then `cargo test --workspace --doc`). Plain `cargo test --workspace` runs the same tests, only slower.

The web UI is embedded in the binary. Without a `web/dist` build, a placeholder page is embedded, which is enough for the Rust tests.

## What a pull request needs

1. **Formatting and lints**: `cargo fmt --all` and `cargo clippy --workspace --all-targets -- -D warnings` pass. The lint rules are listed in [`CLAUDE.md` § 5](CLAUDE.md#5-rust-rules-lints): no `unwrap()` in production code, no `unsafe` (forbidden in every crate except the macOS menu bridge), and every `#[expect]`/`#[allow]` gives a `reason`.
2. **Tests**: new behaviour comes with tests. Any change to the MKV/MP4 parser (`crates/caramel-probe`) is checked by the differential tests against `ffprobe`.
3. **Web app**: `pnpm typecheck` and `pnpm test` pass in `web/`.
4. **Title**: [Conventional Commits](https://www.conventionalcommits.org/). `feat:`, `fix:` and `perf:` are only for changes a user can see, because they appear in the release notes. Tooling, CI, build and scripts use `ci:`, `build:`, `chore:`, `test:` or `docs:`.
5. **English**: code, comments, messages, docs, commits and PR text are written in English.
6. **Feature catalog**: a change that adds, changes or removes a feature of the app (what users see, or what runs inside it) also updates its row in [`docs/FEATURES.md`](docs/FEATURES.md) and its page in `docs/features/`. Tooling and CI are not app features.
7. **No telemetry**: the server never sends user data, logs or crash reports anywhere.

Every pull request gets an automatic review from CodeRabbit (rules in [`REVIEW.md`](REVIEW.md)) and a review from the maintainer.

## What `CAR-123` means

Commit messages, PR titles and code comments often mention references such as `CAR-123`. They are tickets in the maintainer's Linear workspace, where the roadmap is planned. You do not need access to it: the PR description always says what the change does and why. Public bug reports and ideas live in GitHub issues.

## Files for AI agents

`CLAUDE.md`, `AGENTS.md`, `REVIEW.md`, `.coderabbit.yaml` and `.claude/skills/` hold the rules followed by the AI agents and review bots that work on this repository. They stay at the root because those tools look for them there. They are also a good summary of the project's rules for humans.

## License

By contributing, you agree that your contribution is licensed under the [MIT License](LICENSE), like the rest of the project.
