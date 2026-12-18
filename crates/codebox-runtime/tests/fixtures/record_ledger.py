"""Records CodeBox's eval ledger behaviour (treeval.ledger, ledger_stats, ledger_store) as fixtures for the Rust port.

    PYTHONPATH=<CodeBox> python3 record_ledger.py <out dir>

Writes expected.json: the synthetic ledger, the statistics on it and the stdout and exit code of every read command,
run through treeval.ledger.main in a temporary project whose `.claude/research.toml` points the ledger at a local file.
"""

import contextlib
import io
import json
import os
import sys
import tempfile
from pathlib import Path

from treeval import ledger, ledger_stats, ledger_store

out = Path(sys.argv[1])
work = Path(tempfile.mkdtemp(prefix="ledgerfx-")).resolve()
(work / ".claude").mkdir()
(work / ".claude" / "research.toml").write_text('[pipeline]\neval_ledger = "data/ledger.jsonl"\n\n[evals]\nmin_n = 4\n')
values = ledger_store.settings(work)

rows = []


def row(rid, date, kind, subject, label, **fields):
    entry = {"id": rid, "date": date, "session": fields.pop("session", "s1"), "kind": kind, "subject": subject, "label": label}
    entry.update(fields)
    rows.append(entry)


T = "2026-11-{:02d}T10:00:00.000000-05:00"
row("r001", T.format(1), "claim", "analyst:agy/hydrogen", "confirmed", group="g1", question="q1", finding="f1", severity="P0", cost=0.5)
row("r002", T.format(1), "claim", "analyst:agy/hydrogen", "corrected", group="g1", question="q1", finding="f2", cost=0.25)
row("r003", T.format(2), "claim", "analyst:agy/hydrogen", "refuted", group="g1", cause="misread", evidence="a.cpp:3")
row("r004", T.format(2), "claim", "analyst:agy/hydrogen", "unverified", group="g1")
row("r005", T.format(2), "miss", "analyst:agy/hydrogen", "missed", severity="P1", note="missed the lock")
row("r006", T.format(3), "claim", "worker:agy/flash", "confirmed", question="q1", finding="f1")
row("r007", T.format(3), "claim", "worker:agy/flash", "stale", question="q1", finding="f3")
row("r008", T.format(3), "claim", "worker:agy/flash", "refuted", cause="invented", session="s2")
row("r009", T.format(4), "step", "builder:agy/hydrogen", "accepted")
row("r010", T.format(4), "step", "builder:agy/hydrogen", "revised", cause="scope", note="changed a budget")
row("r011", T.format(5), "outcome", "builder:agy/hydrogen", "re-edited", unit="fp1")
row("r012", T.format(5), "outcome", "builder:agy/hydrogen", "held", unit="fp2")
row("r013", T.format(5), "judge", "coordinator:claude", "upheld", unit="r003")
row("r014", T.format(6), "turn", "orchestrator:claude", "1")
row("r015", T.format(6), "turn", "orchestrator:claude", "0", cause="reasoning", session="s2")
row("r016", T.format(6), "report", "analyst:agy/hydrogen", "accept with corrections")
row("r017", T.format(7), "conclusion", "position:claude/opus", "kept")
row("r018", T.format(7), "conclusion", "position:claude/opus", "overruled")
for index, (predicted, right, confidence) in enumerate([
        ("light", "light", 0.9), ("light", "light", 0.8), ("light", "code", 0.3), ("light", "light", 0.6), ("light", "light", 0.55),
        ("research", "research", 0.95), ("research", "code", 0.4), ("research", "research", 0.7), ("research", "code", 0.45),
        ("research", "research", 0.85), ("research", "research", 0.65), ("skip", "skip", 0.9), ("skip", "code", 0.2),
        ("code", "code", 1.0)]):
    row(f"r1{index:02d}", T.format(8), "decision", "tree:turn_test", right, predicted=predicted, confidence=confidence)
