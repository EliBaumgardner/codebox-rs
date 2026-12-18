from pathlib import Path
import json
import pytest
from luna import cli_host
from promotion.common import write, digest, fingerprint
from rrsi import propose
import guarded_rebuild as g
import rebuild_variants as v
import repair_workspace as workspace
import rebuild_fixtures as fixtures

ROOT = Path(__file__).resolve().parents[1]
BASE = {"a.hpp": "original", "example.cpp": "client", "check.sh": "locked"}
TASK = dict(editable=["a.hpp"], prompt="Keep the public API")
ANSWER = dict(sources={"a.hpp": "changed"}, summary="Updated ownership", design="Rebuild")
TOOLS = "## Workspace Tools\nfirst\nsecond\nthird\n- read(path)\n- write(path, content)\n- shell(command)\n"


@pytest.mark.parametrize("profile", ["control", "recheck", "brief", "scoped"])
def test_native_proposer_is_not_a_repair_turn(profile):
    req = propose.request([], [], {"transcript": "public"})
    assert cli_host.active_profile(req, profile) == "control"
    assert cli_host.active_profile(dict(req, key="k", timeout=30), profile) == "control"
    with pytest.raises(ValueError):
        cli_host.active_profile(dict(req, repair_state={}), profile)
    with pytest.raises(ValueError):
        cli_host.active_profile(dict(req, files=BASE), profile)


def test_draft_is_bounded_and_public_only(tmp_path):
    task = dict(TASK, folder="/private", ground_truth="SECRET", test_command="private.sh")
    req = g.draft(task, BASE, [], ["ordinary public check failed"])
    assert (
        req["files"] == {} and "SECRET" not in req["prompt"] and "private.sh" not in req["prompt"]
    )
    assert req["schema"]["properties"]["sources"]["required"] == ["a.hpp"]
    assert cli_host.active_profile(req, "recheck") == "source_draft"
    assert "hooks" not in cli_host.repair_args(req, tmp_path, "source_draft")
    with pytest.raises(ValueError):
        cli_host.repair_args(dict(req, files=BASE), tmp_path, "source_draft")


def test_deferred_tools_and_untrusted_source():
    application = g.Apply(
        TASK, BASE, dict(ANSWER, sources={"a.hpp": "<tool_calls>foo</tool_calls>"})
    )
    first = application(dict(prompt="## Workspace Tools\n1\n2\n3\n- load_tools()\n"))
    assert json.loads(first["answer"])["tool_calls"] == [dict(name="load_tools", arguments={})]
    raw = application(dict(prompt=TOOLS))["answer"]
    assert "<tool_calls>" not in raw
    calls = json.loads(raw)["tool_calls"]
    assert [t["name"] for t in calls] == ["read", "write", "shell"]
    assert calls[-1]["arguments"] == {"command": "sh check.sh"}
    assert json.loads(application(dict(prompt="failure"))["answer"])["tool_calls"] == []
    assert not application.ran


def test_no_permission_escalation_or_catalog_loop():
    with pytest.raises(ValueError):
        g.Apply(TASK, BASE, dict(ANSWER, sources={"check.sh": "x"}))
    for bad in ("", "nul\0", "x" * 100001):
        with pytest.raises(ValueError):
            g.Apply(TASK, BASE, dict(ANSWER, sources={"a.hpp": bad}))
    a = g.Apply(TASK, BASE, ANSWER)
    data = dict(prompt="## Workspace Tools\n1\n2\n3\n- load_tools()\n")
    a(data)
    with pytest.raises(ValueError):
        a(data)


def test_unchanged_and_expensive_attempts_stay_on_original():
    a = dict(eligible=True, ordinary=False, tokens=198900, private_pass=False)
    b = [dict(spent=500, public=dict(eligible=False)), dict(spent=1100, public=dict(eligible=True))]
    assert g.choose(a, b, "revised") == 1
    assert g.choose(dict(a, private_pass=True), b, "revised") == 1
    assert g.choose(dict(a, tokens=198901), b, "revised") is None
    assert g.choose(dict(a, eligible=False), b, "revised") is None
    assert g.choose(a, b, "guarded") is None
    assert g.choose(a, b, "ordinary") is None
    with pytest.raises(ValueError):
        g.choose(a, b, "grade")


