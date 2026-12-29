#!/bin/sh
# Publishes dist/windows-x64/ as one Creative Downloads release with four Windows x64 downloads
# (docs/release.md, Packages): `BackspinSetup`, the setup that carries the programs and the add-ons,
# and `BackspinPortable`, the programs with the add-ons in `addons2/<id>/`, unpack and run, both without
# Backspin Cloud; `BackspinSetupWithCloud` and `BackspinPortableWithCloud` with it.
# Every add-on of addons/ must be in both portable folders, Backspin Cloud only in its own.
# The setups are packed here, from the checked portable folders and `SetupProgram`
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

for variant in "" WithCloud; do
    portable="$dist/BackspinPortable$variant"
    setup="$dist/BackspinSetup$variant"
    for file in "$portable/Backspin.exe" "$portable/Backspin Recorder.exe" \
        "$portable/Backspin Host.exe" "$portable/Backspin Add-on Compiler.exe" \
        "$portable/THIRD-PARTY-NOTICES.txt" "$dist/SetupProgram/backspin-setup.exe"; do
        [ -f "$file" ] || missing "$file"
    done
    for dir in addons/*/; do
        id="$(basename "$dir")"
        # A crate several add-ons share is none itself.
        [ -f "$dir/addon.json" ] || grep -q '^\[package\.metadata\.backspin\]' "$dir/Cargo.toml" || continue
        if [ "$id" = backspin-cloud ] && [ -z "$variant" ]; then
            [ ! -e "$portable/addons2/$id" ] || {
                echo "$portable holds Backspin Cloud." >&2
                exit 1
            }
            continue
        fi
        [ -f "$portable/addons2/$id/addon.json" ] || missing "$portable/addons2/$id/addon.json"
    done
    # A setup's notices are those of everything it carries.
    mkdir -p "$setup"
    cp "$portable/THIRD-PARTY-NOTICES.txt" "$setup/THIRD-PARTY-NOTICES.txt"
done

# Both setups at the same time: gzip -9 on one core each is most of this job's own work.
pack() {
    sh ci/pack-setup.sh "$dist/SetupProgram/backspin-setup.exe" "$dist/BackspinPortable$1" \
        "$dist/BackspinSetup$1/Backspin Setup.exe"
}
pack "" &
plain=$!
pack WithCloud
wait "$plain"
for variant in "" WithCloud; do
    setup="$dist/BackspinSetup$variant"
    # The setup carries a payload: its trailer is the last 24 bytes (ci/pack-setup.sh).
    [ "$(tail -c 24 "$setup/Backspin Setup.exe" | head -c 8)" = BSPSETUP ] ||
        missing "the payload of $setup/Backspin Setup.exe"
done

[ "${2:-}" != --dry-run ] || { ls -lR "$dist"; exit 0; }

cdl -o json publish "$CDL_CREATION" --variant "$CDL_VARIANT" \
    --depot "BackspinSetup:windows:x64=$dist/BackspinSetup" \
    --depot "BackspinPortable:windows:x64=$dist/BackspinPortable" \
    --depot "BackspinSetupWithCloud:windows:x64=$dist/BackspinSetupWithCloud" \
    --depot "BackspinPortableWithCloud:windows:x64=$dist/BackspinPortableWithCloud" \
    --notes-file "$notes" --cancel-running > publish.json
cat publish.json
