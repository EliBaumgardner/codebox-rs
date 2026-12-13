#!/usr/bin/env bash
# Self-test for the codebox-rig desktop bridge. Each check is a named function; run any subset.
#
#   scripts/test-bridge.sh                 the offline and machine checks
#   scripts/test-bridge.sh --live          the same, then one real turn through Gemini Neon
#   scripts/test-bridge.sh http mcp-reply  only the checks named
#   scripts/test-bridge.sh --list          list the checks
#
# offline  no GUI and no Gemini: codebox-rig talks to mock workers on a throwaway project.
# machine  reads this Mac's setup (Gemini app, Accessibility, the installed MCP server and its
#          registration in Gemini) without sending anything to Gemini.
# live     drives the Gemini app: a real Neon turn in a throwaway project under the folder Neon
#          can reach, judged by .codebox/bridge/bridge.log and the MCP server's trace. Only with
#          --live or by name, never by default.
#
# Each run keeps its artifacts (outputs, logs, bridge.log) in the directory it prints, so a
# result can be checked against them; --clean removes it on success.
set -uo pipefail

repo_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
rig="$repo_dir/target/release/codebox-rig"
mcp_built="$repo_dir/target/release/codebox-bridge-mcp"
mcp_installed="${CODEBOX_BRIDGE_MCP_BIN:-$HOME/.local/bin/codebox-bridge-mcp}"
mcp_trace="$HOME/.local/state/codebox-bridge-mcp/trace.log"
nudger="$repo_dir/scripts/bridge-nudge.sh"
gemini_mcp_store="$HOME/Library/Application Support/com.google.GeminiMacOS/Data/custom-local-mcp-servers.store"
live_parent="${CODEBOX_BRIDGE_LIVE_PARENT:-$HOME/Documents/GitHub}"
turn_timeout_secs=30
live_timeout_secs=300

# name|kind|description, in run order.
CHECKS=(
  "http|offline|HTTP round trip: a mock worker answers two turns over GET /turn/next and POST reply"
  "file-drop|offline|file drop + nudge hook: a mock nudge writes response.json for the turn"
  "mcp-reply|offline|MCP reply tool: codebox-bridge-mcp refuses a bad reply with the bridge's reason, then hands over a code edit intact"
  "recovery|offline|bad reply recovery: an invalid response.json is sent back with its reason and the corrected reply is taken"
  "preflight|machine|nudger preflight: bridge-nudge.sh --check, and both trigger prompt forms"
  "mcp-install|machine|installed MCP server: present, current with the build, answers the handshake, registered in Gemini"
  "live|live|one real Neon turn: every nudge carries @codebox-bridge and every reply arrives through submit_reply"
)

usage() {
  echo "usage: $0 [--live] [--clean] [--list] [check ...]"
  echo "checks:"
  local entry
  for entry in "${CHECKS[@]}"; do
    IFS='|' read -r name kind description <<< "$entry"
    printf '  %-12s %-8s %s\n' "$name" "$kind" "$description"
  done
}

include_live=0
clean=0
selected=()
for arg in "$@"; do
  case "$arg" in
    --live) include_live=1 ;;
    --clean) clean=1 ;;
    --list | -h | --help) usage; exit 0 ;;
    --skip-gui) ;; # accepted for old callers: the default never drives the GUI
    -*) echo "test-bridge: unknown option $arg" >&2; usage >&2; exit 64 ;;
    *) selected+=("$arg") ;;
  esac
done

check_known() {
  local wanted="$1" entry
  for entry in "${CHECKS[@]}"; do
    [ "${entry%%|*}" = "$wanted" ] && return 0
  done
  return 1
}
for name in "${selected[@]+"${selected[@]}"}"; do
  if ! check_known "$name"; then
    echo "test-bridge: no check named '$name'" >&2
    usage >&2
    exit 64
  fi
done

work_dir="$(mktemp -d "${TMPDIR:-/tmp}/codebox-bridge-test.XXXXXX")"
results=()
failures=0

record() {
  local name="$1" status="$2" detail="$3"
  results+=("$status  $name${detail:+ - $detail}")
  if [ "$status" = "FAIL" ]; then
    failures=$((failures + 1))
  fi
}

one_line() {
  tr '\n' ' ' < "$1" | cut -c1-300
}

