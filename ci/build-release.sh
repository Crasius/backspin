#!/bin/sh
# Cross-builds the release programs on the Linux runner into dist/windows-x64/, one folder per
# portable download that ci/publish-creative-downloads.sh publishes: `BackspinPortable` holds the
# base with the add-ons in `addons\<id>\`, as scripts/ship.ps1 places them, but without the paid
# Backspin Cloud, and `BackspinPortableWithCloud` is the same with every add-on. docs/release.md
# says why it is built this way.
# `SetupProgram` holds the setup without a payload. The publish appends the portable folders to
# it: packed here, each setup would carry its folder a second time, and the job's artifact would
# be too large for GitLab.
# `BackspinStore` is the portable folder with the store build of the app, which shows no tip link.
# Each part is built in the merge request that sets a new version, in jobs side by side
# (.gitlab-ci.yml, release-part), and the tag's publish takes the parts from there
# (ci/release-proof.py). A part leaves its files in dist-parts/<part>/; `assemble` compiles nothing
# and lays them out as dist/windows-x64/.
# A part needs the CI image or the release image, which holds the dependencies already compiled
# (ci/release-image.sh); `assemble` needs only a shell.
# Usage: build-release.sh <part>...             builds these parts, one after the other
#        build-release.sh --compile <part>...   only compiles them (ci/release-image.sh)
#        build-release.sh assemble [<tag>]      dist/windows-x64/ from the parts
#   app          Backspin.exe, and the base's notices
#   recorder     Backspin Recorder.exe
#   addon-<id>   the add-on crates/addon-<id>
#   setup        the setup's program
#   store        Backspin.exe for the store channel; `assemble` takes it when it is there
# A tag vX.Y.Z must match the version of Cargo.toml.
set -eu
parts=dist-parts
version="$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\([^"]*\)".*/\1/p' Cargo.toml)"
[ -n "$version" ] || { echo "Cargo.toml names no version in [workspace.package]." >&2; exit 1; }

if [ "${1:-}" = assemble ]; then
    tag="${2:-}"
    if [ -n "$tag" ] && [ "$tag" != "v$version" ]; then
        echo "The tag $tag does not match the version $version in Cargo.toml." >&2
        exit 1
    fi
    for part in app recorder setup; do
        [ -d "$parts/$part" ] || { echo "$parts/$part is missing: the part was not built." >&2; exit 1; }
    done
    output=dist/windows-x64
    rm -rf "$output"
    base="$output/BackspinPortable"
    with_cloud="$output/BackspinPortableWithCloud"
    mkdir -p "$base"
    cp -R "$parts/app/." "$parts/recorder/." "$base/"
    cp -R "$base" "$with_cloud"
    mkdir -p "$base/addons" "$with_cloud/addons"
    for dir in crates/addon-*/; do
        crate="$(basename "$dir")"
        id="${crate#addon-}"
        [ -d "$parts/$crate" ] || {
            echo "$crate has no build: add it to the parts of release-part in .gitlab-ci.yml." >&2
            exit 1
        }
        cp -R "$parts/$crate" "$with_cloud/addons/$id"
        [ "$id" = backspin-cloud ] || cp -R "$parts/$crate" "$base/addons/$id"
    done
    # The setup's program, still without a payload (header).
    cp -R "$parts/setup" "$output/SetupProgram"
    # The store folder: only Backspin.exe differs from the portable folder (docs/release.md). Not
    # published to Creative Downloads, and no publish waits for its build.
    if [ -d "$parts/store" ]; then
        cp -R "$base" "$output/BackspinStore"
        cp "$parts/store/Backspin.exe" "$output/BackspinStore/Backspin.exe"
    fi
    find "$output" -type f -exec ls -l {} +
    exit 0
fi

compile_only=
if [ "${1:-}" = --compile ]; then
    compile_only=true
    shift