row("r150", T.format(8), "decision", "tree:other_tree", "a", predicted="a")
row("r151", T.format(9), "alignment", "worker:agy/flash", "open", failures=["r008"], cause="invented", change="brief rule", baseline={"k": 2, "n": 3}, session="s2")
row("r152", T.format(9), "alignment", "analyst:agy/hydrogen", "open", failures=["r003"], cause="misread", mechanism="tree:answer_check", finding="scope", baseline={"k": 2, "n": 4})
row("r153", T.format(10), "replay", "analyst:agy/hydrogen", "fixed", alignment="r152", unit="r003", source="replay", evidence="run", evidence_sha256="a"*64)
row("r157", T.format(10), "replay", "analyst:agy/hydrogen", "held", alignment="r152", unit="r001", source="replay", evidence="run", evidence_sha256="b"*64)
row("r154", T.format(10), "alignment", "builder:agy/hydrogen", "waived", failures=["r010"])
row("r155", T.format(11), "alignment", "orchestrator:claude", "open", failures=["r015"], cause="reasoning")
row("r156", T.format(11), "align-event", "orchestrator:claude", "reverted", alignment="r155")
for index in range(5):
    row(f"r16{index}", T.format(12 + index), "claim", "analyst:agy/hydrogen", "confirmed" if index != 2 else "refuted",
        cause="misread" if index == 2 else None, session="s1", exposures=["tree:answer_check"],
        started_at=T.format(9 if index == 0 else 12 + index), finding="scope")
row("r170", T.format(20), "claim", "analyst:agy/hydrogen", "confirmed", supersedes="r004")
for entry in rows:
    for key in [k for k, v in entry.items() if v is None]:
        del entry[key]

ledger_path = Path(values["ledger"])
ledger_path.parent.mkdir(parents=True)
ledger_path.write_text("".join(json.dumps(entry) + "\n" for entry in rows))
loaded = ledger_store.load(str(ledger_path))

fx = {"rows": rows, "values": {k: v for k, v in values.items() if k not in ("ledger", "root")}}
fx["loadedIds"] = [entry["id"] for entry in loaded]
fx["validity"] = {entry["id"]: ledger_stats.validity(entry) for entry in loaded}
fx["wilson"] = [[k, n, *ledger_stats.wilson(k, n)] for k, n in [(0, 0), (0, 5), (5, 5), (3, 7), (114, 124), (26, 26), (1, 2)]]
fx["rateText"] = [[k, n, ledger_stats.rate_text(k, n)] for k, n in [(0, 0), (0, 5), (5, 5), (3, 7), (114, 124), (26, 26), (1, 2)]]
fx["subjects"] = ledger_stats.subjects(loaded)
fx["summaries"] = {s: ledger_stats.subject_summary(loaded, s) for s in fx["subjects"]}
fx["summaryLines"] = {s: ledger_stats.summary_line(fx["summaries"][s]) for s in fx["subjects"]}
fx["floors"] = {s: ledger_stats.floors(loaded, s, values) for s in fx["subjects"] if s.startswith("tree:")}
fx["overlap"] = {"all": ledger_stats.overlap(loaded, None), "q1": ledger_stats.overlap(loaded, "q1"), "none": ledger_stats.overlap(loaded, "q9")}
fx["failures"] = [entry["id"] for entry in ledger_stats.failures(loaded)]
fx["unaligned"] = [entry["id"] for entry in ledger_stats.unaligned(loaded)]
fx["recall"] = {s: [ledger_stats.recall(loaded, s), ledger_stats.recall(loaded, s, ledger_store.SEVERE)] for s in fx["subjects"]}
fx["alignmentStatus"] = [ledger_stats.alignment_status(a, loaded, values) for a in ledger_stats.alignments(loaded)]
fx["statusLines"] = [ledger_stats.status_line(status, values) for status in fx["alignmentStatus"]]
fx["failureLines"] = [ledger_stats.failure_line(entry) for entry in ledger_stats.failures(loaded)]

errors = []
for kind, label, fields in [("nope", "x", {}), ("claim", "bogus", {}), ("decision", "a", {}), ("claim", "confirmed", {"cause": "luck"}),
                            ("claim", " Confirmed ", {"cause": "misread", "note": "", "unit": None, "group": "g"}),
                            ("decision", "a", {"predicted": "b", "confidence": 0.5})]:
    try:
        made = ledger_store.make_row(kind, "analyst:x", label, session="s9", **fields)
        errors.append({"kind": kind, "label": label, "fields": fields,
                       "row": {k: v for k, v in made.items() if k not in ("id", "date")}})
    except ValueError as error:
        errors.append({"kind": kind, "label": label, "fields": fields, "error": str(error)})
fx["makeRow"] = errors

