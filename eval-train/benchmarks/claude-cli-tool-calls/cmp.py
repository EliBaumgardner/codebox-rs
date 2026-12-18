import json,sys
B=sys.argv[1]
def cost(r): return (r["in"]*3 + r["cw"]*6 + r["cr"]*0.3 + r["out"]*15)/1e6
for label in sys.argv[2:]:
    rows=json.load(open(f"{B}/results-{label}.json"))
    print(f"== {label}: correct {sum(r['ok'] for r in rows)}/{len(rows)}; runs inventing results {sum(r['invented']>0 for r in rows)}; text after calls {sum(r['after_calls']>0 for r in rows)}; leaks {sum(r['leak'] for r in rows)}; mentions {sum(r['mentions'] for r in rows)}")
    for t in sorted({r['task'] for r in rows}):
        rs=[r for r in rows if r['task']==t]; n=len(rs)
        print(f"   {t:9s} ok {sum(r['ok'] for r in rs)}/{n}  msgs {sum(r['msgs'] for r in rs)/n:4.1f}  prompt {sum(r['in']+r['cw']+r['cr'] for r in rs)/n:7.0f}  cw {sum(r['cw'] for r in rs)/n:6.0f}  out {sum(r['out'] for r in rs)/n:6.0f}  cost ${sum(cost(r) for r in rs)/n:.4f}  secs {sum(r['secs'] for r in rs)/n:4.1f}")
    n=len(rows); print(f"   ALL       msgs {sum(r['msgs'] for r in rows)/n:4.1f}  prompt {sum(r['in']+r['cw']+r['cr'] for r in rows)/n:7.0f}  cw {sum(r['cw'] for r in rows)/n:6.0f}  out {sum(r['out'] for r in rows)/n:6.0f}  cost ${sum(cost(r) for r in rows)/n:.4f}  secs {sum(r['secs'] for r in rows)/n:4.1f}")
