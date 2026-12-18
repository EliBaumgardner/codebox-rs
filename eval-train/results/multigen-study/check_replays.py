"""Require identical measurements before linking historical topics to new source hashes."""

import json
from pathlib import Path
from hashlib import sha256

HERE = Path(__file__).resolve().parent


def read(name):
    return json.loads((HERE / name).read_bytes())


def store(name, result):
    path = HERE / name
    data = json.dumps(dict(result=result), sort_keys=True, separators=(",", ":")) + "\n"
    if path.exists() and path.read_text() != data:
        raise ValueError("changed result")
    if not path.exists():
        path.write_text(data)
    return sha256(data.encode()).hexdigest()


def check():
    old = read("../2026-12-17-winner.json")
    parent = read("current/summary.json")
    winner = read("winner/results.json")
    versions = {k: winner["versions"][k] for k in ("controller", "qualification")}
    if any(parent["design"][k] != v for k, v in versions.items()):
        raise ValueError("version mismatch")
    if (
        any(
            parent[k] != old["first_parent"][k]
            for k in ("replications", "pooled", "inputs", "starts_per_case")
        )
        or read("current/check.json")["steps"] != old["first_parent_check"]["steps"]
    ):
        raise ValueError("parent trajectory mismatch")
    rows = winner["rows"]
    if len(rows) != 20 or any(row not in old["validation"]["rows"] for row in rows):
        raise ValueError("independent comparison mismatch")
    labels = {
        ("broad", "efficiency"): "broad",
        ("narrow", "efficiency"): "local",
        ("null", "efficiency"): "null",
        ("broad", "raw"): "control",
    }
    result = dict(design=versions, starts_per_case=3000, pooled={}, replications={})
    for row in winner["pooled"]:
        spec = row["spec"]
        design = spec["design"]
        label = labels.get((spec["scenario"], design["price"]))
        if label is None:
            continue
        gen = spec["generator"]
        decision = "unsafe" if label == "null" else "useful"
        result["pooled"].setdefault(label, {})[gen] = {decision: row["estimates"][decision]}
        slots = result["replications"].setdefault(label, [{}, {}])
        for slot, (start, end) in zip(slots, sorted(row["ranges"]), strict=True):
            slot[gen] = next(
                x["counts"] for x in rows if x["spec"] == dict(spec, seed=start, starts=end - start)
            )
    if dict(result, design=old["result"]["design"]) != old["result"]:
        raise ValueError("archived outcome mismatch")
    print(store("parent.json", parent), store("independent.json", result))


if __name__ == "__main__":
    check()
