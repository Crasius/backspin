#!/bin/sh
# The doc build of the merge request pipeline against the Windows target: warnings are errors, private items
# are documented too (rule rust; AGENTS.md, Done). cargo-xwin has no doc command, so its environment
# (the MSVC CRT and SDK of $XWIN_CACHE_DIR, clang-cl, lld-link) is taken over for a plain
# `cargo doc`; ring's build script needs it. Every crate is documented into a folder of its own, so
# that the crates build in parallel (ci/rustdoc-own-folder.sh).
# Needs the CI image and $WINDOWS_TARGET (ci/image.yml).
# Usage: doc.sh <package args: --workspace, or -p <crate> ...>
set -eu
target="${WINDOWS_TARGET:?Name the Windows target.}"
[ "$#" -gt 0 ] || { echo "doc: name the packages: --workspace or -p <crate> ..." >&2; exit 2; }
eval "$(cargo xwin env --target "$target")"
RUSTDOC="$PWD/ci/rustdoc-own-folder.sh" RUSTDOCFLAGS="-D warnings" cargo doc --locked --keep-going --no-deps --document-private-items "$@" --target "$target"
