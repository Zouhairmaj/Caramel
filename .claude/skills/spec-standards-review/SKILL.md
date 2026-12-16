---
name: spec-standards-review
description: "Review a Caramel pull request along two separate axes: Rules (does the diff follow CLAUDE.md, REVIEW.md, CONTRIBUTING.md and the Rust rules, plus Fowler code smells?) and Ticket (does it do exactly what the Linear CAR-xxx ticket asked, nothing missing, nothing extra?). Runs both in parallel sub-agents, reports them side by side and posts the result on the PR as the independent `Relu: <sha>` review. Use for the local review before a merge into alpha, or when asked to review a branch, a PR or the changes since a commit."
---

> **Caramel note** (takes precedence over the rest of this file)
>
> - **`CLAUDE.md` wins** over everything below, then `REVIEW.md`, `README.md` and `docs/`. If they disagree, follow the repository and say so.
> - Adapted from mattpocock/skills `code-review` (MIT, see `../LICENSE-mattpocock` and `../README.md`). The tracker is **Linear** (tickets `CAR-n`, team "Caramel Dev"), not GitHub issues; there is no `/setup-matt-pocock-skills` step.
> - This skill only reviews and reports. It never merges: merges into `alpha` go through `node tools/ci/merge-guard.mjs` only.
> - Libraries a finding suggests are not in the repository by default: no new dependency without the person's agreement.

Two-axis review of a pull request (or of `HEAD` against a fixed point):

- **Rules**: does the code follow Caramel's written rules and avoid the classic code smells?
- **Ticket**: does the code do what the Linear ticket asked: nothing missing, nothing extra, nothing done wrong?

Both axes run as **parallel sub-agents** so they don't pollute each other's context, then this skill puts the two reports side by side. Start every sub-agent with a fresh context window.

## Process

### 1. Pin the diff

- **A PR number** (the usual case): read it with `gh api repos/Zouhairmaj/caramel/pulls/<n>` and keep `head.sha` (the **full** SHA: the review is about this exact commit), `head.ref`, `base.ref` (normally `alpha`), the title and the body. Fetch both branches by name and diff `git diff origin/<base>...<head.sha>` (three dots: against the merge-base).
- **A branch, commit, tag or `HEAD~n`**: that is the fixed point; diff `git diff <fixed-point>...HEAD`. With nothing given and a PR open for the current branch, use that PR; otherwise ask.

Also note the commit list (`git log <base>..<head> --oneline`) and the changed files (`git diff --stat`). Confirm the refs resolve and the diff is non-empty **here**, not inside two sub-agents.

### 2. Find the ticket

Look for the `CAR-n` identifier, in this order: PR title, PR body, branch name, commit messages. Several identifiers: review against all of them, and say so.

Read each ticket with the Linear connector: `get_issue` (title, description, status, milestone) **and** `list_comments` (decisions and scope changes are often in the comments). Pass the fetched text to the sub-agent: it may not have the connector.

- No identifier found: ask the person which ticket it is. If there is none, the Ticket axis is skipped and the report says "no ticket" in its summary line.
- Linear unreachable: say so, and fall back to the PR body as the spec, labelled as a fallback.

### 3. Gather the rules

Always on the list, read from the PR's base branch:

- `CLAUDE.md`: branches and commit types (§2), strict agent rules (§3: feature catalog `docs/FEATURES.md` + `docs/features/` updated for any app feature the diff adds, changes or removes, its *Where in the code* paths still existing, differential tests for `crates/probe`, zero telemetry, Kite before any new UI screen…), architecture budget (§4), **Rust rules (§5, BeautifulRust lints)**;
- `REVIEW.md`: the review checklist (resource budget, security and privacy, scope, tests, English everywhere);
- `CONTRIBUTING.md` when it exists, and any other file that says how code is written here (`clippy.toml`, `[workspace.lints]` in `Cargo.toml`, `web/` or `site/` lint configs).

**Skip what tooling already enforces**: anything `cargo clippy -D warnings`, `cargo fmt` or the web linters block in CI is not worth a finding. The non-blocking BeautifulRust rules of `CLAUDE.md` §5 (no `unwrap()` in production code, `as` conversions, `unreachable_pub`…) **are** worth a finding when the diff adds a new case.

On top of the written rules, the Rules axis always carries the **smell baseline** below: a fixed set of Fowler code smells (_Refactoring_, ch.3). Two rules bind it:

- **The repo overrides.** A written Caramel rule always wins; where it endorses something the baseline would flag, suppress the smell.
- **Always a judgement call.** Each smell is a labelled heuristic ("possible Feature Envy"), never a hard violation.

Each smell reads *what it is* → *how to fix*; match it against the diff:

