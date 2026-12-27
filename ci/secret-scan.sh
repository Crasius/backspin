#!/bin/sh
# The secret scan with gitleaks and its default rules; findings are redacted in the job log
# (docs/release.md, Secret scan). A merge request scans its own commits, from its diff base to
# HEAD, and fetches the full history only when the shallow clone does not reach that base; a
# merge request that sets a new version, main and the tags scan the whole history (GIT_DEPTH 0 in
# ci/checks.yml).
set -eu
git config --global --add safe.directory "$CI_PROJECT_DIR"
base="${CI_MERGE_REQUEST_DIFF_BASE_SHA:-}"
if [ -z "$base" ] || [ "${SCAN_HISTORY:-}" = true ]; then
    exec gitleaks git --redact --no-banner --verbose "$CI_PROJECT_DIR"
fi
git merge-base --is-ancestor "$base" HEAD 2> /dev/null || git fetch --quiet --unshallow
exec gitleaks git --redact --no-banner --verbose --log-opts="$base..HEAD" "$CI_PROJECT_DIR"
