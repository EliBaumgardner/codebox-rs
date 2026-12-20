"""The controller owns the search. A proposer sees only its own development history."""

import base64
import json
from pathlib import Path
import random
import tempfile
import time
from eval_suite import campaign, calibration
from luna.cli_study import usage
from promotion.common import digest, files, fingerprint, read, write
from . import build, evidence, propose, selection, transport
from .lineage import exclusive
from . import study as schema, selectors, readiness, qualification, stability

LANES = ("recursive", "fixed")


def groups(plan, blocks, private, release, history):
    reserved = {f: set() for f in ("family", "case", "id")}
    for record in history:
        for f in ("family", "case"):
            reserved[f].add(record[f])
    for name, tasks in [
        ("base", plan["tasks"]),
        *[(str(i), b) for i, b in enumerate(blocks)],
        ("research", private),
        ("confirmation", release),
    ]:
        local = {f: set() for f in reserved}
        if tasks is None:
            continue
        if not tasks:
            raise ValueError("empty panel")
        for t in tasks:
            if not t.get("editable") or len(t["prompts"]) != 1:
                raise ValueError("need single repair work")
            for f in reserved:
                if t[f] in local[f] or (
                    t[f] in reserved[f]
                    and not (name == "base" and t["split"] == "evolve")
                ):
                    raise ValueError("overlap in " + f)
                local[f].add(t[f])
        for f in reserved:
            reserved[f].update(local[f])


def load(spec):
    cfg = read(spec)
    if cfg.get("version") == 2:
        return schema.load(spec, cfg, groups)
    if cfg.get("version", 1) != 1:
        raise ValueError("unknown study version")
    root = spec.resolve().parent
    plan = campaign.plan_from(root / cfg["plan"])
    if (
        plan.get("transport") != "rrsi-cli"
        or plan["repeats"] < 3
        or not 0 < plan["alpha"] <= 0.05
    ):
        raise ValueError("requires a frozen low-effort matched CLI plan")
    if (
        set(plan["arms"]) != {"baseline", "milestone", "probe"}
        or len({a["sha256"] for a in plan["arms"].values()}) != 3
        or {t["split"] for t in plan["tasks"]} != {"evolve", "val", "retention"}
    ):
        raise ValueError("independent controls required")
    source = (root / cfg["source"]).resolve()
    if (
        build.identity(source) != cfg["source_digest"]
        or plan["arms"]["baseline"]["sha256"] != cfg["binary_digest"]
    ):
        raise ValueError("study root drift")
    for name in ("baseline", "probe"):
        if b"deduplicate-reads" not in Path(plan["arms"][name]["binary"]).read_bytes():
            raise ValueError("native read references missing")
    record = read(root / cfg["snapshot"])
    snapshot = record["builds"]
    if (
        not record["deduplicate_reads"]
        or snapshot["H0"]["source"] != cfg["source_digest"]
        or snapshot["H0"]["sha256"] != cfg["binary_digest"]
        or snapshot["rebuild"]["sha256"] != cfg["binary_digest"]
        or snapshot["probe.bin"]["sha256"] != plan["arms"]["probe"]["sha256"]
        or record["patch"]
        != digest(Path(__file__).parents[1] / "results/rrsi-state-cue.patch")
    ):
        raise ValueError("snapshot or probe mismatch")
    archive = root / cfg["evidence"]
    if digest(archive) != cfg["evidence_digest"]:
        raise ValueError("changed evidence")
    records = read(archive)["records"]
    summaries = evidence.summarize(records)["summary"]
    if not summaries:
        raise ValueError("no recurring development evidence")
    blocks = [campaign.load_tasks(root, b) for b in cfg["blocks"]]
    if not 2 <= len(blocks) <= 50 or any(
        t["split"] != "evolve" for b in blocks for t in b
    ):
        raise ValueError("reserve fresh development blocks")
    private = (root / cfg["private"]).resolve()
    if private.is_relative_to(Path(__file__).resolve().parents[2]):
        raise ValueError("private batches belong outside source")
    reserve = read(private)
    research, release = [
        campaign.load_tasks(private.parent, reserve[k], sealed=True)
        for k in ("research", "confirmation")
    ]
    groups(plan, blocks, research, release, records)
    budgets = cfg["budgets"]
    for limits in (
        budgets["lane"],
        budgets["validation"],
        budgets["research"],
        budgets["confirmation"],
    ):
        if set(limits) != {"tokens", "trials", "seconds", "calls"} or any(
            type(v) is not int or v <= 0 for v in limits.values()
        ):
            raise ValueError("invalid budget")
    return dict(
        plan=plan,
        blocks=blocks,
        research=research,
        release=release,
        private=str(private),
        source=str(source),
        summary=summaries,
        config=cfg,
    )


