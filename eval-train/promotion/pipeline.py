"""Trusted evaluator-side coordinator. The developer cannot sign an approval."""

from pathlib import Path
import argparse
import tempfile
import time

from . import authorize, qualify, retention
from .common import read, write, digest, fingerprint
from .store import Store, smoke


def campaign_clearance(heldout, selection, paired=None):
    """A quality signal alone is insufficient to register a statistical release."""
    if paired is not None and (
        not paired["nominate"] or paired["signal"] != "gain" or paired["holds"]
    ):
        raise ValueError("development quality or resource hold")
    winner = selection.get("selected")
    if (
        not winner
        or selection.get("incomplete", False)
        or selection["retention_unresolved"]
        or selection["unknown_spend"]
        or selection["release"] != "retain"
    ):
        raise ValueError("independent validation or retention missing")
    if (
        heldout["release"] != "recommend_review"
        or heldout.get("incomplete", False)
        or heldout["retention_unresolved"]
        or heldout["unknown_spend"]
        or heldout["selected"] not in (None, winner)
        or set(heldout["comparisons"]) != {winner}
        or set(heldout["comparisons"][winner])
        != {"baseline/heldout", "milestone/heldout"}
        or any(
            r["decision"] != "improved"
            or r["losses"]
            or r["protected_uncertain"]
            or r["tokens_delta"] > 0
            or r["total_tokens_delta"] > 0
            for r in heldout["comparisons"][winner].values()
        )
    ):
        raise ValueError("fresh confirmation did not qualify")
    return winner


def statistical(selection_plan, selection_dir, confirmation_manifest, paired_study):
    """Only publicly report the decision. Never return private cases to a proposer."""
    from eval_suite import campaign
    from paired_results import audit

    pair = audit(paired_study)
    frozen = read(paired_study / "paired.json")
    if pair["execution"]["reasons"] or not pair["stages"]:
        raise ValueError("paired evaluation incomplete")
    stage = pair["stages"][str(max(map(int, pair["stages"])))]
    decision = stage["decision"]
    if decision["holds"] or not decision["nominate"] or decision["signal"] != "gain":
        return dict(
            decision="retain", reasons=decision["holds"] or [decision["signal"]]
        )
    plan = campaign.plan_from(selection_plan)
    selection = read(selection_dir / "report.json")
    name = selection["selected"]
    if not name or campaign.fingerprint(plan) != selection["run"]:
        raise ValueError("no validated finalist")
    if (
        plan["arms"]["baseline"]["sha256"] != frozen["binary"]["sha256"]
        or plan["image"] != frozen["image"]
        or plan["model"] != frozen["model"]
    ):
        raise ValueError("deployment context mismatch")
    # The prior CLI study changed an adapter, not a binary. It may never be
    # repurposed as evidence for a different compiled change.
    if plan["arms"][name]["sha256"] != frozen.get("candidate_sha256"):
        raise ValueError("missing exact binary identity for paired winner")
    validated = campaign.run_campaign(
        selection_plan, selection_dir, confirmation_manifest
    )
    if read(selection_dir / "winner.json") != dict(selected=name, run=selection["run"]):
        raise ValueError("winner lock changed")
    manifest = read(confirmation_manifest)
    heldout = read(
        confirmation_manifest.parent / ".reports" / validated["run"] / "report.json"
    )
    if manifest["selection"] != selection["run"] or heldout["run"] != validated["run"]:
        raise ValueError("selection or confirmation identity mismatch")
    campaign_clearance(heldout, selection, decision)
    return dict(
        decision="recommend_review",
        candidate=plan["arms"][name]["sha256"],
        selection=selection["run"],
        confirmation=heldout["run"],
    )


