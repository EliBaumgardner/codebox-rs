#!/usr/bin/env bash
# Builds codebox-rig, runs it in a detached tmux terminal, types into it and prints the screen.
# The agent inside a codebox-rig session reads the printed screen to check a TUI change.
#
# Usage: scripts/tui-check.sh [--width N] [--height N] [--no-build] [--bin PATH] [--wait SECS]
#                             [--text "literal text"] [--keys "Key Key ..."] ...
#   --text and --keys are sent in the order given; --keys takes tmux key names
#   (Enter, BSpace, Tab, Escape, Up, Down, Left, Right, C-j, M-Enter).
#   The rig runs with CODEBOX_PROVIDER=claude-cli in a temporary folder, so it never uses the
#   bridge port of a live session and calls no model unless Enter is sent on a prompt.
set -euo pipefail

repo_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
bin="$repo_dir/target/release/codebox-rig"
width=80
height=30
wait_secs=0.8
build=1
steps=()

while [ $# -gt 0 ]; do
  case "$1" in
    --width) width="$2"; shift 2 ;;
    --height) height="$2"; shift 2 ;;
    --no-build) build=0; shift ;;
    --bin) bin="$2"; build=0; shift 2 ;;
    --wait) wait_secs="$2"; shift 2 ;;
    --text) steps+=("text" "$2"); shift 2 ;;
    --keys) steps+=("keys" "$2"); shift 2 ;;
    -h|--help) sed -n '2,10p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "tui-check: unknown argument '$1'" >&2; exit 2 ;;
  esac
done

if ! command -v tmux >/dev/null 2>&1; then
  echo "tui-check: tmux is not on PATH" >&2
  exit 1
fi

if [ "$build" -eq 1 ]; then
  if ! command -v cargo >/dev/null 2>&1; then
    echo "tui-check: cargo is not on PATH" >&2
    exit 1
  fi
  build_log="$(mktemp)"
  if ! cargo build --release -p codebox-cli --manifest-path "$repo_dir/Cargo.toml" >"$build_log" 2>&1; then
    echo "tui-check: build failed" >&2
    tail -n 80 "$build_log" >&2
    rm -f "$build_log"
    exit 1
  fi
  rm -f "$build_log"
fi

if [ ! -x "$bin" ]; then
  echo "tui-check: no executable at $bin" >&2
  exit 1
fi

session="tui-check-$$"
work_dir="$(mktemp -d)"
cleanup() {
  tmux kill-session -t "$session" 2>/dev/null || true
  rm -rf "$work_dir"
}
trap cleanup EXIT

tmux new-session -d -s "$session" -x "$width" -y "$height" \
  "cd '$work_dir' && PATH='$PATH' CODEBOX_PROVIDER=claude-cli '$bin'; sleep 5"

ready=0
for _ in $(seq 1 50); do
  if tmux capture-pane -t "$session" -p 2>/dev/null | grep -q "Input"; then
    ready=1
    break
  fi
  sleep 0.2
done
if [ "$ready" -eq 0 ]; then
  echo "tui-check: the TUI did not draw its input box within 10 s; screen so far:" >&2
  tmux capture-pane -t "$session" -p >&2 || true
  exit 1
fi

i=0
while [ $i -lt ${#steps[@]} ]; do
  kind="${steps[$i]}"
  value="${steps[$((i + 1))]}"
  if [ "$kind" = "text" ]; then
    tmux send-keys -t "$session" -l "$value"
  else
    read -r -a key_names <<<"$value"
    tmux send-keys -t "$session" "${key_names[@]}"
  fi
  sleep "$wait_secs"
  i=$((i + 2))
done
sleep "$wait_secs"

tmux capture-pane -t "$session" -p
echo "cursor: $(tmux display -t "$session" -p '#{cursor_x},#{cursor_y}')"
