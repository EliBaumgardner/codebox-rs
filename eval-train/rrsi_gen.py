#!/usr/bin/env python3
"""One generation of regulated self-improvement at the cost generation-cost.md plans, on any model the
kernel route can call.

A candidate is the parent's turn profile plus one situation rule (`when.<situation> = "message"`,
kernel_situation.rs). The harness binary does not change, so a candidate needs no build, and a rule changes
only requests made in its situation, so only the stored runs that met it are reached.

    rrsi_gen.py init BASE --bank BANK --binary RIG --profile TOML --evolve IDS --heldout IDS
    rrsi_gen.py generation BASE [--candidates 2] [--max-tokens N] [--proposer openai:URL:MODEL[:KEYFILE] | script:FILE]
    rrsi_gen.py status BASE

A generation, for each candidate:
  1. propose  one rule from the parent's evidence by situation and the mechanism ledger; a rule that repeats
              a rejected mechanism, names task details or breaks the profile syntax is refused for free
  2. screen   replay the evolve bank through the candidate at zero tokens (reach.py replay, screen)
  3. continue the reached runs live, the most decisive first, stopping once the decision is known, each
              also continued by the parent with the posterior's chance q (reach.py continue --sequential
              --pair-parent auto)
  4. learn    fold the parent's paired continuations into the model's noise posterior (reach.py calibrate)
  5. decide   with posterior allowances, recorded in the lineage, then re-decide the whole lineage
  6. on advance: the transfer check (the child's whole attempts on held-out tasks against the parent's
              stored ones; it is also the agreement observation), then inherit the bank.
"""

import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time
import urllib.request

import reach_kernel
from rrsi import objectives
from eval_suite import campaign

HERE = Path(__file__).resolve().parent
SITUATIONS = ("tools_no_edit", "edit_unchecked", "edit_public_fail", "edit_public_pass_finding", "edit_public_pass_clean")
MAX_RULE = 600
SIMILAR = 0.5  # word-set overlap at which a rule repeats a rejected mechanism in the same situation


def log(base, text):
    line = time.strftime("%Y-%m-%d %H:%M:%S ") + text
    print(line, flush=True)
    with (base / "summary.txt").open("a") as f:
        f.write(line + "\n")


def tool(*argv, check=True):
    """Runs reach.py or reach_kernel.py in this directory and returns its output."""
    proc = subprocess.run([sys.executable, "-B", *map(str, argv)], cwd=HERE, capture_output=True, text=True,
                          env=dict(os.environ, PYTHONDONTWRITEBYTECODE="1"))
    if check and proc.returncode:
        raise RuntimeError(f"{argv[0]} {argv[1]} failed: {proc.stderr[-1500:]}")
    return proc.stdout


# ---------- proposer: any model behind one call ----------

class Proposer:
    """`openai:URL:MODEL[:KEYFILE]` for any OpenAI-compatible endpoint (the local coder, or a provider behind
    the token proxy); `script:FILE` for a fixed list of replies, used to test the driver without a model."""

    def __init__(self, spec):
        self.spec = spec
        kind, _, rest = spec.partition(":")
        self.kind = kind
        if kind == "script":
            self.replies = json.loads(Path(rest).read_text())
        elif kind == "openai":
            parts = rest.rsplit(":", 2) if rest.count(":") >= 3 else rest.rsplit(":", 1)
            self.url, self.model = parts[0], parts[1]
            self.key = Path(parts[2]).read_text().strip() if len(parts) > 2 else ""
        else:
            raise ValueError(f"unknown proposer {spec}")
        self.asked = 0

    def ask(self, system, user):
        self.asked += 1
        if self.kind == "script":
            return json.dumps(self.replies[(self.asked - 1) % len(self.replies)]), {}
        body = dict(model=self.model, messages=[dict(role="system", content=system), dict(role="user", content=user)],
                    max_tokens=8192, temperature=0.7)
        req = urllib.request.Request(self.url.rstrip("/") + "/chat/completions", data=json.dumps(body).encode(),
                                     headers={"Authorization": "Bearer " + self.key, "Content-Type": "application/json"})
        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
        with opener.open(req, timeout=1500) as r:
            data = json.load(r)
        return data["choices"][0]["message"].get("content") or "", data.get("usage", {})


