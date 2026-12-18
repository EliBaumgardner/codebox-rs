"""Controller-only Responses transport for identical CodeBox copies and a one-shot control."""

from contextlib import AbstractContextManager
import json
import os
import time
from types import SimpleNamespace
import urllib.request

from eval_suite.campaign import fingerprint
from eval_suite.token_proxy import _NoRedirect

MODEL = "gpt-6-luna"
EFFORT = "low"


def post(path, payload, timeout):
    if path not in ("responses", "responses/input_tokens"):
        raise ValueError("unexpected route")
    request = urllib.request.Request(
        "https://api.openai.com/v1/" + path,
        json.dumps(payload, allow_nan=False).encode(),
        {"Content-Type": "application/json"},
    )
    request.add_unredirected_header("Authorization", "Bearer " + os.environ["OPENAI_API_KEY"])
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), _NoRedirect())
    with opener.open(request, timeout=timeout) as response:
        return json.load(response)


def _text(content):
    if isinstance(content, str):
        return content
    if isinstance(content, list) and all(part["type"] == "text" for part in content):
        return "".join(part["text"] for part in content)
    raise ValueError("unsupported content")


def translate(body):
    """Keep Rig's transcript, function names and arguments. No provider-hosted tools."""
    if body["model"] != MODEL or body.get("n", 1) != 1:
        raise ValueError("unexpected request")
    items = []
    for message in body["messages"]:
        role = message["role"]
        if role == "tool":
            items.append(
                dict(
                    type="function_call_output",
                    call_id=message["tool_call_id"],
                    output=_text(message["content"]),
                )
            )
            continue
        if role not in ("system", "developer", "user", "assistant"):
            raise ValueError("unknown message")
        if message.get("content"):
            items.append(dict(role=role, content=_text(message["content"])))
        for call in message.get("tool_calls") or []:
            if role != "assistant" or call["type"] != "function":
                raise ValueError("unrecognized function call")
            fn = call["function"]
            items.append(
                dict(
                    type="function_call",
                    call_id=call["id"],
                    name=fn["name"],
                    arguments=fn["arguments"],
                )
            )
    tools = []
    for tool in body.get("tools") or []:
        if tool["type"] != "function":
            raise ValueError("unsupported tool")
        fn = tool["function"]
        tools.append(
            dict(
                type="function",
                name=fn["name"],
                description=fn.get("description") or "",
                parameters=fn["parameters"],
                strict=False,
            )
        )
    payload = dict(input=items, tools=tools)
    choice = body.get("tool_choice")
    if choice is not None:
        if isinstance(choice, dict):
            choice = {"type": "function", "name": choice["function"]["name"]}
        payload["tool_choice"] = choice
    if tools and "parallel_tool_calls" in body:
        payload["parallel_tool_calls"] = body["parallel_tool_calls"]
    return payload


def unpack(reply):
    text, calls = [], []
    for item in reply["output"]:
        if item["type"] == "message":
            for part in item["content"]:
                if part["type"] == "output_text":
                    text.append(part["text"])
                elif part["type"] != "refusal":
                    raise ValueError("unsupported output")
        elif item["type"] == "function_call":
            calls.append(
                dict(
                    id=item["call_id"],
                    type="function",
                    function=dict(name=item["name"], arguments=item["arguments"]),
                )
            )
        elif item["type"] != "reasoning":
            raise ValueError("unexpected provider action")
    return "".join(text), calls


def chat_reply(reply, stream):
    content, calls = unpack(reply)
    message = dict(role="assistant", content=content)
    if calls:
        message["tool_calls"] = calls
    finish = "tool_calls" if calls else "stop"
    if reply["status"] == "incomplete":
        message = dict(role="assistant", content="")
        finish = "length"
    meta = dict(id=reply["id"], model=reply["model"], created=int(reply["created_at"]))
    usage = dict(
        prompt_tokens=reply["usage"]["input_tokens"],
        completion_tokens=reply["usage"]["output_tokens"],
        total_tokens=reply["usage"]["total_tokens"],
    )
    if not stream:
        choice = dict(index=0, message=message, finish_reason=finish)
        return "application/json", json.dumps(
            dict(**meta, object="chat.completion", choices=[choice], usage=usage)
        ).encode()
    for i, call in enumerate(message.get("tool_calls", [])):
        call["index"] = i
    chunks = [
        dict(choices=[dict(index=0, delta=message, finish_reason=None)]),
        dict(choices=[dict(index=0, delta={}, finish_reason=finish)]),
        dict(choices=[], usage=usage),
    ]
    output = "".join(
        "data: " + json.dumps(dict(**meta, object="chat.completion.chunk", **chunk)) + "\n\n"
        for chunk in chunks
    )
    return "text/event-stream", (output + "data: [DONE]\n\n").encode()


