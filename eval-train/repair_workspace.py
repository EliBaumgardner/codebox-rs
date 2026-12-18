"""Guarded rebuild on a public, isolated development workspace.

Return a checked patch in a new directory. Never change the input project or
use a private grader to choose a draft. A public pass is not release evidence.
"""

from pathlib import Path
from difflib import unified_diff
import json
import re
from promotion.common import digest, read, write, fingerprint
from luna import cli_study, cli_host, contract_review
import guarded_rebuild as g
import rebuild_variants as v


def load(spec, info):
    cfg = read(spec)
    if (
        set(cfg) != {"request", "editable", "binary", "examples"}
        or not isinstance(cfg["request"], str)
        or not cfg["request"].strip()
    ):
        raise ValueError("expected explicit public development request")
    if info["host_sha256"] != cli_host.host_digest() or info.get("repair_profile") != "recheck":
        raise ValueError("incompatible operator")
    binary = cfg["binary"]
    if (
        set(binary) != {"binary", "sha256"}
        or not Path(binary["binary"]).is_absolute()
        or digest(Path(binary["binary"])) != binary["sha256"]
    ):
        raise ValueError("pin the operator-approved development binary")
    base = g.source(spec.parent / "workspace")
    if (
        not {"check.sh", "example.cpp"} <= base.keys()
        or len(base) > 32
        or any(
            not re.fullmatch(r"[A-Za-z_][A-Za-z0-9_-]*\.(cpp|hpp)|check\.sh", k)
            or len(text.encode()) > 1000000
            for k, text in base.items()
        )
    ):
        raise ValueError("only a flat public C++ workspace is supported")
    if (
        not isinstance(cfg["editable"], list)
        or not isinstance(cfg["examples"], list)
        or len(cfg["examples"]) > 8
    ):
        raise ValueError("invalid scope or public example count")
    task = dict(folder=str(spec.parent), prompt=cfg["request"], editable=cfg["editable"])
    g.validate_public(task, base, base)
    suite = []
    for example in cfg["examples"]:
        item = dict(example, workspace=fingerprint(base))
        contract_review.validate(item)
        suite.append(item)
    plan = dict(
        image=g.public_review.IMAGE,
        binary=binary,
        cli=info,
        transport="codex-cli",
        delivery="state-aware",
    )
    return task, base, plan, suite


def freeze(spec, out, info):
    task, base, plan, suite = load(spec, info)
    if out.resolve().is_relative_to((spec.parent / "workspace").resolve()):
        raise ValueError("evidence must be outside the input workspace")
    out.mkdir(mode=0o700)
    result = dict(
        request=digest(spec),
        workspace=fingerprint(base),
        plan=plan,
        versions=g.identity(),
        operator=digest(Path(__file__)),
        variants=digest(Path(v.__file__)),
        max_calls=2,
        max_tokens=g.CAP,
        production=False,
        private=False,
    )
    write(out / "plan.json", result)
    return fingerprint(result)


def diff(base, final, allowed):
    pieces = []
    for k in sorted(allowed):
        if base[k] == final[k]:
            continue
        for row in unified_diff(
            base[k].splitlines(keepends=True),
            final[k].splitlines(keepends=True),
            fromfile="a/" + k,
            tofile="b/" + k,
        ):
            pieces.append(row)
            if not row.endswith("\n"):
                pieces.append("\n\\ No newline at end of file\n")
    return "".join(pieces)


