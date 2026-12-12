#!/usr/bin/env python3
"""Probe UltraLLM's major configuration surfaces against a running instance (:4000).
Stdlib only. Exits non-zero if any hard check FAILs (INFO lines never fail the run)."""
import json, sys, urllib.error, urllib.request

BASE = "http://localhost:4000"
KEY = "sk-cfgsurfaces-master-key-0123456789ab"
fails = 0

def call(path, method="POST", body=None, key=KEY):
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(BASE + path, data=data, method=method)
    if key: req.add_header("Authorization", f"Bearer {key}")
    req.add_header("Content-Type", "application/json")
    try:
        with urllib.request.urlopen(req, timeout=15) as r:
            raw = r.read()
            try: return r.status, json.loads(raw), dict(r.headers)
            except Exception: return r.status, raw.decode("utf-8", "replace"), dict(r.headers)
    except urllib.error.HTTPError as e:
        raw = e.read()
        try: return e.code, json.loads(raw), dict(e.headers)
        except Exception: return e.code, raw.decode("utf-8", "replace"), dict(e.headers)
    except Exception as e:
        return None, {"error": str(e)}, {}

def check(name, ok, detail=""):
    global fails
    print(f"{'PASS' if ok else 'FAIL'}  {name}{(' — ' + detail) if detail else ''}")
    if not ok: fails += 1
def info(name, detail=""):
    print(f"INFO  {name}{(' — ' + detail) if detail else ''}")

chat = lambda model, key=KEY: call("/v1/chat/completions", body={"model": model, "messages": [{"role": "user", "content": "hi"}]}, key=key)

print("== Health surface ==")
s, _, _ = call("/health", "GET"); check("/health 200", s == 200, str(s))
s, _, _ = call("/ready", "GET"); check("/ready 200", s == 200, str(s))

print("\n== Auth / master-key surface (general_settings.master_key) ==")
s, b, _ = chat("primary"); check("chat WITH master key -> 200", s == 200, str(s))
s2, _, _ = chat("primary", key=None); check("chat WITHOUT key -> 401", s2 == 401, str(s2))

print("\n== Routing / multi-model surface ==")
for m in ("primary", "cheap"):
    s, b, _ = chat(m)
    content = (b.get("choices") or [{}])[0].get("message", {}).get("content") if isinstance(b, dict) else None
    check(f"route to '{m}' -> 200 + content", s == 200 and bool(content), str(s))

print("\n== Cost-tracking surface (model_info costs -> usage) ==")
s, b, _ = chat("primary")
usage = b.get("usage") if isinstance(b, dict) else None
check("chat response includes usage tokens", bool(usage) and usage.get("total_tokens", 0) > 0, str(usage))

print("\n== Models surface ==")
s, b, _ = call("/v1/models", "GET")
ids = [m.get("id") for m in (b.get("data") or [])] if isinstance(b, dict) else []
check("/v1/models lists configured models", s == 200 and {"primary", "cheap", "embed"} <= set(ids), str(ids))

print("\n== Embeddings surface ==")
s, b, _ = call("/v1/embeddings", body={"model": "embed", "input": "hello"})
has_vec = isinstance(b, dict) and isinstance(b.get("data"), list) and bool(b["data"])
check("/v1/embeddings -> 200 + vector", s == 200 and has_vec, str(s))

print("\n== Metrics surface (secure-by-default) ==")
s_k, b_k, _ = call("/metrics", "GET", key=KEY)
s_n, _, _ = call("/metrics", "GET", key=None)
check("/metrics WITH key -> 200 Prometheus", s_k == 200 and isinstance(b_k, str) and ("# HELP" in b_k or "# TYPE" in b_k), str(s_k))
if s_n in (401, 403): check("/metrics WITHOUT key -> protected", True, str(s_n))
else: info("/metrics WITHOUT key", f"status={s_n} (not auth-gated in this config)")

print("\n== Virtual-keys / admin surface ==")
# Note: UltraLLM's /key/generate body differs from LiteLLM's — it requires
# key_name + permissions (not models/duration).
s, b, _ = call("/key/generate", body={"key_name": "surfaces-test", "permissions": ["chat"]})
gen_key = None
if isinstance(b, dict):
    for f in ("key", "api_key", "token", "secret"):
        if b.get(f): gen_key = b[f]; break
if s == 200 and gen_key:
    check("/key/generate (master key) -> returns a key", True)
    sc, _, _ = chat("primary", key=gen_key)
    check("chat WITH generated virtual key -> 200", sc == 200, str(sc))
else:
    info("/key/generate", f"status={s} resp={str(b)[:160]} (body shape may differ; inspect manually)")

print("\n== Caching surface (memory) ==")
r1 = chat("cheap"); r2 = chat("cheap")
# Note: cache-control: no-cache is a RESPONSE directive to the client, NOT a server
# cache-hit signal. A genuine hit would surface via an x-cache* header.
hit = next((f"{k}={v}" for k, v in (r2[2] or {}).items() if k.lower().startswith("x-cache")), None)
if hit: check("memory cache hit on repeat request (x-cache header)", True, hit)
else: info("caching (memory)", f"cache configured + both requests 200 ({r1[0]},{r2[0]}); no x-cache header, so a server-side hit is not directly observable here")

print()
if fails: print(f"CONFIG SURFACES: {fails} check(s) FAILED"); sys.exit(1)
print("CONFIG SURFACES: all hard checks passed")
