"""Evaluator-side release decisions. No signer or private results are sent into the worker."""

import argparse
import json
import os
from pathlib import Path
import subprocess
import time

from .common import digest, fingerprint, files, read, write
from .qualify import CHECKS, compare, evaluate, files_without_bytecode
from . import campaign_gate
from .retention import summarize
from .verify import COMMANDS


def inspect(root, inputs, image, preserve=False):
    # Reconstruct the stage records from the compiler and per-attempt evidence.
    plan = read(root / "plan.json")
    if plan != dict(
        image=image, inputs=files(inputs), evaluator=files_without_bytecode()
    ):
        raise ValueError("artifact, evaluator or image drift")
    expected = read(root / "expect.json")
    if set(expected) != set(CHECKS):
        raise ValueError("unexpected stage set")
    output = {}
    for stage, minimum in zip(CHECKS, (5, 9, 12, 11), strict=True):
        if len(expected[stage]) < minimum:
            raise ValueError("missing release controls")
        data = [
            read(root / f"{stage}-{arm}.json")
            for arm in ("oracle", "incumbent", "candidate")
        ]
        rows = compare(expected[stage], *data)
        if rows != read(root / f"{stage}-result.json"):
            raise ValueError("changed stage record")
        scores = evaluate(rows, stage, preserve)
        output[stage] = dict(scores, inputs=fingerprint(files(root / stage)))
    decision = read(root / "review.json")
    if output != decision["stages"] or decision["manifest"] != fingerprint(plan):
        raise ValueError("stage receipt differs")
    return output


def verify_retention(root, inputs, image):
    raw = {k: read(root / f"{k}.json") for k in ("incumbent", "candidate")}
    result = summarize({p.name for p in (root / "cases").iterdir()}, raw)
    receipt = read(root / "retention.json")
    if (
        receipt
        != dict(
            result,
            panel=fingerprint(files(root / "cases")),
            artifacts=files(inputs),
            outputs=fingerprint(raw),
            image=image,
        )
        or result["cases"] != 48
        or result["changes"]
    ):
        raise ValueError("retention mismatch")
    return result


# The deterministic policy only covers the reviewed AST exception and its tests.
# Other edits require an independent contract and evidence before signing.
PATCH = "c65376e51a1c3a2374efdd4c3c0445866d378ce57cfbb8814348c7648ad9710d"


