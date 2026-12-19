#!/bin/sh
# Unpacks the tools the CI image carries on top of the cargo-xwin image into $BUILD_DEPS
# (ci/image.sh; docs/release.md, CI image): cargo-about for the license notices, pinned by its
# checksum. Nothing goes into the image's own folders: the runner drops every capability
# (docs/release.md, Runner).
# Usage: install-build-deps.sh
set -eu
root="${BUILD_DEPS:?Name the folder to unpack into.}"
mkdir -p "$root/usr/bin"

cargo_about="cargo-about-0.9.3-x86_64-unknown-linux-musl"
download="$(mktemp -d)/$cargo_about.tar.gz"
curl --fail --silent --show-error --location --proto '=https' --output "$download" \
    "https://github.com/EmbarkStudios/cargo-about/releases/download/0.9.3/$cargo_about.tar.gz"
echo "3ad1e94ea1e63d69d1961f4fb15ccbbe9575d906111f96d2cb4dce6df48f71b4  $download" | sha256sum -c -
tar --no-same-owner -xzf "$download" -C "$root/usr/bin" --strip-components=1 "$cargo_about/cargo-about"
rm -rf "$(dirname "$download")"