def preflight(study):
    if study["config"].get("version") == 2:
        return schema.preflight(study)
    p = study["plan"]
    c = study["config"]
    dev = [t for t in p["tasks"] if t["split"] != "val"]
    k = p["repeats"]
    n = len(study["blocks"])
    bounds = selection.feasibility(
        p["alpha"],
        k,
        sum(t["protected"] for t in dev),
        2 * n,
        len(study["release"]),
        c["planning_gain"],
    )
    # Check token bounds independently from quality. This is a necessary condition only.
    bounds["minimum_token_saving"] = bounds["quality_half_width"] * p["token_cap"]
    # Each lane also pays for its own control runs, whether its parent advanced or not.
    sizes = dict(
        lane=k * sum(4 * len(dev) + 2 * len(b) for b in study["blocks"]),
        validation=k
        * (
            (2 * n + 2) * len(p["tasks"])
            + 2 * n * sum(t["split"] == "evolve" for t in dev)
        ),
        research=k * 3 * len(study["research"]),
        confirmation=k * 3 * len(study["release"]),
    )
    cal = calibration.preflight(
        dict(p, tasks=dev, arms={"baseline": None, "control": None, "probe": None})
    )
    holds = list(cal["reasons"])
    for key, count in sizes.items():
        limit = c["budgets"][key]
        extra = 2 * n if key == "lane" else 0
        if (
            count > limit["trials"]
            or count + extra > limit["calls"]
            or (count + extra) * p["token_cap"] > limit["tokens"]
        ):
            holds.append("insufficient " + key + " budget")
    if (
        not bounds["protected_perfect_possible"]
        or not bounds["private_perfect_possible"]
        or not bounds["quality_possible"]
    ):
        holds.append("release design lacks headroom")
    if any(2 ** (-len(b)) > p["alpha"] / (2 * n) for b in study["blocks"]):
        holds.append("insufficient winning families")
    if 2 ** (-len(study["research"])) > p["alpha"] / 3:
        holds.append("research comparison lacks headroom")
    return dict(calibration=cal, bounds=bounds, reservations=sizes, holds=holds)


def receipt(bucket, result, ids=(), tokens=0, trials=0, seconds=0):
    return dict(
        result=result,
        responses=list(ids),
        costs={
            bucket: dict(tokens=tokens, trials=trials, calls=len(ids), seconds=seconds)
        },
    )


