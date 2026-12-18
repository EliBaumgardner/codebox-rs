"""Produce a local development report without prompts from model transcripts or secrets."""
from html import escape
import argparse
from pathlib import Path
from collections import Counter
from eval_suite import campaign

CSS="""
* { box-sizing:border-box }
body { margin:0; color:#192b34; background:#f4f6f4; font:16px/1.5 system-ui,sans-serif }
main { max-width:1100px; padding:35px 4%; margin:auto }
h1,h2 { letter-spacing:-.028em; line-height:1.17 }
h1 { margin:8px 0 18px; font-size:clamp(29px,5vw,51px) }
h2 { margin:34px 0 10px; font-size:24px }
p { max-width:84ch }
small, .muted { color:#48606a }
.kicker { color:#006552; font-size:.8rem; font-weight:670; letter-spacing:.12em;text-transform:uppercase }
table { width:100%; border-collapse:collapse; font-variant-numeric:tabular-nums }
th,td { padding:12px 10px; text-align:right; border-bottom:1px solid #d8e1de }
th { font-size:.8rem; color:#43555d; font-weight:580 }
th:first-child,td:first-child { text-align:left }
.panel { padding:8px 12px; background:white; border:1px solid #d8e1de; border-radius:8px; overflow:auto }
.measure { font-weight:700;font-size:1.2rem }
summary { cursor:pointer; padding:10px 0; font-size:.95rem }
details { border-bottom:1px solid #ced9d4 }
details > div { padding:0 12px 15px; font-size:.92rem; overflow:auto }
.line {display:grid; grid-template-columns: minmax(180px,1fr) 2fr 1fr; gap: 10px; align-items:center}
.trials { display:flex; gap:3px }
.trials span { flex:1; text-align:center; font-size:.8rem; border-radius:3px; padding:4px 1px }
.pass {background:#c9eadc;color:#114d3a}
.fail {background:#ffded4;color:#852408}
.timeout,.invalid {background:#e1e2ea;color:#352250} .missing_edit {background:#ebdfbc;color:#654d0a}
.controls {display:flex;flex-wrap:wrap;gap:12px;margin:16px 0}
select,input {max-width:100%; font:inherit;border:1px solid #94aaa3;border-radius:5px;padding:6px 10px;background:white;color:inherit}
@media(max-width:680px){.line{grid-template-columns:1fr 1fr}.line b{grid-column:1/-1}.trials span{font-size:.7rem}td,th{padding:8px 6px}}
@media print {main{padding:0}.controls{display:none}details{break-inside:avoid}}
"""
FILTER="""
function filterCases(){
 let count=0;
 for(const d of document.querySelectorAll('details')){
   d.hidden=!(d.dataset.name.includes(document.querySelector('input').value.toLowerCase()) &&
   d.dataset.categories.split(' ').includes(document.querySelector('select').value));
   if(!d.hidden) count++;
 }
 document.querySelector('output').textContent=count+(count===1?' task':' tasks');
}
document.querySelector('input').addEventListener('input',filterCases);
document.querySelector('select').addEventListener('change',filterCases);
filterCases();
"""


def pct(value):
    return f"{100*value:.1f}%"


def points(value):
    return f"{100*value:+.1f}"


def table(headers, rows):
    body="".join("<tr>"+"".join(f"<td>{v}</td>" for v in row)+"</tr>" for row in rows)
    return '<div class="panel"><table><thead><tr>'+''.join(f"<th>{h}</th>" for h in headers)+'</tr></thead><tbody>'+body+'</tbody></table></div>'


def score(label,rows):
    evidence=Counter(r["status"] for r in rows)
    p,f,m=[evidence[k] for k in ("pass","fail","missing_edit")]
    tokens=sum(r.get("observed_tokens",r["tokens"]) for r in rows)
    cost_label = "At least " if any(r["tokens"] is None for r in rows) else ""
    return (label,len(rows),p,f,m,len(rows)-p-f-m,f'<span class="measure">{pct(p/len(rows))}</span>',
            pct(p/(p+f)) if p+f else "N/A",cost_label+f"{tokens/p:,.0f}" if p else "N/A")


def tiles(rows):
    words={"pass":"Pass","fail":"Fail","missing_edit":"Miss","timeout":"Time","invalid":"Flag"}
    return '<span class="trials">'+''.join(f'<span class="{r["status"]}">{words[r["status"]]}</span>' for r in rows)+'</span>'


