"""Select expensive Rust checks. Only a known, complete diff can skip work."""

import os
import re
import subprocess

ALL = {"core", "hostd", "driver", "firmware", "fuzz"}
# Restrict exceptions to leaf sources. Manifests, shared code and tools run all.
LEAVES = {
    b"hostd/src/": "hostd",
    b"hostd/tests/": "hostd",
    b"drivers/mt7610u/src/": "driver",
    b"drivers/mt7610u/tests/": "driver",
    b"firmware-std/src/": "firmware",
    b"fuzz/fuzz_targets/": "fuzz",
}


def select(paths):
    if not paths:
        return ALL
    selected = set()
    for path in paths:
        if path in (b"README.md", b"CONTRIBUTING.md", b"AGENTS.md", b"CHANGELOG.md"):
            continue
        if path.startswith(b"website/") or (
            path.startswith(b"docs/") and path.endswith(b".md")
        ):
            continue
        for prefix, suite in LEAVES.items():
            if path.startswith(prefix) and path.endswith(b".rs"):
                selected.add(suite)
                break
        else:
            return ALL
    return selected


def changed_paths(event, base, head):
    if event not in ("pull_request", "push") or not all(
        re.fullmatch("[0-9a-f]{40}", sha) and int(sha, 16) for sha in (base, head)
    ):
        return []
    # Three dots exclude changes on main since the PR branched. Pushes include
    # every commit, even after a force push. A rename must select both paths.
    revisions = [f"{base}...{head}"] if event == "pull_request" else [base, head]
    try:
        data = subprocess.check_output(
            ["git", "diff", "--no-renames", "--name-only", "-z", *revisions, "--"]
        )
    except subprocess.CalledProcessError:
        print("::warning::Cannot compute changed paths. Running all checks.")
        return []
    return data.split(b"\0")[:-1]


if __name__ == "__main__":
    paths = changed_paths(
        os.environ["GITHUB_EVENT_NAME"], os.environ["BASE_SHA"], os.environ["HEAD_SHA"]
    )
    selected = select(paths)
    skipped = sorted(ALL - selected)
    if not selected:
        skipped.append("rust")
    with open(os.environ["GITHUB_OUTPUT"], "a") as output:
        print("skip=" + ",".join(skipped), file=output)
    with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as summary:
        suites = ", ".join(sorted(selected)) or "none"
        print(f"Changed paths compared: {len(paths)}. Selected Rust suites: {suites}.", file=summary)