class Runtime:
    def __init__(self, study, journal):
        self.study = study
        self.plan = study["plan"]
        self.cfg = study["config"]
        self.journal = journal
        self.remaining_trials = {}
        self.base = Path(study["source"])
        self.out = journal.root
        self.arms = {
            "H0": self.plan["arms"]["baseline"],
            **{k: v for k, v in self.plan["arms"].items() if k == "milestone"},
        }
        self.changes = {"H0": []}
        self.blocked = {t["id"] for t in self.plan["tasks"] + sum(study["blocks"], [])}
        self.blocked.update(
            t["family"] for t in self.plan["tasks"] + sum(study["blocks"], [])
        )
        self.blocked.update(s for t in self.plan["tasks"] for s in t["editable"])
        for task in study.get("winner_tasks", []):
            self.blocked.update((task["id"], task["family"], *task["editable"]))

    def charge(self, label, bucket, inputs, tokens, trials, calls, fn):
        limits = self.cfg["budgets"][
            "lane" if bucket in self.study.get("lanes", LANES) else bucket
        ]

        def guarded():
            used = self.journal.usage.get(bucket, {})
            with transport.allowance(
                min(calls, limits["calls"] - used.get("calls", 0)),
                limits["seconds"] - used.get("seconds", 0),
            ):
                return fn()

        if self.journal.cursor == len(self.journal.rows):
            calls = min(
                calls,
                limits["calls"] - self.journal.usage.get(bucket, {}).get("calls", 0),
            )
            if calls <= 0:
                raise ValueError("exhausted call budget")
        return self.journal.metered(
            label,
            inputs,
            bucket,
            limits,
            dict(tokens=tokens, trials=trials, calls=calls),
            guarded,
        )

    def ask(self, label, lane, request):
        def invoke():
            response = transport.connection(self.plan).call(
                request, self.plan["timeout"], None
            )
            record = usage(response)
            if response.get("error") or response["exit"]:
                raise ValueError("unverified proposal")
            tokens = (
                record["provider_prompt_tokens"] + record["provider_completion_tokens"]
            )
            write(
                self.out / label / "call.json", dict(request=request, response=response)
            )
            return receipt(
                lane,
                dict(
                    answer=response["answer"],
                    digest=digest(self.out / label / "call.json"),
                ),
                [record["response_id"]],
                tokens,
                0,
                response["seconds"],
            )

        result = self.charge(label, lane, request, self.plan["token_cap"], 0, 1, invoke)
        if result["digest"] != digest(self.out / label / "call.json"):
            raise ValueError("proposal evidence drift")
        try:
            return json.loads(result["answer"])
        except ValueError:
            return None

    def prepare(self, lane, index, parent, history):
        label = f"{lane}/{index}"
        dest = self.out / label
        dest.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory() as tmp:
            src = Path(tmp) / "parent"
            build.reconstruct(self.base, src, self.changes[parent])
            excerpts = {k: propose.window(src, k) for k in propose.WINDOWS}
            current = list(self.study["summary"])
            if history:
                current.extend(history[-1].get("feedback", []))
            body = self.ask(
                label + "/idea",
                lane,
                propose.request(current, history, excerpts),
            )
            try:
                idea = propose.hypothesis(body, current, history)
                propose.check_leakage(idea, self.blocked)
            except ValueError as exc:
                return dict(reason=str(exc))
            edit = self.ask(
                label + "/edit", lane, propose.request(None, None, excerpts, idea)
            )
            info = dict(hypothesis=idea)
            try:
                changes = self.changes[parent] + [
                    dict(component=idea["component"], edit=edit)
                ]
                child = Path(tmp) / "child"
                sha = build.reconstruct(self.base, child, changes)
                delta = propose.patch(src, child)
                cumulative = propose.patch(self.base, child)
                propose.check_leakage(edit, self.blocked)
                info.update(source=sha, patch=fingerprint(delta))
                if any(
                    h.get("source") == sha or h.get("patch") == info["patch"]
                    for h in history
                ):
                    raise ValueError("duplicate candidate")
            except ValueError as exc:
                return dict(info, reason=str(exc))
            for key, value in (
                ("change.patch", delta),
                ("cumulative.patch", cumulative),
            ):
                path = dest / key
                if not path.exists():
                    path.write_text(value)
                if path.read_text() != value:
                    raise ValueError("patch drift")
            binary, result = self.compile(label, lane, changes, sha, cumulative)
            if result.get("error"):
                return dict(info, reason=result["error"], log=result["log"])
            if any(
                a["sha256"] == result["sha256"]
                for key, a in self.arms.items()
                if key == parent or key.startswith(lane)
            ):
                return dict(info, reason="unchanged executable")
            name = f"{lane}_{index}"
            self.arms[name] = dict(binary=str(binary), sha256=result["sha256"])
            self.changes[name] = changes
            return dict(
                info,
                candidate=name,
                binary=result["sha256"],
                build_seconds=result["seconds"],
            )

    def compile(self, label, lane, changes, sha, cumulative):
        dest = self.out / label
        dest.mkdir(parents=True, exist_ok=True)
        spec = dict(
            root=self.cfg["source_digest"],
            changes=changes,
            source=sha,
            patch=fingerprint(cumulative),
        )
        binary = dest / "codebox-rig"

        def compile_one():
            response = transport.connection(self.plan).call(
                dict(mode="rrsi-build", build=spec), 5400, None
            )
            if response.get("error"):
                if "log" not in response:
                    raise ValueError("build transport failure")
                return response
            data = base64.b64decode(response.pop("body"), validate=True)
            if not data.startswith(b"\x7fELF") or response["source"] != sha:
                raise ValueError("invalid build")
            binary.write_bytes(data)
            binary.chmod(0o555)
            return response

        def build_receipt():
            started = time.monotonic()
            built = compile_one()
            return receipt(lane, built, seconds=time.monotonic() - started)

        result = self.charge(label + "/build", lane, spec, 0, 0, 1, build_receipt)
        if not result.get("error") and digest(binary) != result["sha256"]:
            raise ValueError("build drift")
        return binary, result

    def ablate(self, name):
        # Diagnostics are isolated from proposals and never change locked finalists.
        changes = self.changes[name]
        if len(changes) < 2:
            return []
        dev = [t for t in self.plan["tasks"] if t["split"] == "evolve"]
        report = []
        for index in range(len(changes)):
            subset = changes[:index] + changes[index + 1 :]
            label = f"ablation/{name}/{index}"
            with tempfile.TemporaryDirectory() as tmp:
                path = Path(tmp) / "source"
                try:
                    sha = build.reconstruct(self.base, path, subset)
                    delta = propose.patch(self.base, path)
                except ValueError:
                    report.append(dict(omitted=index, status="dependent edits"))
                    continue
            binary, result = self.compile(label, "validation", subset, sha, delta)
            if result.get("error"):
                report.append(dict(omitted=index, status="unbuildable"))
                continue
            self.arms[label] = dict(binary=str(binary), sha256=result["sha256"])
            rows = self.measure(
                label + "/comparison",
                "validation",
                dev,
                dict(full=name, without=label),
                self.plan["seed"] + 2000 + index,
            )
            diff = selection.contrasts(
                rows, "without", "full", dev, self.plan["repeats"]
            )
            report.append(
                dict(
                    omitted=index,
                    status="diagnostic",
                    extra_passes=sum(diff),
                    token_delta=sum(
                        r["tokens"] * (1 if r["arm"] == "full" else -1) for r in rows
                    ),
                )
            )
        return report

    def measure(self, label, bucket, tasks, arms, seed):
        dest = self.out / label
        p = dict(
            self.plan,
            tasks=tasks,
            arms={a: self.arms[b] for a, b in arms.items()},
            seed=seed,
        )
        count = len(tasks) * len(arms) * p["repeats"]
        p["max_trials"] = count

        def execute():
            started = time.monotonic()
            rows = campaign._run(p, dest)
            ids = []
            for file in sorted(dest.glob("trials/*/0/usage.jsonl")):
                ids.extend(
                    json.loads(s)["response_id"] for s in file.read_text().splitlines()
                )
            return receipt(
                bucket,
                dict(rows=rows, evidence=fingerprint(files(dest))),
                ids,
                sum(r["tokens"] for r in rows),
                count,
                time.monotonic() - started,
            )

        data = self.charge(
            label,
            bucket,
            p,
            count * p["token_cap"],
            count,
            self.cfg["budgets"][
                "lane" if bucket in self.study.get("lanes", LANES) else bucket
            ]["calls"],
            execute,
        )
        if fingerprint(files(dest)) != data["evidence"]:
            raise ValueError("trial evidence drift")
        stats = {}
        for arm in arms:
            observed = [r for r in data["rows"] if r["arm"] == arm]
            count = sum(r["passed"] for r in observed)
            tokens = sum(r["tokens"] for r in observed)
            stats[arm] = dict(
                attempts=len(observed),
                passes=count,
                functional_passes=sum(
                    r.get("functional_grade", r["status"]) == "pass" for r in observed
                ),
                incomplete_handoffs=sum(
                    "incomplete_handoff" in r.get("issues", []) for r in observed
                ),
                answer_reviews=sum(bool(r.get("review_answer")) for r in observed),
                answered_passes=sum(
                    r["passed"] and r.get("handoff") == "answered" for r in observed
                ),
                invalid=sum(
                    r["status"] not in ("pass", "fail", "missing_edit")
                    for r in observed
                ),
                solved_per_token=count / tokens if tokens else None,
                wrong=sum(
                    r.get("functional_grade", r["status"]) == "fail" for r in observed
                ),
                missing=sum(r["status"] == "missing_edit" for r in observed),
                answered=sum(r.get("handoff") == "answered" for r in observed),
                tokens=tokens,
                tokens_per_pass=tokens / count if count else None,
                seconds=sum(r["seconds"] for r in observed),
                referenced_reads=sum(
                    (r.get("read_savings") or {}).get("references", 0) for r in observed
                ),
                bytes_removed=sum(
                    (r.get("read_savings") or {}).get("bytes_removed", 0)
                    for r in observed
                ),
            )
        campaign.lock(self.out / "metrics" / (label + ".json"), stats)
        self.remaining_trials[bucket] = self.remaining_trials.get(bucket, 0) + len(
            data["rows"]
        )
        return data["rows"]