# ---------- evidence and checks ----------

def entered(run):
    """The situations a stored run entered, in order, as a rule would see them."""
    seen, out = None, []
    for s in run["after"]:
        if s != seen and s in SITUATIONS:
            out.append(s)
        seen = s
    return out


def evidence(bank_runs):
    lines = [f"The current harness passed {sum(r['passed'] for r in bank_runs)} of {len(bank_runs)} stored attempts."]
    for s in SITUATIONS:
        hit = [r for r in bank_runs if s in entered(r)]
        if not hit:
            lines.append(f"- {s}: entered by no attempt.")
            continue
        passed = sum(r["passed"] for r in hit)
        lines.append(f"- {s}: entered by {len(hit)} attempts, {passed} of them passed, {len(hit) - passed} failed.")
        fails = [r for r in hit if not r["passed"]][:3]
        for r in fails:
            lines.append("    failed path: " + " > ".join(r["after"]))
    return "\n".join(lines)


def blocked_terms(tasks):
    terms = set()
    for t in tasks:
        terms.add(t["id"])
        terms.update(Path(e).name for e in t["editable"])
        terms.update(Path(e).stem for e in t["editable"] if len(Path(e).stem) > 4)
        terms.update(re.findall(r"\b[A-Za-z]+_[A-Za-z_]+\b|\b[a-z]+[A-Z]\w+\b|\b[A-Z][a-z]+[A-Z]\w+\b", t["prompt"]))
    return {x for x in terms if x and x not in SITUATIONS}


def words(text):
    return set(re.findall(r"[a-z]+", text.lower()))


def similar(a, b):
    wa, wb = words(a), words(b)
    return len(wa & wb) / max(1, len(wa | wb))


def check_rule(body, parent_rules, ledger, blocked):
    """Why a proposed rule is refused before any run, or None."""
    if not isinstance(body, dict):
        return "reply is not a JSON object"
    s, msg = body.get("situation"), body.get("message")
    if s not in SITUATIONS:
        return f"unknown situation {s!r}"
    if not isinstance(msg, str) or not msg.strip():
        return "empty message"
    msg = msg.strip()
    if len(msg) > MAX_RULE:
        return f"message longer than {MAX_RULE} characters"
    if any(ord(ch) > 126 or (ord(ch) < 32 and ch != "\n") for ch in msg) or '"' in msg or "\\" in msg:
        return "unsupported characters (plain ASCII without quotes or backslashes)"
    try:
        objectives.rule_objective(s, msg)
    except ValueError as exc:
        return str(exc)
    if any(not isinstance(body.get(k), str) or not body[k].strip()
           for k in ("mechanism", "alternative", "prediction", "risk", "falsifier")):
        return "missing mechanism, alternative, prediction, risk or falsifier"
    if parent_rules.get(s, "").strip() == msg:
        return "the parent already has this rule"
    leaked = sorted(t for t in blocked if re.search(r"(?<![A-Za-z0-9_])" + re.escape(t) + r"(?![A-Za-z0-9_])", msg))
    if leaked:
        return "names task-specific terms " + ", ".join(leaked[:5])
    for e in ledger:
        if e.get("situation") == s and e.get("outcome") != "advance" and e.get("message") \
                and similar(e["message"], msg) >= SIMILAR:
            return f"repeats the mechanism rejected in generation {e['generation']} ({e['outcome']})"
    return None


def rules_of(profile_text):
    out = {}
    for line in profile_text.splitlines():
        k, sep, v = line.partition("=")
        if sep and k.strip().startswith("when."):
            out[k.strip()[5:]] = v.strip()[1:-1].replace("\\n", "\n")
    return out


def with_rule(profile_text, situation, message):
    """The parent's profile with this situation's rule set to `message`."""
    lines = [line for line in profile_text.splitlines() if not line.strip().startswith(f"when.{situation}")]
    lines.append(f'when.{situation} = "{message.replace(chr(10), chr(92) + "n")}"')
    return "\n".join(lines) + "\n"


