#!/usr/bin/env python3
"""Simulate generations of regulated self-improvement under two ways of learning the parent's noise, and
three ways of running a candidate's continuations (generation-cost.md, Phases 2 to 4). No model.

    python3 -B reach_sim.py BANK OUT [--control control-summary.json] [--seeds 100] [--generations 25]

Noise:
  control   the current method: a one-time live control of the unchanged parent at generation one, and an
            agreement check (one whole-run check of parent and candidate), then the fixed rule.
  paired    no control. Each reached run is also continued by the parent with chance q (reach_noise), the
            posterior is updated, the decision uses posterior allowances, and every earlier acceptance is
            re-decided after each generation; one that no longer holds is rolled back with its descendants.

Continuations:
  full        every reached run is continued (the current rule)
  curtail     stop when no remaining outcome can change a hold (exact)
  early       curtail, and also accept once every reached pass has settled (exact; the e-value accept it
              replaced fired on wins alone, before any pass ran)
  sampled     every stored failure and protected pass, then a random sample of the other passes sized after
              them; the unrun passes count as the losses an exact hypergeometric bound allows (reach.sequential)

Everything that can be read from the bank is read from it (reach_cost.Bank). What the simulation assumes is
the true flip rate of the parent in each situation (--truth) and the candidate's effect, which is swept.
"""

import argparse
import json
from pathlib import Path
import random
import tempfile

import reach_cost as rc
import reach_noise as rn

TRUTHS = {
    # (chance a stored pass fails when continued again, chance a stored failure passes), per situation.
    "measured": None,  # the control summary's rates where measured, the bank's own estimate elsewhere
    "noisier": 2.0,    # every measured rate doubled (capped at 0.9): a model noisier than the prior says
    "asymmetric": "asymmetric",  # failures pass again half the time, passes rarely fail
}


def truth(bank, name, measured):
    situations = {r["after"][0] for r in bank.runs}
    rates = {}
    for s in situations:
        if s == "no_tool_call":
            continue
        if s in measured:
            lose, gain = measured[s]
        else:
            chance, rate = bank.redo.get(s, (0.0, 0.0))
            lose, gain = chance * (1 - rate), chance * rate
        if name == "noisier":
            lose, gain = min(0.9, 2 * lose), min(0.9, 2 * gain)
        elif name == "asymmetric":
            lose, gain = 0.05, 0.5
        rates[s] = (lose, gain)
    return rates


def entered(bank):
    """Make each situation's reach every run that entered it with another request still to come, as a
    situation rule reaches (rrsi.rules.evidence), instead of only the runs whose first reply left it. Each
    reached run is seen from the point it entered the situation: its later situations and calls only."""
    view = {}
    for r in bank.runs:
        for i, s in enumerate(r["after"][:-1]):
            if s in view and any(x is r for x in view[s]["origin"]):
                continue
            g = view.setdefault(s, dict(rows=[], origin=[]))
            g["origin"].append(r)
            g["rows"].append(dict(r, after=r["after"][i:], tokens=r["tokens"][i:]))
    for s, g in view.items():
        bank.by_first[s] = g["rows"]
    bank.entered = True


def stable_of(bank):
    return {t: all(r["passed"] for r in rows) for t, rows in bank.by_task.items()}


