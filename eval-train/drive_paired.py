"""Run the development-only CLI comparison. No model key leaves the CLI host."""

from pathlib import Path
import argparse
import shlex
import subprocess
import sys


def recipe(host, root, profile="standard", seed=20261229, proposals=1):
    if (
        host.startswith("-")
        or not root.is_absolute()
        or profile not in ("standard", "precision")
        or proposals < 1
    ):
        raise ValueError("invalid worker or profile")

    def remote(args, live=False):
        cmd = "cd " + shlex.quote(str(root)) + " && exec " + shlex.join(["python3", "-u", *args])
        ssh = [
            "ssh",
            "-T",
            "-o",
            "BatchMode=yes",
            "-o",
            "ServerAliveInterval=15",
            "-o",
            "ServerAliveCountMax=8",
            host,
            shlex.join(["sudo", "-n", "-u", "evaluator", "-H", "bash", "-c", cmd]),
        ]
        return [sys.executable, "-m", "luna.cli_host", *ssh] if live else ssh

    options = ["study", "--profile", profile, "--seed", str(seed), "--proposals", str(proposals)]
    return [
        remote(["paired_preflight.py", "previous.json", "preflight", profile]),
        remote(["-m", "luna", "qualify", "study"]),
        remote(["-m", "paired.run", "probe", *options], True),
        remote(["-m", "paired.run", "run", *options], True),
        remote(["paired_results.py", "study"]),
        remote(["paired_diagnostics.py", "study"]),
        remote(["paired_page.py", "study", "preflight", "study/report.html"]),
    ]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("operator")
    parser.add_argument("snapshot", type=Path)
    parser.add_argument("--profile", choices=["standard", "precision"], default="standard")
    parser.add_argument("--seed", type=int, default=20261229)
    parser.add_argument("--proposals", type=int, default=1)
    args = parser.parse_args()
    for cmd in recipe(args.operator, args.snapshot, args.profile, args.seed, args.proposals):
        subprocess.run(cmd, cwd=Path(__file__).resolve().parent, check=True)
