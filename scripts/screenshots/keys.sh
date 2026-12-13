#!/usr/bin/env bash
# Virtual key with a budget: generate a key limited to one model with a daily budget,
# spend it through the gateway, and watch requests get refused once it runs out.
# The key is shown masked; KEYS_BUDGET sets the budget (default: about four requests).
source "$(dirname "$0")/lib.sh"

start_simllm
start_ultrallm "$WORK/server.log"
API="http://127.0.0.1:$PORT"
H=(-H "Authorization: Bearer $MASTER_KEY" -H 'Content-Type: application/json')
BUDGET="${KEYS_BUDGET:-0.00002}"
OUT="$WORK/keys.ansi"
{
  prompt "curl -s localhost:$PORT/key/generate -H \"Authorization: Bearer \$MASTER_KEY\" \\"
  printf '\033[1m%s\033[0m\n' "    -d '{\"key_alias\":\"search-team\",\"models\":[\"gpt-4o-mini\"],\"max_budget\":$BUDGET,\"budget_duration\":\"1d\"}'"
  KEY_JSON=$(curl -s "$API/key/generate" "${H[@]}" \
    -d "{\"key_alias\":\"search-team\",\"models\":[\"gpt-4o-mini\"],\"max_budget\":$BUDGET,\"budget_duration\":\"1d\"}")
  KEY=$(echo "$KEY_JSON" | jq -r .key)
  echo "$KEY_JSON" | mask_keys | jq -C '{key, key_alias, models, max_budget, budget_duration}'

  prompt "for i in \$(seq 6); do curl -s localhost:$PORT/v1/chat/completions -H \"Authorization: Bearer \$KEY\" \\"
  printf '\033[1m%s\033[0m\n' "    -d '{\"model\":\"gpt-4o-mini\",\"max_tokens\":5,\"messages\":[…]}' | jq -c '{tokens: .usage.total_tokens, error: .error.message}'; sleep 1.2; done"
  for i in $(seq 6); do
    curl -s "$API/v1/chat/completions" -H "Authorization: Bearer $KEY" -H 'Content-Type: application/json' \
      -d "{\"model\":\"gpt-4o-mini\",\"max_tokens\":5,\"messages\":[{\"role\":\"user\",\"content\":\"Summarise ticket $i\"}]}" \
      | jq -C -c '{tokens: .usage.total_tokens, error: .error.message}'
    sleep 1.2
  done

  prompt "curl -s -G localhost:$PORT/key/info --data-urlencode \"key=\$KEY\" -H \"Authorization: Bearer \$MASTER_KEY\" | jq -c '.info | {key_alias, spend, max_budget}'"
  curl -s -G "$API/key/info" --data-urlencode "key=$KEY" -H "Authorization: Bearer $MASTER_KEY" | jq -C -c '.info | {key_alias, spend, max_budget}'
} > "$OUT"
shot -o "$ASSETS/virtual-keys.png" -t "ultrallm: a virtual key with a budget" --cols 140 --max-lines 50 --ansi "$OUT"
