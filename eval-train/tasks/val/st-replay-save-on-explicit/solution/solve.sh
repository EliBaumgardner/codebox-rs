#!/usr/bin/env bash
set -euo pipefail
cd /workspace/SequenceTree
if [ -s /solution/solution.patch ]; then
  git apply --whitespace=nowarn /solution/solution.patch
fi
git -C ArsNovaUI checkout -q 17c7f1688d33532b2d13cc258f4fdfe8f48f28a9
