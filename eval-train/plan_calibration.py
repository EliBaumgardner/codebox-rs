import argparse
import fcntl
import json
from pathlib import Path

from eval_suite import calibration, campaign
from eval_suite.comparison import edit_counts


def planning_panel(path):
    plan = campaign.plan_from(path, baseline_only=True)
    if plan["objective"] != "local_accuracy" or plan["repeats"] < 3:
        raise ValueError("use a local accuracy plan with at least three repeats")
    if any(task["split"] != "evolve" for task in plan["tasks"]):
        raise ValueError("planning uses development cases only")
    if 2 * len(plan["tasks"]) * plan["repeats"] > plan["max_trials"]:
        raise ValueError("allow for two identical arms")
    plan["arms"]["control"] = plan["arms"]["baseline"]
    plan["stop_on_invalid"] = True
    return plan


def measure(path, out):
    plan = planning_panel(path)
    out.mkdir(mode=0o700, parents=True, exist_ok=True)
    with (out / "controller.lock").open("a") as guard:
        fcntl.flock(guard, fcntl.LOCK_EX | fcntl.LOCK_NB)
        report = campaign.execute(plan, out)
        if plan != planning_panel(path):
            raise ValueError("planning inputs changed")
        _, invalid = calibration.audit(plan, out)
        result = dict(run=report["run"], invalid=invalid, attempts=report["attempts"])
        rows = [campaign.read(p) for p in out.glob("trials/*/*/result.json")]
        result["edit_outcomes"] = {
            arm: edit_counts([r for r in rows if r["arm"] == arm], invalid) for arm in plan["arms"]
        }
        pair = report["comparisons"]["control"]["baseline/evolve"]
        if not invalid and not report["unknown_spend"] and not pair.get("problems"):
            result.update(calibration.headroom(plan, pair))
            result["control_eligible"] = pair["eligible"]
            result["baseline_passes"] = sum(t["baseline"]["solved"] for t in pair["tasks"].values())
            result["control_passes"] = sum(t["candidate"]["solved"] for t in pair["tasks"].values())
        campaign.write(out / "planning.json", result)
        return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="Measure identical builds on development tasks without granting readiness.")
    parser.add_argument("--plan", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    summary = measure(args.plan, args.out)
    print(json.dumps(summary, indent=2))
    if "attainable" not in summary:
        raise SystemExit(2)

