#!/usr/bin/env bash
# Audit lineage (BSL-1.1 enterprise build): send chat completions, verify the hash chain
# with GET /admin/audit/verify, then alter one stored record and verify again.
#
# Needs an enterprise build: cargo build --release --features full,enterprise
# (point ULTRALLM_BIN at it). The licence is a throwaway one signed by a key generated
# here and trusted through ULTRALLM_LICENSE_PUBKEY, which is how self-hosted signing
# works (see docs/AUDIT_LINEAGE.md). Needs python3 with the `cryptography` package.
source "$(dirname "$0")/lib.sh"

python3 - "$WORK" <<'PY'
import base64, json, sys, os
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from cryptography.hazmat.primitives import serialization
work = sys.argv[1]
b64 = lambda b: base64.urlsafe_b64encode(b).rstrip(b"=").decode()
sk = Ed25519PrivateKey.generate()
pub = sk.public_key().public_bytes(serialization.Encoding.Raw, serialization.PublicFormat.Raw)
payload = json.dumps({"subject": "screenshot", "features": ["audit"],
                      "issued_at": "2026-01-01T00:00:00Z", "expires_at": None, "tier": "dev"}).encode()
open(f"{work}/license.pub", "w").write(pub.hex())
open(f"{work}/license.tok", "w").write(b64(payload) + "." + b64(sk.sign(payload)))
open(f"{work}/audit-seed.hex", "w").write(os.urandom(32).hex())
PY
export ULTRALLM_LICENSE_PUBKEY="$(cat "$WORK/license.pub")"
export ULTRALLM_LICENSE_FILE="$WORK/license.tok"
export ULTRALLM_AUDIT_SIGNING_KEY_FILE="$WORK/audit-seed.hex"

start_simllm
start_ultrallm "$WORK/server.log"
API="http://127.0.0.1:$PORT"
OUT="$WORK/audit.ansi"
{
  prompt "ultrallm server --config config.yaml      # enterprise build, licence granting \"audit\""
  server_log "$WORK/server.log" | grep -E 'Audit lineage enabled' \
    | sed -E 's/ultrallm::proxy::server::router/ultrallm/'
  echo
  prompt "for i in 1 2 3; do curl -s localhost:$PORT/v1/chat/completions -H \"Authorization: Bearer \$MASTER_KEY\" -d '{\"model\":\"gpt-4o-mini\",...}' >/dev/null; done"
  for _ in 1 2 3; do
    curl -s -o /dev/null "$API/v1/chat/completions" -H "Authorization: Bearer $MASTER_KEY" -H 'Content-Type: application/json' \
      -d '{"model":"gpt-4o-mini","max_tokens":8,"messages":[{"role":"user","content":"Hi"}]}'
  done
  sleep 1 # the signer writes asynchronously
  prompt "curl -s localhost:$PORT/admin/audit/verify -H \"Authorization: Bearer \$MASTER_KEY\" | jq -c"
  curl -s "$API/admin/audit/verify" -H "Authorization: Bearer $MASTER_KEY" | jq -C -c
  echo
  printf '\033[2m%s\033[0m\n' "# now change one stored record behind the gateway's back"
  SQL="UPDATE audit_lineage SET event_json = replace(event_json, 'gpt-4o-mini', 'gpt-4') WHERE seq = 2"
  prompt "python3 -c 'import sqlite3, sys; db = sqlite3.connect(\"ultrallm.db\"); db.execute(sys.argv[1]); db.commit()' \"$SQL\""
  (cd "$WORK" && python3 -c 'import sqlite3, sys; db = sqlite3.connect("ultrallm.db"); db.execute(sys.argv[1]); db.commit()' "$SQL")
  prompt "curl -s localhost:$PORT/admin/audit/verify -H \"Authorization: Bearer \$MASTER_KEY\" | jq -c"
  curl -s "$API/admin/audit/verify" -H "Authorization: Bearer $MASTER_KEY" | jq -C -c
} > "$OUT"
shot -o "$ASSETS/audit-verify.png" -t "ultrallm: audit lineage verify" --cols 150 --max-lines 30 --ansi "$OUT"
