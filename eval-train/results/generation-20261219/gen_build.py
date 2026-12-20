import json, sys, tempfile
from pathlib import Path
sys.path.insert(0, str(Path.home() / "src/codebox-rs/eval-train"))
from promotion.common import fingerprint, read, write
from rrsi import build, propose
from round_build import compile_one
base = Path(sys.argv[1]); cache = Path(sys.argv[2]); root = Path.home() / "scratch/round.I7z7hwVq/current"
stored = read(Path.home() / "scratch/round.I7z7hwVq/builds.json")["H0"]["sha256"]
sha0 = build.identity(root)
h0 = compile_one(root, cache, base, "H0", dict(source=sha0, root=sha0, changes=[]))
print("root", h0["sha256"], "stored", stored, flush=True)
if h0["sha256"] != stored:
    raise SystemExit("root did not reproduce")
spec = read(base / "request.json")
print("built", compile_one(root, cache, base, "child", spec)["sha256"], flush=True)
