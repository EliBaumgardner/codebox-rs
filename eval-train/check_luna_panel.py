"""Native controls for repository-authored Luna fixtures only. No model answers."""

import argparse
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import tempfile

from build_luna_panel import build, save
from eval_suite import workers


def fingerprint(root):
    files = {}
    for path in sorted(root.rglob("*")):
        if path.is_symlink():
            raise ValueError("unexpected symlink")
        if path.is_file():
            files[str(path.relative_to(root))] = hashlib.sha256(path.read_bytes()).hexdigest()
    return files


def qualify(root, task, evidence, *, image=None):
    name = task["id"]
    logs = evidence / name
    logs.mkdir()
    folder = root / "tasks" / name
    meta = json.loads((folder / "task.json").read_text())
    overlay = root / "controls" / name
    results = {}
    for variant, patch in (
        ("starter", None), ("reference", folder / "solution"),
        ("alternative", overlay / "alt"), ("incomplete", overlay / "bad"),
    ):
        log = logs / (variant + ".log")
        with tempfile.TemporaryDirectory() as tmp:
            tree = Path(tmp) / "project"
            shutil.copytree(folder / "workspace", tree)
            if patch:
                shutil.copytree(patch, tree, dirs_exist_ok=True)
            verdict = workers.grade(dict(image=image), dict(meta, folder=str(folder)), tree, log)
        output = log.read_text(errors="replace")
        public = "example completed" in output.splitlines()
        private = "check completed" in output.splitlines()
        if variant == "starter":
            ok = verdict == "fail" and not public and "example.cpp:" in output and " failed: " in output
        elif variant == "incomplete":
            ok = verdict == "fail" and public and "check.cpp:" in output and " failed: " in output
        else:
            ok = verdict == "pass" and public and private
        results[variant] = dict(ok=ok, verdict=verdict, public=public, hidden=private)
    row = dict(id=name, qualified=all(r["ok"] for r in results.values()), controls=results)
    save(logs / "results.json", row)
    return row


def run(panel, evidence, jobs=5):
    # Never execute untrusted files from the command line. Recreate canonical copies.
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp) / "panel"
        tasks = build(root)
        hashes = fingerprint(root)
        if hashes != fingerprint(panel):
            raise ValueError("panel differs from the checked-in cases")
        evidence.mkdir(parents=True)
        save(evidence / "files.json", hashes)
        with ThreadPoolExecutor(max_workers=jobs) as pool:
            rows = list(pool.map(lambda task: qualify(root, task, evidence), tasks))
    report = dict(
        environment="native trusted controls", compilers={name: subprocess.check_output(
            [name, "--version"], text=True).splitlines()[0] for name in ("g++", "clang++")}, cases=rows,
        failed=[r["id"] for r in rows if not r["qualified"]],
    )
    save(evidence / "results.json", report)
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("panel", type=Path)
    parser.add_argument("evidence", type=Path)
    parser.add_argument("--jobs", type=int, default=5, choices=range(1, 7))
    args = parser.parse_args()
    result = run(args.panel, args.evidence, args.jobs)
    if result["failed"]:
        raise SystemExit("control failures: " + ", ".join(result["failed"]))
    print(f"{len(result['cases'])} native control sets passed")
