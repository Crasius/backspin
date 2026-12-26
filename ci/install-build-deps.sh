#!/bin/sh
# Unpacks the tools the CI image carries on top of the cargo-xwin image into $BUILD_DEPS
# (ci/image.sh): cargo-about for the license notices and zstd for the image's layers, each pinned
# by its checksum. Nothing goes into the image's own folders: the runner drops every capability.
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

# Debian's own package for the base image's release, from the archive that keeps every version. It
# needs only libraries the base image has. An update runs in the last image, which holds it already.
if [ ! -x "$root/usr/bin/zstd" ]; then
    package="$(mktemp -d)/zstd.deb"
    curl --fail --silent --show-error --location --proto '=https' --output "$package" \
        "https://snapshot.debian.org/archive/debian/20250314T032421Z/pool/main/libz/libzstd/zstd_1.5.7+dfsg-1_amd64.deb"
    echo "6da09b6aad171ef9b50d6a2bb4c62f756b3561aac5e05b452b80516223e5e0f5  $package" | sha256sum -c -
    dpkg-deb --fsys-tarfile "$package" | tar --no-same-owner -xf - -C "$root" ./usr/bin
    rm -rf "$(dirname "$package")"
fi
"$root/usr/bin/zstd" --version
