"""Verify the exact current build inputs without contaminating Rust task-pack tests."""

from pathlib import Path
import os
import subprocess
import sys
from .prepare import inventory
from .common import read, write, fingerprint, digest

COMMANDS = {
    "rust": ["cargo", "test", "--workspace", "--locked", "--offline"],
    "boundaries": ["cargo", "xtask", "check-boundaries"],
    "libraries": [
        "cargo",
        "clippy",
        "-p",
        "codebox-guardrails",
        "-p",
        "codebox-runtime",
        "-p",
        "codebox-cxx",
        "-p",
        "codebox-rig-adapter",
        "--all-targets",
        "--offline",
        "--locked",
    ],
    "cli": [
        "cargo",
        "clippy",
        "-p",
        "codebox-cli",
        "--all-targets",
        "--offline",
        "--locked",
    ],
    "python": ["python3", "-m", "pytest", "-q", "tests"],
}


def run(build, target):
    repo = Path(__file__).resolve().parents[2]
    manifest = read(build / "manifest.json")
    if fingerprint(inventory(repo)) != manifest["source"]:
        raise ValueError("source changed since build")
    if not target.is_absolute() or target.is_relative_to(repo):
        raise ValueError("use a separate absolute verification directory")
    logs = build / "checks"
    logs.mkdir()
    results = {}
    for label, cmd in COMMANDS.items():
        env = os.environ.copy()
        cwd = repo
        if label == "python":
            cwd = repo / "eval-train"
            for key in (
                "CARGO_TARGET_DIR",
                "CARGO_PROFILE_TEST_DEBUG",
                "CARGO_PROFILE_DEV_DEBUG",
                "CARGO_INCREMENTAL",
                "CARGO_BUILD_JOBS",
            ):
                env.pop(key, None)
        else:
            env.update(
                CARGO_TARGET_DIR=str(target),
                CARGO_PROFILE_TEST_DEBUG="0",
                CARGO_PROFILE_DEV_DEBUG="0",
                CARGO_INCREMENTAL="0",
                CARGO_BUILD_JOBS="3",
            )
        log = logs / (label + ".log")
        with log.open("xb") as stream:
            status = subprocess.run(
                cmd,
                cwd=cwd,
                env=env,
                stdout=stream,
                stderr=subprocess.STDOUT,
                timeout=1800,
            ).returncode
        results[label] = dict(command=cmd, exit=status, log=digest(log))
        print(label, status, flush=True)
    if fingerprint(inventory(repo)) != manifest["source"]:
        raise ValueError("source drift during checks")
    write(build / "verification.json", results)
    if any(row["exit"] for row in results.values()):
        raise ValueError("repository check failed")


if __name__ == "__main__":
    run(Path(sys.argv[1]).resolve(), Path(sys.argv[2]))
