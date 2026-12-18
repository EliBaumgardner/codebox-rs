"""Offline proposer. Only the independent campaign controller can score a submission."""

from __future__ import annotations

import argparse
import difflib
import io
import json
from pathlib import Path
import re
import shutil
import subprocess
import tarfile
import tempfile
import uuid

from eval_suite import calibration, campaign, workers
from eval_suite.capsules import group_capsules_by_subject_cause, load_all_capsules

REPO_ROOT = Path(__file__).resolve().parents[1]
DEFAULT_CAPSULES_DIR = REPO_ROOT / ".codebox/eval-ledger/capsules"
SOURCE = re.compile(r"crates/codebox-(?:rig-adapter|runtime|cxx|guardrails)/src/[a-zA-Z0-9_/]+\.rs")


def development_groups(capsules):
    return group_capsules_by_subject_cause(
        [c.normalized() for c in capsules if c.split == "evolve"]
    )


def export(repo, revision, dest):
    # Export only committed build inputs. The worker never gets the git database.
    data = subprocess.check_output(
        [
            "git",
            "archive",
            revision,
            "Cargo.toml",
            "Cargo.lock",
            "crates",
            "xtask",
            "scripts/bridge-nudge.sh",
        ],
        cwd=repo,
    )
    with tarfile.open(fileobj=io.BytesIO(data)) as archive:
        archive.extractall(dest, filter="data")
    workers.files(dest)


def submission(base, proposed, dest):
    before, after = workers.files(base), workers.files(proposed)
    edits = workers.changed(before, after)
    if not edits or len(edits) > 8:
        raise ValueError("expected edits to one to eight existing source files")
    patch = []
    for name in edits:
        if (
            not SOURCE.fullmatch(name)
            or name not in before
            or name not in after
            or before[name][1] != after[name][1]
            or (proposed / name).stat().st_size > 2_000_000
        ):
            raise ValueError(f"out of scope: {name}")
        old, new = [(tree / name).read_text() for tree in (base, proposed)]
        if not old.endswith("\n") or not new.endswith("\n"):
            raise ValueError("source files must end with a newline")
        patch.extend(
            difflib.unified_diff(
                old.splitlines(True), new.splitlines(True), "a/" + name, "b/" + name
            )
        )
    data = "".join(patch).encode()
    if not data or len(data) > 64000:
        raise ValueError("invalid patch size")
    # Reconstruct from the trusted base. Never build the proposer work directory.
    shutil.copytree(base, dest)
    subprocess.run(["git", "apply", "--whitespace=error", "-"], input=data, cwd=dest, check=True)
    if workers.files(dest) != after:
        raise ValueError("patch roundtrip mismatch")
    return data


def build(source, dest, image, registry):
    name = "builder-" + uuid.uuid4().hex
    cmd = [
        "docker",
        "run",
        "--rm",
        "--pull",
        "never",
        "--name",
        name,
        "--network",
        "none",
        "--security-opt=no-new-privileges",
        "--pids-limit",
        "1024",
        "--cpus",
        "5",
        "-v",
        f"{source}:/src:ro",
        "-v",
        f"{source}/scripts/bridge-nudge.sh:/tmp/scripts/bridge-nudge.sh:ro",
        "-w",
        "/src",
        "-e",
        "CARGO_TARGET_DIR=/tmp/target",
        "-e",
        "CARGO_NET_OFFLINE=true",
        "-e",
        "CARGO_INCREMENTAL=0",
        "-e",
        "CARGO_PROFILE_DEV_DEBUG=0",
    ]
    for part in ("cache", "index"):
        cmd.extend(
            ["-v", f"{(registry / part).resolve(strict=True)}:/usr/local/cargo/registry/{part}:ro"]
        )
    cmd += [
        "--entrypoint",
        "sh",
        image,
        "-ec",
        "cargo build --locked -p codebox-cli >&2; cargo run --locked -p xtask -- check-boundaries >&2; "
        "cargo test --locked --workspace >&2; cat /tmp/target/debug/codebox-rig",
    ]
    binary = dest / "codebox-rig"
    with (dest / "build.log").open("wb") as log, binary.open("wb") as out:
        try:
            subprocess.run(cmd, stderr=log, stdout=out, timeout=1800, check=True)
        except subprocess.TimeoutExpired:
            subprocess.run(["docker", "kill", name], capture_output=True)
            raise
    with binary.open("rb") as stream:
        if stream.read(4) != b"\x7fELF":
            raise ValueError("expected a Linux executable")
    binary.chmod(0o555)
    return binary


def proposal_goal(objective):
    if objective == "local_accuracy":
        return (
            "Improve verified C++ task success while preserving existing behavior. "
            "Use the available context and time. Token usage is measured separately. "
        )
    return "Improve the Rust coding harness for C++ tasks while preserving behavior and reducing total tokens. "


