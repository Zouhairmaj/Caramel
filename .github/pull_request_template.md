## What and why

<!-- What this PR changes, for whom, and why. Link the issue if there is one (Closes #123). -->

## How it was tested

<!-- Commands run, files played, devices or players tried. -->

## Checklist

- [ ] The PR targets `alpha` and its title follows Conventional Commits (`feat`/`fix`/`perf` only for what users see).
- [ ] `cargo fmt`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass.
- [ ] If `web/` changed: `pnpm typecheck` and `pnpm test` pass.
- [ ] If `crates/caramel-probe` changed: differential tests against `ffprobe` pass.
- [ ] New audio, video, subtitle or performance feature: `docs/FEATURES.md` updated.
- [ ] Everything is written in English.
