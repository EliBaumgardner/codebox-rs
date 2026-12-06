#!/usr/bin/env bash
set -euo pipefail

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ENV_FILE="$REPO_DIR/.env"
GITIGNORE="$REPO_DIR/.gitignore"

touch "$GITIGNORE"
grep -qxF '.env' "$GITIGNORE" || echo '.env' >> "$GITIGNORE"

KEY="${GEMINI_API_KEY:-${GOOGLE_API_KEY:-}}"

if [ -z "$KEY" ]; then
    KEY="$(grep -hroE '(GEMINI_API_KEY|GOOGLE_API_KEY)=[^"'\''[:space:]]+' \
        "$HOME/.zshrc" "$HOME/.zshenv" "$HOME/.bash_profile" "$HOME/.bashrc" "$HOME/.gemini/.env" 2>/dev/null \
        | head -n 1 | cut -d= -f2- || true)"
fi

if [ -z "$KEY" ] && [ -f "$HOME/.gemini/settings.json" ]; then
    KEY="$(python3 -c '
import json, sys
try:
    data = json.load(open(sys.argv[1]))
    for k in ("GEMINI_API_KEY", "GOOGLE_API_KEY", "apiKey"):
        v = data.get(k) or (data.get("env") or {}).get(k)
        if isinstance(v, str) and v.strip():
            print(v.strip())
            break
except Exception:
    pass
' "$HOME/.gemini/settings.json" 2>/dev/null || true)"
fi

if [ -z "$KEY" ]; then
    echo "No GEMINI_API_KEY found in your shell profiles or ~/.gemini/ (your Gemini CLI likely uses OAuth)."
    echo "Get a key at https://aistudio.google.com/apikey and paste it below (input is hidden):"
    printf "GEMINI_API_KEY: "
    read -rs KEY
    echo
fi

if [ -z "$KEY" ]; then
    echo "Aborted: no key provided." >&2
    exit 1
fi

printf 'GEMINI_API_KEY=%s\n' "$KEY" > "$ENV_FILE"
chmod 600 "$ENV_FILE"
echo "Saved GEMINI_API_KEY to $ENV_FILE (gitignored, mode 600)."
