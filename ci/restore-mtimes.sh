#!/bin/sh
# Dates every tracked file whose content is the same as in the commit the CI image was built from
# back to 2000-01-01, before every build in the image (ci/image.sh). cargo decides by modification
# times whether a workspace crate changed, and a fresh clone dates every file now; so without
# this, every job would build every workspace crate again. A file that differs keeps the clone's
# time and is built again, with everything that depends on it.
# For rustdoc, cargo records the newest file time of each crate and compares it for equality
# (otherwise: "the precalculated components changed"), so the image's builds must
# have seen the same 2000-01-01 on every file: with no image commit yet (the first build) or with
# --all, every tracked file is dated back.
# $CARGO_TARGET_DIR/ci-image-files is `git ls-files -s` of the image's commit (ci/image.sh).
# Usage: restore-mtimes.sh [--all]
set -eu
files="${CARGO_TARGET_DIR:?}/ci-image-files"
same="$(mktemp)"
if [ "${1:-}" = --all ] || [ ! -f "$files" ]; then
    git -c core.quotepath=off ls-files > "$same"
else
    git -c core.quotepath=off ls-files -s |
        awk -F '\t' 'NR == FNR { split($1, a, " "); blob[$2] = a[2]; next }
                     { split($1, a, " "); if (blob[$2] == a[2]) print $2 }' "$files" - > "$same"
fi
xargs -d '\n' -r touch -m -d @946684800 < "$same"
echo "restore-mtimes: $(wc -l < "$same") of $(git ls-files | wc -l) files dated back"
rm -f "$same"
