"""Verify both isolated CLI variants leave the worker contract intact."""


import pytest

from luna import cli_host
from test_luna_prefix import lean_job


@pytest.mark.parametrize("selected", ["brief", "scoped"])
def test_clean_review_keeps_payload_and_actions(selected, tmp_path):
    req = lean_job()
    route = cli_host.active_profile(req, selected)
    assert route == "brief"
    before, schema = cli_host.worker_prompt(req, profile="lean")
    after, current = cli_host.worker_prompt(req, profile=route)
    assert schema == current
    assert before.split("\n", 1)[1] == after.split("\n", 1)[1]
    assert "Do not claim correctness" in after
    args = cli_host.repair_args(req, tmp_path, route)
    assert "view_image" in args and "include_apps_instructions=false" in args
    assert "include_permissions_instructions=false" not in args
    assert (tmp_path / "worker.md").read_text() == cli_host.WORKER_INSTRUCTIONS


def test_scoped_initial_call_changes_metadata_only(tmp_path):
    req = lean_job()
    req["repair_state"].update(phase="initial", changed=[])
    assert cli_host.active_profile(req, "brief") == "control"
    assert cli_host.active_profile(req, "scoped") == "scoped"
    assert cli_host.worker_prompt(req, profile="scoped") == cli_host.worker_prompt(req)
    assert cli_host.repair_args(req, tmp_path, "scoped") == [
        "-c",
        "skills.include_instructions=false",
        "-c",
        "include_environment_context=false",
    ]
    assert not list(tmp_path.iterdir())
    req["repair_state"]["correction"] = True
    assert cli_host.active_profile(req, "scoped") == "control"


@pytest.mark.parametrize("selected", ["brief", "scoped"])
@pytest.mark.parametrize(
    "mutation", ["failed", "held", "missing", "moved", "correction", "diagnostic"]
)
def test_no_special_review_if_uncertain(selected, mutation):
    req = lean_job()
    state = req["repair_state"]
    if mutation == "failed":
        req["prompt"] = req["prompt"].replace("exit code 0", "exit code 1")
    elif mutation == "held":
        req["prompt"] += "[STOP_GATE]"
    elif mutation == "missing":
        state["changed"] = []
    elif mutation == "moved":
        req["files"] = {}
    elif mutation == "correction":
        state["correction"] = True
    elif mutation == "diagnostic":
        req["prompt"] += "[POST_EDIT_CHECK]"
    assert cli_host.active_profile(req, selected) == "control"


@pytest.mark.parametrize("selected", ["brief", "scoped"])
def test_no_application_outside_worker(selected, monkeypatch):
    monkeypatch.setenv("CODEBOX_LUNA_REPAIR_PROFILE", selected)
    assert cli_host.repair_profile() == selected
    for mode in ["plain", "proposal"]:
        with pytest.raises(ValueError):
            cli_host.active_profile(dict(lean_job(), mode=mode), selected)
