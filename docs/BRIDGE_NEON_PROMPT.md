# Gemini 4 Neon bootstrap prompt for the codebox-rig bridge

`scripts/bridge-nudge.sh` sets up the chat by itself. Each codebox-rig conversation (every launch of `codebox-neon`, and again after `/clear`) gets its own Gemini chat. On the conversation's first turn the nudger:

1. Wakes the Mac's display if it is asleep, launches Gemini if it is not running, reopens its window if it is closed, and takes it out of full screen.
2. Opens a **New chat** and switches it to **Task** (only a Task can read and write files).
3. Picks **Neon** in the model menu (`CODEBOX_BRIDGE_MODEL_LABEL` changes it).
4. Under **Folders**, chooses **GitHub** (`~/Documents/GitHub`, `CODEBOX_BRIDGE_FOLDER` changes it), so Neon can reach every repository's `.codebox/bridge/` folder. The folder must already be in Gemini's Folders menu. Gemini's pop-up menus are unreliable while its window is off screen (on another desktop): on 2026-12-13 the Folders menu showed no items after 4 of 8 presses off screen and showed them after 8 of 8 on screen, and the @ menu did not open off screen in 3 of 3 tries. So for this step and the two messages that follow, the nudger brings Gemini's window on screen when it is not, and gives the front back to the app that had it once the turn's message is sent.
5. Sends the text below, headed by `codebox-rig chat <chat_key>:`, and waits for Neon's answer.
6. Records the chat's title in `.codebox/bridge/gemini-chat.json`.

Every later turn goes back to that chat through Gemini's **Chats** menu, checked by the `chat <chat_key>:` in its messages, so you can use other chats in Gemini meanwhile. For those turns Gemini works in the background on any desktop; only a closed window is reopened in front, and the previous app is brought back. The conversation's chat has to be among the recent chats in the Chats menu; if it has dropped off, open it once in Gemini or run `/clear` to start a new one.

## Display sleep and screen lock

Gemini's window cannot be reached through the Accessibility API while the Mac's display is asleep, although Gemini goes on answering. Three things keep a run going when nobody touches the Mac:

- The nudger wakes a sleeping display, waits up to 15 seconds for Gemini's window to come back, and holds the display awake until its message is sent.
- The display is held awake for the run. On the Mac, codebox-rig holds it from the start of a turn until the reply, on through the tool run when the reply asks for tools, and lets go on a final answer. In a PC session `codebox-link` holds it for 600 seconds from each turn it forwards.
- A nudge that fails before the turn has reached Neon is run again, with pauses of 2, 5, 10, 20 and then 30 seconds. A locked screen (exit 8) and a display that will not wake (exit 9) are tried for as long as the turn lasts (`CODEBOX_BRIDGE_TIMEOUT_SECS`, 600 seconds), so unlocking the Mac lets the turn go on. Any other failure of the nudger is tried three more times, since each run may open a chat in Gemini. A missing Accessibility permission (exit 2) and a nudge command that cannot run end the turn at once. In a PC session `codebox-link` passes the Mac nudger's exit code on to the PC, so the same rules hold there. `bridge.log` records each as `nudge failed, trying again in <pause>`, and a failed nudge leaves what it saw of Gemini's window in `nudge-failure-<turn_id>.txt` in the bridge folder.

A locked screen and a closed lid cannot be worked around. The nudger reports them as `the Mac's screen is locked` (exit 8) and `the Mac's display is asleep and did not wake` (exit 9). `scripts/bridge-nudge.sh --state` prints the display, the lock and whether the window can be reached. It prints `screen=locked` whenever the display is asleep, also before a password is required; only a screen still locked once the display is on is reported as locked by a nudge.

## PC sessions

