"""Regression tests for the path allowlist and its GitHub Actions consumers."""

import importlib.util
from pathlib import Path
import subprocess
import unittest
from unittest.mock import patch

GITHUB = Path(__file__).resolve().parents[2] / ".github"
spec = importlib.util.spec_from_file_location("select_ci", GITHUB / "scripts/select_ci.py")
ci = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ci)


class SelectionTests(unittest.TestCase):
    def test_prose_and_site_only(self):
        self.assertEqual(ci.select([
            b"README.md", b"CONTRIBUTING.md", b"AGENTS.md", b"CHANGELOG.md",
            b"docs/experimental/new.md", b"website/src/index.astro",
        ]), set())

    def test_leaf_changes_combine(self):
        for path, suite in [
            (b"hostd/src/session.rs", "hostd"),
            (b"drivers/mt7610u/tests/cli.rs", "driver"),
            (b"firmware-std/src/main.rs", "firmware"),
            (b"fuzz/fuzz_targets/frames.rs", "fuzz"),
        ]:
            with self.subTest(path=path):
                self.assertEqual(ci.select([b"docs/README.md", path]), {suite})
                self.assertEqual(ci.select([b"hostd/tests/cli.rs", path]), {"hostd", suite})

    def test_unknown_shared_release_and_tool_changes_force_every_suite(self):
        for path in [
            b"new-component/lib.rs", b"src/lib.rs", b"Cargo.toml", b"Cargo.lock",
            b"hostd/Cargo.toml", b"hostd/crates/airhound-client/src/lib.rs",
            b"rust-toolchain.toml", b"docs/examples/session-linux.json",
            b"docs/test-timing-policy.json", b".github/workflows/ci.yml",
            b".github/scripts/select_ci.py", b".release-please-manifest.json",
            b"scripts/foo.py", b"schemas/example.json", b"signatures/builtin.v2.json",
        ]:
            with self.subTest(path=path):
                self.assertEqual(ci.select([b"website/a", path]), ci.ALL)

    @patch.object(subprocess, "check_output")
    def test_git_ranges_and_rename_out_of_source(self, git):
        base, head = "a" * 40, "b" * 40
        git.return_value = b"src/file\nname.rs\0docs/new.md\0"
        for event, revisions in [
            ("push", [base, head]), ("pull_request", [f"{base}...{head}"])
        ]:
            paths = ci.changed_paths(event, base, head)
            git.assert_called_with([
                "git", "diff", "--no-renames", "--name-only", "-z", *revisions, "--"
            ])
            self.assertEqual(paths, [b"src/file\nname.rs", b"docs/new.md"])
            self.assertEqual(ci.select(paths), ci.ALL)

    @patch.object(subprocess, "check_output")
    def test_empty_missing_and_non_diff_events(self, git):
        for event, base in [
            ("schedule", "a" * 40), ("workflow_dispatch", "a" * 40),
            ("push", "0" * 40), ("pull_request", ""), ("push", "bad"),
        ]:
            self.assertEqual(ci.select(ci.changed_paths(event, base, "b" * 40)), ci.ALL)
        git.assert_not_called()
        git.return_value = b""
        self.assertEqual(ci.select(ci.changed_paths("push", "a" * 40, "b" * 40)), ci.ALL)
        git.side_effect = subprocess.CalledProcessError(1, ["git"])
        with patch("builtins.print"):
            self.assertEqual(ci.select(ci.changed_paths("push", "a" * 40, "b" * 40)), ci.ALL)

    def test_firmware_consumers_require_a_selected_build(self):
        workflow = (GITHUB / "workflows/ci.yml").read_text()
        for job in ("wokwi", "preview-binaries", "preview-binaries-std", "preview-comment"):
            header = workflow.split(f"\n  {job}:\n")[1].split("    steps:")[0]
            self.assertIn("needs: [select,", header)
            self.assertIn("!contains(needs.select.outputs.skip, 'firmware')", header)
