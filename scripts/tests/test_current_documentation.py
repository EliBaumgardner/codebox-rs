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


TOPIC_DIRS = (
    "docs/architecture",
    "docs/evidence",
    "docs/operations",
    "eval-train/current",
)


def test_topic_links_are_relative_and_resolve_inside_the_checkout():
    shortcuts = {
        "project/architecture": "docs/architecture",
        "project/evaluation": "eval-train/current",
        "project/evidence": "docs/evidence",
        "project/operations": "docs/operations",
        "project/issues.md": "ongoing-issues/README.md",
        "project/architecture.md": "docs/ARCHITECTURE.md",
        "project/methodology.md": "docs/EVALUATION_METHODOLOGY.md",
        "docs/evaluation": "eval-train/current",
    }
    for alias, destination in shortcuts.items():
        entry = ROOT / alias
        assert entry.is_symlink() and not entry.readlink().is_absolute()
        assert entry.resolve(strict=True) == ROOT / destination
    for folder in TOPIC_DIRS:
        for entry in (ROOT / folder).glob("*.md"):
            if entry.is_symlink():
                assert not entry.readlink().is_absolute()
                assert entry.resolve(strict=True).is_relative_to(ROOT)
                assert entry.resolve().parent != entry.parent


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
        *TOPIC_DIRS,
        "project/architecture",
        "project/evaluation",
        "project/evidence",
        "project/operations",
        "docs/evaluation",
        "eval-train/results",
        "ongoing-issues",
    ):
        files.extend((ROOT / folder).glob("*.md"))
    edges = {}
    for path in files:
        for link in re.findall(r"\]\(([^)]+)\)", path.read_text()):
            if link.startswith(("https://", "http://", "mailto:")):
                continue
            relative, _, section = unquote(link).partition("#")
            target = (
                Path(os.path.normpath(path.parent / relative)) if relative else path
            )
            assert target.exists(), (str(path), link)
            assert target.resolve().is_relative_to(ROOT), (str(path), link)
            if target.suffix == ".md":
                edges.setdefault(path.resolve(), set()).add(target.resolve())
            if section and target.suffix == ".md":
                headings = re.findall(r"^#+ (.+)$", target.read_text(), re.M)
                anchors = {
                    re.sub(r"[^\w -]", "", h.lower()).replace(" ", "-")
                    for h in headings
                }
                assert section in anchors, (str(path), link)

    # A working file link is insufficient if the topic is orphaned.
    pending = [ROOT / "project/README.md"]
    seen = set()
    while pending:
        current = pending.pop()
        if current not in seen:
            seen.add(current)
            pending.extend(edges.get(current, set()))
    topics = {
        page.resolve() for folder in TOPIC_DIRS for page in (ROOT / folder).glob("*.md")
    }
    assert not topics - seen


def test_delivery_walkthrough_preserves_the_first_look_decision():
    base = ROOT / "eval-train/results"
    report = json.loads((base / "2026-12-17-positive-controls.json").read_text())
    result = report["scores"]["observed"]["verified"]
    page = (ROOT / "docs/evidence/delivery.md").read_text()
    assert result["signal"] == "continue" and not result["nominate"]
    assert result["p_gain"] > 0.01 and f"{result['p_gain']:.6f}" in page
    original, revised = (result["observed_passes"][arm] for arm in ("old", "new"))
    assert f"{revised - original + result['lost_passes']} cases" in page


def test_live_cost_walkthrough_reconciles_both_sums():
    receipt = ROOT / "eval-train/results/2026-12-19-rrsi-luna/evidence.json"
    data = json.loads(receipt.read_text())
    page = (ROOT / "docs/evidence/cost.md").read_text()
    parts = [
        data["spend"][k]["tokens"] for k in ("parent", "proposal", "rule", "retry")
    ]
    usage = [data["totals"][k] for k in ("fresh", "cached", "output")]
    assert sum(parts) == sum(usage) == data["totals"]["tokens"]
    assert all(
        f"{amount:,}" in page for amount in parts + usage + [sum(parts), sum(parts[2:])]
    )
