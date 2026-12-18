"""Regression checks for the fresh panel, permitted operations and bounded worker."""
import json
import pytest

from build_luna_panel import build, EXPOSED
from luna import cli_host, protocol


def test_exposure_is_disjoint_and_seed_preserves_blocks(tmp_path):
    old=build(tmp_path/"v1",original=True)
    exposed={s["task"] for s in protocol.schedule(old,20261216)[:36]}
    assert exposed==EXPOSED
    new=build(tmp_path/"v2")
    assert not (exposed & {t["id"] for t in new})
    assert len({t["id"] for t in new} - {t["id"] for t in old})==12
    assert len(protocol.schedule(new,20261217))==432


def test_current_catalog_limits_worker_actions():
    preamble="## Workspace Tools\nUse this set.\nResponse format.\nOnly these tools.\n"
    for name in ("load_tools","read","write","edit","shell"):
        prompt=preamble+f"- {name}(path) description\n\n### Turn 1\n- missing()\n"
        req={"prompt":prompt,"files":{"a.hpp":"actual revision"}}
        rendered,schema=cli_host.worker_prompt(req)
        assert "actual revision" in rendered
        variants=schema["properties"]["operations"]["items"]["anyOf"]
        assert len(variants)==1 and variants[0]["properties"]["name"]["enum"]==[name]


def test_typed_argument_roundtrip():
    src='const char* c=R"(data)";\n'
    args={"path":"core.hpp","content":src}
    data={"text":"proposed edit","operations":[{"name":"write","arguments":args}]}
    parsed=json.loads(cli_host.decode_action(json.dumps(data)))
    assert parsed["tool_calls"][0]["arguments"]==args
    with pytest.raises(ValueError):
        cli_host.decode_action('{"text":"bad","operations":[{"name":"read","arguments":7}]}')
