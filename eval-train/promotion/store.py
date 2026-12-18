"""Single-PC binary releases with a durable transaction and a one-command rollback."""

from contextlib import contextmanager
import fcntl
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time

from .common import digest, fingerprint, gate_result, read, sync_dir, valid_hash, write


def smoke(binary, *, prefix=(), expected_fix=True):
    """Invoke the real CLI, requiring a usable positive and a diagnostic negative."""
    env = {
        "HOME": os.environ["HOME"],
        "PATH": os.environ["PATH"],
        "RAYON_NUM_THREADS": "2",
        "CODEBOX_API_KEY": "offline",
        "CODEBOX_BASE_URL": "http://127.0.0.1:1/v1",
    }
    version = subprocess.check_output(
        [*prefix, str(binary), "--version"], text=True, env=env, timeout=15
    )
    if "codebox-rig" not in version:
        raise ValueError("unexpected CLI version")
    outcomes = []
    with tempfile.TemporaryDirectory() as tmp:
        project = Path(tmp)
        cases = [
            ("void run(int n = {});", expected_fix),
            ("void run(int n = 0);", True),
            ("void run(int n = {}); int invalid = ;", False),
        ]
        for body, expected in cases:
            (project / "Options.hpp").write_text(body + "\n")
            cmd = [
                *prefix,
                str(binary),
                "--project-dir",
                str(project),
                "gates",
                "--backend",
                "native-cxx",
            ]
            raw = subprocess.check_output(cmd, text=True, env=env, timeout=20)
            v = gate_result(raw)
            if (
                v["native-parse-syntax"] != expected
                or not v["native-design-rules"]
                or not v["native-readability"]
            ):
                raise ValueError("unexpected launcher gate result")
            outcomes.append(v)
    return dict(version=version.strip(), checks=outcomes)


def verify_signed(manifest, signature, key):
    for path in (manifest, signature, key):
        digest(path)
    subprocess.run(
        [
            "openssl",
            "pkeyutl",
            "-verify",
            "-pubin",
            "-inkey",
            str(key),
            "-rawin",
            "-in",
            str(manifest),
            "-sigfile",
            str(signature),
        ],
        check=True,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        timeout=15,
    )
    return read(manifest)


