#!/bin/sh
# Fails unless the CI image this job runs in was built from a commit on main: the release build's
# check besides the registry's protection of `latest` (docs/release.md, CI image). The image names
# its commit in $CARGO_TARGET_DIR/ci-image-commit (ci/image.sh). Needs the full history
# (GIT_DEPTH 0).
set -eu
file="${CARGO_TARGET_DIR:?}/ci-image-commit"
[ -f "$file" ] || { echo "check-image-origin: the image names no commit ($file)" >&2; exit 1; }
commit="$(cat "$file")"
branch="${CI_DEFAULT_BRANCH:?}"
git fetch --quiet --no-tags origin "+refs/heads/$branch:refs/remotes/origin/$branch"
if ! git merge-base --is-ancestor "$commit" "origin/$branch" 2> /dev/null; then
    echo "check-image-origin: the image was built from $commit, which is not on $branch" >&2
    exit 1
fi
echo "check-image-origin: the image was built from $commit on $branch"
