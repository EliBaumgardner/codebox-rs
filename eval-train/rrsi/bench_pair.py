"""A versioned operator points to exactly one controller. No live installation here."""

import hashlib
import json
import os
import subprocess
import uuid


def manifest(root, names):
    records = {}
    for name in sorted(names):
        file = root / name
        if not file.resolve().is_relative_to(root.resolve()) or file.is_symlink():
            raise ValueError("unexpected operator path")
        records[name] = hashlib.sha256(file.read_bytes()).hexdigest()
    return records


def audit(root, controller, host, remote):
    if (root / "controller-path").read_text().strip() != str(controller):
        raise ValueError("controller changed")
    expected = json.loads((root / "shadow-manifest.json").read_text())
    if not expected or manifest(root, expected) != expected:
        raise ValueError("operator drift")
    script = (
        "from rrsi.bench_pair import manifest; import sys,json; from pathlib import Path; "
        "print(json.dumps(manifest(Path.cwd(), json.load(sys.stdin))))"
    )
    actual = json.loads(
        subprocess.check_output(
            remote(host, "evaluator", controller, ["-B", "-c", script]),
            input=json.dumps(list(expected)).encode(),
        )
    )
    if actual != expected:
        raise ValueError("evaluator drift")


def rehearse(folder, previous, staged, probe):
    """Switch only a disposable shadow pointer. Always restore it, including on failed probes."""
    pointer = folder / "shadow"
    pointer.symlink_to(previous, target_is_directory=True)

    def switch(target):
        tmp = folder / uuid.uuid4().hex
        tmp.symlink_to(target, target_is_directory=True)
        os.replace(tmp, pointer)

    before = probe(pointer)
    try:
        switch(staged)
        result = probe(pointer)
        if before != result:
            raise ValueError("decision history or charge drift")
    finally:
        switch(previous)
        if probe(pointer) != before:
            raise ValueError("rollback replay drift")
    return result
