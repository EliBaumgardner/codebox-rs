# Using guarded rebuild

December 18, 2026. This opt-in development route produces a patch for a flat C++20 component. It keeps the original project intact. See the [results and limits](../results/2026-12-18-guarded-rebuild.md). The signed release, model default, automatic parent selection and live search authority are unchanged.

## Run on a new component

Use the Mac operator in the recovery copy of this version of `eval-train/`. The matching evaluation code is installed in `/home/evaluator/runs/rebuild.emkf0taf/operator` on the PC. The tested workspace is `/home/evaluator/runs/rebuild.emkf0taf/example`. The owner of the workspace must authorize its public files for the configured model. No private grading files belong there.

Place a `request.json` beside a `workspace/` directory containing the public headers, sources, `example.cpp` and a fixed `check.sh` which prints `example completed` on success. Select an approved, hash-pinned development binary. The following paths are evaluator-account paths. The historical example binary is distinct from the desktop launcher.

```json
{
  "request": "Preserve the public API. Apply all asset renames atomically, including swaps.",
  "editable": ["unit.hpp"],
  "binary": {
    "binary": "/home/evaluator/runs/luna-paired.bNyMYdB6/codebox-rig",
    "sha256": "a172ea0857f5c483b3fefe53c654033d479ed03fd026117be371d24f63be8271"
  },
  "examples": []
}
```

Each optional example contains a public C++ translation unit in `source` and an ordered array of expectations in `failures`. Exit 0 indicates a pass. Exit 40 plus the zero-based index identifies a failed expectation. Use only trusted, qualified examples. Never provide private assertions or a solution. There is no general repository discovery or arbitrary build-system support in this adapter.

For the prepared example, use a fresh directory. This sequence replays existing drafts without inference.

```sh
D=/home/evaluator/runs/rebuild.emkf0taf
OUT="$D/rename-replay-02"
LOCK=$(python3 -B drive_rebuild.py "$D/operator" "$D/example/request.json" "$OUT")
python3 -B drive_rebuild.py "$D/operator" "$D/example/request.json" "$OUT" --lock "$LOCK" --replay "$D/additional/work/rename/rebuild"
```

For a new authorized development repair, preview that workspace and a fresh output path. Omitting `--replay` on the locked call uses up to two new source proposals via the existing CLI. The digest binds the spec, workspace, image, binary, code and host. A reused output, changed input or unknown charge stops the workflow. A raw-token ceiling is checked between calls. It cannot prevent an in-flight overshoot. A clean input returns `already passes` with no model call. `patch ready` produces `repair.patch` after native execution and repeat public checks. `retain` means no replacement met those requirements. Inspect `result.json` and the ordered attempts. A public pass alone conveys no release or independent correctness claim.

## What changed inside the harness

- `luna/cli_host.py` distinguishes workspace-free typed proposals from state-aware repair calls. The ordinary proposer keeps its schema and read-only mode even when the operator selected recheck. A separate explicit source-draft flag uses concise implementation instructions and disables extraneous tools.
- `guarded_rebuild.py` validates the generated file set, requests the existing allowed tools once if necessary, and constructs native read, write and public check operations. It never executes a model-specified shell command. The generated change description and worker receipt are distinct from a model independently reviewing its result. Production and independent scoring still require normal gates.
- `rebuild_variants.py` can propose a bounded change even when two individual drafts fail. It can normalize a simple closing namespace label or transfer a witnessed direct member invocation to a shared-owner snapshot. These textual patterns only suggest edits. The implementation requires multiple public tests for the latter and rechecks all guards. They are not a general C++ proof.
- `repair_workspace.py` controls the isolated process and patch output. `drive_rebuild.py` drives the SSH relay. The local evaluation entry point is `python3 run_eval.py rrsi rebuild --help`.

## Replaying the research

The original [plan](guarded-rebuild.md) and [six additional tasks](rebuild-components.md) cover different questions. On a new archive run use `freeze`, `collect`, `combine`, `score`, then `verify-combined`. Freeze choices before independent grading. Each operator requires the relevant manifest digest. Cache reuse must match the source request, CLI identity and receipt. Count its charge. Use the frozen version for historical results. The first unbounded loader grade was interrupted, so [bounded_regrade.py](../bounded_regrade.py) applied the existing 60-second executable deadline to the locked choices under the original frozen controller. It requires an unused output directory. That limit is now built into the development scoring path.

The frozen submissions and logs live under `/home/evaluator/runs/rebuild.emkf0taf`. The [summary](../results/guarded-study/bounded/results.json), [component comparison](../results/guarded-study/additional/result.json), [exports](../results/guarded-study/exports/index.json) and public diffs are mirrored to the Mac. Treat the phase scores as a counterfactual development replay with shared repairs, never as independent adaptive generations. The `rebuild` operator has no live-search or installation command.
