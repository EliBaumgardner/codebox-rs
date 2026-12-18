"""No Docker, credentials, external model or readiness files."""

from collections import Counter
from itertools import permutations
import shutil

import pytest

from eval_suite import campaign, workers
from luna import controller, protocol, provider, report, sensitivity
from luna.__main__ import scripted, verified_controls


def plan():
    tasks = [
        dict(id=f"{a}_{i}", family=f"{a}_{i}", area=a, demand=d, project=a, split="evolve")
        for a in protocol.AREAS
        for i, d in enumerate(["integration"] * 2 + ["invariant"] * 4 + ["design"] * 2)
    ]
    return dict(
        tasks=tasks,
        seed=117,
        jobs=3,
        model=provider.MODEL,
        token_cap=200000,
        timeout=240,
        wall_seconds=2700,
        schedule=protocol.schedule(tasks, 117),
    )


def attempts(p):
    rows = []
    for slot in p["schedule"]:
        i = int(slot["task"].split("_")[-1])
        status = "pass" if i < 4 else "fail"
        if i == 4 and slot["arm"] == "A2":
            status = "pass"
        if i == 5:
            status = "missing_edit"
        rows.append(
            dict(**slot, status=status, tokens=12, observed_tokens=12, passed=status == "pass")
        )
    return rows


