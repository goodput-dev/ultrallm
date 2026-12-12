# LiteLLM Compatibility Guide

This document provides a comprehensive reference for LiteLLM compatibility in UltraLLM. UltraLLM is designed to be a **drop-in replacement** for LiteLLM Proxy — the same OpenAI-compatible API, faster — with the Day-2 trust layer regulated organizations require.

## Why migrate now

On **24 March 2026**, a malicious `litellm` release was published to PyPI via a compromised maintainer account that bypassed CI/CD. The payload harvested credentials and moved laterally inside Kubernetes; the blast radius spanned the package's ~95M monthly downloads, with named enterprise victims and a national-CERT advisory. Follow-on critical CVEs (including an unauth RCE chain) landed on the CISA KEV list. The root cause is structural: a large Python dependency tree installed directly into production has an enormous, hard-to-attest attack surface.

UltraLLM is the same OpenAI-compatible API, built so that class of incident is *structurally* much harder:

- a **single, signed, dependency-light Rust binary** (no dependency tree to swap) — every release is cosign-signed, SBOM'd, and SLSA-attested ([Provenance](security/provenance.md));
- **tamper-evident audit lineage** you can hand an auditor ([Audit Lineage](security/audit-lineage.md));
- **FIPS** and **air-gapped, no-phone-home** operation ([FIPS](security/fips.md), [Air-Gap](security/air-gap.md));
- **secure-by-default** with a one-command audit (`ultrallm doctor` — see [Hardening](security/hardening.md)).

And the governance LiteLLM gates behind its Enterprise tier (virtual keys, per-key budgets/quotas) stays in the **free core**. Migration is config-compatible — your existing `litellm_config.yaml` works as-is.

## Prove it: the compatibility harness

An **optional** drop-in compatibility harness lives at `harness/litellm-compat/`. It runs **both** gateways (UltraLLM and LiteLLM) against a shared mock upstream and diffs their responses, asserting matching status codes, `chat.completion` response shape, and a compatible `/v1/models` payload. It is pure Docker + Python stdlib, lives outside the binary build, and is not compiled into or required by `cargo build` / `cargo test`.

```bash
cd harness/litellm-compat
./run.sh        # up → wait → diff responses → tear down
```

Covered surface today: `/v1/chat/completions` (non-streaming) and `/v1/models`. See `harness/litellm-compat/README.md`.

## Overview

UltraLLM supports LiteLLM's configuration format and provides compatible API endpoints. This means existing LiteLLM configurations can work with minimal or no modification.

## Configuration Compatibility

### Fully Compatible Sections

| Section | Description | Compatibility |
|---------|-------------|---------------|
| `model_list` | Model routing configuration | 100% compatible |
| `litellm_settings` | Global proxy behavior | 100% compatible |
| `general_settings` | Server-level settings | Compatible (see notes) |
| `router_settings` | Load balancing/failover | Compatible (UltraLLM adds `semantic_routing`) |
| `guardrails` | Content safety rules | 100% compatible |
| `callbacks` | Logging integrations | 100% compatible |
| `secrets` | Secrets management | 100% compatible |

### UltraLLM Extensions

UltraLLM adds optional sections using the `ultrallm_` prefix:

| Section | Description | LiteLLM Equivalent |
|---------|-------------|-------------------|
| `ultrallm_database` | Database connection | `general_settings.database_url` (simplified) |
| `ultrallm_server` | Server configuration | CLI flags in LiteLLM |
| `ultrallm_auth` | Authentication settings | `general_settings.master_key` (partial) |
| `ultrallm_plugins` | Plugin system | Not in LiteLLM |
| `ultrallm_sso` | SAML/OIDC SSO | LiteLLM Enterprise only |

### Migration from LiteLLM

Your existing LiteLLM config works as-is:

```yaml
# This LiteLLM config works directly in UltraLLM
model_list:
  - model_name: "gpt-4"
    litellm_params:
      model: "openai/gpt-4"
      api_key: "os.environ/OPENAI_API_KEY"

general_settings:
  master_key: "sk-your-master-key"
  database_url: "postgresql://user:pass@localhost/db"

litellm_settings:
  drop_params: true
  num_retries: 3
```

### UltraLLM-Extended Config Example

