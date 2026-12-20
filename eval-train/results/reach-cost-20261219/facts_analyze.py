"""Which facts at the clean-state entry separate stored failures from passes. Leave-family-out throughout."""
import json, random, sys
import numpy as np
from sklearn.feature_extraction.text import TfidfVectorizer
from sklearn.linear_model import LogisticRegression
from sklearn.metrics import roc_auc_score
from sklearn.preprocessing import StandardScaler

rows = [json.loads(l) for l in open(sys.argv[1])]  # facts.jsonl with task_text (facts_extract.py output)
y = np.array([not r["passed"] for r in rows], dtype=int)
fam = np.array([r["task"] for r in rows])
fams = sorted(set(fam))
NUM = ["task_sentences", "task_chars", "files_named", "named_unchanged", "files_changed", "lines_added", "lines_removed",
       "code_lines", "edits", "failed_results", "checks", "failed_checks", "check_output_lines", "findings", "stop_gates",
       "fail_before", "finding_before", "hedges", "reply_chars", "tokens_so_far", "entered_after_reply"]
X = np.array([[float(r[k]) for k in NUM] for r in rows])


def cluster_ci(score, draws=2000, seed=1):
    rng = random.Random(seed); out = []
    idx = {f: np.where(fam == f)[0] for f in fams}
    for _ in range(draws):
        pick = np.concatenate([idx[rng.choice(fams)] for _ in fams])
        if y[pick].min() == y[pick].max(): continue
        out.append(roc_auc_score(y[pick], score[pick]))
    out.sort(); return out[int(.025 * len(out))], out[int(.975 * len(out))]


def within(score):
    """AUC over failure/pass pairs from the same family only: does the fact tell runs of one task apart?"""
    good = tot = 0.0
    for f in fams:
        i = np.where(fam == f)[0]
        for a in i[y[i] == 1]:
            for b in i[y[i] == 0]:
                tot += 1; good += (score[a] > score[b]) + 0.5 * (score[a] == score[b])
    return good / tot if tot else float("nan"), int(tot)


print(f"{len(rows)} runs, {y.sum()} failures, {len(fams)} families; families with both outcomes: "
      f"{sum(1 for f in fams if 0 < y[fam == f].sum() < (fam == f).sum())}")
print(f"\n{'fact':22} {'AUC':>5} {'95% (by family)':>16} {'within-family AUC':>18}  mean fail / pass")
for j, k in enumerate(NUM):
    s = X[:, j]
    auc = roc_auc_score(y, s)
    sign = 1 if auc >= .5 else -1
    lo, hi = cluster_ci(sign * s)
    w, n = within(sign * s)
    print(f"{k:22} {max(auc, 1 - auc):5.3f} {('+' if sign > 0 else '-')} [{lo:.2f}, {hi:.2f}]   {w:6.3f} ({n} pairs)   "
          f"{s[y == 1].mean():8.1f} / {s[y == 0].mean():8.1f}")


def lofo(make):
    """Score each family by a model fitted on the other families."""
    out = np.zeros(len(rows))
    for f in fams:
        test = fam == f
        out[test] = make(~test, test)
    return out


def logit(cols):
    def make(tr, te):
        sc = StandardScaler().fit(X[tr][:, cols])
        m = LogisticRegression(C=0.3, max_iter=2000).fit(sc.transform(X[tr][:, cols]), y[tr])
        return m.predict_proba(sc.transform(X[te][:, cols]))[:, 1]
    return make


texts = [r["task_text"] for r in rows]


