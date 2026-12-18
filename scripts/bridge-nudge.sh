#!/usr/bin/env bash
# Nudges the Gemini desktop app to answer a pending codebox-rig bridge turn.
#
#   bridge-nudge.sh            send the trigger prompt to this conversation's Gemini chat
#   bridge-nudge.sh --check    verify the app is running, Accessibility is granted and the chat input is reachable
#   bridge-nudge.sh --state    print the display, screen lock and Gemini window as they are now
#   bridge-nudge.sh --dry-run  print the trigger prompt and exit
#
# BridgeDriver runs it with CODEBOX_BRIDGE_TURN_ID, CODEBOX_BRIDGE_CHAT_KEY,
# CODEBOX_BRIDGE_REQUEST_FILE and CODEBOX_BRIDGE_RESPONSE_FILE set, and CODEBOX_BRIDGE_RETRY_REASON
# when it sends a turn again, which the trigger prompt passes on. Each chat key (one per
# codebox-rig launch, and a new one after /clear) gets its own Gemini chat: the first turn sets
# one up with the bootstrap prompt from docs/BRIDGE_NEON_PROMPT.md and records its title in
# gemini-chat.json beside the request file; later turns go back to it. Gemini is launched if it
# is not running and its window reopened if it is closed. A sleeping display is woken first,
# since Gemini's window cannot be reached while it sleeps; a locked screen is reported (exit 8),
# as is a display that will not wake (exit 9). The prompt goes in through the
# Accessibility API (scripts/bridge-nudge-ax.swift), so it never takes keyboard focus or the
# clipboard. CODEBOX_BRIDGE_APP overrides the detected app name.
set -euo pipefail

EXIT_ACCESSIBILITY=2
EXIT_APP_MISSING=3
APP_LAUNCH_POLLS=150

repo_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
helper_source="$repo_dir/scripts/bridge-nudge-ax.swift"
helper="$repo_dir/target/bridge-nudge/bridge-nudge-ax"
bootstrap_file="$repo_dir/docs/BRIDGE_NEON_PROMPT.md"

fail() {
  local code="$1"
  shift
  echo "bridge-nudge: $*" >&2
  exit "$code"
}