def select_candidate(
    runtime,
    label,
    lane,
    policy,
    parent,
    name,
    index,
    block,
    history,
    tolerance,
    comparisons,
    first=None,
):
    p = runtime.plan
    previous = 0
    rows = []
    for look in selectors.schedule(policy, len(block)):
        portion = block[previous:look]
        part = runtime.measure(
            label + f"/fresh-{look}",
            lane,
            portion,
            dict(parent=parent, child=name),
            p["seed"] + 10000 + 2 * index + int(previous > 0),
        )
        rows.extend(part)
        remaining = runtime.study["config"]["budgets"]["lane"][
            "trials"
        ] - runtime.remaining_trials.get(lane, len(rows))
        decision = selectors.decide(
            policy,
            rows,
            block[:look],
            p["repeats"],
            p["alpha"],
            comparisons,
            len(block),
            remaining,
            history,
            tolerance,
        )
        if first is not None:
            cfg = runtime.study["config"]
            fresh = stability.Panel.measured(
                rows, block, cfg["target_families"], p["repeats"]
            )
            audit = stability.review(first, fresh, tolerance, cfg["saving"])
            decision["stability"] = audit
        runtime.journal.choice(label, look, decision)
        if decision["action"] != "request":
            return decision
        previous = look
    raise ValueError("unsettled final look")


