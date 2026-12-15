import importlib.util
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

SPEC = importlib.util.spec_from_file_location('package_desktop', Path(__file__).parents[1] / 'package-desktop.py')
MODULE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MODULE)


class ReleaseBuildNumber(unittest.TestCase):
    def test_full_local_history_and_shallow_clone(self):
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp) / 'repo'
            repo.mkdir()
            env = dict(os.environ, GIT_AUTHOR_NAME='Fixture', GIT_AUTHOR_EMAIL='fixture@example.invalid',
                       GIT_COMMITTER_NAME='Fixture', GIT_COMMITTER_EMAIL='fixture@example.invalid',
                       GIT_AUTHOR_DATE='2000-01-01T00:00:00Z', GIT_COMMITTER_DATE='2000-01-01T00:00:00Z')
            def git(*args):
                subprocess.run(['git', '-C', str(repo), *args], env=env, check=True,
                               stdout=subprocess.PIPE, stderr=subprocess.PIPE)
            git('init')
            for i in range(3):
                git('-c', 'commit.gpgsign=false', 'commit', '--allow-empty', '-m', f'fixture {i}')
            original_run = MODULE.run
            with patch.object(MODULE, 'run', side_effect=lambda args: original_run(args, cwd=repo)):
                self.assertEqual(MODULE.release_build_number(), '3')
            shallow = Path(tmp) / 'shallow'
            # file:// forces real shallow semantics without contacting any server.
            git('clone', '--depth=1', repo.as_uri(), str(shallow))
            with patch.object(MODULE, 'run', side_effect=lambda args: original_run(args, cwd=shallow)):
                with self.assertRaisesRegex(ValueError, 'full Git history'):
                    MODULE.release_build_number()

    def test_invalid_counts_and_unknown_shallow_state_fail_closed(self):
        for state, count in [('false', ''), ('false', '0'), ('false', '-1'),
                             ('false', 'abc'), ('false', '٣'), ('unknown', '3')]:
            with patch.object(MODULE, 'run', side_effect=[state, count]):
                with self.assertRaises(ValueError):
                    MODULE.release_build_number()

    def test_bundle_count_must_match_full_history(self):
        MODULE.verify_release_build_number({'CFBundleVersion': '572'}, '572')
        for info in [{}, {'CFBundleVersion': '1'}, {'CFBundleVersion': 572}]:
            with self.assertRaisesRegex(ValueError, 'full Git history'):
                MODULE.verify_release_build_number(info, '572')

    def test_shallow_macos_packaging_refuses_before_creating_output(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / 'output'
            with patch.object(MODULE.platform, 'system', return_value='Darwin'), \
                 patch.object(MODULE.platform, 'machine', return_value='arm64'), \
                 patch.object(MODULE, 'run', return_value='true') as run:
                with self.assertRaisesRegex(ValueError, 'full Git history'):
                    MODULE.build(out)
            run.assert_called_once_with(['git', 'rev-parse', '--is-shallow-repository'])
            self.assertFalse(out.exists())
