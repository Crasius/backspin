#!/bin/sh
# rust-check.sh: scoped Rust checks (rule rust-build, The check).
#   rust-check.sh --all | --files <list file> [--dependents] [--only clippy|test-build|tests]
# --files reads the changed paths, one per line, deleted ones included. Its scope is the packages that own a changed
# file (the nearest package folder above it, from `cargo metadata`), the packages whose sources name a changed file
# outside every package by a relative `../` literal (include_str!/include_bytes!, a folder literal, a build.rs path: the
# icons and notices under assets/ and the root LICENSE), and every workspace package that reaches one of those through a
# normal, dev or build dependency, transitively, also through the add-ons' packages beside the workspace, whose own tests
# run in addons/. --dependents is accepted for ci/scope.sh; the scope always holds them.
# A changed root manifest, lock, toolchain, clippy, rustfmt, .cargo or nextest file checks everything.
# Steps: format, clippy on all targets with -D warnings, the test build, the tests. Clippy and the test build always
# take the whole workspace: cargo's fingerprints build again only what the change reaches, and every crate keeps the
# feature set of `--workspace`, so no dependency is built a second time for a subset's features. The scope decides
# which tests run and which files are format-checked. The tests run under the pinned cargo-nextest (scripts/windows-tool.sh,
# .config/nextest.toml), one process per test. Cargo runs the doc tests with the same workspace features.
# --only runs one step alone, for the jobs of .github/workflows/pull-request.yml: they run beside each other, and the
# test build is kept before the tests run. `tests` takes the build that is there or makes it.
# Every step runs after one failed (the tests only once their build passed); the summary names each failed step. With
# CI=true every cargo call is --locked. Exit 0 passed or nothing to check, 1 a step failed, 2 usage.
set -u
usage() { echo 'usage: rust-check.sh --all | --files <list file> [--dependents] [--only clippy|test-build|tests]' >&2; exit 2; }
All= List= Only=
while [ $# -gt 0 ]; do
    case $1 in
    --all) All=1 ;;
    --files) [ $# -ge 2 ] || usage; List=$2; shift ;;
    --dependents) ;;
    --only) case ${2:-} in clippy | test-build | tests) Only=$2 ;; *) usage ;; esac; shift ;;
    *) usage ;;
    esac
    shift
done
{ [ -n "$All" ] || [ -n "$List" ]; } && { [ -z "$All" ] || [ -z "$List" ]; } || usage
[ -z "$List" ] || [ -f "$List" ] || { echo "rust-check: no list file $List" >&2; exit 2; }
cd "$(git rev-parse --show-toplevel)" || exit 2
locked=; [ "${CI:-}" != true ] || locked=--locked

