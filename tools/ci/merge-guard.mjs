#!/usr/bin/env node
/**
 * Caramel Merge Guard.
 * Never merge PRs with raw `gh pr merge` or GitHub UI.
 *
 * Usage:
 *   node tools/ci/merge-guard.mjs check <PR> [--base alpha|beta|main] [--type-ok]
 *   node tools/ci/merge-guard.mjs merge <PR> --verifie <suite|ciblés|aucun> [--base alpha|beta|main] [--accord-personne] [--type-ok]
 */

import { execFileSync } from "node:child_process";

const args = process.argv.slice(2);
const action = args[0];
const prNumber = args[1];

if (!["check", "merge"].includes(action) || !prNumber) {
  console.error(
    "Usage: node tools/ci/merge-guard.mjs <check|merge> <PR> [--verifie suite|ciblés|aucun] [--base alpha|beta|main] [--accord-personne] [--type-ok]"
  );
  process.exit(2);
}

function getFlag(name) {
  const idx = args.indexOf(name);
  return idx !== -1 ? args[idx + 1] : null;
}

const hasFlag = (name) => args.includes(name);
const expectedBase = getFlag("--base") || "alpha";
const verifie = getFlag("--verifie");
const accordPersonne = hasFlag("--accord-personne");
const typeOk = hasFlag("--type-ok");

function gh(ghArgs) {
  return execFileSync("gh", ghArgs, { encoding: "utf8" }).trim();
}

const prJson = JSON.parse(
  gh([
    "pr",
    "view",
    prNumber,
    "--json",
    "number,title,baseRefName,headRefName,headRefOid,mergeable,statusCheckRollup,comments,reviews,files",
  ])
);

const errors = [];

// 1. Base branch guard
if (prJson.baseRefName !== expectedBase) {
  errors.push(
    `Base branch mismatch: PR targets '${prJson.baseRefName}', expected '${expectedBase}'.`
  );
}
if ((expectedBase === "beta" || expectedBase === "main") && !accordPersonne) {
  errors.push(
    `Merging into '${expectedBase}' requires explicit human approval (--accord-personne).`
  );
}

// 2. Mergeable / no conflicts
if (prJson.mergeable === "CONFLICTING") {
  errors.push("PR has merge conflicts with base branch.");
}

// 3. CI checks on latest commit
// A `Relu: <sha>` comment on the head is an independent review, so a CodeRabbit
// check that is still running does not block. A finished non-green CodeRabbit does.
const headShort = prJson.headRefOid.slice(0, 7);
// The review skill posts the `Relu:` as a PR review (relu.yml reacts to reviews), so
// review bodies count as much as plain comments.
const comments = [
  ...(prJson.comments || []),
  ...(prJson.reviews || []).filter((r) => r.state !== "DISMISSED"),
];
// Anyone can comment on a public repository: only a `Relu:` written by the owner, a member
// or a collaborator counts (same rule as tools/ci/relu-gate.mjs).
const TRUSTED_REVIEWERS = new Set(["OWNER", "MEMBER", "COLLABORATOR"]);
const hasLocalReview = comments.some(
  (c) =>
    typeof c.body === "string" &&
    TRUSTED_REVIEWERS.has(c.authorAssociation) &&
    (c.body.includes(`Relu: ${prJson.headRefOid}`) || c.body.includes(`Relu: ${headShort}`))
);
const PENDING_STATES = ["IN_PROGRESS", "QUEUED", "PENDING", "WAITING", "REQUESTED", "EXPECTED"];
const checks = prJson.statusCheckRollup || [];
for (const c of checks) {
  const state = c.conclusion || c.status || c.state;
  const name = c.name || c.context || "";
  if (
    name.toLowerCase().includes("coderabbit") &&
    hasLocalReview &&
    PENDING_STATES.includes(state)
  ) {
    console.log(`Note: CodeRabbit still running (${state}); 'Relu: ${headShort}' covers the head.`);
    continue;
  }
  // The `Relu` status (relu.yml) is for GitHub auto-merge. merge-guard checks the same
  // things itself below (review, docs only, title type, with --type-ok), so it skips it.
  if (name === "Relu" || name === "Relu gate") continue;
  if (!["SUCCESS", "NEUTRAL", "SKIPPED"].includes(state)) {
    errors.push(`Check '${name}' is not green (${state}).`);
  }
}

// 4. Review check (CodeRabbit or `Relu: <sha>` comment on latest commit)
const files = (prJson.files || []).map((f) => f.path);
const docsOnly =
  files.length > 0 &&
  files.every((p) => p.startsWith("docs/") || p.endsWith(".md") || p.startsWith("release-notes/"));

const hasCodeRabbit = checks.some(
  (c) =>
    (c.name || "").toLowerCase().includes("coderabbit") &&
    ["SUCCESS", "NEUTRAL"].includes(c.conclusion || c.status)
);

if (!docsOnly && !hasLocalReview && !hasCodeRabbit) {
  errors.push(
    `Latest commit (${headShort}) has neither a green CodeRabbit check nor a 'Relu: ${headShort}' review comment.`
  );
}

// 5. Commit type check (feat/fix/perf must not be tooling-only)
const isUserFacingType = /^(feat|fix|perf)(\([^)]+\))?:/.test(prJson.title);
const toolingOnly =
  files.length > 0 &&
  files.every(
    (p) =>
      p.startsWith(".github/") ||
      p.startsWith("tools/") ||
      p.startsWith("docs/") ||
      p.endsWith(".md")
  );
if (isUserFacingType && toolingOnly && !typeOk) {
  errors.push(
    `PR title '${prJson.title}' uses feat/fix/perf but only touches tooling/docs. Use ci:/build:/chore:/docs: (or pass --type-ok).`
  );
}

if (errors.length > 0) {
  console.error(`Merge Guard FAILED for PR #${prNumber}:`);
  for (const e of errors) console.error(`  - ${e}`);
  process.exit(1);
}

if (action === "check") {
  console.log(`Merge Guard OK for PR #${prNumber} -> ${expectedBase} (${headShort}).`);
  process.exit(0);
}

// Merge action
if (!["suite", "ciblés", "aucun"].includes(verifie)) {
  console.error("For merge, pass --verifie suite | ciblés | aucun.");
  process.exit(2);
}

// Task PRs are squashed into alpha. A `chore/sync-*` PR brings beta back into alpha:
// it keeps a merge commit so alpha holds beta's history (CAR-50).
const isSyncPr = (prJson.headRefName || "").startsWith("chore/sync-");
const strategy = expectedBase === "alpha" && !isSyncPr ? "--squash" : "--merge";
const body = `Vérifié: ${verifie}`;

gh([
  "pr",
  "merge",
  prNumber,
  strategy,
  "--match-head-commit",
  prJson.headRefOid,
  "--body",
  body,
]);
console.log(`Merged PR #${prNumber} into ${expectedBase} (${strategy}, Vérifié: ${verifie}).`);
