# REVIEW.md — Caramel review checklist

Used by **CodeRabbit** (`.coderabbit.yaml`) and by the independent review agent before any merge into `alpha`. The local review runs the `spec-standards-review` skill (`.claude/skills/`): one pass on the written rules, one on the Linear ticket, posted on the PR as `Relu: <sha>`.

## 1. Performance & resource budget
- No RAM regression at rest (target **< 30 MB**) and no needless allocations in the hot streaming (`crates/streamer`) or parsing (`crates/probe`) loops.
- No `ffprobe` call added to the scan paths (`crates/probe` / `crates/scanner`).
- Zero `unsafe` (`unsafe_code = "forbid"` across the workspace).

## 2. Security & privacy
- Zero telemetry, zero unrequested network call in the server.
- File paths checked against directory traversal (*path traversal*) before any `Direct Play` or subtitle extraction.
- Clean local authentication (`Argon2`), no secret logged or exposed.

## 3. Quality & process
- The diff answers exactly the task (no out-of-scope changes).
- Relevant tests added/run (and differential tests against `ffprobe` if `crates/probe` is touched).
- Consistent Conventional Commit PR title (`feat`/`fix`/`perf` reserved for what the user sees).
- Everything an outside person can see (code, comments, messages, docs, commit and PR text) is in English (`CLAUDE.md` §0).
