"""Materialize the fixed C++ development panel into a fresh directory."""

import argparse
import json
import re
from collections import Counter
from pathlib import Path

CASES = Path(__file__).with_name("luna_cases")
AREAS = ("audio", "concurrency", "plugin", "ui", "api", "build")
MIX = Counter(integration=2, invariant=4, design=2)
VARIANTS = ("start", "fix", "alt", "bad")

# Each example is a standalone executable. Check completion even on exit(0).
DRIVER = r"""
#include <cstdio>
#include <cstdlib>
#define CHECK(...) do { if (!(__VA_ARGS__)) { \
    std::fprintf(stderr, "%%s:%%d failed: %%s\n", __FILE__, __LINE__, #__VA_ARGS__); \
    std::exit(23); \
} } while (false)

int main() {
%s
    std::puts("%s completed");
}
"""


def put(path, text):
    path.parent.mkdir(exist_ok=True, parents=True)
    path.write_text(text.rstrip() + "\n", encoding="utf-8")


def save(path, obj):
    put(path, json.dumps(obj, indent=2))


def sections(source):
    """Read @section blocks. Multi-file blocks start each file with @@ filename."""
    meta, *parts = re.split(r"^@([a-z]+)\n", source.read_text(), flags=re.M)
    area, demand, project, origin = meta.strip().split(" ", 3)
    blocks = dict(zip(parts[::2], parts[1::2], strict=True))
    required = {*VARIANTS, "prompt", "example", "check", "review"}
    if (
        len(blocks) * 2 != len(parts)
        or not required <= blocks.keys()
        or (blocks.keys() - required - {"common", "client", "hidden"})
        or not all(v.strip() for v in blocks.values())
    ):
        raise ValueError(f"bad sections in {source}")
    return area, demand, project, origin, blocks


def split_files(body, default):
    if not body.startswith("@@ "):
        return {default: body}
    _, *parts = re.split(r"^@@ ([\w.-]+)\n", body, flags=re.M)
    files = dict(zip(parts[::2], parts[1::2], strict=True))
    if (
        not files
        or len(files) * 2 != len(parts)
        or any(not re.fullmatch(r"\w+\.(?:hpp|cpp)", name) for name in files)
    ):
        raise ValueError("bad file list")
    return files


def script(name, files, compiler):
    sources = " ".join(sorted(f for f in files if f.endswith(".cpp")))
    return f"""set -eu
ulimit -c 0
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
{compiler} -std=c++20 -pthread -I. {sources} {name}.cpp -o "$tmp/test"
"$tmp/test" > "$tmp/output"
grep -Fxq '{name} completed' "$tmp/output"
cat "$tmp/output"
"""


def pack(out, source):
    name = source.stem
    area, demand, project, origin, blocks = sections(source)
    compiler = "clang++" if area == "build" else "g++"
    folder = out / "tasks" / name
    controls = out / "controls" / name
    workspace = folder / "workspace"
    hidden = folder / "hidden"
    files = split_files(blocks.get("common", "#pragma once"), "context.hpp")
    versions = [split_files(blocks[v], name + ".hpp") for v in VARIANTS]
    edits = sorted(versions[0])
    if any(sorted(v) != edits for v in versions) or set(files).intersection(edits):
        raise ValueError(f"inconsistent editable files for {name}")
    for variant, dest in zip(
        versions, (workspace, folder / "solution", controls / "alt", controls / "bad")
    ):
        for path, body in variant.items():
            put(dest / path, body)
    for path, body in files.items():
        put(workspace / path, body)
    client = blocks.get("client", f'#include "{name}.hpp"\n')
    for key, dest, filename in [("example", workspace, "check.sh"), ("check", hidden, "grade.sh")]:
        extra = {}
        if dest == hidden and "hidden" in blocks:
            extra = split_files(blocks["hidden"], "probe.cpp")
            for path, body in extra.items():
                put(dest / path, body)
        put(dest / (key + ".cpp"), client + DRIVER % (blocks[key].rstrip(), key))
        put(dest / filename, script(key, files | versions[0] | extra, compiler))
    prompt = blocks["prompt"].strip() + (
        "\nUse C++20. Keep the public API and change only "
        + ", ".join(edits)
        + ". The public example runs with sh check.sh. Additional tests exercise the same contract."
    )
    save(
        folder / "task.json",
        dict(
            task_id=name,
            compiler=compiler,
            split="evolve",
            language="cpp",
            prompt=prompt,
            test_command="sh check.sh && sh grade.sh",
            forbidden_modified_paths=sorted([*files, "example.cpp", "check.sh"]),
        ),
    )
    save(controls / "review.json", dict(origin=origin, review=blocks["review"].strip()))
    return dict(
        id=name,
        folder=f"tasks/{name}",
        family=name,
        area=area,
        demand=demand,
        editable=edits,
        project=project,
    )


# All twelve tasks exposed by the stopped CLI block, including the incomplete triple.
EXPOSED = frozenset(
    """
asset_link duration_hover duration_track event_fifo folder_move key_hit live_shape palette_import
pitch_anchor port_wake save_switch script_owner
""".split()
)


def build(out, *, original=False):
    out.mkdir(parents=True)
    sources = sorted(CASES.glob("*.case"))
    if not original:
        if {p.stem for p in sources} & EXPOSED != EXPOSED:
            raise ValueError("historical membership changed")
        sources = [p for p in sources if p.stem not in EXPOSED]
        sources += sorted(CASES.with_name("luna_extension").glob("*.case"))
        if {p.stem for p in sources} & EXPOSED or len({p.stem for p in sources}) != 48:
            raise ValueError("new panel contains an exposed or duplicate family")
    tasks = [pack(out, path) for path in sorted(sources, key=lambda p: p.stem)]
    if len(tasks) != 48 or any(
        Counter(t["demand"] for t in tasks if t["area"] == area) != MIX for area in AREAS
    ):
        raise ValueError("incomplete or unbalanced panel")
    save(out / "tasks.json", tasks)
    return tasks


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument(
        "--original",
        action="store_true",
        help="materialize the archived version for diagnosis only",
    )
    args = parser.parse_args()
    build(args.out, original=args.original)
