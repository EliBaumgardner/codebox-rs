import json, os, re, shutil, subprocess, sys, tempfile, time
from concurrent.futures import ThreadPoolExecutor

def ensure_repo(work):
    # The fixture is stored without its .git; give each copy the same one-commit repository.
    if not os.path.exists(os.path.join(work, ".git")):
        subprocess.run(["git", "init", "-q", "-b", "main"], cwd=work, check=True)
        subprocess.run(["git", "add", "-A"], cwd=work, check=True)
        subprocess.run(["git", "-c", "user.name=b", "-c", "user.email=b@b", "commit", "-qm", "init"], cwd=work, check=True)

B = os.path.dirname(os.path.abspath(__file__)); W = sys.argv[5] if len(sys.argv) > 5 else B
binary, label, reps = sys.argv[1], sys.argv[2], int(sys.argv[3])
only = sys.argv[4].split(",") if len(sys.argv) > 4 else None
tasks = [t for t in json.load(open(f"{W}/tasks.json")) if not only or t["id"] in only]
MARKERS = ["<tool_call_result", "<tool_result", "<tool_response", "<function_results", "[TOOL_RESULT"]

def steps_of(logdir):
    out = []
    for s in sorted(x for x in os.listdir(logdir) if x.startswith("step-")):
        raw = open(f"{logdir}/{s}/stdout", errors="replace").read()
        st = {"in": 0, "cw": 0, "cr": 0, "out": 0, "invented": False, "after_calls": False, "msgs": 0}
        lines = [l for l in raw.splitlines() if l.strip()]
        texts = []
        try:
            env = json.loads(raw)
            if isinstance(env, dict) and "usage" in env:
                u = env["usage"]; st.update(**{"in": u.get("input_tokens", 0), "cw": u.get("cache_creation_input_tokens", 0), "cr": u.get("cache_read_input_tokens", 0), "out": u.get("output_tokens", 0)}); st["msgs"] = 1
                texts.append(env.get("result") or "")
        except Exception:
            seen = {}
            for l in lines:
                try: e = json.loads(l)
                except Exception: continue
                if e.get("type") == "assistant":
                    m = e["message"]; seen[m["id"]] = m.get("usage", {})
                    for c in m["content"]:
                        if c.get("type") == "text": texts.append(c["text"])
            for u in seen.values():
                st["in"] += u.get("input_tokens", 0); st["cw"] += u.get("cache_creation_input_tokens", 0); st["cr"] += u.get("cache_read_input_tokens", 0); st["out"] += u.get("output_tokens", 0)
            st["msgs"] = len(seen)
        for t in texts:
            i = t.find("</tool_calls>")
            if i >= 0:
                after = t[i + 13:]
                st["after_calls"] |= bool(after.strip())
                st["invented"] |= any(m in after for m in MARKERS)
        out.append(st)
    return out

def check(task, answer, work):
    a = answer.strip()
    k = task["check"]
    if k == "answer_has": return any(x in a for x in task["any"])
    if k == "answer_has_all": return all(x in a for x in task["all"])
    if k == "answer_starts_no": return bool(re.match(r"^\W*no\b", a, re.I))
    if k == "edit_triple":
        src = open(f"{work}/src/math.rs").read()
        orig = "pub fn compute(x: u32) -> u32 {\n    x * SCALE + OFFSET\n}" in src and "pub fn halve(x: u32) -> u32 {\n    x / 2\n}" in src
        return orig and re.search(r"pub fn triple\(x: u32\) -> u32\s*\{\s*x \* 3\s*\}", src) is not None
    return False

def one(job):
    task, rep = job
    work = tempfile.mkdtemp(prefix=f"bench-{task['id']}-")
    shutil.copytree(f"{W}/fixture", work, dirs_exist_ok=True); ensure_repo(work)
    logdir = f"{W}/logs/{label}/{task['id']}-{rep}"; shutil.rmtree(logdir, ignore_errors=True); os.makedirs(logdir)
    env = {**os.environ, "CODEBOX_CLAUDE_BIN": f"{B}/claude-wrap", "STEPLOG": logdir}
    t0 = time.time()
    p = subprocess.run([binary, "--provider", "claude-cli", "--model", "sonnet", "--no-session-log", "-p", task["prompt"]], cwd=work, env=env, capture_output=True, text=True, timeout=900)
    dt = time.time() - t0
    answer = p.stdout
    open(f"{logdir}/answer", "w").write(answer); open(f"{logdir}/stderr", "w").write(p.stderr)
    steps = steps_of(logdir)
    r = {"task": task["id"], "rep": rep, "ok": check(task, answer, work) and p.returncode == 0, "rc": p.returncode, "secs": round(dt),
         "procs": len(steps), "msgs": sum(s["msgs"] for s in steps), "invented": sum(s["invented"] for s in steps), "after_calls": sum(s["after_calls"] for s in steps),
         "leak": bool(re.search(r"<invoke|<function_calls|\[TOOL_RESULT|</?tool_calls>", answer)),
         "mentions": bool(re.search(r"made up|discarded|earlier answer|never came from|invented|fabricat", answer, re.I)),
         **{k: sum(s[k] for s in steps) for k in ("in", "cw", "cr", "out")}}
    shutil.rmtree(work, ignore_errors=True)
    return r

jobs = [(t, r) for r in range(reps) for t in tasks]
with ThreadPoolExecutor(4) as ex:
    rows = list(ex.map(one, jobs))
json.dump(rows, open(f"{W}/results-{label}.json", "w"), indent=1)
for r in rows: print(json.dumps(r))
n = len(rows)
tot = lambda k: sum(r[k] for r in rows)
print(f"== {label}: correct {sum(r['ok'] for r in rows)}/{n}, runs with invented results {sum(r['invented']>0 for r in rows)}, runs with text after calls {sum(r['after_calls']>0 for r in rows)}, leaks {tot('leak')}, mentions {tot('mentions')}, model messages {tot('msgs')}, tokens in {tot('in')} cache_write {tot('cw')} cache_read {tot('cr')} out {tot('out')}, mean secs {tot('secs')/n:.0f}")
