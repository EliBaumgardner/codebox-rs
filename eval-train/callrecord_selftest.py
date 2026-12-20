"""Offline checks of callrecord: a scripted provider, a scripted harness, no model and no containers.

python3 -B callrecord_selftest.py
"""

import json
import tempfile
import threading
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import callrecord as cr


class Provider:
    """An OpenAI-compatible endpoint that answers call n with a scripted reply and logs what it was sent."""

    def __init__(self, stream=False):
        self.sent, self.stream = [], stream
        provider = self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *a):
                return

            def do_POST(self):
                body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                provider.sent.append(body)
                n = len(body["messages"])
                calls = [] if n >= 7 else [dict(id=f"c{n}", name="shell", arguments=json.dumps({"command": f"step {n}"}))]
                status, headers, data = cr.make_reply(dict(body, stream=provider.stream), f"reply to {n}", calls,
                                                      prompt_tokens=100 * n, completion_tokens=10 + n)
                self.send_response(status)
                for k, v in headers.items():
                    self.send_header(k, v)
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.url = f"http://127.0.0.1:{self.server.server_address[1]}/v1"


def harness(base, variant="parent", max_tokens=900, stream=False):
    """A tiny agent loop: sends the conversation, runs each tool call by echoing it, stops without one."""
    messages = [dict(role="system", content="be brief"), dict(role="user", content="fix it")]
    for _ in range(10):
        body = dict(model="coder", messages=messages, max_tokens=max_tokens, stream=stream)
        req = urllib.request.Request(base + "/chat/completions", data=json.dumps(body).encode(),
                                     headers={"Content-Type": "application/json"})
        try:
            with urllib.request.urlopen(req, timeout=10) as r:
                parts = cr.reply_parts(r.headers.get("Content-Type"), r.read())
        except urllib.error.HTTPError as err:
            return f"stopped {err.code}"
        calls = parts["tool_calls"]
        messages.append(dict(role="assistant", content=parts["content"],
                             tool_calls=[dict(id=c["id"], type="function", function=dict(name=c["name"], arguments=c["arguments"]))
                                         for c in calls]))
        if not calls:
            return parts["content"]
        for c in calls:
            out = json.loads(c["arguments"])["command"]
            if variant == "child" and out == "step 4":
                out += " [POST_EDIT_CHECK] a finding only the child reports"
            messages.append(dict(role="tool", tool_call_id=c["id"], content=out))
    return "too long"


def meter(url, out, **opts):
    m = cr.CallMeter(url, expected_model="coder")
    m.tree = Path(out) / "project"
    (Path(out) / "logs").mkdir(parents=True, exist_ok=True)
    m.setup(out, **opts)
    return m.start()


def check(name, ok):
    print(("ok   " if ok else "FAIL ") + name)
    return ok


