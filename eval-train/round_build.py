"""Builder side of one diagnostic. Builds run offline in the normal isolated sandbox."""

import base64
from pathlib import Path
import subprocess
import sys
from promotion.common import digest, read, write
from rrsi import build


def compile_one(root, cache, dest, label, spec):
    out = dest / label
    out.mkdir(mode=0o700)
    write(out / "reservation.json", spec)
    result = build.compile_source(root, cache, dest / "logs", spec)
    if "error" in result:
        write(out / "error.json", result)
        raise ValueError(result)
    data = base64.b64decode(result.pop("body"), validate=True)
    binary = out / "rig"
    binary.write_bytes(data)
    binary.chmod(0o555)
    if digest(binary) != result["sha256"] or result["source"] != spec["source"]:
        raise ValueError("invalid build result")
    write(out / "build.json", result)
    return result


def main(base, cache, mode):
    root = base / "current"
    sha = build.identity(root)
    if mode == "root":
        spec = dict(source=sha, root=sha, changes=[])
        rust = subprocess.check_output(["rustc", "-vV"], text=True)
        a = compile_one(root, cache, base, "H0", spec)
        b = compile_one(root, cache, base, "copy", spec)
        if (
            a["sha256"] != b["sha256"]
            or rust != subprocess.check_output(["rustc", "-vV"], text=True)
            or b"--deduplicate-reads"
            not in subprocess.check_output([base / "H0/rig", "--help"])
        ):
            raise ValueError("root reproduction failed")
        write(base / "builds.json", dict(source=sha, toolchain=rust, H0=a, copy=b))
        print(sha, a["sha256"])
    elif mode == "child":
        from round_idea import checked_spec

        spec = read(base / "request.json")
        if spec != checked_spec(root, spec["changes"][0]["edit"]):
            raise ValueError("unapproved change")
        result = compile_one(root, cache, base, "child", spec)
        print(result["sha256"])
    else:
        raise ValueError(mode)


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve(), sys.argv[3])
