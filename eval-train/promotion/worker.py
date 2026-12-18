"""Run inside a read-only, offline worker. Emits observations only."""

import json
from pathlib import Path
import subprocess
import sys
import time


def run(cmd):
    return subprocess.run(cmd, timeout=15, text=True, capture_output=True)


def main(mode):
    if mode == "expand":
        lines = []
        for cc in ("g++", "clang++"):
            proc = run(
                [
                    cc,
                    "-std=c++20",
                    "-E",
                    "-P",
                    "-x",
                    "c++",
                    "-I/compiler",
                    "-I/ast",
                    "-I/common",
                    "/compiler/Luau/Compiler.h",
                ]
            )
            proc.check_returncode()
            (line,) = [
                s.strip()
                for s in proc.stdout.splitlines()
                if "raise(const Location&" in s
            ]
            lines.append(line)
        if lines[0] != lines[1]:
            raise ValueError("preprocessors disagree")
        print(json.dumps(lines[0]))
        return
    cases = sorted(Path("/cases").iterdir())
    output = {}
    for case in cases:
        if mode == "oracle":
            result = {}
            for cc in ("g++", "clang++"):
                cmd = [
                    cc,
                    "-std=c++20",
                    "-fsyntax-only",
                    "-x",
                    "c++",
                    "-I/compiler",
                    "-I/ast",
                    "-I/common",
                    "-I/original",
                    str(case / "sample.hpp"),
                ]
                proc = run(cmd)
                if proc.returncode not in (0, 1) or (
                    proc.returncode and "error:" not in proc.stderr
                ):
                    raise ValueError("unusable compiler result")
                if any(
                    x in proc.stderr
                    for x in (
                        "file not found",
                        "No such file",
                        "internal compiler error",
                        "PLEASE submit",
                    )
                ):
                    raise ValueError("broken compiler or missing dependency")
                result[cc] = proc.returncode == 0
        else:
            result = []
            for _ in range(3):
                start = time.monotonic()
                proc = run(
                    [
                        "/rig",
                        "--project-dir",
                        str(case),
                        "gates",
                        "--backend",
                        "native-cxx",
                    ]
                )
                proc.check_returncode()
                result.append(
                    dict(
                        seconds=time.monotonic() - start, report=json.loads(proc.stdout)
                    )
                )
        output[case.name] = result
    print(json.dumps(output))


if __name__ == "__main__":
    main(sys.argv[1])