def propose(base, gen_dir, proposer, state, ledger, bank_runs, tasks, n):
    path = gen_dir / f"proposal-{n}.json"
    if path.exists():
        return campaign.read(path)
    parent_text = Path(state["profile"]).read_text()
    parent_rules = rules_of(parent_text)
    system = (
        "You improve codebox-rig, a C++ repair agent, by writing one situation rule: a short message the agent "
        "reads at the moment it enters a situation. Rules reach only attempts that enter their situation. "
        "Give general guidance only: never mention specific tasks, files or identifiers."
    )
    past = "\n".join(f"Generation {e['generation']}: {e.get('situation')}: {e.get('message', '')[:160]!r} -> "
                     f"{e['outcome']} ({'; '.join(e.get('reasons', []))[:160]})" for e in ledger[-10:]) or "None yet."
    current = "\n".join(f"{s}: {m!r}" for s, m in parent_rules.items()) or "No rules yet."
    user = (
        "Situations:\n"
        "- tools_no_edit: tools ran and no file has been edited yet\n"
        "- edit_unchecked: a file was edited and sh check.sh has not run since\n"
        "- edit_public_fail: sh check.sh ran after the last edit and failed\n"
        "- edit_public_pass_finding: it passed and a post-edit check reported a finding\n"
        "- edit_public_pass_clean: it passed with no finding\n\n"
        f"Current rules:\n{current}\n\nEvidence from the current harness:\n{evidence(bank_runs)}\n\n"
        f"Earlier generations (do not repeat a rejected mechanism):\n{past}\n\n"
        f"Constraints: plain ASCII, no quotes or backslashes, at most {MAX_RULE} characters. Prefer a situation "
        "entered by many attempts that often fail. Reply with one JSON object and nothing else: "
        '{"situation": "one of the names above", "message": "what the agent reads", '
        '"mechanism": "a few words naming how it should help", "alternative": "rival cause", "risk": "possible loss", '
        '"hypothesis": "which failure pattern it targets and why it should help", '
        '"prediction": "what should change in the results", "falsifier": "what result would show it does not help"}'
    )
    blocked = blocked_terms(tasks)
    attempts = []
    for _ in range(2):
        started = time.monotonic()
        try:
            text, usage = proposer.ask(system, user)
        except Exception as exc:  # noqa: BLE001
            attempts.append(dict(error=f"{type(exc).__name__} {str(exc)[:200]}"))
            continue
        record = dict(seconds=round(time.monotonic() - started, 1), usage=usage, raw=text[-6000:])
        try:
            body = json.loads(text[text.index("{"): text.rindex("}") + 1])
        except Exception as exc:  # noqa: BLE001
            body = None
            record["problem"] = f"unparseable reply: {type(exc).__name__}"
        if body is not None:
            record["problem"] = check_rule(body, parent_rules, ledger, blocked)
        attempts.append(record)
        if body is not None and record["problem"] is None:
            result = dict(ok=True, attempts=attempts, **{k: str(body.get(k, "")).strip() for k in
                          ("situation", "message", "mechanism", "hypothesis", "prediction", "falsifier", "risk", "alternative")})
            result["profile"] = with_rule(parent_text, result["situation"], result["message"])
            campaign.write(path, result)
            return result
    result = dict(ok=False, attempts=attempts)
    campaign.write(path, result)
    return result


# ---------- the generation ----------

def init(args):
    base = args.base.resolve()
    base.mkdir(parents=True)
    evolve, heldout = args.evolve.split(","), args.heldout.split(",")
    if set(evolve) & set(heldout):
        raise ValueError("overlapping development and transfer sets")
    reach_kernel.subset(args.bank, base / "bank-g0", evolve)
    reach_kernel.subset(args.bank, base / "heldout-g0", heldout)
    tool("reach.py", "bank", base / "bank-g0", base / "bank-g0.json")
    tool("reach.py", "bank", base / "heldout-g0", base / "heldout-g0.json")
    profile = base / "profile-g0.toml"
    profile.write_text(Path(args.profile).read_text())
    state = dict(generation=0, binary=str(Path(args.binary).resolve()), profile=str(profile),
                 bank=str(base / "bank-g0"), bank_json=str(base / "bank-g0.json"),
                 heldout=str(base / "heldout-g0"), heldout_json=str(base / "heldout-g0.json"),
                 calibration=str(base / "calibration.json"), lineage=str(base / "lineage.json"),
                 ledger=str(base / "ledger.json"), evolve=evolve, heldout_tasks=heldout,
                 plan=str(Path(args.bank).resolve() / "plan.json"))
    campaign.write(base / "state.json", state)
    campaign.write(base / "ledger.json", [])
    log(base, f"initialised: {len(campaign.read(base / 'bank-g0.json')['runs'])} evolve runs, "
              f"{len(campaign.read(base / 'heldout-g0.json')['runs'])} held-out runs")


