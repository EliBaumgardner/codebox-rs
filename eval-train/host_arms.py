"""Host-side agy arms for the Phase D matrix: agy edits a disposable SequenceTree worktree on the host,
and the task's own Docker verifier grades the result.

agy runs on the host because its sign-in and quota live there; the grading stays in Docker so a
host-side arm is scored by the same `tests/test.sh`, image and hidden tests as the containerized arms.

One trial:
  1. `prepare_worktree`: a detached worktree of SequenceTree at the task's starting commit, with the
     submodules cloned from the local `.git/modules` (no network) and any excised paths removed in a
     "task base" commit, so the patch holds only the agent's work.
  2. For the `legacy` arm, `install_legacy_scaffolding` copies the gitignored CodeBox hook setup
     (`LEGACY_SCAFFOLDING`) into the worktree, so agy runs with the same hooks, rules, flows and MCP
     server as in the main checkout. The `raw` arm gets none of it.
  3. `run_agy` runs `agy-run <model> <model>` (the same model twice, so a quota fallback never swaps
     the tier) with the task's instruction, in the worktree.
  4. `collect_patch` stages `Source/`, `Tests/` and `CMakeLists.txt` and writes their diff against the
     task base; `verify_in_docker` runs a Harbor trial of `agents.patch_apply_agent:PatchApplyAgent`
     with that patch, and the verifier's `reward.json` is the trial's result.

Global agy settings under `~/.gemini/` still apply to both arms; only the project scaffolding differs.

SequenceTree's plugin targets copy the built VST3 and AU into `~/Library/Audio/Plug-Ins` after every
build. `plugin_copy_env` stops a trial's builds from replacing the owner's installed plugin: agy runs
with `CMAKE_TOOLCHAIN_FILE` naming a file that points JUCE's `JUCE_*_COPY_DIR` directory properties
at the trial's temporary folder. CMake reads the variable on a build tree's first configure and
caches it, so later reconfigures keep the redirect.
"""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import tempfile
import time
import tomllib
from dataclasses import dataclass
from pathlib import Path

EVAL_TRAIN_DIR = Path(__file__).resolve().parent
SEQUENCETREE_REPO = Path(os.environ.get("SEQUENCETREE_REPO", Path.home() / "Documents" / "GitHub" / "SequenceTree"))
AGY_RUN = Path(os.environ.get("TREEJEV_PLUGIN_CODEBOX", Path.home() / "Documents" / "GitHub" / "CodeBox")) / "bin" / "agy-run"
PATCH_AGENT = "agents.patch_apply_agent:PatchApplyAgent"
GRADED_PATHS = ["Source", "Tests", "CMakeLists.txt"]
LEGACY_SCAFFOLDING = [".claude", ".agents", ".gemini", ".mcp.json", "tooling", "CLAUDE.local.md"]
HOST_ARMS = ("raw", "legacy")
AGENT_START_ERRORS = ("invalid model selection", "not recognized as a known model", "RESOURCE_EXHAUSTED", "quota reached")


@dataclass
class HostTrialResult:
    task_id: str
    arm: str
    model: str
    agent_exit_code: int
    agent_wall_sec: float
    patch_bytes: int
    rewards: dict[str, int]
    trial_dir: str
    agent_error: str = ""


def agent_start_error(log_text: str, exit_code: int) -> str:
    """The line of agy's log saying it never worked on the task (an unknown model, no quota left),
    or "" when it ran. Such a trial measures the setup, not the model, so it is not graded."""
    if exit_code == 0:
        return ""
    for line in log_text.splitlines():
        if any(marker in line for marker in AGENT_START_ERRORS):
            return line.strip()
    return ""


def _git(cwd: Path, *args: str) -> str:
    return subprocess.run(
        ["git", "-c", "protocol.file.allow=always", *args],
        cwd=cwd,
        capture_output=True,
        text=True,
        check=True,
    ).stdout


def task_start(task_dir: Path) -> tuple[str, list[str]]:
    """The commit a task starts from and the paths it excises, read from its task.toml."""
    meta = tomllib.loads((task_dir / "task.toml").read_text(encoding="utf-8"))["metadata"]
    commit = meta.get("parent_commit") or meta.get("base_commit")
    if not commit:
        raise ValueError(f"{task_dir} has no parent_commit or base_commit")
    return commit, list(meta.get("excised_paths", []))


def prepare_worktree(task_dir: Path, workdir: Path, repo: Path = SEQUENCETREE_REPO) -> Path:
    commit, excised = task_start(task_dir)
    tree = workdir / "SequenceTree"
    _git(repo, "worktree", "add", "--detach", str(tree), commit)
    modules = _git(tree, "config", "-f", ".gitmodules", "--get-regexp", r"^submodule\..*\.path$")
    for line in modules.splitlines():
        key, _ = line.split()
        name = key.removeprefix("submodule.").removesuffix(".path")
        _git(tree, "config", f"submodule.{name}.url", str(repo / ".git" / "modules" / name))
    _git(tree, "submodule", "update", "--init", "-q")
    if excised:
        _git(tree, "rm", "-rq", "--", *excised)
    _git(tree, "-c", "user.name=harbor", "-c", "user.email=harbor@localhost", "commit", "-q", "--allow-empty", "-m", "task base")
    return tree


def install_legacy_scaffolding(tree: Path, repo: Path = SEQUENCETREE_REPO) -> list[str]:
    copied = []
    for name in LEGACY_SCAFFOLDING:
        source = repo / name
        if source.is_dir():
            shutil.copytree(source, tree / name, symlinks=True, dirs_exist_ok=True)
            copied.append(name)
        elif source.is_file():
            shutil.copy2(source, tree / name)
            copied.append(name)
    return copied