class Run:
    """One candidate judged inside its reach, with the counts redecide needs kept."""

    def __init__(self, bank, situation, fix, harm, area_harm, rng, need, alpha, opts, cal, model, stable):
        self.bank, self.s, self.rng = bank, situation, rng
        self.need, self.alpha, self.opts = need, alpha, opts
        self.cal, self.model, self.stable = cal, model, stable
        self.fix, self.harm, self.area_harm = fix, harm, area_harm
        self.tokens = self.continued = self.paired = self.pair_tokens = 0
        self.accepted = self.screened = False
        self.observations = []
        self.reached = []  # (situation, stored_pass, area, protected) for each settled reached run
        self.wins = self.losses = 0
        self.area_net = {}
        self.protected = 0
        self.stop = None
        self.sample_seen = {}
        self.planned_n = self.sampled_bound = None

    def allowances(self, planned):
        if self.opts.noise == "control":
            return None, (lambda a: self.opts.area_loss), self.opts.protected_losses
        post = {s: self.cal.posterior(self.model, s, self.bank.runs) for s in {x[0] for x in planned}}
        gain_p, area, prot = rn.allowances(planned, post, self.alpha, draws=self.opts.draws,
                                           seed=self.rng.randrange(1 << 30))
        return gain_p, (lambda a: area.get(a, 1)), prot

    def judge(self, gain_p, area_allow, prot_allow):
        net = self.wins - self.losses
        if net < self.need:
            return False
        if self.sampled_bound is not None:
            # Redecided from the sample's bound: the unrun passes still count as the losses it allows.
            return self.accepted
        if gain_p is not None:
            ok = gain_p(net) <= self.alpha
        else:
            ok = rc.sign_p(self.wins, self.losses) <= self.alpha
        return ok and all(v < area_allow(a) for a, v in self.area_net.items()) and self.protected <= prot_allow

    def go(self):
        bank, rng = self.bank, self.rng
        reach = list(bank.by_first.get(self.s, []))
        failures = sum(not r["passed"] for r in reach)
        if failures < self.need:
            self.screened = True
            return self
        planned = [(self.s, bool(r["passed"]), str(r.get("area")), bool(self.stable[r["task"]])) for r in reach]
        gain_p, area_allow, prot_allow = self.allowances(planned)
        order = reach[:]
        rng.shuffle(order)
        if self.opts.continuations != "full":
            order.sort(key=lambda r: 0 if not r["passed"] else 1 if self.stable[r["task"]] else 2)
        sampling = self.opts.continuations == "sampled"
        pool = [r for r in order if r["passed"] and (self.opts.sample_protected or not self.stable[r["task"]])] if sampling else []
        pool_ids = {id(r) for r in pool}
        if sampling:
            order = [r for r in order if id(r) not in pool_ids] + pool
        alpha_half = self.alpha / 2

        def test(w, l):
            return (gain_p(w - l) if gain_p is not None else rc.sign_p(w, l)) <= alpha_half

        planned_n = None
        drawn = broke = 0
        passes_left = sum(bool(r["passed"]) for r in reach)
        failures_left = failures
        area_failures_left = {}
        for r in reach:
            if not r["passed"]:
                area_failures_left[str(r.get("area"))] = area_failures_left.get(str(r.get("area")), 0) + 1
        for run in order:
            if sampling and id(run) in pool_ids and planned_n is None:
                planned_n = rn.sample_size(self.wins, self.losses, len(pool), self.need, alpha_half, test, self.opts.sample_slack)
                self.planned_n = planned_n
                if planned_n is None:
                    self.stop = "hold"
                    return self
                if planned_n == 0 and self._sample_advances(0, 0, pool, test, area_allow, prot_allow, alpha_half):
                    return self
            area = str(run.get("area"))
            inside = self.area_harm and area == self.area_harm[0]
            ok = bank.child(run, self.area_harm[2] if inside else self.fix, self.area_harm[1] if inside else self.harm, rng)
            self.tokens += bank.continuation_tokens(run, ok, rng)
            self.continued += 1
            self.reached.append((self.s, bool(run["passed"]), area, bool(self.stable[run["task"]])))
            if not run["passed"]:
                failures_left -= 1
                area_failures_left[area] -= 1
                self.wins += ok
                self.area_net[area] = self.area_net.get(area, 0) - ok
            else:
                lost = not ok
                self.losses += lost
                self.area_net[area] = self.area_net.get(area, 0) + lost
                self.protected += lost and self.stable[run["task"]]
                passes_left -= 1
                if id(run) in pool_ids:
                    drawn += 1
                    broke += lost
                    self.sample_seen.setdefault(area, [0, 0])
                    self.sample_seen[area][0] += 1
                    self.sample_seen[area][1] += lost
            if self.opts.noise == "paired":
                q = self.cal.pair_chance(self.model, self.s, bank.runs, bool(run["passed"]))
                if rng.random() < q:
                    again = bank.unchanged(run, rng)
                    self.pair_tokens += bank.continuation_tokens(run, again, rng)
                    self.paired += 1
                    self.observations.append((self.s, bool(run["passed"]), bool(again)))
            if self.opts.continuations == "full":
                continue
            if rn.settled_hold(self.wins, self.losses, failures_left, self.need, self.area_net, area_failures_left,
                               {a: area_allow(a) for a in set(self.area_net) | set(area_failures_left)},
                               self.protected, prot_allow):
                self.stop = "hold"
                return self
            if sampling and planned_n and drawn == planned_n and id(run) in pool_ids:
                if self._sample_advances(planned_n, broke, pool, test, area_allow, prot_allow, alpha_half):
                    return self
            if self.opts.continuations == "early" and rn.settled_advance(
                    self.wins, self.losses, passes_left, self.need, self.alpha,
                    (lambda w, l: gain_p(w - l)) if gain_p is not None else rc.sign_p,
                    self.area_net, {a: area_allow(a) for a in self.area_net}, self.protected, prot_allow):
                self.stop = "advance"
                break
        self.accepted = self.judge(gain_p, area_allow, prot_allow)
        return self

    def _sample_advances(self, n, broke, pool, test, area_allow, prot_allow, alpha_half):
        """The decision at the n-th sampled pass (reach.sequential's at_sample)."""
        bound = rn.hyper_upper(len(pool), n, broke, alpha_half)
        counted = self.losses - broke + bound
        if self.wins - counted < self.need or not test(self.wins, counted) or self.protected > prot_allow:
            return False
        sizes = {}
        for r in pool:
            sizes[str(r.get("area"))] = sizes.get(str(r.get("area")), 0) + 1
        estimate = dict(self.area_net)
        for a, size in sizes.items():
            ran, lost = self.sample_seen.get(a, (0, 0))
            estimate[a] = estimate.get(a, 0) + (lost / ran * (size - ran) if ran else 0.0)
        if any(v >= area_allow(a) for a, v in estimate.items()):
            return False
        self.stop, self.accepted, self.sampled_bound = "advance", True, bound
        return True

    def still_holds(self):
        """Redecide from the stored counts under the current posterior, at zero tokens."""
        if self.opts.noise == "control":
            return True
        gain_p, area_allow, prot_allow = self.allowances(self.reached)
        return self.judge(gain_p, area_allow, prot_allow)