make_cpp_repo() {
  local dir="$1"
  mkdir -p "$dir/Source"
  printf '#include "Engine.h"\n\nvoid Engine::render()\n{\n}\n' > "$dir/Source/Engine.cpp"
  printf 'class Engine\n{\npublic:\n    void render();\n};\n' > "$dir/Source/Engine.h"
}

# Fails the check with a reason when a binary it needs is missing; warns when it is older than
# the sources it is built from, since the check would then test old code.
require_binary() {
  local binary="$1" sources="$2" build="$3"
  if [ ! -x "$binary" ]; then
    echo "$binary is missing; run '$build'"
    return 1
  fi
  if [ -n "$(find "$sources" -name '*.rs' -newer "$binary" -print -quit)" ]; then
    echo "test-bridge: warning: $sources is newer than $binary; run '$build' to test the current code" >&2
  fi
}

# Runs codebox-rig on the bridge for one prompt with a mock nudge command; extra environment
# assignments come first, as `NAME=value` arguments.
run_rig_with_nudge() {
  local label="$1" repo="$2" nudge="$3" prompt="$4"
  shift 4
  env "$@" CODEBOX_BRIDGE_PORT=0 CODEBOX_BRIDGE_NUDGE_CMD="$nudge" CODEBOX_BRIDGE_NUDGE_DELAY_MS=100 \
    CODEBOX_BRIDGE_TIMEOUT_SECS="$turn_timeout_secs" \
    "$rig" --provider bridge --model gemini-4-neon --no-session-log --project-dir "$repo" -p "$prompt" \
    > "$work_dir/$label.out" 2> "$work_dir/$label.err"
}

check_http() {
  local why
  why="$(require_binary "$rig" "$repo_dir/crates" "cargo build --release")" || { record http FAIL "$why"; return; }
  local repo="$work_dir/http-repo"
  make_cpp_repo "$repo"
  local session_file="$repo/.codebox/bridge/session.json"

  CODEBOX_BRIDGE_PORT=0 CODEBOX_BRIDGE_NUDGE=off CODEBOX_BRIDGE_TIMEOUT_SECS="$turn_timeout_secs" \
    "$rig" --provider bridge --model gemini-4-neon --no-session-log --project-dir "$repo" -p "find render" \
    > "$work_dir/http.out" 2> "$work_dir/http.err" &
  local rig_pid=$!

  # The worker answers every turn until codebox-rig exits: the first with a search, every later
  # one with the location the search found, since the harness may ask again after an answer.
  python3 -I - "$session_file" "$turn_timeout_secs" "$rig_pid" > "$work_dir/http-worker.log" 2>&1 <<'PY' &
import json, os, re, sys, time, urllib.request

session_file, timeout_secs, rig_pid = sys.argv[1], float(sys.argv[2]), int(sys.argv[3])

def rig_running():
    try:
        os.kill(rig_pid, 0)
        return True
    except OSError:
        return False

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
while rig_running() and time.time() < deadline:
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
        # The search tool is `search` in the kernel and `search_files` in older harnesses; use the
        # name this request lists.
        search_tool = "search_files" if "search_files" in turn["prompt"] else "search"
        print("search tool", search_tool)
        post(turn["reply_url"], {
            "turn_id": turn["turn_id"],
            "text": "Searching for render.",
            "tool_calls": [{"id": "call_1", "name": search_tool, "arguments": {"pattern": "render"}}],
        })
    else:
        hit = re.search(r"Source/Engine\.(?:cpp|h):\d+", turn["prompt"])
        location = hit.group(0) if hit else "NO-SEARCH-RESULT-IN-PROMPT"
        post(turn["reply_url"], {"turn_id": turn["turn_id"], "text": f"render is at {location}.", "tool_calls": []})
print("turns answered", turns)
sys.exit(0 if turns >= 2 else 1)
PY
  local worker_pid=$!

  local rig_status=0 worker_status=0
  wait "$rig_pid" || rig_status=$?
  wait "$worker_pid" || worker_status=$?

  if [ "$rig_status" -ne 0 ]; then
    record http FAIL "codebox-rig exited $rig_status: $(tail -n 3 "$work_dir/http.err" | tr '\n' ' ')"
  elif [ "$worker_status" -ne 0 ]; then
    record http FAIL "mock worker failed: $(tail -n 2 "$work_dir/http-worker.log" | tr '\n' ' ')"
  elif grep -q -E "Source/Engine\.(cpp|h):[0-9]+" "$work_dir/http.out"; then
    record http PASS "$(grep 'turns answered' "$work_dir/http-worker.log" | sed 's/turns answered //') turns, answer: $(one_line "$work_dir/http.out")"
  else
    record http FAIL "no file:line in the answer: $(one_line "$work_dir/http.out")"
  fi
}

