#!/bin/sh
# check-media: no tracked video file (*.mp4, *.mkv, *.mov, *.webm) outside crates/*/tests/fixtures/. repo-check.sh runs
# it with every other check-*.sh. Exit 0 = clean, 1 = findings.
# Why: recordings and clips are large and private; one in history bloats every clone for good (AGENTS.md, Invariants;
# rules detect and testing). The 20 MB limit of repo-check.sh covers every other large file.
root=$(git rev-parse --show-toplevel 2>/dev/null) || { echo "check-media: not inside a git work tree"; exit 1; }
cd "$root" || exit 1
media=$(git -c core.quotepath=off ls-files -- ':(glob)**/*.mp4' ':(glob)**/*.mkv' ':(glob)**/*.mov' ':(glob)**/*.webm' \
    ':(exclude,glob)crates/*/tests/fixtures/**' |
  awk '{ printf "check-media: tracked video file %s. Recordings stay out of git: run git rm --cached on it; a test fixture belongs in crates/<crate>/tests/fixtures/.\n", $0 }')
[ -z "$media" ] || { printf '%s\n' "$media"; exit 1; }
exit 0
