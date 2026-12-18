"""Run the score replay, controls, and fixed-seed false-signal and power checks."""

import argparse
from pathlib import Path

from eval_suite import campaign, workers
from paired import validate, run
from paired_replay import challenge


def check(history, root, profile):
    data = campaign.read(history)
    required = 0.05 if profile == "precision" else 0.09
    replay = challenge(data)
    if any(x["signal"] == "gain" for x in replay["replay"]["observations"].values()):
        raise ValueError("identical builds produced a gain signal")
    fingerprint = dict(
        history=workers.digest(history),
        code=run.identity(),
        validation=workers.digest(Path(__file__)),
        checks=workers.digest(Path(__file__).with_name("paired_replay.py")),
    )
    if not root.exists():
        validate.validate_design(data, root)
        campaign.lock(root / "identity.json", fingerprint)
    if campaign.read(root / "identity.json") != fingerprint:
        raise ValueError("new calibration directory needed for changed inputs")
    campaign.lock(root / "challenges.json", replay)
    seeds = []
    for seed in (20261227, 20261228):
        source = root / f"{profile}-{seed}.json"
        record = campaign.read(source)
        if record["seed"] != seed or record["worlds"] != 2000:
            raise ValueError("unexpected sensitivity evidence")
        settings = validate.PRECISE if profile == "precision" else validate.STANDARD
        if record["looks"] != [list(s) for s in settings]:
            raise ValueError("wrong schedule")
        scenarios = record["records"]
        null = [s for s in scenarios if not s["request"]]
        target = min(
            (s for s in scenarios if not s["targeted"] and s["actual"] >= required),
            key=lambda s: s["actual"],
        )
        if len(null) != 3 or any(s["gain"]["mc95"][1] > 0.05 for s in null):
            raise ValueError("unresolved false-alarm risk")
        if target["gain"]["mc95"][0] < 0.8:
            raise ValueError("insufficient conditional sensitivity for planning target")
        seeds.append(
            dict(
                seed=seed,
                modeled=target["actual"],
                power=target["gain"],
                null=[s["gain"] for s in null],
                digest=workers.digest(source),
            )
        )
    result = dict(profile=profile, seeds=seeds, development_only=True)
    campaign.lock(root / f"checks-{profile}.json", result)
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("history", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("profile", choices=["standard", "precision"])
    args = parser.parse_args()
    print(check(args.history, args.output, args.profile))