- **Mysterious Name**: a function, variable, or type whose name doesn't reveal what it does or holds. → rename it; if no honest name comes, the design's murky.
- **Duplicated Code**: the same logic shape appears in more than one hunk or file in the change. → extract the shared shape, call it from both.
- **Feature Envy**: a method that reaches into another object's data more than its own. → move the method onto the data it envies.
- **Data Clumps**: the same few fields or params keep travelling together (a type wanting to be born). → bundle them into one type, pass that.
- **Primitive Obsession**: a primitive or string standing in for a domain concept that deserves its own type. → give the concept its own small type.
- **Repeated Switches**: the same `match`/`if`-cascade on the same type recurs across the change. → one shared function, trait method or map.
- **Shotgun Surgery**: one logical change forces scattered edits across many files in the diff. → gather what changes together into one module.
- **Divergent Change**: one file or module is edited for several unrelated reasons. → split so each module changes for one reason.
- **Speculative Generality**: abstraction, parameters, or hooks added for needs the ticket doesn't have. → delete it; inline back until a real need shows.
- **Message Chains**: long `a.b().c().d()` navigation the caller shouldn't depend on. → hide the walk behind one method on the first object.
- **Middle Man**: a type or function that mostly just delegates onward. → cut it, call the real target direct.
- **Refused Bequest**: an implementer that ignores or stubs most of the trait or interface it takes on. → drop the trait, use composition.

### 4. Spawn both sub-agents in parallel

Issue both sub-agent calls together, in the foreground, and collect the reports they return.

**Rules sub-agent prompt** includes:

- The diff command, the commit list, the changed files and the PR title (for the commit-type rule).
- The list of rules files from step 3, **plus the smell baseline pasted in full** (the sub-agent has no other access to it).
- The brief: "Report, per file/hunk where relevant, (a) every place the diff breaks a written Caramel rule: cite the file and the rule; and (b) any baseline smell you spot: name it and quote the hunk. Mark each finding **hard** (a written rule is broken) or **judgement** (smells are always judgement; a written rule overrides the baseline). Skip anything CI tooling already blocks. Under 400 words, in English."

**Ticket sub-agent prompt** includes:

- The diff command, the commit list and the changed files.
- The full ticket text (description and comments) fetched in step 2.
- The brief: "Report: (a) what the ticket asked for that is missing or partial; (b) behaviour in the diff the ticket did not ask for (scope creep, which `REVIEW.md` forbids); (c) what looks implemented but wrong. Quote the ticket line for each finding and mark it **hard** or **judgement**. Under 400 words, in English."

No ticket: skip the Ticket sub-agent and say so in the report.

### 5. Report side by side

Present the two reports under `## Rules` and `## Ticket`, verbatim or lightly cleaned. Do **not** merge or rerank findings across axes (see _Why two axes_). End with one line: findings per axis, and the worst issue _within each axis_.

### 6. Post it on the PR

Post the report as one PR review of type comment, in English, with `gh api repos/Zouhairmaj/caramel/pulls/<n>/reviews -f event=COMMENT -F body=@<file>` (`-F` reads the file). A review, not a plain comment: on a PR into `alpha`, the `Relu` workflow (`.github/workflows/relu.yml`) runs on reviews and turns the required `Relu` check green, and GitHub auto-merge then merges the PR once `CI OK` is green too. (It only reads plain comments once `relu.yml` is on `main`, the default branch.) `tools/ci/relu-gate.mjs` accepts only a `Relu:` line from the owner or a collaborator (or a docs-only diff); `tools/ci/merge-guard.mjs`, for manual merges, reads reviews and comments and accepts **either** a green CodeRabbit check **or** a comment containing `Relu: <head sha>` (full or 7-character) as the review of the head, and asks for neither on a docs-only PR.

- **No hard finding on either axis** → the first line is `Relu: <full head sha>`, then the two reports. Judgement findings stay listed for the author; they do not block.
- **At least one hard finding** → the first line is `Review of <full head sha>: changes requested`, and the comment must **not** contain the text `Relu:` anywhere (not even quoted), so it never counts as a review. This only withholds the `Relu:`: merge-guard does **not** read it as a veto, so a green CodeRabbit check or a docs-only diff still lets the PR through. Say so plainly to whoever merges.

A `Relu:` covers one commit only and cannot be taken back (merge-guard does not look at later comments): post it only when you are sure. Any new push needs a new review. Finish with the comment link and the one-line summary for whoever asked. If the ticket's status needs to move (for example back to "In Progress" after changes are requested, `CLAUDE.md` §3.9), say so; do not move it from here unless asked.

## Why two axes

A change can pass one axis and fail the other:

- Code that follows every rule but implements the wrong thing → **Rules pass, Ticket fail.**
- Code that does exactly what the ticket asked but breaks the project's rules → **Ticket pass, Rules fail.**

Reporting them separately stops one axis from masking the other. It also covers what "it builds and the tests pass" never checks: that the PR is the change the ticket asked for.
