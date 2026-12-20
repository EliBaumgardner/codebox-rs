"""One record of every model call, whatever the route, and a replay that answers from it.

See guide/generation-cost.md, Phase 0. Each call of an attempt is kept as trials/<key>/call-<k>.json:

  route            "kernel" (the harness calls an OpenAI-compatible endpoint through the meter) or "cli"
                   (Luna's CLI host; those records are read from the older cli-<k>.json and usage.jsonl)
  request_digest   sha256 of what the model is asked. The kernel route leaves out the output and reasoning
                   limits, which the harness derives from the clock, and the seed, which the evaluator sets.
  limits           those limits as sent
  seed             the sampling seed sent, if any
  reply            status, content type and the provider's bytes, returned unchanged on replay
  finish           the provider's finish reason
  usage            in the provider's own units: fresh_input, cached_input, output, reasoning (None when the
                   provider does not say and it could not be counted), seconds
  left             seconds the harness had left before its deadline when it built the request
  free / replayed  answered without the model: a fixed closing report, or a stored reply

A stored reply answers a new request when the digests are equal and the reply fits the new limits: on the
same draw the model would have produced the same tokens (fits()).
"""

import base64
import hashlib
import json
import re
import threading
import time
from pathlib import Path

from eval_suite import campaign
from eval_suite.token_proxy import _desktop_metadata
from efficiency.transport import Meter

# Request fields a clock or the evaluator sets. They are checked by fits(), not by the digest.
LIMITS = ("max_tokens", "max_completion_tokens", "reasoning_budget_tokens", "thinking_budget_tokens")
EVALUATOR = ("seed",)
# Tokens per second of time left that the kernel grants a reply (kernel_run.rs, RequestLimits::timed_output).
RATE = 35
CLOSING = "The requested changes are saved on disk and sh check.sh passed."


def digest(request):
    return campaign.fingerprint(request)


# Text in tool output that the environment's clock writes, not the harness: `ls -l` times, ISO times, the
# names mktemp draws and the inode numbers `stat` prints. A replay runs the tools again, so these differ from the stored run every time.
WHEN = re.compile(
    r"\b(?:Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec) [ \d]\d (?:\d\d:\d\d| \d{4})\b"
    r"|\b\d{4}-\d\d-\d\d[T ]\d\d:\d\d(?::\d\d(?:\.\d+)?)?(?:Z|[+-]\d\d:?\d\d)?\b"
    r"|/tmp/tmp\.[A-Za-z0-9]{10}\b"
    r"|(?<=Inode: )\d+")


def steady(text):
    return WHEN.sub("<clock>", text) if isinstance(text, str) else text


def kernel_request(body):
    """What the model is asked on the kernel route, with the clock's marks in tool output made neutral."""
    request = {k: v for k, v in body.items() if k not in LIMITS + EVALUATOR}
    messages = []
    for m in request.get("messages") or []:
        # Tool output reaches the model in tool messages and, once the kernel folds earlier results into text,
        # in user messages.
        if m.get("role") in ("tool", "user"):
            content = m.get("content")
            if isinstance(content, list):
                content = [dict(p, text=steady(p.get("text"))) if isinstance(p, dict) else steady(p) for p in content]
            m = dict(m, content=steady(content))
        messages.append(m)
    request["messages"] = messages
    return dict(mode="kernel", body=request)


def limits_of(body):
    return {k: body[k] for k in LIMITS if k in body}


def seed_for(base, k):
    """The seed of call k in a family of paired continuations: the parent's and the child's call k share it."""
    return int(hashlib.sha256(f"{base}:{k}".encode()).hexdigest()[:8], 16) & 0x7FFFFFFF


def fits(stored, new):
    """Whether the stored reply is what the model would have sent under the new limits on the same draw.

    A cap on output or reasoning only cuts the sampled sequence. A reply that ended before both the old and
    the new cap is the same under either; a reply that was cut, or reaches the smaller cap, is not."""
    old = stored.get("limits") or {}
    if old == new:
        return True
    out = (stored.get("usage") or {}).get("output")
    if out is None:
        return False
    for key in ("max_tokens", "max_completion_tokens"):
        a, b = old.get(key), new.get(key)
        if a == b:
            continue
        if stored.get("finish") == "length":
            return False
        if b is not None and out >= b:
            return False
    reasoning = (stored.get("usage") or {}).get("reasoning")
    bound = reasoning if reasoning is not None else out
    for key in ("reasoning_budget_tokens", "thinking_budget_tokens"):
        a, b = old.get(key), new.get(key)
        if a == b:
            continue
        caps = [x for x in (a, b) if x is not None]
        if bound >= min(caps):
            return False
    return True


