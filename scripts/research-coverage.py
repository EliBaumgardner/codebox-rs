#!/usr/bin/env python3
"""Check the current reading list and protect the decision log.

status and inventory use project/current.json. The Stop hook inspects only
the requesting session. Do not crawl prior conversations or trust old caches.
"""
import glob
import json
import os
import re
import subprocess
import sys

HOME = os.path.expanduser("~")
REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
PC = "codebox@llm-server"
PC_REPO = "~/src/codebox-rs"

# The gate applies once an owner message in the session asks about evaluation or the project's direction.
# The first alternatives are the ones the TreeJev codebox-evaluation-context step already uses.
ACTIVATE = re.compile(
    r"evaluat|benchmark|saturat|calibrat|sampling|workload|test (set|sample)|hard(er)? (tasks|problems)|difficulty|"
    r"rrsi|gepa|improv\w*|generation|promot|approach|direction|resume|"
    r"continue (the |our |that |this )?(previous |last )?session",
    re.I,
)
READ_VERB = re.compile(r"(^|[\s;|&('\"])(cat|sed|head|tail|less|more|jq|awk|python3?|digest\S*)(\s|$)")
LIST_ONLY = re.compile(r"^\s*(ls|find|wc|grep\s+-\w*l\w*|stat|test|file)\b")
# Output sent to a file was written, not read; 2> and >& only move error output.
TO_FILE = re.compile(r"(?<![0-9&>])>{1,2}(?!&)\s*[^\s&|]")
# A section that proposes a direction. Only headings are checked, so a quoted word in prose does not hold an answer.
PROPOSAL = re.compile(
    r"^\s{0,3}(#{1,6}\s|\*\*)[^\n]*\b(propos|recommend|approach|plan\b|next steps?|direction|roadmap)",
    re.I | re.M,
)


def owner_messages(path):
    """Yield (timestamp, text) for each message the owner typed in a Claude or Codex transcript."""
    try:
        handle = open(path, errors="ignore")
    except OSError:
        return
    with handle:
        for line in handle:
            try:
                d = json.loads(line)
            except ValueError:
                continue
            if d.get("type") == "user":
                content = d.get("message", {}).get("content")
                if isinstance(content, str) and not content.startswith(("<", "Caveat")):
                    yield d.get("timestamp", ""), content
            elif d.get("type") == "response_item":
                p = d.get("payload", {})
                if p.get("type") == "message" and p.get("role") == "user":
                    text = "".join(c.get("text", "") for c in p.get("content", []) if isinstance(c, dict))
                    if text and not text.startswith("<") and "environment_context" not in text and "# AGENTS.md" not in text[:300]:
                        yield d.get("timestamp", ""), text


def inventory(session):
    """Read the shared manifest each time so updates reach existing sessions."""
    with open(os.path.join(REPO, "project", "current.json")) as handle:
        names = json.load(handle)["read"]
    if not names or len(names) != len(set(names)):
        raise ValueError("empty or duplicate context list")
    for name in names:
        if not os.path.isfile(os.path.join(REPO, name)):
            raise ValueError("missing current source: " + name)
    return {"documents": [{"kind": "doc", "id": n} for n in names]}


def tool_inputs(transcript):
    """Yield (kind, text) for each tool call in a Claude or Codex transcript: kind is read or shell."""
    try:
        handle = open(transcript, errors="ignore")
    except OSError:
        return
    with handle:
        for line in handle:
            try:
                d = json.loads(line)
            except ValueError:
                continue
            if d.get("type") == "assistant":
                for c in d.get("message", {}).get("content", []) or []:
                    if isinstance(c, dict) and c.get("type") == "tool_use":
                        inp = c.get("input", {}) or {}
                        if c.get("name") == "Read":
                            yield "read", inp.get("file_path", "")
                        elif c.get("name") in ("Write", "Edit", "NotebookEdit"):
                            yield "write", inp.get("file_path", "") or inp.get("notebook_path", "")
                        elif c.get("name") == "Bash":
                            yield "shell", inp.get("command", "")
            elif d.get("type") == "response_item":
                p = d.get("payload", {})
                if p.get("type") in ("function_call", "custom_tool_call"):
                    args = p.get("arguments") or p.get("input") or ""
                    try:
                        parsed = json.loads(args) if isinstance(args, str) else args
                    except ValueError:
                        parsed = args
                    cmd = parsed.get("cmd") or parsed.get("command") if isinstance(parsed, dict) else parsed
                    if isinstance(cmd, list):
                        cmd = " ".join(map(str, cmd))
                    yield "shell", str(cmd or "")


def reading_calls(transcript):
    calls = []
    for kind, text in tool_inputs(transcript):
        if kind == "read":
            calls.append(text)
        elif READ_VERB.search(text) and not LIST_ONLY.search(text) and not TO_FILE.search(text):
            calls.append(text)
    return calls


DECISION_LOG = "evaluation_decisions.json"
# A shell command that names the decision log and changes it.
SHELL_WRITE = re.compile(r"json\.dump|write_text|\btee\b|\bscp\b|\bcp\b|\bmv\b|sed\s+-i|apply_patch|\*\*\* (Update|Add) File")


def changed_decision_log(transcript):
    for kind, text in tool_inputs(transcript):
        if DECISION_LOG not in text:
            continue
        if kind == "write" or (kind == "shell" and (SHELL_WRITE.search(text) or TO_FILE.search(text))):
            return True
    return False


