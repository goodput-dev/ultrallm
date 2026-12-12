#!/usr/bin/env bash
# Chat completion through the gateway to simllm: one plain request, then the same request
# streamed over SSE, showing the raw chunks as they arrive.
source "$(dirname "$0")/lib.sh"

start_simllm
start_ultrallm "$WORK/server.log"
API="http://127.0.0.1:$PORT"
OUT="$WORK/streaming.ansi"
{
  prompt "curl -s localhost:$PORT/v1/chat/completions -H \"Authorization: Bearer \$MASTER_KEY\" \\"
  printf '\033[1m%s\033[0m\n' "    -d '{\"model\":\"gpt-4o-mini\",\"max_tokens\":16,\"messages\":[{\"role\":\"user\",\"content\":\"Say hello\"}]}' | jq '{model, content: .choices[0].message.content, usage}'"
  curl -s "$API/v1/chat/completions" -H "Authorization: Bearer $MASTER_KEY" -H 'Content-Type: application/json' \
    -d '{"model":"gpt-4o-mini","max_tokens":16,"messages":[{"role":"user","content":"Say hello"}]}' \
    | jq -C '{model, content: .choices[0].message.content, usage}'
  echo
  prompt "curl -sN localhost:$PORT/v1/chat/completions -H \"Authorization: Bearer \$MASTER_KEY\" \\"
  printf '\033[1m%s\033[0m\n' "    -d '{\"model\":\"gpt-4o-mini\",\"stream\":true,\"max_tokens\":8,\"messages\":[{\"role\":\"user\",\"content\":\"Say hello\"}]}' | cut -c1-104"
  curl -sN "$API/v1/chat/completions" -H "Authorization: Bearer $MASTER_KEY" -H 'Content-Type: application/json' \
    -d '{"model":"gpt-4o-mini","stream":true,"max_tokens":8,"messages":[{"role":"user","content":"Say hello"}]}' \
    | grep -v '^$' | cut -c1-104
} > "$OUT"
shot -o "$ASSETS/chat-streaming.png" -t "ultrallm: chat completion and SSE streaming" --cols 146 --max-lines 40 --ansi "$OUT"