```yaml
# Full UltraLLM config with extensions
model_list:
  - model_name: "gpt-4"
    litellm_params:
      model: "openai/gpt-4"
      api_key: "${OPENAI_API_KEY}"

general_settings:
  master_key: "${MASTER_KEY}"

# Optional UltraLLM extensions
ultrallm_database:
  db_type: "postgres"
  url: "${DATABASE_URL}"
  pool:
    max_connections: 20

ultrallm_server:
  host: "0.0.0.0"
  port: 4000
  enable_swagger: true
  trusted_proxies:
    - "10.0.0.0/8"
    - "172.16.0.0/12"

ultrallm_auth:
  jwt_secret: "${JWT_SECRET}"
  admin_bootstrap_mode: "token"  # Secure bootstrap

router_settings:
  routing_strategy: "latency-based-routing"
  # UltraLLM extension: semantic routing
  ultrallm_semantic_routing:
    enabled: true
    embedding:
      provider: "local"
      model: "all-MiniLM-L6-v2"
```

## Environment Variables

| Variable | LiteLLM | UltraLLM | Status |
|----------|---------|----------|--------|
| `MASTER_KEY` | Yes | Yes | Fully compatible |
| `LITELLM_MASTER_KEY` | Yes | Yes | Supported as alias |
| `DATABASE_URL` | Yes | Yes | Fully compatible |
| `LITELLM_DATABASE_URL` | Yes | Yes | Supported as alias |
| `HOST` / `LITELLM_HOST` | Yes | Yes | Fully compatible |
| `PORT` / `LITELLM_PORT` | Yes | Yes | Fully compatible |
| `JWT_SECRET` | No | Yes | UltraLLM-only |
| `ULTRALLM_BOOTSTRAP_TOKEN` | No | Yes | UltraLLM-only (for secure admin bootstrap) |

### Environment Variable Precedence

UltraLLM checks environment variables in this order (highest priority first):

1. Standard names: `MASTER_KEY`, `DATABASE_URL`, `HOST`, `PORT`
2. LiteLLM names: `LITELLM_MASTER_KEY`, `LITELLM_DATABASE_URL`, `LITELLM_HOST`, `LITELLM_PORT`
3. UltraLLM names (deprecated): `ULTRALLM_MASTER_KEY`, `SERVER_HOST`, `SERVER_PORT`

## CLI Arguments

| Argument | LiteLLM | UltraLLM | Status |
|----------|---------|----------|--------|
| `--config` / `-c` | Yes | Yes | Fully compatible |
| `--host` | Yes | Yes | Fully compatible |
| `--port` / `-p` | Yes | Yes | Fully compatible |
| `--debug` | Yes | Yes | Fully compatible |
| `--detailed_debug` | Yes | Yes | Fully compatible |
| `--health` | Yes | Yes | Fully compatible |
| `--test` | Yes | Yes | Fully compatible |
| `--num_workers` | Yes | Partial | Use `TOKIO_WORKER_THREADS` env var |
| `--dev` | No | Yes | UltraLLM-only |

### CLI Override Priority

(Highest to lowest):
1. CLI arguments (`--host`, `--port`)
2. Environment variables (`HOST`, `PORT`, `LITELLM_HOST`, `LITELLM_PORT`)
3. Config file values
4. Defaults

## API Endpoints

### OpenAI-Compatible (Both)

| Endpoint | Status |
|----------|--------|
| `POST /v1/chat/completions` | Compatible |
| `POST /v1/completions` | Compatible |
| `POST /v1/embeddings` | Compatible |
| `POST /v1/rerank` | Compatible |
| `GET /v1/models` | Compatible |
| `POST /v1/moderations` | Compatible |
| `POST /v1/audio/speech` | Compatible |
| `POST /v1/images/generations` | Compatible |
| `POST /v1/audio/transcriptions` | Compatible |
| `POST /v1/files` | Compatible |
| `POST /v1/batches` | Compatible |

### LiteLLM-Compatible Management Endpoints

| LiteLLM Path | UltraLLM Path | Status |
|--------------|---------------|--------|
| `/key/generate` | `/key/generate`, `/admin/api-keys` | Both work |
| `/key/info` | `/key/info`, `/admin/api-keys` | Both work |
| `/key/update` | `/key/update` | Compatible |
| `/key/delete` | `/key/delete`, `/admin/api-keys/:id` | Both work |
| `/user/new` | `/user/new`, `/auth/register` | Both work |
| `/user/info` | `/user/info`, `/admin/users` | Both work |
| `/user/update` | `/user/update`, `/admin/users/:id` | Both work |
| `/user/delete` | `/user/delete`, `/admin/users/:id` | Both work |
| `/health` | `/health` | Compatible |
| `/health/readiness` | `/health/readiness`, `/ready` | Both work |
| `/health/liveliness` | `/health/liveliness` | Compatible |
| `/health/services` | `/health/services` | Compatible |
| `/health/deployments` | `/health/deployments` | UltraLLM-only (model health) |
| `/cache/ping` | `/cache/ping` | Compatible |
| `/cache/delete` | `/cache/delete` | Compatible |

