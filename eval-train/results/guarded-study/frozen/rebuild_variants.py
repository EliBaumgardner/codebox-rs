"""Build new, bounded C++ candidates from public evidence, with no additional inference.

An edit is only a hypothesis. Require an isolated build, the same native guards,
all public checks and a frozen decision before independent assessment.
"""

import argparse
from pathlib import Path
import re
import json
from promotion.common import digest, read, write, fingerprint
import guarded_rebuild as g

COPY = re.compile(
    r"(?m)^(?P<indent>[ \t]+)(?:auto|[A-Za-z_]\w*(?:::\w+)*)[ \t]+(?P<local>\w+)"
    r"[ \t]*=[ \t]*(?P<item>[a-zA-Z_]\w*)->(?P<member>[a-zA-Z_]\w*)[ \t]*;[ \t]*\n"
    r"(?P=indent)(?P=local)\(\);[ \t]*$"
)
CLOSING = re.compile(r"(?m)^([ \t]*\})[ \t]+//[ \t]*namespace(?:[ \t]+[a-zA-Z_][\w:]*)?[ \t]*$")


def namespace_cleanup(body):
    """Only normalize a trailing namespace label, never strip arbitrary comments."""
    if 'R"' in body or "/*" in body or "\\\n" in body:
        return None
    updated = CLOSING.sub(r"\1", body)
    return updated if updated != body else None


def member_crossovers(body, donor):
    """Prefer a callable invocation witnessed on another owning snapshot."""
    if any(marker in body or marker in donor for marker in ('R"', "/*", "\\\n")):
        return
    for match in COPY.finditer(body):
        local, item, member = (match[k] for k in ("local", "item", "member"))
        prefix = body[: match.start()]
        # A vector of values or an iterator into an erasable table is not enough.
        loops = list(
            re.finditer(
                r"for\s*\(\s*const\s+auto\s*&\s*" + re.escape(item) + r"\s*:\s*(\w+)\s*\)\s*\{",
                prefix,
            )
        )
        if not loops:
            continue
        loop = loops[-1]
        container = loop[1]
        local_owner = (
            r"(?m)^\s*std::vector\s*<\s*std::shared_ptr\s*<\s*[\w:]+\s*>\s*>\s+"
            + re.escape(container)
            + r"\s*;"
        )
        if not re.search(local_owner, prefix[: loop.start()]):
            continue
        between = prefix[loop.end() :]
        if "}" in between or len(between) > 400 or ";" in between:
            continue
        if not re.search(r"(?m)^\s*\w+->" + re.escape(member) + r"\(\);\s*$", donor):
            continue
        if re.search(r"\b" + re.escape(local) + r"\b", body[match.end() :].split("}", 1)[0]):
            continue
        yield (
            body[: match.start()]
            + match["indent"]
            + item
            + "->"
            + member
            + "();"
            + body[match.end() :]
        )


def proposals(parents, suite):
    """Yield distinct edits in a frozen order before any independent result."""
    seen = {fingerprint(a["sources"]) for a in parents}
    for i, parent in enumerate(parents):
        for file, body in sorted(parent["sources"].items()):
            options = []
            cleaned = namespace_cleanup(body)
            if cleaned:
                options.append(("namespace", cleaned, None))
            if len(suite) >= 2:
                for j, donor in enumerate(parents):
                    if j == i or file not in donor["sources"]:
                        continue
                    for changed in member_crossovers(body, donor["sources"][file]):
                        options.append(("direct_call", changed, j))
            for rule, changed, j in options:
                files = {**parent["sources"], file: changed}
                if fingerprint(files) in seen:
                    continue
                seen.add(fingerprint(files))
                summary = (
                    "Removed a trailing namespace label."
                    if rule == "namespace"
                    else "Invoke the member in the shared snapshot without copying the callable."
                )
                yield (
                    dict(rule=rule, base=i, donor=j, path=file, source=fingerprint(files)),
                    dict(design=rule, summary=summary, sources=files),
                )


def attempts(root, out, token):
    m, plan, tasks, _ = g.bound(root, out, token)
    parent = read(out / "chosen.json")
    if parent["lock"] != token or sorted(parent["ledger"]) != m["order"]:
        raise ValueError("unexpected parent")
    for name in m["order"]:
        previous = parent["ledger"][name]
        if any(row["public"]["eligible"] for row in previous):
            continue
        task = tasks[name]
        base = g.source(Path(task["folder"]) / "workspace")
        suite = m["tasks"][name]["suite"]
        answers = []
        for i, row in enumerate(previous):
            d = out / "drafts" / name / str(i)
            response = read(d / "response.json")
            request = g.request_for(task, base, m["tasks"][name], previous[:i])
            if g.cached_response(d, request, plan["cli"]) != response or row["public"] != read(
                d / "public.json"
            ):
                raise ValueError("unsettled parent")
            answers.append(json.loads(response["answer"]))
        yield name, task, base, suite, list(proposals(answers, suite))[:4]