meta=$(cargo metadata --format-version 1 $locked) || { echo 'rust-check: cargo metadata failed'; exit 1; }
# P<TAB>package<TAB>folder<TAB>edition<TAB>member or beside for each package of this repository (beside: an add-on's, which
# the workspace depends on and does not hold); D<TAB>package<TAB>package of this repository it depends on (any kind).
rows=$(printf '%s' "$meta" | jq -r '(.workspace_root | gsub("\\\\"; "/")) as $root
    | .workspace_members as $members
    | .packages[] | select(.source == null)
    | (.id as $id | if $members | index($id) then "member" else "beside" end) as $where
    | "P\t\(.name)\t\(.manifest_path | gsub("\\\\"; "/") | ltrimstr($root + "/") | sub("/?Cargo\\.toml$"; ""))\t\(.edition)\t\($where)",
      (.name as $n | .dependencies[] | select(.path != null) | "D\t\($n)\t\(.name)")') ||
    { echo 'rust-check: reading cargo metadata failed'; exit 1; }

# One awk turns packages, the `../` literals of the sources and the changed files into the plan: ALL, or one
# PKG<TAB>name per package and one FMT<TAB>edition<TAB>file per existing .rs file outside vendor/ folders.
plan=$({
    printf '%s\n' "$rows"
    if [ -n "$List" ]; then
        git grep --untracked -E '"(\.\./)+[A-Za-z0-9_.-]+(/[^"]*)?"' -- '*.rs' | sed 's/^/G	/'
        sed 's/^/F	/' "$List"
    fi
} | awk -F'\t' -v all="$All" '
    function norm(p,   n, a, i, k, out) {
        n = split(p, a, "/"); k = 0
        for (i = 1; i <= n; i++) { if (a[i] == "" || a[i] == ".") continue; if (a[i] == "..") { if (k > 0) k--; continue } seg[++k] = a[i] }
        out = ""; for (i = 1; i <= k; i++) out = out (i > 1 ? "/" : "") seg[i]
        return out
    }
    function owner(f,   p, best, len) {
        best = ""; len = -1
        for (p in dir) if ((dir[p] == "" || index(f, dir[p] "/") == 1) && length(dir[p]) > len) { best = p; len = length(dir[p]) }
        return best
    }
    $1 == "P" { dir[$2] = $3; ed[$2] = $4; if ($5 == "beside") beside[$2] = 1; next }
    $1 == "D" { nd[$2]++; dep[$2, nd[$2]] = $3; next }
    $1 == "G" {
        r = substr($0, 3); c = index(r, ":"); src = substr(r, 1, c - 1); text = substr(r, c + 1)
        base = src; sub(/\/[^\/]*$/, "", base)
        while (match(text, /"(\.\.\/)+[A-Za-z0-9_.-]+(\/[^"]*)?"/)) {
            l = substr(text, RSTART + 1, RLENGTH - 2); text = substr(text, RSTART + RLENGTH)
            nl++; lit[nl] = norm(base "/" l); litDir[nl] = (l ~ /\/$/); litSrc[nl] = src
            if (litDir[nl]) lit[nl] = lit[nl] "/"
        }
        next
    }
    $1 == "F" && $2 != "" {
        f = $2
        if (f ~ /^(Cargo\.toml|Cargo\.lock|rust-toolchain(\.toml)?|clippy\.toml|\.?rustfmt\.toml|\.config\/nextest\.toml)$/ || f ~ /^\.cargo\//) { everything = 1; next }
        o = owner(f)
        # bsp-games and bsp-host read what an add-on brings beside its code by a path they put together.
        if (f ~ /^addons\/[^\/]+\/(game\/|locales\/|addon\.json$)/) { hit["bsp-games"] = 1; hit["bsp-host"] = 1 }
        if (o in beside) hit[o] = 1
        else if (o != "") { hit[o] = 1; if (f ~ /\.rs$/ && f !~ /(^|\/)vendor\//) fmt[f] = ed[o]; next }
        for (k = 1; k <= nl; k++) if (f == lit[k] || (litDir[k] && index(f, lit[k]) == 1)) { s = owner(litSrc[k]); if (s != "") hit[s] = 1 }
    }
    END {
        if (all != "" || everything) { print "ALL"; exit }
        do { grew = 0
            for (p in dir) if (!(p in hit)) for (j = 1; j <= nd[p]; j++) if (dep[p, j] in hit) { hit[p] = 1; grew = 1; break }
        } while (grew)
        for (p in hit) if (!(p in beside)) print "PKG\t" p
        for (f in fmt) if ((getline line < f) >= 0) { close(f); print "FMT\t" fmt[f] "\t" f }
    }') || { echo 'rust-check: planning the scope failed'; exit 1; }

# The resource guard publishes what a guarded task may use (its README, Shared files): the logical processors and the
# load limit, during a game a smaller share. cargo and the test runner start one job per logical processor of
# the machine whatever mask the guard set, so the task crosses the limit and the guard pauses it. Both take their job
# count from that file instead; a caller's own CARGO_BUILD_JOBS or NEXTEST_TEST_THREADS stays. Without the file, or
# with a game state nobody refreshed, the tools keep their default.
# The tests take the whole share, the build nine tenths of it. Why: a build at the whole share leaves no room for the
# machine's other processes, so the load crossed the limit and the guard paused a cold build; the tests at the whole
# share never crossed it.
# Free RAM caps the build as well: one job per GB above the guard's 20 % floor, at least two. Why: below that floor no
# other guarded task starts, and below 10 % the guard kills the largest one. 12 jobs peaked at 4.8 GB, and 4 jobs at
# 5.6 GB, because single crates take several GB alone; 1 GB per job covers the first and leaves room for the second.
guard_jobs() {
    g_file="${LOCALAPPDATA:-}/resource-guard/game.txt"
    [ -r "$g_file" ] || return 0
    g_ram=$(awk '$1 == "MemTotal:" { t = $2 } $1 == "MemFree:" { f = $2 }
        END { if (t > 0) { n = int((f - t / 5) / 1048576); print (n < 2 ? 2 : n) } }' /proc/meminfo 2>/dev/null)
    awk -F= -v now="$(date +%s)" -v ram="$g_ram" '{ sub(/\r$/, ""); v[$1] = $2 }
        END { if (v["lps"] + 0 < 1 || v["limit"] + 0 < 1 || (v["game"] == "on" && v["until"] + 0 < now)) exit
              share = v["lps"] * v["limit"] / 100; t = int(share); b = int(share * 9 / 10)
              if (ram != "" && ram + 0 < b) b = ram + 0
              print (b < 1 ? 1 : b), (t < 1 ? 1 : t) }' "$g_file"
}
jobs=$(guard_jobs)
if [ -n "$jobs" ]; then
    : "${CARGO_BUILD_JOBS:=${jobs% *}}" "${NEXTEST_TEST_THREADS:=${jobs#* }}"
    export CARGO_BUILD_JOBS NEXTEST_TEST_THREADS
    echo "rust-check: $CARGO_BUILD_JOBS build jobs, $NEXTEST_TEST_THREADS tests at once (from the resource guard's share and free RAM)"
fi

failed=
step() {
    # step <name> <command...>: runs the command, records the name when it fails.
    printf '\n== rust: %s\n' "$1"
    s_name=$1; shift
    "$@" || failed="$failed${failed:+, }$s_name"
}
fmt_files() {
    # Checks the listed files per edition, through xargs: the list never goes onto one command line.
    f_code=0
    for e in $(printf '%s\n' "$plan" | awk -F'\t' '$1 == "FMT" { print $2 }' | sort -u); do
        printf '%s\n' "$plan" | awk -F'\t' -v e="$e" '$1 == "FMT" && $2 == e { print $3 }' | tr '\n' '\0' |
            xargs -0 rustfmt --edition "$e" --check || f_code=1
    done
    return $f_code
}
run_tests() {
    t_tool=$(sh scripts/windows-tool.sh cargo-nextest) || return 1
    PATH="${t_tool%/*}:$PATH"
    t_log=$(mktemp) || return 1
    cargo nextest run $locked --workspace --no-fail-fast --no-tests=pass -E "$filter" >"$t_log" 2>&1; t_code=$?
    cat "$t_log"
    awk '/^ +SLOW \[/ { t = $0; sub(/^ +SLOW \[ */, "", t); secs = t + 0; sub(/^[^]]*\] +/, "", t); sub(/^\([ 0-9\/]+\) +/, "", t)
             if (secs > max[t]) max[t] = secs }
         END { for (t in max) if (t !~ /::os_bound::|^bsp-setup::headless /)
             printf "BUDGET rust: %s took %.3f s (rule testing, RS-TEST-06)\n", t, max[t] }' "$t_log" | sort
    rm -f "$t_log"
    return $t_code
}

wants() { [ -z "$Only" ] || [ "$Only" = "$1" ]; }

if [ "$plan" = ALL ]; then
    echo 'rust-check: tests: the whole workspace'
    filter='all()'
    [ -n "$Only" ] || step format cargo fmt --all --check
else
    pkgs=$(printf '%s\n' "$plan" | awk -F'\t' '$1 == "PKG" { print $2 }' | sort)
    nfmt=$(printf '%s\n' "$plan" | awk -F'\t' '$1 == "FMT"' | awk 'END { print NR }')
    if [ -z "$pkgs" ]; then echo 'rust-check: no package owns or embeds a changed file; nothing to check'; exit 0; fi
    echo "rust-check: tests of: $(printf '%s\n' "$pkgs" | tr '\n' ' ')"
    filter=$(printf '%s\n' "$pkgs" | awk 'NF { printf "%spackage(=%s)", (n++ ? " | " : ""), $1 }')
    if [ -n "$Only" ]; then :
    elif [ "$nfmt" -gt 0 ]; then step format fmt_files
    else printf '\n== rust: format: no changed .rs file\n'; fi
fi
if wants clippy; then step clippy cargo clippy $locked --keep-going --workspace --all-targets -- -D warnings; fi
before=$failed
if wants test-build; then step 'test build' cargo build $locked --tests --keep-going --workspace; fi
if ! wants tests; then :
elif [ "$failed" = "$before" ]; then
    # Cargo runs rustdoc per library. Start it beside nextest once the build is complete.
    cargo test $locked --workspace --doc --no-fail-fast &
    docs=$!
    step test run_tests
    step 'doc tests' wait "$docs"
else
    printf '\n== rust: test: skipped, the test build failed\n'; failed="$failed${failed:+, }test"
fi
if [ -n "$failed" ]; then printf '\n== rust: failed: %s\n' "$failed"; exit 1; fi
printf '\n== rust: all steps passed\n'
exit 0
