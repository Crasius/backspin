#!/bin/sh
# Cross-builds the release programs on the Linux runner into dist/windows-x64/, one folder per
# portable download that ci/publish-creative-downloads.sh publishes: `BackspinPortable` holds the
# programs with the add-ons in `addons2\<id>\`, as scripts/ship.ps1 places them, but without the
# paid Backspin Cloud, and `BackspinPortableWithCloud` is the same with every add-on.
# docs/release.md says why it is built this way.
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
#   app          Backspin.exe, and the notices of everything that ships
#   recorder     Backspin Recorder.exe
#   host         Backspin Host.exe
#   compiler     Backspin Add-on Compiler.exe
#   addons       a package of every add-on in addons/, without its machine code: that is this
#                runner's, so the user's PC makes its own with the compiler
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
    for part in app recorder host compiler addons setup; do
        [ -d "$parts/$part" ] || { echo "$parts/$part is missing: the part was not built." >&2; exit 1; }
    done
    output=dist/windows-x64
    rm -rf "$output"
    base="$output/BackspinPortable"
    with_cloud="$output/BackspinPortableWithCloud"
    mkdir -p "$base"
    cp -R "$parts/app/." "$parts/recorder/." "$parts/host/." "$parts/compiler/." "$base/"
    cp -R "$parts/addons" "$base/addons2"
    cp -R "$base" "$with_cloud"
    rm -r "$base/addons2/backspin-cloud"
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
[ $# -gt 0 ] || { echo "build-release: name parts (app, recorder, host, compiler, addons, setup, store) or assemble." >&2; exit 2; }

# Sets $target and the release flags.
. ci/release-env.sh
release="${CARGO_TARGET_DIR:-target}/$target/release"

rustup show active-toolchain || rustup toolchain install
rustup target add "$target"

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

# A program built for tests takes the signature of a key everybody can read
# (crates/bsp-store/src/packages/proof/testing.rs). None of them is ever shipped.
refuse_test_key() {
    if od -An -v -tx1 "$1" | tr -d ' \n' | grep -q d75a980182b10ab7; then
        echo "build-release: $1 holds the key of the tests: it was built with test-support." >&2
        exit 1
    fi
}

# Every add-on's package, made by the tool that runs here.
pack_addons() {
    rustup target add wasm32-wasip1
    cargo build --locked --release -p backspin-tool
    tool="$(cd "${CARGO_TARGET_DIR:-target}/release" && pwd)/cargo-backspin"
    to="$(cd "$out" && pwd)"
    (cd addons && CARGO_TARGET_DIR=target "$tool" pack --all --to "$to")
}

for part in "$@"; do
    echo "== $part ($(date -u +%T))"
    if [ -n "$compile_only" ]; then
        case "$part" in
            compiler) compile bsp-addon-compile ;;
            addons) cargo build --locked --release -p backspin-tool ;;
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
            # The notices are the committed file the app embeds (scripts/notices.sh), which the
            # check job holds current. They cover every program and add-on, and the setup too,
            # whose copy stays beside them for Apps & Features.
            cp assets/notices/THIRD-PARTY-NOTICES.txt "$out/THIRD-PARTY-NOTICES.txt"
            ;;
        recorder)
            compile bsp-recorder
            cp "$release/backspin-recorder.exe" "$out/Backspin Recorder.exe"
            ;;
        host)
            compile bsp-host
            cp "$release/backspin-host.exe" "$out/Backspin Host.exe"
            ;;
        compiler)
            compile bsp-addon-compile
            cp "$release/backspin-addon-compile.exe" "$out/Backspin Add-on Compiler.exe"
            ;;
        addons) pack_addons ;;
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
    for program in "$out"/*.exe; do
        [ ! -e "$program" ] || refuse_test_key "$program"
    done
    find "$out" -type f -exec ls -l {} +
done
