"""Operator workstation coordinator. Stage, verify and activate a reviewed PC release."""

import argparse
import hashlib
import json
from pathlib import Path
import re
import shlex
import subprocess
import sys

from promotion.common import canonical, fingerprint, valid_hash
from promotion.authorize import PATCH

REPO = "src/codebox-rs"
FROZEN = "runs/luna-cli2.9feElPeC/panel"


class Operator:
    def __init__(self, operator, developer):
        for h in (operator, developer):
            if not re.fullmatch(r"[a-zA-Z0-9][.a-zA-Z0-9@_-]*", h):
                raise ValueError("use configured SSH destinations")
        self.dev = developer
        self.op = operator

    def call(self, owner, cmd, *, data=b""):
        remote = "set -euo pipefail; umask 077; cd; " + cmd
        args = ["bash", "-c", remote]
        if owner == "evaluator":
            args = ["sudo", "-n", "-u", "evaluator", "-H", *args]
        return subprocess.check_output(
            [
                "ssh",
                "-T",
                "-o",
                "BatchMode=yes",
                self.op if owner == "evaluator" else self.dev,
                shlex.join(args),
            ],
            input=data,
        )

    def devcmd(self, cmd, **kw):
        return self.call("codebox", f"cd {REPO}/eval-train; " + cmd, **kw)

    def evcmd(self, job, cmd, **kw):
        if not re.fullmatch("[A-Za-z0-9][A-Za-z0-9._-]*", job):
            raise ValueError("invalid operator run")
        return self.call("evaluator", "cd promotions/runs/" + job + "; " + cmd, **kw)

    def upload(self, job, name, data):
        self.evcmd(job, "set -C; cat > " + shlex.quote(name), data=data)

    def start(self, patch, target, image, campaign=None):
        """Build and check a reviewed delta, then use a fresh isolated run."""
        if not Path(patch).is_absolute() or not Path(target).is_absolute():
            raise ValueError("provide absolute PC paths")
        build = (
            self.devcmd("mktemp -d /tmp/codebox-build.XXXXXXXX").decode().strip()
            + "/release"
        )
        print("Build", build, flush=True)
        mode = " --campaign" if campaign else ""
        self.devcmd(
            "source ~/.cargo/env; source ~/.local/share/codebox-venv/bin/activate; "
            "export POLYGLOT_DIR=$HOME/.local/share/codebox-fixtures/polyglot-7e0611e; "
            f"python3 -m promotion.prepare {shlex.quote(patch)} {build}{mode}; "
            f"python3 -m promotion.verify {build} {shlex.quote(target)}"
        )
        artifact = json.loads(self.devcmd(f"cat {build}/manifest.json"))["candidate"]
        return self.stage("new", build, artifact, image, campaign)

    def stage(self, job, build, artifact, image, campaign=None):
        """Use independently reviewed controller code and operator-owned fixtures."""
        valid_hash(artifact)
        if not re.fullmatch("sha256:[a-f0-9]{64}", image):
            raise ValueError("worker digest required")
        if not Path(build).is_absolute():
            raise ValueError("use an absolute build location")
        directory = shlex.quote(build)
        manifest = json.loads(self.devcmd(f"cat {directory}/manifest.json"))
        if artifact != manifest["candidate"]:
            raise ValueError("reviewed build mismatch")
        if not campaign and manifest["patch"] != PATCH:
            raise ValueError("not the reviewed change")
        a = valid_hash(manifest["incumbent"])
        candidate = (
            self.devcmd(f"sha256sum {directory}/codebox-rig").decode().split()[0]
        )
        if candidate != artifact:
            raise ValueError("candidate changed")
        mode = " --preserve" if campaign else ""
        if campaign and not re.fullmatch("[a-zA-Z0-9][a-zA-Z0-9_.-]*", campaign):
            raise ValueError("invalid campaign")
        if job == "new":
            job = (
                self.call(
                    "evaluator",
                    "cd promotions/runs; d=$(mktemp -d empty-default.XXXXXXXX); "
                    'mkdir "$d/inputs"; cp -a ../fixtures/empty-default/. "$d/inputs/"; echo "$d"',
                )
                .decode()
                .strip()
            )
        print("Operator run", job, flush=True)
        # The developer may only supply bytes, never commands for the evaluator to run.
        self.evcmd(job, "mkdir promotion; mkdir -p inputs")
        for p in Path(__file__).with_name("promotion").glob("*.py"):
            self.upload(job, "promotion/" + p.name, p.read_bytes())
        for name in ("manifest.json", "verification.json", "change.patch"):
            self.upload(job, name, self.devcmd(f"cat {directory}/{name}"))
        self.evcmd(job, "mkdir checks")
        for name in ("rust", "libraries", "cli", "boundaries", "python"):
            self.upload(
                job,
                "checks/" + name + ".log",
                self.devcmd(f"cat {directory}/checks/{name}.log"),
            )
        for role, sha, src in (
            ("incumbent", a, "../target/release/codebox-rig"),
            ("candidate", artifact, directory + "/codebox-rig"),
        ):
            obj = "../../objects/" + sha
            exists = self.evcmd(job, f"if test -f {obj}; then sha256sum {obj}; fi")
            if not exists:
                blob = self.devcmd(f"cat {src}")
                if hashlib.sha256(blob).hexdigest() != sha:
                    raise ValueError("transfer mismatch")
                self.upload(job, obj, blob)
                self.evcmd(job, f"chmod 0555 {obj}")
            self.evcmd(
                job, f"echo '{sha}  {obj}' | sha256sum -c -; ln {obj} inputs/{role}"
            )
        roles = json.loads(
            self.devcmd(
                f"python3 -m promotion.install stage {directory}/codebox-rig {a} {artifact}"
            )
        )
        self.upload(job, "roles.json", canonical(roles))
        self.upload(
            job,
            "policy.json",
            canonical(
                dict(
                    manifest=manifest,
                    image=image,
                    reference=roles["reference"],
                    campaign=campaign,
                )
            ),
        )
        self.upload(
            job,
            "launcher.json",
            self.devcmd("python3 -m promotion.install rehearse" + mode),
        )
        scratch = (
            self.devcmd("mktemp -d /tmp/codebox-rehearse.XXXXXXXX").decode().strip()
        )
        tmp = shlex.quote(scratch)
        if roles["contracts"][a]:
            mode += " --base-has-fix"
        self.devcmd(
            f"mkdir {tmp}/inputs"
            + f"; cp ../target/release/codebox-rig {tmp}/inputs/incumbent; cp {directory}/codebox-rig {tmp}/inputs/candidate; "
            f"cd {tmp}; PYTHONPATH=$HOME/{REPO}/eval-train python3 -m promotion.pipeline drill{mode}"
        )
        self.upload(job, "drill.json", self.devcmd(f"cat {tmp}/drill.json"))
        self.devcmd(
            f"rm -- {tmp}/inputs/incumbent {tmp}/inputs/candidate {tmp}/drill.json; rmdir {tmp}/inputs {tmp}"
        )
        return self.evcmd(job, f"python3 -m promotion.pipeline evaluate $HOME/{FROZEN}")

    def promote(self, job, packet, review):
        valid_hash(packet)
        self.evcmd(
            job,
            f"python3 -m promotion.authorize approve --packet {packet} --review {shlex.quote(review)}",
        )
        return self.install(job, packet)

    def install(self, job, packet):
        valid_hash(packet)
        if fingerprint(json.loads(self.evcmd(job, "cat review.json"))) != packet:
            raise ValueError("approval refers to another release")
        key = self.evcmd(job, "cat ../../operator.pem")
        receipt = self.evcmd(job, "cat release.json")
        if json.loads(receipt)["packet"] != packet:
            raise ValueError("different signed packet")
        signature = self.evcmd(job, "cat release.sig")
        folder = (
            self.devcmd("mktemp -d /tmp/approved-release.XXXXXXXX").decode().strip()
        )
        tmp = shlex.quote(folder)
        for filename, content in [
            ("operator.pem", key),
            ("release.json", receipt),
            ("release.sig", signature),
        ]:
            self.devcmd(f"set -C; cat > {tmp}/{filename}", data=content)
        self.devcmd(
            f"python3 -m promotion.install trust {tmp}/operator.pem {hashlib.sha256(key).hexdigest()}"
        )
        return self.devcmd(
            f"python3 -m promotion.install promote {tmp}/release.json {tmp}/release.sig"
        )


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--operator", required=True)
    p.add_argument("--developer", default="codebox@llm-server")
    sub = p.add_subparsers(dest="action", required=True)
    start = sub.add_parser("start")
    for k in ("patch", "target", "image"):
        start.add_argument(k)
    stage = sub.add_parser("stage")
    for k in ("job", "build", "candidate", "image"):
        stage.add_argument(k)
    for subcommand in (start, stage):
        subcommand.add_argument("--campaign")
    for action in ("promote", "install"):
        cmd = sub.add_parser(action)
        cmd.add_argument("job")
        cmd.add_argument("packet")
        if action == "promote":
            cmd.add_argument(
                "--review",
                required=True,
                choices=["approved", "approved-existing-macro"],
            )
    sub.add_parser("status")
    sub.add_parser("rollback").add_argument("expected")
    a = p.parse_args()
    op = Operator(a.operator, a.developer)
    match a.action:
        case "start":
            out = op.start(a.patch, a.target, a.image, a.campaign)
        case "stage":
            out = op.stage(a.job, a.build, a.candidate, a.image, a.campaign)
        case "promote":
            out = op.promote(a.job, a.packet, a.review)
        case "install":
            out = op.install(a.job, a.packet)
        case "status":
            out = op.devcmd("python3 -m promotion.install status")
        case "rollback":
            out = op.devcmd(
                "python3 -m promotion.install rollback " + valid_hash(a.expected)
            )
    sys.stdout.buffer.write(out)


if __name__ == "__main__":
    main()
