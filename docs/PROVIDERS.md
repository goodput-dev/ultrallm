# Providers

How a LiteLLM `model_list` deployment reaches its provider in ultrallm, and
what is tested. Every row marked "tested" has a wiremock test of the
provider's documented wire format that runs the real proxy in-process
(`tests/provider_openai_compat_test.rs`, `tests/provider_native_test.rs`,
`tests/provider_vertex_test.rs`).

```yaml
model_list:
  - model_name: claude
    litellm_params:
      model: anthropic/claude-sonnet-4-5-20250929
      api_key: os.environ/ANTHROPIC_API_KEY
      timeout: 120          # seconds, applies to the upstream call
  - model_name: llama
    litellm_params:
      model: hosted_vllm/Qwen/Qwen2.5-7B-Instruct
      api_base: http://vllm:8000/v1
```

## Resolution

- The provider comes from `custom_llm_provider` if set, else the model prefix
  (`openai/`, `azure/`, `anthropic/`, `bedrock/`, `vertex_ai/`, `gemini/`,
  `groq/`, `mistral/`, `cohere/`, `cohere_chat/`, `together_ai/`,
  `fireworks_ai/`, `deepseek/`, `xai/`, `openrouter/`, `ollama/`,
  `ollama_chat/`, `hosted_vllm/`, `vllm/`, ...).
- The provider's own prefix is stripped once and the rest is the upstream
  model: `openrouter/anthropic/claude-3.5-sonnet` is sent to OpenRouter as
  `anthropic/claude-3.5-sonnet`. The client-facing `model_name` is never sent
  upstream.
- `openai/<anything>` with an `api_base` works with any OpenAI-compatible
  server (no key needed unless the server wants one).
- Unset `api_key` / `api_base` / `api_version` / AWS / Vertex settings are read
  from the provider's standard environment variables (below).

## Request handling

- Every OpenAI chat parameter the client sends is forwarded (`response_format`,
  `seed`, `n`, `logprobs`, `top_logprobs`, `user`, `parallel_tool_calls`,
  `max_completion_tokens`, `reasoning_effort`, `stream_options`, `logit_bias`,
  `modalities`, `audio`, `prediction`, `service_tier`, ...). Proxy-only keys
  (`metadata`, `tags`, `fallbacks`, `num_retries`, `mock_response`, `caching`,
  credentials) are never sent upstream. Native providers map the parameters
  they understand. `drop_params` is not implemented: OpenAI-compatible
  upstreams receive every parameter.
- `timeout` (seconds) bounds a non-streaming upstream call (default 600 s).
  `stream_timeout` (else `timeout`) bounds the wait for a stream's first
  response; the stream itself is not cut.
- `extra_headers` / `headers` are sent on every upstream request;
  `organization` becomes `OpenAI-Organization`.
- Upstream errors keep their HTTP status (400, 401, 403, 404, 408, 409, 413,
  422, 429; 5xx stay 5xx; timeouts are 408) in the OpenAI error shape
  `{"error": {"message", "type", "param", "code"}}`. Context-window errors get
  `code: context_length_exceeded`, content-policy errors
  `code: content_policy_violation`.

## Providers

