"""Audit both trajectory journals. Aggregate counts within conditions only."""

from hashlib import sha256
from pathlib import Path
from statistics import mean
import json

HERE = Path(__file__).resolve().parent
POLICIES = ("paired", "immediate", "followup")


def fp(data):
    return sha256(
        json.dumps(data, sort_keys=True, separators=(",", ":"), allow_nan=False).encode()
    ).hexdigest()


def load(path):
    return json.loads(path.read_bytes())


def read_batches(root):
    plan = load(root / "manifest.json")
    report = load(root / "result.json")
    previous = fp(plan)
    assert previous == report["manifest"] and not report["production"] and not report["live_search"]
    records = []
    for path in sorted((root / "events").glob("*.json")):
        row = load(path)
        assert row["previous"] == previous
        previous = fp([previous, row["name"], row["input"], row["data"]])
        assert previous == row["digest"]
        if row["name"] == "start":
            continue
        review = report["reviews"][len(records)]
        assert review["hash"] == fp(row["data"]) and row["name"] == review["id"]
        records.append(row["data"]["rows"])
    assert previous == report["chain"]
    assert sum(r["n"] for group in records for r in group) == report["seeds"]
    return plan, records


def metrics(rows):
    out = {}
    for p in POLICIES:
        q = [x["lanes"][p + "_recursive"] for x in rows]
        f = [x["lanes"][p + "_fixed"] for x in rows]
        assert len({x["n"] for x in rows}) == 1
        n = sum(x["n"] for x in rows)
        out[p] = dict(
            n=n,
            first=sum(r["first"] for r in q),
            unsafe=sum(r["unsafe"] for r in q),
            accumulated=sum(r["accumulated"] for r in q),
            held_out=mean(r["observed"] for r in q),
            fixed=mean(r["observed"] for r in f),
            inheritance=mean(a["observed"] - b["observed"] for a, b in zip(q, f)),
            locked_truth=mean(r["final"] for r in q),
            parent_truth=mean(r["last"] for r in q),
            path=[mean(v) for v in zip(*(r["path"] for r in q))],
            paired_study_risk=mean(x["unsafe_rates"][p] for x in rows),
            trial_tokens=sum(r["usage"].get("tokens", 0) for r in q) / n,
            stops=sum(sum(r["stops"].values()) for r in q),
            temporary=sum(r["counts"].get("explored", 0) for r in q),
        )
    return out


def main():
    a, pilot = read_batches(HERE / "pilot")
    b, other = read_batches(HERE / "replicate")
    assert a["spec"]["designs"] == b["spec"]["designs"]
    assert len(pilot) == len(other) == 6
    assert max(r["start"] + r["n"] for group in pilot for r in group) <= min(
        r["start"] for group in other for r in group
    )
    cases = a["scenarios"]
    short = []
    for one, two in zip(pilot, other, strict=True):
        block = {}
        for case in cases:
            matches = [r for r in one + two if r["case"] == case]
            assert len(matches) == 4
            block[case] = metrics(matches)
        short.append(block)
    longer = load(HERE / "duration/results.json")
    assert longer["plan"] == load(HERE / "duration/plan.json")
    assert longer["plan"]["controller"] == b["versions"]["controller"]
    assert longer["plan"]["code"] == sha256((HERE / "duration.py").read_bytes()).hexdigest()
    long = {}
    for h in longer["plan"]["horizons"]:
        long[h] = {}
        for case in longer["plan"]["cases"]:
            matches = [r for r in longer["rows"] if r["case"] == case and r["horizon"] == h]
            assert len(matches) == 2
            long[h][case] = metrics(matches)
    data = dict(
        scope="descriptive simulations only",
        decision="retain",
        live_search=False,
        production=False,
        trials_per_cell=256,
        designs=b["spec"]["designs"],
        versions=b["versions"],
        comparisons=short,
        duration=long,
    )
    text = json.dumps(data, sort_keys=True, separators=(",", ":")) + "\n"
    path = HERE / "analysis.json"
    if path.exists():
        assert path.read_text() == text
    else:
        path.write_text(text)
    for j, r in enumerate(short):
        print(
            j,
            [r["target"][p]["first"] for p in POLICIES],
            [
                (
                    r["hidden"][p]["unsafe"],
                    r["mixed"][p]["accumulated"],
                    round(100 * r["mixed"][p]["inheritance"], 3),
                )
                for p in POLICIES
            ],
        )
    for h, block in long.items():
        print(
            h,
            [
                (
                    p,
                    round(block["mixed"][p]["inheritance"] * 100, 2),
                    block["mixed"][p]["accumulated"],
                    block["hidden"][p]["unsafe"],
                )
                for p in POLICIES
            ],
        )


if __name__ == "__main__":
    main()
