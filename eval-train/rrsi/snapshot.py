"""Freeze the working harness, including uncommitted changes, without exporting study data."""

import base64
from pathlib import Path
import shutil
import subprocess
from promotion import prepare
from promotion.common import digest, write
from . import build


def capture(repo, dest):
    selected = (*prepare.SOURCE, "scripts/bridge-nudge.sh", "eval-train/turn_profiles")
    dest.mkdir(mode=0o700)
    for name in selected:
        source = repo / name
        target = dest / name
        target.parent.mkdir(exist_ok=True, parents=True)
        if source.is_dir():
            shutil.copytree(source, target, symlinks=True)
        else:
            shutil.copyfile(source, target, follow_symlinks=False)
    if prepare.inventory(repo) != prepare.inventory(dest):
        raise ValueError("capture drift")
    return build.identity(dest)


def freeze(out, target, *, historical=False):
    repo = Path(__file__).resolve().parents[2]
    if out.is_relative_to(repo) or target.is_relative_to(repo):
        raise ValueError("isolate build and output")
    live = repo / "target/release/codebox-rig"
    installed = digest(live)
    out.mkdir(mode=0o700, parents=True)
    target.mkdir(mode=0o700, parents=True, exist_ok=True)
    root = out / "root"
    capture(repo, root)
    jobs = [("H0", root)]
    if historical:
        probe = out / "probe"
        shutil.copytree(root, probe)
        patch = repo / "eval-train/results/rrsi-state-cue.patch"
        subprocess.run(
            ["git", "apply", "--whitespace=error", str(patch)], cwd=probe, check=True
        )
        prepare.check_diff(
            prepare.inventory(root), prepare.inventory(probe), campaign=True
        )
        jobs.append(("probe.bin", probe))
    jobs.append(("rebuild", root))
    toolchain = subprocess.check_output(["rustc", "-vV"], text=True)
    results = {}
    for key, source in jobs:
        sha = build.identity(source)
        result = build.compile_source(
            source, target, out / "logs", dict(root=sha, source=sha, changes=[])
        )
        if result.get("error"):
            raise ValueError(result)
        if key != "rebuild":
            file = out / key
            file.write_bytes(base64.b64decode(result["body"], validate=True))
            file.chmod(0o555)
            if digest(file) != result["sha256"]:
                raise ValueError("binary drift")
            if b"--deduplicate-reads" not in subprocess.check_output([file, "--help"]):
                raise ValueError("missing deduplication")
        del result["body"]
        results[key] = result
    if (
        installed != digest(live)
        or results["H0"]["sha256"] != results["rebuild"]["sha256"]
        or (historical and results["H0"]["sha256"] == results["probe.bin"]["sha256"])
        or any(
            result["source"] != build.identity(root)
            for name, result in results.items()
            if name != "probe.bin"
        )
        or subprocess.check_output(["rustc", "-vV"], text=True) != toolchain
    ):
        raise ValueError("reproduction or installation mismatch")
    record = dict(
        builds=results,
        installed=installed,
        patch=digest(patch) if historical else None,
        deduplicate_reads=True,
        version=1 if historical else 2,
        toolchain=toolchain,
        restart_reads=False,
    )
    write(out / "snapshot.json", record)
    return record
