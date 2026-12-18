"""Additional checks of exposed callback lifetime and any explicitly stopped snapshot."""

from pathlib import Path
import sys
import tempfile
from eval_suite import workers
from luna import contract_review
from promotion.common import read, write, fingerprint, digest
import review_recovery as rr
from recovery_receipts import verify


def lifetime_spec(task):
    initial, _ = rr.public_example(task)
    return dict(
        workspace=fingerprint(initial),
        source=(rr.EXAMPLES / "self_release.cpp").read_text(),
        failures=[
            "Removing the last lease prevents later callbacks",
            "A callback keeps its captured state alive until it returns even after releasing its own lease",
            "The last subscription detaches the display once",
        ],
    )


def read_public(root):
    return {k: (root / k).read_text() for k in workers.files(root)}


def grade_snapshot(plan, task, public, folder):
    original, _ = rr.public_example(task)
    if set(public) != set(original) or any(
        public[k] != original[k] for k in original if k not in task["editable"]
    ):
        raise ValueError("unexpected workspace")
    with tempfile.TemporaryDirectory() as scratch:
        candidate = Path(scratch)
        for k, v in public.items():
            if Path(k).name != k:
                raise ValueError("flat fixture only")
            (candidate / k).write_text(v)
        return [
            workers.grade(plan, task, candidate, folder / f"snapshot-{i}.log") for i in range(2)
        ]


def main(root, study, lock, out):
    manifest = read(study / "locked.json")
    report, _ = verify(root, study, lock, study / "untouched")
    if report["remaining"]:
        raise ValueError("incomplete comparison")
    plan, tasks = rr.settings(root, manifest["proof"]["cli"])
    out.mkdir()
    task = tasks["frame_clock"]
    base = Path(task["folder"])
    original, spec = rr.public_example(task)
    extra = lifetime_spec(task)
    write(
        out / "plan.json",
        dict(
            diagnostic=lock,
            script=digest(Path(__file__)),
            additional=fingerprint(extra),
            exploratory=True,
            prediction="The direct callback invocation could release its captured owner before returning. Do not revise historical scores.",
        ),
    )
    controls = {"starter": original, "reference": {**original, **read_public(base / "solution")}}
    holds = []
    for row in report["rows"]:
        key = row["case"] + "-" + row["arm"]
        folder = next(
            p / key for p in [study / "matched", study / "untouched"] if (p / key).is_dir()
        )
        if row["status"] == "invalid":
            saved = read(folder / f"request-{row['calls'] + 1}.json")["files"]
            dest = out / key
            dest.mkdir()
            case = tasks[row["case"].split(".")[0]]
            _, probe = rr.public_example(case)
            holds.append(
                dict(
                    key=key,
                    snapshot=fingerprint(saved),
                    grades=grade_snapshot(plan, case, saved, dest),
                    public=contract_review.check(plan["image"], saved, probe),
                    counted_as_delivery=False,
                )
            )
        elif key.startswith("frame_clock."):
            controls[key] = read_public(folder / "submission")
    callbacks = {}
    for key, files in controls.items():
        callbacks[key] = dict(
            original=contract_review.check(plan["image"], files, spec),
            self_release=[contract_review.check(plan["image"], files, extra) for _ in range(2)],
        )
    if any(a["status"] != "observed" for a in callbacks["reference"]["self_release"]):
        raise ValueError("invalid control")
    if any(a["status"] != "mismatch" for a in callbacks["starter"]["self_release"]):
        raise ValueError("insensitive control")
    write(out / "checks.json", dict(callbacks=callbacks, holds=holds))
    print(callbacks, holds)


if __name__ == "__main__":
    main(Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3], Path(sys.argv[4]))
