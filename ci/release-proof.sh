#!/bin/sh
# Asks GitLab whether the merge request of the tagged commit checked exactly the tagged files, and
# fetches what it built (ci/release-proof.py). When it did not, or a file is gone, this starts a
# pipeline for the tag that runs every check and builds everything itself, and ends with 76, which
# .gitlab-ci.yml shows as a warning. In that pipeline PROVE is `all` and there is nothing to ask.
# Usage: release-proof.sh [--checks]
set -eu
tag="${CI_COMMIT_TAG:?Runs for a release tag.}"
[ "${PROVE:-}" != all ] || exit 0

code=0
python3 -I ci/release-proof.py "$@" || code=$?
case "$code" in
    0) ;;
    3)
        echo "release-proof: a new pipeline checks, builds and publishes $tag"
        printf 'token=%s&ref=%s' "${CI_JOB_TOKEN:?}" "$tag" |
            curl --fail --silent --show-error --max-time 30 --output /dev/null --data-binary @- \
                "${CI_API_V4_URL:?}/projects/${CI_PROJECT_ID:?}/trigger/pipeline"
        exit 76
        ;;
    *) exit "$code" ;;
esac
