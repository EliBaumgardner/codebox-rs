#!/usr/bin/env bash
# Builds the codebox-bridge MCP server and installs it as ~/.local/bin/codebox-bridge-mcp.
# Gemini's sandbox for local MCP servers may block a command under ~/Documents, where this
# repository lives, so the binary is copied rather than linked. Register the printed path in
# Gemini under Settings > Connected Apps > Custom > Local MCP, named codebox-bridge
# (docs/BRIDGE_NEON_PROMPT.md).
set -euo pipefail

repo_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
install_dir="${CODEBOX_BRIDGE_MCP_DIR:-$HOME/.local/bin}"
target="$install_dir/codebox-bridge-mcp"

cargo build --release --manifest-path "$repo_dir/Cargo.toml" -p codebox-bridge-mcp --bin codebox-bridge-mcp
mkdir -p "$install_dir"
install -m 0755 "$repo_dir/target/release/codebox-bridge-mcp" "$target"

handshake='{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}
{"jsonrpc":"2.0","id":2,"method":"tools/list"}'
if ! printf '%s\n' "$handshake" | "$target" | grep -q '"submit_reply"'; then
  echo "install-bridge-mcp: $target did not list submit_reply" >&2
  exit 1
fi
echo "installed: $target"
echo "Gemini command: $target"
