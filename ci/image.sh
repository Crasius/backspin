#!/bin/sh
# Builds the CI image: the cargo-xwin image ($XWIN_IMAGE) plus four layers that hold everything a
# job would otherwise install, download or compile first: cargo-about
# (ci/install-build-deps.sh), the toolchain rust-toolchain.toml pins with the Windows target, the
# MSVC CRT and Windows SDK, the crates of Cargo.lock, and the three cargo passes of
# ci/rust-check.sh and repo-lint's host build, done for this commit, whose file list it records
# for ci/restore-mtimes.sh. The jobs run with the same paths, variables and commands
# (ci/image.yml, .rust-env), so cargo builds only what changed since this commit.
# The job runs in the base image (a cold build) or in the last CI image (on main after a change
# that leaves the dependencies alone, so only the changed crates build). Either way the layers
# go onto the base image, with crane and without a Docker daemon: they are exactly what the job
# holds in the folders it packs. The image names its commit in $CARGO_TARGET_DIR/ci-image-commit
# and in the label org.opencontainers.image.revision (ci/check-image-origin.sh).
# `latest` is a protected tag that only an administrator may push or delete; the job token of any
# pipeline is refused, so only main's jobs push it, with the deploy token in the protected
# variables CI_IMAGE_PUSH_USER and CI_IMAGE_PUSH_TOKEN, which no merge request pipeline sees.
# A merge request's image `mr-<iid>-<pipeline>` is pushed with the
# job token, and the request's older images go at once (ci/prune-images.py).
# Usage: image.sh <tag>   (pushes $CI_REGISTRY_IMAGE/ci:<tag>)
set -eu
tag="${1:?Name the image tag.}"
base="${XWIN_IMAGE:?Name the base image.}"
target="${WINDOWS_TARGET:?Name the Windows target.}"
: "${BUILD_DEPS:?}" "${CARGO_TARGET_DIR:?}" "${XWIN_CACHE_DIR:?}" "${CARGO_HOME:?}" "${RUSTUP_HOME:?}"
image="${CI_REGISTRY_IMAGE:?}/ci:$tag"

section() { printf '\n== image: %s (%s)\n' "$1" "$(date -u +%T)"; }

section tools
sh ci/install-build-deps.sh

section toolchain
rustup show active-toolchain > /dev/null 2>&1 || rustup toolchain install
rustup target add "$target"
toolchain="$(rustup show active-toolchain | cut -d' ' -f1)"

section "builds of this commit"
cargo fetch --locked
sh ci/restore-mtimes.sh
# repo-lint runs on the host: its tests and its binary (lint, ci/repo-lint-base.sh).
cargo test --locked --no-run -p repo-lint
cargo build --locked -p repo-lint
sh ci/rust-check.sh clippy-tests
sh ci/rust-check.sh clippy
sh ci/rust-check.sh doc
# rustdoc's record of each crate's newest file time must be 2000-01-01 (ci/restore-mtimes.sh):
# after a build from the last image, the crates that changed are documented once more with it.
sh ci/restore-mtimes.sh --all
sh ci/doc.sh --workspace
git -c core.quotepath=off ls-files -s > "$CARGO_TARGET_DIR/ci-image-files"
git rev-parse HEAD > "$CARGO_TARGET_DIR/ci-image-commit"
# xwin's installers: the CRT and SDK stay unpacked. The .crate files stay: without them cargo
# downloads every crate again, unpacked or not.
rm -rf "$XWIN_CACHE_DIR/dl"
du -sh "$CARGO_TARGET_DIR" "$CARGO_HOME/registry" "$XWIN_CACHE_DIR" "$BUILD_DEPS" \
    "$RUSTUP_HOME/toolchains/$toolchain" 2> /dev/null || true

section layers
work="$(mktemp -d)"
crane_version=0.22.1
curl --fail --silent --show-error --location --proto '=https' --output "$work/crane.tar.gz" \
    "https://github.com/google/go-containerregistry/releases/download/v$crane_version/go-containerregistry_Linux_x86_64.tar.gz"
