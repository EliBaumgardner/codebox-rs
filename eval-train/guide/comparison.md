# Did the three-way comparison avoid saturation?

**Sol reached the ceiling on two setups.** Base and TreeJev each solved all three pilot tasks and all five AtCoder repairs. CodeBox left two pilot starters unchanged and returned one wrong repair. The five repairs came from difficult contests, but the solver received existing code. Contest ratings describe a different task.

**Luna had room to improve.** The study switched to reconstructing omitted C++ code from Library Checker. In base, TreeJev and CodeBox order, the first 50 scores were 22, 27 and 18. On [72 new problems](../../eval-train/reports/2026-12-15-luna-72.md), the stricter scores were 29, 36 and 22.

On the 54 where all three delivered code, 16 had mixed outcomes, 16 passed across all setups and 22 failed across all setups. This subset excludes delivery failures and may favor easier tasks.

Both model and workload changed. TreeJev could revise after public feedback. Permissions differed. One attempt per setup leaves repeatability unknown. Keep [repository navigation](sampling.md) separate.

The [outcomes](outcomes.csv) combine Sol's valid and excluded records with each Luna study's trial log. Count only `pass` as solved. For the matched subset, exclude tasks with any `unavailable` or unchanged starter.

[Evaluation guide](README.md)