def assess(root, panel):
    policy = read(root / "policy.json")
    image = policy["image"]
    if digest(root / "change.patch") != policy["manifest"]["patch"]:
        raise ValueError("patch not pinned")
    if read(root / "manifest.json") != policy["manifest"]:
        raise ValueError("manifest changed")
    for field in ("incumbent", "candidate"):
        if digest(root / "inputs" / field) != policy["manifest"][field]:
            raise ValueError("unapproved executable")
    if (root / "suite").exists() or (root / "preservation").exists():
        raise ValueError("use a fresh evaluation directory")
    model = bool(policy.get("campaign"))
    if model:
        from . import campaign_gate

        campaign_gate.verify(root, policy, execute=True)
    qualify.qualify(root / "suite", root / "inputs", image, model)
    retention.test_set(panel, root / "preservation", image)
    packet = authorize.decision(root)
    write(root / "review.json", packet)
    print(packet["disposition"], packet["required"], fingerprint(packet), flush=True)


def drill(root, base_has_fix=False, preserve=False):
    """Exercise the real switch and rollback with a private test key in a disposable tree."""
    with tempfile.TemporaryDirectory() as d:
        tmp = Path(d)
        live = tmp / "release" / "codebox-rig"
        state_dir = tmp / "local"
        store = Store(state_dir, live)
        first = root / "inputs" / "incumbent"
        second = root / "inputs" / "candidate"
        a, b = digest(first), digest(second)
        store.copy(first, live, a)
        secret, public = authorize.keypair(tmp / "test-key")
        store.copy(public, state_dir / "operator.pem", digest(public))
        with store.lock():
            store.stage(second, a, b, base_has_fix)
            proof = dict(
                candidate=b,
                production=a,
                reference=a,
                sequence=0,
                policy="cpp-campaign-v1" if preserve else "native-empty-default-v1",
                decision="promote",
                stages=["development", "validation", "qualification", "canary"],
                review="approved",
                expires=int(time.time()) + 120,
                simulation=True,
            )
            if preserve:
                proof["campaign"] = {
                    k: fingerprint(k) for k in ("selection", "confirmation", "evidence")
                }
            for field in ("plan", "evidence", "source", "patch", "tests", "controller"):
                proof[field] = fingerprint({"test_only": field})
            receipt = tmp / "test.json"
            sig = tmp / "test.sig"
            write(receipt, proof)
            authorize.sign(receipt, secret, sig)
            if store.promote(receipt, sig)["production"] != b:
                raise ValueError("switch failed")
            if store.rollback(b)["production"] != a or digest(live) != a:
                raise ValueError("rollback failed")

            # A second drill simulates a failed post-install probe.
            def fail_live(binary, *, expected_fix):
                if binary == live:
                    raise RuntimeError("fault injected")
                return smoke(binary, expected_fix=expected_fix)

            store.probe = fail_live
            old = store.stage(second, a, b, base_has_fix)
            after = dict(
                old,
                production=b,
                previous=a,
                contracts={a: base_has_fix, b: base_has_fix if preserve else True},
                sequence=old["sequence"] + 1,
            )
            try:
                store.swap(old, after, "simulated")
            except RuntimeError as exc:
                if str(exc) != "fault injected":
                    raise
            else:
                raise ValueError("fault was not caught")
            if store.check() != old or store.pending.exists():
                raise ValueError("automatic restoration failed")
            result = dict(
                switch=b,
                rollback=a,
                restored_after_fault=digest(live),
                isolated=True,
                events=[
                    read(f)["event"]
                    for f in sorted((store.root / "history").glob("*.json"))
                ],
            )
            write(root / "drill.json", result)
            print(result, flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="action", required=True)
    validate = commands.add_parser("evaluate")
    validate.add_argument("panel", type=Path)
    drill_cmd = commands.add_parser("drill")
    drill_cmd.add_argument("--preserve", action="store_true")
    drill_cmd.add_argument("--base-has-fix", action="store_true")
    m = commands.add_parser("statistical")
    for opt in ("plan", "selection", "confirmation", "paired"):
        m.add_argument(opt, type=Path)
    args = parser.parse_args()
    if args.action == "evaluate":
        assess(Path.cwd(), args.panel)
    elif args.action == "drill":
        drill(Path.cwd(), args.base_has_fix, args.preserve)
    else:
        print(statistical(args.plan, args.selection, args.confirmation, args.paired))
