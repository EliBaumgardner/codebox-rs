# How desktop replies return to CodeBox

The [bridge driver](../../crates/codebox-rig-adapter/src/bridge_driver.rs) creates a pending turn with an ID. The desktop application receives a request through the configured nudge. A reply can arrive over the local HTTP endpoint or through the configured response file.

The [reply tool](../../crates/codebox-bridge-mcp/src/lib.rs) exposes `submit_reply`. It checks the loopback destination and sends the answer for that turn. After success it can wait briefly for the next request. A follow-up can therefore reach the desktop agent without another window operation.

## Diagnosing a stalled turn

1. Confirm the session and pending turn ID. A stale file must not satisfy a newer request.
2. Distinguish failure to deliver the nudge from rejection of a reply. Read the rejection reason before retrying.
3. On the remote route check the [Mac client](../../scripts/codebox-link), [PC forwarder](../../scripts/codebox-forward) and [display requirements](../../docs/BRIDGE_NEON_PROMPT.md#display-sleep-and-screen-lock). A responsive socket does not establish desktop focus.

[Reply tests](../../crates/codebox-rig-adapter/tests/bridge_mcp_reply.rs), [Provider routing](providers.md), [Map](README.md)
