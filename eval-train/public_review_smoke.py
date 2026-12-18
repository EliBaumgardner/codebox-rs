"""Check advisory delivery with saved work orders and a scripted correction only."""

import json
import sys
from pathlib import Path

from luna import cli_study, public_review
from promotion.common import fingerprint, read, write, digest
from rrsi import qualification


class Recorded:
    def __init__(self, root, good, correct):
        self.root = root
        self.good = good
        self.correct = correct
        self.requests = []

    def call(self, req, timeout, check):
        self.requests.append(req)
        n = len(self.requests)
        if n > 4:
            raise ValueError("unexpected replay length")
        if n == 1:
            label = "frame_clock.1.new" if self.good else "frame_clock.2.new"
            answer = read(self.root / "trials" / label / "cli-0.json")["answer"]
        elif self.correct and n == 2 and "Supplementary public example failed" in req["prompt"]:
            name = "frame_clock.hpp"
            source = (self.root / "trials/frame_clock.1.new/submission" / name).read_text()
            answer = json.dumps(
                dict(
                    text="Apply the saved control edit and repeat the public example.",
                    tool_calls=[
                        dict(name="read", arguments=dict(path=name)),
                        dict(
                            name="edit",
                            arguments=dict(
                                path=name,
                                edits=[dict(old_text=req["files"][name], new_text=source)],
                            ),
                        ),
                        dict(name="shell", arguments=dict(command="sh check.sh")),
                    ],
                )
            )
        else:
            answer = json.dumps(
                dict(text="Saved frame_clock.hpp. The public example passed.", tool_calls=[])
            )
        events = [
            dict(type="thread.started", thread_id=f"fixture-{n}"),
            dict(
                type="turn.completed",
                usage=dict(input_tokens=1, cached_input_tokens=0, output_tokens=1),
            ),
        ]
        return dict(
            answer=answer,
            repair_state=req["repair_state"],
            events=events,
            exit=0,
            seconds=0.01,
            empty_operations=not json.loads(answer)["tool_calls"],
        )


def main(root, examples, out):
    if digest(root / "paired.json") != qualification.INPUTS["protocol"]:
        raise ValueError("unexpected archive")
    config = read(root / "paired.json")
    task = next(t for t in config["tasks"] if t["id"] == "frame_clock")
    start = Path(task["folder"]) / "workspace"
    spec = dict(
        workspace=fingerprint({p.name: p.read_text() for p in start.iterdir()}),
        source=(examples / "frame_clock.cpp").read_text(),
        failures=read(examples / "labels.json")["frame_clock"],
    )
    plan = dict(config, public_review=True, scope=public_review.SCOPE, contract_review=spec)
    out.mkdir()
    results = []
    for good, correct in [(False, False), (True, False), (False, True)]:
        dispatch = Recorded(root, good, correct)
        dest = out / str(len(results))
        dest.mkdir()
        row = cli_study.trial(plan, task, "new", dest, 90, dispatch)
        seen = sum("Supplementary public example failed" in r["prompt"] for r in dispatch.requests)
        results.append(
            dict(
                start_pass=good,
                scripted_change=correct,
                status=row["status"],
                reason=row["reason"],
                messages=seen,
                requests=len(dispatch.requests),
                review=(dest / "public-review.json").is_file(),
            )
        )
    print(results)
    write(
        out / "summary.json",
        dict(scope="scripted native integration", provider_calls=0, results=results),
    )
    if [(r["messages"], r["status"], r["review"]) for r in results] != [
        (1, "fail", True),
        (0, "pass", True),
        (1, "pass", True),
    ]:
        raise ValueError("unexpected native result")


if __name__ == "__main__":
    main(*map(Path, sys.argv[1:]))
