"""Qualify the small diagnostic subset without changing the canonical 48-family panel."""

from concurrent.futures import ThreadPoolExecutor
from itertools import permutations
from pathlib import Path
import random
import sys
from build_luna_panel import build
from eval_suite import campaign as c, workers
from luna import protocol, controller

SEED = 20261216
ARMS = {"local": ("control", "shared"), "luna": ("control", "shared", "order")}


def select(tasks, seed):
    rng = random.Random(seed)
    chosen = []
    for area in protocol.AREAS:
        pool = sorted((t for t in tasks if t["area"] == area), key=lambda t: t["id"])
        rng.shuffle(pool)
        chosen.append(pool[0])
    if len({x["family"] for x in chosen}) != 6:
        raise ValueError("overlapping families")
    return chosen


def schedule(tasks, seed, track):
    rng = random.Random(seed)
    orders = list(permutations(ARMS[track]))
    rng.shuffle(orders)
    seq = [("probe", a) for a in (ARMS[track] if track == "luna" else ("control",))]
    for i, t in enumerate(tasks):
        order = orders[i] if track == "luna" else rng.choice(orders)
        seq.extend((t["id"], a) for a in order)
    return [dict(task=t, arm=a, key=f"{t}.{a}") for t, a in seq]


def probe(root):
    folder = root.resolve()
    workspace = folder / "workspace"
    workspace.mkdir(parents=True)
    (folder / "hidden").mkdir()
    (workspace / "answer.hpp").write_text("int twice(int n) { return n; }\n")
    (workspace / "example.cpp").write_text(
        '#include "answer.hpp"\nint main(){return twice(3)!=6;}\n'
    )
    (workspace / "check.sh").write_text(
        'd=$(mktemp -d) && g++ -std=c++20 example.cpp -o "$d/check" && "$d/check"\n'
    )
    (folder / "hidden" / "probe.cpp").write_text(
        '#include "answer.hpp"\nint main(){return twice(-4)!=-8;}\n'
    )
    return dict(
        id="probe",
        folder=str(folder),
        editable=["answer.hpp"],
        prompt="Fix twice(int n) to return twice n. Preserve its signature. Assume the product fits int. Run the visible example with sh check.sh if tools are available.",
        test_command="sh check.sh && g++ -std=c++20 probe.cpp -o /tmp/probe && /tmp/probe",
        forbidden_modified_paths=["example.cpp", "check.sh"],
        sha256=c.fingerprint(workers.files(folder)),
    )


def prepare(out, binary, image):
    out.mkdir()
    build(out / "panel")
    p = protocol.freeze(out / "panel", binary, image, SEED, 2)
    protocol.check_frozen(p)
    c.write(out / "full.json", p)
    selected = select(p["tasks"], SEED)
    ctrl = out / "controls"
    ctrl.mkdir()
    with ThreadPoolExecutor(2) as pool:
        checked = list(pool.map(lambda t: controller._control(p, t, ctrl), selected))
    protocol.check_frozen(p)
    c.write(
        out / "ready.json",
        dict(
            full=c.fingerprint(p),
            selected=checked,
            controls=c.fingerprint(workers.files(ctrl)),
            probe=probe(out / "probe"),
        ),
    )
    print(checked)


if __name__ == "__main__":
    prepare(Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3])
