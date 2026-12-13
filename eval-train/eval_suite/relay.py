"""Container-side loopback transport. Only model requests cross the worker's stdio."""

import base64
import json
import os
import subprocess
import sys
import threading
from http.server import BaseHTTPRequestHandler, HTTPServer


class Relay(BaseHTTPRequestHandler):
    def do_POST(self):
        request = self.rfile.read(int(self.headers["Content-Length"]))
        print(json.dumps([self.path, base64.b64encode(request).decode()]), flush=True)
        status, content_type, body = json.loads(sys.stdin.readline())
        data = base64.b64decode(body)
        self.send_response(status)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


def main():
    server = HTTPServer(("127.0.0.1", 0), Relay)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    os.environ["CODEBOX_BASE_URL"] = f"http://127.0.0.1:{server.server_port}/v1"
    prompts = json.loads(sys.stdin.readline())
    args = [
        "/worker/rig",
        "--mode",
        "write",
        "--provider",
        "openai",
        "--model",
        sys.argv[1],
        "--trace-out",
        "/work/logs/trace.jsonl",
        "--no-session-log",
        *sys.argv[2:],
    ]
    with open("/work/logs/output.jsonl", "w") as out:
        if len(prompts) == 1:
            return subprocess.call(
                [*args, "--json", "-p", prompts[0]], stdin=subprocess.DEVNULL, stdout=out
            )
        proc = subprocess.Popen(
            [*args, "--session-jsonl"], text=True, stdin=subprocess.PIPE, stdout=subprocess.PIPE
        )
        for index, prompt in enumerate(prompts):
            print(json.dumps(prompt), file=proc.stdin, flush=True)
            reply = proc.stdout.readline()
            if not reply:
                return 1
            json.loads(reply)
            out.write(reply)
            if index + 1 < len(prompts):
                print(json.dumps(["checkpoint", index]), flush=True)
                if sys.stdin.readline().strip() != "continue":
                    return 1
        proc.stdin.close()
        return proc.wait()


if __name__ == "__main__":
    sys.exit(main())
