#!/usr/bin/env bash
# Admin UI: generate some traffic through the gateway, then screenshot the Vue admin UI
# (login, dashboard, users, API keys, request logs, health, webhooks,
# playground) with Playwright. Needs a built UI
# (`npm ci && npx vite build` in ui/, or in UI_DIR) and the playwright npm package on
# NODE_PATH. UI_DIR defaults to ui/ in this checkout.
source "$(dirname "$0")/lib.sh"
UI_PORT="${ULTRALLM_SHOT_UI_PORT:-59410}"
UI_DIR="${UI_DIR:-$ROOT/ui}"
export ULTRALLM_SHOT_PORT="$PORT" ULTRALLM_SHOT_UI_PORT="$UI_PORT"

start_simllm
start_ultrallm "$WORK/server.log"
API="http://127.0.0.1:$PORT"
H=(-H "Authorization: Bearer $MASTER_KEY" -H 'Content-Type: application/json')
ADMIN_EMAIL="admin@example.com"
ADMIN_PASSWORD="Admin-demo-$(head -c 6 /dev/urandom | od -An -tx1 | tr -d ' \n')"

curl -fs "$API/admin/users" "${H[@]}" \
  -d "{\"email\":\"$ADMIN_EMAIL\",\"username\":\"admin\",\"password\":\"$ADMIN_PASSWORD\",\"is_admin\":true}" >/dev/null

# Three teams, each with its own user, key and daily budget, sending different traffic.
for team in search support analytics; do
  uid=$(curl -fs "$API/admin/users" "${H[@]}" \
    -d "{\"email\":\"$team@example.com\",\"username\":\"$team\",\"password\":\"Team-$team-2026!\"}" | jq -r .data.id)
  kj=$(curl -fs "$API/admin/api-keys" "${H[@]}" \
    -d "{\"user_id\":\"$uid\",\"key_name\":\"$team-prod\",\"permissions\":[\"chat_completions\"]}")
  key=$(echo "$kj" | jq -r .data.key)
  curl -fs "$API/admin/budgets" "${H[@]}" \
    -d "{\"limit_type\":\"api_key\",\"entity_id\":\"$(echo "$kj" | jq -r .data.id)\",\"limit_amount\":5,\"period\":\"daily\"}" >/dev/null
  case $team in search) n=14 model=gpt-4o-mini max=120;; support) n=9 model=gpt-4o-mini max=800;; *) n=5 model=gpt-4o-mini max=120;; esac
  for _ in $(seq "$n"); do
    curl -s -o /dev/null "$API/v1/chat/completions" -H "Authorization: Bearer $key" -H 'Content-Type: application/json' \
      -d "{\"model\":\"$model\",\"max_tokens\":$((RANDOM % max + 20)),\"messages\":[{\"role\":\"user\",\"content\":\"Summarise ticket $RANDOM\"}]}"
  done
done
# A request for a model that is not configured, so the logs show a failure too.
curl -s -o /dev/null "$API/v1/chat/completions" "${H[@]}" \
  -d '{"model":"claude-3-opus","messages":[{"role":"user","content":"Hi"}]}'

# A webhook with a signing secret, which the UI shows masked.
curl -fs -o /dev/null "$API/admin/webhooks" "${H[@]}" \
  -d "{\"url\":\"https://hooks.example.com/ultrallm\",\"secret\":\"whsec-$(head -c 16 /dev/urandom | od -An -tx1 | tr -d ' \n')\",\"events\":[\"budget_exceeded\",\"rate_limit_exceeded\"]}"

(cd "$UI_DIR" && exec node node_modules/vite/bin/vite.js preview --config "$ROOT/scripts/screenshots/vite.preview.mjs") >"$WORK/ui.log" 2>&1 &
PIDS+=($!)
wait_http "http://127.0.0.1:$UI_PORT/"
node "$ROOT/scripts/screenshots/ui.cjs" "http://127.0.0.1:$UI_PORT" "$ASSETS" "$ADMIN_EMAIL" "$ADMIN_PASSWORD"
