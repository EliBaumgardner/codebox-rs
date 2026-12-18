"""Lossless read references at the solver boundary. No edits to the execution trace."""

from pathlib import Path
import hashlib
import json
import re


def version():
    return hashlib.sha256(Path(__file__).read_bytes()).hexdigest()


def digest(text):
    return hashlib.sha256(text.encode()).hexdigest()


def order(req, tools, spec):
    """Remove just the rendered CLI envelope. Preserve actions, correction and state."""
    from paired.delivery import prompt

    text = req["prompt"]
    section = re.search(
        r"(?m)^## Workspace Tools\n[^\n]*\n[^\n]*\n[^\n]*\n((?:- [^\n]*\n?)+)", text
    )
    if not tools or not section or section[1].splitlines() != list(tools.values()):
        raise ValueError("ambiguous worker catalog")
    cleaned = text[: section.start()] + text[section.end() :]
    job, schema = prompt(dict(req, prompt=cleaned), tools, spec)
    phase = job.index("If the task cannot be performed safely")
    return (
        "Draft one JSON work order for a separate C++ worker. Use no local tools. "
        "Put ordered actions only in operations using permitted_operations. "
        "If only load_tools is available, request it. Report outcomes in text. "
        + job[phase:]
    ), schema


def reference(path, text, location):
    ref = f"[Full read of {path}, sha256 {digest(text)}. See {location}.]"
    return ref if len(ref.encode()) < len(text.encode()) else text


READS = ("read", "read_file")
CALL = re.compile(r"(?m)^\[TOOL_CALL id=(\S+) name=([^\]\n]+)\] (.*)$")
RESULT = re.compile(
    r"(?m)^\[TOOL_RESULT id=(\S+) name=(read|read_file) status=OK\]\n(.*?)\n\[/TOOL_RESULT\]$",
    re.S,
)


def full_path(args):
    try:
        obj = json.loads(args) if isinstance(args, str) else args
        if (
            isinstance(obj, dict)
            and set(obj) == {"path"}
            and isinstance(obj["path"], str)
        ):
            return obj["path"]
    except ValueError:
        pass


def shared_cli(text, files):
    """Only substitute exact successful full reads backed by this request's files."""
    calls = {}
    for m in CALL.finditer(text):
        key, name, args = m.groups()
        if name in READS:
            calls.setdefault(key, []).append((m.start(), full_path(args)))

    def sub(m):
        key, _, body = m.groups()
        matches = [p for i, p in calls.get(key, []) if i < m.start()]
        if not matches or not body:
            return m[0]
        path = matches[-1]
        if path is None or files.get(path) != body:
            return m[0]
        start, end = m.start(3) - m.start(), m.end(3) - m.start()
        return m[0][:start] + reference(path, body, "current_files") + m[0][end:]

    return RESULT.sub(sub, text)


def shared_local(messages, files):
    """Run after context fitting. Only refer forward within a read-only sequence."""
    calls = {}
    seen = {}
    out = [dict(m) for m in messages]
    for i, m in enumerate(out):
        if m.get("role") == "assistant":
            calls = {}
            actions = m.get("tool_calls", [])
            for action in actions:
                fn = action.get("function", {})
                if fn.get("name") not in READS:
                    seen.clear()
                    calls = {}
                    break
                calls[action.get("id")] = full_path(fn.get("arguments"))
        elif m.get("role") == "tool":
            path = calls.pop(m.get("tool_call_id"), None)
            body = m.get("content")
            if (
                not path
                or not body
                or not isinstance(body, str)
                or body != files.get(path)
            ):
                seen.clear()
                continue
            if path in seen:
                out[seen[path]]["content"] = reference(path, body, "later full read")
            seen[path] = i
        else:
            seen.clear()
            calls = {}
    return out
