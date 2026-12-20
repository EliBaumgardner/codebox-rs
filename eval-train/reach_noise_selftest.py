#!/usr/bin/env python3
"""Checks for reach_noise and the reach.py commands built on it, on made-up banks and sweeps. No model.

    python3 -B reach_noise_selftest.py SCRATCH
"""

import argparse
import json
from pathlib import Path
import random
import subprocess
import sys

import reach
import reach_noise as rn

TOOL = str(Path(__file__).with_name("reach.py"))
bad = 0


def check(name, ok, detail=""):
    global bad
    bad += not ok
    print("PASS" if ok else "FAIL", name, detail)


def run(*argv):
    proc = subprocess.run([sys.executable, "-B", TOOL, *map(str, argv)], capture_output=True, text=True)
    if proc.returncode:
        print(proc.stderr[-600:])
    return proc


def made_bank(out, situation):
    """Four areas, four tasks each, three runs per task. Every run's first reply left `situation`."""
    runs = []
    for a in ("api", "audio", "build", "ui"):
        for t in range(4):
            for i in range(3):
                runs.append(dict(key=f"{a}{t}.{i}", task=f"{a}{t}", area=a, passed=t == 0 or (t != 3 and i != 2),
                                 tokens=[10000, 5000], after=[situation, "no_tool_call"]))
    path = out / f"bank-{situation}.json"
    path.write_text(json.dumps(dict(runs=runs)))
    return path, runs


def sweep(runs, change, model="made-up"):
    rows = []
    for r in runs:
        row = dict(key=r["key"], at=None, error=None, status="pass" if r["passed"] else "fail",
                   tokens=0, replayed_tokens=15000, repeat=0, free=[])
        row.update(change.get(r["key"], {}))
        rows.append(row)
    return dict(build=dict(binary="made-up"), rows=rows, model=model)


def control(runs, lose, gain, seed):
    """An unchanged-parent control: every run forced live at call 1, its grade flipped at the given rates."""
    rng = random.Random(seed)
    rows = []
    for r in runs:
        now = (rng.random() >= lose) if r["passed"] else (rng.random() < gain)
        rows.append(dict(key=r["key"], at=1, error=None, status="pass" if now else "fail", tokens=5000,
                         replayed_tokens=10000, repeat=0, free=[]))
    return dict(build=dict(binary="parent"), rows=rows, model="made-up")


def reach_noise_pool(big, seed):
    """The pooled passes of section 7 in the random order reach.sequential draws them."""
    stable = {}
    for b in big.values():
        stable[b["task"]] = stable.get(b["task"], True) and b["passed"]
    rows = rn.order([dict(key=k) for k in big], big, stable, random.Random(f"{seed}:order"))
    pool = [r["key"] for r in rows if big[r["key"]]["passed"] and not stable[big[r["key"]]["task"]]]
    random.Random(f"{seed}:sample").shuffle(pool)
    return pool


