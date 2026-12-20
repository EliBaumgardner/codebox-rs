# When is a reply delivered?

A model can finish generating before the harness finishes checking. Three sources can affect the answer.

- [Stop checks](../../crates/codebox-rig-adapter/src/checks.rs) examine changed C++ lines, enabled unit checks and file citations. A changed-line scan cannot establish the behavior of a whole project.
- [ResponsePlugin](../../crates/codebox-rig-adapter/src/kernel_response.rs) checks an empty reply and, when configured, asks the response tree about the request, actions and answer.
- [The project flow](flows.md) can require another step or give the operator a report.

[send_back](../../crates/codebox-rig-adapter/src/kernel_hold.rs) gathers feedback after ending checks settle. The shared limit is two stop holds. A final-answer-only state or exhausted allowance can leave findings attached to the answer.

A corrected answer replaces a held draft. If a flow permits an empty follow-up, the last held reply can stand. Check `response_outcome` and `stop_findings` even when there is text. Missing required edits or unresolved public checks can yield `needsYou`.

[Response tests](../../crates/codebox-rig-adapter/tests/kernel_response.rs), [Independent grading](grading.md), [Map](README.md)
