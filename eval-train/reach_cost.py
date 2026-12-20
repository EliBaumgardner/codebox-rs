#!/usr/bin/env python3
"""Simulate what a generation costs when a candidate is judged only inside its reach. No model, no container.

Every quantity that can be read from the bank is read from it: which stored runs a rule acting at a
situation would reach, what those runs cost after that point, and how often a run in that situation
changed its code again. The candidate's true effect is the only assumption, and it is swept.

    python3 -B reach_cost.py BANK OUT [--seeds 2000] [--gain 2] [--alpha 0.05] [--decisions 1]

With a bank that records each task's area, every candidate is also judged by the whole promotion rule of
`reach.py decide` (net gain, sign test, no area losing two runs net, no loss in a family the parent always
passed, no rise in tokens per passing run), and one more candidate kind is added: a useful change that
also costs one area five points.
"""

import argparse
import json
from math import comb
from pathlib import Path
import random

SITUATIONS = ("no_tool_call", "edit_public_fail", "edit_public_pass_finding", "edit_public_pass_clean")
# (name, chance a reached stored failure now passes, chance a reached stored pass now fails)
EFFECTS = (("no change", 0.0, 0.0), ("weak", 0.15, 0.0), ("useful", 0.4, 0.0),
           ("useful, some harm", 0.4, 0.05), ("harmful", 0.0, 0.10))
WHOLE_ATTEMPTS = 3


def sign_p(wins, losses):
    """One-sided exact chance of at least this many wins among the changed states when nothing changed."""
    n = wins + losses
    return sum(comb(n, k) for k in range(wins, n + 1)) / 2 ** n if n else 1.0


class Bank:
    def __init__(self, path):
        self.runs = json.loads(Path(path).read_text())["runs"]
        self.n = len(self.runs)
        self.by_first = {}
        for r in self.runs:
            self.by_first.setdefault(r["after"][0], []).append(r)
        self.by_task = {}
        for r in self.runs:
            self.by_task.setdefault(r["task"], []).append(r)
        self.rate = sum(r["passed"] for r in self.runs) / self.n
        self.mean_tokens = sum(sum(r["tokens"]) for r in self.runs) / self.n
        # How often a run in this situation changed its code again, and how those runs ended.
        self.redo = {}
        for s, rows in self.by_first.items():
            again = [r for r in rows if any(a.startswith("edit") for a in r["after"][1:])]
            self.redo[s] = (len(again) / len(rows), sum(r["passed"] for r in again) / len(again) if again else 0.0)
        self.stable = {t: all(r["passed"] for r in rows) for t, rows in self.by_task.items()}
        self.tokens = sum(sum(r["tokens"]) for r in self.runs)
        self.passes = sum(r["passed"] for r in self.runs)
        self.areas = sorted({str(r.get("area")) for r in self.runs})
        self.area_runs = {a: sum(str(r.get("area")) == a for r in self.runs) for a in self.areas}
        self.idle_free = False
        self.flip = {}
        self.edited = [r for r in self.runs if r["after"][0].startswith("edit")]
        self.second_call = [r["tokens"][1] for r in self.runs if len(r["tokens"]) > 1 and r["tokens"][1] > 0]

    def unchanged(self, run, rng):
        """One more continuation of the unchanged harness from this run's first-reply state."""
        s = run["after"][0]
        if s == "no_tool_call":
            return False
        if s in self.flip:
            # Measured: how often the unchanged harness, continued live from this state, changed its grade.
            lose, gain = self.flip[s]
            return rng.random() >= lose if run["passed"] else rng.random() < gain
        chance, rate = self.redo[s]
        return rng.random() < rate if rng.random() < chance else run["passed"]

    def child(self, run, fix, harm, rng):
        base = self.unchanged(run, rng)
        return rng.random() < fix if not base else rng.random() >= harm

    def continuation_tokens(self, run, passed, rng):
        """Tokens the child spends from this state: resampled from stored runs, never invented."""
        if run["after"][0] != "no_tool_call":
            donor = rng.choice(self.by_first[run["after"][0]])
            later = sum(donor["tokens"][1:])
            if passed != run["passed"]:
                # A changed outcome means the model edited again: at least a call and a stored editing tail.
                return rng.choice(self.second_call) + max(later, sum(rng.choice(self.edited)["tokens"][1:]))
            # A reached run costs at least the one call whose request changed, unless that request only
            # asks for the closing report, which is answered without the model (idle_free).
            return later if self.idle_free else max(later, rng.choice(self.second_call))
        retry = rng.choice(self.second_call)
        if passed or rng.random() < 0.5:
            return retry + sum(rng.choice(self.edited)["tokens"][1:])
        return retry


