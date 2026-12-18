"""Bridge independent C++ campaigns to the same guarded release transaction."""

from pathlib import Path
import re
import sys

from .common import read, fingerprint, valid_hash

POLICY = "cpp-campaign-v1"


def eligible(plan, selection, policy, scope):
    """Reject mismatches before consuming any private confirmation case."""
    if plan.get("transport") == "rrsi-cli":
        raise ValueError("experimental read-reference configuration requires separate production qualification")
    winner = selection["selected"]
    manifest = policy["manifest"]
    if (
        not winner
        or selection.get("incomplete", False)
        or selection["unknown_spend"]
        or selection["retention_unresolved"]
        or selection["release"] != "retain"
        or plan["objective"] != "quality"
        or plan["retries"]
        or plan["repeats"] < 3
        or plan["image"] != policy["image"]
        or not plan["image"]
        or plan["reasoning_effort"] != "low"
        or selection["run"] != valid_hash(scope["selection"])
        or manifest["patch"] != valid_hash(scope["patch"])
        or manifest["source"] != valid_hash(scope["source"])
        or manifest["unit_before"] != manifest["unit_after"]
    ):
        raise ValueError("unqualified campaign or source drift")
    for name, sha in (
        ("baseline", manifest["incumbent"]),
        ("milestone", policy["reference"]),
        (winner, manifest["candidate"]),
    ):
        arm = plan["arms"][name]
        if set(arm) != {"binary", "sha256"} or arm["sha256"] != valid_hash(sha):
            raise ValueError("campaign does not test exactly the proposed deployment")
    reports = selection["comparisons"][winner]
    if set(reports) != {
        f"{a}/{s}"
        for a in ("baseline", "milestone")
        for s in ("evolve", "val", "retention")
    }:
        raise ValueError("missing independent controls")
    for name, row in reports.items():
        if (
            row.get("problems")
            or row["losses"]
            or row["regressions"]
            or row["protected_uncertain"]
            or row["tokens_delta"] > 0
            or row["total_tokens_delta"] > 0
            or (name in ("baseline/evolve", "baseline/val") and not row["eligible"])
        ):
            raise ValueError("development or validation hold")
    return winner


def feasible(plan, private):
    """Do not spend a campaign budget if even perfect performance cannot qualify."""
    from eval_suite.comparison import _bounds

    nprotected = sum(t["protected"] for t in plan["tasks"])
    if not nprotected or not private:
        raise ValueError("incomplete controls")
    level = plan["alpha"] / (2 * 3 * (len(plan["arms"]) - 2) * (2 + nprotected))
    if _bounds(1, plan["repeats"], 1, level)[0] < 0:
        raise ValueError("retention cannot qualify even with perfect outcomes")
    families = len({t["family"] for t in private})
    if _bounds(1, families, 1, plan["alpha"] / 4)[0] <= 0:
        raise ValueError("private panel cannot qualify even with perfect outcomes")


def verify(root, policy, *, execute=False):
    """Only use an operator-owned frozen controller, never developer-provided code."""
    from .pipeline import campaign_clearance

    job = policy["campaign"]
    if not re.fullmatch("[A-Za-z0-9][A-Za-z0-9._-]*", job):
        raise ValueError("invalid campaign name")
    directory = root.parents[1] / "campaigns" / job
    sys.path.insert(0, str(directory / "controller/eval-train"))
    try:
        from eval_suite import campaign
    finally:
        sys.path.pop(0)
    if Path(campaign.__file__).resolve() != (
        directory / "controller/eval-train/eval_suite/campaign.py"
    ).resolve(strict=True):
        raise ValueError("unexpected campaign controller")
    path = directory / "plan.json"
    out = directory / "selection"
    sealed = directory / "private/batch.json"
    scope = read(directory / "scope.json")
    plan = campaign.plan_from(path)
    if campaign.fingerprint(plan) != scope["selection"]:
        raise ValueError("unapproved selection plan")
    batch = read(sealed)
    if batch["selection"] != scope["selection"]:
        raise ValueError("private batch does not match selection")
    feasible(plan, batch["tasks"])
    if execute and not (out / "report.json").exists():
        campaign.run_campaign(path, out)
    selection = read(out / "report.json")
    winner = eligible(plan, selection, policy, scope)
    # run_campaign replays selection, locks the finalist, and registers the private
    # cases before running them. A later review must not spend any more tokens.
    if execute:
        campaign.run_campaign(path, out, sealed)
    if read(out / "winner.json") != dict(selected=winner, run=selection["run"]):
        raise ValueError("unlocked finalist")
    tasks = campaign.load_tasks(sealed.parent, read(sealed)["tasks"], sealed=True)
    confirmed = dict(
        plan,
        tasks=tasks,
        arms={k: plan["arms"][k] for k in ("baseline", "milestone", winner)},
        selection=selection["run"],
    )
    # The batch lock is taken before the controller adds the retention verdict.
    if campaign.fingerprint(confirmed) != valid_hash(
        read(out / "confirmation-batch.json")["plan"]
    ):
        raise ValueError("private batch lock changed")
    confirmed["retention_unresolved"] = False
    run = campaign.fingerprint(confirmed)
    folder = sealed.parent / ".reports" / run
    final = read(folder / "report.json")
    if final["run"] != run or campaign.execute(plan, out, replay=True) != selection:
        raise ValueError("selection evidence changed")
    if (
        campaign.fingerprint(confirmed) != run
        or campaign.execute(confirmed, folder, replay=True) != final
    ):
        raise ValueError("confirmation evidence changed")
    campaign_clearance(final, selection)
    return dict(
        selection=selection["run"],
        winner=winner,
        confirmation=run,
        controller=plan["evaluator"],
        evidence=fingerprint([scope, selection, final]),
        model=plan["model"],
        revision=plan["revision"],
        effort=plan["reasoning_effort"],
        quality={
            k: dict(
                delta=v["delta"],
                bounds=v["quality_bounds"],
                tokens_delta=v["total_tokens_delta"],
            )
            for k, v in final["comparisons"][winner].items()
        },
    )