commands = [
    ["ledger", "report"], ["ledger", "report", "--subject", "analyst"], ["ledger", "report", "--since", "2026-11-08"],
    ["ledger", "report", "--subject", "nobody"], ["ledger", "floors"], ["ledger", "floors", "--tree", "turn_test"],
    ["ledger", "floors", "--tree", "missing"], ["ledger", "overlap"], ["ledger", "overlap", "--question", "q9"],
    ["ledger", "failures"], ["ledger", "failures", "--unaligned"], ["ledger", "failures", "--subject", "worker"],
    ["ledger", "state", "--session", "s2"], ["ledger", "state", "--session", "s1"], ["ledger", "state", "--session", "zz"],
    ["ledger", "line", "--session", "s1"], ["ledger", "line", "--session", "s2"], ["ledger", "line", "--session", "zz"],
    ["align", "status"], ["align", "status", "--json"], ["align", "status", "r152"], ["realign"],
]
os.environ["TREEJEV_PROJECT_DIR"] = str(work)
os.environ.pop("CLAUDE_CODE_SESSION_ID", None)
os.environ.pop("TREEJEV_SESSION", None)
fx["commands"] = []
for argv in commands:
    stdout, stderr = io.StringIO(), io.StringIO()
    with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(stderr):
        try:
            code = ledger.main(argv)
        except SystemExit as stop:
            code = stop.code
    fx["commands"].append({"argv": argv, "code": code, "stdout": stdout.getvalue().replace(str(work), "<work>"),
                           "stderr": stderr.getvalue().replace(str(work), "<work>")})

import re
import shutil

def run(argv):
    stdout, stderr = io.StringIO(), io.StringIO()
    with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(stderr):
        try:
            code = ledger.main(argv)
        except SystemExit as stop:
            code = stop.code
    return {"argv": argv, "code": code, "stdout": stdout.getvalue().replace(str(work), "<work>"), "stderr": stderr.getvalue().replace(str(work), "<work>")}

os.environ["CLAUDE_CODE_SESSION_ID"] = "sess-w"
writes = []
writes.append(run(["ledger", "add", "--kind", "claim", "--subject", "analyst:x", "--label", " Confirmed ", "--note", "n", "--confidence", "0.5", "--group", ""]))
writes.append(run(["ledger", "add", "--kind", "decision", "--subject", "tree:t", "--label", "a"]))
writes.append(run(["ledger", "add", "--kind", "decision", "--subject", "tree:t", "--label", "a", "--predicted", "b", "--confidence", "0.25", "--cost", "1.5"]))
writes.append(run(["ledger", "judge", "r003", "overturned", "--note", "it was right", "--cause", "misread"]))
writes.append(run(["ledger", "judge", "r999", "upheld"]))
writes.append(run(["ledger", "judge", "r008", "upheld"]))
writes.append(run(["align", "open", "--subject", "analyst:agy/hydrogen", "--failures", "r005", "--cause", "coverage", "--change", "brief: read callers", "--files", "a.md,b.md"]))
opened = writes[-1]["stdout"].split()[0]
writes.append(run(["align", "open", "--subject", "x", "--failures", "r001"]))
writes.append(run(["align", "open", "--subject", "analyst:agy/hydrogen", "--failures", "all", "--cause", "misread", "--waive", "one-off"]))
writes.append(run(["align", "replay", opened, "r005", "fixed", "--note", "ok"]))
writes.append(run(["align", "replay", opened, "r001", "fixed"]))
writes.append(run(["align", "replay", opened, "r005", "held"]))
writes.append(run(["align", "replay", opened, "r001", "held"]))
writes.append(run(["align", "replay", "r000", "r001", "held"]))
writes.append(run(["align", "revert", "r151", "--note", "undo"]))
writes.append(run(["align", "revert", "r000"]))
writes.append(run(["realign", "off"]))
writes.append(run(["ledger", "state", "--session", "s2"]))
writes.append(run(["realign"]))
writes.append(run(["realign", "on"]))
local = (work / ".claude" / "research.local.toml").read_text()
after = ledger_path.read_text().splitlines()[len(rows):]
ids = {}
def norm(text):
    for found in re.findall(r"\br[0-9a-f]{8}\b", text):
        ids.setdefault(found, f"<id{len(ids)}>")
    for found, name in ids.items():
        text = text.replace(found, name)
    return text
written = [json.loads(norm(line)) for line in after]
for entry in written:
    entry.pop("date")
fx["writes"] = [{**w, "stdout": norm(w["stdout"]), "stderr": norm(w["stderr"])} for w in writes]
fx["written"] = written
fx["localToml"] = local

import subprocess
from treeval import fingerprint as fingerprint_module

