#!/bin/sh
# Cross-builds the release programs on the Linux runner into dist/windows-x64/, one folder per
# Creative Downloads download, the folders ci/publish-creative-downloads.sh publishes:
# `BackspinPortable` holds the base with the add-ons in `addons\<id>\`, as scripts/ship.ps1
# places them, but without the paid Backspin Cloud, and `BackspinSetup` holds `Backspin Setup.exe`
# with that same folder appended as its payload (ci/pack-setup.sh). `BackspinPortableWithCloud` and
# `BackspinSetupWithCloud` are the same with every add-on. docs/release.md says why it is built
# this way.
# `BackspinStore` is the portable folder with the store build of the app, which shows no tip link.
# Needs the CI image (ci/image.sh).
# Usage: build-release.sh [<tag>]
# A tag vX.Y.Z must match the version of Cargo.toml.
set -eu
tag="${1:-}"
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

# The settings' About names the build's commit and day (crates/bsp-app/build.rs).
BSP_BUILD_COMMIT="$(git rev-parse --short=9 HEAD)"
BSP_BUILD_DATE="$(date -u +%F)"
export BSP_BUILD_COMMIT BSP_BUILD_DATE

output="dist/windows-x64"
rm -rf "$output"
mkdir -p "$output"

# The base: both programs in one build, as scripts/ship.ps1 builds them.
cargo xwin build --locked --release -p bsp-app -p bsp-recorder --target "$target"
base="$output/BackspinPortable"
mkdir -p "$base"
cp "$release/backspin.exe" "$base/Backspin.exe"
cp "$release/backspin-recorder.exe" "$base/Backspin Recorder.exe"
# The base's notices are the committed file the app embeds (scripts/notices.sh), which the
# check job holds current. They cover the setup too, whose copy stays beside the base for Apps &
# Features.
cp assets/notices/THIRD-PARTY-NOTICES.txt "$base/THIRD-PARTY-NOTICES.txt"
with_cloud="$output/BackspinPortableWithCloud"
cp -R "$base" "$with_cloud"

# Each add-on in a build of its own, so that its features never unify into the base, into
# its package beside the base: crates/addon-<id>/addon.json names the program (scripts/ship.ps1,
# header).
for dir in crates/addon-*/; do
    crate="$(basename "$dir")"
    id="${crate#addon-}"
    manifest="$dir/addon.json"
    [ -f "$manifest" ] || {
        echo "$crate has no addon.json." >&2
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
    cargo xwin build --locked --release -p "$crate" --target "$target"
    package="$with_cloud/addons/$id"
    mkdir -p "$package"
    cp "$manifest" "$package/addon.json"
    cp "$release/backspin-$crate.exe" "$package/$exe"
    sh scripts/notices.sh --addon "$crate" "$exe" "$package/THIRD-PARTY-NOTICES.txt"
    [ "$id" = backspin-cloud ] || {
        mkdir -p "$base/addons"
        cp -R "$package" "$base/addons/$id"
    }
done

# The setups: the program built once, then each portable folder appended as its payload. A setup's
# notices are those of everything it carries.
cargo xwin build --locked --release -p bsp-setup --target "$target"
for variant in "" WithCloud; do
    portable="$output/BackspinPortable$variant"
    setup="$output/BackspinSetup$variant"
    mkdir -p "$setup"
    sh ci/pack-setup.sh "$release/backspin-setup.exe" "$portable" "$setup/Backspin Setup.exe"
    cat "$portable/THIRD-PARTY-NOTICES.txt" "$portable"/addons/*/THIRD-PARTY-NOTICES.txt \
        > "$setup/THIRD-PARTY-NOTICES.txt"
done

# The store build: the portable folder with the app built again for the store channel, which
# shows no tip link. Only Backspin.exe differs (docs/release.md). Not published to Creative
# Downloads.
BSP_CHANNEL=store cargo xwin build --locked --release -p bsp-app --target "$target"
store="$output/BackspinStore"
cp -R "$base" "$store"
cp "$release/backspin.exe" "$store/Backspin.exe"

find "$output" -type f -exec ls -l {} +