def reply_parts(content_type, data):
    """content, reasoning, tool_calls, finish, usage and timings of a chat completion, streamed or not."""
    text = data.decode("utf-8", errors="replace")
    content, reasoning, finish, usage, timings = [], [], None, None, None
    calls = {}
    if "event-stream" in (content_type or "") or text.lstrip().startswith("data:"):
        chunks = []
        for line in text.splitlines():
            if line.startswith("data:"):
                line = line[5:].strip()
                if line and line != "[DONE]":
                    try:
                        chunks.append(json.loads(line))
                    except ValueError:
                        pass
    else:
        try:
            chunks = [json.loads(text)]
        except ValueError:
            chunks = []
    for chunk in chunks:
        if not isinstance(chunk, dict):
            continue
        usage = chunk.get("usage") or usage
        timings = chunk.get("timings") or timings
        for choice in chunk.get("choices") or []:
            part = choice.get("delta") or choice.get("message") or {}
            content.append(part.get("content") or "")
            reasoning.append(part.get("reasoning_content") or part.get("reasoning") or "")
            for n, call in enumerate(part.get("tool_calls") or []):
                slot = calls.setdefault(call.get("index", n), dict(id=None, name="", arguments=""))
                slot["id"] = call.get("id") or slot["id"]
                fn = call.get("function") or {}
                slot["name"] += fn.get("name") or ""
                slot["arguments"] += fn.get("arguments") or ""
            finish = choice.get("finish_reason") or finish
    return dict(content="".join(content), reasoning="".join(reasoning),
                tool_calls=[calls[i] for i in sorted(calls)], finish=finish, usage=usage or {}, timings=timings or {})


def units(parts, seconds, reasoning_tokens=None):
    """A call's cost in the provider's own units."""
    u = parts["usage"]
    prompt = u.get("prompt_tokens") or 0
    cached = (u.get("prompt_tokens_details") or {}).get("cached_tokens")
    if cached is None and parts["timings"].get("cache_n") is not None:
        cached = parts["timings"]["cache_n"]
    reasoning = (u.get("completion_tokens_details") or {}).get("reasoning_tokens", reasoning_tokens)
    return dict(fresh_input=prompt - (cached or 0), cached_input=cached or 0, output=u.get("completion_tokens") or 0,
                reasoning=reasoning, seconds=round(seconds, 3))


def make_reply(body, content, tool_calls=(), prompt_tokens=0, completion_tokens=0, finish=None):
    """A chat completion in the shape the request asked for: an event stream when it asked to stream."""
    finish = finish or ("tool_calls" if tool_calls else "stop")
    calls = [dict(index=i, id=c["id"], type="function", function=dict(name=c["name"], arguments=c["arguments"]))
             for i, c in enumerate(tool_calls)]
    usage = dict(prompt_tokens=prompt_tokens, completion_tokens=completion_tokens,
                 total_tokens=prompt_tokens + completion_tokens)
    model = body.get("model", "")
    if not body.get("stream"):
        message = dict(role="assistant", content=content)
        if calls:
            message["tool_calls"] = [{k: v for k, v in c.items() if k != "index"} for c in calls]
        data = dict(id="replay", object="chat.completion", created=0, model=model,
                    choices=[dict(index=0, message=message, finish_reason=finish)], usage=usage)
        return 200, {"Content-Type": "application/json"}, json.dumps(data).encode()
    base = dict(id="replay", object="chat.completion.chunk", created=0, model=model)
    events = [dict(base, choices=[dict(index=0, delta=dict(role="assistant", content=content), finish_reason=None)])]
    if calls:
        events.append(dict(base, choices=[dict(index=0, delta=dict(tool_calls=calls), finish_reason=None)]))
    events.append(dict(base, choices=[dict(index=0, delta={}, finish_reason=finish)]))
    events.append(dict(base, choices=[], usage=usage))
    data = "".join(f"data: {json.dumps(e)}\n\n" for e in events) + "data: [DONE]\n\n"
    return 200, {"Content-Type": "text/event-stream"}, data.encode()


EDIT_TOOLS = {"edit", "write", "edit_file", "write_file"}
SHELL_TOOLS = {"shell", "run_shell"}


