"""Offline regression for the pre-dispatch stop. No remote model or original trial writes."""

from pathlib import Path
import sys

from luna import cli_study
from promotion.common import read, write, digest
from rrsi import transport
from round_summary import account


def replay(base, dest):
    plan = read(base / "round/frozen.json")
    (task,) = [t for t in plan["tasks"] if t["id"] == "mapping_history"]
    slot = "mapping_history.1.copy"
    previous = base / "round/trials" / slot / "0"
    expected = read(previous / "hold.json")
    if (
        expected["status"] != "invalid"
        or expected["reason"] != "exhausted inference budget"
        or expected["calls"] != 6
        or plan["calls_per_trial"] != 6
        or digest(Path(plan["arms"]["copy"]["binary"])) != expected["binary"]
    ):
        raise ValueError("wrong control")

    class Recorded:
        count = 0

        def call(self, request, timeout, check):
            i = self.count
            if i >= 6 or request != read(previous / f"request-{i}.json"):
                raise ValueError("changed replay input")
            self.count += 1
            return read(previous / f"cli-{i}.json")

    dest.mkdir()
    host = Recorded()
    config = dict(plan, binary=plan["arms"]["copy"])
    with transport.allowance(6, 240):
        row = cli_study.trial(
            config, task, "native", dest, 240, transport.Limited(host)
        )
    bill = account(dest, set())
    if (
        row["status"] != "invalid"
        or row["reason"] != expected["reason"]
        or row["passed"]
        or host.count != 6
        or row["calls"] != 6
        or row["tokens"] != expected["observed_tokens"]
        or read(dest / "request-6.json") != read(previous / "request-6.json")
        or bill["refused"] != 1
        or bill["unknown"] != 0
        or bill["tokens"] != row["tokens"]
    ):
        raise ValueError("failed refusal replay")
    return dict(
        provider_calls=0,
        replayed=host.count,
        original_record=digest(previous / "hold.json"),
        retained_status=row["status"],
        historical_tokens=bill["tokens"],
        refused=read(dest / "refused.json"),
    )


if __name__ == "__main__":
    target = Path(sys.argv[2])
    result = replay(Path(sys.argv[1]), target)
    write(target / "regression.json", result)
    print(result)