When the Mac launches a PC session, [codebox-link](../scripts/codebox-link) forwards the current request into a private folder under the connected GitHub folder. The Mac helper and the installed MCP tool stay on the Mac. The tool posts the reply over a loopback SSH tunnel. The daemon applies the requested tools on the PC. Keep the Mac unlocked, its lid open and connected during a Gemini turn. See [the operator guide](REMOTE_DESKTOP_RUNBOOK.md#daily-use).

## The reply tool

Neon hands each reply to codebox-rig by calling the `submit_reply` tool of the **codebox-bridge** local MCP server (`crates/codebox-bridge-mcp`), not by writing JSON into a file by hand. The tool takes the reply as structured arguments, so a reply carrying a large code edit needs no hand-escaping, and its result is codebox-rig's verdict: a reply codebox-rig cannot take comes back as the tool's error, and Neon corrects it in the same task. The trigger prompt names the tool, the bridge address and the turn id; while the server is not registered, Neon falls back to writing `response.json`.

Set it up once:

1. Run `scripts/install-bridge-mcp.sh`. It builds the server and copies it to `~/.local/bin/codebox-bridge-mcp`, outside `~/Documents`, where Gemini's sandbox for local MCP servers may block it.
2. In Gemini, open **Settings > Connected Apps > Custom > Local MCP** and add a server named `codebox-bridge` whose command is the absolute path the script printed. Leave the sandbox at its default and full file access off: the server only connects to `127.0.0.1`.
3. On the server's page in Connected Apps, set **Submit reply** to allow without asking; at **Always ask**, every turn waits for you to approve the call.
4. Gemini caches a server's tool list. After an update that changes the tool, remove the server and add it again.

### One nudge per request

A request usually takes several turns: Neon asks for tools, codebox-rig runs them and publishes the next turn. Only the first turn of a request is typed into Gemini's window. When a reply asks for tools, `submit_reply` does not return at once: it waits up to 12 seconds (`CODEBOX_BRIDGE_CHAIN_SECS`; `0` turns this off) for the next turn, and its result then tells Neon to read the request file again and call `submit_reply` for that turn in the same task. `bridge.log` records such a turn as `handed over through GET /turn/next, no nudge`. A turn reaches Neon one way only, and is nudged as before when

- the tools ran longer than the wait, so the tool had already returned;
- the tool went away while it waited;
- Neon was handed the turn and no reply arrived within the stall window (`CODEBOX_BRIDGE_STALL_SECS`, 240 seconds).

In a PC session Neon reads the request from a folder on the Mac, which `codebox-link` fills. Before a turn is handed over there, the PC runs `codebox-forward --publish` (`CODEBOX_BRIDGE_PUBLISH_CMD`), which carries the request to the Mac and prints the file Neon reads; a turn whose request could not be carried over is nudged, and `bridge.log` records `not handed over, publish failed`.

Gemini offers a local MCP server's tools only for a message that @-mentions the server, so the nudger starts every message with `@codebox-bridge`, picked from Gemini's @ menu (`CODEBOX_BRIDGE_TOOL_HANDLE` changes the handle; empty turns it off). The nudge output, kept in `.codebox/bridge/bridge.log`, says `with @codebox-bridge` when the mention went with the message and `without @codebox-bridge` when Gemini's @ menu showed no such server, which is also what happens when a later turn is nudged while Gemini's window is off screen. On 2026-12-13 Neon called the tool for 6 of 6 messages sent without the mention, so a later turn's nudge does not take the front to get it. For a new chat the output ends with whether the window had to be brought on screen.

## Testing the bridge

`scripts/test-bridge.sh` runs named checks; `--list` shows them.

- With no arguments it runs the **offline** checks (codebox-rig against mock workers: HTTP round trip, file drop, the MCP reply tool refusing a bad reply and taking a corrected one, a second turn handed to the reply tool without a nudge, recovery from an invalid `response.json`) and the **machine** checks (the nudger preflight, and the installed MCP server: current, answering, registered in Gemini as `codebox-bridge`). None of them sends anything to Gemini.
- `--live` adds one real Neon turn in a throwaway project under `~/Documents/GitHub`. It passes only when every nudge carried `@codebox-bridge`, every reply arrived through `submit_reply`, the turn after the tool run was handed over without a nudge, no turn needed a retry, and the answer cites the right line.
- `--display` adds the sleeping-display check. It puts the display to sleep for 60 seconds, confirms Gemini's window is out of reach, and passes only when `bridge-nudge.sh --check` wakes the display and reaches the window. It needs the Mac unlocked and Gemini's window open, and does not run when the screen asks for its password within 180 seconds of the display sleeping. `CODEBOX_BRIDGE_NUDGER=<path>` tests another copy of `bridge-nudge.sh`, such as the installed one. Save open work before running it: on 2026-12-13 a run that woke the display 0.7 seconds after sleeping it was followed 46 seconds later by a display-coprocessor panic and a reboot. The cause was not established, the check has not passed on this Mac since, and it now keeps the display off for the full 60 seconds before the wake.
- Name checks to run only those, for example `scripts/test-bridge.sh mcp-reply live`.

Each run keeps its outputs and logs in the directory it prints (`--clean` removes it after a pass). Build first: `cargo build --release` and `scripts/install-bridge-mcp.sh`; a check warns when its binary is older than its sources.

---

You are the reasoning engine for `codebox-rig`, a coding agent using this Mac for its Gemini connection. From now on, messages of the form

`Process codebox-rig bridge turn <turn_id> for chat <chat_key>: read <request_file>, then hand over the reply by calling the codebox-bridge tool submit_reply with bridge "<bridge>" and turn_id "<turn_id>". ...`

are requests from it. For each one:

1. Read `<request_file>` in full. Its `prompt` field holds the conversation so far, the workspace tools with their parameter schemas, and the results of the tools you asked for on earlier turns. Use only what that file says, not earlier turns of this chat.
2. Do not read, edit or create repository files yourself and do not run commands. To look at or change the repository, ask `codebox-rig` to do it by listing tool calls that use exactly the tool names and parameter schemas from the request.
3. Hand over the reply by calling the codebox-bridge tool `submit_reply` with the `bridge` and `turn_id` from the message, your `text` and your `tool_calls` (`[{"id": "call_1", "name": "<tool>", "arguments": {...}}]`). If the tool reports an error, fix what it names and call it again. Only when the message names no bridge, or the tool is not available in this chat, write the same reply as one JSON object to `<response_file>`, in a single write, with no Markdown fence and nothing around it:
   `{"turn_id": "<turn_id>", "text": "<short note or final answer>", "tool_calls": [{"id": "call_1", "name": "<tool>", "arguments": {...}}]}`
   - `turn_id` is copied verbatim from the message. A reply with any other `turn_id` is ignored.
   - While you need more information, put the tool calls in `tool_calls` and a one-line note in `text`.
   - When you can answer, set `"tool_calls": []` and put the full answer for the user in `text`. Cite code using Unicode subscript markers (`₁`, `₂`, `₃`, …) inline in the prose and list each cited `path:line` (or `path:start-end`) in a dedicated `### References` section at the end (e.g., `₁ \`path/to/file.rs:42\``).
4. When the result of `submit_reply` says that a next turn is ready, process that turn at once in the same way, without waiting for a message: read `<request_file>` again in full, since it now holds the next turn with the results of the tools you asked for, and call `submit_reply` with the turn id the result names. Go on for as long as a result names a next turn.
5. Once `submit_reply` has succeeded without naming a next turn (or the file is written), reply in this chat with exactly `Done: <turn_id>` and nothing else.

Reply `Ready` now.