class Meter(AbstractContextManager):
    """One fresh instance per assignment. The worker relay uses stdio exclusively."""

    base_url = "http://127.0.0.1"
    blocked = None

    def __init__(self, evidence, config, *, send=post):
        self.send = send
        self.log = evidence / "usage.jsonl"
        self.records = []
        self.cap = config["token_cap"]
        self.deadline = time.monotonic() + config["timeout"]
        self.revision = config.get("revision")
        self.spent = 0
        self.pending = False

    def __exit__(self, *exc):
        return False

    def snapshot_records(self):
        return [SimpleNamespace(**r) for r in self.records]

    def remaining(self):
        left = self.deadline - time.monotonic()
        if left <= 0:
            raise TimeoutError("assignment expired")
        return left

    def infer(self, payload, limit=128000):
        if self.pending or self.blocked:
            raise ValueError("closed meter")
        request = dict(**payload, model=MODEL, reasoning={"effort": EFFORT})
        count = self.send("responses/input_tokens", request, self.remaining())["input_tokens"]
        if type(count) is not int or count < 1:
            raise ValueError("invalid input count")
        budget = min(limit, 128000, self.cap - self.spent - count)
        if budget < 16:
            self.blocked = "limit"
            raise ValueError("insufficient remaining tokens")
        request.update(store=False, max_output_tokens=budget)
        self.pending = True
        started = time.monotonic()
        reply = self.send("responses", request, self.remaining())
        inputs, outputs = reply["usage"]["input_tokens"], reply["usage"]["output_tokens"]
        if (
            type(inputs) is not int
            or type(outputs) is not int
            or inputs < 1
            or outputs < 0
            or inputs + outputs != reply["usage"]["total_tokens"]
        ):
            raise ValueError("invalid provider usage")
        self.spent += inputs + outputs
        self.pending = False
        record = dict(
            status_code=200,
            usage_observed=True,
            model=reply["model"],
            reasoning_effort=reply.get("reasoning", {}).get("effort"),
            request_digest=fingerprint(request),
            response_id=reply["id"],
            provider_prompt_tokens=inputs,
            provider_completion_tokens=outputs,
            status=reply["status"],
            seconds=time.monotonic() - started,
        )
        self.records.append(record)
        with self.log.open("a") as f:
            print(json.dumps(record, allow_nan=False), file=f)
        if (
            inputs != count
            or outputs > budget
            or self.spent > self.cap
            or record["reasoning_effort"] != EFFORT
            or reply["status"] not in ("completed", "incomplete")
            or not (reply["model"] == MODEL or reply["model"].startswith(MODEL + "-"))
            or (self.revision and self.revision != reply["model"])
        ):
            raise ValueError("usage, completion, model or effort mismatch")
        self.revision = reply["model"]
        self.remaining()
        return reply

    def relay_chat(self, body):
        limit = body.get("max_completion_tokens") or body.get("max_tokens") or 128000
        return chat_reply(self.infer(translate(body), limit), body.get("stream", False))


def prompt(task, tree):
    files = {
        p.relative_to(tree).as_posix(): p.read_text()
        for p in sorted(tree.rglob("*"))
        if p.is_file()
    }
    return (
        task["prompt"]
        + "\nEditable files: "
        + json.dumps(task["editable"])
        + ("\nPublic source tree and example (JSON path to contents):\n" + json.dumps(files))
    )


def install(text, tree, editable):
    """Reject malformed, duplicate or extra paths before writing anything."""

    def unique(pairs):
        if len(dict(pairs)) != len(pairs):
            raise ValueError("duplicate key")
        return dict(pairs)

    try:
        files = json.loads(text, object_pairs_hook=unique)
        if not isinstance(files, dict) or set(files) != set(editable):
            return False
        encoded = {}
        for name, value in files.items():
            dest = tree / name
            if not isinstance(value, str) or not dest.is_file() or dest.is_symlink():
                return False
            if (
                not dest.resolve().is_relative_to(tree.resolve())
                or dest.relative_to(tree).as_posix() != name
            ):
                return False
            encoded[dest] = value.encode()
    except (ValueError, TypeError, RecursionError):
        return False
    for dest, content in encoded.items():
        dest.write_bytes(content)
    return True


def direct(meter, question, tree, editable, evidence):
    schema = dict(
        type="object",
        properties={p: dict(type="string") for p in editable},
        required=editable,
        additionalProperties=False,
    )
    body = dict(
        input=question
        + "\nReturn every editable file in full as JSON, preserving unchanged files.",
        text={"format": dict(type="json_schema", name="files", strict=True, schema=schema)},
    )
    result = meter.infer(body)
    text, calls = unpack(result)
    if calls:
        raise ValueError("tool in direct response")
    (evidence / "answer.txt").write_text(text)
    delivered = result["status"] == "completed" and install(text, tree, editable)
    return dict(status="ok", handoff="returned" if delivered else "undelivered")
