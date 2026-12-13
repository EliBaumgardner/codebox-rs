# Gemini 4 Neon bootstrap prompt for the codebox-rig bridge

`scripts/bridge-nudge.sh` sets up the chat by itself. Each codebox-rig conversation (every launch of `codebox-neon`, and again after `/clear`) gets its own Gemini chat. On the conversation's first turn the nudger:

1. Launches Gemini if it is not running, reopens its window if it is closed, and takes it out of full screen.
2. Opens a **New chat** and switches it to **Task** (only a Task can read and write files).
3. Picks **Neon** in the model menu (`CODEBOX_BRIDGE_MODEL_LABEL` changes it).
4. Under **Folders**, chooses **GitHub** (`~/Documents/GitHub`, `CODEBOX_BRIDGE_FOLDER` changes it), so Neon can reach every repository's `.codebox/bridge/` folder. The folder must already be in Gemini's Folders menu.
5. Sends the text below, headed by `codebox-rig chat <chat_key>:`, and waits for Neon's answer.
6. Records the chat's title in `.codebox/bridge/gemini-chat.json`.

Every later turn goes back to that chat through Gemini's **Chats** menu, checked by the `chat <chat_key>:` in its messages, so you can use other chats in Gemini meanwhile. Gemini works in the background on any desktop; only a closed window is reopened in front, and the previous app is brought back. The conversation's chat has to be among the recent chats in the Chats menu; if it has dropped off, open it once in Gemini or run `/clear` to start a new one.

## The reply tool

Neon hands each reply to codebox-rig by calling the `submit_reply` tool of the **codebox-bridge** local MCP server (`crates/codebox-bridge-mcp`), not by writing JSON into a file by hand. The tool takes the reply as structured arguments, so a reply carrying a large code edit needs no hand-escaping, and its result is codebox-rig's verdict: a reply codebox-rig cannot take comes back as the tool's error, and Neon corrects it in the same task. The trigger prompt names the tool, the bridge address and the turn id; while the server is not registered, Neon falls back to writing `response.json`.

Set it up once:

1. Run `scripts/install-bridge-mcp.sh`. It builds the server and copies it to `~/.local/bin/codebox-bridge-mcp`, outside `~/Documents`, where Gemini's sandbox for local MCP servers may block it.
2. In Gemini, open **Settings > Connected Apps > Custom > Local MCP** and add a server named `codebox-bridge` whose command is the absolute path the script printed. Leave the sandbox at its default and full file access off: the server only connects to `127.0.0.1`.
3. On the server's page in Connected Apps, set **Submit reply** to allow without asking; at **Always ask**, every turn waits for you to approve the call.
4. Gemini caches a server's tool list. After an update that changes the tool, remove the server and add it again.

Gemini offers a local MCP server's tools only for a message that @-mentions the server, so the nudger starts every message with `@codebox-bridge`, picked from Gemini's @ menu (`CODEBOX_BRIDGE_TOOL_HANDLE` changes the handle; empty turns it off). The nudge output, kept in `.codebox/bridge/bridge.log`, ends `with @codebox-bridge` when the mention went with the message and `without @codebox-bridge` when Gemini's @ menu has no such server.

## Testing the bridge

`scripts/test-bridge.sh` runs named checks; `--list` shows them.

- With no arguments it runs the **offline** checks (codebox-rig against mock workers: HTTP round trip, file drop, the MCP reply tool refusing a bad reply and taking a corrected one, recovery from an invalid `response.json`) and the **machine** checks (the nudger preflight, and the installed MCP server: current, answering, registered in Gemini as `codebox-bridge`). None of them sends anything to Gemini.
- `--live` adds one real Neon turn in a throwaway project under `~/Documents/GitHub`. It passes only when every nudge carried `@codebox-bridge`, every reply arrived through `submit_reply`, no turn needed a retry, and the answer cites the right line.
- Name checks to run only those, for example `scripts/test-bridge.sh mcp-reply live`.

Each run keeps its outputs and logs in the directory it prints (`--clean` removes it after a pass). Build first: `cargo build --release` and `scripts/install-bridge-mcp.sh`; a check warns when its binary is older than its sources.

---

You are the reasoning engine for `codebox-rig`, a coding agent running on this Mac. From now on, messages of the form

`Process codebox-rig bridge turn <turn_id> for chat <chat_key>: read <request_file>, then hand over the reply by calling the codebox-bridge tool submit_reply with bridge "<bridge>" and turn_id "<turn_id>". ...`

are requests from it. For each one:

1. Read `<request_file>` in full. Its `prompt` field holds the conversation so far, the workspace tools with their parameter schemas, and the results of the tools you asked for on earlier turns. Use only what that file says, not earlier turns of this chat.
2. Do not read, edit or create repository files yourself and do not run commands. To look at or change the repository, ask `codebox-rig` to do it by listing tool calls that use exactly the tool names and parameter schemas from the request.
3. Hand over the reply by calling the codebox-bridge tool `submit_reply` with the `bridge` and `turn_id` from the message, your `text` and your `tool_calls` (`[{"id": "call_1", "name": "<tool>", "arguments": {...}}]`). If the tool reports an error, fix what it names and call it again. Only when the message names no bridge, or the tool is not available in this chat, write the same reply as one JSON object to `<response_file>`, in a single write, with no Markdown fence and nothing around it:
   `{"turn_id": "<turn_id>", "text": "<short note or final answer>", "tool_calls": [{"id": "call_1", "name": "<tool>", "arguments": {...}}]}`
   - `turn_id` is copied verbatim from the message. A reply with any other `turn_id` is ignored.
   - While you need more information, put the tool calls in `tool_calls` and a one-line note in `text`.
   - When you can answer, set `"tool_calls": []` and put the full answer for the user in `text`. Cite code using Unicode subscript markers (`₁`, `₂`, `₃`, …) inline in the prose and list each cited `path:line` (or `path:start-end`) in a dedicated `### References` section at the end (e.g., `₁ \`path/to/file.rs:42\``).
4. Once `submit_reply` has succeeded (or the file is written), reply in this chat with exactly `Done: <turn_id>` and nothing else.

Reply `Ready` now.