echo "0ab7a1d6932a213aed964ce97666c3077fe691c8606413674a8b3e0b9ec4cda0  $work/crane.tar.gz" | sha256sum -c -
tar --no-same-owner -xzf "$work/crane.tar.gz" -C "$work" crane
rm "$work/crane.tar.gz"
# Four layers, the ones that change least first: the tools (toolchain, CRT and SDK, cargo-about),
# the crates of Cargo.lock, the builds of those crates, and the builds of the workspace's own
# (ci/split-builds.py). The same files give the same bytes: sorted, without owners, access or change
# times, the first two with every file dated 2000-01-01. So after a change to the workspace's crates
# alone the registry has the first three already, and so has every machine that ran a job before,
# which then pulls only the last. No crate's freshness hangs on their times; cargo only
# asks rustc for its version once more after a cold build.
# The builds keep their modification times to the nanosecond, which cargo's freshness checks
# compare, hence the POSIX format. Paths are relative to /, as the layers lay them over the base.
# zstd, because every job unpacks what it pulls: against gzip -1 the layers are a third smaller and
# unpack in a seventh of the time. The thread count is fixed so that every machine writes the same
# bytes. The shell sees only zstd's exit code, so each layer whose tar succeeded leaves a mark, and
# without all four nothing is pushed.
pack() {
    name="$1"
    shift
    {
        tar --format=posix --sort=name --owner=0 --group=0 --numeric-owner \
            --pax-option=exthdr.name=%d/PaxHeaders/%f,delete=atime,delete=ctime -C / -cf - "$@" &&
            touch "$work/$name.packed"
    } | "$BUILD_DEPS/usr/bin/zstd" -q -T4 -6 > "$work/$name.tar.zst"
}
pack tools --mtime=@946684800 "${XWIN_CACHE_DIR#/}" "${BUILD_DEPS#/}" \
    "${RUSTUP_HOME#/}/toolchains/$toolchain" "${RUSTUP_HOME#/}/update-hashes/$toolchain" &
tools=$!
pack crates --mtime=@946684800 "${CARGO_HOME#/}/registry" &
crates=$!
python3 -I ci/split-builds.py "$CARGO_TARGET_DIR" "$work/dependencies" "$work/workspace"
pack dependencies --null --no-recursion --files-from="$work/dependencies" &
dependencies=$!
pack workspace --null --no-recursion --files-from="$work/workspace"
wait "$tools"
wait "$crates"
wait "$dependencies"
for name in tools crates dependencies workspace; do
    [ -e "$work/$name.packed" ] || { echo "image: packing the layer $name failed" >&2; exit 1; }
done
ls -l "$work"/*.tar.zst

section push
if [ "$tag" = latest ]; then
    user="${CI_IMAGE_PUSH_USER:?latest is pushed by main only, with the protected deploy token}"
    password="${CI_IMAGE_PUSH_TOKEN:?latest is pushed by main only, with the protected deploy token}"
else
    user="${CI_REGISTRY_USER:?}" password="${CI_REGISTRY_PASSWORD:?}"
fi
printf '%s' "$password" | "$work/crane" auth login "${CI_REGISTRY:?}" --username "$user" --password-stdin
"$work/crane" append --platform linux/amd64 --base "$base" --new_layer "$work/tools.tar.zst" \
    --new_layer "$work/crates.tar.zst" --new_layer "$work/dependencies.tar.zst" \
    --new_layer "$work/workspace.tar.zst" --new_tag "$image"
"$work/crane" mutate --label "org.opencontainers.image.revision=$(git rev-parse HEAD)" "$image" > /dev/null
"$work/crane" digest "$image"
rm -rf "$work"
case "$tag" in
    mr-*) python3 -I ci/prune-images.py ;;
esac
section done
