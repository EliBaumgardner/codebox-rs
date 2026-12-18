"""State-aware CodeBox CLI protocol for an explicit workspace repair."""

import json


def request_state(files, editable, original, step, correction=False):
    return dict(
        phase="initial" if step == 0 else "followup",
        editable=list(editable),
        changed=[p for p in editable if files.get(p) != original.get(p)],
        correction=correction,
    )


def prompt(req, tools, schema, *, concise=False, brief=False):
    state = req["repair_state"]
    # Build the action array before the summary. A narrative never authorizes a write.
    spec = dict(schema)
    spec["properties"] = {k: schema["properties"][k] for k in ("operations", "text")}
    spec["required"] = ["operations", "text"]
    context = dict(
        request_and_results=req["prompt"],
        permitted_operations=tools,
        current_files=req["files"],
        editable=state["editable"],
        changed=state["changed"],
    )
    if state["phase"] == "initial":
        instruction = (
            "This is the FIRST step. No action or test has occurred. The files are the "
            "starter. Supply the actual repair in operations, including reads before writes and "
            "the requested public check. If you need more information, request it from the worker. "
        )
    elif state["changed"]:
        instruction = (
            "The changed paths below are already saved. Use the newest observations. "
            "If the latest check passed and the contract is satisfied, finish with operations=[] "
            "and report the actual outcome. Only repeat an edit or check to address a specific "
            "unresolved problem. Preserve successful work. "
        )
    else:
        instruction = "There is no saved change. Use the observed results to propose the repair and its check. "
    if state["correction"]:
        instruction += (
            "The last response ended without any operation and the worker has no edit. "
            "Provide the intended changes as operations, or state the specific obstacle if one remains. "
        )
    if brief:
        instruction += (
            "Check the contract for defects. Repair any concrete issue or explain the blocker. "
            "If finished, use one short sentence with saved paths and the observed public check "
            "result only. Explicitly limit evidence to that example. Do not claim correctness. "
        )
    elif concise:
        instruction += (
            "Review the contract for defects before finishing. If you finish, name saved paths "
            "and the public command and result. State the limits of that evidence. "
            "Do not certify the full contract or imply unrun tests passed. "
        )
    job = (
        "Return a typed work order for a separate C++ worker. It is responsible for execution. "
        "Your only output is a JSON document. Put actions in operations, never inside text. "
        "The worker executes them in order in its own workspace. No local shell is needed. "
        "Use only permitted_operations. Use load_tools if it is the only available operation. "
        "If the task cannot be performed safely, return no actions and explain the blocker. "
        + instruction
        + "\n"
        + json.dumps(context, ensure_ascii=False, separators=(",", ":") if concise else None)
    )
    return job, spec


def audit_step(task, original, req, result, step, correction):
    """Reconstruct state from the public workspace. Reparse only the CLI envelope."""
    import hashlib
    from luna import cli_host

    if req.get("mode") != "codebox" or set(req) - {
        "mode", "files", "prompt", "schema", "repair_state"
    }:
        raise ValueError("unapproved CLI wrapper")
    state = request_state(req["files"], task["editable"], original, step, correction)
    if (
        req.get("repair_state") != state
        or result.get("requested_state") != state
        or result.get("repair_state") != state
        or (step == 0 and req["files"] != original)
        or (correction and (step != 1 or req["files"] != original))
    ):
        raise ValueError("unverified repair state")
    prompt, _ = cli_host.worker_prompt(req, profile=result.get("repair_profile", "control"))
    if (
        result.get("protocol_sha256") != hashlib.sha256(prompt.encode()).hexdigest()
        or result.get("catalog") != list(cli_host.catalog(req["prompt"]))
        or result.get("malformed_action")
    ):
        raise ValueError("changed worker prompt or malformed action")
    messages = [
        e["item"]["text"] for e in result["events"]
        if e["type"] == "item.completed" and e["item"].get("type") == "agent_message"
    ]
    if not messages or result["answer"] != cli_host.decode_action(messages[-1], state_aware=True):
        raise ValueError("unverified work order")
    empty = json.loads(messages[-1])["operations"] == []
    if result.get("empty_operations") is not empty:
        raise ValueError("unverified empty action")
    return step == 0 and empty