## Providers

UltraLLM supports **100+ providers** (104 today), covering all major LiteLLM providers:

### Core Providers (26)

| Provider | Model Prefix | Description |
|----------|--------------|-------------|
| OpenAI | `openai/` | GPT-4, GPT-3.5, o1, DALL-E |
| Azure OpenAI | `azure/` | Azure-hosted OpenAI models |
| Anthropic | `anthropic/` | Claude 3.5, Claude 3 |
| Groq | `groq/` | Ultra-fast inference |
| Mistral | `mistral/` | Mistral, Mixtral models |
| Cohere | `cohere/` | Command, Embed models |
| Perplexity | `perplexity/` | Online LLMs with search |
| Together AI | `together_ai/` | Open-source model hosting |
| Replicate | `replicate/` | ML model marketplace |
| Anyscale | `anyscale/` | Ray-based inference |
| Fireworks AI | `fireworks_ai/` | Fast open-source inference |
| AI21 | `ai21/` | Jamba, Jurassic models |
| OpenRouter | `openrouter/` | Multi-provider gateway |
| DeepInfra | `deepinfra/` | Serverless inference |
| Ollama | `ollama/` | Local model serving |
| vLLM | `vllm/` | High-throughput serving |
| Vertex AI | `vertex_ai/` | Google Cloud AI |
| Bedrock | `bedrock/` | AWS foundation models |
| Databricks | `databricks/` | Unity Catalog models |
| Voyage | `voyage/` | Embedding models |
| NVIDIA NIM | `nvidia_nim/` | NVIDIA inference |
| HuggingFace | `huggingface/` | Inference Endpoints |
| SageMaker | `sagemaker/` | AWS ML hosting |
| Cloudflare | `cloudflare/` | Workers AI |
| DeepSeek | `deepseek/` | DeepSeek models |
| xAI | `xai/` | Grok models |

### Custom Providers (5)

| Provider | Model Prefix | Description |
|----------|--------------|-------------|
| Google AI Studio | `google_ai_studio/`, `gemini/` | Gemini models |
| Writer | `writer/`, `palmyra/` | Palmyra models |
| Zhipu | `zhipu/`, `chatglm/` | ChatGLM models |
| Aleph Alpha | `aleph_alpha/`, `luminous/` | Luminous models |
| Qianfan | `qianfan/`, `ernie/` | Baidu ERNIE models |

### OpenAI-Compatible Providers (31 base + 34 extended = 65)

**Base OpenAI-Compatible:**

| Provider | Model Prefix | Description |
|----------|--------------|-------------|
| Cerebras | `cerebras/` | Wafer-scale inference |
| OctoAI | `octoai/` | Efficient model serving |
| SambaNova | `sambanova/` | Dataflow architecture |
| Qwen/DashScope | `qwen/`, `dashscope/` | Alibaba Qwen models |
| Moonshot/Kimi | `moonshot/`, `kimi/` | Long-context models |
| Baichuan | `baichuan/` | Chinese LLM |
| MiniMax | `minimax/` | Chinese LLM |
| Yi/01.AI | `yi/`, `01ai/` | Yi models |
| Lepton AI | `lepton/` | Serverless inference |
| Baseten | `baseten/` | ML infrastructure |
| Upstage | `upstage/`, `solar/` | Solar models |
| Reka AI | `reka/` | Multimodal models |
| Jina AI | `jina/` | Embeddings/reranking |
| LM Studio | `lm_studio/` | Local inference |
| TGI | `tgi/` | HuggingFace TGI |
| Xinference | `xinference/` | Distributed inference |
| LocalAI | `local_ai/` | Local model server |
| Hyperbolic | `hyperbolic/` | Decentralized inference |
| Novita AI | `novita/` | Multi-model platform |
| FriendliAI | `friendliai/` | Optimized inference |
| Lambda AI | `lambda/` | GPU cloud |
| NLP Cloud | `nlpcloud/` | NLP API |
| Nebius | `nebius/` | European cloud |
| Scaleway | `scaleway/` | French cloud |
| OVHCloud | `ovhcloud/` | European cloud |
| AI71 | `ai71/`, `falcon/` | UAE Falcon models |
| Volcano Engine | `volcano/`, `bytedance/` | ByteDance cloud |
| RunPod | `runpod/` | Serverless GPU |
| Modal | `modal/` | Serverless ML |
| SiliconFlow | `siliconflow/` | Chinese inference |
| Generic | `openai_compatible/` | Any OpenAI-compatible |

