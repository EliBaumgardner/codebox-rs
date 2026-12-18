"""Operator routing must preserve explicit destinations and never request model work."""

import sys
import pytest
import drive_rrsi


def invoke(monkeypatch, tmp_path, *options):
    monkeypatch.setattr(drive_rrsi, "__file__", str(tmp_path / "drive_rrsi.py"))
    monkeypatch.setattr(
        sys,
        "argv",
        [
            "drive_rrsi.py",
            "operator",
            *options,
            "winner-study",
            "/protocol",
            "/inventory",
            "/schedule",
            "/out",
        ],
    )
    commands = []
    monkeypatch.setattr(
        drive_rrsi.subprocess, "run", lambda cmd, **kw: commands.append(cmd)
    )
    drive_rrsi.main()
    return commands


def test_pinned_production_comparison(monkeypatch, tmp_path):
    (tmp_path / "controller-path").write_text("/verified/controller\n")
    commands = invoke(monkeypatch, tmp_path)
    assert len(commands) == 1
    remote = commands[0][-1]
    assert "/verified/controller" in remote and "evaluator" in remote
    assert "winner-study /protocol /inventory /schedule /out" in remote
    assert "luna.cli_host" not in remote and "--authorize" not in remote
    override = invoke(monkeypatch, tmp_path, "--controller", "/explicit")
    assert (
        "/explicit" in override[0][-1] and "/verified/controller" not in override[0][-1]
    )


def test_no_unpinned_or_live_dispatch(monkeypatch, tmp_path):
    with pytest.raises(SystemExit):
        invoke(monkeypatch, tmp_path)
    (tmp_path / "controller-path").write_text("relative")
    with pytest.raises(SystemExit):
        invoke(monkeypatch, tmp_path)
    with pytest.raises(SystemExit):
        invoke(monkeypatch, tmp_path, "--controller", "/c", "--authorize", "x")
