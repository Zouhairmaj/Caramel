# REVIEW.md — Caramel review checklist

Used by **CodeRabbit** (`.coderabbit.yaml`) and by the independent review agent before any merge into `alpha`. The local review uses the `spec-standards-review` skill (`.claude/skills/`).

## 1. Performance & resource budget
- No RAM regression at rest (target **< 50 MB**, measured by the `Performance budget` CI job; a `perf-ok` label needs Zouhair's agreement in the PR body) and no needless allocations in the hot streaming (`crates/streamer`) or parsing (`crates/probe`) loops.
- No `ffprobe` call added to the scan paths (`crates/probe` / `crates/scanner`).
- Heavy work (decoding, encoding, scanning, image work) uses the hardware of every install mode: video chip with a software fallback, all CPU cores (`CLAUDE.md` §4). An install mode left on software without a follow-up ticket named in the PR body is a finding.
- Zero `unsafe` (`unsafe_code = "forbid"` in every crate). The two exceptions are `crates/caramel-macos-menu`, the FFI bridge to the Swift menu (`unsafe_code = "deny"`, allowed once in `src/lib.rs`), and `crates/caramel-hwcodec`, the bridge to the video chips (`unsafe_code = "deny"`, allowed in its `videotoolbox`, `nvenc`, `mediafoundation` and `memory` modules): every `unsafe` block there has a `// SAFETY:` comment.

## 2. Security & privacy
- Zero telemetry, zero unrequested network call in the server.
- File paths checked against directory traversal (*path traversal*) before any `Direct Play` or subtitle extraction.
- Clean local authentication (`Argon2`), no secret logged or exposed.

## 3. Quality & process
- The diff answers exactly the task (no out-of-scope changes).
- Relevant tests added/run (and differential tests against `ffprobe` if `crates/probe` is touched).
- The PR body's `Skills:` line names every skill that `CLAUDE.md` §3, rule 11 requires for this change; a missing one is a finding.
- Consistent Conventional Commit PR title (`feat`/`fix`/`perf` reserved for what the user sees).
- Everything an outside person can see (code, comments, messages, docs, commit and PR text) is in English (`CLAUDE.md` §0).
- A PR that adds, changes or removes a feature of the app updates its row in `docs/FEATURES.md` and its page in `docs/features/` in the same PR (`CLAUDE.md` §3, rule 10; `feature-catalog` skill): status, verified level, *Where in the code* paths that exist, limits. A missing or stale entry is a finding.