def test_orders():
    p = plan()
    slots = p["schedule"]
    assert len(slots) == len(set(r["key"] for r in slots)) == 432
    assert slots == protocol.schedule(p["tasks"][::-1], 117)
    assert slots != protocol.schedule(p["tasks"], 19)
    for batch in [slots[:36], slots[:144], slots[144:288], slots[288:]]:
        orders = Counter(tuple(r["arm"] for r in batch[i : i + 3]) for i in range(0, len(batch), 3))
        assert orders == {k: len(batch) // 18 for k in permutations(protocol.ARMS)}
        assert set(Counter(r["task"].split("_")[0] for r in batch).values()) == {len(batch) // 6}
    for task in p["tasks"]:
        for arm in protocol.ARMS:
            assert {
                i % 3 for i, r in enumerate(slots) if r["task"] == task["id"] and r["arm"] == arm
            } == {0, 1, 2}


def test_panel_rejects_relatives():
    tasks = plan()["tasks"]
    tasks[1]["family"] = tasks[0]["family"]
    with pytest.raises(ValueError):
        protocol.schedule(tasks, 1)


def test_direct_round_trip(tmp_path):
    tree = tmp_path / "workspace"
    tree.mkdir()
    file = tree / "answer.hpp"
    file.write_text("start")
    m = provider.Meter(tmp_path, plan(), send=scripted)
    result = provider.direct(m, "question", tree, ["answer.hpp"], tmp_path)
    assert result["handoff"] == "returned" and m.spent == 124 and len(m.records) == 1
    assert file.read_text() == "int twice(int n) { return n * 2; }\n"
    for bad in [
        '{"answer.hpp":"wrong","answer.hpp":"x"}',
        '{"../escape":"x"}',
        '{"answer.hpp":0}',
        "```cpp\nfake\n```",
        "{}",
        '{"answer.hpp":"x","extra":"x"}',
    ]:
        assert not provider.install(bad, tree, ["answer.hpp"])
    assert file.read_text().startswith("int twice")
    assert not (tmp_path / "escape").exists()


def test_permission_and_model_boundaries(tmp_path):
    with pytest.raises(ValueError):
        provider.translate(dict(model="other", messages=[]))
    with pytest.raises(ValueError):
        provider.translate(dict(model=provider.MODEL, messages=[], tools=[{"type": "web_search"}]))
    m = provider.Meter(tmp_path, dict(plan(), token_cap=120), send=scripted)
    with pytest.raises(ValueError, match="remaining tokens"):
        m.infer({"input": "ignored"})
    assert not m.records and m.blocked == "limit"


@pytest.mark.parametrize("field", ["effort", "revision", "usage"])
def test_wrong_response_invalid(field, tmp_path):
    def fake(path, body, timeout):
        data = scripted(path, body, timeout)
        if path == "responses":
            if field == "effort":
                data["reasoning"] = {"effort": "medium"}
            if field == "revision":
                data["model"] = "other"
            if field == "usage":
                del data["usage"]["input_tokens"]
        return data

    with pytest.raises((ValueError, KeyError)):
        provider.Meter(tmp_path, plan(), send=fake).infer({"input": "ignored"})


def test_tool_results_and_stream(tmp_path):
    def fake(path, body, timeout):
        if path == "responses":
            assert body["input"][-1] == dict(
                type="function_call_output", call_id="abc", output="ok"
            )
            assert body["tools"][0]["name"] == "read" and body["reasoning"]["effort"] == "low"
        return scripted(path, body, timeout)

    body = dict(
        model=provider.MODEL,
        messages=[
            dict(role="user", content="question"),
            dict(
                role="assistant",
                content=None,
                tool_calls=[
                    dict(type="function", id="abc", function=dict(name="read", arguments="{}"))
                ],
            ),
            dict(role="tool", tool_call_id="abc", content="ok"),
        ],
        tools=[dict(type="function", function=dict(name="read", parameters={"type": "object"}))],
        stream=True,
    )
    mime, data = provider.Meter(tmp_path, plan(), send=fake).relay_chat(body)
    assert mime == "text/event-stream" and data.endswith(b"data: [DONE]\n\n")
    assert b'"total_tokens": 124' in data and b'"name": "write"' in data


def test_multiline_handoff(tmp_path):
    p = tmp_path / "output.jsonl"
    campaign.write(p, dict(response="ok", stop_findings=[], response_outcome=None))
    assert controller.completion(p) == "answered"
    campaign.write(p, dict(response="ok", stop_findings=["held"], response_outcome=None))
    assert controller.completion(p) == "held"
    campaign.write(p, dict(response="ok", stop_findings=[], response_outcome="needsYou"))
    assert controller.completion(p) == "needsYou"


def test_regrade_and_missing(monkeypatch, tmp_path):
    folder = tmp_path / "task"
    workspace = folder / "workspace"
    workspace.mkdir(parents=True)
    (folder / "hidden").mkdir()
    (workspace / "x").write_text("before")
    before = workers.files(workspace)
    task = dict(folder=str(folder), editable=["x"])
    tree = tmp_path / "tree"
    shutil.copytree(workspace, tree)
    assert controller.grade({}, task, tree, before, tmp_path) == ("missing_edit", [])
    (tree / "x").write_text("changed")
    (tree / "extra").touch()
    assert controller.grade({}, task, tree, before, tmp_path)[0] == "violation"
    (tree / "extra").unlink()
    grades = iter(["pass", "fail"])
    monkeypatch.setattr(workers, "grade", lambda *a: next(grades))
    other = tmp_path / "other"
    other.mkdir()
    assert controller.grade({}, task, tree, before, other)[0] == "invalid"


def test_noise_and_family_scores():
    p = plan()
    rows = attempts(p)
    r = report.summarize(p, rows, [])
    assert r["complete"] and r["workflow"]["delta"] == 1 / 16
    assert r["identical"]["delta"] == -1 / 8 and r["identical"]["A2_wins"] == 18
    assert r["groups"]["B"]["submitted_accuracy"] == 4 / 7
    assert r["variation"]["codebox_disagreement"] == pytest.approx(0.6 / 8)
    assert r["variation"]["codebox_all_three"] == pytest.approx((4 + 0.05) / 8)
    assert len(r["delivery_only_losses"]) == 6
    assert report.unchanged([1, 0, -1]) == [-2 / 3, 2 / 3]
    assert report.unchanged([0] * 5) == [0, 0]
    assert report.discordance([1, 1, 0]) == pytest.approx(2 / 3)
    f = sensitivity.forecast(r, seed=2, worlds=2)
    assert f["planning_only"] and len(f["scenarios"]) == 13
    assert not any("readiness" in str(key) for key in f)


def test_no_inference_on_incomplete_or_duplicate(tmp_path):
    p = plan()
    rows = attempts(p)
    rows[0].update(status="invalid", tokens=None)
    r = report.summarize(p, rows, [])
    assert not r["complete"] and "workflow" not in r
    with pytest.raises(ValueError):
        sensitivity.forecast(r, seed=1)
    with pytest.raises(ValueError):
        report.summarize(p, rows[:-1] + [rows[0]], [])
    (tmp_path / "trials" / rows[0]["key"]).mkdir(parents=True)
    ledger = report.ledger(p, tmp_path)
    assert Counter(row["status"] for row in ledger) == {"interrupted": 1, "unrun": 431}


def test_scheduler_stops_without_retries(tmp_path):
    p = dict(plan(), jobs=1)
    calls = []

    def missing(config, task, arm, dest, timeout):
        calls.append((task["id"], arm))
        return dict(status="missing_edit", tokens=42, passed=False)

    controller.run_study(p, tmp_path, execute=missing)
    assert 2 <= len(calls) <= 3 and len(calls) == len(set(calls))
    assert campaign.read(tmp_path / "execution.json")["reasons"]
    with pytest.raises(FileExistsError):
        controller.run_study(p, tmp_path, execute=missing)
    with pytest.raises(FileNotFoundError):
        verified_controls(tmp_path, p)


@pytest.mark.parametrize("seconds,expected", [(1, 432), (12, 36)])
def test_balanced_checkpoint(tmp_path, seconds, expected):
    p = dict(plan(), jobs=1)
    n = [0]

    def fake(config, task, arm, dest, timeout):
        n[0] += 1
        ok = task["id"].endswith("_1")
        return dict(status="pass" if ok else "fail", tokens=42, passed=ok)

    controller.run_study(p, tmp_path, execute=fake, clock=lambda: n[0] * seconds)
    assert n[0] == expected
    assert bool(campaign.read(tmp_path / "execution.json")["reasons"]) == (expected < 432)
