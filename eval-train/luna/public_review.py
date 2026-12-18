"""Opt-in public example coverage for isolated C++ development reviews.

Only public snapshot files enter the container. Coverage is advisory and has
no effect on the grade or on the worker's ability to finish.
"""

from difflib import SequenceMatcher
from pathlib import Path
import json
import os
import re
import subprocess
import tempfile
import uuid

from promotion.common import fingerprint

IMAGE = "sha256:15d74b92f8b474b4eb30c2bf2a742b05727c075828d1c668a0b75b328f39ad04"
SCOPE = "offline public review"
# Execute the fixed compiler and an ordinary public example. Do not invoke
# compiler options, build scripts or filenames supplied by an agent.
_DRIVER = r"""
import gzip,json,pathlib,shutil,subprocess,sys
from pathlib import Path
src=Path("/public")
for f in src.iterdir():
    shutil.copyfile(f,f.name)
units=sorted(f.name for f in Path(".").glob("*.cpp") if f.name!="example.cpp")
units.append("example.cpp")
def run(cmd):
    subprocess.run(cmd,stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,check=True)
run(["g++","--coverage","-O0","-std=c++20","-pthread","-I.",*units,"-o","public-run"])
run(["./public-run"])
for unit in units:
    run(["gcov","-j","public-run-"+Path(unit).stem+".gcno"])
counts={}
for data in Path(".").glob("*.gcov.json.gz"):
    with gzip.open(data) as stream:
        body=stream.read(16000001)
        if len(body)>16000000:raise ValueError("oversize")
    for entry in json.loads(body)["files"]:
        name=entry["file"]
        if name not in sys.argv[1:]:continue
        values=counts.setdefault(name,{})
        for line in entry["lines"]:
            n=line["line_number"]
            values[n]=values.get(n,False) or line["count"]>0
print(json.dumps(counts))
"""


def changed_lines(before, after):
    delta = SequenceMatcher(None, before.splitlines(), after.splitlines(), autojunk=False)
    return {
        k + 1
        for op, _, _, start, end in delta.get_opcodes()
        if op != "equal"
        for k in range(start, end)
    }


def measure(image, files, original, seconds=15):
    if image != IMAGE or not original or "example.cpp" not in files or len(files) > 32:
        raise ValueError("unsupported public fixture")
    if not set(original) <= set(files) or {"example.cpp", "check.sh"} & set(original):
        raise ValueError("invalid editable files")
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        for name, body in files.items():
            if name == "check.sh":
                continue
            if (
                not re.fullmatch(r"[a-zA-Z_][a-zA-Z0-9_-]*\.(cpp|hpp)", name)
                or not isinstance(body, str)
                or len(body.encode()) > 1000000
            ):
                raise ValueError("unexpected public source")
            (root / name).write_text(body)
        name = "example-review-" + uuid.uuid4().hex
        cmd = [
            "docker",
            "run",
            "--rm",
            "--name",
            name,
            "--pull",
            "never",
            "--network",
            "none",
            "--cap-drop=ALL",
            "--security-opt=no-new-privileges",
            "--pids-limit",
            "64",
            "--memory",
            "1024m",
            "--cpus",
            "1",
            "--read-only",
            "--tmpfs",
            "/tmp:rw,exec,size=192m,mode=1777",
            "--ulimit",
            "fsize=16777216",
            "--user",
            f"{os.getuid()}:{os.getgid()}",
            "-v",
            f"{root}:/public:ro",
            "-w",
            "/tmp",
            "--entrypoint",
            "python3",
            image,
            "-I",
            "-c",
            _DRIVER,
            *sorted(original),
        ]
        try:
            with tempfile.TemporaryFile() as log:
                proc = subprocess.run(
                    cmd,
                    stdin=subprocess.DEVNULL,
                    stdout=log,
                    stderr=subprocess.DEVNULL,
                    timeout=seconds,
                )
                if proc.returncode or log.tell() > 2000000:
                    return dict(status="unavailable")
                log.seek(0)
                data = json.load(log)
        except subprocess.TimeoutExpired:
            subprocess.run(["docker", "kill", name], capture_output=True, timeout=5)
            return dict(status="timeout")
        except ValueError:
            return dict(status="unavailable")
    if not isinstance(data, dict) or not data or not set(data) <= set(original):
        return dict(status="unavailable")
    missing = {}
    measured = 0
    for file, items in data.items():
        changed = changed_lines(original[file], files[file])
        if not isinstance(items, dict) or any(
            not k.isdecimal() or len(k) > 9 or type(v) is not bool for k, v in items.items()
        ):
            return dict(status="unavailable")
        measured += sum(int(k) in changed for k in items)
        lines = sorted(int(k) for k, v in items.items() if int(k) in changed and not v)
        if lines:
            missing[file] = lines
    return dict(
        status="observed", unexecuted=missing, measured=measured, snapshot=fingerprint(files)
    )


def note(result):
    if result["status"] != "observed" or not result["unexecuted"]:
        return ""
    places = []
    for file, lines in sorted(result["unexecuted"].items()):
        places.append(file + " lines " + ", ".join(str(i) for i in lines[:8]))
    return (
        "Public example coverage. Some changed executable lines did not run in the instrumented example. "
        + " / ".join(places)[:320]
        + ". Inspect those paths against the request, including how state changes across calls. "
        "An unexecuted line alone is not a defect. Preserve working code. Correct a concrete mismatch through the worker and run the requested check again. Report only observed evidence."
    )


def eligible(req):
    state = req.get("repair_state", {})
    prompt = req.get("prompt", "")
    if (
        req.get("mode") != "codebox"
        or state.get("phase") != "followup"
        or state.get("correction")
        or not state.get("changed")
        or not isinstance(prompt, str)
    ):
        return False
    # Only an exact, most-recent public shell success can trigger an advisory.
    part = prompt.rsplit("## The message to answer\n", 1)[0].rstrip()
    matches = list(re.finditer(r"(?m)^\[TOOL_CALL id=(\S+) name=shell\] (.+)$", part))
    if not matches or not re.fullmatch(r'\{"command":\s*"sh check\.sh"\}', matches[-1][2]):
        return False
    return part.endswith(
        f"[TOOL_RESULT id={matches[-1][1]} name=shell status=OK]\nexample completed\n[exit code 0]\n[/TOOL_RESULT]"
    )


def review(req, initial, original, image, seconds):
    if not eligible(req):
        return req, None
    files = req["files"]
    if files.keys() != initial.keys() or any(
        files[k] != initial[k] for k in files if k not in original
    ):
        raise ValueError("public workspace drift")
    record = measure(image, files, original, seconds)
    hint = note(record)
    return (dict(req, prompt=req["prompt"] + "\n\n" + hint) if hint else req), record
