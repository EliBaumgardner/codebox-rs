"""Replay saved sources through the signed development worker with scripted messages only."""

import hashlib
import json
from pathlib import Path
import sys

from eval_suite import workers
from luna import cli_host, cli_study, production, report
from promotion.common import read, write
from rrsi import transport


class Script:
    def __init__(self, source, targets):
        self.source = source
        self.targets = targets
        self.step = 0

    def call(self, req, timeout, check):
        operations = []
        if not self.step:
            for path in self.targets:
                operations.append(dict(name="read", arguments=dict(path=path)))
            for path in self.targets:
                operations.append(
                    dict(
                        name="write",
                        arguments=dict(
                            path=path, content=(self.source / path).read_text()
                        ),
                    )
                )
            operations.append(dict(name="shell", arguments=dict(command="sh check.sh")))
        self.step += 1
        text = json.dumps(
            dict(operations=operations, text="Scripted delivery integration check.")
        )
        prompt, _ = cli_host.worker_prompt(req)
        return dict(
            exit=0,
            seconds=0.1,
            repair_state=req["repair_state"],
            catalog=list(cli_host.catalog(req["prompt"])),
            protocol_sha256=hashlib.sha256(prompt.encode()).hexdigest(),
            answer=cli_host.decode_action(text, state_aware=True),
            empty_operations=not operations,
            events=[
                dict(
                    type="thread.started",
                    thread_id=f"scripted-{self.source.parent.name}-{self.step}",
                ),
                dict(type="item.completed", item=dict(type="agent_message", text=text)),
                dict(
                    type="turn.completed",
                    usage=dict(input_tokens=10, output_tokens=1, cached_input_tokens=0),
                ),
            ],
        )


def verify(root):
    runs = Path.home() / "runs"
    release = read(runs / "luna-delivery.7SsXIyp4/frame-clock/plan.json")["release"]
    panel = runs / "luna-paired.bNyMYdB6/study"
    cases = {
        "mixed": (panel / "trials/analysis_handoff.1.new", "samples on failure"),
        "valid": (panel / "trials/analysis_handoff.2.new", "pass"),
        "retention": (
            runs / "required-edit.PqzyTYtQ/v3/final/analysis_handoff",
            "retained on replacement",
        ),
    }
    results = {}
    root.mkdir()
    for name, (source, expected) in cases.items():
        if report.evidence_hash(source) != read(source / "receipt.json"):
            raise ValueError("changed historical record")
        out = root / name
        lock = production.prepare(
            release,
            panel,
            "analysis_handoff",
            out,
            dict(
                version="scripted integration, no provider",
                host_sha256=cli_host.host_digest(),
            ),
        )
        plan = read(out / "plan.json")
        (task,) = plan["tasks"]
        (slot,) = plan["schedule"]
        dest = out / "trials" / slot["key"]
        dest.mkdir(parents=True)
        write(dest / "reservation.json", slot)
        tree = source / "submission"
        with transport.allowance(6, 240):
            row = cli_study.trial(
                plan,
                task,
                "A",
                dest,
                240,
                transport.Limited(Script(tree, task["editable"])),
            )
        write(dest / "result.json", dict(row, **slot))
        write(dest / "receipt.json", report.evidence_hash(dest))
        if workers.files(tree) != workers.files(dest / "submission"):
            raise ValueError("scripted worker changed content")
        res = production.execute(out, lock, False)
        check = res["completion"]
        print(name, check, flush=True)
        if (
            res["grade"] != "pass"
            or check["loader_check"] != expected
            or check["verified_delivery"] != (expected == "pass")
        ):
            raise ValueError("unexpected integrated verdict")
        results[name] = dict(
            completion=check, evidence=res["evidence"], plan=lock, release=release
        )
    write(root / "checks.json", dict(scripted=True, provider_calls=0, rows=results))


if __name__ == "__main__":
    verify(Path(sys.argv[1]))
