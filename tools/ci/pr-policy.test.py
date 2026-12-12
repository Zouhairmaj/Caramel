#!/usr/bin/env python3
"""Tests of tools/ci/pr-policy.py's workflow checks (no git needed).

Run: python3 tools/ci/pr-policy.test.py
"""

import importlib.util
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

_spec = importlib.util.spec_from_file_location("pr_policy", Path(__file__).with_name("pr-policy.py"))
assert _spec and _spec.loader
pp = importlib.util.module_from_spec(_spec)
sys.modules["pr_policy"] = pp
_spec.loader.exec_module(pp)

SHA = "d23441a48e516b6c34aea4fa41551a30e30af803"
BASE = f"""name: CI
on:
  pull_request:
permissions:
  contents: read
jobs:
  test:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@{SHA} # v6.1.0
      - run: echo hi
"""


def check(after: str, before: str = BASE) -> list[str]:
    return pp.check_workflow(".github/workflows/ci.yml", before, after)


class Workflows(unittest.TestCase):
    def test_unchanged_workflow_passes(self):
        self.assertEqual(check(BASE), [])

    def test_tag_instead_of_sha(self):
        errors = check(BASE.replace(f"@{SHA} # v6.1.0", "@v6"))
        self.assertEqual(len(errors), 1)
        self.assertIn("not pinned", errors[0])

    def test_local_action_is_fine(self):
        self.assertEqual(check(BASE + "      - uses: ./.github/actions/setup\n"), [])

    def test_docker_needs_a_digest(self):
        self.assertTrue(check(BASE + "      - uses: docker://alpine:3\n"))
        digest = "a" * 64
        self.assertEqual(check(BASE + f"      - uses: docker://alpine@sha256:{digest}\n"), [])

    def test_new_risky_trigger(self):
        errors = check(BASE.replace("  pull_request:", "  pull_request_target:"))
        self.assertTrue(any("pull_request_target" in e for e in errors))

    def test_existing_risky_trigger_is_not_this_prs_doing(self):
        before = BASE.replace("  pull_request:", "  pull_request_target:")
        self.assertEqual(check(before + "      - run: echo more\n", before), [])

    def test_trigger_in_a_comment_is_ignored(self):
        self.assertEqual(check(BASE + "# no workflow_run here\n"), [])

    def test_new_write_permission(self):
        errors = check(BASE.replace("contents: read", "contents: write"))
        self.assertTrue(any("write permission" in e for e in errors))
        self.assertTrue(check(BASE.replace("contents: read", "pull-requests: write")))
        self.assertTrue(check(BASE.replace("permissions:\n  contents: read", "permissions: write-all")))

    def test_moving_an_existing_write_permission_is_fine(self):
        before = BASE.replace("contents: read", "contents: write")
        after = before.replace("      - run: echo hi", "      - run: echo moved")
        self.assertEqual(check(after, before), [])

    def test_new_secret(self):
        after = BASE + "        env:\n          TOKEN: ${{ secrets.DEPLOY_TOKEN }}\n"
        errors = check(after)
        self.assertEqual(len(errors), 1)
        self.assertIn("DEPLOY_TOKEN", errors[0])
        self.assertEqual(check(after, after), [])

    def test_secret_with_brackets(self):
        self.assertTrue(check(BASE + "        env:\n          T: ${{ secrets['X'] }}\n"))

    def test_untrusted_text_in_a_command(self):
        after = BASE.replace("echo hi", 'echo "${{ github.event.pull_request.title }}"')
        errors = check(after)
        self.assertEqual(len(errors), 1)
        self.assertIn("env:", errors[0])
        self.assertTrue(check(BASE.replace("echo hi", "git checkout ${{ github.head_ref }}")))

    def test_untrusted_text_through_env_is_fine(self):
        after = BASE + "        env:\n          TITLE: ${{ github.event.pull_request.title }}\n"
        self.assertEqual(check(after), [])

    def test_untrusted_text_as_the_whole_run_line(self):
        self.assertTrue(check(BASE.replace("- run: echo hi", "- run: ${{ github.head_ref }}")))
        self.assertTrue(check(BASE + "        with:\n          script: ${{ github.event.issue.body }}\n"))

    def test_secrets_inherit_is_a_new_secret(self):
        after = BASE + "  call:\n    uses: ./.github/workflows/other.yml\n    secrets: inherit\n"
        errors = check(after)
        self.assertEqual(len(errors), 1)
        self.assertIn("inherit", errors[0])
        self.assertEqual(check(after, after), [])

    def test_trusted_event_fields_are_fine(self):
        self.assertEqual(check(BASE.replace("echo hi", "echo ${{ github.event.pull_request.number }}")), [])


