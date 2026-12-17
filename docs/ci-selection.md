# How CI chooses Rust checks

CI and Coverage and fuzzing still start for every eligible pull request and push
to main. Each workflow's selection job lists the selected suites in its summary.
Open a matrix check to see whether it ran or reported “No relevant changes”.
Required matrix names stay the same. Unaffected macOS entries report from
Ubuntu, and unaffected firmware entries use a small Ubuntu container.

| Changed paths | Expensive checks selected |
| --- | --- |
| Root README.md, CONTRIBUTING.md, AGENTS.md, CHANGELOG.md, Markdown under docs/, or website/ | None |
| Rust sources under hostd/src/ or hostd/tests/ | hostd tests, lint and coverage |
| Rust sources under drivers/mt7610u/src/ or drivers/mt7610u/tests/ | Driver coverage |
| Rust sources under firmware-std/src/ | Both firmware build matrices and their usual downstream checks |
| Rust sources under fuzz/fuzz_targets/ | Both fuzz targets |
| Anything else | All |

Changes combine across rows. Rust formatting and dependency audit run unless
only the first row changed. Workflow lint, scripts, schemas and pull request
commit checks remain active. Independent workflows such as Website and the
driver's own validation keep their triggers. Skipped firmware builds produce
no artifacts, simulation, preview packages or preview comment for that run. A comment
from an earlier revision can still link to that revision’s artifacts.

The selector in `.github/scripts/select_ci.py` uses full Git history and compares
the merge base to the PR head, or the push's before and after revisions. It
counts both sides of renames and includes deletions. Empty or unavailable
diffs, scheduled runs and manual runs select everything. A failed selector
job also leaves expensive checks enabled. Shared code, Cargo manifests and
locks, release metadata, CI tooling and fixtures such as the session JSON
files embedded by hostd always select everything.

When adding a dependency on a file in a limited row, update the selector and
its tests together. Run `python3 -B -m unittest discover -s scripts/tests -p test_ci_selection.py`
and `actionlint` from the repository root.
