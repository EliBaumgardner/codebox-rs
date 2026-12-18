# A desktop bridge turn ended whenever one operation on Gemini's window failed

- **Status:** Fixed in the working tree on the Mac and on the PC on 2026-12-13, installed in the Mac client and the PC's `~/.local/libexec`, not committed. Closes once the points under *Still open* are settled.
- **Priority:** P1. The bridge is the only way to Gemini 4 Neon from the terminal UI, and a failed window operation ended the request with `desktop bridge could not nudge the desktop agent`.
- **Confidence:** Verified for the causes named below; each has a measurement with a control.
- **Found:** 2026-12-13, at `b67c269` plus uncommitted working-tree changes. Eight recorded failures between 2026-12-06 and 2026-12-13; 5 of 53 model steps in three `bridge.log` files.

## What was wrong

- **Structure.** Every model step was typed into Gemini's window ([`bridge_driver.rs`](../crates/codebox-rig-adapter/src/bridge_driver.rs), `await_reply`), so a request of four steps made four window operations, and the first one to fail ended the turn after a single retry two seconds later.
- **Cause of exit 7 (`folder ... was not found in Gemini's Folders menu`).** Gemini's pop-up menus are unreliable while its window is off screen, which is where it is whenever another app is in front on another desktop. Measured on 2026-12-13 with a probe that opens a new Task chat and presses Folders: off screen, 4 of 8 presses showed no menu items within 3 seconds; on screen, 8 of 8 showed them in 0.20 to 0.22 seconds. The @ menu did not open off screen in 3 of 3 tries and opened in 0.29 seconds on screen. A live PC session the same day failed twice this way, off screen, and the nudger's snapshots show the Folders button pressed and no menu.
- **Cause of the exit 4 failures of 2026-12-13.** The display had gone to sleep 12, 37 and 75 seconds before those nudges (`pmset -g log`).
- **PC sessions.** `codebox-link` turned every failure of the Mac nudger into exit 1, so the PC could not tell a locked screen from a missing permission.

## What changed

- **One window operation per request.** A reply that asks for tools is answered with `wait_next_secs`; the reply tool ([`codebox-bridge-mcp`](../crates/codebox-bridge-mcp/src/lib.rs), `submit_reply`) waits on `GET /turn/next?after=&wait=` and its result tells Neon to process the next turn in the same task. A turn reaches Neon one way only. It is nudged as before when the tools ran longer than the wait, when the tool hung up, when its request could not be carried to the Mac, and when a handed-over turn draws no reply within the stall window.
- **A failed nudge no longer ends the turn.** It is run again with pauses of 2, 5, 10, 20 and 30 seconds: for as long as the turn lasts on a locked screen or sleeping display, three more times for another failure of the nudger, and not at all when the nudger cannot work as set up.
- **A new chat's menu steps run on screen.** [`bridge-nudge-ax.swift`](../scripts/bridge-nudge-ax.swift), `startChat`, brings Gemini's window on screen for the Folders menu and the two messages that follow, then gives the front back.
- **A failed nudge leaves what it saw** in `nudge-failure-<turn_id>.txt` in the bridge folder: display, lock, whether the window was on screen, and the window's controls.
- **PC sessions** pass the Mac nudger's exit code on, and carry a turn's request to the Mac before it is handed over (`codebox-forward --publish`).

How it behaves is in [`docs/BRIDGE_NEON_PROMPT.md`](../docs/BRIDGE_NEON_PROMPT.md).

## Measured on 2026-12-13

- Before, one request of 4 model steps: 4 window operations. After, three such requests: 1 window operation each, 3 steps handed over each, no retry. Wall time did not change (72, 74 and 86 seconds against 73), so the gain is fewer operations that can fail, not speed.
- From the reworded tool result on: 28 model steps over 10 live requests took 12 window operations; 16 steps were handed over and all 16 were answered through `submit_reply`.
- A tool run of 15 seconds, longer than the 12 second wait: the tool returned its plain confirmation, the next step was nudged, the answer arrived.
- Gemini tolerated a tool call of 15.0 seconds, the longest `codebox-bridge-mcp` can wait (`MAX_NEXT_TURN_WAIT_SECS`), with the wait set to 15 and a tool run of 20 seconds: the call returned, the next step was nudged and answered.
- A live PC session: two nudges failed with exit 7, the third was sent, the second step was handed over, the answer arrived. The old driver would have ended that turn.
- A display that had just gone to sleep was woken by the nudger twice (off 18:20:35, on 18:20:36; off 17:41:30, on 17:44:31).

## Still open

- **Not committed.** The driver, the Swift helper and the prompt document carry other sessions' uncommitted changes in the same functions, and `codebox-link` and its test are untracked, so this work cannot be committed apart from theirs.
- **Later turns are nudged without the @-mention when Gemini is off screen.** Neon called the tool for 6 of 6 such messages, so the nudger does not take the front for them. If a reply ever arrives through `response.json` after such a nudge, bring the window on screen there too.
- **One mis-answered hand-over.** Before the tool result was reworded, Neon answered one handed-over turn by writing `response.json` under the previous turn's id; the bridge sent it back and the turn recovered in 38 seconds. Not seen in the 16 hand-overs since.
- **The `--display` check has not been rerun** since the panic of 2026-12-13 ([`docs/BRIDGE_NEON_PROMPT.md`](../docs/BRIDGE_NEON_PROMPT.md), *Testing the bridge*).
- **A Gemini that was just launched** (the failure of 2026-12-12 14:20) has not been replayed; the ten second wait added that day and the new retries cover it on paper only.
