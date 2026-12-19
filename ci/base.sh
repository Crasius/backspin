#!/bin/sh
# Prints the commit a job compares HEAD with, present in the clone, or nothing when there is none:
# a merge request's diff base, else the commit before the push (in main's child pipeline the
# parent's, PUSH_BEFORE_SHA from ci/main-scope.sh). A tag, a new branch or a pipeline started by
# hand has none, and the caller checks the whole workspace. The clone is shallow (GIT_DEPTH), so a
# base outside it is fetched alone (docs/release.md, Checks).
set -eu
base="${CI_MERGE_REQUEST_DIFF_BASE_SHA:-${PUSH_BEFORE_SHA:-${CI_COMMIT_BEFORE_SHA:-}}}"
case "$base" in
    '' | 0000000000000000000000000000000000000000) exit 0 ;;
esac
if ! git cat-file -e "$base^{commit}" 2> /dev/null; then
    git fetch --quiet --no-tags --depth=1 origin "$base" > /dev/null 2>&1 || true
fi
git cat-file -e "$base^{commit}" 2> /dev/null && echo "$base"
true
