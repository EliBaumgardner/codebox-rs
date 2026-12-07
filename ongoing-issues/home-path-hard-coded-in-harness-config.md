# The harness config hard-codes one person's home folder

- **Status:** Open, owner question: the path is in a pushed commit of a public repository.
- **Priority:** P2. A default that only works on one machine, and a personal path published in the repository.
- **Confidence:** Verified (read at the line below; present in `HEAD`)
- **Found:** 2026-12-07, at `c149f0d`

## What happens

`HarnessConfig::for_project` sets the default CodeBox folder to an absolute path under one user's home directory. On any other machine the default points nowhere, and the user name is part of the public source.

## Evidence

- `crates/codebox-rig-adapter/src/config.rs:341` sets `codebox_dir` to a `PathBuf::from` of an absolute path that begins with a user's home folder and ends in `Documents/GitHub/CodeBox`.
- `git show HEAD:crates/codebox-rig-adapter/src/config.rs` contains the same line, and `HEAD` is `origin/main`.
- More sites, measured 2026-12-07 at `475003e` with `git grep -n "/Users/" HEAD`, leaving out the made-up test paths `/Users/dev` and `/Users/x`: 11 lines in 8 files hold the same home folder. Besides `config.rs`, they are `crates/codebox-cli/src/main.rs` (two `--codebox-dir` defaults) and, under `eval-train/`, `run_eval.py`, `ab_compare_flash.py`, `host_arms.py`, `mine_sequencetree_corpus.py`, `tasks/corpus_manifest.json` and `docker/Dockerfile.sequencetree-base`. All were already in `origin/main` (`c149f0d`); the two local commits of 2026-12-07 add no new file with it.

## What would settle it

- The default comes from the environment or the installed-plugins registry (`codebox_runtime::flow::plugins::resolve_plugin_path("codebox", ...)` already finds the CodeBox plugin), with no personal path in source.
- Whether the published history is rewritten is the owner's decision.