| Provider | Prefix | Chat | Stream | Embeddings | Rerank | Auth / endpoint | Env vars |
|---|---|---|---|---|---|---|---|
| OpenAI / any OpenAI-compatible | `openai/`, `custom_openai/` | tested | tested | tested | – | Bearer, `api_base` | OPENAI_API_KEY, OPENAI_API_BASE / OPENAI_BASE_URL, OPENAI_ORGANIZATION |
| Azure OpenAI | `azure/` | tested | tested | tested | – | `api-key` or Entra ID Bearer (`azure_ad_token`); `{api_base}/openai/deployments/{deployment}/...?api-version=` (default `2025-02-01-preview`) | AZURE_API_KEY, AZURE_API_BASE, AZURE_API_VERSION, AZURE_AD_TOKEN |
| Anthropic | `anthropic/` | tested | tested | – | – | `x-api-key`, `anthropic-version: 2023-06-01`; `api_base` with or without `/v1` | ANTHROPIC_API_KEY, ANTHROPIC_API_BASE |
| AWS Bedrock | `bedrock/`, `bedrock/converse/`, `bedrock/invoke/` | tested (Converse; invoke for `anthropic.*`) | tested (ConverseStream) | tested (Titan, Cohere) | – | SigV4 (or Bedrock API key as Bearer); `aws_bedrock_runtime_endpoint` / `api_base` | AWS_ACCESS_KEY_ID, AWS_SECRET_ACCESS_KEY, AWS_SESSION_TOKEN, AWS_REGION_NAME / AWS_REGION, AWS_BEDROCK_RUNTIME_ENDPOINT, AWS_BEARER_TOKEN_BEDROCK |
| Vertex AI | `vertex_ai/` | tested (Gemini via the OpenAI-compatible endpoint; Claude via `rawPredict`) | tested (Gemini, Claude `streamRawPredict`) | tested (`:predict`) | – | service-account JSON (`vertex_credentials`, inline or file path) exchanged for a cached OAuth token, `authorized_user` refresh token, or a static access token as `api_key`; `{location}-aiplatform.googleapis.com` (`aiplatform.googleapis.com` for `global`), `api_base` overrides | VERTEXAI_PROJECT / VERTEX_PROJECT / GOOGLE_CLOUD_PROJECT, VERTEXAI_LOCATION / VERTEX_LOCATION, VERTEXAI_CREDENTIALS / GOOGLE_APPLICATION_CREDENTIALS |
| Gemini (AI Studio) | `gemini/` | tested | via OpenAI SSE | tested | – | OpenAI-compatible endpoint `.../v1beta/openai/`, Bearer | GEMINI_API_KEY, GEMINI_API_BASE |
| Cohere | `cohere_chat/`, `cohere/` | tested (v2) | tested | tested (v2) | tested (v2) | Bearer, `https://api.cohere.com` | COHERE_API_KEY, CO_API_KEY |
| Ollama | `ollama_chat/`, `ollama/` | tested (`/api/chat`) | tested (NDJSON) | tested (`/api/embed`) | – | none (Bearer if `api_key`), default `http://localhost:11434` | OLLAMA_API_BASE, OLLAMA_API_KEY |
| vLLM | `hosted_vllm/`, `vllm/` | tested | via OpenAI SSE | OpenAI-compatible | – | optional Bearer, `api_base` | HOSTED_VLLM_API_BASE, HOSTED_VLLM_API_KEY |
| Groq | `groq/` | tested | tested | – | – | Bearer | GROQ_API_KEY, GROQ_API_BASE |
| Mistral | `mistral/` | tested | OpenAI SSE | OpenAI-compatible | – | Bearer | MISTRAL_API_KEY, MISTRAL_API_BASE |
| DeepSeek | `deepseek/` | tested | OpenAI SSE | – | – | Bearer | DEEPSEEK_API_KEY, DEEPSEEK_API_BASE |
| xAI | `xai/` | tested | OpenAI SSE | – | – | Bearer | XAI_API_KEY, XAI_API_BASE |
| Fireworks AI | `fireworks_ai/` | tested | OpenAI SSE | OpenAI-compatible | – | Bearer | FIREWORKS_AI_API_KEY, FIREWORKS_API_KEY, FIREWORKS_AI_API_BASE |
| OpenRouter | `openrouter/` | tested | OpenAI SSE | – | – | Bearer | OPENROUTER_API_KEY, OR_API_KEY, OPENROUTER_API_BASE |
| Together AI | `together_ai/` | tested | OpenAI SSE | OpenAI-compatible | tested (`/v1/rerank`) | Bearer | TOGETHERAI_API_KEY, TOGETHER_AI_API_KEY, TOGETHER_API_KEY |
| Voyage AI | `voyage/` | – | – | tested (`input_type`, `dimensions` → `output_dimension`) | tested (`top_n` → `top_k`) | Bearer, `https://api.voyageai.com/v1` | VOYAGE_API_KEY |
| Jina AI | `jina_ai/`, `jina/` | – | – | OpenAI-compatible | tested | Bearer, `https://api.jina.ai/v1` | JINA_AI_API_KEY, JINA_API_KEY |