def decision(root, review=None):
    policy = read(root / "policy.json")
    model = bool(policy.get("campaign"))
    inputs = root / "inputs"
    manifest = read(root / "manifest.json")
    if (
        (manifest["patch"] != PATCH and not model)
        or manifest["patch"] != digest(root / "change.patch")
        or manifest != policy["manifest"]
        or manifest["candidate"] != digest(inputs / "candidate")
        or manifest["incumbent"] != digest(inputs / "incumbent")
    ):
        raise ValueError("build does not match approved scope")
    checks = read(root / "verification.json")
    if set(checks) != {"rust", "python", "libraries", "cli", "boundaries"} or any(
        r["exit"] != 0
        or r["command"] != COMMANDS[key]
        or r["log"] != digest(root / "checks" / (key + ".log"))
        for key, r in checks.items()
    ):
        raise ValueError("repository verification incomplete")
    drill = read(root / "drill.json")
    if (
        not drill["isolated"]
        or drill["rollback"] != manifest["incumbent"]
        or drill["restored_after_fault"] != manifest["incumbent"]
        or drill["switch"] != manifest["candidate"]
        or drill["events"] != ["staged", "promoted", "rollback", "staged", "reverted"]
    ):
        raise ValueError("rollback not demonstrated")
    campaign_evidence = campaign_gate.verify(root, policy) if model else None
    report = inspect(root / "suite", inputs, policy["image"], model)
    retained = verify_retention(root / "preservation", inputs, policy["image"])
    state = read(root / "roles.json")
    if (
        state["production"] != manifest["incumbent"]
        or state["candidate"] != manifest["candidate"]
        or state["development"] != manifest["candidate"]
        or state["reference"] != policy["reference"]
    ):
        raise ValueError("unexpected promotion lineage")
    canary = read(root / "launcher.json")
    if (
        canary["event"] != "launcher-canary"
        or canary["reverted"] != canary["incumbent"]
        or canary["builds"] != [state["production"], state["candidate"]]
        or (model and canary["candidate"]["checks"] != canary["incumbent"]["checks"])
        or (not model and not canary["candidate"]["checks"][0]["native-parse-syntax"])
        or canary["candidate"]["checks"][2]["native-parse-syntax"]
    ):
        raise ValueError("private launcher canary failed")
    hashes = {
        name: fingerprint(files(root / name)) for name in ("suite", "preservation")
    }
    hashes.update(
        launcher=fingerprint(canary),
        policy=fingerprint(policy),
        drill=fingerprint(drill),
    )
    base = dict(
        reference=state["reference"],
        production=state["production"],
        candidate=state["candidate"],
        sequence=state["sequence"],
        policy=campaign_gate.POLICY if model else "native-empty-default-v1",
        plan=fingerprint(manifest),
        source=manifest["source"],
        patch=manifest["patch"],
        tests=fingerprint(checks),
        controller=fingerprint(files_without_bytecode()),
        evidence=fingerprint(hashes),
        stages=["development", "validation", "qualification", "canary"],
    )
    if model:
        base["campaign"] = campaign_evidence
    exception = bool(report["canary"]["exceptions"])
    needed = "approved-existing-macro" if exception else "approved"
    packet = dict(
        base,
        disposition="review_required",
        required=needed,
        assessment=report,
        retention=retained,
    )
    if review is None:
        return packet
    if review != dict(packet=fingerprint(packet), review=needed):
        raise ValueError("specific operator review required")
    return dict(
        base,
        packet=fingerprint(packet),
        decision="promote",
        review=needed,
        expires=int(time.time()) + 3600,
    )


def keypair(home):
    home.mkdir(mode=0o700, parents=True, exist_ok=True)
    secret = home / "signing.pem"
    public = home / "operator.pem"
    if not secret.exists():
        if public.exists():
            raise ValueError("missing key, do not replace it")
        with secret.open("xb") as stream:
            os.fchmod(stream.fileno(), 0o600)
            subprocess.run(
                ["openssl", "genpkey", "-algorithm", "ed25519"],
                stdout=stream,
                check=True,
            )
    if secret.is_symlink() or secret.stat().st_mode & 0o077:
        raise ValueError("unsafe signing key permissions")
    exported = subprocess.check_output(
        ["openssl", "pkey", "-in", str(secret), "-pubout"]
    )
    if not public.exists():
        with public.open("xb") as f:
            f.write(exported)
    if exported != public.read_bytes():
        raise ValueError("operator key mismatch")
    return secret, public


def sign(receipt, key, output):
    if output.exists():
        raise ValueError("receipt already signed")
    subprocess.run(
        [
            "openssl",
            "pkeyutl",
            "-sign",
            "-rawin",
            "-inkey",
            str(key),
            "-in",
            str(receipt),
            "-out",
            str(output),
        ],
        check=True,
    )


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("action", choices=["review", "approve"])
    p.add_argument("--packet")
    p.add_argument("--review", choices=["approved", "approved-existing-macro"])
    args = p.parse_args()
    root = Path.cwd()
    if args.action == "review":
        packet = decision(root)
        write(root / "review.json", packet)
        print(json.dumps(packet, indent=2))
        print("Digest", fingerprint(packet))
        return
    review = dict(packet=args.packet, review=args.review)
    if fingerprint(read(root / "review.json")) != args.packet:
        raise ValueError("reviewed packet changed")
    release = decision(root, review)
    key, _ = keypair(root.parents[1])
    write(root / "release.json", release)
    sign(root / "release.json", key, root / "release.sig")
    print(fingerprint(release))


if __name__ == "__main__":
    main()
