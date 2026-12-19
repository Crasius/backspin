#!/bin/sh
# Runs repo-lint against the merge request's base or the commit before the push (ci/base.sh), so
# that a raised length allowlist fails (RL002). A tag, a new branch or a pipeline started by hand
# falls back to the parent commit.
set -eu
base="$(sh ci/base.sh)"
cargo run --quiet --locked -p repo-lint -- --base "${base:-HEAD~1}"
