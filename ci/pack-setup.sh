#!/bin/sh
# Appends a payload to the setup program (crates/bsp-setup/src/payload/mod.rs): every file of
# <folder>, laid out as dist\ is (the programs at its top, each add-on in addons2/<id>/), as a ustar
# archive compressed with gzip -9, then the trailer "BSPSETUP" and the payload's length in bytes
# as 16 lower-case hex digits. Files whose name starts with a dot (.shipped, .staging) stay out.
# Runs on the Linux runner (ci/publish-creative-downloads.sh) and locally in Git Bash on a dist folder.
# Usage: pack-setup.sh <setup exe without payload> <folder> <output exe>
set -eu
setup="${1:?Name the setup program.}"
folder="${2:?Name the folder to pack.}"
output="${3:?Name the output file.}"
[ -f "$setup" ] || {
    echo "$setup is missing." >&2
    exit 1
}
for file in "Backspin.exe" "Backspin Recorder.exe" "Backspin Host.exe" \
    "Backspin Add-on Compiler.exe"; do
    [ -f "$folder/$file" ] || {
        echo "$folder/$file is missing." >&2
        exit 1
    }
done

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
# The programs at the top and the add-ons' packages; sorted, so the payload is the same for
# the same files. No folder entries: the setup makes the folders it needs.
(
    cd "$folder"
    find . -type f ! -name '.*' ! -path './.*' | sed 's|^\./||' | LC_ALL=C sort
) > "$work/list"
grep -v '^addons2/[^/]*/' "$work/list" | grep '/' && {
    echo "$folder holds files outside the programs and addons2/<id>/." >&2
    exit 1
}
tar --format=ustar --owner=0 --group=0 --numeric-owner --mtime='1980-01-01 00:00:00' \
    -C "$folder" -cf "$work/payload.tar" -T "$work/list"
gzip -9n < "$work/payload.tar" > "$work/payload.gz"
size="$(wc -c < "$work/payload.gz" | tr -d ' ')"
cat "$setup" "$work/payload.gz" > "$output.part"
printf 'BSPSETUP%016x' "$size" >> "$output.part"
mv "$output.part" "$output"
echo "packed $(wc -l < "$work/list" | tr -d ' ') files, payload $size bytes, $(wc -c < "$output" | tr -d ' ') bytes in $output"