def closing_only(messages):
    """True when the kernel is only waiting for the closing report: the conversation ends with the results
    of one reply's tool calls, none failed or carries a finding, the last of them ran the public check and
    it passed after the reply's last edit, and some edit was saved earlier or in this batch."""
    if not messages or messages[-1].get("role") != "tool":
        return False
    last = max((i for i, m in enumerate(messages) if m.get("role") == "assistant"), default=None)
    if last is None:
        return False
    names = {c.get("id"): (c.get("function") or {}).get("name") for c in messages[last].get("tool_calls") or []}
    results = [(names.get(m.get("tool_call_id")), str(m.get("content") or "")) for m in messages[last + 1:]]
    if not results or any(name is None for name, _ in results):
        return False
    marks = ("[VIOLATION]", "[POST_EDIT_CHECK]", "[STOP_GATE]", "RETRY_WITH_FEEDBACK", "Not run:")
    if any(mark in text for _, text in results for mark in marks):
        return False
    checks = [i for i, (name, text) in enumerate(results) if name in SHELL_TOOLS and "check.sh" in text + json.dumps(
        [c for c in messages[last].get("tool_calls") or []])]
    if not checks:
        return False
    text = results[checks[-1]][1]
    if "[exit code 0]" not in text or re.search(r"exit=([1-9]\d*)", text):
        return False
    if any(name in EDIT_TOOLS for name, _ in results[checks[-1] + 1:]):
        return False
    saved = False
    for i, m in enumerate(messages):
        if m.get("role") != "assistant":
            continue
        ids = {c.get("id") for c in m.get("tool_calls") or [] if (c.get("function") or {}).get("name") in EDIT_TOOLS}
        for r in messages[i + 1:]:
            if r.get("role") != "tool":
                break
            if r.get("tool_call_id") in ids and not any(x in str(r.get("content")) for x in ("Not run:", "RETRY_WITH_FEEDBACK", "Error")):
                saved = True
    return saved


def load(folder):
    """The stored calls of one attempt, in order, as call records. Luna's CLI records are converted."""
    folder = Path(folder)
    calls = sorted(folder.glob("call-*.json"), key=lambda p: int(p.stem.split("-")[1]))
    if calls:
        return [campaign.read(p) for p in calls]
    ledger = folder / "usage.jsonl"
    if not ledger.is_file():
        return []
    out = []
    for k, line in enumerate(x for x in ledger.read_text().splitlines() if x.strip()):
        u = json.loads(line)
        cli = folder / f"cli-{k}.json"
        out.append(dict(route="cli", k=k, meter_complete="cached_input" in u, request_digest=u.get("request_digest"), limits={}, seed=None,
                        reply=campaign.read(cli) if cli.is_file() else None, finish=None,
                        usage=dict(fresh_input=u["provider_prompt_tokens"] - u.get("cached_input", 0),
                                   cached_input=u.get("cached_input", 0), output=u["provider_completion_tokens"],
                                   reasoning=None, seconds=u.get("seconds")),
                        free=bool(u.get("free")), replayed=False))
    return out


def spent(record):
    """Model tokens a call used: none when it was answered without the model."""
    if record.get("free") or record.get("replayed"):
        return 0
    u = record["usage"]
    return u["fresh_input"] + u["cached_input"] + u["output"]


def whole(record):
    u = record["usage"]
    return u["fresh_input"] + u["cached_input"] + u["output"]


class Differs(Exception):
    pass


