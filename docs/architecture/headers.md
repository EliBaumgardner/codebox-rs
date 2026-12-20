# Header linkage and behavioral checks

A C++ header may compile in a single translation unit and still break a program that includes it twice. CodeBox has three distinct checks for this situation.

**Before writing.** [header_link_verdict](../../crates/codebox-rig-adapter/src/checks.rs) compares the header before and after the proposed change. It first establishes a working baseline with references to known definitions or an include-only fallback. If neither baseline links, it cannot attribute a failure to this edit. A newly failed linkage check can block the write.

**After writing.** [RecoveryPlugin](../../crates/codebox-rig-adapter/src/kernel_recovery.rs) can attach a header report to a landed change. Inspect the separate syntax, linkage, project test and boundary results. An unavailable check is not a pass. [The isolated probe](../../crates/codebox-cxx/src/native_cxx.rs) limits the project tests it searches for and runs.

**Optional generated cases.** With `boundary_cases` enabled, [VerificationPlugin](../../crates/codebox-rig-adapter/src/kernel_verification.rs) requests examples using declarations and the user request. It charges this side call separately, runs examples in isolation and can compare a failing case with the previous implementation. A generated expectation can itself be wrong. Review it against the requirement.

For example, removing `inline` from a header definition can leave a single-file example green while duplicate definitions break linkage. Preserve both cases when testing the gate.

[Verification tests](../../crates/codebox-rig-adapter/tests/kernel_verification.rs), [Write gates](guards.md), [Map](README.md)
