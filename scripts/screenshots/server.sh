#!/usr/bin/env bash
# Server startup: the gateway's full startup log (migrations, metrics, bind address,
# configuration summary), then the health and models endpoints.
source "$(dirname "$0")/lib.sh"

start_simllm
start_ultrallm "$WORK/server.log"
API="http://127.0.0.1:$PORT"
OUT="$WORK/server.ansi"
{
  prompt "ultrallm server --config config.yaml --port $PORT"
  # Everything up to the first request; the temp-dir database path is shortened.
  server_log "$WORK/server.log" | sed -E -e "s#$WORK/##g" -e 's/ultrallm::proxy::/ultrallm::/'
  echo
  prompt "curl -s localhost:$PORT/health | jq -c"
  curl -s "$API/health" | jq -C -c
  prompt "curl -s localhost:$PORT/v1/models -H \"Authorization: Bearer \$MASTER_KEY\" | jq -c '[.data[].id]'"
  curl -s "$API/v1/models" -H "Authorization: Bearer $MASTER_KEY" | jq -C -c '[.data[].id]'
} > "$OUT"
shot -o "$ASSETS/server.png" -t "ultrallm server" --cols 150 --max-lines 40 --ansi "$OUT"
