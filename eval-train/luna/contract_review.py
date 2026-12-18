"""Execute one explicitly registered PUBLIC example against the current snapshot.

The operator supplies examples, the model cannot edit or select them. Results
are advisory. Only a named failed assertion can trigger feedback.
"""

import os
from pathlib import Path
import re
import subprocess
import tempfile
import uuid

from promotion.common import fingerprint
from .public_review import IMAGE, eligible

_DRIVER = r"""
import pathlib, shutil, subprocess,sys
for f in pathlib.Path('/public').iterdir():
    shutil.copyfile(f,f.name)
units=sorted(f.name for f in pathlib.Path().glob('*.cpp') if f.name!='example.cpp')
def invoke(cmd):
    return subprocess.run(cmd,stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
if invoke(['g++','-std=c++20','-pthread','-I.',*units,'example.cpp','-o','public-run']).returncode:
    sys.exit(90)
result=invoke(['./public-run']).returncode
sys.exit(result if result>=0 else 91)
"""


def validate(spec):
    if set(spec) != {"source", "failures", "workspace"} or not re.fullmatch(
        "[a-f0-9]{64}", spec["workspace"]
    ):
        raise ValueError("unbound public test")
    if not isinstance(spec["source"], str) or not 0 < len(spec["source"]) <= 65536:
        raise ValueError("invalid public test source")
    labels = spec["failures"]
    if (
        not isinstance(labels, list)
        or not 1 <= len(labels) <= 16
        or any(
            not isinstance(x, str) or not re.fullmatch(r"[a-zA-Z0-9 .,()_-]{1,180}", x)
            for x in labels
        )
    ):
        raise ValueError("invalid public check labels")


def check(image, files, spec, seconds=15):
    validate(spec)
    if image != IMAGE or "example.cpp" not in files or not 0 < seconds <= 30:
        raise ValueError("unsupported public example")
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        for name, text in files.items():
            if name == "check.sh":
                continue
            if (
                not re.fullmatch(r"[a-zA-Z_][a-zA-Z0-9_-]*\.(cpp|hpp)", name)
                or not isinstance(text, str)
                or len(text.encode()) > 1000000
            ):
                raise ValueError("invalid C++ filename or content")
            (root / name).write_text(spec["source"] if name == "example.cpp" else text)
        label = "contract-review-" + uuid.uuid4().hex
        cmd = [
            "docker",
            "run",
            "--name",
            label,
            "--rm",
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
        ]
        try:
            code = subprocess.run(
                cmd,
                stdin=subprocess.DEVNULL,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
                timeout=seconds,
            ).returncode
        except subprocess.TimeoutExpired:
            subprocess.run(["docker", "kill", label], capture_output=True, timeout=5)
            return dict(status="timeout")
    if code == 0:
        return dict(status="observed")
    if 40 <= code < 40 + len(spec["failures"]):
        return dict(status="mismatch", finding=spec["failures"][code - 40])
    return dict(status="unavailable")


def review(req, initial, original, image, seconds, spec):
    if not eligible(req):
        return req, None
    if fingerprint(initial) != spec["workspace"]:
        raise ValueError("unmatched public example")
    files = req["files"]
    if files.keys() != initial.keys() or any(
        files[k] != initial[k] for k in files if k not in original
    ):
        raise ValueError("locked public source changed")
    result = check(image, files, spec, seconds)
    result.update(snapshot=fingerprint(files), example=fingerprint(spec))
    if result["status"] != "mismatch":
        return req, result
    hint = (
        "Supplementary public example failed on the current edit. The expected behavior is as follows. "
        + result["finding"]
        + ". Compare this case with the original request. Correct a confirmed defect using the permitted worker operations, then rerun the requested public check. Report any uncertainty. The original example alone does not verify this case."
    )
    return dict(req, prompt=req["prompt"] + "\n\n" + hint), result
