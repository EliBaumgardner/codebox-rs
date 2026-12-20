"""Reserve, replay and curtail evaluator-owned delivery evidence. Never calls a provider."""

import argparse
from collections import Counter
import json
from pathlib import Path

from . import acceptance as policy, controller, objectives, qualification
from .validation_receipts import AREAS


def validated(study, root_hash):
    """The evaluator supplies a digest pinned independently of the candidate."""
    from .acceptance_study import design, bounds, FINAL, SCENARIOS, CANDIDATES

    lock, dev, final = [
        json.loads((study / f"{name}.json").read_text())
        for name in ("design", "dev", "qualification")
    ]
    result = objectives.verify(final, root_hash)
    development = objectives.verify(dev, result["development"])
    if (
        lock != design()
        or lock["sha256"] != result["lock"]
        or lock["sha256"] != development["lock"]
        or result["per_area"] not in CANDIDATES
        or result["per_area"] != development["selected"]
        or development["failed"]
        or result["failed"]
        or not result["delivery_simulation_passed"]
    ):
        raise ValueError("policy did not qualify or drifted")
    rows = result["results"]
    wanted = [
        (seed, h, c, FINAL)
        for seed in lock["independent"]
        for h in policy.HORIZONS
        for c in SCENARIOS
    ]
    if [(r["seed"], r["horizon"], r["case"], r["starts"]) for r in rows] != wanted or bounds(
        rows, 0.05 / (2 * len(wanted))
    ):
        raise ValueError("missing or failed qualification cell")
    return result["per_area"]


