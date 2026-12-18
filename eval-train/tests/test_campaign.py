"""Independent controls for the offline campaign, including real C++ compilation."""

import json
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
import shutil
import subprocess
import sys
import threading

import pytest

from eval_suite import campaign, workers
from eval_suite.comparison import compare
from eval_suite.functional import collect_command, restore_script
from eval_suite.token_proxy import decompose_openai_chat_request
from rrsi_loop import development_groups
from eval_suite.capsules import FailureCapsule

PACK = Path(__file__).resolve().parents[1] / "tasks/coding/cpp_header_mismatch"


def panel(results, protected=False, k=1):
    tasks = []
    rows = []
    for i, (left, right) in enumerate(results):
        tasks.append(dict(id=str(i), family=str(i // 2), protected=protected))
        for arm, ok in zip(("a", "b"), (left, right)):
            for repeat in range(k):
                rows.append(
                    dict(
                        arm=arm,
                        task=str(i),
                        repeat=repeat,
                        passed=ok,
                        status="pass" if ok else "fail",
                        tokens=90 if arm == "a" else 10,
                    )
                )
    return (
        tasks,
        rows,
        dict(
            baseline="a", candidate="b", repeats=k, alpha=0.05, token_cap=100, objective="quality"
        ),
    )


def test_losses_do_not_cancel_and_repeats_do_not_inflate_families():
    tasks, rows, params = panel([(True, False), (False, True), (False, True)], True, 3)
    r = compare(tasks, rows, **params)
    assert r["families"] == 2 and r["delta"] == 0.5
    assert r["losses"] == ["0"] and r["gains"] == ["1", "2"] and not r["eligible"]
    assert r["candidate"]["pass_pow_k"] == 0.75
    assert r["candidate"]["tokens_per_success"] == pytest.approx(10 / 0.75)
    assert campaign.select({"candidate": {"baseline/val": r}}, "quality") is None
    with pytest.raises(ValueError):
        compare(tasks, rows + [rows[0]], **params)
    assert compare(tasks, rows[:-1], **params)["problems"]
    rows[0]["tokens"] = None
    assert compare(tasks, rows, **params)["problems"]


@pytest.mark.parametrize("value", [None, True, 1.5, 0, -1, 60, 61])
def test_shell_timeout_must_fit_the_worker_budget(tmp_path, value):
    path = tmp_path / "plan.json"
    plan = dict(repeats=1, timeout=60, token_cap=100, max_trials=1, shell_timeout=value)
    campaign.write(path, plan)
    with pytest.raises(ValueError, match="shell_timeout must"):
        campaign.plan_from(path)


def test_local_accuracy_keeps_observed_cost_without_a_cost_veto():
    tasks, rows, params = panel([(False, True)] * 100)
    params.update(objective="local_accuracy", token_cap=None)
    for row in rows:
        if row["arm"] == "b":
            row["tokens"] = 180000
    result = compare(tasks, rows, **params)
    assert result["eligible"] and result["decision"] == "improved"
    assert result["token_bounds"] is None and result["tokens_delta"] > 0
    assert campaign.select({"b": {"baseline/val": result}}, "local_accuracy") == "b"
    rows[0]["tokens"] = None
    assert compare(tasks, rows, **params)["problems"]


def test_strict_uncertainty_and_cost():
    tasks, rows, params = panel([(False, True)])
    result = compare(tasks, rows, **params)
    assert result["eligible"] and result["decision"] == "inconclusive"
    tasks, rows, params = panel([(False, True)] * 100)
    assert compare(tasks, rows, **params)["decision"] == "improved"
    rows[1]["tokens"] = 101
    assert "exceeded" in compare(tasks, rows, **params)["problems"][0]
    tasks, rows, params = panel([(True, False)])
    assert not compare(tasks, rows, **dict(params, objective="tokens"))["eligible"]


def test_zero_usage_is_distinct_from_absent():
    assert not decompose_openai_chat_request({}, {}).usage_observed
    assert decompose_openai_chat_request(
        {}, {"usage": {"prompt_tokens": 0, "completion_tokens": 0}}
    ).usage_observed
    assert not decompose_openai_chat_request(
        {}, {"usage": {"prompt_tokens": -1, "completion_tokens": 1}}
    ).usage_observed


def test_no_selection_data_in_proposals():
    caps = [
        FailureCapsule("f", 1, "repo", "abcdefa", "fix", "code", "tools", split, split)
        for split in ("val", "heldout", "evolve")
    ]
    assert list(development_groups(caps)) == [("tools", "evolve")]


def test_harbor_snapshot_preserves_deletions_and_requires_complete(tmp_path):
    solver = tmp_path / "solver"
    solver.mkdir()
    for name in ("Source", "Tests"):
        (solver / name).mkdir()
    (solver / "CMakeLists.txt").touch()
    (solver / "Source/removed.cpp").touch()
    verifier = tmp_path / "verifier"
    shutil.copytree(solver, verifier)
    subprocess.run(["git", "init", "-q"], cwd=verifier, check=True)
    (solver / "Source/removed.cpp").unlink()
    (solver / "Source/added.cpp").write_text("int n;")

    def run(script, cwd):
        return subprocess.run(
            [
                "bash",
                "-ec",
                script.replace("/workspace/SequenceTree", str(solver)).replace(
                    "/tmp/submission", str(tmp_path / "snapshot")
                ),
            ],
            cwd=cwd,
            check=True,
        )

    with pytest.raises(subprocess.CalledProcessError):
        run(restore_script(), verifier)
    run(collect_command("SequenceTree"), solver)
    run(restore_script(), verifier)
    assert not (verifier / "Source/removed.cpp").exists()
    assert (verifier / "Source/added.cpp").read_text() == "int n;"


def task_spec(tmp_path, split="val"):
    folder = tmp_path / split
    shutil.copytree(PACK, folder)
    task = campaign.read(folder / "task.json")
    task.update(split=split, task_id="test_" + split)
    campaign.write(folder / "task.json", task)
    (folder / "workspace" / split).touch()
    return {"folder": str(folder), "family": split}


def test_real_grading_and_forbidden_edits(tmp_path):
    task = campaign.load_tasks(tmp_path, [task_spec(tmp_path)])[0]
    workers.qualify({}, task, tmp_path)
    folder = Path(task["folder"])
    tree = tmp_path / "tree"
    shutil.copytree(folder / "workspace", tree)
    before = workers.files(tree)
    code = tree / "src/ring_buffer.cpp"
    code.write_text(
        code.read_text()
        .replace("pop(int out)", "pop(int& out)")
        .replace("size() {", "size() const {")
    )
    assert workers.verify({}, task, tree, before, tmp_path / "correct")[0] == "pass"
    assert (
        workers.grade({}, task, tmp_path / "correct/submission", tmp_path / "regrade.log") == "pass"
    )
    code.write_text(code.read_text().replace("return count_;", "return 123;"))
    assert workers.verify({}, task, tree, before, tmp_path / "wrong")[0] == "fail"
    code.unlink()
    assert workers.verify({}, task, tree, before, tmp_path / "missing")[0] == "fail"
    (tree / "CMakeLists.txt").write_text("# delete tests")
    assert workers.verify({}, task, tree, before, tmp_path / "tamper")[0] == "violation"
    code.symlink_to(PACK / "workspace/src/ring_buffer.cpp")
    assert workers.verify({}, task, tree, before, tmp_path / "link")[0] == "violation"


def make_plan(tmp_path):
    task = task_spec(tmp_path)
    spec = dict(
        model="local",
        revision="1",
        endpoint="http://127.0.0.1/v1",
        image=None,
        arms={"baseline": {"binary": "/bin/sh"}, "new": {"binary": "/bin/ls"}},
        tasks=[task],
        seed=123,
        repeats=1,
        token_cap=100,
        max_trials=2,
        timeout=10,
        alpha=0.05,
        objective="quality",
    )
    path = tmp_path / "input.json"
    campaign.write(path, spec)
    return path, spec


def test_shell_budget_changes_the_plan_and_reaches_the_solver(tmp_path):
    path, spec = make_plan(tmp_path)
    original = campaign.plan_from(path)
    campaign.write(path, dict(spec, shell_timeout=2))
    bounded = campaign.plan_from(path)
    assert campaign.fingerprint(bounded) != campaign.fingerprint(original)
    script = tmp_path / "worker"
    script.write_text('#!/bin/sh\nprintf "%s" "$CODEBOX_EVAL_SHELL_SECONDS" > shell-budget\n')
    script.chmod(0o755)
    for plan, expected in [(original, ""), (bounded, "2")]:
        work = tmp_path / ("run" + expected)
        project = work / "project"
        project.mkdir(parents=True)
        workers.solve(plan, campaign._arm(tmp_path, {"binary": "worker"}), work, ["go"], work)
        assert (project / "shell-budget").read_text() == expected


def fake_trial(plan, task, arm, dest):
    ok = arm == plan["arms"]["new"]
    return dict(status="pass" if ok else "fail", passed=ok, tokens=4 if ok else 9)


def test_resume_never_substitutes_results(tmp_path, monkeypatch):
    path, spec = make_plan(tmp_path)
    out = tmp_path / "results"
    monkeypatch.setattr(workers, "qualify", lambda *a: None)
    monkeypatch.setattr(workers, "trial", fake_trial)
    first = campaign.run_campaign(path, out)
    assert first["selected"] == "new" and first["release"] == "retain"
    monkeypatch.setattr(workers, "trial", lambda *a: pytest.fail("duplicate invocation"))
    assert campaign.run_campaign(path, out) == first
    missing = next(out.glob("trials/*/0/result.json"))
    complete = first["observed_spend"] - campaign.read(missing)["tokens"]
    missing.with_name("usage.jsonl").write_text(
        '{"usage_observed":true,"provider_prompt_tokens":10,"provider_completion_tokens":2}\n'
        '{"usage_observed":'
    )
    missing.unlink()
    result = campaign.run_campaign(path, out)
    assert result["selected"] is None and result["unknown_spend"] == 1
    assert result["observed_spend"] == complete + 12
    (tmp_path / "val/workspace/changed").touch()
    with pytest.raises(ValueError, match="inputs changed"):
        campaign.run_campaign(path, out)


def test_lock_confirmation_and_no_reuse(tmp_path, monkeypatch):
    path, spec = make_plan(tmp_path)
    spec.update(repeats=3, max_trials=18, image="worker")
    spec["arms"]["milestone"] = {"binary": "/bin/sh"}
    spec["tasks"].append(task_spec(tmp_path, "retention"))
    campaign.write(path, spec)
    monkeypatch.setattr(campaign.subprocess, "check_output", lambda *a, **kw: "pinned")
    monkeypatch.setattr(workers, "qualify", lambda *a: None)
    monkeypatch.setattr(workers, "trial", fake_trial)
    out = tmp_path / "results"
    result = campaign.run_campaign(path, out)
    assert result["selected"] == "new"
    sealed = tmp_path / "batch.json"
    private = task_spec(tmp_path, "heldout")
    campaign.write(sealed, dict(tasks=[dict(private, family="val")], selection=result["run"]))
    with pytest.raises(ValueError, match="overlap"):
        campaign.run_campaign(path, out, sealed)
    campaign.write(sealed, dict(tasks=[private], selection=result["run"]))
    report = campaign.run_campaign(path, out, sealed)
    assert report["release"] == "retain" and report["attempts"] == 9
    assert campaign.run_campaign(path, out, sealed) == report
    other = tmp_path / "second"
    campaign.run_campaign(path, other)
    with pytest.raises(ValueError, match="inputs changed"):
        campaign.run_campaign(path, other, sealed)


@pytest.mark.parametrize("effort", [None, "none"])
def test_multiturn_meter_and_checkpoint(tmp_path, effort):
    class Meter(BaseHTTPRequestHandler):
        def do_POST(self):
            request = json.loads(self.rfile.read(int(self.headers["content-length"])))
            assert request["model"] == "local"
            assert request.get("max_tokens") == 50
            assert request.get("reasoning_effort") == effort
            assert ("reasoning_effort" in request) == (effort is not None)
            self.send_response(200)
            self.end_headers()
            self.wfile.write(b'{"usage":{"prompt_tokens":7,"completion_tokens":3}}')

    path, spec = make_plan(tmp_path)
    spec["max_output_tokens"] = 50
    if effort is not None:
        spec["reasoning_effort"] = effort
    task = campaign.load_tasks(tmp_path, spec["tasks"])[0]
    task.update(
        prompts=["first", "second"],
        checkpoints=["test -f first && test ! -f second"],
        test_command="test -f first && test -f second",
    )
    script = tmp_path / "mock"
    script.write_text(f"""#!{sys.executable}
import json,sys,urllib.request,os,pathlib
for line in sys.stdin:
    req=urllib.request.Request(os.environ["CODEBOX_BASE_URL"]+"/chat/completions",data=b'{{"model":"local"}}')
    urllib.request.urlopen(req).read()
    pathlib.Path(json.loads(line)).touch()
    print("{{}}",flush=True)
""")
    script.chmod(0o755)
    with HTTPServer(("127.0.0.1", 0), Meter) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        spec["endpoint"] = f"http://127.0.0.1:{server.server_port}/v1"
        try:
            result = workers.trial(
                spec, task, campaign._arm(tmp_path, {"binary": "mock"}), tmp_path
            )
        finally:
            server.shutdown()
    assert result["passed"] and result["tokens"] == 20 and result["checks"] == ["pass", "pass"]


def test_timeout_preserves_partial_spend_without_claiming_full_coverage(tmp_path, monkeypatch):
    from types import SimpleNamespace
    from contextlib import nullcontext

    record = SimpleNamespace(
        provider_prompt_tokens=5, provider_completion_tokens=2, usage_observed=True, status_code=200
    )
    meter = SimpleNamespace(
        base_url="http://127.0.0.1", blocked=None, snapshot_records=lambda: [record]
    )
    monkeypatch.setattr(workers, "TokenAllocationProxy", lambda *args, **kwargs: nullcontext(meter))
    script = tmp_path / "delayed"
    script.write_text("#!/bin/sh\nsleep 10\n")
    script.chmod(0o755)
    work = tmp_path / "work"
    (work / "project").mkdir(parents=True)
    config = dict(endpoint="local", timeout=0.1, model="local", token_cap=100)
    result = workers.solve(
        config, campaign._arm(tmp_path, {"binary": "delayed"}), work, ["fix"], tmp_path
    )
    assert result["status"] == "timeout" and result["tokens"] is None
    assert result["observed_tokens"] == 7
