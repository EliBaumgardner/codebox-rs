# C++ detection, analysis and refactoring

[detect_cxx_workspace](../../crates/codebox-rig-adapter/src/lib.rs) accepts a root CMakeLists.txt or compile_commands.json. It also examines up to 64 entries in each of the project directory, Source, src and include for cpp, cc, cxx, hpp or h extensions. A file nested farther down can escape this check.

## When a tool is missing

Check the active directory and `cxx_backend_enabled`. [HarnessToolsPlugin](../../crates/codebox-rig-adapter/src/kernel_tools.rs) registers the C++ tools for a detected project. `run_gates` uses the turn's changed lines. `refactor_tool` dispatches a named operation through the configured refactoring tools. Seeing the tool in a catalog does not establish that its external executable is available.

## When a finding looks wrong

- [NativeCxxBackend](../../crates/codebox-cxx/src/native_cxx.rs) parses files in parallel and uses syntax trees for scopes, definitions, calls and design findings. Its call-site query takes a bare name. Verify receiver and overload before treating the result as proof of a particular call.
- [LanguageBackend](../../crates/codebox-cxx/src/lib.rs) also has a subprocess implementation. The [stop checks](../../crates/codebox-rig-adapter/src/checks.rs) distinguish native checks, configured full project gates and unit facts. Record which ran.
- A passing syntax or style scan cannot prove compilation, linkage or behavior. Verify using the project's actual target and tests. Keep an adjacent malformed example when changing macro handling.

[Tool tests](../../crates/codebox-rig-adapter/tests/kernel_tools.rs), [Header checks](headers.md), [Open C++ issues](../../ongoing-issues/README.md#tools-and-transports), [Map](README.md)
