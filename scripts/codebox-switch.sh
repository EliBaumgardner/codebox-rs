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
  pydantic)
    PYDANTIC_DIR="${CODEBOX_PYDANTIC_DIR:-}"
    if [ -z "$PYDANTIC_DIR" ] || [ ! -d "$PYDANTIC_DIR" ]; then
      echo "codebox-switch: set CODEBOX_PYDANTIC_DIR to the pydantic prototype directory (now: '${PYDANTIC_DIR}')" >&2
      exit 1
    fi
    exec python3 -m codebox_pydantic "$@"
    ;;
  *)
    echo "codebox-switch: unknown CODEBOX_ENGINE='$ENGINE' (expected legacy|rust|pydantic)" >&2
    exit 1
    ;;
esac
