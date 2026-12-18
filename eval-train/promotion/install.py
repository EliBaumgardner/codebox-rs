"""Guarded local operations. Only the operator can authorize a production swap."""

import argparse
import fcntl
import json
from pathlib import Path

from .common import digest
from .store import Store, smoke

ROOT = Path.home() / ".local/share/codebox-releases"
LIVE = Path.home() / "src/codebox-rs/target/release/codebox-rig"
LAUNCHER = Path.home() / ".local/bin/codebox-rig"


def active_probe(exe, *, expected_fix):
    result = smoke(exe, expected_fix=expected_fix)
    if exe == LIVE:
        result["launcher"] = smoke(LAUNCHER, expected_fix=expected_fix)
    return result


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    commands = ap.add_subparsers(dest="action", required=True)
    stage = commands.add_parser("stage")
    stage.add_argument("binary", type=Path)
    stage.add_argument("current")
    stage.add_argument("candidate")
    bind = commands.add_parser("trust")
    bind.add_argument("public_key", type=Path)
    bind.add_argument("digest")
    commands.add_parser("status")
    commands.add_parser("recover")
    commands.add_parser("rehearse").add_argument("--preserve", action="store_true")
    promote = commands.add_parser("promote")
    promote.add_argument("receipt", type=Path)
    promote.add_argument("signature", type=Path)
    commands.add_parser("rollback").add_argument("expected_live")
    args = ap.parse_args()
    store = Store(ROOT, LIVE, active_probe)
    if args.action == "status":
        print(
            json.dumps(
                dict(
                    live=digest(LIVE),
                    managed=store.state.exists(),
                    pending_recovery=store.pending.exists(),
                    roles=store.check()
                    if store.state.exists() and not store.pending.exists()
                    else None,
                )
            )
        )
        return
    with (LIVE.parent / ".cargo-build-lock").open("a") as guard, store.lock():
        fcntl.flock(guard, fcntl.LOCK_EX | fcntl.LOCK_NB)
        if args.action == "trust":
            if digest(args.public_key) != args.digest:
                raise ValueError("key mismatch")
            store.copy(args.public_key, ROOT / "operator.pem", args.digest)
            print(args.digest)
            return
        if args.action == "stage":
            store.stage(args.binary, args.current, args.candidate)
        elif args.action == "promote":
            store.promote(args.receipt, args.signature)
        elif args.action == "rollback":
            store.rollback(args.expected_live)
        elif args.action == "rehearse":
            state = store.check()
            candidate = store.obj(state["candidate"])
            # One invocation sees the staged file at the normal production path.
            # The private mount vanishes with the process. Other sessions keep the old binary.
            prefix = [
                "bwrap",
                "--ro-bind",
                "/",
                "/",
                "--dev",
                "/dev",
                "--proc",
                "/proc",
                "--unshare-net",
                "--ro-bind",
                str(candidate),
                str(LIVE),
            ]
            expected = state["contracts"][state["production"]]
            first = active_probe(LIVE, expected_fix=expected)
            canary = smoke(
                LAUNCHER,
                prefix=prefix,
                expected_fix=expected if args.preserve else True,
            )
            last = active_probe(LIVE, expected_fix=expected)
            if first != last or state != store.check():
                raise ValueError("host changed during canary")
            receipt = dict(
                incumbent=first,
                candidate=canary,
                reverted=last,
                builds=[state["production"], state["candidate"]],
            )
            store.event("launcher-canary", **receipt)
            print(json.dumps(dict(event="launcher-canary", **receipt)))
            return
        print(json.dumps(store.check(), sort_keys=True))


if __name__ == "__main__":
    main()