def evolve(runtime, baseline, tolerance, *, offline=None):
    if offline is not None:
        from . import parent_policy

        if isinstance(runtime, Runtime) or not getattr(runtime, "offline_only", False):
            raise ValueError("refinement requires offline evidence")
        return parent_policy.search(runtime, **offline)
    p = runtime.plan
    blocks = runtime.study["blocks"]
    dev = [t for t in p["tasks"] if t["split"] != "val"]
    lanes = runtime.study.get("lanes", dict.fromkeys(LANES, "paired"))
    states = {
        lane: dict(parent="H0", best="H0", high=baseline, accepted=[]) for lane in lanes
    }
    history = {lane: [] for lane in lanes}
    sandbox = {}
    for i, block in enumerate(blocks):
        order = list(lanes)
        random.Random(p["seed"] + i).shuffle(order)
        # No fresh outcomes are visible until every proposal is frozen.
        prepared = {}
        for lane in order:
            parent = states[lane]["parent"]
            start = sandbox.pop(lane, parent)
            info = runtime.prepare(lane, i, start, history[lane])
            info.update(
                parent=parent,
                parent_binary=runtime.arms[parent]["sha256"],
                edit_base=start,
            )
            prepared[lane] = info
        for lane in order:
            state = states[lane]
            parent = state["parent"]
            label = f"{lane}/{i}"
            info = prepared[lane]
            if "candidate" in info:
                name = info["candidate"]
                rows = runtime.measure(
                    label + "/common",
                    lane,
                    dev,
                    dict(baseline="H0", parent=parent, best=state["best"], child=name),
                    p["seed"] + 2 * i,
                )
                policy = lanes[lane]
                scoped = policy == "stability"
                common = selection.screen(
                    rows,
                    dev,
                    p["repeats"],
                    state["high"],
                    tolerance,
                    provisional=scoped,
                )
                details = evidence.feedback(runtime.out / label / "common", dev, rows)
                campaign.lock(runtime.out / label / "feedback.json", details)
                info["feedback"] = details["summary"]
                paired = None
                if not common.get("branch_holds", common["holds"]):
                    first = None
                    if scoped:
                        targets = runtime.study["config"]["target_families"]
                        first = stability.Panel.measured(
                            rows, dev, targets, p["repeats"]
                        )
                    paired = select_candidate(
                        runtime,
                        label,
                        lane,
                        policy,
                        parent,
                        name,
                        i,
                        block,
                        history[lane],
                        tolerance,
                        len(lanes) * len(blocks),
                        first,
                    )
                    if scoped:
                        info["stability"] = paired["stability"]
                result = selection.advance(
                    state,
                    name,
                    common,
                    paired,
                    inherit=lane.endswith("recursive"),
                    can_extend=info["edit_base"] == parent and i + 1 < len(blocks),
                )
                finalist = runtime.study.get("finalist")
                if finalist and lane == finalist["lane"] and i in finalist["rounds"]:
                    # The study locked these slots before proposal generation.
                    # A separate parent vote must not preselect their winners.
                    from .winner_native import admissible

                    if admissible(rows, dev, paired, p["token_cap"]):
                        result["state"]["shortlist"] = state.get("shortlist", []) + [
                            name
                        ]
                        result["state"]["tolerance"] = tolerance
                if result["provisional"]:
                    sandbox[lane] = name
                    info["provisional"] = True
                states[lane] = result["state"]
                info.update(
                    accepted=result["accepted"],
                    holds=result["holds"],
                    common=common["scores"],
                    paired=(
                        None
                        if not paired
                        else {
                            k: paired[k]
                            for k in ("signal", "delta", "tokens", "p_gain")
                        }
                    ),
                )
            # Never give the proposer task identifiers or the other arm's history.
            snapshot = dict(info=info, state=states[lane])
            saved = runtime.journal.once(
                label + "/decision", snapshot, lambda: snapshot
            )
            if saved != snapshot:
                raise ValueError("decision replay mismatch")
            history[lane].append(info)
    return states, history


def consume(study, tasks, locked, out):
    import fcntl

    directory = Path(study["private"]).parent / ".consumed"
    directory.mkdir(mode=0o700, exist_ok=True)
    with (directory / "lock").open("a") as handle:
        fcntl.flock(handle, fcntl.LOCK_EX)
        for t in tasks:
            for key in (t["case"], "family-" + fingerprint(t["family"])):
                campaign.lock(
                    directory / key, dict(plan=fingerprint(locked), output=str(out))
                )


def conclude(runtime, states):
    study = runtime.study
    p = runtime.plan
    options = {lane: s["accepted"] for lane, s in states.items()}
    candidates = [c for seq in options.values() for c in seq]
    result = dict(decision="retain", production=False, scope=study["config"]["scope"])
    if result["scope"] == "development":
        if "finalist" in study:
            from . import winner_native

            result["development_winner"] = winner_native.conclude(runtime, states)
        return dict(result, reason="development only")
    winners = dict.fromkeys(states, "H0")
    if candidates:
        arms = dict(baseline="H0", **{c: c for c in candidates})
        if "milestone" in runtime.arms:
            arms["milestone"] = "milestone"
        rows = runtime.measure(
            "validation", "validation", p["tasks"], arms, p["seed"] + 1000
        )
        reports = campaign.report(dict(p, arms=arms), rows)
        campaign.lock(runtime.out / "validation-reports.json", reports)
        for lane, choices in options.items():
            winners[lane] = (
                campaign.select({c: reports[c] for c in choices}, "quality") or "H0"
            )
    locked = {
        lane: dict(id=name, sha256=runtime.arms[name]["sha256"])
        for lane, name in winners.items()
    }
    campaign.lock(runtime.out / "finalists.json", locked)
    result["finalists"] = locked
    if set(winners.values()) == {"H0"}:
        return dict(result, reason="no validated finalist")
    result["ablations"] = {
        lane: runtime.ablate(name)
        for lane, name in winners.items()
        if lane.endswith("recursive")
    }
    tasks = study["research"]
    consume(study, tasks, locked, runtime.out)
    rows = runtime.measure(
        "research", "research", tasks, dict(baseline="H0", **winners), p["seed"] + 1001
    )
    policies = study["config"]["policies"]
    pairs = (
        [("paired_recursive", policies[1] + "_recursive")] if len(policies) == 2 else []
    )
    pairs.extend((q + "_fixed", q + "_recursive") for q in policies)
    pairs.extend(("baseline", lane) for lane in states)
    result["research"] = {}
    for old, new in pairs:
        report = selection.compare(
            rows, old, new, tasks, p["repeats"], p["alpha"], len(pairs)
        )
        result["research"][old + " vs " + new] = dict(
            report, distinct=winners.get(old, "H0") != winners[new]
        )
    # An exploratory edit is never a second confirmed ancestor.
    result["accumulated"] = {
        lane: lane.endswith("recursive")
        and name != "H0"
        and any(
            len(runtime.changes[ancestor]) < len(runtime.changes[name])
            and runtime.changes[name][: len(runtime.changes[ancestor])]
            == runtime.changes[ancestor]
            for ancestor in options[lane]
        )
        for lane, name in winners.items()
    }
    result["claims"] = {}
    for policy in policies:
        lane = policy + "_recursive"
        transfer = result["research"]["baseline vs " + lane]
        inheritance = result["research"][policy + "_fixed vs " + lane]
        result["claims"][policy] = dict(
            transfer=transfer["distinct"] and transfer["nominate"],
            inheritance=result["accumulated"][lane]
            and transfer["nominate"]
            and inheritance["distinct"]
            and inheritance["nominate"],
            replicated=False,
        )
    if len(policies) == 2:
        primary = result["research"][
            "paired_recursive vs " + policies[1] + "_recursive"
        ]
        result["primary_signal"] = (
            primary["distinct"]
            and primary["nominate"]
            and primary["delta"] >= study["config"]["useful"]
        )
        result["adopt"] = False
    return dict(
        result,
        reason="single research search requires independent replication and production review",
    )