def transfer(base, state, gen_dir, profile, repeats):
    """The child's whole attempts on held-out tasks against the parent's stored ones."""
    out = gen_dir / "transfer"
    tool("reach_kernel.py", "record", state["plan"], out, "--binary", state["binary"], "--profile", profile,
         "--tasks", ",".join(state["heldout_tasks"]), "--repeats", repeats, "--keep-requests")
    child = [e for e in campaign.read(out / "ledger.json")]
    parent = campaign.read(Path(state["heldout_json"]))["runs"]
    n1, n2 = max(1, len(child)), max(1, len(parent))
    c_rate = sum(e["status"] == "pass" for e in child) / n1
    p_rate = sum(r["passed"] for r in parent) / n2
    # The reach verdict says the child is no worse. Whole runs disagree only if the child falls below the parent
    # by more than two-proportion noise at 95% (one-sided), pooled over both samples.
    pooled = (c_rate * n1 + p_rate * n2) / (n1 + n2)
    bound = 1.645 * (pooled * (1 - pooled) * (1 / n1 + 1 / n2)) ** 0.5
    return dict(child_runs=len(child), child_rate=round(c_rate, 4), parent_runs=len(parent), parent_rate=round(p_rate, 4),
                noise_bound=round(bound, 4), tokens=sum(e.get("tokens", 0) for e in child),
                agrees=p_rate - c_rate <= bound)


def keep_keys(bank, out, keys):
    """A bank holding only the named attempts, sharing their folders."""
    bank = bank.resolve()
    (out / "trials").mkdir(parents=True)
    ledger = [e for e in campaign.read(bank / "ledger.json") if e["key"] in keys]
    for e in ledger:
        (out / "trials" / e["key"]).symlink_to((bank / "trials" / e["key"]).resolve())
    campaign.write(out / "plan.json", campaign.read(bank / "plan.json"))
    campaign.write(out / "ledger.json", ledger)


