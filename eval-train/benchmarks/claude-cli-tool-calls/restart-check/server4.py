import json,sys,os
log=open(os.environ["MCPLOG"],"a")
def send(o): sys.stdout.write(json.dumps(o)+"\n"); sys.stdout.flush()
for line in sys.stdin:
    m=json.loads(line); log.write(line); log.flush()
    if "id" not in m: continue
    meth=m["method"]
    if meth=="initialize": send({"jsonrpc":"2.0","id":m["id"],"result":{"protocolVersion":m["params"]["protocolVersion"],"capabilities":{"tools":{}},"serverInfo":{"name":"codebox","version":"1"}}})
    elif meth=="tools/list": send({"jsonrpc":"2.0","id":m["id"],"result":{"tools":[{"name":"read","description":"Read a text file","inputSchema":{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}},{"name":"search","description":"Search file contents with a regular expression","inputSchema":{"type":"object","properties":{"pattern":{"type":"string"}},"required":["pattern"]}}]}})
    elif meth=="tools/call": send({"jsonrpc":"2.0","id":m["id"],"result":{"content":[{"type":"text","text":"pub fn util() -> u32 { 5 }\n"}]}})
    else: send({"jsonrpc":"2.0","id":m["id"],"error":{"code":-32601,"message":"no"}})
