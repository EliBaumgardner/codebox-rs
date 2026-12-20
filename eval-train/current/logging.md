# When a logging correction can pass

Suppose cancellation disappears from the log when a worker resumes. The comparison needs an observer independent of the log writer. Give each attempt its own identifier and each expected event a unique key within that attempt.

| Witness | Candidate output | Decision |
|---|---|---|
| Cancellation witnessed | Cancellation omitted or reported as success | Reject the logging claim. |
| Receipt missing | Any candidate output | Invalid evidence. Retain the raw attempt and cost. |
| Complete sequence | Exact events, charges, order and expected effects | Eligible for scoped review if the parent defect and protections are established. |

[logging_fixture](../../eval-train/rrsi/objective_fixtures.py) cancels a process, starts a new attempt, runs an ordinary success and exercises denied and malformed operations. The fixture mutates records to test omissions, duplicates, ordering, disclosure and incorrect charges. Its charge units are scripted.

[deterministic_contract](../../eval-train/rrsi/controller.py) checks required strata, state matching, distinct attempts, the reproduced defect and total spend. Compare [the test inputs](../../eval-train/tests/test_objectives.py) with the actual candidate's evidence. A fixture passing by itself cannot certify a deployed logger.

[Objective intake](objectives.md), [Trace fields](../../docs/architecture/traces.md), [Evaluation index](README.md)
