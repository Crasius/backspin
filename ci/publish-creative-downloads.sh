#!/bin/sh
# Publishes dist/windows-x64/ as one Creative Downloads release with two Windows x64 downloads
# (docs/release.md, Packages): `BackspinSetup`, the setup that carries the programs and the add-ons,
# and `BackspinPortable`, the programs with the add-ons in `addons2/<id>/`, unpack and run.
# Every add-on of addons/ must be in the portable folder.
# The setup is packed here, from the checked portable folder and `SetupProgram`
# (ci/build-release.sh says why).
# CI variables: CDL_TOKEN (masked, protected; scopes creations:read and packages:publish),
# CDL_CREATION and CDL_VARIANT (protected).
# --dry-run checks and packs everything and stops before the upload.
# Usage: publish-creative-downloads.sh <notes file> [--dry-run]
set -eu
notes="${1:?Name the release notes file.}"
: "${CDL_TOKEN:?Set the masked, protected CI variable CDL_TOKEN.}"
: "${CDL_CREATION:?Set the CI variable CDL_CREATION.}"
: "${CDL_VARIANT:?Set the CI variable CDL_VARIANT.}"
dist=dist/windows-x64

missing() {
    echo "$1 is missing." >&2
    exit 1
}

portable="$dist/BackspinPortable"
setup="$dist/BackspinSetup"
for file in "$portable/Backspin.exe" "$portable/Backspin Recorder.exe" \
    "$portable/Backspin Host.exe" "$portable/Backspin Add-on Compiler.exe" \
    "$portable/THIRD-PARTY-NOTICES.txt" "$dist/SetupProgram/backspin-setup.exe"; do
    [ -f "$file" ] || missing "$file"
done
for dir in addons/*/; do
    id="$(basename "$dir")"
    [ "$id" != examples ] || continue
    # A crate several add-ons share is none itself.
    [ -f "$dir/addon.json" ] || grep -q '^\[package\.metadata\.backspin\]' "$dir/Cargo.toml" || continue
    [ -f "$portable/addons2/$id/addon.json" ] || missing "$portable/addons2/$id/addon.json"
done

mkdir -p "$setup"
cp "$portable/THIRD-PARTY-NOTICES.txt" "$setup/THIRD-PARTY-NOTICES.txt"
sh ci/pack-setup.sh "$dist/SetupProgram/backspin-setup.exe" "$portable" "$setup/Backspin Setup.exe"
# The setup carries a payload: its trailer is the last 24 bytes (ci/pack-setup.sh).
[ "$(tail -c 24 "$setup/Backspin Setup.exe" | head -c 8)" = BSPSETUP ] ||
    missing "the payload of $setup/Backspin Setup.exe"

[ "${2:-}" != --dry-run ] || { ls -lR "$dist"; exit 0; }

cdl -o json publish "$CDL_CREATION" --variant "$CDL_VARIANT" \
    --depot "BackspinSetup:windows:x64=$dist/BackspinSetup" \
    --depot "BackspinPortable:windows:x64=$dist/BackspinPortable" \
    --notes-file "$notes" --cancel-running > publish.json
cat publish.json
