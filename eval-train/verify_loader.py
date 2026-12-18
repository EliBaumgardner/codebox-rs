"""Qualify the supplemental loader check against the preserved developer fixture."""

from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import shutil
import sys
import tempfile

from eval_suite import campaign, workers
from luna import lifetime, report
from promotion.common import digest, fingerprint, read, write

EXPECTED = {
    "mixed_failure": "samples on failure",
    "two_pass_loader": "pass",
    "reference": "pass",
    "alternative": "pass",
    "copy": "pass",
    "cleared": "pass",
    "saved": "retained on replacement",
    "copied_bug": "retained on replacement",
    "delivered_bug": "retained after poll",
    "failed_bug": "retained after poll",
}
ORIGINAL = "a70ce0607a4e3eed085b67d9cde52399e80f0e503440514bf432612317008c75"


def one(text, before, after):
    if text.count(before) != 1:
        raise ValueError("control drift")
    return text.replace(before, after)


def control(text, name):
    if name == "copy":
        return one(text, "try_emplace(i, std::move(v))", "try_emplace(i, v)")
    if name == "copied_bug":
        return one(text, "rp->data[i] = std::move(*v);", "rp->data[i] = *v;")
    if name in ("cleared", "delivered_bug", "failed_bug"):
        text = one(text, "[w =", "[keep = std::make_shared<Samples>(), w =")
        ref = "batch->received.try_emplace(i, std::move(v));"
        if name == "failed_bug":
            text = one(
                text,
                "std::vector<Done> jobs;",
                "auto saved = std::make_shared<Samples>(); std::vector<Done> jobs;",
            )
            text = one(text, "keep = std::make_shared<Samples>()", "keep = saved")
            body = "if (!v && batch->received.count(0) && batch->received.at(0)) *keep = *batch->received.at(0);"
        elif name == "delivered_bug":
            body = "if (v && batch->total == 1) *keep = *v;"
        else:
            body = "if (v) { *keep = *v; keep->clear(); }"
        return one(text, ref, body + "\n                " + ref)
    return text


def qualify(runs):
    paired = runs / "luna-paired.bNyMYdB6"
    folder = paired / "panel/tasks/analysis_handoff"
    old = runs / "required-edit.PqzyTYtQ/v3/final/analysis_handoff"
    if read(old / "receipt.json") != ORIGINAL or report.evidence_hash(old) != ORIGINAL:
        raise ValueError("changed historical submission")
    plan = read(paired / "study/paired.json")
    (task,) = [t for t in plan["tasks"] if t["id"] == "analysis_handoff"]
    if (
        Path(task["folder"]) != folder
        or task["split"] != "evolve"
        or campaign.fingerprint(workers.files(folder)) != task["sha256"]
        or not plan["image"].startswith("sha256:")
    ):
        raise ValueError("fixture drift")

    archive = {}
    for name, block, receipt in [
        (
            "mixed_failure",
            1,
            "72abab6a6d4cdfc86e6861ac91769874e3bffdb333c8b7d89e37fb26e6f4cfc9",
        ),
        (
            "two_pass_loader",
            2,
            "f687806e905ad5e0b936884a5b47fd051cf7c45b05962c005e1904650dfc637d",
        ),
    ]:
        source = paired / f"study/trials/analysis_handoff.{block}.new"
        if (
            read(source / "receipt.json") != receipt
            or report.evidence_hash(source) != receipt
        ):
            raise ValueError("paired evidence drift")
        archive[name] = source / "submission"

    def check(name):
        patch = archive.get(name, folder / "solution")
        if name == "alternative":
            patch = paired / "panel/controls/analysis_handoff/alt"
        if name in ("saved", "copied_bug"):
            patch = old / "submission"
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            tree = root / "tree"
            shutil.copytree(folder / "workspace", tree)
            for file in task["editable"]:
                shutil.copyfile(patch / file, tree / file)
            src = tree / "deliver.cpp"
            src.write_text(control(src.read_text(), name))
            grades = [
                workers.grade(plan, task, tree, root / f"check-{i}.log")
                for i in range(2)
            ]
            observed = lifetime.audit(plan["image"], tree)
            return name, dict(
                original=grades,
                supplement=observed,
                submission=fingerprint(workers.files(tree)),
                expected=EXPECTED[name],
                ok=grades == ["pass", "pass"] and observed == EXPECTED[name],
            )

    with ThreadPoolExecutor(max_workers=3) as pool:
        rows = dict(pool.map(check, EXPECTED))
    return dict(
        checker=digest(Path(lifetime.__file__)),
        script=digest(Path(__file__)),
        task=task["sha256"],
        original=ORIGINAL,
        image=plan["image"],
        rows=rows,
        qualified=all(r["ok"] for r in rows.values()),
    )


if __name__ == "__main__":
    result = qualify(Path.home() / "runs")
    write(Path(sys.argv[1]), result)
    print(fingerprint(result), result["qualified"])
    if not result["qualified"]:
        raise SystemExit("loader controls failed")