def results_check():
    """Run scripts/results.py --check on the active checkout; return its complaint, or "" when it passes."""
    try:
        out = subprocess.run(
            ["ssh", "-o", "ConnectTimeout=5", "-o", "BatchMode=yes", PC,
             f"cd {PC_REPO} && python3 scripts/results.py --check"],
            capture_output=True, text=True, timeout=40,
        )
        if out.returncode != 255:
            return "" if out.returncode == 0 else (out.stderr or out.stdout).strip()
    except (OSError, subprocess.SubprocessError):
        pass
    local = os.path.join(REPO, "scripts", "results.py")
    if not os.path.exists(local):
        return ""
    out = subprocess.run([sys.executable, local, "--check"], capture_output=True, text=True, timeout=40)
    return "" if out.returncode == 0 else (out.stderr or out.stdout).strip()


def coverage(session, transcript):
    inv = inventory(session)
    calls = reading_calls(transcript)
    blob = "\n".join(calls)
    unread = [d for d in inv["documents"] if d["id"] not in blob]
    total = len(inv["documents"])
    return total - len(unread), total, unread


def line(read, total):
    return f"Research coverage: {read} of {total} sources read"


def describe(item):
    return f"document {item['id']}"


def find_transcript(session):
    hits = glob.glob(os.path.join(HOME, ".claude", "projects", "*", f"{session}.jsonl"))
    hits += glob.glob(os.path.join(HOME, ".codex", "sessions", "*", "*", "*", f"*{session}.jsonl"))
    return hits[0] if hits else ""


def session_on_topic(transcript):
    return any(ACTIVATE.search(t) for _, t in owner_messages(transcript))


def last_answer(payload, transcript):
    text = payload.get("last_assistant_message")
    if isinstance(text, str) and text:
        return text
    last = ""
    for raw in open(transcript, errors="ignore"):
        try:
            d = json.loads(raw)
        except ValueError:
            continue
        if d.get("type") == "assistant":
            parts = [c.get("text", "") for c in d.get("message", {}).get("content", []) or [] if isinstance(c, dict) and c.get("type") == "text"]
            if any(parts):
                last = "\n".join(parts)
    return last


def gate():
    payload = json.load(sys.stdin)
    cwd = payload.get("cwd", "")
    if not re.match(r"^/Users/[^/]+/Documents/Git[Hh]ub/[Cc]ode[Bb]ox-rs(/|$)|^/home/codebox/src/codebox-rs(/|$)", cwd):
        return 0
    session = payload.get("session_id") or payload.get("conversationId") or ""
    transcript = payload.get("transcript_path") or find_transcript(session)
    if not session or not transcript or not os.path.exists(transcript):
        return 0
    if changed_decision_log(transcript):
        complaint = results_check()
        if complaint:
            sys.stderr.write(
                "State gate (codebox-rs AGENTS.md): this session changed eval-train/evaluation_decisions.json and "
                "`python3 scripts/results.py --check` on the active checkout fails:\n" + complaint + "\n"
                "Add the result record, run `python3 scripts/results.py`, rewrite project/state.md so its opening line "
                "names the newest decision, review project/current.json, then answer.\n"
            )
            return 2
    mode = ""
    turn_file = os.environ.get("TREEJEV_TURN_FILE", "")
    if turn_file and os.path.exists(turn_file):
        with open(turn_file) as f:
            mode = (json.load(f).get("values") or {}).get("mode", "")
    if mode in ("light", "task") or not session_on_topic(transcript):
        return 0
    read, total, unread = coverage(session, transcript)
    if read == total:
        return 0
    answer = last_answer(payload, transcript)
    stated = line(read, total) in answer
    proposes = PROPOSAL.search(answer)
    if stated and not proposes:
        return 0
    first = "\n".join(f"  {describe(u)}" for u in unread[:12])
    problem = []
    if not stated:
        problem.append(f"it does not state \"{line(read, total)}\"")
    if proposes:
        problem.append(f"it proposes a direction (\"{proposes.group(0).strip()[:80]}\") before the record is read")
    sys.stderr.write(
        "Research gate (codebox-rs AGENTS.md, Research before deciding): this session works on the project's "
        f"direction and has read {read} of {total} sources in its record. The answer is held because "
        + " and ".join(problem)
        + ". Read the missing current sources, then answer. An answer before the record "
        "is read states the coverage line, names what is unread and what that leaves unknown, and proposes "
        f"nothing. `python3 {os.path.abspath(__file__)} status {session}` lists every source. First unread:\n" + first + "\n"
    )
    return 2


def main():
    cmd = sys.argv[1] if len(sys.argv) > 1 else "status"
    if cmd == "gate":
        return gate()
    session = os.environ.get("CLAUDE_SESSION_ID") or os.environ.get("CODEX_THREAD_ID") or ""
    args = [a for a in sys.argv[2:] if not a.startswith("--")]
    if args:
        session = args[0]
    if not session and cmd != "inventory":
        sys.stderr.write("usage: research-coverage.py status|inventory <session-id>\n")
        return 1
    if cmd == "inventory":
        inv = inventory(session)
        for item in inv["documents"]:
            print(describe(item))
        return 0
    transcript = find_transcript(session)
    read, total, unread = coverage(session, transcript)
    print(line(read, total))
    for u in unread:
        print("  unread:", describe(u))
    return 0


if __name__ == "__main__":
    sys.exit(main())
