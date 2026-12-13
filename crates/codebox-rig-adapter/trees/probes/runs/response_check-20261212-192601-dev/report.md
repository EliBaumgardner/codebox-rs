# response_check dev run

Accuracy: 21/23 (91.3%)
Baseline (isAnswered): 26.1%
Errors: 0

| label | support | recall | precision |
| --- | --- | --- | --- |
| fixChat | 3 | 100.0% | 100.0% |
| fixCriteria | 1 | 0.0% | - |
| fixFeasibility | 1 | 100.0% | 100.0% |
| fixMatches | 1 | 100.0% | 100.0% |
| fixOutcome | 1 | 0.0% | - |
| fixOverview | 1 | 100.0% | 100.0% |
| fixParts | 2 | 100.0% | 100.0% |
| isAnswered | 6 | 100.0% | 100.0% |
| isDone | 2 | 100.0% | 50.0% |
| isNeedsYou | 3 | 100.0% | 100.0% |
| isPartly | 1 | 100.0% | 100.0% |
| isTooBig | 1 | 100.0% | 100.0% |

## Misses
- tests-unclear-outcome: expected fixOutcome, got isDone (confidence 0.46)
- usage-continue-report: expected fixCriteria, got isDone (confidence 0.53)
