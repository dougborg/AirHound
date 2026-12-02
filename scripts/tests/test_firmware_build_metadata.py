"""Exercise the real build script with isolated Git fixtures; no clock waits."""
import os
from pathlib import Path
import subprocess
import tempfile
import unittest


class FirmwareBuildMetadataTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.storage = tempfile.TemporaryDirectory(prefix="airhound-build-metadata-")
        cls.root = Path(cls.storage.name)
        cls.binary = cls.root / "build-script"
        environment = dict(os.environ, RUSTUP_TOOLCHAIN="stable")
        subprocess.run(
            ["rustc", str(Path(__file__).resolve().parents[2] / "build.rs"), "-o", str(cls.binary)],
            check=True, env=environment, capture_output=True,
        )

    @classmethod
    def tearDownClass(cls):
        cls.storage.cleanup()

    def git(self, directory, *arguments):
        return subprocess.check_output(
            ["git", "-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid",
             "-c", "commit.gpgsign=false", "-C", str(directory), *arguments],
            text=True, stderr=subprocess.DEVNULL,
        ).strip()

    def repository(self, name):
        directory = self.root / name
        directory.mkdir()
        self.git(directory, "init")
        (directory / "Cargo.toml").write_text("[package]\nname='fixture'\nversion='0.0.0'\n")
        self.git(directory, "add", "Cargo.toml")
        self.git(directory, "commit", "-m", "fixture")
        return directory

    def metadata(self, directory):
        output = subprocess.check_output([str(self.binary)], cwd=directory, text=True)
        return dict(line.removeprefix("cargo:rustc-env=").split("=", 1)
                    for line in output.splitlines() if line.startswith("cargo:rustc-env="))

    def test_tracked_checkout_and_dirty_worktree(self):
        repository = self.repository("tracked")
        revision = self.git(repository, "rev-parse", "HEAD")
        self.assertEqual(self.metadata(repository), {
            "AIRHOUND_FIRMWARE_REVISION": revision, "AIRHOUND_FIRMWARE_DIRTY": "false"})
        worktree = self.root / "linked"
        self.git(repository, "worktree", "add", "--detach", str(worktree))
        (worktree / "Cargo.toml").write_text("changed\n")
        self.assertEqual(self.metadata(worktree), {
            "AIRHOUND_FIRMWARE_REVISION": revision, "AIRHOUND_FIRMWARE_DIRTY": "true"})

    def test_archive_inside_unrelated_repository_is_unknown(self):
        repository = self.repository("enclosing")
        archive = repository / "archive"
        archive.mkdir()
        (archive / "Cargo.toml").write_text("untracked archive\n")
        self.assertEqual(self.metadata(archive), {
            "AIRHOUND_FIRMWARE_REVISION": "unknown", "AIRHOUND_FIRMWARE_DIRTY": "unknown"})

    def test_archive_without_git_is_unknown(self):
        archive = self.root / "standalone"
        archive.mkdir()
        (archive / "Cargo.toml").write_text("archive\n")
        self.assertEqual(self.metadata(archive), {
            "AIRHOUND_FIRMWARE_REVISION": "unknown", "AIRHOUND_FIRMWARE_DIRTY": "unknown"})


if __name__ == "__main__":
    unittest.main()
