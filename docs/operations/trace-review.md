# Did the agent actually change the file?

Run these read-only commands on the machine that owns the session.

```sh
codebox-rig sessions list
codebox-rig sessions show "$ID" --json
codebox-rig sessions show "$ID" --full
git status --short
git diff --stat
git diff --cached --stat
```

Use an explicit recorded session ID. Full output is available only if it was captured. A trace saved with `--trace-out` may instead be at the supplied path. Inspect sensitive transcripts locally.

1. Find the request and effective policy. Was the tool offered? If the user moved directories, check the resolved file path.
2. Pair the operation with its observation by step and call ID. A denial, missing path or malformed request requires a different diagnosis from a successful write.
3. Compare the resulting file with the starter. A later edit might have reverted a successful earlier operation. Check untracked files separately.
4. Locate the check command after the **last** edit. Verify its exit and the file version it checked. Inspect stop findings and the final reply.

A turn trace can explain an attempt. Independent grading also requires the submitted files and verifier receipts.

[Trace format](traces.md), [Grading](grading.md), [Operations](README.md)
