"""Run the fixed exposed development pairs once, preserving reservations on failure."""

from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import subprocess
import sys
import time

from gate_notice import TASKS

PANEL = "/home/evaluator/runs/luna-paired.bNyMYdB6/study"


def parse_result(lines, code):
    if code == 1 and lines[-1] == "repair did not pass":
        lines = lines[:-1]
    row = json.loads(lines[-1])
    if (
        row["grade"] not in ("pass", "fail", "missing_edit")
        or code != int(row["grade"] != "pass")
        or not lines[0].endswith(row["plan"])
    ):
        raise ValueError("inconsistent production result")
    return row


def run(root, logs):
    logs.mkdir(exist_ok=True)
    start = time.monotonic() - max(0, time.time() - logs.stat().st_birthtime)
    spent = 0

    def assignment(task, arm):
        path = logs / (task + "-" + arm)
        if path.exists():
            from drive_rrsi import remote

            lines = path.read_text().splitlines()
            row = parse_result(lines, int(lines[-1] == "repair did not pass"))
            actual = json.loads(
                subprocess.check_output(
                    remote(
                        "eli@llm-server",
                        "evaluator",
                        root / arm,
                        [
                            "-m",
                            "luna.production",
                            "audit",
                            root / "pairs" / path.name,
                            row["plan"],
                        ],
                    )
                )
            )["progress"]
            if (
                actual != row
                or row["search"]
                or row["release"]["sequence"] != 1
                or not 0 < row["tokens"] <= 200000
            ):
                raise ValueError("drift in completed assignment")
            return row
        with path.open("x") as f:
            result = subprocess.run(
                [
                    sys.executable,
                    "drive_luna_production.py",
                    root / arm,
                    PANEL,
                    task,
                    root / "pairs" / (task + "-" + arm),
                ],
                cwd=arm,
                stdout=f,
                stderr=subprocess.STDOUT,
            )
        lines = (logs / (task + "-" + arm)).read_text().splitlines()
        row = parse_result(lines, result.returncode)
        if (
            row["grade"] not in ("pass", "fail", "missing_edit")
            or result.returncode != int(row["grade"] != "pass")
            or row["search"]
            or row["release"]["sequence"] != 1
            or not 0 < row["tokens"] <= 200000
        ):
            raise ValueError("incomplete assignment")
        print(task, arm, row["grade"], row["handoff"], row["tokens"], flush=True)
        return row

    arms = ("current", "notice")
    with ThreadPoolExecutor(max_workers=2) as pool:
        for batch in (("frame_clock",), TASKS[:2], TASKS[2:4], TASKS[4:]):
            for stage in (0, 1):
                if (
                    spent + len(batch) * 200000 > 2800000
                    or time.monotonic() - start > 45 * 60 - 240
                ):
                    raise ValueError("no remaining reservation")
                tasks = [
                    pool.submit(assignment, t, arms[(stage + i) % 2])
                    for i, t in enumerate(batch)
                ]
                for future in tasks:
                    row = future.result()
                    if batch == ("frame_clock",) and not row["edits"]:
                        raise ValueError("missing delivery")
                    spent += row["tokens"]
    print("Total", spent)


if __name__ == "__main__":
    run(Path(sys.argv[1]), Path(sys.argv[2]))
