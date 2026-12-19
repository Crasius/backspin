#!/bin/sh
# The third-party notices of Backspin's programs, from cargo-about, the one generator
# (docs/release.md, Third-party notices). The base's notices are committed as
# assets/notices/THIRD-PARTY-NOTICES.txt: the app embeds and parses that file for its licences
# dialog (ui-settings, `about::notices`), and ci/build-release.sh copies it beside the base. An
# add-on's notices are written at release time only.
#
#   sh scripts/notices.sh                               writes the base's file
#   sh scripts/notices.sh --check                       fails when the file is not what the lock,
#                                                       the manifests and the texts give
#   sh scripts/notices.sh --addon <crate> <exe> <file>  writes an add-on's notices into <file>
#
# The format, which the app's parser reads (keep both in step):
# - a preamble up to the first block;
# - a program's heading: a line of 80 `#`, `Program: <exe>`, a line of 80 `#`; the license
#   blocks under it are what that program links on x86_64-pc-windows-msvc (ci/about.toml,
#   ci/about.hbs);
# - a license block: a line of 80 `=`, `License: <name> (<SPDX id>)`, a blank line, `Used by:`,
#   one line per package, `  <name> <version> | <its license expression> | <its repository>`,
#   a blank line, the license text;
# - a notice block, for what no crate brings (a font, SDK headers): a line of 80 `=`,
#   `Notice: <title> (<SPDX id>)`, `Source: <url>`, `In: <exe>, <exe>`, a blank line, the text.
#
# cargo-about is the version ci/install-build-deps.sh pins: on PATH (the CI job), else in
# the shared Windows tools directory (scripts/windows-tool.sh). It runs `cargo metadata` and compiles nothing.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
target=x86_64-pc-windows-msvc
base_file=assets/notices/THIRD-PARTY-NOTICES.txt
version=$(sed -n 's/^cargo_about="cargo-about-\([0-9.]*\)-.*/\1/p' ci/install-build-deps.sh)
[ -n "$version" ] || { echo "notices: no cargo-about version in ci/install-build-deps.sh" >&2; exit 1; }
find_about() {
    if command -v cargo-about > /dev/null 2>&1 && cargo-about --version 2> /dev/null | grep -qx "cargo-about $version"; then
        echo cargo-about
    else
        sh scripts/windows-tool.sh cargo-about "$version"
    fi
}