ingest = Path(tempfile.mkdtemp(prefix="ledgeringest-")).resolve()
review_text = """# Review of g7

> Verdict: Accept with corrections.

## Claim ledger

| # | Claim | Where | Severity | Verdict | Cause |
|---|---|---|---|---|---|
| 1 | the lock is held \\| twice | a.cpp:2 | **P1** high | Confirmed | |
| 2 | the size is wrong | a.cpp:3 | p2 | **Refuted** | misread the loop |
| 3 | odd | b.cpp:1 | | maybe | |
|  | no number | | | Confirmed | |

## Missed findings

| # | Finding | Where | Severity | Cause |
|---|---|---|---|---|
| 1 | the destructor leaks | a.cpp:9 | P0 | coverage |
"""
findings_text = """# Findings

## Claims
- a.cpp:2 the lock is held quote: "lock()"
- b.cpp:7 the size quote: "size"

## Coverage
- c.cpp:1 not a claim
"""
batch_text = "label\tunit\tseverity\tcause\tevidence\tnote\tfinding\nconfirmed\t1\tP1\t\tsrc/a.cpp:2\tok\tf1\nrefuted\t2\t\tMisread\tb.cpp:7\n\nunverified\t3\n"
bad_batch = "confirmed\t2\t\t\ta.cpp:2\twrong place\n"
transcript = "\n".join(json.dumps(entry) for entry in [
    {"type": "user", "message": {"content": "earlier prompt"}},
    {"type": "assistant", "message": {"content": [{"type": "tool_use", "name": "Edit", "input": {"file_path": str(ingest / "Source/old.cpp")}}]}},
    {"type": "user", "message": {"content": "change a and b"}},
    {"type": "assistant", "message": {"content": [{"type": "tool_use", "name": "Edit", "input": {"file_path": str(ingest / "Source/a.cpp")}}]}},
    {"type": "assistant", "isSidechain": True, "message": {"content": [{"type": "tool_use", "name": "Edit", "input": {"file_path": str(ingest / "Source/c.cpp")}}]}},
    {"type": "assistant", "message": {"content": [{"type": "tool_use", "name": "Bash", "input": {"command": "refactor.edit Source/b.cpp <<< all"}}]}},
]) + "\n"
files = {
    ".claude/research.toml": '[pipeline]\neval_ledger = "data/ledger.jsonl"\n',
    "review.md": review_text,
    "findings.md": findings_text,
    "batch.tsv": batch_text,
    "bad.tsv": bad_batch,
    "transcript.jsonl": transcript.replace(str(ingest), "<ingest>"),
    "turn.json": json.dumps({"turn": 3, "values": {"mode": "code", "size": "small"}}),
    "fake/bin/turn-scope.sh": "#!/bin/sh\nprintf 'Source/a.cpp:2\\nSource/a.cpp:3\\nSource/a.cpp:99\\nSource/b.cpp:1\\nSource/c.cpp:1\\nREADME:1\\nSource/a.cpp:x\\n'\n",
    "before/Source/a.cpp": "int a = 0;\n",
    "data/fingerprints/old-step.json": json.dumps({"key": "old-step", "subject": "builder:agy/hydrogen", "date": "2026-10-01T10:00:00-05:00",
                                                  "files": ["Source/a.cpp"], "lines": ["int removed_later_value = 1;", "int stays_forever_value = 2;"]}),
    "data/fingerprints/new-step.json": json.dumps({"key": "new-step", "subject": "builder:agy/hydrogen", "date": "2099-01-01T10:00:00-05:00",
                                                  "files": ["Source/a.cpp"], "lines": ["int never_checked_value = 3;"]}),
}
repo_script = """set -e
g() { git -c commit.gpgsign=false -c core.hooksPath=/dev/null -c user.name=fx -c user.email=fx@example.invalid "$@"; }
git init -q -b main .
printf 'int removed_later_value = 1;\\nint stays_forever_value = 2;\\n' > Source/a.cpp
g add Source/a.cpp
GIT_AUTHOR_DATE='2026-10-02T10:00:00-05:00' GIT_COMMITTER_DATE='2026-10-02T10:00:00-05:00' g commit -q -m one
printf 'int stays_forever_value = 2;\\nint fresh_line_in_place = 9;\\nint another_new_line_here = 10;\\n' > Source/a.cpp
GIT_AUTHOR_DATE='2026-10-03T10:00:00-05:00' GIT_COMMITTER_DATE='2026-10-03T10:00:00-05:00' g commit -q -am two
printf 'int b_line_that_is_long = 1;\\n' > Source/b.cpp
"""
for relative, content in files.items():
    path = ingest / relative
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(content.replace("<ingest>", str(ingest)))
(ingest / "fake/bin/turn-scope.sh").chmod(0o755)
(ingest / "Source").mkdir(exist_ok=True)
subprocess.run(["sh", "-c", repo_script], cwd=ingest, check=True)

fingerprint_module.__file__ = str(ingest / "fake" / "treeval" / "fingerprint.py")
os.environ["TREEJEV_PROJECT_DIR"] = str(ingest)
os.environ["CLAUDE_CODE_SESSION_ID"] = "sess-i"
before_cwd = os.getcwd()
os.chdir(ingest)

