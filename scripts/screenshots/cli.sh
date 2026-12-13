#!/usr/bin/env bash
# CLI: `ultrallm --help` and `ultrallm server --help`, then the admin commands against a
# SQLite database (no server needed). The created key is shown masked.
source "$(dirname "$0")/lib.sh"

OUT="$WORK/cli-help.ansi"
{
  prompt "ultrallm --version"
  "$BIN" --version
  prompt "ultrallm --help"
  "$BIN" --help
  echo
  prompt "ultrallm server --help"
  "$BIN" server --help
} > "$OUT"
shot -o "$ASSETS/cli-help.png" -t "ultrallm --help" --cols 120 --max-lines 70 --ansi "$OUT"

OUT="$WORK/admin-cli.ansi"
{
  prompt "export ULTRALLM_CONFIG=config.yaml        # the admin commands read its database section"
  prompt "ultrallm admin create-user --email ops@example.com --username ops --password '…' --admin"
  (cd "$WORK" && "$BIN" admin create-user --email ops@example.com --username ops \
    --password "Ops-$(head -c 6 /dev/urandom | od -An -tx1 | tr -d ' \n')" --admin 2>&1)
  prompt "ultrallm admin create-api-key --user-email ops@example.com --name ops-laptop"
  (cd "$WORK" && "$BIN" admin create-api-key --user-email ops@example.com --name ops-laptop 2>&1) | mask_keys
  prompt "ultrallm admin list-users"
  (cd "$WORK" && "$BIN" admin list-users 2>&1)
  prompt "ultrallm admin list-api-keys"
  (cd "$WORK" && "$BIN" admin list-api-keys 2>&1) | mask_keys
} > "$OUT"
shot -o "$ASSETS/admin-cli.png" -t "ultrallm admin" --cols 120 --max-lines 40 --ansi "$OUT"