def rag(k):
    """Retrieval: the stored failure share of the k most similar tasks in OTHER families (TF-IDF cosine)."""
    def make(tr, te):
        v = TfidfVectorizer(ngram_range=(1, 2), min_df=1, sublinear_tf=True).fit([texts[i] for i in np.where(tr)[0]])
        A = v.transform([texts[i] for i in np.where(tr)[0]]); B = v.transform([texts[i] for i in np.where(te)[0]])
        sim = (B @ A.T).toarray()
        ytr = y[tr]
        famtr = fam[tr]
        out = []
        for row in sim:
            # one score per neighbouring family: its failure share, weighted by similarity
            best = {}
            for j in np.argsort(-row):
                best.setdefault(famtr[j], []).append(j)
                if len(best) > k: break
            keep = list(best)[:k]
            w = np.array([row[best[f][0]] for f in keep]); r = np.array([ytr[best[f]].mean() for f in keep])
            out.append((w * r).sum() / w.sum() if w.sum() else ytr.mean())
        return np.array(out)
    return make


print("\nLeave-family-out predictors (fitted without the family they score):")
cands = {
    "run facts (logistic)": logit(list(range(len(NUM)))),
    "task facts only": logit([NUM.index(k) for k in ("task_sentences", "task_chars", "files_named", "code_lines")]),
    "run facts minus task": logit([j for j, k in enumerate(NUM) if k not in ("task_sentences", "task_chars", "files_named", "code_lines")]),
    "retrieval k=3": rag(3), "retrieval k=5": rag(5), "retrieval k=10": rag(10),
}
scores = {}
for name, make in cands.items():
    s = lofo(make); scores[name] = s
    lo, hi = cluster_ci(s); w, _ = within(s)
    print(f"  {name:22} AUC {roc_auc_score(y, s):.3f} [{lo:.2f}, {hi:.2f}]  within-family {w:.3f}")


def narrowing(s, name):
    """Keep the runs a predicate on this score keeps; what a rule's reach would hold."""
    order = np.argsort(-s)
    print(f"\n  {name}: keep the top share of runs by score")
    for share in (.25, .4, .5, .6):
        n = int(round(share * len(rows))); keep = order[:n]
        print(f"    keep {n:3d} runs: {y[keep].sum():2d} of {y.sum()} failures, {n - y[keep].sum():3d} of {len(rows) - y.sum()} passes")

for name in ("run facts (logistic)", "retrieval k=5"):
    narrowing(scores[name], name)


# A fixed threshold set before looking: a task counts as "resembles failures" when its retrieved failure share
# is above the failure share of the other families (the base rate).
s = scores["retrieval k=5"]
base = np.array([y[fam != f].mean() for f in fam])
keep = s > base
print(f"\nretrieval k=5, threshold = base rate of the other families ({base.mean():.3f}):")
print(f"  reach {keep.sum()} of {len(rows)} runs; {y[keep].sum()} of {y.sum()} failures; {(keep & (y == 0)).sum()} passes; "
      f"families {len(set(fam[keep]))}; failure families caught {len(set(fam[keep & (y == 1)]))} of {len(set(fam[y == 1]))}")
stable = {f: y[fam == f].sum() == 0 for f in fams}
prot = sum(1 for i in np.where(keep & (y == 0))[0] if stable[fam[i]])
print(f"  of its passes, {prot} are in families that always passed")
by = {}
for i in np.where(y == 1)[0]:
    by[fam[i]] = by.get(fam[i], 0) + 1
print("  failures per family:", sorted(by.values(), reverse=True))
json.dump(dict(keys=[rows[i]["key"] for i in np.where(keep)[0]]), open(sys.argv[1].replace("facts.jsonl", "narrow.json"), "w"))
# Sensitivity: the same fixed threshold for k = 3 and 10, and with one failure family at a time removed.
for k in (3, 10):
    s2 = scores[f"retrieval k={k}"]; kp = s2 > base
    print(f"  k={k}: reach {kp.sum()}, failures {y[kp].sum()}, passes {(kp & (y == 0)).sum()}")
worst = []
for f in sorted(by):
    m = fam != f
    worst.append((roc_auc_score(y[m], s[m]), f))
print("  AUC with one failure family left out, lowest three:", [(round(a, 3), f) for a, f in sorted(worst)[:3]])
