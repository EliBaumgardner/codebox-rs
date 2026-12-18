"""Version 2 admission schema and prospective resource accounting."""

from math import log, sqrt
from pathlib import Path
import re
import shutil
from eval_suite import campaign
from promotion.common import read, digest, fingerprint
from . import build, evidence, selectors, propose, stability

FIELDS = set(
    "version id scope plan snapshot source source_digest binary_digest evidence evidence_digest blocks policies budgets qualification root_check useful noninferiority saving resources provider_revision".split()
)


def load(spec, c, groups):
    root = spec.resolve().parent
    research = c.get("scope") == "research"
    fields = FIELDS | {"target_families"} if "target_families" in c else FIELDS
    if "finalist" in c and not research:
        fields = fields | {"finalist"}
    if (
        c.get("version") != 2
        or c.get("scope") not in ("development", "research")
        or set(c) != fields | ({"private"} if research else set())
        or not re.fullmatch("[a-zA-Z0-9_-]+", c["id"])
        or c["provider_revision"] != "opaque"
        or any(not 0 < c[k] < 1 for k in ("useful", "noninferiority", "saving"))
    ):
        raise ValueError("invalid v2 manifest or scope")
    policies = c["policies"]
    if (
        len(policies) not in (1, 2)
        or policies[0] != "paired"
        or len(set(policies)) != len(policies)
        or not set(policies) <= set(selectors.POLICIES)
    ):
        raise ValueError("one control and at most one challenger")
    lanes = {f"{p}_{mode}": p for p in policies for mode in ("recursive", "fixed")}
    p = campaign.plan_from(root / c["plan"], rrsi_root=True)
    if (
        type(p["seed"]) is not int
        or not p["cli"]["version"]
        or any(
            not re.fullmatch("[a-f0-9]{64}", p["cli"][key])
            for key in ("cli_sha256", "host_sha256")
        )
        or p["repeats"] != 3
        or p["alpha"] > 0.05
        or {t["split"] for t in p["tasks"]}
        != ({"evolve", "retention", "val"} if research else {"evolve", "retention"})
    ):
        raise ValueError("wrong native task split or schedule")
    source = (root / c["source"]).resolve()
    snapshot = read(root / c["snapshot"])
    sha = c["binary_digest"]
    if (
        build.identity(source) != c["source_digest"]
        or p["arms"]["baseline"]["sha256"] != sha
        or snapshot.get("version") != 2
        or not snapshot.get("toolchain")
        or snapshot["deduplicate_reads"] is not True
        or snapshot["restart_reads"] is not False
        or set(snapshot["builds"]) != {"H0", "rebuild"}
        or any(
            b["sha256"] != sha or b["source"] != c["source_digest"]
            for b in snapshot["builds"].values()
        )
        or b"deduplicate-reads"
        not in Path(p["arms"]["baseline"]["binary"]).read_bytes()
    ):
        raise ValueError("unverified native root")
    for name in propose.WINDOWS:
        propose.window(source, name)
    archive = root / c["evidence"]
    if digest(archive) != c["evidence_digest"]:
        raise ValueError("changed evidence")
    records = read(archive)["records"]
    summary = evidence.summarize(records)["summary"]
    blocks = [campaign.load_tasks(root, b) for b in c["blocks"]]
    if (
        not summary
        or not 2 <= len(blocks) <= 50
        or any(t["split"] != "evolve" for b in blocks for t in b)
    ):
        raise ValueError("missing failure history or fresh blocks")
    private = None
    sealed = []
    if research:
        private = (root / c["private"]).resolve()
        if private.is_relative_to(Path(__file__).resolve().parents[2]):
            raise ValueError("private manifest inside checkout")
        sealed = campaign.load_tasks(
            private.parent, read(private)["research"], sealed=True
        )
    budgets = {"lane", "root", "validation", "research"} if research else {"lane", "root"}
    extra = {}
    if "finalist" in c:
        from . import winner_native

        if p.get("scoring") != "verified-delivery-v1" or p["alpha"] != 0.05:
            raise ValueError("winner requires verified delivery and frozen alpha")
        spec = winner_native.load(root / c["finalist"], lanes, len(blocks))
        extra.update(finalist=spec, winner_tasks=sum(spec["panels"].values(), []))
        budgets.add("winner")
    groups(p, blocks, sealed if research else None, extra.get("winner_tasks"), records)
    if set(c["budgets"]) != budgets:
        raise ValueError("missing or extraneous reservation")
    for limits in c["budgets"].values():
        if set(limits) != {"tokens", "calls", "trials", "seconds"} or any(
            type(v) is not int or v <= 0 for v in limits.values()
        ):
            raise ValueError("invalid budget")
    if set(c["resources"]) != {"ram", "scratch", "retained"} or any(
        type(v) is not int or v <= 0 for v in c["resources"].values()
    ):
        raise ValueError("declare measured resource peaks in bytes")
    study = dict(
        config=c,
        plan=p,
        source=str(source),
        snapshot=snapshot,
        blocks=blocks,
        research=sealed,
        private=str(private) if private else None,
        summary=summary,
        lanes=lanes,
        qualification=str((root / c["qualification"]).resolve()),
        root_check=str((root / c["root_check"]).resolve()),
        windows=fingerprint(propose.WINDOWS),
        **extra,
    )
    stability.validate(study)
    return study