class Store:
    def __init__(self, root, live, probe=smoke):
        self.root = Path(root)
        self.live = Path(live)
        self.objects = self.root / "objects"
        self.state = self.root / "state.json"
        self.pending = self.root / "transaction.json"
        self.probe = probe

    def obj(self, sha):
        return self.objects / valid_hash(sha)

    def event(self, kind, **kw):
        write(
            self.root / "history" / f"{time.time_ns()}-{kind}.json",
            dict(event=kind, **kw),
        )

    @contextmanager
    def lock(self):
        self.root.mkdir(mode=0o700, parents=True, exist_ok=True)
        with (self.root / "lock").open("a") as f:
            fcntl.flock(f, fcntl.LOCK_EX | fcntl.LOCK_NB)
            if self.pending.exists():
                self.recover()
            yield

    def copy(self, source, dest, expected, *, replace=False, prior=None):
        if digest(source) != expected:
            raise ValueError("source hash changed")
        dest.parent.mkdir(parents=True, mode=0o700, exist_ok=True)
        if shutil.disk_usage(dest.parent).free < source.stat().st_size * 2:
            raise ValueError("space needed for swap and rollback")
        with tempfile.NamedTemporaryFile(dir=dest.parent, delete=False) as f:
            temp = Path(f.name)
            try:
                with source.open("rb") as stream:
                    shutil.copyfileobj(stream, f)
                os.fchmod(f.fileno(), 0o755 if replace else 0o555)
                f.flush()
                os.fsync(f.fileno())
                if digest(temp) != expected:
                    raise ValueError("staging corruption")
                if replace:
                    if prior is None or digest(dest) != prior:
                        raise ValueError("destination changed while staging")
                    os.replace(temp, dest)
                elif dest.exists():
                    if digest(dest) != expected:
                        raise ValueError("existing release corrupted")
                else:
                    os.link(temp, dest)
                sync_dir(dest.parent)
            finally:
                temp.unlink(missing_ok=True)

    def keep(self, path, sha):
        obj = self.obj(sha)
        if not obj.exists():
            self.copy(path, obj, sha)
        if digest(obj) != sha:
            raise ValueError("bad retained object")

    def check(self):
        state = read(self.state)
        if digest(self.live) != state["production"]:
            raise ValueError("unmanaged live build change")
        for ref in ("reference", "production", "previous", "development", "candidate"):
            if state.get(ref) and digest(self.obj(state[ref])) != state[ref]:
                raise ValueError("broken reference " + ref)
        return state

    def stage(self, candidate, incumbent, expected, base_has_fix=False):
        if (
            digest(self.live) != incumbent
            or digest(candidate) != expected
            or expected == incumbent
        ):
            raise ValueError("unexpected build pair")
        if not self.state.exists():
            self.keep(self.live, incumbent)
            write(
                self.state,
                dict(
                    reference=incumbent,
                    production=incumbent,
                    previous=None,
                    development=None,
                    candidate=None,
                    sequence=0,
                    contracts={incumbent: base_has_fix},
                ),
            )
        state = self.check()
        self.keep(candidate, expected)
        state.update(development=expected, candidate=expected)
        write(self.state, state, replace=True)
        self.event("staged", base=incumbent, candidate=expected)
        return state

    def recover(self):
        """A crash before state commit restores the known incumbent on next entry."""
        txn = read(self.pending)
        state = read(self.state)
        before, after = txn["before"], txn["after"]
        current = digest(self.live)
        if state == after and current == after["production"]:
            self.event("commit-recovered", transaction=txn)
        elif state == before and current in (before["production"], after["production"]):
            if current != before["production"]:
                self.copy(
                    self.obj(before["production"]),
                    self.live,
                    before["production"],
                    replace=True,
                    prior=current,
                )
            self.event("reverted", transaction=txn)
        else:
            raise ValueError("conflicting installation during recovery")
        self.pending.unlink()
        sync_dir(self.root)

    def swap(self, before, after, reason):
        old, new = before["production"], after["production"]
        if self.check() != before or old == new:
            raise ValueError("stale release")
        if not os.access(self.obj(new), os.X_OK):
            raise ValueError("artifact not executable")
        self.probe(self.obj(new), expected_fix=after["contracts"][new])
        if digest(self.live) != old:
            raise ValueError("live build changed during preflight")
        write(self.pending, dict(before=before, after=after, reason=reason))
        try:
            self.copy(self.obj(new), self.live, new, replace=True, prior=old)
            if digest(self.live) != new:
                raise ValueError("installed hash mismatch")
            metrics = self.probe(self.live, expected_fix=after["contracts"][new])
            if digest(self.live) != new:
                raise ValueError("post-install drift")
            write(self.state, after, replace=True)
            self.event(
                reason, old=old, new=new, checks=metrics, sequence=after["sequence"]
            )
            self.pending.unlink()
            sync_dir(self.root)
        except BaseException:
            if self.pending.exists():
                self.recover()
            raise
        return self.check()

    def promote(self, manifest, signature):
        old = self.check()
        gate = verify_signed(manifest, signature, self.root / "operator.pem")
        if (
            gate.get("simulation")
            and self.live == Path.home() / "src/codebox-rs/target/release/codebox-rig"
        ):
            raise ValueError("test receipt outside rehearsal")
        verify_release(old, gate)
        new = gate["candidate"]
        after = dict(
            old,
            production=new,
            previous=old["production"],
            sequence=old["sequence"] + 1,
            candidate=None,
            contracts={
                **old["contracts"],
                new: old["contracts"][old["production"]]
                if gate["policy"] == "cpp-campaign-v1"
                else True,
            },
            decision=fingerprint(gate),
        )
        saved = self.root / "releases" / (fingerprint(gate) + ".json")
        if not saved.exists():
            write(saved, gate)
        if read(saved) != gate:
            raise ValueError("release record changed")
        return self.swap(old, after, "promoted")

    def rollback(self, expected):
        old = self.check()
        if not old["previous"] or old["production"] != expected:
            raise ValueError("unexpected rollback target")
        after = dict(
            old,
            production=old["previous"],
            previous=None,
            candidate=None,
            sequence=old["sequence"] + 1,
            decision=None,
        )
        return self.swap(old, after, "rollback")


def verify_release(state, gate):
    for k in ("candidate", "reference", "production", "sequence"):
        if gate[k] != state[k]:
            raise ValueError("receipt does not match " + k)
    if (
        gate["policy"] not in ("native-empty-default-v1", "cpp-campaign-v1")
        or gate["decision"] != "promote"
        or not gate["candidate"]
        or gate["candidate"] == gate["production"]
    ):
        raise ValueError("unauthorized candidate")
    for field in ("plan", "evidence", "source", "patch", "tests", "controller"):
        valid_hash(gate[field])
    if gate["stages"] != ["development", "validation", "qualification", "canary"]:
        raise ValueError("incomplete stage record")
    if gate["review"] not in ("approved", "approved-existing-macro"):
        raise ValueError("release review required")
    if gate["policy"] == "cpp-campaign-v1":
        if gate["review"] != "approved" or not gate.get("campaign"):
            raise ValueError("campaign evidence required")
        for field in ("selection", "confirmation", "evidence"):
            valid_hash(gate["campaign"][field])
    if gate["expires"] <= time.time():
        raise ValueError("expired release")
