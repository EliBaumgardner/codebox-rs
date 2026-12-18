"""One evaluator owns a study. A chain of durable receipts is the only source of truth."""

import fcntl
import math
from contextlib import contextmanager
from pathlib import Path
import time
from promotion.common import fingerprint, read, write


def reserve_work(root, study):
    """Retire matched blocks and validation by family AND starter under the evaluator account."""
    from eval_suite import campaign

    if study.get("study", {}).get("config", {}).get("version") != 2:
        return
    spec = study["study"]
    registry = Path(spec["qualification"]).parent / ".rrsi-reservations"
    registry.mkdir(mode=0o700, parents=True, exist_ok=True)
    claim = dict(plan=fingerprint(study), output=str(root.resolve()))
    tasks = sum(spec["blocks"], []) + [
        t for t in spec["plan"]["tasks"] if t["split"] == "val"
    ]
    tasks.extend(spec.get("winner_tasks", []))
    keys = [fingerprint(["study", spec["config"]["id"]])]
    keys.extend(
        fingerprint([field, t[field]]) for t in tasks for field in ("family", "case")
    )
    with (registry / "lock").open("a") as fd:
        fcntl.flock(fd, fcntl.LOCK_EX)
        if any(
            (registry / key).exists() and read(registry / key) != claim for key in keys
        ):
            raise ValueError("study id or fresh allocation already reserved")
        for key in keys:
            campaign.lock(registry / key, claim)


@contextmanager
def exclusive(root, study):
    root.mkdir(mode=0o700, parents=True, exist_ok=True)
    with (root / "controller.lock").open("a") as fd:
        fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        reserve_work(root, study)
        yield Journal(root, study)


class Journal:
    def __init__(self, root, study):
        self.root = Path(root)
        self.events = self.root / "events"
        self.events.mkdir(exist_ok=True)
        self.chain = fingerprint(study)
        self.rows = []
        self.cursor = 0
        self.usage = {}
        self.responses = set()
        for i, path in enumerate(sorted(self.events.iterdir())):
            row = read(path)
            if (
                path.name != f"{i:08}.json"
                or row["previous"] != self.chain
                or row["digest"]
                != fingerprint([self.chain, row["name"], row["input"], row["data"]])
            ):
                raise ValueError("corrupt event chain or changed study")
            self.rows.append(row)
            self.chain = row["digest"]
            self.account(row)
        final = self.root / "result.json"
        if final.exists() and read(final)["chain"] != self.chain:
            raise ValueError("truncated completed history")

        def start():
            info = {"time": time.time()}
            if "root_check" in study:
                info.update(
                    study=fingerprint(study["study"]),
                    root_check=study["root_check"],
                    qualification=study["qualification"],
                )
            return info

        self.begin = self.once("start", study, start)["time"]

    def account(self, row):
        if row["name"].endswith("/receipt"):
            receipt = row["data"]
            ids = receipt["responses"]
            if (
                len(set(ids)) != len(ids)
                or self.responses.intersection(ids)
                or any(not isinstance(i, str) or not i for i in ids)
            ):
                raise ValueError("reused response")
            self.responses.update(ids)
            for bucket, meter in receipt["costs"].items():
                target = self.usage.setdefault(
                    bucket, dict(tokens=0, trials=0, calls=0, seconds=0)
                )
                for k, n in meter.items():
                    if type(n) not in (int, float) or not math.isfinite(n) or n < 0:
                        raise ValueError("negative spend or unresolved charge")
                    target[k] += n

    def once(self, name, inputs, fn):
        key = fingerprint(inputs)
        if self.cursor < len(self.rows):
            row = self.rows[self.cursor]
            if (row["name"], row["input"]) != (name, key):
                raise ValueError("non-reproducible transition: " + name)
        else:
            if (self.root / "result.json").exists():
                raise ValueError("finished study cannot be extended")
            data = fn()
            row = dict(
                name=name,
                input=key,
                data=data,
                previous=self.chain,
                digest=fingerprint([self.chain, name, key, data]),
            )
            self.account(row)
            write(self.events / f"{self.cursor:08}.json", row)
            self.chain = row["digest"]
            self.rows.append(row)
        self.cursor += 1
        return row["data"]

    def choice(self, label, look, decision):
        saved = self.once(
            f"{label}/look-{look}", decision["evidence"], lambda: decision
        )
        if saved != decision:
            raise ValueError("selector replay mismatch")

    def metered(self, name, inputs, bucket, limits, reservation, fn):
        # An unfinished dispatch can never be silently executed a second time.
        completed = self.cursor < len(self.rows)

        def reserve():
            used = self.usage.get(bucket, {})
            if any(
                used.get(k, 0) + amount > limits[k] for k, amount in reservation.items()
            ):
                raise ValueError("insufficient reserved budget for " + name)
            return dict(bucket=bucket, reserved=reservation)

        ticket = self.once(name + "/reserved", inputs, reserve)
        if completed and self.cursor == len(self.rows):
            raise ValueError("unsettled reservation with unknown spend: " + name)
        receipt = self.once(name + "/receipt", ticket, fn)
        cost = receipt["costs"][bucket]
        if any(cost[k] > amount for k, amount in ticket["reserved"].items()) or any(
            self.usage[bucket].get(k, 0) > v for k, v in limits.items()
        ):
            raise ValueError("spend exceeded reservation: " + name)
        return receipt["result"]

    def finish(self, report):
        if self.cursor != len(self.rows):
            raise ValueError("unused events")
        dest = self.root / "result.json"
        data = dict(report, chain=self.chain, usage=self.usage)
        if dest.exists():
            if read(dest) != data:
                raise ValueError("result failed replay")
        else:
            write(dest, data)
        return data
