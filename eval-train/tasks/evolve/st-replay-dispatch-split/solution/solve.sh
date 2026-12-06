#!/usr/bin/env bash
set -euo pipefail
cd /workspace/SequenceTree
if [ -s /solution/solution.patch ]; then
  git apply --whitespace=nowarn /solution/solution.patch
fi