def main(out):
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)

    # 1. Arithmetic: interval widths shrink with data, pairing falls to its floor.
    cal = rn.Calibration(out / "unit.json")
    _, runs = made_bank(out, "edit_public_pass_finding")
    w0 = cal.width("m", "edit_public_pass_finding", runs, True)
    q0 = cal.pair_chance("m", "edit_public_pass_finding", runs, True)
    for i in range(60):
        cal.observe("m", f"x{i}", "edit_public_pass_finding", True, True, runs)
    w1, q1 = cal.width("m", "edit_public_pass_finding", None, True), cal.pair_chance("m", "edit_public_pass_finding", None, True)
    check("pairing starts at 1 and falls as the posterior narrows", q0 == 1.0 and q1 < 1.0 and w1 < w0,
          f"width {w0:.3f} -> {w1:.3f}, q {q0} -> {q1:.3f}")
    check("an observation is never counted twice", not cal.observe("m", "x0", "edit_public_pass_finding", True, False))
    _, other = made_bank(out, "edit_public_fail")
    cal.model("m", other)
    check("Luna's rates seed the prior where measured, the whole-attempt rate elsewhere",
          cal.model("m")["situations"]["edit_public_fail"]["prior"]["source"] == "luna"
          and cal.model("m")["situations"]["start"]["prior"]["source"] == "whole-attempt rate")

    # 2. Calibrate from control sweeps: one quiet situation, and one where stored failures often pass when
    #    continued again but passes rarely fail (regression toward each task's own rate).
    quiet_path, quiet = made_bank(out, "edit_public_pass_clean")
    noisy_path, noisy = made_bank(out, "edit_public_fail")
    calib = out / "calibration.json"
    calib.unlink(missing_ok=True)
    for n in range(4):
        (out / f"quiet-control-{n}.json").write_text(json.dumps(control(quiet, 0.0, 0.0, n)))
        run("calibrate", quiet_path, out / f"quiet-control-{n}.json", calib, "--control")
        (out / f"noisy-control-{n}.json").write_text(json.dumps(control(noisy, 0.1, 0.6, n)))
        run("calibrate", noisy_path, out / f"noisy-control-{n}.json", calib, "--control")
    c = rn.Calibration(calib)
    pq, pn = c.posterior("made-up", "edit_public_pass_clean"), c.posterior("made-up", "edit_public_fail")
    mean = lambda ab: ab[0] / sum(ab)
    check("calibrate learns a quiet and a noisy situation",
          mean(pq["lose"]) < 0.05 and 0.45 < mean(pn["gain"]) < 0.75 and mean(pn["lose"]) < 0.2,
          f"quiet lose {mean(pq['lose']):.3f}, noisy gain {mean(pn['gain']):.3f} lose {mean(pn['lose']):.3f}")

    # 3. Candidates with no effect: every reached run is a fresh parent continuation at the true rates.
    #    The sign test reads the many stored failures that pass again as a gain; the posterior does not.
    opts = argparse.Namespace(gain=10.0, alpha=0.05, decisions=1, area_loss=2, protected_losses=0, price_rise=0.0,
                              marginal_price=0, test="fixed", allowances="fixed")
    by_key = {r["key"]: r for r in noisy}
    rng = random.Random(7)
    accepted = dict(fixed=0, posterior=0)
    trials = 150
    for _ in range(trials):
        change = {r["key"]: dict(at=1, status="pass" if ((rng.random() >= 0.1) if r["passed"] else (rng.random() < 0.6))
                                 else "fail", replayed_tokens=10000, tokens=5000) for r in noisy}
        result = sweep(noisy, change)
        for mode in accepted:
            opts.allowances = mode
            accepted[mode] += reach.judge(opts, by_key, result, None, calib, "made-up")["decision"] == "advance"
    check("a candidate with no effect is accepted at most about alpha under the posterior, more under the sign test",
          accepted["posterior"] / trials <= 0.08 and accepted["fixed"] > accepted["posterior"],
          f"accepted {accepted} of {trials}")

    # A real gain in the quiet situation: nine stored failures fixed, nothing else changed.
    areas = ("api", "audio", "build")
    fixed = {f"{a}3.{i}": dict(at=1, status="pass", replayed_tokens=10000, tokens=5000) for a in areas for i in range(3)}
    reached_rest = lambda runs_: {r["key"]: dict(at=1, status="pass" if r["passed"] else "fail", replayed_tokens=10000,
                                                 tokens=5000) for r in runs_}
    (out / "post-quiet.json").write_text(json.dumps(sweep(quiet, dict(reached_rest(quiet), **fixed))))
    run("decide", quiet_path, out / "post-quiet.json", out / "v-quiet.json", "--gain", "10",
        "--allowances", "posterior", "--calibration", calib)
    v = json.loads((out / "v-quiet.json").read_text())
    check("posterior gain test accepts a real gain", v["decision"] == "advance", f"gain_p {v['gain_p']} {v['reasons']}")
    # Lost runs in always-passed families: two are held where the parent never flips.
    lost = {k: dict(at=1, status="fail", replayed_tokens=10000, tokens=5000) for k in ("ui0.0", "api0.1")}
    (out / "prot-quiet.json").write_text(json.dumps(sweep(quiet, dict(reached_rest(quiet), **fixed, **lost))))
    run("decide", quiet_path, out / "prot-quiet.json", out / "vp-quiet.json", "--gain", "10",
        "--allowances", "posterior", "--calibration", calib)
    v = json.loads((out / "vp-quiet.json").read_text())
    check("protected allowance holds two losses where the parent never flips",
          any("always passed" in r for r in v["reasons"]), f"allowance {v['protected_allowance']} {v['reasons']}")

    # 4. Redecide: an advance made on the prior alone is rolled back once the situation proves noisy.
    fresh = out / "fresh-calibration.json"
    fresh.unlink(missing_ok=True)
    lineage = out / "lineage.json"
    lineage.unlink(missing_ok=True)
    flaky_path, flaky = made_bank(out, "tools_no_edit")
    (out / "gen1.json").write_text(json.dumps(sweep(flaky, dict(reached_rest(flaky), **fixed))))
    run("decide", flaky_path, out / "gen1.json", out / "gen1-v.json", "--gain", "10", "--allowances", "posterior",
        "--calibration", fresh, "--lineage", lineage)
    first = json.loads((out / "gen1-v.json").read_text())["decision"]
    for n in range(4):
        (out / f"flaky-control-{n}.json").write_text(json.dumps(control(flaky, 0.0, 0.5, 10 + n)))
        run("calibrate", flaky_path, out / f"flaky-control-{n}.json", fresh, "--control")
    proc = run("redecide", lineage, fresh)
    again = json.loads(proc.stdout) if proc.returncode == 0 else {}
    check("redecide rolls back an advance that no longer holds",
          first == "advance" and again.get("rolled_back_at") == 1 and again.get("current_parent") is None,
          f"first {first}, then {again.get('changed')}")

    # 5. Sequential: stored failures continue first, and a hopeless candidate stops after few runs.
    bank_runs = {r["key"]: r for r in noisy}
    replay = dict(rows=[dict(key=r["key"], at=1) for r in noisy])
    (out / "seq-replay.json").write_text(json.dumps(replay))
    rows = [(dict(key=r["key"], passed=r["passed"]), None, None, 0) for r in noisy]
    seen = []

    def work(item, outcome):
        key = item[0]["key"]
        seen.append(key)
        return dict(key=key, at=1, status=outcome(bank_runs[key]), error=None, tokens=5000, replayed_tokens=10000, repeat=0)

    args = argparse.Namespace(sequential=out / "seq-replay.json", seed=1, early_accept=False, calibration=None,
                              allowances="fixed", gain=10.0, alpha=0.05, decisions=1, area_loss=2, protected_losses=0)
    results, stop = reach.sequential(args, rows, bank_runs, lambda it: work(it, lambda b: "fail"), "made-up")
    failures = sum(not r["passed"] for r in noisy)
    check("a candidate that fixes nothing stops early", stop and stop["decision"] == "hold" and len(results) < len(rows),
          f"{len(results)} of {len(rows)} continued; {stop}")
    check("stored failures are continued first", all(not bank_runs[k]["passed"] for k in seen[:min(len(seen), failures)]))
    seen.clear()
    args.early_accept = True
    results, stop = reach.sequential(args, rows, bank_runs, lambda it: work(it, lambda b: "pass"), "made-up")
    passes = [k for k in bank_runs if bank_runs[k]["passed"]]
    check("early accept waits until every reached stored pass has settled",
          stop and stop["decision"] == "advance" and all(k in seen for k in passes),
          f"{len(results)} of {len(rows)} continued; {stop}")

    # 6. The exact hypergeometric bound covers the true count at least 1 - alpha of the time, for every count.
    worst = 0.0
    for k in range(0, 31):
        miss = 0.0
        for x in range(0, 11):
            from math import comb
            p_x = comb(k, x) * comb(30 - k, 10 - x) / comb(30, 10)
            if p_x and rn.hyper_upper(30, 10, x, 0.05) < k:
                miss += p_x
        worst = max(worst, miss)
    check("the pass-loss bound misses the true count at most alpha of the time", worst <= 0.05, f"worst {worst:.4f}")
    check("the bound is the count itself when every pass ran", rn.hyper_upper(30, 30, 4, 0.05) == 4)

    # 7. Sampled passes (--sample-passes): 200 runs in 50 families. Families 0-4 always passed (20 protected
    # passes); in families 5-34 the first run failed (30 failures); 150 other passes.
    big = {}
    for t in range(50):
        for i in range(4):
            key = f"f{t}.{i}"
            big[key] = dict(key=key, task=f"f{t}", area=("api", "ui")[t % 2], passed=not (5 <= t < 35 and i == 0),
                            tokens=[10000, 5000], after=["edit_public_pass_clean", "no_tool_call"])
    (out / "big-replay.json").write_text(json.dumps(dict(rows=[dict(key=k, at=1) for k in big])))
    big_rows = [(dict(key=k, passed=b["passed"]), None, None, 0) for k, b in big.items()]
    ran = []

    def big_work(item, outcome):
        key = item[0]["key"]
        ran.append(key)
        return dict(key=key, at=1, status=outcome(big[key]), error=None, tokens=5000, replayed_tokens=10000, repeat=0, free=[])

    def sargs(**kw):
        base = dict(sequential=out / "big-replay.json", seed=3, early_accept=False, calibration=None, allowances="fixed",
                    gain=2.0, alpha=0.05, decisions=1, area_loss=2, protected_losses=0, price_rise=0.0,
                    marginal_price=0, test="fixed", sample_passes=True, sample_protected=False, sample_slack=0,
                    pass_repeats=1, jobs=1)
        base.update(kw)
        return argparse.Namespace(**base)

    fix_all = lambda b: "pass"
    results, stop = reach.sequential(sargs(), big_rows, big, lambda it: big_work(it, fix_all), "made-up")
    verdict = reach.judge(sargs(), big, dict(rows=results, stop=stop, build="made-up"))
    sample = (stop or {}).get("sample") or {}
    check("a rule that fixes every failure and breaks nothing advances on a sample of the passes",
          stop and stop["decision"] == "advance" and len(results) < 200 and verdict["decision"] == "advance",
          f"{len(results)} of 200 continued; sample {sample.get('run')} of {sample.get('pool')}, bound {sample.get('bound')}; "
          f"verdict {verdict['decision']} {verdict['reasons']}")
    always = {f"f{t}" for t in list(range(5)) + list(range(35, 50))}
    check("every stored failure and protected pass runs before any sampled pass",
          all(not big[k]["passed"] or k.split(".")[0] in always for k in ran[:110]))
    first = (len(results), stop and stop.get("reason"))
    ran.clear()
    results4, stop4 = reach.sequential(sargs(jobs=4), big_rows, big, lambda it: big_work(it, fix_all), "made-up")
    check("four runs in flight reach the same decision at the same point", stop4 and stop4["reason"] == first[1]
          and stop4["after"] == stop["after"] and first[0] <= len(results4) <= first[0] + 3,
          f"{len(results4)} vs {first[0]} results")
    ran.clear()
    unlucky = set(reach_noise_pool(big, 3)[:1])
    results, stop = reach.sequential(sargs(), big_rows, big,
                                     lambda it: big_work(it, lambda b: "fail" if b["key"] in unlucky else "pass"), "made-up")
    check("a break in the sample sends the rest of the pool to be run", stop is None or not stop.get("sample"),
          f"{len(results)} of 200 continued; {stop}")
    ran.clear()
    results, stop = reach.sequential(sargs(), big_rows, big, lambda it: big_work(it, lambda b: "pass" if b["passed"] else "fail"), "made-up")
    check("a rule that fixes nothing holds before any sampled pass runs",
          stop and stop["decision"] == "hold" and all(not big[k]["passed"] or k.split(".")[0] in always for k in ran),
          f"{len(results)} continued; {stop}")
    check("slack never turns a winnable plan into a hold",
          rn.sample_size(30, 0, 150, 4, 0.025, lambda w, l: reach.sign_p(w, l) <= 0.025, slack=40) is not None)
    print("all checks passed" if not bad else f"{bad} checks failed")
    return bad


if __name__ == "__main__":
    sys.exit(main(sys.argv[1]))
