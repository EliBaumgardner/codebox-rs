"""Offline planning only. No worker launch, evidence mutation or readiness receipt."""

import argparse
from collections import Counter, defaultdict
from functools import lru_cache
import json
from math import comb, sqrt
from pathlib import Path
from statistics import mean
import random
import sys

from eval_suite import calibration, campaign, workers


@lru_cache(maxsize=8192)
def critical_value(histogram, alpha):
    """Exact one-sided paired randomization cutoff conditional on absolute family effects."""
    counts = [1]
    total = 0
    for size, n in histogram:
        if not size or not n:
            continue
        if total == 0:
            counts = [0] * (size * n + 1)
            for k in range(n + 1):
                counts[size * k] = comb(n, k)
        else:
            for _ in range(n):
                counts = [a + b for a, b in zip(counts + [0] * size, [0] * size + counts)]
        total += size * n
    limit = alpha * sum(counts)
    tail = 0
    for k in range(total, -1, -1):
        tail += counts[k]
        if tail > limit:
            return 2 * (k + 1) - total
    raise ValueError("invalid alpha")


def detects(differences, alpha):
    hist = tuple(sorted(Counter(abs(d) for d in differences if d).items()))
    return sum(differences) >= critical_value(hist, alpha)


def panel(n, repeats, alpha):
    tasks = [dict(id=str(i), family=str(i), split="evolve", protected=False) for i in range(n)]
    tasks.append(dict(id="anchor", family="anchor", split="retention", protected=True))
    return dict(
        tasks=tasks,
        arms=dict(baseline={}, control={}, probe={}),
        objective="local_accuracy",
        token_cap=None,
        repeats=repeats,
        alpha=alpha,
    )


def screen(plan, triples):
    """Call the production statistical screen on synthetic, fully metered pass counts."""
    rows = []
    for task, counts in zip(plan["tasks"], triples, strict=True):
        for arm, successes in zip(plan["arms"], counts, strict=True):
            for i in range(plan["repeats"]):
                rows.append(
                    dict(
                        task=task["id"],
                        arm=arm,
                        repeat=i,
                        tokens=1,
                        passed=i < successes,
                        status="pass" if i < successes else "fail",
                    )
                )
    report = campaign.report(plan, rows)
    return calibration.assess(plan, dict(unknown_spend=False, comparisons=report))[0]


def draw(rng, repeats, before, after, shared):
    if shared == 0:
        return tuple(rng.binomialvariate(repeats, p) for p in (before, before, after))
    counts = [0, 0, 0]
    for _ in range(repeats):
        if rng.random() < shared:
            u = rng.random()
            counts[0] += u < before
            counts[1] += u < before
            counts[2] += u < after
        else:
            for i, p in enumerate((before, before, after)):
                counts[i] += rng.random() < p
    return tuple(counts)


def interval(k, n):
    z = 1.96
    p = k / n
    den = 1 + z * z / n
    mid = (p + z * z / (2 * n)) / den
    half = z * sqrt(p * (1 - p) / n + z * z / (4 * n * n)) / den
    return dict(count=k, rate=p, mc95=[max(0, mid - half), min(1, mid + half)])


def simulate(
    *,
    families,
    repeats,
    worlds,
    seed,
    strata,
    shared=0.0,
    invalid=0.0,
    retention=(1.0, 1.0),
    alpha=0.05,
):
    """Each independent family has one case. Strata contain prevalence, A pass, B pass."""
    if any(type(x) is not int or x <= 0 for x in (families, repeats, worlds)):
        raise ValueError("positive integer families, repeats and worlds required")
    if not 0 < alpha <= 0.05 or len(retention) != 2 or not strata:
        raise ValueError("invalid design")
    probs = [shared, invalid, *retention]
    for weight, a, b in strata:
        probs.extend([weight, a, b])
    if any(type(x) not in (float, int) or not 0 <= x <= 1 for x in probs):
        raise ValueError("invalid probability")
    if abs(sum(t[0] for t in strata) - 1) > 1e-10:
        raise ValueError("stratum probabilities must sum to one")
    return experiment(
        panel(families, repeats, alpha),
        strata,
        worlds,
        dict(seed=seed, shared=shared, retention=retention, invalid=invalid),
    )