check_file_drop() {
  local why
  why="$(require_binary "$rig" "$repo_dir/crates" "cargo build --release")" || { record file-drop FAIL "$why"; return; }
  local repo="$work_dir/file-repo"
  make_cpp_repo "$repo"
  local mock_nudge="$work_dir/mock-nudge-file.sh"
  local nudge_log="$work_dir/file-nudged.txt"
  local seen_request="$work_dir/file-seen-request.json"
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
  run_rig_with_nudge file "$repo" "$mock_nudge" "summarize the architecture" || rig_status=$?

  local bridge_dir="$repo/.codebox/bridge"
  if [ "$rig_status" -ne 0 ]; then
    record file-drop FAIL "codebox-rig exited $rig_status: $(tail -n 3 "$work_dir/file.err" | tr '\n' ' ')"
  elif [ ! -s "$nudge_log" ]; then
    record file-drop FAIL "the nudge command never ran"
  elif ! grep -q '"turn_id"' "$seen_request" 2>/dev/null; then
    record file-drop FAIL "request.json was not in place when the nudge ran"
  elif ! grep -q "Replied through the file drop." "$work_dir/file.out"; then
    record file-drop FAIL "reply not shown: $(one_line "$work_dir/file.out")"
  elif [ -e "$bridge_dir/response.json" ] || [ -e "$bridge_dir/request.json" ]; then
    record file-drop FAIL "request.json or response.json was left behind"
  else
    record file-drop PASS "nudged $(head -n 1 "$nudge_log"), reply consumed"
  fi
}

# The nudge plays Neon's part: it drives the built codebox-bridge-mcp over stdio as Gemini does,
# first with a reply the bridge must refuse (a tool call whose arguments are not an object), then
# with a corrected reply carrying a code edit full of quotes, backslashes and newlines.
check_mcp_reply() {
  local why
  why="$(require_binary "$rig" "$repo_dir/crates" "cargo build --release")" || { record mcp-reply FAIL "$why"; return; }
  why="$(require_binary "$mcp_built" "$repo_dir/crates/codebox-bridge-mcp" "cargo build --release -p codebox-bridge-mcp")" || { record mcp-reply FAIL "$why"; return; }
  local repo="$work_dir/mcp-repo"
  make_cpp_repo "$repo"
  local mock_nudge="$work_dir/mock-nudge-mcp.sh"
  local results_file="$work_dir/mcp-results.jsonl"
  local code_file="$work_dir/mcp-code.txt"
  printf '%s\n' 'let re = Regex::new(r"^\s*\"(\d+)\"$").unwrap(); // "quoted" \ backslash' 'println!("{}\n", "tab\there");' > "$code_file"
  cat > "$mock_nudge" <<SH
#!/usr/bin/env bash
set -eu
python3 -I - "$mcp_built" "$results_file" "$code_file" <<'PY'
import json, os, subprocess, sys
server, results_file, code_file = sys.argv[1:4]
bridge = os.environ["CODEBOX_BRIDGE_URL"]
turn_id = os.environ["CODEBOX_BRIDGE_TURN_ID"]
code = open(code_file).read()
def call(n, arguments):
    return {"jsonrpc": "2.0", "id": n, "method": "tools/call", "params": {"name": "submit_reply", "arguments": arguments}}
messages = [
    {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}},
    {"jsonrpc": "2.0", "method": "notifications/initialized"},
    call(2, {"bridge": bridge, "turn_id": turn_id, "text": "Editing.", "tool_calls": [{"name": "search_files", "arguments": "pattern=render"}]}),
    call(3, {"bridge": bridge, "turn_id": turn_id, "text": "Done: " + code, "tool_calls": []}),
]
out = subprocess.run([server], input="".join(json.dumps(m) + "\n" for m in messages), capture_output=True, text=True, timeout=20).stdout
with open(results_file, "a") as f:
    f.write(out)
