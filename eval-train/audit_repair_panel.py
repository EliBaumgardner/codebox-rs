"""Challenge the four generated development fixtures using trusted pinned variants only."""

import argparse
from pathlib import Path
import shutil
import tempfile

from eval_suite import campaign, workers


def variants(name):
    if name == "repair_timing":
        return [
            (
                "alternative",
                "solution",
                "Model/ArrowInfo.h",
                "std::clamp<double>(info.durationOverride, 0.0, NodeInfo::maximumDurationMs)",
                "std::min(NodeInfo::maximumDurationMs, double(std::max(0, info.durationOverride)))",
            ),
            (
                "partial",
                "solution",
                "Model/GraphSnapshot.h",
                "double alternativeArrowDuration ",
                "int alternativeArrowDuration ",
            ),
        ]
    if name == "repair_trial":
        return [
            (
                "alternative",
                "workspace",
                "Traversal/ScriptRun.cpp",
                "if (progress == Progress::Faulted)",
                "if (progress == Progress::Faulted || trialWriteCount > trialWriteCapacity)",
            ),
            (
                "partial",
                "solution",
                "Traversal/ScriptRun.cpp",
                "write.slot == slot && write.nodeId == nodeId",
                "write.nodeId == nodeId",
            ),
        ]
    if name == "repair_format":
        return [
            (
                "alternative",
                "solution",
                "Script/ScriptTextFormat.cpp",
                "textLength = strnlen(text, limit);",
                "while (textLength < limit && text[textLength] != 0) { ++textLength; }",
            ),
            (
                "partial",
                "solution",
                "Script/ScriptTextFormat.cpp",
                "textLength = strnlen(text, limit);",
                "textLength = limit;",
            ),
        ]
    if name == "repair_selection":
        return [
            (
                "alternative",
                "solution",
                "Traversal/WeightedPick.cpp",
                "const int weight = std::max(probability, 0);",
                "int weight = probability; if (weight < 0) { weight = 0; }",
            ),
            (
                "partial",
                "solution",
                "Traversal/WeightedPick.cpp",
                "runningWeight += weight;",
                "runningWeight += probability;",
            ),
            (
                "early-cap",
                "solution",
                "Traversal/NodeStateTable.cpp",
                "if (count < std::numeric_limits<int>::max())",
                "if (count < std::numeric_limits<int>::max() - 1)",
            ),
        ]
    raise ValueError("unexpected task")


def populate(folder, tree, variant):
    label, start, source, old, new = variant
    shutil.copytree(folder / "workspace", tree)
    if start == "solution":
        shutil.copytree(folder / "solution", tree, dirs_exist_ok=True)
    file = tree / "Source/Core" / source
    original = file.read_text()
    if old not in original:
        raise ValueError(f"unexpected fixture in {source}")
    changed = original.replace(old, new)
    if label == "alternative" and start == "workspace":
        insertion = "    if (trialWriteCount < trialWriteCapacity) {"
        if changed.count(insertion) != 1:
            raise ValueError("unexpected trial capacity branch")
        changed = changed.replace(
            insertion,
            "    if (trialWriteCount == trialWriteCapacity) { ++trialWriteCount; return; }\n"
            + insertion,
        )
    file.write_text(changed)


def challenge(task, evidence, variant):
    folder = Path(task["folder"])
    label = variant[0]
    before = workers.files(folder / "workspace")
    checks = [*task.get("checkpoints", []), task["test_command"]]
    with tempfile.TemporaryDirectory() as tmp:
        tree = Path(tmp) / "variant"
        populate(folder, tree, variant)
        for index, command in enumerate(checks):
            output = evidence / f"{label}-{index}"
            output.mkdir()
            status, _ = workers.verify({}, dict(task, test_command=command), tree, before, output)
            correct = label == "alternative" or (label == "early-cap" and index == 0)
            expected = "fail"
            if correct:
                expected = "pass"
            log = (output / "verifier.log").read_text()
            if status != expected or (not correct and "assert" not in log.lower()):
                raise ValueError(f"unexpected {status} in {output}: {log[-500:]}")
            yield status


def audit(panel, out):
    out.mkdir(parents=True, exist_ok=False)
    report = {}
    for mode in ["single", "session"]:
        specs = campaign.read(panel / (mode + ".json"))
        for task in campaign.load_tasks(panel, specs):
            name = task["id"]
            evidence = out / name
            evidence.mkdir()
            workers.qualify({}, task, evidence)
            base = (evidence / "base.log").read_text().lower()
            if not any(reason in base for reason in ("assert", "bus error", "segmentation fault")):
                raise ValueError(f"inspect base failure for {name}")
            results = {v[0]: list(challenge(task, evidence, v)) for v in variants(name)}
            report[name] = dict(
                sha256=task["sha256"], family=task["family"], mode=mode, variants=results
            )
    expected = {"repair_selection", "repair_format", "repair_trial", "repair_timing"}
    if set(report) != expected:
        raise ValueError("incomplete fixture panel")
    campaign.write(out / "audit.json", report)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("panel", type=Path)
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    audit(args.panel, args.out)
