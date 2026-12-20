# Which instructions reach a turn?

Two mechanisms use this repository's documentation.

**CodeBox running in a project.** [ProjectDirectives::discover](../../crates/codebox-rig-adapter/src/directives.rs) walks from the repository root toward the working directory. At each level it considers `CLAUDE.md`, `.claude/CLAUDE.md` and `AGENTS.md`, then adds files named by the repository's refactor configuration. Canonical paths are deduplicated. A file exceeding the remaining 64 KiB content budget is listed by path. The model does not receive that file's contents automatically.

[DirectivesPlugin](../../crates/codebox-rig-adapter/src/kernel_directives.rs) updates the prompt section when the agent moves. A change of directory can therefore alter both instructions and the meaning of a relative tool path.

**An agent working on CodeBox.** [The project manifest](../../project/current.json) selects six current evaluation sources. [The coverage script](../../scripts/research-coverage.py) checks which of them were opened in this session. It does not inject the full guide library. A symlink makes a topic reachable on demand.

To diagnose a missing rule, check the working directory, discovery order and budget before editing the prompt. To diagnose stale guidance, check [publication](publication.md).

[Directive tests](../../crates/codebox-rig-adapter/tests/kernel_directives.rs), [Map](README.md)
