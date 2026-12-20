# What triggers a situation message?

[The kernel classifier](../../crates/codebox-rig-adapter/src/kernel_situation.rs) looks at answered tool calls. A message goes into the outgoing request when its situation differs from the state before the last assistant reply.

| Profile key after `when.` | State inferred from history |
|---|---|
| `tools_no_edit` | Answered tools, no answered edit or write |
| `edit_unchecked` | Latest edit or write has no subsequent public check |
| `edit_public_fail` | Latest matching shell check failed |
| `edit_public_pass_finding` | Check passed with a post-edit finding |
| `edit_public_pass_clean` | Check passed without a finding |

An answered edit is insufficient evidence that bytes changed. The classifier looks for `check.sh` in shell arguments. A printed nonzero `exit=` can override an apparent exit-code-zero result. Verify the command, content and actual workspace separately.

[The proposal checker](../../eval-train/rrsi/rules.py) rejects malformed fields, blocked terms and repeated mechanisms. The kernel only inserts the message. It does not perform the requested repair.

[Proposal tests](../../eval-train/tests/test_rrsi_rules.py), [Replay](reach.md), [Evaluation index](README.md)
