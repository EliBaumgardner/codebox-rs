"""Qualification in the evaluator account for the reviewed native syntax delta."""

from pathlib import Path
import os
import secrets
import subprocess
import json
from . import cases
from .common import digest, files, fingerprint, gate_result, summary, write, valid_hash

SYNTAX = "native-parse-syntax"
CHECKS = ("development", "validation", "confirmation", "canary")


def batch(image, inputs, folder, exe=None, mode="oracle"):
    mounts = {
        folder: "/cases",
        Path(__file__).with_name("worker.py"): "/runner.py",
        inputs / "Compiler/include": "/compiler",
        inputs / "Common/include": "/common",
        inputs / "original": "/original",
        inputs / "Ast/include": "/ast",
    }
    if exe:
        mounts[exe] = "/rig"
    name = "promotion-" + secrets.token_hex(8)
    cmd = [
        "docker",
        "run",
        "--name",
        name,
        "--pull=never",
        "--rm",
        "--read-only",
        "--network=none",
        "--user",
        f"{os.getuid()}:{os.getgid()}",
        "--cap-drop=ALL",
        "--security-opt=no-new-privileges",
        "--pids-limit=96",
        "--memory=1g",
        "--cpus=2",
        "--env",
        "RAYON_NUM_THREADS=2",
        "--env",
        "HOME=/tmp",
        "--tmpfs",
        "/tmp:rw,nosuid,nodev,noexec,size=128m",
    ]
    for local, remote in mounts.items():
        cmd += ["-v", f"{local.resolve(strict=True)}:{remote}:ro"]
    cmd += [
        "--entrypoint",
        "python3",
        image,
        "-I",
        "/runner.py",
        mode if exe is None else "scan",
    ]
    try:
        return json.loads(subprocess.check_output(cmd, timeout=180))
    except subprocess.TimeoutExpired:
        subprocess.run(["docker", "rm", "-f", name], capture_output=True, timeout=15)
        raise


def compare(expect, oracle, old, new):
    for results in (oracle, old, new):
        if set(results) != set(expect):
            raise ValueError("incomplete suite")
    rows = []
    for name, valid in sorted(expect.items()):
        if oracle[name] != {"g++": valid, "clang++": valid}:
            raise ValueError(
                "oracle disagreement or unexpected compiler verdict: " + name
            )
        pair = []
        for raw in (old[name], new[name]):
            if len(raw) != 3:
                raise ValueError("missing repeat")
            verdicts = [gate_result(json.dumps(x["report"])) for x in raw]
            if any(v != verdicts[0] for v in verdicts):
                raise ValueError("unstable gate")
            pair.append(verdicts[0])
        left, right = pair
        rows.append(
            dict(
                id=name,
                expected=valid,
                old=left[SYNTAX],
                new=right[SYNTAX],
                other_checks_unchanged=all(
                    left[k] == right[k] for k in left if k != SYNTAX
                ),
            )
        )
    return rows


def evaluate_canary(rows):
    indexed = {r["id"]: r for r in rows}
    if len(indexed) != len(rows):
        raise ValueError("duplicate canary")
    seen = {key for key, r in indexed.items() if r["expected"] != r["new"]}
    if not seen:
        return dict(summary(rows, 1), exceptions=[])
    if seen != {"luau", "macro_only"}:
        raise ValueError("unexplained failing canary")
    for item in seen:
        r = indexed[item]
        if r["old"] or not r["expected"] or not r["other_checks_unchanged"]:
            raise ValueError("not an unchanged macro finding")
    for name, old, new in [
        ("save_switch", False, True),
        ("expanded", False, True),
        ("explicit_expanded", True, True),
        ("expanded_broken", False, False),
    ]:
        r = indexed[name]
        if (r["old"], r["new"]) != (old, new):
            raise ValueError("failed isolation control")
    matched = summary([r for r in rows if r["id"] not in seen], 2)
    return dict(
        matched,
        exceptions=sorted(seen),
        total_observed=len(rows),
        all_rows=fingerprint(rows),
    )


def evaluate(rows, name, preserve=False):
    if not preserve:
        return evaluate_canary(rows) if name == "canary" else summary(rows, 1)
    # For an unrelated harness edit the native backend must be unchanged.
    for row in rows:
        if (
            row["new"] != row["old"]
            or not row["other_checks_unchanged"]
            or (not row["expected"] and row["new"])
        ):
            raise ValueError("native gate drift during model campaign")
    return dict(
        cases=len(rows),
        corrections=0,
        exceptions=[],
        details_sha256=fingerprint(rows),
        existing_rejections=[r["id"] for r in rows if r["expected"] and not r["new"]],
    )


def stage(folder, name, image, inputs, expect, preserve):
    path = folder / name
    prior = files(path)
    seen = {}
    for arm in ("oracle", "incumbent", "candidate"):
        data = batch(image, inputs, path, None if arm == "oracle" else inputs / arm)
        write(folder / (name + "-" + arm + ".json"), data)
        seen[arm] = data
    if files(path) != prior:
        raise ValueError("fixture drift")
    rows = compare(expect, seen["oracle"], seen["incumbent"], seen["candidate"])
    write(folder / (name + "-result.json"), rows)
    result = evaluate(rows, name, preserve)
    return dict(result, inputs=fingerprint(prior))


def qualify(folder, inputs, image, preserve=False):
    valid_hash(image.removeprefix("sha256:"))
    if not image.startswith("sha256:"):
        raise ValueError("image must be pinned")
    folder.mkdir(mode=0o700)
    plan = dict(image=image, inputs=files(inputs), evaluator=files_without_bytecode())
    if plan["inputs"]["candidate"] == plan["inputs"]["incumbent"]:
        raise ValueError("no-op")
    write(folder / "plan.json", plan)
    # Freeze all test inputs before reading any candidate outcomes.
    empty = folder / "empty"
    empty.mkdir()
    line = batch(image, inputs, empty, mode="expand")
    write(folder / "expanded.json", line)
    panels = [
        cases.development(),
        cases.validation(),
        cases.confirmation(),
        cases.canary(inputs, line),
    ]
    expected = {
        name: cases.materialize(folder / name, panel)
        for name, panel in zip(CHECKS, panels, strict=True)
    }
    write(folder / "expect.json", expected)
    all_inputs = [s for name in CHECKS for s in files(folder / name).values()]
    if len(set(all_inputs)) != len(all_inputs):
        raise ValueError("duplicate test source")
    report = {}
    for name in CHECKS:
        report[name] = stage(folder, name, image, inputs, expected[name], preserve)
        print(name, report[name], flush=True)
    if files(inputs) != plan["inputs"] or files_without_bytecode() != plan["evaluator"]:
        raise ValueError("frozen inputs changed")
    disposition = (
        "review_existing_macro" if report["canary"]["exceptions"] else "qualified"
    )
    write(
        folder / "review.json",
        dict(stages=report, manifest=fingerprint(plan), disposition=disposition),
    )
    return report


def files_without_bytecode():
    return {p.name: digest(p) for p in sorted(Path(__file__).parent.glob("*.py"))}


if __name__ == "__main__":
    import sys

    qualify(Path(sys.argv[1]), Path("inputs"), sys.argv[2])