detect_app_path() {
  if [ -n "${CODEBOX_BRIDGE_APP:-}" ]; then
    local candidate
    for candidate in "/Applications/$CODEBOX_BRIDGE_APP.app" "$HOME/Applications/$CODEBOX_BRIDGE_APP.app"; do
      if [ -d "$candidate" ]; then
        echo "$candidate"
        return
      fi
    done
    return
  fi
  local running
  running="$(ps -axo comm= | grep -E '/[^/]*Gemini[^/]*\.app/Contents/MacOS/[^/]+$' | grep -v -E '/Contents/(Helpers|Frameworks)/' | head -n 1 || true)"
  if [ -n "$running" ]; then
    echo "${running%%.app/Contents/MacOS/*}.app"
    return
  fi
  local bundle
  for bundle in /Applications/*Gemini*.app "$HOME"/Applications/*Gemini*.app; do
    if [ -d "$bundle" ]; then
      echo "$bundle"
      return
    fi
  done
}

host_app_name() {
  case "${TERM_PROGRAM:-}" in
    Apple_Terminal) echo "Terminal" ;;
    iTerm.app) echo "iTerm" ;;
    ghostty) echo "Ghostty" ;;
    vscode) echo "Visual Studio Code" ;;
    "") echo "the terminal app that runs codebox-rig" ;;
    *) echo "$TERM_PROGRAM" ;;
  esac
}

require_app() {
  if [ -z "$APP_PATH" ]; then
    fail "$EXIT_APP_MISSING" "the desktop app \"$APP\" is not installed (set CODEBOX_BRIDGE_APP to its name)."
  fi
  if app_running; then
    return
  fi
  open -g -b "$APP_ID" || fail "$EXIT_APP_MISSING" "could not launch \"$APP\"."
  local attempt
  for ((attempt = 0; attempt < APP_LAUNCH_POLLS; attempt++)); do
    if app_running; then
      return
    fi
    sleep 0.1
  done
  fail "$EXIT_APP_MISSING" "\"$APP\" did not start; open it once by hand."
}

app_running() {
  [ "$(osascript -e "application id \"$APP_ID\" is running" 2>/dev/null)" = "true" ]
}

require_helper() {
  if [ -x "$helper" ] && [ "$helper" -nt "$helper_source" ]; then
    return
  fi
  mkdir -p "$(dirname "$helper")"
  if ! swiftc -O "$helper_source" -o "$helper" >/dev/null 2>&1; then
    fail 1 "could not compile $helper_source (is Xcode or the Command Line Tools installed?)"
  fi
}

run_helper() {
  local output status=0
  output="$("$helper" "$APP_ID" "$@" 2>&1)" || status=$?
  if [ "$status" -eq "$EXIT_ACCESSIBILITY" ]; then
    fail "$EXIT_ACCESSIBILITY" "Accessibility permission is not granted to $(host_app_name). Open System Settings > Privacy & Security > Accessibility, enable $(host_app_name), then restart it."
  fi
  if [ "$status" -ne 0 ]; then
    fail "$status" "${output#bridge-nudge-ax: }"
  fi
  echo "$output"
}

trigger_prompt() {
  local turn_id="${CODEBOX_BRIDGE_TURN_ID:-<turn_id>}"
  local chat_key="${CODEBOX_BRIDGE_CHAT_KEY:-<chat_key>}"
  local request_file="${CODEBOX_BRIDGE_REQUEST_FILE:-<request_file>}"
  local response_file="${CODEBOX_BRIDGE_RESPONSE_FILE:-<response_file>}"
  local bridge="${CODEBOX_BRIDGE_URL#http://}"
  if [ -n "$bridge" ]; then
    # The reply goes through the codebox-bridge MCP tool (crates/codebox-bridge-mcp), which hands
    # it over as structured arguments and reports the bridge's verdict; the file is the fallback.
    printf 'Process codebox-rig bridge turn %s for chat %s: read %s, then hand over the reply by calling the codebox-bridge tool submit_reply with bridge "%s" and turn_id "%s". Only if that tool is not available, write the JSON reply {"turn_id":"%s","text":"...","tool_calls":[...]} to %s instead.' \
      "$turn_id" "$chat_key" "$request_file" "$bridge" "$turn_id" "$turn_id" "$response_file"
  else
    printf 'Process codebox-rig bridge turn %s for chat %s: read %s and write the JSON reply {"turn_id":"%s","text":"...","tool_calls":[...]} to %s.' \
      "$turn_id" "$chat_key" "$request_file" "$turn_id" "$response_file"
  fi
  # Set when BridgeDriver nudges a turn again because its reply was unusable or never arrived.
  if [ -n "${CODEBOX_BRIDGE_RETRY_REASON:-}" ]; then
    printf ' This turn was sent before and %s.' "$CODEBOX_BRIDGE_RETRY_REASON"
  fi
}

bootstrap_prompt() {
  if [ ! -r "$bootstrap_file" ]; then
    fail 1 "cannot read the bootstrap prompt $bootstrap_file"
  fi
  local prompt
  prompt="$(awk 'found { print } /^---$/ { found = 1 }' "$bootstrap_file")"
  if [ -z "$prompt" ]; then
    fail 1 "$bootstrap_file has no prompt after its '---' line"
  fi
  printf '%s' "$prompt"
}

APP_PATH="$(detect_app_path)"
APP="$(basename "${APP_PATH:-${CODEBOX_BRIDGE_APP:-Gemini}.app}" .app)"
APP_ID=""
if [ -n "$APP_PATH" ]; then
  APP_ID="$(defaults read "$APP_PATH/Contents/Info" CFBundleIdentifier 2>/dev/null || true)"
fi

case "${1:-}" in
  --dry-run)
    echo "app: $APP (${APP_ID:-not installed})"
    trigger_prompt
    echo
    exit 0
    ;;
  --check)
    require_app
    require_helper
    window_state="$(run_helper check)"
    echo "app: $APP ($APP_ID, running)"
    echo "accessibility: granted to $(host_app_name)"
    echo "window: $window_state"
    exit 0
    ;;
  --usage | --state)
    if [ -z "$APP_PATH" ] || [ -z "$APP_ID" ] || ! app_running; then
      fail "$EXIT_APP_MISSING" "the desktop app \"$APP\" is not running."
    fi
    require_helper
    run_helper "${1#--}"
    exit 0
    ;;
  "")
    ;;
  *)
    fail 64 "unknown option '$1' (expected --check, --state, --dry-run, or --usage)"
    ;;
esac

: "${CODEBOX_BRIDGE_TURN_ID:?bridge-nudge: CODEBOX_BRIDGE_TURN_ID is not set (BridgeDriver sets it)}"
: "${CODEBOX_BRIDGE_CHAT_KEY:?bridge-nudge: CODEBOX_BRIDGE_CHAT_KEY is not set (BridgeDriver sets it)}"
: "${CODEBOX_BRIDGE_REQUEST_FILE:?bridge-nudge: CODEBOX_BRIDGE_REQUEST_FILE is not set}"
: "${CODEBOX_BRIDGE_RESPONSE_FILE:?bridge-nudge: CODEBOX_BRIDGE_RESPONSE_FILE is not set}"

require_app
require_helper
state_file="$(dirname "$CODEBOX_BRIDGE_REQUEST_FILE")/gemini-chat.json"
sent="$(run_helper nudge "$CODEBOX_BRIDGE_CHAT_KEY" "$state_file" "$(bootstrap_prompt)" "$(trigger_prompt)")"
echo "nudged $APP for $CODEBOX_BRIDGE_TURN_ID: $sent"
