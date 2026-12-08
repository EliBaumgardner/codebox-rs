# Removed-definition check counts calls to other classes' methods of the same name

- **Status:** Open. Not an owner decision: the migration plan already settles the approach. `TreeJev/.claude/context/RustMigration/rust-integration-analysis.md:43` gives the native backend "a persistent async JSON-RPC `clangd` LSP client", and `:101` gates the cutover "on 100% behavioral parity with `CodeBox/refactor/tests` and `bin/tests`".
- **Priority:** P2. A correct edit that removes `A::run` is sent back when any `B::run` is still called. The edit is retried, not blocked, so the model can work around it, but it is told something false.
- **Confidence:** Verified (code read; reproduced on a minimal input)
- **Found:** 2026-12-07, in code written on 2026-12-07 (the syntax-tree version of the check)

## What happens

When an edit removes a function definition, the check looks up remaining callers by the function's last name only. Any call whose callee ends in that name counts, whatever class it belongs to. The virtual-method exemption has the same limitation: it looks for `virtual`/`override` among declarations of the bare name.

## Evidence

- `crates/codebox-rig-adapter/src/checks.rs:434-435` (`orphaned_caller_verdict`; was in `agent_loop.rs`) quote: `let bare = symbol.rsplit("::").next().unwrap_or(symbol);` / `let callers = backend.call_sites(bare, Some((rel, post)));`
- `crates/codebox-rig-adapter/src/checks.rs:439` quote: `let is_virtual = backend.declarations_of(bare).iter().any(|d| {`
- `crates/codebox-cxx/src/native_cxx.rs:325` quote: `&& callee_last_name(callee, source) == Some(bare_name)`
- Verdict: `crates/codebox-guardrails/src/lib.rs:271-274` quote: `return GuardVerdict::RetryWithFeedback {` ... `"Removing non-virtual `{}` leaves {} remaining caller(s) across [{}]. Use `refactor_decap` to inline safely.",`
- **Reproduced:** a scratch crate called `find_call_sites_in_source` on this file, with `"run"`:

  ```
  struct A { void run(); };
  struct B { void run(); };
  void A::run() {}
  void B::run() {}
  void use(B& b) {
      b.run();
  }
  ```

  It returned `x.cpp:6 b.run();`, so removing `A::run` would report one remaining caller that calls `B::run`.

## What would settle it

Resolving which class a call belongs to needs type information the syntax tree does not have. Two options: narrow the match where the syntax tree shows the owner (`A::run(...)`, `this->run()` inside `A`), or ask `clangd` for references (a `ClangdClient` exists but is not wired, see `public-items-used-only-in-tests.md`). Either one is checked by rerunning the input above.
