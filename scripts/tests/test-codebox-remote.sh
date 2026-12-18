#!/usr/bin/env bash
# Tests scripts/codebox-remote against a stand-in ssh that records its arguments and exits as told.
# No connection is made. Usage: scripts/tests/test-codebox-remote.sh
set -u

repo_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
launcher="$repo_dir/scripts/codebox-remote"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/bin" "$work/home dir"

# The stand-in: logs one line per call, then exits with the status the first matching rule in
# FAKE_SSH_RULES gives ("text=status" lines; a call whose arguments hold the text gets the status).
cat > "$work/bin/ssh" <<'STUB'
#!/usr/bin/env bash
printf '%s\n' "$*" >> "$FAKE_SSH_LOG"
while IFS='=' read -r text status; do
  [ -n "$text" ] || continue
  case "$*" in *"$text"*) exit "$status" ;; esac
done <<< "${FAKE_SSH_RULES:-}"
exit 0
STUB
chmod +x "$work/bin/ssh"

failures=0
check() {
  local what="$1" got="$2" want="$3"
  if [ "$got" = "$want" ]; then printf 'ok    %s\n' "$what"; else printf 'FAIL  %s: got [%s], want [%s]\n' "$what" "$got" "$want"; failures=$((failures + 1)); fi
}
holds() {
  local what="$1" text="$2" part="$3"
  case "$text" in *"$part"*) printf 'ok    %s\n' "$what" ;; *) printf 'FAIL  %s: [%s] lacks [%s]\n' "$what" "$text" "$part"; failures=$((failures + 1)) ;; esac
}

# Runs the launcher with a config under a home folder whose path has a space; sets out, status, log.
run() {
  local rules="$1"; shift
  : > "$work/ssh.log"
  out="$(HOME="$work/home dir" PATH="$work/bin:$PATH" FAKE_SSH_LOG="$work/ssh.log" FAKE_SSH_RULES="$rules" \
    CODEBOX_REMOTE_CONFIG="$work/home dir/config" "$launcher" "$@" 2>&1)"
  status=$?
  log="$(cat "$work/ssh.log")"
}

# No config and no host.
run ""
check "no host: status" "$status" 2
holds "no host: says where to set it" "$out" "HOST=user@host"
check "no host: ssh is not called" "$log" ""

printf 'HOST=dev@pc\nPROJECTS=src\nPROJECT=codebox-rs\n' > "$work/home dir/config"

run ""
check "attach default: status" "$status" 0
holds "attach default: checks the folder first" "$(printf '%s' "$log" | sed -n 1p)" 'test -d "$HOME/src/codebox-rs"'
holds "attach default: asks for a terminal" "$(printf '%s' "$log" | sed -n 2p)" "-t dev@pc"
holds "attach default: attaches or makes the session" "$(printf '%s' "$log" | sed -n 2p)" "tmux new-session -A -s codebox-rs"

run "" My.Project
holds "attach named: session name has no dot" "$log" "tmux new-session -A -s My_Project"
holds "attach named: folder keeps its name" "$log" 'cd "$HOME/src/My.Project"'

run "test -d=1" nowhere
check "unknown project: status" "$status" 2
holds "unknown project: names it" "$out" "no project 'nowhere'"
case "$log" in *"tmux new-session"*) check "unknown project: no session is made" made none ;; *) check "unknown project: no session is made" none none ;; esac

for bad in "two words" "a/b" ".." "-x" 'a;b' 'a$b'; do
  run "" build "$bad"
  check "bad project name [$bad]: status" "$status" 2
  check "bad project name [$bad]: ssh is not called" "$log" ""
done

run "dev@pc=255"
check "unreachable host: status" "$status" 3
holds "unreachable host: says nothing was done here" "$out" "Nothing was done on this machine"

run "cargo build=101" build
check "failed build: cargo's status comes back" "$status" 101
holds "build: runs in the project" "$log" 'cd "$HOME/src/codebox-rs" && cargo build --release'

run "" test
check "test: status" "$status" 0
holds "test: runs the workspace tests" "$log" "cargo test --workspace"

run "" sessions
check "sessions: status" "$status" 0
holds "sessions: lists tmux sessions" "$log" "tmux list-sessions"

run "" status
check "status: status" "$status" 0
holds "status: passes the project" "$log" "PROJECT=codebox-rs bash -ls"

run "" shell
holds "shell: opens a terminal on the host" "$log" "-t dev@pc"

run "" build a b
check "too many arguments: status" "$status" 2
check "too many arguments: ssh is not called" "$log" ""

run "" bogus extra
check "unknown command: status" "$status" 2

printf 'HOST=dev@pc\nPROJECTS=my src\n' > "$work/home dir/config"
run "" sessions
check "PROJECTS with a space: status" "$status" 2
check "PROJECTS with a space: ssh is not called" "$log" ""

if [ "$failures" -eq 0 ]; then echo "all passed"; else echo "$failures failed"; exit 1; fi