def prepare(n, horizon, round_index, cases, identities, overhead, cap, budget, proof):
    """Bind all three arms, partitions and stage assignments before reading any outcomes."""
    for name in (
        "root",
        "parent",
        "child",
        "provider",
        "worker",
        "observer",
        "scorer",
        "source",
        "policy",
        "operator",
    ):
        if not identities.get(name):
            raise ValueError("missing identity: " + name)
    if identities["parent"] == identities["child"]:
        raise ValueError("unchanged candidate")
    policy.allocation(horizon, round_index)
    groups = set()
    by_area = Counter(dict.fromkeys(AREAS, 0))
    stages = Counter()
    for row in cases:
        family, area, phase = row["family"], row["area"], row["phase"]
        related = {family, *row["lineage"]}
        if (
            not all(related)
            or not row["state"]
            or groups & related
            or area not in AREAS
            or phase not in ("confirmation", "protected", "screen")
            or (phase == "confirmation" and (row["exposed"] or row["regression_only"]))
        ):
            raise ValueError("invalid assignment, related family or exposed confirmation")
        groups.update(related)
        by_area[area] += 1
        stages[phase, area] += 1
    plan = policy.preflight(n, horizon, by_area, cap, budget, overhead)
    expected = {
        (phase, a): size
        for phase, size in (
            ("confirmation", n),
            ("screen", policy.SCREEN),
            ("protected", policy.PROTECTED // len(AREAS)),
        )
        for a in AREAS
    }
    if not plan["feasible"] or stages != Counter(expected):
        return dict(
            decision="insufficient",
            dispatch=False,
            resources=plan,
            required_confirmation=n * 6,
            required_protected=policy.PROTECTED,
            required_screen=policy.SCREEN * 6,
        )
    return objectives.seal(
        dict(
            policy="area-confirmation-v1",
            version=qualification.version(),
            planner=objectives.digest(Path(__file__)),
            proof=proof,
            per_area=n,
            horizon=horizon,
            round=round_index,
            identities=identities,
            token_cap=cap,
            ceiling=budget - overhead,
            schedule=[{k: r[k] for k in ("family", "state", "area", "phase")} for r in cases],
            inventory=objectives.digest(cases),
            resources=plan,
            dispatch=False,
        )
    )


def order(area_net):
    """The weakest screening result is checked first. No area is exempted."""
    return sorted(AREAS, key=lambda a: (area_net[a], a))


def replay(lock, digest, fetch):
    """Read protected and screen evidence first, stop on a veto. Only full panels can pass."""
    from .objectives import verify

    spec = verify(lock, digest)
    if (
        spec["planner"] != objectives.digest(Path(__file__))
        or spec["version"] != qualification.version()
        or spec["policy"] != "area-confirmation-v1"
    ):
        raise ValueError("evaluator drift")
    seen, rows, charged = set(), [], 0
    groups = {}
    for r in spec["schedule"]:
        groups.setdefault((r["phase"], r["area"]), []).append(r)

    def observe(assignment):
        nonlocal charged
        row = fetch(assignment)
        if (
            not row
            or any(row[k] != v for k, v in assignment.items())
            or row["identities"] != spec["identities"]
        ):
            raise ValueError("assignment or identity drift")
        for arm in ("root", "parent", "child"):
            a = row[arm]
            if (
                a["attempt"] in seen
                or not a["attempt"]
                or a["state"] != row["state"]
                or type(a["tokens"]) is not int
                or not 0 < a["tokens"] <= spec["token_cap"]
                or a["complete"] is not True
                or type(a["verified"]) is not bool
            ):
                raise ValueError("invalid attempt or charge")
            seen.add(a["attempt"])
            charged += a["tokens"]
        if charged > spec["ceiling"]:
            raise ValueError("reservation exceeded")
        rows.append(row)
        return row["parent"]["verified"], row["child"]["verified"], row["root"]["verified"]

    def hold(reason):
        return dict(
            decision="hold",
            reason=reason,
            charged=charged,
            families_read=len(rows),
            unstarted=len(spec["schedule"]) - len(rows),
            inherit=False,
        )

    net = Counter()
    for area in AREAS:
        for assignment in groups["protected", area]:
            if not all(observe(assignment)):
                return hold("protected loss")
    for area in AREAS:
        for assignment in groups["screen", area]:
            parent, child, _ = observe(assignment)
            net[area] += child - parent
    if not policy.screen(sum(net.values()), 0, True, charged, spec["ceiling"]):
        return hold("negative screen")
    n = spec["per_area"]
    cut = policy.critical(n, policy.allocation(spec["horizon"], spec["round"]))
    for area in order(net):
        wins = losses = root_gain = 0
        for i, assignment in enumerate(groups["confirmation", area], 1):
            p, c, h = observe(assignment)
            wins += c and not p
            losses += p and not c
            root_gain += c - h
            remaining = n - i
            # Even if every remaining family wins, this area cannot clear the joint test.
            if wins + remaining < cut[wins + losses + remaining] or root_gain + remaining < 0:
                return hold("unattainable area requirement: " + area)
    return controller.confirm_delivery(lock, digest, rows)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("study", type=Path)
    parser.add_argument("proof")
    commands = parser.add_subparsers(dest="action", required=True)
    p = commands.add_parser("freeze")
    p.add_argument("inputs", type=Path)
    p = commands.add_parser("audit")
    p.add_argument("manifest", type=Path)
    p.add_argument("digest")
    p.add_argument("receipts", type=Path)
    for cmd in commands.choices.values():
        cmd.add_argument("output", type=Path)
    args = parser.parse_args()
    n = validated(args.study, args.proof)
    if args.action == "freeze":
        result = prepare(n, proof=args.proof, **json.loads(args.inputs.read_text()))
    else:
        lock = json.loads(args.manifest.read_text())
        if lock["per_area"] != n or lock["proof"] != args.proof:
            raise ValueError("qualification mismatch")
        records = json.loads(args.receipts.read_text())
        by = {r["family"]: r for r in records}
        if len(by) != len(records) or len(by) != len(lock["schedule"]):
            raise ValueError("incomplete archive")
        for row in records:
            if row.get("identities") != lock["identities"] or any(
                row[arm]["tokens"] > lock["token_cap"] for arm in ("parent", "child", "root")
            ):
                raise ValueError("identity drift or cap violation")
        # In an already paid archive all charges count, even after a hypothetical early stop.
        result = controller.confirm_delivery(lock, args.digest, records)
        preview = replay(lock, args.digest, lambda a: by[a["family"]])
        if preview["decision"] != result["decision"]:
            raise ValueError("curtailment drift")
        result["curtailed_replay"] = preview
    objectives.save(args.output, result)
    print(json.dumps({k: v for k, v in result.items() if k != "schedule"}, sort_keys=True))


if __name__ == "__main__":
    main()