PY
SH
  chmod +x "$mock_nudge"

  local rig_status=0
  run_rig_with_nudge mcp "$repo" "$mock_nudge" "say done" || rig_status=$?

  local log="$repo/.codebox/bridge/bridge.log"
  local verdicts
  verdicts="$(python3 -I - "$results_file" <<'PY'
import json, sys
answers = {a.get("id"): a for a in (json.loads(l) for l in open(sys.argv[1]) if l.strip())}
bad, good = answers.get(2, {}).get("result", {}), answers.get(3, {}).get("result", {})
print("bad_refused" if bad.get("isError") and "JSON object" in bad["content"][0]["text"] else "bad_not_refused:" + json.dumps(bad)[:200])
print("good_taken" if good.get("isError") is False else "good_not_taken:" + json.dumps(good)[:200])
PY
)"
  if [ "$rig_status" -ne 0 ]; then
    record mcp-reply FAIL "codebox-rig exited $rig_status: $(tail -n 3 "$work_dir/mcp.err" | tr '\n' ' ')"
  elif [ ! -s "$results_file" ]; then
    record mcp-reply FAIL "codebox-bridge-mcp produced no answers"
  elif ! printf '%s' "$verdicts" | grep -q '^bad_refused$'; then
    record mcp-reply FAIL "the bad reply was not refused as a tool error: $verdicts"
  elif ! printf '%s' "$verdicts" | grep -q '^good_taken$'; then
    record mcp-reply FAIL "the corrected reply was not taken: $verdicts"
  elif ! grep -q "POST reply refused" "$log" || ! grep -q "reply taken from HTTP POST" "$log"; then
    record mcp-reply FAIL "bridge.log lacks the refusal or the HTTP reply: $(one_line "$log")"
  elif ! grep -qF "$(head -n 1 "$code_file")" "$work_dir/mcp.out"; then
    record mcp-reply FAIL "the code did not reach codebox-rig intact: $(one_line "$work_dir/mcp.out")"
  else
    record mcp-reply PASS "bad reply refused with the bridge's reason, corrected reply taken, code intact"
  fi
}

check_recovery() {
  local why
  why="$(require_binary "$rig" "$repo_dir/crates" "cargo build --release")" || { record recovery FAIL "$why"; return; }
  local repo="$work_dir/recovery-repo"
  make_cpp_repo "$repo"
  local mock_nudge="$work_dir/mock-nudge-recovery.sh"
  local reason_file="$work_dir/recovery-reason.txt"
  cat > "$mock_nudge" <<SH
#!/usr/bin/env bash
set -eu
if [ -z "\${CODEBOX_BRIDGE_RETRY_REASON:-}" ]; then
  printf '{"turn_id":"%s","text":"path C:\\\\q unescaped","tool_calls":[]}' "\$CODEBOX_BRIDGE_TURN_ID" > "\$CODEBOX_BRIDGE_RESPONSE_FILE"
else
  printf '%s' "\$CODEBOX_BRIDGE_RETRY_REASON" > "$reason_file"
  printf '{"turn_id":"%s","text":"Recovered reply.","tool_calls":[]}' "\$CODEBOX_BRIDGE_TURN_ID" > "\$CODEBOX_BRIDGE_RESPONSE_FILE"
fi
SH
  chmod +x "$mock_nudge"

  local rig_status=0 started=$SECONDS
  run_rig_with_nudge recovery "$repo" "$mock_nudge" "say hello" || rig_status=$?
  local elapsed=$((SECONDS - started))

  local bridge_dir="$repo/.codebox/bridge"
  if [ "$rig_status" -ne 0 ]; then
    record recovery FAIL "codebox-rig exited $rig_status: $(tail -n 3 "$work_dir/recovery.err" | tr '\n' ' ')"
  elif ! grep -q "Recovered reply." "$work_dir/recovery.out"; then
    record recovery FAIL "the corrected reply was not shown: $(one_line "$work_dir/recovery.out")"
  elif ! grep -q "not one valid JSON object" "$reason_file" 2>/dev/null; then
    record recovery FAIL "the retry did not carry the parse error: $(cat "$reason_file" 2>/dev/null)"
  elif ! grep -q "unescaped" "$bridge_dir/response.rejected.json" 2>/dev/null; then
    record recovery FAIL "the rejected reply was not kept in response.rejected.json"
  else
    record recovery PASS "rejected reply kept, retried with the parse error, recovered in ${elapsed}s"
  fi
}

