"""Additional local evidence, kept separate from frozen functional grades."""

from pathlib import Path
import tempfile

from eval_suite import workers
from luna import completion


# Original tests include a negative move of a group. A single moved node
# exposes initialization errors that the group's other extrema can mask.
SINGLE = r"""
#include "canvas.hpp"
#include <cstdio>
int main() {
    for (int dx : {-3, 0, 3}) for (int dy : {-5, 0, 5}) {
        if (!dx && !dy) continue;
        Canvas c;
        c.nodes[7] = {4, -2, {}, {}};
        auto damage = c.drag({7}, dx, dy);
        Rect expected{4 + std::min(0, dx), -2 + std::min(0, dy),
                      4 + std::max(0, dx), -2 + std::max(0, dy)};
        if (damage != expected || !c.nodes.contains(7) ||
            c.nodes.at(7).x != 4 + dx || c.nodes.at(7).y != -2 + dy) {
            std::puts("single node mismatch");
            return 23;
        }
    }
    std::puts("single node completed");
}
"""


def canvas(image, dest):
    if not image or not image.startswith("sha256:"):
        raise ValueError("isolated canvas check required")
    outcomes = []
    with tempfile.TemporaryDirectory() as tmp:
        hidden = Path(tmp) / "hidden"
        hidden.mkdir()
        (hidden / "single.cpp").write_text(SINGLE)
        task = dict(
            folder=tmp,
            test_command="g++ -std=c++20 -pthread -I. drag.cpp single.cpp -o /tmp/single && /tmp/single",
        )
        for i in range(2):
            log = dest / f"canvas-{i}.log"
            result = workers.grade(dict(image=image), task, dest / "submission", log)
            lines = log.read_text(errors="replace").splitlines()
            outcomes.append((result, lines[-1] if lines else ""))
    if outcomes[0] == outcomes[1]:
        if outcomes[0] == ("pass", "single node completed"):
            return "pass"
        if outcomes[0] == ("fail", "single node mismatch"):
            return "single_node_mismatch"
    return "unresolved_canvas_check"


def assess(task, row, dest, image):
    result = completion.assess(task, row, dest, image)
    if task == "canvas_move" and row["status"] == "pass":
        result["canvas_check"] = canvas(image, dest)
        if result["canvas_check"] != "pass":
            result["issues"].append(result["canvas_check"])
            result["verified_delivery"] = False
            result["review_answer"] = row["handoff"] == "answered"
    return result