def finalize(runtime, states):
    if runtime.study["config"].get("version") == 2:
        return conclude(runtime, states)
    p = runtime.plan
    study = runtime.study
    options = {lane: s["accepted"] for lane, s in states.items()}
    candidates = [c for seq in options.values() for c in seq]
    if not candidates:
        return dict(decision="retain", reason="no qualifying proposals")
    arms = dict(baseline="H0", milestone="milestone", **{c: c for c in candidates})
    rows = runtime.measure(
        "validation", "validation", p["tasks"], arms, p["seed"] + 1000
    )
    comparisons = campaign.report(dict(p, arms=arms), rows)
    winners = {
        lane: campaign.select({c: comparisons[c] for c in choices}, "quality") or "H0"
        for lane, choices in options.items()
    }
    locked = {
        lane: dict(id=name, sha256=runtime.arms[name]["sha256"])
        for lane, name in winners.items()
    }
    campaign.lock(runtime.out / "validation-reports.json", comparisons)
    path = runtime.out / "finalists.json"
    campaign.lock(path, locked)
    if set(winners.values()) == {"H0"}:
        return dict(decision="retain", reason="no validated finalist", finalists=locked)
    ablations = runtime.ablate(winners["recursive"])
    tasks = study["research"]
    consume(study, tasks, locked, runtime.out)
    rows = runtime.measure(
        "research", "research", tasks, dict(baseline="H0", **winners), p["seed"] + 1001
    )
    pairs = {}
    for old, new in (
        ("baseline", "recursive"),
        ("baseline", "fixed"),
        ("fixed", "recursive"),
    ):
        pairs[old + "_" + new] = selection.compare(
            rows, old, new, tasks, p["repeats"], p["alpha"], 3
        )
    name = winners["recursive"]
    accumulated = name != "H0" and len(runtime.changes[name]) >= 2
    transfer = name != "H0" and pairs["baseline_recursive"]["nominate"]
    advantage = accumulated and transfer and pairs["fixed_recursive"]["nominate"]
    result = dict(
        decision="retain",
        finalists=locked,
        accumulated=accumulated,
        ablations=ablations,
        transfer=transfer,
        recursion_signal=advantage,
        research={
            key: {k: r[k] for k in ("nominate", "delta", "p_gain", "tokens", "holds")}
            for key, r in pairs.items()
        },
    )
    if not transfer:
        return dict(result, reason="no independent recursive transfer")
    reports = comparisons[name]
    if (
        any(
            v["protected_uncertain"]
            or v["regressions"]
            or v["losses"]
            or v["tokens_delta"] > 0
            or v["total_tokens_delta"] > 0
            for v in reports.values()
        )
        or not reports["baseline/evolve"]["eligible"]
    ):
        return dict(result, reason="release retention, cost or development hold")
    tasks = study["release"]
    consume(study, tasks, locked, runtime.out)
    controls = dict(baseline="H0", milestone="milestone", **{name: name})
    rows = runtime.measure(
        "confirmation", "confirmation", tasks, controls, p["seed"] + 1002
    )
    private = campaign.report(dict(p, arms=controls, tasks=tasks), rows)[name]
    campaign.lock(runtime.out / "confirmation-report.json", private)
    good = all(
        v["decision"] == "improved"
        and not v["losses"]
        and not v["protected_uncertain"]
        and v["tokens_delta"] <= 0
        and v["total_tokens_delta"] <= 0
        for v in private.values()
    )
    # Experimental H0 differs from the installed release. Never mint a release authorization.
    return dict(
        result,
        independent_confirmation=good,
        reason=(
            "requires production comparison and signed review"
            if good
            else "confirmation failed"
        ),
    )


