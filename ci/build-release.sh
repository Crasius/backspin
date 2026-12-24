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
# Each part is a job of its own (.gitlab-ci.yml, release-part), so the builds run side by side and
# a release takes as long as its longest one, the base. A part leaves its files in
# dist-parts/<part>/; `assemble` compiles nothing and lays them out as dist/windows-x64/.
# A part needs the CI image (ci/image.sh), `assemble` only a shell.
# Usage: build-release.sh <part> [<tag>]
#   base         Backspin.exe and Backspin Recorder.exe
#   addon-<id>   the add-on crates/addon-<id>
#   setup        the setup's program
#   store        Backspin.exe for the store channel
#   assemble     dist/windows-x64/ from every part
# A tag vX.Y.Z must match the version of Cargo.toml.
set -eu
part="${1:?Name the part: base, addon-<id>, setup, store or assemble.}"
tag="${2:-}"
parts=dist-parts
out="$parts/$part"

if [ "$part" = assemble ]; then
    output=dist/windows-x64
    rm -rf "$output"
    mkdir -p "$output"
    base="$output/BackspinPortable"
    with_cloud="$output/BackspinPortableWithCloud"
    cp -R "$parts/base" "$base"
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
    # published to Creative Downloads.
    cp -R "$base" "$output/BackspinStore"
    cp "$parts/store/Backspin.exe" "$output/BackspinStore/Backspin.exe"
    find "$output" -type f -exec ls -l {} +
    exit 0
fi

target=x86_64-pc-windows-msvc
target_dir="${CARGO_TARGET_DIR:-target}"
release="$target_dir/$target/release"

rustup show active-toolchain || rustup toolchain install
rustup target add "$target"

version="$(cargo pkgid -p bsp-app | sed 's/.*[#@]//')"
if [ -n "$tag" ] && [ "$tag" != "v$version" ]; then
    echo "The tag $tag does not match the version $version in Cargo.toml." >&2
    exit 1
fi
# Each add-on's manifest names the version its program reports; scripts/set-version.ps1
# sets both. Checked before anything builds.
for manifest in crates/addon-*/addon.json; do
    manifest_version="$(sed -n 's/^  "version": *"\([^"]*\)".*/\1/p' "$manifest" | head -n 1)"
    [ "$manifest_version" = "$version" ] || {
        echo "$manifest names version '$manifest_version', Cargo.toml $version: run scripts/set-version.ps1 (docs/release.md)." >&2
        exit 1
    }
done

# A static C runtime: a fresh Windows need not have the Visual C++ redistributable. Its libraries name
# debug files that only Microsoft has (LNK4099), and the release build strips debug info. The flags go
# through the target's variable: cargo-xwin sets that one, and RUSTFLAGS would replace it.
export "CARGO_TARGET_$(echo "$target" | tr 'a-z-' 'A-Z_')_RUSTFLAGS=-C target-feature=+crt-static -C link-arg=/IGNORE:4099"

# The settings' About names the build's commit and day (crates/bsp-app/build.rs). The day is the
# pipeline's (UTC), so that parts built around midnight agree.
BSP_BUILD_COMMIT="$(git rev-parse --short=9 HEAD)"
BSP_BUILD_DATE="${CI_PIPELINE_CREATED_AT:-$(date -u +%F)}"
BSP_BUILD_DATE="${BSP_BUILD_DATE%%T*}"
export BSP_BUILD_COMMIT BSP_BUILD_DATE

rm -rf "$out"
mkdir -p "$out"
case "$part" in
    base)
        # Both programs in one build, as scripts/ship.ps1 builds them.
        cargo xwin build --locked --release -p bsp-app -p bsp-recorder --target "$target"
        cp "$release/backspin.exe" "$out/Backspin.exe"
        cp "$release/backspin-recorder.exe" "$out/Backspin Recorder.exe"
        # The base's notices are the committed file the app embeds (scripts/notices.sh), which the
        # check job holds current. They cover the setup too, whose copy stays beside the base for
        # Apps & Features.
        cp assets/notices/THIRD-PARTY-NOTICES.txt "$out/THIRD-PARTY-NOTICES.txt"
        ;;
    addon-*)
        # Each add-on in a build of its own, so that its features never unify into the base:
        # crates/addon-<id>/addon.json names the program (scripts/ship.ps1, header).
        id="${part#addon-}"
        manifest="crates/$part/addon.json"
        [ -f "$manifest" ] || {
            echo "$part has no addon.json." >&2
            exit 1
        }
        manifest_id="$(sed -n 's/^ *"id": *"\([^"]*\)".*/\1/p' "$manifest" | head -n 1)"
        exe="$(sed -n 's/^ *"exe": *"\([^"]*\)".*/\1/p' "$manifest" | head -n 1)"
        [ "$manifest_id" = "$id" ] || {
            echo "$manifest names id '$manifest_id', the folder says '$id'." >&2
            exit 1
        }
        case "$exe" in
            'Backspin '*.exe) ;;
            *)
                echo "$manifest: exe '$exe' must be a file name starting with 'Backspin '." >&2
                exit 1
                ;;
        esac
        case "$exe" in
            */* | *\*)
                echo "$manifest: exe '$exe' must be a file name." >&2
                exit 1
                ;;
        esac
        cargo xwin build --locked --release -p "$part" --target "$target"
        cp "$manifest" "$out/addon.json"
        cp "$release/backspin-$part.exe" "$out/$exe"
        sh scripts/notices.sh --addon "$part" "$exe" "$out/THIRD-PARTY-NOTICES.txt"
        ;;
    setup)
        cargo xwin build --locked --release -p bsp-setup --target "$target"
        cp "$release/backspin-setup.exe" "$out/backspin-setup.exe"
        ;;
    store)
        # The app built for the store channel, which shows no tip link.
        BSP_CHANNEL=store cargo xwin build --locked --release -p bsp-app --target "$target"
        cp "$release/backspin.exe" "$out/Backspin.exe"
        ;;
    *)
        echo "build-release: unknown part $part" >&2
        exit 2
        ;;
esac
find "$out" -type f -exec ls -l {} +
