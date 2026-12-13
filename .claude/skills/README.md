# Development skills

Skills loaded by the agents that **develop Caramel** (Claude Code, subagents, worktrees). They are versioned here so that
every agent reads the same copy. `CLAUDE.md` always wins over them.

Each skill kept here is **required at a set moment**: see `CLAUDE.md` §3, rule 11. A new
skill comes with its row in that table.

## At a glance

| Skill | Comes from | Required when |
| --- | --- | --- |
| [`systematic-debugging`](#systematic-debugging) | Jesse Vincent, [obra/superpowers](https://github.com/obra/superpowers) | Looking for the cause of a bug or a failing test |
| [`test-driven-development`](#test-driven-development) | Jesse Vincent, [obra/superpowers](https://github.com/obra/superpowers) | Fixing a bug |
| [`verification-before-completion`](#verification-before-completion) | Jesse Vincent, [obra/superpowers](https://github.com/obra/superpowers) | Before opening a PR or saying the work is done |
| [`receiving-code-review`](#receiving-code-review) | Jesse Vincent, [obra/superpowers](https://github.com/obra/superpowers) | Handling CodeRabbit or review comments |
| [`spec-standards-review`](#spec-standards-review) | Matt Pocock, [mattpocock/skills](https://github.com/mattpocock/skills), adapted for Caramel | Before every merge into `alpha` (the local `Relu: <sha>` review) |
| [`pr`](#pr) | Matt Pocock, [mattpocock/skills](https://github.com/mattpocock/skills) | Writing a PR body |
| [`writing-for-agents`](#writing-for-agents) | Matt Pocock, [mattpocock/skills](https://github.com/mattpocock/skills) | Editing `CLAUDE.md`, `AGENTS.md`, `REVIEW.md` or a skill |
| [`rust-review`](#rust-review) | Morgan Linton, [morganlinton/BeautifulRust](https://github.com/morganlinton/BeautifulRust) | Before opening a PR that changes Rust code |
| [`break-ui`](#break-ui) | Emil Kowalski, [emilkowalski/skills](https://github.com/emilkowalski/skills) | Any visible change |
| [`review-animations`](#review-animations) | Emil Kowalski, [emilkowalski/skills](https://github.com/emilkowalski/skills) | Adding or changing an animation or transition |
| [`security-audit`](#security-audit) | Cloudflare, [cloudflare/security-audit-skill](https://github.com/cloudflare/security-audit-skill) | Touching accounts, sign-in, tokens, file paths or Internet access |
| [`feature-catalog`](#feature-catalog) | Zouhair Majzoub, Zouhairmaj/skills (private), adapted for Caramel | A PR that adds, changes or removes a feature of the app, or reviewing one |

The exact commit and license of each copy are in [Origin](#origin).

## The skills one by one

Each entry says what the skill does, why Caramel keeps it, and the moment it becomes required. Every `SKILL.md` starts
with a short **Caramel note** that points back to `CLAUDE.md`.

### Bugs and tests

#### `systematic-debugging`

- **Source:** [obra/superpowers](https://github.com/obra/superpowers/tree/22f0b463e7a5e579904dd6211a520321035526f7/skills/systematic-debugging) by Jesse Vincent (MIT).
- **What it does:** forbids proposing a fix before the root cause is found. Four phases: investigate (read the error,
  reproduce, check recent changes, trace the data back to where it goes wrong), compare with working code, test one
  hypothesis at a time, then fix. After three failed fixes it stops and questions the design.
- **Why Caramel keeps it:** most Caramel bugs sit far from where they show: a black screen in the player can come from
  an MKV header, a segment boundary or a codec setting. Guessing and patching the symptom wastes builds on a slow NAS.
  The skill also matches `CLAUDE.md` §3 rule 6 (stop after 3 failures on the same problem).
- **Required:** when looking for the cause of a bug or a failing test, before proposing a fix.
- **Extra files:** `root-cause-tracing.md`, `defense-in-depth.md`, `condition-based-waiting.md` (+ a TypeScript
  example) for flaky tests that wait on timers, and `find-polluter.sh` to find which test leaves state behind.

#### `test-driven-development`

- **Source:** [obra/superpowers](https://github.com/obra/superpowers/tree/22f0b463e7a5e579904dd6211a520321035526f7/skills/test-driven-development) by Jesse Vincent (MIT).
- **What it does:** red, green, refactor. Write the test, watch it fail for the right reason, write the smallest code
  that makes it pass, then clean up.
- **Why Caramel keeps it:** a test that never failed may not test anything. For a bug, the failing test proves the bug
  is understood, and it stays in the suite so the bug cannot come back silently in a later beta.
- **Required:** when fixing a bug: first a test that fails, then the fix.
- **Extra file:** `writing-good-tests.md` (what makes a test useful, which mocks to avoid).

#### `verification-before-completion`

- **Source:** [obra/superpowers](https://github.com/obra/superpowers/tree/22f0b463e7a5e579904dd6211a520321035526f7/skills/verification-before-completion) by Jesse Vincent (MIT).
- **What it does:** no "done", "fixed" or "tests pass" without running the command that proves it, in the same turn,
  and reading its output.
- **Why Caramel keeps it:** agents report to a person who is often away. A wrong "it works" costs a beta. This skill
  makes every claim come with its evidence (test output, screenshot, measured value).
- **Required:** before opening a PR or saying the work is done.

#### `receiving-code-review`

- **Source:** [obra/superpowers](https://github.com/obra/superpowers/tree/22f0b463e7a5e579904dd6211a520321035526f7/skills/receiving-code-review) by Jesse Vincent (MIT).
- **What it does:** read the whole comment, restate it, check it against the code, then fix it or push back with a
  technical reason. No blind changes, no polite agreement without checking.
- **Why Caramel keeps it:** CodeRabbit and the local review are sometimes wrong, or miss a rule of `CLAUDE.md`. This
  skill keeps a correct design from being changed just because a bot asked.
- **Required:** when handling CodeRabbit or review comments.

### Review and pull requests

#### `spec-standards-review`

- **Source:** [mattpocock/skills](https://github.com/mattpocock/skills/tree/4ae2317ddb22b046e26455e4f9c9b3aaaf62212d/skills/engineering) (`code-review`) by Matt Pocock (MIT), renamed and adapted for Caramel.
- **What it does:** reviews a PR on two separate axes, each in its own sub-agent: **Rules** (does the diff follow
  `CLAUDE.md`, `REVIEW.md` and the Rust rules, plus classic code smells) and **Ticket** (does it do exactly what the
  Linear `CAR-n` ticket asked, nothing missing, nothing extra). It puts both reports side by side.
- **Why Caramel keeps it:** this is the independent local review. It posts `Relu: <sha>` on the PR only when nothing
  blocks, and the `Relu` check is required before a PR can merge into `alpha`. If something blocks, it posts "changes
  requested" without the word `Relu`, so the merge stays blocked.
- **Required:** before every merge into `alpha` (the local `Relu: <sha>` review, see `REVIEW.md`).
- **Extra file:** `agents/openai.yaml` (display name for other agent tools).

#### `pr`

- **Source:** [mattpocock/skills](https://github.com/mattpocock/skills/tree/4ae2317ddb22b046e26455e4f9c9b3aaaf62212d/skills/engineering/pr) by Matt Pocock (MIT); its Summary section comes from Dex Horthy's `show-me` skill (see `pr/CREDITS.md`).
- **What it does:** a short PR template: **Summary** (the smallest diagram, tree or sketch that shows the change),
  **Evidence** (before and after: screenshot, output, test run), **Merge Danger** (one-way or two-way door, blast
  radius).
- **Why Caramel keeps it:** every PR reads the same way, for the person, for CodeRabbit and for the reviewer. The
  Caramel note adds the `Skills:` line at the end of Evidence, which `REVIEW.md` checks.
- **Required:** when writing a PR body.

#### `writing-for-agents`

- **Source:** [mattpocock/skills](https://github.com/mattpocock/skills/tree/4ae2317ddb22b046e26455e4f9c9b3aaaf62212d/skills/productivity) by Matt Pocock (MIT).
- **What it does:** how to write a document an agent reads: when it gets loaded, how to word the trigger, what to
  cut, how to keep every run on the same path.
- **Why Caramel keeps it:** `CLAUDE.md`, `REVIEW.md` and these skills steer every agent that works on Caramel. A vague
  or bloated rule gets skipped or applied in the wrong place.
- **Required:** when editing `CLAUDE.md`, `AGENTS.md`, `REVIEW.md` or a skill.
- **Extra file:** `SKILL-MECHANICS.md` (skill header, how a skill is invoked).

### Feature catalog

#### `feature-catalog`

- **Source:** Zouhairmaj/skills (private repository of the owner, MIT), commit `89af936`.
- **What it does:** how to keep one catalog of every feature of the app, user-facing and internal: `docs/FEATURES.md`
  (one line per feature by category) and one page per feature (what it does, how it works, where it lives in the code,
  limits, how it was verified, links to other features). Covers writing the catalog for the first time and keeping it
  true in each PR, with `broken` for features that do not work as shown.
- **Why Caramel keeps it:** agents ship many features a day. Without it, nobody can say in one place what Caramel
  does, which parts were tried on a real device, and which buttons do nothing; the site, the docs and new agents
  read the catalog instead of digging through commits.
- **Required:** a PR that adds, changes or removes a feature of the app, and the review of such a PR.

### Rust

#### `rust-review`

- **Source:** [morganlinton/BeautifulRust](https://github.com/morganlinton/BeautifulRust/tree/355776404b0a115df476401f86e3cbe2bc9cd15d/skills/rust-review) by Morgan Linton (MIT), the same project as the lints of `CLAUDE.md` §5.
- **What it does:** reviews Rust code in priority order (soundness and reachable panics, error handling, API
  design, idiom, docs and tests) and writes a report sorted into **Must fix**, **Should fix** and **Consider**.
  Every finding cites a location, the rule it breaks (Rust API Guidelines, Effective Rust, a clippy lint…) and the
  fix as code, and the report ends with what is already good.
- **Why Caramel keeps it:** almost all of Caramel is Rust. The blocking lints of `CLAUDE.md` §5 catch the mechanical
  mistakes; this skill covers what clippy cannot see: an error that loses the file path, a lock held across
  `.await`, an `unwrap` reachable from a file on disk, a clone that hides a design problem.
- **Required:** before opening a PR that changes Rust code (`.rs` files): the author reviews the Rust diff and fixes
  Must fix and Should fix in the same PR.
- **Not copied:** the `evals/` folder (the author's test cases for the skill, including a Bevy game) and the companion
  `rust-best-practices` skill.

### Interface

#### `break-ui`

- **Source:** [emilkowalski/skills](https://github.com/emilkowalski/skills/tree/715c1807e08c497cfd1dc4feb450a2a3300ef2a9) by Emil Kowalski (MIT).
- **What it does:** feeds a screen realistic worst-case data (very long titles, missing posters, 0 or 10,000 items,
  non-Latin text, emoji, a count of exactly 1), shows it behind a "Demo data / Worst case" toggle, and lists what
  breaks with a fix for each.
- **Why Caramel keeps it:** real libraries are messy: long French or Japanese titles, films with no poster or no
  logo, series with hundreds of episodes. Screens designed with clean demo data break on them. Design critique stays
  in Kite (`CLAUDE.md` §3 rule 8); this skill only finds what breaks.
- **Required:** for any visible change (web app `web/`, site `site/`, Mac menu, Windows panel).
- **Extra file:** `CATALOG.md` (worst-case values by kind of field).

#### `review-animations`

- **Source:** [emilkowalski/skills](https://github.com/emilkowalski/skills/tree/715c1807e08c497cfd1dc4feb450a2a3300ef2a9) by Emil Kowalski (MIT).
- **What it does:** reviews motion code against ten strict rules (is the motion justified, how often it is seen,
  easing, under 300 ms, where it starts, can it be interrupted, `transform`/`opacity` only, reduced motion) and
  flags by default.
- **Why Caramel keeps it:** Caramel runs on small NAS boxes and TVs and should feel light. A slow or janky transition
  makes the app feel heavy. It replaces the eight animation skills removed in CAR-261.
- **Required:** for a PR that adds or changes an animation or transition.
- **Extra file:** `STANDARDS.md` (curves, duration tables, spring values, accessibility).

### Security

#### `security-audit`

- **Source:** [cloudflare/security-audit-skill](https://github.com/cloudflare/security-audit-skill/tree/c1c8a8c1471069fb0e188eeaff69b8e8db6564a8/skills/security-audit) by Cloudflare (MIT).
- **What it does:** finds flaws that cross a real trust boundary and gives, for each one, the code evidence, a safe
  way to reproduce it, a priority and the smallest fix. It has a light guidance mode and a full audit mode.
- **Why Caramel keeps it:** Caramel serves personal files to friends and family, sometimes from the Internet
  (Tailscale, port forwarding). A path that escapes the library folder, a weak session or a leaked token is a real
  risk. In Caramel it is used in guidance mode: a focused review of the change, not a full audit.
- **Required:** for anything touching accounts, sign-in, passwords, sessions or tokens, file paths, or access from
  the Internet.
- **Extra files:** one sheet per area (web and auth, client side, desktop and local IPC, supply chain and release,
  resource exhaustion, data isolation…), `report-schema.json` and two validators (`validate-*.cjs`) for full audits.

## Origin

Each skill is **pinned to an exact commit** of its repository (latest version on the day of the import, repository not archived).

| Skill | Source repository | Commit | Commit date | License |
| --- | --- | --- | --- | --- |
| `review-animations` (+ `STANDARDS.md`), `break-ui` (+ `CATALOG.md`) | [emilkowalski/skills](https://github.com/emilkowalski/skills) | `715c180` | November 9, 2026 | MIT: [LICENSE-emilkowalski](LICENSE-emilkowalski) |
| `systematic-debugging` (+ 5 files), `test-driven-development` (+ `writing-good-tests.md`), `verification-before-completion`, `receiving-code-review` | [obra/superpowers](https://github.com/obra/superpowers) (`skills/`) | `22f0b46` | November 3, 2026 | MIT: [LICENSE-obra-superpowers](LICENSE-obra-superpowers) |
| `spec-standards-review` (originally `code-review`) | [mattpocock/skills](https://github.com/mattpocock/skills) (`skills/engineering/`) | `4ae2317` | October 31, 2026 | MIT: [LICENSE-mattpocock](LICENSE-mattpocock) |
| `pr` (+ `CREDITS.md`) | [mattpocock/skills](https://github.com/mattpocock/skills) (`skills/engineering/`) | `4ae2317` | October 31, 2026 | MIT: [LICENSE-mattpocock](LICENSE-mattpocock) |
| `writing-for-agents` (+ `SKILL-MECHANICS.md`) | [mattpocock/skills](https://github.com/mattpocock/skills) (`skills/productivity/`) | `4ae2317` | October 31, 2026 | MIT: [LICENSE-mattpocock](LICENSE-mattpocock) |
| `rust-review` (`SKILL.md` only) | [morganlinton/BeautifulRust](https://github.com/morganlinton/BeautifulRust) (`skills/rust-review/`) | `3557764` | December 10, 2026 | MIT: [LICENSE-beautifulrust](LICENSE-beautifulrust) |
| `security-audit` (+ per-domain sheets, schema and validators) | [cloudflare/security-audit-skill](https://github.com/cloudflare/security-audit-skill) (`skills/security-audit/`) | `c1c8a8c` | September 14, 2026 | MIT: [LICENSE-cloudflare](LICENSE-cloudflare) |
| `feature-catalog` (`SKILL.md` only) | Zouhairmaj/skills (private) | `89af936` | December 13, 2026 | MIT: [LICENSE-zouhairmaj-skills](LICENSE-zouhairmaj-skills) |

Full commits: `715c1807e08c497cfd1dc4feb450a2a3300ef2a9`, `22f0b463e7a5e579904dd6211a520321035526f7`,
`4ae2317ddb22b046e26455e4f9c9b3aaaf62212d`, `c1c8a8c1471069fb0e188eeaff69b8e8db6564a8`,
`355776404b0a115df476401f86e3cbe2bc9cd15d`, `89af9366ede0b6fe978dc5f6238b5e4b5e44fbd6`.

## Changes made to the copies

Import of November 10, 2026:
- "Initial Response" block removed from each `SKILL.md` that had one (an imposed greeting that blocks an autonomous agent);
- `disable-model-invocation: true` removed from `review-animations` (an agent must be able to load it on its own);
- `code-review` (mattpocock) **renamed `spec-standards-review`**, folder and header `name:`: it collided with Claude
  Code's `/code-review` command;
- `pr`: the template stays in English; `CREDITS.md` (attribution of Dex Horthy's `show-me` skill, where the "Summary"
  section comes from) is copied as is.

Caramel, December 10, 2026 (CAR-229):
- a short **"Caramel note"** at the top of each `SKILL.md`: `CLAUDE.md` wins, where Caramel's interfaces live, and no
  new dependency without the person's agreement;
- the rules on `alpha`, `beta` and `main` are in `CLAUDE.md` and `tools/ci/merge-guard.mjs`.

Caramel, December 10, 2026 (CAR-246):
- `spec-standards-review` adapted to Caramel's review flow (folder name kept): the two axes become **Rules** and
  **Ticket** (the Linear `CAR-n` ticket instead of GitHub issues), no `/setup-matt-pocock-skills` step, and the result
  is posted on the PR as the local `Relu: <sha>` review; details in its `SKILL.md`.

Caramel, December 11, 2026 (CAR-261):
- 16 skills removed because no step of the Caramel workflow required them: `animate`, `animation-performance`,
  `animation-vocabulary`, `choreograph`, `find-animation-opportunities`, `gestures`, `improve-animations`,
  `remove-animations` (covered by `review-animations`), `apple-design`, `emil-design-eng`, `prototype` (design work
  happens in Kite), `differential-review`, `sharp-edges` (covered by `security-audit` and `spec-standards-review`),
  `codebase-design`, `improve-codebase-architecture`, `retro`;
- `break-ui`: its description and note send design critique to Kite instead of the removed skills;
- `pr` note: a `Skills:` line in **Evidence**, and no `GLOSSARY.md` in this repository.

Caramel, December 12, 2026 (CAR-279):
- `rust-review` added from BeautifulRust, `SKILL.md` only (the `evals/` folder is the author's test material); its
  Caramel note makes it the author's review of their own Rust diff, sets the application rules, points the tools to
  `./tools/agent-build.sh`, and skips the "Offer the lints" step since the lints are already in `CLAUDE.md` §5.

Caramel, December 13, 2026 (CAR-310):
- `feature-catalog` added from Zouhairmaj/skills, `SKILL.md` only; its Caramel note sets the catalog's path
  (`docs/`), the Caramel fields (`platforms`, *Compared to Plex / Jellyfin*), what a device check means here, and
  where `broken` tickets go.

The rest is the exact copy of the commit, reference files included.

## Updating

Copy again from an exact commit (check with `gh api repos/<repository>` that the repository is not archived and that the
license has not changed), redo the changes above, read each `SKILL.md` in full against `CLAUDE.md` and adjust its note,
then change the commit and the date in the table. Finally check that each
`name:` is unique, equal to the folder name, and does not reuse the name of a Claude Code command.
