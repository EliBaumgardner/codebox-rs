#!/usr/bin/env python3
"""Phase 5 check (guide/generation-cost.md): does the local server give the same reply to the same request with
the same seed, with its prompt cache on and off, and different replies without a seed?

    seed_probe.py REQUEST.json [REQUEST.json ...] --url http://127.0.0.1:8080/v1 --model coder --key FILE

Each REQUEST is a stored kernel request (reach_kernel record --keep-requests). For each it sends, with a
reply cap of --tokens:
  seeded, cache on, twice     same seed both times; the second call reuses the cached prefix
  seeded, cache off, once     same seed, prefix recomputed
  unseeded, twice             the baseline: how often two plain draws agree
and prints, per request, whether each pair of replies is identical and the length of their common prefix.
Run it while nothing else uses the server: batching with other requests can change the arithmetic.
"""

import argparse
import json
from pathlib import Path
import urllib.request


def call(url, key, body):
    req = urllib.request.Request(url.rstrip("/") + "/chat/completions", data=json.dumps(body).encode(),
                                 headers={"Authorization": "Bearer " + key, "Content-Type": "application/json"})
    with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(req, timeout=900) as r:
        m = json.load(r)["choices"][0]["message"]
    return (m.get("reasoning_content") or "") + "\x00" + (m.get("content") or "") + "\x00" + \
        json.dumps(m.get("tool_calls") or [], sort_keys=True)


def common(a, b):
    n = 0
    for x, y in zip(a, b):
        if x != y:
            break
        n += 1
    return n


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("requests", nargs="+", type=Path)
    ap.add_argument("--url", default="http://127.0.0.1:8080/v1")
    ap.add_argument("--model", default="coder")
    ap.add_argument("--key", type=Path, required=True)
    ap.add_argument("--tokens", type=int, default=400)
    ap.add_argument("--seed", type=int, default=424242)
    args = ap.parse_args()
    key = args.key.read_text().strip()
    rows = []
    for path in args.requests:
        req = json.loads(path.read_text())
        req = req.get("body", req)
        base = {k: v for k, v in req.items() if k not in ("stream", "stream_options")}
        base.update(model=args.model, max_tokens=args.tokens, stream=False)
        seeded = dict(base, seed=args.seed)
        a = call(args.url, key, dict(seeded, cache_prompt=True))
        b = call(args.url, key, dict(seeded, cache_prompt=True))
        c = call(args.url, key, dict(seeded, cache_prompt=False))
        u1 = call(args.url, key, dict(base, cache_prompt=True))
        u2 = call(args.url, key, dict(base, cache_prompt=True))
        row = dict(request=str(path), temperature=req.get("temperature"),
                   seeded_cached_same=a == b, seeded_cache_off_same=a == c, unseeded_same=u1 == u2,
                   prefix=dict(seeded_cached=common(a, b), seeded_cache_off=common(a, c), unseeded=common(u1, u2)),
                   length=len(a))
        rows.append(row)
        print(json.dumps(row), flush=True)
    print(json.dumps(dict(requests=len(rows),
                          seeded_cached_same=sum(r["seeded_cached_same"] for r in rows),
                          seeded_cache_off_same=sum(r["seeded_cache_off_same"] for r in rows),
                          unseeded_same=sum(r["unseeded_same"] for r in rows))))


if __name__ == "__main__":
    main()
