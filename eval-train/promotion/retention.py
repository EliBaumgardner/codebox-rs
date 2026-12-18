"""Check the untouched public development repairs for deterministic gate regressions."""

import shutil
from pathlib import Path
import sys
from .common import files, fingerprint, gate_result, canonical, write, read
from .qualify import batch, SYNTAX


def test_set(source, destination, image):
    destination.mkdir(mode=0o700)
    data = destination / "cases"
    data.mkdir()
    specs = read(source / "tasks.json")
    if len({s["id"] for s in specs}) != 48 or len(specs) != 48:
        raise ValueError("incomplete or duplicated retention cases")
    for spec in specs:
        origin = source / "tasks" / spec["id"]
        here = data / spec["id"]
        if here.parent != data or here.name != spec["id"]:
            raise ValueError("unsafe case name")
        files(origin)
        shutil.copytree(origin / "workspace", here)
        shutil.copytree(origin / "solution", here, dirs_exist_ok=True)
        if not any(p.suffix in (".hpp", ".cpp") for p in here.iterdir()):
            raise ValueError("no source files")
    inputs = Path("inputs")
    frozen = files(inputs)
    before = files(data)
    outputs = {}
    for arm in ("incumbent", "candidate"):
        outputs[arm] = batch(image, inputs, data, inputs / arm)
        write(destination / f"{arm}.json", outputs[arm])
    if files(inputs) != frozen or before != files(data):
        raise ValueError("retention input drift")
    result = summarize(set(p.name for p in data.iterdir()), outputs)
    result.update(
        panel=fingerprint(before),
        artifacts=frozen,
        outputs=fingerprint(outputs),
        image=image,
    )
    write(destination / "retention.json", result)
    return result


def summarize(names, outputs):
    differences = []
    for key in ("incumbent", "candidate"):
        if set(outputs[key]) != names:
            raise ValueError("missing retention result")
    for name in sorted(names):
        old, new = (
            [gate_result(canonical(r["report"])) for r in outputs[arm][name]]
            for arm in ("incumbent", "candidate")
        )
        if any(len(v) != 3 or v.count(v[0]) != 3 for v in (old, new)):
            raise ValueError("inconsistent gate on " + name)
        if old != new:
            if (
                not new[0][SYNTAX]
                or old[0][SYNTAX]
                or any(old[0][k] != new[0][k] for k in new[0] if k != SYNTAX)
            ):
                raise ValueError("gate regression on " + name)
            differences.append(name)
    return dict(cases=len(names), changes=differences)


if __name__ == "__main__":
    result = test_set(Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3])
    print(result["cases"], result["changes"])
