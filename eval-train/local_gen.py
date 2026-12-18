"""Multi-generation development loop on the local coder. Development only; installs nothing.

Each generation the local coder proposes one rewrite of its own workspace system prompt
(KERNEL_WORKSPACE_PROMPT in crates/codebox-rig-adapter/src/kernel_run.rs) from summaries of the
current parent's failures on the evolve tasks. The child is built from the frozen H0 source with
only that constant replaced, then child and parent run on the same evolve tasks. A fixed rule
decides whether the child becomes the parent. At the start and every HELDOUT_EVERY generations,
H0 and the current parent run on held-out tasks the proposer never sees. That held-out series is
the measurement of improvement across generations.

Stops before the next reservation on: a STOP file, the generation limit, model identity change,
low disk, repeated invalid attempts, or repeated generations without a buildable child.
Rerunning the same command resumes: finished attempts are replayed, never re-dispatched.
"""

import argparse
import fcntl
import json
import os
import random
import re
import shutil
import subprocess
import time
import urllib.request
from pathlib import Path

from eval_suite import campaign as c, workers
from efficiency import audit, run, transport
from luna import protocol
from luna.__main__ import verified_controls

SEED = 20261218
PER_AREA = 3  # evolve and held-out tasks per area, disjoint
HELDOUT_EVERY = 3
TOOLS = ("`list`", "`search`", "`read`", "`change_directory`", "`edit`", "`write`", "`shell`", "`session_state`")
CONST = "pub const KERNEL_WORKSPACE_PROMPT: &str = "
KERNEL = "crates/codebox-rig-adapter/src/kernel_run.rs"
MAX_PROMPT = 2400
RULE = (
    "Accept the child when, over tasks where both attempts graded, it passes at least 2 more than "
    "the parent, has no more missing edits, and uses at most 1.25 times the parent's tokens."
)


def log(base, text):
    line = time.strftime("%Y-%m-%d %H:%M:%S ") + text
    print(line, flush=True)
    with (base / "summary.txt").open("a") as f:
        f.write(line + "\n")


# ---------- source and build ----------

def h0_prompt(src):
    text = (src / KERNEL).read_text()
    start = text.index(CONST) + len(CONST)
    end = text.index('";\n', start)
    literal = text[start:end]
    if not literal.startswith('"'):
        raise ValueError("unexpected prompt literal")
    value = re.sub(r"\\\n\s*", "", literal[1:])
    if "\\" in value or '"' in value:
        raise ValueError("unhandled escape in H0 prompt")
    return value


def substitute(src, prompt):
    text = (src / KERNEL).read_text()
    start = text.index(CONST)
    end = text.index('";\n', start) + 3
    return text[:start] + CONST + 'r#"' + prompt + '"#;\n' + text[end:]


def build(base, prompt, dest):
    """Build codebox-rig from H0 source with the prompt replaced. Returns the binary or None."""
    binary = dest / "codebox-rig"
    if binary.exists():
        return binary
    work = base / "build"
    (work / KERNEL).write_text(substitute(base / "src-h0", prompt))
    env = dict(os.environ, PATH=str(Path.home() / ".cargo/bin") + ":" + os.environ["PATH"])
    with (dest / "build.log").open("w") as out:
        done = subprocess.run(
            ["cargo", "build", "--release", "--offline", "-p", "codebox-cli", "--bin", "codebox-rig",
             "--target-dir", str(base / "target")],
            cwd=work, env=env, stdout=out, stderr=subprocess.STDOUT, timeout=3600,
        )
    if done.returncode != 0:
        return None
    shutil.copy2(base / "target/release/codebox-rig", binary)
    return binary


# ---------- proposer ----------

def chat(messages, key, timeout=1500):
    body = dict(model="coder", messages=messages, max_tokens=8192, temperature=0.7)
    req = urllib.request.Request(
        "http://127.0.0.1:8080/v1/chat/completions",
        data=json.dumps(body).encode(),
        headers={"Authorization": "Bearer " + key, "Content-Type": "application/json"},
    )
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    with opener.open(req, timeout=timeout) as r:
        data = json.load(r)
    return data["choices"][0]["message"].get("content") or "", data.get("usage", {})


