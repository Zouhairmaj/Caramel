// Run with: node --test tools/ci/
import { test } from "node:test";
import assert from "node:assert/strict";
import { decide, isSyncJobCommit } from "./relu-gate.mjs";

const head = "0123456789abcdef0123456789abcdef01234567";
const code = ["crates/caramel-server/src/main.rs"];
const note = (body, association = "OWNER") => ({ body, association, login: "someone" });

test("pending without a Relu", () => {
  assert.equal(decide({ headSha: head, title: "fix: x", files: code, notes: [] }).state, "pending");
});

test("green with a full or short Relu on the head", () => {
  for (const sha of [head, head.slice(0, 7)]) {
    const r = decide({ headSha: head, title: "fix: x", files: code, notes: [note(`Relu: ${sha}\n\n## Rules`)] });
    assert.equal(r.state, "success");
  }
});

test("a Relu on an older commit does not count", () => {
  const r = decide({ headSha: head, title: "fix: x", files: code, notes: [note("Relu: fedcba9876543210")] });
  assert.equal(r.state, "pending");
});

test("a Relu from an outsider does not count", () => {
  for (const a of ["NONE", "CONTRIBUTOR", "FIRST_TIME_CONTRIBUTOR"]) {
    const r = decide({ headSha: head, title: "fix: x", files: code, notes: [note(`Relu: ${head}`, a)] });
    assert.equal(r.state, "pending");
  }
});

test("Relu must start a line, a quoted mention does not count", () => {
  const r = decide({ headSha: head, title: "fix: x", files: code, notes: [note(`no "Relu: ${head}" yet`)] });
  assert.equal(r.state, "pending");
});

test("a review asking for changes is not a Relu", () => {
  const r = decide({
    headSha: head, title: "fix: x", files: code,
    notes: [note(`Review of ${head}: changes requested`)],
  });
  assert.equal(r.state, "pending");
});

test("docs-only PRs need no review", () => {
  const r = decide({ headSha: head, title: "docs: x", files: ["docs/a.md", "README.md"], notes: [] });
  assert.equal(r.state, "success");
});

test("feat/fix/perf on tooling only is red unless type-ok", () => {
  const files = [".github/workflows/ci.yml", "tools/ci/x.mjs"];
  assert.equal(decide({ headSha: head, title: "fix(ci): x", files, notes: [note(`Relu: ${head}`)] }).state, "failure");
  assert.equal(
    decide({ headSha: head, title: "fix(ci): x", files, notes: [note(`Relu: ${head} type-ok`)] }).state,
    "success"
  );
  assert.equal(decide({ headSha: head, title: "ci: x", files, notes: [note(`Relu: ${head}`)] }).state, "success");
});

test("a later changes-requested review withdraws the Relu", () => {
  const notes = [
    { ...note(`Relu: ${head}`), at: "2026-12-11T10:00:00Z" },
    { ...note(`Review of ${head}: changes requested`), at: "2026-12-11T11:00:00Z" },
  ];
  assert.equal(decide({ headSha: head, title: "fix: x", files: code, notes }).state, "pending");
  notes.push({ ...note(`Relu: ${head}`), at: "2026-12-11T12:00:00Z" });
  assert.equal(decide({ headSha: head, title: "fix: x", files: code, notes }).state, "success");
});

test("type-ok is read on the line that names the head", () => {
  const files = [".github/workflows/ci.yml"];
  const body = `Relu: fedcba9876543210 type-ok\nRelu: ${head}`;
  assert.equal(decide({ headSha: head, title: "fix(ci): x", files, notes: [note(body)] }).state, "failure");
});

test("only the sync job's own merge commit is left alone", () => {
  const ref = "chore/sync-beta-to-alpha-1-1";
  const sync = {
    author: { login: "github-actions[bot]" },
    parents: [{}, {}],
    commit: { message: "chore(sync): merge beta into alpha" },
  };
  assert.equal(isSyncJobCommit(ref, sync), true);
  assert.equal(isSyncJobCommit(ref, { ...sync, parents: [{}] }), false); // fast-forward
  assert.equal(isSyncJobCommit(ref, { ...sync, author: { login: "someone" } }), false);
  assert.equal(isSyncJobCommit(ref, { ...sync, commit: { message: "Merge branch 'alpha'" } }), false);
  assert.equal(isSyncJobCommit("feature/x", sync), false);
});
