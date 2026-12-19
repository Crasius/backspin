#!/bin/sh
# Print the path of a pinned Windows tool. Keep one executable per version between
# worktree slots. Check the release archive's SHA-256 before publishing the directory.
set -eu
case "$(uname -s)" in
    MINGW* | MSYS* | CYGWIN*) ;;
    *) echo 'windows-tool: the local Rust checks require Windows (docs/release.md, Tests)' >&2; exit 1 ;;
esac
case ${1:-} in
    cargo-nextest)
        version=0.9.152
        release=nextest-rs/nextest/releases/download/cargo-nextest-$version
        sha256=0384fc89a5a547d4fd5e183fcc101d31dba2837feafd8e64d5ea003a0ddb1941
        member=cargo-nextest.exe
        strip=0 ;;
    cargo-about)
        version=${2:?expected the version from ci/install-build-deps.sh}
        release=EmbarkStudios/cargo-about/releases/download/$version
        sha256=9e2942533ef1c592c4a70bdb384cae1550a3f5fc9ae40379b6662e3d2f16fe02
        member=cargo-about-$version-x86_64-pc-windows-msvc/cargo-about.exe
        strip=1 ;;
    *) echo 'usage: windows-tool.sh cargo-nextest | cargo-about <version>' >&2; exit 2 ;;
esac
root=${BACKSPIN_DEV_TOOLS:-${LOCALAPPDATA:?LOCALAPPDATA is not set}/backspin-dev/tools}
dir="$(cygpath -u "$root")/$1-$version"
exe="$dir/$1.exe"
if [ ! -x "$exe" ]; then
    asset="$1-$version-x86_64-pc-windows-msvc.tar.gz"
    mkdir -p "${dir%/*}"
    part=$(mktemp -d "$dir.partial.XXXXXXXX")
    trap 'rm -f "$part/$asset" "$part/$1.exe"; rmdir "$part" 2>/dev/null || :' EXIT
    curl --fail --silent --show-error --location --proto '=https' --output "$part/$asset" \
        "https://github.com/$release/$asset" >&2
    (cd "$part" && echo "$sha256  $asset" | sha256sum -c - >/dev/null) ||
        { echo "$asset does not match its pinned SHA-256" >&2; exit 1; }
    tar --no-same-owner -xzf "$part/$asset" -C "$part" --strip-components="$strip" "$member"
    rm -f "$part/$asset"
    # Two checkouts can finish their first download at the same time.
    mv -T "$part" "$dir" 2>/dev/null || [ -x "$exe" ] || { echo "cannot install $1 in $dir" >&2; exit 1; }
    echo "installed $1 $version in $dir" >&2
fi
printf '%s\n' "$exe"
