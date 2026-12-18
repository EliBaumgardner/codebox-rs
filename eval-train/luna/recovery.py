"""Unscored diagnosis on the earlier failures only. Never mix into score estimates."""

from pathlib import Path
from concurrent.futures import ThreadPoolExecutor
import argparse
from eval_suite import campaign
from . import cli_study


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("output", type=Path)
    parser.add_argument("--image", required=True)
    parser.add_argument("ids", nargs="+")
    args = parser.parse_args()
    args.output.mkdir()
    broker = cli_study.Broker()
    import tempfile
    from build_luna_panel import build, EXPOSED
    from eval_suite import workers

    if not set(args.ids) <= EXPOSED:
        raise ValueError("diagnose archived cases only")
    original = Path("panel").resolve()
    with tempfile.TemporaryDirectory() as tmp:
        if not (original / "tasks.json").is_file():
            raise ValueError("need archived panel")
        old = build(Path(tmp) / "expected", original=True)
        if workers.files(original) != workers.files(Path(tmp) / "expected"):
            raise ValueError("diagnostic panel changed")
    tasks = campaign.load_tasks(original, old)
    for t, meta in zip(tasks, old, strict=True):
        t["editable"] = meta["editable"]
    plan = dict(
        tasks=tasks, image=args.image, binary=campaign._arm(Path.cwd(), {"binary": "codebox-rig"})
    )
    plan.update(
        cli=broker.info,
        scope="unscored diagnosis",
        revision=cli_study.MODEL,
        transport="codex-cli",
        delivery="state-aware",
        token_cap=None,
    )
    campaign.write(args.output / "diagnostic.json", dict(inputs=plan, selected=args.ids))
    by_name = {t["id"]: t for t in plan["tasks"]}

    def run(name):
        dest = args.output / name
        dest.mkdir()
        row = cli_study.trial(plan, by_name[name], "A", dest, 240, broker)
        campaign.write(dest / "result.json", row)

    with ThreadPoolExecutor(4) as pool:
        list(pool.map(run, args.ids))


if __name__ == "__main__":
    main()