def experiment(plan, strata, worlds, settings):
    families = len(plan["tasks"]) - 1
    repeats = plan["repeats"]
    alpha = plan["alpha"]
    shared = settings["shared"]
    retention = settings["retention"]
    invalid = settings["invalid"]
    seed = settings["seed"]
    preflight = calibration.preflight(plan)
    rng = random.Random(seed)
    events = Counter()
    for _ in range(worlds):
        if invalid and rng.random() < 1 - (1 - invalid) ** preflight["attempts"]:
            events["incomplete"] += 1
            continue
        sample = rng.choices(strata, weights=[s[0] for s in strata], k=families)
        scores = [draw(rng, repeats, a, b, shared) for _, a, b in sample]
        anchor = draw(rng, repeats, *retention, shared)
        diffs = [b - a for a, _, b in scores]
        loss = min(diffs) < 0
        events["any_dev_loss"] += loss
        events["retention_loss"] += anchor[2] < anchor[0]
        signal = detects(diffs, alpha)
        events["paired"] += signal
        events["signal_with_dev_loss"] += signal and loss
        events["paired_aa"] += detects([c - a for a, c, _ in scores], alpha)
        if anchor == (repeats,) * 3:
            events["paired_with_anchor"] += signal
            if not preflight["reasons"] and not loss:
                events["current_screen"] += not screen(plan, scores + [anchor])
    keys = [
        "incomplete",
        "any_dev_loss",
        "retention_loss",
        "paired",
        "paired_aa",
        "signal_with_dev_loss",
        "paired_with_anchor",
    ]
    if not preflight["reasons"]:
        keys.append("current_screen")
    return dict(
        preflight=preflight,
        expected_delta=sum(w * (b - a) for w, a, b in strata),
        rates={key: interval(events[key], worlds) for key in keys},
    )


def replay(summary, repeats):
    """Descriptive replay of saved development taskPairs. No imputation or qualification."""
    if type(repeats) is not int or repeats <= 0:
        raise ValueError("positive repeat count required")
    result = {}
    for key in ("control", "probe"):
        pairs = summary[key]["taskPairs"]
        if not pairs or set(pairs) != set(summary["probe"]["taskPairs"]):
            raise ValueError("different development panels")
        counts = Counter()
        for name, rows in pairs.items():
            if len(rows) != repeats or len(summary["probe"]["taskPairs"][name]) != repeats:
                raise ValueError("wrong repeat count")
            for i, (a, b) in enumerate(rows):
                if a != summary["probe"]["taskPairs"][name][i][0]:
                    raise ValueError("different baseline")
                for x in (a, b):
                    if x is not None and (type(x) is not int or x not in (0, 1)):
                        raise ValueError("invalid outcome")
                counts["missing" if None in (a, b) else f"{a}{b}"] += 1
        n = sum(counts.values()) - counts["missing"]
        result[key] = dict(
            counts=dict(counts),
            matched=n,
            complete=not counts["missing"],
            matched_delta=(counts["01"] - counts["10"]) / n if n else None,
        )
    result["complete"] = all(part["complete"] for part in result.values()) and not summary.get(
        "invalid"
    )
    result["invalid"] = summary.get("invalid", [])
    return result


