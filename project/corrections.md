# Corrections the owner has had to repeat

Each rule below was stated by the owner more than once. The quotes are the owner's words with the date and the session (Claude or Codex id prefix). Before answering, check the answer against every rule. When the owner corrects a session again, add the quote under its rule, or add a rule.

## 1. Read the record before forming a view

The record is every earlier session about the harness, from the first, plus the documents. Reading four days, or the newest guide, is not reading the record.

- 2026-12-06, Claude `523dcdb5`: "you are going to actually need to look before trying to make an assessment. Dont be lazy"
- 2026-12-08, Claude `874fc33b`: "Did you actually look at logs that we are keeping of interactions?"
- 2026-12-16, Codex `01a27cb2`: "I dont understand why you refuse to actually go back over what we are doing and dont have a clear view of the project"
- 2026-12-17, Codex `01a284d5`: "Have you fully reead and observed docsumentation, the latest updates, and the session logs that are releveant? this work is critical and must be asccurate"
- 2026-12-18, Claude `4adcb71b`: "you assumped that you only need to read four days of logs and that you can undesratnd the system. when i TOLD you that you would need to do deep worka and actually serarch"

## 2. Use the newest result, not an older one it replaced

- 2026-12-17, Codex `01a284d5`: "i thought we already increased the detection previously, which was shown in the simulation."
- 2026-12-18, Codex `01a284d5`: "why do you continue to reference outdated data to form opinions? ... do we need to keep a running count of the latest changes to evaluation statistics so you can remeber whats current? you consistently forget newer sessions and point out things in older sessiosn we already corrected."

- 2026-12-19, Claude `29ca9ac3`: "why are you asking me this question?? you are quoting and relying on stale data, please actually look at the fucking documentation" and "we got token usage down to 1 mil today! are you even TRYING?" (the session quoted 99 to 118 of 144, replaced by 94 to 111, and priced a re-recording the reach procedure does not need)

- 2026-12-19, session `01a290f1`. "we CAN detect over 80 percent of 5 point imrpovements." Recover the [paired precision numbers and their repeat schedule](../eval-train/results/2026-12-19-precision.md) before evaluating another design. A one-pair comparison cannot replace this reference. Verify the same budget and endpoint before claiming an improvement.

[State](state.md) and [latest results](latest-results.md) are that running count.

## 3. Do not re-run settled work

- 2026-12-13, Claude `83e335d1`: "i thought we already established that we need better evaluations when testing models that doesnt produce this flawed output"
- 2026-12-14, Claude `2f29ce7e`: "this test is showing incredible saturation. didnt we already establish this area of testing?"
- 2026-12-15, Codex `01a276de`: "I feel like we have been repeating essentially the same task over again"
- 2026-12-17, Codex `01a280b3`: "why do we to do calibration again? we already did "caliibration" by your own definition, by testing and showing earlier that the evaluator can produce changes."
- 2026-12-18, Claude `4adcb71b`: "we have already determined we can acccpet and approve good canidates, we have already shown how to properly test without saturation."

## 4. The workload is C++ engineering in real repositories, not exercises

- 2026-12-07, Claude `a0491cc6`: "it is should c++ only, and 14 tasks is not enough for conclusive understanding. if you would actually read the documentation you would see this is for c++."
- 2026-12-16, Codex `01a27ca4`: "Fundementally, the issue is still saturation, and i have explained this issue for a long time now, go back through our sessions to see."

## 5. Research means new sources applied to the problem, not re-reading our own documents

- 2026-12-16, Codex `01a27cb2`: "methodology is not enough to understand problems, it has to be applied in particular scenarios, depending on what we want to measure and understand."
- 2026-12-17, Codex `01a2826c`: "you need to do research and actually reach an understanding of how to imrpvoe this, not just review some documents and add to your assumptiosn that are already in place"
- 2026-12-17, Codex `01a284d5`: "I need you to ALWAYS do research, ALWAYS gather the important information relating to the problem BEFORE responding and forming ideas."

## 6. Propose work that moves the project, not a small diagnostic

- 2026-12-16, Codex `01a27cf9`: "I am trying to get you to actually do meaningful work to improve the harness."
- 2026-12-18, Claude `4adcb71b`: "i am not about to do another test that does absolutley nothing for the progress of the system."

## 7. Explain in plain words; define terms

- 2026-12-13, Claude `fd05479a` and 2026-12-14, Codex `01a2769e`: "this response is verbose, im not reading all of that"
- 2026-12-18, Codex `01a2876a`: "i dont understand what a "generation" or descendant is." Terms are in the [glossary](glossary.md).

## 8. Improvements belong in the system actually used

- 2026-12-18, Codex `01a284d5`: "we should unify the evaluation mechanism for sure. make sure that the improvements we make are a part of the system we actually using."
- 2026-12-14, Claude `2f29ce7e`: "I am fine with some amount of increased usage as long as it improves accuracy and is less usage than a standard claude session solving the same problems."

## 9. A step that produces nothing is broken: stop and find the cause

Do not carry a failed step forward and record what comes out as a result. Check every step against the newest state, the newest guide and the work other sessions have in progress before running it, and say what was checked.

- 2026-12-19, Claude `29ca9ac3`: "i dont understand why you just let a broke test continue on like that. if luna is not making edits, then how the fuck is the rrsi system going to work at all? WHY cant you just put in more effort here, i really need double verifaction on every ste that it is really n tune with the absolute latest sate and progression of ideas we have established" (Luna returned an empty edit and then dead code; the session built it, replayed it and logged a "hold")

## 10. A failed design stops promotion, not the implementation task

- 2026-12-19, session `01a290f1`. The owner asked for full implementation and continued improvement when the acceptance mechanism failed. Keep the protection thresholds, diagnose the limiting condition and test alternatives. Separate empirical failure, missing evidence, unaffordable experiments and deployment authority. The [follow-up](../eval-train/results/2026-12-19-acceptance.md) records the correction and result.
