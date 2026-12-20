#!/usr/bin/env python3
"""Check the live continuation path of reach.py without a model.

Plays the Mac CLI host: answers every live request with the stored attempt's own final reply and a
made-up usage count. One stored two-call pass is forced to go live at its second call, so the run must
replay call 0 from the record, send exactly one live request, end, and be graded like the stored run.

    PYTHONPATH=<frozen code copy> python3 -B reach_selftest.py REACH_PY INVENTORY OUT KEY
    PYTHONPATH=<frozen code copy> python3 -B reach_selftest.py decide REACH_PY OUT

The second form checks the promotion rule of `reach.py decide` on made-up sweeps, with no container.
"""

import json
from pathlib import Path
import subprocess
import sys

import luna.cli_study as study
from eval_suite import workers


def main(tool, inventory, out, key):
    inventory = Path(inventory)
    stored = inventory / "trials" / key
    last = max(int(p.stem.split("-")[1]) for p in stored.glob("cli-*.json"))
    final = json.loads((stored / f"cli-{last}.json").read_text())["answer"]
    proc = subprocess.Popen(
        [sys.executable, "-u", "-B", tool, "continue", str(inventory), out, "--keys", key,
         "--force-at", str(last), "--max-tokens", "50000", "--jobs", "1"],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True,
    )
    proc.stdin.write(json.dumps({"host_sha256": workers.digest(Path(study.__file__).with_name("cli_host.py"))}) + "\n")
    proc.stdin.flush()
    requests = 0
    for line in proc.stdout:
        msg = json.loads(line)
        if "progress" in msg:
            print("progress:", msg["progress"])
            continue
        requests += 1
        assert msg["mode"] == "codebox" and "prompt" in msg and "files" in msg, sorted(msg)
        data = dict(answer=final, seconds=0.1, catalog=[], events=[
            {"type": "thread.started", "thread_id": "selftest"},
            {"type": "turn.completed", "usage": {"input_tokens": 1000, "output_tokens": 10, "cached_input_tokens": 0}},
        ])
        proc.stdin.write(json.dumps({"key": msg["key"], "data": data}) + "\n")
        proc.stdin.flush()
    proc.stdin.close()
    code = proc.wait()
    result = json.loads((Path(out) / "continue.json").read_text())
    row = result["rows"][0]
    expect = json.loads((stored / "result.json").read_text())["status"]
    print(json.dumps(row))
    ok = (code == 0 and requests == 1 and row["at"] == last and row["why"] == "forced" and row["matched"] == last
          and row["calls"] == 1 and row["tokens"] == 1010 and result["live_tokens"] == 1010 and row["status"] == expect)
    print("PASS" if ok else "FAIL", f"exit {code}, live requests {requests}, graded {row['status']}, stored {expect}")
    return 0 if ok else 1


def decide_cases(tool, out):
    """The promotion rule on made-up sweeps: each case changes one thing and names the hold it must cause."""
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)
    areas = ["api", "audio", "build", "ui"]
    runs = []
    for a in areas:
        for t in range(4):
            for i in range(3):
                # Task 0 of each area always passed, tasks 1 and 2 passed twice in three, task 3 never.
                runs.append(dict(key=f"{a}{t}.{i}", task=f"{a}{t}", area=a, passed=t == 0 or (t != 3 and i != 2),
                                 tokens=[10000, 5000]))
    (out / "bank.json").write_text(json.dumps(dict(runs=runs)))

    def sweep(change):
        rows = []
        for r in runs:
            row = dict(key=r["key"], at=None, error=None, status="pass" if r["passed"] else "fail",
                       tokens=0, replayed_tokens=15000, repeat=0, free=[])
            row.update(change.get(r["key"], {}))
            rows.append(row)
        rows += change.get("extra", [])
        return dict(build=dict(binary="made-up"), rows=rows)

    fixed = {f"{a}3.{i}": dict(at=1, status="pass", replayed_tokens=10000, tokens=5000) for a in areas[:3] for i in range(3)}
    lost = lambda key: {key: dict(at=1, status="fail", replayed_tokens=10000, tokens=5000)}
    cases = [
        ("nine failures fixed, nothing lost", fixed, "advance", ""),
        ("nothing changed", {}, "hold", "net gain"),
        ("two losses in one area", dict(fixed, **lost("ui1.0"), **lost("ui2.0")), "hold", "area ui"),
        ("a loss in a family the parent always passed", dict(fixed, **lost("api0.0")), "hold", "always passed"),
        ("the fixes cost far more tokens", {k: dict(v, tokens=400000) for k, v in fixed.items()}, "hold", "an added pass costs"),
        ("one reached run not continued", dict(fixed, **{"api1.0": dict(at=1, status=None)}), "hold", "not continued"),
        ("a passed run fails in both extra continuations",
         dict(fixed, **{"ui1.0": dict(at=1, status="pass", replayed_tokens=10000, tokens=5000)},
              extra=[dict(key="ui1.0", at=1, error=None, status="fail", tokens=5000, replayed_tokens=10000, repeat=r, free=[]) for r in (1, 2)]),
         "hold", "area ui"),
    ]
    bad = 0
    for n, (name, change, want, why) in enumerate(cases):
        (out / f"sweep-{n}.json").write_text(json.dumps(sweep(change)))
        proc = subprocess.run([sys.executable, "-B", tool, "decide", str(out / "bank.json"), str(out / f"sweep-{n}.json"),
                               str(out / f"decision-{n}.json"), "--gain", "10"], capture_output=True, text=True)
        got = json.loads((out / f"decision-{n}.json").read_text()) if proc.returncode == 0 else dict(decision="error", reasons=[proc.stderr[-200:]])
        ok = got["decision"] == want and (not why or any(why in r for r in got["reasons"]))
        bad += not ok
        print("PASS" if ok else "FAIL", name, "->", got["decision"], got["reasons"])
    return bad


if __name__ == "__main__":
    if sys.argv[1] == "decide":
        sys.exit(decide_cases(*sys.argv[2:]))
    sys.exit(main(*sys.argv[1:]))
