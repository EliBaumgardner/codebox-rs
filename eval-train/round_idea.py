"""A single, bounded, model-authored transcript change. No inheritance."""

import json
from pathlib import Path
import re
import sys
import tempfile
from collections import Counter

from luna import cli_study, report
from promotion.common import digest, fingerprint, read, write
from rrsi import build, lineage, propose, transport

HEADER = r"## Conversation\n"
LIMIT = 200000
ARCHIVE = "18e545e11350ed6465ba2683cef95ec7c0d914dc5fd561526afa3c5cf68beda1"
POLICY = "guide/round-one.md"
TASKS = ("mapping_history", "response_args", "live_rule")


def history(home):
    path = Path("results/2026-12-17-gate-notice.json")
    if digest(path) != ARCHIVE:
        raise ValueError("historical record drift")
    data = read(path)
    groups = {}
    for name in data["paired"]:
        for arm, item in data["records"][name].items():
            folder = home / "luna-checkpoint.6GskjDtC/pairs" / (name + "-" + arm)
            d = folder / "trials" / (name + ".0.A")
            if report.evidence_hash(d) != item["evidence"]:
                raise ValueError("historical evidence drift")
            req = d / "request-1.json"
            if not req.exists():
                continue
            prompt = read(req)["prompt"]
            if not re.search(r" name=(write|edit) status=OK\]", prompt):
                continue
            group = (
                "edit_OK_with_findings"
                if "[POST_EDIT_CHECK]" in prompt
                else "edit_OK_without_inline_findings"
            )
            groups.setdefault(group, []).append((name, item["grade"], item["handoff"]))
    summary = []
    for group, rows in sorted(groups.items()):
        n = len(set(r[0] for r in rows))
        if n >= 2:
            summary.append(
                dict(
                    id=fingerprint([group, rows])[:16],
                    pattern=group,
                    families=n,
                    attempts=len(rows),
                    independent_failures=sum(r[1] == "fail" for r in rows),
                    handoffs=dict(Counter(r[2] for r in rows)),
                )
            )
    if not summary or summary[0]["pattern"] != "edit_OK_with_findings":
        raise ValueError("insufficient recurring evidence")
    return summary


def checked_spec(root, edit):
    if (
        edit["before"] != HEADER
        or not edit["after"].startswith(HEADER)
        or not edit["after"].endswith(r"\n")
    ):
        raise ValueError("header drift")
    text = edit["after"][len(HEADER) : -2]
    if (
        not re.fullmatch(r"[A-Za-z0-9 ,.:;!?_'()/=-]{1,280}", text)
        or not text.strip()
        or propose.DENY.search(text)
    ):
        raise ValueError("expected a short plain instruction")
    change = dict(component="transcript", edit=edit)
    with tempfile.TemporaryDirectory() as tmp:
        child = Path(tmp) / "child"
        sha = build.reconstruct(root, child, [change])
        return dict(
            root=build.identity(root),
            source=sha,
            patch=fingerprint(propose.patch(root, child)),
            changes=[change],
        )


def requests(summary, root, idea=None):
    excerpts = {"transcript": propose.window(root, "transcript")}
    if idea is None:
        req = propose.request(summary, [], excerpts)
        req["schema"]["properties"]["component"]["enum"] = ["transcript"]
        req["schema"]["properties"]["evidence"]["enum"] = [summary[0]["id"]]
        req["prompt"] += (
            "\nThe only editable site is one new sentence under the Conversation heading on follow-up turns. Diagnose tool execution vs verification from the supplied group with findings. A successful edit tool may have later diagnostic text. A public example can pass while other requirements fail. Choose a concrete instructional intervention and predict a next action, contrasted with an alternative explanation. No new tools, code logic, permissions or extra calls. No task names. Keep each field under 400 characters."
        )
        return req
    return dict(
        mode="proposal",
        files={},
        prompt="Implement the approved hypothesis by writing the precise instruction to insert immediately below the existing Conversation heading, before the numbered tool and user turns. Return only the new wording in the instruction field. Keep it actionable for a C++ developer. At most 280 ASCII characters. Only letters, digits, spaces, commas, periods and hyphens. No source code, quoting, paths, task names or markup. Avoid the standalone words use, include, command, process, verifier, grader, path, env, file, unsafe, fn, impl, static, pub, mod, core, lib and std. Keep permissions and tool protocols unchanged. Hypothesis: "
        + json.dumps(idea),
        schema=dict(
            type="object",
            properties=dict(instruction=dict(type="string", maxLength=280)),
            required=["instruction"],
            additionalProperties=False,
        ),
    )


def generate(base, plan, live):
    root = base / "current"
    out = base / "proposal"
    if not live and not (out / "result.json").exists():
        raise ValueError("missing proposal")
    if live and not (base / "controls.json").exists():
        raise ValueError("root controls required")
    if live and out.exists():
        raise ValueError("reserved proposal")
    with lineage.exclusive(out, plan) as journal:

        def ask(label, req):
            path = out / (label + ".json")

            def dispatch():
                if not live:
                    raise ValueError("no dispatch on replay")
                raw = transport.connection(plan).call(req, 240, None)
                write(path, dict(request=req, response=raw))
                u = cli_study.usage(raw)
                if raw["exit"] or raw.get("error"):
                    raise ValueError("unverified proposal")
                return dict(
                    result=digest(path),
                    responses=[u["response_id"]],
                    costs=dict(
                        proposer=dict(
                            calls=1,
                            tokens=u["provider_prompt_tokens"]
                            + u["provider_completion_tokens"],
                            seconds=raw["seconds"],
                        )
                    ),
                )

            sha = journal.metered(
                label,
                req,
                "proposer",
                dict(calls=2, tokens=2 * LIMIT, seconds=480),
                dict(calls=1, tokens=LIMIT),
                dispatch,
            )
            if digest(path) != sha or read(path)["request"] != req:
                raise ValueError("proposal drift")
            return json.loads(read(path)["response"]["answer"])

        summary = plan["summary"]
        blocked = {t["id"] for t in plan["tasks"]} | {
            f for t in plan["tasks"] for f in t["editable"]
        }
        idea = propose.hypothesis(
            ask("hypothesis", requests(summary, root)), summary, []
        )
        propose.check_leakage(idea, blocked)
        if idea["component"] != "transcript" or idea["evidence"] != summary[0]["id"]:
            raise ValueError("unsupported idea")
        journal.once("idea", idea, lambda: idea)
        wording = ask("edit", requests(summary, root, idea))
        if set(wording) != {"instruction"}:
            raise ValueError("invalid instruction")
        edit = dict(before=HEADER, after=HEADER + wording["instruction"] + r"\n")
        propose.check_leakage(edit, blocked)
        spec = checked_spec(root, edit)
        return journal.finish(dict(idea=idea, request=spec, parent="H0", advance=False))


if __name__ == "__main__":
    base = Path.cwd().parent
    plan = read(base / "plan.json")
    action, lock = sys.argv[1:]
    if (
        action not in ("propose", "audit")
        or fingerprint(plan) != lock
        or plan["transport_digest"] != transport.version()
        or plan["proposer"] != digest(Path(__file__))
        or plan["source"] != build.identity(base / "current")
        or plan["summary"] != history(Path.home() / "runs")
        or plan["protocol"] != digest(Path(POLICY))
    ):
        raise ValueError("unbound proposal")
    print(
        json.dumps(dict(progress=generate(base, plan, action == "propose"))), flush=True
    )