"OpenAI SSE" / "OpenAI-compatible": the provider uses the same tested
OpenAI-compatible code path as the tested rows, but has no provider-specific
test of its own.

Other registered providers (perplexity, deepinfra, nvidia_nim, cerebras,
sambanova, ...) are not covered by these tests.

## Embeddings and rerank

`/v1/embeddings` forwards `encoding_format`, `dimensions`, `user` and any
other non-proxy key (`input_type`, `task_type`, ...). Rerank is served at
`/rerank`, `/v1/rerank` and `/v2/rerank` with the Cohere / LiteLLM body
(`query`, `documents`, `top_n`, `return_documents`, plus provider keys such
as `rank_fields` or `max_tokens_per_doc`). Responses are normalised to
`{id, results: [{index, relevance_score, document?}], meta}`. Upstream
errors keep their status (`tests/provider_embed_rerank_test.rs`).

## Images and audio

`/v1/images/generations`, `/v1/audio/speech`, `/v1/audio/transcriptions` and
`/v1/audio/translations` resolve `model` against the `model_list` (like
chat) and call the deployment's provider through the router, so retries,
fallbacks and per-deployment keys apply. Every OpenAI parameter the client
sends is forwarded and the deployment sets the model. Speech returns the
upstream audio bytes and content type; transcriptions return the upstream
body as is (JSON, text, SRT or VTT). Upstream errors keep their status and
error code (for example `content_policy_violation`).

Supported providers: OpenAI (and any `openai/` + `api_base` server), Azure
OpenAI (`/openai/deployments/{deployment}/images/generations`,
`audio/speech`, `audio/transcriptions`, `audio/translations`) and the
OpenAI-compatible providers (Groq, Together, Fireworks, ...). Tested in
`tests/provider_media_test.rs`: OpenAI and Azure images, OpenAI speech,
OpenAI / Groq transcriptions (multipart) and Azure translations. Other
providers answer `501` for these endpoints.

## Known gaps

- Vertex AI: no metadata-server / workload-identity credentials (use a key
  file or an access token); Gemini uses the OpenAI-compatible endpoint, not
  native `generateContent`; Model Garden models other than Gemini / Claude
  go through the OpenAI-compatible endpoint untested.
- Bedrock: `invoke/` streaming, non-Anthropic `invoke/` bodies, guardrails,
  AWS profiles / role assumption / web identity.
- Ollama: `ollama/` uses `/api/chat` like `ollama_chat/` (LiteLLM uses
  `/api/generate` for `ollama/`).
- `drop_params` is not implemented.
- Images / audio: no Bedrock, Vertex (Imagen), Gemini, Deepgram or ElevenLabs
  routing; image edits and variations are not implemented.

## Error classification (for routing)

`ultrallm::providers::error::ProviderError` (`ProviderError::find(&anyhow::Error)`)
exposes `status_code()`, `is_context_window_exceeded()`,
`is_content_policy_violation()`, `is_retryable()`, `is_rate_limited()`,
`is_auth_error()` and `retry_after()`. Recognised: OpenAI / Azure
`context_length_exceeded`, Anthropic "prompt is too long", Bedrock
`ValidationException` "input is too long", Gemini / Vertex token-limit
messages, Azure `content_filter` / `ResponsibleAIPolicyViolation`, Gemini
safety blocks, Bedrock guardrail interventions.
