#!/usr/bin/env bash
# ultrallm doctor against the capture config (no server needed).
source "$(dirname "$0")/lib.sh"

OUT="$WORK/doctor.ansi"
{
  prompt "ultrallm doctor --config config.yaml"
  (cd "$WORK" && "$BIN" doctor --config config.yaml) || true
  prompt "echo \$?"
  (cd "$WORK" && "$BIN" doctor --config config.yaml >/dev/null 2>&1; echo $?)
} > "$OUT"
shot -o "$ASSETS/doctor.png" -t "ultrallm doctor" --cols 110 --max-lines 30 --ansi "$OUT"