def main():
    ok = True
    # The rule for a stored reply under new limits.
    s = dict(limits=dict(max_tokens=1000, reasoning_budget_tokens=600), usage=dict(output=500, reasoning=None), finish="stop")
    ok &= check("same limits fit", cr.fits(s, dict(max_tokens=1000, reasoning_budget_tokens=600)))
    ok &= check("a larger cap fits a reply that ended", cr.fits(s, dict(max_tokens=1035, reasoning_budget_tokens=635)))
    ok &= check("a cap below the reply does not fit", not cr.fits(s, dict(max_tokens=450, reasoning_budget_tokens=600)))
    ok &= check("a reasoning budget the reply may have reached does not fit",
                not cr.fits(s, dict(max_tokens=1000, reasoning_budget_tokens=480)))
    ok &= check("a counted reasoning length below both budgets fits",
                cr.fits(dict(s, usage=dict(output=500, reasoning=300)), dict(max_tokens=1000, reasoning_budget_tokens=480)))
    ok &= check("a reply cut at its cap fits only the same cap",
                not cr.fits(dict(s, finish="length", usage=dict(output=1000)), dict(max_tokens=1035, reasoning_budget_tokens=600)))
    # The closing report test on kernel messages.
    call = lambda i, name, args: dict(id=i, type="function", function=dict(name=name, arguments=json.dumps(args)))
    talk = [dict(role="user", content="fix"),
            dict(role="assistant", content="", tool_calls=[call("a", "write", {"path": "x.cpp"})]),
            dict(role="tool", tool_call_id="a", content="Replaced x.cpp, which had 3 lines."),
            dict(role="assistant", content="", tool_calls=[call("b", "shell", {"command": "sh check.sh"})]),
            dict(role="tool", tool_call_id="b", content="example completed\n[exit code 0]")]
    ok &= check("a passed check after a saved edit asks only for the report", cr.closing_only(talk))
    bad = talk[:-1] + [dict(role="tool", tool_call_id="b", content="failed\nexit=23\n[exit code 0]")]
    ok &= check("a failing check printed before exit 0 is not a pass", not cr.closing_only(bad))
    ok &= check("a finding is not a pass", not cr.closing_only(
        talk[:-1] + [dict(role="tool", tool_call_id="b", content="[POST_EDIT_CHECK] x\n[exit code 0]")]))
    ok &= check("no saved edit, no report", not cr.closing_only([talk[0]] + talk[3:]))
    # Seeds pair the parent's and child's call k.
    ok &= check("seed is per family and call", cr.seed_for("t:1", 3) == cr.seed_for("t:1", 3) != cr.seed_for("t:1", 4))

    for stream in (False, True):
        tag = "streamed" if stream else "plain"
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            up = Provider(stream)
            m = meter(up.url, tmp / "rec")
            first = harness(m.base_url, stream=stream)
            m.stop()
            calls = cr.load(tmp / "rec")
            ok &= check(f"{tag}: every call recorded with its digest", len(calls) == len(up.sent) == 4
                        and all(c["request_digest"] for c in calls))
            sent = len(up.sent)

            m = meter(up.url, tmp / "same", stored=calls, live=False)
            again = harness(m.base_url, stream=stream)
            m.stop()
            ok &= check(f"{tag}: the unchanged harness replays without the provider",
                        again == first and len(up.sent) == sent and m.at is None and m.matched == 4)

            m = meter(up.url, tmp / "later", stored=calls, live=False)
            harness(m.base_url, max_tokens=950, stream=stream)
            m.stop()
            ok &= check(f"{tag}: a larger output limit still replays", m.at is None and len(up.sent) == sent)

            m = meter(up.url, tmp / "child", stored=calls, live=False)
            stopped = harness(m.base_url, "child", stream=stream)
            m.stop()
            ok &= check(f"{tag}: the child stops where its request differs", stopped == "stopped 403"
                        and m.at == 2 and m.why == "request differs" and len(up.sent) == sent)

            m = meter(up.url, tmp / "live", stored=calls, live=True, seed="t:1")
            harness(m.base_url, "child", stream=stream)
            m.stop()
            made = cr.load(tmp / "live")
            ok &= check(f"{tag}: the child continues on the provider from there with seeds",
                        m.at == 2 and len(up.sent) == sent + 2 and up.sent[-1].get("seed") == cr.seed_for("t:1", 3)
                        and [bool(r["replayed"]) for r in made] == [True, True, False, False]
                        and cr.spent(made[-1]) > 0 and sum(cr.spent(r) for r in made[:2]) == 0)

            m = meter(up.url, tmp / "forced", stored=calls, live=True, force_at=2)
            harness(m.base_url, stream=stream)
            m.stop()
            ok &= check(f"{tag}: --force-at asks the provider from that call", m.at == 2 and m.why == "forced")
            up.server.shutdown()

    # The clock: held at the stored time during replay, running from there afterwards.
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        m = cr.CallMeter("http://127.0.0.1:9/v1", expected_model="coder")
        m.tree = tmp / "project"
        (tmp / "logs").mkdir()
        m.setup(tmp, stored=[dict(left=140), dict(left=100)])
        m.start_clock(10_000)
        held = (tmp / "logs" / "clock").read_text()
        m._set_clock()
        running = int((tmp / "logs" / "clock").read_text())
        ok &= check("the clock holds the stored time, then runs from it", held == "at 9860\n"
                    and abs(m.virtual_now() - 9860) < 2 and running < 0)
    print("all checks passed" if ok else "SOME CHECKS FAILED")
    raise SystemExit(0 if ok else 1)


if __name__ == "__main__":
    main()