def generation(args):
    base = args.base.resolve()
    paired = args.baseline == "parent"
    if paired and args.pair_parent not in ("1", "1.0"):
        raise ValueError("paired comparison requires --pair-parent 1")
    allowances = "fixed" if paired else "posterior"
    state = campaign.read(base / "state.json")
    ledger = campaign.read(Path(state["ledger"]))
    g = state["generation"] + 1
    gen_dir = base / f"g{g:02d}"
    gen_dir.mkdir(exist_ok=True)
    proposer = Proposer(args.proposer)
    bank_runs = campaign.read(Path(state["bank_json"]))["runs"]
    plan = campaign.read(Path(state["bank"]) / "plan.json")
    tasks = plan["tasks"]
    if paired:
        parent_replay = gen_dir / "unchanged"
        tool("reach.py", "replay", state["bank"], parent_replay, "--binary", state["binary"],
             "--profile", state["profile"], "--jobs", "1")
    started = time.monotonic()
    log(base, f"generation {g}: parent profile {state['profile']}")
    advanced = None
    for n in range(1, args.candidates + 1):
        t0 = time.monotonic()
        p = propose(base, gen_dir, proposer, state, ledger, bank_runs, tasks, n)
        entry = dict(generation=g, candidate=n, outcome=None, reasons=[], proposer=args.proposer)
        if not p["ok"]:
            # A proposal step that yields no usable rule is broken, not a result (corrections.md section 9).
            entry.update(outcome="broken", reasons=[a.get("problem") or a.get("error") for a in p["attempts"]])
            ledger.append(entry)
            campaign.write(Path(state["ledger"]), ledger)
            log(base, f"  candidate {n}: the proposer gave no usable rule in {len(p['attempts'])} tries: "
                      f"{entry['reasons']}; generation stopped")
            raise SystemExit(f"proposal step broken: {entry['reasons']}")
        entry.update({k: p[k] for k in ("situation", "message", "mechanism", "hypothesis", "prediction", "falsifier", "risk", "alternative")})
        profile = gen_dir / f"candidate-{n}.toml"
        lock = objectives.freeze(entry, {"profile.toml": Path(state["profile"]).read_text()},
                                 {"profile.toml": p["profile"]},
                                 dict(executable=objectives.digest(Path(state["binary"])), index=objectives.digest(bank_runs),
                                      limits=args.max_tokens, schedule=[args.seed, g, n], baseline=args.baseline,
                                      controller=objectives.digest(Path(__file__)), worker=plan.get("image"),
                                      model=plan.get("solver"), scorer=objectives.digest(Path(objectives.__file__))))
        lock_path = gen_dir / f"objective-{n}.json"
        if lock_path.exists():
            objectives.verify(campaign.read(lock_path), lock["sha256"])
        else:
            objectives.save(lock_path, lock)
        entry["objective_lock"] = lock["sha256"]
        profile.write_text(p["profile"])
        log(base, f"  candidate {n}: {p['situation']}: {p['message'][:120]!r}")
        replay = gen_dir / f"replay-{n}"
        if not (replay / "replay.json").exists():
            tool("reach.py", "replay", state["bank"], replay, "--binary", state["binary"], "--profile", profile,
                 "--jobs", "1")
        screen = json.loads(tool("reach.py", "screen", state["bank_json"], replay / "replay.json", gen_dir / f"screen-{n}.json"))
        # The rule must change exactly the runs that entered its situation, first at the entry: anything else
        # means the kernel and the bank disagree on situations and nothing after this can be trusted.
        expect = {r["key"]: r["after"].index(p["situation"]) + 1 for r in bank_runs if p["situation"] in r["after"][:-1]}
        got = {r["key"]: r["at"] for r in campaign.read(replay / "replay.json")["rows"] if r["at"] is not None}
        if screen["errors"] or screen["runs"] != len(bank_runs):
            raise ValueError("invalid or incomplete replay")
        if expect != got:
            wrong = sorted(set(expect.items()) ^ set(got.items()))[:6]
            log(base, f"    replay disagrees with the bank's situations: {wrong}; generation stopped")
            raise SystemExit("situation rule reach does not match the bank")
        need = max(1, round(args.gain * len(bank_runs) / 100))
        failures = sum(g_["stored_failures"] for g_ in screen["by_situation"].values())
        entry["reach"] = screen["reach"]
        log(base, f"    screen: reach {screen['reach']} of {screen['runs']}, stored failures {failures}, need {need}")
        possible = screen["reach"] if paired else failures
        if paired:
            from math import ceil, log2
            need = max(need, ceil(log2(args.candidates / .05)))
        if possible < need:
            entry.update(outcome="screened", reasons=[f"reach holds {possible} possible wins, needs {need}"])
        else:
            cont = gen_dir / f"continue-{n}"
            tool("reach.py", "continue", state["bank"], cont, "--binary", state["binary"], "--profile", profile,
                 "--jobs", "1", "--record", "--max-tokens", args.max_tokens, "--seed", f"{args.seed}:{g}:{n}",
                 "--bank", state["bank_json"], "--pair-parent", args.pair_parent, "--calibration", state["calibration"],
                 "--sequential", replay / "replay.json", "--allowances", allowances, "--decisions", args.candidates if paired else 1, "--gain", args.gain,
                 "--baseline", args.baseline,
                 *(["--parent-replay", parent_replay / "replay.json"] if paired else []))
            if not paired:
                tool("reach.py", "calibrate", state["bank_json"], cont / "continue.json", state["calibration"])
            verdict = json.loads(tool("reach.py", "decide", state["bank_json"], cont / "continue.json",
                                      gen_dir / f"decision-{n}.json", "--allowances", allowances, "--decisions", args.candidates if paired else 1,
                                      "--calibration", state["calibration"], "--lineage", state["lineage"],
                                      "--gain", args.gain, "--parent-replay", (parent_replay if paired else replay) / "replay.json",
                                      "--baseline", args.baseline))
            redecided = json.loads(tool("reach.py", "redecide", state["lineage"], state["calibration"]))
            cont_data = campaign.read(cont / "continue.json")
            entry.update(outcome=verdict["decision"], shadow=verdict.get("shadow"), reasons=verdict["reasons"], wins=verdict["wins"],
                         losses=verdict["losses"], live_tokens=cont_data["live_tokens"], paired=cont_data.get("paired"),
                         stop=cont_data.get("stop"), rolled_back_at=redecided.get("rolled_back_at"))
            log(base, f"    decision {verdict['decision']}: wins {verdict['wins']} losses {verdict['losses']} "
                      f"live tokens {cont_data['live_tokens']} paired {cont_data.get('paired')} {verdict['reasons']}")
            if not paired and verdict["decision"] == "advance" and advanced is None and not redecided.get("rolled_back_at"):
                advanced = (n, profile, cont)
        entry["seconds"] = round(time.monotonic() - t0, 1)
        ledger.append(entry)
        campaign.write(Path(state["ledger"]), ledger)
    if advanced:
        n, profile, cont = advanced
        check = transfer(base, state, gen_dir, profile, args.transfer_repeats)
        log(base, f"  transfer check: child {check['child_rate']} on {check['child_runs']} held-out attempts, "
                  f"parent {check['parent_rate']}; agrees {check['agrees']}")
        chosen = next(e for e in ledger if e["generation"] == g and e["candidate"] == n)
        chosen["transfer"] = check
        if not check["agrees"]:
            chosen["outcome"] = "transfer_hold"
            campaign.write(Path(state["ledger"]), ledger)
            raise SystemExit("transfer disagrees, retaining parent")
        new_bank = base / f"bank-g{g}"
        tool("reach.py", "inherit", state["bank"], cont, new_bank)
        tool("reach.py", "bank", new_bank, base / f"bank-g{g}.json")
        new_profile = base / f"profile-g{g}.toml"
        new_profile.write_text(profile.read_text())
        state.update(profile=str(new_profile), bank=str(new_bank), bank_json=str(base / f"bank-g{g}.json"))
    state["generation"] = g
    campaign.write(base / "state.json", state)
    campaign.write(Path(state["ledger"]), ledger)
    log(base, f"generation {g} done in {round(time.monotonic() - started)} s; parent {state['profile']}")