**Phase 1 Quick-Win Providers:**

| Provider | Model Prefix | Description |
|----------|--------------|-------------|
| Featherless AI | `featherless/` | Open-source hosting |
| Glhf | `glhf/` | Open-source hosting |
| Inference.net | `inference_net/` | Serverless inference |
| Cloudflare Gateway | `cloudflare_gateway/` | AI Gateway |
| LlamaCpp | `llamacpp/` | Local llama.cpp |
| Predibase | `predibase/` | LoRA fine-tuning |
| Helicone | `helicone/` | Observability gateway |
| Anyscale v2 | `anyscale_v2/` | Ray endpoints |
| Groq Whisper | `groq_whisper/` | Audio transcription |
| Together Turbo | `together_turbo/` | Enhanced models |
| Fireworks Function | `fireworks_function/` | Function calling |
| OpenAI Realtime | `openai_realtime/` | WebSocket API |
| Cohere Command R+ | `cohere_command_r_plus/` | Enterprise retrieval |
| Azure AI Studio | `azure_ai_studio/` | Unified Azure AI |

**Phase 2 Regional Providers:**

| Provider | Model Prefix | Region | Description |
|----------|--------------|--------|-------------|
| Sarvam.ai | `sarvam/` | India | Indian languages |
| G42 AI | `g42/` | UAE | Sovereign cloud |
| Cohere EU | `cohere_eu/` | EU | EU data residency |
| Azure EU | `azure_eu/` | EU | EU Azure endpoints |
| Yandex GPT | `yandex_gpt/`, `yandex/` | Russia/EU | Russian language |
| Tencent Hunyuan | `tencent_hunyuan/`, `hunyuan/` | China | Tencent cloud |
| NAVER HyperCLOVA | `naver_hyperclova/`, `hyperclova/` | Korea | Korean language |
| Kakao Brain | `kakao_brain/`, `kakao/` | Korea | Korean AI |
| SeaLLMs | `seallms/` | SE Asia | Southeast Asian languages |
| Baidu ERNIE | `baidu_ernie/`, `ernie_bot/` | China | Enhanced ERNIE |
| SenseTime | `sensetime/`, `sensenova/` | China | Vision + LLM |
| BytePlus | `byteplus/` | Global | ByteDance international |

### Multi-Modal Providers (12)

| Provider | Model Prefix | Modality | Description |
|----------|--------------|----------|-------------|
| Stability AI | `stability_ai/` | Image | Stable Diffusion |
| Fal AI | `fal_ai/`, `fal/` | Image | FLUX, fast generation |
| ElevenLabs | `elevenlabs/` | TTS | Voice synthesis |
| Deepgram | `deepgram/` | STT | Speech recognition |
| Black Forest Labs | `black_forest_labs/`, `bfl/` | Image | FLUX direct |
| Recraft | `recraft/` | Image | Design-focused |
| PlayHT | `playht/` | TTS | Voice cloning |
| AssemblyAI | `assemblyai/` | STT | Enterprise transcription |
| Cartesia | `cartesia/` | TTS | Low-latency streaming |
| Azure Speech | `azure_speech/` | TTS+STT | Microsoft Speech |
| Google Speech | `google_speech/` | STT | Google Cloud Speech |
| Hume AI | `hume_ai/`, `hume/` | Emotion | Emotionally intelligent AI |

### Enterprise Providers (4 providers)

| Provider | Model Prefix | Auth | Description |
|----------|--------------|------|-------------|
| IBM WatsonX | `watsonx/` | IAM OAuth | IBM foundation models (Granite, Llama) |
| Snowflake Cortex | `snowflake/` | JWT | Snowflake-hosted LLMs (Mistral, Llama) |
| Salesforce Einstein | `salesforce/` | OAuth | Einstein GPT for CRM |
| Oracle OCI GenAI | `oracle_oci/` | OCI Sig V4 | Oracle Cloud (Cohere, Meta models) |