def repeated_check(bank, reach, fix, harm, need, repeats, rng):
    """Several continuations per state for both versions, for situations where the parent's own result varies."""
    diffs, tokens = [], 0
    for run in reach:
        child = parent = 0
        for i in range(repeats):
            ok = bank.child(run, fix, harm, rng)
            child += ok
            tokens += bank.continuation_tokens(run, ok, rng)
            if i == 0:
                parent += run["passed"]
            else:
                again = bank.unchanged(run, rng)
                parent += again
                if run["after"][0] != "no_tool_call":
                    tokens += bank.continuation_tokens(run, again, rng)
        diffs.append((child - parent) / repeats)
    total, n = sum(diffs), len(diffs)
    mean = total / n
    spread = (n * sum((d - mean) ** 2 for d in diffs) / max(1, n - 1)) ** 0.5
    return dict(accepted=total >= need and spread > 0 and total / spread >= 1.645, tokens=tokens, screened=False)


def hidden_loss(bank, situation, points=5.0):
    """The area where this situation holds the most stored passes, and the chance each of them must
    break for that area to lose `points` of its runs. None when the reach is too small to lose that much."""
    reach = bank.by_first.get(situation, [])
    held = {}
    for r in reach:
        if r["passed"]:
            held[str(r.get("area"))] = held.get(str(r.get("area")), 0) + 1
    if not held:
        return None
    area = max(held, key=held.get)
    lost = points * bank.area_runs[area] / 100
    # (area, chance each stored pass there breaks, chance a stored failure there is fixed)
    return (area, lost / held[area], 0.0) if held[area] >= lost else None


def reach_check(bank, situation, fix, harm, need, alpha, rng, repeats=1, rules=None, area_harm=None):
    """One candidate judged inside its reach. Stops as soon as the needed net gain is out of range,
    or, under the whole rule, as soon as a protected family has lost a run."""
    reach = bank.by_first.get(situation, [])
    failures = sum(not r["passed"] for r in reach)
    if failures < need:
        return dict(accepted=False, tokens=0, screened=True)
    if repeats > 1 and situation != "no_tool_call":
        return repeated_check(bank, reach, fix, harm, need, repeats, rng)
    order = reach[:]
    rng.shuffle(order)
    wins = losses = tokens = protected = 0
    net = {}
    spent = bank.tokens
    failures_left = failures
    again = rules["pass_repeats"] if rules else 1
    for run in order:
        area = str(run.get("area"))
        inside = area_harm and area == area_harm[0]
        h = area_harm[1] if inside else harm
        f = area_harm[2] if inside else fix
        ok = bank.child(run, f, h, rng)
        used = bank.continuation_tokens(run, ok, rng)
        tokens += used
        spent += used - sum(run["tokens"][1:])
        if not run["passed"]:
            failures_left -= 1
            wins += ok
            net[area] = net.get(area, 0) + ok
        else:
            failed = not ok
            # A stored pass is continued again: one failure in any continuation is evidence of harm.
            for _ in range(again - 1):
                more = bank.child(run, f, h, rng)
                tokens += bank.continuation_tokens(run, more, rng)
                failed += not more
            losses += not ok
            net[area] = net.get(area, 0) - failed
            protected += bool(failed) and bank.stable[run["task"]]
        if wins + failures_left - losses < need:
            return dict(accepted=False, tokens=tokens, screened=False)
        if rules and protected > rules["protected_losses"]:
            return dict(accepted=False, tokens=tokens, screened=False)
    accepted = wins - losses >= need and sign_p(wins, losses) <= alpha
    if accepted and rules:
        passes = bank.passes + wins - losses
        parent_price = bank.tokens / bank.passes
        if rules["marginal_price"]:
            # An added pass may cost up to this many ordinary passes.
            price_ok = (spent - bank.tokens) / (wins - losses) <= rules["marginal_price"] * parent_price
        else:
            price_ok = spent / passes <= parent_price * (1 + rules["price_rise"])
        accepted = all(v > -rules["area_loss"] for v in net.values()) and price_ok
    return dict(accepted=accepted, tokens=tokens, screened=False)


def whole_check(bank, situation, fix, harm, need_points, rng, area_harm=None):
    """The same candidate judged by fresh whole repairs against the stored pass rate."""
    passes = tokens = attempts = 0
    for rows in bank.by_task.values():
        for _ in range(WHOLE_ATTEMPTS):
            run = rng.choice(rows)
            attempts += 1
            if run["after"][0] == situation:
                inside = area_harm and str(run.get("area")) == area_harm[0]
                ok = bank.child(run, area_harm[2] if inside else fix, area_harm[1] if inside else harm, rng)
                tokens += run["tokens"][0] + bank.continuation_tokens(run, ok, rng)
            else:
                ok = bank.unchanged(run, rng) if run["after"][0] != "no_tool_call" else False
                tokens += sum(run["tokens"])
            passes += ok
    return dict(accepted=100 * (passes / attempts - bank.rate) >= need_points, tokens=tokens)


