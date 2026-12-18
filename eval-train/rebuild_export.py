"""Export verified public development diffs and audit token accounting. No grade inputs leave the evaluator."""

from pathlib import Path
from collections import Counter
import sys
import subprocess
from promotion.common import digest, read, write, fingerprint
from repair_workspace import diff
import guarded_rebuild as g


def export_patch(dest, task, chosen):
    base = g.source(Path(task["folder"]) / "workspace")
    now = g.source(chosen / "submission")
    g.validate_public(task, now, base)
    if not g.public_execution(chosen):
        raise ValueError("no check receipt")
    patch = diff(base, now, task["editable"])
    if not patch:
        raise ValueError("empty patch")
    path = dest / (task["id"] + ".patch")
    with path.open("x") as f:
        f.write(patch)
    subprocess.run(
        ["git", "apply", "--check", str(path.resolve())],
        cwd=Path(task["folder"]) / "workspace",
        check=True,
    )
    return dict(before=fingerprint(base), after=fingerprint(now), patch=digest(path))


def export(root, source, out):
    sealed = read(source / "final/chosen.json")
    archive = read(source / "bounded/results.json")
    frozen = read(source / "final/variants/locked.json")
    manifest = read(source / "final/manifest.json")
    if (
        sealed["lock"] != fingerprint(manifest)
        or sealed["lock"] != archive["archive"]
        or fingerprint(frozen) != archive["combined"]
        or frozen["design"]["parent"] != digest(source / "final/chosen.json")
    ):
        raise ValueError("unbound choices")
    out.mkdir()
    patches = {}
    checks = {}
    ids = set()
    charges = {}

    def account(path, key):
        if (path / "usage.json").is_file():
            row = read(path / "usage.json")
            response = read(path / "response.json")
        else:
            record = read(path / "receipt.json")
            row = record["usage"]
            response = read(path / "reply.json")
            if fingerprint(response) != record["reply"]:
                raise ValueError("provider drift")
        if row["response_id"] in ids or row != g.cli_study.usage(response):
            raise ValueError("duplicate or changed charge")
        ids.add(row["response_id"])
        charges.setdefault(key, Counter()).update(
            calls=1,
            inputs=row["provider_prompt_tokens"],
            cached=row["cached_input"],
            outputs=row["provider_completion_tokens"],
            total=row["provider_prompt_tokens"] + row["provider_completion_tokens"],
        )

    for path in sorted((source / "final/drafts").glob("*/*")):
        account(path, "repair")
    if charges["repair"]["total"] != archive["tokens"] or len(ids) != archive["calls"]:
        raise ValueError("unsettled spend")
    _, tasks, _ = g.inputs(root)
    for name, passed in archive["grades"].items():
        if not passed:
            continue
        work = source / "bounded" / name
        if any(
            g.completion.markers(work / n) != (True, True) for n in ["verifier.log", "regrade.log"]
        ):
            raise ValueError("grade changed")
        if name in frozen["results"]:
            hits = [i for i, e in enumerate(frozen["results"][name]) if e["report"]["eligible"]]
            loc = source / "final/variants" / name / str(hits[0])
        else:
            loc = source / "final/drafts" / name / str(len(sealed["ledger"][name]) - 1)
        if g.source(loc / "submission") != g.source(work / "submission"):
            raise ValueError("different implementation")
        patches[name] = export_patch(out, tasks[name], loc)
        files = g.source(loc / "submission")
        checks[name] = [
            g.evaluate_public(
                tasks[name],
                g.source(Path(tasks[name]["folder"]) / "workspace"),
                files,
                manifest["tasks"][name]["suite"],
                True,
            )
            for _ in range(2)
        ]
        if any(checks[name]):
            raise ValueError("public regression")
    suite = source / "additional"
    other = read(suite / "result.json")
    new = {t["id"]: t for t in read(suite / "manifest.json")["tasks"]}
    for row in other["rows"]:
        name = row["task"]
        mode = row["method"]
        d = suite / "work" / name / mode
        for path in (
            sorted(d.glob("provider-*")) if mode == "ordinary" else sorted(d.glob("*/provider"))
        ):
            account(path, mode)
        if row["verified"]:
            if any(
                g.completion.markers(suite / "score" / name / mode / f) != (True, True)
                for f in ("verifier.log", "regrade.log")
            ):
                raise ValueError("component verification")
            if mode == "rebuild":
                patches[name] = export_patch(out, new[name], d / row["chosen"])
    if charges["ordinary"]["total"] + charges["rebuild"]["total"] != other["usage"]:
        raise ValueError("component cost changed")
    report = dict(
        patches=patches,
        token_split=charges,
        calls=len(ids),
        script=digest(Path(__file__)),
        public_rechecks=checks,
        archive=digest(source / "bounded/results.json"),
        additional=digest(suite / "result.json"),
        production=False,
        search=False,
    )
    write(out / "index.json", report)
    print(len(patches), charges, len(ids))


if __name__ == "__main__":
    export(*map(Path, sys.argv[1:]))