fi
[ $# -gt 0 ] || { echo "build-release: name parts (app, recorder, addon-<id>, setup, store) or assemble." >&2; exit 2; }

# Sets $target and the release flags.
. ci/release-env.sh
release="${CARGO_TARGET_DIR:-target}/$target/release"

rustup show active-toolchain || rustup toolchain install
rustup target add "$target"

# Each add-on's manifest names the version its program reports; scripts/set-version.ps1
# sets both. Checked before anything builds.
for manifest in crates/addon-*/addon.json; do
    manifest_version="$(sed -n 's/^  "version": *"\([^"]*\)".*/\1/p' "$manifest" | head -n 1)"
    [ "$manifest_version" = "$version" ] || {
        echo "$manifest names version '$manifest_version', Cargo.toml $version: run scripts/set-version.ps1 (docs/release.md)." >&2
        exit 1
    }
done

# The settings' About names the build's commit and day (crates/bsp-app/build.rs). The day is the
# one the pipeline started on, in UTC, so that parts built around midnight agree.
BSP_BUILD_COMMIT="$(git rev-parse --short=9 HEAD)"
BSP_BUILD_DATE="$(date -u -d "${CI_PIPELINE_CREATED_AT:-now}" +%F)"
export BSP_BUILD_COMMIT BSP_BUILD_DATE

# One program in a build of its own, as scripts/ship.ps1 builds them: its features never unify into
# another program's.
compile() {
    cargo xwin build --locked --release -p "$1" --target "$target"
}

# Reads a text field of an add-on's manifest.
# Usage: field <manifest> <name>
field() {
    sed -n 's/^ *"'"$2"'": *"\([^"]*\)".*/\1/p' "$1" | head -n 1
}

# crates/addon-<id>/addon.json names the program (scripts/ship.ps1, header).
build_addon() {
    id="${part#addon-}"
    manifest="crates/$part/addon.json"
    [ -f "$manifest" ] || { echo "$part has no addon.json." >&2; exit 1; }
    manifest_id="$(field "$manifest" id)"
    exe="$(field "$manifest" exe)"
    [ "$manifest_id" = "$id" ] || {
        echo "$manifest names id '$manifest_id', the folder says '$id'." >&2
        exit 1
    }
    case "$exe" in
        */* | *\\*) echo "$manifest: exe '$exe' must be a file name." >&2; exit 1 ;;
        'Backspin '*.exe) ;;
        *) echo "$manifest: exe '$exe' must be a file name starting with 'Backspin '." >&2; exit 1 ;;
    esac
    # The notices need only the manifests, so they are written while the add-on compiles.
    sh scripts/notices.sh --addon "$part" "$exe" "$out/THIRD-PARTY-NOTICES.txt" &
    notices=$!
    compile "$part"
    wait "$notices"
    cp "$manifest" "$out/addon.json"
    cp "$release/backspin-$part.exe" "$out/$exe"
}

for part in "$@"; do
    echo "== $part ($(date -u +%T))"
    if [ -n "$compile_only" ]; then
        case "$part" in
            addon-*) compile "$part" ;;
            *) compile "bsp-$part" ;;
        esac
        continue
    fi
    out="$parts/$part"
    rm -rf "$out"
    mkdir -p "$out"
    case "$part" in
        app)
            compile bsp-app
            cp "$release/backspin.exe" "$out/Backspin.exe"
            # The base's notices are the committed file the app embeds (scripts/notices.sh), which
            # the check job holds current. They cover the setup too, whose copy stays beside the
            # base for Apps & Features.
            cp assets/notices/THIRD-PARTY-NOTICES.txt "$out/THIRD-PARTY-NOTICES.txt"
            ;;
        recorder)
            compile bsp-recorder
            cp "$release/backspin-recorder.exe" "$out/Backspin Recorder.exe"
            ;;
        addon-*) build_addon ;;
        setup)
            compile bsp-setup
            cp "$release/backspin-setup.exe" "$out/backspin-setup.exe"
            ;;
        store)
            # The app built for the store channel, which shows no tip link.
            export BSP_CHANNEL=store
            compile bsp-app
            unset BSP_CHANNEL
            cp "$release/backspin.exe" "$out/Backspin.exe"
            ;;
        *)
            echo "build-release: unknown part $part" >&2
            exit 2
            ;;
    esac
    find "$out" -type f -exec ls -l {} +
done
