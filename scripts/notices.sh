#!/bin/sh
# The third-party notices of Backspin's programs, from cargo-about, the one generator
# (docs/release.md, Third-party notices). They are committed as
# assets/notices/THIRD-PARTY-NOTICES.txt: the app embeds and parses that file for its licences
# dialog (ui-settings, `about::notices`), and ci/build-release.sh copies it beside the programs.
#
#   sh scripts/notices.sh           writes the file
#   sh scripts/notices.sh --check   fails when the file is not what the locks, the manifests and the
#                                   texts give
#
# The format, which the app's parser reads (keep both in step):
# - a preamble up to the first block;
# - a program's heading: a line of 80 `#`, `Program: <exe>`, a line of 80 `#`; the license
#   blocks under it are what that program links on x86_64-pc-windows-msvc (ci/about.toml,
#   ci/about.hbs); the add-ons of addons/ are one program here, on wasm32-wasip1;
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
file=assets/notices/THIRD-PARTY-NOTICES.txt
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

# Appends a program's heading and the licenses of what it links.
# Usage: append_program <file> <name> <manifest> <target> [<cargo-about's options>]
append_program() {
    to="$1" name="$2" manifest="$3" triple="$4"
    shift 4
    {
        printf '################################################################################\n'
        printf 'Program: %s\n' "$name"
        printf '################################################################################\n'
    } >> "$to"
    part="$(mktemp)"
    "$about" generate --locked --config ci/about.toml --manifest-path "$manifest" \
        --target "$triple" "$@" -o "$part" ci/about.hbs
    # Some crates ship their license texts with CRLF; git stores the file with LF only
    # (.gitattributes), so the file has LF only on every host and the drift check compares alike.
    tr -d '\r' < "$part" >> "$to"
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

# The notices of everything that ships: each program and the add-ons, then the font and the SDK
# headers the bindings were written from. The setup's are among them, because its copy stays beside
# the programs for Apps & Features.
# Usage: write_all <file>
write_all() {
    # Each manifest has its own dependency graph. Generate them independently,
    # then join the sections in the order the licences dialog expects.
    sections=$(mktemp -d)
    trap 'rm -rf "$sections"' EXIT
    append_program "$sections/1" "Backspin.exe" crates/bsp-app/Cargo.toml "$target" &
    jobs=$!
    append_program "$sections/2" "Backspin Recorder.exe" crates/bsp-recorder/Cargo.toml "$target" &
    jobs="$jobs $!"
    append_program "$sections/3" "Backspin Host.exe" crates/bsp-host/Cargo.toml "$target" &
    jobs="$jobs $!"
    append_program "$sections/4" "Backspin Add-on Compiler.exe" crates/bsp-addon-compile/Cargo.toml "$target" &
    jobs="$jobs $!"
    append_program "$sections/5" "The add-ons in addons2" addons/Cargo.toml wasm32-wasip1 --workspace &
    jobs="$jobs $!"
    append_program "$sections/6" "Backspin Setup.exe" crates/bsp-setup/Cargo.toml "$target" &
    jobs="$jobs $!"
    failed=0
    for job in $jobs; do wait "$job" || failed=1; done
    [ "$failed" = 0 ] || exit 1
    start_notices "$1"
    cat "$sections"/* >> "$1"
    append_notice "$1" 'Inter font (OFL-1.1)' https://github.com/rsms/inter \
        'Backspin.exe, Backspin Recorder.exe, Backspin Setup.exe' crates/ui-theme/assets/fonts/Inter-OFL.txt
    append_notice "$1" 'NVIDIA Video Codec SDK encoder header (MIT)' https://github.com/FFmpeg/nv-codec-headers \
        'Backspin Recorder.exe' crates/bsp-encode/vendor/nvenc/LICENSE
    append_notice "$1" 'NVIDIA Video Codec SDK decoder headers (MIT)' https://github.com/FFmpeg/nv-codec-headers \
        'Backspin.exe, Backspin Recorder.exe, Backspin Host.exe' crates/bsp-decode/vendor/nvdec/LICENSE
    append_notice "$1" 'AMD Advanced Media Framework headers (MIT)' https://github.com/GPUOpen-LibrariesAndSDKs/AMF \
        'Backspin Recorder.exe, Backspin.exe, Backspin Host.exe' crates/bsp-sdk/vendor/amf/LICENSE.txt
    append_notice "$1" 'Intel Video Processing Library headers (MIT)' https://github.com/intel/libvpl \
        'Backspin Recorder.exe, Backspin.exe, Backspin Host.exe' crates/bsp-sdk/vendor/vpl/LICENSE
    append_notice "$1" 'AnalogSense JavaScript SDK (MIT)' \
        https://github.com/AnalogSense/JavaScript-SDK 'Backspin Recorder.exe, Backspin.exe' \
        crates/bsp-input/AnalogSense-LICENSE.txt
}

mode="${1:-write}"
about=$(find_about)
case "$mode" in
    write)
        mkdir -p "$(dirname "$file")"
        write_all "$file"
        echo "notices: wrote $file"
        ;;
    --check)
        fresh="$(mktemp)"
        write_all "$fresh"
        if cmp -s "$fresh" "$file"; then
            rm -f "$fresh"
            echo "notices: $file is current"
        else
            rm -f "$fresh"
            echo "notices: $file is not what the lock and the manifests give: run sh scripts/notices.sh and commit it" >&2
            exit 1
        fi
        ;;
    *)
        echo "notices: unknown mode $mode" >&2
        exit 2
        ;;
esac
