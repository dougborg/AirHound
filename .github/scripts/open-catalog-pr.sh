#!/usr/bin/env bash
set -euo pipefail
[[ "$TAG" =~ ^airhound-v[0-9]+\.[0-9]+\.[0-9]+$ ]]
file=website/src/data/releases.json
branch="catalog/$TAG"
title="docs(website): list verified $TAG preview downloads"
git add -- "$file"
git diff --cached --quiet -- "$file" && exit 0
git -c user.name='github-actions[bot]' -c user.email='41898282+github-actions[bot]@users.noreply.github.com' \
  commit -m "$title" -- "$file"

# Never overwrite a contributor's changes, including on retry after a failed PR creation.
remote=(git -c credential.helper= -c 'credential.helper=!gh auth git-credential')
existing=$("${remote[@]}" ls-remote origin "refs/heads/$branch")
if [[ -n "$existing" ]]; then
  "${remote[@]}" fetch origin "refs/heads/$branch"
  base=$(git rev-parse HEAD^)
  git merge-base --is-ancestor FETCH_HEAD^ "$base"
  test "$(git rev-list --count "$base"..FETCH_HEAD)" = 1
  test "$(git show -s --format=%P FETCH_HEAD)" = "$(git rev-parse FETCH_HEAD^)"
  test "$(git diff --name-only FETCH_HEAD^ FETCH_HEAD)" = "$file"
  git diff --exit-code HEAD FETCH_HEAD -- "$file"
else
  "${remote[@]}" push origin "HEAD:refs/heads/$branch"
fi
open=$(gh pr list --base main --head "$branch" --state open --json number --jq 'length')
if [[ "$open" == 0 ]]; then
  gh pr create --base main --head "$branch" --title "$title" \
    --body "Verified published downloads for $TAG in $GITHUB_SERVER_URL/$GITHUB_REPOSITORY/actions/runs/$GITHUB_RUN_ID. Review the catalog and website checks before merging."
fi
