#!/bin/sh
# The job `addon-build` of a tag addon/<id>/vX.Y.Z: packs this one add-on and writes what is to be
# signed (docs/release.md, An add-on alone). It has no key: whatever compiles here runs the code of
# every dependency, and the key is for ci/addon-publish.sh alone.
# Ends with 76 when the merge request did not check exactly these files (ci/release-proof.sh).
# Leaves dist-addon/: <id>/ with proof.json, release.json and the tool addon-release.
# Needs the release image, whose builds hold the tool's dependencies.
# Usage: addon-build.sh
set -eu
tag="${CI_COMMIT_TAG:?Runs for the tag of an add-on.}"
sh ci/release-proof.sh --checks

id="${tag#addon/}"
id="${id%/v*}"
release="addons/$id/release.json"
[ -f "$release" ] || {
    echo "$release is missing: it says what changed and which Backspin the add-on needs." >&2
    exit 1
}
out=dist-addon
rm -rf "$out"
mkdir -p "$out"
# The flags of the release image's builds.
. ci/release-env.sh
rustup target add wasm32-wasip1
cargo build --locked --release -p backspin-tool
cargo build --locked --release -p addon-release
tools="$(cd "${CARGO_TARGET_DIR:-target}/release" && pwd)"
to="$(cd "$out" && pwd)"
(cd addons && CARGO_TARGET_DIR=target "$tools/cargo-backspin" pack "$id" --to "$to")
cp "$release" "$out/release.json"
cp "$tools/addon-release" "$out/addon-release"
"$out/addon-release" prove "$out/$id" "$out/release.json" "$tag"
find "$out" -type f -exec ls -l {} +