### Future Providers (Roadmap)

| Provider | Type | Status |
|----------|------|--------|
| SAP AI Hub | Enterprise | Future |
| DataRobot | ML Platform | Future |
| RunwayML | Video | Future |
| Triton Inference | Infrastructure | Phase 5 |
| Ray Serve | Infrastructure | Phase 5 |

## Feature Comparison

| Feature | LiteLLM | UltraLLM | Notes |
|---------|---------|----------|-------|
| Response caching | Yes | Yes | Compatible |
| Redis caching | Yes | Yes | Compatible |
| Semantic caching | Yes | Yes | Compatible |
| Rate limiting | Yes | Yes | Compatible |
| Budget tracking | Yes | Yes | Compatible |
| Per-key budgets | Yes | Yes | Compatible |
| Per-user budgets | Yes | Yes | Compatible |
| Langfuse callbacks | Yes | Yes | Compatible |
| **LangSmith callbacks** | Yes | Yes | Compatible |
| OpenTelemetry | Yes | Yes | Compatible |
| Datadog | Yes | Yes | Compatible |
| Sentry | Yes | Yes | Compatible |
| **S3/GCS bucket logging** | Yes | Yes | Compatible |
| **Semantic routing** | No | Yes | UltraLLM-only |
| **Plugin system** | No | Yes | UltraLLM-only |
| **SAML SSO** | Enterprise | Yes | UltraLLM-only |
| **OIDC SSO** | Enterprise | Yes | UltraLLM-only |

## Security Differences

### Admin Bootstrap

LiteLLM allows the first registered user to become admin automatically. UltraLLM provides more secure options:

```yaml
ultrallm_auth:
  # Options: "disabled", "token", "first_user", "master_key_only"
  admin_bootstrap_mode: "token"
```

- **disabled** (default): No automatic admin creation
- **token**: Require `ULTRALLM_BOOTSTRAP_TOKEN` for first admin
- **first_user**: Legacy LiteLLM behavior (not recommended)
- **master_key_only**: Only master key can create admins

### Trusted Proxies

UltraLLM validates X-Forwarded-For headers to prevent IP spoofing:

```yaml
ultrallm_server:
  trusted_proxies:
    - "10.0.0.0/8"
    - "172.16.0.0/12"
    - "192.168.0.0/16"
  trusted_proxy_hops: 1
```

### Credential Sanitization

Database URLs are automatically sanitized in logs:
```
postgresql://user:password@host:5432/db
→ postgresql://***:***@host:5432/db
```

## Migration Checklist

1. **Config File**: Your existing LiteLLM config should work as-is
2. **Environment Variables**: `MASTER_KEY` and `DATABASE_URL` are compatible
3. **API Endpoints**: All OpenAI-compatible endpoints work
4. **Management API**: Use `/key/*`, `/user/*` paths or UltraLLM `/admin/*` paths

## Known Limitations

1. **Video Generation**: RunwayML not yet implemented
2. **Infrastructure Providers**: Triton Inference, Ray Serve planned for Phase 5
3. **Remaining Enterprise**: SAP AI Hub, DataRobot planned for future

## Per-Request Cache Controls

UltraLLM supports per-request cache controls via HTTP headers:

| Header | Description |
|--------|-------------|
| `Cache-Control: no-cache` | Skip cache read, force fresh response |
| `Cache-Control: no-store` | Skip cache write, don't cache response |
| `Cache-Control: max-age=N` | Custom TTL in seconds |
| `x-cache-ttl: N` | Custom TTL in seconds (alias) |
| `x-litellm-cache-ttl: N` | LiteLLM-compatible custom TTL |

Example:
```bash
curl -X POST http://localhost:4000/v1/chat/completions \
  -H "Authorization: Bearer sk-..." \
  -H "Cache-Control: no-cache" \
  -H "x-cache-ttl: 120" \
  -d '{"model": "gpt-4", "messages": [...]}'
```

## Background Health Checks

Enable background health monitoring by setting in config:

```yaml
general_settings:
  background_health_checks: true
  health_check_interval: 60  # seconds
```

View deployment health via `/health/deployments` endpoint.

## Getting Help

- [UltraLLM Documentation](./index.md)
- [GitHub Issues](https://github.com/your-org/ultrallm/issues)
- [LiteLLM Documentation](https://docs.litellm.ai/) (for LiteLLM-specific features)