def kinds(bank, rules):
    out = []
    for s in rc.SITUATIONS:
        for name, fix, harm in rc.EFFECTS:
            out.append((s, name, fix, harm, None))
        if rules and rc.hidden_loss(bank, s):
            out.append((s, "useful, one area loses 5 points", 0.4, 0.0, rc.hidden_loss(bank, s)))
    # In the entered view no_tool_call is not a state a rule acts in: the run ended there.
    return [k for k in out if bank.by_first.get(k[0]) and not (getattr(bank, "entered", False) and k[0] == "no_tool_call")]


def per_kind(bank, opts, rates, seeds, need, alpha, gains):
    """Each candidate kind judged `seeds` times on its own, under the fixed rule: acceptance and live tokens."""
    bank.flip = dict(rates)
    stable = stable_of(bank)
    out = []
    for s, name, fix, harm, area_harm in kinds(bank, True):
        rng = random.Random(f"{s}:{name}:{opts.continuations}")
        runs = [Run(bank, s, fix, harm, area_harm, rng, need, alpha, opts, None, "simulated", stable).go() for _ in range(seeds)]
        sampled = [r.planned_n for r in runs if r.planned_n is not None]
        out.append(dict(situation=s, effect=name, true_gain_points=round(gains[(s, name)], 2),
                        helps=fix > 0 and area_harm is None, hidden_loss=area_harm is not None,
                        accept=round(sum(r.accepted for r in runs) / seeds, 4),
                        tokens=round(sum(r.tokens for r in runs) / seeds),
                        continued=round(sum(r.continued for r in runs) / seeds, 1),
                        sample_n=round(sum(sampled) / len(sampled), 1) if sampled else None))
    return out