def search(args, groups):
    template = args.plan.resolve()
    plan = campaign.plan_from(template)
    if not plan.get("image") or args.rounds < 1:
        raise ValueError("search needs Docker and a positive round budget")
    dev = [t for t in plan["tasks"] if t["split"] == "evolve"]
    if not dev or not any(t["split"] == "val" for t in plan["tasks"]):
        raise ValueError("supply evolve and val tasks")
    evidence = calibration.require_ready(plan, args.calibration)
    # Predeclare the maximum number of trials across all development rounds and selection.
    required = plan["repeats"] * (
        2 * len(dev) * args.rounds + (len(plan["arms"]) + args.rounds) * len(plan["tasks"])
    )
    if required * (plan["retries"] + 1) > plan["max_trials"]:
        raise ValueError("increase max_trials to cover search, selection and retries")
    out = args.out.resolve()
    out.mkdir(mode=0o700, parents=True, exist_ok=False)
    revision = subprocess.check_output(
        ["git", "rev-parse", "--verify", args.base + "^{commit}"], cwd=args.source, text=True
    ).strip()
    builder = subprocess.check_output(
        ["docker", "image", "inspect", "--format", "{{.Id}}", args.builder], text=True
    ).strip()
    proposer = (
        campaign._arm(Path.cwd(), {"binary": args.proposer})
        if args.proposer
        else plan["arms"]["baseline"]
    )
    frozen = {
        "calibration": evidence,
        "revision": revision,
        "builder": builder,
        "proposer": proposer,
        "rounds": args.rounds,
        "plan": plan,
    }
    campaign.write(out / "search.json", frozen)
    spec = campaign.read(template)
    for arm in spec["arms"].values():
        for field, path in arm.items():
            arm[field] = str((template.parent / path).resolve())
    for task in spec["tasks"]:
        task["folder"] = str((template.parent / task["folder"]).resolve())
    feedback = []
    objectives = [
        {"subject": s, "cause": c, "examples": [i.prompt[:1000] for i in items[:3]]}
        for (s, c), items in sorted(groups.items())
    ]
    if not objectives:
        objectives = [{"examples": [t["prompts"] for t in dev]}]
    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp) / "base"
        export(args.source, revision, base)
        for index in range(args.rounds):
            name = f"proposal_{index + 1}"
            if name in spec["arms"]:
                raise ValueError("reserved proposal name")
            dest = out / name
            dest.mkdir()
            prompt = (
                proposal_goal(plan["objective"])
                + "Implement one general change in existing .rs files under crates/codebox-{rig-adapter,runtime,cxx,guardrails}/src. "
                "Preserve tests, permissions and safety checks. Do not specialize to examples. "
                "Explain the hypothesis and tradeoffs in the final answer. Development evidence follows.\n"
                + json.dumps([objectives[index % len(objectives)], feedback[-2:]])[:12000]
            )
            campaign.write(dest / "request.json", {"prompt": prompt})
            with tempfile.TemporaryDirectory() as work:
                root = Path(work)
                shutil.copytree(base, root / "project")
                result = workers.solve(plan, proposer, root, [prompt], dest)
                campaign.write(dest / "usage.json", result)
                if result["status"] != "ok":
                    feedback.append({"status": result["status"]})
                    if result["tokens"] is None:
                        break
                    continue
                try:
                    patch = submission(base, root / "project", root / "candidate")
                    (dest / "change.patch").write_bytes(patch)
                    binary = build(root / "candidate", dest, builder, args.registry)
                except (ValueError, subprocess.SubprocessError) as exc:
                    feedback.append({"status": "rejected", "reason": str(exc)[:500]})
                    campaign.write(dest / "rejection.json", feedback[-1])
                    continue
            candidate = {"binary": str(binary)}
            for key in workers.ARM_OPTIONS:
                if plan["arms"]["baseline"].get(key):
                    candidate[key] = plan["arms"]["baseline"][key]
            arms = {"baseline": plan["arms"]["baseline"], name: campaign._arm(out, candidate)}
            probe = campaign.execute(dict(plan, tasks=dev, arms=arms), dest / "development")
            result = probe["comparisons"][name]["baseline/evolve"]
            feedback.append({"change": patch.decode()[:2500], "development": result})
            if result["eligible"] and not result["losses"] and not probe["unknown_spend"]:
                spec["arms"][name] = candidate
    campaign.write(out / "development.json", feedback)
    if not any(n.startswith("proposal_") for n in spec["arms"]):
        return {"release": "retain", "reason": "no qualifying proposals"}
    if campaign.plan_from(template) != plan:
        raise ValueError("inputs changed during search")
    final = out / "selection.json"
    campaign.write(final, spec)
    return campaign.run_campaign(final, out / "selection")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--capsules-dir", type=Path, default=DEFAULT_CAPSULES_DIR)
    parser.add_argument("--list-groups", action="store_true")
    parser.add_argument("--plan", type=Path)
    parser.add_argument("--calibration", type=Path)
    parser.add_argument("--out", type=Path)
    parser.add_argument("--source", type=Path, default=REPO_ROOT)
    parser.add_argument("--base", default="HEAD")
    parser.add_argument("--rounds", type=int, default=1)
    parser.add_argument("--proposer", type=Path)
    parser.add_argument("--builder", default="rust:1-bookworm")
    parser.add_argument("--registry", type=Path, default=Path.home() / ".cargo/registry")
    args = parser.parse_args()
    groups = development_groups(load_all_capsules(args.capsules_dir))
    if args.list_groups or not args.plan:
        print(
            json.dumps({"groups": {f"{s}::{c}": len(g) for (s, c), g in groups.items()}}, indent=2)
        )
        return
    if not args.out:
        parser.error("search requires a fresh --out directory")
    result = search(args, groups)
    print(json.dumps({k: v for k, v in result.items() if k != "comparisons"}, indent=2))


if __name__ == "__main__":
    main()
