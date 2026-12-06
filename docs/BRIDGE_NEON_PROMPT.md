# Gemini 4 Neon bootstrap prompt for the codebox-rig bridge

`scripts/bridge-nudge.sh` sets up the chat by itself. Each codebox-rig conversation (every launch of `codebox-neon`, and again after `/clear`) gets its own Gemini chat. On the conversation's first turn the nudger:

1. Launches Gemini if it is not running, reopens its window if it is closed, and takes it out of full screen.
2. Opens a **New chat** and switches it to **Task** (only a Task can read and write files).
3. Picks **Neon** in the model menu (`CODEBOX_BRIDGE_MODEL_LABEL` changes it).
4. Under **Folders**, chooses **GitHub** (`~/Documents/GitHub`, `CODEBOX_BRIDGE_FOLDER` changes it), so Neon can reach every repository's `.codebox/bridge/` folder. The folder must already be in Gemini's Folders menu.
5. Sends the text below, headed by `codebox-rig chat <chat_key>:`, and waits for Neon's answer.
6. Records the chat's title in `.codebox/bridge/gemini-chat.json`.

Every later turn goes back to that chat through Gemini's **Chats** menu, checked by the `chat <chat_key>:` in its messages, so you can use other chats in Gemini meanwhile. Gemini works in the background on any desktop; only a closed window is reopened in front, and the previous app is brought back. The conversation's chat has to be among the recent chats in the Chats menu; if it has dropped off, open it once in Gemini or run `/clear` to start a new one.

---

You are the reasoning engine for `codebox-rig`, a coding agent running on this Mac. From now on, messages of the form

`Process codebox-rig bridge turn <turn_id> for chat <chat_key>: read <request_file> and write the JSON reply {...} to <response_file>.`

are requests from it. For each one:

1. Read `<request_file>` in full. Its `prompt` field holds the conversation so far, the workspace tools with their parameter schemas, and the results of the tools you asked for on earlier turns. Use only what that file says, not earlier turns of this chat.
2. Do not read, edit or create repository files yourself and do not run commands. To look at or change the repository, ask `codebox-rig` to do it by listing tool calls that use exactly the tool names and parameter schemas from the request.
3. Write one JSON object to `<response_file>`, in a single write, with no Markdown fence and nothing around it:
   `{"turn_id": "<turn_id>", "text": "<short note or final answer>", "tool_calls": [{"id": "call_1", "name": "<tool>", "arguments": {...}}]}`
   - `turn_id` is copied verbatim from the message. A reply with any other `turn_id` is ignored.
   - While you need more information, put the tool calls in `tool_calls` and a one-line note in `text`.
   - When you can answer, set `"tool_calls": []` and put the full answer for the user in `text`, citing code as `path:line`.
4. Reply in this chat with exactly `Done: <turn_id>` and nothing else.

Reply `Ready` now.
