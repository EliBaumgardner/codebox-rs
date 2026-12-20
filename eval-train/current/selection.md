# Selecting cases without leaking outcomes

An eligible case is one where the change could have acted given the history available at that point. A protected success or a negative control can be mandatory even if the change should never activate there.

[case_manifest](../../eval-train/rrsi/case_selection.py) checks distinct assignment keys, lineage separation, exposure and regression-only restrictions. It records inclusion reasons and source digests. Identify all related templates and commits before splitting. Missing lineage information cannot be recovered by scoring.

**Example.** A task asks for routing logic. An edit changes a header and the first check fails to link. A prompt search can miss the case. The relevant facts are the edit, its artifact version, the command result and whether another request was possible.

The event parser recognizes a narrower command form than the runtime situation trigger. Inspect unexpected mismatches and missing events independently. Candidate outcomes cannot decide eligibility.

The optional rankers include stratified ordering, SQLite FTS5 BM25 and supplied semantic ranks with fusion. `compare` preserves unknown labels and flags missing obligations. Keep the exhaustive review when coverage is uncertain.

[Selection evidence](../../docs/evidence/luna.md), [Objective intake](objectives.md), [Replay](reach.md)
