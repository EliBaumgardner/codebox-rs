"""Run a single frozen diagnostic phase from the Mac with the signed release pinned."""

import argparse
import json
import os
from pathlib import Path
import subprocess
import sys

from drive_rrsi import remote
from luna import cli_host, production
from promotion.common import fingerprint
from release_operator import Operator


def main():
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument("folder", type=Path)
    args.add_argument(
        "action",
        choices=(
            "freeze",
            "controls",
            "propose",
            "proposal-audit",
            "ready",
            "run",
            "audit",
        ),
    )
    args.add_argument("--authorize")
    args.add_argument("--target-family", action="append", default=[])
    opts = args.parse_args()
    if opts.target_family and opts.action != "freeze":
        args.error("target families can only be supplied at freeze")
    if (
        not opts.folder.is_absolute()
        or not opts.folder.is_relative_to("/home/evaluator/runs")
        or ".." in opts.folder.parts
    ):
        args.error("expected an absolute evaluator run")
    env = dict(os.environ)
    for key in (
        "CODEBOX_EFFICIENCY_HOST",
        "CODEBOX_LUNA_REPAIR_PROFILE",
        "CODEBOX_RRSI_BUILDER",
    ):
        env.pop(key, None)
    if cli_host.repair_profile() != "control" or os.getenv("CODEBOX_EFFICIENCY_HOST"):
        raise ValueError("start without a profile override")
    operator = Operator("eli@llm-server", "codebox@llm-server")

    def remote_python(*argv):
        return remote(operator.op, "evaluator", opts.folder / "code", argv)

    def installed():
        return production.identity(
            json.loads(operator.devcmd("python3 -m promotion.install status"))
        )

    cli = cli_host.identity()
    proof = installed()
    if opts.action == "freeze":
        data = json.dumps(
            dict(host=cli, release=proof, target_families=opts.target_family)
        ).encode()
        print(
            subprocess.check_output(
                remote_python("round_one.py", "freeze", "-"), input=data
            )
            .decode()
            .strip()
        )
    else:
        plan = json.loads(
            subprocess.check_output(
                remote_python("-c", "print(open('../plan.json').read())")
            )
        )
        if (
            plan["release"] != proof
            or plan["cli"] != cli
            or fingerprint(plan) != opts.authorize
        ):
            raise ValueError("wrong authorization, release or client")
        module = (
            "round_idea.py"
            if opts.action in ("propose", "proposal-audit")
            else "round_one.py"
        )
        action = "audit" if opts.action == "proposal-audit" else opts.action
        command = remote_python(module, action, opts.authorize)
        if action in ("run", "propose"):
            if action == "run":
                env["CODEBOX_LUNA_REPAIR_PROFILE"] = "review"
            command = [sys.executable, "-m", "luna.cli_host", *command]
        subprocess.run(
            command, cwd=Path(__file__).resolve().parent, env=env, check=True
        )
    if installed() != proof or cli != cli_host.identity():
        raise ValueError("installation or host drift")


if __name__ == "__main__":
    main()
