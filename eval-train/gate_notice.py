"""Make an isolated initial-instruction variant without changing the default adapter."""

import json
from pathlib import Path
import shutil
import sys

NOTICE = (
    "On changed C++ lines, use if and else instead of ternary expressions and add no code comments. "
    "Preserve unrelated existing code and comments. "
)
TASKS = (
    "mapping_history",
    "response_args",
    "live_rule",
    "chunk_codec",
    "arrow_fade",
    "preview_pause",
)


def variant(source):
    marker = '    elif state["changed"]:\n'
    if source.count(marker) != 1 or NOTICE in source:
        raise ValueError("unexpected state-aware instructions")
    return source.replace(
        marker, "        instruction += " + json.dumps(NOTICE) + "\n" + marker
    )


def prepare(base, out):
    if out.resolve().is_relative_to(base.resolve()):
        raise ValueError("use a separate controller")
    path = Path("paired/delivery.py")
    modified = variant((base / path).read_text())
    shutil.copytree(
        base, out, ignore=shutil.ignore_patterns("__pycache__", ".pytest_cache")
    )
    (out / path).write_text(modified)


def findings(events):
    """Only count worker feedback attached to the first edit request."""
    for row in events:
        calls = row.get("tool_calls", [])
        if any(t["name"] in ("write_file", "edit_file") for t in calls):
            return sorted(
                {
                    s
                    for obs in row.get("observations", [])
                    for s in (
                        "Never use ternary operators",
                        "This project uses no code comments",
                    )
                    if "[VIOLATION] " + s in obs["content"]
                }
            )
    return None


if __name__ == "__main__":
    prepare(Path(sys.argv[1]), Path(sys.argv[2]))
