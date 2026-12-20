# What changed when delivery was verified?

A C++ repair needs an authorized change, a working implementation and a completed answer. A green example alone cannot establish those three facts.

The [verified adapter comparison](../../eval-train/results/records/2026-12-17-verified-delivery.json) rescored the same 144 attempts per version. The original adapter delivered 94 repairs and the state-aware adapter delivered 111. The [paired result](../../eval-train/results/2026-12-17-positive-controls.json) was p = 0.010086. The first standard look required 0.010 or less. Rounding to 0.010 would obscure why the score alone called for another look. The run stayed closed with cost holds.

The 17 additional deliveries are a net change. Eleven prior successes were lost, so 28 cases changed from failure to success. Review both directions when deciding whether the change addresses the intended mechanism. A net positive score does not erase losses.

## Investigating an apparent pass

Check the actual submitted files, both grader logs, the native handoff and any supplemental check. A controller may retain the original functional grade while reporting an unsuccessful delivery. Keep those columns distinct and use the declared primary one.

These are repeated attempts on 48 exposed families. They cannot estimate a fresh implementation's live acceptance rate.

[Grading](grading.md), [Evidence index](README.md)