def blocked_terms(tasks, h0):
    terms = set()
    for t in tasks:
        terms.add(t["id"])
        terms.update(Path(e).name for e in t["editable"])
        terms.update(Path(e).stem for e in t["editable"] if len(Path(e).stem) > 4)
        terms.update(re.findall(r"\b[A-Za-z]+_[A-Za-z_]+\b|\b[a-z]+[A-Z]\w+\b|\b[A-Z][a-z]+[A-Z]\w+\b", t["prompt"]))
    return {x for x in terms if x and x not in h0}


def check_prompt(new, parent, blocked):
    if not isinstance(new, str):
        return "prompt is not text"
    new = new.strip()
    if new == parent.strip():
        return "unchanged prompt"
    if len(new) > MAX_PROMPT:
        return f"prompt longer than {MAX_PROMPT} characters"
    if '"#' in new or any(ord(ch) > 126 or (ord(ch) < 32 and ch != "\n") for ch in new):
        return "unsupported characters"
    missing = [t for t in TOOLS if t not in new]
    if missing:
        return "dropped tool names " + ", ".join(missing)
    leaked = sorted(t for t in blocked if re.search(r"(?<![A-Za-z0-9_])" + re.escape(t) + r"(?![A-Za-z0-9_])", new))
    if leaked:
        return "names task-specific terms " + ", ".join(leaked[:5])
    return None


def actions(dest):
    try:
        trace = audit.lines(dest / "trace.jsonl")
    except Exception:
        return "trace unavailable"
    seq = []
    for event in trace:
        if event.get("source") != "agent":
            continue
        errors = set(event.get("extra", {}).get("tool_errors", []))
        names = [t["name"] + ("(rejected)" if t["id"] in errors else "") for t in event.get("tool_calls", [])]
        seq.append(",".join(names) if names else "answer")
        if event.get("extra", {}).get("context_restart"):
            seq.append("context-restart")
    return " > ".join(seq)[-500:]


def evidence(rows, tasks, base):
    lines = []
    failures = [r for r in rows if r["status"] in ("fail", "missing_edit")]
    passes = sum(r["status"] == "pass" for r in rows)
    lines.append(f"The current prompt passed {passes} of {len(rows)} repair tasks. Failures:")
    for i, r in enumerate(failures[:8], 1):
        t = tasks[r["task"]]
        kind = "saved no source change" if r["status"] == "missing_edit" else "changed source but failed the independent tests"
        lines.append(
            f"Case {i} ({t['area']}, {len(t['editable'])} editable files): {kind}. "
            f"Task statement excerpt: {t['prompt'][:300]!r}. "
            f"Agent steps: {actions(base / r['dest'])}"
        )
    return "\n".join(lines)