def plugin_copy_env(workdir: Path) -> dict[str, str]:
    """The environment agy runs in: a CMake toolchain file that sends JUCE's after-build plugin copy
    into `workdir/plugin-copies`, so no trial overwrites the installed plugin."""
    copies = workdir / "plugin-copies"
    copies.mkdir(parents=True, exist_ok=True)
    toolchain = workdir / "plugin-copy-redirect.cmake"
    toolchain.write_text(
        "foreach(format VST VST3 AU AAX UNITY LV2)\n"
        f'    set_property(DIRECTORY "${{CMAKE_SOURCE_DIR}}" PROPERTY JUCE_${{format}}_COPY_DIR "{copies}/${{format}}")\n'
        "endforeach()\n",
        encoding="utf-8",
    )
    env = dict(os.environ)
    env["CMAKE_TOOLCHAIN_FILE"] = str(toolchain)
    return env


def run_agy(tree: Path, model: str, instruction: str, timeout_sec: int, log_path: Path) -> tuple[int, float]:
    cmd = [str(AGY_RUN), model, model, "--dangerously-skip-permissions", "--print-timeout", "0", "-p", instruction]
    env = plugin_copy_env(tree.parent)
    started = time.perf_counter()
    with log_path.open("w", encoding="utf-8") as log:
        try:
            proc = subprocess.run(cmd, cwd=tree, env=env, stdin=subprocess.DEVNULL, stdout=log, stderr=subprocess.STDOUT, timeout=timeout_sec, check=False)
            code = proc.returncode
        except subprocess.TimeoutExpired:
            log.write(f"\nhost-arms: agy timed out after {timeout_sec}s\n")
            code = 124
    return code, time.perf_counter() - started


def collect_patch(tree: Path, patch_path: Path) -> int:
    present = [p for p in GRADED_PATHS if (tree / p).exists() or _git(tree, "ls-files", "--", p).strip()]
    if present:
        _git(tree, "add", "-A", "--", *present)
    patch = _git(tree, "diff", "--binary", "--cached", "--ignore-submodules", "HEAD", "--", *GRADED_PATHS)
    patch_path.write_text(patch, encoding="utf-8")
    return len(patch.encode("utf-8"))


def harbor_env() -> dict[str, str]:
    """The environment for a `harbor` subprocess: Harbor imports a custom agent such as
    `agents.patch_apply_agent:PatchApplyAgent` by module path, so eval-train must be on PYTHONPATH."""
    env = dict(os.environ)
    env["PYTHONPATH"] = os.pathsep.join(p for p in (str(EVAL_TRAIN_DIR), env.get("PYTHONPATH", "")) if p)
    return env


def verify_in_docker(task_dir: Path, patch_path: Path, trials_dir: Path) -> tuple[dict[str, int], Path | None]:
    trials_dir.mkdir(parents=True, exist_ok=True)
    subprocess.run(
        [
            "uv", "run", "harbor", "trials", "start",
            "-p", str(task_dir),
            "-a", PATCH_AGENT,
            "--agent-kwarg", f"patch_path={patch_path}",
            "--trials-dir", str(trials_dir),
        ],
        cwd=EVAL_TRAIN_DIR,
        env=harbor_env(),
        capture_output=True,
        text=True,
        check=False,
    )
    rewards_files = sorted(trials_dir.glob(f"{task_dir.name}__*/verifier/reward.json"), key=lambda p: p.stat().st_mtime)
    if not rewards_files:
        return {"pass": 0, "reward": 0}, None
    rewards = {k: int(v) for k, v in json.loads(rewards_files[-1].read_text(encoding="utf-8")).items()}
    return rewards, rewards_files[-1].parent.parent


def run_host_trial(task_dir: Path, arm: str, model: str, out_dir: Path, timeout_sec: int = 1800) -> HostTrialResult:
    if arm not in HOST_ARMS:
        raise ValueError(f"host arm must be one of {HOST_ARMS}, not {arm!r}")
    out_dir.mkdir(parents=True, exist_ok=True)
    instruction = (task_dir / "instruction.md").read_text(encoding="utf-8")
    with tempfile.TemporaryDirectory(prefix=f"host-{arm}-") as tmp:
        tree = prepare_worktree(task_dir, Path(tmp))
        try:
            if arm == "legacy":
                install_legacy_scaffolding(tree)
            log_path = out_dir / f"{task_dir.name}.agy.log"
            code, wall = run_agy(tree, model, instruction, timeout_sec, log_path)
            patch_path = out_dir / f"{task_dir.name}.patch"
            patch_bytes = collect_patch(tree, patch_path)
        finally:
            _git(SEQUENCETREE_REPO, "worktree", "remove", "--force", str(tree))
    error = agent_start_error(log_path.read_text(encoding="utf-8", errors="replace"), code)
    rewards: dict[str, int] = {}
    trial_dir = None
    if not error:
        rewards, trial_dir = verify_in_docker(task_dir, patch_path, out_dir / "trials")
    return HostTrialResult(
        task_id=task_dir.name,
        arm=arm,
        model=model,
        agent_exit_code=code,
        agent_wall_sec=round(wall, 3),
        patch_bytes=patch_bytes,
        rewards=rewards,
        trial_dir=str(trial_dir or ""),
        agent_error=error,
    )
