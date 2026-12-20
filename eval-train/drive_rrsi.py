"""Relay one versioned RRSI operation to the designated PC account."""

import argparse
import json
import os
from pathlib import Path
import shlex
import subprocess
import sys


def remote(host, account, folder, args):
    cmd = (
        "cd "
        + shlex.quote(str(folder))
        + " && exec "
        + shlex.join(["python3", "-u", *map(str, args)])
    )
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
        shlex.join(["sudo", "-n", "-H", "-u", account, "bash", "-c", cmd]),
    ]


def commands(
    host,
    controller,
    builder,
    source,
    cache,
    logs,
    study,
    out,
    action="run",
    authorize=None,
):
    if not all(
        Path(p).is_absolute()
        for p in (controller, builder, source, cache, logs, study, out)
    ):
        raise ValueError("absolute PC paths required")
    worker = remote(host, "codebox", builder, ["-m", "rrsi.build", source, cache, logs])
    args = ["-m", "rrsi", action, study, out]
    if authorize:
        args += ["--authorize", authorize]
    return worker, [
        sys.executable,
        "-m",
        "luna.cli_host",
        *remote(host, "evaluator", controller, args),
    ]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("host")
    for key in ("controller", "builder", "source", "cache", "logs"):
        parser.add_argument("--" + key, type=Path)
    parser.add_argument("--authorize")
    parser.add_argument(
        "action",
        choices=(
            "objective-report",
            "inventory",
            "replay",
            "compare-selectors",
            "winner-study",
            "luna-branches",
            "freeze",
            "plan",
            "check-root",
            "run",
            "resume",
            "confirm",
            "report",
        ),
    )
    parser.add_argument("paths", type=Path, nargs="+")
    a = parser.parse_args()
    if a.action in ("winner-study", "objective-report"):
        expected = 1 if a.action == "objective-report" else 4
        if len(a.paths) != expected or a.authorize:
            parser.error(f"{a.action} requires {expected} paths and no dispatch authority")
        if a.controller is None:
            pinned = Path(__file__).resolve().with_name("controller-path")
            if pinned.is_file():
                a.controller = Path(pinned.read_text().strip())
    if a.controller is None or not a.controller.is_absolute():
        parser.error("an absolute --controller path is required")
    if not all(p.is_absolute() for p in a.paths):
        parser.error("absolute PC paths required")
    env = dict(os.environ)
    env.pop("CODEBOX_EFFICIENCY_HOST", None)
    if a.action in ("run", "resume", "confirm", "check-root") and a.authorize:
        if len(a.paths) != 2 or not all((a.builder, a.source, a.cache, a.logs)):
            parser.error("provide builder, source, cache, logs, study and output")
        worker, cmd = commands(
            a.host,
            a.controller,
            a.builder,
            a.source,
            a.cache,
            a.logs,
            *a.paths,
            a.action,
            a.authorize,
        )
        env["CODEBOX_RRSI_BUILDER"] = json.dumps(worker)
    else:
        freeze = a.action == "freeze"
        if freeze and not a.builder:
            parser.error("provide --builder for freeze")
        cmd = remote(
            a.host,
            "codebox" if freeze else "evaluator",
            a.builder if freeze else a.controller,
            ["-m", "rrsi", a.action, *a.paths],
        )
    if a.action == "objective-report":
        from rrsi.bench_pair import audit
        audit(Path(__file__).resolve().parent, a.controller, a.host, remote)
        result = json.loads(subprocess.check_output(cmd, env=env))
        if result["progress"].get("holds"):
            raise ValueError(result["progress"]["holds"])
        audit(Path(__file__).resolve().parent, a.controller, a.host, remote)
        print(json.dumps(result, sort_keys=True))
        return
    subprocess.run(cmd, env=env, cwd=Path(__file__).resolve().parent, check=True)


if __name__ == "__main__":
    main()
