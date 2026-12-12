#!/usr/bin/env node
/**
 * Relu gate: sets the `Relu` commit status on the head of a pull request into `alpha`.
 *
 * The `alpha` ruleset requires two checks before GitHub merges a PR on its own
 * (auto-merge): `CI OK` (ci.yml) and this `Relu` status. Together they replace the
 * manual `merge-guard.mjs merge` for task PRs into alpha. beta and main are not
 * touched: they still go through merge-guard with the person's explicit agreement.
 *
 * `Relu` is green when one of these holds for the current head commit:
 *   - a PR review or PR comment whose line starts with `Relu: <sha>`, where <sha> is
 *     the head (full or at least 7 characters), written by the repository owner, a
 *     member or a collaborator (anyone can comment on a public repository);
 *   - the PR only touches docs (same rule as merge-guard).
 * It is red when the title uses feat/fix/perf but the PR only touches tooling or docs
 * (CLAUDE.md §2), unless the `Relu:` line ends with `type-ok`.
 * Otherwise it stays pending. A new push gets a new head, so it needs a new `Relu:`.
 * The latest trusted note naming the head decides: a later `Review of <sha>: changes
 * requested` withdraws a `Relu:`. Trusted includes the owner, and agents post with the
 * owner's token, so like merge-guard this trusts the agents' own review process.
 * Exception: the beta → alpha sync PR keeps the `Relu` its job set (isSyncJobCommit).
 *
 * Usage (in GitHub Actions): node tools/ci/relu-gate.mjs
 * Env: GITHUB_TOKEN, GITHUB_REPOSITORY, GITHUB_EVENT_PATH, optional GITHUB_RUN_URL.
 */
import { readFileSync } from "node:fs";

const CONTEXT = "Relu";
const BASE = "alpha";
const TRUSTED = new Set(["OWNER", "MEMBER", "COLLABORATOR"]);

const token = process.env.GITHUB_TOKEN;
const repo = process.env.GITHUB_REPOSITORY;

async function api(path, init = {}) {
  const res = await fetch(`https://api.github.com/repos/${repo}${path}`, {
    ...init,
    headers: {
      Accept: "application/vnd.github+json",
      Authorization: `Bearer ${token}`,
      "X-GitHub-Api-Version": "2022-11-28",
      ...(init.headers || {}),
    },
  });
  if (!res.ok) throw new Error(`${init.method || "GET"} ${path}: ${res.status} ${await res.text()}`);
  return res.status === 204 ? null : res.json();
}

async function all(path) {
  const out = [];
  for (let page = 1; ; page++) {
    const sep = path.includes("?") ? "&" : "?";
    const items = await api(`${path}${sep}per_page=100&page=${page}`);
    out.push(...items);
    if (items.length < 100) return out;
  }
}

/**
 * True for the beta → alpha merge commit made by sync-beta-to-alpha.yml, whose `Relu`
 * the sync job sets itself. Skipping only keeps a status already on the commit, it
 * never sets one. While the head is that commit, a "changes requested" review cannot
 * withdraw it: turn auto-merge off or close the PR instead.
 */
export function isSyncJobCommit(headRef, commit) {
  return (
    headRef.startsWith("chore/sync-beta-to-alpha-") &&
    commit?.author?.login === "github-actions[bot]" &&
    commit?.parents?.length === 2 &&
    (commit?.commit?.message || "").startsWith("chore(sync): merge beta into alpha")
  );
}

