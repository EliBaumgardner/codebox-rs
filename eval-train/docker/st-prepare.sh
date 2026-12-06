#!/usr/bin/env bash
# Turn the base image's SequenceTree checkout into one task's starting state:
#   st-prepare <commit> [excised paths...]
# Checks out <commit> with its submodules, rebuilds the test targets incrementally in build/,
# removes any excised paths (and the build outputs compiled from them), then replaces the
# history with a single "task base" commit so later commits (the solutions) are unreachable.
set -euo pipefail

commit="$1"
shift

cd /workspace/SequenceTree

git checkout -q -f "$commit"
git submodule update --init -q
git clean -fdxq -e build

cmake -S . -B build
cmake --build build --target SequenceTree_Tests SequenceTree_GraphTests
ninja -C build -t cleandead >/dev/null

if [ "$#" -gt 0 ]; then
  git rm -rq -- "$@"
  for path in "$@"; do
    name="$(basename "$path")"
    find build -name "${name}.o" -delete
    find build -name "${name}.o.d" -delete
  done
  find build -maxdepth 1 -type f \( -name 'SequenceTree_*Tests' -o -name '*.a' \) -delete
  find build -name 'libSequenceTree*.a' -delete
fi

git checkout -q --orphan task
git -c user.name=harbor -c user.email=harbor@localhost commit -q -m "task base"
git for-each-ref --format='%(refname)' | grep -vx 'refs/heads/task' | xargs -r -n1 git update-ref -d
git remote | xargs -r -n1 git remote remove
git worktree prune
git reflog expire --expire=now --all
git gc -q --prune=now
