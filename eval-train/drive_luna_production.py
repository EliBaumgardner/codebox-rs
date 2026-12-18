"""Pin the installed CodeBox release for Luna tests or run one exposed repair."""

import argparse
import json
import os
from pathlib import Path
import shlex
import subprocess
import sys

from drive_rrsi import remote
from luna import cli_host
from release_operator import Operator


def freeze_panel():
    """Evaluator side. Rebind the original workload without copying verdicts."""
    from luna import protocol, production
    from luna.__main__ import verified_controls
    from eval_suite import campaign
    from promotion.common import read, write

    source, out = map(Path, sys.argv[1:])
    release = json.load(sys.stdin)
    binary = production.production_binary(release, Path.home() / "promotions")
    base = read(source / "plan.json")
    verified_controls(source, base)
    plan = protocol.freeze(
        Path(base["root"]), binary, base["image"], base["seed"], base["jobs"]
    )
    if (
        plan["panel_hash"] != base["panel_hash"]
        or plan["binary"]["sha256"] != release["binary"]
    ):
        raise ValueError("panel or executable drift")
    out.mkdir(parents=True, mode=0o700)
    write(out / "plan.json", plan)
    write(out / "release.json", release)
    print(
        json.dumps(
            dict(
                release=release,
                plan=campaign.fingerprint(plan),
                assignments=len(plan["schedule"]),
                dispatched=0,
            )
        )
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("controller", type=Path)
    parser.add_argument("panel", type=Path)
    parser.add_argument(
        "task",
        nargs="?",
        help="Exposed development task. Omit to freeze a panel without running it.",
    )
    parser.add_argument("output", type=Path)
    parser.add_argument("--operator", default="codebox-operator")
    parser.add_argument("--developer", default="codebox-developer")
    args = parser.parse_args()
    if not all(x.is_absolute() for x in (args.controller, args.panel, args.output)):
        parser.error("use absolute evaluator paths")
    operator = Operator(args.operator, args.developer)

    def status():
        # Resolve on the PC. The evaluator independently verifies the signed record.
        cmd = "from luna.production import identity; import json,sys; print(json.dumps(identity(json.load(sys.stdin))))"
        return json.loads(
            operator.devcmd(
                "python3 -m promotion.install status | python3 -c " + shlex.quote(cmd)
            )
        )

    def command(action, *parts):
        return remote(
            args.operator,
            "evaluator",
            args.controller,
            ["-m", "luna.production", action, *parts],
        )

    release = status()
    if args.task is None:
        # Rebind a previously qualified panel to today's exact signed executable.
        # Qualification and results are never inherited from the source panel.
        program = "from drive_luna_production import freeze_panel; freeze_panel()"
        planned = subprocess.check_output(
            remote(
                args.operator,
                "evaluator",
                args.controller,
                ["-c", program, args.panel, args.output],
            ),
            input=json.dumps(release).encode(),
        )
        if status() != release:
            raise ValueError("production changed during planning")
        print(planned.decode().strip())
        return
    profile = os.environ.get("CODEBOX_LUNA_REPAIR_PROFILE", "recheck")
    cli = cli_host.identity()
    if profile != "control":
        cli["repair_profile"] = profile
    info = json.dumps(dict(release=release, cli=cli)).encode()
    lock = (
        subprocess.check_output(
            command("prepare", args.panel, args.task, args.output), input=info
        )
        .decode()
        .strip()
    )
    print("Frozen production check", lock, flush=True)
    if status() != release:
        raise ValueError("production changed before dispatch")
    subprocess.run(
        [sys.executable, "-m", "luna.cli_host", *command("check", args.output, lock)],
        cwd=Path(__file__).resolve().parent,
        env=dict(os.environ, CODEBOX_LUNA_REPAIR_PROFILE=profile),
        check=True,
    )
    summary = json.loads(subprocess.check_output(command("audit", args.output, lock)))[
        "progress"
    ]
    if status() != release or summary["release"] != release:
        raise ValueError("production changed during the check")
    print(json.dumps(summary))
    if summary["grade"] != "pass":
        raise SystemExit("repair did not pass")
    if not summary["completion"]["verified_delivery"]:
        raise SystemExit("repair delivery held for review")


if __name__ == "__main__":
    main()
