"""Records CodeBox's session-data hub sink (treeval.githubsink through treeval.ledger) as fixtures for the Rust port.

    PYTHONPATH=<CodeBox> python3 record_hub.py <out dir>

Builds a local bare "origin" holding a project's eval/ledger.jsonl and a bare, shallow, blobless clone of it, points a
project's [session_data] at that clone, then runs ledger commands through treeval.ledger.main and records what they
print, the ledger in the clone's tree after each write, the commit messages, and describe and fast_import_path cases.
"""

import contextlib
import io
import json
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

from treeval import githubsink, ledger

out = Path(sys.argv[1])
work = Path(tempfile.mkdtemp(prefix="hubfx-")).resolve()

seed_rows = [
    {"id": "r0000001", "date": "2026-11-01T10:00:00.000000-05:00", "session": "s1", "kind": "claim", "subject": "analyst:a", "label": "refuted", "cause": "misread", "evidence": "a.cpp:1"},
    {"id": "r0000002", "date": "2026-11-02T10:00:00.000000-05:00", "session": "s1", "kind": "decision", "subject": "tree:t", "label": "a", "predicted": "a", "confidence": 0.9},
    {"id": "r0000003", "date": "2026-11-03T10:00:00.000000-05:00", "session": "s1", "kind": "claim", "subject": "analyst:a", "label": "confirmed", "supersedes": "r0000001", "note": "café"},
]
seed = "".join(json.dumps(row, ensure_ascii=False) + "\n" for row in seed_rows)
setup = """set -e
g() { git -c commit.gpgsign=false -c core.hooksPath=/dev/null -c user.name=fx -c user.email=fx@example.invalid "$@"; }
git init -q -b main seed
mkdir -p seed/P/eval seed/P/per-prompt
cp ledger.seed seed/P/eval/ledger.jsonl
printf 'x\\n' > seed/P/per-prompt/table.tsv
printf 'readme\\n' > seed/README.md
(cd seed && g add -A && GIT_AUTHOR_DATE='2026-11-04T10:00:00-05:00' GIT_COMMITTER_DATE='2026-11-04T10:00:00-05:00' g commit -q -m seed)
git clone -q --bare seed origin.git
git -C origin.git config uploadpack.allowFilter true
git -C origin.git config uploadpack.allowAnySHA1InWant true
git clone -q --bare --depth=1 --filter=blob:none "file://$PWD/origin.git" clone.git
git -C clone.git config remote.origin.fetch '+refs/heads/*:refs/remotes/origin/*'
git -C clone.git fetch -q origin
git -C clone.git config user.name fx
git -C clone.git config user.email fx@example.invalid
mkdir -p project/.claude
printf '[pipeline]\\neval_ledger = "data/ledger.jsonl"\\n\\n[session_data]\\nproject = "P"\\ngithub = "owner/P-data"\\ngithub_clone = "%s/clone.git"\\n' "$PWD" > project/.claude/research.toml
"""
(work / "ledger.seed").write_text(seed, encoding="utf-8")
subprocess.run(["sh", "-c", setup], cwd=work, check=True)

project = work / "project"
os.environ["TREEJEV_PROJECT_DIR"] = str(project)
os.environ["CLAUDE_CODE_SESSION_ID"] = "sess-h"
os.environ.pop("CODEBOX_REPLAY", None)


def git_out(*args):
    return subprocess.run(["git", "-C", str(work / "clone.git"), *args], capture_output=True, text=True).stdout


def ledger_text():
    return git_out("show", "refs/heads/main:P/eval/ledger.jsonl")


def run(argv):
    stdout, stderr = io.StringIO(), io.StringIO()
    with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(stderr):
        try:
            code = ledger.main(argv)
        except SystemExit as stop:
            code = stop.code
    return {"argv": argv, "code": code, "stdout": stdout.getvalue(), "stderr": stderr.getvalue(),
            "ledger": ledger_text(), "message": git_out("log", "-1", "--format=%B", "refs/heads/main"),
            "commits": git_out("rev-list", "--count", "refs/heads/main").strip(),
            "files": git_out("ls-tree", "-r", "--name-only", "refs/heads/main")}


steps = [
    ["ledger", "failures"],
    ["ledger", "report", "--subject", "tree"],
    ["ledger", "add", "--kind", "claim", "--subject", "analyst:a", "--label", "refuted", "--cause", "scope", "--note", "naïve — wrong"],
    ["ledger", "judge", "r0000003", "upheld"],
    ["ledger", "failures"],
    ["align", "open", "--subject", "analyst:a", "--failures", "all", "--cause", "scope", "--change", "brief"],
    ["ledger", "line", "--session", "sess-h"],
]
runs = [run(argv) for argv in steps]

ids = {}
def norm(text):
    for found in re.findall(r"\br[0-9a-f]{8}\b", text):
        ids.setdefault(found, f"<id{len(ids)}>")
    for found, name in ids.items():
        text = text.replace(found, name)
    text = re.sub(r'"date": "[^"]*"', '"date": "<date>"', text)
    return text.replace(str(work), "<work>")

fx = {
    "seed": seed,
    "setup": setup,
    "runs": [{key: norm(value) if isinstance(value, str) else value for key, value in entry.items()} for entry in runs],
    "describe": [
        {"label": label, "changes": changes, "session": session, "text": githubsink.describe(label, [tuple(c) for c in changes], session)}
        for label, changes, session in [
            ("eval", [["M", "P/eval/ledger.jsonl"]], None),
            ("session abc", [["A", "P/transcripts/a.jsonl"], ["A", "P/transcripts/b.jsonl"], ["M", "P/eval/ledger.jsonl"], ["D", "P/zeta/x"],
                             ["A", "README.md"], ["M", "P/per-prompt/t.tsv"], ["A", "P/alpha/y"]], "abc-123"),
        ]
    ],
    "fastImportPath": {path: githubsink.fast_import_path(path) for path in ["P/eval/ledger.jsonl", "P/a b/c.txt", "P/café.md", 'P/q"x\\y', "P/~tilde"]},
}
out.mkdir(parents=True, exist_ok=True)
(out / "expected.json").write_text(json.dumps(fx, indent=1, ensure_ascii=False))
print("wrote", out / "expected.json")
