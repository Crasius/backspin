#!/bin/sh
# check-ci-paths: every literal repository path under crates/ or assets/ that a ci/*.sh script names
# exists. Exit 0 = ok, 1 = findings.
# Why: the release build reads license files and assets by path; when a crate's vendored headers
# move, the build job fails only after a long compile.
# Paths with a variable, a glob or a <placeholder> are skipped.

root=$(git rev-parse --show-toplevel 2>/dev/null) || { echo "check-ci-paths: not inside a git work tree"; exit 1; }
cd "$root" || exit 1
found=0
paths=$(grep -ohE '(crates|assets)/[A-Za-z0-9_./*$<>-]+' ci/*.sh | sort -u)
set -f
for path in $paths; do
  case $path in
    */|*'*'*|*'$'*|*'<'*) continue ;;
  esac
  if [ ! -e "$path" ]; then
    printf 'check-ci-paths: a ci/ script names %s, which does not exist. Point it at the file where it lives now.\n' "$path"
    found=1
  fi
done
exit "$found"