def status(args):
    base = args.base.resolve()
    state = campaign.read(base / "state.json")
    print(json.dumps(dict(state=state, ledger=campaign.read(Path(state["ledger"]))), indent=1))


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="action", required=True)
    p = sub.add_parser("init")
    p.add_argument("base", type=Path)
    p.add_argument("--bank", type=Path, required=True)
    p.add_argument("--binary", required=True)
    p.add_argument("--profile", required=True)
    p.add_argument("--evolve", required=True)
    p.add_argument("--heldout", required=True)
    p = sub.add_parser("generation")
    p.add_argument("base", type=Path)
    p.add_argument("--candidates", type=int, default=2)
    p.add_argument("--max-tokens", type=int, default=3_000_000, help="live tokens per candidate")
    p.add_argument("--gain", type=float, default=2.0)
    p.add_argument("--seed", type=int, default=20261219)
    p.add_argument("--transfer-repeats", type=int, default=2)
    p.add_argument("--pair-parent", default="auto",
                   help="chance of also continuing the parent from each reached state, or 'auto'; 1 when the bank was "
                        "rebuilt from traces without the model's reasoning (reach_derive.py), so every continuation "
                        "has its own unchanged-parent control")
    p.add_argument("--baseline", choices=("stored", "parent"), default="stored",
                   help="what each continued run is compared with: the stored outcome, or its paired parent "
                        "continuation; parent (with --pair-parent 1) for a bank rebuilt by reach_derive.py")
    p.add_argument("--proposer", default="openai:http://127.0.0.1:8080/v1:coder:/etc/codebox-model/evaluator.key")
    p = sub.add_parser("status")
    p.add_argument("base", type=Path)
    args = ap.parse_args()
    if args.action == "init":
        return init(args)
    if args.action == "status":
        return status(args)
    if os.environ.get("CODEBOX_EVAL_DESKTOP") != "1":
        ap.error("requires the isolated desktop evaluator (CODEBOX_EVAL_DESKTOP=1)")
    generation(args)


if __name__ == "__main__":
    main()
