# Development skills

Skills loaded by the agents that **develop Caramel** (Claude Code, subagents, worktrees). They are versioned here so that
every agent reads the same copy. `CLAUDE.md` always wins over them.

Only the 10 skills below are kept, and each one is **required at a set moment**: see `CLAUDE.md` §3, rule 11. A skill
that is not listed there is not used, so do not add one without giving it a moment in that table.

## Origin

Each skill is **pinned to an exact commit** of its repository (latest version on the day of the import, repository not archived).

| Skill | Source repository | Commit | Commit date | License |
| --- | --- | --- | --- | --- |
| `review-animations` (+ `STANDARDS.md`), `break-ui` (+ `CATALOG.md`) | [emilkowalski/skills](https://github.com/emilkowalski/skills) | `715c180` | November 9, 2026 | MIT: [LICENSE-emilkowalski](LICENSE-emilkowalski) |
| `systematic-debugging` (+ 5 files), `test-driven-development` (+ `writing-good-tests.md`), `verification-before-completion`, `receiving-code-review` | [obra/superpowers](https://github.com/obra/superpowers) (`skills/`) | `22f0b46` | November 3, 2026 | MIT: [LICENSE-obra-superpowers](LICENSE-obra-superpowers) |
| `spec-standards-review` (originally `code-review`) | [mattpocock/skills](https://github.com/mattpocock/skills) (`skills/engineering/`) | `4ae2317` | October 31, 2026 | MIT: [LICENSE-mattpocock](LICENSE-mattpocock) |
| `pr` (+ `CREDITS.md`) | [mattpocock/skills](https://github.com/mattpocock/skills) (`skills/engineering/`) | `4ae2317` | October 31, 2026 | MIT: [LICENSE-mattpocock](LICENSE-mattpocock) |
| `writing-for-agents` (+ `SKILL-MECHANICS.md`) | [mattpocock/skills](https://github.com/mattpocock/skills) (`skills/productivity/`) | `4ae2317` | October 31, 2026 | MIT: [LICENSE-mattpocock](LICENSE-mattpocock) |
| `security-audit` (+ per-domain sheets, schema and validators) | [cloudflare/security-audit-skill](https://github.com/cloudflare/security-audit-skill) (`skills/security-audit/`) | `c1c8a8c` | September 14, 2026 | MIT: [LICENSE-cloudflare](LICENSE-cloudflare) |

Full commits: `715c1807e08c497cfd1dc4feb450a2a3300ef2a9`, `22f0b463e7a5e579904dd6211a520321035526f7`,
`4ae2317ddb22b046e26455e4f9c9b3aaaf62212d`, `c1c8a8c1471069fb0e188eeaff69b8e8db6564a8`.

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
- `break-ui` note: the skills it points to for design critique are not kept;
- `pr` note: a `Skills:` line in **Evidence**, and no `GLOSSARY.md` in this repository.

The rest is the exact copy of the commit, reference files included.

## Updating

Copy again from an exact commit (check with `gh api repos/<repository>` that the repository is not archived and that the
license has not changed), redo the changes above, read each `SKILL.md` in full against `CLAUDE.md` and adjust its note,
then change the commit and the date in the table. Finally check that each
`name:` is unique, equal to the folder name, and does not reuse the name of a Claude Code command.
