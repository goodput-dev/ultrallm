#!/usr/bin/env bash
# Hero: start the gateway in front of simllm, send a chat completion through it, and
# show the gateway's routing log line for that request.
source "$(dirname "$0")/lib.sh"

start_simllm
start_ultrallm "$WORK/server.log"
OUT="$WORK/hero.ansi"
{
  prompt "ultrallm server --config config.yaml --port $PORT        # model_list points at simllm"
  server_log "$WORK/server.log" \
    | grep -E 'Starting UltraLLM proxy server$|migrations completed|Metrics service|proxy server on|Models configured|Authentication' \
    | sed -E 's/ultrallm::proxy::(server|database::migrations|metrics)/ultrallm/'
  echo
  prompt "curl -s localhost:$PORT/v1/chat/completions -H \"Authorization: Bearer \$MASTER_KEY\" \\"
  printf '\033[1m%s\033[0m\n' "    -d '{\"model\":\"gpt-4o-mini\",\"max_tokens\":12,\"messages\":[{\"role\":\"user\",\"content\":\"Hi\"}]}' | jq -c '{model, usage: .usage | {prompt_tokens, completion_tokens, total_tokens}}'"
  curl -s "http://127.0.0.1:$PORT/v1/chat/completions" -H "Authorization: Bearer $MASTER_KEY" \
    -H 'Content-Type: application/json' \
    -d '{"model":"gpt-4o-mini","max_tokens":12,"messages":[{"role":"user","content":"Hi"}]}' \
    | jq -C -c '{model, usage: .usage | {prompt_tokens, completion_tokens, total_tokens}}'
  sleep 0.3
  echo
  printf '\033[2m%s\033[0m\n' "# gateway log for that request:"
  server_log "$WORK/server.log" | grep -E 'Request succeeded' | tail -n 1 \
    | sed -E 's/ultrallm::proxy::router/ultrallm/'
} > "$OUT"
shot -o "$ASSETS/hero.png" -t "ultrallm" --cols 160 --max-lines 40 --ansi "$OUT"
