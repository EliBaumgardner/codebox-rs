#!/usr/bin/env python3
"""Inside the offline worker. Forward the CodeBox CLI prompt, never shell commands."""

import json
import os
from pathlib import Path
import sys
import time
import uuid


def main(args):
    if args[:2] != ["exec", "-"] or args[args.index("--model") + 1] != "gpt-6-luna":
        raise ValueError("wrong invocation")
    if args[args.index("--sandbox") + 1] != "read-only":
        raise ValueError("unexpected CLI permissions")
    request = {"prompt": sys.stdin.read()}
    if "--output-schema" in args:
        request["schema"] = json.loads(Path(args[args.index("--output-schema") + 1]).read_text())
    log = Path("/work/logs")
    call = uuid.uuid4().hex
    temp = log / (call + ".tmp")
    temp.write_text(json.dumps(request))
    os.replace(temp, log / (call + ".request"))
    response = log / (call + ".reply")
    while not response.exists():
        time.sleep(0.03)
    answer = response.read_text()
    Path(args[args.index("--output-last-message") + 1]).write_text(answer)
    print(answer)


if __name__ == "__main__":
    main(sys.argv[1:])
