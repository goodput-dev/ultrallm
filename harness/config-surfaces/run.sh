#!/usr/bin/env bash
# Config-surfaces harness — exercises UltraLLM's major configuration surfaces.
# NOT part of the binary build. Reuses the already-built image (no recompile).
set -uo pipefail
cd "$(dirname "$0")"
IMG=litellm-compat-ultrallm:latest
DC="docker compose"
TMP=$(mktemp -d)
fails=0
pass(){ echo "PASS  $1"; }
fail(){ echo "FAIL  $1"; fails=$((fails+1)); }

docker image inspect "$IMG" >/dev/null 2>&1 || { echo "Image $IMG not found. Build it: docker build -t $IMG ../.."; exit 127; }

echo "== Binary / CLI surfaces =="
# ultrallm verify (provenance)
docker run --rm "$IMG" verify >"$TMP/verify.txt" 2>&1
grep -qiE "provenance|cosign|verify" "$TMP/verify.txt" && pass "ultrallm verify prints provenance guide" || fail "ultrallm verify"
# ultrallm doctor on a bad config -> non-zero + FAIL
timeout 60 docker run --rm -v "$PWD/doctor-bad-config.yaml:/c.yaml:ro" "$IMG" doctor --config /c.yaml >"$TMP/doctor.txt" 2>&1
dc=$?
if [ $dc -ne 0 ] && grep -qi "FAIL" "$TMP/doctor.txt"; then pass "ultrallm doctor flags FAIL + exits non-zero (wildcard CORS)"; else fail "ultrallm doctor (exit=$dc)"; fi
# --offline egress guard -> fails closed
timeout 60 docker run --rm -v "$PWD/offline-egress-config.yaml:/c.yaml:ro" "$IMG" server --config /c.yaml --offline >"$TMP/offline.txt" 2>&1
oc=$?
if [ $oc -ne 0 ] && grep -qiE "air-gapped|offline|egress|refus" "$TMP/offline.txt"; then pass "--offline fails closed on egress config (bucket_logging)"; else fail "--offline guard (exit=$oc)"; fi

echo
echo "== HTTP / live-server surfaces =="
cleanup(){ $DC down -v >/dev/null 2>&1 || true; rm -rf "$TMP"; }
trap cleanup EXIT
$DC up -d >/dev/null 2>&1
ok=0
for i in $(seq 1 40); do curl -fsS -m2 http://localhost:4000/health >/dev/null 2>&1 && { ok=1; break; }; sleep 2; done
if [ $ok -ne 1 ]; then echo "FAIL  ultrallm did not become healthy"; $DC logs --tail=40 ultrallm; exit 1; fi
python3 surfaces_test.py || fails=$((fails+1))

echo
if [ $fails -gt 0 ]; then echo "==== CONFIG SURFACES: $fails section(s) FAILED ===="; exit 1; fi
echo "==== CONFIG SURFACES: all sections passed ===="
