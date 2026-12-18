"""Operate the two fixed pilot tracks from the signed-in Mac after qualification."""

from pathlib import Path
import argparse
import json
import os
import re
import shlex
import shutil
import subprocess
import sys
import time


def remote(host, root, args):
    if not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9.@_-]*", host):
        raise ValueError("invalid operator")
    if not re.fullmatch(
        r"/home/evaluator/runs/[A-Za-z0-9_-][A-Za-z0-9._-]*", str(root)
    ):
        raise ValueError("use one evaluator run directory")
    cmd = "umask 077 && cd " + shlex.quote(str(root)) + " && exec " + shlex.join(args)
    return [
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


def check_allowance(limit):
    windows = [v for v in (limit.get("primary"), limit.get("secondary")) if v]
    if (
        not windows
        or limit.get("spendControlReached")
        or limit.get("rateLimitReachedType")
        or any(v.get("usedPercent", 100) >= 100 for v in windows)
    ):
        raise ValueError("included usage unavailable")
    wallet = limit.get("credits") or {}
    if (
        wallet.get("hasCredits") is not False
        or wallet.get("unlimited")
        or float(wallet.get("balance") or 0) > 0
    ):
        raise ValueError("cannot exclude paid overflow")
    return [(v["windowDurationMins"], v["usedPercent"]) for v in windows]


def allowance():
    cli = shutil.which("codex")
    login = subprocess.run(
        [cli, "login", "status"], text=True, capture_output=True, timeout=15, check=True
    )
    if "using ChatGPT" not in login.stderr + login.stdout:
        raise ValueError("require subscription authentication")
    with subprocess.Popen(
        [cli, "app-server"],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        text=True,
    ) as p:

        def query(i, method, params):
            p.stdin.write(
                json.dumps(dict(jsonrpc="2.0", id=i, method=method, params=params))
                + "\n"
            )
            p.stdin.flush()
            for line in p.stdout:
                data = json.loads(line)
                if data.get("id") == i:
                    return data["result"]
            raise EOFError("incomplete usage report")

        try:
            query(
                1, "initialize", dict(clientInfo=dict(name="cb_meter", version="1.0"))
            )
            result = query(2, "account/rateLimits/read", {})
            return check_allowance(result["rateLimits"])
        finally:
            p.terminate()


def invoke(host, root, track, revision=None):
    python = ["python3", "-Bu"]
    command = [*python, "-m", "efficiency.run", "run", track]
    if track == "local":
        if not re.fullmatch("[0-9a-f]{64}", revision or ""):
            raise ValueError("model digest required")
        env = ["env", "CODEBOX_EVAL_DESKTOP=1"]
        check = [
            "flock",
            "-n",
            "/home/evaluator/runs/desktop.lock",
            *env,
            *python,
            "check_desktop_model.py",
        ]
        subprocess.run(remote(host, root, check), timeout=210, check=True)
        return subprocess.run(
            remote(host, root, [*env, *command, "--revision", revision])
        ).returncode
    print("Included usage windows (minutes, percent used)", allowance(), flush=True)
    return subprocess.run(
        [sys.executable, "-Bu", "-m", "luna.cli_host", *remote(host, root, command)],
        env=dict(os.environ, CODEBOX_EFFICIENCY_HOST="1"),
    ).returncode


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("operator")
    p.add_argument("snapshot", type=Path)
    p.add_argument("track", choices=("luna", "local", "results", "both"))
    p.add_argument("--revision")
    a = p.parse_args()
    os.chdir(Path(__file__).resolve().parent)

    def publish():
        subprocess.run(
            remote(
                a.operator,
                a.snapshot,
                ["python3", "-Bu", "efficiency_report.py", "run"],
            ),
            timeout=120,
            check=True,
        )

    if a.track == "results":
        return publish()
    if a.track == "both":
        if not a.revision:
            p.error("local revision is required")
        children = []
        for t in ("local", "luna"):
            args = [
                sys.executable,
                "-Bu",
                str(Path(__file__).resolve()),
                a.operator,
                str(a.snapshot),
                t,
                "--revision",
                a.revision,
            ]
            children.append(subprocess.Popen(args))
        while any(p.poll() is None for p in children):
            time.sleep(5)
        publish()
        return max(abs(p.returncode) for p in children)
    try:
        return invoke(a.operator, a.snapshot, a.track, a.revision)
    finally:
        publish()


if __name__ == "__main__":
    raise SystemExit(main())