# Opens a notices file with what every program of Backspin contains.
# Usage: start_notices <file>
start_notices() {
    cat > "$1" << 'TEXT'
The programs of Backspin use the third-party software listed here. Each program's section
holds the licenses of what it links, each with the packages it applies to and the place to get
their source code; the notices after them cover what no package brings.

Every program also contains the Rust standard library (MIT OR Apache-2.0,
https://github.com/rust-lang/rust) and the Microsoft C runtime, linked statically.

TEXT
}

# Appends a program's heading and the licenses of what <crate> links on the target.
# Usage: append_program <file> <crate> <exe>
append_program() {
    {
        printf '################################################################################\n'
        printf 'Program: %s\n' "$3"
        printf '################################################################################\n'
    } >> "$1"
    part="$(mktemp)"
    "$about" generate --locked --config ci/about.toml --manifest-path "crates/$2/Cargo.toml" \
        --target "$target" -o "$part" ci/about.hbs
    # Some crates ship their license texts with CRLF; git stores the file with LF only
    # (.gitattributes), so the file has LF only on every host and the drift check compares alike.
    tr -d '\r' < "$part" >> "$1"
    rm -f "$part"
}

# Appends a license that no crate brings.
# Usage: append_notice <file> <title (SPDX id)> <source> <programs> <license file>
append_notice() {
    [ -f "$5" ] || { echo "notices: $5 is missing" >&2; exit 1; }
    {
        printf '================================================================================\n'
        printf 'Notice: %s\nSource: %s\nIn: %s\n\n' "$2" "$3" "$4"
        tr -d '\r' < "$5"
        printf '\n'
    } >> "$1"
}

# The base's notices: the app, the recorder and the setup, whose copy stays beside the base for
# Apps & Features, then the font and the SDK headers the bindings were written from.
# Usage: write_base <file>
write_base() {
    # Each manifest has its own dependency graph. Generate them independently,
    # then join the three sections in the order the licences dialog expects.
    sections=$(mktemp -d)
    trap 'rm -f "$sections/app" "$sections/recorder" "$sections/setup"; rmdir "$sections"' EXIT
    append_program "$sections/app" bsp-app "Backspin.exe" &
    app=$!
    append_program "$sections/recorder" bsp-recorder "Backspin Recorder.exe" &
    recorder=$!
    append_program "$sections/setup" bsp-setup "Backspin Setup.exe" &
    setup=$!
    failed=0
    for job in "$app" "$recorder" "$setup"; do wait "$job" || failed=1; done
    [ "$failed" = 0 ] || exit 1
    start_notices "$1"
    cat "$sections/app" "$sections/recorder" "$sections/setup" >> "$1"
    append_notice "$1" 'Inter font (OFL-1.1)' https://github.com/rsms/inter \
        'Backspin.exe, Backspin Recorder.exe, Backspin Setup.exe' crates/ui-theme/assets/fonts/Inter-OFL.txt
    append_notice "$1" 'NVIDIA Video Codec SDK encoder header (MIT)' https://github.com/FFmpeg/nv-codec-headers \
        'Backspin Recorder.exe' crates/bsp-encode/vendor/nvenc/LICENSE
    append_notice "$1" 'NVIDIA Video Codec SDK decoder headers (MIT)' https://github.com/FFmpeg/nv-codec-headers \
        'Backspin.exe, Backspin Recorder.exe' crates/bsp-decode/vendor/nvdec/LICENSE
    append_notice "$1" 'AMD Advanced Media Framework headers (MIT)' https://github.com/GPUOpen-LibrariesAndSDKs/AMF \
        'Backspin Recorder.exe, Backspin.exe' crates/bsp-sdk/vendor/amf/LICENSE.txt
    append_notice "$1" 'Intel Video Processing Library headers (MIT)' https://github.com/intel/libvpl \
        'Backspin Recorder.exe, Backspin.exe' crates/bsp-sdk/vendor/vpl/LICENSE
    append_notice "$1" 'AnalogSense JavaScript SDK (MIT)' \
        https://github.com/AnalogSense/JavaScript-SDK 'Backspin Recorder.exe, Backspin.exe' \
        crates/bsp-input/AnalogSense-LICENSE.txt
}

mode="${1:-write}"
about=$(find_about)
case "$mode" in
    write)
        mkdir -p "$(dirname "$base_file")"
        write_base "$base_file"
        echo "notices: wrote $base_file"
        ;;
    --check)
        fresh="$(mktemp)"
        write_base "$fresh"
        if cmp -s "$fresh" "$base_file"; then
            rm -f "$fresh"
            echo "notices: $base_file is current"
        else
            rm -f "$fresh"
            echo "notices: $base_file is not what the lock and the manifests give: run sh scripts/notices.sh and commit it" >&2
            exit 1
        fi
        ;;
    --addon)
        crate="${2:?Name the add-on crate.}"
        exe="${3:?Name its program.}"
        file="${4:?Name the notices file.}"
        start_notices "$file"
        append_program "$file" "$crate" "$exe"
        append_notice "$file" 'Inter font (OFL-1.1)' https://github.com/rsms/inter "$exe" \
            crates/ui-theme/assets/fonts/Inter-OFL.txt
        # Every add-on plays its clips through bsp-decode, which links the vendors' decoder bindings.
        append_notice "$file" 'NVIDIA Video Codec SDK decoder headers (MIT)' https://github.com/FFmpeg/nv-codec-headers \
            "$exe" crates/bsp-decode/vendor/nvdec/LICENSE
        append_notice "$file" 'AMD Advanced Media Framework headers (MIT)' https://github.com/GPUOpen-LibrariesAndSDKs/AMF \
            "$exe" crates/bsp-sdk/vendor/amf/LICENSE.txt
        append_notice "$file" 'Intel Video Processing Library headers (MIT)' https://github.com/intel/libvpl \
            "$exe" crates/bsp-sdk/vendor/vpl/LICENSE
        ;;
    *)
        echo "notices: unknown mode $mode" >&2
        exit 2
        ;;
esac
