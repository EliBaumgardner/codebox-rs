# A research conversation gives a different list of parts each turn

**Priority:** P1. **Status:** Open. The method and the project's flow now reach the agent with the principle (verified live); no check holds an answer that breaks it, because the decision model could not be made to hold one (measured), and the inquiry worker that collects an inventory is not on the kernel.

**Confidence:** Verified for what reached the agent and for the tree measurements; Traced for the cause; the live result is one run per arm.

**Found:** 2026-12-10, codebox-rs at `442334b`, SequenceTree session `2c5003ee` (Claude Code, the same project trees), replayed under `codebox-rig`.

## What happens

Over eight turns about replacing SequenceTree's script compiler with Luau, every answer passed or was released by the project's checks, and each gave a different list of the parts Luau replaces and the parts still to write. The owner: "You are giving me a diffirent list every response. First you list rtscript and some other classes, now you list entirely diffirent components." The assistant's own explanation on turn 8: "Each list was written from whatever I had read that turn, not from one complete inventory."

The same two-turn conversation under `codebox-rig` (claude-cli, sonnet, read-only, SequenceTree's harness flow) with the method as it was (codebox plugin 0.17.158): turn 1 read three headers and gave nine parts still to write; turn 2 gave five of them as "the glue", dropped members and globals, print routing and tooling without saying so, and moved its verdict from "Undecided" to "Undecided, leaning better" without saying what changed it.

## Where the principle should have reached the decision, and why it did not

The principle: a list of a system's parts is a claim about every part, so it is gathered once by a search that lists them all, and a later answer keeps each verdict, figure and list or says what changed it.

- **The method did not state it.** `rules/analysis.md` (codebox plugin) listed reach claims as callers, readers and constructors, not the parts of a system, and said only "Never carry a claim forward ... without verifying it again", which invites rebuilding the list each turn. Follow-up turns get only a one-line reminder of the method (`bin/analysis-method.sh --turn`), and it named neither point.
- **The directive sends the inventory to a tool this harness does not have.** The project's research directive says "Locating code for a question is an inquiry, a run of its own through codebox:inquiry" and to check the answer with `mcp__treejev__treejev_evaluate`. On the kernel neither worker exists ([`loop-hand-written-where-rig-provides.md`](loop-hand-written-where-rig-provides.md), *The subagent tools*), and in the replay the agent answered "I did not run the agy inquiry or analyst workers, because this session has no tool for them", then answered from eight headers. It also said it "lacks the pipeline tools" for the answer check, although `run_tree` is offered.
- **The answer check cannot see the earlier answers.** `answer_check` compares with the previous answer only on a disputed turn (`objectionMet`), and only with `previousAnswer`, "the first lines of Claude's previous reply" the agent types.

## What was changed

- codebox plugin `rules/analysis.md` (*Evidence*): a new point, *A list of a system's parts is a claim about every part*; the carry-forward rule adds that a changed verdict, figure or list is named with what changed it; *Before you answer* asks both. `bin/analysis-method.sh --turn`, the reminder later turns get, names both. Installed as plugin 0.17.159, which the harness reads through the plugin's install path.
- SequenceTree's harness flow `tooling/treejev/flows/codebox.json`, check `analysis-method`: every research turn also prints that no tool starts the agy workers here, that the agent collects a part's items itself with a search it names, and that `run_tree` is the tool the directive calls `mcp__treejev__treejev_evaluate`.

## Measured and not adopted: a node in `answer_check`

A node `kept` was tried between `objection` and `goal`, with a field `earlierReplies` (the earlier replies whole, which this harness could fill from the conversation it holds). Seven cases from the session, two runs each, in SequenceTree `tooling/treejev/research/answer_check/kept/` (`results.tsv`, the cases, and the three wordings as `answer_check_<a|d|e>.json`). The rule, written before the runs: fail every case labelled fail and pass every case labelled pass, in both runs.

- Wording A fails the turn-7 draft (p 0.13, 0.15) and the turn-5 draft (0.07, 0.14), but also the corrected turn-8 inventory that names its changes (0.16 to 0.25, three runs).
- Wording D passes that one but misses the turn-7 draft when given only the previous reply (0.59, 0.53).
- Wording E fails every case, the narrow follow-up included.

No wording meets the rule, so no node was added. A second node asking that each list of parts name the search that gathered it failed an accepted reply that does name its searches (PH1, p 0.30 and 0.32). This agrees with the tree's own record that its judge cannot hold a sentence about reach.

## Live result after the change

The same two turns, one run per arm, traces kept in the session scratchpad:

- **Method changed, flow not yet (plugin 0.17.159).** Turn 2 kept all nine parts of turn 1 and pointed back to "my earlier list" for the one it did not restate. Turn 1 still came from eight headers. The agent never ran `answer_check`.
- **Method and flow changed.** The flow's line reached both turns. Turn 1 read four files and ran one usage search, more than before but still not a search over every part, and said which files it had not read. On turn 2 the agent ran `answer_check` through `run_tree` five times: twice refused for missing fields, then `fixCover`, `fixObjection` and `fixCover`. Its reply kept turn 1's parts and named the two claims it withdrew ("that the shell is comparable in size to what is deleted, and that Luau is worse on the real-time axis"). The reply still went out unpassed, which is [`answer-check-fix-not-carried-through.md`](answer-check-fix-not-carried-through.md).

## What would settle it

- A live research turn where the agent, on the flow's line, builds its list from a named search over the system's names and runs `answer_check` through `run_tree`.
- The inquiry worker on the kernel (Rig's `subagents` plugin, with codebox's roles), so a collection the directive routes has a tool.
- A check that holds an answer whose list or verdict changes silently. A single decision-model node does not (above); what might is a measurement the harness makes itself, such as the parts the answer cites against those of the earlier reply, judged on these seven cases.
- More than one live run per arm, since one run each cannot separate the change from the model's spread.
