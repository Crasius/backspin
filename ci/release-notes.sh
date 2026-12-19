#!/bin/sh
# Publish the release notes: the tag's section of CHANGELOG.md (`## vX.Y.Z` up to the next `## `)
# in the tagged tree. A tag without its section stops the release: the notes are written before
# the tag (docs/release.md, Cut a release).
# Usage: release-notes.sh <tag>
set -eu
tag="${1:?Name the release tag.}"

case "$tag" in
    *[!v0-9.]*) echo "Expected a release tag (vX.Y.Z)." >&2; exit 1 ;;
esac
notes="$(awk -v head="## $tag" '
    $0 == head { found = 1; next }
    found && /^## / { exit }
    found { print }
' CHANGELOG.md)"
if [ -z "$(printf '%s' "$notes" | tr -d '[:space:]')" ]; then
    echo "CHANGELOG.md has no section '## $tag'." >&2
    exit 1
fi
printf '# Backspin %s\n' "$tag"
printf '%s\n' "$notes"
