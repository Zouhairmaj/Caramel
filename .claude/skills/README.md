# Development skills

Skills loaded by the agents that **develop Caramel** (Claude Code, subagents, worktrees). They are versioned here so that
every agent reads the same copy. `CLAUDE.md` always wins over them.

These copies were first imported in the Kinomo project and then brought into Caramel as they were; the history below
comes from that import.

## Origin

Each skill is **pinned to an exact commit** of its repository (latest version on the day of the import, repository not archived).

| Skill | Source repository | Commit | Commit date | License | Imported by |
| --- | --- | --- | --- | --- | --- |
| `apple-design`, `review-animations` (+ `STANDARDS.md`), `break-ui` (+ `CATALOG.md`), `animation-performance` | [emilkowalski/skills](https://github.com/emilkowalski/skills) | `715c180` | November 9, 2026 | MIT: [LICENSE-emilkowalski](LICENSE-emilkowalski) | Kinomo #195 |
| `emil-design-eng`, `find-animation-opportunities`, `animate` (+ `RECIPES.md`), `animation-vocabulary`, `choreograph` (+ `RECIPES.md`), `gestures`, `improve-animations` (+ `AUDIT.md`, `PLAN-TEMPLATE.md`), `remove-animations`, `prototype` (+ `PICKER.md`) | [emilkowalski/skills](https://github.com/emilkowalski/skills) | `715c180` | November 9, 2026 | MIT: [LICENSE-emilkowalski](LICENSE-emilkowalski) | Kinomo #273 |
| `systematic-debugging` (+ 5 files), `test-driven-development` (+ `writing-good-tests.md`), `verification-before-completion`, `receiving-code-review` | [obra/superpowers](https://github.com/obra/superpowers) (`skills/`) | `22f0b46` | November 3, 2026 | MIT: [LICENSE-obra-superpowers](LICENSE-obra-superpowers) | Kinomo #273 |
| `spec-standards-review` (originally `code-review`), `improve-codebase-architecture` (+ `HTML-REPORT.md`), `codebase-design` (+ `DEEPENING.md`, without `DESIGN-IT-TWICE.md`) | [mattpocock/skills](https://github.com/mattpocock/skills) (`skills/engineering/`) | `4ae2317` | October 31, 2026 | MIT: [LICENSE-mattpocock](LICENSE-mattpocock) | Kinomo #273 |
| `pr` (+ `CREDITS.md`), `retro` | [mattpocock/skills](https://github.com/mattpocock/skills) (`skills/engineering/`) | `4ae2317` | October 31, 2026 | MIT: [LICENSE-mattpocock](LICENSE-mattpocock) | Kinomo #279 |
| `writing-for-agents` (+ `SKILL-MECHANICS.md`) | [mattpocock/skills](https://github.com/mattpocock/skills) (`skills/productivity/`) | `4ae2317` | October 31, 2026 | MIT: [LICENSE-mattpocock](LICENSE-mattpocock) | Kinomo #279 |
| `differential-review` (+ 4 files), `sharp-edges` (+ `references/`) | [trailofbits/skills](https://github.com/trailofbits/skills) (`plugins/<name>/skills/<name>/`) | `e4dd0bb` | November 6, 2026 | CC BY-SA 4.0: `LICENSE` and `ATTRIBUTION.md` **in each skill's folder** | Kinomo #273 |
| `security-audit` (+ per-domain sheets, schema and validators) | [cloudflare/security-audit-skill](https://github.com/cloudflare/security-audit-skill) (`skills/security-audit/`) | `c1c8a8c` | September 14, 2026 | MIT: [LICENSE-cloudflare](LICENSE-cloudflare) | Kinomo #273 |

Full commits: `715c1807e08c497cfd1dc4feb450a2a3300ef2a9`, `22f0b463e7a5e579904dd6211a520321035526f7`,
`4ae2317ddb22b046e26455e4f9c9b3aaaf62212d`, `e4dd0bb5b15535f7c5a0834187dffba6ac37e4ff`,
`c1c8a8c1471069fb0e188eeaff69b8e8db6564a8`.

## Changes made to the copies

Kinomo import of November 10, 2026 (#195, #273, #279):
- "Initial Response" block removed from each `SKILL.md` that had one (an imposed greeting that blocks an autonomous agent);
- `disable-model-invocation: true` removed from `review-animations`, `improve-codebase-architecture`, `prototype` and
  `retro` (an agent must be able to load them on its own);
- `code-review` (mattpocock) **renamed `spec-standards-review`**, folder and header `name:`: it collided with Claude
  Code's `/code-review` command;
- `codebase-design` (mattpocock) added because `improve-codebase-architecture` takes its vocabulary from it; its
  `DESIGN-IT-TWICE.md` file is **not** copied (it starts subagents in parallel);
- the `prototype` skill is the one from **emilkowalski/skills**; mattpocock/skills also has a `prototype`
  (`skills/engineering/prototype`), not imported: do not add it under this name;
- Trail of Bits: only the skill folder is copied, not the subagent definitions (`agents/*.md`) nor the plugin command;
  the list is in each folder's `ATTRIBUTION.md`, which stays under CC BY-SA 4.0 with its changes;
- `pr`: the template stays in English; `CREDITS.md` (attribution of Dex Horthy's `show-me` skill, where the "Summary"
  section comes from) is copied as is.

Caramel, December 10, 2026 (CAR-229):
- the "Kinomo settings" box at the top of each `SKILL.md` (Swift, Kinomo paths and French-only rules that do not apply
  here) is replaced by a short **"Caramel note"**: `CLAUDE.md` wins, where Caramel's interfaces live, and no new
  dependency without the person's agreement;
- Kinomo's git guard hook (`.claude/hooks/git-guard.mjs`) was never brought into Caramel: the rules on `alpha`, `beta`
  and `main` are in `CLAUDE.md` and `tools/ci/merge-guard.mjs`.

Caramel, December 10, 2026 (CAR-246):
- `spec-standards-review` adapted to Caramel's review flow: the axes are **Rules** (`CLAUDE.md`, `REVIEW.md`,
  `CONTRIBUTING.md`, the Rust rules, Fowler smell baseline) and **Ticket** (the Linear `CAR-n` ticket and its comments,
  instead of GitHub issues); no `/setup-matt-pocock-skills` step; the report is posted on the PR as the `Relu: <sha>`
  comment that `tools/ci/merge-guard.mjs` reads, only when no hard finding is left.

The rest is the exact copy of the commit, reference files included.

## Updating

Copy again from an exact commit (check with `gh api repos/<repository>` that the repository is not archived and that the
license has not changed), redo the changes above, read each `SKILL.md` in full against `CLAUDE.md` and adjust its note,
then change the commit and the date in the table (and in `ATTRIBUTION.md` for Trail of Bits). Finally check that each
`name:` is unique, equal to the folder name, and does not reuse the name of a Claude Code command.
