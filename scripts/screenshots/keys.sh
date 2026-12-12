#!/usr/bin/env bash
# Virtual key with a budget: create a user and a key, attach a daily budget to the key,
# spend it through the gateway, and watch requests get refused once it runs out.
source "$(dirname "$0")/lib.sh"

start_simllm
start_ultrallm "$WORK/server.log"
API="http://127.0.0.1:$PORT"
H=(-H "Authorization: Bearer $MASTER_KEY" -H 'Content-Type: application/json')
BUDGET="${KEYS_BUDGET:-0.00024}"
OUT="$WORK/keys.ansi"
{
  prompt "curl -s localhost:$PORT/admin/users -H \"Authorization: Bearer \$MASTER_KEY\" \\"
  printf '\033[1m%s\033[0m\n' "    -d '{\"email\":\"search@acme.test\",\"username\":\"search\",\"password\":\"…\"}' | jq -c '.data | {id, email}'"
  USER_JSON=$(curl -s "$API/admin/users" "${H[@]}" \
    -d '{"email":"search@acme.test","username":"search","password":"Search-team-2026!"}')
  echo "$USER_JSON" | jq -C -c '.data | {id, email}'
  USER_ID=$(echo "$USER_JSON" | jq -r .data.id)

  prompt "curl -s localhost:$PORT/admin/api-keys -H \"Authorization: Bearer \$MASTER_KEY\" \\"
  printf '\033[1m%s\033[0m\n' "    -d '{\"user_id\":\"'\$USER_ID'\",\"key_name\":\"search-team\",\"permissions\":[\"chat_completions\"]}' | jq '.data | {id, key_name, key}'"
  KEY_JSON=$(curl -s "$API/admin/api-keys" "${H[@]}" \
    -d "{\"user_id\":\"$USER_ID\",\"key_name\":\"search-team\",\"permissions\":[\"chat_completions\"]}")
  echo "$KEY_JSON" | jq -C '.data | {id, key_name, key}'
  KEY_ID=$(echo "$KEY_JSON" | jq -r .data.id)
  KEY=$(echo "$KEY_JSON" | jq -r .data.key)

  prompt "curl -s localhost:$PORT/admin/budgets -H \"Authorization: Bearer \$MASTER_KEY\" \\"
  printf '\033[1m%s\033[0m\n' "    -d '{\"limit_type\":\"api_key\",\"entity_id\":\"'\$KEY_ID'\",\"limit_amount\":$BUDGET,\"period\":\"daily\"}' | jq -c '.data | {limit_amount, period}'"
  curl -s "$API/admin/budgets" "${H[@]}" \
    -d "{\"limit_type\":\"api_key\",\"entity_id\":\"$KEY_ID\",\"limit_amount\":$BUDGET,\"period\":\"daily\"}" \
    | jq -C -c '.data | {limit_amount, period}'

  prompt "for i in 1 2 3 4 5 6 7; do curl -s localhost:$PORT/v1/chat/completions -H \"Authorization: Bearer \$KEY\" \\"
  printf '\033[1m%s\033[0m\n' "    -d '{\"model\":\"gpt-4o-mini\",\"max_tokens\":5,\"messages\":[…]}' | jq -c '{tokens: .usage.total_tokens, error: .error.code}'; done"
  for _ in $(seq 7); do
    curl -s "$API/v1/chat/completions" -H "Authorization: Bearer $KEY" -H 'Content-Type: application/json' \
      -d '{"model":"gpt-4o-mini","max_tokens":5,"messages":[{"role":"user","content":"Hi"}]}' \
      | jq -C -c '{tokens: .usage.total_tokens, error: .error.code}'
  done

  prompt "curl -s localhost:$PORT/admin/budgets -H \"Authorization: Bearer \$MASTER_KEY\" | jq -c '.data[] | {limit_amount, current_spend}'"
  curl -s "$API/admin/budgets" "${H[@]}" | jq -C -c '.data[] | {limit_amount, current_spend}'
} > "$OUT"
shot -o "$ASSETS/virtual-keys.png" -t "ultrallm: a virtual key with a budget" --cols 136 --max-lines 50 --ansi "$OUT"
