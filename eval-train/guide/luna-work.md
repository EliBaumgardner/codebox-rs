# How to choose fresh C++ work

Build a manifest from actual requests, pre-fix commits and documented invariants. This balanced challenge sample measures the specified mix. Estimate everyday success separately on a frequency-weighted sample of ordinary requests including easier work. Group shared causes across projects before splitting. Count a common UI component once even when several plugins consume it. Sample eight distinct repairs in each area below. Each row gives one example. The full manifest still needs qualification.

| Area | Source and check |
|---|---|
| Real-time audio | Kit-Cat `2e1b94d`, `LiveMatchingTests.cpp:137-186`. Vary onset across blocks. Require sound and latency from zero through hop size plus one sample. |
| Cross-thread communication | Kit-Cat `2e1b94d`, `BridgeTests.cpp:13`. Force FIFO wrap and overflow. Check order, intact payloads and drop reporting. |
| Plugin state | SequenceTree `e637b7e`, `EditorOpeningTests.cpp:18-64`. Queue a restore, close the editor, drain the queue and reopen. Check the graph. |
| Desktop UI | ArsNovaUI `675de44`, `FrameClock.cpp`, `advance`. One callback removes another and adds a third. Skip the removed callback and defer the new one until the next frame. |
| API and data model | Kit-Cat `2e1b94d`, `MidiMappingTests.cpp:189-235`. Undo, redo and reload mappings in another processor. Check untouched notes too. |
| Clang and builds | SequenceTree `d9391c5`, CMake and `ScriptTextFormat.h`. Redirect intended Luau calls while preserving declarations and unrelated targets. Compile and link multiple callers. |

Per area, propose two integration repairs, four problems involving state, lifetime or order and two design tasks requiring coordinated changes. See [selection rules](sampling.md). Document missing coverage and substitutes. Score repository discovery, multi-turn maintenance and real-time deadlines separately.

## Example request for the UI task

“Make it safe for a canvas item to remove itself or another item from the frame clock while a frame is being delivered. Items removed before their turn must receive no callback. New items start on the next frame. Keep one display source per active canvas and disconnect it when the last subscription ends. A handle destroyed after its clock must be safe to release.”

Keep the public subscription interface and the canvas clients. An ordinary example removes a subscriber between frames. A snapshot of the list passes that example but still calls an item removed during dispatch. The private check records the callback sequence across two frames, then destroys the final handle and checks that the source detaches. Also exercise destruction of the clock before a handle. Accept any implementation meeting the contract. Report a simulated display source explicitly.

## Difficulty and sensitivity

[Evo-Bench, section 4](https://arxiv.org/pdf/2608.09096#page=6) compared 12 different harnesses to separate difficulty from responsiveness. Its domains differ from C++. A and A2 measure noise. A versus B changes the whole workflow. Neither tells us whether a particular change helps. For the frame clock, record whether a public callback trace exposed a stale invocation, whether the model saw it and whether a revision corrected it. Keep every assignment in the comparison, including attempts that never obtained feedback. Keep hidden checks private. Require fresh examples after any change to the selection rule.