/** Pure decision, exported for the tests. */
export function decide({ headSha, title, files, notes }) {
  // Latest trusted note that names the head decides: a later "Review of <sha>: changes
  // requested" withdraws an earlier `Relu:` on the same commit.
  const headLine = (n) =>
    (n.body || "").split(/\r?\n/).find((line) => {
      const m = /^\s*(?:Relu:|Review of)\s*([0-9a-f]{7,40})\b/i.exec(line);
      return m && headSha.toLowerCase().startsWith(m[1].toLowerCase());
    });
  const latest = notes
    .filter((n) => TRUSTED.has(n.association) && headLine(n))
    .sort((a, b) => String(a.at || "").localeCompare(String(b.at || "")))
    .at(-1);
  const reluLine = latest && /^\s*Relu:/i.test(headLine(latest)) ? headLine(latest) : "";
  const relu = reluLine ? latest : null;
  const typeOk = /\btype-ok\b/i.test(reluLine);

  const userFacing = /^(feat|fix|perf)(\([^)]+\))?!?:/.test(title);
  const toolingOnly =
    files.length > 0 &&
    files.every(
      (p) => p.startsWith(".github/") || p.startsWith("tools/") || p.startsWith("docs/") || p.endsWith(".md")
    );
  if (userFacing && toolingOnly && !typeOk) {
    return {
      state: "failure",
      description: "feat/fix/perf title on a tooling-only PR: use ci:/build:/chore:/docs:",
    };
  }

  const docsOnly =
    files.length > 0 &&
    files.every((p) => p.startsWith("docs/") || p.endsWith(".md") || p.startsWith("release-notes/"));
  if (relu) return { state: "success", description: `Relu by ${relu.login} on ${headSha.slice(0, 7)}` };
  if (docsOnly) return { state: "success", description: "Docs only: no review needed" };
  return { state: "pending", description: `Waiting for "Relu: ${headSha.slice(0, 7)}"` };
}

async function main() {
  const event = JSON.parse(readFileSync(process.env.GITHUB_EVENT_PATH, "utf8"));
  const number = event.pull_request?.number ?? (event.issue?.pull_request ? event.issue.number : null);
  if (!number) {
    console.log("Not a pull request: nothing to do.");
    return;
  }
  const pr = await api(`/pulls/${number}`);
  if (pr.base.ref !== BASE) {
    console.log(`PR #${number} targets ${pr.base.ref}, not ${BASE}: merge-guard handles it.`);
    return;
  }
  if (pr.state !== "open") {
    console.log(`PR #${number} is ${pr.state}: nothing to do.`);
    return;
  }
  const headSha = pr.head.sha;
  // The beta → alpha sync commit (sync-beta-to-alpha.yml) gets its `Relu` from the
  // sync job: leave it alone while the head is still that job's own merge commit, so
  // opening the PR does not reset it to pending. Any other head gets the normal rule.
  if (pr.head.ref.startsWith("chore/sync-beta-to-alpha-")) {
    const commit = await api(`/commits/${headSha}`);
    if (isSyncJobCommit(pr.head.ref, commit)) {
      console.log(`PR #${number} is the sync job's merge commit: its Relu is set by that job.`);
      return;
    }
  }

  const [comments, reviews, files] = await Promise.all([
    all(`/issues/${number}/comments`),
    all(`/pulls/${number}/reviews`),
    all(`/pulls/${number}/files`),
  ]);
  const notes = [
    ...comments.map((c) => ({ body: c.body, association: c.author_association, login: c.user?.login, at: c.created_at })),
    ...reviews
      .filter((r) => r.state !== "DISMISSED")
      .map((r) => ({ body: r.body, association: r.author_association, login: r.user?.login, at: r.submitted_at })),
  ];
  const result = decide({ headSha, title: pr.title, files: files.map((f) => f.filename), notes });
  console.log(`PR #${number} @ ${headSha}: ${result.state} (${result.description})`);
  await api(`/statuses/${headSha}`, {
    method: "POST",
    body: JSON.stringify({
      state: result.state,
      context: CONTEXT,
      description: result.description.slice(0, 140),
      ...(process.env.GITHUB_RUN_URL ? { target_url: process.env.GITHUB_RUN_URL } : {}),
    }),
  });
}

if (import.meta.url === `file://${process.argv[1]}`) {
  main().catch((e) => {
    console.error(e.message);
    process.exit(1);
  });
}
