import json, sys
from pathlib import Path
sys.path.insert(0, str(Path.home() / "src/codebox-rs/eval-train"))
from promotion.common import write
from rrsi import build
from round_build import compile_one
base = Path(sys.argv[1])
root = base / "current"
sha = build.identity(root)
r = compile_one(root, base / "cache", base, "P", dict(source=sha, root=sha, changes=[]))
print("parent", sha, r["sha256"], round(r["seconds"]), flush=True)
