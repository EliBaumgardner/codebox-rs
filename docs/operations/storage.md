# Find a missing run or session

First decide whether you need a local transcript, an archived trial or an isolated evaluator record. They have different storage owners.

| Material | Where to look |
|---|---|
| Active session | `~/.local/share/codebox-rig/active/` or the configured session root |
| Finished session | Dropbox under `codebox-rig/sessions/` or the bounded local `archive/` fallback |
| Mac evaluation outputs | `eval-train/artifacts/` and dated archives under `codebox-rig/eval-artifacts/` |
| Training exports | `eval-train/trials/` and `codebox-rig/training/` in Dropbox |
| Isolated evidence | The evaluator's frozen run directory, accessed by its authorized operator |

[The storage script](../../scripts/sync-dropbox-storage.sh) can empty local output directories after packing them. Check `CODEBOX_DROPBOX_DIR` and the normal Dropbox locations before assuming a result was lost. List a trusted archive using `tar -tzf "$ARCHIVE"`. Restore into an empty scratch directory and verify identities before relying on the contents.

Keep held-out work and credentials outside the developer checkout. A copied transcript alone cannot resume an experiment. Inspect [reservations](../../eval-train/current/journal.md) before interpreting a gap.

[Session recovery](session-recovery.md), [Operations](README.md)
