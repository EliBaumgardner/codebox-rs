"""Send one metered request through the evaluator's desktop provider path."""

import json
import os
import urllib.request

from eval_suite.token_proxy import TokenAllocationProxy


def main():
    if os.getenv("CODEBOX_EVAL_DESKTOP") != "1":
        raise SystemExit("Run with CODEBOX_EVAL_DESKTOP=1 as the evaluator account.")
    with TokenAllocationProxy(
        "http://127.0.0.1:8080/v1", expected_model="coder", max_output_tokens=128,
        context_window=16384, token_limit=16384,
    ) as proxy:
        body = {
            "model": "coder",
            "messages": [{"role": "user", "content": "Reply with the single word READY."}],
            "stream": True,
        }
        request = urllib.request.Request(
            proxy.base_url + "/chat/completions",
            data=json.dumps(body).encode(),
            headers={"Authorization": "Bearer local", "Content-Type": "application/json"},
        )
        client = urllib.request.build_opener(urllib.request.ProxyHandler({}))
        with client.open(request, timeout=190) as response:
            events = response.read().splitlines()
        records = proxy.snapshot_records()
        if proxy.blocked or len(records) != 1 or b"data: [DONE]" not in events:
            raise SystemExit("Incomplete model stream")
        record = records[0]
        if not record.usage_observed or record.status_code != 200 or record.model != "coder":
            raise SystemExit("Missing usage or unexpected model")
        print(
            json.dumps(
                {
                    "model": record.model,
                    "prompt_tokens": record.provider_prompt_tokens,
                    "completion_tokens": record.provider_completion_tokens,
                }
            )
        )


if __name__ == "__main__":
    main()
