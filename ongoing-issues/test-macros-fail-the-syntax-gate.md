# Catch2 test macros fail the syntax gate on valid test files

**Status** Open

**Priority** P2

**Confidence** High: measured on SequenceTree's tree, the cause read in one file

**Found** 2026-12-18, codebox-rs working tree on `e5e44bf`, SequenceTree `0eea744`

## What happens

`NativeCxxBackend`'s syntax gate ([native_cxx.rs](../crates/codebox-cxx/src/native_cxx.rs), `parse_files_parallel`) rejects 73 of SequenceTree's files under `Tests/`, a gated folder by default (`gated_roots`). These files compile. A Catch2 test opens with a macro call followed by a block (`TEST_CASE("the peeked target is the node the walk enters next", "[traversal]") {`, `Tests/Unit/Traversal/PeekTests.cpp:7`). Read without the macro's definition, that is a call at file scope followed by a block, which is a parse error. When an agent edits a test file, the gate reports `[SYNTAX] tree-sitter-cpp parse error` for code that is valid, and a full gate run on SequenceTree always fails.

## Evidence

- `codebox-rig gates --backend native-cxx` in SequenceTree: 73 `[SYNTAX]` files, all under `Tests/`, with the installed client and with the working tree of 2026-12-18 alike.
- `blank_attribute_macros` (the fix in [macro-attributes-block-native-syntax.md](macro-attributes-block-native-syntax.md)) does not cover this case. Blanking `TEST_CASE(...)` leaves a block at file scope, which is still an error. Catch2's `SECTION("...") {` inside a test body is valid once blanked.

## What would settle it

Read a macro call with arguments that opens a block at file scope as a function's head (`void _()` padded to the same length), and blank one inside a function body. Then require that SequenceTree's 73 files pass and that a real error inside a `TEST_CASE` body still fails, with controls like those of `attribute_macros_the_check_cannot_expand_do_not_fail_valid_syntax`.
