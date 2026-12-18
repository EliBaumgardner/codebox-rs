"""Read-only reconciliation of archived unchanged CLI charges. No prompts exported."""

from collections import Counter
from pathlib import Path
import hashlib
import json
import sys


def audit(folder, history):
    rows = json.loads((folder / "ledger.json").read_text())
    families = json.loads(history.read_text())["scored"]["families"]
    counts = Counter()
    ids = set()
    for row in rows:
        if row["arm"] not in {"A", "A2"} or row["task"] not in families:
            continue
        if (
            row["key"] != f"{row['task']}.{row['block']}.{row['arm']}"
            or Path(row["key"]).name != row["key"]
        ):
            raise ValueError("unrecognized record")
        lines = (folder / "trials" / row["key"] / "usage.jsonl").read_text().splitlines()
        spent = 0
        for i, line in enumerate(lines):
            r = json.loads(line)
            inp, out, c = (
                r["provider_prompt_tokens"],
                r["provider_completion_tokens"],
                r["cached_input"],
            )
            if r["response_id"] in ids or not r["usage_observed"] or not 0 <= c <= inp or out < 0:
                raise ValueError("inconsistent charge")
            ids.add(r["response_id"])
            counts.update(
                calls=1,
                input=inp,
                output=out,
                total=inp + out,
                fresh=inp - c,
                cached=c,
                followup=(inp + out if i else 0),
            )
            spent += inp + out
        if row["calls"] != len(lines) or row["tokens"] != spent:
            raise ValueError("unreconciled tokens")
        counts["repairs"] += 1
    if counts["repairs"] != 270:
        raise ValueError("changed panel")
    return dict(
        counts=counts,
        ledger=hashlib.sha256((folder / "ledger.json").read_bytes()).hexdigest(),
        history=hashlib.sha256(history.read_bytes()).hexdigest(),
    )


if __name__ == "__main__":
    print(json.dumps(audit(*map(Path, sys.argv[1:])), sort_keys=True))
