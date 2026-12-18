"""Independent assessment of immutable public decisions with bounded execution.

Run from the exact source that made the choices. Keep original interrupted
results intact. This command has no proposal broker or selection override.
"""

from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import sys
from collections import Counter
import guarded_rebuild as g
import rebuild_variants as variants
from promotion.common import read, digest, fingerprint, write
from rrsi.control_archive import verified


def audit(root, out, key, variant_key, dest):
    m, plan, tasks, rows = g.bound(root, out, key)
    selected = read(out / "chosen.json")
    full = read(out / "variants/locked.json")
    if (
        selected["lock"] != key
        or fingerprint(full) != variant_key
        or full["design"]["parent"] != digest(out / "chosen.json")
        or full["design"]["source"] != digest(Path(variants.__file__))
    ):
        raise ValueError("unbound selection")
    jobs = {}
    ids = set()
    spent = 0
    for name in m["order"]:
        group = m["tasks"][name]
        base = g.source(Path(tasks[name]["folder"]) / "workspace")
        branch = selected["ledger"][name]
        subtotal = 0
        for i, entry in enumerate(branch):
            d = out / "drafts" / name / str(i)
            req = g.request_for(tasks[name], base, group, branch[:i])
            result = g.cached_response(d, req, plan["cli"])
            usage, cost = g.cost(result)
            if (
                usage["response_id"] in ids
                or read(d / "reserved.json")
                != dict(lock=key, before=spent, request=fingerprint(req))
                or cost != entry["charge"]
                or cost + subtotal != entry["spent"]
                or read(d / "public.json") != entry["public"]
            ):
                raise ValueError("invalid usage or decision")
            ids.add(usage["response_id"])
            spent += cost
            subtotal += cost
            if entry["public"]["eligible"]:
                if i != len(branch) - 1:
                    raise ValueError("post-success draft")
                jobs[name] = (d, entry["public"], json.loads(result["answer"]), i)
    if len(ids) != selected["calls"] or spent != selected["spent"]:
        raise ValueError("spend drift")
    for name, task, base, suite, choices in variants.attempts(root, out, key):
        for i, item in enumerate(full["results"][name]):
            if not item["report"]["eligible"]:
                continue
            line, answer = choices[i]
            d = out / "variants" / name / str(i)
            if line != item["lineage"] or read(d / "implementation.json") != answer:
                raise ValueError("derivation drift")
            jobs[name] = (d, item["report"], answer, 2)
            break
    dest.mkdir()
    write(
        dest / "bound.json",
        dict(
            initial=key,
            variants=variant_key,
            parent=digest(out / "chosen.json"),
            code=digest(Path(__file__)),
            executable_seconds=60,
            budget_unchanged=True,
        ),
    )

    def score_one(name):
        d, r, answer, _ = jobs[name]
        t = tasks[name]
        base = g.source(Path(t["folder"]) / "workspace")
        files = g.source(d / "submission")
        if (
            files != {**base, **g.validate_answer(answer, t, base)}
            or not g.public_execution(d)
            or g.evaluate_public(
                t,
                base,
                files,
                m["tasks"][name]["suite"],
                g.controller.completion(d / "output.jsonl") == "answered",
            )
        ):
            raise ValueError("public decision drift")
        ok = g.verify_candidate(dict(plan, panel_test_seconds=60), t, d, r, dest / name)
        print(name, ok, flush=True)
        return name, ok

    with ThreadPoolExecutor(max_workers=4) as pool:
        grades = dict(pool.map(score_one, sorted(jobs)))
    prior = verified(root, plan, rows)
    original = {(r["task"], r["repeat"]): r["passed"] for r in prior["rows"]}
    if len(original) != 144 or sum(original.values()) != 111:
        raise ValueError("baseline drift")
    result = {}
    for policy in (*g.PHASES, "combined"):
        counts = Counter()
        deltas = Counter()
        shared = {}
        for row in rows:
            name = row["task"]
            slot = next(r for r in m["tasks"][name]["group"] if r["key"] == row["key"])
            if row["tokens"] != slot["tokens"]:
                raise ValueError("baseline cost drift")
            branch = selected["ledger"].get(name, [])
            current = "revised" if policy == "combined" else policy
            choice = g.choose(slot, branch, current)
            if choice != selected["choices"][current][row["key"]]:
                raise ValueError("choice drift")
            if (
                policy == "combined"
                and name in jobs
                and jobs[name][3] == 2
                and slot["eligible"]
                and row["tokens"] + branch[-1]["spent"] <= g.CAP
            ):
                choice = 2
            old = original[name, row["block"]]
            new = old if choice is None else grades[name]
            counts.update(
                n=1,
                before=int(old),
                after=int(new),
                lost=int(old and not new),
                gained=int(new and not old),
                replacements=int(choice is not None),
                original_tokens=row["tokens"],
            )
            deltas[name] += int(new) - int(old)
            if slot["eligible"] and policy != "base" and (policy != "ordinary" or slot["ordinary"]):
                fee = branch[-1 if current == "revised" else 0]["spent"]
                shared[name] = fee
                counts["unshared_extra"] += fee
        counts["extra"] = sum(shared.values())
        counts["tokens_per_verified"] = (counts["original_tokens"] + counts["extra"]) / counts[
            "after"
        ]
        result[policy] = dict(counts=counts, changes={k: v for k, v in deltas.items() if v})
    report = dict(
        archive=key,
        combined=variant_key,
        scope="development replay only",
        variants=result,
        grades=grades,
        calls=len(ids),
        tokens=spent,
        timeout_confirmed=[k for k in grades if (dest / k / "timeout.json").exists()],
        search=False,
        production=False,
    )
    write(dest / "results.json", report)
    print(report)


if __name__ == "__main__":
    audit(Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3], sys.argv[4], Path(sys.argv[5]))
