"""Rebuild a reviewed release delta without writing Cargo output to the installed target."""

import argparse
from pathlib import Path
import shutil
import subprocess
import tempfile
import tarfile
from .common import digest, files, fingerprint, write

SOURCE = (
    "Cargo.toml",
    "Cargo.lock",
    ".cargo",
    "rust-toolchain.toml",
    "crates",
    "xtask",
)
UNIT = "crates/codebox-cxx/src/native_cxx.rs"


def inventory(root):
    result = {}
    for name in SOURCE:
        p = root / name
        if p.is_symlink():
            raise ValueError("unexpected link in source")
        if p.is_dir():
            result.update({name + "/" + k: v for k, v in files(p).items()})
        else:
            result[name] = digest(p)
    return result


def check_diff(before, after, campaign=False):
    changed = sorted(
        k for k in before.keys() | after.keys() if before.get(k) != after.get(k)
    )
    if campaign:
        allowed = (
            "crates/codebox-cli/src/",
            "crates/codebox-rig-adapter/src/",
            "crates/codebox-runtime/src/",
        )
        if not changed or any(
            k not in before
            or k not in after
            or not k.startswith(allowed)
            or not k.endswith(".rs")
            for k in changed
        ):
            raise ValueError("campaign expects tracked harness Rust source edits")
        return changed
    if changed != [UNIT]:
        raise ValueError("not a single native syntax delta")
    return changed


def compile_pair(repo, patch, dest, scratch, campaign=False):
    source = inventory(repo)
    live = repo / "target/release/codebox-rig"
    baseline = digest(live)
    dest.mkdir(mode=0o700, parents=True)
    if dest.is_relative_to(repo):
        raise ValueError("build outside the checkout")
    roots = {}
    for name in ("incumbent", "candidate"):
        path = scratch / name
        path.mkdir()
        for part in SOURCE:
            original = repo / part
            if original.is_dir():
                shutil.copytree(original, path / part)
            else:
                shutil.copy2(original, path / part)
        (path / "target").mkdir()
        roots[name] = path
    shutil.copyfile(patch, dest / "change.patch")
    subprocess.run(
        ["git", "apply", "--whitespace=error", "--reverse", str(dest / "change.patch")],
        cwd=roots["incumbent"],
        check=True,
    )
    before, after = [inventory(p) for p in roots.values()]
    changed = check_diff(before, after, campaign)
    if after != source:
        raise ValueError("checkout drift")
    cache = scratch / "cache"
    cache.mkdir()
    shutil.copytree(
        repo / "target/release", cache / "release", copy_function=shutil.copy2
    )
    identities = {}
    for arm, path in roots.items():
        for file in changed:
            (path / file).touch()
        cmd = [
            "bwrap",
            "--ro-bind",
            "/",
            "/",
            "--dev",
            "/dev",
            "--proc",
            "/proc",
            "--unshare-net",
            "--ro-bind",
            str(path),
            str(repo),
            "--bind",
            str(cache),
            str(repo / "target"),
            "--tmpfs",
            "/tmp",
            "--chdir",
            str(repo),
            "cargo",
            "build",
            "-p",
            "codebox-cli",
            "--bin",
            "codebox-rig",
            "--release",
            "--locked",
            "--offline",
            "-j",
            "4",
        ]
        with (dest / f"{arm}.log").open("xb") as log:
            subprocess.run(cmd, check=True, timeout=1200, stdout=log, stderr=log)
        binary = cache / "release/codebox-rig"
        identities[arm] = digest(binary)
        if arm == "incumbent" and identities[arm] != baseline:
            raise ValueError("could not reproduce installed release exactly")
        if arm == "candidate":
            if identities[arm] == baseline:
                raise ValueError("unchanged release")
            shutil.copy2(binary, dest / "codebox-rig")
            if digest(dest / "codebox-rig") != identities[arm]:
                raise ValueError("candidate drift")
    if inventory(repo) != source or digest(live) != baseline:
        raise ValueError("build inputs changed")
    with tarfile.open(dest / "source.tar.gz", "x:gz") as archive:
        for part in SOURCE:
            archive.add(roots["candidate"] / part, arcname=part)
    write(
        dest / "manifest.json",
        dict(
            source=fingerprint(after),
            base_source=fingerprint(before),
            unit_before=before[UNIT],
            unit_after=after[UNIT],
            revision=subprocess.check_output(
                ["git", "rev-parse", "HEAD"], cwd=repo, text=True
            ).strip(),
            rustc=subprocess.check_output(["rustc", "-V"], text=True).strip(),
            patch=digest(dest / "change.patch"),
            bundle=digest(dest / "source.tar.gz"),
            **identities,
        ),
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("patch", type=Path)
    parser.add_argument("dest", type=Path)
    parser.add_argument("--scratch", type=Path, default=Path("/tmp"))
    parser.add_argument("--campaign", action="store_true")
    args = parser.parse_args()
    repo = Path(__file__).resolve().parents[2]
    with tempfile.TemporaryDirectory(dir=args.scratch) as tmp:
        compile_pair(
            repo, args.patch.resolve(), args.dest.resolve(), Path(tmp), args.campaign
        )