class ReadAsYaml(unittest.TestCase):
    """Cases a line-by-line reading got wrong (CodeRabbit on PR 280)."""

    def test_hash_inside_a_run_value_is_not_a_comment(self):
        # In a block scalar, ` #` is text: Actions puts the title into the script.
        after = BASE.replace(
            "      - run: echo hi",
            '      - run: |\n          echo "safe # ${{ github.event.pull_request.title }}"',
        )
        self.assertTrue(any("env:" in e for e in check(after)))

    def test_quoted_uses_key_is_checked(self):
        self.assertTrue(check(BASE + "      - 'uses': actions/checkout@v6\n"))
        self.assertTrue(check(BASE + '      - "uses": actions/checkout@v6\n'))

    def test_any_writable_scope_counts(self):
        errors = check(BASE.replace("contents: read", "artifact-metadata: write"))
        self.assertTrue(any("artifact-metadata" in e for e in errors))

    def test_a_grant_added_on_the_same_line_counts(self):
        before = BASE.replace("permissions:\n  contents: read", "permissions: {contents: write}")
        after = before.replace("{contents: write}", "{contents: write, id-token: write}")
        errors = check(after, before)
        self.assertEqual(len(errors), 1)
        self.assertIn("id-token", errors[0])

    def test_swapping_one_writable_scope_for_another_counts(self):
        before = BASE.replace("contents: read", "contents: write")
        after = BASE.replace("contents: read", "packages: write")
        self.assertTrue(any("packages" in e for e in check(after, before)))

    def test_a_job_grant_counts_even_when_the_workflow_has_it(self):
        before = BASE.replace("contents: read", "contents: write")
        after = before.replace(
            "    runs-on: ubuntu-latest\n",
            "    runs-on: ubuntu-latest\n    permissions:\n      contents: write\n",
        )
        self.assertTrue(any("job test" in e for e in check(after, before)))

    def test_event_data_in_a_condition_is_not_a_trigger(self):
        after = BASE.replace(
            "      - run: echo hi",
            "      - run: echo hi\n        if: github.event.workflow_run.head_branch == 'alpha'",
        )
        self.assertEqual(check(after), [])

    def test_trigger_in_a_list_or_a_name(self):
        self.assertTrue(check(BASE.replace("on:\n  pull_request:", "on: [pull_request, workflow_run]")))
        self.assertTrue(check(BASE.replace("on:\n  pull_request:", "on: pull_request_target")))

    def test_mapping_shaped_text_inside_a_script_is_code(self):
        after = BASE.replace(
            "      - run: echo hi",
            "      - run: |\n          cat <<EOF\n          TITLE: ${{ github.event.pull_request.title }}\n          EOF",
        )
        self.assertTrue(any("env:" in e for e in check(after)))

    def test_untrusted_text_in_a_condition_or_an_input_is_fine(self):
        after = BASE + "        if: ${{ github.head_ref != 'x' }}\n"
        self.assertEqual(check(after), [])
        after = BASE + "        with:\n          title: ${{ github.event.pull_request.title }}\n"
        self.assertEqual(check(after), [])

    def test_a_job_named_env_is_not_an_env_mapping(self):
        after = BASE.replace("  test:\n", "  env:\n").replace(
            "echo hi", 'echo "${{ github.event.pull_request.title }}"'
        )
        self.assertTrue(any("env:" in e for e in check(after)))
        after = BASE + "        with:\n          env: ${{ github.event.pull_request.title }} more\n"
        self.assertTrue(check(after))

    def test_not_yaml_is_an_error(self):
        self.assertTrue(check("jobs: [unclosed\n"))


class Files(unittest.TestCase):
    def git(self, *args: str) -> str:
        return subprocess.run(
            ["git", *args], cwd=self.repo, check=True, capture_output=True, text=True
        ).stdout.strip()

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.repo = self.tmp.name
        self.git("init", "-q")
        self.git("config", "user.email", "ci@example.invalid")
        self.git("config", "user.name", "CI")
        Path(self.repo, "README.md").write_text("hi\n")
        self.git("add", "README.md")
        self.git("commit", "-qm", "base")
        self.base = self.git("rev-parse", "HEAD")

    def tearDown(self):
        self.tmp.cleanup()

    def test_a_submodule_is_reported_not_crashed_on(self):
        # A gitlink to a commit this repository does not have: no blob to measure.
        self.git("update-index", "--add", "--cacheinfo", f"160000,{SHA},vendor/lib")
        self.git("commit", "-qm", "add a submodule")
        cwd = os.getcwd()
        os.chdir(self.repo)
        try:
            errors = pp.check_files(self.base, "HEAD")
        finally:
            os.chdir(cwd)
        self.assertEqual(len(errors), 1)
        self.assertIn("submodule", errors[0])


class Paths(unittest.TestCase):
    def test_workflow_paths(self):
        self.assertTrue(pp.is_workflow(".github/workflows/ci.yml"))
        self.assertTrue(pp.is_workflow(".github/actions/setup/action.yml"))
        self.assertFalse(pp.is_workflow(".github/dependabot.yml"))


if __name__ == "__main__":
    unittest.main()
