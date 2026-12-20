# Architecture by task

Start with a symptom or a change. The guides link directly to the code, applicable controls and diagnostic procedures.

| Question | Start here | Then inspect |
|---|---|---|
| Which process owns the prompt? | [CLI and daemon](fronts.md) | [Session state](sessions.md) |
| Which repository rules apply? | [Instructions](instructions.md) | [Publication](publication.md) |
| Why did the next request change? | [Kernel stages](kernel.md) | [Context and reads](context.md) |
| Why was an edit unavailable or blocked? | [Turn policy](policy.md) | [Write gates](guards.md) |
| Where do repository decisions run? | [Trees and flows](flows.md) | [Holds and handoff](handoff.md) |
| Why was a header rejected? | [C++ backend](cpp.md) | [Header checks](headers.md) |
| Why did the worker stop or retry? | [Local recovery](recovery.md) | [Request limits](limits.md) |
| Did the provider resume the session? | [Provider routing](providers.md) | [Bridge](bridge.md) |
| How is a failure saved for review? | [Trace format](traces.md) | [Ledgers](ledger.md) |
| Where is a proposal paused? | [Outer workflow](workflow.md) | [Evaluation controller](evaluator.md) |
| Which evidence explains a repair? | [Trace records](traces.md) | [Repair walkthrough](repair.md) |

[System map](../../docs/ARCHITECTURE.md), [Operations](../../docs/operations/README.md), [Current evidence](../../docs/evidence/README.md)
