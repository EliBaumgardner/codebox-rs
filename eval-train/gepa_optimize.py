"""Propose profiles and prompts on development tasks using the calibrated controller.

The best proposal still needs independent paired selection and private confirmation.
"""

from __future__ import annotations

import argparse
from pathlib import Path
import tomllib

from eval_suite import calibration, campaign, workers


def materialize(plan, candidate, folder):
    """The proposer may change navigation, turn count and prompt text, never permissions."""
    base = plan["arms"]["baseline"]
    raw = candidate["turn_profile_toml"]
    settings = tomllib.loads(raw)
    if set(settings) - {"max_turns", "source_first"}:
        raise ValueError("only max_turns and source_first can be proposed")
    turns = settings.get("max_turns", 24)
    source = settings.get("source_first", False)
    if type(turns) is not int or turns < 1 or turns > 24 or type(source) is not bool:
        raise ValueError("invalid profile")
    # Re-serialize the two fields. Never pass unparsed proposal text to the harness.
    prefix = Path(base["profile"]).read_text() + "\n" if base.get("profile") else ""
    text = prefix + f"max_turns = {turns}\nsource_first = {str(source).lower()}\n"
    spec = {"binary": base["binary"]}
    for key in workers.ARM_OPTIONS:
        value = text if key == "profile" else candidate[key]
        if not isinstance(value, str) or len(value) > 16000:
            raise ValueError("invalid prompt or profile")
        if not value:
            continue
        path = folder / key
        path.write_text(value)
        spec[key] = str(path.resolve())
    return spec


class DevelopmentAdapter:
    def __init__(self, plan, out):
        self.plan = plan
        self.out = out
        self.spent = 0
        self.batches = 0
        self.dev = {t["id"]: t for t in plan["tasks"] if t["split"] == "evolve"}

    def evaluate(self, batch, candidate, capture_traces=False):
        from gepa.core.adapter import EvaluationBatch

        outputs = []
        scores = []
        metrics = []
        for name in batch:
            task = self.dev[name]
            cost = 2 * self.plan["repeats"]
            if self.spent + cost > self.plan["max_trials"]:
                raise ValueError("development budget exhausted")
            folder = self.out / str(self.batches)
            self.batches += 1
            folder.mkdir()
            try:
                spec = materialize(self.plan, candidate, folder)
            except (KeyError, ValueError, TypeError):
                outputs.append(dict(task=name, error="invalid profile or prompt"))
                scores.append(0.0)
                metrics.append(dict(solved=0.0, efficiency=0.0))
                continue
            arms = dict(
                baseline=self.plan["arms"]["baseline"], proposal=campaign._arm(folder, spec)
            )
            trial = dict(self.plan, arms=arms, tasks=[task], retries=0, max_trials=cost)
            self.spent += cost
            result = campaign.execute(trial, folder)
            comparison = result["comparisons"]["proposal"]["baseline/evolve"]
            if result["unknown_spend"] or comparison.get("problems") or comparison["regressions"]:
                raise ValueError("invalid development measurement")
            measured = comparison["candidate"]
            quality = measured["pass_at_1"]
            tokens = measured["tokens_per_attempt"]
            safe = not comparison["losses"] and comparison["tokens_delta"] <= 0
            efficiency = quality * (1 - tokens / self.plan["token_cap"]) if safe else 0.0
            outputs.append(
                dict(task=name, quality=quality, tokens=tokens, eligible=comparison["eligible"])
            )
            scores.append(
                (quality if self.plan["objective"] == "quality" else efficiency) if safe else 0.0
            )
            metrics.append(dict(solved=quality if safe else 0.0, efficiency=efficiency))
        return EvaluationBatch(
            outputs=outputs,
            scores=scores,
            objective_scores=metrics,
            trajectories=outputs if capture_traces else None,
        )

    def make_reflective_dataset(self, candidate, eval_batch, components_to_update):
        examples = [
            {
                "Inputs": self.dev[r["task"]]["prompts"],
                "Generated Outputs": candidate,
                "Feedback": r,
            }
            for r in eval_batch.outputs
        ]
        return {key: examples for key in components_to_update}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--plan", required=True, type=Path)
    parser.add_argument("--calibration", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--reflection-model", required=True)
    args = parser.parse_args()
    plan = campaign.plan_from(args.plan)
    run = calibration.require_ready(plan, args.calibration)
    if not any(t["split"] == "val" for t in plan["tasks"]):
        raise ValueError("supply a separate validation panel for selection")
    import gepa

    out = args.out.resolve()
    out.mkdir(parents=True, mode=0o700)
    campaign.write(
        out / "search.json",
        dict(calibration=run, plan=plan, reflection_model=args.reflection_model),
    )
    adapter = DevelopmentAdapter(plan, out)
    base = plan["arms"]["baseline"]
    profile = tomllib.loads(Path(base["profile"]).read_text()) if base.get("profile") else {}
    turns = profile.get("max_turns", 24)
    source = str(profile.get("source_first", False)).lower()
    seed = {"turn_profile_toml": f"max_turns = {turns}\nsource_first = {source}\n"}
    for key in ("inquiry_prompt", "analyst_prompt"):
        seed[key] = Path(base[key]).read_text() if base.get(key) else ""
    # GEPA repeatedly scores its frontier. Both pools must remain development-only.
    result = gepa.optimize(
        seed_candidate=seed,
        trainset=list(adapter.dev),
        valset=list(adapter.dev),
        adapter=adapter,
        reflection_lm=args.reflection_model,
        max_metric_calls=plan["max_trials"] // (2 * plan["repeats"]),
    )
    if campaign.plan_from(args.plan) != plan:
        raise ValueError("inputs changed during search")
    spec = materialize(plan, result.best_candidate, out)
    campaign.write(out / "proposal.json", spec)


if __name__ == "__main__":
    main()
