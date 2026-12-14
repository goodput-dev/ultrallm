#!/usr/bin/env bash
# Regenerate every capture in docs/assets/ (the README and the docs site use them).
# Needs: target/release/ultrallm (or ULTRALLM_BIN), a simllm release build next to this
# repo (or SIMLLM_BIN), curl, jq, script(1), python3, node, `npm ci` in ui/, and the
# playwright npm package on NODE_PATH. Ports 59081 (simllm), 59400 (ultrallm) and
# 59410 (admin UI) by default; see lib.sh to override.
# The admin UI is captured from ui/ unless UI_DIR points at another built checkout.
# audit-verify.png needs an enterprise build: set ULTRALLM_ENTERPRISE_BIN to a binary
# built with `cargo build --release --features full,enterprise`; it is skipped otherwise.
set -euo pipefail
cd "$(dirname "$0")/../.."
[ -x "${ULTRALLM_BIN:-target/release/ultrallm}" ] || cargo build --release
[ -d ui/dist ] || (cd ui && npx vite build)
bash scripts/screenshots/hero.sh
bash scripts/screenshots/server.sh
bash scripts/screenshots/streaming.sh
bash scripts/screenshots/doctor.sh
bash scripts/screenshots/keys.sh
bash scripts/screenshots/cli.sh
bash scripts/screenshots/ui.sh
if [ -n "${ULTRALLM_ENTERPRISE_BIN:-}" ]; then
  ULTRALLM_BIN="$ULTRALLM_ENTERPRISE_BIN" bash scripts/screenshots/audit.sh
else
  echo "skipping audit.sh: set ULTRALLM_ENTERPRISE_BIN to an enterprise build" >&2
fi