def propose(base, gen_dir, parent, h0, history, ev, blocked, key):
    path = gen_dir / "proposal.json"
    if path.exists():
        return c.read(path)
    system = (
        "You improve the workspace system prompt of codebox-rig, a C++ repair agent. The agent runs on a "
        "local 27B model with a 16K token context and calls tools to read files, edit them and run a check script. "
        "You propose exactly one revision of the prompt that you expect to raise the share of tasks it repairs "
        "correctly on unfamiliar C++ code. Give general guidance only: never mention specific tasks, files or identifiers."
    )
    past = "\n".join(
        f"Generation {h['gen']}: {h['hypothesis'][:200]!r} -> {h['outcome']}" for h in history[-8:]
    ) or "None yet."
    user = (
        f"Original prompt (H0):\n<<<\n{h0}\n>>>\n\nCurrent prompt (parent):\n<<<\n{parent}\n>>>\n\n"
        f"Earlier generations:\n{past}\n\nEvidence from the parent's latest attempts:\n{ev}\n\n"
        "Constraints: plain ASCII, at most 2400 characters, keep every tool name in backticks exactly as written "
        "(`list`, `search`, `read`, `change_directory`, `edit`, `write`, `shell`) and the `session_state` sentence. "
        "Reply with one JSON object and nothing else: "
        '{"hypothesis": "which failure pattern the change targets and why it should help", '
        '"prediction": "what should change in the results", '
        '"falsifier": "what result would show it does not help", '
        '"prompt": "the full revised prompt text"}'
    )
    attempts = []
    for _ in range(2):
        started = time.monotonic()
        try:
            text, usage = chat([dict(role="system", content=system), dict(role="user", content=user)], key)
        except Exception as exc:
            attempts.append(dict(error=f"{type(exc).__name__} {str(exc)[:200]}"))
            continue
        record = dict(seconds=round(time.monotonic() - started, 1), usage=usage, raw=text[-6000:])
        try:
            body = json.loads(text[text.index("{"): text.rindex("}") + 1])
            problem = check_prompt(body.get("prompt"), parent, blocked)
        except Exception as exc:
            body, problem = None, f"unparseable reply: {type(exc).__name__}"
        record["problem"] = problem
        attempts.append(record)
        if problem is None:
            result = dict(
                ok=True, attempts=attempts,
                hypothesis=str(body.get("hypothesis", "")), prediction=str(body.get("prediction", "")),
                falsifier=str(body.get("falsifier", "")), prompt=body["prompt"].strip(),
            )
            c.write(path, result)
            return result
    result = dict(ok=False, attempts=attempts)
    c.write(path, result)
    return result


# ---------- evaluation ----------

class Hold(Exception):
    pass


def evaluate(state, name, arms, task_ids):
    """Run each task once per arm in a seeded order. Returns rows keyed by arm."""
    base, plan, tasks, model = state["base"], state["plan"], state["tasks"], state["model"]
    out = base / "blocks" / name
    out.mkdir(parents=True, exist_ok=True)
    rng = random.Random(f"{SEED}.{name}")
    order = []
    for t in task_ids:
        pair = list(arms)
        rng.shuffle(pair)
        order += [(t, a) for a in pair]
    c.write(out / "manifest.json", dict(arms={a: v for a, v in arms.items()}, order=order))
    rows = {a: [] for a in arms}
    for t, a in order:
        key = f"{t}.{a}"
        dest = out / key
        if not dest.exists():
            if (base / "STOP").exists():
                raise Hold("operator STOP file")
            if shutil.disk_usage(base).free < 3 * 1024**3:
                raise Hold("disk below 3 GB")
            if transport.local_identity() != model:
                raise Hold("local model identity changed")
        slot = dict(task=t, arm=a, block=name, key=key)
        arm_plan = dict(plan, binary=arms[a], delivery_metrics=True, verified_local=True, local_solver_seconds=240)
        row = run.run_one(tasks[t], arm_plan, slot, dest, "local", None, 240, state["seen"])
        row["dest"] = str(dest.relative_to(base))
        rows[a].append(row)
        graded = row["status"] in audit.GRADES
        state["invalid_streak"] = 0 if graded else state["invalid_streak"] + 1
        log(base, f"  {name} {key} {row['status']} tokens={row.get('tokens')} s={row.get('seconds')}"
                  + ("" if graded else f" reason={row.get('reason')}"))
        if state["invalid_streak"] >= 3:
            raise Hold("three invalid attempts in a row")
    c.write(out / "rows.json", rows)
    return rows


def tally(rows, keep=None):
    keep = keep if keep is not None else {r["task"] for r in rows if r["status"] in audit.GRADES}
    rs = [r for r in rows if r["task"] in keep]
    return dict(
        n=len(rs),
        passed=sum(r["status"] == "pass" for r in rs),
        missing=sum(r["status"] == "missing_edit" for r in rs),
        failed=sum(r["status"] == "fail" for r in rs),
        tokens=sum(r.get("tokens") or 0 for r in rs),
        seconds=round(sum(r.get("seconds") or 0 for r in rs), 1),
    )