def run(spec, out, lock, broker):
    proof = read(out / "plan.json")
    if (
        fingerprint(proof) != lock
        or proof["versions"] != g.identity()
        or proof["request"] != digest(spec)
        or proof["operator"] != digest(Path(__file__))
        or proof["variants"] != digest(Path(v.__file__))
    ):
        raise ValueError("rebuild input drift")
    task, base, plan, suite = load(spec, broker.info)
    if proof["workspace"] != fingerprint(base) or proof["plan"] != plan:
        raise ValueError("workspace or host changed")
    root = out / "attempts"
    root.mkdir(mode=0o700)
    initial = g.evaluate_public(task, base, base, suite, True)
    attempts = []
    ids = set()
    tokens = 0
    parents = []
    chosen = None

    def attempt(answer, lineage):
        nonlocal chosen
        d = root / str(len(attempts))
        d.mkdir()
        write(d / "lineage.json", lineage)
        write(d / "answer.json", answer)
        report = g.run_candidate(plan, task, base, suite, answer, d)
        attempts.append(dict(report=report, lineage=lineage))
        if report["eligible"]:
            chosen = d
            return True
        return False

    if initial:
        for index in range(2):
            if tokens >= g.CAP:
                break
            req = g.draft(
                task,
                base,
                suite,
                initial if suite else [],
                attempts[-1]["report"]["holds"] if index else None,
            )
            req["prompt"] = (
                "The native project's code rules prohibit code comments and conditional operators. Use named helpers for clarity. "
                + req["prompt"]
            )
            provider = root / ("provider-" + str(index))
            provider.mkdir()
            write(provider / "request.json", req)
            write(provider / "reservation.json", dict(lock=lock, spent=tokens))
            reply = broker.call(req, 120, None)
            write(provider / "response.json", reply)
            usage, fee = g.cost(reply)
            if usage["response_id"] in ids:
                raise ValueError("response reused")
            ids.add(usage["response_id"])
            tokens += fee
            write(provider / "receipt.json", dict(usage=usage, response=fingerprint(reply)))
            if tokens > g.CAP:
                raise ValueError("draft budget exceeded")
            answer = json.loads(reply["answer"])
            parents.append(answer)
            if attempt(answer, dict(rule="draft", index=index)):
                break
        if not chosen:
            for lineage, answer in list(v.proposals(parents, suite))[:4]:
                if attempt(answer, lineage):
                    break
    if fingerprint(g.source(spec.parent / "workspace")) != proof["workspace"]:
        raise ValueError("workspace changed while solving")
    result = dict(
        tokens=tokens,
        calls=len(ids),
        attempts=attempts,
        initial=initial,
        lock=lock,
        production=False,
        decision="already passes" if not initial else "retain",
        scope="public checks only",
    )
    if chosen:
        final = g.source(chosen / "submission")
        g.validate_public(task, final, base)
        if fingerprint(final) != attempts[-1]["report"]["snapshot"]:
            raise ValueError("submission changed")
        patch = diff(base, final, task["editable"])
        if not patch:
            raise ValueError("no actual change")
        file = out / "repair.patch"
        with file.open("x") as stream:
            stream.write(patch)
        result.update(decision="patch ready", patch=digest(file), index=int(chosen.name))
    write(out / "result.json", result)
    return {k: result[k] for k in ("decision", "calls", "tokens", "scope", "production")}


class RecordedDrafts:
    """Run against exact existing receipts without provider access."""

    def __init__(self, folder, info):
        self.info = info
        self.folder = folder
        self.index = 0

    def call(self, req, timeout, check):
        directory = self.folder / str(self.index) / "provider"
        if read(directory / "request.json") != req:
            raise ValueError("draft replay request drift")
        result = read(directory / "reply.json")
        usage = read(directory / "receipt.json")
        if fingerprint(result) != usage["reply"] or g.cost(result)[0] != usage["usage"]:
            raise ValueError("unverified draft receipt")
        self.index += 1
        return result


def main(args):
    import sys

    if args.action == "preview":
        print(freeze(args.root, args.out, json.load(sys.stdin)))
    elif args.action == "replay-workspace":
        if not args.reuse:
            raise ValueError("missing archived drafts")
        info = read(args.out / "plan.json")["plan"]["cli"]
        print(json.dumps(run(args.root, args.out, args.lock, RecordedDrafts(args.reuse, info))))
    else:
        cli_study.send(dict(progress=run(args.root, args.out, args.lock, cli_study.Broker())))
