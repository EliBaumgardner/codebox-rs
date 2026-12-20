"""Zero-token checks on the code each stored run held when it first passed its public check.
For every run that entered edit_public_pass_clean, write the files of the request that followed, then in the
evaluator's sandbox image (no network, no capabilities) run the public example: plain five times, once with
AddressSanitizer + UndefinedBehaviorSanitizer + libstdc++ debug mode, and once compiled with -Wall -Wextra.
Hidden tests are never touched. Read-only on the stored record."""
import json, re, shutil, subprocess, sys, tempfile, uuid
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
D = Path("/home/evaluator/runs/reach.Zu3ilBJx")
IMAGE = "sha256:15d74b92f8b474b4eb30c2bf2a742b05727c075828d1c668a0b75b328f39ad04"
S = "edit_public_pass_clean"
LINE = re.compile(r'^((?:g|clang)\+\+) -std=c\+\+20 -pthread -I\.(.*) -o "\$tmp/test"$', re.M)
SCRIPT = r'''
set -u
cd /work/project
out=/work/logs
c="$1"; srcs="$2"
for i in 1 2 3 4 5; do sh check.sh > $out/plain.$i 2>&1; echo $? >> $out/plain.rc; done
$c -std=c++20 -pthread -I. -g -O1 -fno-omit-frame-pointer -fsanitize=address,undefined -fno-sanitize-recover=undefined -D_GLIBCXX_DEBUG -D_GLIBCXX_ASSERTIONS $srcs -o /tmp/san > $out/san.build 2>&1; echo $? > $out/san.brc
if [ -x /tmp/san ]; then ASAN_OPTIONS=detect_leaks=1 timeout -k 2 60 /tmp/san > $out/san.run 2>&1; echo $? > $out/san.rc; fi
$c -std=c++20 -pthread -I. -Wall -Wextra -fsyntax-only $srcs > $out/warn 2>&1; echo $? > $out/warn.rc
'''
bank = json.loads((D / "bank-free.json").read_text())["runs"]


def probe(r):
    i = r["after"].index(S)
    req = json.loads((D / "p-req" / "trials" / r["key"] / f"request-{i + 1}.json").read_text())
    files = req["files"]
    m = LINE.search(files.get("check.sh", ""))
    if not m:
        return dict(key=r["key"], error="check.sh form")
    comp, srcs = m.group(1), m.group(2).strip()
    with tempfile.TemporaryDirectory(dir="/home/evaluator/tmp") as tmp:
        root = Path(tmp); (root / "project").mkdir(); (root / "logs").mkdir()
        for name, text in files.items():
            p = root / "project" / name; p.parent.mkdir(parents=True, exist_ok=True); p.write_text(text)
        (root / "probe.sh").write_text(SCRIPT)
        name = "probe-" + uuid.uuid4().hex[:12]
        cmd = ["docker", "run", "--rm", "--name", name, "--pull", "never", "--network", "none", "--cap-drop=ALL",
               "--security-opt=no-new-privileges", "--pids-limit", "512", "--user", "%d:%d" % (__import__("os").getuid(), __import__("os").getgid()),
               "--env", "HOME=/tmp", "-v", f"{root}/project:/work/project", "-v", f"{root}/logs:/work/logs",
               "-v", f"{root}/probe.sh:/work/probe.sh:ro", "-w", "/work/project", "--entrypoint", "sh", IMAGE,
               "/work/probe.sh", comp, srcs]
        try:
            subprocess.run(cmd, capture_output=True, timeout=600)
        except subprocess.TimeoutExpired:
            subprocess.run(["docker", "kill", name], capture_output=True)
            return dict(key=r["key"], error="timeout")
        L = root / "logs"
        rd = lambda n: (L / n).read_text(errors="replace") if (L / n).exists() else ""
        plain = [int(x) for x in rd("plain.rc").split()]
        san_run = rd("san.run")
        warn = rd("warn")
        return dict(
            key=r["key"], task=r["task"], area=r.get("area"), passed=bool(r["passed"]),
            plain_fail=sum(1 for x in plain if x), plain_runs=len(plain),
            san_build=int(rd("san.brc") or -1), san_rc=int(rd("san.rc") or -1) if rd("san.rc") else None,
            asan="AddressSanitizer" in san_run, ubsan="runtime error" in san_run,
            leak="LeakSanitizer" in san_run, glibcxx="_GLIBCXX" in san_run or "Error: attempt" in san_run or "__glibcxx_assert" in san_run,
            san_head=san_run[:400],
            warnings=len(re.findall(r"warning:", warn)), warn_kinds=sorted(set(re.findall(r"\[-W([\w-]+)\]", warn))),
        )


runs = [r for r in bank if S in r["after"][:-1]]
Path("/home/evaluator/tmp").mkdir(exist_ok=True)
with ThreadPoolExecutor(int(sys.argv[1]) if len(sys.argv) > 1 else 6) as ex:
    for row in ex.map(probe, runs):
        print(json.dumps(row), flush=True)