def true_gain(bank, situation, fix, harm, rng, draws=400, area_harm=None):
    reach = bank.by_first.get(situation, [])
    total = 0
    for _ in range(draws):
        for run in reach:
            inside = area_harm and str(run.get("area")) == area_harm[0]
            total += bank.child(run, area_harm[2] if inside else fix, area_harm[1] if inside else harm, rng) - bank.unchanged(run, rng)
    return 100 * total / draws / bank.n


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("bank", type=Path)
    ap.add_argument("out", type=Path)
    ap.add_argument("--seeds", type=int, default=2000)
    ap.add_argument("--gain", type=float, default=2.0, help="smallest net gain worth inheriting, in points of all runs")
    ap.add_argument("--alpha", type=float, default=0.05)
    ap.add_argument("--decisions", type=int, default=1, help="planned decisions sharing the error allowance")
    ap.add_argument("--area-loss", type=int, default=2, help="net lost runs in one area that hold the candidate")
    ap.add_argument("--protected-losses", type=int, default=0, help="losses allowed in families the parent always passed")
    ap.add_argument("--price-rise", type=float, default=0.0, help="allowed rise in tokens per passing run")
    ap.add_argument("--marginal-price", type=float, default=2.0,
                    help="an added pass may cost this many of the parent's passes; 0 uses the old rule (--price-rise)")
    ap.add_argument("--idle-free", action="store_true",
                    help="lower bound: a reached run whose result does not change costs only its stored later calls")
    ap.add_argument("--control", type=Path, help="summary of the live unchanged-harness control (control-summary.json)")
    ap.add_argument("--control-estimate", choices=("observed", "cautious"), default="observed",
                    help="cautious adds half a flip to each count, so a rate seen as 0 of n is not taken as zero")
    ap.add_argument("--pass-repeats", type=int, default=1, help="continuations of each reached run the parent passed")
    ap.add_argument("--repeats", type=int, default=1, help="continuations per reached state where the parent's result varies")
    ap.add_argument("--per-generation", type=int, default=4, help="candidates proposed in one generation")
    ap.add_argument("--transfer-every", type=int, default=5, help="accepted rules per whole-run check on new tasks")
    ap.add_argument("--canary-calls", type=int, default=24, help="stored first requests re-asked each generation to watch for model drift")
    args = ap.parse_args()
    bank = Bank(args.bank)
    rng = random.Random(20261218)
    need = max(1, round(args.gain * bank.n / 100))
    alpha = args.alpha / max(1, args.decisions)
    rules = None
    if bank.areas != ["None"]:
        rules = dict(area_loss=args.area_loss, protected_losses=args.protected_losses, price_rise=args.price_rise,
                     pass_repeats=args.pass_repeats, marginal_price=args.marginal_price)
    bank.idle_free = args.idle_free
    if args.control:
        half = 0.5 if args.control_estimate == "cautious" else 0.0
        for name, g in json.loads(args.control.read_text())["by_situation"].items():
            fails = g["runs"] - g["stored_pass"]
            bank.flip[name] = ((g["pass_to_fail"] + half) / (g["stored_pass"] + 2 * half) if g["stored_pass"] else 0.0,
                               (g["fail_to_pass"] + half) / (fails + 2 * half) if fails else 0.0)
    kinds = []
    for s in SITUATIONS:
        reach = bank.by_first.get(s, [])
        effects = [(name, fix, harm, None) for name, fix, harm in EFFECTS]
        if rules and hidden_loss(bank, s):
            effects.append(("useful, one area loses 5 points", 0.4, 0.0, hidden_loss(bank, s)))
        for name, fix, harm, area_harm in effects:
            a = [reach_check(bank, s, fix, harm, need, alpha, rng, args.repeats, rules, area_harm) for _ in range(args.seeds)]
            main_only = [reach_check(bank, s, fix, harm, need, alpha, rng, args.repeats, None, area_harm) for _ in range(args.seeds)]
            w = [whole_check(bank, s, fix, harm, args.gain, rng, area_harm) for _ in range(max(200, args.seeds // 5))]
            kinds.append(dict(
                situation=s, effect=name, helps=fix > 0 and area_harm is None, hidden_loss=area_harm is not None,
                reach=len(reach), stored_failures=sum(not r["passed"] for r in reach),
                main_only_accept=round(sum(x["accepted"] for x in main_only) / len(main_only), 4),
                true_gain_points=round(true_gain(bank, s, fix, harm, rng, area_harm=area_harm), 2),
                reach_accept=round(sum(x["accepted"] for x in a) / len(a), 4),
                reach_tokens=round(sum(x["tokens"] for x in a) / len(a)),
                screened_free=round(sum(x["screened"] for x in a) / len(a), 4),
                whole_accept=round(sum(x["accepted"] for x in w) / len(w), 4),
                whole_tokens=round(sum(x["tokens"] for x in w) / len(w)),
            ))
    # A generation draws candidates evenly from every situation and effect above.
    first_call = sum(r["tokens"][0] for r in bank.runs) / bank.n
    canary = args.canary_calls * first_call
    transfer = len(bank.by_task) * WHOLE_ATTEMPTS * bank.mean_tokens
    mean = lambda k: sum(x[k] for x in kinds) / len(kinds)
    accepted = mean("reach_accept")
    good = sum(x["reach_accept"] for x in kinds if x["helps"] and x["true_gain_points"] >= args.gain) / len(kinds)
    small = sum(x["reach_accept"] for x in kinds if x["helps"] and x["true_gain_points"] < args.gain) / len(kinds)
    bad = sum(x["reach_accept"] for x in kinds if not x["helps"]) / len(kinds)
    w_accepted = mean("whole_accept")
    w_good = sum(x["whole_accept"] for x in kinds if x["helps"] and x["true_gain_points"] >= args.gain) / len(kinds)
    w_small = sum(x["whole_accept"] for x in kinds if x["helps"] and x["true_gain_points"] < args.gain) / len(kinds)
    w_bad = sum(x["whole_accept"] for x in kinds if not x["helps"]) / len(kinds)
    g = args.per_generation
    reach_gen = g * mean("reach_tokens") + canary + g * accepted * transfer / args.transfer_every
    whole_gen = g * mean("whole_tokens")
    summary = dict(
        runs=bank.n, stored_pass_rate=round(bank.rate, 4), mean_tokens_per_whole_run=round(bank.mean_tokens),
        needed_net_passes=need, candidates_per_generation=g, repeats=args.repeats, alpha=alpha, rules=rules,
        stored_tokens=bank.tokens, always_passed_families=sum(bank.stable.values()), measured_flip_rates=bank.flip,
        hidden_loss_accepted=[dict(situation=x["situation"], whole_rule=x["reach_accept"], main_comparison_only=x["main_only_accept"])
                              for x in kinds if x["hidden_loss"]],
        reach=dict(
            tokens_per_candidate=round(mean("reach_tokens")), tokens_per_generation=round(reach_gen),
            of_which_drift_canary=round(canary), of_which_transfer_share=round(g * accepted * transfer / args.transfer_every),
            accepted_per_candidate=round(accepted, 4), accepted_with_gain_at_least_threshold=round(good, 4),
            accepted_with_smaller_gain=round(small, 4), accepted_with_no_gain_or_harm=round(bad, 4),
            tokens_per_accepted_real_gain=round(reach_gen / (g * good)) if good else None,
            tokens_25_generations=round(25 * reach_gen), tokens_100_generations=round(100 * reach_gen),
        ),
        whole_runs=dict(
            tokens_per_candidate=round(mean("whole_tokens")), tokens_per_generation=round(whole_gen),
            accepted_per_candidate=round(w_accepted, 4), accepted_with_gain_at_least_threshold=round(w_good, 4),
            accepted_with_smaller_gain=round(w_small, 4), accepted_with_no_gain_or_harm=round(w_bad, 4),
            tokens_per_accepted_real_gain=round(whole_gen / (g * w_good)) if w_good else None,
            tokens_25_generations=round(25 * whole_gen), tokens_100_generations=round(100 * whole_gen),
        ),
        transfer_check_tokens=round(transfer), kinds=kinds,
    )
    args.out.write_text(json.dumps(summary, indent=1) + "\n")
    print(f"{bank.n} stored runs, pass rate {bank.rate:.3f}, {bank.mean_tokens:.0f} tokens per whole run, need {need} net passes")
    print(f"{'situation':26} {'effect':32} {'reach':>5} {'gain':>6} | {'accept':>7} {'no rule':>7} {'tokens':>9} | {'whole accept':>12} {'tokens':>9}")
    for x in kinds:
        print(f"{x['situation']:26} {x['effect']:32} {x['reach']:5d} {x['true_gain_points']:6.2f} | "
              f"{x['reach_accept']:7.3f} {x['main_only_accept']:7.3f} {x['reach_tokens']:9d} | {x['whole_accept']:12.3f} {x['whole_tokens']:9d}")
    for name in ("reach", "whole_runs"):
        print(name, json.dumps(summary[name]))


if __name__ == "__main__":
    main()
