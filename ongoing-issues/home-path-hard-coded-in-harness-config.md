# The evaluation scripts hard-code one person's home folder

- **Status:** Open until the published history is rewritten. No tracked file holds the path since 2026-12-18 (`git grep -l "/Users/<owner>"` returns nothing on both hosts). The owner approved rewriting the history on 2026-12-18; the rewrite is built and checked, and waits until no other session pushes (*What is left*).
- **Priority:** P2. Defaults that only work on one machine, and a personal path published in the repository.
- **Confidence:** Verified (measured with the command below).
- **Found:** 2026-12-07, at `c149f0d`

## Fixed on 2026-12-12

- `crates/codebox-rig-adapter/src/config.rs`, `default_codebox_dir`: `HarnessConfig::for_project` takes CodeBox's folder from `TREEJEV_PLUGIN_CODEBOX`, then a `Documents/GitHub/CodeBox` checkout under the home folder when one exists, then Claude Code's plugin registry (`resolve_plugin_path("codebox", ...)`). The order keeps the checkout ahead of an installed plugin copy, which is what the hard-coded path chose on the owner's machine.
- `crates/codebox-cli/src/main.rs`: `--codebox-dir` on `gates` and `benchmark` has no default of its own and falls back to the same function.
- Check: `config::tests::codebox_dir_takes_the_named_folder_then_the_home_checkout_then_the_registry`. On the Linux PC, `codebox-rig gates --backend subprocess` ran CodeBox's `design-rules.sh` and `readability.sh` with `TREEJEV_PLUGIN_CODEBOX` set, and with it unset looked for them under the account's own `Documents/GitHub/CodeBox`. `git grep -n "/Users/" -- 'crates/*.rs'` now returns only the made-up test paths.

## Fixed on 2026-12-18

- `eval-train/run_eval.py` (`--repo`), `host_arms.py`, `mine_sequencetree_corpus.py` and `ab_compare_flash.py`: SequenceTree's folder comes from `SEQUENCETREE_REPO`, else `~/Documents/GitHub/SequenceTree`; CodeBox's `bin/agy-run` from `TREEJEV_PLUGIN_CODEBOX` (the variable `config.rs` reads), else `~/Documents/GitHub/CodeBox`. On the owner's Mac the defaults resolve to the same folders as before.
- `mine_sequencetree_corpus.py` writes the repository's folder name into `tasks/corpus_manifest.json`, which nothing reads, and the manifest says `"repo": "SequenceTree"`.
- `eval-train/docker/Dockerfile.sequencetree-base`: the build example uses `$HOME`.
- `crates/codebox-rig-adapter/trees/probes/response_check.jsonl`: five recorded tool outputs quoted the home folder; they now say `/Users/dev`, the made-up path the tests use.
- Check: `cd eval-train && python3 -m pytest -q tests` 109 passed, 1 skipped; `cargo test -p codebox-rig-adapter --test bundled_trees` passed.

## What is left

The path is in all 35 commits of `origin/main` (file contents only; no commit message). A mirror rewritten with `git filter-repo --replace-text` (`/Users/<owner>` to `/Users/dev`) holds 35 commits, none with the path, with messages and dates unchanged (`e5e44bf` becomes `fa870c6`, `ee36b48` becomes `c256596`). It and the steps that finish the job are in the owner's `~/.local/share/codebox-merge-backup-20261218/` (`finish-history-rewrite.sh`: a force-push with a lease on `ee36b48`, then each checkout's `HEAD` moved to the rewritten commit with its working tree untouched, and the PC's unpushed `9951f1e` replayed onto it).

It waits because a Codex session was pushing to `main` on 2026-12-18: a push after the rewrite from a clone with the old history conflicts with every rewritten commit. Run the script once no other session pushes; the lease makes it fail, changing nothing, if `main` has moved.

The sections below are the issue as first logged.

## What happens

`HarnessConfig::for_project` sets the default CodeBox folder to an absolute path under one user's home directory. On any other machine the default points nowhere, and the user name is part of the public source.

## Evidence

- `crates/codebox-rig-adapter/src/config.rs:341` sets `codebox_dir` to a `PathBuf::from` of an absolute path that begins with a user's home folder and ends in `Documents/GitHub/CodeBox`.
- `git show HEAD:crates/codebox-rig-adapter/src/config.rs` contains the same line, and `HEAD` is `origin/main`.
- More sites, measured 2026-12-07 at `475003e` with `git grep -n "/Users/" HEAD`, leaving out the made-up test paths `/Users/dev` and `/Users/x`: 11 lines in 8 files hold the same home folder. Besides `config.rs`, they are `crates/codebox-cli/src/main.rs` (two `--codebox-dir` defaults) and, under `eval-train/`, `run_eval.py`, `ab_compare_flash.py`, `host_arms.py`, `mine_sequencetree_corpus.py`, `tasks/corpus_manifest.json` and `docker/Dockerfile.sequencetree-base`. All were already in `origin/main` (`c149f0d`); the two local commits of 2026-12-07 add no new file with it.

## What would settle it

- The default comes from the environment or the installed-plugins registry (`codebox_runtime::flow::plugins::resolve_plugin_path("codebox", ...)` already finds the CodeBox plugin), with no personal path in source.
- Whether the published history is rewritten is the owner's decision.
