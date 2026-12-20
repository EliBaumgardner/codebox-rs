# Recovering a checkout

Start by identifying which host has the newest changes. If the PC is unreachable, treat its uncommitted work as unknown. Keep any urgent local edits on a separate branch.

1. Pause writers. Record `git rev-parse HEAD`, `git status --short --branch --untracked-files=all`, `git diff --cached --stat` and `git diff --stat` on each machine. Inventory required ignored files separately.
2. Preserve both sides. Prefer a reviewed handoff commit. From the Mac, check the configured PC remote and fetch the intended branch. Fetching carries committed objects only.
3. If patches are necessary, preserve staged and unstaged binary diffs separately. Transfer reviewed untracked files with checksums. Check each patch before applying it, with the staged change first. Stop on conflicts.
4. Compare commit, staged state, worktree and required artifacts. Rebuild on the destination host and verify the relevant behavior before resuming work.

A Git checkout recovery cannot restore a signed release, a remote session or a missing evaluator reservation. Handle those using their respective records.

[Release recovery](../../eval-train/current/release-recovery.md), [Session recovery](session-recovery.md), [Operations](README.md)
