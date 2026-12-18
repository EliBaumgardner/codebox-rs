"""C++ default-argument release contract. Candidate code never receives verdicts."""

import secrets
from .common import digest

LUAU = "9a5f8b172607c1ee6e1e6f46d4f200fbf415a1e3f3a77d43711641fe6b5d525c"


def development():
    return [
        (
            "player",
            True,
            "struct Options {};\nstruct Player { void start(Options options = {}); };",
        ),
        (
            "explicit",
            True,
            "struct Options {};\nvoid start(Options options = Options{});",
        ),
        ("expression", False, "void set(int value = {}); int other = ;"),
        ("brace", False, "void set(int value = {);"),
        ("adjacent", False, "void set(int value = {}, int next = );"),
    ]


def validation():
    return [
        (
            "pointer",
            True,
            "using Callback = void (*)(int);\nvoid dispatch(Callback cb = {});",
        ),
        (
            "namespace",
            True,
            "namespace UI { struct Bounds {int x;}; void resize(const Bounds& b = {}); }",
        ),
        (
            "multiline",
            True,
            "struct Range { long end; };\nvoid assign(Range r = {\n /* default */\n });",
        ),
        ("named", True, "struct S { void set(int a = 2); };"),
        ("broken_member", False, "struct K { void reset(int k = {}); int bad = ; };"),
        ("missing_semicolon", False, "struct K { void reset(int k = {}); }"),
        ("empty_rhs", False, "void set(int x = );"),
        ("missing_paren", False, "void set(int x = {};"),
        ("comma", False, "void set(int x = {,});"),
    ]


def confirmation():
    # Fresh identifiers and values are generated once by the isolated evaluator.
    # The hard cases are different grammar contexts, not independent model trials.
    token = "T" + secrets.token_hex(6)
    size = secrets.randbelow(19) + 2
    return [
        (
            "constructor",
            True,
            f"struct {token} {{ explicit {token}(unsigned limit = {{}}); }};",
        ),
        (
            "free_template",
            True,
            f"template<class {token}> void reset({token} value = {{}});",
        ),
        (
            "pure_virtual",
            True,
            f"struct {token} {{ virtual void clear(double value = {{}}) const = 0; }};",
        ),
        ("lambda", True, f"auto {token} = [](int count = {{}}) {{ return count; }};"),
        (
            "array",
            True,
            f"using {token} = int (*)[{size}]; void bind({token} p = {{}});",
        ),
        (
            "overload",
            True,
            f"namespace {token} {{void draw(int, bool = {{}}); void draw(double);}}",
        ),
        (
            "explicit_template",
            True,
            f"template<class T> struct {token} {{T x;}}; void send({token}<int> a = {token}<int>{{}});",
        ),
        ("unclosed_member", False, f"struct {token} {{ void reset(unsigned n = {{}});"),
        (
            "template_truncated",
            False,
            f"template<class {token}> void reset({token} x = {{}}); template<class T",
        ),
        ("bad_lambda", False, f"auto {token} = [](int x = {{}}) {{return x + ;}};"),
        ("missing_binding", False, f"void {token}(int v = {{}}); using A = ;"),
        (
            "bad_after_comment",
            False,
            f"void {token}(int n = {{/* start */}}); int x = (3 + );",
        ),
    ]


def canary(inputs, expanded_line):
    header = inputs / "Compiler/include/Luau/Compiler.h"
    if digest(header) != LUAU:
        raise ValueError("unverified SequenceTree dependency header")
    src = header.read_text()
    declaration = "static LUAU_NORETURN void raise(const Location& location, const char* format, ...) LUAU_PRINTF_ATTR(2, 3);"
    if (
        src.count(declaration) != 1
        or "raise(" not in expanded_line
        or "LUAU_" in expanded_line
    ):
        raise ValueError("unexpected compiler expansion")
    explicit = src.replace("options = {}", "options = CompileOptions{}").replace(
        "parseOptions = {}", "parseOptions = ParseOptions{}"
    )
    if "= {}" in explicit:
        raise ValueError("non-isolated macro fixture")
    original = inputs / "original"
    if (
        digest(original / "patch.hpp")
        != "20d979f3f1a8e90d7ed98a06040c6f9489297c3f805a385f6a14d2f46197f3b0"
    ):
        raise ValueError("unexpected historical header")
    header = (original / "patch.hpp").read_text()
    return [
        ("save_switch", True, header),
        (
            "save_switch_broken",
            False,
            header.replace("destination = {}", "destination = "),
        ),
        ("macro_only", True, explicit),
        ("expanded", True, src.replace(declaration, expanded_line)),
        ("explicit_expanded", True, explicit.replace(declaration, expanded_line)),
        (
            "expanded_broken",
            False,
            src.replace(declaration, expanded_line) + "\nvoid x(;",
        ),
        ("luau", True, src),
        ("luau_broken", False, src + "\nint invalidSetting = ;\n"),
        (
            "intact_client",
            True,
            '#include <Luau/Compiler.h>\nvoid build(){ auto code=Luau::compile("return 3"); }',
        ),
        (
            "broken_client",
            False,
            "#include <Luau/Compiler.h>\nvoid build(){ auto code=Luau::compile(; }",
        ),
        ("plain", True, "class Options { public: void enable(bool on); };"),
    ]


def materialize(root, cases):
    root.mkdir(mode=0o700)
    for name, _, content in cases:
        folder = root / name
        folder.mkdir()
        (folder / "sample.hpp").write_text(content + "\n")
    return {name: ok for name, ok, _ in cases}
