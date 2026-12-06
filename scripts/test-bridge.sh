#!/usr/bin/env bash
# Self-test for the codebox-rig desktop bridge, run before live use with Gemini Neon.
#
#   1. HTTP round trip: a mock worker answers two turns over GET /turn/next and POST reply.
#   2. File drop + nudge hook: a mock nudge command writes response.json for the turn.
#   3. macOS nudger preflight: bridge-nudge.sh --check and --dry-run on this machine.
#
# Checks 1 and 2 need no GUI. Pass --skip-gui to leave out check 3.
set -uo pipefail

repo_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
rig="$repo_dir/target/release/codebox-rig"
nudger="$repo_dir/scripts/bridge-nudge.sh"
turn_timeout_secs=30
skip_gui=0
if [ "${1:-}" = "--skip-gui" ]; then
  skip_gui=1
fi

work_dir="$(mktemp -d "${TMPDIR:-/tmp}/codebox-bridge-test.XXXXXX")"
trap 'rm -rf "$work_dir"' EXIT

results=()
failures=0

record() {
  local name="$1" status="$2" detail="$3"
  results+=("$status  $name${detail:+ - $detail}")
  if [ "$status" = "FAIL" ]; then
    failures=$((failures + 1))
  fi
}

make_cpp_repo() {
  local dir="$1"
  mkdir -p "$dir/Source"
  printf '#include "Engine.h"\n\nvoid Engine::render()\n{\n}\n' > "$dir/Source/Engine.cpp"
  printf 'class Engine\n{\npublic:\n    void render();\n};\n' > "$dir/Source/Engine.h"
}

if [ ! -x "$rig" ]; then
  echo "test-bridge: $rig is missing; run 'cargo build --release' first" >&2
  exit 1
fi
if [ -n "$(find "$repo_dir/crates" -name '*.rs' -newer "$rig" -print -quit)" ]; then
  echo "test-bridge: warning: sources are newer than $rig; run 'cargo build --release' to test the current code" >&2
fi

check_http_round_trip() {
  local repo="$work_dir/http-repo"
  make_cpp_repo "$repo"
  local session_file="$repo/.codebox/bridge/session.json"

  CODEBOX_BRIDGE_PORT=0 CODEBOX_BRIDGE_NUDGE=off CODEBOX_BRIDGE_TIMEOUT_SECS="$turn_timeout_secs" \
    "$rig" --provider bridge --model gemini-4-neon --project-dir "$repo" -p "find render" \
    > "$work_dir/http.out" 2> "$work_dir/http.err" &
  local rig_pid=$!

  python3 -I - "$session_file" "$turn_timeout_secs" > "$work_dir/http-worker.log" 2>&1 <<'PY' &
import json, os, re, sys, time, urllib.request

session_file, timeout_secs = sys.argv[1], float(sys.argv[2])
deadline = time.time() + timeout_secs
while not os.path.exists(session_file):
    if time.time() > deadline:
        sys.exit("session.json never appeared")
    time.sleep(0.05)
base_url = json.load(open(session_file))["url"]
print("bridge url", base_url)

def post(url, payload):
    data = json.dumps(payload).encode()
    request = urllib.request.Request(url, data=data, method="POST", headers={"Content-Type": "application/json"})
    with urllib.request.urlopen(request, timeout=5) as response:
        print("reply", response.status, response.read().decode())

turns = 0
while turns < 2 and time.time() < deadline:
    try:
        with urllib.request.urlopen(base_url + "/turn/next", timeout=5) as response:
            status, body = response.status, response.read().decode()
    except OSError:
        time.sleep(0.05)
        continue
    if status == 204:
        time.sleep(0.05)
        continue
    turn = json.loads(body)
    turns += 1
    print("claimed", turn["turn_id"])
    if turns == 1:
        post(turn["reply_url"], {
            "turn_id": turn["turn_id"],
            "text": "Searching for render.",
            "tool_calls": [{"id": "call_1", "name": "search_files", "arguments": {"pattern": "render"}}],
        })
    else:
        hit = re.search(r"Source/Engine\.(?:cpp|h):\d+", turn["prompt"])
        location = hit.group(0) if hit else "NO-SEARCH-RESULT-IN-PROMPT"
        post(turn["reply_url"], {"turn_id": turn["turn_id"], "text": f"render is at {location}.", "tool_calls": []})
sys.exit(0 if turns == 2 else 1)
PY
  local worker_pid=$!

  local rig_status=0 worker_status=0
  wait "$rig_pid" || rig_status=$?
  wait "$worker_pid" || worker_status=$?

  if [ "$rig_status" -ne 0 ]; then
    record "HTTP round trip" FAIL "codebox-rig exited $rig_status: $(tail -n 3 "$work_dir/http.err" | tr '\n' ' ')"
  elif [ "$worker_status" -ne 0 ]; then
    record "HTTP round trip" FAIL "mock worker failed: $(tail -n 2 "$work_dir/http-worker.log" | tr '\n' ' ')"
  elif grep -q -E "Source/Engine\.(cpp|h):[0-9]+" "$work_dir/http.out"; then
    record "HTTP round trip" PASS "2 turns, answer: $(tr '\n' ' ' < "$work_dir/http.out")"
  else
    record "HTTP round trip" FAIL "no file:line in the answer: $(tr '\n' ' ' < "$work_dir/http.out")"
  fi
}

