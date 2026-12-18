"""Pin an isolated Luna repair to the operator-verified production executable."""

import argparse
import json
from pathlib import Path
import subprocess
import tempfile
import tomllib

from eval_suite import campaign, workers
from promotion.common import digest, fingerprint, read, valid_hash, write
from promotion.store import verify_signed
from rrsi import transport
from . import cli_host, cli_study, completion, report
from .__main__ import verified_controls


def identity(status):
    roles = status["roles"]
    if (
        not status["managed"]
        or status["pending_recovery"]
        or not roles
        or roles["production"] != status["live"]
    ):
        raise ValueError("unverified production state")
    return dict(
        binary=valid_hash(status["live"]),
        sequence=roles["sequence"],
        decision=valid_hash(roles["decision"]),
    )


def production_binary(proof, releases):
    """Check a past signature for provenance only. This never installs a binary."""
    binary = releases / "objects" / valid_hash(proof["binary"])
    if digest(binary) != proof["binary"]:
        raise ValueError("production bytes changed")
    for path in (releases / "runs").glob("*/release.json"):
        if fingerprint(read(path)) != proof["decision"]:
            continue
        signed = verify_signed(
            path, path.with_suffix(".sig"), releases / "operator.pem"
        )
        if (
            signed["candidate"] == proof["binary"]
            and signed["decision"] == "promote"
            and signed["sequence"] + 1 == proof["sequence"]
        ):
            return binary
    raise ValueError("missing matching signed release")


def prepare(proof, panel, name, out, cli):
    """Use one exposed development fixture. No private or release qualification."""
    binary = production_binary(proof, Path.home() / "promotions")
    base = read(panel / "plan.json")
    verified_controls(panel, base)
    (task,) = [t for t in base["tasks"] if t["id"] == name and t["split"] == "evolve"]
    if campaign.fingerprint(workers.files(Path(task["folder"]))) != task["sha256"]:
        raise ValueError("changed exposed repair")
    checks = read(panel / "controls" / name / "results.json")["controls"]
    if not all(
        checks[k]["ok"] for k in ("starter", "incomplete", "reference", "alternative")
    ):
        raise ValueError("failed task controls")
    if (
        subprocess.check_output(
            ["docker", "image", "inspect", base["image"], "--format", "{{.Id}}"],
            text=True,
        ).strip()
        != base["image"]
    ):
        raise ValueError("worker image mismatch")
    plan = cli_study.cli_plan(
        dict(
            scope="exposed production delivery check only",
            tasks=[task],
            image=base["image"],
            binary=campaign._arm(Path.cwd(), dict(binary=str(binary))),
            model=cli_study.MODEL,
            reasoning_effort="low",
            timeout=240,
            call_limit=6,
            release=proof,
            controller=transport.version(),
            schedule=[dict(arm="A", task=name, block=0, key=name + ".0.A")],
        ),
        cli,
    )
    plan["token_cap"] = 200000
    out.mkdir(parents=True, mode=0o700)
    write(out / "plan.json", plan)
    return fingerprint(plan)


def execute(out, lock, live):
    plan = read(out / "plan.json")
    if (
        fingerprint(plan) != lock
        or plan["controller"] != transport.version()
        or plan["delivery"] != "state-aware"
        or digest(Path(plan["binary"]["binary"])) != plan["release"]["binary"]
    ):
        raise ValueError("changed production probe")
    (task,) = plan["tasks"]
    (slot,) = plan["schedule"]
    dest = out / "trials" / slot["key"]
    if live:
        host = cli_study.Broker()
        if host.info != plan["cli"]:
            raise ValueError("changed Mac client")
        dest.mkdir(parents=True)
        write(dest / "reservation.json", slot)
        with transport.allowance(plan["call_limit"], plan["timeout"]):
            result = cli_study.trial(
                plan, task, "A", dest, plan["timeout"], transport.Limited(host)
            )
        write(dest / "result.json", dict(result, **slot))
        write(dest / "receipt.json", report.evidence_hash(dest))
    (row,) = report.ledger(plan, out)
    if row["status"] not in report.GRADES or row["calls"] > plan["call_limit"]:
        raise ValueError("hold incomplete delivery evidence")
    profile = plan["cli"].get("repair_profile", "control")
    if profile not in {"control", "review", "lean", "brief", "scoped", "recheck"} or any(
        read(dest / f"cli-{i}.json").get("repair_profile", "control")
        != cli_host.active_profile(read(dest / f"request-{i}.json"), profile)
        for i in range(row["calls"])
    ):
        raise ValueError("Luna repair profile mismatch")
    if profile == "recheck":
        if digest(cli_study.LINK_POLICY) != cli_study.LINK_SHA256:
            raise ValueError("changed header linkage policy")
        expected = tomllib.loads(cli_study.LINK_POLICY.read_text())["active_guardrails"]
        observed = read(dest / "output.jsonl")["policy"]["profile"]["active_guardrails"]
        if observed != expected:
            raise ValueError("unexpected production guardrails")
    before = workers.files(Path(task["folder"]) / "workspace")
    with tempfile.TemporaryDirectory() as tmp:
        grade, _ = workers.verify(plan, task, dest / "submission", before, Path(tmp))
    if grade != row["status"]:
        raise ValueError("grade drift")
    result = dict(
        plan=lock,
        release=plan["release"],
        delivery=plan["delivery"],
        grade=grade,
        edits=row["edits"],
        calls=row["calls"],
        tokens=row["tokens"],
        handoff=row["handoff"],
        corrections=sum(
            read(dest / f"request-{i}.json")["repair_state"]["correction"]
            for i in range(row["calls"])
        ),
        evidence=report.evidence_hash(dest),
        completion=completion.assess(task["id"], row, dest, plan["image"]),
        search=False,
    )
    campaign.lock(out / "summary.json", result)
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="action", required=True)
    freeze = commands.add_parser("prepare")
    freeze.add_argument("panel", type=Path)
    freeze.add_argument("name")
    freeze.add_argument("out", type=Path)
    for action in ("check", "audit"):
        cmd = commands.add_parser(action)
        cmd.add_argument("out", type=Path)
        cmd.add_argument("lock")
    args = parser.parse_args()
    if args.action == "prepare":
        info = json.loads(input())
        print(prepare(info["release"], args.panel, args.name, args.out, info["cli"]))
    else:
        print(
            json.dumps(
                dict(progress=execute(args.out, args.lock, args.action == "check"))
            )
        )
