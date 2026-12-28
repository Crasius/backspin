#!/bin/sh
# Decides what a job of .github/workflows/pull-request.yml checks and writes it as the step's
# outputs. HEAD of a pull request's run is GitHub's merge of the request into main, so the change
# is what HEAD has more than its first parent (needs a clone of depth 2).
#   run    empty when the request changes only documentation (the list of ci/checks.yml,
#          .check-rules): the job ends without a toolchain or a cache
#   scope  the scope for scripts/rust-check.sh: the changed files, or everything on main, by hand
#          and when a file changed that decides how the checks run
# Usage: github-scope.sh <list file>
set -eu
list="${1:?Name the list file.}"
scope=--all
run=1
if [ "${GITHUB_EVENT_NAME:?}" = pull_request ]; then
    mkdir -p "$(dirname "$list")"
    git -c core.quotepath=off diff --name-only --no-renames HEAD^1 HEAD > "$list"
    grep -qvE '^(README|CHANGELOG|CONTRIBUTING|SECURITY)\.md$|^docs/[^/]+\.md$' "$list" || run=
    grep -qE '^(\.github/workflows|ci|scripts)/' "$list" || scope="--files $list"
fi
echo "run=$run" >> "${GITHUB_OUTPUT:?}"
echo "scope=$scope" >> "$GITHUB_OUTPUT"
echo "github-scope: run=${run:-no} scope=$scope"
