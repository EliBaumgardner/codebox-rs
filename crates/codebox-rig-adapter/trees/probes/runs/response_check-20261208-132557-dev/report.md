# response_check dev run

Accuracy: 16/17 (94.1%)
Baseline (isAnswered): 29.4%
Errors: 0

| label | support | recall | precision |
| --- | --- | --- | --- |
| fixChat | 3 | 100.0% | 100.0% |
| fixMatches | 1 | 100.0% | 100.0% |
| fixOutcome | 1 | 0.0% | - |
| fixOverview | 1 | 100.0% | 100.0% |
| fixParts | 1 | 100.0% | 100.0% |
| isAnswered | 5 | 100.0% | 100.0% |
| isDone | 2 | 100.0% | 66.7% |
| isNeedsYou | 1 | 100.0% | 100.0% |
| isPartly | 1 | 100.0% | 100.0% |
| isTooBig | 1 | 100.0% | 100.0% |

## Misses
- tests-unclear-outcome: expected fixOutcome, got isDone (confidence 0.52)