def preflight(study):
    c, p = study["config"], study["plan"]
    k = p["repeats"]
    blocks = study["blocks"]
    n, lane_count = len(blocks), len(study["lanes"])
    d = sum(t["split"] != "val" for t in p["tasks"])
    a = sum(t["split"] == "evolve" for t in p["tasks"])
    reservations = dict(
        root=2 * d * k, lane=k * sum(4 * d + 2 * len(b) for b in blocks)
    )
    if "finalist" in study:
        reservations["winner"] = study["finalist"]["capacity"]
    builds = dict(lane=n)
    development = []
    research = []
    for policy in c["policies"]:
        for block in blocks:
            looks = selectors.schedule(policy, len(block))
            votes = len(block) - (looks[0] if policy == "hybrid" else 0)
            if 2 ** (-votes) > p["alpha"] / (
                n * lane_count * (2 if policy == "sequential" else 1)
            ):
                development.append("insufficient winning families for " + policy)
                break
    contrasts = lane_count + lane_count // 2 + (lane_count == 4)
    if c["scope"] == "research":
        builds["validation"] = n * lane_count // 2
        reservations.update(
            validation=k
            * (
                (n * lane_count + len(p["arms"])) * len(p["tasks"])
                + 2 * a * builds["validation"]
            ),
            research=k * (lane_count + 1) * len(study["research"]),
        )
        # Sufficient bounded-family condition for 80 percent power before cost vetoes.
        if (sqrt(2 * log(contrasts / p["alpha"])) + sqrt(2 * log(5))) / sqrt(
            len(study["research"])
        ) > c["useful"]:
            research.append("insufficient independent research power")
        val = len(p["tasks"]) - d
        if sqrt(2 * log(3 * lane_count * n * len(p["arms"]) / p["alpha"]) / val) >= 1:
            research.append("validation lacks headroom")
    for name, count in reservations.items():
        limit = c["budgets"][name]
        proposals = 2 * n if name == "lane" else 0
        if (
            limit["trials"] < count
            or limit["calls"] < count + proposals
            or limit["tokens"] < (count + proposals) * p["token_cap"]
            or limit["seconds"]
            < (count + proposals) * p["timeout"] + builds.get(name, 0) * 5400
        ):
            (development if name in ("root", "lane", "winner") else research).append(
                "insufficient " + name + " budget"
            )
    ram = (
        int(Path("/proc/meminfo").read_text().split("MemAvailable:")[1].split()[0])
        * 1024
    )
    if (
        ram < c["resources"]["ram"]
        or shutil.disk_usage("/tmp").free < c["resources"]["scratch"]
        or shutil.disk_usage(Path(study["source"])).free < c["resources"]["retained"]
    ):
        development.append("resource reservation unavailable")
    return dict(
        id=c["id"],
        family_counts=dict(
            common=a,
            protected=d - a,
            validation=len(p["tasks"]) - d,
            fresh=list(map(len, blocks)),
            research=len(study["research"]),
        ),
        release_feasible=False,
        reserved_totals={
            k: sum(
                v[k] * (lane_count if name == "lane" else 1)
                for name, v in c["budgets"].items()
            )
            for k in ("tokens", "trials", "seconds", "calls")
        },
        lanes=list(study["lanes"]),
        scoring=p.get("scoring"),
        target_families_per_panel=study.get("target_count", 0),
        decisions=n * lane_count,
        looks=sum(
            len(selectors.schedule(policy, len(b)))
            for policy in study["lanes"].values()
            for b in blocks
        ),
        reservations=reservations,
        builds=builds,
        solver_total=sum(reservations.values())
        + (lane_count - 1) * reservations["lane"],
        development=development,
        research=research,
        release=["experimental route requires independent production review"],
        holds=development + research,
    )


