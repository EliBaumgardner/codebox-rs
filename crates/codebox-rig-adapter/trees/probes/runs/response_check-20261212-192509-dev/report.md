# response_check dev run

Accuracy: 19/23 (82.6%)
Baseline (isAnswered): 30.4%
Errors: 0

| label | support | recall | precision |
| --- | --- | --- | --- |
| fixChat | 3 | 100.0% | 100.0% |
| fixCriteria | 1 | 0.0% | - |
| fixFeasibility | 1 | 0.0% | - |
| fixMatches | 1 | 100.0% | 100.0% |
| fixOutcome | 1 | 0.0% | - |
| fixOverview | 1 | 100.0% | 100.0% |
| fixParts | 2 | 100.0% | 100.0% |
| isAnswered | 7 | 85.7% | 85.7% |
| isDone | 2 | 100.0% | 50.0% |
| isNeedsYou | 2 | 100.0% | 66.7% |
| isPartly | 1 | 100.0% | 100.0% |
| isTooBig | 1 | 100.0% | 100.0% |

## Misses
- tests-unclear-outcome: expected fixOutcome, got isDone (confidence 0.49)
- usage-feasible-as-judged-live: expected fixFeasibility, got isAnswered (confidence 0.5700000000000001)
- usage-continue-report: expected fixCriteria, got isDone (confidence 0.82)
- control-feasible-tested: expected isAnswered, got isNeedsYou (confidence 0.79)