def run_ingest(argv, stdin=None):
    stdout, stderr = io.StringIO(), io.StringIO()
    saved = sys.stdin
    if stdin is not None:
        sys.stdin = io.StringIO(stdin)
    with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(stderr):
        try:
            code = ledger.main(argv)
        except SystemExit as stop:
            code = stop.code
    sys.stdin = saved
    scrub = lambda text: text.replace(str(ingest), "<ingest>")
    return {"argv": argv, "stdin": stdin, "code": code, "stdout": scrub(stdout.getvalue()), "stderr": scrub(stderr.getvalue())}

payload = json.dumps({"transcript_path": "<ingest>/transcript.jsonl"})
steps = [
    (["ledger", "review", "review.md", "--subject", "analyst:agy/hydrogen"], None),
    (["ledger", "review", "review.md", "--subject", "analyst:agy/hydrogen"], None),
    (["ledger", "batch", "bad.tsv", "--subject", "worker:agy/flash", "--group", "findings.md"], None),
    (["ledger", "batch", "batch.tsv", "--subject", "worker:agy/flash", "--group", "findings.md", "--question", "q4"], None),
    (["ledger", "batch", "batch.tsv", "--subject", "tree:t", "--group", "g9", "--kind", "decision"], None),
    (["ledger", "fingerprint", "--key", "step-1", "--subject", "builder:agy/hydrogen", "--before", "before"], None),
    (["ledger", "fingerprint", "--key", "step-2", "--subject", "builder:agy/hydrogen", "--before", "Source"], None),
    (["ledger", "outcomes"], None),
    (["ledger", "outcomes"], None),
    (["ledger", "line", "--session", "sx", "--turn-file", "turn.json"], payload),
    (["ledger", "line", "--session", "sy", "--turn-file", "turn.json"], "{}"),
    (["ledger", "sample", "--n", "0"], None),
    (["ledger", "add", "--kind", "nope", "--subject", "x", "--label", "y"], None),
    (["ledger", "add", "--subject", "x"], None),
    (["ledger", "report", "--since", "yesterday"], None),
]
ingest_runs = []
for argv, stdin in steps:
    ingest_runs.append(run_ingest(argv, None if stdin is None else stdin.replace("<ingest>", str(ingest))))
os.chdir(before_cwd)
ingest_ids = {}
def norm_ingest(text):
    for found in re.findall(r"\br[0-9a-f]{8}\b", text):
        ingest_ids.setdefault(found, f"<id{len(ingest_ids)}>")
    for found, name in ingest_ids.items():
        text = text.replace(found, name)
    return text.replace(str(ingest), "<ingest>")
ingest_written = [json.loads(norm_ingest(line)) for line in (ingest / "data/ledger.jsonl").read_text().splitlines()]
for entry in ingest_written:
    entry.pop("date")
prints = {}
for path in sorted((ingest / "data/fingerprints").glob("*.json")):
    mark = json.loads(path.read_text())
    mark.pop("date")
    prints[path.name] = mark
fx["ingest"] = {"files": files, "repoScript": repo_script,
                "runs": [{**run, "stdout": norm_ingest(run["stdout"]), "stderr": norm_ingest(run["stderr"]),
                          "stdin": None if run["stdin"] is None else run["stdin"].replace(str(ingest), "<ingest>")} for run in ingest_runs],
                "written": ingest_written, "fingerprints": prints,
                "marker": (ingest / "data/.outcomes-checked").read_text()}

usage_cases = [["nope"], ["ledger"], ["ledger", "zap"], ["align", "replay", "a", "b", "c"],
               ["ledger", "add", "--kind", "claim", "--subject", "s", "--label", "l", "--confidence", "x"],
               ["ledger", "report", "extra"], ["ledger", "report", "--sub"], ["ledger", "add", "--kind", "nope", "--subject", "x", "--label", "y"],
               ["ledger", "add", "--subject", "x"], ["realign", "maybe"], ["ledger", "judge", "r1"], ["align", "status", "--js"]]
fx["usageErrors"] = []
for argv in usage_cases:
    result = run(argv)
    fx["usageErrors"].append({"argv": argv, "code": result["code"], "error": result["stderr"].rstrip("\n").split("\n")[-1]})

out.mkdir(parents=True, exist_ok=True)
tree_eval = str(Path(ledger.__file__).resolve().parents[1] / "bin" / "tree-eval")
text = json.dumps(fx, indent=1).replace(tree_eval, "<tree-eval>").replace(str(Path.home()), "<home>")
(out / "expected.json").write_text(text)
print("wrote", out / "expected.json")