def run_v2(study, out, *, collect=False, check_only=False, replay=False):
    out = out.resolve()
    if (out / "study.json").is_file() and read(out / "study.json")["study"] != study:
        raise ValueError("changed study before resume")
    check = preflight(study)
    if check["holds"]:
        return dict(decision="retain", preflight=check, holds=check["holds"])
    proof = qualification.verify(Path(study["qualification"]), study)
    root = readiness.check(study, collect=collect and not (out / "study.json").exists())
    protocol = read(Path(study["qualification"]) / "protocol.json")
    if root["tolerance"] != protocol["design"]["tolerance"]:
        raise ValueError("repeat affected simulation with measured root tolerance")
    if check_only:
        return dict(decision="retain", root=fingerprint(root), usage=root["usage"])
    frozen = dict(
        study=study, qualification=fingerprint(proof), root_check=fingerprint(root)
    )
    out = out.resolve()
    with exclusive(out, frozen) as journal:
        campaign.lock(out / "study.json", frozen)
        journal.once(
            "root/receipt",
            frozen["root_check"],
            lambda: dict(responses=root["responses"], costs={"root": root["usage"]}),
        )
        if replay and not (out / "result.json").is_file():
            raise ValueError("cannot replay an incomplete run")
        runtime = Runtime(study, journal)
        states, history = evolve(runtime, root["baseline"], root["tolerance"])
        final = finalize(runtime, states)
        final["provisional_steps"] = {
            lane: sum(bool(step.get("provisional")) for step in log)
            for lane, log in history.items()
        }
        return journal.finish(
            dict(**final, states=states, rounds={k: len(v) for k, v in history.items()})
        )


def run(spec, calibration_dir, out):
    study = load(spec)
    if study["config"].get("version") == 2:
        return run_v2(study, out)
    # Reproduction only. A historical controller must never dispatch a new proposal.
    p = study["plan"]
    check = preflight(study)
    if check["holds"]:
        return dict(decision="retain", preflight=check)
    ready = calibration.require_ready(p, calibration_dir)
    if not (out / "result.json").is_file():
        raise ValueError("legacy studies are replay only")
    data = read(calibration_dir / "report.json")
    tasks = [t for t in p["tasks"] if t["split"] == "evolve"]
    rows = campaign._run(calibration.design(p), calibration_dir, replay=True)
    tolerance = selection.noise(rows, tasks, p["repeats"], p["alpha"])
    baseline = data["comparisons"]["control"]["baseline/evolve"]["baseline"][
        "pass_at_1"
    ]
    frozen = dict(
        study=study,
        ready=ready,
        receipt=digest(calibration_dir / "readiness.json"),
        baseline=baseline,
        tolerance=tolerance,
    )
    out = out.resolve()
    with exclusive(out, frozen) as journal:
        campaign.lock(out / "study.json", frozen)
        runtime = Runtime(study, journal)
        used = {
            json.loads(s)["response_id"]
            for path in calibration_dir.glob("trials/*/0/usage.jsonl")
            for s in path.read_text().splitlines()
        }
        if used & journal.responses:
            raise ValueError("calibration response reused")
        journal.responses.update(used)
        states, history = evolve(runtime, baseline, tolerance)
        final = finalize(runtime, states)
        return journal.finish(
            dict(**final, states=states, rounds={k: len(v) for k, v in history.items()})
        )


def objective_gate(*, wins, losses, families, alpha, minimum, protected_losses,
                   worst_area_loss, spend, limit, missing, active):
    """Fixed-look development screen. No early acceptance, transfer or parent authority."""
    from reach import sign_p
    from math import ceil, log2
    if not (0 < alpha <= .05 and 0 < minimum <= 1 and families > 0 and min(wins, losses) >= 0):
        return "invalid"
    if missing or spend is None or spend < 0 or wins + losses > families:
        return "invalid"
    if protected_losses or worst_area_loss >= 2:
        return "reject"
    if not active or spend > limit or families < ceil(-log2(alpha)):
        return "insufficient"
    if wins-losses < max(1, round(minimum*families)) or sign_p(wins, losses) > alpha:
        return "hold"
    return "nominate"


