#!/bin/sh
# Decides what a push to main checks and writes the configuration of its child pipeline
# (.gitlab-ci.yml, main-checks; docs/release.md, Checks). main merges with merge commits, and
# when the source includes the latest origin/main before the final merge request pipeline,
# the merge commit's tree is the tree of its second parent, the merge request's head,
# whose pipeline GitLab required to pass before the merge (only_allow_merge_if_pipeline_succeeds).
# That tree is checked: the child runs one short job that names the merge request and nothing
# else. In every other case, main moved between that pipeline and the merge, a push that is not a
# merge, a second parent that is no merge request's head, or any git error, the child runs the
# checks of ci/checks.yml. A rule cannot compare trees, so this job decides at run time and the
# trigger job starts the child from the file it writes.
# Usage: main-scope.sh <output yml>   (needs the commit and its parents: GIT_DEPTH 2)
set -eu
out="${1:?Name the output file.}"
head="$(git rev-parse HEAD)"

checked_by=""
if second="$(git rev-parse -q --verify 'HEAD^2^{commit}')" &&
    [ "$(git rev-parse 'HEAD^{tree}')" = "$(git rev-parse 'HEAD^2^{tree}')" ]; then
    # The merge request whose head the second parent is; refs/merge-requests/<iid>/head stays on
    # that commit after the merge.
    if refs="$(git ls-remote origin 2> /dev/null)"; then
        checked_by="$(printf '%s\n' "$refs" |
            awk -v c="$second" '$1 == c && $2 ~ /^refs\/merge-requests\/[0-9]+\/head$/ {
                split($2, p, "/"); print "!" p[3]; exit }')"
    fi
fi

# Either configuration runs only as main's child pipeline.
cat > "$out" << EOF
# ci/main-scope.sh for $head.
workflow:
  rules:
    - if: \$CI_PIPELINE_SOURCE == "parent_pipeline"
stages: [check]
EOF
if [ -n "$checked_by" ]; then
    echo "main-scope: $head has the tree of $second, the head of merge request $checked_by, whose pipeline passed; no check runs again"
    cat >> "$out" << EOF
# The tree of merge request $checked_by's head $second, which its pipeline checked.
merge-request-checked:
  stage: check
  image: $XWIN_IMAGE
  tags: [build]
  interruptible: true
  variables:
    GIT_STRATEGY: none
  script:
    - echo "$head has the tree of $second, the head of merge request $checked_by; its pipeline checked it"
EOF
else
    echo "main-scope: $head has a tree no merge request pipeline passed; the child runs the checks"
    cat >> "$out" << EOF
# A tree no merge request pipeline passed: the checks.
include:
  - local: ci/image.yml
  - local: ci/notices-inputs.yml
  - local: ci/checks.yml
variables:
  # The commit before the push, which ci/base.sh compares with; a child pipeline has its own.
  PUSH_BEFORE_SHA: "${CI_COMMIT_BEFORE_SHA:-}"
EOF
fi
cat "$out"
