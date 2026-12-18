import json, os, re, shutil, subprocess, sys, tempfile, time
from concurrent.futures import ThreadPoolExecutor

def ensure_repo(work):
    # The fixture is stored without its .git; give each copy the same one-commit repository.
    if not os.path.exists(os.path.join(work, ".git")):
        subprocess.run(["git", "init", "-q", "-b", "main"], cwd=work, check=True)
        subprocess.run(["git", "add", "-A"], cwd=work, check=True)
        subprocess.run(["git", "-c", "user.name=b", "-c", "user.email=b@b", "commit", "-qm", "init"], cwd=work, check=True)
sys.argv, real = sys.argv[:1] + ["x", "x", "1"], sys.argv
exec(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "run.py")).read().split("jobs = [")[0])
binary, label, reps = real[1], real[2], int(real[3])
TURNS = [
 ("hello", lambda a, w: bool(a.strip())),
 ("What value does helper() in src/main.rs return? Work it out from the code.", lambda a, w: "22" in a),
 ("Now in src/math.rs add a public function triple(x: u32) -> u32 that returns x * 3. Change nothing else.", lambda a, w: check({"check": "edit_triple"}, a, w)),
 ("What was the first question I asked you about the code?", lambda a, w: "helper" in a),
 ("How many milliseconds does backoff_ms wait for attempt 3?", lambda a, w: "800" in a),
]
def session(rep):
    work = tempfile.mkdtemp(prefix="benchmt-"); shutil.copytree(f"{B}/fixture", work, dirs_exist_ok=True); ensure_repo(work)
    logdir = f"{B}/logs/{label}/mt-{rep}"; shutil.rmtree(logdir, ignore_errors=True); os.makedirs(logdir)
    env = {**os.environ, "CODEBOX_CLAUDE_BIN": f"{B}/claude-wrap", "STEPLOG": logdir}
    stdin = "".join(json.dumps(t[0]) + "\n" for t in TURNS)
    t0 = time.time()
    p = subprocess.run([binary, "--provider", "claude-cli", "--model", "sonnet", "--no-session-log", "--session-jsonl"], cwd=work, env=env, input=stdin, capture_output=True, text=True, timeout=1800)
    outs = []
    for l in p.stdout.splitlines():
        try: outs.append(json.loads(l))
        except Exception: pass
    open(f"{logdir}/answer", "w").write(p.stdout); open(f"{logdir}/stderr", "w").write(p.stderr)
    oks = []
    for i, (_, chk) in enumerate(TURNS):
        a = outs[i].get("response", "") if i < len(outs) else ""
        oks.append(bool(chk(a, work)))
    steps = steps_of(logdir)
    answers = " ".join(o.get("response", "") for o in outs)
    r = {"rep": rep, "oks": oks, "secs": round(time.time() - t0), "procs": len(steps), "msgs": sum(s["msgs"] for s in steps),
         "invented": sum(s["invented"] for s in steps), "after_calls": sum(s["after_calls"] for s in steps),
         "resumed": sum(1 for s in sorted(x for x in os.listdir(logdir) if x.startswith("step-")) if "--resume" in open(f"{logdir}/{s}/args").read()),
         "leak": bool(re.search(r"<invoke|<function_calls|\[TOOL_RESULT|</?tool_calls>", answers)),
         **{k: sum(s[k] for s in steps) for k in ("in", "cw", "cr", "out")}}
    shutil.rmtree(work, ignore_errors=True)
    return r
with ThreadPoolExecutor(3) as ex:
    rows = list(ex.map(session, range(reps)))
json.dump(rows, open(f"{B}/results-{label}.json", "w"), indent=1)
for r in rows: print(json.dumps(r))
cost = lambda r: (r["in"]*3 + r["cw"]*6 + r["cr"]*0.3 + r["out"]*15)/1e6
n = len(rows)
print(f"== {label}: turns correct {sum(sum(r['oks']) for r in rows)}/{n*len(TURNS)}, invented {sum(r['invented'] for r in rows)}, after_calls {sum(r['after_calls'] for r in rows)}, leaks {sum(r['leak'] for r in rows)}, procs/session {sum(r['procs'] for r in rows)/n:.1f}, resumed procs/session {sum(r['resumed'] for r in rows)/n:.1f}, msgs/session {sum(r['msgs'] for r in rows)/n:.1f}, prompt/session {sum(r['in']+r['cw']+r['cr'] for r in rows)/n:.0f}, cw {sum(r['cw'] for r in rows)/n:.0f}, out {sum(r['out'] for r in rows)/n:.0f}, cost/session ${sum(cost(r) for r in rows)/n:.4f}, secs {sum(r['secs'] for r in rows)/n:.0f}")