def build(root,analysis,change=None):
    plan=campaign.read(root/"cli-plan.json")
    report=campaign.read(root/"baseline.json")
    inventory=None
    if not report["complete"] and (analysis/"inventory.json").is_file():
        inventory=campaign.read(analysis/"inventory.json")
        if inventory["plan"]!=report["plan"]: raise ValueError("inventory drift")
    if (not report["complete"] and not inventory) or campaign.fingerprint(plan)!=report["plan"]:
        raise ValueError("require complete matched evidence")
    rows=campaign.read(root/"ledger.json")
    allowed={"pass","fail","missing_edit"}
    if inventory: allowed.update(("timeout","invalid"))
    if len(rows)!=432 or any(r["status"] not in allowed for r in rows):
        raise ValueError("invalid schedule")
    a=[r for r in rows if r["arm"]!="B"]
    b=[r for r in rows if r["arm"]=="B"]
    if inventory:
        report=inventory["scored"]
    ident=report["identical"]
    compared = inventory["complete_families"] if inventory else 48
    pairs = compared*3
    label = f"Matched analysis on {compared} fully graded families"
    lo,hi=ident["conditional95"]
    low,high=report["workflow"]["paired_family95"]
    fields=["Workflow","Attempts","Passed","Wrong","Missing","Other","Success","If submitted","Tokens/pass"]
    parts=['<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">',
           '<title>Luna Low C++ baseline</title><style>'+CSS+'</style><main>',
           '<div class="kicker">CodeBox development study &nbsp; / &nbsp; Luna Low</div>',
           '<h1>How often did the repair work?</h1>',
           '<p>48 C++ tasks, three time blocks, two identical CodeBox copies and one plain CLI control. Success means the saved code passed the independent checks. Each attempt counts once.</p>',
           table(fields,[score("CodeBox",a),score("Plain CLI",b)]),
           '<p class="muted">Other counts timeouts or unresolved grades. The success column includes all assignments. If submitted uses only passed and incorrect edits. Time means the solver timed out. Flag means the grader could not finish.</p>',
           f'<h2>{label}</h2><p>CodeBox minus plain CLI was <b>{points(report["workflow"]["delta"])} percentage points</b>. The paired 95% family bootstrap interval was {points(low)} to {points(high)} points. These tasks share three projects. The interval describes this development mix.</p>',
           '<h2>How much did the unchanged build vary?</h2>',
           f'<p>The two copies differed on <b>{ident["A_wins"]+ident["A2_wins"]} of {pairs}</b> pairs. The central 95% range for a three-repeat score difference under paired swaps was <b>{points(lo)} to {points(hi)} points</b>. This conditional range assumes exchangeability. It is not a deployment threshold.</p>',
           table(fields,[score(n,[r for r in a if r["arm"]==k]) for k,n in (("A","Copy A"),("A2","Copy A2"))])]
    if inventory:
        parts.append('<p>The sign requirement could not be satisfied even by a perfect candidate on these controls. Keep the incumbent. Automated search is off.</p>')
    if analysis and (analysis/"design-20261217.json").exists():
        design=campaign.read(analysis/"design-20261217.json")
        parts.extend(['<h2>Could the evaluator detect a change?</h2>',
            '<p>Conditional simulation on the fully graded families, excluding the three timing and adjudication cases. At zero change, the signal rate estimates false alarms. Near the ceiling, some simulated improvements are smaller than requested. Equal token cost and a fully retained anchor are assumptions.</p>',
            table(["Requested change","Modeled change","Paired signal","Full screen"],
                  [(points(s["requested"]),points(s["expected_after_clipping"]),pct(s["paired"]["rate"]),pct(s["current_screen"]["rate"])) for s in design["scenarios"] if s["area"] is None])])
    if change and (change/"decision.json").exists():
        d=campaign.read(change/"decision.json")
        parts.extend(['<h2>Manual change</h2>','<p>The separate candidate asks the solver to check one uncovered edge case. The table shows twelve development tasks. Retention tasks are measured separately.</p>'])
        supplemental=change.parent/"diagnostic"/"ledger.json"
        if d["complete"] or supplemental.is_file():
            trial=campaign.read(change/"ledger.json" if d["complete"] else supplemental)
            if not d["complete"]:
                parts.append('<p>Descriptive only. The candidate exceeded the token limit and one outstanding control ran separately. The original comparison remains ineligible.</p>')
            development={t["id"] for t in campaign.read(change/"experiment.json")["tasks"] if t["split"]=="evolve"}
            parts.append(table(fields,[score(label,[r for r in trial if r["arm"]==k and r["task"] in development]) for k,label in
                (("baseline","Incumbent"),("control","Identical copy"),("probe","Review instruction"))]))
            kept = [r for r in trial if r["task"] not in development]
            parts.append("<p>Retention passes. "+", ".join(f"{name} {sum(r['passed'] for r in kept if r['arm']==arm)}/{sum(r['arm']==arm for r in kept)}" for name,arm in (("incumbent","baseline"),("copy","control"),("candidate","probe")))+".</p>")
        if d["reasons"]:
            parts.append('<p>Qualification withheld. '+escape(". ".join(d["reasons"]))+'.</p>')
    parts.extend(['<h2>Inspect individual repairs</h2>',
        '<p>Each row shows CodeBox A and A2 in block order on the left, and plain CLI on the right. Miss means no saved edit. Open a row to see the request, handoff and cost.</p>',
        '<div class="controls"><input type="search" placeholder="Find a task or project" aria-label="Search tasks"><select aria-label="Filter outcomes"><option value="all">All tasks</option><option value="error">Wrong submitted code</option><option value="missing">Missing CodeBox edit</option><option value="stable">All CodeBox attempts passed</option><option value="repeated">Repeated CodeBox errors</option></select><output></output></div>',
        '<div class="line muted"><b>Repair</b><span>CodeBox, six attempts</span><span>CLI, three attempts</span></div>'])
    for t in sorted(plan["tasks"],key=lambda t:(t["area"],t["id"])):
        subset=sorted((r for r in rows if r["task"]==t["id"]),key=lambda r:(r["block"],r["arm"]))
        left=[r for r in subset if r["arm"]!="B"]
        right=[r for r in subset if r["arm"]=="B"]
        cats=["all"]
        if any(r["status"]=="fail" for r in subset):cats.append("error")
        if any(r["status"]=="missing_edit" for r in left):cats.append("missing")
        if all(r["passed"] for r in left):cats.append("stable")
        if sum(r["status"]=="fail" for r in left)>=2:cats.append("repeated")
        label=t["id"].replace("_"," ")
        terms=escape(" ".join((t["area"],t["project"],t["id"],label)).lower())
        parts.append(f'<details data-name="{terms}" data-categories="{" ".join(cats)}"><summary><span class="line"><b>{escape(label)}</b>{tiles(left)}{tiles(right)}</span></summary><div>')
        parts.append('<p class="kicker">'+escape(t["area"]+" / "+t["project"]+" / "+t["demand"])+'</p><p>'+escape(t["prompt"])+'</p>')
        parts.append(table(["Block","Setup","Outcome","Handoff","Seconds","Tokens"],
                    [(r["block"]+1,"Plain CLI" if r["arm"]=="B" else r["arm"],r["status"].replace("_"," "),escape(str(r["handoff"])),round(r["seconds"],1),f'{r["tokens"]:,}' if r["tokens"] is not None else "Unknown") for r in subset]))
        parts.append('</div></details>')
    parts.append('<h2>Scope and evidence</h2><p>After the timing checkpoint the same assignments continued under a revised projection. One inconsistent state-copy submission failed 20 of 80 diagnostic replays. Both controls passed 80 of 80. The submission is counted as wrong in the inventory. One other concurrency solution hung seven times in ten replays. A CodeBox solver ran out of time. The matched analysis omits state_copy, scratch_lease and rate_bridge in both setups. No attempt was replaced.</p>')
    parts.append('<p class="muted">Tokens include cached input once and all output. Solver deadlines are 240 seconds. Costs are measured after calls. Counts do not establish price. This study cannot establish performance across new repositories or long sessions.</p>')
    return "".join(parts)+"</main><script>"+FILTER+"</script></html>"


if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    for name in ("root","analysis","output"):
        p.add_argument(name,type=Path)
    p.add_argument("--change",type=Path)
    args=p.parse_args()
    args.output.write_text(build(args.root,args.analysis,args.change))
