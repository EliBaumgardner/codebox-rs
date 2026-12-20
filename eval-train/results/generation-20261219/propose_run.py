"""One proposal for one generation: hypothesis first, then the exact substitution. Run on the Mac."""
import hashlib, json, shutil, sys, time
from pathlib import Path
REPO = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO))
from rrsi import propose
from luna import cli_host

OUT = Path(sys.argv[1]); step = sys.argv[2]
G = Path(__file__).parent
windows = json.loads((G / "windows.json").read_text())
facts = json.loads((G / "evaluator-facts.json").read_text())
fp = lambda x: hashlib.sha256(json.dumps(x, sort_keys=True).encode()).hexdigest()

TEXT = {
    "no_tool_call": ("The first reply held no tool call, so no edit was saved.", "The run ended after that reply. No later request was sent.", "fixed: the harness makes no further model call"),
    "edit_public_pass_clean": ("The first reply edited the code, the public check passed and no design rule was reported.", "One later request asked only for the closing report.", "fixed: the closing report is not sent to the model in this test"),
    "edit_public_pass_finding": ("The first reply edited the code and the public check passed, but the edit result reported a design-rule finding.", "Later requests showed the finding and the model edited again.", "measured: continued again from this state, the unchanged harness kept its grade in 18 of 18 runs"),
    "edit_public_fail": ("The first reply edited the code and the public check failed.", "Later requests showed the failed check and the model edited again.", "measured: continued again from this state, 3 of 8 runs the unchanged harness had passed failed"),
    "tools_no_edit": ("The first reply called tools but saved no edit.", "Later requests showed the tool results.", "not measured"),
}
summary = []
for name, row in sorted(facts["after"].items()):
    if row["families"] < 2:
        continue
    what, then, stable = TEXT[name]
    summary.append(dict(id=fp([name, row])[:16], situation=name, observed=what, harness_then=then,
                        runs=row["runs"], families=row["families"], passed_hidden_tests=row["passed"],
                        failed_hidden_tests=row["runs"] - row["passed"], unchanged_harness_from_this_state=stable))
history = [
    dict(parent="H0", candidate="round-one", accepted=False, component="transcript",
         hypothesis=dict(component="transcript", mechanism="On follow-up turns, add one sentence under the Conversation heading: after an edit succeeds, check any reported findings against the stated criteria and resolve them before concluding."),
         reason="Altered 252 of 286 stored runs from the second request on. In the live comparison it lost a pass to an identical copy of the unchanged harness."),
    dict(parent="H0", candidate="stop-gates-off", accepted=False, component=None,
         hypothesis=dict(component=None, mechanism="Turn off the gate that refuses a closing reply while design-rule findings are open."),
         reason="Altered 44 stored runs. No failure became a pass and 2 passes became failures."),
]
history.append(dict(parent="H0", candidate="generation-1", accepted=False, component='transcript',
    hypothesis=dict(component='transcript', mechanism='After an edit, append one neutral status block only when a design-rule finding is reported: name the finding verbatim, state whether the public check passed, and ask the model to make a targeted correction or explain why the finding is a false positive before answering the latest request. Keep it conditional on that observed result.'),
    reason="The source substitution returned for it was empty: the before and after fragments were identical. Nothing was built or tested."))
MARKERS = (
    "\nMarkers the harness itself writes into follow-up requests, with the number of the 252 stored second requests that hold each: "
    "[TOOL_RESULT id=.. name=.. status=..] before every tool result 252, [POST_EDIT_CHECK] 77, [VIOLATION] 73, [READABILITY] 16, [SYNTAX] 1."
)
NOTE = (
    "\nHow the change is tested. The stored replies of 286 earlier runs of the unchanged harness on 48 C++ repair tasks are replayed through the changed build. "
    "A run is affected only from the first request whose text differs from the stored request; unaffected runs keep their stored result. "
    "Each affected run is then continued on the model. A change that alters the first request or the tool catalog affects all 286 runs and cannot be tested within this round's budget. "
    "A change that alters a later request only when a specific observation is present is tested on the runs where that observation occurred. "
    "To be accepted the change must turn at least 6 more failed runs into passes than it turns passes into failures. "
    "Only rendered text can change: no new model call, tool, permission or check. The failures entries count runs by what the first reply left behind. Keep each field under 400 characters."
)

def ask(label, req):
    path = OUT / (label + ".json")
    if path.exists():
        raise SystemExit("reserved: " + str(path))
    (OUT / (label + ".request.json")).write_text(json.dumps(req, indent=1))
    raw = cli_host.invoke(dict(req, key=label, timeout=240), shutil.which("codex"), None, None)
    path.write_text(json.dumps(dict(request=req, response=raw, host=cli_host.identity(), time=time.time()), indent=1))
    if raw.get("error") or raw.get("exit"):
        raise SystemExit("proposal call failed: " + str(raw.get("error")))
    u = [e["usage"] for e in raw["events"] if e["type"] == "turn.completed"][0]
    print(label, "tokens", u["input_tokens"] + u["output_tokens"], "cached", u["cached_input_tokens"], "seconds", round(raw["seconds"], 1))
    return json.loads(raw["answer"])

OUT.mkdir(parents=True, exist_ok=True)
if step == "hypothesis":
    req = propose.request(summary, history, windows["files"])
    req["prompt"] += NOTE + MARKERS
    req["schema"]["properties"]["evidence"]["enum"] = [x["id"] for x in summary]
    req["schema"]["properties"]["component"]["enum"] = sorted(propose.WINDOWS)
    (OUT / "summary.json").write_text(json.dumps(dict(summary=summary, history=history, root=windows["root"]), indent=1))
    idea = propose.hypothesis(ask("hypothesis", req), summary, history)
    propose.check_leakage(idea, facts["blocked"])
    (OUT / "idea.json").write_text(json.dumps(idea, indent=1))
    print(json.dumps(idea, indent=1))
elif step == "edit":
    idea = json.loads((OUT / "idea.json").read_text())
    req = propose.request(summary, history, windows["files"], idea)
    req["prompt"] += "\nThe before fragment must occur exactly once in the supplied source. The after fragment must differ from the before fragment and must hold the complete replacement code. Use only ASCII. Do not add comments. The added lines may not contain these standalone words: unsafe, include, env, process, Command, extern, static, mod, impl, fn, use, pub, std, core, libc, path, fs, thread, file, panic."
    req["prompt"] += MARKERS
    edit = ask("edit", req)
    propose.validate(edit, propose.EDIT)
    propose.check_leakage(edit, facts["blocked"])
    (OUT / "change.json").write_text(json.dumps(dict(component=idea["component"], edit=edit), indent=1))
    print(json.dumps(edit, indent=1))