class CallMeter(Meter):
    """The local route's meter. It records every call. Given an attempt's stored calls it answers from them
    while the requests match, holding the worker's clock at the stored run's time, and from the first request
    that differs it asks the model (or, without `live`, stops the attempt there).

    stored     call records of the attempt to replay; empty to record a fresh attempt
    live       whether to ask the model after the first difference
    force_at   treat this call as differing even when it matches (the unchanged-harness control)
    seed       base for per-call seeds sent on live calls (seed_for); None sends none
    free_close answer a request that only asks for the closing report with a fixed sentence
    purse      a shared ceiling on live tokens (reach.Purse)
    in_order   answer call k from stored call k whatever the request: rebuilds a stored run made before its
               requests were kept (reach_derive.py). A stored call without `reply` carries `synth` (content,
               tool calls, token counts) and is answered in the shape the request asks for. There is no live
               continuation in this mode: a request past the stored calls stops the attempt.
    """

    rewrites_requests = True

    def setup(self, out, stored=(), live=True, force_at=None, seed=None, free_close=False, purse=None,
              keep_requests=False, in_order=False):
        self.out, self.stored, self.live = Path(out), list(stored), live
        self.in_order = in_order
        if in_order:
            self.live = False
        self.keep_requests = keep_requests
        self.force_at, self.seed, self.free_close, self.purse = force_at, seed, free_close, purse
        self.k = 0
        self.at = self.why = None
        self.matched = 0
        self.free = []
        self.deadline = None
        self._offset = 0.0
        self._frozen = None
        self.began = time.monotonic()
        self.clock_path = None
        self._pending = None
        self._mutex = threading.Lock()
        return self

    # The worker's clock. solve() sets `deadline` (the worker's CODEBOX_EVAL_FINISH_BY) and passes the file.
    def clock_offset(self):
        if self._frozen is not None:
            return self._frozen - time.time()
        return self._offset

    def virtual_now(self):
        return time.time() + self.clock_offset()

    def _set_clock(self, frozen=None):
        if self.clock_path is None:
            self.clock_path = self.tree.parent / "logs" / "clock"
        if frozen is not None:
            self._frozen = int(frozen)
            text = f"at {self._frozen}\n"
        else:
            if self._frozen is not None:
                self._offset = self._frozen - time.time()
                self._frozen = None
            text = f"{round(self._offset)}\n"
        tmp = self.clock_path.with_suffix(".tmp")
        tmp.write_text(text)
        tmp.replace(self.clock_path)

    def start_clock(self, deadline):
        """Called by solve() before the worker starts, with the worker's deadline."""
        self.deadline = deadline
        first = self.stored[0].get("left") if self.stored else None
        if first is not None and self.force_at != 0:
            self._set_clock(frozen=deadline - first)
        else:
            self._set_clock()

    def _left(self):
        """Seconds the worker had left on its clock when it built this request."""
        return None if self.deadline is None else self.deadline - int(self.virtual_now())

    def _answer(self, body, counted):
        with self._mutex:
            k = self.k
            self.k += 1
        request = kernel_request(body)
        d = digest(request)
        if self.keep_requests:
            campaign.write(self.out / f"request-{k}.json", request)
        limits = limits_of(body)
        stored = self.stored[k] if k < len(self.stored) else None
        self._pending = dict(route="kernel", k=k, request_digest=d, limits=limits, seed=None,
                             left=self._left(), requested=round(time.monotonic() - self.began, 3),
                             free=False, replayed=False, messages=len(body.get("messages") or []))
        closing = self.free_close and closing_only(body.get("messages") or [])
        if self.in_order and self.at is None:
            if stored is None:
                self.at, self.why = k, "extra request"
                self.blocked = "replay differs"
                return None
            self.matched += 1
            self._pending.update(replayed=True, same_request=stored.get("request_digest") == d)
            if self.deadline is not None:
                after = self.stored[k + 1] if k + 1 < len(self.stored) else None
                left = after.get("left") if after else None
                if left is None:
                    left = (stored.get("left") or 0) - (stored.get("usage") or {}).get("seconds", 0)
                self._set_clock(frozen=self.deadline - left)
            if stored.get("reply") is None:
                # The rebuilt request lacks the reasoning the stored one resent, so the reply reports this request's
                # own size (the proxy checks it); the record keeps the stored run's usage.
                s = stored["synth"]
                self._pending["counted"] = counted
                return make_reply(body, s["content"], s["tool_calls"], counted if counted is not None else s["prompt_tokens"],
                                  s["completion_tokens"], stored.get("finish"))
            r = stored["reply"]
            return r["status"], {"Content-Type": r["content_type"]}, base64.b64decode(r["body"])
        if self.at is None:
            same = stored is not None and stored.get("request_digest") == d
            if same and k != self.force_at and closing:
                # As on the CLI route: a matching closing request is answered with the fixed report too.
                self.matched += 1
                self.free.append(k)
                self._pending["free"] = True
                return make_reply(body, CLOSING, prompt_tokens=counted or 0)
            if same and k != self.force_at and fits(stored, limits):
                self.matched += 1
                self._pending["replayed"] = True
                after = self.stored[k + 1] if k + 1 < len(self.stored) else None
                if self.deadline is not None:
                    left = after.get("left") if after else None
                    if left is None:
                        left = (stored.get("left") or 0) - (stored.get("usage") or {}).get("seconds", 0)
                    self._set_clock(frozen=self.deadline - left)
                r = stored["reply"]
                return r["status"], {"Content-Type": r["content_type"]}, base64.b64decode(r["body"])
            self.at = k
            if not self.keep_requests:
                # The first request that differs is kept, so the cause of a difference can always be read.
                campaign.write(self.out / f"request-{k}.json", request)
            self.why = ("forced" if same and k == self.force_at else "limits" if same
                        else "extra request" if stored is None else "request differs")
            if self.deadline is not None:
                self._set_clock()
        if closing:
            self.free.append(k)
            self._pending["free"] = True
            return make_reply(body, CLOSING, prompt_tokens=counted or 0)
        if not self.live:
            self.blocked = "replay differs"
            return None
        if self.purse is not None and not self.purse.take():
            self.blocked = "budget"
            return None
        if self.seed is not None:
            body["seed"] = seed_for(self.seed, k)
            self._pending["seed"] = body["seed"]
        return None

    def _observe_call(self, body, status, headers, response, alloc, answered):
        record = self._pending or dict(route="kernel", k=self.k - 1)
        self._pending = None
        content_type = next((v for h, v in headers.items() if h.lower() == "content-type"), "application/json")
        parts = reply_parts(content_type, response)
        reasoning_tokens = None
        if parts["reasoning"] and self._desktop_key is not None and not answered:
            try:
                reasoning_tokens = len(_desktop_metadata("/tokenize", self._desktop_key, 30,
                                                         dict(content=parts["reasoning"]))["tokens"])
            except Exception:  # noqa: BLE001
                reasoning_tokens = None
        k = record["k"]
        if record.get("replayed"):
            stored = self.stored[k]
            record.update(meter_complete=stored.get("meter_complete", False), usage=stored["usage"], finish=stored.get("finish"), left=stored.get("left", record.get("left")))
        else:
            u = parts["usage"]
            record["meter_complete"] = bool(
                u.get("prompt_tokens") is not None and u.get("completion_tokens") is not None
                and ((u.get("prompt_tokens_details") or {}).get("cached_tokens") is not None
                     or parts["timings"].get("cache_n") is not None))
            record.update(usage=units(parts, alloc.latency_ms / 1000, reasoning_tokens), finish=parts["finish"])
            asked = getattr(alloc, "requested_output_tokens", None)
            if asked and record.get("left") is not None and asked % RATE == 0 and asked // RATE <= record["left"] + 1:
                # The kernel's own clock reading, exact: it asked for RATE tokens per second left.
                record["left"] = asked // RATE
            if record.get("free"):
                record["usage"].update(output=0, fresh_input=0, cached_input=0)
            elif self.purse is not None:
                self.purse.charge(whole(record))
        record.update(reply=dict(status=status, content_type=content_type, body=base64.b64encode(response).decode()),
                      received=round(time.monotonic() - self.began, 3))
        campaign.write(self.out / f"call-{k}.json", record)


