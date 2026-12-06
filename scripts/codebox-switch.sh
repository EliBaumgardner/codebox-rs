#!/usr/bin/env bash
set -euo pipefail

ENGINE="${CODEBOX_ENGINE:-legacy}"

case "$ENGINE" in
  legacy)
    exec claude "$@"
    ;;
  rust)
    export CODEBOX_PROVIDER="${CODEBOX_PROVIDER:-claude-cli}"
    SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
    if [ -x "$SCRIPT_DIR/target/release/codebox-rig" ]; then
      exec "$SCRIPT_DIR/target/release/codebox-rig" "$@"
    elif command -v codebox-rig >/dev/null 2>&1; then
      exec codebox-rig "$@"
    fi
    exec cargo run --manifest-path "$SCRIPT_DIR/Cargo.toml" --bin codebox-rig -- "$@"
    ;;
  *)
    echo "codebox-switch: unknown CODEBOX_ENGINE='$ENGINE' (expected legacy|rust)" >&2
    exit 1
    ;;
esac
