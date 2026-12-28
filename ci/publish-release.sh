#!/bin/sh
# The tag's job `creative-downloads`: takes the release programs of the merge request the tag's
# commit came from (ci/release-proof.py), lays them out, packs the setups and publishes.
# When that merge request did not check and build exactly these files, or a file is gone, it
# publishes nothing: it starts a pipeline for the tag that runs every check, builds every part and
# then publishes, and ends with 76, which .gitlab-ci.yml shows as a warning. In that pipeline
# PROVE is `all` and the parts lie in dist-parts/ already.
# Usage: publish-release.sh
set -eu
tag="${CI_COMMIT_TAG:?Runs for a release tag.}"

if [ "${PROVE:-}" != all ]; then
    code=0
    python3 -I ci/release-proof.py || code=$?
    case "$code" in
        0) ;;
        3)
            echo "publish-release: a new pipeline checks, builds and publishes $tag"
            printf 'token=%s&ref=%s' "${CI_JOB_TOKEN:?}" "$tag" |
                curl --fail --silent --show-error --max-time 30 --output /dev/null --data-binary @- \
                    "${CI_API_V4_URL:?}/projects/${CI_PROJECT_ID:?}/trigger/pipeline"
            exit 76
            ;;
        *) exit "$code" ;;
    esac
fi
sh ci/release-notes.sh "$tag" > release-notes.md
sh ci/build-release.sh assemble "$tag"
sh ci/publish-creative-downloads.sh release-notes.md
