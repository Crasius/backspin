#!/bin/sh
# rustdoc for the doc build (ci/doc.sh), with an output folder of its own for every crate. rustdoc
# holds a file lock on its output folder while it merges the crate into the search index and the
# source list all crates there share, and it writes them whole each time. In one folder for the
# workspace the crates therefore wait for each other, and each pays for the size of all: about 10 s
# a crate, one after another, however many cores there are.
# The pipeline builds the docs for their warnings and publishes none. So the output is dropped but
# for the crate's index.html, the one file cargo looks for to find the crate fresh next time.
# Cargo calls this in place of rustdoc (RUSTDOC). Without an output folder or a crate name, as in
# the version query, the call goes to rustdoc as it is.
# Usage: rustdoc-own-folder.sh <rustdoc arguments>
set -eu
out="" name="" previous=""
for argument in "$@"; do
    case "$previous" in
        -o | --out-dir) out="$argument" ;;
        --crate-name) name="$argument" ;;
    esac
    previous="$argument"
done
if [ -z "$out" ] || [ -z "$name" ]; then exec rustdoc "$@"; fi

own="$(mktemp -d)"
trap 'rm -rf "$own"' EXIT
count=$#
previous=""
for argument in "$@"; do
    case "$previous" in
        -o | --out-dir) set -- "$@" "$own" ;;
        *) set -- "$@" "$argument" ;;
    esac
    previous="$argument"
done
shift "$count"
rustdoc "$@"
mkdir -p "$out/$name"
mv "$own/$name/index.html" "$out/$name/index.html"
