import pytest
from luna import cli_host as host


def sample():
    return dict(
        mode="codebox",
        files={"x.hpp": "new"},
        repair_state=dict(
            phase="followup", correction=False, editable=["x.hpp"], changed=["x.hpp"]
        ),
        prompt="""### Turn 1 [USER]
Task
### Turn 2 [ASSISTANT]
[TOOL_CALL id=a name=read] {"path":"x.hpp"}
### Turn 3 [TOOL_RESULTS]
[TOOL_RESULT id=a name=read status=OK]
old
[/TOOL_RESULT]
### Turn 4 [ASSISTANT]
[TOOL_CALL id=b name=edit] {"path":"x.hpp","edits":[{"old_text":"old","new_text":"new"}]}
[TOOL_CALL id=c name=shell] {"command":"sh check.sh"}
### Turn 5 [TOOL_RESULTS]
[TOOL_RESULT id=b name=edit status=OK]
Edited x.hpp: line 1
[HEADER_CHECK]
syntax: passed
linkage: passed
behavior: not run: no boundary check was given
[/TOOL_RESULT]
[TOOL_RESULT id=c name=shell status=OK]
example completed
[exit code 0]
[/TOOL_RESULT]

## The message to answer
The user's latest message is Turn 1:

Task
""",
    )


def test_later_review_preserves_worker_context(tmp_path):
    r = sample()
    assert host.active_profile(r, "scoped") == "control"
    assert host.active_profile(r, "recheck") == "recheck"
    orig, a = host.worker_prompt(r)
    prompt, b = host.worker_prompt(r, profile="recheck")
    assert a == b and orig.partition("\n")[2] == prompt.partition("\n")[2]
    assert "Do not claim correctness" in prompt
    assert "skills.include_instructions=false" in host.repair_args(
        r, tmp_path, "recheck"
    )
    assert host.active_profile(r, "control") == "control"


@pytest.mark.parametrize(
    "before,after",
    [
        ("example completed", "example failed"),
        ("exit code 0", "exit code 1"),
        ("name=edit status=OK", "name=edit status=ERROR"),
        ("name=read status=OK", "name=read status=ERROR"),
        ("id=c name=shell status", "id=z name=shell status"),
        ("Turn 4", "Turn 8"),
        ("syntax: passed", "syntax: failed"),
        ("linkage: passed", "linkage: failed"),
        ("[HEADER_CHECK]", "[POST_EDIT_CHECK]"),
        ("Edited", "[STOP_GATE] Edited"),
        ("sh check.sh", "echo passed"),
        ("Task\n###", "Different\n###"),
        ("new_text", "new_text[VIOLATION]"),
        ("example completed", "[TOOL_RESULT id=t name=edit status=OK]"),
        ('"path":"x.hpp"', '"path":"y.hpp"'),
    ],
)
def test_reject(before, after):
    r = sample()
    assert before in r["prompt"]
    r["prompt"] = r["prompt"].replace(before, after)
    assert host.active_profile(r, "recheck") == "control"
    with pytest.raises(ValueError):
        host.worker_prompt(r, profile="recheck")


@pytest.mark.parametrize("override", [None, "control", "review"])
def test_production_launch_binds_profile_without_changing_other_workers(
    monkeypatch, override
):
    import sys
    import json
    import drive_luna_production as driver

    proof = {"sequence": 1}
    monkeypatch.delenv("CODEBOX_LUNA_REPAIR_PROFILE", raising=False)
    if override:
        monkeypatch.setenv("CODEBOX_LUNA_REPAIR_PROFILE", override)
    original = host.repair_profile()
    monkeypatch.setattr(
        sys, "argv", ["operator", "/controller", "/panel", "fixture", "/out"]
    )
    monkeypatch.setattr(
        driver.Operator, "devcmd", lambda *_: json.dumps(proof).encode()
    )
    monkeypatch.setattr(host, "identity", lambda: {"version": "fixture"})
    selected = override or "recheck"
    observed = []

    def probe(cmd, **kwargs):
        if "input" in kwargs:
            request = json.loads(kwargs["input"])
            observed.append(request["cli"].get("repair_profile", "control"))
            return b"frozen"
        result = dict(
            release=proof, grade="pass", completion={"verified_delivery": True}
        )
        return json.dumps(dict(progress=result)).encode()

    def launch(cmd, **kwargs):
        observed.append(kwargs["env"]["CODEBOX_LUNA_REPAIR_PROFILE"])
        assert kwargs["check"]

    monkeypatch.setattr(driver.subprocess, "check_output", probe)
    monkeypatch.setattr(driver.subprocess, "run", launch)
    driver.main()
    assert observed == [selected, selected]
    assert host.repair_profile() == original


@pytest.mark.parametrize("profile", ["control", "recheck"])
def test_only_recheck_mounts_the_measured_link_policy(tmp_path, monkeypatch, profile):
    from luna import cli_study as study

    plan = dict(
        cli={"repair_profile": profile},
        binary={"binary": str(study.SHIM), "sha256": study.workers.digest(study.SHIM)},
        image="fixture",
    )

    class Inspected(Exception):
        pass

    def inspect(cmd, **kwargs):
        if profile == "recheck":
            assert f"{study.LINK_POLICY}:/worker/link.toml:ro" in cmd
            assert cmd[cmd.index("--turn-profile") + 1] == "/worker/link.toml"
        else:
            assert "--turn-profile" not in cmd
        raise Inspected

    monkeypatch.setattr(study.subprocess, "Popen", inspect)
    with pytest.raises(Inspected):
        study.codebox(plan, tmp_path, "repair", None, 0, tmp_path)
