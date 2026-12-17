# Preview releases

Review the release-please PR, version, lockfiles, changelog and
[hardware limitations](release-status.md) before merging. A merge triggers
publication. The Release workflow uses the existing release App, checks for
a pending draft before proposing another version, builds the release commit
and requires a matching draft before uploading. If a draft remains open,
resolve it before expecting another version proposal on a main push.

The verification job downloads the immutable preview on macOS. It checks
the tag in main history, GitHub sizes and digests, SHA256SUMS, matching driver
sources, revision metadata, ESP partitions and image checksums, app versions
and code signatures. Signature integrity does not establish notarization.
A successful check proposes a catalog-only PR when needed. Review its diff
and website checks before merging. Website deployment follows that merge.

## Recovery

For a failed build, inspect the draft and rerun the failed jobs from the
original workflow. Check the draft tag and commit before retrying. A failed
post-publication check leaves the release public. Investigate any mismatch
before advertising it. Correct defective immutable assets with a new release.

To retry verification and catalog preparation without republishing, run
**Verify published preview** from main with the published tag. A matching
catalog needs no PR. The workflow can reuse an identical single-commit
catalog branch. Investigate any divergent branch manually. It never force pushes.

For a local check use a full clone, macOS, Python 3.12+, gh and a fresh
directory. The scripts test suite also uses Node and rustc.

```sh
tag=airhound-v0.3.0
revision=$(git rev-parse --verify "refs/tags/$tag^{commit}")
dir=$(mktemp -d)
gh release view "$tag" --json assets > "$dir/metadata.json"
gh release download "$tag" --dir "$dir/assets"
python3 scripts/verify-published-release.py "$dir/assets" "$revision" \
  "$(git rev-list --count "$revision")" "${tag#airhound-v}" --metadata "$dir/metadata.json"
```
