"""PC controller for development-only C++ repeatability studies."""

import argparse
import fcntl
import json
import os
from pathlib import Path

from eval_suite import campaign, workers
from . import controller, protocol, report, sensitivity


def scripted(path, body, timeout):
    """Exercise the isolated tool loop with fabricated usage. Never used by run."""
    if path == "responses/input_tokens":
        return dict(input_tokens=112)
    answer = "int twice(int n) { return n * 2; }\n"
    text = json.dumps({"answer.hpp": answer})
    outputs = [dict(type="message", content=[dict(type="output_text", text=text)])]
    step = 0
    if "tools" in body:
        results = [item for item in body["input"] if item.get("type") == "function_call_output"]
        step = 1 + len(results)
        if step <= 2:
            args = dict(path="answer.hpp")
            if step == 2:
                args.update(content=answer)
            outputs = [
                dict(
                    type="function_call",
                    call_id="call_" + str(step),
                    name="read" if step == 1 else "write",
                    arguments=json.dumps(args),
                )
            ]
        else:
            outputs[0]["content"][0]["text"] = "Updated answer.hpp to double its argument."
    return dict(
        id="scripted_" + str(step),
        model=body["model"],
        created_at=1701122334,
        status="completed",
        usage=dict(input_tokens=112, output_tokens=12, total_tokens=124),
        output=outputs,
        reasoning=body["reasoning"],
    )


def verified_controls(out, plan):
    data = campaign.read(out / "qualification.json")
    if data != dict(
        plan=campaign.fingerprint(plan),
        tasks=[t["id"] for t in plan["tasks"]],
        digest=campaign.fingerprint(workers.files(out / "controls")),
    ):
        raise ValueError("missing or changed qualification evidence")


def require_live():
    if not os.environ.get("OPENAI_API_KEY", "").strip():
        raise ValueError("OPENAI_API_KEY unavailable to evaluator")


def publish(plan, out):
    rows = report.ledger(plan, out)
    executed = out / "execution.json"
    reasons = campaign.read(executed)["reasons"] if executed.exists() else ["execution interrupted"]
    result = report.summarize(plan, rows, reasons)
    result["plan"] = campaign.fingerprint(plan)
    campaign.write(out / "ledger.json", rows)
    campaign.write(out / "baseline.json", result)
    print(json.dumps(dict(complete=result["complete"], stops=reasons, groups=result["groups"])))
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    freeze = commands.add_parser("plan", help="create a fresh frozen run without inference")
    freeze.add_argument("panel", type=Path)
    freeze.add_argument("--image", required=True)
    freeze.add_argument("--binary", type=Path, required=True)
    freeze.add_argument("--seed", type=int, default=20261216)
    freeze.add_argument("--jobs", type=int, default=6)
    qualify = commands.add_parser("qualify", help="check all controls in isolated graders")
    offline = commands.add_parser("offline", help="scripted Docker delivery test, no model or API")
    probe = commands.add_parser("probe", help="live unscored delivery on each route")
    run = commands.add_parser("run", help="run the scored study once, following live qualification")
    audit = commands.add_parser("audit", help="reconcile saved evidence without inference")
    forecast = commands.add_parser(
        "forecast", help="conditional power scenarios for a complete result"
    )
    forecast.add_argument("--seed", type=int, required=True)
    forecast.add_argument("--worlds", type=int, default=2000)
    forecast.add_argument("--repeats", type=int, default=3)
    forecast.add_argument("--invalid", type=float, default=0)
    forecast.add_argument("--protected", type=float, default=1)
    forecast.add_argument("--drift", type=float, default=0)
    forecast.add_argument("--proposals", type=int, default=1)
    for command in (freeze, qualify, offline, probe, run, audit, forecast):
        command.add_argument("out", type=Path)
    args = parser.parse_args()
    out = args.out.resolve()
    if args.command == "plan":
        plan = protocol.freeze(args.panel, args.binary, args.image, args.seed, args.jobs)
        out.mkdir(parents=True, mode=0o700)
        campaign.write(out / "plan.json", plan)
        print(campaign.fingerprint(plan), len(plan["schedule"]), "assignments")
        return 0
    plan = campaign.read(out / "plan.json")
    with (out / "controller.lock").open("a") as guard:
        fcntl.flock(guard, fcntl.LOCK_EX | fcntl.LOCK_NB)
        protocol.check_frozen(plan)
        if args.command == "qualify":
            controller.qualify(plan, out)
            print("All isolated controls passed")
            return 0
        if args.command == "offline":
            controller.delivery(plan, out / "scripted", scripted)
            print("Scripted delivery passed. No live qualification.")
            return 0
        verified_controls(out, plan)
        if args.command == "probe":
            require_live()
            revision = controller.delivery(plan, out / "delivery")
            campaign.write(
                out / "probe.json",
                dict(
                    revision=revision,
                    plan=campaign.fingerprint(plan),
                    digest=campaign.fingerprint(workers.files(out / "delivery")),
                ),
            )
            return 0
        receipt = campaign.read(out / "probe.json")
        if receipt["plan"] != campaign.fingerprint(plan) or receipt[
            "digest"
        ] != campaign.fingerprint(workers.files(out / "delivery")):
            raise ValueError("invalid delivery receipt")
        plan = dict(plan, revision=receipt["revision"])
        if args.command == "run":
            require_live()
            controller.run_study(plan, out)
            protocol.check_frozen({k: v for k, v in plan.items() if k != "revision"})
        if not (out / "trials").is_dir():
            raise ValueError("missing trial directory")
        result = publish(plan, out)
        if not result["complete"]:
            return 2
        if args.command == "forecast":
            config = {k: v for k, v in vars(args).items() if k not in ("command", "out")}
            path = out / ("forecast-" + campaign.fingerprint(config)[:16] + ".json")
            campaign.lock(path, sensitivity.forecast(result, **config))
            print(path)
        return 0


if __name__ == "__main__":
    raise SystemExit(main())
