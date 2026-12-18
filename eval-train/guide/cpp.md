# C++ and toolchain judgment

Choose language features by their consequences for the system.

**Ownership and concurrency.** In Kit-Cat, publishing a pointer and keeping its target alive are separate obligations. Explain which thread can release the last owner, how a block ends on early return and why `BlockScope` disallows copying. Compare alternatives against those constraints.

**Audio and music plugins.** Reason in samples, blocks and host events. Kit-Cat's `Tests/Integration/LiveMatchingTests.cpp` checks when the first grain sounds relative to input onset. SequenceTree's `Tests/Realtime/ProcessBlockRealtimeTests.cpp` exercises loop re-entry. Correct output and meeting callback deadlines are separate concerns.

**Clang and LLVM.** Diagnose a build in its real target configuration. Check the [compilation database](https://clang.llvm.org/docs/JSONCompilationDatabase.html) before trusting a symbol lookup. Distinguish language errors, link failures and runtime defects. Use [RealtimeSanitizer](https://clang.llvm.org/docs/RealtimeSanitizer.html) to investigate unsafe calls on exercised paths. Inspect LLVM IR or [generated machine code](https://llvm.org/docs/CommandGuide/llvm-objdump.html) when the question concerns compiler behavior.

[Engineering goals](engineering-work.md)