check_preflight() {
  local check_out dry_out
  if ! check_out="$("$nudger" --check 2>&1)"; then
    record preflight FAIL "$(printf '%s' "$check_out" | tr '\n' ' ')"
    return
  fi
  local env_common=(CODEBOX_BRIDGE_TURN_ID=turn-selftest CODEBOX_BRIDGE_CHAT_KEY=chat-selftest CODEBOX_BRIDGE_REQUEST_FILE=/tmp/request.json CODEBOX_BRIDGE_RESPONSE_FILE=/tmp/response.json)
  if ! dry_out="$(env "${env_common[@]}" "$nudger" --dry-run 2>&1)"; then
    record preflight FAIL "--dry-run failed: $dry_out"
    return
  fi
  if ! printf '%s' "$dry_out" | grep -q '^Process codebox-rig bridge turn turn-selftest for chat chat-selftest: read /tmp/request.json and write the JSON reply {"turn_id":"turn-selftest"'; then
    record preflight FAIL "unexpected file-only trigger prompt: $dry_out"
    return
  fi
  if ! dry_out="$(env "${env_common[@]}" CODEBOX_BRIDGE_URL=http://127.0.0.1:7878 "$nudger" --dry-run 2>&1)" \
    || ! printf '%s' "$dry_out" | grep -q 'calling the codebox-bridge tool submit_reply with bridge "127.0.0.1:7878" and turn_id "turn-selftest"'; then
    record preflight FAIL "the trigger prompt with a bridge address does not name submit_reply: $dry_out"
    return
  fi
  record preflight PASS "$(printf '%s' "$check_out" | tr '\n' ';' | sed 's/;$//'); both trigger prompts as expected"
}

check_mcp_install() {
  if [ ! -x "$mcp_installed" ]; then
    record mcp-install FAIL "$mcp_installed is missing; run scripts/install-bridge-mcp.sh"
    return
  fi
  # A workspace build relinks the binary with different bytes, so the installed copy is judged by
  # its age against the server's sources, not by comparing it with target/release.
  local newer_source
  newer_source="$(find "$repo_dir/crates/codebox-bridge-mcp" -type f \( -name '*.rs' -o -name Cargo.toml \) -newer "$mcp_installed" -print -quit)"
  if [ -n "$newer_source" ]; then
    record mcp-install FAIL "$newer_source is newer than $mcp_installed; run scripts/install-bridge-mcp.sh"
    return
  fi
  local tools
  tools="$(printf '%s\n' '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}' '{"jsonrpc":"2.0","id":2,"method":"tools/list"}' | "$mcp_installed" 2>/dev/null)"
  if ! printf '%s' "$tools" | grep -q '"submit_reply"'; then
    record mcp-install FAIL "$mcp_installed does not list submit_reply"
    return
  fi
  if [ ! -r "$gemini_mcp_store" ]; then
    record mcp-install FAIL "Gemini's local MCP store is missing; is the Gemini app installed?"
    return
  fi
  local registered
  registered="$(sqlite3 -readonly "$gemini_mcp_store" "select ZNAME from ZPERSISTENTCUSTOMLOCALMCPSERVER where ZISBUNDLED = 0 and ZCOMMAND = '$mcp_installed'" 2>/dev/null)"
  if [ -z "$registered" ]; then
    record mcp-install FAIL "no Gemini Local MCP server runs $mcp_installed; add it in Settings > Connected Apps > Custom > Local MCP (docs/BRIDGE_NEON_PROMPT.md)"
    return
  fi
  if [ "$registered" != "codebox-bridge" ]; then
    record mcp-install FAIL "Gemini runs $mcp_installed under the name '$registered'; name it codebox-bridge or set CODEBOX_BRIDGE_TOOL_HANDLE=$registered"
    return
  fi
  record mcp-install PASS "installed copy is newer than its sources, lists submit_reply, registered in Gemini as codebox-bridge"
}

