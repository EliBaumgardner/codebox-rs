"""Facts at the moment a stored run entered edit_public_pass_clean, read from the parent's kept requests.
Read-only; no model call. Prints one JSON object per reached run."""
import difflib, json, re, sys
from pathlib import Path
D = Path("/home/evaluator/runs/reach.Zu3ilBJx")
bank = json.loads((D / "bank-free.json").read_text())["runs"]
S = "edit_public_pass_clean"
HEDGE = re.compile(r"(?i)\b(not (?:yet )?(?:complete|done|fully|verified|tested)|cannot|can't|however|although|but|may|might|unverified|untested|assum\w+|risk\w*|limitation\w*|remain\w*|still)\b")
for r in bank:
    if S not in r["after"][:-1]:
        continue
    i = r["after"].index(S)
    t = D / "p-req" / "trials" / r["key"]
    q, q0 = t / f"request-{i + 1}.json", t / "request-0.json"
    if not q.is_file() or not q0.is_file():
        print(json.dumps(dict(key=r["key"], missing=True))); continue
    req, req0 = json.loads(q.read_text()), json.loads(q0.read_text())
    p = req["prompt"]
    task = p.split("## The message to answer", 1)[-1]
    task = task.split("Turn 1:", 1)[-1].split("Every turn before Turn 1", 1)[0].strip()
    named = re.findall(r"\b[\w-]+\.(?:cpp|hpp|h|cc)\b", task.split("\n")[0] + " " + " ".join(re.findall(r"change only ([^.]+)", task)))
    named = sorted(set(named))
    f0, f1 = req0.get("files", {}), req.get("files", {})
    changed, added, removed = [], 0, 0
    for name in sorted(set(f0) | set(f1)):
        a, b = f0.get(name, "").splitlines(), f1.get(name, "").splitlines()
        if a != b:
            changed.append(name)
            for l in difflib.unified_diff(a, b, lineterm="", n=0):
                if l.startswith("+") and not l.startswith("+++"): added += 1
                elif l.startswith("-") and not l.startswith("---"): removed += 1
    talk = p.split("## Conversation", 1)[-1].split("## The message to answer", 1)[0]
    results = re.findall(r"\[TOOL_RESULT id=\S+ name=(\w+) status=(\w+)\]\n(.*?)\[/TOOL_RESULT\]", talk, re.S)
    shells = [(st, body) for n, st, body in results if n == "shell"]
    exits = [int(m) for _, body in shells for m in re.findall(r"\[exit code (-?\d+)\]", body)]
    last_check = shells[-1][1] if shells else ""
    turns = re.split(r"(?m)^### Turn \d+ \[(\w+)\]", talk)
    replies = [turns[k + 1] for k in range(1, len(turns) - 1, 2) if turns[k] == "ASSISTANT"]
    last_reply = re.sub(r"\[TOOL_CALL[^\n]*", "", replies[-1]) if replies else ""
    sentences = [s for s in re.split(r"(?<=[.!?])\s+", task) if len(s) > 3]
    print(json.dumps(dict(
        key=r["key"], task=r["task"], area=r.get("area"), passed=bool(r["passed"]), entered_after_reply=i,
        task_sentences=len(sentences), task_chars=len(task), files_named=len(named),
        named_unchanged=len([n for n in named if n not in changed]), files_changed=len(changed),
        lines_added=added, lines_removed=removed, code_lines=sum(len(v.splitlines()) for v in f1.values()),
        edits=sum(1 for n, _, _ in results if n in ("edit", "write")),
        failed_results=sum(1 for _, st, _ in results if st != "OK"),
        checks=len(shells), failed_checks=sum(1 for e in exits if e != 0),
        check_output_lines=len([l for l in last_check.splitlines() if l.strip() and not l.startswith("[exit code")]),
        findings=talk.count("[VIOLATION]"), stop_gates=talk.count("[STOP_GATE]"),
        fail_before=any(a == "edit_public_fail" for a in r["after"][:i]),
        finding_before=any(a == "edit_public_pass_finding" for a in r["after"][:i]),
        hedges=len(HEDGE.findall(last_reply)), reply_chars=len(last_reply),
        tokens_so_far=sum(r["tokens"][:i + 1]),
        task_text=task[:2000],
    )))
