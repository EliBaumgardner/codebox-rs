"""Evaluator-only case selection. Index normalized pre-intervention observations only."""

from collections import Counter, defaultdict
from itertools import zip_longest
from pathlib import Path
import random
import re
import sqlite3
import time

from .objectives import digest, seal


def classify(text):
    match = re.search(r"\[exit code (\d+)\]\s*$", text)
    if not match:
        return "unknown"
    if match[1] == "0":
        return "pass"
    if match[1] == "124":
        return "timeout"
    if re.search("undefined reference|linker command failed|ld: ", text):
        return "link"
    if re.search(r"\berror:", text):
        return "compiler"
    if re.search(r"failed:|[Aa]ssertion", text):
        return "assertion"
    return "unknown"


def public_events(steps):
    """No unrestricted shell strings, private diagnostics, final grade or candidate output."""
    edited = False
    for i, step in enumerate(steps):
        results = {x["call_id"]: x for x in step.get("observations") or []}
        for j, action in enumerate(step.get("tool_calls") or []):
            obs = results.get(action["id"])
            content = str((obs or {}).get("content", ""))
            if action["name"] in ("write_file", "edit_file"):
                edited = bool(obs and not re.search("DENIED|ERROR|failed to", content))
            if action["name"] != "run_shell":
                continue
            if (action.get("arguments") or {}).get("command") != "sh check.sh":
                continue
            yield dict(
                call=i,
                event=j,
                tool="run_shell",
                command="sh check.sh",
                after_edit=edited,
                failure=classify(content),
                receipt=digest(content) if obs else None,
            )


def case_manifest(cases, *, seed, trigger, mandatory=(), controls=()):
    """Freeze the whole assignment. A ranker cannot shrink it."""
    ids = set()
    splits = {}
    entries = []
    required, controls = set(mandatory), set(controls)
    for case in cases:
        key, split = case["key"], case["split"]
        if key in ids or split not in ("development", "validation", "confirmation", "regression"):
            raise ValueError("duplicate assignment or unknown split")
        if (case.get("exposed") and split in ("confirmation", "validation")) or (
            case.get("saturated") and split != "regression"
        ):
            raise ValueError("retired or exposed work")
        ids.add(key)
        for group in (case["family"], *case["lineage"]):
            if not group or splits.setdefault(group, split) != split:
                raise ValueError("lineage leakage")
        reasons = []
        if trigger(case):
            reasons.append("trigger")
        if key in required:
            reasons.append("protected or touched")
        if key in controls:
            reasons.append("negative control")
        entries.append(
            dict(
                key=key,
                family=case["family"],
                split=split,
                source=digest(case),
                reasons=reasons or ["complement"],
            )
        )
    if (required | controls) - ids:
        raise ValueError("missing mandatory case")
    random.Random(seed).shuffle(entries)
    return seal(dict(cases=entries, seed=seed, extractor=digest(Path(__file__))))


def terms(text):
    # Whole qualified symbols alongside camel-case and underscore components.
    whole = re.findall(r"[\w:]+", text)
    split = re.findall(r"[A-Za-z0-9]+", re.sub(r"([a-z])([A-Z])", r"\1 \2", text))
    return [x.lower() for x in whole + split if x.strip(":")]


def rank(public, query, seed, semantic=None, revision=None):
    """public maps opaque development IDs to (stratum, evaluator-redacted description)."""
    start = time.monotonic()
    groups = defaultdict(list)
    db = sqlite3.connect(":memory:")
    try:
        db.execute("""CREATE VIRTUAL TABLE cases USING fts5(id UNINDEXED, words,
                   tokenize="unicode61 tokenchars '_:'")""")
        rng = random.Random(seed)
        for key, (group, text) in sorted(public.items()):
            groups[group].append(key)
            db.execute("INSERT INTO cases VALUES (?, ?)", (key, " ".join(terms(text))))
        for group in groups.values():
            rng.shuffle(group)
        sample = [k for batch in zip_longest(*groups.values()) for k in batch if k is not None]
        match = " OR ".join('"' + t + '"' for t in sorted(set(terms(query))))
        lexical = (
            [
                k
                for (k,) in db.execute(
                    "SELECT id FROM cases WHERE cases MATCH ? ORDER BY bm25(cases), id", (match,)
                )
            ]
            if match
            else []
        )
    finally:
        db.close()
    rankings = dict(stratified=sample, bm25=lexical)
    if semantic is not None:
        if not revision or set(semantic) != set(public) or len(semantic) != len(public):
            raise ValueError("unbound semantic ranking")
        rankings["semantic"] = list(semantic)
        fused = Counter()
        for order in (lexical, semantic):
            for i, key in enumerate(order, 1):
                fused[key] += 1 / (60 + i)
        rankings["fusion"] = sorted(fused, key=lambda k: (-fused[k], k))
    return dict(
        query=query,
        seed=seed,
        index=digest(public),
        revision=revision,
        rankings=rankings,
        semantic_available=semantic is not None,
        seconds=time.monotonic() - start,
    )


def compare(ranking, labels, mandatory, strata, depth, harms=(), outside=()):
    """Unknown judgments are preserved, never silently assigned negative labels."""
    positives = {k for k, v in labels.items() if v is True}
    reports = {}
    for name, order in ranking["rankings"].items():
        if len(set(order)) != len(order) or set(order) - set(labels):
            raise ValueError("invalid ranking")
        selected = set(order[:depth])
        unknown = {k for k, v in labels.items() if v is None}
        missed = set(mandatory) - selected
        hits = selected & positives
        reports[name] = dict(
            depth=depth,
            reviewed=len(selected),
            hits=len(hits),
            recall=len(hits) / len(positives) if positives else None,
            precision=len(hits) / len(selected) if selected and not selected & unknown else None,
            coverage=dict(Counter(strata[k] for k in hits)),
            unknown=sorted(unknown),
            missed_mandatory=sorted(missed),
            missed_harm=sorted(set(harms) - selected),
            fallback=bool(missed or outside or unknown or set(harms) - selected),
            priority_only=True,
            adopted=False,
        )
    return reports


def semantic_order(public, vectors, query):
    """Cosine order for a locally supplied, versioned embedding snapshot. No solver or network."""
    from math import hypot, isfinite

    if set(vectors) != set(public) or not query or not hypot(*query):
        raise ValueError("incomplete vectors")

    def similarity(key):
        vector = vectors[key]
        if len(vector) != len(query) or not hypot(*vector):
            raise ValueError("missing vector dimension")
        score = sum(x * y for x, y in zip(vector, query)) / (hypot(*query) * hypot(*vector))
        if not isfinite(score):
            raise ValueError("nonfinite embedding")
        return score

    return sorted(public, key=lambda k: (-similarity(k), k))