# A real turn: Neon reads a file through codebox-rig's tools and answers with the line it found.
# Judged only by the bridge's and the MCP server's own logs, not by Neon's wording.
check_live() {
  local why
  why="$(require_binary "$rig" "$repo_dir/crates" "cargo build --release")" || { record live FAIL "$why"; return; }
  local repo
  repo="$(mktemp -d "$live_parent/.codebox-bridge-selftest.XXXXXX")" || { record live FAIL "cannot create a project under $live_parent"; return; }
  make_cpp_repo "$repo"
  local trace_start=0
  [ -f "$mcp_trace" ] && trace_start="$(wc -l < "$mcp_trace")"

  local rig_status=0
  CODEBOX_BRIDGE_NUDGE_CMD="'$nudger'" CODEBOX_BRIDGE_NUDGE_DELAY_MS=0 CODEBOX_BRIDGE_TIMEOUT_SECS="$live_timeout_secs" \
    "$rig" --provider bridge --model gemini-4-neon --no-session-log --project-dir "$repo" \
    -p "Read Source/Engine.cpp with a tool, then tell me the line number where Engine::render is defined, as Source/Engine.cpp:<line>." \
    > "$work_dir/live.out" 2> "$work_dir/live.err" || rig_status=$?

  local log="$repo/.codebox/bridge/bridge.log"
  cp "$log" "$work_dir/live-bridge.log" 2>/dev/null
  tail -n +"$((trace_start + 1))" "$mcp_trace" > "$work_dir/live-mcp-trace.log" 2>/dev/null
  local turns nudges mentioned tool_replies renudges calls
  turns="$(grep -c ' start: ' "$log" 2>/dev/null)"
  nudges="$(grep -c ' nudge sent: ' "$log" 2>/dev/null)"
  mentioned="$(grep ' nudge sent: ' "$log" 2>/dev/null | grep -c 'with @codebox-bridge')"
  tool_replies="$(grep -c 'reply taken from HTTP POST' "$log" 2>/dev/null)"
  renudges="$(grep -c ' renudge [0-9]' "$log" 2>/dev/null)"
  calls="$(grep -c 'recv method=tools/call .*submit_reply' "$work_dir/live-mcp-trace.log" 2>/dev/null)"
  local summary="turns=$turns nudges=$nudges with-@=$mentioned tool-replies=$tool_replies submit_reply-calls=$calls renudges=$renudges"

  if [ "$rig_status" -ne 0 ]; then
    record live FAIL "codebox-rig exited $rig_status ($summary): $(tail -n 3 "$work_dir/live.err" | tr '\n' ' ')"
  elif [ "${turns:-0}" -lt 2 ]; then
    record live FAIL "Neon answered without using a tool, so the tool path was not exercised ($summary)"
  elif [ "$mentioned" -ne "$nudges" ]; then
    record live FAIL "not every nudge carried @codebox-bridge ($summary)"
  elif [ "$tool_replies" -ne "$turns" ] || [ "$calls" -lt "$turns" ]; then
    record live FAIL "not every reply came through submit_reply ($summary)"
  elif [ "$renudges" -ne 0 ]; then
    record live FAIL "turns needed a retry nudge ($summary)"
  elif ! grep -q -E "Source/Engine\.cpp:3\b" "$work_dir/live.out"; then
    record live FAIL "the answer does not give Source/Engine.cpp:3 ($summary): $(one_line "$work_dir/live.out")"
  else
    record live PASS "$summary, answer cites Source/Engine.cpp:3"
  fi
  rm -rf "$repo"
}

should_run() {
  local name="$1" kind="$2"
  if [ "${#selected[@]}" -gt 0 ]; then
    local wanted
    for wanted in "${selected[@]}"; do
      [ "$wanted" = "$name" ] && return 0
    done
    return 1
  fi
  [ "$kind" != "live" ] || [ "$include_live" -eq 1 ]
}

for entry in "${CHECKS[@]}"; do
  IFS='|' read -r name kind description <<< "$entry"
  if should_run "$name" "$kind"; then
    echo "running $name ($kind)..." >&2
    "check_${name//-/_}"
  fi
done

echo
echo "codebox-rig bridge self-test"
for line in "${results[@]+"${results[@]}"}"; do
  echo "  $line"
done
if [ "$failures" -gt 0 ]; then
  echo "$failures check(s) failed; artifacts in $work_dir"
  exit 1
fi
if [ "$clean" -eq 1 ]; then
  rm -rf "$work_dir"
  echo "all checks passed"
else
  echo "all checks passed; artifacts in $work_dir"
fi
