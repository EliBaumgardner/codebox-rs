# Valid attribute macros block the native C++ syntax check

**Status** Fixed in the working tree on 2026-12-18 and checked on the canary cases; waiting for the promotion procedure's canary run on the evaluator account, which the evaluation guides link here

**Priority** P2

**Confidence** High for this header and the cause of the remaining rejection.

**Found** 2026-12-16 at 9951f1ea5fc927ad8cb01735fd39805d41fa7ad6 with local changes.

## What happens

The syntax gate rejects the unexpanded Luau Compiler.h even with explicit default arguments. A valid file can be returned for needless edits. The empty-default fix alone cannot correct the attribute macros.

## Evidence

- SequenceTree e637b7e, Luau 5d0e79e61d11ac01888802afabf2476d4e18a0f4, Compiler/include/Luau/Compiler.h line 89 uses LUAU_NORETURN and LUAU_PRINTF_ATTR. See [the pinned input and variants](../eval-train/promotion/cases.py).
- The original and candidate binaries both reject the raw header and the variant with explicit defaults. With just the attributes expanded by agreement of both preprocessors, the original fails and the candidate passes. With both changes both pass. GCC and Clang accept all four C++20 variants.
- Reproduce with the [promotion procedure](../eval-train/guide/promotion.md). Inspect the syntax verdict from `gates --backend native-cxx`, separately from readability. See [parse_files_parallel and syntax_ok](../crates/codebox-cxx/src/native_cxx.rs#L141) and the evaluator run `promotions/runs/empty-default.mNJnxxx9/matrix/canary-result.json`.

## What would settle it

Require correct raw syntax results on this dependency, unrelated attribute macros and clean controls. Prove a malformed declaration and an independent nearby syntax error still fail. Never blanket-ignore parser errors at macro sites. Keep the original failed replay in the record.

## Fixed in the working tree (2026-12-18)

`parse_files_parallel` in [native_cxx.rs](../crates/codebox-cxx/src/native_cxx.rs) parses a file as before. Only when that parse has errors does `blank_attribute_macros` replace with spaces each all-caps macro use that stands where an attribute goes: opening a declaration (at a line's start or after a specifier such as `static`, followed by a word), or following a parameter list (after `)` or `) const`, followed by `;`, `{`, `=`, `,`, `->`, a qualifier or another such macro). The file passes only when the whole blanked file parses. Errors at macro sites are not ignored: a macro anywhere else is left, and any other error still fails the file.

- Test `attribute_macros_the_check_cannot_expand_do_not_fail_valid_syntax`: line 89 of Compiler.h and other libraries' macros pass; an error after the header, a malformed declaration, a stray macro after a constant and an error near a trailing macro fail. Without the blanking the test fails.
- The cases of `eval-train/promotion/cases.py` `canary`, built from SequenceTree's Compiler.h (sha256 `9a5f8b17...`, the digest the case pins) and run through `codebox-rig gates --backend native-cxx`, one folder each. All ten matched their expected verdict. The installed client of 2026-12-18 rejected `luau`, `macro_only`, `expanded` and `explicit_expanded`. The historical `save_switch` cases were not run: their input is in the evaluator account.
- SequenceTree's gated folders: the same 73 files were rejected before and after, none newly passed. Those 73 are a separate problem ([test-macros-fail-the-syntax-gate.md](test-macros-fail-the-syntax-gate.md)).

What is left: run the promotion canary on the evaluator account, then delete this file and update the two links in `eval-train/guide/promotion.md` and `eval-train/guide/decisions.md`. The original failed replay stays in `promotions/runs/empty-default.mNJnxxx9/matrix/canary-result.json`.
