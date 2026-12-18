"""Run on the PC build account. stdin contains validated substitutions, never commands."""

import base64
import fcntl
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time
from promotion.common import digest, fingerprint, files
from promotion.prepare import inventory, check_diff
from .propose import substitute, patch


def identity(root):
    return fingerprint(files(root))


def reconstruct(root, child, changes):
    shutil.copytree(root, child)
    for change in changes:
        substitute(child, change["component"], change["edit"])
    if changes:
        check_diff(inventory(root), inventory(child), campaign=True)
    return identity(child)


def sandbox(repo, source, cache):
    # No credentials, project history, model, operator files or network in the build.
    home = Path.home()
    cmd = [
        "bwrap",
        "--unshare-all",
        "--die-with-parent",
        "--new-session",
        "--clearenv",
        "--proc",
        "/proc",
        "--dev",
        "/dev",
        "--tmpfs",
        "/tmp",
    ]
    for d in [
        "/usr",
        "/etc/alternatives",
        "/etc/ld.so.cache",
        home / ".cargo/registry",
        home / ".cargo/bin",
        home / ".rustup",
    ]:
        cmd += ["--ro-bind", str(d), str(d)]
    for name in ["bin", "lib", "lib64", "sbin"]:
        cmd += ["--symlink", "usr/" + name, "/" + name]
    for k, v in dict(
        HOME=str(home),
        PATH=f"{home}/.cargo/bin:/usr/bin:/bin",
        CARGO_NET_OFFLINE="true",
        CARGO_INCREMENTAL="0",
        CARGO_PROFILE_TEST_DEBUG="0",
        CARGO_PROFILE_DEV_DEBUG="0",
        CARGO_BUILD_JOBS="3",
        LANG="C.UTF-8",
    ).items():
        cmd += ["--setenv", k, v]
    return cmd + [
        "--ro-bind",
        str(source),
        str(repo),
        "--bind",
        str(cache),
        str(repo / "target"),
        "--chdir",
        str(repo),
    ]


def compile_source(root, cache, logs, request):
    repo = Path(__file__).resolve().parents[2]
    started = time.monotonic()
    if identity(root) != request["root"] or len(request["changes"]) > 100:
        raise ValueError("wrong build root")
    if cache.is_relative_to(repo) or not cache.is_dir():
        raise ValueError("unsafe target")
    if shutil.disk_usage(cache).free < 1024**3:
        raise ValueError("build storage reserve")
    logs.mkdir(exist_ok=True, parents=True)
    with (
        (logs / "build.lock").open("a") as lock,
        tempfile.TemporaryDirectory(dir=logs) as tmp,
    ):
        fcntl.flock(lock, fcntl.LOCK_EX)
        src = Path(tmp) / "src"
        if reconstruct(root, src, request["changes"]) != request["source"]:
            raise ValueError("source identity mismatch")
        (src / "target").mkdir(exist_ok=True)
        if request["changes"] and fingerprint(patch(root, src)) != request["patch"]:
            raise ValueError("unexpected patch")
        for p in (src / "crates").glob("codebox-rig-adapter/src/cli_driver.rs"):
            p.touch()
        cmd = sandbox(repo, src, cache)
        log = logs / (request["source"] + "-" + str(time.time_ns()) + ".log")
        with log.open("xb") as stream:
            for args in [
                [
                    "cargo",
                    "build",
                    "--release",
                    "--locked",
                    "--offline",
                    "-p",
                    "codebox-cli",
                    "--bin",
                    "codebox-rig",
                ],
                ["cargo", "xtask", "check-boundaries"],
                ["cargo", "test", "--workspace", "--locked", "--offline"],
            ]:
                rc = subprocess.run(
                    cmd + args,
                    stdin=subprocess.DEVNULL,
                    stdout=stream,
                    stderr=stream,
                    timeout=1800,
                ).returncode
                if rc:
                    return dict(error="build or test failed", log=digest(log))
        binary = cache / "release/codebox-rig"
        if identity(root) != request["root"] or identity(src) != request["source"]:
            raise ValueError("source drift")
        return dict(
            source=request["source"],
            sha256=digest(binary),
            log=digest(log),
            seconds=time.monotonic() - started,
            body=base64.b64encode(binary.read_bytes()).decode(),
        )


if __name__ == "__main__":
    root, cache, logs = map(lambda x: Path(x).resolve(), sys.argv[1:])
    print(json.dumps(compile_source(root, cache, logs, json.load(sys.stdin))))
