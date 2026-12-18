"""Content-addressed records shared by the evaluator and the installer."""

import hashlib
import json
import os
from pathlib import Path
import re
import tempfile


def digest(path: Path) -> str:
    if path.is_symlink() or not path.is_file():
        raise ValueError(f"expected an ordinary file: {path}")
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def canonical(data):
    return json.dumps(
        data, allow_nan=False, sort_keys=True, separators=(",", ":")
    ).encode()


def fingerprint(data):
    return hashlib.sha256(canonical(data)).hexdigest()


def valid_hash(s):
    if not isinstance(s, str) or not re.fullmatch("[0-9a-f]{64}", s):
        raise ValueError("invalid digest")
    return s


def read(path):
    return json.loads(path.read_bytes())


def sync_dir(path):
    fd = os.open(path, os.O_RDONLY | os.O_DIRECTORY)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


def write(path, data, *, replace=False):
    path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as f:
        tmp = Path(f.name)
        try:
            f.write(canonical(data) + b"\n")
            f.flush()
            os.fsync(f.fileno())
            if replace:
                os.replace(tmp, path)
            else:
                os.link(tmp, path)
            sync_dir(path.parent)
        finally:
            tmp.unlink(missing_ok=True)


def files(root):
    result = {}
    for p in sorted(root.rglob("*")):
        if p.is_symlink() or not (p.is_file() or p.is_dir()):
            raise ValueError("unsupported release input")
        if p.is_file():
            result[p.relative_to(root).as_posix()] = digest(p)
    return result


def gate_result(raw):
    result = json.loads(raw)
    checks = result["checks"]
    names = {"native-parse-syntax", "native-design-rules", "native-readability"}
    if len(checks) != len(names) or {c["name"] for c in checks} != names:
        raise ValueError("missing or duplicate C++ checks")
    for c in checks:
        if type(c["passed"]) is not bool or c["passed"] != (c["exit_code"] == 0):
            raise ValueError("bad check status")
    if result["passed"] is not all(c["passed"] for c in checks):
        raise ValueError("inconsistent gate verdict")
    return {c["name"]: c["passed"] for c in checks}


def summary(rows, required_gain):
    if not rows or len({r["id"] for r in rows}) != len(rows):
        raise ValueError("empty or duplicate cases")
    wins = 0
    for r in rows:
        if type(r["expected"]) is not bool or r["new"] is not r["expected"]:
            raise ValueError(f"wrong candidate result on {r['id']}")
        if type(r["old"]) is not bool or not r["other_checks_unchanged"]:
            raise ValueError("non-target behavior changed")
        if r["old"] != r["new"]:
            if not r["expected"]:
                raise ValueError("negative control drift")
            wins += 1
    if not any(r["expected"] for r in rows) or not any(not r["expected"] for r in rows):
        raise ValueError("need both valid and invalid controls")
    if wins < required_gain:
        raise ValueError("no demonstrated correction")
    return {
        "cases": len(rows),
        "corrections": wins,
        "rejected_invalid": sum(not r["expected"] for r in rows),
        "retained": len(rows) - wins,
        "details_sha256": fingerprint(rows),
    }
