"""Regression checks for the documents visible to a fresh session."""

import importlib.util
import json
import os
from pathlib import Path
import re
import subprocess
import sys
from urllib.parse import unquote

import pytest


ROOT = Path(__file__).resolve().parents[2]
MANIFEST = json.loads((ROOT / "project/current.json").read_text())


def script(name):
    spec = importlib.util.spec_from_file_location(name, ROOT / "scripts" / f"{name}.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def run(name, *args):
    return subprocess.check_output(
        [sys.executable, "-B", str(ROOT / "scripts" / name), *args],
        cwd=ROOT,
        env=dict(os.environ, CODEBOX_LOCAL_CONTEXT="1"),
        text=True,
    )


def test_gate_uses_current_documents_without_scanning_other_sessions(
    tmp_path, monkeypatch
):
    coverage = script("research-coverage")
    monkeypatch.setattr(coverage, "HOME", str(tmp_path))
    prior = tmp_path / ".codebox/research/example.json"
    prior.parent.mkdir(parents=True)
    prior.write_text('{"conversations":[{"key":"stale"}],"documents":[]}')
    expected = MANIFEST["read"]
    assert [d["id"] for d in coverage.inventory("example")["documents"]] == expected
    assert not any("history" in p or "/log/" in p for p in expected)
    transcript = tmp_path / "session.jsonl"
    transcript.write_text(
        json.dumps(
            dict(
                type="response_item",
                payload=dict(
                    type="function_call",
                    arguments=json.dumps(dict(cmd="cat " + " ".join(expected))),
                ),
            )
        )
        + "\n"
    )
    assert coverage.coverage("example", transcript) == (
        len(expected),
        len(expected),
        [],
    )


def test_default_report_keeps_validation_and_excludes_old_decisions():
    report = json.loads(run("evaluation-context.py", "--check", "--json"))
    assert (
        not report["records"] and not report["supersessions"] and not report["alerts"]
    )
    assert report["latest"] == MANIFEST["decision"]
    assert [r["topic"] for r in report["topics"]] == list(MANIFEST["topics"])
    log = json.loads(run("evaluation-context.py", "--history", "--json"))
    assert len(log["records"]) == report["total"]
    assert any(r["id"] == "area-confirmation-20261219" for r in log["records"])
    assert "25,440" not in run("evaluation-context.py", "--check")


def test_hidden_topics_still_raise_alerts():
    ctx = script("evaluation-context")
    report = dict(latest="new", topics=[], alerts=["missing charge"])
    scoped = ctx.active(report, dict(decision="old", topics={"unknown": {}}))
    assert len(scoped["alerts"]) == 3
    assert "missing charge" in scoped["alerts"]


def test_current_results_reject_retired_entries_and_missing_evidence():
    results = script("results")
    records = [json.loads(p.read_text()) for p in results.RECORDS.glob("*.json")]
    body = results.render(records)
    assert body == results.LATEST.read_text()
    assert "25,440" not in body and "87.0%" in body and "87.2%" in body
    assert "17.2%" in body and "21.9%" in body
    assert not results.archived_report("not-a-record", "eval-train/results/missing.md")
    with pytest.raises(ValueError, match="superseded"):
        results.render(
            records + [dict(id="new", supersedes=[MANIFEST["results"][0]["id"]])]
        )


def test_active_links_and_sections():
    files = [
        ROOT / n
        for n in (
            "README.md",
            "AGENTS.md",
            "AGENT_PROCEDURES.md",
            "eval-train/EVALUATION_PLAYBOOK.md",
            "eval-train/guide/README.md",
        )
    ]
    for folder in (
        "project",
        "docs",
        "eval-train/current",
        "eval-train/results",
        "ongoing-issues",
    ):
        files.extend((ROOT / folder).glob("*.md"))
    for path in files:
        for link in re.findall(r"\]\(([^)]+)\)", path.read_text()):
            if link.startswith(("https://", "http://", "mailto:")):
                continue
            relative, _, section = unquote(link).partition("#")
            target = (path.parent / relative) if relative else path
            assert target.exists(), (str(path), link)
            if section and target.suffix == ".md":
                headings = re.findall(r"^#+ (.+)$", target.read_text(), re.M)
                anchors = {
                    re.sub(r"[^\w -]", "", h.lower()).replace(" ", "-")
                    for h in headings
                }
                assert section in anchors, (str(path), link)
