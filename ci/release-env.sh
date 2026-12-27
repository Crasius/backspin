# shellcheck shell=sh
# Sourced by ci/build-release.sh: the flags of a release build. A change here gives other builds of
# every dependency, so the release image is built again (ci/release-image.sh, its key).
#
# A static C runtime: a fresh Windows need not have the Visual C++ redistributable. Its libraries name
# debug files that only Microsoft has (LNK4099), and the release build strips debug info. The flags go
# through the target's variable: cargo-xwin sets that one, and RUSTFLAGS would replace it.
target=x86_64-pc-windows-msvc
export "CARGO_TARGET_$(echo "$target" | tr 'a-z-' 'A-Z_')_RUSTFLAGS=-C target-feature=+crt-static -C link-arg=/IGNORE:4099"
