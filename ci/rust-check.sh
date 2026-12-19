#!/bin/sh
# One cargo pass of the gate against the Windows target, for the whole workspace
# (docs/release.md, Checks):
#   clippy-tests  clippy --all-targets: the libraries with `test-support` on and every test, bench
#                 and example type-checked (rule rust, Check)
#   clippy        the plain clippy pass: the shipped variant
#   doc           the doc build with warnings as errors and private items (ci/doc.sh)
# The CI image holds these passes built for the commit it was made from (ci/image.sh), and
# ci/restore-mtimes.sh dates every file of the checkout that is the same as there back before
# that build. So cargo, by its own fingerprints, checks again exactly the crates whose files
# changed and every crate that depends on one of them, and finds the rest fresh. ci/image.sh runs
# the same commands, so the fingerprints match.
# Usage: rust-check.sh <clippy-tests|clippy|doc>
set -eu
pass="${1:?Name the pass: clippy-tests, clippy or doc.}"
target="${WINDOWS_TARGET:?Name the Windows target.}"

sh ci/restore-mtimes.sh
case "$pass" in
    clippy-tests) cargo xwin clippy --locked --keep-going --workspace --all-targets --target "$target" -- -D warnings ;;
    clippy) cargo xwin clippy --locked --keep-going --workspace --target "$target" -- -D warnings ;;
    doc) sh ci/doc.sh --workspace ;;
    *)
        echo "rust-check: unknown pass $pass" >&2
        exit 2
        ;;
esac