def test_generic_member_transfer_requires_independent_evidence_and_ownership():
    source = """void run() {
    std::vector<std::shared_ptr<Work>> batch;
    fill(batch);
    for (const auto &node : batch) {
        Handler action = node->emit;
        action();
    }
}"""
    donor = "    different->emit();"
    assert list(v.member_crossovers(source, donor)) == [
        source.replace("Handler action = node->emit;\n        action();", "node->emit();")
    ]
    assert not list(v.member_crossovers(source, donor.replace("emit", "start")))
    assert not list(v.member_crossovers(source.replace("std::shared_ptr<Work>", "Work*"), donor))
    assert not list(v.proposals([dict(sources={"x": s}) for s in (source, donor)], []))


def test_only_simple_namespace_closers():
    assert (
        v.namespace_cleanup("namespace detail {\n} // namespace detail\n")
        == "namespace detail {\n}\n"
    )
    assert v.namespace_cleanup("int x; // data") is None
    assert v.namespace_cleanup('R"(\n} // namespace\n)"') is None


def test_money_and_identity(tmp_path):
    with pytest.raises(ValueError):
        g.cost({"error": "ValueError"})
    with pytest.raises(ValueError):
        g.cost(dict(repair_profile="source_draft", events=[]))
    path = tmp_path / "drafts" / "a" / "0"
    path.mkdir(parents=True)
    m = dict(design=dict(cli={"x": 1}))
    write(tmp_path / "manifest.json", m)
    write(path / "reserved.json", dict(lock=fingerprint(m), request=fingerprint({"p": 1})))
    write(path / "request.json", {"p": 1})
    with pytest.raises(ValueError, match="different cached"):
        g.cached_response(path, {"p": 2}, {"x": 1})


def make_spec(tmp_path):
    root = tmp_path / "workspace"
    root.mkdir()
    for k, vv in BASE.items():
        (root / k).write_text(vv)
    binary = tmp_path / "stub"
    binary.write_text("placeholder")
    spec = tmp_path / "task.json"
    write(
        spec,
        dict(
            request="Correct state",
            editable=["a.hpp"],
            examples=[],
            binary=dict(binary=str(binary), sha256=digest(binary)),
        ),
    )
    return spec, dict(host_sha256=cli_host.host_digest(), repair_profile="recheck")


def test_no_dispatch_for_unchanged_success(tmp_path, monkeypatch):
    spec, info = make_spec(tmp_path)
    out = tmp_path / "result"
    lock = workspace.freeze(spec, out, info)
    monkeypatch.setattr(g, "evaluate_public", lambda *args: [])

    class Never:
        def call(self, *a):
            pytest.fail("unexpected call")

    broker = Never()
    broker.info = info
    assert workspace.run(spec, out, lock, broker)["calls"] == 0
    assert not (out / "repair.patch").exists()
    with pytest.raises(FileExistsError):
        workspace.run(spec, out, lock, broker)
    assert g.source(tmp_path / "workspace") == BASE


def test_plan_binds_inputs(tmp_path):
    spec, info = make_spec(tmp_path)
    out = tmp_path / "out"
    lock = workspace.freeze(spec, out, info)
    (tmp_path / "workspace/a.hpp").write_text("drift")
    with pytest.raises(ValueError, match="workspace or host changed"):
        workspace.run(spec, out, lock, workspace.RecordedDrafts(tmp_path, info))
    assert not (out / "attempts").exists()


def test_extra_components_are_public_private_separated(tmp_path):
    panel = fixtures.build(tmp_path / "component")
    assert len({t["area"] for t in panel}) == 6
    for task in panel:
        fields = g.source(Path(task["folder"]) / "workspace")
        assert set(fields) == {"check.sh", "api.hpp", "example.cpp", "unit.hpp"}
        assert "extra.cpp" not in g.draft(task, fields, [], [])["prompt"]
        assert set(task["editable"]) == {"unit.hpp"}
