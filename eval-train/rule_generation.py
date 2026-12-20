#!/usr/bin/env python3
"""Ask a model for one situation rule, check it, and give the reason back when it is unusable.

    python3 -B rule_generation.py facts BANK FACTS --need N [--control control-summary.json] [--alpha 0.05]
    python3 -B rule_generation.py propose OUT --facts FACTS --need N [--ceiling TOKENS] [--history H] [--blocked B] [--tries 3]

`facts` writes `rrsi.rules.evidence` of the parent's bank: per situation its reach, what the unchanged
harness did when continued again from it (the same-state control), and the live tokens a test there costs.
`propose` writes, in the new folder OUT:
  call-<i>.request.json, call-<i>.json   each model call and its raw reply
  rule.json, profile.toml                the accepted rule and the turn-profile line the harness reads
  usage.json                             tokens per call in the provider's own units

An answer that cannot be a rule (wrong fields, a situation whose reach holds too few failures, a message
that names a project or a grader, a repeat) is not built: its reason goes back to the model, up to --tries
calls. When every try is unusable the step has failed and the script exits non-zero.
The model is reached through `luna/cli_host.py` in proposal mode; another provider needs only another `ask`.
"""

import argparse
import json
import shutil
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from luna import cli_host  # noqa: E402
from rrsi import rules, objectives  # noqa: E402


def ask_luna(req, out, label):
    (out / f"{label}.request.json").write_text(json.dumps(req, indent=1))
    raw = cli_host.invoke(dict(req, key=label, timeout=240), shutil.which("codex"), None, None)
    (out / f"{label}.json").write_text(json.dumps(dict(response=raw, host=cli_host.identity(), time=time.time()), indent=1))
    if raw.get("error") or raw.get("exit"):
        raise SystemExit(f"{label}: model call failed: {raw.get('error') or raw.get('exit')}")
    u = [e["usage"] for e in raw["events"] if e["type"] == "turn.completed"][0]
    usage = dict(input=u["input_tokens"] - u["cached_input_tokens"], cached=u["cached_input_tokens"],
                 output=u["output_tokens"], seconds=round(raw["seconds"], 1))
    return raw.get("answer") or "", usage


def propose(args, ask=ask_luna):
    out = args.out
    out.mkdir(parents=True, exist_ok=False)
    facts = json.loads(args.facts.read_text())
    history = json.loads(args.history.read_text()) if args.history else []
    blocked = json.loads(args.blocked.read_text()) if args.blocked else []
    usage, feedback = {}, None
    for i in range(args.tries):
        label = f"call-{i}"
        req = rules.request(facts, history, args.need, feedback, getattr(args, "ceiling", None))
        answer, usage[label] = ask(req, out, label)
        try:
            body = json.loads(answer)
            rule = rules.check(body, facts, history, args.need, blocked, getattr(args, "ceiling", None))
        except ValueError as e:  # json.JSONDecodeError is a ValueError
            feedback = f"{e}. Your answer was: {answer[:800]}"
            print(f"{label}: refused: {e}", flush=True)
            continue
        bindings = {"facts": objectives.digest(args.facts), "need": args.need,
                    "ceiling": getattr(args, "ceiling", None), "scorer": objectives.digest(Path(objectives.__file__))}
        lock = objectives.freeze(rule, {"profile.toml": ""}, {"profile.toml": rules.profile(rule)}, bindings)
        objectives.save(out / "objective.json", lock)
        (out / "rule.json").write_text(json.dumps(dict(rule, call=label), indent=1))
        (out / "profile.toml").write_text(rules.profile(rule))
        (out / "usage.json").write_text(json.dumps(usage, indent=1))
        print(f"{label}: rule for {rule['situation']}: {rule['message']}", flush=True)
        return rule
    (out / "usage.json").write_text(json.dumps(usage, indent=1))
    raise SystemExit(f"no usable rule in {args.tries} calls; last reason: {feedback}")


FINAL = "not continued: without a rule the harness only asks for the closing report here, so the saved files and grade are already final"


def measured_from(control):
    """What the unchanged harness did when continued again from each situation, in words and as the share
    of stored passes it lost. The clean state is never continued without a rule: its grade is final."""
    out = {"edit_public_pass_clean": dict(text=FINAL, pass_loss=0.0)}
    if control is None:
        return out
    for name, g in json.loads(control.read_text())["by_situation"].items():
        fails = g["runs"] - g["stored_pass"]
        if g["pass_to_fail"] == 0 and g["fail_to_pass"] == 0:
            text = f"continued again from this state: the grade held in {g['runs']} of {g['runs']} runs"
        else:
            text = f"continued again from this state: {g['pass_to_fail']} of {g['stored_pass']} stored passes failed"
            if fails:
                text += f" and {g['fail_to_pass']} of {fails} stored failures passed"
        out[name] = dict(text=text, pass_loss=g["pass_to_fail"] / g["stored_pass"] if g["stored_pass"] else None)
    return out


def facts(args):
    runs = json.loads(args.bank.read_text())["runs"]
    out = rules.evidence(runs, measured_from(args.control), args.need, args.alpha)
    args.out.write_text(json.dumps(out, indent=1) + "\n")
    for x in out["situations"]:
        cost = x["live_tokens_to_test"]
        print(f"{x['situation']:26} reach {x['runs_a_rule_reaches']:4d}  failures {x['stored_failures_in_reach']:3d}  "
              f"all reached {cost['all_reached']:>10,}  cheapest valid {cost['cheapest_valid'] if cost['cheapest_valid'] is not None else 'none':>10}")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    p = sub.add_parser("propose")
    p.add_argument("out", type=Path)
    p.add_argument("--facts", type=Path, required=True)
    p.add_argument("--need", type=int, required=True, help="net passes the decision needs")
    p.add_argument("--history", type=Path, help="JSON list of rejected attempts")
    p.add_argument("--blocked", type=Path, help="JSON list of project-specific names the answer may not hold")
    p.add_argument("--tries", type=int, default=3)
    p.add_argument("--ceiling", type=int, help="live tokens the test may spend; a rule whose cheapest test exceeds it is refused")
    p = sub.add_parser("facts")
    p.add_argument("bank", type=Path, help="bank.json of the parent's stored record")
    p.add_argument("out", type=Path)
    p.add_argument("--need", type=int, required=True, help="net passes the decision needs")
    p.add_argument("--control", type=Path, help="control-summary.json of the same-state control")
    p.add_argument("--alpha", type=float, default=0.05)
    args = ap.parse_args()
    facts(args) if args.cmd == "facts" else propose(args)


if __name__ == "__main__":
    main()
