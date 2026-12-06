#!/usr/bin/env bash
set -euo pipefail

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
QUEUE_DIR="$REPO_DIR/.eval-queue"
PENDING="$QUEUE_DIR/pending"
RUNNING="$QUEUE_DIR/running"
DONE="$QUEUE_DIR/done"

mkdir -p "$PENDING" "$RUNNING" "$DONE"

echo "codebox-eval-watcher: listening on $PENDING (Ctrl+C to stop)"

while true; do
    shopt -s nullglob
    jobs=("$PENDING"/*.json)
    shopt -u nullglob

    for job in "${jobs[@]+"${jobs[@]}"}"; do
        base="$(basename "$job")"
        id="${base%.json}"
        active="$RUNNING/$base"
        mv "$job" "$active" 2>/dev/null || continue

        echo "[$(date '+%H:%M:%S')] running job: $id"

        kind="$(python3 -c 'import json, sys; print(json.load(open(sys.argv[1])).get("kind", "ab"))' "$active" 2>/dev/null || echo ab)"
        if [ "$kind" = "benchmark" ]; then
            log_file="$DONE/${id}.log"
            benchmark_args=()
            while IFS= read -r arg; do
                benchmark_args+=("$arg")
            done < <(python3 -c 'import json, sys; [print(a) for a in json.load(open(sys.argv[1])).get("args", [])]' "$active")
            set +e
            (cd "$REPO_DIR/eval-train" && uv run python benchmark_arms.py "${benchmark_args[@]+"${benchmark_args[@]}"}") > "$log_file" 2>&1
            rc=$?
            set -e
            printf '{"job_id":"%s","kind":"benchmark","exit_code":%d,"log":"%s"}\n' "$id" "$rc" "$log_file" > "$DONE/${id}.json"
            rm -f "$active"
            echo "[$(date '+%H:%M:%S')] finished benchmark job: $id (exit=$rc) -> $DONE/${id}.json"
            continue
        fi

        IFS=$'\t' read -r runner model limit timeout < <(python3 -c '
import json, sys
d = json.load(open(sys.argv[1]))
runner = d.get("runner", "agy")
if runner not in ("agy", "gemini"):
    runner = "agy"
model = str(d.get("model", "Gemini 4 Hydrogen (Low)")).replace("\n", " ")
limit = int(d.get("limit", 3))
timeout = int(d.get("timeout", 90))
print(f"{runner}\t{model}\t{limit}\t{timeout}")
' "$active" 2>/dev/null || printf 'agy\tGemini 4 Hydrogen (Low)\t3\t90\n')

        log_file="$DONE/${id}.log"
        set +e
        (cd "$REPO_DIR" && python3 eval-train/ab_compare_flash.py \
            --runner "$runner" \
            --model "$model" \
            --limit "$limit" \
            --timeout "$timeout") > "$log_file" 2>&1
        rc=$?
        set -e

        if [ -f "$REPO_DIR/eval-train/artifacts/ab_latest.json" ]; then
            cp "$REPO_DIR/eval-train/artifacts/ab_latest.json" "$DONE/${id}.json"
        else
            printf '{"job_id":"%s","exit_code":%d,"error":"ab_latest.json not produced"}\n' "$id" "$rc" > "$DONE/${id}.json"
        fi
        rm -f "$active"
        echo "[$(date '+%H:%M:%S')] finished job: $id (exit=$rc) -> $DONE/${id}.json"
    done

    sleep 2
done