def paired_replay(summary, plan):
    """Resample complete paired families together for descriptive development intervals."""
    result = replay(summary, plan["repeats"])
    rows = [t for t in plan["tasks"] if t["split"] == "evolve"]
    names = {t["id"] for t in rows}
    if len(names) != len(rows) or names != set(summary["probe"]["taskPairs"]):
        raise ValueError("plan and summary development cases differ")
    if not result["complete"]:
        return result
    families = defaultdict(list)
    for task in rows:
        families[task["family"]].append(task["id"])
    draws = 10000
    rng = random.Random(plan["seed"])
    samples = [[], []]
    effects = []
    for arm in ("control", "probe"):
        pairs = summary[arm]["taskPairs"]
        effects.append(
            [mean(mean(b - a for a, b in pairs[t]) for t in tasks) for tasks in families.values()]
        )
    for _ in range(draws):
        indices = rng.choices(range(len(families)), k=len(families))
        for sample, values in zip(samples, effects):
            sample.append(sum(values[i] for i in indices) / len(families))
    for key, sample, values in zip(("control", "probe"), samples, effects):
        sample.sort()
        result[key].update(
            family_delta=mean(values),
            informative=sum(x != 0 for x in values),
            descriptive95=[sample[draws // 40], sample[-draws // 40 - 1]],
        )
    result.update(families=len(families), draws=draws, seed=plan["seed"])
    return result


def review(plan):
    """Check a frozen plan against dated decisions without changing the live policy."""
    log = campaign.read(Path(__file__).with_name("evaluation_decisions.json"))
    ids = set()
    for task in plan["tasks"]:
        if "id" in task and "split" in task:
            name, split = task["id"], task["split"]
        else:
            raise ValueError(
                "use a frozen controller plan with id and split, not a launch template"
            )
        if split == "evolve":
            ids.add(name)
    if not ids:
        raise ValueError("expected a frozen plan with development task IDs")
    retired = {name for entry in log for group in entry.get("panels", []) for name in group}
    return dict(
        planning_only=True,
        decisions=log,
        development_overlap=sorted(ids & retired),
        all_retired=ids <= retired,
    )


def compare_designs(results, criteria):
    """Lowest attempted cost in each declared scenario group meeting both precision bounds."""
    power = criteria["minimum_detection"]
    false_alarm = criteria["maximum_false_alarm"]
    if not 0 < false_alarm < power < 1:
        raise ValueError("invalid sensitivity targets")
    choices = {}
    for row in results:
        key = row["group"]
        if row["expected_delta"] <= 0 or not key:
            continue
        best = choices.setdefault(key, None)
        rates = row["rates"]
        if rates["paired"]["mc95"][0] < power:
            continue
        if rates["paired_aa"]["mc95"][1] > false_alarm:
            continue
        attempts = row["preflight"]["attempts"]
        if best is None or attempts < best["attempts"]:
            choices[key] = dict(name=row["name"], attempts=attempts)
    return choices


def run(path):
    spec = campaign.read(path)
    results = []
    conditions = {}
    if type(spec["seed"]) is not int or not spec["scenarios"]:
        raise ValueError("supply an integer seed and scenarios")
    for row in spec["scenarios"]:
        name, params = row["name"], row["parameters"]
        if not name or any(r["name"] == name for r in results):
            raise ValueError("expected unique scenario names")
        group = row.get("group")
        if group is not None:
            fixed = {k: v for k, v in params.items() if k not in ("families", "repeats")}
            if not group or conditions.setdefault(group, fixed) != fixed:
                raise ValueError("only families and repeats can differ within a group")
        results.append(
            dict(
                name=name,
                group=row.get("group"),
                **simulate(**params, worlds=spec["worlds"], seed=spec["seed"]),
            )
        )
    return dict(
        planning_only=True,
        design=spec,
        simulations=results,
        shortlist=compare_designs(results, spec["criteria"]),
        code={
            p.name: workers.digest(p)
            for p in map(
                Path,
                [
                    __file__,
                    calibration.__file__,
                    campaign.__file__,
                    Path(campaign.__file__).with_name("comparison.py"),
                ],
            )
        },
        python=sys.version,
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--design", type=Path)
    mode.add_argument("--summary", type=Path)
    mode.add_argument("--review-plan", type=Path)
    parser.add_argument("--repeats", type=int)
    parser.add_argument("--frozen-plan", type=Path)
    parser.add_argument("--out", required=True, type=Path)
    args = parser.parse_args()
    if not args.summary and (args.frozen_plan or args.repeats is not None):
        parser.error("--frozen-plan and --repeats require --summary")
    if args.review_plan:
        output = review(campaign.read(args.review_plan))
        output["source"] = workers.digest(args.review_plan)
    elif args.summary:
        if bool(args.frozen_plan) == (args.repeats is not None):
            parser.error("replay requires exactly one of --repeats and --frozen-plan")
        output = dict(planning_only=True, source=workers.digest(args.summary))
        summary = campaign.read(args.summary)
        if args.frozen_plan:
            output["plan"] = workers.digest(args.frozen_plan)
            output["replay"] = paired_replay(summary, campaign.read(args.frozen_plan))
        else:
            output["replay"] = replay(summary, args.repeats)
    else:
        output = run(args.design)
    with args.out.open("x") as f:
        json.dump(output, f, sort_keys=True, indent=2, allow_nan=False)
        f.write("\n")
    if output.get("development_overlap"):
        sys.exit("Development includes retired cases. See evaluation_decisions.json.")