def lock_variants(root, out, token):
    if (out / "grades").exists() or (out / "report.json").exists():
        raise ValueError("cannot design after independent assessment")
    folder = out / "variants"
    folder.mkdir()
    plan = read(root / "paired.json")
    plan.update(cli=read(out / "manifest.json")["design"]["cli"])
    record = dict(
        source=digest(Path(__file__)),
        parent=digest(out / "chosen.json"),
        purpose="public transformations of rejected proposals",
        inference=0,
        policy="first public pass",
        limit=4,
    )
    write(folder / "design.json", record)
    results = {}
    for name, task, base, suite, options in attempts(root, out, token):
        results[name] = []
        for i, (lineage, answer) in enumerate(options):
            d = folder / name / str(i)
            d.mkdir(parents=True)
            write(d / "lineage.json", lineage)
            write(d / "implementation.json", answer)
            report = g.run_candidate(plan, task, base, suite, answer, d)
            results[name].append(dict(lineage=lineage, report=report))
            if report["eligible"]:
                break
    payload = dict(design=record, results=results)
    write(folder / "locked.json", payload)
    print(
        fingerprint(payload),
        {
            k: [(v["lineage"]["rule"], v["report"]["holds"]) for v in entries]
            for k, entries in results.items()
        },
    )


def verify(root, out, token, variant_lock):
    folder = out / "variants"
    locked = read(folder / "locked.json")
    if (
        fingerprint(locked) != variant_lock
        or locked["design"]["source"] != digest(Path(__file__))
        or locked["design"]["parent"] != digest(out / "chosen.json")
    ):
        raise ValueError("variant drift")
    m, plan, _, _ = g.bound(root, out, token)
    prior = read(out / "report.json")
    if prior["lock"] != token or prior["source"] != fingerprint(read(out / "chosen.json")):
        raise ValueError("unbound result")
    chosen = read(out / "chosen.json")
    counts = prior["variants"]["revised"]["counts"].copy()
    changes = prior["variants"]["revised"]["changes"].copy()
    verdicts = {}
    for name, task, base, suite, options in attempts(root, out, token):
        for i, item in enumerate(locked["results"][name]):
            lineage, answer = options[i]
            d = folder / name / str(i)
            if lineage != item["lineage"] or read(d / "implementation.json") != answer:
                raise ValueError("invalid ancestry")
            if not item["report"]["eligible"]:
                continue
            if not g.public_execution(d) or g.source(d / "submission") != {
                **base,
                **answer["sources"],
            }:
                raise ValueError("unverified operation")
            passed = g.verify_candidate(plan, task, d, item["report"], folder / "grades" / name)
            verdicts[name] = passed
            # Reuse the parent's independent arm only for slots that have no selection.
            rows = [
                r
                for r in m["tasks"][name]["group"]
                if r["eligible"] and r["tokens"] + chosen["ledger"][name][-1]["spent"] <= g.CAP
            ]
            from rrsi.control_archive import verified

            ledger = read(root / "paired-ledger.json")
            old = verified(root, plan, [r for r in ledger if r["key"] in {x["key"] for x in rows}])[
                "rows"
            ]
            if len(old) != len(rows):
                raise ValueError("missing baseline")
            for row in old:
                delta = int(passed) - int(row["passed"])
                counts["replacements"] += 1
                counts["gained"] += int(delta > 0)
                counts["lost"] += int(delta < 0)
                counts["after"] += delta
                changes[name] = changes.get(name, 0) + delta
            break
    counts["tokens_per_verified"] = (counts["original_tokens"] + counts["extra"]) / max(
        1, counts["after"]
    )
    result = dict(
        counts=counts,
        changes=changes,
        grades=verdicts,
        variant=variant_lock,
        production=False,
        search=False,
    )
    write(folder / "report.json", result)
    print(result)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("op", choices=("lock", "verify"))
    parser.add_argument("root", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("lock")
    parser.add_argument("variant", nargs="?")
    args = parser.parse_args()
    if args.op == "lock":
        lock_variants(args.root, args.out, args.lock)
    else:
        verify(args.root, args.out, args.lock, args.variant)