check_file_drop_nudge() {
  local repo="$work_dir/file-repo"
  make_cpp_repo "$repo"
  local mock_nudge="$work_dir/mock-nudge.sh"
  local nudge_log="$work_dir/nudged.txt"
  local seen_request="$work_dir/seen-request.json"
  cat > "$mock_nudge" <<SH
#!/usr/bin/env bash
set -eu
printf '%s\n' "\$CODEBOX_BRIDGE_TURN_ID" >> "$nudge_log"
cp "\$CODEBOX_BRIDGE_REQUEST_FILE" "$seen_request"
printf '{"turn_id":"%s","text":"Replied through the file drop.","tool_calls":[]}' "\$CODEBOX_BRIDGE_TURN_ID" > "\$CODEBOX_BRIDGE_RESPONSE_FILE.tmp"
mv "\$CODEBOX_BRIDGE_RESPONSE_FILE.tmp" "\$CODEBOX_BRIDGE_RESPONSE_FILE"
SH
  chmod +x "$mock_nudge"

  local rig_status=0
  CODEBOX_BRIDGE_PORT=0 CODEBOX_BRIDGE_NUDGE_CMD="$mock_nudge" CODEBOX_BRIDGE_NUDGE_DELAY_MS=100 \
    CODEBOX_BRIDGE_TIMEOUT_SECS="$turn_timeout_secs" \
    "$rig" --provider bridge --model gemini-4-neon --project-dir "$repo" -p "summarize the architecture" \
    > "$work_dir/file.out" 2> "$work_dir/file.err" || rig_status=$?

  local bridge_dir="$repo/.codebox/bridge"
  if [ "$rig_status" -ne 0 ]; then
    record "File drop + nudge hook" FAIL "codebox-rig exited $rig_status: $(tail -n 3 "$work_dir/file.err" | tr '\n' ' ')"
  elif [ ! -s "$nudge_log" ]; then
    record "File drop + nudge hook" FAIL "the nudge command never ran"
  elif ! grep -q '"turn_id"' "$seen_request" 2>/dev/null; then
    record "File drop + nudge hook" FAIL "request.json was not in place when the nudge ran"
  elif ! grep -q "Replied through the file drop." "$work_dir/file.out"; then
    record "File drop + nudge hook" FAIL "reply not shown: $(tr '\n' ' ' < "$work_dir/file.out")"
  elif [ -e "$bridge_dir/response.json" ] || [ -e "$bridge_dir/request.json" ]; then
    record "File drop + nudge hook" FAIL "request.json or response.json was left behind"
  else
    record "File drop + nudge hook" PASS "nudged $(head -n 1 "$nudge_log"), reply consumed"
  fi
}

check_nudger_preflight() {
  if [ "$skip_gui" -eq 1 ]; then
    record "macOS nudger preflight" SKIP "--skip-gui"
    return
  fi
  local check_out dry_out
  if ! check_out="$("$nudger" --check 2>&1)"; then
    record "macOS nudger preflight" FAIL "$(printf '%s' "$check_out" | tr '\n' ' ')"
    return
  fi
  if ! dry_out="$(CODEBOX_BRIDGE_TURN_ID=turn-selftest CODEBOX_BRIDGE_CHAT_KEY=chat-selftest CODEBOX_BRIDGE_REQUEST_FILE=/tmp/request.json CODEBOX_BRIDGE_RESPONSE_FILE=/tmp/response.json "$nudger" --dry-run 2>&1)"; then
    record "macOS nudger preflight" FAIL "--dry-run failed: $dry_out"
    return
  fi
  if ! printf '%s' "$dry_out" | grep -q '^Process codebox-rig bridge turn turn-selftest for chat chat-selftest: read /tmp/request.json and write the JSON reply {"turn_id":"turn-selftest"'; then
    record "macOS nudger preflight" FAIL "unexpected trigger prompt: $dry_out"
    return
  fi
  record "macOS nudger preflight" PASS "$(printf '%s' "$check_out" | tr '\n' ';' | sed 's/;$//')"
}

check_http_round_trip
check_file_drop_nudge
check_nudger_preflight

echo
echo "codebox-rig bridge self-test"
for line in "${results[@]}"; do
  echo "  $line"
done
if [ "$failures" -gt 0 ]; then
  echo "$failures check(s) failed"
  exit 1
fi
echo "all checks passed"
