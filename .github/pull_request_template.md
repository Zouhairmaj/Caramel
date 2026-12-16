## What and why

<!-- What this PR changes, for whom, and why. Link the issue if there is one (Closes #123). -->

## How it was tested

<!-- Commands run, files played, devices or players tried. -->

## Performance

<!-- Server start-up and RAM, from the "Performance budget" CI job summary (base vs this PR),
or "No server change". A regression needs a reason here and Zouhair's agreement (`perf-ok` label). -->

## Checklist

- [ ] The PR targets `alpha` and its title follows Conventional Commits (`feat`/`fix`/`perf` only for what users see).
- [ ] `cargo fmt`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass.
- [ ] If `web/` changed: `pnpm typecheck` and `pnpm test` pass.
- [ ] If `crates/caramel-probe` changed: differential tests against `ffprobe` pass.
- [ ] App feature added, changed or removed (user or internal): its row in `docs/FEATURES.md` and its page in `docs/features/` updated.
- [ ] The `Performance budget` CI job is green, or the regression is explained above.
- [ ] Everything is written in English.
