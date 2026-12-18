"""Derive public C++20 aggregate construction examples before opening repairs.

A simple declaration match nominates a type. The compiler decides whether
the starter is an aggregate and which expressions are valid. The resulting
contract is advisory and never a grade.
"""

from pathlib import Path
import re
from luna import contract_review
from promotion.common import fingerprint

WIDTH = 7


def expression(arity):
    if type(arity) is not int or not 0 <= arity <= WIDTH:
        raise ValueError("unsupported arity")
    return "T{" + ", ".join(["{}"] * arity) + "}"


def candidates(files, editable):
    for header in sorted(editable):
        if not re.fullmatch(r"[a-zA-Z_][a-zA-Z0-9_-]*\.hpp", header):
            continue
        for name in re.findall(r"(?m)^struct[ \t]+([A-Za-z][A-Za-z0-9_]*)[ \t]*\{", files[header]):
            yield header, name


def source(header, name, body):
    if not re.fullmatch(r"[a-zA-Z_][a-zA-Z0-9_-]*\.hpp", header) or not re.fullmatch(
        r"[A-Za-z][A-Za-z0-9_]*", name
    ):
        raise ValueError("unsupported declaration")
    return (
        f'#include <type_traits>\n#include "{header}"\n'
        "template<class T> int probe() {\n"
        + body
        + "    return 0;\n}\n"
        + f"int main() {{ return probe<{name}>(); }}\n"
    )


def derive(image, files, editable, *, require_caller=True):
    declarations = list(candidates(files, editable))
    if len(declarations) != 1:
        return None, "ambiguous or unsupported"
    header, name = declarations[0]
    # A syntactically legal brace form may be accidental. Only advise by
    # default if public client code actually uses brace construction.
    if require_caller and not re.search(
        rf"(?m)^\s*{re.escape(name)}\s+[a-zA-Z_]\w*\s*\{{", files.get("example.cpp", "")
    ):
        return None, "no visible brace caller"
    tag = fingerprint(files)
    labels = [f"prefix {i}" for i in range(WIDTH + 1)]
    body = "    if constexpr (!std::is_aggregate_v<T>) return 0;\n"
    for i in range(WIDTH + 1):
        body += f"    if constexpr (!requires {{ {expression(i)}; }}) return {40 + i};\n"
    result = contract_review.check(
        image, files, dict(workspace=tag, failures=labels, source=source(header, name, body))
    )
    if result["status"] != "mismatch":
        return None, "no bounded prefix" if result["status"] == "observed" else "unavailable"
    size = labels.index(result["finding"])
    if size < 2:
        return None, "no nonempty prefix"
    body = ""
    labels = []
    for i in range(size):
        body += f"    if constexpr (!requires {{ {expression(i)}; }}) return {40 + i};\n"
        labels.append(
            f"{name} previously allowed brace construction with {i} explicit empty initializers"
        )
    spec = dict(workspace=tag, source=source(header, name, body), failures=labels)
    if contract_review.check(image, files, spec)["status"] != "observed":
        return None, "unstable"
    return spec, "ready"


def plan_for_task(plan, task, *, require_caller=True):
    """Prepare the actual development hook from the immutable public starter."""
    if (
        task["split"] != "evolve"
        or "public API" not in task["prompt"]
        or plan.get("transport") == "rrsi-cli"
    ):
        raise ValueError("public API development repair required")
    root = Path(task["folder"]) / "workspace"
    from eval_suite.workers import files

    base = {k: (root / k).read_text() for k in files(root)}
    spec, reason = derive(plan["image"], base, task["editable"], require_caller=require_caller)
    if not spec:
        return None, reason
    return dict(
        plan, scope="offline public review", public_review=True, contract_review=spec
    ), reason
