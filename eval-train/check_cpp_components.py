"""Qualify generated C++ components with a pinned local Docker worker before inference."""

import argparse
import shutil
import tempfile
from pathlib import Path
from eval_suite import campaign, workers


def check(root, image, evidence):
    root = root.resolve(strict=True)
    evidence.mkdir(mode=0o700, parents=True, exist_ok=False)
    specs = [
        dict(family=path.name, folder="tasks/" + path.name)
        for path in sorted((root / "tasks").iterdir())
    ]
    tasks = campaign.load_tasks(root, specs)
    config = dict(image=image)
    for task in tasks:
        name = task["id"]
        destination = evidence / name
        destination.mkdir()
        workers.qualify(config, task, destination)
        for edit, expected in (("bad", "fail"), ("alt", "pass")):
            with tempfile.TemporaryDirectory() as tmp:
                tree = Path(tmp) / "project"
                shutil.copytree(Path(task["folder"]) / "workspace", tree)
                original = workers.files(tree)
                shutil.copytree(
                    root / "controls" / name / edit, tree, dirs_exist_ok=True
                )
                (destination / edit).mkdir()
                status, _ = workers.verify(
                    config, task, tree, original, destination / edit
                )
                if status != expected:
                    raise ValueError(f"{name} {edit} expected {expected}, got {status}")
                if edit == "bad":
                    visible = workers.grade(
                        config,
                        dict(task, test_command="sh check.sh"),
                        tree,
                        destination / "public.log",
                    )
                    if visible != "pass":
                        raise ValueError(
                            f"{name} public check must accept the incomplete repair"
                        )
        print(name, task["sha256"], flush=True)
    campaign.write(
        evidence / "tasks.json",
        [dict(folder=t["folder"], family=t["family"]) for t in tasks],
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("image")
    parser.add_argument("evidence", type=Path)
    args = parser.parse_args()
    if not args.image.startswith("sha256:"):
        parser.error("supply the pinned worker image ID")
    check(args.root, args.image, args.evidence)
