#!/bin/sh
# Publishes dist/windows-x64/ as one Creative Downloads release with two Windows x64 downloads
# (docs/release.md, Packages): `BackspinSetup`, the setup that carries the base and every
# add-on, and `BackspinPortable`, the base with every add-on in `addons/<id>/`, unpack and run.
# Every add-on of crates/addon-* must be in the portable folder.
# CI variables: CDL_TOKEN (masked, protected; scopes creations:read and packages:publish),
# CDL_CREATION and CDL_VARIANT (protected).
# Usage: publish-creative-downloads.sh <notes file>
set -eu
notes="${1:?Name the release notes file.}"
: "${CDL_TOKEN:?Set the masked, protected CI variable CDL_TOKEN.}"
: "${CDL_CREATION:?Set the CI variable CDL_CREATION.}"
: "${CDL_VARIANT:?Set the CI variable CDL_VARIANT.}"
dist=dist/windows-x64
portable="$dist/BackspinPortable"
setup="$dist/BackspinSetup"

missing() {
    echo "$1 is missing." >&2
    exit 1
}

for file in "$portable/Backspin.exe" "$portable/Backspin Recorder.exe" "$portable/THIRD-PARTY-NOTICES.txt" \
    "$setup/Backspin Setup.exe" "$setup/THIRD-PARTY-NOTICES.txt"; do
    [ -f "$file" ] || missing "$file"
done
for dir in crates/addon-*/; do
    id="$(basename "$dir")"
    id="${id#addon-}"
    exe="$(sed -n 's/^ *"exe": *"\([^"]*\)".*/\1/p' "$dir/addon.json" | head -n 1)"
    for file in addon.json "$exe" THIRD-PARTY-NOTICES.txt; do
        [ -f "$portable/addons/$id/$file" ] || missing "$portable/addons/$id/$file"
    done
done
# The setup carries a payload: its trailer is the last 24 bytes (ci/pack-setup.sh).
[ "$(tail -c 24 "$setup/Backspin Setup.exe" | head -c 8)" = BSPSETUP ] ||
    missing "the payload of $setup/Backspin Setup.exe"

cdl -o json publish "$CDL_CREATION" --variant "$CDL_VARIANT" \
    --depot "BackspinSetup:windows:x64=$setup" \
    --depot "BackspinPortable:windows:x64=$portable" \
    --notes-file "$notes" --cancel-running > publish.json
cat publish.json
