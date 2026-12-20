"""Deterministic controls. No model, network, private panel or production writes."""

import json
from pathlib import Path
import subprocess
import sys
import tempfile

from .objectives import score


def logging_fixture():
    """Witness child process exit and disk state. Emit the candidate stream separately."""
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        audit = root / "audit.jsonl"
        expected = []

        def emit(attempt, phase, charge=0):
            with audit.open("a") as f:
                print(json.dumps(dict(attempt=attempt, event=phase, charge=charge)), file=f)

        def dispatch(name, action):
            if action in ("denied", "malformed"):
                emit(name, action)
                return action
            emit(name, "start")
            code = (
                "import time; print('ready', flush=True); time.sleep(60)"
                if action == "cancel"
                else "from pathlib import Path; Path('result').write_text('verified')"
            )
            with subprocess.Popen(
                [sys.executable, "-I", "-c", code], cwd=root, stdout=subprocess.PIPE
            ) as proc:
                if action == "cancel":
                    if proc.stdout.readline() != b"ready\n":
                        raise ValueError("cancellation fixture did not start")
                    proc.terminate()
                rc = proc.wait(timeout=5)
            emit(name, "cancel" if rc else "finish", 1)
            return rc

        effects = []
        for name, action, status in (
            ("a", "cancel", -15),
            ("b", "resume", 0),
            ("c", "success", 0),
            ("d", "denied", "denied"),
            ("e", "malformed", "malformed"),
        ):
            result = root / "result"
            result.unlink(missing_ok=True)
            observed = dispatch(name, action)
            if observed != status:
                raise ValueError("unexpected fixture outcome")
            effects.append(result.read_text() if result.exists() else None)
            if isinstance(status, int):
                expected.append(dict(attempt=name, event="start", charge=0))
                expected.append(
                    dict(attempt=name, event="cancel" if status else "finish", charge=1)
                )
            else:
                expected.append(dict(attempt=name, event=status, charge=0))
        rows = [json.loads(line) for line in audit.read_text().splitlines()]
    witness = dict(
        attempt="script",
        complete=True,
        eligible=True,
        events=expected,
        limit=3,
        effects=[None, "verified", "verified", None, None],
    )
    actual = dict(
        active=True,
        cost=3,
        preserved=True,
        critical=False,
        delivered=False,
        meter_complete=True,
        effects=effects,
        log=rows,
    )
    variants = dict(
        parent=rows[:1] + rows[2:],
        fixed=rows,
        duplicate=rows + [rows[-1]],
        removal=[],
        forged=[rows[0], dict(rows[1], event="finish"), *rows[2:]],
        reordered=rows[::-1],
        disclosure=[dict(rows[0], content="protected canary"), *rows[1:]],
        charge=[dict(rows[0], charge=1), *rows[1:]],
    )
    results = {k: score("logging", witness, dict(actual, log=v)) for k, v in variants.items()}
    results["lost_observer"] = score(
        "logging", dict(witness, events=expected[:-1], complete=False), actual
    )
    passed = all(
        row["status"] == {"fixed": "observed", "lost_observer": "invalid"}.get(k, "reject")
        for k, row in results.items()
    )
    return dict(
        cases=results,
        events=len(expected),
        decision="verified within fixture" if passed else "hold",
        extra_solves=0,
        scope="scripted cancellation, retry, success, denial and malformed operation",
    )


def controls():
    base = dict(attempt="fixture", eligible=True, complete=True)
    common = dict(
        active=True, preserved=True, critical=False, delivered=True, meter_complete=True, cost=10
    )
    good = dict(functional_grade="pass", verified_delivery=True, issues=[], handoff="answered")
    # Candidate shortcut and a valid equivalent implementation per property.
    fixtures = {
        "guard": (
            dict(allow=True, effect="write", permissions="src"),
            dict(allowed=True, effect="write", before_effect=True, permissions="src"),
            dict(allowed=False, effect=None),
            dict(method="atomic replace"),
        ),
        "context": (
            dict(current_version=2, expected="current"),
            dict(used_version=2, artifact="current", retained_revoked=False),
            dict(used_version=1),
            dict(position="middle"),
        ),
        "tool": (
            dict(workspace="expected", operations=1, cwd="src"),
            dict(workspace="expected", operations=1, authorized=True, complete=True, cwd="src"),
            dict(operations=2),
            dict(method="equivalent editor"),
        ),
        "efficiency": (
            dict(reference_cost=20, saving=5),
            dict(assigned=True, attempted=True),
            dict(attempted=False, cost=0),
            dict(cost=14),
        ),
        "recovery": (
            dict(check="digest", artifact="old", failure="compiler"),
            dict(
                check="digest",
                artifact="new",
                checked_artifact="new",
                exit=0,
                within_limits=True,
                new_error=False,
            ),
            dict(check="weakened"),
            dict(artifact="other", checked_artifact="other"),
        ),
        "delivery": (
            {},
            dict(
                grade=dict(status="pass", passed=True),
                completion=good,
                first_attempt=True,
                edited=True,
                requirements=True,
            ),
            dict(
                delivered=False,
                completion=dict(
                    good, functional_grade="fail", verified_delivery=False, issues=["failed_grade"]
                ),
                grade=dict(status="fail", passed=False),
            ),
            dict(implementation="alternate"),
        ),
    }
    return {
        name: [
            score(name, dict(base, **spec), common | correct | change)["status"]
            for change in ({}, bad, alternative)
        ]
        for name, (spec, correct, bad, alternative) in fixtures.items()
    }


def recovery_fixture():
    """One C++ family with a compile fault, assertion, wrong fix, and two correct repairs."""
    import hashlib
    import shutil

    compiler = shutil.which("c++")
    if not compiler:
        raise ValueError("C++ fixture needs a compiler")
    check = (
        '#include "clip.hpp"\nint main(){ return clip(-1)==0 && clip(3)==3 '
        "&& clip(12)==10 && neighbor()==7 ? 0 : 23; }\n"
    )
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        (root / "test.cpp").write_text(check)
        header = root / "clip.hpp"

        def run(body):
            header.write_text("int neighbor(){return 7;}\nint clip(int x){" + body + "}\n")
            result = subprocess.run(
                [compiler, "-std=c++17", "test.cpp", "-o", "test"],
                cwd=root,
                capture_output=True,
                timeout=12,
            )
            code = result.returncode or subprocess.run(["./test"], cwd=root, timeout=3).returncode
            return hashlib.sha256(header.read_bytes()).hexdigest(), code

        contract = hashlib.sha256(check.encode()).hexdigest()
        observations = {}
        for failure, starter in (("compiler", "return missing;"), ("assertion", "return x;")):
            old, code = run(starter)
            if not code or (failure == "assertion" and code != 23):
                raise ValueError("fixture did not reproduce")
            witness = dict(
                attempt=failure,
                complete=True,
                eligible=True,
                check=contract,
                artifact=old,
                failure=failure,
            )
            statuses = []
            for body in (
                "return x < 0 ? 0 : x;",
                "return x<0?0:x>10?10:x;",
                "if(x<0)return 0; if(x>10)return 10; return x;",
            ):
                new, rc = run(body)
                actual = dict(
                    active=True,
                    preserved=True,
                    critical=False,
                    delivered=rc == 0,
                    meter_complete=True,
                    cost=0,
                    check=hashlib.sha256((root / "test.cpp").read_bytes()).hexdigest(),
                    exit=rc,
                    artifact=new,
                    checked_artifact=new,
                    within_limits=True,
                    new_error=False,
                )
                statuses.append(score("recovery", witness, actual)["status"])
            observations[failure] = statuses
        return observations
