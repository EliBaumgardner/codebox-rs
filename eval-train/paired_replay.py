"""Read the frozen 45-family result and challenge the development gate without inference."""

from pathlib import Path
from collections import Counter
import argparse
import itertools

from eval_suite import campaign
from paired.rule import assess, screen, STANDARD
from paired.validate import replay


def challenge(history):
    family = history["scored"]["families"]
    tasks = [dict(id=t, family=t, area=v["area"]) for t, v in family.items()]
    results = {}
    for name in ("perfect", "harm", "hard_violation", "unknown_spend", "more_spend", "copy", "tie"):
        rows = []
        for t in family:
            v = family[t]["outcomes"]
            for i in range(3):
                baseline = v["A"][i]
                other = {"copy": v["A2"][i], "harm": "fail", "tie": baseline}.get(name, "pass")
                for arm, status in (("old", baseline), ("new", other)):
                    rows.append(
                        dict(
                            task=t,
                            block=i,
                            arm=arm,
                            status=status,
                            passed=status == "pass",
                            tokens=12,
                        )
                    )
        if name == "hard_violation":
            rows[-1]["hard_failure"] = True
        if name == "unknown_spend":
            rows[-1]["tokens"] = None
        if name == "more_spend":
            rows[-1]["tokens"] += 1
        results[name] = assess(tasks, rows)
    # Verify the complete stopping rule on every family-order assignment of
    # eight fixed paired trajectories. No simulated calls or beta assumptions.
    counts = Counter()
    for orientation in itertools.product((-1, 1), repeat=8):
        # Seven distinct informative families at the first look, eight at the second.
        stage = screen([s for s in orientation[:7]] + [0], 3, STANDARD[0][1], False)
        if stage == "continue":
            stage = screen(
                [2 * s for s in orientation[:7]] + [orientation[-1]], 6, STANDARD[1][1], True
            )
        counts[stage] += 1
    if counts["gain"] / sum(counts.values()) > 0.05:
        raise ValueError("null contract failed")
    if not results["perfect"]["nominate"] or any(
        v["nominate"] for k, v in results.items() if k != "perfect"
    ):
        raise ValueError("failure to distinguish replay controls")
    return dict(
        replay=replay(history),
        controls=results,
        exact_null=dict(counts),
        scope="Recorded grades for the incumbent and copy. Counterfactual checks use synthetic costs and outcomes and cannot qualify a release.",
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    result = challenge(campaign.read(args.source))
    campaign.lock(args.out, result)
    print({k: (v["signal"], v["nominate"]) for k, v in result["controls"].items()})