def lineage(bank, opts, rates, seed, gains, need, alpha):
    """One lineage of `generations` generations, `per_generation` candidates each, drawn evenly from every
    situation and effect. Returns the totals the summary averages."""
    rng = random.Random(seed)
    bank.flip = dict(rates)
    stable = stable_of(bank)
    with tempfile.TemporaryDirectory() as tmp:
        cal = rn.Calibration(Path(tmp) / "c.json")
        model = "simulated"
        cal.model(model, bank.runs)
        menu = kinds(bank, True)
        t = dict(real=0, small=0, bad=0, rollbacks=0, wasted_generations=0, continued=0, paired=0, candidates=0,
                 control_tokens=0, candidate_tokens=0, pair_tokens=0, transfer_tokens=0)
        by_generation = [0.0] * opts.generations
        if opts.noise == "control":
            # The live control: every run whose first reply acted is continued once by the parent; and the
            # agreement check, one whole-run check of the parent and one of a candidate.
            t["control_tokens"] = (sum(bank.continuation_tokens(r, bank.unchanged(r, rng), rng)
                                       for r in bank.runs if r["after"][0] != "no_tool_call")
                                   + 2 * len(bank.by_task) * rc.WHOLE_ATTEMPTS * bank.mean_tokens)
        accepted = []  # (generation, Run, helps)
        transfer = len(bank.by_task) * rc.WHOLE_ATTEMPTS * bank.mean_tokens
        for g in range(opts.generations):
            for _ in range(opts.per_generation):
                s, name, fix, harm, area_harm = menu[rng.randrange(len(menu))]
                run = Run(bank, s, fix, harm, area_harm, rng, need, alpha, opts, cal, model, stable).go()
                t["candidate_tokens"] += run.tokens
                t["pair_tokens"] += run.pair_tokens
                by_generation[g] += run.tokens + run.pair_tokens
                if g == 0:
                    t["_pair0"] = t.get("_pair0", 0) + run.pair_tokens
                t["continued"] += run.continued
                t["paired"] += run.paired
                t["candidates"] += 1
                for i, (sit, stored_pass, now) in enumerate(run.observations):
                    cal.observe(model, f"{g}:{t['candidates']}:{i}", sit, stored_pass, now, bank.runs)
                if run.accepted:
                    accepted.append((g, run, gains[(s, name)]))
                    # The transfer check owed after every acceptance (Phase 3: it is also the agreement check).
                    t["transfer_tokens"] += transfer
                    by_generation[g] += transfer
            if opts.noise == "paired":
                for i, (g0, run, _) in enumerate(accepted):
                    if not run.still_holds():
                        t["rollbacks"] += 1
                        t["wasted_generations"] += g - g0
                        accepted = accepted[:i]
                        break
        for _, run, gain in accepted:
            if run.fix > 0 and run.area_harm is None and gain >= opts.gain:
                t["real"] += 1
            elif run.fix > 0 and run.area_harm is None:
                t["small"] += 1
            else:
                t["bad"] += 1
        t["tokens"] = t["control_tokens"] + t["candidate_tokens"] + t["pair_tokens"] + t["transfer_tokens"]
        t["bad_per_candidate"] = t["bad"] / t["candidates"]
        by_generation[0] += t["control_tokens"]
        t["first_generation_tokens"] = by_generation[0]
        t["last_five_generations_mean_tokens"] = sum(by_generation[-5:]) / 5
        t["first_generation_pair_tokens"] = t.pop("_pair0", 0)
        return t


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("bank", type=Path)
    ap.add_argument("out", type=Path)
    ap.add_argument("--control", type=Path, help="control-summary.json: measured flip rates")
    ap.add_argument("--seeds", type=int, default=100)
    ap.add_argument("--generations", type=int, default=25)
    ap.add_argument("--per-generation", type=int, default=4)
    ap.add_argument("--gain", type=float, default=2.0)
    ap.add_argument("--alpha", type=float, default=0.05)
    ap.add_argument("--area-loss", type=int, default=2)
    ap.add_argument("--protected-losses", type=int, default=0)
    ap.add_argument("--draws", type=int, default=300, help="posterior-predictive draws per decision")
    ap.add_argument("--truths", default="measured,noisier,asymmetric")
    ap.add_argument("--continuations", default="full,curtail,early,sampled")
    ap.add_argument("--reach", choices=("first", "entered"), default="first",
                    help="entered: a situation reaches every run that entered it, as a situation rule does")
    ap.add_argument("--noises", default="control,paired")
    ap.add_argument("--sample-protected", action="store_true", help="sampled: pool the protected passes too")
    ap.add_argument("--per-kind", type=int, default=0, metavar="SEEDS",
                    help="instead of lineages, judge each candidate kind SEEDS times under the fixed rule")
    ap.add_argument("--sample-slack", type=int, default=0, help="sampled: size the sample to survive this many breaks")
    args = ap.parse_args()
    bank = rc.Bank(args.bank)
    if args.reach == "entered":
        entered(bank)
    measured = {}
    if args.control:
        for name, g in json.loads(args.control.read_text())["by_situation"].items():
            fails = g["runs"] - g["stored_pass"]
            measured[name] = (g["pass_to_fail"] / g["stored_pass"] if g["stored_pass"] else 0.0,
                              g["fail_to_pass"] / fails if fails else 0.0)
    need = max(1, round(args.gain * bank.n / 100))
    rng = random.Random(20261219)
    results = []
    for tname in args.truths.split(","):
        rates = truth(bank, tname, measured)
        bank.flip = dict(rates)
        gains = {(s, name): rc.true_gain(bank, s, fix, harm, rng, draws=200, area_harm=ah)
                 for s, name, fix, harm, ah in kinds(bank, True)}
        if args.per_kind:
            for cont in args.continuations.split(","):
                opts = argparse.Namespace(**dict(vars(args), noise="control", continuations=cont))
                for row in per_kind(bank, opts, rates, args.per_kind, need, args.alpha, gains):
                    row.update(truth=tname, continuations=cont)
                    results.append(row)
                    print(json.dumps(row), flush=True)
            continue
        for noise in args.noises.split(","):
            for cont in args.continuations.split(","):
                opts = argparse.Namespace(**dict(vars(args), noise=noise, continuations=cont))
                totals = [lineage(bank, opts, rates, seed, gains, need, args.alpha) for seed in range(args.seeds)]
                mean = {k: round(sum(x[k] for x in totals) / len(totals), 3) for k in totals[0]}
                mean.update(truth=tname, noise=noise, continuations=cont)
                results.append(mean)
                print(json.dumps(mean), flush=True)
    args.out.write_text(json.dumps(dict(bank=str(args.bank), runs=bank.n, need=need, seeds=args.seeds,
                                        generations=args.generations, per_generation=args.per_generation,
                                        results=results), indent=1) + "\n")


if __name__ == "__main__":
    main()
