# Where does a situation rule act?

[The reach runner](../../eval-train/reach.py) locates the first request changed by a rule. The pre-intervention workspace, history, policy and remaining limits must match. The solver cannot choose which cases count.

1. `bank` labels recorded replies. A situation needs a following request for a message to reach the model.
2. `replay` runs the unchanged parent and candidate without new inference. Require exact parent replay. Check files and handoff even when request bytes match.
3. `screen` joins the first differences to the bank. Use `difference` to inspect the requests. Unrelated reordering invalidates attribution. A rule that never changes a request has not demonstrated exposure.
4. For an authorized comparison, `continue` executes forward after divergence. Never feed later recorded replies into a changed conversation. `decide` applies the declared baseline and guards.

The installed comparison used stored outcomes and separately inspected unchanged retries. The [fresh-parent path](../../eval-train/current/pairing.md) has a different contract. In both cases preserve the reason for each unstarted assignment.

[Rule states](../../eval-train/current/rules.md), [Bank checks](../../eval-train/current/bank.md), [Live case](../../docs/evidence/luna.md), [Evaluation index](../../eval-train/current/README.md)