def decide(parent_rows, child_rows):
    ok = lambda rows: {r["task"] for r in rows if r["status"] in audit.GRADES}
    both = ok(parent_rows) & ok(child_rows)
    p, ch = tally(parent_rows, both), tally(child_rows, both)
    accept = (
        ch["passed"] >= p["passed"] + 2
        and ch["missing"] <= p["missing"]
        and ch["tokens"] <= 1.25 * max(p["tokens"], 1)
    )
    return accept, p, ch


# ---------- main loop ----------

def split(tasks):
    rng = random.Random(SEED)
    evolve, heldout = [], []
    for area in sorted({t["area"] for t in tasks.values()}):
        ids = sorted(t["id"] for t in tasks.values() if t["area"] == area)
        rng.shuffle(ids)
        evolve += ids[:PER_AREA]
        heldout += ids[PER_AREA: 2 * PER_AREA]
    return evolve, heldout


def arm(path, profile):
    return c._arm(Path.cwd(), dict(binary=str(path), profile=str(profile)))


def main(base, source, baseline, generations):
    key = Path("/etc/codebox-model/evaluator.key").read_text().strip()
    old = c.read(source / "plan.json")
    verified_controls(source, old)
    reference = c.read(baseline / "manifest.json")
    model = transport.local_identity()
    if model != reference["model"] or model["model_alias"] != "coder":
        raise ValueError("unexpected local model")
    h0_dir = base / "gens" / "g00"
    h0_dir.mkdir(parents=True, exist_ok=True)
    h0_text = h0_prompt(base / "src-h0")
    (h0_dir / "prompt.txt").write_text(h0_text)
    h0_bin = h0_dir / "codebox-rig"
    if not h0_bin.exists():
        raise ValueError("H0 binary missing: build the unmodified source first")
    plan = protocol.freeze(Path(old["root"]), h0_bin, old["image"], old["seed"], 1)
    protocol.check_frozen(plan)
    if plan["tasks"] != old["tasks"] or plan["panel_hash"] != old["panel_hash"]:
        raise ValueError("changed task inputs")
    tasks = {t["id"]: t for t in plan["tasks"]}
    for t in tasks:
        if not c.read(source / "controls" / t / "results.json")["qualified"]:
            raise ValueError("unqualified control " + t)
    evolve, heldout = split(tasks)
    profile = base / "controller" / "turn_profiles" / "edit-reserve.toml"
    blocked = blocked_terms(tasks.values(), h0_text)
    c.lock(base / "manifest.json", dict(
        scope="local multi-generation development loop; no installation, no promotion",
        model=model, model_digest=reference["revision"], plan=c.fingerprint(plan),
        evolve=evolve, heldout=heldout, heldout_every=HELDOUT_EVERY, seed=SEED,
        profile=str(profile), profile_sha256=workers.digest(profile), rule=RULE,
        h0_sha256=workers.digest(h0_bin), editable=f"{KERNEL} KERNEL_WORKSPACE_PROMPT",
        solver=dict(window=16384, effort="xhigh", seconds=240, retries=0, concurrency=1),
    ))
    state = dict(base=base, plan=plan, tasks=tasks, model=model, seen=set(), invalid_streak=0)
    lineage_path = base / "lineage.json"
    lineage = c.read(lineage_path) if lineage_path.exists() else dict(parent=0, history=[], heldout=[])

    h0 = arm(h0_bin, profile)
    # Generation 0: H0 on evolve (evidence) and H0 against an identical H0 on held-out (noise floor).
    first = evaluate(state, "g00-evolve", {"parent": h0}, evolve)
    if not any(h["after"] == 0 for h in lineage["heldout"]):
        rows = evaluate(state, "g00-heldout", {"h0": h0, "parent": h0}, heldout)
        rec = dict(after=0, parent=0, h0=tally(rows["h0"]), lineage=tally(rows["parent"]))
        lineage["heldout"].append(rec)
        c.write(lineage_path, lineage)
        log(base, f"HELDOUT after g00: H0 {rec['h0']['passed']}/{rec['h0']['n']} vs H0 copy {rec['lineage']['passed']}/{rec['lineage']['n']}")
    parent_rows = lineage.get("parent_rows") or first["parent"]
    no_child = 0
    for g in range(1, generations + 1):
        done = next((h for h in lineage["history"] if h["gen"] == g), None)
        if done is None:
            if (base / "STOP").exists():
                raise Hold("operator STOP file")
            gdir = base / "gens" / f"g{g:02d}"
            gdir.mkdir(parents=True, exist_ok=True)
            pdir = base / "gens" / f"g{lineage['parent']:02d}"
            parent_text = (pdir / "prompt.txt").read_text()
            log(base, f"g{g:02d}: proposing from parent g{lineage['parent']:02d}")
            prop = propose(base, gdir, parent_text, h0_text, lineage["history"],
                           evidence(parent_rows, tasks, base), blocked, key)
            rec = dict(gen=g, parent=lineage["parent"], hypothesis=prop.get("hypothesis", ""))
            if not prop["ok"]:
                rec.update(outcome="no valid proposal", problems=[a.get("problem") or a.get("error") for a in prop["attempts"]])
            else:
                (gdir / "prompt.txt").write_text(prop["prompt"])
                binary = build(base, prop["prompt"], gdir)
                if binary is None:
                    rec.update(outcome="build failed")
                else:
                    rows = evaluate(state, f"g{g:02d}-evolve",
                                    {"parent": arm(pdir / "codebox-rig", profile), "child": arm(binary, profile)}, evolve)
                    accept, p, ch = decide(rows["parent"], rows["child"])
                    rec.update(outcome="accepted" if accept else "rejected", parent_tally=p, child_tally=ch)
                    if accept:
                        lineage["parent"] = g
                        parent_rows = rows["child"]
                    else:
                        parent_rows = rows["parent"]
                    lineage["parent_rows"] = parent_rows
            no_child = no_child + 1 if rec["outcome"] in ("no valid proposal", "build failed") else 0
            lineage["history"].append(rec)
            c.write(lineage_path, lineage)
            t = rec.get("parent_tally"), rec.get("child_tally")
            log(base, f"g{g:02d}: {rec['outcome'].upper()}"
                      + (f" parent {t[0]['passed']}/{t[0]['n']} miss {t[0]['missing']} tok {t[0]['tokens']}"
                         f" | child {t[1]['passed']}/{t[1]['n']} miss {t[1]['missing']} tok {t[1]['tokens']}" if t[0] else "")
                      + f" | lineage parent g{lineage['parent']:02d}")
            if no_child >= 4:
                raise Hold("four generations in a row without a buildable child")
        if g % HELDOUT_EVERY == 0 and not any(h["after"] == g for h in lineage["heldout"]):
            par = lineage["parent"]
            rows = evaluate(state, f"g{g:02d}-heldout",
                            {"h0": h0, "parent": arm(base / "gens" / f"g{par:02d}" / "codebox-rig", profile)}, heldout)
            rec = dict(after=g, parent=par, h0=tally(rows["h0"]), lineage=tally(rows["parent"]))
            lineage["heldout"].append(rec)
            c.write(lineage_path, lineage)
            log(base, f"HELDOUT after g{g:02d}: H0 {rec['h0']['passed']}/{rec['h0']['n']} miss {rec['h0']['missing']}"
                      f" vs lineage g{par:02d} {rec['lineage']['passed']}/{rec['lineage']['n']} miss {rec['lineage']['missing']}")
    log(base, "generation limit reached")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("base", type=Path)
    p.add_argument("source", type=Path)
    p.add_argument("baseline", type=Path)
    p.add_argument("--generations", type=int, default=40)
    a = p.parse_args()
    if os.environ.get("CODEBOX_EVAL_DESKTOP") != "1":
        p.error("requires isolated desktop evaluator")
    with (Path.home() / "runs/desktop.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        try:
            main(a.base.resolve(), a.source.resolve(), a.baseline.resolve(), a.generations)
        except Hold as h:
            log(a.base.resolve(), f"HELD: {h}")
            raise SystemExit(2)