def refinement_plan(spec):
    """Validate an independent offline manifest. Never accepted by load()."""
    from .parent_policy import CHECKS

    required = {
        "id",
        "version",
        "seed",
        "starts",
        "alpha",
        "margin",
        "tolerance",
        "validation",
        "designs",
        "max_searches",
        "useful",
        "saving",
        "noninferiority",
    }
    if (
        set(spec) != required
        or spec["version"] != "multigen-offline-v1"
        or not re.fullmatch("[a-z0-9-]+", spec["id"])
    ):
        raise ValueError("offline manifest")
    if (
        any(
            type(spec[k]) is not int or spec[k] < 1
            for k in ("starts", "seed", "validation", "max_searches")
        )
        or spec["validation"] % 6
        or spec["starts"] > 10000
    ):
        raise ValueError("invalid allocation")
    if not 0 < spec["alpha"] <= 0.05 or any(
        not 0 < spec[k] < 1 for k in ("tolerance", "margin", "useful", "noninferiority", "saving")
    ):
        raise ValueError("unfrozen limits")
    if not 1 <= len(spec["designs"]) <= 7:
        raise ValueError("bounded refinement required")
    for cfg in spec["designs"]:
        if (
            set(cfg)
            != {
                "common",
                "primary",
                "control",
                "recheck",
                "check",
                "ceiling",
                "prediction",
                "trigger",
            }
            or cfg["check"] not in CHECKS
        ):
            raise ValueError("unknown schedule")
        if not cfg["prediction"] or cfg["trigger"] not in (
            "baseline",
            "signal",
            "risk",
            "retention",
            "sensitivity",
        ):
            raise ValueError("missing comparison rationale")
        if (
            any(
                type(cfg[k]) is not int or cfg[k] < 1
                for k in ("common", "primary", "control", "ceiling", "recheck")
            )
            or cfg["common"] > 12
            or cfg["primary"] % 6
            or cfg["control"] % 6
            or max(cfg["primary"], cfg["control"], cfg["recheck"]) > 1200
        ):
            raise ValueError("invalid panel")
        if (
            max(
                144 + 6 * cfg["control"],
                12 * (1 + cfg["common"]) + 9 * (cfg["primary"] + cfg["recheck"]),
            )
            > cfg["ceiling"]
        ):
            raise ValueError("insufficient common ceiling")
    if spec["designs"][0]["trigger"] != "baseline":
        raise ValueError("missing baseline")
    return spec


def refinement_price(spec, cfg, h):
    from math import ceil, log2

    votes = ceil(log2(4 * h / spec["alpha"]))
    validate = 3 * (1 + h) * spec["validation"]
    work = 4 * h * cfg["ceiling"]
    # Four paired comparisons against the starting version on the same independent tasks.
    transfer = 8 * 3 * spec["validation"]
    # No real proposals are requested. Reserve both possible proposer calls.
    trials = work + 4 * validate + transfer
    return dict(
        horizon=h,
        minimum_informative=votes,
        attainable=min(cfg["control"], cfg["primary"]) >= votes,
        candidate_families=cfg["common"]
        + 1
        + h * (cfg["primary"] + 6 * cfg["recheck"])
        + 2 * spec["validation"],
        search_assignments=work,
        validation_assignments=4 * validate,
        transfer_assignments=transfer,
        solver_assignments=trials,
        proposal_calls=8 * h,
        builds=4 * h,
        reservation_tokens=(trials + 8 * h) * 200000,
        solver_seconds=trials * 240,
        build_seconds=4 * h * 5400,
        excluded=["root checks", "ablations", "replication", "unknown live timing and charges"],
    )
