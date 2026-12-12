#!/usr/bin/env bash
# Optional drop-in compatibility harness runner. NOT part of the cargo build.
# Brings up mock-upstream + LiteLLM + UltraLLM, runs the compat checks, tears down.
set -euo pipefail
cd "$(dirname "$0")"

DC="docker compose"
command -v docker >/dev/null 2>&1 || { echo "docker is required"; exit 127; }
$DC version >/dev/null 2>&1 || DC="docker-compose"

cleanup() { echo "--- tearing down ---"; $DC down -v >/dev/null 2>&1 || true; }
trap cleanup EXIT

echo "--- building + starting services (first run builds UltraLLM; may take a while) ---"
$DC up -d --build

echo "--- waiting for gateways to become healthy ---"
# UltraLLM /health is public; LiteLLM's /health requires the master key, so probe its
# public liveness endpoint (/health/liveliness) instead.
for url in http://localhost:4000/health http://localhost:4001/health/liveliness; do
  for i in $(seq 1 60); do
    if curl -fsS -m 2 "$url" >/dev/null 2>&1; then echo "ready: $url"; break; fi
    sleep 2
    if [ "$i" -eq 60 ]; then echo "timeout waiting for $url"; $DC logs --tail=50; exit 1; fi
  done
done

echo "--- running compatibility checks ---"
python3 compat_test.py
