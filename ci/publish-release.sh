#!/bin/sh
# The tag's job `creative-downloads`: takes the release programs of the merge request the tag's
# commit came from (ci/release-proof.sh), lays them out, packs the setups and publishes.
# When that merge request did not check and build exactly these files, or a file is gone, it
# publishes nothing and ends with 76: a pipeline that does all of it was started. In that pipeline
# the parts lie in dist-parts/ already.
# Usage: publish-release.sh
set -eu
tag="${CI_COMMIT_TAG:?Runs for a release tag.}"

sh ci/release-proof.sh
sh ci/release-notes.sh "$tag" > release-notes.md
sh ci/build-release.sh assemble "$tag"
sh ci/publish-creative-downloads.sh release-notes.md
