#!/bin/sh
# Builds the image of the release builds, $CI_REGISTRY_IMAGE/ci/release:<tag>: the CI image
# (ci/image.sh) plus one layer with every dependency compiled for the release profile, in a build
# folder of its own ($CARGO_TARGET_DIR, /opt/release-target). A release changes the workspace's
# version and with it every crate of its own, so only the dependencies can be compiled ahead of it
# (ci/build-release.sh). The checks run in the CI image without that layer, which they never read.
# The image's key covers what those builds depend on: the external packages of Cargo.lock, every
# manifest without the workspace's own version, the toolchain, the flags and the image's own scripts.
# An image with the same key stays, so most runs end here after a few seconds. An image with an older
# key stays correct too: cargo compiles what it lacks.
# `latest` is protected as the CI image's is: only main pushes it, with the deploy token. The job
# runs in the CI image, and the layer goes onto that image with crane.
# Usage: release-image.sh <tag>
set -eu
tag="${1:?Name the image tag.}"
root="${CARGO_TARGET_DIR:?}"
base="${CI_REGISTRY_IMAGE:?}/ci:${CI_IMAGE_TAG:?}"
image="$CI_REGISTRY_IMAGE/ci/release:$tag"

section() { printf '\n== release image: %s (%s)\n' "$1" "$(date -u +%T)"; }

section key
key="$({
    # A package without `source` is the workspace's own: its version is not an input.
    awk 'BEGIN { RS = ""; ORS = "\n\n" } !/\nsource = /{ sub(/\nversion = "[^"]*"/, "") } { print }' Cargo.lock
    git -c core.quotepath=off ls-files -- '*Cargo.toml' | while read -r manifest; do
        echo "$manifest"
        sed '/^version = /d' "$manifest"
    done
    git ls-files -s -- .cargo rust-toolchain.toml ci/image.yml \
        ci/release-env.sh ci/release-image.sh ci/split-builds.py
} | sha256sum | cut -d' ' -f1)"
echo "$key"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
# The version and checksum of ci/image.sh; change both together.
crane_version=0.22.1
curl --fail --silent --show-error --location --proto '=https' --output "$work/crane.tar.gz" \
    "https://github.com/google/go-containerregistry/releases/download/v$crane_version/go-containerregistry_Linux_x86_64.tar.gz"
echo "0ab7a1d6932a213aed964ce97666c3077fe691c8606413674a8b3e0b9ec4cda0  $work/crane.tar.gz" | sha256sum -c -
tar --no-same-owner -xzf "$work/crane.tar.gz" -C "$work" crane
if [ "$tag" = latest ]; then
    user="${CI_IMAGE_PUSH_USER:?latest is pushed by main only, with the protected deploy token}"
    password="${CI_IMAGE_PUSH_TOKEN:?latest is pushed by main only, with the protected deploy token}"
else
    user="${CI_REGISTRY_USER:?}" password="${CI_REGISTRY_PASSWORD:?}"
fi
printf '%s' "$password" | "$work/crane" auth login "${CI_REGISTRY:?}" --username "$user" --password-stdin
# No image yet is an ordinary answer; any other error shows again at the push.
if "$work/crane" config "$image" > "$work/config"; then
    current="$(python3 -c 'import json, sys; print((json.load(sys.stdin)["config"].get("Labels") or {}).get("backspin.release-key", ""))' < "$work/config")"
    if [ "$current" = "$key" ]; then
        echo "release-image: $image has these dependencies already"
        exit 0
    fi
fi

section builds
programs="app recorder setup"
for dir in crates/addon-*/; do programs="$programs $(basename "$dir")"; done
# shellcheck disable=SC2086 # names without blanks
sh ci/build-release.sh --compile $programs
git rev-parse HEAD > "$root/ci-image-commit"
du -sh "$root"

section layer
python3 -I ci/split-builds.py "$root" "$work/dependencies" "$work/workspace"
printf '%s\0' "${root#/}/ci-image-commit" >> "$work/dependencies"
{
    tar --format=posix --sort=name --owner=0 --group=0 --numeric-owner \
        --pax-option=exthdr.name=%d/PaxHeaders/%f,delete=atime,delete=ctime -C / -cf - \
        --null --no-recursion --files-from="$work/dependencies" && touch "$work/packed"
} | "${BUILD_DEPS:?}/usr/bin/zstd" -q -T4 -6 > "$work/layer.tar.zst"
[ -e "$work/packed" ] || { echo "release-image: packing the layer failed" >&2; exit 1; }
ls -l "$work/layer.tar.zst"

section push
# The label and the layer in one push, so that the name never stands for an image without its key.
"$work/crane" mutate "$base" --platform linux/amd64 --append "$work/layer.tar.zst" \
    --label "backspin.release-key=$key" --label "org.opencontainers.image.revision=$(git rev-parse HEAD)" \
    --tag "$image"
section done