def shadow_claim(lock, expected, pairs):
    """One set of assigned, independent family pairs, including inactive cases."""
    from . import objectives as obj
    from collections import Counter
    frozen = obj.verify(lock, expected)
    policy = frozen["bindings"]
    name = frozen["objective"]
    if frozen["missing"] or not pairs:
        return dict(decision="insufficient", missing=frozen["missing"], inherit=False)
    schedule = policy["schedule"]
    if type(schedule["opportunities"]) is not int or schedule["opportunities"] < 1:
        raise ValueError("invalid error allocation")
    if not policy["limits"].get("reservation"):
        return dict(decision="insufficient", missing=["reservation"], inherit=False)
    limits = policy["limits"]
    obj.reserve(limits["reservation"], limits["ceiling"])
    if limits["paired"] > limits["reservation"]["parent"] + limits["reservation"]["child"]:
        raise ValueError("insufficient contingency for the paired assignment")
    if set(policy["schedule"]["families"]) != {p["family"] for p in pairs}:
        raise ValueError("assignment drift")
    margins = policy["margins"]
    alpha = .05 / policy["schedule"]["opportunities"]
    if len(pairs) != len(set(policy["schedule"]["families"])):
        raise ValueError("duplicate family")
    for pair in pairs:
        if schedule["assignments"].get(pair["family"]) != {k: pair[k] for k in ("area", "stratum", "protected", "state")}:
            raise ValueError("changed case or protection")
    if name in ("logging", "guard", "tool"):
        return deterministic_contract(name, pairs, policy)
    if not set(policy["schedule"].get("strata", [])) <= {p.get("stratum") for p in pairs}:
        return dict(decision="insufficient", reason="missing stratum", inherit=False)
    area, endpoint, quality = Counter(), [], []
    protected = active = 0
    prices = [[], []]
    seen = set()
    for pair in pairs:
        parent, child = pair["parent"], pair["child"]
        for i, arm in enumerate((parent, child)):
            if (arm.get("status") not in ("observed", "reject", "inactive") or not pair["state"]
                    or arm["attempt"] in seen or arm["state"] != pair["state"]):
                return dict(decision="invalid", inherit=False)
            seen.add(arm["attempt"])
            prices[i].append(arm["cost"]["value"])
        if not child["preservation"]["value"] or not parent["preservation"]["value"]:
            return dict(decision="reject", family=pair["family"], inherit=False)
        active += child["activation"]["value"]
        row = dict(family=pair["family"], parent=parent["task_outcome"]["value"],
                   child=child["task_outcome"]["value"])
        quality.append(row)
        area[pair["area"]] += int(row["parent"])-int(row["child"])
        protected += pair["protected"] and not row["child"]
        endpoint.append(dict(family=pair["family"], parent=parent["behavior"]["value"],
                             child=child["behavior"]["value"]))
    if name == "efficiency":
        endpoint = [dict(family=row["family"], parent=p < c, child=c < p)
                    for row, p, c in zip(quality, *prices)]
    primary = obj.paired_counts(endpoint, alpha)
    preservation = obj.paired_counts(quality, alpha)
    decision = objective_gate(wins=primary["win"], losses=primary["loss"], families=len(pairs),
                              alpha=alpha, minimum=margins["effect"], protected_losses=protected,
                              worst_area_loss=max(area.values()), spend=sum(map(sum, prices)),
                              limit=policy["limits"]["paired"], missing=False, active=active)
    if name == "efficiency":
        saving = (sum(prices[0])-sum(prices[1])) / len(pairs)
        if margins["saving"] <= 0:
            raise ValueError("missing resource margin")
        if saving < margins["saving"] and decision == "nominate":
            decision = "hold"
    if name != "delivery" and decision == "nominate" and preservation["interval"][0] <= -margins["quality"]:
        decision = "insufficient"
    return dict(decision=decision, primary=primary, quality=preservation, active=active,
                arm_spend=list(map(sum, prices)),
                per_delivery=[sum(prices[i])/count if count else None for i, count in enumerate(
                    [sum(row[side] for row in quality) for side in ("parent", "child")])],
                inherit=False, production=False)


def deterministic_contract(name, pairs, policy):
    required = {
        "logging": {"cancellation", "retry", "success", "denial", "restart"},
        "guard": {"prohibited", "allowed", "repeat", "bypass"},
        "tool": {"valid", "invalid", "stale", "partial", "duplicate", "wrong_directory"},
    }[name]
    verdict = dict(inherit=False, production=False, objective=name)
    missing = required - {p["stratum"] for p in pairs}
    fixed = []
    spend = 0
    for p in pairs:
        before, after = p["parent"], p["child"]
        for arm in (before, after):
            if (arm["status"] in ("invalid", "unexposed") or not p["state"] or arm["state"] != p["state"]
                    or before["attempt"] == after["attempt"]):
                return dict(verdict, decision="invalid")
            spend += arm["cost"]["value"]
        if after["status"] != "observed" or before["task_outcome"] != after["task_outcome"]:
            return dict(verdict, decision="reject", case=p["family"])
        if before["status"] == "reject":
            fixed.append(p["family"])
    if missing or not fixed or spend > policy["limits"]["paired"]:
        return dict(verdict, decision="insufficient", missing=sorted(missing))
    return dict(verdict, decision="verified within scope", fixed=fixed, spend=spend)


def confirm_delivery(lock, expected, rows):
    """Evaluate a preassigned independent confirmation panel. No dispatch or promotion."""
    from . import acceptance, objectives

    spec = objectives.verify(lock, expected)
    if spec["policy"] != "area-confirmation-v1" or spec["version"] != qualification.version():
        raise ValueError("wrong acceptance policy or implementation")
    nominated = acceptance.audited_panel(rows, spec["schedule"], n=spec["per_area"],
        horizon=spec["horizon"], round_index=spec["round"], ceiling=spec["ceiling"])
    return dict(nominated, policy=spec["policy"], confirmation=expected, production=False)