def observe(plan, evidence, row):
    """Controller-side inventory, independent of the agent's trace and narrative."""
    from rrsi.objectives import digest, seal, save
    attempt = digest([digest(plan), str(evidence.resolve()), row["key"]])
    events = []
    source = plan.get("source") or (plan.get("binary") or {}).get("sha256")
    for i, call in enumerate(load(evidence)):
        replay = call.get("replayed") or i < row.get("matched", 0)
        free = bool(call.get("free"))
        usage = call["usage"]
        complete = free or (call.get("meter_complete", False) and all(
            isinstance(usage.get(k), (float, int)) and usage[k] >= 0
            for k in ("fresh_input", "cached_input", "output", "seconds")))
        provider = plan.get("model") or (plan.get("solver") or {}).get("model") or call["route"]
        events.append(dict(attempt=attempt, event=i, route=call["route"], source=source, provider=provider,
                           request=call["request_digest"], reply=digest(call.get("reply")),
                           seed=call.get("seed"), limits=call.get("limits"), free=free,
                           replayed=bool(replay), usage=usage if complete else None,
                           charge=0 if replay or free else whole(call) if complete else None,
                           valid=bool(complete and call.get("reply") and call.get("request_digest")
                                      and call.get("k") == i)))
    submission = evidence / "submission"
    files = {str(p.relative_to(submission)): digest(p) for p in submission.rglob("*")
             if p.is_file() and not p.is_symlink()}
    complete = bool(source and events and not row.get("error") and all(e["valid"] for e in events)
                    and len(events) == row["calls"] + row.get("matched", 0)
                    and sum(e["charge"] for e in events) == row["tokens"])
    record = seal(dict(attempt=attempt, events=events, complete=complete, files=files,
                       handoff=row.get("handoff"), status=row.get("status"), source=source, observer=digest(Path(__file__))))
    save(evidence / "observer.json", record)
    row.update(attempt_id=attempt, observer=record["sha256"], meter_complete=complete)
    return record
