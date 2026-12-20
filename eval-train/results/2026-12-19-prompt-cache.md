# Prompt caching on every API route

December 19, 2026. Decision log entry `prompt-cache-20261219`. Session `claude 975cbfc4`. Zero model tokens: every request below went to a local server that recorded it and answered HTTP 400.

## Summary

The harness now asks each API provider to cache a session's prompts through Rig's provider-neutral options, and it no longer rewrites the early part of a request between calls in two places. Two earlier statements were wrong and are corrected here. Rig 0.47.2 already sent Anthropic's cache marker for models whose catalog entry lists the short retention, and already sent OpenAI a cache key. Both earlier statements came from reading code, with no request captured.

## What every provider needs for a cache hit

Every provider reuses only an exact prefix of the previous request, counted from the first token. A change near the start of a request makes everything after it a miss.

| Provider | What starts its cache | What Rig 0.47.2 sends for `cache: Short` | For `cache_key` |
|---|---|---|---|
| Anthropic | A `cache_control` marker | The top-level marker `{"type":"ephemeral"}` | Nothing |
| OpenAI | Automatic; routes by prefix hash, `prompt_cache_key` and load | Nothing from GPT-5.6 on (the default); `in_memory` before | `prompt_cache_key` |
| Gemini | Automatic from 4,096 tokens | Nothing | Nothing |
| `llama-server` | Automatic (`--cache-prompt`, on by default); a slot is chosen by prompt similarity | Nothing | Nothing |
| Command lines and the desktop bridge | Their own | Not called: the driver passes no options | Not called |

## What Rig sent before the change (measured)

Each request below was captured from a one-turn run of the real kernel with my change turned off:

- Claude Opus 5.5, Sonnet 5.5 and Sonnet 4.6: marker sent. Their catalog entries list the short retention, and Rig's request builder (`rig-ecs` `turn.rs`, `ModelSpec::default_options`) asks for it.
- Claude Haiku 5.5: no marker. Its catalog entry has no retention data. The same holds for any model the harness lists itself (`provide_api`).
- OpenAI GPT-6 Luna and GPT-5.5: `prompt_cache_key` was the agent's id, a new UUID in every app. Each prompt of an interactive session builds a new app, so the prompts of one session were sent under different keys.

## What changed

- **Cache request on every API route** (`crates/codebox-rig-adapter/src/kernel_cache.rs`). Every turn call asks for the short retention unless the model's catalog entry lists retentions without it (GPT-5.5 lists only the long one, so it keeps the provider default). Every agent of the session is keyed by a digest of the session id (`codebox-` and 32 hex digits). The session id itself is not sent, and a forked agent keeps its source's key. Command-line and bridge routes are left out.
- **Read references keep the earlier copy on every route** (`read_references.rs`). With duplicate-read removal on, API routes used to replace the earlier copy of a repeated read with a reference. That rewrote a message near the start of the request and broke the cache from there on. Command-line routes already kept the earlier copy. The replacement is computed per request after fitting, and nothing after it drops a message, so the reference always has its full read earlier in the same request.
- **Shared tool-text limit moves in steps** (`compaction.rs`, `settled_limit`). The local route shares one byte limit across all tool results. The exact limit fell with every new result, so every result already shortened was cut again on the next call. The limit now rests on a ladder of steps a factor of the square root of two apart. It is re-cut only when it reaches the next step, at the price of up to about 30% less text of a long result.
- **Unchanged:** compaction between prompts (`compact_messages_if_needed`). It masks old tool output only when the history crosses its threshold, then brings it down to 85% of the threshold. Masked output stays masked, so it already rewrites in rare batches.

## Evidence

| Check | Before | After |
|---|---|---|
| Anthropic marker, Haiku 5.5 / Opus 5.5 / Sonnet 4.6 | absent / sent / sent | sent / sent / sent |
| OpenAI key, GPT-6 Luna and GPT-5.5 | agent id, new each app | session digest, same across apps |
| OpenAI retention field | absent | absent (no refusal on GPT-5.5) |
| Gemini 3.8 Flash and local `coder` request | no cache fields | no cache fields, request sent |
| Calls that re-cut the first shortened tool result, 16-call history, 12,000-token budget | 13 of 13 | 5 of 13 (limits 2,896, 2,048, 1,448, 1,024, 724) |

Tests: `tests/prompt_cache.rs` (request bodies per provider), `kernel_cache` unit tests, `compaction::tests::the_shared_limit_rests_on_steps…`, `tests/duplicate_reads.rs` (now for command-line, OpenAI, Anthropic and Gemini routes). The workspace passed 427 of 427 tests on the Mac and the adapter crate passed 231 of 231 on the PC. The packaged Mac client was built from the committed tree plus only these changes. Its adapter tests passed 225 of 226 there; the one left out needs the repository's `scripts/` folder beside the build.

## What it does not show

- No hit rate or cost was measured on a live provider. Whether Haiku and unlisted Anthropic models now read cached input, and whether a session key raises OpenAI hits, is untested.
- A stable `id_slot` for `llama-server` was proposed earlier in this session and not built. The server already sends a request to the slot whose cached prompt matches best (`--slot-prompt-similarity`, default 0.10), and pinning one slot can queue requests behind a busy one. Prefix reuse on the local route is still unmeasured.
- The first call of a session still differs in layout from the later ones (option 1 of this session, not requested).

## Effect on stored evaluation records

- **Luna (codex-cli):** stored Luna runs use a command-line route. It gets no options, and its read references already kept the earlier copy, so the stored runs replay unchanged. The 286-run replay was not rerun to confirm this.
- **Anthropic and OpenAI APIs:** the marker and the key change caching and routing only, not what the model reads.
- **Local coder:** stored runs with shortened tool output, or with duplicate reads removed on an API route, no longer replay byte for byte.
