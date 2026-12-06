#!/usr/bin/env bash
# Syncs completed codebox-rig sessions, eval artifacts, and training exports to Dropbox
# and frees local laptop disk space.
#
# Usage:
#   ./scripts/sync-dropbox-storage.sh            # archive sessions + eval-train/artifacts + trials,
#                                                # then make every Dropbox archive online-only
#   ./scripts/sync-dropbox-storage.sh --init     # create Dropbox folder structure only

set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CODEBOX_BIN="${CODEBOX_RIG_BIN:-$REPO_ROOT/target/release/codebox-rig}"
if [[ ! -x "$CODEBOX_BIN" ]]; then
  CODEBOX_BIN="$(command -v codebox-rig || true)"
fi

detect_dropbox_root() {
  if [[ -n "${CODEBOX_DROPBOX_DIR:-}" && -d "${CODEBOX_DROPBOX_DIR}" ]]; then
    echo "${CODEBOX_DROPBOX_DIR}"
    return 0
  fi
  if [[ -d "$HOME/Library/CloudStorage/Dropbox" ]]; then
    echo "$HOME/Library/CloudStorage/Dropbox"
    return 0
  fi
  if [[ -d "$HOME/Dropbox" ]]; then
    echo "$HOME/Dropbox"
    return 0
  fi
  return 1
}

DROPBOX_ROOT="$(detect_dropbox_root || true)"
if [[ -z "$DROPBOX_ROOT" ]]; then
  echo "error: Dropbox folder not found at ~/Library/CloudStorage/Dropbox or ~/Dropbox." >&2
  echo "       Set CODEBOX_DROPBOX_DIR=/path/to/Dropbox and re-run." >&2
  exit 1
fi

DBX_BASE="$DROPBOX_ROOT/codebox-rig"
mkdir -p "$DBX_BASE/sessions" "$DBX_BASE/eval-artifacts" "$DBX_BASE/training"

echo "Dropbox layout ready:"
echo "  $DBX_BASE/sessions"
echo "  $DBX_BASE/eval-artifacts"
echo "  $DBX_BASE/training"

if [[ "${1:-}" == "--init" ]]; then
  echo ""
  echo "Tip: In Finder, right-click '$DBX_BASE' and choose 'Make online-only' to keep laptop SSD usage near zero."
  exit 0
fi

# 1. Sweep any leftover active/local-archive interactive sessions into Dropbox
if [[ -n "$CODEBOX_BIN" && -x "$CODEBOX_BIN" ]]; then
  echo ""
  echo "Syncing interactive sessions..."
  "$CODEBOX_BIN" sessions sync
fi

# 2. Archive eval-train/artifacts/ into Dropbox/codebox-rig/eval-artifacts/ and prune local copies
STAMP="$(date +%Y%m%d-%H%M%S)"
ARTIFACTS_DIR="$REPO_ROOT/eval-train/artifacts"
if [[ -d "$ARTIFACTS_DIR" ]] && [[ -n "$(ls -A "$ARTIFACTS_DIR" 2>/dev/null || true)" ]]; then
  ARCHIVE_TAR="$DBX_BASE/eval-artifacts/artifacts-${STAMP}.tar.gz"
  tar -czf "$ARCHIVE_TAR" -C "$ARTIFACTS_DIR" .
  rm -rf "${ARTIFACTS_DIR:?}"/*
  echo "Archived eval-train/artifacts -> $ARCHIVE_TAR (local copies removed)"
else
  echo "No local eval-train/artifacts to archive."
fi

# 3. Archive eval-train/trials/ into Dropbox/codebox-rig/training/ and prune local copies
TRIALS_DIR="$REPO_ROOT/eval-train/trials"
if [[ -d "$TRIALS_DIR" ]] && [[ -n "$(ls -A "$TRIALS_DIR" 2>/dev/null || true)" ]]; then
  TRIALS_TAR="$DBX_BASE/training/trials-${STAMP}.tar.gz"
  tar -czf "$TRIALS_TAR" -C "$TRIALS_DIR" .
  rm -rf "${TRIALS_DIR:?}"/*
  echo "Archived eval-train/trials -> $TRIALS_TAR (local copies removed)"
else
  echo "No local eval-train/trials to archive."
fi

# 4. Make every archived trace and tarball online-only so it takes no local disk space.
#    Session .meta.json files stay local so `codebox-rig sessions list` never downloads.
shopt -s nullglob
ARCHIVES=("$DBX_BASE"/sessions/*.jsonl.gz "$DBX_BASE"/sessions/*.jsonl \
          "$DBX_BASE"/eval-artifacts/*.tar.gz "$DBX_BASE"/training/*.tar.gz)
shopt -u nullglob
echo ""
if [[ ${#ARCHIVES[@]} -eq 0 ]]; then
  echo "No Dropbox archives to make online-only."
elif ! command -v xcrun >/dev/null 2>&1; then
  echo "xcrun not found: archives stay on disk until a run with the Xcode command line tools."
else
  echo "Making Dropbox archives online-only..."
  xcrun swift "$REPO_ROOT/scripts/evict-online-only.swift" --wait 30 "${ARCHIVES[@]}" \
    || echo "warning: the online-only step failed; archives stay on disk until the next run."
fi

echo ""
echo "Done."
