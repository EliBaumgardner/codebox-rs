"""Run an isolated C++ development rebuild on the operator's PC."""

import argparse
import json
import os
from pathlib import Path
import subprocess
import sys

from drive_rrsi import remote
from luna import cli_host
from promotion.common import valid_hash


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("controller", type=Path)
    parser.add_argument("spec", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("--host", default="eli@llm-server")
    parser.add_argument("--lock", help="preview digest required for inference")
    parser.add_argument("--replay", type=Path, help="replay exact saved drafts with no model calls")
    args = parser.parse_args()
    if not all(p.is_absolute() for p in (args.controller, args.spec, args.out)):
        parser.error("use absolute evaluator paths")
    if args.replay and (not args.lock or not args.replay.is_absolute()):
        parser.error("replay requires the preview digest and an absolute path")
    os.environ.pop("CODEBOX_EFFICIENCY_HOST", None)
    os.environ["CODEBOX_LUNA_REPAIR_PROFILE"] = "recheck"
    cmd = ["run_eval.py", "rrsi", "rebuild"]
    if not args.lock:
        ssh = remote(
            args.host, "evaluator", args.controller, cmd + ["preview", args.spec, args.out]
        )
        data = json.dumps(cli_host.identity()).encode()
        print(valid_hash(subprocess.check_output(ssh, input=data).decode().strip()))
        return
    mode = "replay-workspace" if args.replay else "repair"
    parts = cmd + [mode, args.spec, args.out, "--lock", valid_hash(args.lock)]
    if args.replay:
        parts += ["--reuse", args.replay]
    ssh = remote(args.host, "evaluator", args.controller, parts)
    if args.replay:
        subprocess.run(ssh, check=True)
    else:
        subprocess.run([sys.executable, "-B", "-m", "luna.cli_host", *ssh], check=True)


if __name__ == "__main__":
    main()
