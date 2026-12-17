# Working on AirHound

Start with [Contributing](CONTRIBUTING.md) and the [repository map](docs/repository-layout.md).
Each component has its own build root, toolchain and lockfile conventions.

## Isolate the change

Check `git status --short --branch` and `git worktree list`. Use the assigned
worktree. For parallel tasks, create a separate branch and worktree per change
from the agreed base, e.g. `git worktree add -b fix/topic ../airhound-topic <base>`.
Record the base SHA. Keep unrelated edits intact. After handoff, remove only
your own clean, unneeded worktree with `git worktree remove <path>` from another
checkout. Check for ignored evidence and local files first. Never force removal.

## Verify the behavior

Choose [targeted checks](docs/testing.md) for the affected components and their
consumers. For example, run `cargo +stable test --locked --lib --no-default-features`
for portable Rust or `python3 -B -m unittest discover -s scripts/tests -p test_lab_recording.py`
for recording validation. Check [CI selection](docs/ci-selection.md) when dependencies
cross component boundaries.

Use synthetic fixtures, explicit readiness signals and injected clocks.
Keep elapsed time and scheduler speed out of correctness assertions, including
in helpers. Follow the [timing policy](docs/test-timing-guard.md).

For [hardware validation](docs/attached-hardware-validation.md), confirm operator
authorization, device identity, session ownership and a recovery plan before
live work. Agree on physical actions and stop conditions. Verify resource release
and restored settings afterward. Keep captures, identifiers, coordinates and
flash backups private. Share aggregate results and distinguish offline replay
from observations the operator verified on hardware.

## Review and handoff

Have an independent reviewer challenge the diff against the original requirements.
Ask for a concrete counterexample, especially on error paths, cleanup and data
exposure. Reproduce findings and rerun affected checks after fixes. If independent
review is unavailable, disclose that gap.

Check `git diff --check` and the final file list. Hand off the base and tested
revision, any uncommitted changes, exact commands and working directories,
results, remaining risks and skipped checks with reasons. Use Conventional
Commits and keep each PR focused on one logical change.
